// Loadtune. Copyright (C) 2026 Crocbyte. SPDX-License-Identifier: GPL-3.0-only
// Additional terms under section 7 apply, including credit: see NOTICE.md.

//! Finding the phone, pairing with it, and receiving its stream.
//!
//! Protocol version 3 (both apps must speak the same version). Keys and the crypto are
//! described in `pairing.rs`; P-256 keys are sent as 65-byte uncompressed points, strings as a
//! length byte + UTF-8.
//!
//! - Discovery: the PC broadcasts `"LDTN? <16 hex nonce>"` on UDP 50506. The phone replies
//!   `"LDTN <version> <tcp-port> <id>"`, where the id is a hash of its key and the nonce, so only
//!   a PC it's paired with recognises it. While the user has pairing turned on, it appends
//!   `" pair <name>"`.
//! - TCP (the phone listens on 50505): each side first sends `"LDTN"` + version (u16 LE), then
//!   the PC sends a request byte.
//!   - `0x02` pair: phone → `1` (or `0` = not in pairing mode) + commitment (32);
//!     PC → its key + nonce (16) + name; phone → its key + nonce + name. Both show the code and
//!     each sends `1` (accept) or `0` once its user decides. Then the connection closes.
//!   - `0x01` connect: PC → its key + a new ephemeral key; phone → `0` (doesn't know this PC) or
//!     `1` + its key + its ephemeral key. Then everything is an encrypted frame: length (u32 LE)
//!     of the sealed data, which is type (u8) + payload, then the 16-byte tag.
//!     - Phone → PC: `0x01` format = sample rate (u32 LE), channels (u8), encoding (u8, 0 =
//!       16-bit LE PCM); `0x02` audio = interleaved samples, whole frames, in ~80 ms bursts;
//!       `0x03` now playing = state (u8: 0 nothing, 1 playing, 2 paused, 3 titles off on the
//!       phone), title, artist, sent when it changes; `0x04` quiet = nothing is playing, sent 4
//!       times a second instead of audio.
//!     - PC → phone: `0x10` ping (empty), every second; `0x11` command = u8 (1 play/pause,
//!       2 next, 3 previous), when a button is pressed.
//!     - Frame types a side doesn't know are skipped, so later versions can add new ones.
//! - Either side drops the connection after 5 s without hearing anything from the other.

use std::io::{self, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use crate::audio::{Player, Shared};
use crate::pairing::{self, Session, Trust, NONCE_LEN, PUB_LEN, TAG_LEN};
use crate::links::{self, Link};
use crate::{set_status, ui, COMMANDS, CONNECTED, KEEP_WIFI, NOW_PLAYING, PHONE, USB};

/// What the phone says is playing.
#[derive(Clone, PartialEq, Default)]
pub struct NowPlaying {
    pub state: PlayState,
    pub title: String,
    pub artist: String,
}

#[derive(Clone, Copy, PartialEq, Default)]
pub enum PlayState {
    #[default]
    Nothing,
    Playing,
    Paused,
    /// The phone hasn't been given Notification access, so it can't see titles.
    TitlesOff,
}

/// Buttons in the window, sent to the phone's music player.
#[derive(Clone, Copy)]
#[repr(u8)]
pub enum Command {
    PlayPause = 1,
    Next = 2,
    Previous = 3,
}

const TCP_PORT: u16 = 50505;
const BEACON_PORT: u16 = 50506;
const MAGIC: &[u8; 4] = b"LDTN";
/// Wire protocol version; the phone app must speak the same one.
const PROTOCOL: u16 = 3;
const REQ_CONNECT: u8 = 0x01;
const REQ_PAIR: u8 = 0x02;
const FRAME_FORMAT: u8 = 0x01;
const FRAME_AUDIO: u8 = 0x02;
const FRAME_NOW_PLAYING: u8 = 0x03;
const FRAME_PING: u8 = 0x10;
const FRAME_COMMAND: u8 = 0x11;
const MAX_FRAME: usize = 65_536;
/// How long either side waits for its user to confirm a pairing.
pub const PAIR_TIMEOUT: Duration = Duration::from_secs(120);

/// What the connect loop does next.
enum Next {
    Connect(SocketAddr, String),
    Pair(SocketAddr),
    Wait(String),
}

/// Finds a paired phone (or one asking to pair), plays its stream, and goes back to looking when
/// it ends.
pub fn connect_loop(fixed_host: Option<String>, shared: &Mutex<Shared>, out_rate: &AtomicU32) -> ! {
    let mut trust = Trust::load();
    // After a pairing attempt, leave that phone alone for a moment instead of asking again.
    let mut no_pairing: Option<(IpAddr, Instant)> = None;
    // With a fixed address there's no discovery to say the phone wants to pair, so a rejected
    // connection is followed by a pairing attempt.
    let mut fixed_pair = false;
    // A phone we think is paired that refused us: it forgot this PC. Pair with it instead once
    // it's in pairing mode, rather than knocking on its door again.
    let mut refused_by: Option<IpAddr> = None;
    loop {
        let next = match &fixed_host {
            Some(host) => match host.parse() {
                Ok(ip) if fixed_pair || trust.phones.is_empty() => Next::Pair(SocketAddr::new(ip, TCP_PORT)),
                Ok(ip) => Next::Connect(SocketAddr::new(ip, TCP_PORT), host.clone()),
                Err(_) => Next::Wait(format!("{host} isn't an IP address")),
            },
            None => {
                if no_pairing.is_some_and(|(_, t)| t.elapsed() > Duration::from_secs(10)) {
                    no_pairing = None;
                }
                choose(&trust, no_pairing.map(|(ip, _)| ip), refused_by)
            }
        };
        let (addr, pairing) = match next {
            Next::Connect(addr, name) => {
                set_status(format!("Connecting to {name}…"));
                (addr, false)
            }
            Next::Pair(addr) => (addr, true),
            Next::Wait(why) => {
                set_status(why);
                thread::sleep(Duration::from_secs(1));
                continue;
            }
        };
        let result = TcpStream::connect_timeout(&addr, Duration::from_secs(3))
            .and_then(|mut stream| {
                USB.store(is_usb(&links::links(), addr.ip()), Relaxed);
                hello(&mut stream)?;
                if pairing {
                    pair(&mut stream, &mut trust)
                } else {
                    connect(&mut stream, &trust, shared, out_rate)
                }
            });
        if pairing {
            no_pairing = Some((addr.ip(), Instant::now()));
        }
        let refused = !pairing && result.as_ref().is_err_and(|e| e.kind() == io::ErrorKind::PermissionDenied);
        if fixed_host.is_some() {
            fixed_pair = refused;
        }
        if refused {
            refused_by = Some(addr.ip());
        } else if result.is_ok() {
            refused_by = None;
        }
        match result {
            Ok(()) if pairing => set_status("Paired. Connecting…"),
            Ok(()) => set_status("Phone disconnected"),
            // A message for the user, e.g. the phone needs an update. Don't retry straight away.
            Err(e) if matches!(e.kind(), io::ErrorKind::InvalidData | io::ErrorKind::PermissionDenied) => {
                set_status(e.to_string());
                thread::sleep(Duration::from_secs(3));
            }
            Err(_) if pairing => set_status("Pairing didn't finish"),
            Err(_) => {
                set_status("Phone disconnected");
                thread::sleep(Duration::from_secs(1));
            }
        }
        shared.lock().unwrap().reset();
    }
}

/// Picks from the phones that answered discovery: a paired one first, then one that's asking
/// to pair (unless we just tried it). A paired phone that refused us last time is treated as
/// unpaired, since it has forgotten this PC.
fn choose(trust: &Trust, skip_pairing: Option<IpAddr>, refused_by: Option<IpAddr>) -> Next {
    let (nonce, mut replies) = discover();
    // The same phone can answer over Wi-Fi and USB: prefer the cable.
    let links = links::links();
    replies.sort_by_key(|r| !is_usb(&links, r.addr.ip()));
    let mut wants_pairing = None;
    let mut mismatch = None;
    let mut unpaired = false;
    for r in &replies {
        if r.version != PROTOCOL {
            mismatch = Some(r.version);
        } else if let Some(phone) = r.id.as_deref().and_then(|id| trust.by_discovery_id(id, &nonce))
            .filter(|_| Some(r.addr.ip()) != refused_by)
        {
            return Next::Connect(r.addr, phone.name.clone());
        } else if r.pairing.is_some() && Some(r.addr.ip()) != skip_pairing {
            wants_pairing.get_or_insert(r.addr);
        } else {
            unpaired = true;
        }
    }
    if let Some(addr) = wants_pairing {
        Next::Pair(addr)
    } else if let Some(v) = mismatch {
        Next::Wait(version_mismatch(v).to_string())
    } else if unpaired && refused_by.is_some() {
        Next::Wait("The phone doesn't know this PC: tap Pair a new PC in its app".into())
    } else if unpaired {
        Next::Wait("Found a phone that isn't paired with this PC: tap Pair a new PC in its app".into())
    } else {
        Next::Wait("Looking for the phone: tap Start sharing in the app".into())
    }
}

fn version_mismatch(phone: u16) -> &'static str {
    if phone < PROTOCOL {
        "The phone has an older Loadtune: update it"
    } else {
        "The phone has a newer Loadtune: update this PC app"
    }
}

struct Reply {
    addr: SocketAddr,
    version: u16,
    id: Option<String>,
    /// The phone's name, when it's asking to pair.
    pairing: Option<String>,
}

fn is_usb(links: &[Link], ip: IpAddr) -> bool {
    matches!(ip, IpAddr::V4(v4) if links::is_usb(links, v4))
}

/// Asks every network this PC is on for sharing phones, with a fresh random nonce each time.
/// Sends to each network's own broadcast address as well as 255.255.255.255, since that one only
/// leaves through one adapter. Also asks each router directly: on the phone's own hotspot or USB
/// tethering the phone is the router, and it ignores broadcasts arriving there. The phones'
/// unicast replies are let through by the firewall as
/// responses to our own packet. Returns the nonce and every distinct phone that answered.
fn discover() -> ([u8; 8], Vec<Reply>) {
    let nonce = pairing::random::<8>();
    let mut replies = Vec::new();
    let Ok(sock) = UdpSocket::bind("0.0.0.0:0") else { return (nonce, replies) };
    let _ = sock.set_broadcast(true);
    let query = format!("LDTN? {}", pairing::hex(&nonce));
    let _ = sock.send_to(query.as_bytes(), ("255.255.255.255", BEACON_PORT));
    for link in links::links() {
        for ip in [Some(link.broadcast()), link.gateway].into_iter().flatten().chain(link.sweep()) {
            let _ = sock.send_to(query.as_bytes(), (ip, BEACON_PORT));
        }
    }

    // Collect answers for a moment, since there may be more than one phone.
    let deadline = Instant::now() + Duration::from_millis(800);
    let mut buf = [0u8; 256];
    while let Some(left) = deadline.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()) {
        let _ = sock.set_read_timeout(Some(left));
        let Ok((n, from)) = sock.recv_from(&mut buf) else { break };
        let Some(r) = parse_reply(&buf[..n], from.ip()) else { continue };
        if !replies.iter().any(|x: &Reply| x.addr == r.addr) {
            replies.push(r);
        }
    }
    (nonce, replies)
}

fn parse_reply(data: &[u8], ip: IpAddr) -> Option<Reply> {
    let text = std::str::from_utf8(data).ok()?;
    let mut parts = text.splitn(6, ' ');
    if parts.next()? != "LDTN" {
        return None;
    }
    let version: u16 = parts.next()?.parse().ok()?;
    let port: u16 = parts.next()?.parse().ok()?;
    let id = parts.next().map(str::to_string);
    let pairing = match parts.next() {
        Some("pair") => Some(parts.next().unwrap_or("phone").to_string()),
        _ => None,
    };
    Some(Reply { addr: SocketAddr::new(ip, port), version, id, pairing })
}

fn invalid(msg: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.into())
}

fn read_array<const N: usize>(stream: &mut TcpStream) -> io::Result<[u8; N]> {
    let mut b = [0u8; N];
    stream.read_exact(&mut b)?;
    Ok(b)
}

fn read_string(stream: &mut TcpStream) -> io::Result<String> {
    let [len] = read_array::<1>(stream)?;
    let mut b = vec![0u8; len as usize];
    stream.read_exact(&mut b)?;
    Ok(String::from_utf8_lossy(&b).into_owned())
}

fn put_string(buf: &mut Vec<u8>, s: &str) {
    let mut end = s.len().min(255);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    buf.push(end as u8);
    buf.extend_from_slice(&s.as_bytes()[..end]);
}

/// Swaps protocol versions with the phone.
fn hello(stream: &mut TcpStream) -> io::Result<()> {
    // While streaming, the phone sends audio (silence too) every ~40 ms, so a quiet socket
    // means it's gone.
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_nodelay(true)?;
    let mut hello = [0u8; 6];
    hello[..4].copy_from_slice(MAGIC);
    hello[4..].copy_from_slice(&PROTOCOL.to_le_bytes());
    stream.write_all(&hello)?;
    stream.read_exact(&mut hello)?;
    if &hello[..4] != MAGIC {
        return Err(invalid("That isn't a Loadtune phone"));
    }
    let version = u16::from_le_bytes([hello[4], hello[5]]);
    if version != PROTOCOL {
        return Err(invalid(version_mismatch(version)));
    }
    Ok(())
}

/// Pairs with a phone in pairing mode: both screens show a code and both users must accept.
fn pair(stream: &mut TcpStream, trust: &mut Trust) -> io::Result<()> {
    stream.set_read_timeout(Some(PAIR_TIMEOUT))?;
    stream.write_all(&[REQ_PAIR])?;
    if read_array::<1>(stream)? != [1] {
        return Err(invalid("The phone isn't in pairing mode: tap Pair a new PC in its app"));
    }
    let commitment = read_array::<32>(stream)?;

    let ours = pairing::encode(&trust.secret.public_key());
    let our_nonce = pairing::random::<NONCE_LEN>();
    let mut msg = Vec::new();
    msg.extend_from_slice(&ours);
    msg.extend_from_slice(&our_nonce);
    put_string(&mut msg, &pairing::pc_name());
    stream.write_all(&msg)?;

    let phone = read_array::<PUB_LEN>(stream)?;
    let phone_nonce = read_array::<NONCE_LEN>(stream)?;
    let name = read_string(stream)?;
    if pairing::commitment(&phone, &phone_nonce) != commitment || pairing::decode(&phone).is_none() {
        return Err(invalid("The phone's pairing reply didn't check out: try again"));
    }

    let code = pairing::pair_code(&phone, &ours, &phone_nonce, &our_nonce);
    set_status(format!("Pairing with {name}: code {code}"));
    let accepted = ui::ask_pairing(&name, &code, PAIR_TIMEOUT);
    stream.write_all(&[accepted as u8])?;
    if !accepted {
        return Err(invalid("Pairing cancelled"));
    }
    set_status(format!("Pairing with {name}: waiting for the phone to accept code {code}"));
    if read_array::<1>(stream)? != [1] {
        return Err(invalid("Pairing was cancelled on the phone"));
    }
    trust.add(phone, name);
    Ok(())
}

/// Proves who we are to a paired phone, sets up encryption, and plays its stream.
fn connect(stream: &mut TcpStream, trust: &Trust, shared: &Mutex<Shared>, out_rate: &AtomicU32) -> io::Result<()> {
    let eph = pairing::new_secret();
    let mut msg = vec![REQ_CONNECT];
    msg.extend_from_slice(&pairing::encode(&trust.secret.public_key()));
    msg.extend_from_slice(&pairing::encode(&eph.public_key()));
    stream.write_all(&msg)?;
    if read_array::<1>(stream)? != [1] {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied,
            "The phone doesn't know this PC: tap Pair a new PC in its app"));
    }
    let phone_key = read_array::<PUB_LEN>(stream)?;
    let phone_eph = read_array::<PUB_LEN>(stream)?;
    let Some(phone) = trust.find(&phone_key) else {
        return Err(invalid("That phone isn't paired with this PC"));
    };
    let Some(phone_eph) = pairing::decode(&phone_eph) else {
        return Err(invalid("The phone sent a broken key"));
    };
    let mut session = Session::new(&trust.secret, &eph, &phone.key, &phone_eph);
    set_status(format!("Playing from {}", phone.name));
    *PHONE.lock().unwrap() = phone.name.clone();
    COMMANDS.lock().unwrap().clear(); // Presses from before it connected are stale.
    CONNECTED.store(true, Relaxed);
    let result = receive(stream, &mut session, shared, out_rate);
    CONNECTED.store(false, Relaxed);
    *NOW_PLAYING.lock().unwrap() = None;
    result
}

fn receive(stream: &mut TcpStream, session: &mut Session, shared: &Mutex<Shared>, out_rate: &AtomicU32) -> io::Result<()> {
    let mut frame = vec![0u8; MAX_FRAME + 1 + TAG_LEN];
    let mut out = Vec::with_capacity(6 + TAG_LEN);
    let mut player: Option<Player> = None;
    let mut last_ping: Option<Instant> = None;
    // Playing over Wi-Fi and a phone gets plugged in: look again, which prefers the cable.
    let on_usb = USB.load(Relaxed);
    let usb_before = links::usb_count();
    let mut last_look = Instant::now();
    if on_usb && KEEP_WIFI.load(Relaxed) {
        links::keep_internet_off_phone();
    }
    loop {
        // Checked every audio burst (~80 ms) or quiet frame (250 ms), so a button press reaches the phone quickly.
        let presses = std::mem::take(&mut *COMMANDS.lock().unwrap());
        for cmd in presses {
            send(stream, session, &mut out, &[FRAME_COMMAND, cmd as u8])?;
        }
        if last_ping.is_none_or(|t| t.elapsed() >= Duration::from_secs(1)) {
            send(stream, session, &mut out, &[FRAME_PING])?;
            last_ping = Some(Instant::now());
        }
        if !on_usb && last_look.elapsed() >= Duration::from_secs(3) {
            last_look = Instant::now();
            if links::usb_count() > usb_before {
                return Ok(());
            }
        }
        let len = u32::from_le_bytes(read_array::<4>(stream)?) as usize;
        if !(1 + TAG_LEN..=frame.len()).contains(&len) {
            return Err(invalid("The phone sent a broken frame"));
        }
        let sealed = &mut frame[..len];
        stream.read_exact(sealed)?;
        let Some(n) = session.open(sealed) else {
            return Err(invalid("A frame from the phone failed its check (interference?): reconnecting"));
        };
        let (kind, body) = (sealed[0], &sealed[1..n]);
        match kind {
            FRAME_FORMAT => {
                if body.len() < 6 {
                    return Err(invalid("The phone sent a broken format"));
                }
                let rate = u32::from_le_bytes(body[..4].try_into().unwrap());
                let channels = body[4] as usize;
                if rate == 0 || !(1..=2).contains(&channels) || body[5] != 0 {
                    return Err(invalid("The phone sent an audio format this PC app can't play"));
                }
                player = Some(Player::new(rate, channels, out_rate.load(Relaxed)));
            }
            FRAME_AUDIO => {
                let Some(p) = player.as_mut() else {
                    return Err(invalid("The phone sent audio before its format"));
                };
                p.play(body, shared, out_rate);
            }
            FRAME_NOW_PLAYING => *NOW_PLAYING.lock().unwrap() = parse_now_playing(body),
            _ => {} // Added by a later version; nothing to do with it here.
        }
    }
}

/// Seals one frame (type + payload) and sends it.
fn send(stream: &mut TcpStream, session: &mut Session, buf: &mut Vec<u8>, plain: &[u8]) -> io::Result<()> {
    buf.clear();
    buf.extend_from_slice(&[0; 4]);
    buf.extend_from_slice(plain);
    session.seal(buf, 4);
    let len = (buf.len() - 4) as u32;
    buf[..4].copy_from_slice(&len.to_le_bytes());
    stream.write_all(buf)
}

fn parse_now_playing(body: &[u8]) -> Option<NowPlaying> {
    let (&state, mut rest) = body.split_first()?;
    let mut string = || {
        let (&len, tail) = rest.split_first()?;
        let s = tail.get(..len as usize)?;
        rest = &tail[len as usize..];
        Some(String::from_utf8_lossy(s).into_owned())
    };
    let title = string()?;
    let artist = string()?;
    let state = match state {
        1 => PlayState::Playing,
        2 => PlayState::Paused,
        3 => PlayState::TitlesOff,
        _ => PlayState::Nothing,
    };
    Some(NowPlaying { state, title, artist })
}
