//! Messages between a client (CLI or TUI) and the engine process over the engine's HTTP port.
//!
//! Each request is the JSON body of its own POST, and the engine answers it in frames. A frame
//! is a 4-byte big-endian length followed by that many bytes of JSON. A `Watch` request's answer
//! is a stream of `Event` frames until the client disconnects. A title play sends a
//! `Frame::Update` for each step before its reply.

use std::io::{self, Read};
use std::path::PathBuf;
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::cast::{Cast, CastAction, CastRequest, TvList};
use crate::catalog::{EpisodeInfo, TitleCard, TitleDetails, TitleId, VideoRef};
use crate::device::DeviceList;
use crate::error::Tried;
use crate::error::{Error, ErrorCode};
use crate::id::ReleaseId;
use crate::indexer::{ApiKey, IndexerList};
use crate::job::{Job, Selection, TorrentFile};
use crate::language::Language;
use crate::release::{Release, SearchQuery, SearchResult};
use crate::target::Target;
use crate::watching::{AttemptEvent, Next, Watched};

/// How long the engine waits for a torrent's file list before it gives up.
pub const METADATA_WAIT: Duration = Duration::from_secs(60);
/// How long the engine waits for libtorrent to stop writing a download it pauses.
pub const WRITES_STOP_WITHIN: Duration = Duration::from_secs(10);
/// How long the engine may take to find a title's source and start it, between two steps.
pub const STEP_WITHIN: Duration = Duration::from_secs(240);
const REPLY_WITHIN: Duration = Duration::from_secs(30);

pub const WIRE_VERSION: u32 = 13;
/// Version of every JSON document printed with `--json`.
pub const SCHEMA_VERSION: u32 = 1;
pub const MAX_FRAME: usize = 32 * 1024 * 1024;

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "op")]
pub enum Request {
    /// The engine's version, protocol, and process ID. Every engine answers it, whatever protocol the
    /// client speaks.
    Hello,
    /// With `stream`, the engine sends an `Event::SearchUpdate` frame each time a source answers,
    /// then the final `Response::Search`.
    Search {
        query: SearchQuery,
        #[serde(default)]
        stream: bool,
    },
    /// Lists a torrent's files, fetching metadata if needed, within `timeout_ms`.
    Files {
        target: Target,
        timeout_ms: u32,
    },
    Get(GetRequest),
    /// Downloads these files first and in order, and serves them over local HTTP as they arrive.
    Play(PlayRequest),
    /// No refs means every download.
    Status {
        refs: Vec<String>,
    },
    Pause {
        refs: Vec<String>,
    },
    Resume {
        refs: Vec<String>,
        all: bool,
    },
    /// Takes downloads off the list. A play's files go with it. Files in a folder the person chose
    /// go only with `delete`.
    Remove {
        refs: Vec<String>,
        #[serde(default)]
        delete: bool,
    },
    Verify {
        reference: String,
        repair: bool,
    },
    /// Streams `Event`s for these downloads, or for all downloads when empty.
    Watch {
        refs: Vec<String>,
    },
    /// Asks the engine to save resume data and exit. `asked` says the person asked for it. Without
    /// it, a newer client asks the engine to make way for its version, which the engine does only
    /// when nothing plays. Clients before 0.5 leave it out, and also send it to an engine of any
    /// other version, so an engine newer than the client stays up.
    Shutdown {
        #[serde(default)]
        asked: bool,
    },
    /// Films and series named like `words`.
    Titles {
        words: String,
    },
    /// One film or series, with where the person stopped and what plays next.
    Title {
        id: TitleId,
    },
    /// A film's or an episode's releases, in the order a play tries them.
    Sources {
        video: VideoRef,
    },
    /// Plays a film or an episode from the first of its releases that starts. The engine sends a
    /// a `Frame::Update` for each step, then `Response::PlayTitle`.
    PlayTitle(TitleRequest),
    /// The same play, answered as `get` answers, for a download kept without a player. Once a
    /// source starts, it downloads as `get` downloads, not in playing order.
    GetTitle(TitleRequest),
    /// The phones and TVs this machine let in, and the pairing offer open now.
    Devices,
    /// Opens a pairing offer for one more device, in place of any open one.
    AddDevice,
    /// Locks a device out at once.
    RemoveDevice {
        id: String,
    },
    /// Sets the password a browser may sign in with in place of a code, or with `None` turns
    /// signing in with one off. Devices already in stay in.
    SetPassword {
        password: Option<crate::Password>,
    },
    /// The TVs on the home network and the casts playing. `fresh` searches the network again even
    /// when the last search was moments ago.
    Tvs {
        fresh: bool,
    },
    /// Plays a film, an episode, or a torrent's video on a TV. A title sends a `Frame::Update`
    /// for each step of finding its source. The reply comes once the TV plays, or the cast fails.
    Cast(CastRequest),
    /// Pauses, resumes, seeks, stops, or sets the volume of the cast on a TV: its ID or a part of
    /// its name, or `None` for the only cast playing.
    CastControl {
        tv: Option<String>,
        action: CastAction,
    },
    /// The films and episodes to go on with, and the saved titles.
    Home,
    /// Follows the player `torrential play` opened for `video` through the player's socket, and
    /// keeps where it is in the watch history as a browser tab or a TV keeps theirs.
    Follow {
        video: VideoRef,
        release: Option<ReleaseId>,
        socket: PathBuf,
    },
    /// The Torznab indexers in config.yaml, each asked now whether it answers.
    Indexers,
    /// Asks `url` whether it answers as a Torznab indexer, then writes it to config.yaml, where
    /// the engine searches it from now on. A Prowlarr or Jackett server's own address adds each
    /// indexer it has. An entry already there with the same URL takes the new key.
    AddIndexer {
        url: String,
        name: Option<String>,
        key: Option<ApiKey>,
    },
    /// Takes an indexer out of config.yaml.
    RemoveIndexer {
        name: String,
    },
}

impl Request {
    /// Why a paired device may not send this request, or `None` when it may. A device reaches the
    /// engine from another machine, so it may not stop the engine, list, add or remove devices, or
    /// name a path on the engine's machine: a folder, a `.torrent` file, or a player's socket. It
    /// may manage the indexers, since the server's engine is the one that searches them.
    pub fn refused_to_device(&self) -> Option<Error> {
        let local = |message: &str, hint: &str| Some(Error::new(ErrorCode::LocalOnly, message).with_hint(hint));
        let torrent_file = |target: &Target| match target {
            Target::TorrentFile(_) => local(
                "the engine reads a .torrent file on its own machine, so another machine cannot name one",
                "pass the torrent's magnet link or URL instead",
            ),
            _ => None,
        };
        match self {
            Request::Hello
            | Request::Search { .. }
            | Request::Status { .. }
            | Request::Pause { .. }
            | Request::Resume { .. }
            | Request::Remove { .. }
            | Request::Verify { .. }
            | Request::Watch { .. }
            | Request::Titles { .. }
            | Request::Title { .. }
            | Request::Sources { .. }
            | Request::PlayTitle(_)
            | Request::GetTitle(_)
            | Request::Tvs { .. }
            | Request::CastControl { .. }
            | Request::Home
            | Request::Indexers
            | Request::AddIndexer { .. }
            | Request::RemoveIndexer { .. } => None,
            Request::Files { target, .. } | Request::Cast(CastRequest { target, .. }) => torrent_file(target),
            Request::Get(GetRequest { target, dir, .. }) | Request::Play(PlayRequest { target, dir, .. }) => {
                match dir {
                    Some(_) => local(
                        "only the machine that runs the engine can choose the folder a download goes to",
                        "leave out --dir, and the download goes to the engine's download folder",
                    ),
                    None => torrent_file(target),
                }
            }
            Request::Shutdown { .. } => {
                local("only the machine that runs the engine can stop it", "run torrential engine stop on that machine")
            }
            Request::Devices | Request::AddDevice | Request::RemoveDevice { .. } | Request::SetPassword { .. } => {
                local(
                    "only the machine that runs the engine can list, add, or remove devices",
                    "run torrential devices on that machine",
                )
            }
            Request::Follow { .. } => local(
                "only a player on the machine that runs the engine can be followed",
                "play on that machine, or in the web app",
            ),
        }
    }

    /// How long a client waits for the engine to answer this request. For a streamed reply, the
    /// limit holds for each frame. A watch's events come with no limit.
    pub fn within(&self) -> Duration {
        match self {
            Request::Hello => Duration::from_secs(5),
            Request::Search { query, .. } => Duration::from_millis(query.timeout_ms.into()) + Duration::from_secs(10),
            Request::Files { timeout_ms, .. } => Duration::from_millis((*timeout_ms).into()) + Duration::from_secs(15),
            Request::Get(get) if get.dry_run => METADATA_WAIT + Duration::from_secs(15),
            Request::Pause { .. } | Request::Shutdown { .. } => 2 * WRITES_STOP_WITHIN,
            Request::PlayTitle(_) | Request::GetTitle(_) | Request::Cast(_) => STEP_WITHIN,
            Request::AddIndexer { .. } => 2 * REPLY_WITHIN,
            _ => REPLY_WITHIN,
        }
    }
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct TitleRequest {
    /// `tt0063350`, `tt0903747:3:5`, or a series for its next episode.
    pub video: VideoRef,
    /// An ID prefix of one of the title's releases, to try only that one.
    #[serde(default)]
    pub source: Option<String>,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct GetRequest {
    pub target: Target,
    /// `None` means the configured download folder.
    pub dir: Option<PathBuf>,
    /// Globs or exact paths. Empty means every file.
    pub files: Vec<String>,
    /// `--max-size`, which wins over the max size in config.yaml. On an existing download it
    /// replaces the cap.
    pub max_size: Option<u64>,
    pub dry_run: bool,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct PlayRequest {
    pub target: Target,
    /// `None` means the configured download folder. An existing download keeps its own.
    pub dir: Option<PathBuf>,
    /// `TorrentFile::index` of each file to play: the video first, then its subtitles. They join any
    /// files the download already has selected.
    pub files: Vec<u32>,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "type")]
pub enum Response {
    Hello {
        engine_version: String,
        wire: u32,
        pid: u32,
    },
    Search {
        result: SearchResult,
    },
    Files {
        files: FilesReply,
    },
    Get {
        reply: Box<GetReply>,
    },
    Play {
        reply: Box<PlayReply>,
    },
    Jobs {
        jobs: Vec<Job>,
    },
    Changed {
        changes: Vec<Change>,
    },
    Titles {
        titles: Vec<TitleCard>,
    },
    Title {
        title: Box<TitlePage>,
    },
    Sources {
        sources: Box<TitleSources>,
    },
    PlayTitle {
        reply: Box<PlayReply>,
        title: Box<TitlePlayed>,
    },
    GetTitle {
        reply: Box<GetReply>,
        title: Box<TitlePlayed>,
    },
    Devices {
        #[serde(flatten)]
        list: DeviceList,
    },
    Tvs {
        #[serde(flatten)]
        list: TvList,
    },
    Cast {
        cast: Box<Cast>,
    },
    Home {
        home: Box<Home>,
    },
    Indexers {
        #[serde(flatten)]
        list: IndexerList,
    },
    Ok,
    Error {
        error: Error,
    },
}

/// One title as the catalog describes it, with what this engine knows of it.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct TitlePage {
    #[serde(flatten)]
    pub details: TitleDetails,
    pub saved: bool,
    /// Every film or episode of the title with a position, the most recently watched last.
    pub watched: Vec<Watched>,
    /// `None` when the film is finished or the series is caught up.
    pub next: Option<Next>,
    /// What Play plays: `next`, or else the film or the first aired episode from the start. `None`
    /// while no episode of a series has aired.
    pub play_target: Option<Next>,
    /// The downloads made by playing this title.
    pub downloads: Vec<Job>,
}

/// What the home screens list: for each title watched lately, its video to go on with, and the
/// saved titles. The command line's `home` and `GET /api/home` both answer with it.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Home {
    /// The most recently watched first.
    #[serde(rename = "continue")]
    pub going_on: Vec<Continue>,
    pub saved: Vec<TitleCard>,
}

/// A film or episode to go on with.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Continue {
    pub title: TitleCard,
    pub video: VideoRef,
    pub episode: Option<EpisodeInfo>,
    /// `None` when the video has not been started, as the episode after a finished one.
    pub resume_at: Option<f64>,
    pub duration: Option<f64>,
}

/// A film's or an episode's releases, in the order a play tries them.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct TitleSources {
    /// The film or episode, which for a series alone is its next episode.
    pub video: VideoRef,
    pub title: TitleCard,
    pub episode: Option<EpisodeInfo>,
    pub result: SearchResult,
}

/// The film or episode a title play started, and the releases it moved past.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct TitlePlayed {
    pub video: VideoRef,
    /// The film's name and year, or the series' name and the episode.
    pub name: String,
    /// The release that started.
    pub release: Release,
    /// The releases tried before it, and why each did not start.
    pub tried: Vec<Tried>,
    /// Seconds into the video where the person stopped, unless they finished it.
    pub resume_at: Option<f64>,
    /// The languages its audio should be in, best first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hears: Vec<Language>,
}

/// One frame of a streamed reply: an update while the engine works, or the reply that ends it.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Frame<U> {
    Update(U),
    Reply(Box<Response>),
}

/// A step of a title play or a cast, as the update of a `Frame`.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct TitleStep {
    pub step: Box<AttemptEvent>,
}

/// What one kind of `Response` carries, for a client that knows which kind its request gets.
pub trait Reply: Sized {
    /// What `response` carries, or `response` itself when it is another kind.
    fn from_response(response: Response) -> Result<Self, Box<Response>>;
}

macro_rules! replies {
    ($($reply:ty => $kind:ident { $($field:ident),+ }),* $(,)?) => {$(
        impl Reply for $reply {
            fn from_response(response: Response) -> Result<Self, Box<Response>> {
                match response {
                    Response::$kind { $($field),+ } => Ok(replies!(@take $($field),+)),
                    other => Err(Box::new(other)),
                }
            }
        }
    )*};
    (@take $field:ident) => { $field };
    (@take $($field:ident),+) => { ($($field),+) };
}

replies! {
    (String, u32, u32) => Hello { engine_version, wire, pid },
    SearchResult => Search { result },
    FilesReply => Files { files },
    Box<GetReply> => Get { reply },
    Box<PlayReply> => Play { reply },
    Vec<Job> => Jobs { jobs },
    Vec<Change> => Changed { changes },
    Vec<TitleCard> => Titles { titles },
    Box<TitlePage> => Title { title },
    Box<TitleSources> => Sources { sources },
    (Box<PlayReply>, Box<TitlePlayed>) => PlayTitle { reply, title },
    (Box<GetReply>, Box<TitlePlayed>) => GetTitle { reply, title },
    DeviceList => Devices { list },
    TvList => Tvs { list },
    Box<Cast> => Cast { cast },
    Box<Home> => Home { home },
    IndexerList => Indexers { list },
}

impl Reply for () {
    fn from_response(response: Response) -> Result<Self, Box<Response>> {
        match response {
            Response::Ok => Ok(()),
            other => Err(Box::new(other)),
        }
    }
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct FilesReply {
    pub id: String,
    pub name: Option<String>,
    pub total_size: u64,
    pub files: Vec<TorrentFile>,
    pub metadata_source: MetadataSource,
    pub elapsed_ms: u32,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct GetReply {
    pub outcome: GetOutcome,
    pub job: Job,
    /// Present for `--dry-run`, and when files are already known.
    pub plan: Option<DownloadPlan>,
    /// For `updated`, and for a `--dry-run` that would change the selection: the selection before this request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_selection: Option<Selection>,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct PlayReply {
    pub job: Job,
    /// One per requested file, in the request's order.
    pub streams: Vec<Stream>,
}

/// A file served over local HTTP while it downloads. Range requests fetch the bytes they ask for first.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Stream {
    pub index: u32,
    /// Relative to the torrent's folder, sanitized, as in `TorrentFile`.
    pub path: String,
    pub size: u64,
    pub url: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GetOutcome {
    Started,
    Queued,
    /// The download already existed with the same selection. Any `--max-size` became its cap.
    Existing,
    /// The download already existed, and its file selection changed.
    Updated,
    /// `--dry-run`: nothing was started.
    Planned,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct DownloadPlan {
    pub selected_files: u32,
    pub total_files: u32,
    pub selected_size: u64,
    pub destination: PathBuf,
    pub free_space: u64,
    /// Paths that already exist and would block the download.
    pub conflicts: Vec<PathBuf>,
    /// The size cap that applies, which for an existing download is its own.
    #[serde(default)]
    pub max_size: Option<u64>,
}

crate::words! {
    /// Where a torrent's file list came from.
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    pub enum MetadataSource {
        Download = "download",
        Cache = "cache",
        TorrentFile = "torrent_file",
        TorrentUrl = "torrent_url",
        Peers = "peers",
    }
}

crate::words! {
    /// What a pause, resume, remove, or verify did to one download.
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    pub enum ChangeResult {
        Paused = "paused",
        AlreadyPaused = "already_paused",
        AlreadyDone = "already_done",
        AlreadyStopped = "already_stopped",
        Resumed = "resumed",
        AlreadyRunning = "already_running",
        Removed = "removed",
        AlreadyRemoved = "already_removed",
        Checking = "checking",
    }
}

/// The result of a pause, resume, remove, or verify for one download.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Change {
    pub id: String,
    pub name: Option<String>,
    pub result: ChangeResult,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
    /// What `rm` deleted from disk: a play's folder.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deleted: Vec<PathBuf>,
    /// What `rm --delete` moved to the Trash: the files of a download in a folder the person chose.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub trashed: Vec<PathBuf>,
    /// What `rm` was to delete and left.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kept: Vec<Kept>,
}

impl Change {
    /// What happened to download `id`, named `name`, with nothing deleted, moved, or left.
    pub fn new(id: String, name: Option<String>, result: ChangeResult) -> Self {
        Self { id, name, result, path: None, deleted: Vec::new(), trashed: Vec::new(), kept: Vec::new() }
    }
}

/// What a person does to downloads, as the requests `Pause`, `Resume`, `Remove` and `Verify`,
/// which each answer with `Changed`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum JobAction {
    Pause,
    Resume,
    Remove,
    Verify,
}

/// A file or folder `rm` was to delete or move to the Trash and left, and why.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Kept {
    pub path: PathBuf,
    pub reason: String,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "event")]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub enum Event {
    /// The first event of every watch: the current state of each watched download.
    Snapshot {
        jobs: Vec<Job>,
    },
    Job {
        job: Box<Job>,
    },
    Removed {
        id: String,
    },
    /// Sent when nothing changed for a while, so watchers know the engine is alive.
    Heartbeat {
        at: i64,
    },
    /// A streaming search's results so far. `pending` names the sources that have not answered.
    SearchUpdate {
        result: Box<SearchResult>,
        #[serde(default)]
        pending: Vec<String>,
    },
}

/// Encodes one frame: a 4-byte big-endian length, then the JSON body.
pub fn encode_frame<T: Serialize>(message: &T) -> Result<Vec<u8>, serde_json::Error> {
    let body = serde_json::to_vec(message)?;
    let mut frame = Vec::with_capacity(4 + body.len());
    frame.extend_from_slice(&(body.len() as u32).to_be_bytes());
    frame.extend_from_slice(&body);
    Ok(frame)
}

/// The length of the body that follows a frame's 4-byte `header`, refused over `MAX_FRAME`.
pub fn frame_len(header: [u8; 4]) -> io::Result<usize> {
    let len = u32::from_be_bytes(header) as usize;
    if len > MAX_FRAME {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("a {len}-byte frame is over the {MAX_FRAME}-byte limit"),
        ));
    }
    Ok(len)
}

pub fn decode_frame<T: DeserializeOwned>(body: &[u8]) -> io::Result<T> {
    serde_json::from_slice(body).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

/// Reads one frame, or `None` when the stream ends before the next frame starts.
pub fn read_frame<T: DeserializeOwned>(r: &mut impl Read) -> io::Result<Option<T>> {
    let mut header = [0; 4];
    let first = loop {
        match r.read(&mut header[..1]) {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            other => break other?,
        }
    };
    if first == 0 {
        return Ok(None);
    }
    r.read_exact(&mut header[1..])?;
    let mut body = vec![0; frame_len(header)?];
    r.read_exact(&mut body)?;
    decode_frame(&body).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_paired_device_may_not_stop_the_engine_manage_devices_or_name_a_path_on_its_machine() {
        let file = || Target::TorrentFile(PathBuf::from("/srv/films/sintel.torrent"));
        let prefix = || Target::Prefix("9b5212".into());
        let get = |target, dir: Option<&str>| {
            Request::Get(GetRequest {
                target,
                dir: dir.map(PathBuf::from),
                files: vec![],
                max_size: None,
                dry_run: false,
            })
        };
        let cast = |target| {
            Request::Cast(CastRequest {
                tv: None,
                target,
                source: None,
                file: None,
                video: None,
                subtitle: None,
                start_at: None,
            })
        };
        let folder = Some("only the machine that runs the engine can choose the folder a download goes to");
        let torrent = Some("the engine reads a .torrent file on its own machine, so another machine cannot name one");
        let stop = Some("only the machine that runs the engine can stop it");
        let devices = Some("only the machine that runs the engine can list, add, or remove devices");
        let cases = [
            ("hello", Request::Hello, None),
            ("status", Request::Status { refs: vec![] }, None),
            ("remove with its files", Request::Remove { refs: vec!["9b5212".into()], delete: true }, None),
            ("get into the engine's folder", get(prefix(), None), None),
            (
                "files of a magnet",
                Request::Files { target: Target::Magnet("magnet:?xt=urn:btih:9b52".into()), timeout_ms: 1 },
                None,
            ),
            ("cast a download", cast(prefix()), None),
            ("get into a folder", get(prefix(), Some("/home/ada/.ssh")), folder),
            (
                "play into a folder",
                Request::Play(PlayRequest { target: prefix(), dir: Some("/tmp".into()), files: vec![0] }),
                folder,
            ),
            ("get a .torrent file", get(file(), None), torrent),
            ("files of a .torrent file", Request::Files { target: file(), timeout_ms: 1 }, torrent),
            ("cast a .torrent file", cast(file()), torrent),
            ("stop", Request::Shutdown { asked: true }, stop),
            ("make way for another version", Request::Shutdown { asked: false }, stop),
            ("list devices", Request::Devices, devices),
            ("add a device", Request::AddDevice, devices),
            ("remove a device", Request::RemoveDevice { id: "3f9a0c2e".into() }, devices),
            ("set the password", Request::SetPassword { password: crate::Password::new("hunter2") }, devices),
            ("list indexers", Request::Indexers, None),
            (
                "add an indexer",
                Request::AddIndexer { url: "http://127.0.0.1:9696".into(), name: None, key: crate::ApiKey::new("k3y") },
                None,
            ),
            ("remove an indexer", Request::RemoveIndexer { name: "filelist".into() }, None),
            (
                "follow a player",
                Request::Follow { video: "tt0063350".parse().unwrap(), release: None, socket: "/tmp/mpv".into() },
                Some("only a player on the machine that runs the engine can be followed"),
            ),
        ];
        for (what, request, refused) in cases {
            let error = request.refused_to_device();
            assert_eq!(error.as_ref().map(|error| error.message.as_str()), refused, "{what}");
            assert!(error.is_none_or(|error| error.code == ErrorCode::LocalOnly), "{what}");
        }
    }

    #[test]
    fn a_search_without_stream_is_the_non_streaming_search() {
        let json = r#"{"op":"search","query":{"text":"arch","limit":10,"timeout_ms":6000}}"#;
        let Request::Search { query, stream } = serde_json::from_str(json).unwrap() else { panic!("not a search") };
        assert_eq!((query.text.as_str(), stream), ("arch", false));
    }

    #[test]
    fn a_title_play_steps_then_replies_in_frames_a_reader_tells_apart() {
        let check = AttemptEvent::Check { check: crate::watching::Check::FileList };
        let step = Frame::Update(TitleStep { step: Box::new(check) });
        let text = serde_json::to_string(&step).unwrap();
        assert_eq!(text, r#"{"step":{"type":"check","check":"file_list"}}"#);
        assert_eq!(serde_json::from_str::<Frame<TitleStep>>(&text).unwrap(), step);
        let reply: Frame<TitleStep> = serde_json::from_str(r#"{"type":"ok"}"#).unwrap();
        assert_eq!(reply, Frame::Reply(Box::new(Response::Ok)));
    }

    /// The requests each wire version added, the first entry holding every request of version 5.
    /// An engine cannot read a request newer than its version, and a client reuses an engine only
    /// of its own version.
    const ADDED: &[(u32, &[&str])] = &[
        (
            5,
            &[
                "hello",
                "search",
                "files",
                "get",
                "play",
                "status",
                "pause",
                "resume",
                "remove",
                "verify",
                "watch",
                "shutdown",
                "titles",
                "title",
                "sources",
                "play_title",
                "get_title",
            ],
        ),
        (6, &["devices", "add_device", "remove_device"]),
        (7, &["home"]),
        (8, &["tvs", "cast", "cast_control"]),
        // `get` and `play` stopped carrying the max size: the engine reads config.yaml itself.
        (9, &[]),
        // The engine follows the player `torrential play` opens, to keep its place.
        (10, &["follow"]),
        // Each request is a POST to the engine's HTTP port, which says the client's version.
        (11, &[]),
        // Torznab indexers are added, listed and removed through the engine, which may be on a server.
        (12, &["indexers", "add_indexer", "remove_indexer"]),
        // A browser may sign in with a password in place of a code.
        (13, &["set_password"]),
    ];

    #[test]
    fn a_new_request_comes_with_a_new_wire_version() {
        let unknown = serde_json::from_str::<Request>(r#"{"op": "?"}"#).unwrap_err().to_string();
        let listed = unknown.split_once("expected one of ").map(|(_, ops)| ops).unwrap_or_default();
        let listed = listed.split(" at line").next().unwrap_or_default();
        let ops: std::collections::BTreeSet<&str> = listed.split(", ").map(|op| op.trim_matches('`')).collect();
        let added: std::collections::BTreeSet<&str> = ADDED.iter().flat_map(|(_, ops)| ops.iter().copied()).collect();
        assert_eq!(ops, added, "a new request goes in ADDED under a new wire version");
        assert_eq!(ADDED.last().map(|(version, _)| *version), Some(WIRE_VERSION));
    }

    #[test]
    fn a_device_list_reads_as_one_flat_document() {
        let list = Response::Devices { list: crate::DeviceList::default() };
        let text = serde_json::to_string(&list).unwrap();
        assert_eq!(text, r#"{"type":"devices","devices":[],"offer":null,"unreachable":null,"password":false}"#);
        assert_eq!(serde_json::from_str::<Response>(&text).unwrap(), list);
        let remove = serde_json::to_value(Request::RemoveDevice { id: "3f9a0c2e".into() }).unwrap();
        assert_eq!(remove, serde_json::json!({"op": "remove_device", "id": "3f9a0c2e"}));
    }

    #[test]
    fn a_stop_from_torrential_0_4_and_one_for_it_read_both_ways() {
        #[derive(Debug, PartialEq, Deserialize)]
        #[serde(rename_all = "snake_case", tag = "op")]
        enum Before05 {
            Shutdown,
        }
        let asked = serde_json::to_string(&Request::Shutdown { asked: true }).unwrap();
        assert_eq!(asked, r#"{"op":"shutdown","asked":true}"#);
        assert_eq!(serde_json::from_str::<Before05>(&asked).unwrap(), Before05::Shutdown);
        let old: Request = serde_json::from_str(r#"{"op":"shutdown"}"#).unwrap();
        assert_eq!(old, Request::Shutdown { asked: false });
    }

    #[test]
    fn frames_round_trip_and_end_cleanly() {
        let mut buf = encode_frame(&Request::Shutdown { asked: true }).unwrap();
        buf.extend(encode_frame(&Response::Ok).unwrap());
        let mut cursor = io::Cursor::new(buf);
        assert_eq!(read_frame::<Request>(&mut cursor).unwrap(), Some(Request::Shutdown { asked: true }));
        assert_eq!(read_frame::<Response>(&mut cursor).unwrap(), Some(Response::Ok));
        assert_eq!(read_frame::<Response>(&mut cursor).unwrap(), None);
    }

    #[test]
    fn a_stream_cut_inside_a_frame_is_an_error() {
        let frame = encode_frame(&Request::Shutdown { asked: true }).unwrap();
        for cut in [2, 7] {
            let err = read_frame::<Request>(&mut io::Cursor::new(&frame[..cut])).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::UnexpectedEof, "cut at {cut}");
        }
    }

    #[test]
    fn oversized_frames_are_refused_before_allocating() {
        let err = read_frame::<Request>(&mut io::Cursor::new(u32::MAX.to_be_bytes().to_vec())).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn a_reply_takes_only_its_own_kind_of_response() {
        let jobs = Response::Jobs { jobs: Vec::new() };
        assert_eq!(Vec::<Job>::from_response(jobs.clone()), Ok(Vec::new()));
        assert_eq!(<()>::from_response(jobs.clone()), Err(Box::new(jobs)));
        assert_eq!(<()>::from_response(Response::Ok), Ok(()));
    }

    #[test]
    fn frames_carry_a_big_endian_length() {
        let frame = encode_frame(&Response::Ok).unwrap();
        assert_eq!(&frame[..4], &[0, 0, 0, 13]);
        assert_eq!(&frame[4..], br#"{"type":"ok"}"#);
    }
}
