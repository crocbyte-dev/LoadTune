// Loadtune. Copyright (C) 2026 Crocbyte. SPDX-License-Identifier: GPL-3.0-only
// Additional terms under section 7 apply, including credit: see NOTICE.md.

//! Global media keys on Windows: the keyboard's own play/pause, next and previous keys, and
//! Ctrl+Alt+Home / Page Down / Page Up for keyboards without them. They're only taken while a
//! phone is connected, so the rest of the time they work in other apps as usual.

use std::ptr::null_mut;
use std::sync::atomic::Ordering::Relaxed;

use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, VK_HOME, VK_MEDIA_NEXT_TRACK,
    VK_MEDIA_PLAY_PAUSE, VK_MEDIA_PREV_TRACK, VK_NEXT, VK_PRIOR,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetMessageW, SetTimer, MSG, WM_HOTKEY, WM_TIMER};

use crate::net::Command;
use crate::{COMMANDS, CONNECTED, HOTKEYS};

const KEYS: [(u32, u16, Command); 6] = [
    (0, VK_MEDIA_PLAY_PAUSE, Command::PlayPause),
    (0, VK_MEDIA_NEXT_TRACK, Command::Next),
    (0, VK_MEDIA_PREV_TRACK, Command::Previous),
    (MOD_CONTROL | MOD_ALT, VK_HOME, Command::PlayPause),
    (MOD_CONTROL | MOD_ALT, VK_NEXT, Command::Next),
    (MOD_CONTROL | MOD_ALT, VK_PRIOR, Command::Previous),
];

/// Hotkeys belong to the thread that registers them, so this one does it all and sleeps between.
pub fn run() {
    let mut held = false;
    // SAFETY: plain Win32 calls with no window; `msg` is written by GetMessageW before it's read.
    unsafe {
        SetTimer(null_mut(), 0, 500, None);
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            match msg.message {
                WM_TIMER => {
                    let want = CONNECTED.load(Relaxed) && HOTKEYS.load(Relaxed);
                    if want != held {
                        for (i, &(mods, key, _)) in KEYS.iter().enumerate() {
                            // One that another app already took just stays with that app.
                            if want {
                                RegisterHotKey(null_mut(), i as i32 + 1, mods | MOD_NOREPEAT, key as u32);
                            } else {
                                UnregisterHotKey(null_mut(), i as i32 + 1);
                            }
                        }
                        held = want;
                    }
                }
                WM_HOTKEY => {
                    if let Some(&(_, _, cmd)) = KEYS.get(msg.wParam.wrapping_sub(1)) {
                        COMMANDS.lock().unwrap().push(cmd);
                    }
                }
                _ => {}
            }
        }
    }
}
