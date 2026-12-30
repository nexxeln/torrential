//! Phones and TVs on the home network. This Mac lets a device in with a short code it shows, and
//! the device holds a token in a cookie from then on, as it does when it signs in with the password
//! `torrential devices password` sets. A TV that plays a cast keeps no cookie, so it
//! fetches its one file through a grant in the URL instead. This user's torrential sends the token
//! the engine writes for it when it starts. The HTTP guard asks this who sent each request.

use std::collections::HashMap;
use std::io;
use std::net::IpAddr;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use rusqlite::{Connection, params};
use sha2::{Digest, Sha256};
use tokio::sync::watch;
use tokio::time::Instant;
use torrential_core::{Device, DeviceList, Error, ErrorCode, PairingOffer, Password, TorrentId};

use super::db::{Db, sql_error};
use super::names::{Names, Tailnet};
use crate::config::Exposure;
use crate::fsutil::write_private;

/// How long a pairing code works.
pub(crate) const OFFER: Duration = Duration::from_secs(10 * 60);
/// Wrong codes after which an offer stops working, so guessing six digits has a 5 in a million
/// chance.
const WRONG_CODES: u32 = 5;
/// Pairing and sign-in tries one address may make in a minute.
const TRIES_PER_MINUTE: u32 = 10;
/// PBKDF2-HMAC-SHA256 rounds for a new password hash, as OWASP advises.
const PASSWORD_ROUNDS: NonZeroU32 = NonZeroU32::new(600_000).unwrap();
/// Tokens that open nothing one address may offer in a minute, in cookies or to the command line's
/// route, before the engine checks none from it until the minute ends. A removed phone's open page
/// offers its old cookie a few times before it shows the pairing page.
const MISSES_PER_MINUTE: u32 = 30;
/// Addresses whose tries are counted at once. Past this, older minutes are forgotten.
const TRIES_KEPT: usize = 1024;
/// How often a device's last request is written to the database, in seconds.
const SEEN_EVERY: i64 = 60;
/// The cookie that holds a device's token.
pub const COOKIE: &str = "torrential_device";
/// Where a cast grant's file is served.
pub const CAST: &str = "/cast/";

/// Who sent a request, which decides what it may reach.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Asker {
    /// This Mac: the web app over loopback, or this user's torrential with its token. Everything.
    Local,
    /// A paired phone or TV, by device ID: everything but adding and removing devices.
    Device(String),
    /// A TV playing a cast: the one file its grant names.
    Cast(Granted),
    /// Anyone else on the network: the pairing page and nothing more. `removed` when it holds the
    /// cookie of a device that is no longer paired.
    Stranger { removed: bool },
}

/// The file a cast grant serves.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Granted {
    pub id: TorrentId,
    pub index: u32,
    key: Key,
}

/// Where the engine listens.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Reach {
    /// 127.0.0.1 only, while nothing is paired.
    Loopback,
    /// Every address, while a device is paired, a code is open, or a TV plays a cast, and always
    /// on a server.
    Network,
}

/// 32 random bytes, which a cookie or a URL carries as 64 hex digits.
struct Token([u8; 32]);

impl Token {
    fn new() -> Result<Self, Error> {
        let mut bytes = [0; 32];
        random(&mut bytes)?;
        Ok(Self(bytes))
    }

    fn parse(hex: &str) -> Option<Self> {
        let digits = hex.as_bytes();
        if digits.len() != 64 {
            return None;
        }
        let mut bytes = [0; 32];
        for (byte, pair) in bytes.iter_mut().zip(digits.chunks(2)) {
            *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
        }
        Some(Self(bytes))
    }

    fn hex(&self) -> String {
        hex(&self.0)
    }

    fn key(&self) -> Key {
        Key(Sha256::digest(self.0).into())
    }
}

/// The SHA-256 of a token: all the engine keeps of it. Looking a token up by its hash means the
/// time a lookup takes says nothing about the tokens the engine holds.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
struct Key([u8; 32]);

fn random(bytes: &mut [u8]) -> Result<(), Error> {
    getrandom::fill(bytes).map_err(|e| Error::internal(format!("cannot read random bytes: {e}")))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if text.len() % 2 != 0 {
        return None;
    }
    text.as_bytes().chunks(2).map(|pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()).collect()
}

/// Why a pairing try did not let the device in.
#[derive(Debug)]
pub enum Refused {
    TooManyTries,
    NoOffer,
    WrongCode,
    /// The code stopped working after too many wrong ones.
    Burned,
    /// No password is set, so none signs in.
    NoPassword,
    WrongPassword,
    Failed(Error),
}

impl Refused {
    pub fn status(&self) -> &'static str {
        match self {
            Self::TooManyTries => "429 Too Many Requests",
            Self::NoOffer | Self::Burned | Self::NoPassword => "410 Gone",
            Self::WrongCode => "400 Bad Request",
            Self::WrongPassword => "401 Unauthorized",
            Self::Failed(_) => "500 Internal Server Error",
        }
    }

    pub fn error(self) -> Error {
        let message = match self {
            Self::TooManyTries => "too many tries from this device, so wait a minute and enter the code again",
            Self::NoOffer => {
                "no code is open, so choose Add a device on the computer running torrential and enter the code it shows"
            }
            Self::WrongCode => "that is not the code torrential shows, so check it and enter it again",
            Self::Burned => {
                "that code stopped working after too many wrong tries, so make a new one with Add a device on the computer running torrential"
            }
            Self::NoPassword => {
                "signing in with a password is off, so enter the code that Add a device shows on the computer running torrential"
            }
            Self::WrongPassword => "that is not the password, so check it and enter it again",
            Self::Failed(error) => return error,
        };
        Error::new(ErrorCode::NotPaired, message)
    }
}

struct Paired {
    device: Device,
    /// The `seen_at` the database has.
    written: i64,
}

struct Offer {
    code: String,
    /// Unix seconds, which the Mac shows.
    expires_at: i64,
    /// When the code stops working, on a clock that setting the Mac's time does not move.
    deadline: Instant,
    wrong: u32,
}

impl Offer {
    fn open(&self) -> bool {
        Instant::now() < self.deadline
    }
}

/// What the engine keeps of the password: a salted PBKDF2-HMAC-SHA256 hash, written as
/// `pbkdf2-sha256$<rounds>$<salt hex>$<hash hex>`.
#[derive(Clone, PartialEq, Eq, Debug)]
struct PasswordHash {
    rounds: NonZeroU32,
    salt: [u8; 16],
    hash: [u8; 32],
}

impl PasswordHash {
    fn new(password: &Password) -> Result<Self, Error> {
        let mut salt = [0; 16];
        random(&mut salt)?;
        let mut hash = [0; 32];
        let algorithm = aws_lc_rs::pbkdf2::PBKDF2_HMAC_SHA256;
        aws_lc_rs::pbkdf2::derive(algorithm, PASSWORD_ROUNDS, &salt, password.expose().as_bytes(), &mut hash);
        Ok(Self { rounds: PASSWORD_ROUNDS, salt, hash })
    }

    /// Compares in constant time.
    fn verify(&self, password: &str) -> bool {
        let algorithm = aws_lc_rs::pbkdf2::PBKDF2_HMAC_SHA256;
        aws_lc_rs::pbkdf2::verify(algorithm, self.rounds, &self.salt, password.as_bytes(), &self.hash).is_ok()
    }

    fn parse(text: &str) -> Option<Self> {
        let mut parts = text.trim().split('$');
        if parts.next()? != "pbkdf2-sha256" {
            return None;
        }
        let rounds = NonZeroU32::new(parts.next()?.parse().ok()?)?;
        let salt = unhex(parts.next()?)?.try_into().ok()?;
        let hash = unhex(parts.next()?)?.try_into().ok()?;
        parts.next().is_none().then_some(Self { rounds, salt, hash })
    }

    fn line(&self) -> String {
        format!("pbkdf2-sha256${}${}${}\n", self.rounds, hex(&self.salt), hex(&self.hash))
    }
}

struct Grant {
    id: TorrentId,
    index: u32,
    path: String,
}

struct State {
    paired: HashMap<Key, Paired>,
    offer: Option<Offer>,
    grants: HashMap<Key, Grant>,
    password: Option<PasswordHash>,
    tries: Tries,
    /// Tokens that opened nothing, by address.
    misses: Tries,
    names: Names,
    tailnet: Option<Tailnet>,
    /// Why the engine's last try to listen on the home network failed, or `None` after one that
    /// worked.
    refused: Option<io::ErrorKind>,
    exposure: Exposure,
}

/// The names devices reach this machine by, and how it faces the network, which the HTTP guard
/// reads once for each request.
pub struct Addressing {
    /// The .local name.
    pub local: Option<String>,
    /// The MagicDNS name on the tailnet.
    pub tailnet: Option<String>,
    pub exposure: Exposure,
}

impl State {
    fn reach(&self) -> Reach {
        let open = self.offer.as_ref().is_some_and(Offer::open) || self.password.is_some();
        let wanted = open || !self.paired.is_empty() || !self.grants.is_empty();
        if wanted || self.exposure.server { Reach::Network } else { Reach::Loopback }
    }

    fn device(&self, id: &str) -> Option<&Device> {
        self.paired.values().map(|paired| &paired.device).find(|device| device.id == id)
    }

    fn offer(&self, port: u16) -> Option<PairingOffer> {
        let offer = self.offer.as_ref().filter(|offer| offer.open())?;
        let tailnet_ip = self.tailnet.as_ref().map(|tailnet| tailnet.ip);
        let lan = self.names.lan.iter().find(|ip| Some(IpAddr::V4(**ip)) != tailnet_ip);
        let lan_address = lan.map(|ip| format!("http://{ip}:{port}"));
        let tailnet_address = self.tailnet.as_ref().map(|tailnet| format!("http://{}:{port}", tailnet.host()));
        // A .local name answers only on a home network, so a server whose best address is a public
        // one offers that address.
        let home = lan.is_none_or(|ip| ip.is_private() || ip.is_link_local());
        let local = self.names.local.as_ref().filter(|_| home).map(|name| format!("http://{name}:{port}"));
        let public = self.exposure.public_address.as_ref().map(|public| public.origin.clone());
        // A server is reached through its tailnet, at home and away; a computer at home by its .local name.
        let tailnet = self.exposure.server.then(|| tailnet_address.clone()).flatten();
        let address =
            public.or(tailnet).or(local).or_else(|| lan_address.clone()).or_else(|| tailnet_address.clone())?;
        Some(PairingOffer {
            code: offer.code.clone(),
            url: format!("{address}/pair#{}", offer.code),
            address,
            lan_address,
            tailnet_address,
            expires_at: offer.expires_at,
        })
    }

    fn list(&self, port: u16) -> DeviceList {
        let mut devices: Vec<Device> = self.paired.values().map(|paired| paired.device.clone()).collect();
        devices.sort_by(|a, b| (a.added_at, &a.id).cmp(&(b.added_at, &b.id)));
        let unreachable = self.refused.filter(|_| self.reach() == Reach::Network).map(|why| {
            format!(
                "no phone or TV can reach this computer yet, because torrential cannot listen on the home network on port {port} ({why}) and keeps trying"
            )
        });
        DeviceList { devices, offer: self.offer(port), unreachable, password: self.password.is_some() }
    }
}

/// Tries of one kind by address: the minute, and the tries in it.
#[derive(Default)]
struct Tries(HashMap<IpAddr, (i64, u32)>);

impl Tries {
    /// Counts a try from `from`. False once it has made more than `most` this minute.
    fn count(&mut self, from: IpAddr, now: i64, most: u32) -> bool {
        let minute = now.div_euclid(60);
        if self.0.len() >= TRIES_KEPT {
            self.0.retain(|_, (counted, _)| *counted == minute);
        }
        let tries = self.0.entry(from).or_insert((minute, 0));
        if tries.0 != minute {
            *tries = (minute, 0);
        }
        tries.1 += 1;
        tries.1 <= most
    }

    /// Whether `from` has made more than `most` tries this minute.
    fn spent(&self, from: IpAddr, now: i64, most: u32) -> bool {
        self.0.get(&from).is_some_and(|&(minute, tries)| minute == now.div_euclid(60) && tries > most)
    }
}

/// The paired devices, the open pairing offer, and the live cast grants. Paired devices are kept
/// in the `devices` table, on a connection of their own to the engine's database.
pub struct Devices {
    conn: Mutex<Connection>,
    path: PathBuf,
    state: Mutex<State>,
    reach: watch::Sender<Reach>,
    /// Counts removed devices and dropped grants, so a connection can end once its access does.
    revocations: watch::Sender<u64>,
    /// The token this user's torrential sends, new each time the engine starts.
    local: Token,
    /// Where the password's hash is kept, if this engine keeps one.
    password_file: Option<PathBuf>,
}

impl Devices {
    /// The devices paired before, reached as `exposure` says, and the password set before, whose
    /// hash `password_file` holds.
    pub fn open(db: &Db, exposure: Exposure, password_file: Option<&Path>) -> Result<Self, Error> {
        let password = match password_file.map(std::fs::read_to_string) {
            None => None,
            Some(Err(e)) if e.kind() == io::ErrorKind::NotFound => None,
            Some(Err(e)) => {
                let path = password_file.unwrap_or(Path::new("")).display();
                return Err(Error::new(ErrorCode::StateCorrupt, format!("cannot read {path}: {e}")));
            }
            Some(Ok(text)) => Some(PasswordHash::parse(&text).ok_or_else(|| {
                let path = password_file.unwrap_or(Path::new("")).display();
                Error::new(ErrorCode::StateCorrupt, format!("{path} holds no password hash torrential can read"))
                    .with_hint("run torrential devices password to set the password again")
            })?),
        };
        let (conn, path) = (db.open()?, db.path());
        let paired = {
            let mut stmt = conn
                .prepare("SELECT id, token_hash, name, added_at, seen_at, seen_from FROM devices")
                .map_err(|e| sql_error(path, e))?;
            let rows = stmt
                .query_map([], |r| {
                    let device = Device {
                        id: r.get(0)?,
                        name: r.get(2)?,
                        added_at: r.get(3)?,
                        seen_at: r.get(4)?,
                        seen_from: r.get(5)?,
                    };
                    Ok((r.get::<_, Vec<u8>>(1)?, device))
                })
                .map_err(|e| sql_error(path, e))?;
            let mut paired = HashMap::new();
            for row in rows {
                let (hash, device) = row.map_err(|e| sql_error(path, e))?;
                let key = Key(hash.try_into().map_err(|_| {
                    Error::new(ErrorCode::StateCorrupt, format!("{} has an unreadable device token", path.display()))
                })?);
                paired.insert(key, Paired { written: device.seen_at, device });
            }
            paired
        };
        let state = State {
            paired,
            offer: None,
            grants: HashMap::new(),
            password,
            tries: Tries::default(),
            misses: Tries::default(),
            names: Names::read(),
            tailnet: Tailnet::read(),
            refused: None,
            exposure,
        };
        let reach = watch::Sender::new(state.reach());
        Ok(Self {
            conn: Mutex::new(conn),
            path: path.to_path_buf(),
            state: Mutex::new(state),
            reach,
            revocations: watch::Sender::new(0),
            local: Token::new()?,
            password_file: password_file.map(Path::to_path_buf),
        })
    }

    /// The token this user's torrential sends, as 64 hex digits, for the engine to write where only
    /// this user can read it.
    pub fn local_token(&self) -> String {
        self.local.hex()
    }

    /// Whether `token` is the one this user's torrential sends. It compares hashes, as `holder`
    /// does, so the time it takes says nothing about the token.
    pub fn is_local(&self, token: &str) -> bool {
        Token::parse(token).is_some_and(|token| token.key() == self.local.key())
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn conn(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn fail(&self, e: rusqlite::Error) -> Error {
        sql_error(&self.path, e)
    }

    fn publish(&self, state: &State) {
        let reach = state.reach();
        self.reach.send_if_modified(|current| std::mem::replace(current, reach) != reach);
    }

    fn revoke(&self) {
        self.revocations.send_modify(|count| *count += 1);
    }

    /// Where the engine should listen, now and as it changes.
    pub fn reach(&self) -> watch::Receiver<Reach> {
        self.reach.subscribe()
    }

    /// Returns once the engine stops listening on the home network.
    pub async fn closed(&self) {
        let _ = self.reach.subscribe().wait_for(|reach| *reach == Reach::Loopback).await;
    }

    /// Records why the engine could not listen on the home network, or `None` once it could. True
    /// when that differs from what was recorded.
    pub fn refused(&self, why: Option<io::ErrorKind>) -> bool {
        std::mem::replace(&mut self.state().refused, why) != why
    }

    /// This Mac's .local name, as phones and TVs on the home network open it.
    pub fn local_name(&self) -> Option<String> {
        self.state().names.local.clone()
    }

    pub fn addressing(&self) -> Addressing {
        let state = self.state();
        let tailnet = state.tailnet.as_ref().and_then(|tailnet| tailnet.name.clone());
        Addressing { local: state.names.local.clone(), tailnet, exposure: state.exposure.clone() }
    }

    /// The paired devices and the open offer.
    pub fn list(&self, port: u16) -> DeviceList {
        self.state().list(port)
    }

    /// The device with this ID, if it is paired.
    pub fn device(&self, id: &str) -> Option<Device> {
        self.state().device(id).cloned()
    }

    /// Opens a pairing offer in place of any open one, and closes it once it expires. This Mac's
    /// names are read again for it, since a new Wi-Fi network, a renamed Mac or Tailscale starting
    /// changes them.
    pub fn add(self: &Arc<Self>, port: u16, now: i64) -> Result<DeviceList, Error> {
        let (names, tailnet) = (Names::read(), Tailnet::read());
        let public = self.state().exposure.public_address.is_some();
        if names.local.is_none() && names.lan.is_empty() && tailnet.is_none() && !public {
            return Err(Error::new(
                ErrorCode::NetworkUnavailable,
                "this computer is on no network, so no phone or TV can reach it",
            )
            .with_hint("join the home Wi-Fi or network, then add the device again"));
        }
        let mut number = [0u8; 4];
        let code = loop {
            random(&mut number)?;
            // Drawing again above the last whole million keeps every code equally likely.
            let n = u32::from_be_bytes(number);
            if n < 4_294_000_000 {
                break format!("{:06}", n % 1_000_000);
            }
        };
        let mut deadline = Instant::now() + OFFER;
        let list = {
            let mut state = self.state();
            state.names = names;
            state.tailnet = tailnet;
            state.offer = Some(Offer { code, expires_at: now + OFFER.as_secs() as i64, deadline, wrong: 0 });
            self.publish(&state);
            state.list(port)
        };
        let devices = Arc::downgrade(self);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep_until(deadline).await;
                match devices.upgrade().and_then(|devices| devices.expire()) {
                    Some(later) => deadline = later,
                    None => return,
                }
            }
        });
        Ok(list)
    }

    /// Closes the offer once its deadline has passed. The deadline of an offer still open, which
    /// a newer code can have.
    fn expire(&self) -> Option<Instant> {
        let mut state = self.state();
        let open = state.offer.as_ref().filter(|offer| offer.open()).map(|offer| offer.deadline);
        if open.is_none() {
            state.offer = None;
        }
        self.publish(&state);
        open
    }

    /// Locks a device out, ending the requests it has open.
    pub fn remove(&self, id: &str, port: u16) -> Result<DeviceList, Error> {
        let mut state = self.state();
        let Some(key) = state.paired.iter().find(|(_, paired)| paired.device.id == id).map(|(key, _)| *key) else {
            return Err(Error::new(ErrorCode::NotFound, format!("no device has the ID {id}"))
                .with_hint("run torrential devices to list them"));
        };
        self.conn().execute("DELETE FROM devices WHERE id = ?1", [id]).map_err(|e| self.fail(e))?;
        state.paired.remove(&key);
        self.publish(&state);
        self.revoke();
        Ok(state.list(port))
    }

    /// Lets a device in when `code` is the open offer's, and returns the token for its cookie.
    pub fn pair(&self, code: &str, agent: Option<&str>, from: IpAddr, now: i64) -> Result<(Device, String), Refused> {
        let mut state = self.state();
        if !state.tries.count(from, now, TRIES_PER_MINUTE) {
            return Err(Refused::TooManyTries);
        }
        let Some(offer) = state.offer.as_mut().filter(|offer| offer.open()) else {
            return Err(Refused::NoOffer);
        };
        let typed: String = code.chars().filter(char::is_ascii_digit).collect();
        if !same(&typed, &offer.code) {
            offer.wrong += 1;
            if offer.wrong < WRONG_CODES {
                return Err(Refused::WrongCode);
            }
            state.offer = None;
            self.publish(&state);
            return Err(Refused::Burned);
        }
        let admitted = self.admit(&mut state, agent, from, now)?;
        state.offer = None;
        self.publish(&state);
        Ok(admitted)
    }

    /// Sets the password a browser may sign in with, or with `None` turns signing in with one off.
    /// The hash is written where only this user can read it. Devices already in stay in.
    pub fn set_password(&self, password: Option<&Password>, port: u16) -> Result<DeviceList, Error> {
        let path = self
            .password_file
            .as_deref()
            .ok_or_else(|| Error::new(ErrorCode::LocalOnly, "this engine keeps no password, so none can be set"))?;
        let hash = password.map(PasswordHash::new).transpose()?;
        let written = match &hash {
            Some(hash) => write_private(path, hash.line().as_bytes()),
            None => std::fs::remove_file(path)
                .or_else(|e| if e.kind() == io::ErrorKind::NotFound { Ok(()) } else { Err(e) }),
        };
        written.map_err(|e| Error::new(ErrorCode::StorageError, format!("cannot write {}: {e}", path.display())))?;
        let mut state = self.state();
        state.password = hash;
        self.publish(&state);
        Ok(state.list(port))
    }

    /// Lets a browser in when `password` is the one set, and returns the token for its cookie.
    /// The hash is checked without holding the lock, since it takes a moment on purpose.
    pub fn sign_in(
        &self,
        password: &str,
        agent: Option<&str>,
        from: IpAddr,
        now: i64,
    ) -> Result<(Device, String), Refused> {
        let hash = {
            let mut state = self.state();
            if !state.tries.count(from, now, TRIES_PER_MINUTE) {
                return Err(Refused::TooManyTries);
            }
            state.password.clone().ok_or(Refused::NoPassword)?
        };
        if !hash.verify(password) {
            return Err(Refused::WrongPassword);
        }
        let mut state = self.state();
        // Turned off or changed while the hash was checked.
        if state.password.as_ref() != Some(&hash) {
            return Err(Refused::NoPassword);
        }
        let admitted = self.admit(&mut state, agent, from, now)?;
        self.publish(&state);
        Ok(admitted)
    }

    /// Pairs a new device, and returns it with the token for its cookie.
    fn admit(
        &self,
        state: &mut State,
        agent: Option<&str>,
        from: IpAddr,
        now: i64,
    ) -> Result<(Device, String), Refused> {
        let token = Token::new().map_err(Refused::Failed)?;
        let mut id = [0u8; 4];
        let id = loop {
            random(&mut id).map_err(Refused::Failed)?;
            let id = hex(&id);
            if state.device(&id).is_none() {
                break id;
            }
        };
        let name = unique_name(state, device_name(agent));
        let device = Device { id, name, added_at: now, seen_at: now, seen_from: Some(from.to_string()) };
        self.conn()
            .execute(
                "INSERT INTO devices (id, token_hash, name, added_at, seen_at, seen_from) VALUES (?1, ?2, ?3, ?4, ?4, ?5)",
                params![device.id, token.key().0.as_slice(), device.name, now, device.seen_from],
            )
            .map_err(|e| Refused::Failed(self.fail(e)))?;
        state.paired.insert(token.key(), Paired { device: device.clone(), written: now });
        Ok((device, token.hex()))
    }

    /// The paired device whose token a cookie holds, which counts as seen at `from` `now`.
    pub fn holder(&self, token: &str, from: IpAddr, now: i64) -> Option<Device> {
        let key = Token::parse(token)?.key();
        let (device, write) = {
            let mut state = self.state();
            let paired = state.paired.get_mut(&key)?;
            let from = Some(from.to_string());
            let write = now - paired.written >= SEEN_EVERY || paired.device.seen_from != from;
            (paired.device.seen_at, paired.device.seen_from) = (now, from);
            if write {
                paired.written = now;
            }
            (paired.device.clone(), write)
        };
        if write {
            let _ = self.conn().execute(
                "UPDATE devices SET seen_at = ?1, seen_from = ?2 WHERE id = ?3",
                params![now, device.seen_from, device.id],
            );
        }
        Some(device)
    }

    /// Counts a token from `from` that opened nothing.
    pub fn missed(&self, from: IpAddr, now: i64) {
        self.state().misses.count(from, now, MISSES_PER_MINUTE);
    }

    /// Whether `from` offered so many tokens that opened nothing this minute that the engine checks
    /// none from it until the minute ends.
    pub fn spent(&self, from: IpAddr, now: i64) -> bool {
        self.state().misses.spent(from, now, MISSES_PER_MINUTE)
    }

    /// A grant that serves file `index` of download `id` to whoever has its URL, until it is
    /// dropped. `name` gives the URL a file name a TV can show.
    pub fn grant(self: &Arc<Self>, id: TorrentId, index: u32, name: &str) -> Result<CastGrant, Error> {
        let token = Token::new()?;
        let path = format!("{CAST}{}/{}", token.hex(), super::http::url_name(name));
        let key = token.key();
        let mut state = self.state();
        state.grants.insert(key, Grant { id, index, path: path.clone() });
        self.publish(&state);
        Ok(CastGrant { devices: Arc::downgrade(self), key, token: token.hex(), path })
    }

    /// The file a live grant serves at exactly `path`.
    pub fn granted(&self, path: &str) -> Option<Granted> {
        let token = path.strip_prefix(CAST)?.split('/').next()?;
        let key = Token::parse(token)?.key();
        let state = self.state();
        let grant = state.grants.get(&key).filter(|grant| grant.path == path)?;
        Some(Granted { id: grant.id, index: grant.index, key })
    }

    fn drop_grant(&self, key: Key) {
        let mut state = self.state();
        if state.grants.remove(&key).is_some() {
            self.publish(&state);
            self.revoke();
        }
    }

    /// Returns once `asker` loses its access: its device removed, or its grant dropped. Never for
    /// this Mac or a stranger.
    pub async fn revoked(&self, asker: &Asker) {
        let holds = |state: &State| match asker {
            Asker::Device(id) => state.device(id).is_some(),
            Asker::Cast(granted) => state.grants.contains_key(&granted.key),
            Asker::Local | Asker::Stranger { .. } => true,
        };
        if matches!(asker, Asker::Local | Asker::Stranger { .. }) {
            return std::future::pending().await;
        }
        let mut revocations = self.revocations.subscribe();
        while holds(&self.state()) {
            if revocations.changed().await.is_err() {
                return;
            }
        }
    }
}

/// Lets whoever has its URL fetch one file, until it is dropped. A TV plays a cast from one.
pub struct CastGrant {
    devices: Weak<Devices>,
    key: Key,
    token: String,
    path: String,
}

impl CastGrant {
    /// The path the file is served at, such as `/cast/5f0c…/Sintel.mkv`, to put after the address
    /// the TV reaches this Mac by.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// The random part of the path, which no other grant's has.
    pub fn token(&self) -> &str {
        &self.token
    }
}

impl Drop for CastGrant {
    fn drop(&mut self) {
        if let Some(devices) = self.devices.upgrade() {
            devices.drop_grant(self.key);
        }
    }
}

/// Compares in the same time wherever the first difference is.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |differ, (x, y)| differ | (x ^ y)) == 0
}

/// What a browser's User-Agent says it runs on, the first match winning. TVs come first, since
/// their browsers also name Linux or Android.
const NAMES: [(&str, &str); 14] = [
    ("web0s", "LG TV"),
    ("webos", "LG TV"),
    ("tizen", "Samsung TV"),
    ("bravia", "Sony TV"),
    ("crkey", "Chromecast"),
    ("; aft", "Fire TV"),
    ("android tv", "Android TV"),
    ("smart-tv", "TV"),
    ("iphone", "iPhone"),
    ("ipad", "iPad"),
    ("android", "Android"),
    ("macintosh", "Mac"),
    ("windows", "Windows PC"),
    ("linux", "Linux computer"),
];

fn device_name(agent: Option<&str>) -> String {
    let agent = agent.unwrap_or_default().to_ascii_lowercase();
    NAMES.iter().find(|(mark, _)| agent.contains(mark)).map_or("Browser", |(_, name)| name).to_string()
}

/// `name`, or `name 2` and on when a paired device has it.
fn unique_name(state: &State, name: String) -> String {
    let taken = |candidate: &str| state.paired.values().any(|paired| paired.device.name == candidate);
    if !taken(&name) {
        return name;
    }
    (2..).map(|n| format!("{name} {n}")).find(|candidate| !taken(candidate)).expect("some number is free")
}

#[cfg(test)]
mod tests;
