//! Phones and TVs reaching the engine over the home network: this Mac's own address on the
//! network, so each request arrives from a network peer, as a phone's would.

use std::net::{IpAddr, Ipv4Addr};
use std::time::{Duration, Instant};

use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use torrential_core::protocol::{Request, Response, WIRE_VERSION, read_frame};
use torrential_core::{DeviceList, ErrorCode};

use super::super::devices::Reach;
use super::super::http;
use super::super::names::Names;
use super::{GIB, Harness, MIB, Outside, fake, torrent, written};
use crate::config::{Exposure, PublicAddress};

const IPHONE: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_1 like Mac OS X) AppleWebKit/605.1.15 Mobile/15E148";

/// The machine's address on the home network, which these tests reach the engine by.
pub(super) fn lan() -> Ipv4Addr {
    Names::read()
        .lan
        .first()
        .copied()
        .expect("these tests need an address on a home network, and this machine has none")
}

struct Answer {
    status: u16,
    headers: String,
    body: Vec<u8>,
}

impl Answer {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.lines().find_map(|line| line.strip_prefix(&format!("{name}: ")))
    }

    fn json(&self) -> Value {
        serde_json::from_slice(&self.body)
            .unwrap_or_else(|_| panic!("not JSON: {}", String::from_utf8_lossy(&self.body)))
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    fn error(&self) -> (u16, String, String) {
        let error = &self.json()["error"];
        (self.status, error["code"].as_str().unwrap().into(), error["message"].as_str().unwrap().into())
    }
}

/// A browser on another machine: it reaches the engine by `ip`, names `host`, and keeps the
/// cookie the engine gives it.
struct Browser {
    ip: IpAddr,
    port: u16,
    host: String,
    cookie: Option<String>,
}

impl Browser {
    fn on(ip: Ipv4Addr, h: &Harness) -> Self {
        let port = h.running.ctx.http_port;
        Self { ip: IpAddr::V4(ip), port, host: format!("{ip}:{port}"), cookie: None }
    }

    async fn send(&self, method: &str, path: &str, headers: &[&str], body: &str) -> Answer {
        let mut stream = TcpStream::connect((self.ip, self.port)).await.unwrap();
        let mut request = format!("{method} {path} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n", self.host);
        for header in headers {
            request.push_str(&format!("{header}\r\n"));
        }
        if let Some(cookie) = &self.cookie {
            request.push_str(&format!("Cookie: theme=dark; {cookie}\r\n"));
        }
        if !body.is_empty() {
            request.push_str(&format!("Content-Type: application/json\r\nContent-Length: {}\r\n", body.len()));
        }
        request.push_str("\r\n");
        request.push_str(body);
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut answer = Vec::new();
        tokio::time::timeout(Duration::from_secs(10), stream.read_to_end(&mut answer)).await.unwrap().unwrap();
        let split = answer.windows(4).position(|w| w == b"\r\n\r\n").expect("a whole head");
        let head = String::from_utf8_lossy(&answer[..split]).into_owned();
        let mut lines = head.lines();
        let status = lines.next().unwrap().split(' ').nth(1).unwrap().parse().unwrap();
        let mut headers: Vec<String> = lines
            .map(|line| {
                let (k, v) = line.split_once(": ").unwrap();
                format!("{}: {v}\n", k.to_ascii_lowercase())
            })
            .collect();
        headers.sort();
        Answer { status, headers: headers.concat(), body: answer[split + 4..].to_vec() }
    }

    async fn get(&self, path: &str) -> Answer {
        self.send("GET", path, &[], "").await
    }

    /// Pairs with `code`, keeping the cookie the engine sets.
    async fn pair(&mut self, code: &str) -> Answer {
        let answer = self
            .send("POST", "/api/pair", &[&format!("User-Agent: {IPHONE}")], &format!(r#"{{"code":"{code}"}}"#))
            .await;
        if let Some(cookie) = answer.header("set-cookie") {
            self.cookie = Some(cookie.split(';').next().unwrap().to_string());
        }
        answer
    }
}

async fn devices(h: &Harness, request: Request) -> DeviceList {
    match h.ask(request).await {
        Response::Devices { list } => list,
        other => panic!("not a device list: {other:?}"),
    }
}

/// Waits until the engine listens on `ip`, or until it stops.
pub(super) async fn listening(h: &Harness, ip: Ipv4Addr, on: bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while TcpStream::connect((ip, h.running.ctx.http_port)).await.is_ok() != on {
        assert!(
            Instant::now() < deadline,
            "the engine never {} listening on {ip}",
            if on { "started" } else { "stopped" }
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_reaches_nothing_until_it_pairs_and_nothing_once_it_is_removed() {
    let ip = lan();
    let h = Harness::new();
    let film = torrent(70, "film", &[("film.mp4", 2 * MIB)]);
    written(&h.downloads().join("film/film.mp4"), 2 * MIB);
    h.swarm.set_rate(100 * GIB);
    h.get(h.torrent_file(&film), &[]).await.unwrap();
    h.until("done", |jobs| jobs[0].status.name() == "done").await;
    let file = format!("/{}/0/film.mp4", film.info_hash.id().to_hex());
    listening(&h, ip, false).await;

    let offer = devices(&h, Request::AddDevice).await.offer.unwrap();
    listening(&h, ip, true).await;
    let mut phone = Browser::on(ip, &h);
    let not_paired = (
        401,
        "not_paired".to_string(),
        "this device is not paired with torrential, so open /pair and enter the code that Add a device shows"
            .to_string(),
    );
    for path in ["/api/jobs", "/api/home", "/api/devices", "/api/me", "/api/search?q=sintel", "/api/stream?id=x&file=0"]
    {
        assert_eq!(phone.get(path).await.error(), not_paired, "{path}");
    }
    let refused = phone.send("POST", "/api/remove", &[], r#"{"refs":["all"]}"#).await;
    assert_eq!(refused.error(), not_paired);
    for path in ["/", "/downloads", file.as_str(), "/assets/index.js", "/title/tt0063350"] {
        let page = phone.get(path).await;
        assert_eq!((page.status, page.header("location")), (303, Some("/pair")), "{path}");
    }
    let mut idle = TcpStream::connect((ip, h.running.ctx.http_port)).await.unwrap();
    let page = phone.get("/pair").await;
    assert_eq!(page.status, 200);
    assert!(page.text().contains("Enter the code that Add a device shows on the computer running torrential."));

    let wrong = format!("{:06}", (offer.code.parse::<u32>().unwrap() + 1) % 1_000_000);
    assert_eq!(phone.pair(&wrong).await.status, 400);
    assert_eq!(phone.cookie, None);
    let paired = phone.pair(&offer.code).await;
    assert_eq!(paired.status, 200);
    let cookie = paired.header("set-cookie").unwrap();
    assert!(cookie.ends_with("; Path=/; Max-Age=34560000; HttpOnly; SameSite=Strict"), "{cookie}");
    assert_eq!(paired.json()["device"]["name"], "iPhone");

    assert_eq!(phone.get("/api/jobs").await.json()["jobs"][0]["name"], "film");
    assert_eq!(phone.get("/api/me").await.json()["device"]["name"], "iPhone");
    let home = phone.get("/").await;
    assert_eq!((home.status, home.header("set-cookie").is_some()), (200, true), "a visit renews the cookie");
    let bytes = phone.send("GET", &file, &["Range: bytes=0-99"], "").await;
    assert_eq!((bytes.status, bytes.body.len()), (206, 100));
    let mac_only =
        (403, "local_only".to_string(), "only the computer running torrential can add or remove devices".to_string());
    assert_eq!(phone.get("/api/devices").await.error(), mac_only);
    assert_eq!(phone.send("POST", "/api/devices/add", &[], "{}").await.error(), mac_only);
    assert_eq!(phone.get("/pair").await.header("location"), Some("/"));

    let id = paired.json()["device"]["id"].as_str().unwrap().to_string();
    let events = {
        let mut stream = TcpStream::connect((phone.ip, phone.port)).await.unwrap();
        let cookie = phone.cookie.clone().unwrap();
        let request = format!("GET /api/events HTTP/1.1\r\nHost: {}\r\nCookie: {cookie}\r\n\r\n", phone.host);
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut first = [0; 64];
        let read = stream.read(&mut first).await.unwrap();
        assert!(first[..read].starts_with(b"HTTP/1.1 200 OK"));
        stream
    };
    let left = devices(&h, Request::RemoveDevice { id }).await;
    assert_eq!(left.devices, []);
    let mut events = events;
    let mut rest = Vec::new();
    tokio::time::timeout(Duration::from_secs(2), events.read_to_end(&mut rest))
        .await
        .expect("removing the phone ends the events it was receiving")
        .unwrap();
    listening(&h, ip, false).await;
    let mut nothing = Vec::new();
    tokio::time::timeout(Duration::from_secs(2), idle.read_to_end(&mut nothing))
        .await
        .expect("a connection from the network closes with the network")
        .unwrap();

    devices(&h, Request::AddDevice).await;
    listening(&h, ip, true).await;
    let removed = (
        401,
        "not_paired".to_string(),
        "this device was removed from torrential, so open /pair and enter a new code from Add a device".to_string(),
    );
    assert_eq!(phone.get("/api/jobs").await.error(), removed);
    assert_eq!(phone.get(&file).await.header("location"), Some("/pair"));
    assert!(phone.get("/pair").await.text().contains("This device was removed, so enter a new code"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_from_the_network_must_name_this_mac_and_come_from_its_own_page() {
    let ip = lan();
    let h = Harness::new();
    let offer = devices(&h, Request::AddDevice).await.offer.unwrap();
    listening(&h, ip, true).await;
    let port = h.running.ctx.http_port;
    let mut phone = Browser::on(ip, &h);
    phone.pair(&offer.code).await;
    assert_eq!(phone.get("/api/jobs").await.status, 200);

    let name = h.running.ctx.devices.local_name().unwrap();
    let by_name = Browser { host: format!("{name}:{port}"), ..Browser::on(ip, &h) };
    assert_eq!(by_name.get("/pair").await.status, 200, "the .local name");
    let elsewhere =
        format!("torrential answers only at its own address, so open http://{name}:{port} on this device instead.\n");
    for host in
        [format!("rebound.example:{port}"), format!("{ip}:{}", port + 1), ip.to_string(), format!("127.0.0.1:{port}")]
    {
        let page =
            Browser { host: host.clone(), cookie: phone.cookie.clone(), ..Browser::on(ip, &h) }.get("/api/jobs").await;
        assert_eq!((page.status, page.text()), (403, elsewhere.clone()), "{host}");
    }
    let own_origin = format!("Origin: http://{ip}:{port}");
    assert_eq!(phone.send("POST", "/api/pause", &[&own_origin], r#"{"refs":["x"]}"#).await.status, 404);
    for headers in [
        vec!["Sec-Fetch-Site: cross-site".to_string()],
        vec!["Sec-Fetch-Site: same-site".to_string()],
        vec!["Origin: https://example.org".to_string()],
        vec![format!("Origin: http://{ip}:3000")],
        vec!["Origin: null".to_string()],
    ] {
        let headers: Vec<&str> = headers.iter().map(String::as_str).collect();
        let answer = phone.send("POST", "/api/pause", &headers, r#"{"refs":["x"]}"#).await;
        assert_eq!(answer.status, 403, "{headers:?}");
    }
    let form = phone.send("POST", "/api/pair", &["Content-Type: text/plain"], "").await;
    assert_eq!(form.status, 415, "a cross-site form cannot send JSON");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_listens_with_nothing_paired_and_lets_its_phone_in_by_any_name() {
    let ip = lan();
    let h = Harness::with_outside(
        fake::Search::new(fake::isos()),
        Outside { exposure: Exposure { server: true, public_address: None }, ..Outside::default() },
    );
    listening(&h, ip, true).await;
    let mut phone = Browser { host: "box.example.net:8080".into(), ..Browser::on(ip, &h) };
    let not_paired = (
        401,
        "not_paired".to_string(),
        "this device is not paired with torrential, so open /pair and enter the code that Add a device shows"
            .to_string(),
    );
    assert_eq!(phone.get("/api/jobs").await.error(), not_paired);
    assert_eq!(phone.get("/").await.header("location"), Some("/pair"));
    assert_eq!(phone.get("/pair").await.status, 200);

    let offer = devices(&h, Request::AddDevice).await.offer.unwrap();
    assert_eq!(phone.pair(&offer.code).await.status, 200);
    assert_eq!(phone.get("/api/jobs").await.status, 200, "a name the server cannot know");
    let cross_site = phone.send("POST", "/api/pause", &["Sec-Fetch-Site: cross-site"], r#"{"refs":["x"]}"#).await;
    assert_eq!(cross_site.status, 403);

    let id = phone.get("/api/me").await.json()["device"]["id"].as_str().unwrap().to_string();
    devices(&h, Request::RemoveDevice { id }).await;
    assert_eq!(*h.running.ctx.devices.reach().borrow(), Reach::Network, "a server keeps listening");
    assert_eq!(phone.get("/pair").await.status, 200);
}

/// Caddy in front of the engine on the same machine, at the public address.
#[tokio::test(flavor = "multi_thread")]
async fn a_phone_pairs_through_a_proxy_at_the_public_address_with_a_secure_cookie_and_is_never_this_mac() {
    let public_address = PublicAddress::parse("https://tv.example.com");
    let exposure = Exposure { server: false, public_address };
    let h = Harness::with_outside(fake::Search::new(fake::isos()), Outside { exposure, ..Outside::default() });
    let port = h.running.ctx.http_port;
    let offer = devices(&h, Request::AddDevice).await.offer.unwrap();
    assert_eq!(
        (offer.address.as_str(), offer.url.as_str()),
        ("https://tv.example.com", format!("https://tv.example.com/pair#{}", offer.code).as_str())
    );
    listening(&h, lan(), true).await;
    let mut phone = Browser { ip: IpAddr::V4(Ipv4Addr::LOCALHOST), port, host: "tv.example.com".into(), cookie: None };
    let forwarded = "X-Forwarded-For: 198.51.100.4";
    let not_paired = |answer: Answer| answer.error().1;
    assert_eq!(not_paired(phone.send("GET", "/api/devices", &[forwarded], "").await), "not_paired");
    assert_eq!(not_paired(phone.get("/api/jobs").await), "not_paired", "the public address alone");
    let rewritten = Browser { host: format!("127.0.0.1:{port}"), ..Browser::on(Ipv4Addr::LOCALHOST, &h) };
    assert_eq!(
        not_paired(rewritten.send("GET", "/api/jobs", &[forwarded], "").await),
        "not_paired",
        "a proxy that rewrites Host"
    );

    let body = format!(r#"{{"code":"{}"}}"#, offer.code);
    let agent = format!("User-Agent: {IPHONE}");
    let paired = phone.send("POST", "/api/pair", &[forwarded, "Origin: https://tv.example.com", &agent], &body).await;
    assert_eq!(paired.status, 200);
    let cookie = paired.header("set-cookie").unwrap();
    assert!(cookie.ends_with("; HttpOnly; SameSite=Strict; Secure"), "{cookie}");
    phone.cookie = Some(cookie.split(';').next().unwrap().to_string());
    assert_eq!(phone.send("GET", "/api/jobs", &[forwarded], "").await.status, 200);
    assert_eq!(phone.send("GET", "/api/devices", &[forwarded], "").await.error().1, "local_only");
    let other_site =
        phone.send("POST", "/api/pause", &[forwarded, "Origin: https://example.org"], r#"{"refs":["x"]}"#).await;
    assert_eq!(other_site.status, 403);
    let path = format!("{}?version=0.1.0&wire={WIRE_VERSION}", crate::wire::PATH);
    let token = format!("Authorization: Bearer {}", h.token());
    let through = phone.send("POST", &path, &[forwarded, &token], r#"{"op":"hello"}"#).await;
    assert_eq!(through.status, 401, "this user's token counts only from this Mac");

    assert_eq!(mac_again(port).get("/api/devices").await.status, 200, "the web app on this Mac");
}

/// Waits out the last seconds of a minute, so tries counted by the minute all fall in one.
async fn early_in_a_minute() {
    let second = torrential_core::time::now().rem_euclid(60);
    if second > 50 {
        tokio::time::sleep(Duration::from_secs((61 - second) as u64)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_address_that_offers_tokens_that_open_nothing_gets_no_more_checked_this_minute() {
    let ip = lan();
    let h = Harness::new();
    let port = h.running.ctx.http_port;
    let offer = devices(&h, Request::AddDevice).await.offer.unwrap();
    listening(&h, ip, true).await;
    let mut phone = Browser::on(ip, &h);
    phone.pair(&offer.code).await;
    let seen_from = || async { devices(&h, Request::Devices).await.devices[0].seen_from.clone() };
    assert_eq!(seen_from().await, Some(ip.to_string()));
    early_in_a_minute().await;

    for n in 0..31 {
        let guess = Browser { cookie: Some(format!("torrential_device={:064x}", n + 1)), ..Browser::on(ip, &h) };
        assert_eq!(guess.get("/api/jobs").await.error().1, "not_paired", "guess {n}");
    }
    let refused = Browser { cookie: Some(format!("torrential_device={:064x}", 99)), ..Browser::on(ip, &h) };
    let refused = refused.get("/api/jobs").await;
    assert_eq!((refused.status, refused.header("retry-after")), (429, Some("60")));
    assert_eq!(phone.get("/api/jobs").await.status, 429, "a device at that address waits the minute out too");
    assert_eq!(Browser::on(ip, &h).get("/pair").await.status, 200, "the pairing page needs no token");
    let elsewhere = Browser { ip: IpAddr::V4(Ipv4Addr::LOCALHOST), host: format!("127.0.0.1:{port}"), ..phone };
    let forwarded = elsewhere.send("GET", "/api/jobs", &["X-Forwarded-For: 198.51.100.9"], "").await;
    assert_eq!(forwarded.status, 200, "the same device from another address");
    assert_eq!(seen_from().await, Some("198.51.100.9".to_string()));

    let path = format!("{}?version=0.1.0&wire={WIRE_VERSION}", crate::wire::PATH);
    let hello = r#"{"op":"hello"}"#;
    for n in 0..31 {
        let wrong = format!("Authorization: Bearer {:064x}", n + 1);
        assert_eq!(mac_again(port).send("POST", &path, &[&wrong], hello).await.status, 401, "guess {n}");
    }
    let token = format!("Authorization: Bearer {}", h.token());
    assert_eq!(mac_again(port).send("POST", &path, &[&token], hello).await.status, 429, "even the right token");
    assert_eq!(mac_again(port).get("/api/me").await.status, 200, "the web app on this Mac sends no token");
}

#[tokio::test(flavor = "multi_thread")]
async fn every_answer_says_nosniff_and_the_app_page_runs_only_its_own_scripts() {
    let ip = lan();
    let h = Harness::new();
    let port = h.running.ctx.http_port;
    let page = mac_again(port).get("/").await;
    assert_eq!(page.status, 200);
    assert_eq!(
        page.header("content-security-policy"),
        Some(
            "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data: blob:; media-src 'self' blob:; \
             connect-src 'self'; font-src 'self'; worker-src 'self' blob:; object-src 'none'; base-uri 'none'; \
             form-action 'self'; frame-ancestors 'none'"
        )
    );
    devices(&h, Request::AddDevice).await;
    listening(&h, ip, true).await;
    let answers = [
        ("the app", mac_again(port).get("/").await),
        ("JSON", mac_again(port).get("/api/me").await),
        ("a missing asset", mac_again(port).get("/assets/missing.js").await),
        ("a missing file", mac_again(port).get(&format!("/{}/0/x.mp4", "ab".repeat(20))).await),
        ("another website", mac_again(port).send("GET", "/api/me", &["Sec-Fetch-Site: cross-site"], "").await),
        ("the pairing page", Browser::on(ip, &h).get("/pair").await),
        ("a stranger's API call", Browser::on(ip, &h).get("/api/jobs").await),
    ];
    for (what, answer) in answers {
        assert_eq!(answer.header("x-content-type-options"), Some("nosniff"), "{what}: {}", answer.headers);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_token_over_loopback_reaches_the_command_lines_requests_whatever_the_address() {
    let ip = lan();
    let h = Harness::new();
    let offer = devices(&h, Request::AddDevice).await.offer.unwrap();
    listening(&h, ip, true).await;
    let mut phone = Browser::on(ip, &h);
    phone.pair(&offer.code).await;
    assert_eq!(phone.get("/api/jobs").await.status, 200);
    let (port, token, wrong) = (h.running.ctx.http_port, h.token(), "0".repeat(64));
    let path = format!("{}?version=0.1.0&wire={WIRE_VERSION}", crate::wire::PATH);
    let bearer = |token: &str| format!("Authorization: Bearer {token}");
    let hello = r#"{"op":"hello"}"#;

    for (who, browser, token) in [
        ("another machine", Browser::on(ip, &h), None),
        ("another machine with a wrong token", Browser::on(ip, &h), Some(&wrong)),
        ("another machine with this user's token", Browser::on(ip, &h), Some(&token)),
        ("a paired phone", phone, None),
        ("this Mac without a token", mac_again(port), None),
        ("this Mac with a wrong token", mac_again(port), Some(&wrong)),
    ] {
        let headers: Vec<String> = token.map(|token| bearer(token)).into_iter().collect();
        let headers: Vec<&str> = headers.iter().map(String::as_str).collect();
        let answer = browser.send("POST", &path, &headers, hello).await;
        assert_eq!((answer.status, answer.header("www-authenticate")), (401, Some("Bearer")), "{who}");
    }
    let mine = mac_again(port).send("POST", &path, &[&bearer(&token)], hello).await;
    assert_eq!(mine.status, 200);
    assert!(mine.text().contains(r#""type":"hello","engine_version":"0.1.0""#), "{}", mine.text());
}

/// What the engine at `ip` answers torrential on another machine that sends `token`: the reply, or
/// the status of an answer without one.
async fn from_another_machine(ip: Ipv4Addr, port: u16, token: &str, request: Request) -> Result<Response, u16> {
    let (address, token) = (crate::wire::Address { tls: false, host: ip.to_string(), port }, token.to_string());
    tokio::task::spawn_blocking(move || {
        let client = crate::wire::Client { version: "0.1.0", wire: WIRE_VERSION };
        match crate::wire::post(&address, &token, client, &request, Duration::from_secs(10)).unwrap() {
            crate::wire::Answer::Frames(mut frames) => Ok(read_frame(&mut frames).unwrap().unwrap()),
            crate::wire::Answer::Status(status) => Err(status),
        }
    })
    .await
    .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_paired_machine_reaches_what_a_device_may_ask_and_a_stranger_reaches_nothing() {
    let ip = lan();
    let h = Harness::new();
    let port = h.running.ctx.http_port;
    let offer = devices(&h, Request::AddDevice).await.offer.unwrap();
    listening(&h, ip, true).await;
    let mut laptop = Browser::on(ip, &h);
    laptop.pair(&offer.code).await;
    let token = laptop.cookie.unwrap().strip_prefix("torrential_device=").unwrap().to_string();
    let ask = |request| from_another_machine(ip, port, &token, request);

    assert!(matches!(ask(Request::Hello).await, Ok(Response::Hello { wire: WIRE_VERSION, .. })));
    assert!(matches!(ask(Request::Status { refs: vec![] }).await, Ok(Response::Jobs { .. })));
    let refused = [
        Request::AddDevice,
        Request::Devices,
        Request::Shutdown { asked: true },
        Request::Get(torrential_core::protocol::GetRequest {
            target: torrential_core::Target::Prefix("9b5212".into()),
            dir: Some("/tmp".into()),
            files: vec![],
            max_size: None,
            dry_run: false,
        }),
        Request::Files { target: torrential_core::Target::TorrentFile("/etc/passwd".into()), timeout_ms: 1000 },
    ];
    for request in refused {
        let answer = ask(request.clone()).await;
        let Ok(Response::Error { error }) = answer else { panic!("{request:?} answered {answer:?}") };
        assert_eq!(error.code, ErrorCode::LocalOnly, "{request:?}");
    }
    assert!(matches!(ask(Request::Hello).await, Ok(Response::Hello { .. })), "the engine still runs");
    assert_eq!(devices(&h, Request::Devices).await.devices.len(), 1, "no device was added");

    let local = h.token();
    for (who, token) in [("a wrong token", "0".repeat(64)), ("this Mac's token from another machine", local)] {
        assert_eq!(from_another_machine(ip, port, &token, Request::Hello).await.err(), Some(401), "{who}");
    }
    let id = devices(&h, Request::Devices).await.devices[0].id.clone();
    // An open code keeps the engine on the network once the laptop is gone.
    devices(&h, Request::AddDevice).await;
    devices(&h, Request::RemoveDevice { id }).await;
    assert_eq!(ask(Request::Hello).await.err(), Some(401), "a removed machine");
}

#[tokio::test(flavor = "multi_thread")]
async fn only_this_machine_and_its_paired_machines_reach_the_indexers() {
    let ip = lan();
    let h = Harness::new();
    let port = h.running.ctx.http_port;
    let config = Harness::paths(&h.dir).config.join("config.yaml");
    std::fs::create_dir_all(config.parent().unwrap()).unwrap();
    let text =
        "# mine\nsources:\n  torznab:\n    - name: filelist\n      url: http://127.0.0.1:9/api\n      api_key: k3y\n";
    std::fs::write(&config, text).unwrap();
    let offer = devices(&h, Request::AddDevice).await.offer.unwrap();
    listening(&h, ip, true).await;
    let mut laptop = Browser::on(ip, &h);
    laptop.pair(&offer.code).await;
    let token = laptop.cookie.unwrap().strip_prefix("torrential_device=").unwrap().to_string();
    let ask = |request| from_another_machine(ip, port, &token, request);

    let Ok(Response::Indexers { list }) = ask(Request::Indexers).await else { panic!("a paired machine lists them") };
    let reply = serde_json::to_string(&list).unwrap();
    assert!(reply.contains(r#""name":"filelist""#) && !reply.contains("k3y"), "{reply}");

    let remove = Request::RemoveIndexer { name: "filelist".into() };
    let body = serde_json::to_string(&remove).unwrap();
    let path = format!("{}?version=0.1.0&wire={WIRE_VERSION}", crate::wire::PATH);
    let stranger = Browser::on(ip, &h).send("POST", &path, &[], &body).await;
    assert_eq!(stranger.status, 401, "a machine with no token");
    for (who, token) in
        [("a token no device holds", "0".repeat(64)), ("this machine's token from another machine", h.token())]
    {
        assert_eq!(from_another_machine(ip, port, &token, remove.clone()).await.err(), Some(401), "{who}");
    }
    assert_eq!(std::fs::read_to_string(&config).unwrap(), text, "no refused request changed config.yaml");

    let Ok(Response::Indexers { list }) = ask(remove.clone()).await else { panic!("a paired machine removes one") };
    assert_eq!(list.indexers, vec![]);
    assert_eq!(std::fs::read_to_string(&config).unwrap(), "# mine\n");

    let id = devices(&h, Request::Devices).await.devices[0].id.clone();
    // An open code keeps the engine on the network once the laptop is gone.
    devices(&h, Request::AddDevice).await;
    devices(&h, Request::RemoveDevice { id }).await;
    let add = Request::AddIndexer { url: "http://127.0.0.1:9/api".into(), name: None, key: None };
    assert_eq!(ask(add).await.err(), Some(401), "a removed machine");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cast_grant_serves_its_one_file_to_a_tv_until_it_is_dropped() {
    let ip = lan();
    let h = Harness::new();
    let film = torrent(71, "film", &[("film.mp4", 4 * MIB), ("other.mp4", MIB)]);
    let bytes = written(&h.downloads().join("film/film.mp4"), 4 * MIB);
    written(&h.downloads().join("film/other.mp4"), MIB);
    h.get(h.torrent_file(&film), &[]).await.unwrap();
    h.until("downloading", |jobs| jobs[0].status.name() == "downloading").await;
    let id = film.info_hash.id();

    let waiting = h.running.ctx.devices.grant(id, 0, "film.mp4").unwrap();
    listening(&h, ip, true).await;
    let tv = Browser::on(ip, &h);
    let mut playing = TcpStream::connect((ip, tv.port)).await.unwrap();
    let request = format!("GET {} HTTP/1.1\r\nHost: {}\r\n\r\n", waiting.path(), tv.host);
    playing.write_all(request.as_bytes()).await.unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    drop(waiting);
    let mut received = Vec::new();
    tokio::time::timeout(Duration::from_secs(2), playing.read_to_end(&mut received))
        .await
        .expect("dropping the grant ends the stream the TV was waiting on")
        .unwrap();
    assert!(received.len() < MIB as usize, "no piece had arrived");
    listening(&h, ip, false).await;

    h.swarm.set_rate(100 * GIB);
    let grant = h.running.ctx.devices.grant(id, 0, "film.mp4").unwrap();
    listening(&h, ip, true).await;
    let range = tv.send("GET", grant.path(), &["Range: bytes=1000-1099"], "").await;
    assert_eq!((range.status, range.body.as_slice()), (206, &bytes[1000..1100]));
    let head = tv.send("HEAD", grant.path(), &[], "").await;
    assert_eq!((head.status, head.header("content-length")), (200, Some("4194304")));
    let query = tv.get(&format!("{}?/api/jobs", grant.path())).await;
    assert_eq!((query.status, query.body.len()), (200, 4 * MIB as usize), "a query changes nothing a grant serves");
    assert_eq!(tv.send("POST", grant.path(), &[], "{}").await.status, 405);

    let token = grant.path().strip_prefix("/cast/").unwrap().split('/').next().unwrap();
    let ended = "This cast has ended, so press Play on TV again.\n";
    for path in [
        format!("/cast/{token}/other.mp4"),
        format!("/cast/{token}/film.mp4/"),
        format!("/cast/{token}/..%2Fother.mp4"),
        format!("/cast/{token}/../1/other.mp4"),
        format!("/cast/{}/film.mp4", token.to_uppercase()),
        format!("/cast/{}/film.mp4", "0".repeat(64)),
    ] {
        let answer = tv.get(&path).await;
        assert_eq!((answer.status, answer.text().as_str()), (404, ended), "{path}");
    }
    let other = tv.get(&format!("/{}/1/other.mp4", id.to_hex())).await;
    assert_eq!(other.header("location"), Some("/pair"), "the grant reaches no other file");
    assert_eq!(tv.get("/api/jobs").await.status, 401);

    let path = grant.path().to_string();
    let offer = devices(&h, Request::AddDevice).await.offer.unwrap();
    drop(grant);
    let after = tv.get(&path).await;
    assert_eq!((after.status, after.text().as_str()), (404, ended), "while a code keeps the network open");
    let mut phone = Browser::on(ip, &h);
    let id = phone.pair(&offer.code).await.json()["device"]["id"].as_str().unwrap().to_string();
    devices(&h, Request::RemoveDevice { id }).await;
    listening(&h, ip, false).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_code_opened_while_the_engine_starts_listening_still_opens_it_to_the_network() {
    let ip = lan();
    let mut h = Harness::new();
    h.running.http.abort();
    let _ = (&mut h.running.http).await;
    let ctx = h.running.ctx.clone();
    let reach = ctx.devices.reach();
    // Another port than the engine's, which a client socket elsewhere may take once it is free.
    let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    devices(&h, Request::AddDevice).await;
    tokio::spawn(http::accept(ctx, listener, reach));
    listening(&h, ip, true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_connection_from_the_network_that_sends_no_whole_request_closes_within_ten_seconds() {
    let ip = lan();
    let h = Harness::new();
    devices(&h, Request::AddDevice).await;
    listening(&h, ip, true).await;
    let port = h.running.ctx.http_port;
    let idle = TcpStream::connect((ip, port)).await.unwrap();
    let mut slow = TcpStream::connect((ip, port)).await.unwrap();
    slow.write_all(format!("GET /pair HTTP/1.1\r\nHost: {ip}:{port}\r\n").as_bytes()).await.unwrap();
    let mut body = TcpStream::connect((ip, port)).await.unwrap();
    let head = format!(
        "POST /api/pair HTTP/1.1\r\nHost: {ip}:{port}\r\nContent-Type: application/json\r\nContent-Length: 20\r\n\r\n"
    );
    body.write_all(head.as_bytes()).await.unwrap();
    for (mut stream, what) in
        [(idle, "a connection that sends nothing"), (slow, "a head that never ends"), (body, "a body that never comes")]
    {
        let mut rest = Vec::new();
        tokio::time::timeout(Duration::from_secs(12), stream.read_to_end(&mut rest))
            .await
            .unwrap_or_else(|_| panic!("{what} stays open"))
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&rest), "", "{what}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_paired_phone_gets_in_while_strangers_hold_every_connection_they_may() {
    let ip = lan();
    let h = Harness::new();
    let offer = devices(&h, Request::AddDevice).await.offer.unwrap();
    listening(&h, ip, true).await;
    let port = h.running.ctx.http_port;
    let mut phone = Browser::on(ip, &h);
    phone.pair(&offer.code).await;
    let mut held = Vec::new();
    for _ in 0..16 {
        held.push(TcpStream::connect((ip, port)).await.unwrap());
    }
    let me = phone.get("/api/me").await;
    assert_eq!((me.status, &me.json()["asker"]), (200, &serde_json::json!("device")));
    let mut rest = Vec::new();
    tokio::time::timeout(Duration::from_secs(2), held[0].read_to_end(&mut rest))
        .await
        .expect("the oldest stranger closes to make room")
        .unwrap();
    assert_eq!(mac_again(port).get("/api/me").await.json(), serde_json::json!({ "asker": "mac" }), "the Mac gets in");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_paired_phone_whose_first_request_is_slow_stays_open_while_strangers_come() {
    let ip = lan();
    let h = Harness::new();
    let offer = devices(&h, Request::AddDevice).await.offer.unwrap();
    listening(&h, ip, true).await;
    let port = h.running.ctx.http_port;
    let mut phone = Browser::on(ip, &h);
    phone.pair(&offer.code).await;
    let body = r#"{"id":"0badf00d"}"#;
    let head = format!(
        "POST /api/devices/remove HTTP/1.1\r\nHost: {ip}:{port}\r\nCookie: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        phone.cookie.as_deref().unwrap(),
        body.len()
    );
    let mut slow = TcpStream::connect((ip, port)).await.unwrap();
    slow.write_all(head.as_bytes()).await.unwrap();
    // Time for the engine to read the head before the strangers come.
    tokio::time::sleep(Duration::from_millis(300)).await;
    let mut strangers = Vec::new();
    for byte in body.bytes() {
        for _ in 0..4 {
            strangers.push(TcpStream::connect((ip, port)).await.unwrap());
        }
        let _ = slow.write_all(&[byte]).await;
    }
    let mut answer = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(5), slow.read_to_end(&mut answer)).await;
    let answer = String::from_utf8_lossy(&answer);
    assert!(
        answer.starts_with("HTTP/1.1 403 Forbidden\r\n") && answer.contains(r#""code":"local_only""#),
        "the phone's request is answered as the phone's, not closed for 68 strangers: {answer:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_whose_body_arrives_after_its_device_is_removed_is_refused_and_changes_nothing() {
    let ip = lan();
    let h = Harness::new();
    let film = torrent(71, "film", &[("film.mp4", MIB)]);
    h.get(h.torrent_file(&film), &[]).await.unwrap();
    let offer = devices(&h, Request::AddDevice).await.offer.unwrap();
    listening(&h, ip, true).await;
    let port = h.running.ctx.http_port;
    let mut phone = Browser::on(ip, &h);
    let id = phone.pair(&offer.code).await.json()["device"]["id"].as_str().unwrap().to_string();
    // An open code keeps the engine on the network once the phone is gone.
    devices(&h, Request::AddDevice).await;
    let body = format!(r#"{{"refs":["{}"]}}"#, film.info_hash.id().to_hex());
    let head = format!(
        "POST /api/remove HTTP/1.1\r\nHost: {ip}:{port}\r\nCookie: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        phone.cookie.as_deref().unwrap(),
        body.len()
    );
    let mut slow = TcpStream::connect((ip, port)).await.unwrap();
    slow.write_all(head.as_bytes()).await.unwrap();
    // Time for the engine to read the head and trust the phone's connection.
    tokio::time::sleep(Duration::from_millis(300)).await;
    devices(&h, Request::RemoveDevice { id }).await;
    slow.write_all(body.as_bytes()).await.unwrap();
    let mut answer = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(5), slow.read_to_end(&mut answer)).await;
    let answer = String::from_utf8_lossy(&answer);
    assert!(
        answer.starts_with("HTTP/1.1 401 Unauthorized\r\n")
            && answer.contains("this device was removed from torrential"),
        "the phone's request is answered as a removed device's: {answer:?}"
    );
    let left: Vec<_> = h.status().await.into_iter().map(|job| job.id).collect();
    assert_eq!(left, [film.info_hash.id()], "the film is not removed");
}

/// Another program on `port` of the home network, so the engine cannot listen there. macOS lets
/// it sit on every address beside the engine's 127.0.0.1, and Linux on the home address.
pub(super) fn squatter(ip: Ipv4Addr, port: u16) -> std::net::TcpListener {
    let at = if cfg!(target_os = "macos") { Ipv4Addr::UNSPECIFIED } else { ip };
    std::net::TcpListener::bind((at, port)).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_engine_keeps_trying_the_home_network_while_another_program_holds_its_port() {
    let ip = lan();
    let h = Harness::new();
    let port = h.running.ctx.http_port;
    let squatter = squatter(ip, port);
    devices(&h, Request::AddDevice).await;
    let why = format!(
        "no phone or TV can reach this computer yet, because torrential cannot listen on the home network on port {port} (address in use) and keeps trying"
    );
    unreachable(&h, Some(&why)).await;
    let me = mac_again(port).get("/api/me").await;
    assert_eq!(me.json(), serde_json::json!({ "asker": "mac" }), "the Mac keeps 127.0.0.1");
    assert_eq!(mac_again(port).get("/api/devices").await.json()["unreachable"], why, "the Devices page");
    drop(squatter);
    listening(&h, ip, true).await;
    unreachable(&h, None).await;
}

/// Waits until the device list gives `why` no phone or TV can reach the engine.
async fn unreachable(h: &Harness, why: Option<&str>) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let listed = devices(h, Request::Devices).await.unreachable;
        if listed.as_deref() == why {
            return;
        }
        assert!(Instant::now() < deadline, "the list says {listed:?}, not {why:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn this_mac_alone_adds_and_removes_devices_and_loopback_keeps_its_checks() {
    let h = Harness::new();
    let port = h.running.ctx.http_port;
    let mac = Browser { ip: IpAddr::V4(Ipv4Addr::LOCALHOST), port, host: format!("127.0.0.1:{port}"), cookie: None };
    assert_eq!(mac.get("/api/me").await.json(), serde_json::json!({ "asker": "mac" }));
    assert_eq!(
        mac.get("/api/devices").await.json(),
        serde_json::json!({ "devices": [], "offer": null, "unreachable": null, "password": false })
    );
    let opened = mac.send("POST", "/api/devices/add", &[], "{}").await.json();
    let rows = opened["offer"]["qr"].as_array().unwrap();
    assert!(rows.len() >= 21 && rows.iter().all(|row| row.as_str().unwrap().len() == rows.len()));
    assert_eq!(
        opened["offer"]["url"],
        format!("{}/pair#{}", opened["offer"]["address"].as_str().unwrap(), opened["offer"]["code"].as_str().unwrap())
    );
    let missing = mac.send("POST", "/api/devices/remove", &[], r#"{"id":"0badf00d"}"#).await;
    assert_eq!(missing.error(), (404, "not_found".into(), "no device has the ID 0badf00d".into()));
    assert_eq!(mac.get("/pair").await.header("location"), Some("/"));
    let rebound = Browser { host: format!("rebound.example:{port}"), ..mac };
    assert_eq!(rebound.get("/api/devices").await.status, 403);
    let cross = mac_again(port).send("POST", "/api/devices/add", &["Sec-Fetch-Site: cross-site"], "{}").await;
    assert_eq!(cross.status, 403);
    let form = mac_again(port).send("POST", "/api/devices/add", &["Content-Type: text/plain"], "").await;
    assert_eq!(form.status, 415);
    if let Some(name) = h.running.ctx.devices.local_name() {
        let by_name = Browser { host: format!("{name}:{port}"), ..mac_again(port) };
        let search = "/api/search?q=sintel%20trailer";
        let moved = by_name.get(search).await;
        let location = format!("http://127.0.0.1:{port}{search}");
        assert_eq!(
            (moved.status, moved.header("location"), moved.body.len()),
            (307, Some(location.as_str()), 0),
            "its own .local name goes to 127.0.0.1, where browsers say which site asked"
        );
        let followed = mac_again(port).send("GET", search, &["Sec-Fetch-Site: cross-site"], "").await;
        assert_eq!(followed.status, 403, "a browser that follows it from another website says so");
        let pause = by_name.send("POST", "/api/pause", &[], r#"{"refs":["all"]}"#).await;
        assert_eq!(
            (pause.status, pause.header("location")),
            (307, Some(format!("http://127.0.0.1:{port}/api/pause").as_str()))
        );
    }
    assert_eq!(crate::exit::code(ErrorCode::LocalOnly), 6);
}

fn mac_again(port: u16) -> Browser {
    Browser { ip: IpAddr::V4(Ipv4Addr::LOCALHOST), port, host: format!("127.0.0.1:{port}"), cookie: None }
}

/// Signing in with the password through Caddy at the public address, as pairing does.
#[tokio::test(flavor = "multi_thread")]
async fn a_browser_signs_in_with_the_password_through_a_proxy_and_gets_the_same_cookie_a_code_gives() {
    let public_address = PublicAddress::parse("https://tv.example.com");
    let exposure = Exposure { server: false, public_address };
    let h = Harness::with_outside(fake::Search::new(fake::isos()), Outside { exposure, ..Outside::default() });
    let port = h.running.ctx.http_port;
    let mut phone = Browser { ip: IpAddr::V4(Ipv4Addr::LOCALHOST), port, host: "tv.example.com".into(), cookie: None };
    let forwarded = "X-Forwarded-For: 198.51.100.4";
    let origin = "Origin: https://tv.example.com";
    let agent = format!("User-Agent: {IPHONE}");
    let sign_in = |password: &str| format!(r#"{{"password":"{password}"}}"#);

    let page = phone.send("GET", "/pair", &[forwarded], "").await;
    assert!(page.text().contains(r#"data-way="code""#), "no password, no sign-in form");
    let off = phone.send("POST", "/api/sign-in", &[forwarded, origin], &sign_in("hunter2")).await;
    assert_eq!((off.status, off.error().1), (410, "not_paired".to_string()));

    let password = torrential_core::Password::new("correct horse");
    assert!(devices(&h, Request::SetPassword { password }).await.password);
    // A password opens the engine to the network, as an open code does.
    listening(&h, lan(), true).await;
    let page = phone.send("GET", "/pair", &[forwarded], "").await;
    assert!(page.text().contains(r#"data-way="password""#));
    assert!(page.text().contains(r#"autocomplete="current-password""#), "a password manager can fill it");

    let wrong = phone.send("POST", "/api/sign-in", &[forwarded, origin, &agent], &sign_in("hunter2")).await;
    assert_eq!(
        wrong.error(),
        (401, "not_paired".to_string(), "that is not the password, so check it and enter it again".to_string())
    );
    assert_eq!(wrong.header("set-cookie"), None);
    let form = phone.send("POST", "/api/sign-in", &[forwarded, "Content-Type: text/plain"], "").await;
    assert_eq!(form.status, 415, "a cross-site form cannot send JSON");

    let signed_in = phone.send("POST", "/api/sign-in", &[forwarded, origin, &agent], &sign_in("correct horse")).await;
    assert_eq!(signed_in.status, 200);
    assert_eq!(signed_in.json()["device"]["name"], "iPhone");
    let cookie = signed_in.header("set-cookie").unwrap();
    assert!(cookie.ends_with("; HttpOnly; SameSite=Strict; Secure"), "{cookie}");
    phone.cookie = Some(cookie.split(';').next().unwrap().to_string());
    assert_eq!(phone.send("GET", "/api/jobs", &[forwarded], "").await.status, 200);
    assert_eq!(devices(&h, Request::Devices).await.devices.len(), 1);
}
