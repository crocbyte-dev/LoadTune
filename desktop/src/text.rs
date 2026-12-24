// Loadtune. Copyright (C) 2026 Crocbyte. SPDX-License-Identifier: GPL-3.0-only
// Additional terms under section 7 apply, including credit: see NOTICE.md.

//! Text: each look's own lettering, and the computer's fonts for characters it doesn't have
//! (song titles in Japanese, Hindi, Arabic...). Those are mapped, so only the few pages with the
//! needed letters take up memory, and shaped, so joined and right-to-left scripts come out right.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use ab_glyph::{point, Font, FontRef, GlyphId, PxScale};

use crate::theme::Style;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Face {
    /// Song titles, headings and the name.
    Display,
    Body,
    Bold,
}

macro_rules! font {
    ($file:literal) => {
        LazyLock::new(|| FontRef::try_from_slice(include_bytes!(concat!("../assets/", $file))).expect("embedded font"))
    };
}
static GUGI: LazyLock<FontRef<'static>> = font!("gugi.ttf");
static BARLOW: LazyLock<FontRef<'static>> = font!("barlow_medium.ttf");
static BARLOW_BOLD: LazyLock<FontRef<'static>> = font!("barlow_semibold.ttf");
static SHRIKHAND: LazyLock<FontRef<'static>> = font!("shrikhand.ttf");
static FIGTREE: LazyLock<FontRef<'static>> = font!("figtree_medium.ttf");
static FIGTREE_BOLD: LazyLock<FontRef<'static>> = font!("figtree_bold.ttf");

/// The font for a face, then the ones to try for characters it lacks.
fn embedded(style: Style, face: Face) -> [&'static FontRef<'static>; 2] {
    match (style, face) {
        (Style::HiFi, Face::Display) => [&GUGI, &BARLOW_BOLD],
        (Style::HiFi, Face::Body) => [&BARLOW, &BARLOW],
        (Style::HiFi, Face::Bold) => [&BARLOW_BOLD, &BARLOW_BOLD],
        (Style::Pressing, Face::Display) => [&SHRIKHAND, &FIGTREE_BOLD],
        (Style::Pressing, Face::Body) => [&FIGTREE, &FIGTREE],
        (Style::Pressing, Face::Bold) => [&FIGTREE_BOLD, &FIGTREE_BOLD],
    }
}

/// One of the computer's fonts, kept for as long as the app runs.
struct System {
    font: FontRef<'static>,
    shaper: rustybuzz::Face<'static>,
    from: (String, u32),
}

#[derive(Default)]
struct Systems {
    fonts: Vec<&'static System>,
    /// Which font has a character, or `None` if the computer has none that does.
    by_char: HashMap<char, Option<&'static System>>,
}

static SYSTEMS: LazyLock<Mutex<Systems>> = LazyLock::new(Default::default);

fn has(f: &FontRef, c: char) -> bool {
    let id = f.glyph_id(c);
    // Colour emoji fonts have no outlines, so they can't be drawn here.
    id.0 != 0 && f.outline(id).is_some()
}

fn system_font(c: char) -> Option<&'static System> {
    let mut s = SYSTEMS.lock().unwrap();
    if let Some(&known) = s.by_char.get(&c) {
        return known;
    }
    let mut found = s.fonts.iter().copied().find(|f| has(&f.font, c));
    if found.is_none() {
        for from in candidates(c) {
            if s.fonts.iter().any(|f| f.from == from) {
                continue;
            }
            let Some(f) = open(from) else { continue };
            s.fonts.push(f);
            if has(&f.font, c) {
                found = Some(f);
                break;
            }
        }
    }
    s.by_char.insert(c, found);
    found
}

fn open(from: (String, u32)) -> Option<&'static System> {
    let file = std::fs::File::open(&from.0).ok()?;
    // SAFETY: a system font file, which nothing rewrites in place while it's in use.
    let data: &'static [u8] = Box::leak(Box::new(unsafe { memmap2::Mmap::map(&file) }.ok()?));
    let font = FontRef::try_from_slice_and_index(data, from.1).ok()?;
    let shaper = rustybuzz::Face::from_slice(data, from.1)?;
    Some(Box::leak(Box::new(System { font, shaper, from })))
}

/// Asks fontconfig which font has the character.
#[cfg(not(windows))]
fn candidates(c: char) -> Vec<(String, u32)> {
    let pattern = format!("sans:charset={:x}", c as u32);
    let Ok(out) = std::process::Command::new("fc-match").args(["-f", "%{file}\t%{index}", &pattern]).output() else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let Some((file, index)) = text.trim().split_once('\t') else { return Vec::new() };
    // The upper half of the index is a variable font's named style.
    vec![(file.to_string(), index.parse::<u32>().unwrap_or(0) & 0xffff)]
}

/// The fonts Windows ships for each part of the world, most common first.
#[cfg(windows)]
fn candidates(_: char) -> Vec<(String, u32)> {
    let dir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    ["segoeui.ttf", "YuGothR.ttc", "msgothic.ttc", "msyh.ttc", "simsun.ttc", "malgun.ttf", "Nirmala.ttc",
        "Nirmala.ttf", "LeelawUI.ttf", "ebrima.ttf", "gadugi.ttf", "seguisym.ttf", "arial.ttf"]
        .iter()
        .map(|f| (format!("{dir}\\Fonts\\{f}"), 0))
        .collect()
}

struct Placed {
    font: &'static FontRef<'static>,
    id: GlyphId,
    /// From the start of the line and the baseline, in pixels.
    x: f32,
    y: f32,
    scale: PxScale,
}

/// A line of text ready to draw.
pub struct Line {
    glyphs: Vec<Placed>,
    pub width: f32,
    /// Of the face's own font, so lines sit still whatever characters they hold.
    ascent: f32,
    descent: f32,
}

fn scale_for(f: &FontRef, em: f32) -> PxScale {
    PxScale::from(em * f.height_unscaled() / f.units_per_em().unwrap_or(1000.0))
}

/// Which font draws a character.
#[derive(Clone, Copy)]
enum Source {
    Own(&'static FontRef<'static>),
    System(&'static System),
}

/// Lays out one line at `em` pixels. Characters no font has are left out.
pub fn layout(s: &str, em: f32, style: Style, face: Face) -> Line {
    let own = embedded(style, face);
    let mut runs: Vec<(Source, String)> = Vec::new();
    for c in s.chars().filter(|c| !c.is_control()) {
        // Spaces and joiners inside other scripts stay with them, so right-to-left phrases keep
        // their order.
        let joins = c == ' ' || c == '\u{200c}' || c == '\u{200d}';
        if let (true, Some((Source::System(_), run))) = (joins, runs.last_mut()) {
            run.push(c);
            continue;
        }
        let source = match own.into_iter().find(|f| f.glyph_id(c).0 != 0) {
            Some(f) => Source::Own(f),
            None => match system_font(c) {
                Some(f) => Source::System(f),
                // Marks can lack an outline of their own: let the run's font shape them.
                None => match runs.last_mut() {
                    Some((Source::System(_), run)) if !c.is_alphanumeric() => {
                        run.push(c);
                        continue;
                    }
                    _ => continue,
                },
            },
        };
        match (runs.last_mut(), source) {
            (Some((Source::Own(a), run)), Source::Own(b)) if std::ptr::eq(*a, b) => run.push(c),
            (Some((Source::System(a), run)), Source::System(b)) if std::ptr::eq(*a, b) => run.push(c),
            _ => runs.push((source, c.to_string())),
        }
    }

    let mut x = 0.0;
    let mut glyphs = Vec::new();
    for (source, run) in &runs {
        match source {
            Source::Own(f) => {
                let unit = em / f.units_per_em().unwrap_or(1000.0);
                let scale = scale_for(f, em);
                let mut prev = None;
                for c in run.chars() {
                    let id = f.glyph_id(c);
                    if let Some(p) = prev {
                        x += f.kern_unscaled(p, id) * unit;
                    }
                    prev = Some(id);
                    glyphs.push(Placed { font: f, id, x, y: 0.0, scale });
                    x += f.h_advance_unscaled(id) * unit;
                }
            }
            Source::System(f) => {
                let unit = em / f.shaper.units_per_em() as f32;
                let scale = scale_for(&f.font, em);
                let mut buf = rustybuzz::UnicodeBuffer::new();
                buf.push_str(run);
                buf.guess_segment_properties();
                let shaped = rustybuzz::shape(&f.shaper, &[], buf);
                for (info, pos) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()) {
                    glyphs.push(Placed {
                        font: &f.font,
                        id: GlyphId(info.glyph_id as u16),
                        x: x + pos.x_offset as f32 * unit,
                        y: -pos.y_offset as f32 * unit,
                        scale,
                    });
                    x += pos.x_advance as f32 * unit;
                }
            }
        }
    }
    let unit = em / own[0].units_per_em().unwrap_or(1000.0);
    Line { glyphs, width: x, ascent: own[0].ascent_unscaled() * unit, descent: own[0].descent_unscaled() * unit }
}

/// Lays out one line, cut short with "…" if it's wider than `max` pixels.
pub fn layout_within(s: &str, em: f32, style: Style, face: Face, max: f32) -> Line {
    let line = layout(s, em, style, face);
    if line.width <= max {
        return line;
    }
    let ends: Vec<usize> = s.char_indices().map(|(i, _)| i).collect();
    let cut = |n: usize| layout(&format!("{}…", s[..ends[n]].trim_end()), em, style, face);
    let (mut fits, mut over) = (0, ends.len() - 1);
    while fits < over {
        let mid = (fits + over).div_ceil(2);
        if cut(mid).width <= max { fits = mid } else { over = mid - 1 }
    }
    cut(fits)
}

/// Splits text into at most `count` lines no wider than `max`, at spaces where it can. The last
/// one keeps whatever is left, for `layout_within` to cut.
pub fn wrap(s: &str, em: f32, style: Style, face: Face, max: f32, count: usize) -> Vec<String> {
    let fits = |t: &str| layout(t, em, style, face).width <= max;
    let mut lines = Vec::new();
    let mut rest = s.trim();
    while !rest.is_empty() {
        if lines.len() + 1 == count || fits(rest) {
            lines.push(rest.to_string());
            break;
        }
        let mut end = 0;
        for (i, c) in rest.char_indices() {
            let next = i + c.len_utf8();
            if end > 0 && !fits(&rest[..next]) {
                break;
            }
            end = next;
        }
        let at = match rest[..end].rfind(' ') {
            _ if rest[end..].starts_with(' ') => end,
            Some(space) if space > 0 => space,
            _ => end,
        };
        lines.push(rest[..at].trim_end().to_string());
        rest = rest[at..].trim_start();
    }
    lines
}

/// Where to break words of these widths into lines no wider than `max`, so that the space left
/// over is spread evenly over the paragraph. Returns the end of each line.
pub fn even_breaks(words: &[f32], space: f32, max: f32) -> Vec<usize> {
    let n = words.len();
    // For each start: the least cost of setting the rest, and where its first line ends.
    let mut best = vec![(0.0f32, n); n + 1];
    for from in (0..n).rev() {
        best[from].0 = f32::INFINITY;
        let mut width = -space;
        for to in from + 1..=n {
            width += space + words[to - 1];
            // A word too wide for any line gets one to itself.
            if width > max && to > from + 1 {
                break;
            }
            let gaps = (to - from - 1).max(1) as f32;
            let loose = if to == n { 0.0 } else { (max - width).max(0.0) / gaps / space };
            let cost = loose.powi(3) + best[to].0;
            if cost < best[from].0 {
                best[from] = (cost, to);
            }
        }
    }
    let mut ends = Vec::new();
    let mut at = 0;
    while at < n {
        at = best[at].1;
        ends.push(at);
    }
    ends
}

impl Line {
    /// The baseline that centres the line between `top` and `top + height`.
    pub fn baseline(&self, top: f32, height: f32) -> f32 {
        top + (height - (self.ascent - self.descent)) / 2.0 + self.ascent
    }

    /// Calls `put(x, y, coverage)` for every pixel the line touches.
    pub fn draw(&self, left: f32, baseline: f32, mut put: impl FnMut(i32, i32, f32)) {
        for g in &self.glyphs {
            let glyph = g.id.with_scale_and_position(g.scale, point(left + g.x, baseline + g.y));
            let Some(outline) = g.font.outline_glyph(glyph) else { continue };
            let b = outline.px_bounds();
            outline.draw(|gx, gy, cov| put(b.min.x as i32 + gx as i32, b.min.y as i32 + gy as i32, cov.min(1.0)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_text_is_wrapped_and_cut_to_fit() {
        for style in [Style::HiFi, Style::Pressing] {
            let title = "An Unreasonably Long Song Title That Goes On (Live at the Old Harbour, 2026 Remaster)";
            let lines = wrap(title, 22.0, style, Face::Display, 300.0, 2);
            assert_eq!(lines.len(), 2);
            assert!(layout(&lines[0], 22.0, style, Face::Display).width <= 300.0);
            assert!(!lines[0].ends_with(' ') && !lines[1].starts_with(' '));
            assert!(layout_within(&lines[1], 22.0, style, Face::Display, 300.0).width <= 300.0);
            // One endless word, and no text at all.
            assert_eq!(wrap(&"x".repeat(200), 22.0, style, Face::Body, 300.0, 3).len(), 3);
            assert!(wrap("  ", 22.0, style, Face::Body, 300.0, 2).is_empty());
            assert!(layout_within(&"夜".repeat(80), 22.0, style, Face::Display, 300.0).width <= 300.0);
        }
    }

    #[test]
    fn justified_lines_fit_and_keep_every_word() {
        let words = [30.0, 50.0, 20.0, 45.0, 10.0, 200.0, 25.0, 60.0];
        let ends = even_breaks(&words, 5.0, 100.0);
        assert_eq!(ends.last(), Some(&words.len()));
        let mut from = 0;
        for to in ends {
            assert!(to > from);
            let width = words[from..to].iter().sum::<f32>() + 5.0 * (to - from - 1) as f32;
            assert!(width <= 100.0 || to == from + 1);
            from = to;
        }
        assert!(even_breaks(&[], 5.0, 100.0).is_empty());
    }

    #[test]
    fn accents_come_from_the_embedded_fonts() {
        for style in [Style::HiFi, Style::Pressing] {
            for c in "éüñßøåžščęŁİğ…’–".chars() {
                assert!(embedded(style, Face::Display).iter().any(|f| f.glyph_id(c).0 != 0), "{style:?} {c}");
            }
        }
    }
}
