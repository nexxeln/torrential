//! Counts a swarm as it is now: its trackers' scrape (BEP 15 over UDP, BEP 48 over HTTP), else the
//! peers the DHT knows. Also remembers which indexers reported counts far above another's.

use std::collections::hash_map::RandomState;
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, Hasher};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use futures_util::FutureExt;
use futures_util::future::{BoxFuture, Shared, join_all};
use percent_encoding::{NON_ALPHANUMERIC, percent_encode};
use tokio::net::UdpSocket;
use torrential_core::{Live, TorrentId};
use url::Url;

use crate::http::{Http, public};
use crate::metainfo::scraped;

/// Looks up the peers of a torrent on the DHT. `None` when the DHT is not running.
pub type Dht = Arc<dyn Fn(TorrentId) -> BoxFuture<'static, Option<u32>> + Send + Sync>;

/// How long a check waits for trackers and the DHT.
const WITHIN: Duration = Duration::from_secs(4);
const KEPT_FOR: Duration = Duration::from_secs(60 * 60);
/// A check nothing answered is tried again sooner, since the network may be back.
const UNREACHABLE_FOR: Duration = Duration::from_secs(5 * 60);
const MOST_KEPT: usize = 4096;
/// Trackers asked per torrent.
const MOST_TRACKERS: usize = 8;
/// Torrents with a count far above another indexer's before an indexer is doubted.
const DOUBTED_AFTER: usize = 3;

type Check = Shared<BoxFuture<'static, Live>>;

pub(crate) struct Checks {
    /// How many of the top candidates a search checks. 0 checks none.
    pub top: usize,
    http: Option<Http>,
    dht: RwLock<Option<Dht>>,
    kept: Mutex<HashMap<TorrentId, (Instant, Check)>>,
    inflated: Mutex<HashMap<String, HashSet<TorrentId>>>,
}

impl Checks {
    pub fn new(top: usize, http: Http) -> Checks {
        Checks { top, http: Some(http), ..Checks::off() }
    }

    pub fn off() -> Checks {
        Checks { top: 0, http: None, dht: RwLock::default(), kept: Mutex::default(), inflated: Mutex::default() }
    }

    pub fn set_dht(&self, dht: Dht) {
        *self.dht.write().unwrap_or_else(|e| e.into_inner()) = Some(dht);
    }

    /// The count taken of `id` lately, once it is in.
    pub fn known(&self, id: TorrentId) -> Option<Live> {
        let kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        let (at, check) = kept.get(&id)?;
        check.peek().copied().filter(|live| at.elapsed() < kept_for(*live))
    }

    /// The count of `id` on its way, if one is.
    pub fn counting(&self, id: TorrentId) -> Option<Check> {
        let kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        kept.get(&id).map(|(_, check)| check).filter(|check| check.peek().is_none()).cloned()
    }

    /// Starts counting `id`'s swarm through `trackers` unless a count is in or on its way.
    pub fn start(&self, id: TorrentId, trackers: &[String]) {
        let Some(http) = self.http.as_ref() else { return };
        let mut kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, check)) = kept.get(&id)
            && check.peek().is_none_or(|live| at.elapsed() < kept_for(*live))
        {
            return;
        }
        if kept.len() >= MOST_KEPT {
            kept.retain(|_, (at, check)| check.peek().is_some_and(|live| at.elapsed() < kept_for(*live)));
        }
        let dht = self.dht.read().unwrap_or_else(|e| e.into_inner()).clone();
        let task = tokio::spawn(count(http.detached(), dht, id, trackers.to_vec()));
        let check = task.map(|joined| joined.unwrap_or(Live::Unreachable)).boxed().shared();
        kept.insert(id, (Instant::now(), check));
    }

    #[cfg(test)]
    pub fn taken(&self, id: TorrentId, live: Live) {
        let check = futures_util::future::ready(live).boxed().shared();
        let _ = check.clone().now_or_never();
        self.kept.lock().unwrap().insert(id, (Instant::now(), check));
    }

    /// Notes that `indexer` reported a count for `id` far above another indexer's.
    pub fn inflated(&self, indexer: &str, id: TorrentId) {
        let mut inflated = self.inflated.lock().unwrap_or_else(|e| e.into_inner());
        inflated.entry(indexer.to_string()).or_default().insert(id);
    }

    /// Whether `indexer` has reported counts far above others often enough that its counts are
    /// doubted wherever no other indexer confirms them.
    pub fn doubted(&self, indexer: &str) -> bool {
        let inflated = self.inflated.lock().unwrap_or_else(|e| e.into_inner());
        inflated.get(indexer).is_some_and(|ids| ids.len() >= DOUBTED_AFTER)
    }
}

fn kept_for(live: Live) -> Duration {
    if live == Live::Unreachable { UNREACHABLE_FOR } else { KEPT_FOR }
}

/// The most seeders any of `trackers` reports for `id`, else what the DHT knows, by [`WITHIN`].
async fn count(http: Http, dht: Option<Dht>, id: TorrentId, trackers: Vec<String>) -> Live {
    let deadline = tokio::time::Instant::now() + WITHIN;
    let asked = trackers.iter().take(MOST_TRACKERS).map(|tracker| scrape(&http, tracker, id, deadline));
    let scrapes = tokio::time::timeout_at(deadline, join_all(asked).map(|answers| answers.into_iter().flatten().max()));
    let peers = async {
        match dht {
            Some(dht) => tokio::time::timeout_at(deadline, dht(id)).await.ok().flatten(),
            None => None,
        }
    };
    let (scraped, peers) = tokio::join!(scrapes, peers);
    match (scraped.ok().flatten(), peers) {
        (Some((seeders, leechers)), _) => Live::Trackers { seeders, leechers },
        (None, Some(peers)) => Live::Dht { peers },
        (None, None) => Live::Unreachable,
    }
}

async fn scrape(http: &Http, tracker: &str, id: TorrentId, deadline: tokio::time::Instant) -> Option<(u32, u32)> {
    let url = Url::parse(tracker).ok()?;
    match url.scheme() {
        "udp" => tokio::time::timeout_at(deadline, udp(&url, id.as_bytes())).await.ok().flatten(),
        "http" | "https" => {
            let url = scrape_url(&url, id.as_bytes())?;
            let body = http.get(&url, 64 << 10, deadline).await.ok()?;
            scraped(&body, id.as_bytes())
        }
        _ => None,
    }
}

/// The scrape URL of an HTTP tracker, which BEP 48 gives only to an announce URL whose last
/// segment starts with `announce`.
fn scrape_url(announce: &Url, hash: &[u8; 20]) -> Option<Url> {
    let mut url = announce.clone();
    let last = url.path_segments()?.next_back()?.to_string();
    let rest = last.strip_prefix("announce")?;
    url.path_segments_mut().ok()?.pop().push(&format!("scrape{rest}"));
    let hash = percent_encode(hash, NON_ALPHANUMERIC);
    let query = match url.query().filter(|q| !q.is_empty()) {
        Some(q) => format!("{q}&info_hash={hash}"),
        None => format!("info_hash={hash}"),
    };
    url.set_query(Some(&query));
    Some(url)
}

/// Asks a UDP tracker (BEP 15) for `hash`'s seeders and leechers. Only a tracker on the public
/// internet is asked.
async fn udp(url: &Url, hash: &[u8; 20]) -> Option<(u32, u32)> {
    const PROTOCOL: u64 = 0x0417_2710_1980;
    const ATTEMPT: Duration = Duration::from_millis(1500);
    let host = url.host_str()?.trim_start_matches('[').trim_end_matches(']');
    let addresses: Vec<SocketAddr> = tokio::net::lookup_host((host, url.port()?)).await.ok()?.collect();
    let address = *addresses.iter().find(|a| public(a.ip()))?;
    let bind: SocketAddr = if address.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" }.parse().ok()?;
    let socket = UdpSocket::bind(bind).await.ok()?;
    socket.connect(address).await.ok()?;

    let ask = async |request: &[u8], action: u32, transaction: u32, length: usize| -> Option<Vec<u8>> {
        let mut buffer = [0u8; 64];
        for _ in 0..2 {
            socket.send(request).await.ok()?;
            let Ok(Ok(read)) = tokio::time::timeout(ATTEMPT, socket.recv(&mut buffer)).await else { continue };
            let reply = &buffer[..read];
            if read >= length && reply[..4] == action.to_be_bytes() && reply[4..8] == transaction.to_be_bytes() {
                return Some(reply.to_vec());
            }
        }
        None
    };
    let transaction = random();
    let connect = [&PROTOCOL.to_be_bytes()[..], &0u32.to_be_bytes(), &transaction.to_be_bytes()].concat();
    let connected = ask(&connect, 0, transaction, 16).await?;
    let transaction = random();
    let request = [&connected[8..16], &2u32.to_be_bytes(), &transaction.to_be_bytes(), &hash[..]].concat();
    let reply = ask(&request, 2, transaction, 20).await?;
    let word = |at: usize| u32::from_be_bytes(reply[at..at + 4].try_into().unwrap_or_default());
    Some((word(8), word(16)))
}

fn random() -> u32 {
    RandomState::new().build_hasher().finish() as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_announce_url_scrapes_at_its_scrape_path() {
        let scrape = |announce: &str| scrape_url(&Url::parse(announce).unwrap(), &[0xab; 20]).map(String::from);
        let hash = "%AB".repeat(20);
        assert_eq!(
            scrape("http://tracker.example.org:6969/announce"),
            Some(format!("http://tracker.example.org:6969/scrape?info_hash={hash}"))
        );
        assert_eq!(
            scrape("https://t.example.org/x/announce.php?k=1"),
            Some(format!("https://t.example.org/x/scrape.php?k=1&info_hash={hash}"))
        );
        assert_eq!(scrape("http://t.example.org/a"), None);
    }
}
