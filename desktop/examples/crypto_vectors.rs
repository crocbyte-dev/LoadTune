// Loadtune. Copyright (C) 2026 Crocbyte. SPDX-License-Identifier: GPL-3.0-only
// Additional terms under section 7 apply, including credit: see NOTICE.md.

//! Prints known-answer values from fixed keys, for the Android app's unit test
//! (android/app/src/test/.../CryptoTest.kt) to check it computes exactly what the PC does:
//! `cargo run --example crypto_vectors`.

#[allow(dead_code)]
#[path = "../src/pairing.rs"]
mod pairing;

use chacha20poly1305::aead::{AeadInPlace, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use p256::SecretKey;

fn key(fill: u8) -> SecretKey {
    SecretKey::from_slice(&[fill; 32]).unwrap()
}

fn seal(key: &[u8], n: u64, plain: &[u8]) -> Vec<u8> {
    let mut nonce = [0u8; 12];
    nonce[4..].copy_from_slice(&n.to_le_bytes());
    let mut buf = plain.to_vec();
    let tag = ChaCha20Poly1305::new(Key::from_slice(key))
        .encrypt_in_place_detached(Nonce::from_slice(&nonce), b"", &mut buf)
        .unwrap();
    buf.extend_from_slice(&tag);
    buf
}

fn main() {
    let (pc, pc_eph, phone, phone_eph) = (key(1), key(2), key(3), key(4));
    let hex = pairing::hex;
    let raw = |k: &SecretKey| hex(&pairing::encode(&k.public_key()));
    let phone_raw = pairing::encode(&phone.public_key());
    let pc_raw = pairing::encode(&pc.public_key());
    let (phone_nonce, pc_nonce, query) = ([5u8; 16], [6u8; 16], [7u8; 8]);

    let okm = pairing::session_keys(&pc, &pc_eph, &phone.public_key(), &phone_eph.public_key());
    println!("pc_pub={}", raw(&pc));
    println!("pc_eph_pub={}", raw(&pc_eph));
    println!("phone_pub={}", raw(&phone));
    println!("phone_eph_pub={}", raw(&phone_eph));
    println!("phone_to_pc={}", hex(&okm[..32]));
    println!("pc_to_phone={}", hex(&okm[32..]));
    println!("commitment={}", hex(&pairing::commitment(&phone_raw, &phone_nonce)));
    println!("code={}", pairing::pair_code(&phone_raw, &pc_raw, &phone_nonce, &pc_nonce));
    println!("discovery_id={}", pairing::discovery_id(&phone_raw, &query));
    // Frame 0 and frame 1 in each direction, to check the nonce counter too.
    println!("audio0={}", hex(&seal(&okm[..32], 0, b"\x02hello")));
    println!("audio1={}", hex(&seal(&okm[..32], 1, b"\x02again")));
    println!("ping0={}", hex(&seal(&okm[32..], 0, b"\x10")));
}
