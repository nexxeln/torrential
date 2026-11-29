use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::{BoxFuture, Shared, join_all};
use serde::Deserialize;
use tokio::time::{Instant, timeout_at};
use torrential_core::filetype::{FileType, Kind};
use torrential_core::{Category, Codec, Error, ErrorCode, Flag};
use url::Url;

use super::{Ctx, Failure, at};
use crate::http::Http;
use crate::observation::{Identity, Observation, VideoCodec, VideoFile, infohash, web_url};
use crate::store::{FRESH_FOR, Store};

/// The items of the wanted title, most downloaded first, whose files a title's search reads.
const FILES_OF: usize = 12;
/// How long into a title's search those lists may come, most about a second after archive.org's
/// answer. By then a title play still waits for a lawful catalog, which it does for 2.5 seconds
/// before another index's strong swarm may go first. A list that comes later serves the next
/// search, and its item ranks without it now.
const LISTS_BY: Duration = Duration::from_secs(2);
/// How long one list may take to come, whoever waits for it.
const LIST_WITHIN: Duration = Duration::from_secs(10);
/// The lists kept before all are read again.
const LISTS_KEPT: usize = 512;
/// What the kept lists may take under the cache folder. Past it the oldest go first.
const LISTS_BUDGET: u64 = 16 << 20;

/// Archive.org's video formats by the codec their files hold. An `MPEG4` file is an MP4 that
/// archive.org made or took in, which holds H.264. A format left out, such as `Matroska` or
/// `QuickTime`, does not say.
const FORMAT_CODECS: [(&str, VideoCodec); 12] = [
    ("h.264", VideoCodec::Modern(Codec::H264)),
    ("h.264 IA", VideoCodec::Modern(Codec::H264)),
    ("h.264 MPEG4", VideoCodec::Modern(Codec::H264)),
    ("MPEG4", VideoCodec::Modern(Codec::H264)),
    ("512Kb MPEG4", VideoCodec::Modern(Codec::H264)),
    ("HiRes MPEG4", VideoCodec::Modern(Codec::H264)),
    ("Ogg Video", VideoCodec::Old),
    ("Ogg Theora", VideoCodec::Old),
    ("MPEG2", VideoCodec::Old),
    ("DivX", VideoCodec::Old),
    ("Cinepack", VideoCodec::Old),
    ("Motion JPEG", VideoCodec::Old),
];

const FIELDS: [&str; 12] = [
    "identifier",
    "title",
    "btih",
    "item_size",
    "publicdate",
    "downloads",
    "licenseurl",
    "mediatype",
    "color",
    "format",
    "collection",
    "year",
];

/// Archive.org's names for video files, most common first.
const VIDEO_FORMATS: [&str; 14] = [
    "Ogg Video",
    "h.264",
    "Cinepack",
    "MPEG4",
    "512Kb MPEG4",
    "h.264 IA",
    "MPEG2",
    "Motion JPEG",
    "DivX",
    "HiRes MPEG4",
    "Matroska",
    "WebM",
    "QuickTime",
    "Ogg Theora",
];

pub(super) async fn search(ctx: &Ctx<'_>, base: &Url) -> Result<Vec<Observation>, Failure> {
    let mut url = at(base, "advancedsearch.php");
    {
        let q = format!("title:({}) AND btih:* AND NOT mediatype:collection", ctx.terms.words().join(" "));
        let mut pairs = url.query_pairs_mut();
        pairs.append_pair("q", &q);
        for field in FIELDS {
            pairs.append_pair("fl[]", field);
        }
        pairs.append_pair("sort[]", "downloads desc").append_pair("rows", "50").append_pair("output", "json");
    }
    let body = ctx.http.get(&url, 4 << 20, ctx.deadline).await?;
    let mut items = items(&body, base).map_err(Failure::BadResponse)?;
    if let Some(wanted) = ctx.wanted {
        let until = (ctx.started + LISTS_BY).min(ctx.deadline);
        let of_title = |o: &Observation| o.category == Some(Category::Video) && wanted.fit(o.name()).is_some();
        let videos = items.iter_mut().filter(|(_, o)| of_title(o)).take(FILES_OF);
        join_all(videos.map(|(id, observation)| async move {
            let listed = files(ctx, base, id, until).await;
            if let (Some(item), Some(_)) = (&mut observation.item, &listed) {
                item.listed = true;
            }
            observation.videos = listed.unwrap_or_default();
        }))
        .await;
    }
    Ok(items.into_iter().map(|(_, observation)| observation).collect())
}

/// The video files of the item `id`, from archive.org's list of its files, by `until`. `None` when
/// the list has not come by then or will not, and the search is then partial.
async fn files(ctx: &Ctx<'_>, base: &Url, id: &str, until: Instant) -> Option<Vec<VideoFile>> {
    let listing = ctx.stores.lists.of(ctx.http, at(base, &format!("metadata/{id}/files")), id);
    match timeout_at(until, listing).await {
        Ok(Some(files)) => Some(files),
        Ok(None) => {
            ctx.stores.lists.forget(id);
            ctx.mark_partial();
            None
        }
        Err(_) => {
            ctx.mark_partial();
            None
        }
    }
}

type Listing = Shared<BoxFuture<'static, Option<Vec<VideoFile>>>>;

/// Items' lists of their files, each read once by this engine and shared by the searches that ask
/// while it comes, such as a title's two queries. Under the cache folder each is kept for a day, as
/// `files/<identifier>.json`, so a later engine has it at once.
pub(crate) struct Lists {
    reading: Mutex<HashMap<String, Listing>>,
    store: Option<Arc<Store>>,
}

impl Lists {
    pub fn new(store: Option<Arc<Store>>) -> Lists {
        Lists { reading: Mutex::default(), store }
    }

    fn of(&self, http: &Http, url: Url, id: &str) -> Listing {
        let mut lists = self.reading.lock().unwrap_or_else(|e| e.into_inner());
        if lists.len() >= LISTS_KEPT && !lists.contains_key(id) {
            lists.clear();
        }
        let read = || {
            let (http, store, name) = (http.detached(), self.store.clone(), format!("files/{id}.json"));
            let task = tokio::spawn(async move {
                if let Some(store) = &store
                    && let Some(kept) = store.get(&name).await.filter(|kept| kept.age() < FRESH_FOR)
                    && let Ok(files) = video_files(&kept.bytes)
                {
                    return Some(files);
                }
                let body = http.get(&url, 2 << 20, Instant::now() + LIST_WITHIN).await.ok()?;
                let files = video_files(&body).ok()?;
                if let Some(store) = &store {
                    store.put(&name, &body).await;
                    store.trim("files", LISTS_BUDGET).await;
                }
                Some(files)
            });
            task.map(Result::ok).map(Option::flatten).boxed().shared()
        };
        lists.entry(id.to_string()).or_insert_with(read).clone()
    }

    /// Forgets the list of `id`, which did not come, so the next search asks again.
    fn forget(&self, id: &str) {
        self.reading.lock().unwrap_or_else(|e| e.into_inner()).remove(id);
    }
}

#[derive(Deserialize)]
struct Files {
    #[serde(default)]
    result: Vec<FileDoc>,
}

#[derive(Deserialize)]
struct FileDoc {
    name: String,
    format: Option<String>,
    size: Option<Number>,
    width: Option<Number>,
    height: Option<Number>,
    length: Option<Number>,
}

/// Archive.org writes a file's numbers as strings, and now and then as numbers.
#[derive(Deserialize)]
#[serde(untagged)]
enum Number {
    Text(String),
    Whole(u64),
    Fraction(f64),
}

impl Number {
    fn get(&self) -> Option<u64> {
        match self {
            Number::Text(text) => text.trim().parse().ok(),
            Number::Whole(n) => Some(*n),
            Number::Fraction(_) => None,
        }
    }

    /// A length, which archive.org writes in seconds, such as `7740.5`, or as `2:09:00`.
    fn duration(&self) -> Option<Duration> {
        let seconds = match self {
            Number::Text(text) => text.trim().split(':').try_fold(0.0, |total: f64, part| {
                part.parse::<f64>().ok().filter(|n| n.is_finite() && *n >= 0.0).map(|n| total * 60.0 + n)
            })?,
            Number::Whole(n) => *n as f64,
            Number::Fraction(n) => *n,
        };
        (seconds.is_finite() && seconds > 0.0).then(|| Duration::from_secs_f64(seconds))
    }
}

/// The files of a list that are videos with a picture, as their names and archive.org's sizes say.
fn video_files(body: &[u8]) -> Result<Vec<VideoFile>, String> {
    let files: Files = serde_json::from_slice(body).map_err(|e| format!("files JSON: {e}"))?;
    let read = |n: &Option<Number>| n.as_ref().and_then(Number::get);
    let video = |file: &FileDoc| FileType::of(&file.name).is_some_and(|t| t.kind == Some(Kind::Video));
    Ok(files
        .result
        .into_iter()
        .filter(video)
        .filter_map(|file| {
            let (width, height) = (u32::try_from(read(&file.width)?).ok()?, u32::try_from(read(&file.height)?).ok()?);
            let size = read(&file.size)?;
            let format = file.format.as_deref();
            let codec = FORMAT_CODECS.iter().find(|(name, _)| Some(*name) == format).map(|(_, codec)| *codec);
            let length = file.length.as_ref().and_then(Number::duration);
            (width > 0 && height > 0).then_some(VideoFile { name: file.name, size, width, height, codec, length })
        })
        .collect())
}

#[derive(Deserialize)]
struct Feed {
    response: Response,
}

#[derive(Deserialize)]
struct Response {
    docs: Vec<Doc>,
}

#[derive(Deserialize)]
struct Doc {
    identifier: String,
    title: Option<Text>,
    btih: Option<Text>,
    item_size: Option<u64>,
    downloads: Option<u64>,
    publicdate: Option<Text>,
    licenseurl: Option<Text>,
    mediatype: Option<Text>,
    color: Option<Text>,
    format: Option<Text>,
    collection: Option<Text>,
    /// A string, a number, or a list of either.
    year: Option<serde_json::Value>,
}

/// Archive.org returns a list where an item has several values for a field.
#[derive(Deserialize)]
#[serde(untagged)]
enum Text {
    One(String),
    Many(Vec<String>),
}

impl Text {
    fn all(&self) -> &[String] {
        match self {
            Text::One(s) => std::slice::from_ref(s),
            Text::Many(v) => v,
        }
    }

    fn first(&self) -> Option<&str> {
        self.all().first().map(String::as_str)
    }
}

#[cfg(test)]
fn parse(body: &[u8], base: &Url) -> Result<Vec<Observation>, String> {
    Ok(items(body, base)?.into_iter().map(|(_, observation)| observation).collect())
}

/// Each item an answer lists, by its identifier.
fn items(body: &[u8], base: &Url) -> Result<Vec<(String, Observation)>, String> {
    let feed: Feed = serde_json::from_slice(body).map_err(|e| format!("advancedsearch JSON: {e}"))?;
    Ok(feed
        .response
        .docs
        .into_iter()
        .filter_map(|doc| {
            let id = doc.identifier.clone();
            Some((id, observation(doc, base)?))
        })
        .collect())
}

/// Archive.org identifiers start with a letter or digit, then letters, digits, `-`, `_`, and `.`.
fn is_identifier(id: &str) -> bool {
    id.starts_with(|c: char| c.is_ascii_alphanumeric())
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}

fn observation(doc: Doc, base: &Url) -> Option<Observation> {
    let id = &doc.identifier;
    if !is_identifier(id) {
        return None;
    }
    let hash = doc.btih.as_ref().and_then(Text::first).and_then(infohash)?;
    let torrent_url = web_url(at(base, &format!("download/{id}/{id}_archive.torrent")).as_str());
    let name = doc.title.as_ref().and_then(Text::first).unwrap_or(id);
    let license = doc.licenseurl.as_ref().and_then(Text::first).unwrap_or_default().to_ascii_lowercase();
    let mut obs = Observation::new(Identity::Hash { hash, torrent_url }, name)?
        .flag(Flag::PublicDomain, license.contains("publicdomain"))
        .flag(
            Flag::CreativeCommons,
            !license.contains("publicdomain") && license.contains("creativecommons.org/licenses"),
        );
    obs.size = doc.item_size;
    obs.downloads = doc.downloads;
    obs.published = doc.publicdate.as_ref().and_then(Text::first).and_then(crate::dates::rfc3339);
    obs.category = category(&doc);
    obs.info_url = web_url(at(base, &format!("details/{id}")).as_str());
    obs.item = Some(crate::observation::Item {
        collections: doc.collection.as_ref().map(|c| c.all().to_vec()).unwrap_or_default(),
        year: doc.year.as_ref().and_then(year),
        listed: false,
    });
    Some(obs)
}

fn year(value: &serde_json::Value) -> Option<u16> {
    match value {
        serde_json::Value::Number(n) => n.as_u64().and_then(|n| u16::try_from(n).ok()),
        serde_json::Value::String(s) => s.trim().get(..4)?.parse().ok(),
        serde_json::Value::Array(all) => all.first().and_then(year),
        _ => None,
    }
}

fn category(doc: &Doc) -> Option<Category> {
    let video = || doc.format.as_ref().is_some_and(|f| f.all().iter().any(|f| VIDEO_FORMATS.contains(&f.as_str())));
    Some(match doc.mediatype.as_ref().and_then(Text::first)? {
        "movies" => Category::Video,
        // Archive.org files Big Buck Bunny under audio, with color and video formats.
        "audio" if doc.color.is_some() && video() => Category::Video,
        "audio" | "etree" => Category::Audio,
        "software" => Category::Software,
        "texts" => Category::Book,
        "data" => Category::Dataset,
        _ => Category::Other,
    })
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Item {
    identifier: String,
    metadata: Url,
    scheme: String,
}

/// libtorrent asks a multi-file torrent's web seed for `<seed><torrent name>/<path>`, so a torrent
/// that works from the download URL is named after its item. Older torrents list it over http.
pub(super) fn item(base: &Url, name: &str, web_seeds: &[String]) -> Option<Item> {
    let download = at(base, "download/");
    let listed = web_seeds.iter().filter_map(|seed| Url::parse(seed).ok()).any(|seed| {
        (seed.host_str(), seed.port(), seed.path()) == (download.host_str(), download.port(), download.path())
    });
    (listed && is_identifier(name)).then(|| Item {
        identifier: name.to_string(),
        metadata: at(base, &format!("metadata/{name}")),
        scheme: base.scheme().to_string(),
    })
}

/// The item whose `.torrent` file is at `url`, as archive.org links it:
/// `<base>download/<identifier>/<file>.torrent`.
pub(super) fn item_of_link(base: &Url, url: &Url) -> Option<Item> {
    let download = at(base, "download/");
    if (url.scheme(), url.host_str(), url.port()) != (download.scheme(), download.host_str(), download.port()) {
        return None;
    }
    let (identifier, file) = url.path().strip_prefix(download.path())?.split_once('/')?;
    (is_identifier(identifier) && file.ends_with(".torrent")).then(|| Item {
        identifier: identifier.to_string(),
        metadata: at(base, &format!("metadata/{identifier}")),
        scheme: base.scheme().to_string(),
    })
}

impl Item {
    pub fn identifier(&self) -> &str {
        &self.identifier
    }

    pub async fn mirrors(&self, http: &Http) -> Result<Vec<String>, Error> {
        const CAP: usize = 16 << 20;
        const WITHIN: Duration = Duration::from_secs(20);
        let body = http.get(&self.metadata, CAP, Instant::now() + WITHIN).await;
        let why = match body {
            Ok(body) => match mirrors(&body, self) {
                Ok(seeds) => return Ok(seeds),
                Err(why) => why,
            },
            Err(e) => crate::fetch_reason(e),
        };
        Err(Error::new(
            ErrorCode::FetchFailed,
            format!("archive.org did not name the servers of {}: {why}", self.identifier),
        ))
    }
}

#[derive(Deserialize)]
struct Metadata {
    d1: Option<String>,
    d2: Option<String>,
    /// Where the item lives on each server, such as `/0/items/<identifier>`. Absent for an
    /// unknown item, whose metadata is `{}`.
    dir: Option<String>,
}

/// The servers' item directories serve each file without a redirect. libtorrent appends the
/// torrent's name, the identifier, so each seed is the folder that holds the item's directory.
fn mirrors(body: &[u8], item: &Item) -> Result<Vec<String>, String> {
    let meta: Metadata = serde_json::from_slice(body).map_err(|e| format!("metadata JSON: {e}"))?;
    let dir = meta.dir.ok_or("its metadata has no directory")?;
    let parent = dir
        .strip_suffix(&format!("/{}", item.identifier))
        .filter(|p| p.starts_with('/') && p[1..].split('/').all(is_identifier))
        .ok_or_else(|| format!("its directory {dir:?} does not hold it by name"))?;
    let host = |h: &String| !h.is_empty() && h.bytes().all(|b| b.is_ascii_alphanumeric() || b"-.:".contains(&b));
    let seeds: Vec<String> = [meta.d1, meta.d2]
        .into_iter()
        .flatten()
        .filter(host)
        .map(|h| format!("{}://{h}{parent}/", item.scheme))
        .collect();
    if seeds.is_empty() {
        return Err("its metadata names no server".into());
    }
    Ok(seeds)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::fixture;

    #[test]
    fn reads_items_with_their_licenses() {
        let base = Url::parse("https://archive.org/").unwrap();
        let all = parse(&fixture::read("archive.org/advancedsearch.php-night-of-the-living-dead.json"), &base).unwrap();
        assert_eq!(all.len(), 50);
        let dvd = all
            .iter()
            .find(|o| o.info_url.as_deref() == Some("https://archive.org/details/night_of_the_living_dead_dvd"))
            .unwrap();
        assert_eq!(dvd.name(), "Night of the Living Dead");
        assert_eq!(
            dvd.identity,
            Identity::Hash {
                hash: infohash("6bc1af23a17fd62156ab2f0e41d3c86769c2c66c").unwrap(),
                torrent_url: Some(
                    "https://archive.org/download/night_of_the_living_dead_dvd/night_of_the_living_dead_dvd_archive.torrent".into()
                ),
            }
        );
        assert_eq!(dvd.size, Some(5_003_733_941));
        assert_eq!((dvd.peers, dvd.downloads), (None, Some(305_139)));
        assert_eq!(dvd.category, Some(Category::Video));
        assert_eq!(dvd.flags.iter().collect::<Vec<_>>(), [&Flag::PublicDomain]);
        assert_eq!(dvd.published, Some(1_177_371_285));
    }

    #[test]
    fn an_items_video_files_carry_the_size_of_their_picture() {
        let listed = fixture::read("archive.org/metadata-files-PhantasmagoriaTheater-NightOfTheLivingDead1968321.json");
        let videos: Vec<(String, u64, u32, u32, Option<VideoCodec>)> = video_files(&listed)
            .unwrap()
            .into_iter()
            .map(|v| (v.name.rsplit_once('.').unwrap().1.to_string(), v.size, v.width, v.height, v.codec))
            .collect();
        let h264 = Some(VideoCodec::Modern(Codec::H264));
        assert_eq!(
            videos,
            [
                ("mov".to_string(), 286_303_405, 320, 240, None),
                ("ogv".to_string(), 469_976_138, 400, 300, Some(VideoCodec::Old)),
                ("mp4".to_string(), 416_743_288, 320, 240, h264),
            ]
        );
        assert_eq!(
            video_files(br#"{"result": [{"name": "a.mp4", "size": 9, "width": "0", "height": "0"}]}"#),
            Ok(vec![])
        );
    }

    #[test]
    fn a_files_length_reads_in_seconds_or_as_a_clock_and_a_year_as_text_or_a_number() {
        let list = br#"{"result": [
            {"name": "a.mp4", "size": "9", "width": "640", "height": "360", "length": "7740.5"},
            {"name": "b.mp4", "size": "9", "width": "640", "height": "360", "length": "2:09:00"},
            {"name": "c.mp4", "size": "9", "width": "640", "height": "360", "length": 635.74},
            {"name": "d.mp4", "size": "9", "width": "640", "height": "360"}
        ]}"#;
        let lengths: Vec<Option<u64>> =
            video_files(list).unwrap().iter().map(|v| v.length.map(|l| l.as_secs())).collect();
        assert_eq!(lengths, [Some(7740), Some(7740), Some(635), None]);
        let years = [serde_json::json!("2019"), serde_json::json!(2019), serde_json::json!(["2019-05-01"])];
        assert_eq!(years.map(|y| year(&y)), [Some(2019); 3]);
        assert_eq!(year(&serde_json::json!("soon")), None);
    }

    #[test]
    fn a_film_filed_as_audio_is_video() {
        let base = Url::parse("https://archive.org/").unwrap();
        let all = parse(&fixture::read("archive.org/advancedsearch.php-big-buck-bunny.json"), &base).unwrap();
        let category = |id: &str| {
            let page = format!("https://archive.org/details/{id}");
            all.iter().find(|o| o.info_url.as_deref() == Some(page.as_str())).unwrap().category
        };
        let ids = ["BigBuckBunny", "bigbuckbunnyav1", "JanMorgenstern-BigBuckBunny", "BigBuckBunny_124"];
        assert_eq!(
            ids.map(category),
            [Some(Category::Video), Some(Category::Video), Some(Category::Audio), Some(Category::Video)]
        );
    }

    fn seeds(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_torrent_that_lists_the_download_url_downloads_from_the_item_it_is_named_after() {
        let base = Url::parse("https://archive.org/").unwrap();
        let caminandes =
            seeds(&["https://archive.org/download/", "http://ia600208.us.archive.org/6/items/", "/6/items/"]);
        let item = item(&base, "Caminandes1LlamaDrama", &caminandes).unwrap();
        assert_eq!(item.metadata.as_str(), "https://archive.org/metadata/Caminandes1LlamaDrama");
        let old = seeds(&["http://archive.org/download/", "http://ia600308.us.archive.org/35/items"]);
        assert_eq!(
            super::item(&base, "night_of_the_living_dead_dvd", &old).unwrap().identifier,
            "night_of_the_living_dead_dvd"
        );
        for list in [&["http://dn801201.us.archive.org/0/items/"][..], &["https://archive.org/details/"], &[]] {
            assert_eq!(super::item(&base, "BigBuckBunny_124", &seeds(list)), None, "{list:?}");
        }
        assert_eq!(super::item(&base, "..", &caminandes), None);
    }

    #[test]
    fn a_torrent_link_on_archive_org_names_its_item() {
        let base = Url::parse("https://archive.org/").unwrap();
        let read = |link: &str| item_of_link(&base, &Url::parse(link).unwrap()).map(|item| item.identifier);
        let night = "https://archive.org/download/night_of_the_living_dead/night_of_the_living_dead_archive.torrent";
        assert_eq!(read(night).as_deref(), Some("night_of_the_living_dead"));
        assert_eq!(read("https://archive.org/download/night_of_the_living_dead/film.mp4"), None, "not a .torrent");
        assert_eq!(read("http://archive.org/download/night/night_archive.torrent"), None, "another scheme");
        assert_eq!(read("https://example.com/download/night/night_archive.torrent"), None, "another host");
        assert_eq!(read("https://archive.org/details/night/night_archive.torrent"), None, "not a download");
    }

    #[test]
    fn an_items_servers_serve_the_folder_that_holds_its_directory() {
        let base = Url::parse("https://archive.org/").unwrap();
        let item = item(&base, "Caminandes1LlamaDrama", &seeds(&["https://archive.org/download/"])).unwrap();
        let recorded = fixture::read("archive.org/metadata-Caminandes1LlamaDrama.json");
        assert_eq!(mirrors(&recorded, &item).unwrap(), ["https://dn600203.us.archive.org/0/items/"]);
        let both = br#"{"d1": "ia800208.us.archive.org", "d2": "ia600208.us.archive.org", "dir": "/6/items/Caminandes1LlamaDrama"}"#;
        assert_eq!(
            mirrors(both, &item).unwrap(),
            ["https://ia800208.us.archive.org/6/items/", "https://ia600208.us.archive.org/6/items/"]
        );
        let refused = [
            (&br#"{}"#[..], "its metadata has no directory"),
            (
                br#"{"d1": "a.archive.org", "dir": "/0/items/Caminandes2"}"#,
                r#"its directory "/0/items/Caminandes2" does not hold it by name"#,
            ),
            (
                br#"{"d1": "a.archive.org", "dir": "/../Caminandes1LlamaDrama"}"#,
                r#"its directory "/../Caminandes1LlamaDrama" does not hold it by name"#,
            ),
            (br#"{"d1": "evil.example/x?", "dir": "/0/items/Caminandes1LlamaDrama"}"#, "its metadata names no server"),
        ];
        for (body, why) in refused {
            assert_eq!(mirrors(body, &item).unwrap_err(), why);
        }
    }
}
