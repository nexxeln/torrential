//! The `preferences` block of `config.yaml`, which `torrential setup` writes. Each field
//! overrides what torrential detects about the machine, for someone who watches on another
//! screen or player. An absent field leaves the detected value. `screen` and `playback` rank
//! only for this machine: a browser plays what it decodes, and another device's browser
//! ranks for its own screen.

use serde::{Deserialize, Serialize};

use crate::language::Language;
use crate::quality::{Codec, Quality, Resolution};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct Preferences {
    #[serde(default)]
    pub screen: Option<Screen>,
    /// Bytes.
    #[serde(default)]
    pub max_size: Option<u64>,
    #[serde(default)]
    pub playback: Option<Playback>,
    /// The language films and shows play in where a source has it. Without one, each plays in the
    /// language it was made in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<Language>,
}

impl Preferences {
    pub fn is_empty(&self) -> bool {
        *self == Preferences::default()
    }
}

crate::words! {
    /// Where the user watches, when that is not this machine's own display.
    pub enum Screen {
        Phone = "phone",
        Laptop = "laptop",
        Tv = "tv",
        Tv4k = "tv-4k",
    }
}

impl Screen {
    /// The resolution that suits this screen. A phone shows 720p as well as 1080p, in a
    /// smaller file.
    pub const fn target(self) -> Resolution {
        match self {
            Self::Phone => Resolution::P720,
            Self::Laptop | Self::Tv => Resolution::P1080,
            Self::Tv4k => Resolution::P2160,
        }
    }
}

crate::words! {
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    pub enum Playback {
        HevcHdr = "hevc-hdr",
        Hevc = "hevc",
        /// For a player that may not handle HEVC, since every player handles H.264.
        H264 = "h264",
    }
}

crate::words! {
    /// How a browser decodes a codec, as its `mediaCapabilities` says: in hardware, which keeps up
    /// and spares the battery, in software, or not at all.
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    pub enum Decoding {
        Hardware = "hardware",
        Software = "software",
        No = "no",
    }
}

/// How a browser decodes each codec a release's name may give.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Decoders {
    pub h264: Decoding,
    pub hevc: Decoding,
    pub av1: Decoding,
}

impl Decoders {
    pub const fn of(self, codec: Codec) -> Decoding {
        match codec {
            Codec::H264 => self.h264,
            Codec::Hevc => self.hevc,
            Codec::Av1 => self.av1,
        }
    }
}

impl Playback {
    /// AV1 is newer than HEVC, so a player that may not handle HEVC may not handle it
    /// either. An unknown codec plays.
    pub const fn plays(self, quality: Quality) -> bool {
        let newer_codec = matches!(quality.codec, Some(Codec::Hevc | Codec::Av1));
        match self {
            Self::HevcHdr => true,
            Self::Hevc => !quality.hdr,
            Self::H264 => !quality.hdr && !newer_codec,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_player_that_may_not_handle_hevc_or_hdr_plays_only_what_it_can() {
        let names = ["Film 1080p x264", "Film 2160p x265", "Film 2160p HDR x265", "Film 1080p AV1", "Film"];
        let plays = |playback: Playback| names.map(|name| playback.plays(Quality::parse(name)));
        assert_eq!(plays(Playback::HevcHdr), [true, true, true, true, true]);
        assert_eq!(plays(Playback::Hevc), [true, true, false, true, true]);
        assert_eq!(plays(Playback::H264), [true, false, false, false, true]);
    }
}
