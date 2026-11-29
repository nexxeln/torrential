use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use sha1::{Digest, Sha1};
use torrential_core::error::Details;
use torrential_core::title::{Namesakes, Wanted};
use torrential_core::{
    Arch, Demoted, Error, ErrorCode, Flag, InfoHash, Language, Live, LocatorId, Profile, Quality, Release, ReleaseId,
    Resolution, SearchQuery, SearchResult, SeedCount, SourceOutcome, SourceReport, Swarm, TorrentId,
};

use crate::ArchiveOrg;
use crate::classify;
use crate::live::Checks;
use crate::observation::{Identity, Item, Observation, VideoFile, build_magnet};
use crate::rank::{self, FAKE_MBPS};
use crate::sources::{Failure, SourceMeta};
use crate::terms::{Relevance, Terms};

const MAX_TRACKERS: usize = 32;
/// An indexer's count this many times another's for the same torrent is not believed.
const INFLATED: u32 = 10;
/// The same, for an indexer that has inflated counts before.
const INFLATED_BY_DOUBTED: u32 = 2;

#[derive(Clone)]
pub(crate) struct Run {
    pub source: Arc<SourceMeta>,
    pub answer: Answer,
    pub elapsed_ms: u32,
}

#[derive(Clone)]
pub(crate) enum Answer {
    Fresh(Arc<Vec<Observation>>),
    Cached(Arc<Vec<Observation>>),
    Failed(Failure),
}

pub(crate) fn vet(terms: &Terms, rows: Vec<Observation>) -> Result<Vec<Observation>, Failure> {
    let total = rows.len();
    let kept: Vec<Observation> = rows.into_iter().filter(|o| terms.is_relevant(o.name())).collect();
    if (total - kept.len()) * 2 > total { Err(Failure::Irrelevant) } else { Ok(kept) }
}

pub(crate) type Linked = (Release, Option<String>);

pub(crate) fn assemble(
    query: &SearchQuery,
    profile: Profile,
    terms: &Terms,
    runs: &[Run],
    elapsed_ms: u32,
    checks: &Checks,
    archive_org: ArchiveOrg,
) -> Result<(SearchResult, Vec<Linked>), Error> {
    let (result, linked) = merged(query, profile, terms, runs, elapsed_ms, checks, archive_org);
    if !result.sources.iter().any(|r| r.outcome.is_ok()) {
        return Err(all_failed(result.sources));
    }
    Ok((result, linked))
}

pub(crate) fn merged(
    query: &SearchQuery,
    profile: Profile,
    terms: &Terms,
    runs: &[Run],
    elapsed_ms: u32,
    checks: &Checks,
    archive_org: ArchiveOrg,
) -> (SearchResult, Vec<Linked>) {
    let mut runs: Vec<&Run> = runs.iter().collect();
    runs.sort_by(|a, b| (a.source.authority, &a.source.name).cmp(&(b.source.authority, &b.source.name)));
    let sources: Vec<SourceReport> = runs.chunk_by(|a, b| a.source.name == b.source.name).map(report).collect();
    let sightings = runs.iter().flat_map(|run| {
        let rows: &[Observation] = match &run.answer {
            Answer::Fresh(rows) | Answer::Cached(rows) => rows,
            Answer::Failed(_) => &[],
        };
        rows.iter().map(|row| (&*run.source, row))
    });
    let mut candidates = merge(sightings, terms, checks);
    live(&mut candidates, checks);
    let (mut kept, hidden_adult) = filter(candidates, query, archive_org);
    rank::rank(&mut kept, query.sort, &profile);
    for c in kept.iter().filter(|c| !c.lawful && !c.private_trackers).take(checks.top) {
        if let ReleaseId::Torrent(id) = c.release.id {
            checks.start(id, &c.trackers);
        }
    }
    let total = u32::try_from(kept.len()).unwrap_or(u32::MAX);
    kept.truncate(query.limit.into());
    let releases = kept.iter().map(Candidate::shown).collect();
    let query = SearchQuery { profile, ..query.clone() };
    let result = SearchResult { query, releases, total, hidden_adult, sources, elapsed_ms };
    (result, kept.into_iter().map(|c| (c.release, c.private_url)).collect())
}

/// One source's report over its runs, one for each of a title's queries.
fn report(runs: &[&Run]) -> SourceReport {
    let count = |rows: &Vec<Observation>| u32::try_from(rows.len()).unwrap_or(u32::MAX);
    let outcome = |run: &Run| match &run.answer {
        Answer::Fresh(rows) => SourceOutcome::Ok { results: count(rows) },
        Answer::Cached(rows) => SourceOutcome::Cached { results: count(rows) },
        Answer::Failed(failure) => failure.outcome(),
    };
    let first = runs[0];
    let outcome = runs[1..].iter().fold(outcome(first), |sum, run| joined(sum, outcome(run)));
    let elapsed_ms = runs.iter().map(|r| r.elapsed_ms).max().unwrap_or(first.elapsed_ms);
    SourceReport { source: first.source.name.clone(), outcome, elapsed_ms }
}

/// Two runs of one source as one outcome. Their rows add up, fresh wins over cached, and an
/// answer wins over a failure. Of two failures, the first says why.
fn joined(first: SourceOutcome, then: SourceOutcome) -> SourceOutcome {
    match (first, then) {
        (SourceOutcome::Cached { results: a }, SourceOutcome::Cached { results: b }) => {
            SourceOutcome::Cached { results: a.saturating_add(b) }
        }
        (
            SourceOutcome::Ok { results: a } | SourceOutcome::Cached { results: a },
            SourceOutcome::Ok { results: b } | SourceOutcome::Cached { results: b },
        ) => SourceOutcome::Ok { results: a.saturating_add(b) },
        (failed, answered) if !failed.is_ok() && answered.is_ok() => answered,
        (first, _) => first,
    }
}

fn all_failed(sources: Vec<SourceReport>) -> Error {
    let names: Vec<&str> = sources.iter().map(|r| r.source.as_str()).collect();
    Error::new(ErrorCode::ProvidersUnavailable, format!("all sources failed ({})", names.join(", ")))
        .with_hint("check the network connection, or retry with a longer --timeout")
        .with_details(Details::Sources(sources))
}

pub(crate) struct Candidate {
    pub release: Release,
    hash: Option<InfoHash>,
    private_url: Option<String>,
    /// The trackers came from a private source and carry the user's passkey.
    private_trackers: bool,
    trackers: Vec<String>,
    /// The page link came from a private source, which may put a passkey in it.
    private_info: bool,
    pub(crate) relevance: Relevance,
    pub(crate) extra_words: u16,
    /// A trailer, a clip, or another extra, by a word the query does not hold.
    extra: bool,
    pub(crate) downloads: Option<u64>,
    pub(crate) lawful: bool,
    pub(crate) quality: Quality,
    pub(crate) resolution: Option<Resolution>,
    pub(crate) arches: Vec<Arch>,
    pub(crate) languages: Vec<Language>,
    /// Set only in a title's search, for a release of the wanted title.
    pub(crate) title: Option<TitleFit>,
    /// The video files its catalog lists, in a title's search.
    pub(crate) videos: Vec<VideoFile>,
    /// What archive.org says of it, when only archive.org lists it.
    item: Option<Item>,
}

/// How a release of the wanted title plays here. Its span is in `release.span`.
pub(crate) struct TitleFit {
    pub(crate) swarm: Swarm,
    /// Other titles share the name and this release names no year.
    pub(crate) undated: bool,
    /// Mbit/s per film or episode. `None` when the size or the runtime is unknown.
    pub(crate) mbps: Option<f64>,
    /// Words in the name beyond the title, its year, and tags, as an alternate version has.
    pub(crate) other_words: usize,
}

impl Candidate {
    fn shown(&self) -> Release {
        let mut release = self.release.clone();
        if self.private_url.is_some() {
            release.torrent_url = None;
        }
        if self.private_trackers {
            release.magnet = self.hash.map(|h| build_magnet(&h, &release.name, &[]));
        }
        if self.private_info {
            release.info_url = None;
        }
        release
    }
}

type Sighting<'a> = (&'a SourceMeta, &'a Observation);

fn merge<'a>(sightings: impl Iterator<Item = Sighting<'a>>, terms: &Terms, checks: &Checks) -> Vec<Candidate> {
    let sightings: Vec<Sighting<'a>> = sightings.collect();
    let mut aliases: HashMap<TorrentId, TorrentId> = HashMap::new();
    for (_, o) in &sightings {
        if let Identity::Hash { hash: InfoHash::Hybrid { v1, v2 }, .. } = o.identity {
            let v1 = TorrentId::from_bytes(v1);
            aliases.entry(InfoHash::V2(v2).id()).and_modify(|known| *known = (*known).min(v1)).or_insert(v1);
        }
    }
    let mut groups: HashMap<ReleaseId, Vec<Sighting<'a>>> = HashMap::new();
    for sighting in sightings {
        let id = match &sighting.1.identity {
            Identity::Hash { hash, .. } => {
                let id = hash.id();
                ReleaseId::Torrent(aliases.get(&id).copied().unwrap_or(id))
            }
            Identity::Locator { torrent_url } => {
                ReleaseId::Locator(LocatorId::from_bytes(Sha1::digest(torrent_url.as_bytes()).into()))
            }
        };
        groups.entry(id).or_default().push(sighting);
    }
    groups.into_iter().map(|(id, group)| combine(id, &group, terms, checks)).collect()
}

/// Each indexer's count, the highest it gave, most authoritative first. A count far above the
/// lowest is doubtful, and so is one only an indexer known to inflate counts gives.
fn seed_counts(id: ReleaseId, group: &[Sighting<'_>], checks: &Checks) -> Vec<SeedCount> {
    let mut counts: Vec<(u16, SeedCount)> = Vec::new();
    for (s, o) in group {
        let Some(peers) = o.peers else { continue };
        let indexer = o.origin.clone().unwrap_or_else(|| s.name.clone());
        match counts.iter_mut().find(|(_, c)| c.indexer == indexer) {
            Some((_, c)) => c.seeders = c.seeders.max(peers.seeders),
            None => counts.push((s.authority, SeedCount { indexer, seeders: peers.seeders, doubtful: false })),
        }
    }
    counts.sort_by_key(|(authority, _)| *authority);
    let mut counts: Vec<SeedCount> = counts.into_iter().map(|(_, c)| c).collect();
    let lowest = counts.iter().map(|c| c.seeders).min().unwrap_or(0).max(1);
    let alone = counts.len() == 1;
    for c in &mut counts {
        let doubted = checks.doubted(&c.indexer);
        let ratio = if doubted { INFLATED_BY_DOUBTED } else { INFLATED };
        if !alone && c.seeders > lowest.saturating_mul(ratio) {
            c.doubtful = true;
            if let ReleaseId::Torrent(id) = id {
                checks.inflated(&c.indexer, id);
            }
        }
        c.doubtful |= alone && doubted;
    }
    counts
}

/// Puts each candidate's live count in place of the indexers', once taken. When no swarm in the
/// search answered, the network is likely down, so the indexers' counts stand. A lawful catalog
/// serves its files over HTTP, so its swarm is not counted.
fn live(candidates: &mut [Candidate], checks: &Checks) {
    for c in candidates.iter_mut().filter(|c| !c.lawful) {
        if let ReleaseId::Torrent(id) = c.release.id {
            c.release.live = checks.known(id);
        }
    }
    if !candidates.iter().any(|c| c.release.live.is_some_and(|live| live != Live::Unreachable)) {
        candidates.iter_mut().for_each(|c| c.release.live = None);
    }
    for c in candidates.iter_mut() {
        match c.release.live {
            Some(Live::Trackers { seeders, leechers }) => {
                (c.release.seeders, c.release.leechers) = (Some(seeders), Some(leechers));
            }
            Some(Live::Dht { peers }) => (c.release.seeders, c.release.leechers) = (Some(peers), None),
            Some(Live::Unreachable) | None => {}
        }
    }
}

fn combine(id: ReleaseId, group: &[Sighting<'_>], terms: &Terms, checks: &Checks) -> Candidate {
    fn first<T: Ord + Clone>(group: &[Sighting<'_>], field: impl Fn(&Observation) -> Option<T>) -> Option<T> {
        group.iter().filter_map(|(s, o)| field(o).map(|v| (s.authority, v))).min().map(|(_, v)| v)
    }
    let name = group
        .iter()
        .map(|(s, o)| {
            // Indexes cut long titles and mark the cut with an ellipsis, which
            // makes the cut name longer than the whole one.
            let name = o.name();
            let whole = name.strip_suffix("...").or_else(|| name.strip_suffix('…')).map(str::trim_end);
            (std::cmp::Reverse(whole.unwrap_or(name).chars().count()), whole.is_some(), s.authority, name)
        })
        .min()
        .map(|(.., name)| name.to_string())
        .unwrap_or_default();
    let category = first(group, |o| o.category);
    let seeds = seed_counts(id, group, checks);
    let believed = |seeders: u32| seeds.iter().any(|c| c.seeders >= seeders && !c.doubtful) || seeds.len() == 1;
    let peers = group.iter().filter_map(|(_, o)| o.peers).filter(|p| believed(p.seeders)).max();
    let mut flags: BTreeSet<Flag> = group.iter().flat_map(|(_, o)| o.flags.iter().copied()).collect();
    if group.iter().any(|(_, o)| classify::is_cam(o.name(), category)) {
        flags.insert(Flag::Cam);
    }
    if group.iter().any(|(_, o)| classify::is_adult(o.name())) {
        flags.insert(Flag::Adult);
    }
    let mut authorities: Vec<(u16, &str)> = group.iter().map(|(s, _)| (s.authority, s.name.as_str())).collect();
    authorities.sort();
    authorities.dedup();
    let any_public = group.iter().any(|(s, _)| s.public);
    let trackers: BTreeSet<&String> =
        group.iter().filter(|(s, _)| s.public || !any_public).flat_map(|(_, o)| &o.trackers).collect();
    let trackers: Vec<String> = trackers.into_iter().take(MAX_TRACKERS).cloned().collect();
    let hash = combined_hash(group);
    let link =
        group.iter().filter_map(|(s, o)| o.torrent_url().map(|url| (s.authority, !s.public, url, &s.name))).min();
    let info = group.iter().filter_map(|(s, o)| o.info_url.as_deref().map(|url| (s.authority, !s.public, url))).min();
    let relevance = group.iter().map(|(_, o)| terms.relevance(o.name())).max().unwrap_or(terms.relevance(""));
    let extra_words = terms.extra_words(&name);
    let quality = Quality::parse(&name);
    let size = first(group, |o| o.size);
    let extra = classify::is_extra(&name, terms);
    let resolution = quality.resolution.filter(|r| !extra && !rank::is_too_small(size, *r));
    let arches = Arch::named_in(&name);
    let languages = Language::named_in(&name, terms.words());
    Candidate {
        hash,
        private_url: link.filter(|(_, private, ..)| *private).map(|(.., source)| source.clone()),
        private_trackers: !any_public && !trackers.is_empty(),
        trackers: trackers.clone(),
        private_info: info.is_some_and(|(_, private, _)| private),
        release: Release {
            id,
            magnet: hash.map(|h| build_magnet(&h, &name, &trackers)),
            name,
            size,
            seeders: peers.map(|p| p.seeders),
            leechers: peers.and_then(|p| p.leechers),
            published: first(group, |o| o.published),
            category,
            flags,
            sources: authorities.into_iter().map(|(_, name)| name.to_string()).collect(),
            torrent_url: link.map(|(_, _, url, _)| url.to_string()),
            info_url: info.map(|(.., url)| url.to_string()),
            span: None,
            swarm: None,
            failed: None,
            seeds,
            live: None,
            mismatch: None,
            demoted: None,
        },
        relevance,
        extra_words,
        extra,
        downloads: group.iter().filter_map(|(_, o)| o.downloads).max(),
        lawful: group.iter().any(|(s, _)| s.lawful),
        quality,
        resolution,
        arches,
        languages,
        title: None,
        videos: group.iter().map(|(_, o)| &o.videos).find(|videos| !videos.is_empty()).cloned().unwrap_or_default(),
        item: match group {
            [(_, only)] => only.item.clone(),
            _ => None,
        },
    }
}

fn combined_hash(group: &[Sighting<'_>]) -> Option<InfoHash> {
    let hashes = group.iter().filter_map(|(_, o)| match &o.identity {
        Identity::Hash { hash, .. } => Some(*hash),
        Identity::Locator { .. } => None,
    });
    let (v1, v2) = hashes.fold((None, None), |(v1, v2), h| (v1.max(h.v1()), v2.max(h.v2())));
    match (v1, v2) {
        (Some(v1), Some(v2)) => Some(InfoHash::Hybrid { v1, v2 }),
        (Some(v1), None) => Some(InfoHash::V1(v1)),
        (None, Some(v2)) => Some(InfoHash::V2(v2)),
        (None, None) => None,
    }
}

fn filter(candidates: Vec<Candidate>, q: &SearchQuery, archive_org: ArchiveOrg) -> (Vec<Candidate>, u32) {
    let mut hidden_adult = 0;
    let kept = candidates
        .into_iter()
        .filter(|c| {
            let r = &c.release;
            q.category.is_none_or(|want| r.category == Some(want))
                && q.min_seeds.is_none_or(|min| r.seeders.is_some_and(|s| s >= min))
                && q.max_size.is_none_or(|max| r.size.is_some_and(|s| s <= max))
        })
        .filter_map(|c| match &q.wanted {
            Some(wanted) => fitted(c, wanted, archive_org),
            None => Some(c),
        })
        .filter(|c| {
            let hide = !q.adult && c.release.flags.contains(&Flag::Adult);
            hidden_adult += u32::from(hide);
            !hide
        })
        .collect();
    (kept, hidden_adult)
}

/// The candidate as a release of the wanted title, or `None` when it is another title or an
/// extra such as its trailer, when its swarm is known to be dead, when its bitrate says it is a
/// fake, or when it is an archive.org item `archive_org` leaves out.
fn fitted(mut c: Candidate, wanted: &Wanted, archive_org: ArchiveOrg) -> Option<Candidate> {
    if c.extra {
        return None;
    }
    let reading = wanted.fit(&c.release.name)?;
    if let Some(item) = &c.item {
        let public = c.release.flags.contains(&Flag::PublicDomain);
        if !public && archive_org == ArchiveOrg::Off {
            return None;
        }
        c.release.demoted = archived(&c.release.name, item, &c.videos, reading.year, wanted)
            .map(|why| Demoted { why: format!("archive.org: {why}"), rejected: true })
            .or_else(|| {
                let why = "archive.org: not in the public domain, so it ranks after the torrents".to_string();
                (!public && archive_org == ArchiveOrg::Last).then_some(Demoted { why, rejected: false })
            });
    }
    let doubted = !c.release.seeds.is_empty() && c.release.seeds.iter().all(|s| s.doubtful);
    let swarm = match c.release.live {
        Some(Live::Unreachable) => rank::swarm(c.release.seeders, c.lawful)?.max(Swarm::Weak),
        Some(_) => rank::swarm(c.release.seeders, c.lawful).unwrap_or(Swarm::Unknown),
        None if doubted => rank::swarm(c.release.seeders, c.lawful)?.max(Swarm::Fair),
        None => rank::swarm(c.release.seeders, c.lawful)?,
    };
    let bitrate = rank::bitrate(c.release.size, reading.span, wanted);
    if bitrate.is_some_and(|mbps| mbps < FAKE_MBPS) {
        return None;
    }
    c.release.span = Some(reading.span);
    c.release.swarm = Some(swarm);
    c.title = Some(TitleFit {
        swarm,
        undated: wanted.namesakes == Namesakes::Leading && reading.year.is_none(),
        mbps: bitrate,
        other_words: wanted.other_words(&c.release.name),
    });
    Some(c)
}

/// Words in an archive.org item's name that say it is about the title, not the title.
const ABOUT: [&[&str]; 9] = [
    &["interview"],
    &["interviews"],
    &["podcast"],
    &["review"],
    &["reaction"],
    &["trailer"],
    &["behind", "the", "scenes"],
    &["soundtrack"],
    &["commentary"],
];
/// The share of the title's runtime an item's main video must run.
const RUNTIME_SHARE: f64 = 0.8;

/// Why an archive.org item named `name` is likely not the wanted title: words that say it is about
/// it, a podcast, audio or texts collection, no video in its list of files, a main video far
/// shorter than the title, or a year not the title's. `year` is the one its name gives.
fn archived(name: &str, item: &Item, videos: &[VideoFile], year: Option<u16>, wanted: &Wanted) -> Option<String> {
    let words = torrential_core::name::tags(name);
    if let Some(about) = ABOUT.iter().find(|about| words.windows(about.len()).any(|w| w == **about)) {
        return Some(format!("its name says {}", about.join(" ")));
    }
    let filed = |kind: &str| item.collections.iter().find(|c| c.to_ascii_lowercase().contains(kind));
    if let Some(collection) = ["podcast", "audio", "texts"].into_iter().find_map(filed) {
        return Some(format!("filed under {collection}"));
    }
    if item.listed && videos.is_empty() {
        return Some("it holds no video file".into());
    }
    let main = videos.iter().max_by_key(|video| video.size).and_then(|video| video.length);
    if let (Some(length), Some(runtime)) = (main, wanted.runtime)
        && length.as_secs_f64() < runtime.as_secs_f64() * RUNTIME_SHARE
    {
        let minutes = |d: std::time::Duration| (d.as_secs_f64() / 60.0).round();
        return Some(format!("{} min, expected {}", minutes(length), minutes(runtime)));
    }
    match (year.or(item.year), wanted.year) {
        (Some(year), Some(expected)) if year.abs_diff(expected) > 1 => {
            Some(format!("from {year}, expected {expected}"))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests;
