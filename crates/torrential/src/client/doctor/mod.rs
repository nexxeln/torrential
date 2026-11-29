//! `torrential doctor`: checks the sandbox, disk, state, engine, config and sources.

mod probe;

use std::fmt;
use std::path::Path;
use std::sync::Arc;

use serde::Serialize;
use torrential_core::Profile;

use super::rows::ranked_for;
use super::{connect, emit, launch};
use crate::output::format;
use crate::output::theme::Token;
use crate::output::{Body, Cell, Doc, DocKind, Mode, Typed};
use crate::skill::{self, Installed, State};
use torrential_daemon::env::Env;
use torrential_daemon::ffmpeg::Tools;
use torrential_daemon::ffmpeg::fetch::{self, Fetch, Ffmpeg, Found};
use torrential_daemon::paths::Paths;

pub fn run(env: &Env, mode: Mode, network: bool) -> u8 {
    use torrential_core::units::format_size;
    use torrential_daemon::disk::{Disk, RealDisk, reserve};
    let check = |check: Checked, status, detail: String| Check { check, status, detail };
    let mut checks = Vec::new();
    let mut fix = None;
    match launch::sandbox_signal(env, launch::send_udp) {
        Some(signal) => {
            let error = launch::sandbox_error(launch::Blocked::Network { signal: signal.clone() }, env);
            fix = error.hint.clone();
            checks.push(check(Checked::Sandbox, CheckStatus::Fail, signal));
        }
        None => checks.push(check(Checked::Sandbox, CheckStatus::Ok, "no sandbox detected".into())),
    }
    let paths = match Paths::from_process(env) {
        Ok(paths) => paths,
        Err(error) => {
            checks.push(check(Checked::State, CheckStatus::Fail, error.message));
            return emit(
                mode,
                &doctor(&checks, fix.clone()),
                &Typed { kind: DocKind::Doctor, body: Checks { checks: &checks } },
            );
        }
    };
    let settings = torrential_daemon::config::Config::load(&paths, env);
    let downloads = torrential_daemon::config::downloads_dir(settings.as_ref(), &paths);
    match RealDisk.space(&downloads) {
        Ok(space) => {
            let low = space.free < reserve(space.total);
            let detail = format!("{} free in {}", format_size(space.free), downloads.display());
            checks.push(check(Checked::Disk, if low { CheckStatus::Warn } else { CheckStatus::Ok }, detail));
        }
        Err(e) => checks.push(check(Checked::Disk, CheckStatus::Fail, format!("{}: {e}", downloads.display()))),
    }
    let state =
        if paths.state.exists() { torrential_daemon::paths::check_state_filesystem(&paths.state) } else { Ok(()) };
    match state {
        Ok(()) => checks.push(check(Checked::State, CheckStatus::Ok, paths.state.display().to_string())),
        Err(error) => checks.push(check(Checked::State, CheckStatus::Fail, error.message)),
    }
    let chosen = super::remote::Remotes::using(&paths);
    let found = match &chosen {
        Ok(Some(chosen)) => connect::remote(chosen, env).map(Some),
        Ok(None) => connect::running(&paths, env),
        Err(error) => Err(error.clone()),
    };
    let engine = match &found {
        Ok(Some(conn)) => match &conn.engine {
            connect::Engine::Local { .. } => EngineAt::Here,
            connect::Engine::Remote(address) => EngineAt::Remote(address.to_string()),
        },
        _ => EngineAt::Stopped,
    };
    match found {
        Ok(Some(conn)) => {
            let detail = match conn.engine {
                connect::Engine::Local { .. } => format!("running {} (pid {})", conn.engine_version, conn.pid),
                connect::Engine::Remote(address) => format!("running {} at {address}", conn.engine_version),
            };
            checks.push(check(Checked::Engine, CheckStatus::Ok, detail));
        }
        Ok(None) => {
            checks.push(check(Checked::Engine, CheckStatus::Ok, "not running; the next command starts it".into()))
        }
        Err(error) => checks.push(check(Checked::Engine, CheckStatus::Fail, error.message)),
    }
    let version = env.version();
    let shipped = skill::Shipped { text: skill::SKILL, version: &version };
    match skill::Layout::new(skill::Scope::User, env, Path::new("/")).and_then(|l| skill::status(&l, shipped)) {
        Ok(installed) => {
            let (row, skill_fix) = skill_check(&installed);
            checks.push(row);
            fix = fix.or(skill_fix);
        }
        Err(error) => checks.push(check(Checked::Skill, CheckStatus::Fail, error.message)),
    }
    let profile = match (&settings, torrential_daemon::machine::detect(env)) {
        (Ok(settings), Ok(machine)) => {
            profile_check(&Profile { detected: Some(machine), preferences: settings.preferences, ..Profile::default() })
        }
        (Err(_), _) => check(Checked::Profile, CheckStatus::Skipped, "the config has an error".into()),
        (_, Err(error)) => check(Checked::Profile, CheckStatus::Fail, error.message),
    };
    if let Ok(settings) = &settings {
        let saved = torrential_daemon::daemon::saved_listen_port(&paths.state);
        checks.push(port_check(settings.torrent_port, saved, &engine, held));
    }
    let fetch_ffmpeg = settings.as_ref().map_or(true, |settings| settings.ffmpeg.fetch);
    checks.extend(probe::checks(&paths, settings, network));
    checks.push(profile);
    checks.push(ffmpeg_check(env, &paths, fetch_ffmpeg));
    emit(mode, &doctor(&checks, fix), &Typed { kind: DocKind::Doctor, body: Checks { checks: &checks } })
}

#[derive(Serialize)]
struct Checks<'a> {
    checks: &'a [Check],
}

pub fn profile_check(profile: &Profile) -> Check {
    Check { check: Checked::Profile, status: CheckStatus::Ok, detail: ranked_for(profile) }
}

/// What a doctor line checks. Its JSON and its text are the same word.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Checked {
    Sandbox,
    Disk,
    State,
    Engine,
    Skill,
    Config,
    Sources,
    /// One search source, which `--network` asks.
    Source(String),
    Profile,
    Ffmpeg,
    Port,
}

impl fmt::Display for Checked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sandbox => f.write_str("sandbox"),
            Self::Disk => f.write_str("disk"),
            Self::State => f.write_str("state"),
            Self::Engine => f.write_str("engine"),
            Self::Skill => f.write_str("skill"),
            Self::Config => f.write_str("config"),
            Self::Sources => f.write_str("sources"),
            Self::Source(name) => write!(f, "source {name}"),
            Self::Profile => f.write_str("profile"),
            Self::Ffmpeg => f.write_str("ffmpeg"),
            Self::Port => f.write_str("port"),
        }
    }
}

impl serde::Serialize for Checked {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

#[derive(Clone, PartialEq, Debug, serde::Serialize)]
pub struct Check {
    pub check: Checked,
    pub status: CheckStatus,
    pub detail: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    Ok,
    Warn,
    Fail,
    Skipped,
}

impl CheckStatus {
    fn cell(self) -> Cell {
        match self {
            Self::Ok => Cell::styled("ok", Token::Mint),
            Self::Warn => Cell::styled("warn", Token::Accent),
            Self::Fail => Cell::styled("fail", Token::Error),
            Self::Skipped => Cell::styled("skipped", Token::Muted),
        }
    }
}

pub fn doctor(checks: &[Check], fix: Option<String>) -> Doc {
    let rows = checks
        .iter()
        .map(|c| vec![Cell::new(c.check.to_string()), c.status.cell(), Cell::new(c.detail.clone())])
        .collect();
    let probed = checks.iter().any(|c| matches!(c.check, Checked::Source(_)));
    let problems = checks
        .iter()
        .filter(|c| matches!(c.status, CheckStatus::Warn | CheckStatus::Fail))
        .filter(|c| !(probed && c.check == Checked::Sources))
        .count();
    Doc {
        body: Body::Table { header: vec!["CHECK", "STATUS", "DETAIL"], rows },
        summary: vec![format::count(problems, "problem")],
        next: fix,
    }
}

pub fn skill_check(installed: &[Installed]) -> (Check, Option<String>) {
    let states: Vec<State> = installed.iter().map(|i| i.state).collect();
    let detail = installed.iter().map(|i| format!("{} {}", i.target.name(), i.state.name())).collect::<Vec<_>>();
    let status = if states.iter().all(|s| *s == State::UpToDate) {
        CheckStatus::Ok
    } else if states.iter().all(|s| *s == State::Missing) {
        CheckStatus::Skipped
    } else {
        CheckStatus::Warn
    };
    let fixable = states.iter().all(|s| matches!(s, State::UpToDate | State::Missing | State::Outdated));
    let fix = (fixable && status != CheckStatus::Ok).then(|| "torrential skill install".to_string());
    (Check { check: Checked::Skill, status, detail: detail.join(", ") }, fix)
}

pub enum EngineAt {
    Here,
    Remote(String),
    Stopped,
}

// std reuses the address, so on macOS a listener on one interface's address goes unseen.
fn held(port: u16) -> bool {
    let bound = std::net::TcpListener::bind((std::net::Ipv4Addr::UNSPECIFIED, port));
    bound.is_err_and(|e| e.kind() == std::io::ErrorKind::AddrInUse)
}

pub fn port_check(
    configured: Option<std::num::NonZeroU16>,
    saved: Option<u16>,
    engine: &EngineAt,
    held: impl Fn(u16) -> bool,
) -> Check {
    let check = |status, detail: String| Check { check: Checked::Port, status, detail };
    let Some(port) = configured else {
        return check(
            CheckStatus::Ok,
            match saved {
                Some(port) => format!("{port}, chosen automatically; set torrent.port to choose one"),
                None => "chosen automatically when the engine first starts; set torrent.port to choose one".into(),
            },
        );
    };
    match (engine, held(port.get())) {
        (EngineAt::Remote(address), _) => check(
            CheckStatus::Skipped,
            format!("{port} from config.yaml here; the engine runs at {address}, which this machine cannot check"),
        ),
        (EngineAt::Here, true) => check(CheckStatus::Ok, format!("{port} from config.yaml, bound")),
        (EngineAt::Here, false) => check(
            CheckStatus::Fail,
            format!(
                "{port} from config.yaml, but nothing listens on it; the engine reads the port when it starts, \
                 so run torrential engine stop, or see its log"
            ),
        ),
        (EngineAt::Stopped, true) => check(
            CheckStatus::Fail,
            format!("{port} from config.yaml is held by another program, so the engine will not start"),
        ),
        (EngineAt::Stopped, false) => {
            check(CheckStatus::Ok, format!("{port} from config.yaml, free; the engine listens on it when it starts"))
        }
    }
}

/// The `torrential doctor` line about ffmpeg, which the web player uses to play what the browser
/// cannot read on its own: the one the engine runs, or what it does with none. `fetch` is what
/// config.yaml says about fetching one.
pub fn ffmpeg_check(env: &Env, paths: &Paths, fetch: bool) -> Check {
    let search = env.clone();
    let installed = Arc::new(move || Tools::find(&search));
    let ffmpeg = Ffmpeg::new(installed, fetch::root(&paths.state), Fetch::from_env(env, fetch));
    let found = ffmpeg.found();
    let refused = ffmpeg.refused();
    let converts = "the web player converts what the browser cannot read";
    let reads_itself = "the web player plays only MP4 and WebM files the browser reads itself";
    let (status, detail) = match (found, refused) {
        (Found::Installed(programs), _) => (CheckStatus::Ok, format!("{}; {converts}", programs.ffmpeg.display())),
        (Found::Fetched(programs), _) => {
            (CheckStatus::Ok, format!("{}, fetched by torrential; {converts}", programs.ffmpeg.display()))
        }
        (Found::Missing(Fetch::Build(_)), Some(error)) => {
            let hint = error.hint.map(|hint| format!("; {hint}")).unwrap_or_default();
            (CheckStatus::Warn, format!("{}{hint}", error.message))
        }
        (Found::Missing(Fetch::Build(build)), None) => (
            CheckStatus::Ok,
            format!(
                "not installed; torrential fetches ffmpeg {} ({}) the first time a file needs converting",
                build.version,
                torrential_core::units::format_size(build.size)
            ),
        ),
        (Found::Missing(Fetch::Off(_)), _) => {
            (CheckStatus::Warn, format!("not installed, and config.yaml turns off fetching it; {reads_itself}"))
        }
        (Found::Missing(Fetch::Unavailable), _) => {
            (CheckStatus::Warn, format!("ffmpeg and ffprobe not found; {reads_itself}"))
        }
    };
    Check { check: Checked::Ffmpeg, status, detail }
}
