//! Whether a release's files are what its listing says: a video, about the size listed, and
//! named with the resolution, codec and audio its name gives.

use torrential_core::catalog::Episode;
use torrential_core::text::sanitize;
use torrential_core::{Plays, Quality, name, units};

use super::super::metainfo::Metainfo;
use crate::playback::stream;

/// How far the torrent's size may be from the size listed.
const SIZE_OFF: f64 = 0.1;
/// Why a release whose files hold no video does not match.
pub const NO_VIDEO: &str = "none of its files is the video";
/// Tags that name a release's audio.
const AUDIO: [&str; 9] = ["aac", "ac3", "eac3", "dd", "ddp", "dts", "truehd", "atmos", "opus"];

/// How the files of a release named `name`, listed at `size`, differ from what it says. `None`
/// when they hold `episode`, or the film, as listed.
pub fn mismatch(name: &str, size: Option<u64>, metainfo: &Metainfo, episode: Option<Episode>) -> Option<String> {
    let listing = metainfo.listing();
    let video = match episode {
        Some(episode) => stream::episode(&listing, &sanitize(&metainfo.name), episode),
        None => stream::pick(&listing, Plays::ANY),
    };
    let Some(video) = video.filter(|p| !stream::is_sample(&listing[p.video as usize].path)) else {
        return Some(NO_VIDEO.into());
    };
    let total = metainfo.total();
    if let Some(listed) = size.filter(|listed| *listed > 0)
        && (total as f64 - listed as f64).abs() / listed as f64 > SIZE_OFF
    {
        return Some(format!("listed at {}, it holds {}", units::format_size(listed), units::format_size(total)));
    }
    let path = &listing[video.video as usize].path;
    let (said, held) = (Quality::parse(name), Quality::parse(path));
    // A file named without tags says nothing either way.
    if held.resolution.is_none() && held.codec.is_none() {
        return None;
    }
    let tags = name::tags(path);
    let missing: Vec<&str> = [
        said.resolution.filter(|r| held.resolution != Some(*r)).map(|r| r.as_str()),
        said.codec.filter(|c| held.codec != Some(*c)).map(|c| c.as_str()),
    ]
    .into_iter()
    .flatten()
    .chain(
        name::tags(name)
            .into_iter()
            .filter_map(|tag| AUDIO.iter().find(|a| **a == tag && !tags.contains(&tag)).copied()),
    )
    .collect();
    (!missing.is_empty()).then(|| format!("its name says {}, its video file does not", missing.join(" ")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::fake;
    use torrential_core::InfoHash;

    fn torrent(name: &str, files: &[(&str, u64)]) -> Metainfo {
        let files = files.iter().map(|(path, size)| (path.to_string(), *size)).collect();
        fake::TorrentFile { info_hash: InfoHash::V1([7; 20]), name: name.into(), files }.metainfo().unwrap()
    }

    #[test]
    fn a_file_without_the_audio_or_size_its_listing_names_is_a_mismatch() {
        let name = "Avengers Endgame.2019.1080p.HDRip.X264.AC3-EVO";
        let gib = 1 << 30;
        let evo = torrent(
            "Avengers Endgame.2019.1080p.HDRip.X264-EVO.mkv",
            &[("Avengers Endgame.2019.1080p.HDRip.X264-EVO.mkv", 5 * gib)],
        );
        assert_eq!(
            mismatch(name, Some(5 * gib), &evo, None).as_deref(),
            Some("its name says ac3, its video file does not")
        );
        assert_eq!(
            mismatch(name, Some(11 * gib), &evo, None).as_deref(),
            Some(
                format!("listed at {}, it holds {}", units::format_size(11 * gib), units::format_size(5 * gib))
                    .as_str()
            )
        );
        let tgx = torrent(name, &[(&format!("{name}/{name}.mkv"), 5 * gib), (&format!("{name}/sample.mkv"), 1 << 20)]);
        assert_eq!(mismatch(name, Some(5 * gib), &tgx, None), None);
        let plain = torrent("film", &[("film/film.mkv", 5 * gib)]);
        assert_eq!(mismatch(name, Some(5 * gib), &plain, None), None, "a file named without tags");
        let text = torrent("film", &[("film/readme.txt", 5 * gib)]);
        assert_eq!(mismatch(name, None, &text, None).as_deref(), Some("none of its files is the video"));
    }
}
