use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::de::DeserializeOwned;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt};
use torrential_core::protocol::{
    Change, FilesReply, Frame, GetOutcome, GetReply, GetRequest, PlayReply, PlayRequest, Request, Response, Stream,
    TitleStep, WIRE_VERSION, decode_frame, frame_len,
};
use torrential_core::{Display, Error, ErrorCode, InfoHash, Job, JobStatus, Preferences, Selection, Target};

use super::admission::GIB;
use super::engine_port::{Engine, EngineEvent, EnginePort};
use super::fake::{self, Swarm};
use super::metainfo::{MetaFile, Metainfo, ParseTorrent};
use super::owner::deleter::TrashPause;
use super::owner::plays::{IDLE_AFTER, Plays};
use super::owner::trash::Trash;
use super::owner::{Command, Ended, OwnerConfig};
use super::search_port::SearchPort;
use super::store::Store;
use super::titles::Timing;
use super::titles::catalog_port::{self, CatalogPort};
use super::{Listen, Ports, Running, server, start};
use crate::disk::{FakeDisk, Space};
use crate::ffmpeg::Tools;
use crate::ffmpeg::fetch::{Fetch, Ffmpeg};

const ROOMY: Space = Space { device: 1, total: 1000 * GIB, free: 500 * GIB };
/// Where the engine writes the token of this user's torrential.
const TOKEN_FILE: &str = "engine-token";

/// The frames of the engine's answer to a request from the command line.
type Frames = tokio::io::BufReader<tokio::net::TcpStream>;

/// The next frame of an answer, or `None` once the engine has closed it.
async fn next<T: DeserializeOwned>(frames: &mut Frames) -> Option<T> {
    let mut header = [0; 4];
    frames.read_exact(&mut header).await.ok()?;
    let mut body = vec![0; frame_len(header).unwrap()];
    frames.read_exact(&mut body).await.unwrap();
    Some(decode_frame(&body).unwrap())
}
const GIB_PIECE: u64 = GIB / 1024;
const STALL: Duration = Duration::from_secs(1);
const WRITES_STOP_WITHIN: Duration = Duration::from_secs(1);
const TIMING: Timing = Timing {
    file_list: Duration::from_millis(500),
    first_bytes: Duration::from_millis(500),
    budget: Duration::from_secs(20),
    home: Duration::from_millis(300),
};

struct Harness {
    dir: tempfile::TempDir,
    running: Running,
    swarm: Swarm,
    disk: FakeDisk,
    search: fake::Search,
    outside: Outside,
}

/// What the web app's API reaches outside the engine, and how long a title play waits, which a
/// test sets.
#[derive(Clone)]
struct Outside {
    /// Where the engine finds ffmpeg and ffprobe. Nowhere, until a test says.
    tools: Arc<Mutex<Tools>>,
    /// What the engine does with none. It fetches nothing, unless a test says where from.
    fetch: Fetch,
    subtitles: super::subtitle_port::Fake,
    catalog: Arc<dyn CatalogPort>,
    timing: Timing,
    /// Where searches for TVs go: nowhere that answers, unless a test runs a fake TV.
    tvs: super::cast::Find,
    /// What the plays folder holds, and how long a play no one streams keeps downloading.
    plays_max: u64,
    idle_after: Duration,
    /// Holds back some of the engine's events while it is closed.
    gate: Option<Gate>,
    /// What happens to a file between its check and its move to the Trash.
    trash_pause: TrashPause,
    /// The preferences in config.yaml.
    preferences: Preferences,
    /// The display the engine detected. None, as on a server.
    display: Option<Display>,
    /// A search in place of the harness's fake, which keeps its catalog's order.
    search: Option<Arc<dyn SearchPort>>,
    /// `server` and `public_address` in config.yaml.
    exposure: crate::config::Exposure,
}

impl Default for Outside {
    fn default() -> Self {
        Self {
            tools: Arc::default(),
            fetch: Fetch::Unavailable,
            subtitles: super::subtitle_port::Fake::default(),
            catalog: Arc::new(catalog_port::Fake::default()),
            timing: TIMING,
            tvs: super::cast::Find::At(std::net::SocketAddr::from(([127, 0, 0, 1], 9))),
            plays_max: 20 * GIB,
            idle_after: IDLE_AFTER,
            gate: None,
            trash_pause: TrashPause::default(),
            preferences: Preferences::default(),
            display: None,
            search: None,
            exposure: crate::config::Exposure::default(),
        }
    }
}

fn config(dir: &std::path::Path, outside: &Outside) -> OwnerConfig {
    OwnerConfig {
        default_dir: dir.join("downloads"),
        probe_dir: dir.join("probes"),
        max_active: super::MAX_ACTIVE,
        save_resume_every: Duration::from_millis(100),
        stall_after: STALL,
        writes_stop_within: WRITES_STOP_WITHIN,
        plays: Plays { root: dir.join("plays"), max: outside.plays_max, idle_after: outside.idle_after },
        trash: Trash::At(dir.join("trash")),
        deletion_pause: Duration::ZERO,
        trash_pause: outside.trash_pause.clone(),
    }
}

impl Harness {
    fn new() -> Self {
        Self::with_catalog(fake::isos())
    }

    fn with_catalog(catalog: Vec<torrential_core::Release>) -> Self {
        Self::with_search(fake::Search::new(catalog))
    }

    fn with_search(search: fake::Search) -> Self {
        Self::with_outside(search, Outside::default())
    }

    fn with_outside(search: fake::Search, outside: Outside) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let (swarm, disk) = (Swarm::new(0), FakeDisk::new(ROOMY));
        let engine: Box<dyn Engine> = match &outside.gate {
            Some(gate) => Box::new(Gated { port: fake::Engine::new(swarm.clone()), gate: gate.clone() }),
            None => Box::new(fake::Engine::new(swarm.clone())),
        };
        let running = Self::boot(&dir, engine, fake::parse, &disk, &search, &outside);
        Self { dir, running, swarm, disk, search, outside }
    }

    fn with_titles(catalog: Arc<dyn CatalogPort>) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let outside = Outside { catalog, ..Outside::default() };
        let (swarm, disk, search) = (Swarm::new(0), FakeDisk::new(ROOMY), fake::Search::new(fake::isos()));
        let running =
            Self::boot(&dir, Box::new(fake::Engine::new(swarm.clone())), fake::parse, &disk, &search, &outside);
        Self { dir, running, swarm, disk, search, outside }
    }

    fn with_engine(engine: impl FnOnce(&std::path::Path) -> Box<dyn Engine>, parse: ParseTorrent) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let outside = Outside::default();
        let (swarm, disk, search) = (Swarm::new(0), FakeDisk::new(ROOMY), fake::Search::new(fake::isos()));
        let running = Self::boot(&dir, engine(dir.path()), parse, &disk, &search, &outside);
        Self { dir, running, swarm, disk, search, outside }
    }

    fn seeded() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let outside = Outside::default();
        let mut store = Store::open(&super::db::connect(&dir.path().join("state.db")).unwrap()).unwrap();
        super::fake::fixture::seed(&mut store, &dir.path().join("downloads"), 0).unwrap();
        drop(store);
        let (swarm, disk, search) = (Swarm::new(0), FakeDisk::new(ROOMY), fake::Search::new(fake::isos()));
        let running =
            Self::boot(&dir, Box::new(fake::Engine::new(swarm.clone())), fake::parse, &disk, &search, &outside);
        Self { dir, running, swarm, disk, search, outside }
    }

    fn boot(
        dir: &tempfile::TempDir,
        engine: Box<dyn Engine>,
        parse: ParseTorrent,
        disk: &FakeDisk,
        search: &fake::Search,
        outside: &Outside,
    ) -> Running {
        let ports = Ports {
            engine,
            web_seeds: torrential_search::WebSeeds::new(&torrential_search::SearchConfig::default()).unwrap(),
            parse,
            search: outside.search.clone().unwrap_or_else(|| Arc::new(search.clone())),
            disk: Box::new(disk.clone()),
            machine: super::detector::Detector::detected(
                torrential_core::Machine {
                    os: torrential_core::Os::Linux,
                    display: outside.display,
                    arch: Some(torrential_core::Arch::X86_64),
                    language: None,
                },
                dir.path().join("downloads"),
                Arc::new(disk.clone()),
            ),
            preferences: Arc::new({
                let preferences = outside.preferences;
                move || preferences
            }),
            ffmpeg: Ffmpeg::new(
                Arc::new({
                    let tools = outside.tools.clone();
                    move || tools.lock().unwrap().clone()
                }),
                dir.path().join("ffmpeg"),
                outside.fetch.clone(),
            ),
            subtitles: Arc::new(outside.subtitles.clone()),
            catalog: outside.catalog.clone(),
            tvs: outside.tvs,
            indexers: super::indexers::Indexers::new(Harness::paths(dir), Harness::env(dir)).unwrap(),
        };
        let db = super::db::connect(&dir.path().join("state.db")).unwrap();
        let handle = tokio::runtime::Handle::current();
        let listen = Listen {
            ports: &[0],
            access: &dir.path().join(TOKEN_FILE),
            exposure: outside.exposure.clone(),
            news: None,
            branding: Default::default(),
        };
        start(&handle, &db, ports, config(dir.path(), outside), outside.timing, "0.1.0".into(), listen).unwrap()
    }

    /// The environment of an engine whose home is in `dir`.
    fn env(dir: &tempfile::TempDir) -> crate::env::Env {
        let home = dir.path().join("home").display().to_string();
        crate::env::Env::from_pairs([("HOME", home.as_str()), ("TORRENTIAL_HOME", home.as_str())])
    }

    fn paths(dir: &tempfile::TempDir) -> crate::paths::Paths {
        crate::paths::Paths::resolve(&Self::env(dir), 501, None).unwrap()
    }

    async fn crash_and_restart(self) -> Self {
        let Self { dir, running, swarm, disk, search, outside } = self;
        running.owner.abort();
        let _ = running.owner.await;
        drop(running.ctx);
        let running =
            Self::boot(&dir, Box::new(fake::Engine::new(swarm.clone())), fake::parse, &disk, &search, &outside);
        Self { dir, running, swarm, disk, search, outside }
    }

    async fn ask(&self, request: Request) -> Response {
        server::handle(&self.running.ctx, request).await
    }

    /// The token the engine wrote for this user's torrential.
    fn token(&self) -> String {
        crate::wire::Access::read(&self.dir.path().join(TOKEN_FILE)).unwrap().expect("a token file").token
    }

    /// Posts `request` to the engine's HTTP port as the command line does, with `token` when there
    /// is one, and returns the frames of the answer, or its status when it has none.
    async fn post_with(&self, token: Option<&str>, request: &Request) -> Result<Frames, u16> {
        let port = self.running.ctx.http_port;
        let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let body = serde_json::to_vec(request).unwrap();
        let bearer = token.map(|token| format!("Authorization: Bearer {token}\r\n")).unwrap_or_default();
        let head = format!(
            "POST {}?version=0.1.0&wire={WIRE_VERSION} HTTP/1.0\r\nHost: 127.0.0.1:{port}\r\n{bearer}\
             Content-Type: application/json\r\nContent-Length: {}\r\n\r\n",
            crate::wire::PATH,
            body.len()
        );
        stream.write_all(&[head.as_bytes(), &body].concat()).await.unwrap();
        let mut frames = tokio::io::BufReader::new(stream);
        let mut line = String::new();
        frames.read_line(&mut line).await.unwrap();
        let status = line.split(' ').nth(1).and_then(|code| code.parse().ok()).expect("an HTTP status");
        loop {
            line.clear();
            if frames.read_line(&mut line).await.unwrap() == 0 || line == "\r\n" {
                break;
            }
        }
        if status == 200 { Ok(frames) } else { Err(status) }
    }

    async fn post(&self, request: &Request) -> Frames {
        let token = self.token();
        self.post_with(Some(&token), request).await.unwrap_or_else(|status| panic!("the engine answered {status}"))
    }

    /// Asks over HTTP, as the command line does, and answers the reply that follows any steps.
    async fn ask_cli(&self, request: Request) -> Response {
        let mut frames = self.post(&request).await;
        loop {
            match next(&mut frames).await.expect("the engine answers") {
                Frame::Update(TitleStep { .. }) => {}
                Frame::Reply(response) => return *response,
            }
        }
    }

    async fn get(&self, target: Target, files: &[&str]) -> Result<GetReply, Error> {
        self.get_with(GetRequest {
            target,
            dir: Some(self.dir.path().join("downloads")),
            files: files.iter().map(|f| f.to_string()).collect(),
            max_size: None,
            dry_run: false,
        })
        .await
    }

    async fn get_with(&self, request: GetRequest) -> Result<GetReply, Error> {
        match self.ask(Request::Get(request)).await {
            Response::Get { reply } => Ok(*reply),
            Response::Error { error } => Err(error),
            other => panic!("unexpected {other:?}"),
        }
    }

    async fn play(&self, target: Target, files: &[u32]) -> Result<PlayReply, Error> {
        let request = PlayRequest { target, dir: Some(self.downloads()), files: files.to_vec() };
        match self.ask(Request::Play(request)).await {
            Response::Play { reply } => Ok(*reply),
            Response::Error { error } => Err(error),
            other => panic!("unexpected {other:?}"),
        }
    }

    async fn changes(&self, request: Request) -> Result<Vec<(String, String)>, Error> {
        match self.ask(request).await {
            Response::Changed { changes } => Ok(changes
                .into_iter()
                .map(|c: Change| (c.id[..6].to_string(), c.result.as_str().to_string()))
                .collect()),
            Response::Error { error } => Err(error),
            other => panic!("unexpected {other:?}"),
        }
    }

    async fn status(&self) -> Vec<Job> {
        match self.ask(Request::Status { refs: Vec::new() }).await {
            Response::Jobs { jobs } => jobs,
            other => panic!("unexpected {other:?}"),
        }
    }

    async fn states(&self) -> Vec<&'static str> {
        self.status().await.iter().map(|j| j.status.name()).collect()
    }

    async fn until(&self, what: &str, done: impl Fn(&[Job]) -> bool) -> Vec<Job> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let jobs = self.status().await;
            if done(&jobs) {
                return jobs;
            }
            assert!(Instant::now() < deadline, "timed out waiting until {what}: {jobs:#?}");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    async fn files(&self, prefix: &str) -> FilesReply {
        match self.ask(Request::Files { target: Target::Prefix(prefix.into()), timeout_ms: 1_000 }).await {
            Response::Files { files } => files,
            other => panic!("unexpected {other:?}"),
        }
    }

    async fn file_bytes(&self, t: &fake::TorrentFile) -> Vec<u64> {
        self.files(&prefix(t)).await.files.iter().map(|f| f.verified).collect()
    }

    fn torrent_file(&self, torrent: &fake::TorrentFile) -> Target {
        let path = self.dir.path().join(format!("{}.torrent", torrent.name));
        std::fs::write(&path, torrent.bytes()).unwrap();
        Target::TorrentFile(path)
    }

    fn downloads(&self) -> PathBuf {
        self.dir.path().join("downloads")
    }

    /// The folder the first play of `t` downloads into.
    fn play_folder(&self, t: &fake::TorrentFile) -> PathBuf {
        self.dir.path().join("plays").join(format!("{}-0", &t.info_hash.id().to_hex()[..16]))
    }
}

/// Holds back some of an engine's events while it is closed.
#[derive(Clone)]
struct Gate {
    state: Arc<Mutex<(bool, Vec<EngineEvent>)>>,
    holds: fn(&EngineEvent) -> bool,
}

impl Default for Gate {
    fn default() -> Self {
        Self::holding(|event| matches!(event, EngineEvent::Paused { .. }))
    }
}

impl Gate {
    fn holding(holds: fn(&EngineEvent) -> bool) -> Self {
        Self { state: Arc::default(), holds }
    }

    fn close(&self) {
        self.state.lock().unwrap().0 = true;
    }

    fn open(&self) {
        self.state.lock().unwrap().0 = false;
    }

    fn held(&self) -> usize {
        self.state.lock().unwrap().1.len()
    }

    async fn until_held(&self, n: usize) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while self.held() < n {
            assert!(Instant::now() < deadline, "the engine never sent the event");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

struct Gated<E> {
    port: E,
    gate: Gate,
}

impl<E: Engine> Engine for Gated<E> {
    fn port(&mut self) -> &mut dyn EnginePort {
        self.port.port()
    }

    fn notify(&mut self, wake: Box<dyn Fn() + Send + Sync>) -> bool {
        self.port.notify(wake)
    }

    fn poll(&mut self, max_wait: Duration) -> Vec<EngineEvent> {
        let events = self.port.poll(max_wait);
        let (closed, held) = &mut *self.gate.state.lock().unwrap();
        if !*closed {
            return held.drain(..).chain(events).collect();
        }
        let (kept, others): (Vec<_>, Vec<_>) = events.into_iter().partition(self.gate.holds);
        held.extend(kept);
        others
    }
}

fn torrent(n: u8, name: &str, files: &[(&str, u64)]) -> fake::TorrentFile {
    fake::TorrentFile {
        info_hash: InfoHash::V1([n; 20]),
        name: name.into(),
        files: files.iter().map(|(p, s)| (p.to_string(), *s)).collect(),
    }
}

fn magnet(torrent: &fake::TorrentFile) -> Target {
    Target::Magnet(format!("magnet:?xt=urn:btih:{}&dn={}", torrent.info_hash.id().to_hex(), torrent.name))
}

fn prefix(t: &fake::TorrentFile) -> String {
    t.info_hash.id().to_hex()[..6].to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn every_command_answers_usage_for_a_title() {
    let h = Harness::new();
    let film = || Target::Title("tt0063350".parse().unwrap());
    let refs = || vec!["tt0903747:3:5".to_string()];
    let requests = [
        Request::Get(GetRequest { target: film(), dir: None, files: Vec::new(), max_size: None, dry_run: false }),
        Request::Play(PlayRequest { target: film(), dir: None, files: Vec::new() }),
        Request::Files { target: film(), timeout_ms: 1_000 },
        Request::Status { refs: refs() },
        Request::Pause { refs: refs() },
        Request::Resume { refs: refs(), all: false },
        Request::Remove { refs: refs(), delete: false },
        Request::Verify { reference: "tt0903747:3:5".into(), repair: false },
    ];
    let mut answers = Vec::new();
    for request in requests {
        match h.ask(request).await {
            Response::Error { error } => answers.push((error.code, error.message)),
            other => panic!("unexpected {other:?}"),
        }
    }
    let usage = |command: &str, title: &str| {
        (ErrorCode::Usage, format!("{command} takes a torrent, not a title such as {title}"))
    };
    assert_eq!(
        answers,
        [
            usage("get", "tt0063350"),
            usage("play", "tt0063350"),
            usage("files", "tt0063350"),
            usage("status", "tt0903747:3:5"),
            usage("pause", "tt0903747:3:5"),
            usage("resume", "tt0903747:3:5"),
            usage("rm", "tt0903747:3:5"),
            usage("verify", "tt0903747:3:5"),
        ]
    );
}

/// macOS has a program it has not seen before wait to open ~/Downloads until the person answers
/// a prompt. Opening a FIFO to read waits the same way, until something opens it to write.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn the_engine_answers_while_a_download_folder_keeps_a_get_waiting() {
    let h = Harness::new();
    let prompt = h.disk.stall(h.downloads(), h.dir.path().join("prompt"));
    let film = torrent(1, "film", &[("film.mkv", GIB)]);
    let request = GetRequest {
        target: magnet(&film),
        dir: Some(h.downloads()),
        files: Vec::new(),
        max_size: None,
        dry_run: false,
    };
    let ctx = h.running.ctx.clone();
    let waiting = tokio::spawn(async move { server::handle(&ctx, Request::Get(request)).await });
    tokio::time::sleep(Duration::from_millis(300)).await;
    let asked = Instant::now();
    let answered = tokio::time::timeout(Duration::from_secs(3), h.status()).await;
    let took = asked.elapsed();
    assert!(answered.is_ok() && took < Duration::from_secs(2), "status took {took:?} while get waited for the folder");
    match waiting.await.unwrap() {
        Response::Error { error } => assert_eq!(
            (error.code, error.message),
            (ErrorCode::StorageError, format!("torrential is waiting for access to {}", h.downloads().display()))
        ),
        other => panic!("unexpected {other:?}"),
    }
    prompt.release();
    assert_eq!(h.get(magnet(&film), &[]).await.unwrap().outcome, GetOutcome::Started);
}

/// A network share that dropped, or a disk gone to sleep, leaves every call in its folder waiting.
/// Each command that looks in a folder that answered before and then stopped says it is waiting
/// for it, a download there starts once it answers, and the engine answers everyone else.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_folder_that_stops_answering_holds_up_only_what_needs_it() {
    let h = Harness::new();
    h.swarm.set_rate(100 * GIB);
    let share = h.dir.path().join("share");
    let into = |target| GetRequest { dir: Some(share.clone()), ..request(&h, target) };
    let (iso, film) = (torrent(30, "arch.iso", &[("arch.iso", GIB)]), torrent(31, "film", &[("film.mkv", GIB)]));
    h.get_with(into(h.torrent_file(&iso))).await.unwrap();
    h.until("done", |jobs| jobs[0].status.name() == "done").await;
    h.disk.file(share.join("arch.iso"), GIB);
    h.get_with(into(h.torrent_file(&film))).await.unwrap();
    h.changes(Request::Pause { refs: vec![prefix(&film)] }).await.unwrap();
    let waiting = Err((ErrorCode::StorageError, format!("torrential is waiting for access to {}", share.display())));
    fn answer<T>(answer: Result<T, Error>) -> Result<(), (ErrorCode, String)> {
        answer.map(drop).map_err(|e| (e.code, e.message))
    }
    let stalls = std::cell::Cell::new(0);
    let stall = || {
        stalls.set(stalls.get() + 1);
        h.disk.stall(&share, h.dir.path().join(format!("stall-{}", stalls.get())))
    };
    let answers_at_once = || async {
        let asked = Instant::now();
        h.status().await;
        assert!(asked.elapsed() < Duration::from_millis(500), "status took {:?}", asked.elapsed());
    };

    let stalled = stall();
    assert_eq!(answer(h.get(Target::Prefix(prefix(&iso)), &[]).await), waiting, "get of a download there");
    answers_at_once().await;
    drop(stalled);
    let stalled = stall();
    let verify = Request::Verify { reference: prefix(&iso), repair: false };
    assert_eq!(answer(h.changes(verify).await), waiting, "verify");
    drop(stalled);
    let stalled = stall();
    let rm = Request::Remove { refs: vec![prefix(&iso)], delete: true };
    assert_eq!(answer(h.changes(rm).await), waiting, "rm --delete");
    drop(stalled);
    let stalled = stall();
    let other = torrent(32, "other", &[("other.mkv", GIB)]);
    assert_eq!(answer(h.get_with(into(h.torrent_file(&other))).await), waiting, "get of a new download there");
    answers_at_once().await;
    drop(stalled);

    let stalled = stall();
    let resumed = h.changes(Request::Resume { refs: vec![prefix(&film)], all: false }).await.unwrap();
    assert_eq!(resumed, [(prefix(&film), "resumed".into())]);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(h.states().await, ["done", "queued"], "the download there waits to start");
    drop(stalled);
    h.until("it starts once the folder answers", |jobs| jobs[1].status.name() != "queued").await;

    let _stalled = stall();
    let started = h.get(h.torrent_file(&other), &[]).await.unwrap();
    assert_eq!(started.outcome, GetOutcome::Started, "a download elsewhere counts the one there once it answers");
    answers_at_once().await;
}

/// A file list that comes while its download's folder does not answer waits with nothing
/// selected, and the download goes on by itself once the folder answers.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_file_list_that_comes_while_the_folder_does_not_answer_downloads_once_it_does() {
    let gate = Gate::holding(|event| matches!(event, EngineEvent::Metadata { .. }));
    let outside = Outside { gate: Some(gate.clone()), ..Outside::default() };
    let h = Harness::with_outside(fake::Search::new(vec![]), outside);
    let film = torrent(33, "film", &[("film.mkv", GIB)]);
    h.swarm.publish(film.clone());
    h.swarm.set_rate(GIB);
    gate.close();
    h.get(magnet(&film), &[]).await.unwrap();
    gate.until_held(1).await;
    let stalled = h.disk.stall(h.downloads(), h.dir.path().join("stall"));
    gate.open();
    let jobs = h.until("its file list is here", |jobs| jobs[0].name.is_some()).await;
    assert_eq!(
        (jobs[0].status.name(), jobs[0].progress.verified),
        ("metadata", 0),
        "nothing downloads into a folder that does not answer"
    );
    drop(stalled);
    h.until("it downloads once the folder answers", |jobs| jobs[0].status.name() == "done").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_download_running_at_a_crash_carries_on_when_the_engine_starts_again() {
    let h = Harness::new();
    let film = torrent(1, "film", &[("film.mkv", GIB)]);
    let reply = h.get(magnet(&film), &[]).await.unwrap();
    assert_eq!(reply.outcome, GetOutcome::Started);
    let h = h.crash_and_restart().await;
    let jobs = h.status().await;
    assert_eq!(jobs.len(), 1);
    assert_eq!((jobs[0].id, jobs[0].status.name()), (film.info_hash.id(), "metadata"));
    assert_eq!(
        h.changes(Request::Resume { refs: vec![prefix(&film)], all: false }).await.unwrap(),
        [("010101".into(), "already_running".into())]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn crashes_in_a_row_bring_back_running_downloads_and_leave_paused_ones_paused() {
    let h = Harness::new();
    let (film, show) = (torrent(2, "film", &[("film.mkv", GIB)]), torrent(3, "show", &[("show.mkv", GIB)]));
    h.get(magnet(&film), &[]).await.unwrap();
    h.get(magnet(&show), &[]).await.unwrap();
    h.changes(Request::Pause { refs: vec![prefix(&show)] }).await.unwrap();
    let h = h.crash_and_restart().await.crash_and_restart().await;
    assert_eq!(h.states().await, ["metadata", "paused"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_finished_download_is_done_and_stays_done_after_a_restart() {
    let h = Harness::new();
    h.swarm.set_rate(100 * GIB);
    let iso = torrent(2, "arch.iso", &[("arch.iso", GIB)]);
    h.get(h.torrent_file(&iso), &[]).await.unwrap();
    let jobs = h.until("done", |jobs| jobs[0].status.name() == "done").await;
    assert_eq!(jobs[0].progress.verified, GIB);
    assert_eq!(jobs[0].path, Some(h.downloads().join("arch.iso")));
    let h = h.crash_and_restart().await;
    assert_eq!(h.states().await, ["done"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn get_rechecks_a_finished_download_only_when_a_file_is_gone() {
    let h = Harness::new();
    h.swarm.set_rate(100 * GIB);
    let iso = torrent(2, "arch.iso", &[("arch.iso", GIB)]);
    h.get(h.torrent_file(&iso), &[]).await.unwrap();
    h.until("done", |jobs| jobs[0].status.name() == "done").await;
    h.disk.file(h.downloads().join("arch.iso"), GIB);
    let intact = h.get(Target::Prefix(prefix(&iso)), &[]).await.unwrap();
    h.disk.file(h.downloads().join("arch.iso"), GIB / 2);
    let cut = h.get(Target::Prefix(prefix(&iso)), &[]).await.unwrap();
    assert_eq!((intact.outcome, intact.job.progress.verified), (GetOutcome::Existing, GIB));
    assert!(matches!(cut.outcome, GetOutcome::Started | GetOutcome::Queued), "{:?}", cut.outcome);
    assert_eq!(cut.job.progress.verified, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn adding_a_file_to_a_finished_download_keeps_its_progress() {
    let h = Harness::new();
    h.swarm.set_rate(100 * GIB);
    let film = torrent(5, "film", &[("film.mkv", GIB), ("film.srt", 50_000)]);
    h.get(h.torrent_file(&film), &["film.mkv"]).await.unwrap();
    h.until("done", |jobs| jobs[0].status.name() == "done").await;
    h.disk.file(h.downloads().join("film/film.mkv"), GIB);
    let both = h.get(Target::Prefix(prefix(&film)), &["film.mkv", "film.srt"]).await.unwrap();
    assert_eq!((both.outcome, both.job.progress.verified), (GetOutcome::Updated, GIB));
}

#[tokio::test(flavor = "multi_thread")]
async fn get_is_idempotent_and_reports_a_changed_selection() {
    let h = Harness::new();
    let film = torrent(3, "film", &[("film.mkv", GIB), ("film.srt", 50_000), ("extras.mkv", GIB)]);
    h.swarm.publish(film.clone());
    assert_eq!(h.get(magnet(&film), &[]).await.unwrap().outcome, GetOutcome::Started);
    h.until("metadata arrived", |jobs| jobs[0].progress.size.is_some()).await;
    let again = h.get(magnet(&film), &[]).await.unwrap();
    assert_eq!(again.outcome, GetOutcome::Existing);
    let updated = h.get(Target::Prefix(prefix(&film)), &["film.*"]).await.unwrap();
    assert_eq!(updated.outcome, GetOutcome::Updated);
    assert_eq!(updated.previous_selection, Some(Selection::All));
    assert_eq!(updated.job.selection, Selection::Patterns(vec!["film.*".into()]));
    assert_eq!(updated.job.progress.size, Some(GIB + 50_000));
    assert_eq!(h.status().await.len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn pause_and_rm_are_idempotent_and_rm_keeps_the_path() {
    let h = Harness::new();
    let iso = torrent(4, "arch.iso", &[("arch.iso", GIB)]);
    h.get(h.torrent_file(&iso), &[]).await.unwrap();
    let id = prefix(&iso);
    let pause = || Request::Pause { refs: vec![id.clone()] };
    assert_eq!(h.changes(pause()).await.unwrap(), [(id.clone(), "paused".into())]);
    assert_eq!(h.changes(pause()).await.unwrap(), [(id.clone(), "already_paused".into())]);
    assert_eq!(h.states().await, ["paused"]);
    let rm = || Request::Remove { refs: vec![id.clone()], delete: false };
    let Response::Changed { changes } = h.ask(rm()).await else { panic!("expected changes") };
    assert_eq!(
        (changes[0].result.as_str(), changes[0].path.clone()),
        ("removed", Some(h.downloads().join("arch.iso")))
    );
    let Response::Changed { changes } = h.ask(rm()).await else { panic!("expected changes") };
    assert_eq!(
        (changes[0].result.as_str(), changes[0].path.clone()),
        ("already_removed", Some(h.downloads().join("arch.iso")))
    );
    assert!(h.status().await.is_empty());
    let unknown = h.changes(Request::Remove { refs: vec!["abcdef".into()], delete: false }).await.unwrap_err();
    assert_eq!(unknown.code, ErrorCode::NotFound);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_ambiguous_prefix_lists_the_candidates() {
    let mut catalog = fake::isos();
    let mut twin = catalog[1].clone();
    twin.id = torrential_core::ReleaseId::Torrent("e3a1c4aaaa000000000000000000000000000000".parse().unwrap());
    twin.name = "Ubuntu 24.04.5 desktop (repack)".into();
    catalog.push(twin);
    let h = Harness::with_catalog(catalog);
    let Response::Search { result } =
        h.ask(Request::Search { query: torrential_core::SearchQuery::new("ubuntu"), stream: false }).await
    else {
        panic!("expected results")
    };
    assert_eq!(result.releases.len(), 2);
    let err = h.get(Target::Prefix("e3a1".into()), &[]).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::AmbiguousRef);
    let Some(torrential_core::error::Details::Candidates(candidates)) = err.details else {
        panic!("expected candidates")
    };
    let ids: Vec<&str> = candidates.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, ["e3a1f0", "e3a1c4"]);
    assert_eq!(h.get(Target::Prefix("e3a1f0".into()), &[]).await.unwrap().outcome, GetOutcome::Started);
}

#[tokio::test(flavor = "multi_thread")]
async fn disk_size_and_conflicting_directories_refuse_a_download() {
    let h = Harness::new();
    let big = torrent(5, "big", &[("a.bin", 40 * GIB), ("b.bin", 20 * GIB)]);
    let err = h.get(h.torrent_file(&big), &[]).await.unwrap_err();
    assert_eq!(
        (err.code, err.message.as_str()),
        (ErrorCode::TooLarge, "the selection is 60.0 GiB, over the 50 GiB cap")
    );
    let raised = GetRequest { max_size: Some(60 * GIB), ..request(&h, h.torrent_file(&big)) };
    h.disk.set_free(69 * GIB);
    let err = h.get_with(raised.clone()).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::DiskFull);
    assert_eq!(err.details, Some(torrential_core::error::Details::Space { required: 70 * GIB, available: 69 * GIB }));
    h.disk.set_free(500 * GIB);
    h.disk.directory(h.downloads().join("big").join("b.bin"));
    let err = h.get_with(raised.clone()).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::PathConflict);
    assert_eq!(
        err.details,
        Some(torrential_core::error::Details::Paths(vec![
            h.downloads().join("big").join("b.bin").display().to_string()
        ]))
    );
    assert!(h.status().await.is_empty());
    let only_a = GetRequest { files: vec!["a.bin".into()], ..raised };
    assert_eq!(h.get_with(only_a).await.unwrap().outcome, GetOutcome::Started);
}

#[tokio::test(flavor = "multi_thread")]
async fn existing_files_need_only_unallocated_space_and_are_not_assumed_verified() {
    let h = Harness::new();
    h.disk.set_free(12 * GIB);
    let first = torrent(52, "first", &[("a.bin", 10 * GIB)]);
    h.disk.file(h.downloads().join("first/a.bin"), 9 * GIB);
    let reply = h.get(h.torrent_file(&first), &[]).await.unwrap();
    assert_eq!(reply.outcome, GetOutcome::Started);
    assert_eq!(reply.job.progress.verified, 0, "only the engine's hash check can verify data");

    // The first download needs 1 GiB, not another 10 GiB. The second learns
    // its files from a magnet, exercising admission after metadata arrives too.
    let second = torrent(53, "second", &[("b.bin", 10 * GIB)]);
    h.disk.file(h.downloads().join("second/b.bin"), 9 * GIB);
    h.swarm.publish(second.clone());
    h.get(magnet(&second), &[]).await.unwrap();
    let jobs = h
        .until("both downloads are admitted", |jobs| {
            jobs.iter().all(|j| j.status.name() == "downloading" || j.status.name() == "error")
        })
        .await;
    assert!(jobs.iter().all(|j| j.status.name() == "downloading"), "{jobs:#?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_symbolic_link_stops_a_download_when_its_file_list_arrives_or_before_it_starts() {
    let h = Harness::new();
    let film = torrent(44, "film", &[("film.mkv", GIB)]);
    h.swarm.publish(film.clone());
    h.disk.link(h.downloads().join("film"));
    h.get(magnet(&film), &[]).await.unwrap();
    let jobs = h.until("the file list arrived", |jobs| jobs[0].status.name() == "error").await;
    let JobStatus::Error { error } = &jobs[0].status else { unreachable!() };
    assert_eq!(
        error.message,
        format!(
            "{} is a symbolic link, and torrential writes only inside {}",
            h.downloads().join("film").display(),
            h.downloads().display()
        )
    );
    h.changes(Request::Remove { refs: vec![prefix(&film)], delete: false }).await.unwrap();

    let busy: Vec<fake::TorrentFile> = (45..48).map(|n| torrent(n, &format!("busy{n}"), &[("f", GIB)])).collect();
    for t in &busy {
        h.get(h.torrent_file(t), &[]).await.unwrap();
    }
    let set = torrent(48, "set", &[("a.bin", GIB), ("docs/b.bin", GIB)]);
    assert_eq!(h.get(h.torrent_file(&set), &[]).await.unwrap().outcome, GetOutcome::Queued);
    h.disk.link(h.downloads().join("set").join("docs"));
    h.changes(Request::Remove { refs: vec![prefix(&busy[0])], delete: false }).await.unwrap();
    let jobs = h.until("the queued download stopped", |jobs| jobs[2].status.name() != "queued").await;
    let JobStatus::Error { error } = &jobs[2].status else { panic!("{jobs:#?}") };
    assert_eq!(
        (error.code, error.message.clone(), error.hint.as_deref()),
        (
            ErrorCode::PathConflict,
            format!(
                "{} is a symbolic link, and torrential writes only inside {}",
                h.downloads().join("set").join("docs").display(),
                h.downloads().display()
            ),
            Some("remove the link, then run torrential resume 303030")
        )
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_download_cannot_take_files_another_download_claims_whatever_their_case() {
    let h = Harness::new();
    h.swarm.set_rate(100 * GIB);
    let first = torrent(50, "pack", &[("same.bin", GIB)]);
    h.swarm.withhold(first.info_hash.id(), 2);
    h.get(h.torrent_file(&first), &[]).await.unwrap();
    h.until("the first stopped", |jobs| jobs[0].status.name() == "error").await;
    let second = torrent(51, "Pack", &[("same.bin", GIB)]);
    assert_eq!(h.get(h.torrent_file(&second), &[]).await.unwrap().outcome, GetOutcome::Started);
    let third = torrent(52, "PACK", &[("same.bin", GIB)]);
    let err = h.get(h.torrent_file(&third), &[]).await.unwrap_err();
    let pack = h.downloads().join("PACK");
    assert_eq!(
        (err.code, err.message, err.hint.as_deref()),
        (
            ErrorCode::PathConflict,
            format!("1 file under {} is already a file of download 333333 (Pack)", pack.display()),
            Some("choose another folder with --dir, or remove 333333 with torrential rm 333333")
        )
    );

    h.swarm.withhold(first.info_hash.id(), 0);
    h.changes(Request::Resume { refs: vec![prefix(&first)], all: false }).await.unwrap();
    let stopped_again =
        |jobs: &[Job]| matches!(&jobs[0].status, JobStatus::Error { error } if error.code == ErrorCode::PathConflict);
    let jobs = h.until("the first stopped again", stopped_again).await;
    let JobStatus::Error { error } = &jobs[0].status else { unreachable!() };
    assert_eq!(
        (error.message.as_str(), error.hint.as_deref()),
        (
            format!(
                "1 file under {} is already a file of download 333333 (Pack)",
                h.downloads().join("pack").display()
            )
            .as_str(),
            Some("remove 333333 with torrential rm 333333, then run torrential resume 323232")
        )
    );
}

fn request(h: &Harness, target: Target) -> GetRequest {
    GetRequest { target, dir: Some(h.downloads()), files: Vec::new(), max_size: None, dry_run: false }
}

/// An engine whose config.yaml caps downloads at 2 GiB, as `torrential setup` saves it.
fn capped() -> Harness {
    let preferences = Preferences { max_size: Some(2 * GIB), ..Preferences::default() };
    Harness::with_outside(fake::Search::new(fake::isos()), Outside { preferences, ..Outside::default() })
}

async fn over_its_setup_cap(h: &Harness, n: u8) -> fake::TorrentFile {
    let film = torrent(n, &format!("film{n}"), &[("film.mkv", 2 * GIB), ("extras.mkv", GIB)]);
    h.swarm.publish(film.clone());
    h.get_with(request(h, magnet(&film))).await.unwrap();
    let id = film.info_hash.id();
    h.until("stopped", |jobs| jobs.iter().any(|j| j.id == id && j.status.name() == "error")).await;
    film
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cap_from_setup_is_named_when_the_file_list_arrives_over_it() {
    let h = capped();
    over_its_setup_cap(&h, 41).await;
    let jobs = h.status().await;
    let JobStatus::Error { error } = &jobs[0].status else { panic!("expected an error, got {jobs:?}") };
    assert_eq!(
        (error.code, error.message.as_str(), error.hint.as_deref()),
        (
            ErrorCode::TooLarge,
            "the selection is 3.0 GiB, over the 2 GiB cap from torrential setup",
            Some("run torrential get 292929 --max-size 3GiB to allow it, or pick fewer files with --files")
        )
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn get_runs_a_download_stopped_over_its_cap_once_it_fits() {
    let h = capped();
    let film = over_its_setup_cap(&h, 41).await;
    let show = over_its_setup_cap(&h, 43).await;

    let again = h.get(Target::Prefix(prefix(&film)), &[]).await.unwrap_err();
    let fewer = h.get(Target::Prefix(prefix(&film)), &["film.mkv"]).await.unwrap();
    let raised = GetRequest { max_size: Some(4 * GIB), ..request(&h, Target::Prefix(prefix(&show))) };
    let started = h.get_with(raised.clone()).await.unwrap();
    let repeated = h.get_with(raised).await.unwrap();

    assert_eq!(again.code, ErrorCode::TooLarge);
    assert_eq!(
        (fewer.outcome, fewer.job.status.name(), fewer.plan.map(|p| p.selected_size)),
        (GetOutcome::Updated, "checking", Some(2 * GIB))
    );
    assert!(matches!(started.outcome, GetOutcome::Started | GetOutcome::Queued), "{:?}", started.outcome);
    assert_eq!(repeated.outcome, GetOutcome::Existing);
    let id = show.info_hash.id();
    h.until("the show runs", |jobs| jobs.iter().any(|j| j.id == id && j.status.name() == "checking")).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn resume_leaves_a_download_over_its_cap_stopped() {
    let h = capped();
    let film = over_its_setup_cap(&h, 41).await;
    let iso = torrent(42, "arch.iso", &[("arch.iso", GIB)]);
    h.get(h.torrent_file(&iso), &[]).await.unwrap();
    h.changes(Request::Pause { refs: vec![prefix(&iso)] }).await.unwrap();

    let one = h.changes(Request::Resume { refs: vec![prefix(&film)], all: false }).await.unwrap_err();
    let all = h.changes(Request::Resume { refs: Vec::new(), all: true }).await.unwrap();

    assert_eq!(
        (one.code, one.hint.as_deref()),
        (
            ErrorCode::TooLarge,
            Some("run torrential get 292929 --max-size 3GiB to allow it, or pick fewer files with --files")
        )
    );
    assert_eq!(all, [("2a2a2a".to_string(), "resumed".to_string())]);
    assert_eq!(h.status().await[0].status.name(), "error");
}

#[tokio::test(flavor = "multi_thread")]
async fn repair_leaves_a_download_over_its_cap_stopped() {
    let h = capped();
    let film = over_its_setup_cap(&h, 41).await;

    let err = h.changes(Request::Verify { reference: prefix(&film), repair: true }).await.unwrap_err();

    assert_eq!(
        (err.code, err.hint.as_deref()),
        (
            ErrorCode::TooLarge,
            Some("run torrential get 292929 --max-size 3GiB to allow it, or pick fewer files with --files")
        )
    );
    assert_eq!(h.status().await[0].status.name(), "error");
}

#[tokio::test(flavor = "multi_thread")]
async fn other_downloads_on_the_same_disk_count_against_free_space() {
    let h = Harness::new();
    h.disk.set_free(90 * GIB);
    let first = torrent(6, "first", &[("x", 45 * GIB)]);
    let second = torrent(7, "second", &[("y", 45 * GIB)]);
    h.get(h.torrent_file(&first), &[]).await.unwrap();
    let err = h.get(h.torrent_file(&second), &[]).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::DiskFull);
    assert!(err.message.contains("plus 45.0 GiB for other downloads"), "{}", err.message);
}

#[tokio::test(flavor = "multi_thread")]
async fn three_downloads_run_at_once_and_the_rest_queue() {
    let h = Harness::new();
    let torrents: Vec<fake::TorrentFile> = (10..14).map(|n| torrent(n, &format!("t{n}"), &[("f", GIB)])).collect();
    let mut outcomes = Vec::new();
    for t in &torrents {
        outcomes.push(h.get(h.torrent_file(t), &[]).await.unwrap().outcome);
    }
    assert_eq!(outcomes, [GetOutcome::Started, GetOutcome::Started, GetOutcome::Started, GetOutcome::Queued]);
    h.until("three downloading", |jobs| jobs.iter().filter(|j| j.status.name() == "downloading").count() == 3).await;
    assert_eq!(h.states().await[3], "queued");
    h.changes(Request::Pause { refs: vec![prefix(&torrents[0])] }).await.unwrap();
    let jobs = h.until("the queued one started", |jobs| jobs[3].status.name() == "downloading").await;
    assert_eq!(
        jobs.iter().map(|j| j.status.name()).collect::<Vec<_>>(),
        ["paused", "downloading", "downloading", "downloading"]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn two_concurrent_gets_of_one_torrent_make_one_download() {
    let h = Harness::new();
    let film = torrent(20, "film", &[("film.mkv", GIB)]);
    let (a, b) = tokio::join!(h.get(magnet(&film), &[]), h.get(magnet(&film), &[]));
    let mut outcomes = [a.unwrap().outcome, b.unwrap().outcome];
    outcomes.sort_by_key(|o| format!("{o:?}"));
    assert_eq!(outcomes, [GetOutcome::Existing, GetOutcome::Started]);
    assert_eq!(h.status().await.len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn both_hashes_of_a_hybrid_torrent_name_one_download() {
    let h = Harness::new();
    let v2 = [0x77; 32];
    let hybrid = fake::TorrentFile {
        info_hash: InfoHash::Hybrid { v1: [0x21; 20], v2 },
        name: "hybrid".into(),
        files: vec![("hybrid".into(), GIB)],
    };
    h.swarm.publish(hybrid.clone());
    h.get(magnet(&hybrid), &[]).await.unwrap();
    h.until("metadata arrived", |jobs| jobs[0].progress.size.is_some()).await;
    let by_v2 = Target::Magnet(format!("magnet:?xt=urn:btmh:1220{}", "77".repeat(32)));
    assert_eq!(h.get(by_v2, &[]).await.unwrap().outcome, GetOutcome::Existing);
    assert_eq!(h.status().await.len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn two_downloads_that_turn_out_to_be_one_hybrid_torrent_converge() {
    let h = Harness::new();
    let hybrid = fake::TorrentFile {
        info_hash: InfoHash::Hybrid { v1: [0x31; 20], v2: [0x32; 32] },
        name: "hybrid".into(),
        files: vec![("hybrid".into(), GIB)],
    };
    let by_v2 = Target::Magnet(format!("magnet:?xt=urn:btmh:1220{}", "32".repeat(32)));
    let original = h.get(by_v2, &[]).await.unwrap().job.id;
    h.get(Target::Magnet(format!("magnet:?xt=urn:btih:{}", "31".repeat(20))), &[]).await.unwrap();
    assert_eq!(h.status().await.len(), 2);
    h.swarm.publish(hybrid);
    let jobs = h.until("one job is left", |jobs| jobs.len() == 1).await;
    assert_eq!(jobs[0].id, original);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pattern_matching_no_file_stops_the_download_when_metadata_arrives() {
    let h = Harness::new();
    let film = torrent(22, "film", &[("film.mp4", GIB)]);
    h.swarm.publish(film.clone());
    h.get(magnet(&film), &["*.mkv"]).await.unwrap();
    let jobs = h.until("stopped", |jobs| jobs[0].status.name() == "error").await;
    let JobStatus::Error { error } = &jobs[0].status else { unreachable!() };
    assert_eq!((error.code, error.message.as_str()), (ErrorCode::NoSelection, "no file in film matches \"*.mkv\""));
}

#[tokio::test(flavor = "multi_thread")]
async fn files_fetch_metadata_from_peers_and_get_reuses_it() {
    let h = Harness::new();
    let film = torrent(23, "film", &[("film.mkv", GIB), ("setup.exe", 1000)]);
    h.swarm.publish(film.clone());
    let Response::Files { files } = h.ask(Request::Files { target: magnet(&film), timeout_ms: 5_000 }).await else {
        panic!("expected files")
    };
    assert_eq!(files.metadata_source.as_str(), "peers");
    let paths: Vec<(&str, bool)> = files.files.iter().map(|f| (f.path.as_str(), f.risk.is_some())).collect();
    assert_eq!(paths, [("film.mkv", false), ("setup.exe", true)]);
    let dry = GetRequest { files: vec!["*.mkv".into()], dry_run: true, ..request(&h, magnet(&film)) };
    let reply = h.get_with(dry).await.unwrap();
    assert_eq!(reply.outcome, GetOutcome::Planned);
    assert_eq!(reply.plan.map(|p| (p.selected_files, p.total_files, p.selected_size)), Some((1, 2, GIB)));
    assert!(h.status().await.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn files_without_peers_time_out() {
    let h = Harness::new();
    let lonely = torrent(24, "lonely", &[("x", 1)]);
    let response = h.ask(Request::Files { target: magnet(&lonely), timeout_ms: 200 }).await;
    let Response::Error { error } = response else { panic!("expected an error, got {response:?}") };
    assert_eq!(error.code, ErrorCode::MetadataTimeout);
}

#[tokio::test(flavor = "multi_thread")]
async fn verify_reports_damage_and_repair_downloads_it_again() {
    let h = Harness::new();
    h.swarm.set_rate(100 * GIB);
    let iso = torrent(25, "arch.iso", &[("arch.iso", GIB)]);
    h.get(h.torrent_file(&iso), &[]).await.unwrap();
    h.until("done", |jobs| jobs[0].status.name() == "done").await;
    h.swarm.damage(iso.info_hash.id(), 3);
    let verify = |repair| Request::Verify { reference: prefix(&iso), repair };
    assert_eq!(h.changes(verify(false)).await.unwrap(), [(prefix(&iso), "checking".into())]);
    let jobs = h.until("damage reported", |jobs| jobs[0].status.name() == "error").await;
    let JobStatus::Error { error } = &jobs[0].status else { unreachable!() };
    assert_eq!(
        (error.code, error.message.as_str()),
        (ErrorCode::VerificationFailed, "3 damaged pieces in the selected files")
    );
    h.swarm.damage(iso.info_hash.id(), 3);
    h.changes(verify(true)).await.unwrap();
    h.until("repaired", |jobs| jobs[0].status.name() == "done").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn repair_counts_the_damaged_pieces_as_missing_until_they_download_again() {
    let h = Harness::new();
    h.swarm.set_rate(100 * GIB);
    let iso = torrent(28, "arch.iso", &[("arch.iso", GIB)]);
    h.get(h.torrent_file(&iso), &[]).await.unwrap();
    h.until("done", |jobs| jobs[0].status.name() == "done").await;
    h.swarm.set_rate(0);
    h.swarm.damage(iso.info_hash.id(), 3);
    h.changes(Request::Verify { reference: prefix(&iso), repair: true }).await.unwrap();
    let jobs = h.until("repairing", |jobs| jobs[0].status.name() == "downloading").await;
    assert_eq!(jobs[0].progress.verified, GIB - 3 * GIB_PIECE);
    h.swarm.set_rate(100 * GIB);
    let jobs = h.until("repaired", |jobs| jobs[0].status.name() == "done").await;
    assert_eq!(jobs[0].progress.verified, GIB);
}

#[tokio::test(flavor = "multi_thread")]
async fn resume_after_a_failed_verify_downloads_the_damaged_pieces_again() {
    let h = Harness::new();
    h.swarm.set_rate(100 * GIB);
    let iso = torrent(29, "arch.iso", &[("arch.iso", GIB)]);
    h.get(h.torrent_file(&iso), &[]).await.unwrap();
    h.until("done", |jobs| jobs[0].status.name() == "done").await;
    h.swarm.set_rate(0);
    h.swarm.damage(iso.info_hash.id(), 2);
    h.changes(Request::Verify { reference: prefix(&iso), repair: false }).await.unwrap();
    let jobs = h.until("damage reported", |jobs| jobs[0].status.name() == "error").await;
    assert_eq!(jobs[0].progress.verified, GIB - 2 * GIB_PIECE);
    h.changes(Request::Resume { refs: vec![prefix(&iso)], all: false }).await.unwrap();
    let jobs = h.until("downloading", |jobs| jobs[0].status.name() == "downloading").await;
    assert_eq!(jobs[0].progress.verified, GIB - 2 * GIB_PIECE);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_crash_keeps_the_progress_of_the_last_periodic_save() {
    let h = Harness::new();
    h.swarm.set_rate(GIB / 2);
    let iso = torrent(30, "arch.iso", &[("arch.iso", GIB)]);
    h.get(h.torrent_file(&iso), &[]).await.unwrap();
    h.until("a quarter is verified", |jobs| jobs[0].progress.verified >= GIB / 4).await;
    h.swarm.set_rate(0);
    tokio::time::sleep(Duration::from_millis(500)).await;
    let before = h.status().await[0].progress.verified;
    let h = h.crash_and_restart().await;
    let jobs = h.until("back in the engine", |jobs| jobs[0].status.name() == "downloading").await;
    assert_eq!(jobs[0].progress.verified, before);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_crash_keeps_the_piece_map_of_the_last_save_and_done_drops_it() {
    let h = Harness::new();
    h.swarm.set_rate(GIB / 2);
    let set = torrent(31, "set", &[("a.bin", GIB), ("b.bin", GIB)]);
    h.get(h.torrent_file(&set), &["a.bin"]).await.unwrap();
    h.until("a quarter is verified", |jobs| jobs[0].progress.verified >= GIB / 4).await;
    h.swarm.set_rate(0);
    tokio::time::sleep(Duration::from_millis(500)).await;
    let map = h.status().await[0].progress.piece_map.expect("a running download has a piece map").to_string();
    assert_eq!(map[32..], "-".repeat(32), "b.bin is not selected");
    let h = h.crash_and_restart().await;
    let jobs = h.until("back in the engine", |jobs| jobs[0].status.name() == "downloading").await;
    assert_eq!(jobs[0].progress.piece_map.map(|m| m.to_string()), Some(map));
    h.swarm.set_rate(100 * GIB);
    let jobs = h.until("done", |jobs| jobs[0].status.name() == "done").await;
    assert_eq!(jobs[0].progress.piece_map, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_running_downloads_files_agree_with_its_piece_map() {
    let h = Harness::new();
    h.swarm.set_rate(GIB / 2);
    let set = torrent(32, "set", &[("a.bin", GIB), ("b.bin", GIB / 3), ("c.bin", GIB / 5)]);
    h.get(h.torrent_file(&set), &["a.bin", "c.bin"]).await.unwrap();
    h.until("a third is verified", |jobs| jobs[0].progress.verified >= GIB / 3).await;
    h.swarm.set_rate(0);
    tokio::time::sleep(Duration::from_millis(300)).await;
    let progress = h.status().await[0].progress;
    let files = h.file_bytes(&set).await;
    let map = progress.piece_map.expect("a running download has a piece map");
    let wanted = [true, false, true];
    assert_eq!(fake::disagreement(&set.metainfo().unwrap(), &wanted, progress.verified, &files, &map), None, "{map}");
    assert!(files[2] > 0, "c.bin, last in the torrent, gets pieces too: {files:?}");
}

fn assert_files_agree(job: &Job, reply: &FilesReply) {
    let list = reply.files.iter().map(|f| MetaFile { path: f.path.clone(), size: f.size }).collect();
    let metainfo = Metainfo::new(job.info_hash, reply.name.clone().unwrap(), list, false, Vec::new()).unwrap();
    let wanted: Vec<bool> = reply.files.iter().map(|f| f.selected).collect();
    let bytes: Vec<u64> = reply.files.iter().map(|f| f.verified).collect();
    let map = job.progress.piece_map.expect("an unfinished download has a piece map");
    let wrong = fake::disagreement(&metainfo, &wanted, job.progress.verified, &bytes, &map);
    assert_eq!(wrong, None, "{:?} {} {map}", job.name, job.status.name());
}

#[tokio::test(flavor = "multi_thread")]
async fn each_unfinished_test_download_reports_file_bytes_that_match_its_progress() {
    let h = Harness::seeded();
    let jobs =
        h.until("wikipedia is in the engine", |jobs| jobs.iter().any(|j| j.status.name() == "downloading")).await;
    let mut checked = Vec::new();
    for job in jobs.iter().filter(|j| !matches!(j.status, JobStatus::Done { .. })) {
        assert_files_agree(job, &h.files(&job.id.to_hex()[..6]).await);
        checked.push((job.name.clone().unwrap(), job.status.name()));
    }
    let expected =
        [("stackexchange", "paused"), ("openwebtext-2019", "error"), ("wikipedia-en-2026-09-text", "downloading")];
    assert_eq!(checked, expected.map(|(name, state)| (name.to_string(), state)));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_paused_download_keeps_its_file_bytes_across_a_restart() {
    let h = Harness::new();
    h.swarm.set_rate(GIB / 2);
    let set = torrent(33, "set", &[("a.bin", GIB), ("b.bin", GIB / 3), ("c.bin", GIB / 5)]);
    h.get(h.torrent_file(&set), &["a.bin", "c.bin"]).await.unwrap();
    h.until("a third is verified", |jobs| jobs[0].progress.verified >= GIB / 3).await;
    h.changes(Request::Pause { refs: vec![prefix(&set)] }).await.unwrap();
    let paused = h.file_bytes(&set).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let h = h.crash_and_restart().await;
    let job = h.status().await.remove(0);
    assert_eq!((job.status.name(), paused[0] + paused[2]), ("paused", job.progress.verified));
    assert_eq!(h.file_bytes(&set).await, paused, "the restarted engine reports the bytes it saved at the pause");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_download_whose_missing_pieces_have_no_source_stops_and_resume_looks_again() {
    let h = Harness::new();
    h.swarm.set_rate(100 * GIB);
    let film = torrent(34, "film", &[("film.mp4", GIB), ("film.ogv", GIB)]);
    h.swarm.withhold(film.info_hash.id(), 2);
    h.get(h.torrent_file(&film), &["film.mp4"]).await.unwrap();
    let jobs = h.until("stopped", |jobs| jobs[0].status.name() == "error").await;
    let JobStatus::Error { error } = &jobs[0].status else { unreachable!() };
    let piece = 2 * GIB_PIECE;
    assert_eq!(jobs[0].progress.verified, GIB - 2 * piece);
    assert_eq!(
        (error.code, error.message.as_str(), error.hint.as_deref()),
        (
            ErrorCode::NoSource,
            "no peer or web seed has had the remaining 2 pieces (4.0 MiB) for 1s",
            Some("run torrential resume 222222 to try again; the 1.0 GiB already verified is kept")
        )
    );
    let verify = || h.changes(Request::Verify { reference: prefix(&film), repair: false });
    while verify().await.is_err() {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let jobs = h.until("checked", |jobs| jobs[0].status.name() == "error").await;
    let JobStatus::Error { error } = &jobs[0].status else { unreachable!() };
    assert_eq!(error.code, ErrorCode::NoSource, "pieces that never arrived are not damage");
    h.swarm.withhold(film.info_hash.id(), 0);
    h.changes(Request::Resume { refs: vec![prefix(&film)], all: false }).await.unwrap();
    h.until("done", |jobs| jobs[0].status.name() == "done").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_repair_after_no_source_gives_its_sources_a_full_window_again() {
    let h = Harness::new();
    h.swarm.set_rate(100 * GIB);
    let film = torrent(36, "film", &[("film.mp4", GIB)]);
    h.swarm.withhold(film.info_hash.id(), 2);
    h.get(h.torrent_file(&film), &[]).await.unwrap();
    h.until("stopped", |jobs| jobs[0].status.name() == "error").await;
    let repaired = Instant::now();
    let verify = || h.changes(Request::Verify { reference: prefix(&film), repair: true });
    while let Err(error) = verify().await {
        assert_eq!(error.code, ErrorCode::JobConflict, "only busy while its stop is saved");
        assert!(repaired.elapsed() < Duration::from_secs(5), "the stop was never saved");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    h.until("downloading again", |jobs| jobs[0].status.name() == "downloading").await;
    let jobs = h.until("stopped again", |jobs| jobs[0].status.name() == "error").await;
    let JobStatus::Error { error } = &jobs[0].status else { unreachable!() };
    assert_eq!(error.code, ErrorCode::NoSource);
    assert!(repaired.elapsed() >= STALL, "stopped again after {:?}", repaired.elapsed());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_whose_save_fails_leaves_the_engine_with_the_error_that_stopped_it() {
    let h = Harness::new();
    h.swarm.set_rate(100 * GIB);
    let film = torrent(37, "film", &[("film.mp4", GIB)]);
    let id = film.info_hash.id();
    h.swarm.withhold(id, 2);
    h.get(h.torrent_file(&film), &[]).await.unwrap();
    h.until("all but the withheld pieces", |jobs| jobs[0].progress.verified == GIB - 2 * GIB_PIECE).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    h.swarm.refuse_saves(id, Error::new(ErrorCode::StorageError, "could not save the resume data: disk full"));
    let deadline = Instant::now() + Duration::from_secs(5);
    while h.swarm.refused_saves(id) == 0 {
        assert!(Instant::now() < deadline, "the stop never tried to save");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
    let jobs = h.status().await;
    let JobStatus::Error { error } = &jobs[0].status else { panic!("{jobs:#?}") };
    assert_eq!((error.code, jobs[0].progress.verified), (ErrorCode::NoSource, GIB - 2 * GIB_PIECE));
    assert_eq!(h.swarm.refused_saves(id), 1, "it left the engine instead of saving again");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_update_restarts_the_engine_only_once_every_download_is_saved() {
    let mut h = Harness::new();
    h.swarm.set_rate(GIB_PIECE);
    let film = torrent(37, "film", &[("film.mkv", GIB)]);
    h.get(h.torrent_file(&film), &[]).await.unwrap();
    h.until("downloading", |jobs| jobs[0].status.name() == "downloading").await;
    let db = rusqlite::Connection::open(h.dir.path().join("state.db")).unwrap();
    db.execute_batch(
        "CREATE TRIGGER no_saves BEFORE INSERT ON resume BEGIN SELECT RAISE(FAIL, 'disk I/O error'); END;",
    )
    .unwrap();

    let refused = h.running.ctx.owner.ask(|reply| Command::Restart { reply }).await;
    let carried_on = h.until("downloading again", |jobs| jobs[0].status.name() == "downloading").await;
    db.execute_batch("DROP TRIGGER no_saves").unwrap();
    let restarted = h.running.ctx.owner.ask(|reply| Command::Restart { reply }).await;
    let ended = tokio::time::timeout(Duration::from_secs(5), &mut h.running.owner).await.unwrap().unwrap();

    assert_eq!(
        refused.map_err(|e| (e.code, e.message)),
        Err((ErrorCode::StorageError, "the engine could not save the progress of every download".into()))
    );
    assert_eq!(carried_on[0].id, film.info_hash.id());
    assert_eq!((restarted.map_err(|e| e.message), ended), (Ok(()), Ended::Restart));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_download_that_gets_nothing_from_peers_that_have_its_pieces_keeps_waiting() {
    let h = Harness::new();
    let film = torrent(35, "film", &[("film.mp4", GIB)]);
    h.get(h.torrent_file(&film), &[]).await.unwrap();
    h.until("downloading", |jobs| jobs[0].status.name() == "downloading").await;
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    let jobs = h.status().await;
    assert_eq!((jobs[0].status.name(), jobs[0].progress.verified), ("downloading", 0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_result_with_only_a_torrent_url_is_fetched_once_found() {
    let iso = torrent(27, "debian.iso", &[("debian.iso", GIB)]);
    let url = "https://cdimage.example/debian.iso.torrent";
    let row = torrential_core::Release {
        id: torrential_core::ReleaseId::Locator(torrential_core::LocatorId::from_bytes([0xab; 20])),
        name: "debian.iso".into(),
        magnet: None,
        torrent_url: Some(url.into()),
        ..fake::isos().remove(0)
    };
    let h = Harness::with_catalog(vec![row]);
    h.search.serve_torrent(url, iso.bytes());
    let Response::Search { result } =
        h.ask(Request::Search { query: torrential_core::SearchQuery::new("debian"), stream: false }).await
    else {
        panic!("expected results")
    };
    assert_eq!(result.releases[0].id.to_ref(), format!("u{}", "ab".repeat(20)));
    let reply = h.get(Target::Prefix("uabab".into()), &[]).await.unwrap();
    assert_eq!((reply.job.id, reply.plan.map(|p| p.selected_size)), (iso.info_hash.id(), Some(GIB)));
    let Response::Files { files } =
        h.ask(Request::Files { target: Target::Prefix(prefix(&iso)), timeout_ms: 1_000 }).await
    else {
        panic!("expected files")
    };
    assert_eq!(files.metadata_source.as_str(), "download");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_result_whose_torrent_url_leads_to_a_magnet_link_downloads_from_that_link() {
    let film = torrent(41, "film", &[("film.mkv", GIB)]);
    let url = "https://indexer.example/dl/7?file=film";
    let row = torrential_core::Release {
        id: torrential_core::ReleaseId::Locator(torrential_core::LocatorId::from_bytes([0xcd; 20])),
        name: "film".into(),
        magnet: None,
        torrent_url: Some(url.into()),
        ..fake::isos().remove(0)
    };
    let h = Harness::with_catalog(vec![row]);
    h.search.serve_magnet(url, &format!("magnet:?xt=urn:btih:{}&dn=film", film.info_hash.id().to_hex()));
    let Response::Search { .. } =
        h.ask(Request::Search { query: torrential_core::SearchQuery::new("film"), stream: false }).await
    else {
        panic!("expected results")
    };
    let reply = h.get(Target::Prefix("ucdcd".into()), &[]).await.unwrap();
    assert_eq!((reply.outcome, reply.job.id), (GetOutcome::Started, film.info_hash.id()));
    assert_eq!(h.search.fetched(), [url]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_full_id_of_a_search_result_fetches_its_torrent_as_a_prefix_does() {
    let bunny = torrent(40, "BigBuckBunny_124", &[("BigBuckBunny_124.mp4", GIB), ("BigBuckBunny_124.ogv", GIB)]);
    let id = bunny.info_hash.id().to_hex();
    let url = "https://archive.org/download/BigBuckBunny_124/BigBuckBunny_124_archive.torrent";
    let row = torrential_core::Release {
        id: torrential_core::ReleaseId::Torrent(bunny.info_hash.id()),
        name: "Big Buck Bunny".into(),
        magnet: Some(format!("magnet:?xt=urn:btih:{id}&dn=Big%20Buck%20Bunny")),
        torrent_url: Some(url.into()),
        ..fake::isos().remove(0)
    };
    let h = Harness::with_catalog(vec![row]);
    h.search.serve_torrent(url, bunny.bytes());
    let Response::Search { result } =
        h.ask(Request::Search { query: torrential_core::SearchQuery::new("bunny"), stream: false }).await
    else {
        panic!("expected results")
    };
    assert_eq!(result.releases[0].id.to_ref(), id);
    let full = Target::parse(&id, std::path::Path::new("/")).unwrap();
    let reply = h.get(full, &["*.mp4"]).await.unwrap();
    assert_eq!(
        (reply.outcome, reply.job.name.as_deref(), reply.plan.map(|p| p.selected_size)),
        (GetOutcome::Started, Some("BigBuckBunny_124"), Some(GIB))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_slow_search_does_not_delay_a_pause() {
    let h = Harness::new();
    let iso = torrent(26, "arch.iso", &[("arch.iso", GIB)]);
    h.get(h.torrent_file(&iso), &[]).await.unwrap();
    h.search.set_delay(Duration::from_secs(3));
    let ctx = h.running.ctx.clone();
    let search = tokio::spawn(async move {
        server::handle(&ctx, Request::Search { query: torrential_core::SearchQuery::new("arch"), stream: false }).await
    });
    tokio::time::sleep(Duration::from_millis(50)).await;
    let started = Instant::now();
    h.changes(Request::Pause { refs: vec![prefix(&iso)] }).await.unwrap();
    assert!(started.elapsed() < Duration::from_secs(1), "pause took {:?}", started.elapsed());
    assert!(!search.is_finished());
    search.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_streaming_search_sends_results_as_sources_answer() {
    let listed = |hex: &str, name: &str, source: &str| torrential_core::Release {
        id: torrential_core::ReleaseId::Torrent(hex.repeat(20).parse().unwrap()),
        name: name.into(),
        sources: vec![source.into()],
        ..fake::isos().remove(0)
    };
    let catalog = vec![listed("aa", "dead \u{1b}[31mred", "slow"), listed("bb", "dead fast", "quick")];
    let script = vec![
        fake::Source::answers("quick", 0),
        fake::Source::fails("broken", 20, torrential_core::SourceOutcome::Http { status: 503 }),
        fake::Source::answers("slow", 60),
    ];
    let h = Harness::with_search(fake::Search::scripted(catalog, script, Default::default()));
    let search = Request::Search { query: torrential_core::SearchQuery::new("dead"), stream: true };
    let mut answer = h.post(&search).await;
    let mut frames = Vec::new();
    loop {
        let frame: serde_json::Value = next(&mut answer).await.unwrap();
        let names: Vec<&str> =
            frame["result"]["releases"].as_array().unwrap().iter().map(|r| r["name"].as_str().unwrap()).collect();
        let sources: Vec<String> = frame["result"]["sources"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| format!("{} {}", s["source"].as_str().unwrap(), s["outcome"].as_str().unwrap()))
            .collect();
        let kind = frame["event"].as_str().or(frame["type"].as_str()).unwrap().to_string();
        frames.push(format!("{kind}: {names:?} {sources:?} pending {}", frame["pending"]));
        if kind != "search_update" {
            break;
        }
    }
    assert_eq!(
        frames,
        [
            r#"search_update: ["dead fast"] ["quick ok"] pending ["broken","slow"]"#,
            r#"search_update: ["dead fast"] ["quick ok", "broken http"] pending ["slow"]"#,
            r#"search: ["dead red", "dead fast"] ["quick ok", "broken http", "slow ok"] pending null"#,
        ]
    );
    let reply = h.get(Target::Prefix("bbbbbb".into()), &[]).await.unwrap();
    assert_eq!(reply.outcome, GetOutcome::Started);
}

#[tokio::test(flavor = "multi_thread")]
async fn watching_every_download_includes_ones_started_later() {
    let h = Harness::new();
    let before = torrent(30, "before.iso", &[("before.iso", GIB)]);
    h.get(h.torrent_file(&before), &[]).await.unwrap();
    let mut answer = h.post(&Request::Watch { refs: Vec::new() }).await;
    let first: torrential_core::protocol::Event = next(&mut answer).await.unwrap();
    assert!(matches!(first, torrential_core::protocol::Event::Snapshot { ref jobs } if jobs.len() == 1));
    let later = torrent(31, "later.iso", &[("later.iso", GIB)]);
    h.get(h.torrent_file(&later), &[]).await.unwrap();
    let seen = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            match next(&mut answer).await.unwrap() {
                torrential_core::protocol::Event::Job { job } if job.id == later.info_hash.id() => return job.name,
                _ => continue,
            }
        }
    })
    .await
    .expect("an event for the later download");
    assert_eq!(seen.as_deref(), Some("later.iso"));
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_token_the_engine_wrote_lets_a_request_from_the_command_line_in() {
    let h = Harness::new();
    let token = h.token();
    let wrong = "0".repeat(64);
    for refused in [None, Some(wrong.as_str()), Some(&token[..63]), Some("")] {
        assert_eq!(h.post_with(refused, &Request::Hello).await.err(), Some(401), "{refused:?}");
    }
    let mut answer = h.post_with(Some(&token), &Request::Hello).await.unwrap();
    let hello: Response = next(&mut answer).await.unwrap();
    assert_eq!(hello, Response::Hello { engine_version: "0.1.0".into(), wire: WIRE_VERSION, pid: std::process::id() });
    assert_eq!(next::<Response>(&mut answer).await, None, "the answer ends after the reply");
}

#[tokio::test(flavor = "multi_thread")]
async fn every_pause_returns_once_writes_stop_or_fails_when_they_do_not() {
    let gate = Gate::default();
    let engine_gate = gate.clone();
    let h = Harness::with_engine(
        |_| Box::new(Gated { port: fake::Engine::new(Swarm::new(0)), gate: engine_gate }),
        fake::parse,
    );
    let iso = torrent(60, "arch.iso", &[("arch.iso", GIB)]);
    h.get(h.torrent_file(&iso), &[]).await.unwrap();
    h.until("downloading", |jobs| jobs[0].status.name() == "downloading").await;
    let pause = || {
        let ctx = h.running.ctx.clone();
        let refs = vec![prefix(&iso)];
        tokio::spawn(async move { server::handle(&ctx, Request::Pause { refs }).await })
    };
    gate.close();
    let first = pause();
    gate.until_held(1).await;
    let second = pause();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!((first.is_finished(), second.is_finished()), (false, false), "writes have not stopped");
    gate.open();
    let result = |response| match response {
        Response::Changed { changes } => changes[0].result.as_str(),
        other => panic!("unexpected {other:?}"),
    };
    assert_eq!((result(first.await.unwrap()), result(second.await.unwrap())), ("paused", "already_paused"));

    h.changes(Request::Resume { refs: vec![prefix(&iso)], all: false }).await.unwrap();
    h.until("downloading again", |jobs| jobs[0].status.name() == "downloading").await;
    gate.close();
    let started = Instant::now();
    let err = h.changes(Request::Pause { refs: vec![prefix(&iso)] }).await.unwrap_err();
    assert!(started.elapsed() >= WRITES_STOP_WITHIN, "waited {:?}", started.elapsed());
    assert_eq!(
        (err.code, err.message.as_str(), err.hint.as_deref()),
        (
            ErrorCode::JobConflict,
            "writes to 3c3c3c did not stop within 1s",
            Some("run torrential pause 3c3c3c again; it returns once writes stop")
        )
    );
    gate.open();
    let again = h.changes(Request::Pause { refs: vec![prefix(&iso)] }).await.unwrap();
    assert_eq!(again, [("3c3c3c".to_string(), "already_paused".to_string())]);
}

pub(super) const MIB: u64 = 1 << 20;

fn written(path: &std::path::Path, size: u64) -> Vec<u8> {
    let bytes: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, &bytes).unwrap();
    bytes
}

/// One HTTP/1.1 connection to the engine's player server.
struct Player(tokio::io::BufReader<tokio::net::TcpStream>);

impl Player {
    async fn connect(h: &Harness) -> Self {
        let stream = tokio::net::TcpStream::connect(("127.0.0.1", h.running.ctx.http_port)).await.unwrap();
        Self(tokio::io::BufReader::new(stream))
    }

    async fn send(&mut self, method: &str, path: &str, headers: &[&str]) {
        use tokio::io::AsyncWriteExt;
        let request = format!(
            "{method} {path} HTTP/1.1\r\n{}\r\n",
            headers.iter().map(|h| format!("{h}\r\n")).collect::<String>()
        );
        self.0.get_mut().write_all(request.as_bytes()).await.unwrap();
    }

    /// The status, the headers sorted and lowercased one per line, and the body.
    async fn answer(&mut self, head_only: bool) -> (u16, String, Vec<u8>) {
        use tokio::io::{AsyncBufReadExt, AsyncReadExt};
        let mut line = String::new();
        self.0.read_line(&mut line).await.unwrap();
        let status = line.split(' ').nth(1).unwrap().parse().unwrap();
        let mut headers = Vec::new();
        loop {
            line.clear();
            self.0.read_line(&mut line).await.unwrap();
            let Some((name, value)) = line.trim_end().split_once(": ") else { break };
            headers.push(format!("{}: {value}\n", name.to_ascii_lowercase()));
        }
        headers.sort();
        let length =
            headers.iter().find_map(|h| h.strip_prefix("content-length: ")).map_or(0, |n| n.trim().parse().unwrap());
        let mut body = vec![0; if head_only { 0 } else { length }];
        self.0.read_exact(&mut body).await.unwrap();
        (status, headers.concat(), body)
    }

    async fn get(&mut self, path: &str, range: &str) -> (u16, String, Vec<u8>) {
        self.send("GET", path, &["Host: 127.0.0.1", &format!("Range: {range}")]).await;
        self.answer(false).await
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_player_gets_a_range_once_the_engine_has_its_pieces() {
    let h = Harness::new();
    let film = torrent(80, "film", &[("film.mkv", 4 * MIB), ("film.srt", 2_000)]);
    let bytes = written(&h.downloads().join("film/film.mkv"), 4 * MIB);
    h.get(h.torrent_file(&film), &[]).await.unwrap();
    h.until("downloading", |jobs| jobs[0].status.name() == "downloading").await;
    let path = format!("/{}/0/film.mkv", film.info_hash.id().to_hex());
    let mut player = Player::connect(&h).await;
    let fetch = tokio::spawn(async move { player.get(&path, "bytes=1000000-1000099").await });
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!fetch.is_finished(), "no piece has arrived, so the player waits");
    h.swarm.set_rate(100 * GIB);
    let (status, headers, body) = fetch.await.unwrap();
    assert_eq!(status, 206);
    let tag = format!("etag: \"{}-0\"\n", film.info_hash.id().to_hex());
    assert_eq!(
        headers,
        "accept-ranges: bytes\ncontent-length: 100\ncontent-range: bytes 1000000-1000099/4194304\ncontent-type: video/x-matroska\n"
            .to_string()
            + &tag
            + "x-content-type-options: nosniff\n"
    );
    assert_eq!(body, bytes[1_000_000..1_000_100]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_player_that_asks_while_an_update_installs_hears_to_try_again() {
    let h = Harness::new();
    h.swarm.set_rate(100 * GIB);
    let notes = torrent(82, "notes", &[("notes.srt", 10_000)]);
    written(&h.downloads().join("notes/notes.srt"), 10_000);
    h.get(h.torrent_file(&notes), &[]).await.unwrap();
    h.until("done", |jobs| jobs[0].status.name() == "done").await;
    let srt = format!("/{}/0/notes.srt", notes.info_hash.id().to_hex());
    let closed = h.running.ctx.playing.close().await;

    let mut player = Player::connect(&h).await;
    player.send("GET", &srt, &["Host: 127.0.0.1:47919"]).await;
    let refused = player.answer(false).await;
    drop(closed);
    player.send("GET", &srt, &["Host: 127.0.0.1:47919"]).await;
    let (status, _, _) = player.answer(false).await;

    assert_eq!(
        refused,
        (
            503,
            "content-length: 50\ncontent-type: text/plain; charset=utf-8\nretry-after: 5\nx-content-type-options: nosniff\n"
                .into(),
            b"torrential is updating, try again in a few seconds".to_vec()
        )
    );
    assert_eq!(status, 200);
}

#[tokio::test(flavor = "multi_thread")]
async fn one_player_connection_gets_whole_files_ranges_and_refusals() {
    let h = Harness::new();
    h.swarm.set_rate(100 * GIB);
    let notes = torrent(81, "notes", &[("notes.srt", 10_000), ("notes.txt", 10)]);
    let bytes = written(&h.downloads().join("notes/notes.srt"), 10_000);
    h.get(h.torrent_file(&notes), &["*.srt"]).await.unwrap();
    h.until("done", |jobs| jobs[0].status.name() == "done").await;
    let srt = format!("/{}/0/notes.srt", notes.info_hash.id().to_hex());

    let mut player = Player::connect(&h).await;
    player.send("HEAD", &srt, &["Host: 127.0.0.1:47919"]).await;
    // The infohash and the index name the file's bytes for good, so a browser can resume with it.
    let tag = format!("etag: \"{}-0\"\n", notes.info_hash.id().to_hex());
    let nosniff = "x-content-type-options: nosniff\n";
    let whole = "accept-ranges: bytes\ncontent-length: 10000\ncontent-type: application/x-subrip\n".to_string()
        + &tag
        + nosniff;
    assert_eq!(player.answer(true).await, (200, whole, Vec::new()));
    let last = "accept-ranges: bytes\ncontent-length: 100\ncontent-range: bytes 9900-9999/10000\ncontent-type: application/x-subrip\n"
        .to_string()
        + &tag
        + nosniff;
    assert_eq!(player.get(&srt, "bytes=-100").await, (206, last, bytes[9_900..].to_vec()));
    let past =
        "accept-ranges: bytes\ncontent-length: 0\ncontent-range: bytes */10000\nx-content-type-options: nosniff\n";
    assert_eq!(player.get(&srt, "bytes=10000-").await, (416, past.to_string(), Vec::new()));
    let unselected = format!("/{}/1/notes.txt", notes.info_hash.id().to_hex());
    assert_eq!(player.get(&unselected, "bytes=0-").await.0, 404, "notes.txt is not selected");
    assert_eq!(player.get(&format!("/{}/0/a.mkv", "ab".repeat(20)), "bytes=0-").await.0, 404);

    let mut page = Player::connect(&h).await;
    page.send("GET", &srt, &["Host: rebound.example:47919"]).await;
    assert_eq!(page.answer(false).await.0, 403, "a web page that rebinds its hostname to 127.0.0.1");
}

fn patterns(paths: &[&str]) -> Selection {
    Selection::Patterns(paths.iter().map(|p| p.to_string()).collect())
}

#[tokio::test(flavor = "multi_thread")]
async fn play_downloads_exactly_the_files_it_names_and_returns_their_urls() {
    let h = Harness::new();
    let film = torrent(90, "film", &[("Film [2024].mkv", 3 * GIB), ("Film.en.srt", 40_000), ("extras.mkv", GIB)]);
    let reply = h.play(h.torrent_file(&film), &[0, 1]).await.unwrap();
    assert_eq!(reply.job.selection, patterns(&["Film [[]2024[]].mkv", "Film.en.srt"]));
    assert_eq!(reply.job.progress.size, Some(3 * GIB + 40_000));
    let (port, id) = (h.running.ctx.http_port, film.info_hash.id().to_hex());
    let stream = |index, path: &str, size, name| Stream {
        index,
        path: path.into(),
        size,
        url: format!("http://127.0.0.1:{port}/{id}/{index}/{name}"),
    };
    assert_eq!(
        reply.streams,
        [
            stream(0, "Film [2024].mkv", 3 * GIB, "Film%20%5B2024%5D.mkv"),
            stream(1, "Film.en.srt", 40_000, "Film.en.srt")
        ]
    );
    let selected: Vec<bool> = h.files(&prefix(&film)).await.files.iter().map(|f| f.selected).collect();
    assert_eq!(selected, [true, true, false]);

    let unknown = torrent(91, "unknown", &[("a.mkv", GIB)]);
    let error = h.play(magnet(&unknown), &[0]).await.unwrap_err();
    assert_eq!(
        (error.code, error.message.as_str()),
        (ErrorCode::Usage, "5b5b5b has no file list yet, so it cannot be played")
    );
    assert_eq!(
        h.play(h.torrent_file(&film), &[3]).await.unwrap_err().message,
        "5a5a5a has 3 files, so it has no file 3"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn play_adds_its_files_to_a_paused_download_and_resumes_it() {
    let h = Harness::new();
    let film = torrent(92, "film", &[("film.mkv", GIB), ("film.srt", 40_000), ("extras.mkv", GIB)]);
    h.get(h.torrent_file(&film), &["extras.mkv"]).await.unwrap();
    h.changes(Request::Pause { refs: vec![prefix(&film)] }).await.unwrap();
    assert_eq!(h.states().await, ["paused"]);
    let reply = h.play(Target::Prefix(prefix(&film)), &[0, 2]).await.unwrap();
    assert_eq!(reply.job.selection, patterns(&["extras.mkv", "film.mkv"]));
    h.until("running again", |jobs| jobs[0].status.name() == "downloading").await;

    let every = torrent(93, "every", &[("a.mkv", GIB), ("b.mkv", GIB)]);
    h.get(h.torrent_file(&every), &[]).await.unwrap();
    assert_eq!(h.play(Target::Prefix(prefix(&every)), &[1]).await.unwrap().job.selection, Selection::All);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_played_download_runs_while_every_slot_is_taken() {
    let h = Harness::new();
    let torrents: Vec<fake::TorrentFile> = (94..98).map(|n| torrent(n, &format!("t{n}"), &[("f.mkv", GIB)])).collect();
    for t in &torrents {
        h.get(h.torrent_file(t), &[]).await.unwrap();
    }
    h.until("three downloading", |jobs| jobs.iter().filter(|j| j.status.name() == "downloading").count() == 3).await;
    assert_eq!(h.states().await[3], "queued");
    h.play(Target::Prefix(prefix(&torrents[3])), &[0]).await.unwrap();
    let film = torrent(98, "film", &[("film.mkv", GIB)]);
    h.play(h.torrent_file(&film), &[0]).await.unwrap();
    h.until("all five downloading", |jobs| jobs.iter().all(|j| j.status.name() == "downloading")).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn while_a_film_is_behind_its_player_the_other_downloads_trickle() {
    let h = Harness::new();
    h.swarm.set_rate(8 * MIB);
    let iso = torrent(99, "iso", &[("disc.iso", 40 * GIB)]);
    let film = torrent(100, "film", &[("film.mkv", 40 * GIB)]);
    h.get(h.torrent_file(&iso), &[]).await.unwrap();
    h.get(h.torrent_file(&film), &[]).await.unwrap();
    let rates = |jobs: &[Job]| jobs.iter().map(|j| j.progress.down_rate).collect::<Vec<_>>();
    h.until("both at full speed", |jobs| rates(jobs) == [8 * MIB, 8 * MIB]).await;

    let path = format!("/{}/0/film.mkv", film.info_hash.id().to_hex());
    let mut player = Player::connect(&h).await;
    let _watching = tokio::spawn(async move { player.get(&path, "bytes=40000000000-40000000099").await });
    h.until("the iso down to 64 KiB/s", |jobs| rates(jobs) == [64 * 1024, 8 * MIB]).await;

    h.changes(Request::Pause { refs: vec![prefix(&film)] }).await.unwrap();
    h.until("the iso back at full speed", |jobs| rates(jobs)[0] == 8 * MIB).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_other_downloads_keep_trickling_between_ffprobes_read_of_a_film_and_its_players() {
    let h = Harness::new();
    h.swarm.set_rate(8 * MIB);
    let iso = torrent(101, "iso", &[("disc.iso", 40 * GIB)]);
    let film = torrent(102, "film", &[("film.mkv", 40 * GIB)]);
    h.get(h.torrent_file(&iso), &[]).await.unwrap();
    h.get(h.torrent_file(&film), &[]).await.unwrap();
    let rates = |jobs: &[Job]| jobs.iter().map(|j| j.progress.down_rate).collect::<Vec<_>>();
    h.until("both at full speed", |jobs| rates(jobs) == [8 * MIB, 8 * MIB]).await;
    let path = format!("/{}/0/film.mkv", film.info_hash.id().to_hex());
    let mut ffprobe = Player::connect(&h).await;
    let probing = tokio::spawn(async move { ffprobe.get(&path, "bytes=40000000000-40000000099").await });
    h.until("the iso down to 64 KiB/s", |jobs| rates(jobs) == [64 * 1024, 8 * MIB]).await;

    probing.abort();
    let player_reads = Instant::now() + Duration::from_secs(3);
    while Instant::now() < player_reads {
        assert_eq!(rates(&h.status().await), [64 * 1024, 8 * MIB], "the iso trickles until the player reads");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

mod cast;
mod devices;
mod plays;
mod titles;
mod web;
