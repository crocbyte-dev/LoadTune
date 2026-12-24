// Loadtune. Copyright (C) 2026 Crocbyte. SPDX-License-Identifier: GPL-3.0-only
// Additional terms under section 7 apply, including credit: see NOTICE.md.

//! Stands in for the phone when testing the receiver:
//! `cargo run --example fake_sender [secs] [--tone] [--pair] [--drift=PPM] [--version=N]`.
//!
//! Answers discovery and serves connections for `secs` seconds, so start the receiver with no
//! address. It sends silence by default; `--tone` sends a quiet 440 Hz beep instead. `--pair`
//! starts in pairing mode and accepts the code itself (the receiver still asks you); without it,
//! only a PC paired during this run is let in, since the fake phone's key is new each run.
//! `--drift` runs the "phone clock" fast (positive) or slow (negative) to test speed steering,
//! and `--version` claims another protocol version to test the mismatch message.

#[allow(dead_code)]
#[path = "../src/pairing.rs"]
mod pairing;

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use chacha20poly1305::aead::{AeadInPlace, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce, Tag};
use hkdf::Hkdf;
use p256::ecdh::diffie_hellman;
use p256::{PublicKey, SecretKey};
use sha2::{Digest, Sha256};

const RATE: u32 = 48_000;
const BURST_FRAMES: usize = 1920; // 40 ms

struct Phone {
    key: SecretKey,
    raw: [u8; 65],
    version: u16,
    pairing: AtomicBool,
    trusted: Mutex<Vec<[u8; 65]>>,
}

fn main() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let tone = args.iter().any(|a| a == "--tone");
    let secs: u64 = args.iter().find_map(|s| s.parse().ok()).unwrap_or(30);
    let flag = |name: &str| args.iter().find_map(|a| a.strip_prefix(name)?.parse::<i64>().ok());
    let drift_ppm = flag("--drift=").unwrap_or(0);
    let key = pairing::new_secret();
    let phone = Arc::new(Phone {
        raw: pairing::encode(&key.public_key()),
        key,
        version: flag("--version=").unwrap_or(3) as u16,
        pairing: AtomicBool::new(args.iter().any(|a| a == "--pair")),
        trusted: Mutex::new(Vec::new()),
    });

    {
        let phone = phone.clone();
        thread::spawn(move || answer_discovery(&phone));
    }
    let listener = TcpListener::bind(("0.0.0.0", 50505))?;
    let end = Instant::now() + Duration::from_secs(secs);
    listener.set_nonblocking(true)?;
    while Instant::now() < end {
        match listener.accept() {
            Ok((stream, from)) => {
                println!("connection from {from}");
                stream.set_nonblocking(false)?;
                if let Err(e) = serve(stream, &phone, tone, drift_ppm, end) {
                    println!("  ended: {e}");
                }
            }
            Err(_) => thread::sleep(Duration::from_millis(50)),
        }
    }
    Ok(())
}

fn answer_discovery(phone: &Phone) {
    let Ok(sock) = UdpSocket::bind("0.0.0.0:50506") else { return };
    let mut buf = [0u8; 64];
    while let Ok((n, from)) = sock.recv_from(&mut buf) {
        let Ok(query) = std::str::from_utf8(&buf[..n]) else { continue };
        let Some(nonce) = query.strip_prefix("LDTN? ").and_then(pairing::unhex) else { continue };
        let mut reply = format!("LDTN {} 50505 {}", phone.version, pairing::discovery_id(&phone.raw, &nonce));
        if phone.pairing.load(Relaxed) {
            reply.push_str(" pair Fake phone");
        }
        let _ = sock.send_to(reply.as_bytes(), from);
    }
}

fn read<const N: usize>(s: &mut TcpStream) -> std::io::Result<[u8; N]> {
    let mut b = [0u8; N];
    s.read_exact(&mut b)?;
    Ok(b)
}

fn serve(mut s: TcpStream, phone: &Phone, tone: bool, drift_ppm: i64, end: Instant) -> std::io::Result<()> {
    let mut hello = b"LDTN".to_vec();
    hello.extend_from_slice(&phone.version.to_le_bytes());
    s.write_all(&hello)?;
    let theirs = read::<6>(&mut s)?;
    println!("  receiver says protocol {}", u16::from_le_bytes([theirs[4], theirs[5]]));
    match read::<1>(&mut s)?[0] {
        0x02 => pair(&mut s, phone),
        0x01 => stream(&mut s, phone, tone, drift_ppm, end),
        other => Err(std::io::Error::other(format!("unknown request {other}"))),
    }
}

fn pair(s: &mut TcpStream, phone: &Phone) -> std::io::Result<()> {
    if !phone.pairing.load(Relaxed) {
        return s.write_all(&[0]);
    }
    let nonce = pairing::random::<16>();
    let mut msg = vec![1];
    msg.extend_from_slice(&pairing::commitment(&phone.raw, &nonce));
    s.write_all(&msg)?;
    let pc = read::<65>(s)?;
    let pc_nonce = read::<16>(s)?;
    let [len] = read::<1>(s)?;
    let mut name = vec![0u8; len as usize];
    s.read_exact(&mut name)?;
    let mut msg = phone.raw.to_vec();
    msg.extend_from_slice(&nonce);
    msg.push(10);
    msg.extend_from_slice(b"Fake phone");
    s.write_all(&msg)?;
    let code = pairing::pair_code(&phone.raw, &pc, &nonce, &pc_nonce);
    println!("  pairing with {}: code {code}, accepting", String::from_utf8_lossy(&name));
    s.write_all(&[1])?;
    if read::<1>(s)? == [1] {
        phone.trusted.lock().unwrap().push(pc);
        phone.pairing.store(false, Relaxed);
        println!("  paired");
    } else {
        println!("  the PC declined");
    }
    Ok(())
}

/// The phone's side of the session keys: the same three exchanges as the PC, seen from here.
fn session_keys(phone: &SecretKey, eph: &SecretKey, pc: &PublicKey, pc_eph: &PublicKey) -> [u8; 64] {
    let dh = |sk: &SecretKey, pk: &PublicKey| diffie_hellman(sk.to_nonzero_scalar(), pk.as_affine()).raw_secret_bytes().to_vec();
    let ikm = [dh(eph, pc_eph), dh(eph, pc), dh(phone, pc_eph)].concat();
    let mut h = Sha256::new();
    for part in [&b"LDTN v3 session"[..], &pairing::encode(pc), &pairing::encode(pc_eph),
        &pairing::encode(&phone.public_key()), &pairing::encode(&eph.public_key())] {
        h.update(part);
    }
    let salt: [u8; 32] = h.finalize().into();
    let mut okm = [0u8; 64];
    Hkdf::<Sha256>::new(Some(&salt), &ikm).expand(b"LDTN keys", &mut okm).unwrap();
    okm
}

fn nonce(n: u64) -> Nonce {
    let mut b = [0u8; 12];
    b[4..].copy_from_slice(&n.to_le_bytes());
    *Nonce::from_slice(&b)
}

fn stream(s: &mut TcpStream, phone: &Phone, tone: bool, drift_ppm: i64, end: Instant) -> std::io::Result<()> {
    let pc_raw = read::<65>(s)?;
    let pc_eph = pairing::decode(&read::<65>(s)?).ok_or(std::io::Error::other("bad key"))?;
    if !phone.trusted.lock().unwrap().contains(&pc_raw) {
        println!("  unknown PC, refusing");
        return s.write_all(&[0]);
    }
    let pc = pairing::decode(&pc_raw).unwrap();
    let eph = pairing::new_secret();
    let mut msg = vec![1];
    msg.extend_from_slice(&phone.raw);
    msg.extend_from_slice(&pairing::encode(&eph.public_key()));
    s.write_all(&msg)?;
    let okm = session_keys(&phone.key, &eph, &pc, &pc_eph);
    let send = ChaCha20Poly1305::new(Key::from_slice(&okm[..32]));
    let recv = ChaCha20Poly1305::new(Key::from_slice(&okm[32..]));

    // Check the receiver's pings decrypt, so a key mismatch shows up here too.
    let mut reader = s.try_clone()?;
    thread::spawn(move || {
        let mut n = 0u64;
        loop {
            let Ok(len) = read::<4>(&mut reader) else { return };
            let mut buf = vec![0u8; u32::from_le_bytes(len) as usize];
            if reader.read_exact(&mut buf).is_err() {
                return;
            }
            let split = buf.len().saturating_sub(16);
            let (body, tag) = buf.split_at_mut(split);
            if recv.decrypt_in_place_detached(&nonce(n), b"", body, Tag::from_slice(tag)).is_err() {
                println!("  a ping failed to decrypt!");
                return;
            }
            if let [0x11, cmd] = *body {
                println!("  button: {}", ["?", "play/pause", "next", "previous"][cmd.min(3) as usize % 4]);
            }
            n += 1;
        }
    });

    let mut n = 0u64;
    let mut send_frame = |s: &mut TcpStream, plain: Vec<u8>| -> std::io::Result<()> {
        let mut buf = plain;
        let tag = send.encrypt_in_place_detached(&nonce(n), b"", &mut buf).unwrap();
        n += 1;
        buf.extend_from_slice(&tag);
        s.write_all(&(buf.len() as u32).to_le_bytes())?;
        s.write_all(&buf)
    };
    let mut format = vec![0x01];
    format.extend_from_slice(&RATE.to_le_bytes());
    format.extend_from_slice(&[2, 0]);
    send_frame(s, format)?;
    let mut now = vec![0x03, 1];
    for text in ["Dancing Through the Midnight Rain", "Sample Artist"] {
        now.push(text.len() as u8);
        now.extend_from_slice(text.as_bytes());
    }
    send_frame(s, now)?;
    println!("  streaming");

    // Pace by the wall clock, scaled by the drift, as a phone with a slightly-off clock would.
    let burst_time = Duration::from_secs_f64(BURST_FRAMES as f64 / RATE as f64 / (1.0 + drift_ppm as f64 / 1e6));
    let start = Instant::now();
    let mut t = 0u64;
    let mut sent = 0u32;
    while Instant::now() < end {
        let mut frame = Vec::with_capacity(1 + BURST_FRAMES * 4 + 16);
        frame.push(0x02);
        for _ in 0..BURST_FRAMES {
            let v = if tone {
                ((t as f64 * 440.0 * std::f64::consts::TAU / RATE as f64).sin() * 3000.0) as i16
            } else {
                0
            };
            t += 1;
            frame.extend_from_slice(&v.to_le_bytes());
            frame.extend_from_slice(&v.to_le_bytes());
        }
        send_frame(s, frame)?;
        sent += 1;
        if let Some(wait) = (burst_time * sent).checked_sub(start.elapsed()) {
            thread::sleep(wait);
        }
    }
    Ok(())
}
