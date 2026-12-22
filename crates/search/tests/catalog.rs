//! The catalog against a local server that answers with what Cinemeta and IMDb's suggestions
//! answered when the fixtures were recorded, IMDb's under `/imdb/`. Picture addresses in those
//! answers point at the same server, Amazon's under `/amazon/`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use torrential_core::catalog::Episode;
use torrential_core::catalog::{Countries, Country};
use torrential_core::{ArtKind, ErrorCode, Kind, TitleCard, TitleDetails, TitleId};
use torrential_search::catalog::{Catalog, CatalogConfig, ImageFormat};

const NOTLD: &str = "tt0063350";
const SINTEL: &str = "tt1727587";
const BREAKING_BAD: &str = "tt0903747";
const BIG_BUCK_BUNNY: &str = "tt1254207";
const SINTEL_POSTER: &str = "/images/poster/small/tt1727587/img";
const POSTER: &str = "cinemeta/poster-small-tt1727587.jpg";

/// A file under `tests/fixtures`.
fn fixture(path: &str) -> Vec<u8> {
    std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(path)).unwrap()
}

fn id(text: &str) -> TitleId {
    text.parse().unwrap()
}

/// One answer: a status, a body, and where a redirect goes.
#[derive(Clone)]
struct Reply {
    status: u16,
    body: Vec<u8>,
    location: Option<String>,
}

fn ok(body: Vec<u8>) -> Reply {
    Reply { status: 200, body, location: None }
}

fn status(status: u16) -> Reply {
    Reply { status, body: b"no".to_vec(), location: None }
}

/// Serves each path that starts with a route's prefix, and remembers every path asked for.
struct Server {
    base: String,
    asked: Arc<Mutex<Vec<String>>>,
    agents: Arc<Mutex<Vec<String>>>,
}

impl Server {
    /// `routes` gets the server's own base URL, for answers that point back at it.
    async fn start(routes: impl FnOnce(&str) -> Vec<(&'static str, Reply)>) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let routes = routes(&base);
        let asked: Arc<Mutex<Vec<String>>> = Arc::default();
        let agents: Arc<Mutex<Vec<String>>> = Arc::default();
        let (seen, named) = (asked.clone(), agents.clone());
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut head = Vec::new();
                let mut buf = [0u8; 4096];
                while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                    match socket.read(&mut buf).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => head.extend_from_slice(&buf[..n]),
                    }
                }
                let head = String::from_utf8_lossy(&head).to_string();
                let path = head.split_whitespace().nth(1).unwrap_or("/").to_string();
                seen.lock().unwrap().push(path.clone());
                let agent = head
                    .lines()
                    .find_map(|line| line.to_ascii_lowercase().strip_prefix("user-agent: ").map(String::from));
                named.lock().unwrap().push(agent.unwrap_or_default());
                let reply = routes.iter().find(|(prefix, _)| path.starts_with(prefix)).map(|(_, reply)| reply.clone());
                let reply = reply.unwrap_or_else(|| status(404));
                let location = reply.location.map(|to| format!("Location: {to}\r\n")).unwrap_or_default();
                let head = format!(
                    "HTTP/1.1 {} X\r\nConnection: close\r\n{location}Content-Length: {}\r\n\r\n",
                    reply.status,
                    reply.body.len()
                );
                let _ = socket.write_all(head.as_bytes()).await;
                let _ = socket.write_all(&reply.body).await;
                let _ = socket.shutdown().await;
            }
        });
        Server { base, asked, agents }
    }

    /// What Cinemeta answered, with each picture address moved to this server.
    async fn recorded() -> Server {
        Server::start(recorded).await
    }

    fn catalog(&self, online: bool, cache_dir: Option<&Path>) -> Catalog {
        let config = CatalogConfig {
            online,
            endpoint: Some(self.base.clone()),
            imdb_endpoint: Some(format!("{}/imdb", self.base)),
            anilist_endpoint: Some(format!("{}/anilist", self.base)),
            wikidata_endpoint: Some(format!("{}/wikidata", self.base)),
            cache_dir: cache_dir.map(Path::to_path_buf),
        };
        Catalog::new(&config).unwrap().allow_plain_http_from(&self.base).unwrap()
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

/// A recorded answer with its picture addresses moved to `base`.
fn answer(base: &str, path: &str) -> Reply {
    let text = String::from_utf8(fixture(path)).unwrap();
    let text = text
        .replace("https://images.metahub.space", &format!("{base}/images"))
        .replace("https://episodes.metahub.space", &format!("{base}/episodes"))
        .replace("https://m.media-amazon.com", &format!("{base}/amazon"));
    ok(text.into_bytes())
}

fn recorded(base: &str) -> Vec<(&'static str, Reply)> {
    vec![
        (
            "/imdb/suggestion/x/night%20of%20the%20living%20dead.json",
            answer(base, "imdb/suggestion-night-of-the-living-dead.json"),
        ),
        ("/imdb/suggestion/x/sintel.json", answer(base, "imdb/suggestion-sintel.json")),
        ("/imdb/suggestion/x/big%20buck%20bunny.json", answer(base, "imdb/suggestion-big-buck-bunny.json")),
        ("/imdb/suggestion/x/the%20matrix.json", answer(base, "imdb/suggestion-the-matrix.json")),
        ("/imdb/suggestion/x/the%20office.json", answer(base, "imdb/suggestion-the-office.json")),
        (
            "/catalog/movie/top/search=night%20of%20the%20living%20dead.json",
            answer(base, "cinemeta/search-movie-night-of-the-living-dead.json"),
        ),
        (
            "/catalog/series/top/search=night%20of%20the%20living%20dead.json",
            answer(base, "cinemeta/search-series-night-of-the-living-dead.json"),
        ),
        ("/catalog/movie/top/search=sintel.json", answer(base, "cinemeta/search-movie-sintel.json")),
        ("/catalog/series/top/search=sintel.json", answer(base, "cinemeta/search-series-sintel.json")),
        (
            "/catalog/movie/top/search=big%20buck%20bunny.json",
            answer(base, "cinemeta/search-movie-big-buck-bunny.json"),
        ),
        (
            "/catalog/series/top/search=big%20buck%20bunny.json",
            answer(base, "cinemeta/search-series-big-buck-bunny.json"),
        ),
        ("/meta/movie/tt0063350.json", answer(base, "cinemeta/meta-movie-tt0063350.json")),
        ("/meta/series/tt0063350.json", answer(base, "cinemeta/meta-series-tt0063350.json")),
        ("/meta/movie/tt1727587.json", answer(base, "cinemeta/meta-movie-tt1727587.json")),
        ("/meta/series/tt1727587.json", answer(base, "cinemeta/meta-series-tt1727587.json")),
        ("/meta/series/tt0903747.json", answer(base, "cinemeta/meta-series-tt0903747.json")),
        ("/meta/movie/tt0903747.json", answer(base, "cinemeta/meta-movie-tt0903747.json")),
        ("/images/poster/small/", ok(fixture(POSTER))),
        ("/amazon/images/", ok(fixture(POSTER))),
    ]
}

/// The recorded answers, but each route under `down` answers 503.
async fn recorded_but(down: &'static str) -> Server {
    Server::start(|base| [vec![(down, status(503))], recorded(base)].concat()).await
}

fn scratch_dir(name: &str) -> PathBuf {
    let nanos = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_nanos();
    std::env::temp_dir().join(format!("torrential-catalog-{name}-{}-{nanos}", std::process::id()))
}

/// Moves every file under `dir` back in time by `by`, as if it had been kept that long.
fn age_files(dir: &Path, by: Duration) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            age_files(&path, by);
        } else {
            let file = std::fs::File::options().write(true).open(&path).unwrap();
            file.set_modified(SystemTime::now() - by).unwrap();
        }
    }
}

fn listed(cards: &[TitleCard]) -> Vec<(&str, Kind, &str, Option<u16>)> {
    cards.iter().map(|c| (c.id.as_str(), c.kind, c.name.as_str(), c.year)).collect()
}

const NIGHT: &str = "Night of the Living Dead";

/// What Cinemeta alone lists for Night of the Living Dead: titles with that exact name first,
/// films and series in turn, then the others whose names hold every word.
const CINEMETAS_NIGHTS: [(&str, Kind, &str, Option<u16>); 11] = [
    ("tt0063350", Kind::Film, NIGHT, Some(1968)),
    ("tt49275788", Kind::Series, NIGHT, None),
    ("tt0100258", Kind::Film, NIGHT, Some(1990)),
    ("tt33296064", Kind::Film, NIGHT, Some(2026)),
    ("tt3393372", Kind::Film, NIGHT, Some(2014)),
    ("tt13742126", Kind::Film, NIGHT, Some(2021)),
    ("tt10675496", Kind::Film, NIGHT, None),
    ("tt23054560", Kind::Film, NIGHT, None),
    ("tt0489244", Kind::Film, "Night of the Living Dead 3D", Some(2006)),
    ("tt2006801", Kind::Film, "Night of the Living Dead: Resurrection", Some(2012)),
    ("tt1879012", Kind::Film, "Night of the Living Dead 3D: Re-Animation", Some(2012)),
];

#[tokio::test]
async fn a_search_lists_imdbs_titles_in_imdbs_order_then_cinemetas_others() {
    let server = Server::recorded().await;
    let catalog = server.catalog(true, None);
    let found = catalog.search("  night of the living   DEAD ").await.unwrap();
    assert_eq!(
        listed(&found[..11]),
        [
            ("tt0063350", Kind::Film, NIGHT, Some(1968)),
            ("tt0100258", Kind::Film, NIGHT, Some(1990)),
            ("tt33296064", Kind::Film, NIGHT, Some(2026)),
            ("tt0489244", Kind::Film, "Night of the Living Dead 3D", Some(2006)),
            ("tt13742126", Kind::Film, NIGHT, Some(2021)),
            ("tt49275788", Kind::Series, NIGHT, None),
            ("tt3393372", Kind::Film, NIGHT, Some(2014)),
            ("tt10675496", Kind::Film, NIGHT, None),
            ("tt23054560", Kind::Film, NIGHT, None),
            ("tt2006801", Kind::Film, "Night of the Living Dead: Resurrection", Some(2012)),
            ("tt1879012", Kind::Film, "Night of the Living Dead 3D: Re-Animation", Some(2012)),
        ]
    );
    assert_eq!(
        found.len(),
        20,
        "IMDb's five films are among Cinemeta's twenty with every word, and each is listed once"
    );
    let mut asked = server.asked();
    asked.sort();
    assert_eq!(
        asked,
        [
            "/catalog/movie/top/search=night%20of%20the%20living%20dead.json",
            "/catalog/series/top/search=night%20of%20the%20living%20dead.json",
            "/imdb/suggestion/x/night%20of%20the%20living%20dead.json",
        ]
    );
    assert_eq!(server.agents.lock().unwrap().clone(), ["mozilla/5.0"; 3], "no request names the program");

    let namesakes = catalog.namesakes(&found[1]).await.unwrap();
    let ids: Vec<&str> = namesakes.iter().map(|card| card.id.as_str()).collect();
    assert_eq!(ids, ["tt0063350", "tt0100258", "tt33296064", "tt13742126", "tt3393372", "tt10675496", "tt23054560"]);
    assert_eq!(
        server.asked()[3..].iter().filter(|path| path.contains("/series/")).count(),
        0,
        "namesakes of a film search only films: {:?}",
        server.asked()
    );
    assert_eq!(server.asked().len(), 5);
}

#[tokio::test]
async fn short_films_cinemetas_search_misses_come_first() {
    let server = Server::recorded().await;
    let catalog = server.catalog(true, None);
    let sintel = catalog.search("sintel").await.unwrap();
    assert_eq!(
        listed(&sintel),
        [(SINTEL, Kind::Film, "Sintel", Some(2010))],
        "not IMDb's Interstellar and The Mentalist, nor Cinemeta's Angry Birds and Intel Extreme Masters"
    );

    let bunny = catalog.search("Big Buck Bunny").await.unwrap();
    assert_eq!(listed(&bunny), [(BIG_BUCK_BUNNY, Kind::Film, "Big Buck Bunny", Some(2008))]);
}

#[tokio::test]
async fn imdbs_videos_and_people_are_left_out_and_its_tv_films_kept() {
    let server = Server::recorded().await;
    let found = server.catalog(true, None).search("the matrix").await.unwrap();
    assert_eq!(
        listed(&found),
        [
            ("tt0133093", Kind::Film, "The Matrix", Some(1999)),
            ("tt0234215", Kind::Film, "The Matrix Reloaded", Some(2003)),
            ("tt10838180", Kind::Film, "The Matrix Resurrections", Some(2021)),
            ("tt0242653", Kind::Film, "The Matrix Revolutions", Some(2003)),
            ("tt12355912", Kind::Film, "The Matrix: Reborn", Some(2020)),
            ("tt9847360", Kind::Film, "A Glitch in the Matrix", Some(2021)),
        ],
        "IMDb lists the video The Matrix Recalibrated, tt0410519, and Cinemeta answers nothing"
    );
}

#[tokio::test]
async fn with_imdb_down_a_search_answers_in_cinemetas_order() {
    let server = recorded_but("/imdb/").await;
    let found = server.catalog(true, None).search("night of the living dead").await.unwrap();
    assert_eq!(listed(&found[..11]), CINEMETAS_NIGHTS);
    assert_eq!(found.len(), 20);
}

#[tokio::test]
async fn with_cinemeta_down_a_search_answers_from_imdb_and_namesakes_follow_imdbs_order() {
    let server = recorded_but("/catalog/").await;
    let catalog = server.catalog(true, None);
    let found = catalog.search("sintel").await.unwrap();
    let names: Vec<&str> = found.iter().map(|card| card.name.as_str()).collect();
    assert_eq!(names, ["Sintel"]);

    let american = TitleCard {
        id: id("tt0386676"),
        kind: Kind::Series,
        name: "The Office".into(),
        year: Some(2005),
        rating: None,
    };
    let namesakes = catalog.namesakes(&american).await.unwrap();
    let ids: Vec<&str> = namesakes.iter().map(|card| card.id.as_str()).collect();
    assert_eq!(ids, ["tt0386676", "tt0290978", "tt10193026", "tt34231110", "tt8305218", "tt39019283"]);

    let down = recorded_but("/").await;
    let error = down.catalog(true, None).search("sintel").await.unwrap_err();
    assert_eq!(
        (error.code, error.message.as_str()),
        (ErrorCode::FetchFailed, "cannot search IMDb or Cinemeta: HTTP 503")
    );
}

#[tokio::test]
async fn a_films_details_read_as_cinemeta_describes_it() {
    let server = Server::recorded().await;
    let catalog = server.catalog(true, Some(&scratch_dir("film")));
    let film = catalog.title(&id(NOTLD)).await.unwrap();
    assert_eq!(listed(std::slice::from_ref(&film.card)), [(NOTLD, Kind::Film, "Night of the Living Dead", Some(1968))]);
    assert_eq!((film.card.rating, film.runtime_min), (Some(7.8), Some(96)));
    assert_eq!(film.cast, ["Duane Jones", "Judith O'Dea", "Karl Hardman"]);
    assert_eq!(film.genres, ["Horror", "Thriller"]);
    assert_eq!(film.countries, Countries::from([Country::Us]));
    assert_eq!(film.synopsis.as_deref().map(|s| &s[..45]), Some("A ragtag group of Pennsylvanians barricade th"));
    assert_eq!((film.art.poster, film.art.background, film.art.logo), (true, true, true));
    assert_eq!(film.seasons, []);
    assert_eq!(
        server.asked(),
        ["/meta/series/tt0063350.json", "/meta/movie/tt0063350.json"],
        "a title of unknown kind is asked for as a series first"
    );

    let short = catalog.title(&id(SINTEL)).await.unwrap();
    assert_eq!((short.card.name.as_str(), short.card.year, short.runtime_min), ("Sintel", Some(2010), Some(14)));
    assert_eq!((short.card.kind, short.card.rating), (Kind::Film, Some(7.6)));
    assert_eq!(short.genres, ["Animation", "Short", "Fantasy"]);
    assert_eq!(short.countries, Countries::default(), "the Netherlands has no code in release names");
    assert_eq!(catalog.title(&id(NOTLD)).await.unwrap(), film, "kept");
    assert_eq!(server.asked().len(), 4, "a kept film is not asked for again");
}

#[tokio::test]
async fn an_unknown_title_is_not_found_at_once_however_cinemeta_says_so() {
    let nameless = br#"{"meta":{"id":"tt99999999","type":"movie","behaviorHints":{"hasScheduledVideos":false}}}"#;
    let server = Server::start(|_| {
        vec![
            ("/meta/series/tt99999999.json", ok(b"{}".to_vec())),
            ("/meta/movie/tt99999999.json", ok(nameless.to_vec())),
            ("/meta/series/tt99999998.json", ok(br#"{"meta":{}}"#.to_vec())),
            ("/meta/movie/tt99999998.json", ok(br#"{"meta":null}"#.to_vec())),
        ]
    })
    .await;
    let catalog = server.catalog(true, None);
    for unknown in ["tt9999999999", "tt99999999", "tt99999998"] {
        let started = std::time::Instant::now();
        let error = catalog.title(&id(unknown)).await.unwrap_err();
        assert_eq!(
            (error.code, error.message),
            (ErrorCode::NotFound, format!("Cinemeta has no film or series {unknown}"))
        );
        assert!(started.elapsed() < Duration::from_secs(1), "{unknown} took {:?}", started.elapsed());
    }
    assert_eq!(
        server.asked(),
        [
            "/meta/series/tt9999999999.json",
            "/meta/movie/tt9999999999.json",
            "/meta/series/tt99999999.json",
            "/meta/movie/tt99999999.json",
            "/meta/series/tt99999998.json",
            "/meta/movie/tt99999998.json",
        ]
    );
}

#[tokio::test]
async fn a_series_details_list_its_seasons_with_specials_last() {
    let server = Server::recorded().await;
    let series = server.catalog(true, None).title(&id(BREAKING_BAD)).await.unwrap();
    assert_eq!(listed(std::slice::from_ref(&series.card)), [(BREAKING_BAD, Kind::Series, "Breaking Bad", Some(2008))]);
    assert_eq!((series.card.rating, series.runtime_min), (Some(9.5), Some(49)));
    assert_eq!(series.cast, ["Bryan Cranston", "Aaron Paul", "Anna Gunn"]);
    assert_eq!(series.countries, Countries::from([Country::Us]));
    let seasons: Vec<(u32, usize)> = series.seasons.iter().map(|s| (s.number, s.episodes.len())).collect();
    assert_eq!(seasons, [(1, 7), (2, 13), (3, 13), (4, 13), (5, 16), (0, 5)]);
    let numbers: Vec<u32> = series.seasons[0].episodes.iter().map(|e| e.episode.episode).collect();
    assert_eq!(numbers, [1, 2, 3, 4, 5, 6, 7]);
    let second = &series.seasons[0].episodes[1];
    assert_eq!(second.episode, Episode { season: 1, episode: 2 });
    assert_eq!(second.name.as_deref(), Some("Cat's in the Bag..."));
    assert_eq!(second.aired, Some(1_201_496_400), "2008-01-28 05:00 UTC");
    assert_eq!(
        second.overview.as_deref(),
        Some(
            "Walt and Jesse attempt to tie up loose ends. The desperate situation gets more complicated with the \
             flip of a coin. Walt's wife, Skyler, becomes suspicious of Walt's strange behavior."
        )
    );
    assert!(second.thumbnail);
    let special = &series.seasons[5].episodes[0];
    assert_eq!((special.name.as_deref(), special.aired), (Some("Good Cop Bad Cop"), Some(1_234_933_200)));
    assert_eq!(server.asked(), ["/meta/series/tt0903747.json"], "Cinemeta's wrong film for this ID is never asked for");
}

#[tokio::test]
async fn a_picture_is_fetched_once_and_then_read_from_disk() {
    let server = Server::recorded().await;
    let dir = scratch_dir("pictures");
    let catalog = server.catalog(true, Some(&dir));
    let poster = fixture(POSTER);
    for _ in 0..2 {
        let picture = catalog.art(&id(SINTEL), ArtKind::Poster).await.unwrap();
        assert_eq!((picture.bytes.as_slice(), picture.format), (poster.as_slice(), ImageFormat::Jpeg));
    }
    let pictures = server.asked().into_iter().filter(|path| path.starts_with("/images/")).count();
    assert_eq!(pictures, 1, "{:?}", server.asked());

    let before = server.asked().len();
    let again = server.catalog(true, Some(&dir)).art(&id(SINTEL), ArtKind::Poster).await.unwrap();
    assert_eq!(again.bytes.len(), poster.len());
    assert_eq!(server.asked().len(), before, "another catalog on the same folder asks no one");

    catalog.search("night of the living dead").await.unwrap();
    let before = server.asked().len();
    catalog.art(&id(NOTLD), ArtKind::Poster).await.unwrap();
    assert_eq!(
        server.asked()[before..],
        ["/amazon/images/M/MV5BZGMyZTA0MWEtZjczMS00ZDE5LTk1OTQtNmIxNGYzNDA2NDVhXkEyXkFqcGc@._V1_SX300.jpg"],
        "a searched title's poster needs no details, and comes from IMDb 300 pixels wide"
    );

    catalog.search("big buck bunny").await.unwrap();
    let before = server.asked().len();
    let bunny = catalog.art(&id(BIG_BUCK_BUNNY), ArtKind::Poster).await.unwrap();
    assert_eq!((bunny.bytes.as_slice(), bunny.format), (poster.as_slice(), ImageFormat::Jpeg));
    assert_eq!(
        server.asked()[before..],
        ["/amazon/images/M/MV5BNDA3OGZkMTMtYmUxZi00N2U0LTljZWItZmU3N2U3ZTIzYjJmXkEyXkFqcGc@._V1_SX300.jpg"],
        "a short only IMDb lists has a poster too"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn turned_off_it_asks_no_one_and_answers_from_disk() {
    let server = Server::recorded().await;
    let dir = scratch_dir("offline");
    let offline = server.catalog(false, Some(&dir));
    assert_eq!(offline.search("night of the living dead").await.unwrap(), []);
    let error = offline.title(&id(NOTLD)).await.unwrap_err();
    assert_eq!(
        (error.code, error.message.as_str()),
        (ErrorCode::Usage, "title lookups are off in config.yaml, and tt0063350 is not kept on this machine")
    );
    let error = offline.art(&id(NOTLD), ArtKind::Poster).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::Usage);
    let card = TitleCard {
        id: id(NOTLD),
        kind: Kind::Film,
        name: "Night of the Living Dead".into(),
        year: None,
        rating: None,
    };
    assert_eq!(offline.namesakes(&card).await.unwrap(), []);
    assert_eq!(server.asked(), Vec::<String>::new());

    let online = server.catalog(true, Some(&dir)).title(&id(NOTLD)).await.unwrap();
    let asked = server.asked().len();
    age_files(&dir, Duration::from_secs(60 * 24 * 60 * 60));
    assert_eq!(offline.title(&id(NOTLD)).await.unwrap(), online, "a stale copy answers when turned off");
    assert_eq!(server.asked().len(), asked);
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_stale_copy_answers_when_cinemeta_is_down() {
    let up = Server::recorded().await;
    let dir = scratch_dir("stale");
    let kept = up.catalog(true, Some(&dir)).title(&id(BREAKING_BAD)).await.unwrap();
    let down = Server::start(|_| vec![("/", status(503))]).await;
    assert_eq!(down.catalog(true, Some(&dir)).title(&id(BREAKING_BAD)).await.unwrap(), kept);
    assert_eq!(down.asked(), Vec::<String>::new(), "a series kept today is fresh");

    age_files(&dir, Duration::from_secs(2 * 24 * 60 * 60));
    assert_eq!(down.catalog(true, Some(&dir)).title(&id(BREAKING_BAD)).await.unwrap(), kept);
    assert!(down.asked().iter().all(|path| path == "/meta/series/tt0903747.json"), "{:?}", down.asked());
    assert!(!down.asked().is_empty(), "a series kept two days ago is asked for again");

    let error = down.catalog(true, Some(&dir)).title(&id(NOTLD)).await.unwrap_err();
    assert_eq!(
        (error.code, error.message.as_str()),
        (ErrorCode::FetchFailed, "cannot look up tt0063350 on Cinemeta: HTTP 503")
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn a_picture_that_is_not_an_image_or_is_too_large_is_refused_and_remembered() {
    let mut too_large = vec![0xff, 0xd8, 0xff];
    too_large.resize((5 << 20) + 1, 0);
    let server = Server::start(|base| {
        vec![
            ("/meta/movie/tt1727587.json", answer(base, "cinemeta/meta-movie-tt1727587.json")),
            ("/meta/series/tt1727587.json", answer(base, "cinemeta/meta-series-tt1727587.json")),
            ("/images/poster/", ok(b"<html>a page</html>".to_vec())),
            ("/images/background/", ok(too_large)),
        ]
    })
    .await;
    let catalog = server.catalog(true, None);
    let refused = async |kind| {
        let error = catalog.art(&id(SINTEL), kind).await.unwrap_err();
        (error.code, error.message)
    };
    for _ in 0..2 {
        assert_eq!(
            refused(ArtKind::Poster).await,
            (ErrorCode::NotFound, "the poster for tt1727587 is not a JPEG, PNG, or WebP picture".into())
        );
        assert_eq!(
            refused(ArtKind::Background).await,
            (ErrorCode::NotFound, "the background for tt1727587 is larger than 5 MiB".into())
        );
        assert_eq!(
            refused(ArtKind::Logo).await,
            (ErrorCode::NotFound, "the logo for tt1727587 is gone: HTTP 404".into())
        );
    }
    let pictures: Vec<String> = server.asked().into_iter().filter(|path| path.starts_with("/images/")).collect();
    assert_eq!(
        pictures,
        [
            "/images/poster/small/tt1727587/img",
            "/images/background/medium/tt1727587/img",
            "/images/logo/medium/tt1727587/img",
        ]
    );
}

#[tokio::test]
async fn a_picture_not_at_an_https_address_is_refused() {
    let server = Server::start(|base| {
        let mut routes = recorded(base);
        let elsewhere = base.replace("127.0.0.1", "localhost");
        let moved = Reply { status: 302, body: Vec::new(), location: Some(format!("{elsewhere}{SINTEL_POSTER}")) };
        routes.push(("/images/background/", moved));
        routes
    })
    .await;
    let config = CatalogConfig { endpoint: Some(server.base.clone()), ..CatalogConfig::default() };
    let strict = Catalog::new(&config).unwrap();
    let error = strict.art(&id(SINTEL), ArtKind::Poster).await.unwrap_err();
    assert_eq!(
        (error.code, error.message.as_str()),
        (ErrorCode::NotFound, "the poster for tt1727587 is on a host pictures are not fetched from")
    );
    assert!(server.asked().iter().all(|path| path.starts_with("/meta/")), "{:?}", server.asked());

    let local = server.catalog(true, None);
    assert_eq!(local.art(&id(SINTEL), ArtKind::Poster).await.unwrap().format, ImageFormat::Jpeg);
    let error = local.art(&id(SINTEL), ArtKind::Background).await.unwrap_err();
    assert_eq!(error.message, "the background for tt1727587 is on a host pictures are not fetched from");
    let posters = server.asked().into_iter().filter(|path| path == SINTEL_POSTER).count();
    assert_eq!(posters, 1, "a redirect to another plain HTTP origin is not followed");
}

/// A local port that counts the connections made to it and closes each at once.
async fn counting() -> (u16, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let connections = Arc::new(AtomicUsize::new(0));
    let counted = connections.clone();
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            counted.fetch_add(1, Ordering::SeqCst);
            drop(socket);
        }
    });
    (port, connections)
}

/// Sintel's recorded details, with each picture address under `images` moved to `to`.
fn sintel_pictures_at(base: &str, to: impl Fn(&str) -> String) -> Vec<(&'static str, Reply)> {
    let moved = |path: &str| {
        let text = String::from_utf8(fixture(path)).unwrap();
        let mut text = text.replace("https://images.metahub.space", &format!("{base}/images"));
        for kind in ["poster", "background", "logo"] {
            text = text.replace(&format!("{base}/images/{kind}/"), &to(kind));
        }
        ok(text.into_bytes())
    };
    vec![
        ("/meta/movie/tt1727587.json", moved("cinemeta/meta-movie-tt1727587.json")),
        ("/meta/series/tt1727587.json", moved("cinemeta/meta-series-tt1727587.json")),
    ]
}

#[tokio::test]
async fn a_picture_on_a_host_the_catalogs_do_not_use_is_refused_and_never_asked_for() {
    let (port, connections) = counting().await;
    let server = Server::start(|base| {
        sintel_pictures_at(base, |kind| match kind {
            "poster" => format!("https://localhost:{port}/poster/"),
            "background" => format!("https://127.0.0.1:{port}/background/"),
            _ => format!("{base}/images/logo/"),
        })
    })
    .await;
    let catalog = server.catalog(true, None);
    let refused = async |kind| {
        let error = catalog.art(&id(SINTEL), kind).await.unwrap_err();
        (error.code, error.message)
    };
    assert_eq!(
        refused(ArtKind::Poster).await,
        (ErrorCode::NotFound, "the poster for tt1727587 is on a host pictures are not fetched from".into())
    );
    assert_eq!(
        refused(ArtKind::Background).await,
        (ErrorCode::NotFound, "the background for tt1727587 is on a host pictures are not fetched from".into())
    );
    assert_eq!(connections.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_redirect_from_a_picture_host_to_another_host_is_not_followed() {
    let (port, connections) = counting().await;
    let server = Server::start(|base| {
        let mut routes = sintel_pictures_at(base, |kind| format!("{base}/images/{kind}/"));
        let away = format!("https://localhost:{port}/logo.png");
        routes.push(("/images/logo/", Reply { status: 302, body: Vec::new(), location: Some(away) }));
        routes
    })
    .await;
    let error = server.catalog(true, None).art(&id(SINTEL), ArtKind::Logo).await.unwrap_err();
    assert_eq!(
        (error.code, error.message.as_str()),
        (ErrorCode::NotFound, "the logo for tt1727587 is on a host pictures are not fetched from")
    );
    assert_eq!(server.asked().last().map(String::as_str), Some("/images/logo/medium/tt1727587/img"));
    assert_eq!(connections.load(Ordering::SeqCst), 0);
}

fn anime(id_: &str, name: &str, year: u16, genres: &[&str]) -> torrential_core::TitleDetails {
    torrential_core::TitleDetails {
        card: torrential_core::TitleCard {
            id: id(id_),
            kind: Kind::Series,
            name: name.into(),
            year: Some(year),
            rating: None,
        },
        synopsis: None,
        genres: genres.iter().map(|genre| genre.to_string()).collect(),
        runtime_min: Some(24),
        cast: Vec::new(),
        countries: Default::default(),
        art: Default::default(),
        seasons: Vec::new(),
    }
}

fn names(names: &[&str]) -> Option<Vec<String>> {
    Some(names.iter().map(|name| name.to_string()).collect())
}

#[tokio::test]
async fn an_animes_other_names_come_from_anilist_once_and_no_other_title_asks() {
    let server = Server::start(|_| vec![("/anilist", ok(fixture("anilist/frieren-beyond-journey-s-end.json")))]).await;
    let dir = scratch_dir("aliases");
    let catalog = server.catalog(true, Some(&dir));
    let frieren = anime("tt22248376", "Frieren: Beyond Journey's End", 2023, &["Animation", "Adventure"]);
    assert_eq!(catalog.anime(&frieren).await, names(&["Sousou no Frieren"]));
    assert_eq!(catalog.anime(&frieren).await, names(&["Sousou no Frieren"]));
    assert_eq!(server.asked(), ["/anilist"], "kept names are not asked for again");
    assert_eq!(server.agents.lock().unwrap().clone(), ["mozilla/5.0"], "no request names the program");
    assert_eq!(server.catalog(false, Some(&dir)).anime(&frieren).await, names(&["Sousou no Frieren"]));

    let drama = anime("tt0903747", "Breaking Bad", 2008, &["Crime", "Drama"]);
    assert_eq!(catalog.anime(&drama).await, None);
    let unknown = anime("tt0000002", "Some Cartoon", 2001, &["Animation"]);
    assert_eq!(catalog.anime(&unknown).await, None);
    assert_eq!(catalog.anime(&unknown).await, None);
    assert_eq!(server.asked().len(), 2, "a title AniList does not know is asked for once a day");
}

/// Wikidata's answers for a title whose original languages are the items `languages`.
fn wikidata(languages: &[u32]) -> Vec<(&'static str, Reply)> {
    let statement =
        |item: &u32| format!(r#"{{"mainsnak":{{"datavalue":{{"value":{{"numeric-id":{item}}}}}}},"rank":"normal"}}"#);
    let statements: Vec<String> = languages.iter().map(statement).collect();
    let claims = format!(r#"{{"claims":{{"P364":[{}]}}}}"#, statements.join(","));
    let item = br#"{"query":{"search":[{"title":"Q124636001"}]}}"#;
    vec![("/wikidata?action=query", ok(item.to_vec())), ("/wikidata?action=wbgetclaims", ok(claims.into_bytes()))]
}

/// Wikidata's items of the languages.
const MALAYALAM: u32 = 36236;
const KOREAN: u32 = 9176;
const ENGLISH: u32 = 1860;

fn from(countries: Countries) -> TitleDetails {
    TitleDetails { countries, ..anime("tt0000003", "Some Film", 2024, &["Drama"]) }
}

async fn spoken(catalog: &Catalog, details: &TitleDetails) -> Vec<String> {
    let languages = catalog.languages(details, Duration::from_secs(3)).await;
    languages.iter().map(|language| language.code().to_string()).collect()
}

#[tokio::test]
async fn a_titles_languages_come_from_wikidata_once_which_is_told_who_asks() {
    let server = Server::start(|_| wikidata(&[MALAYALAM])).await;
    let dir = scratch_dir("languages");
    let catalog = server.catalog(true, Some(&dir));
    let film = from(Countries::default());
    assert_eq!(spoken(&catalog, &film).await, ["ml"]);
    assert_eq!(spoken(&catalog, &film).await, ["ml"]);
    let asked = server.asked();
    assert_eq!(asked.len(), 2, "kept languages are not asked for again");
    assert!(asked[0].contains("tt0000003") && asked[1].contains("Q124636001"), "{asked:?}");
    let agent = server.agents.lock().unwrap()[0].clone();
    assert!(agent.starts_with("torrential/") && agent.contains("github.com/nexxeln/torrential"), "{agent}");
    assert_eq!(spoken(&server.catalog(false, Some(&dir)), &film).await, ["ml"]);
    assert_eq!(server.asked().len(), 2, "with lookups off only what is kept answers");
}

#[tokio::test]
async fn a_title_in_english_and_others_is_in_english_only_from_an_english_speaking_country() {
    let both = Server::start(|_| wikidata(&[ENGLISH, KOREAN])).await;
    assert_eq!(spoken(&both.catalog(true, None), &from(Countries::default())).await, ["ko"]);
    assert_eq!(spoken(&both.catalog(true, None), &from([Country::Us].into())).await, ["en"]);
    let english = Server::start(|_| wikidata(&[ENGLISH])).await;
    assert_eq!(spoken(&english.catalog(true, None), &from(Countries::default())).await, ["en"]);
}

#[tokio::test]
async fn without_wikidata_a_title_from_an_english_speaking_country_is_in_english_and_others_are_unknown() {
    let down = Server::start(|_| vec![("/wikidata", status(500))]).await;
    let catalog = down.catalog(true, None);
    assert_eq!(spoken(&catalog, &from(Countries::default())).await, [""; 0]);
    let before = down.asked().len();
    assert_eq!(spoken(&catalog, &from([Country::Us].into())).await, ["en"]);
    assert!(down.asked().len() > before, "a failed lookup is not remembered");
    let unknown = Server::start(|_| wikidata(&[])).await;
    let catalog = unknown.catalog(true, None);
    assert_eq!(spoken(&catalog, &from(Countries::default())).await, [""; 0]);
    assert_eq!(spoken(&catalog, &from(Countries::default())).await, [""; 0]);
    assert_eq!(unknown.asked().len(), 2, "a title Wikidata does not know is asked for once a day");
}

#[tokio::test]
async fn with_anilist_down_or_turned_off_no_title_is_an_anime() {
    let frieren = anime("tt22248376", "Frieren: Beyond Journey's End", 2023, &["Animation"]);
    let limited = Server::start(|_| vec![("/anilist", status(429))]).await;
    assert_eq!(limited.catalog(true, None).anime(&frieren).await, None);
    let broken = Server::start(|_| vec![("/anilist", ok(b"<html>".to_vec()))]).await;
    let catalog = broken.catalog(true, None);
    assert_eq!(catalog.anime(&frieren).await, None);
    assert_eq!(catalog.anime(&frieren).await, None);
    assert_eq!(broken.asked().len(), 2, "a failed lookup is not remembered");
    let dir = scratch_dir("aliases-kept");
    let good = Server::start(|_| vec![("/anilist", ok(fixture("anilist/frieren-beyond-journey-s-end.json")))]).await;
    assert_eq!(good.catalog(true, Some(&dir)).anime(&frieren).await, names(&["Sousou no Frieren"]));
    let kept = dir.join("aliases/tt22248376.json");
    let old = std::fs::File::options().write(true).open(&kept).unwrap();
    old.set_modified(SystemTime::now() - Duration::from_secs(40 * 24 * 60 * 60)).unwrap();
    let errors =
        Server::start(|_| vec![("/anilist", ok(br#"{"data":null,"errors":[{"status":500}]}"#.to_vec()))]).await;
    let catalog = errors.catalog(true, Some(&dir));
    assert_eq!(catalog.anime(&frieren).await, names(&["Sousou no Frieren"]), "stale names outlive an error");
    assert_eq!(catalog.anime(&frieren).await, names(&["Sousou no Frieren"]));
    assert_eq!(errors.asked().len(), 2, "an error answer is not kept in their place");
    let off = Server::start(|_| vec![("/anilist", ok(fixture("anilist/frieren-beyond-journey-s-end.json")))]).await;
    assert_eq!(off.catalog(false, None).anime(&frieren).await, None);
    assert_eq!(off.asked(), [""; 0]);
}
