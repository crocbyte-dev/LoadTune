// Loadtune. Copyright (C) 2026 Crocbyte. SPDX-License-Identifier: GPL-3.0-only
// Additional terms under section 7 apply, including credit: see NOTICE.md.

//! Loadtune receiver: plays music streamed from the Android app over Wi-Fi or USB, on Windows and Linux.
//!
//! The PC connects out to the phone, so Windows Firewall never has to allow an inbound
//! connection (it blocks them on Public networks such as a phone hotspot). The protocol is
//! described in `net.rs` and the crypto in `pairing.rs`.
//!
//! Three threads: the network one (`net.rs`) feeds the audio buffer, the output one
//! (`audio.rs`) plays it, and the main one runs the window (`ui.rs`). They share only the sound
//! settings and status text below, and the audio buffer.
//!
//! Usage: `loadtune [phone-ip]`. Without an IP it finds the phone automatically.

// A window app: no console in release builds (the window shows status). Debug builds keep the
// console so panics are visible.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio;
#[cfg(windows)]
mod hotkeys;
mod links;
mod net;
mod pairing;
mod settings;
mod spatial;
mod text;
mod theme;
mod ui;

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32};
use std::sync::{Arc, Mutex};
use std::thread;

// Sound settings, changed from the window and read by the network thread each chunk.
static GAME_MODE: AtomicBool = AtomicBool::new(true);
/// Degrees clockwise from straight ahead.
static AZIMUTH: AtomicI32 = AtomicI32::new(0);
/// 0..100, 0 = inside your head.
static DISTANCE: AtomicU32 = AtomicU32::new(50);
/// 0..100.
static VOLUME: AtomicU32 = AtomicU32::new(80);
/// Footstep cut depth in dB, 0..12.
static CUT: AtomicU32 = AtomicU32::new(7);
/// Width of the slice the music comes from, in degrees. Only set from the settings file.
static CONE: AtomicU32 = AtomicU32::new(spatial::CONE_DEFAULT_DEG);

// What the window shows: connection state and output device.
static STATUS: Mutex<String> = Mutex::new(String::new());
static OUTPUT: Mutex<String> = Mutex::new(String::new());

// The phone's music: what it says is playing, and button presses waiting to be sent to it.
static CONNECTED: AtomicBool = AtomicBool::new(false);
/// The connected phone's name, and whether it's on a USB cable (otherwise Wi-Fi).
static PHONE: Mutex<String> = Mutex::new(String::new());
static USB: AtomicBool = AtomicBool::new(false);
/// Keep the PC's internet off the phone (a Linux setting): do so each time the cable is used.
static KEEP_WIFI: AtomicBool = AtomicBool::new(false);
/// Global media keys (Windows only, see hotkeys.rs).
static HOTKEYS: AtomicBool = AtomicBool::new(true);
static NOW_PLAYING: Mutex<Option<net::NowPlaying>> = Mutex::new(None);
static COMMANDS: Mutex<Vec<net::Command>> = Mutex::new(Vec::new());

fn set_status(s: impl Into<String>) {
    *STATUS.lock().unwrap() = s.into();
}

fn status_text() -> String {
    format!("{}\n{}", STATUS.lock().unwrap(), OUTPUT.lock().unwrap())
}

fn main() {
    // Another copy is already running and has been brought to the front.
    let Some(instance) = ui::single_instance() else { return };

    let shared = Arc::new(Mutex::new(audio::Shared::new()));
    let out_rate = Arc::new(AtomicU32::new(48_000));
    let fixed_host = std::env::args().nth(1);

    settings::load();
    set_status("Starting…");
    {
        let shared = shared.clone();
        let out_rate = out_rate.clone();
        thread::spawn(move || net::connect_loop(fixed_host, &shared, &out_rate));
    }
    thread::spawn(move || audio::play_forever(&shared, &out_rate));
    #[cfg(windows)]
    thread::spawn(hotkeys::run);
    ui::run(instance);
}
