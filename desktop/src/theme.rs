// Loadtune. Copyright (C) 2026 Crocbyte. SPDX-License-Identifier: GPL-3.0-only
// Additional terms under section 7 apply, including credit: see NOTICE.md.

//! The four looks: Hi-Fi Deck and Coloured Pressing, each light and dark.

use std::sync::atomic::{AtomicU8, Ordering::Relaxed};

pub type Rgb = (u8, u8, u8);

#[derive(Clone, Copy, PartialEq, Debug)]
#[repr(u8)]
pub enum Style {
    HiFi,
    Pressing,
}

/// Light, dark, or whatever the computer is set to.
#[derive(Clone, Copy, PartialEq, Debug)]
#[repr(u8)]
pub enum Mode {
    System,
    Light,
    Dark,
}

static STYLE: AtomicU8 = AtomicU8::new(Style::HiFi as u8);
static MODE: AtomicU8 = AtomicU8::new(Mode::Dark as u8);

pub fn style() -> Style {
    if STYLE.load(Relaxed) == Style::Pressing as u8 { Style::Pressing } else { Style::HiFi }
}

pub fn set_style(s: Style) {
    STYLE.store(s as u8, Relaxed);
}

pub fn mode() -> Mode {
    match MODE.load(Relaxed) {
        0 => Mode::System,
        1 => Mode::Light,
        _ => Mode::Dark,
    }
}

pub fn set_mode(m: Mode) {
    MODE.store(m as u8, Relaxed);
}

impl Style {
    pub fn key(self) -> &'static str {
        match self {
            Style::HiFi => "hifi",
            Style::Pressing => "pressing",
        }
    }

    pub fn from_key(k: &str) -> Style {
        if k == "pressing" { Style::Pressing } else { Style::HiFi }
    }
}

impl Mode {
    pub fn key(self) -> &'static str {
        match self {
            Mode::System => "system",
            Mode::Light => "light",
            Mode::Dark => "dark",
        }
    }

    pub fn from_key(k: &str) -> Mode {
        match k {
            "system" => Mode::System,
            "light" => Mode::Light,
            _ => Mode::Dark,
        }
    }
}

pub struct Palette {
    pub bg: Rgb,
    pub panel: Rgb,
    pub line: Rgb,
    pub text: Rgb,
    pub dim: Rgb,
    pub accent: Rgb,
    /// Text and symbols on the accent colour.
    pub on_accent: Rgb,
    pub record: Rgb,
    pub groove: Rgb,
    /// The record's label, and your head on it.
    pub label: Rgb,
    pub head: Rgb,
    pub arm: Rgb,
    /// Text on the record itself.
    pub on_record: Rgb,
}

const fn hex(v: u32) -> Rgb {
    ((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

static HIFI_LIGHT: Palette = Palette {
    bg: hex(0xe9dfcb), panel: hex(0xf6efe0), line: hex(0xc2b496), text: hex(0x2a2620), dim: hex(0x665c49),
    accent: hex(0xc4421f), on_accent: hex(0xfff7e8), record: hex(0x1d1b19), groove: hex(0x3b3733),
    label: hex(0xc4421f), head: hex(0xf6efe0), arm: hex(0x8c8679), on_record: hex(0xf6efe0),
};
static HIFI_DARK: Palette = Palette {
    bg: hex(0x20282c), panel: hex(0x2c363b), line: hex(0x4d5a60), text: hex(0xf1e8d6), dim: hex(0xaab3b2),
    accent: hex(0xf0603a), on_accent: hex(0x1a1410), record: hex(0x0d1012), groove: hex(0x2b3236),
    label: hex(0xf0603a), head: hex(0xf1e8d6), arm: hex(0xc3c8c6), on_record: hex(0xf1e8d6),
};
static PRESSING_LIGHT: Palette = Palette {
    bg: hex(0xfdebdc), panel: hex(0xfffaf4), line: hex(0xe3bfae), text: hex(0x17324a), dim: hex(0x566b7c),
    accent: hex(0xc92f55), on_accent: hex(0xfffaf4), record: hex(0xf2607d), groove: hex(0xd1405f),
    label: hex(0xffd23f), head: hex(0x17324a), arm: hex(0x17324a), on_record: hex(0x17324a),
};
static PRESSING_DARK: Palette = Palette {
    bg: hex(0x17324a), panel: hex(0x214563), line: hex(0x3a6286), text: hex(0xfdf0e6), dim: hex(0xa9c3d6),
    accent: hex(0xffd23f), on_accent: hex(0x17324a), record: hex(0xf2607d), groove: hex(0xd1405f),
    label: hex(0xffd23f), head: hex(0x17324a), arm: hex(0xfdf0e6), on_record: hex(0x17324a),
};

pub fn palette(style: Style, dark: bool) -> &'static Palette {
    match (style, dark) {
        (Style::HiFi, false) => &HIFI_LIGHT,
        (Style::HiFi, true) => &HIFI_DARK,
        (Style::Pressing, false) => &PRESSING_LIGHT,
        (Style::Pressing, true) => &PRESSING_DARK,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contrast(a: Rgb, b: Rgb) -> f32 {
        let lum = |c: Rgb| {
            let f = |v: u8| {
                let v = v as f32 / 255.0;
                if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * f(c.0) + 0.7152 * f(c.1) + 0.0722 * f(c.2)
        };
        let (a, b) = (lum(a) + 0.05, lum(b) + 0.05);
        a.max(b) / a.min(b)
    }

    #[test]
    fn every_look_is_readable() {
        for (style, dark) in [(Style::HiFi, false), (Style::HiFi, true), (Style::Pressing, false), (Style::Pressing, true)] {
            let p = palette(style, dark);
            for (what, a, b) in [
                ("text", p.text, p.bg), ("text on panel", p.text, p.panel), ("dim", p.dim, p.bg),
                ("dim on panel", p.dim, p.panel), ("button", p.on_accent, p.accent),
            ] {
                let c = contrast(a, b);
                assert!(c >= 4.5, "{style:?} dark={dark}: {what} is only {c:.1}:1");
            }
            assert!(contrast(p.on_record, p.record) >= 3.0, "{style:?} dark={dark}: record text");
        }
    }
}
