// Loadtune. Copyright (C) 2026 Crocbyte. SPDX-License-Identifier: GPL-3.0-only
// Additional terms under section 7 apply, including credit: see NOTICE.md.

//! Remembers the window's settings in `settings` in the config folder (see
//! `pairing::config_dir`), next to the keys. Older versions kept `loadtune-settings.txt` next to
//! the exe; that's read once if there's nothing newer.

use std::path::PathBuf;
use std::sync::atomic::Ordering::Relaxed;

use crate::pairing::config_dir;
use crate::spatial::{CONE_MAX_DEG, CUT_MAX_DB};
use crate::{AZIMUTH, CONE, CUT, DISTANCE, GAME_MODE, HOTKEYS, KEEP_WIFI, VOLUME};
use crate::theme;

fn path() -> Option<PathBuf> {
    Some(config_dir()?.join("settings"))
}

fn old_path() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.with_file_name("loadtune-settings.txt"))
}

pub fn load() {
    let Some(text) = [path(), old_path()].into_iter().flatten().find_map(|p| std::fs::read_to_string(p).ok())
    else {
        return;
    };
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else { continue };
        let value = value.trim();
        match key.trim() {
            "game" => GAME_MODE.store(value == "1", Relaxed),
            "azimuth" => if let Ok(v) = value.parse() { AZIMUTH.store(v, Relaxed) },
            "distance" => if let Ok(v) = value.parse::<u32>() { DISTANCE.store(v.min(100), Relaxed) },
            "volume" => if let Ok(v) = value.parse::<u32>() { VOLUME.store(v.min(100), Relaxed) },
            "cut" => if let Ok(v) = value.parse::<u32>() { CUT.store(v.min(CUT_MAX_DB as u32), Relaxed) },
            // Not in the window: the width of the slice the music comes from, in degrees.
            "cone" => if let Ok(v) = value.parse::<u32>() { CONE.store(v.min(CONE_MAX_DEG), Relaxed) },
            "style" => theme::set_style(theme::Style::from_key(value)),
            "mode" => theme::set_mode(theme::Mode::from_key(value)),
            "hotkeys" => HOTKEYS.store(value != "0", Relaxed),
            "keep_wifi" => KEEP_WIFI.store(value == "1", Relaxed),
            _ => {}
        }
    }
}

pub fn save() {
    let Some(p) = path() else { return };
    let text = format!(
        "game={}\nazimuth={}\ndistance={}\nvolume={}\ncut={}\ncone={}\nstyle={}\nmode={}\nhotkeys={}\nkeep_wifi={}\n",
        GAME_MODE.load(Relaxed) as u8,
        AZIMUTH.load(Relaxed),
        DISTANCE.load(Relaxed),
        VOLUME.load(Relaxed),
        CUT.load(Relaxed),
        CONE.load(Relaxed),
        theme::style().key(),
        theme::mode().key(),
        HOTKEYS.load(Relaxed) as u8,
        KEEP_WIFI.load(Relaxed) as u8,
    );
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(p, text);
}
