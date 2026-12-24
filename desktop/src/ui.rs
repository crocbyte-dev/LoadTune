// Loadtune. Copyright (C) 2026 Crocbyte. SPDX-License-Identifier: GPL-3.0-only
// Additional terms under section 7 apply, including credit: see NOTICE.md.

//! The window, the same on Windows and Linux: a record player seen from above. The record is the
//! space around you, your head is its label, and the needle is where the music comes from: drag
//! it to place the music. Inside your head is kept free (music there would spread across both
//! ears): let go of the needle on the label and it glides out to the nearest spot. With game mode
//! off the arm rests beside the record and the music is played as it is.
//!
//! There are two layouts (`theme::Style`), each light and dark. Settings and a phone's pairing
//! question take over the window or the record's place while they're open.
//!
//! It's drawn with tiny-skia straight into the pixel buffer softbuffer hands to the OS, with no
//! GPU, UI framework or second copy of the pixels, and only when something changes.

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::num::NonZeroU32;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{mpsc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use tiny_skia::{Color, FillRule, LineCap, Paint, Path, PathBuilder, PixmapMut, Rect, Stroke, Transform};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::{Icon, Theme, UserAttentionType, Window, WindowId};

use crate::links;
use crate::spatial::{CUT_MAX_DB, MIN_DISTANCE};
use crate::net::{Command, NowPlaying, PlayState};
use crate::text::{self, Face};
use crate::theme::{self, Mode, Palette, Rgb, Style};
use crate::{
    settings, status_text, AZIMUTH, COMMANDS, CONE, CONNECTED, CUT, DISTANCE, GAME_MODE, HOTKEYS, KEEP_WIFI, NOW_PLAYING, PHONE,
    USB, VOLUME,
};

// softbuffer's pixels are 0x00RRGGBB in a u32, i.e. B, G, R, 0 in memory, and tiny-skia writes
// R, G, B, A. So tiny-skia is given colours with red and blue swapped, and the alpha byte is
// cleared before presenting.
#[cfg(not(target_endian = "little"))]
compile_error!("the pixel layout below assumes a little-endian CPU");

// Layout in logical pixels, scaled by the window's DPI.
const W: f32 = 340.0;
const H: f32 = 530.0;
const MARGIN: f32 = 20.0;
const INNER: f32 = W - 2.0 * MARGIN;
/// At most ~60 redraws a second: a gaming mouse reports up to 1000 moves a second while dragging.
const FRAME: Duration = Duration::from_millis(16);
/// How long the needle takes to glide out of a kept-free area.
const GLIDE: Duration = Duration::from_millis(250);


/// Crocbyte's logo, 250 x 120, one byte of coverage per pixel so it takes each look's text colour.
static CROCBYTE: &[u8] = include_bytes!("../assets/crocbyte.alpha");
/// What Loadtune is for, and common questions. The phone app shows the same file.
static ABOUT: &str = include_str!("../../android/app/src/main/res/raw/about.txt");
/// How tall the About page is, set when it's drawn, so scrolling knows where to stop.
static ABOUT_HEIGHT: AtomicU32 = AtomicU32::new(0);

static ICON: &[u8] = include_bytes!("../assets/icon64.rgba");

/// Sent to the window from other threads.
#[derive(Debug)]
pub enum Wake {
    /// Another copy of Loadtune was started: come to the front.
    Show,
    /// A pairing question appeared or went away.
    Prompt,
}

struct Prompt {
    name: String,
    code: String,
    answer: mpsc::Sender<bool>,
}

static ASKING: Mutex<Option<Prompt>> = Mutex::new(None);
static PROXY: Mutex<Option<EventLoopProxy<Wake>>> = Mutex::new(None);

fn wake(w: Wake) {
    if let Some(p) = PROXY.lock().unwrap().as_ref() {
        let _ = p.send_event(w);
    }
}

/// Shows a phone's pairing code in the window and waits for the user to accept or decline.
/// Called from the network thread; no answer within `timeout` (or no window) counts as no.
pub fn ask_pairing(name: &str, code: &str, timeout: Duration) -> bool {
    let (tx, rx) = mpsc::channel();
    *ASKING.lock().unwrap() = Some(Prompt { name: name.to_string(), code: code.to_string(), answer: tx });
    wake(Wake::Prompt);
    let accepted = rx.recv_timeout(timeout).unwrap_or(false);
    ASKING.lock().unwrap().take();
    wake(Wake::Prompt);
    accepted
}

fn answer_prompt(accept: bool) {
    if let Some(p) = ASKING.lock().unwrap().take() {
        let _ = p.answer.send(accept);
    }
}

const INSTANCE_PORT: u16 = 50507;

/// One receiver at a time: a second copy would fight the first for the phone. Returns the
/// listener that marks this copy as the one running, or `None` if another copy was already
/// running and has been asked to come to the front (so this one should quit). If something
/// else holds the port, carries on without the check.
pub fn single_instance() -> Option<Option<TcpListener>> {
    match TcpListener::bind(("127.0.0.1", INSTANCE_PORT)) {
        Ok(l) => Some(Some(l)),
        Err(_) => {
            let asked = TcpStream::connect_timeout(&([127, 0, 0, 1], INSTANCE_PORT).into(), Duration::from_secs(1))
                .and_then(|mut s| {
                    s.set_read_timeout(Some(Duration::from_secs(1)))?;
                    s.write_all(b"LDTN show\n")?;
                    let mut reply = String::new();
                    BufReader::new(s).read_line(&mut reply)?;
                    Ok(reply.trim() == "ok")
                })
                .unwrap_or(false);
            if asked { None } else { Some(None) }
        }
    }
}

fn serve_instance(listener: TcpListener) {
    for stream in listener.incoming().flatten() {
        let mut line = String::new();
        let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
        let Ok(mut s) = stream.try_clone() else { continue };
        if BufReader::new(stream).read_line(&mut line).is_ok() && line.trim() == "LDTN show" {
            let _ = s.write_all(b"ok\n");
            wake(Wake::Show);
        }
    }
}

/// Runs the window until it's closed. Without a display (e.g. over SSH) it says why and keeps
/// playing, printing the status instead; pairing then isn't possible.
pub fn run(instance: Option<TcpListener>) {
    if let Some(l) = instance {
        thread::spawn(move || serve_instance(l));
    }
    let event_loop = match EventLoop::<Wake>::with_user_event().build() {
        Ok(el) => el,
        Err(e) => return run_without_window(&e.to_string()),
    };
    *PROXY.lock().unwrap() = Some(event_loop.create_proxy());
    let mut app = App::default();
    if let Err(e) = event_loop.run_app(&mut app) {
        eprintln!("The window stopped: {e}");
    }
}

fn run_without_window(why: &str) {
    eprintln!("Can't open a window ({why}); playing without one.");
    let mut shown = String::new();
    loop {
        let s = status_text();
        if s != shown {
            println!("{s}");
            shown = s;
        }
        thread::sleep(Duration::from_millis(500));
    }
}

#[derive(Clone, Copy, PartialEq, Default)]
enum Drag {
    #[default]
    None,
    Needle,
    /// Along a slider.
    Bar(Dial, Area),
    /// The About page: where the drag started, and how far it was scrolled then.
    Page(f32, f32),
}

/// What the window shows.
#[derive(Clone, Copy, PartialEq, Default)]
enum Page {
    #[default]
    Deck,
    Settings,
    About,
}

/// The two things that slide.
#[derive(Clone, Copy, PartialEq)]
enum Dial {
    Volume,
    Cut,
}

impl Dial {
    /// 0..1.
    fn get(self) -> f32 {
        match self {
            Dial::Volume => VOLUME.load(Relaxed) as f32 / 100.0,
            Dial::Cut => CUT.load(Relaxed) as f32 / CUT_MAX_DB,
        }
    }

    fn set(self, v: f32) {
        let v = v.clamp(0.0, 1.0);
        match self {
            Dial::Volume => VOLUME.store((v * 100.0).round() as u32, Relaxed),
            Dial::Cut => CUT.store((v * CUT_MAX_DB).round() as u32, Relaxed),
        }
    }

    fn label(self) -> String {
        match (self, CUT.load(Relaxed)) {
            (Dial::Volume, _) => format!("{}%", VOLUME.load(Relaxed)),
            (Dial::Cut, 0) => "Off".into(),
            (Dial::Cut, db) => format!("{db} dB"),
        }
    }
}

/// The needle moving by itself from where it was let go to the nearest allowed spot.
struct Glide {
    from: (f32, f32),
    to: (f32, f32),
    start: Instant,
}

#[derive(Default)]
struct App {
    window: Option<Rc<Window>>,
    surface: Option<softbuffer::Surface<Rc<Window>, Rc<Window>>>,
    /// Physical pixels.
    cursor: (f32, f32),
    drag: Drag,
    page: Page,
    /// How far down the About page is.
    about_at: f32,

    /// The computer is set to dark (for `Mode::System`).
    system_dark: bool,
    glide: Option<Glide>,
    /// Touchpads scroll in pixels; whole steps of volume come out of this.
    scroll: f32,
    shown_status: String,
    /// The pairing question on screen, if any: name and code.
    shown_prompt: Option<(String, String)>,
    shown_media: Media,
    next_poll: Option<Instant>,
    last_paint: Option<Instant>,
    /// A redraw that came too soon after the last one, put off until the next frame.
    paint_due: Option<Instant>,
}

impl App {
    fn scale(&self) -> f32 {
        self.window.as_ref().map_or(1.0, |w| w.scale_factor() as f32)
    }

    fn redraw(&self) {
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }

    /// The cursor in layout (logical) pixels.
    fn at(&self) -> (f32, f32) {
        let sc = self.scale();
        (self.cursor.0 / sc, self.cursor.1 / sc)
    }

    fn press(&mut self) {
        let (x, y) = self.at();
        if self.shown_prompt.is_some() {
            let (accept, decline) = prompt_buttons(theme::style());
            if accept.contains(x, y) {
                answer_prompt(true);
            } else if decline.contains(x, y) {
                answer_prompt(false);
            }
            return;
        }
        match self.page {
            Page::Settings => return self.press_in_settings(x, y),
            Page::About => {
                if DONE.contains(x, y) {
                    self.page = Page::Settings;
                    self.redraw();
                } else {
                    self.drag = Drag::Page(y, self.about_at);
                }
                return;
            }
            Page::Deck => {}
        }
        let l = Layout::of(theme::style());
        for (button, cmd) in l.media {
            if button.contains(x, y) {
                if CONNECTED.load(Relaxed) {
                    COMMANDS.lock().unwrap().push(cmd);
                }
                return;
            }
        }
        if l.gear.contains(x, y) {
            self.page = Page::Settings;
            self.redraw();
        } else if l.game.contains(x, y) {
            GAME_MODE.store(!GAME_MODE.load(Relaxed), Relaxed);
            settings::save();
            self.redraw();
        } else if let Some((area, dial)) = l.dials.into_iter().flatten().find(|(a, _)| a.contains(x, y)) {
            self.start_dial(dial, area);
        } else if (x - l.centre.0).hypot(y - l.centre.1) <= l.reach + 12.0 && y < l.deck_bottom {
            self.drag = Drag::Needle;
            self.drag_to();
        }
    }

    fn press_in_settings(&mut self, x: f32, y: f32) {
        if DONE.contains(x, y) {
            self.page = Page::Deck;
        } else if SETTINGS_ABOUT.contains(x, y) {
            self.page = Page::About;
            self.about_at = 0.0;
        } else if let Some(i) = segment_at(SETTINGS_STYLE, 2, x, y) {
            theme::set_style([Style::HiFi, Style::Pressing][i]);
        } else if let Some(i) = segment_at(SETTINGS_MODE, 3, x, y) {
            theme::set_mode([Mode::System, Mode::Light, Mode::Dark][i]);
            self.apply_mode();
        } else if SETTINGS_CUT.contains(x, y) {
            self.start_dial(Dial::Cut, SETTINGS_CUT);
            return;
        } else if cfg!(windows) && SETTINGS_KEYS.contains(x, y) {
            HOTKEYS.store(!HOTKEYS.load(Relaxed), Relaxed);
        } else if cfg!(target_os = "linux") && SETTINGS_WIFI.contains(x, y) {
            let on = !KEEP_WIFI.load(Relaxed);
            KEEP_WIFI.store(on, Relaxed);
            // Turning it off counts from the next time the cable is connected.
            if on && USB.load(Relaxed) {
                links::keep_internet_off_phone();
            }
        } else {
            return;
        }
        settings::save();
        self.redraw();
    }

    fn scroll_about(&mut self, to: f32) {
        let most = (ABOUT_HEIGHT.load(Relaxed) as f32 - H).max(0.0);
        self.about_at = to.clamp(0.0, most);
        self.redraw();
    }

    fn start_dial(&mut self, dial: Dial, area: Area) {
        self.drag = Drag::Bar(dial, area);
        self.drag_to();
    }

    /// Tells the OS which title bar to use, and finds out what "system" means right now.
    fn apply_mode(&mut self) {
        let Some(w) = &self.window else { return };
        w.set_theme(match theme::mode() {
            Mode::System => None,
            Mode::Light => Some(Theme::Light),
            Mode::Dark => Some(Theme::Dark),
        });
        if theme::mode() == Mode::System {
            self.system_dark = system_dark(w);
        }
    }

    fn dark(&self) -> bool {
        match theme::mode() {
            Mode::System => self.system_dark,
            m => m == Mode::Dark,
        }
    }

    fn drag_to(&mut self) {
        let (x, y) = self.at();
        match self.drag {
            Drag::None => return,
            Drag::Needle => {
                self.glide = None;
                let l = Layout::of(theme::style());
                let (dx, dy) = ((x - l.centre.0) / l.reach, (y - l.centre.1) / l.reach);
                let d = dx.hypot(dy).min(1.0);
                AZIMUTH.store(dx.atan2(-dy).to_degrees().round() as i32, Relaxed);
                DISTANCE.store((d * 100.0).round() as u32, Relaxed);
                // Placing the music only means something with game mode on.
                GAME_MODE.store(true, Relaxed);
            }
            Drag::Bar(dial, area) => dial.set((x - area.x) / area.w),
            Drag::Page(from, at) => return self.scroll_about(at + from - y),
        }
        self.redraw();
    }

    fn scroll_by(&mut self, steps: f32) {
        if self.page == Page::About {
            return self.scroll_about(self.about_at - steps * 48.0);
        }
        self.scroll += steps;
        let whole = self.scroll.trunc();
        if whole == 0.0 {
            return;
        }
        self.scroll -= whole;
        // Over the footstep slider the wheel moves that; anywhere else it's volume.
        let (x, y) = self.at();
        let cut = if self.page == Page::Settings { SETTINGS_CUT.contains(x, y) } else {
            Layout::of(theme::style()).dials.into_iter().flatten().any(|(a, d)| d == Dial::Cut && a.contains(x, y))
        };
        if cut {
            Dial::Cut.set(Dial::Cut.get() + whole / CUT_MAX_DB);
            settings::save();
            self.redraw();
            return;
        }
        let v = (VOLUME.load(Relaxed) as i32 + whole as i32 * 5).clamp(0, 100);
        VOLUME.store(v as u32, Relaxed);
        settings::save();
        self.redraw();
    }

    /// If the dot was let go somewhere kept free for the game, glides it to the nearest spot
    /// outside; either way the final position is saved.
    fn glide_to_allowed(&mut self) {
        let from = (AZIMUTH.load(Relaxed) as f32, DISTANCE.load(Relaxed) as f32 / 100.0);
        let to = allowed(from.0, from.1);
        if to == from {
            settings::save();
        } else {
            self.glide = Some(Glide { from, to, start: Instant::now() });
        }
    }

    fn step_glide(&mut self) {
        let Some(g) = &self.glide else { return };
        let t = (g.start.elapsed().as_secs_f32() / GLIDE.as_secs_f32()).min(1.0);
        let ease = 1.0 - (1.0 - t).powi(3);
        let az = g.from.0 + (g.to.0 - g.from.0) * ease;
        let d = g.from.1 + (g.to.1 - g.from.1) * ease;
        AZIMUTH.store(az.round() as i32, Relaxed);
        DISTANCE.store((d * 100.0).round() as u32, Relaxed);
        if t >= 1.0 {
            self.glide = None;
            settings::save();
        }
        self.redraw();
    }

    /// Picks up status and pairing changes from the other threads.
    fn poll(&mut self) {
        let status = status_text();
        let prompt = ASKING.lock().unwrap().as_ref().map(|p| (p.name.clone(), p.code.clone()));
        let media = Media {
            connected: CONNECTED.load(Relaxed),
            usb: USB.load(Relaxed),
            phone: PHONE.lock().unwrap().clone(),
            now: NOW_PLAYING.lock().unwrap().clone(),
        };
        if media != self.shown_media {
            self.shown_media = media;
            self.redraw();
        }
        if status != self.shown_status || prompt != self.shown_prompt {
            let new_prompt = prompt.is_some() && self.shown_prompt.is_none();
            self.shown_status = status;
            self.shown_prompt = prompt;
            self.redraw();
            if new_prompt {
                self.show();
                if let Some(w) = &self.window {
                    w.request_user_attention(Some(UserAttentionType::Critical));
                }
            }
        }
    }

    fn show(&self) {
        if let Some(w) = &self.window {
            w.set_minimized(false);
            w.focus_window();
        }
    }

    fn paint(&mut self) {
        let (dark, style) = (self.dark(), theme::style());
        let (page, about_at) = (self.page, self.about_at);
        let (Some(window), Some(surface)) = (&self.window, &mut self.surface) else { return };
        let size = window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else { return };
        if surface.resize(w, h).is_err() {
            return;
        }
        let Ok(mut buffer) = surface.buffer_mut() else { return };
        {
            // SAFETY: a u32 slice viewed as 4x as many bytes; u8 has no alignment requirement.
            let bytes = unsafe { std::slice::from_raw_parts_mut(buffer.as_mut_ptr() as *mut u8, buffer.len() * 4) };
            let Some(pix) = PixmapMut::from_bytes(bytes, size.width, size.height) else { return };
            let mut c = Canvas { pix, sc: window.scale_factor() as f32, style, p: theme::palette(style, dark) };
            draw(&mut c, &self.shown_status, self.shown_prompt.as_ref(), page, about_at, &self.shown_media);
        }
        for p in buffer.iter_mut() {
            *p &= 0x00ff_ffff;
        }
        let _ = buffer.present();
    }
}

impl ApplicationHandler<Wake> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("Loadtune")
            .with_inner_size(LogicalSize::new(W, H))
            .with_resizable(false)
            .with_window_icon(Icon::from_rgba(ICON.to_vec(), 64, 64).ok());
        // Groups the window under its own name in Linux taskbars.
        #[cfg(target_os = "linux")]
        let attrs = winit::platform::x11::WindowAttributesExtX11::with_name(attrs, "loadtune", "Loadtune");
        let window = match event_loop.create_window(attrs) {
            Ok(w) => Rc::new(w),
            Err(e) => {
                eprintln!("Can't open the window: {e}");
                event_loop.exit();
                return;
            }
        };
        let surface = softbuffer::Context::new(window.clone())
            .and_then(|ctx| softbuffer::Surface::new(&ctx, window.clone()));
        match surface {
            Ok(s) => self.surface = Some(s),
            Err(e) => {
                eprintln!("Can't draw in the window: {e}");
                event_loop.exit();
                return;
            }
        }
        self.window = Some(window);
        self.apply_mode();
        self.poll();
        self.redraw();
    }

    fn new_events(&mut self, _: &ActiveEventLoop, cause: StartCause) {
        self.step_glide();
        if self.paint_due.is_some_and(|t| Instant::now() >= t) {
            self.paint_due = None;
            self.redraw();
        }
        // Status changes come from other threads; look twice a second.
        let due = self.next_poll.is_none_or(|t| Instant::now() >= t);
        if due || matches!(cause, StartCause::ResumeTimeReached { .. }) {
            self.next_poll = Some(Instant::now() + Duration::from_millis(500));
            self.poll();
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let gliding = self.glide.as_ref().map(|_| Instant::now() + FRAME);
        let wake = [self.next_poll, self.paint_due, gliding].into_iter().flatten().min();
        if let Some(t) = wake {
            event_loop.set_control_flow(ControlFlow::WaitUntil(t));
        }
    }

    fn user_event(&mut self, _: &ActiveEventLoop, event: Wake) {
        match event {
            Wake::Show => self.show(),
            Wake::Prompt => self.poll(),
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::RedrawRequested => {
                let now = Instant::now();
                match self.last_paint.map(|t| t + FRAME).filter(|&next| next > now) {
                    Some(next) => {
                        self.paint_due.get_or_insert(next);
                    }
                    None => {
                        self.last_paint = Some(now);
                        self.paint();
                    }
                }
            }
            // The computer's light/dark setting may have changed while we were in the background.
            WindowEvent::ThemeChanged(_) | WindowEvent::Focused(true) if theme::mode() == Mode::System => {
                if let Some(w) = &self.window {
                    self.system_dark = system_dark(w);
                }
                self.redraw();
            }
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => self.redraw(),
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = (position.x as f32, position.y as f32);
                self.drag_to();
            }
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => match state {
                ElementState::Pressed => self.press(),
                ElementState::Released => match std::mem::take(&mut self.drag) {
                    Drag::None | Drag::Page(..) => {}
                    Drag::Needle => self.glide_to_allowed(),
                    _ => settings::save(),
                },
            },
            WindowEvent::MouseWheel { delta, .. } => match delta {
                MouseScrollDelta::LineDelta(_, y) => self.scroll_by(y),
                MouseScrollDelta::PixelDelta(p) => self.scroll_by(p.y as f32 / 40.0),
            },
            _ => {}
        }
    }
}

/// Whether the computer is set to dark. Windows and Wayland say so through the window; on X11
/// it's a desktop setting.
fn system_dark(w: &Window) -> bool {
    if let Some(t) = w.theme() {
        return t == Theme::Dark;
    }
    #[cfg(target_os = "linux")]
    if let Ok(out) = std::process::Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "color-scheme"])
        .output()
    {
        if out.status.success() {
            return String::from_utf8_lossy(&out.stdout).contains("dark");
        }
    }
    true
}

/// The connection and what's playing, as shown.
#[derive(Clone, PartialEq, Default)]
struct Media {
    connected: bool,
    usb: bool,
    phone: String,
    now: Option<NowPlaying>,
}

// --- Layout ---------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
struct Area {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl Area {
    fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

/// Where everything is in one of the two looks.
struct Layout {
    /// The record's middle, and how far from it the needle can go.
    centre: (f32, f32),
    reach: f32,
    record: f32,
    /// The record (and dragging the needle) ends here.
    deck_bottom: f32,
    pivot: (f32, f32),
    /// Where the needle rests with game mode off.
    rest: (f32, f32),
    gear: Area,
    game: Area,
    media: [(Area, Command); 3],
    dials: [Option<(Area, Dial)>; 2],
}

impl Layout {
    fn of(style: Style) -> Layout {
        let around = |(x, y): (f32, f32), r: f32| Area { x: x - r, y: y - r, w: 2.0 * r, h: 2.0 * r };
        let media = |at: [Area; 3]| [(at[0], Command::Previous), (at[1], Command::PlayPause), (at[2], Command::Next)];
        match style {
            Style::HiFi => Layout {
                centre: (156.0, 186.0),
                reach: 118.0,
                record: 128.0,
                deck_bottom: 326.0,
                pivot: (304.0, 48.0),
                rest: (308.0, 210.0),
                gear: around((311.0, 339.0), 15.0),
                game: Area { x: 192.0, y: 422.0, w: 128.0, h: 34.0 },
                media: media([20.0, 70.0, 120.0].map(|x| Area { x, y: 422.0, w: 46.0, h: 34.0 })),
                dials: [
                    Some((Area { x: 112.0, y: 464.0, w: 160.0, h: 28.0 }, Dial::Volume)),
                    Some((Area { x: 112.0, y: 492.0, w: 160.0, h: 28.0 }, Dial::Cut)),
                ],
            },
            Style::Pressing => Layout {
                centre: (170.0, 158.0),
                reach: 143.0,
                record: 200.0,
                deck_bottom: 314.0,
                pivot: (318.0, 26.0),
                rest: (327.0, 190.0),
                gear: around((26.0, 26.0), 16.0),
                game: Area { x: 20.0, y: 470.0, w: 184.0, h: 42.0 },
                media: media([around((39.0, 434.0), 19.0), around((87.0, 434.0), 22.0), around((135.0, 434.0), 19.0)]),
                dials: [Some((Area { x: 186.0, y: 426.0, w: 134.0, h: 30.0 }, Dial::Volume)), None],
            },
        }
    }

    /// The label: your head, kept free of music.
    fn label(&self) -> f32 {
        self.reach * MIN_DISTANCE
    }
}

/// Done, on the settings and About pages.
const DONE: Area = Area { x: 250.0, y: 18.0, w: 70.0, h: 32.0 };
const SETTINGS_STYLE: Area = Area { x: MARGIN, y: 90.0, w: INNER, h: 40.0 };
const SETTINGS_MODE: Area = Area { x: MARGIN, y: 142.0, w: INNER, h: 40.0 };
const SETTINGS_CUT: Area = Area { x: MARGIN, y: 230.0, w: INNER, h: 30.0 };
const SETTINGS_KEYS: Area = Area { x: MARGIN, y: 322.0, w: INNER, h: 56.0 };
/// Linux only, in the media keys' place.
const SETTINGS_WIFI: Area = SETTINGS_KEYS;

const SETTINGS_ABOUT: Area = Area { x: 176.0, y: 478.0, w: 144.0, h: 34.0 };

/// Which of `n` equal parts of `a` was clicked.
fn segment_at(a: Area, n: usize, x: f32, y: f32) -> Option<usize> {
    a.contains(x, y).then(|| (((x - a.x) / a.w * n as f32) as usize).min(n - 1))
}

/// The nearest spot the needle may rest: not inside your head. Azimuth in degrees, distance 0..1.
/// (Straight behind is handled by the sound itself, see spatial.rs, so the needle stays put.)
fn allowed(azimuth: f32, distance: f32) -> (f32, f32) {
    (azimuth, distance.max(MIN_DISTANCE))
}

/// Hi-Fi Deck's panel, which holds the record.
const PLINTH: Area = Area { x: 12.0, y: 12.0, w: 316.0, h: 346.0 };

/// The pairing question covers the record.
fn prompt_area(style: Style) -> Area {
    if style == Style::HiFi { PLINTH } else { Area { h: 294.0, ..PLINTH } }
}

/// Accept and Decline.
fn prompt_buttons(style: Style) -> (Area, Area) {
    let a = prompt_area(style);
    let (y, w) = (a.y + a.h - 64.0, (a.w - 52.0) / 2.0);
    (Area { x: a.x + 20.0, y, w, h: 44.0 }, Area { x: a.x + 32.0 + w, y, w, h: 44.0 })
}

// --- Drawing --------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum Align {
    Left,
    Centre,
    Right,
}

/// Draws in layout pixels onto the window's pixels, in one look's colours and lettering.
struct Canvas<'a> {
    pix: PixmapMut<'a>,
    sc: f32,
    style: Style,
    p: &'static Palette,
}

fn paint(c: Rgb, alpha: u8) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(Color::from_rgba8(c.2, c.1, c.0, alpha)); // red and blue swapped, see the top
    p.anti_alias = true;
    p
}

fn polygon(pts: &[(f32, f32)]) -> Option<Path> {
    let mut pb = PathBuilder::new();
    pb.move_to(pts[0].0, pts[0].1);
    for &(x, y) in &pts[1..] {
        pb.line_to(x, y);
    }
    pb.close();
    pb.finish()
}

impl Canvas<'_> {
    fn scaled(&self) -> Transform {
        Transform::from_scale(self.sc, self.sc)
    }

    fn fill_path(&mut self, path: Option<Path>, c: Rgb, alpha: u8) {
        if let Some(path) = path {
            let t = self.scaled();
            self.pix.fill_path(&path, &paint(c, alpha), FillRule::Winding, t, None);
        }
    }

    fn stroke_path(&mut self, path: Option<Path>, c: Rgb, width: f32) {
        if let Some(path) = path {
            let t = self.scaled();
            let stroke = Stroke { width, line_cap: LineCap::Round, ..Stroke::default() };
            self.pix.stroke_path(&path, &paint(c, 255), &stroke, t, None);
        }
    }

    /// A rectangle with rounded corners.
    fn fill(&mut self, a: Area, r: f32, c: Rgb) {
        self.fill_path(rounded(a, r), c, 255);
    }

    fn outline(&mut self, a: Area, r: f32, c: Rgb) {
        self.stroke_path(rounded(a, r), c, 1.0);
    }

    fn circle(&mut self, (x, y): (f32, f32), r: f32, c: Rgb) {
        self.fill_path(PathBuilder::from_circle(x, y, r), c, 255);
    }

    fn ring(&mut self, (x, y): (f32, f32), r: f32, c: Rgb, width: f32) {
        self.stroke_path(PathBuilder::from_circle(x, y, r), c, width);
    }

    fn line(&mut self, from: (f32, f32), to: (f32, f32), c: Rgb, width: f32) {
        let mut pb = PathBuilder::new();
        pb.move_to(from.0, from.1);
        pb.line_to(to.0, to.1);
        self.stroke_path(pb.finish(), c, width);
    }

    /// Crocbyte's logo, `w` wide, in the text colour.
    fn logo(&mut self, x: f32, y: f32, w: f32) {
        const SIZE: (usize, usize) = (250, 120);
        let (sc, c) = (self.sc, self.p.text);
        let step = SIZE.0 as f32 / (w * sc);
        let (pw, ph) = (self.pix.width() as i32, self.pix.height() as i32);
        let data = self.pix.data_mut();
        for py in 0..(SIZE.1 as f32 / step) as i32 {
            for px in 0..(w * sc) as i32 {
                let (dx, dy) = ((x * sc) as i32 + px, (y * sc) as i32 + py);
                if dx < 0 || dy < 0 || dx >= pw || dy >= ph {
                    continue;
                }
                // The average of the logo's pixels that this one covers.
                let span = |v: i32, max: usize| {
                    let from = ((v as f32 * step) as usize).min(max - 1);
                    from..(((v + 1) as f32 * step).ceil() as usize).clamp(from + 1, max)
                };
                let (rows, cols) = (span(py, SIZE.1), span(px, SIZE.0));
                let n = rows.len() * cols.len();
                let sum: usize = rows.map(|r| cols.clone().map(|q| CROCBYTE[r * SIZE.0 + q] as usize).sum::<usize>()).sum();
                let cov = sum as f32 / (n * 255) as f32;
                let i = (dy * pw + dx) as usize * 4;
                for (k, v) in [c.2, c.1, c.0].into_iter().enumerate() {
                    let d = data[i + k] as f32;
                    data[i + k] = (d + (v as f32 - d) * cov).round() as u8;
                }
            }
        }
    }

    fn width(&self, s: &str, size: f32, face: Face) -> f32 {
        text::layout(s, size * self.sc, self.style, face).width / self.sc
    }

    /// One line of text in `a`, vertically centred, cut short with "…" if it doesn't fit.
    /// `size` is the em size in layout pixels.
    fn text(&mut self, s: &str, a: Area, size: f32, face: Face, c: Rgb, align: Align) {
        let sc = self.sc;
        let line = text::layout_within(s, size * sc, self.style, face, a.w * sc);
        let spare = a.w * sc - line.width;
        let left = a.x * sc + match align {
            Align::Left => 0.0,
            Align::Centre => spare / 2.0,
            Align::Right => spare,
        };
        let (pw, ph) = (self.pix.width() as i32, self.pix.height() as i32);
        let data = self.pix.data_mut();
        line.draw(left, line.baseline(a.y * sc, a.h * sc).round(), |x, y, cov| {
            if x < 0 || y < 0 || x >= pw || y >= ph {
                return;
            }
            let i = (y * pw + x) as usize * 4;
            // Red and blue swapped, as everywhere here; the background is always opaque.
            for (k, v) in [c.2, c.1, c.0].into_iter().enumerate() {
                let d = data[i + k] as f32;
                data[i + k] = (d + (v as f32 - d) * cov).round() as u8;
            }
        });
    }

    /// Up to `count` lines of text, `step` apart. Returns where the next line would go.
    fn paragraph(&mut self, s: &str, a: Area, size: f32, face: Face, c: Rgb, align: Align, count: usize) -> f32 {
        let lines = text::wrap(s, size * self.sc, self.style, face, a.w * self.sc, count);
        let mut y = a.y;
        for l in lines {
            self.text(&l, Area { y, ..a }, size, face, c, align);
            y += a.h;
        }
        y
    }

    /// A paragraph with both edges straight. Returns where the next line would go.
    fn justified(&mut self, s: &str, a: Area, size: f32, face: Face, c: Rgb) -> f32 {
        let words: Vec<(&str, f32)> = s.split_whitespace().map(|w| (w, self.width(w, size, face))).collect();
        let widths: Vec<f32> = words.iter().map(|w| w.1).collect();
        let space = self.width(" ", size, face);
        let (mut y, mut from) = (a.y, 0);
        for to in text::even_breaks(&widths, space, a.w) {
            let line = &words[from..to];
            let gap = if to == words.len() || line.len() < 2 {
                space
            } else {
                (a.w - line.iter().map(|w| w.1).sum::<f32>()) / (line.len() - 1) as f32
            };
            let mut x = a.x;
            for &(word, w) in line {
                self.text(word, Area { x, y, w: w + 1.0, h: a.h }, size, face, c, Align::Left);
                x += w + gap;
            }
            y += a.h;
            from = to;
        }
        y
    }

    /// How round this look's buttons are.
    fn corner(&self, h: f32) -> f32 {
        if self.style == Style::HiFi { 4.0 } else { h / 2.0 }
    }

    fn switch(&mut self, x: f32, y: f32, on: bool) {
        let p = self.p;
        self.fill(Area { x, y, w: 42.0, h: 24.0 }, 12.0, if on { p.accent } else { p.line });
        self.circle((if on { x + 30.0 } else { x + 12.0 }, y + 12.0), 9.0, if on { p.on_accent } else { p.panel });
    }

    /// A slider across `a`, with room for its handle at both ends.
    fn slider(&mut self, a: Area, v: f32) {
        let (p, y) = (self.p, a.y + a.h / 2.0);
        self.fill(Area { y: y - 3.0, h: 6.0, ..a }, 3.0, p.line);
        self.fill(Area { y: y - 3.0, h: 6.0, w: (a.w * v).max(6.0), ..a }, 3.0, p.accent);
        let x = a.x + (a.w * v).clamp(9.0, a.w - 9.0);
        if self.style == Style::HiFi {
            // A mixer's fader.
            self.fill(Area { x: x - 7.0, y: y - 10.0, w: 14.0, h: 20.0 }, 3.0, p.text);
            self.line((x, y - 5.0), (x, y + 5.0), p.accent, 2.0);
        } else {
            self.circle((x, y), 9.0, p.text);
        }
    }

    /// One choice out of a few, side by side.
    fn segments(&mut self, a: Area, names: &[&str], chosen: usize) {
        let p = self.p;
        self.fill(a, self.corner(a.h), p.panel);
        let w = a.w / names.len() as f32;
        for (i, name) in names.iter().enumerate() {
            let part = Area { x: a.x + w * i as f32 + 3.0, y: a.y + 3.0, w: w - 6.0, h: a.h - 6.0 };
            if i == chosen {
                self.fill(part, self.corner(part.h), p.accent);
            }
            self.text(name, part, 14.0, Face::Bold, if i == chosen { p.on_accent } else { p.text }, Align::Centre);
        }
    }

    fn button(&mut self, a: Area, name: &str, filled: bool) {
        let p = self.p;
        self.fill(a, self.corner(a.h), if filled { p.accent } else { p.line });
        self.text(name, a, 15.0, Face::Bold, if filled { p.on_accent } else { p.text }, Align::Centre);
    }
}

fn rounded(a: Area, r: f32) -> Option<Path> {
    let r = r.min(a.w / 2.0).min(a.h / 2.0);
    if r <= 0.0 {
        return Rect::from_xywh(a.x, a.y, a.w, a.h).map(PathBuilder::from_rect);
    }
    let (x0, y0, x1, y1) = (a.x, a.y, a.x + a.w, a.y + a.h);
    let k = r * 0.4477; // How far a circle's control points are from the corner.
    let mut pb = PathBuilder::new();
    pb.move_to(x0 + r, y0);
    pb.line_to(x1 - r, y0);
    pb.cubic_to(x1 - k, y0, x1, y0 + k, x1, y0 + r);
    pb.line_to(x1, y1 - r);
    pb.cubic_to(x1, y1 - k, x1 - k, y1, x1 - r, y1);
    pb.line_to(x0 + r, y1);
    pb.cubic_to(x0 + k, y1, x0, y1 - k, x0, y1 - r);
    pb.line_to(x0, y0 + r);
    pb.cubic_to(x0, y0 + k, x0 + k, y0, x0 + r, y0);
    pb.close();
    pb.finish()
}

fn draw(c: &mut Canvas, status: &str, prompt: Option<&(String, String)>, page: Page, about_at: f32, media: &Media) {
    let bg = c.p.bg;
    c.pix.fill(Color::from_rgba8(bg.2, bg.1, bg.0, 255));
    match page {
        _ if prompt.is_some() => {}
        Page::Settings => return draw_settings(c, status, media),
        Page::About => return draw_about(c, about_at),
        Page::Deck => {}
    }
    let l = Layout::of(c.style);
    let p = c.p;
    let (state, _) = status.split_once('\n').unwrap_or((status, ""));
    if c.style == Style::HiFi {
        c.fill(PLINTH, 8.0, p.panel);
        c.outline(PLINTH, 8.0, p.line);
        c.circle(l.centre, l.record + 8.0, p.line);
    }
    if prompt.is_none() {
        draw_deck(c, &l);
    }
    match c.style {
        Style::HiFi => draw_hifi(c, &l, state, media, prompt.is_some()),
        Style::Pressing => draw_pressing(c, &l, state, media, prompt.is_some()),
    }
    if let Some((name, code)) = prompt {
        draw_prompt(c, name, code);
    }
}

/// The record, your head on its label, and the arm with the needle where the music is.
fn draw_deck(c: &mut Canvas, l: &Layout) {
    let p = c.p;
    let game = GAME_MODE.load(Relaxed);
    let (cx, cy) = l.centre;
    c.circle(l.centre, l.record, p.record);
    let label = l.label();
    for i in 1..=8 {
        c.ring(l.centre, label + (l.record - label) * i as f32 / 8.6, p.groove, 1.2);
    }

    let az = (AZIMUTH.load(Relaxed) as f32).to_radians();
    let dist = DISTANCE.load(Relaxed) as f32 / 100.0;
    let needle = if game { (cx + az.sin() * dist * l.reach, cy - az.cos() * dist * l.reach) } else { l.rest };
    let d = (cx - needle.0).hypot(cy - needle.1);
    if game && d > label {
        // The slice the music comes from, opening towards your head.
        let half = (CONE.load(Relaxed) as f32 / 2.0).to_radians().tan() * d;
        let half = half.max(label * 0.4);
        let (ux, uy) = ((cx - needle.0) / d, (cy - needle.1) / d);
        c.fill_path(polygon(&[needle, (cx - uy * half, cy + ux * half), (cx + uy * half, cy - ux * half)]), p.accent, 90);
    }
    c.circle(l.centre, label, p.label);
    draw_head(c, l.centre, label / 22.0);

    let front = Area { x: cx - 40.0, y: if c.style == Style::HiFi { 33.0 } else { 6.0 }, w: 80.0, h: 18.0 };
    c.text("Front", front, 13.0, Face::Bold, if c.style == Style::HiFi { p.dim } else { p.on_record }, Align::Centre);

    draw_arm(c, l, needle, label);
    c.circle(needle, 11.5, p.text);
    c.circle(needle, 9.0, if game { p.accent } else { p.dim });
}

/// The arm from its pivot to the needle. Where a straight one would cross your head it bends
/// around it, like a real S-shaped arm.
fn draw_arm(c: &mut Canvas, l: &Layout, needle: (f32, f32), label: f32) {
    let p = c.p;
    let (px, py) = l.pivot;
    let (dx, dy) = (needle.0 - px, needle.1 - py);
    let len = dx.hypot(dy).max(1.0);
    // Where along the arm it comes closest to the middle of the record, and how close.
    let t = (((l.centre.0 - px) * dx + (l.centre.1 - py) * dy) / (len * len)).clamp(0.0, 1.0);
    let side = ((l.centre.0 - px) * dy - (l.centre.1 - py) * dx) / len;
    let clear = label + 12.0;
    let mut pb = PathBuilder::new();
    pb.move_to(px, py);
    if t > 0.0 && t < 1.0 && side.abs() < clear {
        // Pushed away from the middle, on the side it already passes.
        let away = if side >= 0.0 { -1.0 } else { 1.0 };
        let push = (clear - side.abs()) * away / (2.0 * t * (1.0 - t)).max(0.32);
        let (nx, ny) = (dy / len, -dx / len);
        pb.quad_to(px + dx * 0.5 + nx * push, py + dy * 0.5 + ny * push, needle.0, needle.1);
    } else {
        pb.line_to(needle.0, needle.1);
    }
    c.stroke_path(pb.finish(), p.arm, 5.0);
    c.circle(l.pivot, 13.0, p.arm);
    c.circle(l.pivot, 5.0, p.bg);
}

/// Your head from above, facing up.
fn draw_head(c: &mut Canvas, (x, y): (f32, f32), s: f32) {
    let col = c.p.head;
    let oval = Rect::from_xywh(x - 10.0 * s, y - 12.0 * s, 20.0 * s, 24.0 * s).and_then(PathBuilder::from_oval);
    c.fill_path(oval, col, 255);
    let mut nose = PathBuilder::new();
    nose.move_to(x - 3.5 * s, y - 10.0 * s);
    nose.quad_to(x - 1.5 * s, y - 15.0 * s, x, y - 15.0 * s);
    nose.quad_to(x + 1.5 * s, y - 15.0 * s, x + 3.5 * s, y - 10.0 * s);
    nose.close();
    c.fill_path(nose.finish(), col, 255);
    for ex in [-13.0, 9.0] {
        c.fill(Area { x: x + ex * s, y: y - 4.0 * s, w: 4.0 * s, h: 8.0 * s }, 2.0 * s, col);
    }
}

/// The heading and the line under it: the song, or what's missing.
fn headline(state: &str, m: &Media) -> (String, String) {
    if !m.connected {
        return ("Waiting for your phone".into(), state.into());
    }
    match &m.now {
        Some(n) if matches!(n.state, PlayState::Playing | PlayState::Paused) => (n.title.clone(), n.artist.clone()),
        Some(n) if n.state == PlayState::Nothing => ("Nothing playing".into(), "Start some music on your phone".into()),
        _ => ("Playing from your phone".into(), "Song titles: turn on in the phone app".into()),
    }
}

fn link_name(m: &Media) -> &'static str {
    match (m.connected, m.usb) {
        (false, _) => "Not connected",
        (true, true) => "USB",
        (true, false) => "Wi-Fi",
    }
}

fn draw_hifi(c: &mut Canvas, l: &Layout, state: &str, m: &Media, prompt: bool) {
    let p = c.p;
    if !prompt {
        c.text("loadtune", Area { x: 24.0, y: 20.0, w: 100.0, h: 24.0 }, 19.0, Face::Display, p.text, Align::Left);
        c.circle((28.0, 340.0), 4.0, if m.connected { p.accent } else { p.dim });
        let link = Area { x: 38.0, y: 331.0, w: 100.0, h: 18.0 };
        c.text(link_name(m), link, 13.0, Face::Bold, p.dim, Align::Left);
        if m.connected {
            c.text(&m.phone, Area { x: 130.0, w: 160.0, ..link }, 13.0, Face::Body, p.dim, Align::Right);
        }
        draw_gear(c, l.gear, p.dim, p.panel);
    }
    let (title, sub) = headline(state, m);
    let line = Area { x: MARGIN, y: 365.0, w: INNER, h: 22.0 };
    c.text(&title, line, 15.5, Face::Display, p.text, Align::Centre);
    c.paragraph(&sub, Area { y: 387.0, h: 15.0, ..line }, 13.0, Face::Body, p.dim, Align::Centre, 2);

    for (b, cmd) in l.media {
        let main = matches!(cmd, Command::PlayPause) && m.connected;
        c.fill(b, 4.0, if main { p.accent } else { p.panel });
        c.outline(b, 4.0, p.line);
        draw_symbol(c, b, cmd, m, main);
    }
    for (bar, dial) in l.dials.into_iter().flatten() {
        let name = if dial == Dial::Volume { "Volume" } else { "Footstep cut" };
        c.text(name, Area { x: MARGIN, w: 88.0, ..bar }, 13.0, Face::Bold, p.text, Align::Left);
        c.slider(bar, dial.get());
        c.text(&dial.label(), Area { x: bar.x + bar.w + 4.0, w: W - MARGIN - bar.x - bar.w - 4.0, ..bar }, 13.0, Face::Body, p.dim, Align::Right);
    }
    c.text("Game mode", Area { w: 80.0, ..l.game }, 13.0, Face::Bold, p.text, Align::Left);
    c.switch(278.0, l.game.y + 5.0, GAME_MODE.load(Relaxed));
}

fn draw_pressing(c: &mut Canvas, l: &Layout, state: &str, m: &Media, prompt: bool) {
    let p = c.p;
    c.fill(Area { x: 0.0, y: l.deck_bottom, w: W, h: H - l.deck_bottom }, 0.0, p.bg);
    if !prompt {
        c.circle((l.gear.x + l.gear.w / 2.0, l.gear.y + l.gear.h / 2.0), l.gear.w / 2.0, p.panel);
        draw_gear(c, l.gear, p.text, p.panel);
    }

    let (title, sub) = headline(state, m);
    let area = Area { x: MARGIN, y: 322.0, w: INNER, h: 25.0 };
    // One line leaves room to breathe; a long title gets two.
    let one = c.width(&title, 22.0, Face::Display) <= INNER;
    let area = if one { Area { y: 328.0, ..area } } else { area };
    let next = c.paragraph(&title, area, 22.0, Face::Display, p.text, Align::Left, 2);
    c.paragraph(&sub, Area { y: next + 3.0, h: 17.0, ..area }, 14.0, Face::Body, p.dim, Align::Left, if one { 2 } else { 1 });

    for (b, cmd) in l.media {
        let main = matches!(cmd, Command::PlayPause) && m.connected;
        c.circle((b.x + b.w / 2.0, b.y + b.h / 2.0), b.w / 2.0, if main { p.accent } else { p.panel });
        draw_symbol(c, b, cmd, m, main);
    }
    if let Some((bar, dial)) = l.dials[0] {
        let label = Area { y: bar.y - 16.0, h: 18.0, ..bar };
        c.text("Volume", label, 13.0, Face::Bold, p.text, Align::Left);
        c.text(&dial.label(), label, 13.0, Face::Body, p.dim, Align::Right);
        c.slider(bar, dial.get());
    }
    c.fill(l.game, 21.0, p.panel);
    c.text("Game mode", Area { x: 38.0, w: 100.0, ..l.game }, 14.0, Face::Bold, p.text, Align::Left);
    c.switch(152.0, l.game.y + 9.0, GAME_MODE.load(Relaxed));
    let link = Area { x: 212.0, w: 108.0, ..l.game };
    c.fill(link, 21.0, p.panel);
    let name = if m.connected { link_name(m) } else { "No phone" };
    let w = c.width(name, 14.0, Face::Bold) + 14.0;
    let x = link.x + (link.w - w) / 2.0;
    c.circle((x + 4.0, link.y + link.h / 2.0), 4.0, if m.connected { p.accent } else { p.dim });
    c.text(name, Area { x: x + 14.0, w: w - 13.0, ..link }, 14.0, Face::Bold, p.text, Align::Left);
}

/// Previous, play or pause, and next, drawn as shapes.
fn draw_symbol(c: &mut Canvas, b: Area, cmd: Command, m: &Media, on_accent: bool) {
    let colour = if on_accent { c.p.on_accent } else if m.connected { c.p.text } else { c.p.dim };
    let playing = m.now.as_ref().is_some_and(|n| n.state == PlayState::Playing);
    let (x, y) = (b.x + b.w / 2.0, b.y + b.h / 2.0);
    let bar = |x: f32, w: f32| Area { x, y: y - 7.0, w, h: 14.0 };
    match cmd {
        Command::Previous => {
            c.fill(bar(x - 7.0, 3.0), 0.0, colour);
            c.fill_path(polygon(&[(x + 7.0, y - 7.0), (x + 7.0, y + 7.0), (x - 4.0, y)]), colour, 255);
        }
        Command::Next => {
            c.fill_path(polygon(&[(x - 7.0, y - 7.0), (x - 7.0, y + 7.0), (x + 4.0, y)]), colour, 255);
            c.fill(bar(x + 4.0, 3.0), 0.0, colour);
        }
        Command::PlayPause if playing => {
            c.fill(bar(x - 6.0, 4.0), 0.0, colour);
            c.fill(bar(x + 2.0, 4.0), 0.0, colour);
        }
        Command::PlayPause => {
            c.fill_path(polygon(&[(x - 5.0, y - 8.0), (x - 5.0, y + 8.0), (x + 8.0, y)]), colour, 255);
        }
    }
}

/// The settings button: two sliders, as on a mixer.
fn draw_gear(c: &mut Canvas, a: Area, colour: Rgb, hole: Rgb) {
    let (x, y) = (a.x + a.w / 2.0, a.y + a.h / 2.0);
    for (dy, knob) in [(-4.0, 3.0), (4.0, -3.0)] {
        c.line((x - 7.0, y + dy), (x + 7.0, y + dy), colour, 2.0);
        c.circle((x + knob, y + dy), 3.6, colour);
        c.circle((x + knob, y + dy), 1.6, hole);
    }
}

/// A phone is asking to pair: its code, and the user's answer.
fn draw_prompt(c: &mut Canvas, name: &str, code: &str) {
    let p = c.p;
    let area = prompt_area(c.style);
    c.fill(area, if c.style == Style::HiFi { 8.0 } else { 22.0 }, p.panel);
    let inner = Area { x: area.x + 18.0, w: area.w - 36.0, ..area };
    c.paragraph(&format!("Pair with {name}?"), Area { y: 40.0, h: 28.0, ..inner }, 20.0, Face::Display, p.text, Align::Centre, 2);
    c.text("Accept only if the phone shows", Area { y: 112.0, h: 20.0, ..inner }, 15.0, Face::Body, p.dim, Align::Centre);
    c.text("the same code", Area { y: 132.0, h: 20.0, ..inner }, 15.0, Face::Body, p.dim, Align::Centre);
    c.text(code, Area { y: 176.0, h: 60.0, ..inner }, 48.0, Face::Bold, p.accent, Align::Centre);
    let (accept, decline) = prompt_buttons(c.style);
    c.button(accept, "Accept", true);
    c.button(decline, "Decline", false);
}

fn draw_settings(c: &mut Canvas, status: &str, m: &Media) {
    let p = c.p;
    let row = |y: f32| Area { x: MARGIN, y, w: INNER, h: 20.0 };
    c.text("Settings", Area { y: 18.0, h: 32.0, w: 220.0, ..row(0.0) }, 23.0, Face::Display, p.text, Align::Left);
    c.button(DONE, "Done", true);

    c.text("Look", row(66.0), 14.0, Face::Bold, p.text, Align::Left);
    c.segments(SETTINGS_STYLE, &["Hi-Fi Deck", "Coloured Pressing"], theme::style() as usize);
    c.segments(SETTINGS_MODE, &["System", "Light", "Dark"], theme::mode() as usize);

    c.text("Footstep cut", row(206.0), 14.0, Face::Bold, p.text, Align::Left);
    c.text(&Dial::Cut.label(), row(206.0), 14.0, Face::Body, p.dim, Align::Right);
    c.slider(SETTINGS_CUT, Dial::Cut.get());
    let about = if GAME_MODE.load(Relaxed) {
        "Softens the part of the music that hides footsteps. Raise it if you still miss them, lower it if the music sounds thin."
    } else {
        "Softens the part of the music that hides footsteps. Works while game mode is on."
    };
    c.paragraph(about, Area { y: 264.0, h: 16.0, ..row(0.0) }, 13.0, Face::Body, p.dim, Align::Left, 3);

    let mut y = 336.0;
    if cfg!(windows) {
        c.text("Media keys", Area { y: SETTINGS_KEYS.y, ..row(0.0) }, 14.0, Face::Bold, p.text, Align::Left);
        let keys = Area { y: SETTINGS_KEYS.y + 20.0, h: 16.0, w: INNER - 56.0, ..row(0.0) };
        c.paragraph("Your keyboard's media keys, or Ctrl+Alt with Home, Page Up or Page Down", keys, 13.0, Face::Body, p.dim, Align::Left, 2);
        c.switch(MARGIN + INNER - 42.0, SETTINGS_KEYS.y + 14.0, HOTKEYS.load(Relaxed));
        y = 390.0;
    }
    if cfg!(target_os = "linux") {
        c.text("Use Wi-Fi for internet", Area { y: SETTINGS_WIFI.y, ..row(0.0) }, 14.0, Face::Bold, p.text, Align::Left);
        let what = Area { y: SETTINGS_WIFI.y + 20.0, h: 16.0, w: INNER - 56.0, ..row(0.0) };
        c.paragraph("With a USB cable, this PC won't use your phone's internet", what, 13.0, Face::Body, p.dim, Align::Left, 2);
        c.switch(MARGIN + INNER - 42.0, SETTINGS_WIFI.y + 14.0, KEEP_WIFI.load(Relaxed));
        y = 390.0;
    }
    let tip = "Drag the needle to place the music around you. Scroll anywhere to change the volume.";
    c.paragraph(tip, Area { y, h: 16.0, ..row(0.0) }, 13.0, Face::Body, p.dim, Align::Left, 2);

    let (_, output) = status.split_once('\n').unwrap_or((status, ""));
    let small = |y: f32| Area { h: 18.0, ..row(y) };
    c.text(output, small(436.0), 13.0, Face::Body, p.dim, Align::Left);
    let phone = if m.connected { format!("Phone: {} over {}", m.phone, link_name(m)) } else { "Phone: not connected".into() };
    c.text(&phone, small(454.0), 13.0, Face::Body, p.dim, Align::Left);
    c.logo(MARGIN, 474.0, 88.0);
    c.button(SETTINGS_ABOUT, "About and FAQ", false);
}

/// What Loadtune is for and common questions, scrolled down by `at`.
fn draw_about(c: &mut Canvas, at: f32) {
    let p = c.p;
    let row = |y: f32, h: f32| Area { x: MARGIN, y, w: INNER - 6.0, h };
    let mut parts = ABOUT.trim().split("\n# ");
    let mut y = 66.0 - at;
    let intro = parts.next().unwrap_or("").trim();
    y = c.justified(intro, row(y, 19.0), 14.5, Face::Body, p.text) + 14.0;
    for part in parts {
        let (question, answer) = part.split_once('\n').unwrap_or((part, ""));
        y = c.paragraph(question, row(y, 20.0), 15.0, Face::Bold, p.text, Align::Left, 3) + 2.0;
        y = c.justified(answer.trim(), row(y, 18.0), 13.5, Face::Body, p.dim) + 14.0;
    }
    c.logo(MARGIN, y + 6.0, 125.0);
    let made = concat!("Loadtune ", env!("CARGO_PKG_VERSION"), ", © 2026 Crocbyte, GPL-3.0");
    c.text(made, row(y + 74.0, 18.0), 13.0, Face::Body, p.dim, Align::Left);
    let height = y + at + 74.0 + 18.0 + 20.0;
    ABOUT_HEIGHT.store(height.ceil() as u32, Relaxed);

    // The heading stays put while the page moves under it.
    c.fill(Area { x: 0.0, y: 0.0, w: W, h: 60.0 }, 0.0, p.bg);
    c.text("About", Area { w: 220.0, ..row(18.0, 32.0) }, 23.0, Face::Display, p.text, Align::Left);
    c.button(DONE, "Done", true);
    let track = H - 72.0;
    let (len, room) = (track * (H / height).min(1.0), (height - H).max(1.0));
    c.fill(Area { x: W - 9.0, y: 64.0 + (track - len) * at / room, w: 4.0, h: len }, 2.0, p.line);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairing_can_be_answered_in_both_looks() {
        for style in [Style::HiFi, Style::Pressing] {
            let a = prompt_area(style);
            let l = Layout::of(style);
            for b in [prompt_buttons(style).0, prompt_buttons(style).1] {
                assert!(a.contains(b.x, b.y) && a.contains(b.x + b.w, b.y + b.h));
                assert!(l.media.iter().all(|(m, _)| m.y > b.y + b.h));
            }
        }
    }

    /// Renders each view to `<dir>/<name>.ppm` for checking by eye without a display:
    /// `LOADTUNE_RENDER=<dir> cargo test render_views -- --ignored`.
    #[test]
    #[ignore]
    fn render_views() {
        let dir = std::env::var("LOADTUNE_RENDER").expect("set LOADTUNE_RENDER to a folder");
        let sc: f32 = std::env::var("LOADTUNE_SCALE").ok().and_then(|s| s.parse().ok()).unwrap_or(1.0);
        let prompt = ("My phone".to_string(), "843 967".to_string());
        let song = |title: &str, artist: &str, state| Media {
            connected: true,
            usb: true,
            phone: "My phone".into(),
            now: Some(NowPlaying { state, title: title.into(), artist: artist.into() }),
        };
        let playing = |t: &str, a: &str| song(t, a, PlayState::Playing);
        let waiting = "Found a phone that isn't paired with this PC: tap Pair a new PC in its app\nOutput: default";
        let on = "Playing from My phone\nOutput: Headphones (USB Audio)";
        let short = playing("Harbour Lights", "Sample Artist");
        let views: Vec<(&str, &str, Option<&(String, String)>, Page, Media, i32, u32, bool)> = vec![
            ("1-song", on, None, Page::Deck, short.clone(), 40, 70, true),
            ("2-behind", on, None, Page::Deck, playing("Dancing Through the Midnight Rain (Extended Live Version)", "Sample Artist"), -140, 80, true),
            ("3-left", on, None, Page::Deck, playing("夜の海を歩く", "サンプル"), -90, 95, true),
            ("4-other", on, None, Page::Deck, playing("रात की बारिश में", "أغنية المساء"), 180, 60, true),
            ("5-off", on, None, Page::Deck, song("Žvaigždės ir Йти вперёд", "Ąžuolas", PlayState::Paused), 40, 70, false),
            ("6-waiting", waiting, None, Page::Deck, Media::default(), 40, 70, true),
            ("7-pair", on, Some(&prompt), Page::Deck, Media::default(), 40, 70, true),
            ("8-settings", on, None, Page::Settings, short, 40, 70, true),
            ("9-about", on, None, Page::About, Media::default(), 40, 70, true),
            ("9-about-down", on, None, Page::About, Media::default(), 41, 70, true),
        ];
        for style in [Style::HiFi, Style::Pressing] {
            for dark in [false, true] {
                theme::set_style(style);
                theme::set_mode(if dark { Mode::Dark } else { Mode::Light });
                for (name, status, prompt, page, media, az, dist, game) in &views {
                    AZIMUTH.store(*az, Relaxed);
                    DISTANCE.store(*dist, Relaxed);
                    GAME_MODE.store(*game, Relaxed);
                    let (w, h) = ((W * sc) as u32, (H * sc) as u32);
                    let mut bytes = vec![0u8; (w * h * 4) as usize];
                    let pix = PixmapMut::from_bytes(&mut bytes, w, h).unwrap();
                    let p = theme::palette(style, dark);
                    draw(&mut Canvas { pix, sc, style, p }, status, *prompt, *page, if *az == 41 { 400.0 } else { 0.0 }, media);
                    // Back from the swapped layout to plain RGB.
                    let mut ppm = format!("P6 {w} {h} 255\n").into_bytes();
                    for px in bytes.chunks(4) {
                        ppm.extend_from_slice(&[px[2], px[1], px[0]]);
                    }
                    let shade = if dark { "dark" } else { "light" };
                    std::fs::write(format!("{dir}/{}-{shade}-{name}.ppm", style.key()), ppm).unwrap();
                }
            }
        }
    }
}
