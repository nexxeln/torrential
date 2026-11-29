//! What the title commands print: films and series, one title, its sources, and the steps of a
//! title play.

use std::time::Duration;

use torrential_core::protocol::{TitlePage, TitleSources};
use torrential_core::text::sanitize;
use torrential_core::title::title_name;
use torrential_core::{AttemptEvent, Check, Kind, Live, Release, TitleCard, Watched};

use crate::client::rows::{ranked_for, release_ids, release_row, short_ids, short_ref};
use crate::output::format::{self, NONE, UNKNOWN, source_outcome};
use crate::output::theme::Token;
use crate::output::{Body, Cell, Doc};

fn rating(rating: Option<f32>) -> String {
    rating.map_or_else(|| UNKNOWN.to_string(), |r| format!("{r:.1}"))
}

/// The torrent search for `words`, such as a title's name and year.
pub fn search_for(words: &str) -> String {
    let words: Vec<String> = words
        .split(|c: char| c.is_whitespace() || c == '(' || c == ')')
        .filter(|w| !w.is_empty())
        .map(|w| format::shell_word(&sanitize(w)))
        .collect();
    format!("torrential search {}", words.join(" "))
}

/// Films and series named like `words`, as `torrential titles` lists them.
pub fn titles(titles: &[TitleCard], words: &str) -> Doc {
    // IMDb's suggestions carry no ratings, so a list made only of them has no rating column.
    let rated = titles.iter().any(|t| t.rating.is_some());
    let rows = titles
        .iter()
        .map(|t| {
            let year = t.year.map_or_else(|| UNKNOWN.to_string(), |y| y.to_string());
            let mut row = vec![Cell::styled(t.id.as_str(), Token::Accent), Cell::new(t.kind.word()), Cell::new(year)];
            row.extend(rated.then(|| Cell::new(rating(t.rating))));
            row.push(Cell::new(&t.name));
            row
        })
        .collect();
    let (summary, next) = match titles.first() {
        Some(first) => (format::count(titles.len(), "title"), format!("torrential title {}", first.id)),
        None => ("no film or series has that name".to_string(), search_for(words)),
    };
    let header = match rated {
        true => vec!["ID", "KIND", "YEAR", "RATING", "NAME"],
        false => vec!["ID", "KIND", "YEAR", "NAME"],
    };
    Doc { body: Body::Table { header, rows }, summary: vec![summary], next: Some(next) }
}

/// One film as fields, or one series as its episodes, with where the person stopped.
pub fn title(page: &TitlePage) -> Doc {
    let card = &page.details.card;
    let next = match &page.next {
        Some(next) => format!("torrential play {}", next.video),
        None => format!("torrential play {}", card.id),
    };
    let body = match card.kind {
        Kind::Film => film(page),
        Kind::Series => episodes(page),
    };
    let mut summary = Vec::new();
    if card.kind == Kind::Series {
        summary.push(about(page).join(" · "));
        summary.extend(page.details.synopsis.as_ref().map(|s| sanitize(s)));
        if !page.details.cast.is_empty() {
            summary.push(format!("cast: {}", page.details.cast.join(", ")));
        }
        if !page.downloads.is_empty() {
            summary.push(format!("downloads: {}", downloads(page)));
        }
        summary.push(up_next(page));
    }
    Doc { body, summary, next: Some(next) }
}

fn about(page: &TitlePage) -> Vec<String> {
    let details = &page.details;
    let mut about =
        vec![format!("{} {}", details.card.id, title_name(&details.card, None)), details.card.kind.word().into()];
    if let Some(r) = details.card.rating {
        about.push(format!("rated {}", rating(Some(r))));
    }
    if !details.genres.is_empty() {
        about.push(details.genres.join(", "));
    }
    if let Some(minutes) = details.runtime_min {
        about.push(format!("{minutes} min"));
    }
    about
}

fn film(page: &TitlePage) -> Body {
    let details = &page.details;
    let title = vec![Cell::styled(details.card.id.as_str(), Token::Accent), Cell::new(title_name(&details.card, None))];
    let mut fields = vec![("kind", Cell::new("film")), ("rating", Cell::new(rating(details.card.rating)))];
    if let Some(minutes) = details.runtime_min {
        fields.push(("runtime", Cell::new(format!("{minutes} min"))));
    }
    if !details.genres.is_empty() {
        fields.push(("genres", Cell::new(details.genres.join(", "))));
    }
    if !details.cast.is_empty() {
        fields.push(("cast", Cell::new(details.cast.join(", "))));
    }
    if let Some(watched) = page.watched.iter().find(|w| w.video.episode.is_none()) {
        fields.push(("watched", Cell::new(stopped(watched))));
    }
    if !page.downloads.is_empty() {
        fields.push(("downloads", Cell::new(downloads(page))));
    }
    if let Some(synopsis) = &details.synopsis {
        fields.push(("about", Cell::new(synopsis)));
    }
    Body::Fields { title, fields }
}

fn episodes(page: &TitlePage) -> Body {
    let rows = page
        .details
        .seasons
        .iter()
        .flat_map(|season| &season.episodes)
        .map(|info| {
            let watched = page.watched.iter().find(|w| w.video.episode == Some(info.episode));
            vec![
                Cell::styled(info.episode.to_string(), Token::Accent),
                Cell::new(info.aired.map_or_else(|| UNKNOWN.to_string(), |t| format::timestamp(t)[..10].to_string())),
                match watched {
                    Some(w) if w.finished() => Cell::styled("finished", Token::Mint),
                    Some(w) => Cell::new(clock(w.position)),
                    None => Cell::styled(NONE, Token::Muted),
                },
                Cell::new(info.name.as_deref().unwrap_or(UNKNOWN)),
            ]
        })
        .collect();
    Body::Table { header: vec!["EPISODE", "AIRED", "WATCHED", "NAME"], rows }
}

/// The line before a player starts partway into a video.
pub fn resuming(at: Duration) -> String {
    format!("Resuming at {}", format::clock(at))
}

/// A stored time as a clock. A value no clock can show reads as unknown.
fn clock(seconds: f64) -> String {
    Duration::try_from_secs_f64(seconds).map_or_else(|_| UNKNOWN.to_string(), format::clock)
}

fn stopped(watched: &Watched) -> String {
    match watched.duration {
        _ if watched.finished() => "finished".to_string(),
        Some(duration) => format!("stopped at {} of {}", clock(watched.position), clock(duration)),
        None => format!("stopped at {}", clock(watched.position)),
    }
}

fn downloads(page: &TitlePage) -> String {
    let ids = short_ids(&page.downloads.iter().map(|j| j.id).collect::<Vec<_>>());
    page.downloads.iter().zip(ids).map(|(job, id)| format!("{id} {}", job.status.name())).collect::<Vec<_>>().join(", ")
}

fn up_next(page: &TitlePage) -> String {
    let Some(next) = &page.next else { return "caught up, so play starts from the first episode".to_string() };
    let Some(episode) = next.video.episode else { return String::new() };
    let info = page.details.seasons.iter().flat_map(|s| &s.episodes).find(|info| info.episode == episode);
    let mut line = format!("up next: {episode}");
    if let Some(name) = info.and_then(|info| info.name.as_deref()) {
        line.push(' ');
        line.push_str(name);
    }
    if let Some(at) = next.resume_at {
        line.push_str(&format!(", from {}", clock(at)));
    }
    line
}

/// A film's or an episode's sources, in the order a play tries them.
pub fn sources(sources: &TitleSources, now: i64) -> Doc {
    let result = &sources.result;
    let ids = release_ids(&result.releases);
    let episode = sources.video.episode.is_some();
    let rows = result
        .releases
        .iter()
        .zip(&ids)
        .map(|(r, id)| {
            let mut row = release_row(r, id, true, now);
            row[1] = Cell::new(seeds(r));
            if episode {
                let span = r.span.map_or_else(|| NONE.to_string(), |span| span.to_string());
                row.insert(row.len() - 1, Cell::new(span));
            }
            row
        })
        .collect();
    let mut header = vec!["ID", "SEEDS", "SIZE", "QUALITY", "AGE", "SOURCE", "FLAGS", "NAME"];
    if episode {
        header.insert(header.len() - 1, "HOLDS");
    }
    let name = title_name(&sources.title, sources.video.episode);
    let found = match result.releases.len() {
        0 => format!("no source of {name} was found"),
        n => format!("{} of {name}, in the order play tries them", format::count(n, "source")),
    };
    let mut summary = vec![format!("{found} · {}", format::seconds_tenths(result.elapsed_ms))];
    let failed: Vec<String> = result
        .sources
        .iter()
        .filter(|s| !s.outcome.is_ok())
        .map(|s| format!("{}: {}", s.source, source_outcome(&s.outcome)))
        .collect();
    if !failed.is_empty() {
        summary.push(failed.join(" · "));
    }
    for (release, id) in result.releases.iter().zip(&ids) {
        if let Some(counts) = counted(release) {
            summary.push(format!("{id} seeds: {counts}"));
        }
        if let Some(demoted) = &release.demoted {
            let how = if demoted.rejected { "ranks last and plays only by its ID" } else { "ranks last" };
            summary.push(format!("{id} {how}: {}", sanitize(&demoted.why)));
        }
        if let Some(why) = &release.mismatch {
            summary.push(format!("{id} ranks lower, as its files do not match its listing: {why}"));
        }
        if let Some(why) = &release.failed {
            summary.push(format!("{id} failed lately, so play tries it last: {why}"));
        }
    }
    summary.push(format!("ranked for {}", ranked_for(&result.query.profile)));
    let next = if result.releases.is_empty() {
        search_for(&name)
    } else {
        summary.push(format!("to play only one: torrential play {} --source <ID>", sources.video));
        format!("torrential play {}", sources.video)
    };
    Doc { body: Body::Table { header, rows }, summary, next: Some(next) }
}

/// A release's seeders: `12 live` when its swarm was counted just now, else `1105?`, as an
/// indexer reported it.
fn seeds(release: &Release) -> String {
    match (release.live.and_then(Live::seeders), release.seeders) {
        (Some(live), _) => format!("{live} live"),
        (None, Some(reported)) => format!("{reported}{UNKNOWN}"),
        (None, None) => UNKNOWN.to_string(),
    }
}

/// Where a release's seed counts come from, when more than one says or one is in doubt.
fn counted(release: &Release) -> Option<String> {
    let live = match release.live {
        Some(Live::Trackers { seeders, .. }) => Some(format!("{seeders} live from its trackers")),
        Some(Live::Dht { peers }) => Some(format!("{peers} peers live on the DHT")),
        Some(Live::Unreachable) => Some("no tracker or DHT answered just now".to_string()),
        None => None,
    };
    let reported = release.seeds.iter().map(|count| {
        let doubt = if count.doubtful { ", doubted" } else { "" };
        format!("{} by {}{doubt}", count.seeders, sanitize(&count.indexer))
    });
    let all: Vec<String> = live.into_iter().chain(reported).collect();
    (all.len() > 1 || release.seeds.iter().any(|count| count.doubtful)).then(|| all.join(", "))
}

/// A title play's step as a line, or `None` for a step a person need not see. `started` names
/// what happens to the source that starts, such as `Playing`.
pub fn step(step: &AttemptEvent, started: &str) -> Option<String> {
    match step {
        AttemptEvent::Resolved { video, title, .. } => {
            Some(format!("Finding sources of {}", title_name(title, video.episode)))
        }
        AttemptEvent::Searched { found, .. } => Some(format!("Found {}", format::count(*found as usize, "source"))),
        AttemptEvent::Trying { rank, of, release } => Some(format!("Trying {rank} of {of}: {}", described(release))),
        AttemptEvent::Skipped { release, reason } => {
            Some(format!("Skipped {}: {reason}", short_ref(&release.to_ref())))
        }
        AttemptEvent::Playing { release, .. } => Some(format!("{started} {}", described(release))),
        AttemptEvent::Check { .. } | AttemptEvent::Failed { .. } => None,
    }
}

/// What a title play waits for while it checks a source.
pub fn check(check: Check) -> &'static str {
    match check {
        Check::FileList => "Waiting for its file list",
        Check::Start => "Starting the download",
        Check::FirstBytes => "Waiting for the first bytes of the video",
    }
}

fn described(release: &Release) -> String {
    let mut parts = vec![format!("{} {}", short_ref(&release.id.to_ref()), sanitize(&release.name))];
    let quality = release.quality().to_string();
    if !quality.is_empty() {
        parts.push(quality);
    }
    parts.push(format::size(release.size));
    parts.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeds_say_whether_they_are_live_and_which_indexer_gave_each() {
        let release = |extra: serde_json::Value| -> Release {
            let mut json = serde_json::json!({
                "id": "37db31ee991d224c2a03f14d9b61e8d6763490f2",
                "name": "Avengers Endgame.2019.1080p.HDRip.X264.AC3-EVO",
                "flags": [],
                "sources": ["knaben", "apibay"],
                "seeders": 1,
                "seeds": [
                    { "indexer": "kickasstorrents", "seeders": 1105, "doubtful": true },
                    { "indexer": "apibay", "seeders": 1 },
                ],
            });
            json.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            serde_json::from_value(json).unwrap()
        };
        let reported = release(serde_json::json!({}));
        assert_eq!(seeds(&reported), "1?");
        assert_eq!(counted(&reported).as_deref(), Some("1105 by kickasstorrents, doubted, 1 by apibay"));
        let live = release(serde_json::json!({ "live": { "from": "trackers", "seeders": 1, "leechers": 0 } }));
        assert_eq!(seeds(&live), "1 live");
        assert_eq!(
            counted(&live).as_deref(),
            Some("1 live from its trackers, 1105 by kickasstorrents, doubted, 1 by apibay")
        );
        let alone = release(serde_json::json!({ "seeds": [{ "indexer": "apibay", "seeders": 13 }] }));
        assert_eq!(counted(&alone), None, "one count, not in doubt, needs no line");
    }

    #[test]
    fn where_a_video_stopped_reads_as_a_clock_and_a_stored_time_no_clock_can_show_as_unknown() {
        let at = |position: f64, duration: Option<f64>| {
            stopped(&Watched { video: "tt0063350".parse().unwrap(), position, duration, release: None, at: 0 })
        };
        assert_eq!(at(1834.2, Some(5760.0)), "stopped at 30:34 of 1:36:00");
        assert_eq!(at(5750.0, Some(5760.0)), "finished");
        assert_eq!(at(59.9, None), "stopped at 0:59");
        for unshowable in [1e30, f64::INFINITY, f64::NAN, -5.0] {
            assert_eq!(at(unshowable, None), "stopped at ?", "{unshowable}");
        }
        for unshowable in [1e30, f64::NAN, -5.0] {
            assert_eq!(at(60.0, Some(unshowable)), "stopped at 1:00 of ?", "{unshowable}");
        }
        assert_eq!(at(60.0, Some(f64::INFINITY)), "finished");
    }
}
