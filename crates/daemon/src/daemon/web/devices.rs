//! The pairing page a stranger on the home network gets, where it enters a code or signs in with
//! the password, and the API this Mac adds and removes devices with.

use std::io;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use torrential_core::time::now;
use torrential_core::{Device, DeviceList, Error, ErrorCode, PairingOffer};

use super::super::ctx::Ctx;
use super::super::devices::{Asker, COOKIE, Refused};
use super::super::http::{Connection, Method, Request};
use super::{ErrorBody, body, value};
use crate::qr::qr;

/// The page that pairs a phone or TV.
pub const PAIR: &str = "/pair";
const PAGE: &str = include_str!("pair.html");
const LEAD: &str = "Enter the code that Add a device shows on the computer running torrential.";
const PASSWORD_LEAD: &str =
    "Sign in with the password, or enter the code that Add a device shows on the computer running torrential.";
const REMOVED_LEAD: &str =
    "This device was removed, so enter a new code from Add a device on the computer running torrential.";
const REMOVED_PASSWORD_LEAD: &str = "This device was removed, so sign in with the password again, or enter a new code from Add a device on the computer running torrential.";
const NOT_PAIRED: &str =
    "this device is not paired with torrential, so open /pair and enter the code that Add a device shows";
const REMOVED: &str = "this device was removed from torrential, so open /pair and enter a new code from Add a device";
/// Browsers keep a cookie at most 400 days.
const COOKIE_SECS: u32 = 400 * 86_400;
const PAGE_HEADERS: &str = "Cache-Control: no-store\r\n\
    Content-Security-Policy: default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; \
    connect-src 'self'; img-src data:; base-uri 'none'; form-action 'self'; frame-ancestors 'none'\r\n\
    Referrer-Policy: no-referrer\r\n";

/// The header that gives a device its token, which only requests to this Mac carry, and only over
/// HTTPS when `secure` says the device reached it at the HTTPS public address.
pub fn set_cookie(token: &str, secure: bool) -> String {
    let secure = if secure { "; Secure" } else { "" };
    format!("Set-Cookie: {COOKIE}={token}; Path=/; Max-Age={COOKIE_SECS}; HttpOnly; SameSite=Strict{secure}\r\n")
}

/// What a browser that is not paired may reach: the pairing page, and the request that pairs it.
pub async fn stranger(conn: &mut Connection<'_>, request: &Request, removed: bool) -> io::Result<bool> {
    match (request.method, request.path.as_str()) {
        (Method::Post, "/api/pair") => pair(conn, request).await,
        (Method::Post, "/api/sign-in") => sign_in(conn, request).await,
        (_, path) if path.starts_with("/api/") => {
            let error = Error::new(ErrorCode::NotPaired, if removed { REMOVED } else { NOT_PAIRED });
            conn.json("401 Unauthorized", &ErrorBody { error: &error }, request).await
        }
        (Method::Get | Method::Head, PAIR) => {
            let password = conn.ctx.devices.list(conn.ctx.http_port).password;
            let lead = match (removed, password) {
                (true, true) => REMOVED_PASSWORD_LEAD,
                (true, false) => REMOVED_LEAD,
                (false, true) => PASSWORD_LEAD,
                (false, false) => LEAD,
            };
            let page =
                PAGE.replace("{{lead}}", lead).replace("{{password}}", if password { "password" } else { "code" });
            conn.send("200 OK", "text/html; charset=utf-8", PAGE_HEADERS, page.as_bytes(), request).await
        }
        (Method::Get | Method::Head, _) => {
            let headers = format!("Location: {PAIR}\r\nCache-Control: no-store\r\n");
            conn.send("303 See Other", "text/plain; charset=utf-8", &headers, b"", request).await
        }
        (Method::Post, _) => conn.send("405 Method Not Allowed", "text/plain; charset=utf-8", "", b"", request).await,
    }
}

#[derive(Deserialize)]
struct Pair {
    code: String,
}

async fn pair(conn: &mut Connection<'_>, request: &Request) -> io::Result<bool> {
    let code = match body::<Pair>(request) {
        Ok(Pair { code }) => code,
        Err(error) => return conn.json("400 Bad Request", &ErrorBody { error: &error }, request).await,
    };
    let admitted = conn.ctx.devices.pair(&code, request.agent.as_deref(), conn.peer.ip(), now());
    paired(conn, request, admitted).await
}

#[derive(Deserialize)]
struct SignIn {
    password: String,
}

async fn sign_in(conn: &mut Connection<'_>, request: &Request) -> io::Result<bool> {
    let password = match body::<SignIn>(request) {
        Ok(SignIn { password }) => password,
        Err(error) => return conn.json("400 Bad Request", &ErrorBody { error: &error }, request).await,
    };
    let (devices, agent, from) = (conn.ctx.devices.clone(), request.agent.clone(), conn.peer.ip());
    // The hash takes a moment on purpose, so it is checked off the async threads.
    let signed_in = tokio::task::spawn_blocking(move || devices.sign_in(&password, agent.as_deref(), from, now()))
        .await
        .map_err(io::Error::other)?;
    paired(conn, request, signed_in).await
}

/// The answer to a pairing or a sign-in: the device, with the cookie that lets it in.
async fn paired(
    conn: &mut Connection<'_>,
    request: &Request,
    admitted: Result<(Device, String), Refused>,
) -> io::Result<bool> {
    match admitted {
        Ok((device, token)) => {
            let body = serde_json::to_vec(&Paired { device }).map_err(io::Error::other)?;
            let secure = conn.ctx.devices.addressing().exposure.secure(request.host());
            let headers = format!("Cache-Control: no-store\r\n{}", set_cookie(&token, secure));
            conn.send("200 OK", "application/json", &headers, &body, request).await
        }
        Err(refused) => {
            let status = refused.status();
            conn.json(status, &ErrorBody { error: &refused.error() }, request).await
        }
    }
}

/// `POST /api/pair` and `POST /api/sign-in`: the device a code or the password let in.
#[derive(Serialize)]
struct Paired {
    device: Device,
}

/// `GET /api/me`: whether the browser asking is this Mac or a paired device.
#[derive(Serialize)]
#[serde(tag = "asker", rename_all = "snake_case")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(super) enum Me {
    Device { device: Option<Device> },
    Mac,
}

pub fn me(ctx: &Ctx, asker: &Asker) -> Result<Value, Error> {
    value(match asker {
        Asker::Device(id) => Me::Device { device: ctx.devices.device(id) },
        _ => Me::Mac,
    })
}

/// `GET /api/devices`.
pub fn list(ctx: &Ctx, asker: &Asker) -> Result<Value, Error> {
    local_only(asker)?;
    shown(ctx.devices.list(ctx.http_port))
}

/// `POST /api/devices/add`: opens a pairing offer.
pub fn add(ctx: &Ctx, asker: &Asker) -> Result<Value, Error> {
    local_only(asker)?;
    shown(ctx.devices.add(ctx.http_port, now())?)
}

#[derive(Deserialize)]
pub struct Remove {
    id: String,
}

/// `POST /api/devices/remove`.
pub fn remove(ctx: &Ctx, asker: &Asker, Remove { id }: Remove) -> Result<Value, Error> {
    local_only(asker)?;
    shown(ctx.devices.remove(&id, ctx.http_port)?)
}

fn local_only(asker: &Asker) -> Result<(), Error> {
    match asker {
        Asker::Local => Ok(()),
        _ => Err(Error::new(ErrorCode::LocalOnly, "only the computer running torrential can add or remove devices")
            .with_hint("open torrential on that computer to do it")),
    }
}

/// The devices as the web app shows them, with the offer's QR code.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "DeviceList"))]
pub(super) struct Shown {
    devices: Vec<Device>,
    offer: Option<Offer>,
    unreachable: Option<String>,
    /// Whether a browser may sign in with the password.
    password: bool,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "PairingOffer"))]
pub(super) struct Offer {
    #[serde(flatten)]
    offer: PairingOffer,
    /// Rows of `1` and `0`, without the quiet zone.
    qr: Vec<String>,
}

/// The list as the web app shows it, with the offer's QR code.
fn shown(DeviceList { devices, offer, unreachable, password }: DeviceList) -> Result<Value, Error> {
    let offer = offer.map(|offer| Offer { qr: qr(&offer.url), offer });
    value(Shown { devices, offer, unreachable, password })
}
