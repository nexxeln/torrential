use std::path::PathBuf;
use std::time::Duration;

use clap::{Args, Parser, Subcommand, ValueEnum};
use clap_complete::engine::ArgValueCandidates;
use torrential_core::{Category, Language, Playback, Screen, Sort};

use crate::completions::complete_download_ids;

#[derive(Parser, Debug)]
#[command(
    name = "torrential",
    version,
    about = "Search torrent indexes and download torrents",
    disable_help_subcommand = true,
    after_help = "Examples:\n  torrential search arch linux iso\n  torrential get 9b5212 --dir ~/isos\n  torrential wait 9b5212\n  torrential titles night of the living dead\n  torrential play tt0063350\n\nAgents: run torrential skill install to add the torrential skill."
)]
pub struct Cli {
    /// Print JSON on stdout instead of text
    #[arg(long, global = true)]
    pub json: bool,

    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// Search the enabled sources
    #[command(
        after_help = "Examples:\n  torrential search ubuntu 24.04 desktop --limit 5\n  torrential search night of the living dead --source archive.org"
    )]
    Search(SearchArgs),
    /// Find films and series by name
    #[command(
        after_help = "Examples:\n  torrential titles night of the living dead\n  torrential titles harbor lights --json"
    )]
    Titles(TitlesArgs),
    /// Show a film, or a series and its episodes, with where you stopped
    #[command(after_help = "Examples:\n  torrential title tt0063350\n  torrential title tt9999901 --json")]
    Title(TitleArgs),
    /// List the torrents of a film or an episode, in the order play tries them
    #[command(
        after_help = "Examples:\n  torrential sources tt0063350\n  torrential sources tt0903747 s03e05\n  torrential sources tt0903747"
    )]
    Sources(SourcesArgs),
    /// List the files in a torrent, fetching its metadata if needed
    #[command(
        after_help = "Examples:\n  torrential files 6bc1af\n  torrential files 6bc1af --files '*.mp4' --files '*.srt'"
    )]
    Files(FilesArgs),
    /// Start a download, or change its file selection
    #[command(
        after_help = "Examples:\n  torrential get 9b5212\n  torrential get 'magnet:?xt=urn:btih:…' --dir ~/isos\n  torrential get 6bc1af --files '*.mp4' --dry-run\n  torrential get tt0063350"
    )]
    Get(GetArgs),
    /// Play a video in your media player while it downloads
    #[command(
        after_help = "Examples:\n  torrential play tt0063350\n  torrential play tt0903747 s03e05\n  torrential play tt0063350 --source 4c1e9a\n  torrential play night of the living dead\n  torrential play 6bc1af --json"
    )]
    Play(PlayArgs),
    /// Open the web app, to search and watch in your browser
    #[command(after_help = "Examples:\n  torrential web\n  torrential web --no-open")]
    Web(WebArgs),
    /// List, add, or remove the phones and TVs that watch from this computer
    #[command(
        after_help = "Examples:\n  torrential devices\n  torrential devices add\n  torrential devices remove 3f9a0c2e --json\n  torrential devices password\n  torrential devices password --off"
    )]
    Devices {
        #[command(subcommand)]
        command: Option<DevicesCommand>,
    },
    /// List, add, or remove the Torznab indexers the engine searches, such as Jackett's or Prowlarr's
    #[command(
        after_help = "Examples:\n  torrential indexers\n  torrential indexers add http://127.0.0.1:9696 --key <prowlarr api key>\n  torrential indexers add http://127.0.0.1:9117 --key <jackett api key>\n  torrential indexers add http://127.0.0.1:3333/torznab --name bitmagnet\n  torrential indexers remove thepiratebay --json"
    )]
    Indexers {
        #[command(subcommand)]
        command: Option<IndexersCommand>,
    },
    /// List the TVs on the home network, play on one, and control what plays
    #[command(
        after_help = "Examples:\n  torrential tv\n  torrential tv play tt0063350\n  torrential tv play tt0903747 s03e05 --tv bedroom\n  torrential tv play 6bc1af --json\n  torrential tv pause\n  torrential tv seek 1:02:30"
    )]
    Tv {
        #[command(subcommand)]
        command: Option<TvCommand>,
    },
    /// Drive the engine on another machine, such as a server or a NAS, or this machine's again
    #[command(
        after_help = "Examples:\n  torrential connect http://nas.local:47919/pair#123456\n  torrential connect my-server --code 123456\n  torrential connect --local"
    )]
    Connect(ConnectArgs),
    /// Copy a finished download from the engine on another machine to this one
    #[command(
        after_help = "Examples:\n  torrential pull 9b5212\n  torrential pull 4c1e9a --files '*.mp4' --dir ~/Movies"
    )]
    Pull(PullArgs),
    /// List downloads, or show one in detail
    Status(StatusArgs),
    /// Follow downloads until they finish or the timeout is reached
    #[command(
        after_help = "Examples:\n  torrential wait 9b5212\n  torrential wait 9b5212 --timeout 110m\n  torrential wait 9b5212 --until metadata"
    )]
    Wait(WaitArgs),
    /// Pause downloads and return once disk writes stop
    Pause(RefsArgs),
    /// Resume downloads, or retry failed ones
    Resume(ResumeArgs),
    /// Remove downloads from the list. A play's files go with it, and other files stay unless --delete moves them to the Trash
    #[command(after_help = "Examples:\n  torrential rm 9b5212\n  torrential rm 9b5212 --delete --json")]
    Rm(RmArgs),
    /// Re-hash the data on disk and report damaged pieces
    Verify(VerifyArgs),
    /// Show or change ranking and update settings
    #[command(
        after_help = "Examples:\n  torrential setup\n  torrential setup --screen tv-4k\n  torrential setup --screen auto --max-size none\n  torrential setup --updates auto"
    )]
    Setup(SetupArgs),
    /// Diagnose sandbox, disk, state, engine, config, and sources
    Doctor(DoctorArgs),
    /// Open the terminal UI, the default when no command is given in a terminal
    Tui,
    /// Inspect or manage the engine process
    #[command(name = "engine", visible_alias = "daemon")]
    Daemon {
        #[command(subcommand)]
        command: DaemonCommand,
    },
    /// Run the engine as a server on Linux: it starts at boot without a login, and paired devices reach it from anywhere
    #[command(after_help = "Examples:\n  torrential server install\n  torrential server uninstall --json")]
    Server {
        #[command(subcommand)]
        command: ServerCommand,
    },
    /// Print every command, flag, exit code, and error code as JSON
    Schema,
    /// Print shell completion setup
    Completions {
        #[arg(value_enum)]
        shell: Shell,
    },
    /// Install, check, or print the torrential skill for coding agents
    Skill {
        #[command(subcommand)]
        command: crate::skill::SkillCommand,
    },
    /// Install the latest version, or check whether a newer one is available
    #[command(after_help = "Examples:\n  torrential update\n  torrential update --check")]
    Update(UpdateArgs),
}

#[derive(Args, Debug)]
pub struct WebArgs {
    /// Print the address without opening a browser
    #[arg(long)]
    pub no_open: bool,
}

#[derive(Args, Debug)]
pub struct ConnectArgs {
    /// The engine's address: the link torrential devices add shows there, a URL, a host:port, or a machine's name, such as its Tailscale name
    #[arg(value_name = "ADDRESS", required_unless_present = "local", conflicts_with = "local")]
    pub address: Option<String>,
    /// The code torrential devices add shows on the engine's machine
    #[arg(long, value_name = "CODE", conflicts_with = "local")]
    pub code: Option<String>,
    /// Drive this machine's engine again
    #[arg(long)]
    pub local: bool,
}

#[derive(Args, Debug)]
pub struct PullArgs {
    /// A download ID from torrential status
    #[arg(value_name = "ID", add = ArgValueCandidates::new(complete_download_ids))]
    pub reference: String,
    /// Copy only files matching this glob or exact path. Repeat to add more
    #[arg(long, value_name = "GLOB")]
    pub files: Vec<String>,
    /// The folder to copy into. Defaults to the download folder on this machine
    #[arg(long, value_name = "DIR")]
    pub dir: Option<PathBuf>,
}

#[derive(Args, Debug)]
pub struct UpdateArgs {
    /// Report the latest version without installing it
    #[arg(long)]
    pub check: bool,
}

#[derive(Args, Debug)]
pub struct SearchArgs {
    /// Words to search for
    #[arg(value_name = "WORDS", required = true, num_args = 1..)]
    pub words: Vec<String>,
    /// Search only this source. Repeat to add more
    #[arg(long, value_name = "NAME")]
    pub source: Vec<String>,
    /// Show only this kind of content
    #[arg(long, value_enum)]
    pub category: Option<CategoryArg>,
    /// Hide results with fewer reported seeders, and results with unknown seeders
    #[arg(long, value_name = "N")]
    pub min_seeds: Option<u32>,
    /// Hide results larger than this, for example 8GiB, and results with unknown size
    #[arg(long, value_name = "SIZE", value_parser = parse_size)]
    pub max_size: Option<u64>,
    /// Sort order. The default, relevance, ranks match quality above seed count
    #[arg(long, value_enum, default_value_t = SortArg::Relevance)]
    pub sort: SortArg,
    /// Number of results to show
    #[arg(long, value_name = "N", default_value_t = 10, value_parser = clap::value_parser!(u16).range(1..))]
    pub limit: u16,
    /// Stop waiting for slow sources after this long
    #[arg(long, value_name = "DURATION", default_value = "6s", value_parser = parse_duration)]
    pub timeout: Duration,
    /// Include adult results
    #[arg(long)]
    pub adult: bool,
    /// Skip the result cache
    #[arg(long)]
    pub fresh: bool,
}

#[derive(Args, Debug)]
pub struct TitlesArgs {
    /// Words of the name
    #[arg(value_name = "WORDS", required = true, num_args = 1..)]
    pub words: Vec<String>,
}

#[derive(Args, Debug)]
pub struct TitleArgs {
    /// A title ID from torrential titles, such as tt0063350
    #[arg(value_name = "ID")]
    pub id: String,
}

#[derive(Args, Debug)]
pub struct SourcesArgs {
    /// A film or an episode: tt0063350, tt0903747:3:5, or a series ID for its next episode
    #[arg(value_name = "VIDEO")]
    pub video: String,
    /// With a series ID, the episode, such as s03e05 or 3x05
    #[arg(value_name = "EPISODE")]
    pub episode: Option<String>,
}

#[derive(Args, Debug)]
pub struct SetupArgs {
    /// The screen you watch on, if it is not this machine's display. auto uses the detected display
    #[arg(long, value_enum)]
    pub screen: Option<ScreenArg>,
    /// Default size limit for get when --max-size is not passed, for example 8GB, or none
    #[arg(long, value_name = "SIZE", value_parser = parse_limit)]
    pub max_size: Option<Limit>,
    /// The formats your player supports, if they differ from this machine's. auto uses the detected formats
    #[arg(long, value_enum)]
    pub playback: Option<PlaybackArg>,
    /// The language films and shows play in when a source has it, such as hi or Hindi. auto plays each in the
    /// language it was made in
    #[arg(long, value_name = "LANGUAGE", value_parser = parse_language)]
    pub language: Option<Spoken>,
    /// How to handle new versions: show a notice, install in the background, or never check
    #[arg(long, value_enum)]
    pub updates: Option<torrential_daemon::config::Policy>,
}

pub const SETUP_FLAGS: &str = "torrential setup --screen phone|laptop|tv|tv-4k|auto --max-size 8GB|none --playback \
                               hevc-hdr|hevc|h264|auto --language auto|hi --updates notify|auto|off";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Limit(pub Option<u64>);

/// A language to play in. `None` is the one each film or show was made in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Spoken(pub Option<Language>);

#[derive(Args, Debug)]
pub struct DoctorArgs {
    /// Also query each enabled source once and report its result and response time
    #[arg(long)]
    pub network: bool,
}

#[derive(Args, Debug)]
pub struct FilesArgs {
    /// An ID prefix, infohash, magnet link, .torrent file, or .torrent URL
    #[arg(value_name = "REF", add = ArgValueCandidates::new(complete_download_ids))]
    pub reference: String,
    /// List only files matching this glob or exact path, the same way get --files selects them. `*` matches across folders and case is ignored. Repeat to add more
    #[arg(long, value_name = "GLOB")]
    pub files: Vec<String>,
}

#[derive(Args, Debug)]
pub struct GetArgs {
    /// An ID prefix, infohash, magnet link, .torrent file, or .torrent URL, or a title ID such as tt0063350 or tt0903747:3:5
    #[arg(value_name = "REF", add = ArgValueCandidates::new(complete_download_ids))]
    pub reference: String,
    /// With a series ID, the episode, such as s03e05 or 3x05
    #[arg(value_name = "EPISODE")]
    pub episode: Option<String>,
    /// With a title ID, download only this one of its torrents, by an ID from torrential sources
    #[arg(long, value_name = "ID")]
    pub source: Option<String>,
    /// Download only files matching this glob or exact path. `*` matches across folders and case is ignored. Repeat to add more
    #[arg(long, value_name = "GLOB")]
    pub files: Vec<String>,
    /// The folder to download into
    #[arg(long, value_name = "DIR")]
    pub dir: Option<PathBuf>,
    /// The largest download allowed, for example 120GiB. Defaults to the max size from torrential setup, or 50 GiB
    #[arg(long, value_name = "SIZE", value_parser = parse_size)]
    pub max_size: Option<u64>,
    /// Print the selected size, destination, free space, and conflicts without downloading
    #[arg(long)]
    pub dry_run: bool,
}

#[derive(Args, Debug)]
pub struct PlayArgs {
    /// A title ID such as tt0063350, tt0903747:3:5, or tt0903747 s03e05, a download or search result ID, magnet link, infohash, or .torrent file or URL, or words to search for
    #[arg(value_name = "WORDS", required = true, num_args = 1.., add = ArgValueCandidates::new(complete_download_ids))]
    pub words: Vec<String>,
    /// With a title ID, play only this one of its torrents, by an ID from torrential sources
    #[arg(long, value_name = "ID")]
    pub source: Option<String>,
    /// The folder to download into, if this starts a new download
    #[arg(long, value_name = "DIR")]
    pub dir: Option<PathBuf>,
}

#[derive(Args, Debug)]
pub struct StatusArgs {
    /// Download IDs from torrential status. Omit to list every download
    #[arg(value_name = "ID", add = ArgValueCandidates::new(complete_download_ids))]
    pub references: Vec<String>,
}

#[derive(Args, Debug)]
pub struct WaitArgs {
    /// Download IDs from torrential status
    #[arg(value_name = "ID", required = true, num_args = 1.., add = ArgValueCandidates::new(complete_download_ids))]
    pub references: Vec<String>,
    /// Stop when the download is done, or as soon as its file list is available
    #[arg(long, value_enum, default_value_t = Until::Done)]
    pub until: Until,
    /// Stop waiting after this long. Defaults to 100s, or no limit in an interactive terminal
    #[arg(long, value_name = "DURATION", value_parser = parse_duration)]
    pub timeout: Option<Duration>,
}

#[derive(Args, Debug)]
pub struct RefsArgs {
    /// Download IDs from torrential status
    #[arg(value_name = "ID", required = true, num_args = 1.., add = ArgValueCandidates::new(complete_download_ids))]
    pub references: Vec<String>,
}

#[derive(Args, Debug)]
pub struct RmArgs {
    /// Download IDs from torrential status
    #[arg(value_name = "ID", required = true, num_args = 1.., add = ArgValueCandidates::new(complete_download_ids))]
    pub references: Vec<String>,
    /// Move the files of a download in your own folder to the Trash too
    #[arg(long)]
    pub delete: bool,
}

#[derive(Args, Debug)]
pub struct ResumeArgs {
    /// Download IDs from torrential status
    #[arg(value_name = "ID", required_unless_present = "all", add = ArgValueCandidates::new(complete_download_ids))]
    pub references: Vec<String>,
    /// Resume every paused or failed download
    #[arg(long, conflicts_with = "references")]
    pub all: bool,
}

#[derive(Args, Debug)]
pub struct VerifyArgs {
    /// A download ID from torrential status
    #[arg(value_name = "ID", add = ArgValueCandidates::new(complete_download_ids))]
    pub reference: String,
    /// Download damaged pieces again
    #[arg(long)]
    pub repair: bool,
}

#[derive(Subcommand, Debug)]
pub enum DevicesCommand {
    /// List the paired devices and the open code, the default
    List,
    /// Show a code and a QR code that let one more phone or TV in for 10 minutes
    Add,
    /// Lock a device out at once
    Remove {
        /// A device ID from torrential devices
        #[arg(value_name = "ID")]
        id: String,
    },
    /// Set a password that lets a browser in at the pairing page in place of a code, which it asks
    /// for twice, or reads from standard input when that is not a terminal
    Password {
        /// Turn signing in with a password off. Devices already in stay in
        #[arg(long)]
        off: bool,
    },
}

#[derive(Subcommand, Debug)]
pub enum IndexersCommand {
    /// List the indexers, whether each answers now, and their categories, the default
    List,
    /// Check a Torznab feed, or Prowlarr's or Jackett's own address, and add each indexer it has
    Add {
        /// A Torznab feed URL, or the address of Prowlarr or Jackett
        #[arg(value_name = "URL")]
        url: String,
        /// The name to search it by with --source, for one feed
        #[arg(long)]
        name: Option<String>,
        /// The API key, from the settings page of Jackett or Prowlarr
        #[arg(long, value_name = "KEY")]
        key: Option<String>,
    },
    /// Stop searching an indexer, and take it out of config.yaml
    Remove {
        /// A name from torrential indexers
        #[arg(value_name = "NAME")]
        name: String,
    },
}

#[derive(Subcommand, Debug)]
pub enum TvCommand {
    /// List the TVs on the home network and what plays on them, the default
    List,
    /// Play a film, an episode, or a torrent's video on a TV
    Play(TvPlayArgs),
    /// Pause what plays on the TV
    Pause(TvArgs),
    /// Resume what plays on the TV
    Resume(TvArgs),
    /// Go to a time in the video
    Seek {
        /// Such as 1:02:30, 90s, or 5m
        #[arg(value_name = "TIME", value_parser = parse_time)]
        time: f64,
        #[command(flatten)]
        tv: TvArgs,
    },
    /// Set the TV's volume
    Volume {
        /// From 0 to 100
        #[arg(value_name = "LEVEL", value_parser = clap::value_parser!(u8).range(0..=100))]
        level: u8,
        #[command(flatten)]
        tv: TvArgs,
    },
    /// Stop what plays on the TV
    Stop(TvArgs),
}

#[derive(Args, Debug)]
pub struct TvArgs {
    /// The TV, by a part of its name, its address, or its ID from torrential tv, when more than one plays
    #[arg(long, value_name = "NAME")]
    pub tv: Option<String>,
}

#[derive(Args, Debug)]
pub struct TvPlayArgs {
    /// A title ID such as tt0063350, tt0903747:3:5, or tt0903747 s03e05, or a download or search result ID, magnet link, infohash, or .torrent file or URL
    #[arg(value_name = "WORDS", required = true, num_args = 1..=2, add = ArgValueCandidates::new(complete_download_ids))]
    pub words: Vec<String>,
    /// The TV, by a part of its name, its address, or its ID from torrential tv, when more than one answers
    #[arg(long, value_name = "NAME")]
    pub tv: Option<String>,
    /// With a title ID, play only this one of its torrents, by an ID from torrential sources
    #[arg(long, value_name = "ID")]
    pub source: Option<String>,
    /// With a torrent, the index of the file to play, from torrential files
    #[arg(long, value_name = "INDEX")]
    pub file: Option<u32>,
    /// The index of a subtitle file of the same torrent to show, from torrential files
    #[arg(long, value_name = "INDEX")]
    pub subtitle: Option<u32>,
    /// Start at this time, such as 1:02:30 or 90s, instead of where you stopped
    #[arg(long, value_name = "TIME", value_parser = parse_time)]
    pub at: Option<f64>,
}

#[derive(Subcommand, Debug)]
pub enum ServerCommand {
    /// Start the engine at boot, keep it on the network, and show a code that pairs the first device
    Install,
    /// Go back to an engine that starts at login and listens on the network only while a device is paired
    Uninstall,
}

#[derive(Subcommand, Debug)]
pub enum DaemonCommand {
    /// Show whether the engine is running
    Status,
    /// Stop the engine after it saves its state
    Stop,
    /// Start the engine at login with launchd or systemd
    Install,
    /// Remove the login service
    Uninstall,
    /// Run the engine in the foreground
    #[command(hide = true)]
    Run {
        /// Started by launchd or systemd, which start the engine again when it exits to switch to an
        /// installed update
        #[arg(long)]
        service: bool,
        /// The port for the web app and players when the one used last is not free, 0 for any
        #[arg(long, value_name = "PORT")]
        http_port: Option<u16>,
        /// Run as a server, as `server: true` in config.yaml does: on the network from the start,
        /// with nothing paired. The container image runs the engine this way
        #[arg(long)]
        server: bool,
    },
    /// The short-lived middle process of the detached start
    #[command(hide = true)]
    Launch,
    /// Asks the engine with this process ID to stop, as `engine stop` does with one that does not
    /// answer: SIGTERM, or Ctrl-C on its console on Windows
    #[command(hide = true)]
    Interrupt { pid: u32 },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, ValueEnum)]
pub enum Until {
    Done,
    Metadata,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, ValueEnum)]
pub enum Shell {
    Bash,
    Zsh,
    Fish,
    Elvish,
    Powershell,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, ValueEnum)]
pub enum CategoryArg {
    Video,
    Audio,
    Software,
    Book,
    Game,
    Dataset,
    Other,
}

impl From<CategoryArg> for Category {
    fn from(arg: CategoryArg) -> Self {
        match arg {
            CategoryArg::Video => Category::Video,
            CategoryArg::Audio => Category::Audio,
            CategoryArg::Software => Category::Software,
            CategoryArg::Book => Category::Book,
            CategoryArg::Game => Category::Game,
            CategoryArg::Dataset => Category::Dataset,
            CategoryArg::Other => Category::Other,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, ValueEnum)]
pub enum ScreenArg {
    /// A phone or tablet: 720p
    Phone,
    /// A laptop or monitor: 1080p
    Laptop,
    /// A 1080p TV
    Tv,
    /// A 4K TV: 2160p
    #[value(name = "tv-4k")]
    Tv4k,
    /// This machine's largest display
    Auto,
}

impl ScreenArg {
    pub fn screen(self) -> Option<Screen> {
        match self {
            Self::Phone => Some(Screen::Phone),
            Self::Laptop => Some(Screen::Laptop),
            Self::Tv => Some(Screen::Tv),
            Self::Tv4k => Some(Screen::Tv4k),
            Self::Auto => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, ValueEnum)]
pub enum PlaybackArg {
    /// HEVC (x265) and HDR
    #[value(name = "hevc-hdr")]
    HevcHdr,
    /// HEVC but not HDR
    Hevc,
    /// H.264 (x264) only, which every player supports
    H264,
    /// HEVC, and HDR when this machine's display supports it
    Auto,
}

impl PlaybackArg {
    pub fn playback(self) -> Option<Playback> {
        match self {
            Self::HevcHdr => Some(Playback::HevcHdr),
            Self::Hevc => Some(Playback::Hevc),
            Self::H264 => Some(Playback::H264),
            Self::Auto => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, ValueEnum)]
pub enum SortArg {
    Relevance,
    Seeds,
    Size,
    Age,
}

impl From<SortArg> for Sort {
    fn from(arg: SortArg) -> Self {
        match arg {
            SortArg::Relevance => Sort::Relevance,
            SortArg::Seeds => Sort::Seeds,
            SortArg::Size => Sort::Size,
            SortArg::Age => Sort::Age,
        }
    }
}

fn parse_size(s: &str) -> Result<u64, String> {
    torrential_core::units::parse_size(s).ok_or_else(|| format!("{s:?} is not a size; use a form like 8GiB or 700MB"))
}

fn parse_language(s: &str) -> Result<Spoken, String> {
    if s.trim().eq_ignore_ascii_case("auto") {
        return Ok(Spoken(None));
    }
    Language::of(s)
        .map(|language| Spoken(Some(language)))
        .ok_or_else(|| format!("{s:?} is not a language torrential knows; use a form like hi or Hindi, or auto"))
}

fn parse_limit(s: &str) -> Result<Limit, String> {
    if s.trim().eq_ignore_ascii_case("none") {
        return Ok(Limit(None));
    }
    torrential_core::units::parse_size(s)
        .map(|size| Limit(Some(size)))
        .ok_or_else(|| format!("{s:?} is not a size; use a form like 8GB, or none"))
}

/// Seconds into a video, from `1:02:30`, `62:30`, `90s`, `5m`, or `90`.
fn parse_time(s: &str) -> Result<f64, String> {
    let invalid = || format!("{s:?} is not a time in a video; use a form like 1:02:30, 90s, or 5m");
    if s.contains(':') {
        let parts: Vec<&str> = s.trim().split(':').collect();
        if parts.len() > 3 || parts.iter().any(|part| part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit())) {
            return Err(invalid());
        }
        return parts
            .iter()
            .try_fold(0.0, |total, part| part.parse::<f64>().map(|n| total * 60.0 + n))
            .map_err(|_| invalid());
    }
    torrential_core::units::parse_duration(s).map(|d| d.as_secs_f64()).ok_or_else(invalid)
}

fn parse_duration(s: &str) -> Result<Duration, String> {
    torrential_core::units::parse_duration(s)
        .ok_or_else(|| format!("{s:?} is not a duration; use a form like 100s, 5m, or 1h30m"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn help_and_docs_name_the_values_the_code_uses() {
        let skill = include_str!("../../../skills/torrential/SKILL.md");
        let readme = include_str!("../../../README.md");
        let command = Cli::command();
        let arg = |command_name: &str, id: &str| {
            let sub = command.find_subcommand(command_name).unwrap();
            sub.get_arguments().find(|arg| arg.get_id() == id).unwrap().clone()
        };
        let help = |command_name: &str, id: &str| arg(command_name, id).get_help().unwrap().to_string();
        let gib = |bytes: u64| format!("{} GiB", bytes >> 30);

        let cap = gib(torrential_daemon::daemon::admission::DEFAULT_MAX_SIZE);
        assert!(help("get", "max_size").ends_with(&format!("or {cap}")), "{}", help("get", "max_size"));
        assert!(skill.contains(&format!("or {cap}, and with `disk_full`")), "SKILL.md names the {cap} cap");

        let wait = crate::client::wait::DEFAULT_TIMEOUT.as_secs();
        assert!(help("wait", "timeout").contains(&format!("Defaults to {wait}s")), "{}", help("wait", "timeout"));
        assert!(skill.contains(&format!("`wait` returns within {wait} seconds")), "SKILL.md names {wait} s");

        let plays = gib(torrential_daemon::config::PlaysMax::default().0);
        assert!(skill.contains(&format!("once they pass {plays}")), "SKILL.md names the {plays} plays cap");
        assert!(readme.contains(&format!("capped at {plays}")), "README.md names the {plays} plays cap");
        assert!(readme.contains(&format!("default {}", plays.replace(' ', ""))), "README.md's example says {plays}");

        let search = torrential_core::SearchQuery::DEFAULT_TIMEOUT_MS / 1000;
        assert_eq!(arg("search", "timeout").get_default_values(), [format!("{search}s").as_str()]);
    }

    #[test]
    fn definition_is_consistent() {
        Cli::command().debug_assert();
    }

    #[test]
    fn get_parses_repeated_globs_and_sizes() {
        let cli = Cli::try_parse_from([
            "torrential",
            "get",
            "6bc1af",
            "--files",
            "*.mp4",
            "--files",
            "*.srt",
            "--max-size",
            "60GiB",
        ])
        .unwrap();
        let Some(Command::Get(args)) = cli.command else { panic!("expected get") };
        assert_eq!(args.files, ["*.mp4", "*.srt"]);
        assert_eq!(args.max_size, Some(60 * 1024 * 1024 * 1024));
    }

    #[test]
    fn a_time_in_a_video_reads_as_a_player_or_a_duration_writes_it() {
        assert_eq!(parse_time("1:02:30"), Ok(3_750.0));
        assert_eq!(parse_time("62:30"), Ok(3_750.0));
        assert_eq!(parse_time("90s"), Ok(90.0));
        assert_eq!(parse_time("5m"), Ok(300.0));
        assert_eq!(parse_time("90"), Ok(90.0));
        let wrong = Err("\"1::30\" is not a time in a video; use a form like 1:02:30, 90s, or 5m".to_string());
        assert_eq!(parse_time("1::30"), wrong);
        assert!(parse_time("1:2:3:4").is_err());
        assert!(parse_time("soon").is_err());
        let cli =
            Cli::try_parse_from(["torrential", "tv", "play", "tt0903747", "s03e05", "--tv", "bedroom", "--at", "1:00"])
                .unwrap();
        let Some(Command::Tv { command: Some(TvCommand::Play(args)) }) = cli.command else {
            panic!("expected tv play")
        };
        assert_eq!(
            (args.words, args.tv.as_deref(), args.at),
            (vec!["tt0903747".into(), "s03e05".into()], Some("bedroom"), Some(60.0))
        );
    }

    #[test]
    fn json_is_accepted_after_the_subcommand() {
        let cli = Cli::try_parse_from(["torrential", "status", "--json"]).unwrap();
        assert!(cli.json);
    }

    #[test]
    fn setup_flags_name_the_values_the_config_stores_and_auto_stores_none() {
        let flag = |value: Option<clap::builder::PossibleValue>| value.unwrap().get_name().to_string();
        let screens = ScreenArg::value_variants()
            .iter()
            .map(|v| (flag(v.to_possible_value()), v.screen().map_or("auto", Screen::as_str).to_string()));
        let players = PlaybackArg::value_variants()
            .iter()
            .map(|v| (flag(v.to_possible_value()), v.playback().map_or("auto", Playback::as_str).to_string()));
        for (flag, stored) in screens.chain(players) {
            assert_eq!(flag, stored);
        }
    }

    #[test]
    fn every_value_the_setup_flags_line_lists_parses() {
        let words: Vec<&str> = SETUP_FLAGS.split(' ').collect();
        for pair in words[2..].chunks(2) {
            for value in pair[1].split('|') {
                let parsed = Cli::try_parse_from(["torrential", "setup", pair[0], value]);
                assert!(parsed.is_ok(), "{} {value}: {:?}", pair[0], parsed.err());
            }
        }
    }

    #[test]
    fn setup_takes_a_size_or_none() {
        let max_size = |value: &str| match Cli::try_parse_from(["torrential", "setup", "--max-size", value]) {
            Ok(Cli { command: Some(Command::Setup(args)), .. }) => Ok(args.max_size),
            Ok(_) => panic!("expected setup"),
            Err(e) => Err(e.kind()),
        };
        assert_eq!(max_size("8GB"), Ok(Some(Limit(Some(8_000_000_000)))));
        assert_eq!(max_size("none"), Ok(Some(Limit(None))));
        assert_eq!(max_size("big"), Err(clap::error::ErrorKind::ValueValidation));
    }
}
