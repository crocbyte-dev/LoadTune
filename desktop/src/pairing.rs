// Loadtune. Copyright (C) 2026 Crocbyte. SPDX-License-Identifier: GPL-3.0-only
// Additional terms under section 7 apply, including credit: see NOTICE.md.

//! Who this PC trusts, and the encryption that keeps everyone else out.
//!
//! Each side has a long-term P-256 key. Pairing (once per phone) shows the same 6-digit code on
//! both screens and the user confirms on both. The phone commits to its key before it sees the
//! PC's, so someone in the middle gets a single blind guess at the code (1 in a million).
//!
//! Every later connection mixes three key exchanges: both ephemeral keys, the PC's long-term key
//! with the phone's ephemeral one, and the PC's ephemeral key with the phone's long-term one. So
//! only the two paired devices can work out the session keys, and a fresh pair is made each time.
//! Every frame is then sealed with ChaCha20-Poly1305, one key per direction.
//!
//! Keys live in the config folder: `~/.config/loadtune` on Linux, `%APPDATA%\Loadtune` on
//! Windows. `identity` is this PC's private key and `paired` lists the trusted phones.

use std::fs;
use std::path::PathBuf;

use chacha20poly1305::aead::{AeadInPlace, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce, Tag};
use hkdf::Hkdf;
use p256::ecdh::diffie_hellman;
use p256::elliptic_curve::sec1::ToEncodedPoint;
use p256::{PublicKey, SecretKey};
use sha2::{Digest, Sha256};

/// An uncompressed P-256 public key: 0x04, then x and y.
pub const PUB_LEN: usize = 65;
pub const NONCE_LEN: usize = 16;
pub const TAG_LEN: usize = 16;

pub fn random<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    getrandom::getrandom(&mut b).expect("no system random source");
    b
}

pub fn new_secret() -> SecretKey {
    loop {
        // Almost every 32-byte value is a valid key; retry the rare one that isn't.
        if let Ok(k) = SecretKey::from_slice(&random::<32>()) {
            return k;
        }
    }
}

pub fn encode(pk: &PublicKey) -> [u8; PUB_LEN] {
    pk.to_encoded_point(false).as_bytes().try_into().expect("uncompressed P-256 point")
}

/// Rejects anything that isn't a point on the curve.
pub fn decode(raw: &[u8]) -> Option<PublicKey> {
    PublicKey::from_sec1_bytes(raw).ok()
}

fn dh(sk: &SecretKey, pk: &PublicKey) -> [u8; 32] {
    let shared = diffie_hellman(sk.to_nonzero_scalar(), pk.as_affine());
    let mut out = [0u8; 32];
    out.copy_from_slice(shared.raw_secret_bytes());
    out
}

fn sha256(parts: &[&[u8]]) -> [u8; 32] {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p);
    }
    h.finalize().into()
}

/// What the phone sends first when pairing, binding it to its key before it sees ours.
pub fn commitment(phone: &[u8], phone_nonce: &[u8]) -> [u8; 32] {
    sha256(&[b"LDTN v3 commit", phone, phone_nonce])
}

/// The code both screens show, e.g. "042 917".
pub fn pair_code(phone: &[u8], pc: &[u8], phone_nonce: &[u8], pc_nonce: &[u8]) -> String {
    let h = sha256(&[b"LDTN v3 pair", phone, pc, phone_nonce, pc_nonce]);
    let n = u32::from_be_bytes([h[0], h[1], h[2], h[3]]) % 1_000_000;
    format!("{:03} {:03}", n / 1000, n % 1000)
}

/// How a phone answers discovery: tied to our random query, so it can't be tracked between
/// queries by anyone who doesn't already know its key.
pub fn discovery_id(phone: &[u8], query_nonce: &[u8]) -> String {
    hex(&sha256(&[b"LDTN v3 id", phone, query_nonce])[..8])
}

/// The encryption for one connection.
pub struct Session {
    send: ChaCha20Poly1305,
    recv: ChaCha20Poly1305,
    send_n: u64,
    recv_n: u64,
}

/// The two session keys, phone → PC then PC → phone, from the PC's side.
pub fn session_keys(pc: &SecretKey, pc_eph: &SecretKey, phone: &PublicKey, phone_eph: &PublicKey) -> [u8; 64] {
    let (pc_s, pc_e) = (encode(&pc.public_key()), encode(&pc_eph.public_key()));
    let (ph_s, ph_e) = (encode(phone), encode(phone_eph));
    let mut ikm = Vec::with_capacity(96);
    ikm.extend_from_slice(&dh(pc_eph, phone_eph));
    ikm.extend_from_slice(&dh(pc, phone_eph));
    ikm.extend_from_slice(&dh(pc_eph, phone));
    let salt = sha256(&[b"LDTN v3 session", &pc_s, &pc_e, &ph_s, &ph_e]);
    let mut okm = [0u8; 64];
    Hkdf::<Sha256>::new(Some(&salt), &ikm).expand(b"LDTN keys", &mut okm).expect("64 bytes is a valid length");
    okm
}

impl Session {
    pub fn new(pc: &SecretKey, pc_eph: &SecretKey, phone: &PublicKey, phone_eph: &PublicKey) -> Self {
        let okm = session_keys(pc, pc_eph, phone, phone_eph);
        Self {
            recv: ChaCha20Poly1305::new(Key::from_slice(&okm[..32])), // phone → PC
            send: ChaCha20Poly1305::new(Key::from_slice(&okm[32..])), // PC → phone
            send_n: 0,
            recv_n: 0,
        }
    }

    /// Encrypts `buf[start..]` in place and appends the tag.
    pub fn seal(&mut self, buf: &mut Vec<u8>, start: usize) {
        let tag = self.send.encrypt_in_place_detached(&nonce(self.send_n), b"", &mut buf[start..])
            .expect("frames are far below the cipher's limit");
        self.send_n += 1;
        buf.extend_from_slice(&tag);
    }

    /// Decrypts `ciphertext + tag` in place. Returns the plaintext length, or None if it was
    /// tampered with, replayed or reordered.
    pub fn open(&mut self, buf: &mut [u8]) -> Option<usize> {
        let n = buf.len().checked_sub(TAG_LEN)?;
        let (body, tag) = buf.split_at_mut(n);
        self.recv.decrypt_in_place_detached(&nonce(self.recv_n), b"", body, Tag::from_slice(tag)).ok()?;
        self.recv_n += 1;
        Some(n)
    }
}

/// Each direction has its own key, so a counter alone never repeats a nonce.
fn nonce(n: u64) -> Nonce {
    let mut b = [0u8; 12];
    b[4..].copy_from_slice(&n.to_le_bytes());
    *Nonce::from_slice(&b)
}

pub struct Phone {
    pub key: PublicKey,
    pub raw: [u8; PUB_LEN],
    pub name: String,
}

/// This PC's identity and the phones it has paired with.
pub struct Trust {
    pub secret: SecretKey,
    pub phones: Vec<Phone>,
}

impl Trust {
    /// Loads the saved keys, making this PC's identity on first run. Without a config folder it
    /// still works, but pairings only last until the receiver closes.
    pub fn load() -> Self {
        let dir = config_dir();
        let saved = dir.as_ref()
            .and_then(|d| fs::read_to_string(d.join("identity")).ok())
            .and_then(|s| unhex(s.trim()))
            .and_then(|b| SecretKey::from_slice(&b).ok());
        let secret = match saved {
            Some(k) => k,
            None => {
                let k = new_secret();
                if let Some(d) = &dir {
                    let _ = fs::create_dir_all(d);
                    write_private(&d.join("identity"), &format!("{}\n", hex(&k.to_bytes())));
                }
                k
            }
        };
        let mut phones = Vec::new();
        if let Some(text) = dir.and_then(|d| fs::read_to_string(d.join("paired")).ok()) {
            for line in text.lines() {
                let Some((key, name)) = line.split_once(' ') else { continue };
                let Some(raw) = unhex(key).and_then(|b| <[u8; PUB_LEN]>::try_from(b).ok()) else { continue };
                if let Some(key) = decode(&raw) {
                    phones.push(Phone { key, raw, name: name.to_string() });
                }
            }
        }
        Self { secret, phones }
    }

    pub fn find(&self, raw: &[u8]) -> Option<&Phone> {
        self.phones.iter().find(|p| p.raw[..] == *raw)
    }

    pub fn by_discovery_id(&self, id: &str, query_nonce: &[u8]) -> Option<&Phone> {
        self.phones.iter().find(|p| discovery_id(&p.raw, query_nonce) == id)
    }

    /// Trusts a phone from now on, replacing any earlier pairing with the same key.
    pub fn add(&mut self, raw: [u8; PUB_LEN], name: String) {
        let Some(key) = decode(&raw) else { return };
        self.phones.retain(|p| p.raw != raw);
        self.phones.push(Phone { key, raw, name });
        let Some(dir) = config_dir() else { return };
        let _ = fs::create_dir_all(&dir);
        let text: String = self.phones.iter().map(|p| format!("{} {}\n", hex(&p.raw), p.name)).collect();
        let _ = fs::write(dir.join("paired"), text);
    }
}

pub fn config_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join("Loadtune"))
    }
    #[cfg(not(windows))]
    {
        let base = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
        Some(base.join("loadtune"))
    }
}

/// Only this user can read the private key.
fn write_private(path: &std::path::Path, text: &str) {
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        if let Ok(mut f) = fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path) {
            let _ = f.write_all(text.as_bytes());
        }
    }
    #[cfg(not(unix))]
    {
        // %APPDATA% is already private to the user.
        let _ = fs::write(path, text);
    }
}

/// The name shown on the phone when pairing.
pub fn pc_name() -> String {
    let name = std::env::var("COMPUTERNAME").ok()
        .or_else(|| fs::read_to_string("/proc/sys/kernel/hostname").ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "PC".to_string());
    name.chars().take(40).collect()
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub fn unhex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
}
