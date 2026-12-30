//! `torrential devices`: the phones and TVs that watch from this computer over the home network.

use std::io::{BufRead, IsTerminal, Write};

use torrential_core::protocol::Request;
use torrential_core::time::now;
use torrential_core::units::{self, count};
use torrential_core::{DeviceList, Error, ErrorCode, PairingOffer, Password};

use super::connect::Conn;
use super::emit;
use crate::cli::DevicesCommand;
use crate::output::format;
use crate::output::theme::Token;
use crate::output::{Body, Cell, Doc, DocKind, Mode, Typed};
use torrential_daemon::qr::qr;

pub fn run(mut conn: Conn, command: Option<DevicesCommand>, mode: Mode) -> Result<u8, Error> {
    let request = match command {
        None | Some(DevicesCommand::List) => Request::Devices,
        Some(DevicesCommand::Add) => Request::AddDevice,
        Some(DevicesCommand::Remove { id }) => Request::RemoveDevice { id },
        Some(DevicesCommand::Password { off: true }) => Request::SetPassword { password: None },
        Some(DevicesCommand::Password { off: false }) => Request::SetPassword { password: Some(ask_password()?) },
    };
    let adding = request == Request::AddDevice;
    let list: DeviceList = conn.ask(&request)?;
    let doc = match &list.offer {
        Some(offer) if adding => {
            if mode == Mode::Human {
                let mut stdout = anstream::stdout().lock();
                let _ = stdout.write_all(blocks(&qr(&offer.url)).as_bytes());
            }
            offer_doc(offer, list.unreachable.as_deref(), now())
        }
        _ => list_doc(&list, now()),
    };
    Ok(emit(mode, &doc, &Typed { kind: DocKind::Devices, body: &list }))
}

fn list_doc(list: &DeviceList, now: i64) -> Doc {
    let rows = list
        .devices
        .iter()
        .map(|device| {
            vec![
                Cell::styled(&device.id, Token::Accent),
                Cell::new(&device.name),
                Cell::new(format::age(Some(device.added_at), now)),
                Cell::new(format::age(Some(device.seen_at), now)),
                Cell::new(device.seen_from.as_deref().unwrap_or("-")),
            ]
        })
        .collect();
    let mut summary = vec![count(list.devices.len(), "device")];
    if let Some(offer) = &list.offer {
        summary.push(format!("code {} is open: open {} on the phone or TV and enter it", offer.code, offer.address));
        if let Some(tailnet) = offer.tailnet_address.as_ref().filter(|tailnet| **tailnet != offer.address) {
            summary.push(format!("away from home, a device on your tailnet opens {tailnet}"));
        }
    }
    if list.password {
        summary.push("a browser may also sign in at the pairing page with the password".to_string());
    }
    summary.extend(list.unreachable.clone());
    let next = list.devices.is_empty().then(|| "torrential devices add".to_string());
    Doc { body: Body::Table { header: vec!["ID", "NAME", "ADDED", "SEEN", "FROM"], rows }, summary, next }
}

/// The new password: asked for twice with the typing hidden on a terminal, else the first line of
/// standard input.
fn ask_password() -> Result<Password, Error> {
    let usage = |message: &str| Error::new(ErrorCode::Usage, message.to_string());
    let read = |prompt: &str| -> Result<String, Error> {
        let stdin = std::io::stdin();
        let terminal = stdin.is_terminal();
        if terminal {
            eprint!("{prompt}");
            let _ = std::io::stderr().flush();
        }
        let _hidden = terminal.then(Hidden::new);
        let mut line = String::new();
        stdin.lock().read_line(&mut line).map_err(|e| Error::internal(format!("cannot read the password: {e}")))?;
        if terminal {
            eprintln!();
        }
        Ok(line.trim_end_matches(['\r', '\n']).to_string())
    };
    let password = read("New password: ")?;
    if std::io::stdin().is_terminal() && read("Again: ")? != password {
        return Err(usage("the two passwords differ, so enter the same one twice"));
    }
    Password::new(&password).ok_or_else(|| usage("the password is empty, so enter one"))
}

/// Stops the terminal showing what is typed, until dropped.
struct Hidden {
    #[cfg(unix)]
    was: Option<libc::termios>,
}

impl Hidden {
    #[cfg(unix)]
    fn new() -> Self {
        let mut was = std::mem::MaybeUninit::<libc::termios>::uninit();
        // SAFETY: tcgetattr fills `was` when it returns 0, and only then is it read.
        let was = (unsafe { libc::tcgetattr(libc::STDIN_FILENO, was.as_mut_ptr()) } == 0)
            .then(|| unsafe { was.assume_init() });
        if let Some(was) = was {
            let mut quiet = was;
            quiet.c_lflag &= !libc::ECHO;
            // SAFETY: `quiet` is a whole termios the line above copied.
            unsafe { libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &quiet) };
        }
        Self { was }
    }

    #[cfg(not(unix))]
    fn new() -> Self {
        Self {}
    }
}

impl Drop for Hidden {
    fn drop(&mut self) {
        #[cfg(unix)]
        if let Some(was) = &self.was {
            // SAFETY: `was` is the termios tcgetattr returned.
            unsafe { libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, was) };
        }
    }
}

pub(super) fn offer_doc(offer: &PairingOffer, unreachable: Option<&str>, now: i64) -> Doc {
    let mut fields = vec![
        ("address", Cell::styled(&offer.address, Token::Accent)),
        ("code", Cell::styled(&offer.code, Token::Accent)),
    ];
    if let Some(lan) = offer.lan_address.as_ref().filter(|lan| **lan != offer.address) {
        fields.push(("or", Cell::new(lan)));
    }
    if let Some(tailnet) = offer.tailnet_address.as_ref().filter(|tailnet| **tailnet != offer.address) {
        fields.push(("tailnet", Cell::new(tailnet)));
    }
    let left = offer.expires_at.saturating_sub(now).max(0) as u64;
    let expires = if left < 60 { "in under a minute".to_string() } else { format!("in {}", units::age(left)) };
    fields.push(("expires", Cell::new(expires)));
    let mut summary =
        vec!["scan the QR code with the phone's camera, or open the address on the TV and enter the code".to_string()];
    summary.extend(unreachable.map(String::from));
    Doc { body: Body::Fields { title: Vec::new(), fields }, summary, next: Some("torrential devices".into()) }
}

/// A QR code in half blocks, two rows to a line, dark on light whatever the terminal's colors,
/// inside the four modules of light a camera needs to find it.
pub(super) fn blocks(rows: &[String]) -> String {
    const MARGIN: isize = 4;
    let size = rows.len() as isize;
    let dark = |x: isize, y: isize| {
        (0..size).contains(&x) && (0..size).contains(&y) && rows[y as usize].as_bytes()[x as usize] == b'1'
    };
    let mut out = String::new();
    for y in (-MARGIN..size + MARGIN).step_by(2) {
        out.push_str("\x1b[30;107m");
        for x in -MARGIN..size + MARGIN {
            out.push(match (dark(x, y), dark(x, y + 1)) {
                (true, true) => '█',
                (true, false) => '▀',
                (false, true) => '▄',
                (false, false) => ' ',
            });
        }
        out.push_str("\x1b[0m\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use torrential_core::Device;

    const NOW: i64 = 1_800_000_000;

    fn offer() -> PairingOffer {
        PairingOffer {
            code: "482913".into(),
            url: "http://studio-mac.local:47919/pair#482913".into(),
            address: "http://studio-mac.local:47919".into(),
            lan_address: Some("http://192.168.1.23:47919".into()),
            tailnet_address: Some("http://studio-mac.tail1234.ts.net:47919".into()),
            expires_at: NOW + 300,
        }
    }

    #[test]
    fn the_list_shows_each_device_and_the_open_code() {
        let list = DeviceList {
            devices: vec![
                Device {
                    id: "3f9a0c2e".into(),
                    name: "iPhone".into(),
                    added_at: NOW - 3 * 86_400,
                    seen_at: NOW - 120,
                    seen_from: Some("100.101.3.4".into()),
                },
                Device {
                    id: "b71d04aa".into(),
                    name: "LG TV".into(),
                    added_at: NOW - 3_600,
                    seen_at: NOW - 3_600,
                    seen_from: None,
                },
            ],
            offer: Some(offer()),
            unreachable: None,
            password: false,
        };
        assert_eq!(
            list_doc(&list, NOW).plain(),
            "ID\tNAME\tADDED\tSEEN\tFROM\n\
             3f9a0c2e\tiPhone\t3d\t2m\t100.101.3.4\n\
             b71d04aa\tLG TV\t1h\t1h\t-\n\
             # 2 devices\n\
             # code 482913 is open: open http://studio-mac.local:47919 on the phone or TV and enter it\n\
             # away from home, a device on your tailnet opens http://studio-mac.tail1234.ts.net:47919\n"
        );
        let empty = list_doc(&DeviceList::default(), NOW).plain();
        assert_eq!(empty, "ID\tNAME\tADDED\tSEEN\tFROM\n# 0 devices\nnext: torrential devices add\n");
    }

    #[test]
    fn the_list_says_why_no_phone_or_tv_can_reach_the_mac() {
        let why = "no phone or TV can reach this computer yet, because torrential cannot listen on the home network on port 47919 (address in use) and keeps trying";
        let list = DeviceList { unreachable: Some(why.into()), ..DeviceList::default() };
        assert_eq!(
            list_doc(&list, NOW).plain(),
            format!("ID\tNAME\tADDED\tSEEN\tFROM\n# 0 devices\n# {why}\nnext: torrential devices add\n")
        );
    }

    #[test]
    fn adding_shows_the_address_and_the_code_to_type() {
        assert_eq!(
            offer_doc(&offer(), None, NOW).plain(),
            "address: http://studio-mac.local:47919\n\
             code:    482913\n\
             or:      http://192.168.1.23:47919\n\
             tailnet: http://studio-mac.tail1234.ts.net:47919\n\
             expires: in 5m\n\
             # scan the QR code with the phone's camera, or open the address on the TV and enter the code\n\
             next:    torrential devices\n"
        );
    }

    #[test]
    fn a_qr_code_takes_two_rows_a_line_inside_a_light_margin() {
        let rows = qr("http://studio-mac.local:47919/pair#482913");
        let text = blocks(&rows);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), (rows.len() + 8).div_ceil(2));
        let blank = format!("\x1b[30;107m{}\x1b[0m", " ".repeat(rows.len() + 8));
        assert_eq!(lines[..2], [blank.as_str(), blank.as_str()], "the margin above is light");
        assert!(lines[2].starts_with("\x1b[30;107m    █▀▀▀▀▀█"), "a finder pattern after the margin: {}", lines[2]);
    }
}
