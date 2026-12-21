use std::time::Duration;

use torrential_core::Plays;
use torrential_core::catalog::Episode;
use torrential_core::filetype::{FileType, Kind};
use torrential_core::job::TorrentFile;
use torrential_core::title;

/// Folders that hold the subtitles for every video in the torrent.
const SUBTITLE_FOLDERS: [&str; 4] = ["sub", "subs", "subtitle", "subtitles"];

/// Plan for this share of the current rate, since a rate measured over a few seconds swings as peers come and go.
const MARGIN: f64 = 0.9;

/// Video on disk before playback starts.
const HEAD_BUFFER: Duration = Duration::from_secs(10);

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Playable {
    pub video: u32,
    /// Ordered by path.
    pub subtitles: Vec<u32>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Start {
    Now,
    /// Whole seconds, rounded up.
    Wait(Duration),
    /// Bytes are missing and no peer is sending any.
    Stalled,
}

/// The video a play in `plays` opens, as [`Plays::preferred`] chooses among the videos that are
/// not samples, plus the subtitle files that belong with it.
pub fn pick(files: &[TorrentFile], plays: Plays) -> Option<Playable> {
    let videos: Vec<&TorrentFile> = files.iter().filter(|f| kind(&f.path) == Some(Kind::Video)).collect();
    let features: Vec<&TorrentFile> = videos.iter().copied().filter(|f| !is_sample(&f.path)).collect();
    let candidates = if features.is_empty() { &videos } else { &features };
    let video = *plays.preferred(candidates, |f| f.size, |f| &f.path)?;
    let subtitles = subtitles(files, video, features.len());
    Some(Playable { video: video.index, subtitles: subtitles.into_iter().map(|f| f.index).collect() })
}

/// The file a person chose to watch, plus the subtitle files that belong with it. When some of
/// them carry the video's name, as each episode's do in a season, only those belong.
pub fn around(files: &[TorrentFile], video: u32) -> Option<Playable> {
    let video = files.iter().find(|f| f.index == video)?;
    let features = files.iter().filter(|f| kind(&f.path) == Some(Kind::Video) && !is_sample(&f.path)).count();
    let mut subtitles = subtitles(files, video, features);
    let name = video.path.rsplit('/').next().unwrap_or(&video.path);
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem).to_lowercase();
    if subtitles.iter().any(|f| f.path.to_lowercase().contains(&stem)) {
        subtitles.retain(|f| f.path.to_lowercase().contains(&stem));
    }
    Some(Playable { video: video.index, subtitles: subtitles.into_iter().map(|f| f.index).collect() })
}

/// The file of `episode` in a pack, plus the subtitle files that belong with it: the largest
/// video, not a sample, whose own name, folder, or torrent reads as that episode. A file of
/// several episodes, as `S01E01E02`, is only its first, since the second starts partway in.
pub fn episode(files: &[TorrentFile], torrent: &str, episode: Episode) -> Option<Playable> {
    let video = files
        .iter()
        .filter(|f| kind(&f.path) == Some(Kind::Video) && !is_sample(&f.path))
        .filter(|f| title::episode(&f.path, torrent) == Some(episode))
        .max_by_key(|f| f.size)?;
    around(files, video.index)
}

/// The file of `episode` in a pack whose files count episodes from the series' first on, where
/// `number` is the episode's: `[Group] Title - 29.mkv` for the fifth episode of a second season
/// that follows a first of 24. A file counts so when its own name gives that number and no
/// season, and the nearest folder that names a season, or else the torrent, names the episode's.
/// So `Show.S02E29.mkv`, `S02E29.mkv`, a file under `S03` or `S01`, and an extra that has no
/// number of its own are never taken for it.
pub fn counted(files: &[TorrentFile], torrent: &str, episode: Episode, number: u32) -> Option<Playable> {
    let counts = |path: &str| {
        let mut folders: Vec<&str> = path.split('/').collect();
        let name = folders.pop().unwrap_or(path);
        let around = folders.iter().rev().chain([&torrent]).find_map(|name| title::seasons_in(name));
        title::counted_in(name) == Some(number)
            && around.is_none_or(|(first, last)| (first..=last).contains(&episode.season))
    };
    let video = files
        .iter()
        .filter(|f| kind(&f.path) == Some(Kind::Video) && !is_sample(&f.path))
        .filter(|f| counts(&f.path))
        .max_by_key(|f| f.size)?;
    around(files, video.index)
}

/// The subtitle files that belong with `video`, ordered by path, in a torrent with `features` videos.
fn subtitles<'a>(files: &'a [TorrentFile], video: &TorrentFile, features: usize) -> Vec<&'a TorrentFile> {
    let home = folder(&video.path);
    let mut subtitles: Vec<&TorrentFile> = files
        .iter()
        .filter(|f| kind(&f.path) == Some(Kind::Subtitle))
        .filter(|f| features <= 1 || folder(&f.path) == home || in_subtitle_folder(&f.path))
        .collect();
    subtitles.sort_by(|a, b| a.path.cmp(&b.path));
    subtitles
}

/// When playback can start so it never catches up with the download.
pub fn start(size: u64, runtime: Duration, have: u64, rate: u64) -> Start {
    match (size.saturating_sub(have), rate) {
        (0, _) => Start::Now,
        (_, 0) => Start::Stalled,
        (missing, rate) => {
            let rate = rate as f64 * MARGIN;
            let head = (size as f64 * HEAD_BUFFER.as_secs_f64() / runtime.as_secs_f64()).min(size as f64);
            let wait = (missing as f64 / rate - runtime.as_secs_f64()).max((head - have as f64) / rate);
            if wait > 0.0 { Start::Wait(Duration::from_secs(wait.ceil() as u64)) } else { Start::Now }
        }
    }
}

fn kind(path: &str) -> Option<Kind> {
    FileType::of(path)?.kind
}

/// Whether the file at `path` is a sample clip, by its own name or a folder's.
pub fn is_sample(path: &str) -> bool {
    path.split('/').any(|part| part.to_ascii_lowercase().starts_with("sample"))
}

fn folder(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(folder, _)| folder)
}

fn in_subtitle_folder(path: &str) -> bool {
    folder(path).split('/').any(|part| SUBTITLE_FOLDERS.contains(&part.to_ascii_lowercase().as_str()))
}

#[cfg(test)]
mod tests {
    use torrential_core::{Container, Opens};

    use super::*;

    fn picked<'a>(listing: &[(&'a str, u64)]) -> Option<(&'a str, Vec<&'a str>)> {
        let files: Vec<TorrentFile> = (0..)
            .zip(listing)
            .map(|(index, &(path, size))| TorrentFile {
                index,
                path: path.into(),
                size,
                selected: true,
                verified: 0,
                risk: None,
            })
            .collect();
        let playable = pick(&files, Plays::ANY)?;
        let path = |index: u32| listing[index as usize].0;
        Some((path(playable.video), playable.subtitles.into_iter().map(path).collect()))
    }

    #[test]
    fn picks_the_feature_and_its_subtitles() {
        let movie = [
            ("Movie.2024.1080p.mkv", 4_000_000_000),
            ("Sample/movie.2024.sample.mkv", 30_000_000),
            ("Subs/3_French.srt", 82_000),
            ("Subs/2_English.srt", 80_000),
            ("Forced/English.srt", 2_000),
            ("Movie.2024.1080p.nfo", 4_000),
        ];
        let season = [
            ("Show.S01E01.mkv", 1_000_000_000),
            ("Show.S01E02.mkv", 2_000_000_000),
            ("Show.S01E01.en.srt", 40_000),
            ("Show.S01E02.en.srt", 40_000),
            ("Show.S01E02.de.VTT", 40_000),
            ("Extras/Making Of.mkv", 500_000_000),
            ("Extras/Making Of.srt", 10_000),
            ("SUBTITLES/Show.S01E02.fr.ass", 50_000),
        ];
        let read = [
            picked(&movie),
            picked(&season),
            picked(&[("Sample.mkv", 900_000_000), ("Feature.MP4", 700_000_000)]),
            picked(&[("sample-clip.mkv", 19_000_000), ("notes.txt", 1_000)]),
            picked(&[("Film/Film.mp4", 700_000_000), ("Extras/Commentary.srt", 60_000), ("Film/Film.idx", 9_000)]),
            picked(&[("ubuntu-24.04.iso", 6_000_000_000), ("readme.srt", 1_000)]),
            picked(&[]),
        ];
        assert_eq!(
            read,
            [
                Some(("Movie.2024.1080p.mkv", vec!["Forced/English.srt", "Subs/2_English.srt", "Subs/3_French.srt"])),
                Some((
                    "Show.S01E02.mkv",
                    vec![
                        "SUBTITLES/Show.S01E02.fr.ass",
                        "Show.S01E01.en.srt",
                        "Show.S01E02.de.VTT",
                        "Show.S01E02.en.srt",
                    ]
                )),
                Some(("Feature.MP4", vec![])),
                Some(("sample-clip.mkv", vec![])),
                Some(("Film/Film.mp4", vec!["Extras/Commentary.srt"])),
                None,
                None,
            ]
        );
    }

    #[test]
    fn a_player_takes_the_file_it_opens_as_it_is_when_it_is_nearly_as_large() {
        let night = [
            ("Night/Night.gif", 392_050),
            ("Night/Night.mov", 286_303_405),
            ("Night/Night.ogv", 469_976_138),
            ("Night/Night_512kb.mp4", 416_743_288),
        ];
        let files: Vec<TorrentFile> = (0..)
            .zip(night)
            .map(|(index, (path, size))| TorrentFile {
                index,
                path: path.into(),
                size,
                selected: true,
                verified: 0,
                risk: None,
            })
            .collect();
        let picked = |plays: Plays| pick(&files, plays).map(|p| night[p.video as usize].0);
        let tv =
            |containers: &[Container]| Plays { opens: Opens::Only(containers.iter().copied().collect()), ..Plays::ANY };
        assert_eq!(picked(Plays::ANY), Some("Night/Night.ogv"), "a player that opens any file takes the largest");
        assert_eq!(picked(Plays::BROWSER), Some("Night/Night_512kb.mp4"), "a browser takes the MP4, 89% of the Ogg");
        assert_eq!(picked(tv(&[Container::Mov])), Some("Night/Night.ogv"), "the MOV is 61% of the Ogg");
    }

    #[test]
    fn a_chosen_episode_takes_the_subtitles_that_carry_its_name() {
        let listing = [
            ("Show.S01E01.mkv", 1_000_000_000),
            ("Show.S01E02.mkv", 2_000_000_000),
            ("Show.S01E01.en.srt", 40_000),
            ("Show.S01E02.en.srt", 40_000),
            ("Subs/Show.S01E01/2_English.srt", 40_000),
            ("Extras/Making Of.mkv", 500_000_000),
            ("Extras/Making Of.srt", 10_000),
            ("Bonus/Clip.mkv", 100_000_000),
            ("Bonus/English.srt", 10_000),
        ];
        let files: Vec<TorrentFile> = (0..)
            .zip(listing)
            .map(|(index, (path, size))| TorrentFile {
                index,
                path: path.into(),
                size,
                selected: false,
                verified: 0,
                risk: None,
            })
            .collect();
        let chosen = |video| around(&files, video).map(|playable| (playable.video, playable.subtitles));
        assert_eq!(chosen(0), Some((0, vec![2, 4])));
        assert_eq!(chosen(1), Some((1, vec![3])));
        assert_eq!(chosen(5), Some((5, vec![6])));
        // No subtitle carries this name, so every one in its folder or a subtitle folder belongs.
        assert_eq!(chosen(7), Some((7, vec![8, 4])));
        assert_eq!(chosen(9), None);
    }

    fn listed(listing: &[(&str, u64)]) -> Vec<TorrentFile> {
        (0..)
            .zip(listing)
            .map(|(index, &(path, size))| TorrentFile {
                index,
                path: path.into(),
                size,
                selected: false,
                verified: 0,
                risk: None,
            })
            .collect()
    }

    #[test]
    fn an_episode_is_the_file_in_the_pack_that_holds_it() {
        let season = listed(&[
            ("Show.S01E01.mkv", 1_000_000_000),
            ("Show.S01E02.mkv", 2_000_000_000),
            ("Show.S01E01.en.srt", 40_000),
            ("Show.S01E02.en.srt", 40_000),
            ("Subs/Show.S01E01/2_English.srt", 40_000),
            ("Sample/Show.S01E03.sample.mkv", 30_000_000),
            ("Show.S01E04E05.mkv", 2_500_000_000),
            ("Extras/Making Of.mkv", 500_000_000),
        ]);
        let found = |files: &[TorrentFile], torrent: &str, season: u32, number: u32| {
            episode(files, torrent, Episode { season, episode: number }).map(|p| (p.video, p.subtitles))
        };
        let pack = "Show.S01.1080p.WEB-DL.x265";
        assert_eq!(found(&season, pack, 1, 1), Some((0, vec![2, 4])));
        assert_eq!(found(&season, pack, 1, 2), Some((1, vec![3])));
        assert_eq!(found(&season, pack, 1, 3), None, "only a sample holds it");
        assert_eq!(found(&season, pack, 1, 4), Some((6, vec![2, 3, 4])));
        assert_eq!(found(&season, pack, 2, 1), None);

        let series = listed(&[
            ("Show Name/Season 1/01 - Pilot.mkv", 900_000_000),
            ("Show Name/Season 2/01 - Return.mkv", 1_100_000_000),
            ("Show Name/Season 2/01 - Return.srt", 50_000),
        ]);
        assert_eq!(found(&series, "Show Name Complete", 2, 1), Some((1, vec![2])));
        assert_eq!(found(&series, "Show Name Complete", 1, 1), Some((0, vec![])));
        let single = listed(&[("bb305.mkv", 700_000_000), ("bb305.srt", 30_000)]);
        assert_eq!(found(&single, "Breaking.Bad.S03E05.720p.HDTV.x264-IMMERSE", 3, 5), Some((0, vec![1])));
    }

    #[test]
    fn a_pack_that_counts_from_the_first_episode_holds_a_later_seasons() {
        let files = listed(&[
            ("[Group] Show - 24 [1080p].mkv", 900_000_000),
            ("[Group] Show - 29 [1080p].mkv", 900_000_000),
            ("[Group] Show - 05 [1080p].mkv", 900_000_000),
        ]);
        let wanted = Episode { season: 2, episode: 5 };
        assert_eq!(episode(&files, "[Group] Show (01-47) [1080p] [Batch]", wanted), None);
        let batch = "[Group] Show (01-47) [1080p] [Batch]";
        assert_eq!(counted(&files, batch, wanted, 29).map(|p| p.video), Some(1));
        assert_eq!(counted(&files, batch, wanted, 50), None);
        let seasoned = listed(&[("Show.S02E29.mkv", 900_000_000), ("Show.S02E04.mkv", 900_000_000)]);
        assert_eq!(counted(&seasoned, "Show", wanted, 29), None, "a file that names its season counts within it");
        let foldered = listed(&[("S03/[Group] Show - 29.mkv", 900_000_000), ("Show S02/29.mkv", 900_000_000)]);
        assert_eq!(counted(&foldered, "Show", wanted, 29).map(|p| p.video), Some(1), "a folder's season holds");
        let bare = listed(&[("S02E29.mkv", 900_000_000), ("S02E04.mkv", 900_000_000)]);
        assert_eq!(counted(&bare, "Show S02", wanted, 29), None, "a bare name that gives its season");
        let first = listed(&[("S01/29.mkv", 1_900_000_000), ("S02/29.mkv", 900_000_000)]);
        assert_eq!(
            counted(&first, "Show Complete", wanted, 29).map(|p| p.video),
            Some(1),
            "season 1 named is not none"
        );
        let extras = listed(&[("[Group] Show - 29.mkv", 900_000_000), ("Extras/Interview.mkv", 1_900_000_000)]);
        assert_eq!(
            counted(&extras, "Show.E29", wanted, 29).map(|p| p.video),
            Some(0),
            "the torrent's number is not a file's"
        );
    }

    #[test]
    fn a_file_of_several_episodes_plays_only_as_the_first_of_them() {
        let files = listed(&[("Show.S01E01E02.mkv", 2_000_000_000), ("Show.S01E03-E04.mkv", 2_000_000_000)]);
        let found = |number| episode(&files, "Show.S01.1080p.WEB", Episode { season: 1, episode: number });
        assert_eq!([1, 2, 3, 4].map(|number| found(number).map(|p| p.video)), [Some(0), None, Some(1), None]);
    }

    #[test]
    fn waits_until_playback_cannot_catch_the_download() {
        let (size, runtime) = (5_000_000_000, Duration::from_secs(90 * 60));
        let read = [
            start(size, runtime, 0, 695_000),
            start(size, runtime, 0, 1_200_000),
            start(size, runtime, 0, 50_000_000),
            start(size, runtime, 10_000_000, 50_000_000),
            start(size, runtime, size, 0),
            start(size, runtime, 4_000_000_000, 0),
            start(3_107, Duration::from_secs(7), 0, 1_000),
        ];
        // The first is about 30 minutes at the full 5.56 Mbit/s, and 43 minutes when planning for 90% of it.
        assert_eq!(
            read,
            [
                Start::Wait(Duration::from_secs(2594)),
                Start::Wait(Duration::from_secs(9)),
                Start::Wait(Duration::from_secs(1)),
                Start::Now,
                Start::Now,
                Start::Stalled,
                Start::Wait(Duration::from_secs(4)),
            ]
        );
    }
}
