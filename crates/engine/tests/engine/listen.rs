use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, UdpSocket};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use tempfile::TempDir;
use torrential_engine::{AddTorrent, Alert, Config, Listen, Session, TorrentFormat, TorrentSource};

use crate::support::{Fixture, Node};

fn fixed(port: u16) -> Config {
    Config {
        listen: Listen::Addresses(vec![SocketAddr::new(Ipv4Addr::LOCALHOST.into(), port)]),
        fixed_port: true,
        ..Config::loopback()
    }
}

fn free_port() -> u16 {
    loop {
        let tcp = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = tcp.local_addr().unwrap().port();
        if UdpSocket::bind((Ipv4Addr::LOCALHOST, port)).is_ok() {
            return port;
        }
    }
}

#[test]
fn a_fixed_port_that_is_taken_leaves_the_session_listening_nowhere() {
    let held = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = held.local_addr().unwrap().port();

    let mut session = Session::new(fixed(port)).unwrap();
    let mut seen = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline && !seen.iter().any(|a| matches!(a, Alert::ListenFailed { .. })) {
        seen.extend(session.wait_alerts(Duration::from_millis(100)).unwrap());
    }

    assert!(
        seen.iter().any(|a| matches!(a, Alert::ListenFailed { port: p, .. } if *p == port)),
        "the taken port is reported: {seen:#?}"
    );
    assert!(!seen.iter().any(|a| matches!(a, Alert::ListenSucceeded { .. })), "no other port: {seen:#?}");
    assert_eq!(session.listen_port().unwrap(), None);
}

#[test]
fn a_taken_port_that_is_not_fixed_moves_to_another() {
    let held = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = held.local_addr().unwrap().port();
    let config = Config { fixed_port: false, ..fixed(port) };

    let node = Node::new(config);

    assert_ne!(node.addr().port(), port);
}

#[test]
fn a_fixed_port_of_zero_is_refused() {
    let refused = Session::new(fixed(0)).err().unwrap();
    assert!(refused.to_string().contains("a fixed listen port cannot be 0"), "{refused}");
}

#[test]
fn trackers_are_told_the_fixed_port() {
    let tracker = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let announce = format!("http://{}/announce", tracker.local_addr().unwrap());
    let (asked, requests) = mpsc::channel();
    std::thread::spawn(move || {
        for mut stream in tracker.incoming().flatten() {
            let mut head = Vec::new();
            let mut buf = [0u8; 4096];
            while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                match stream.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => head.extend_from_slice(&buf[..n]),
                }
            }
            let body = b"d8:intervali1800e5:peers0:e";
            let reply = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            let _ = stream.write_all(reply.as_bytes()).and_then(|()| stream.write_all(body));
            let _ = asked.send(String::from_utf8_lossy(&head).lines().next().unwrap_or_default().to_string());
        }
    });
    let port = free_port();
    let fixture = Fixture::new("announced", &[("a.bin", 40_000)], 5);
    let mut node = Node::new(fixed(port));
    let download = TempDir::new().unwrap();
    let mut add = AddTorrent::new(TorrentSource::Metainfo(fixture.torrent(TorrentFormat::V1)), download.path());
    add.trackers = vec![announce];

    node.add(add);
    let request = requests.recv_timeout(Duration::from_secs(10)).expect("the tracker is asked");

    assert_eq!(node.addr().port(), port);
    assert!(request.starts_with("GET /announce?"), "{request}");
    assert!(request.contains(&format!("&port={port}&")), "{request}");
}
