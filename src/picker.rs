//! Sprachauswahl beim ersten Start: zwei Flaggen nebeneinander, dazu ein Autostart-Häkchen.
//!
//! Gezeichnet wird mit einem kleinen eigenen Software-Renderer (kantengeglättete Formen,
//! Text über ab_glyph mit den Systemschriften). Das hält die exe klein und
//! braucht kein GUI-Framework.

use crate::i18n::Lang;
use crate::icon::{self, Look};
use ab_glyph::{Font, FontVec, PxScale, ScaleFont};
use std::num::NonZeroU32;
use std::rc::Rc;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{ElementState, KeyEvent, MouseButton, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::{Key, NamedKey};
use winit::window::{Theme, Window, WindowId};

/// Logische Fenstergröße (vor DPI-Skalierung).
pub const WIDTH: f32 = 560.0;
pub const HEIGHT: f32 = 380.0;

const CARD_W: f32 = 210.0;
const CARD_H: f32 = 160.0;
const CARD_GAP: f32 = 36.0;
const CARD_Y: f32 = 108.0;
const FLAG_W: f32 = 126.0;
const FLAG_H: f32 = 76.0;
const CHECK_Y: f32 = 304.0;

type Rgb = [f32; 3];

const fn rgb(hex: u32) -> Rgb {
    [
        ((hex >> 16) & 0xFF) as f32 / 255.0,
        ((hex >> 8) & 0xFF) as f32 / 255.0,
        (hex & 0xFF) as f32 / 255.0,
    ]
}

const BG: Rgb = rgb(0x0F1115);
const CARD: Rgb = rgb(0x181C22);
const CARD_HOVER: Rgb = rgb(0x1E242B);
const BORDER: Rgb = rgb(0x2A3038);
const ACCENT: Rgb = rgb(0x00F5A0);
const TEXT: Rgb = rgb(0xF2F5F8);
const MUTED: Rgb = rgb(0x9AA6B4);
const DIM: Rgb = rgb(0x66717F);

// Offizielle Flaggenfarben
const DE_BLACK: Rgb = rgb(0x000000);
const DE_RED: Rgb = rgb(0xDD0000);
const DE_GOLD: Rgb = rgb(0xFFCE00);
const UK_BLUE: Rgb = rgb(0x012169);
const UK_RED: Rgb = rgb(0xC8102E);
const WHITE: Rgb = rgb(0xFFFFFF);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Lang(Lang),
    Autostart,
}

/// Zustand, der die Darstellung bestimmt.
#[derive(Clone, Copy, Debug)]
pub struct View {
    pub hover: Option<Hit>,
    pub focus: Lang,
    pub autostart: bool,
}

pub struct Fonts {
    regular: Option<FontVec>,
    bold: Option<FontVec>,
}

impl Fonts {
    /// Lädt die erste vorhandene Schrift je Schnitt. Fehlt alles, wird ohne Text gezeichnet.
    pub fn load(regular: &[&str], bold: &[&str]) -> Fonts {
        fn first(paths: &[&str]) -> Option<FontVec> {
            paths
                .iter()
                .filter_map(|p| std::fs::read(p).ok())
                .find_map(|bytes| FontVec::try_from_vec(bytes).ok())
        }
        let regular = first(regular);
        let bold = first(bold);
        Fonts { regular, bold }
    }

    pub fn system() -> Fonts {
        let (regular, bold) = crate::platform::ui_fonts();
        let s = |v: &[std::path::PathBuf]| {
            v.iter()
                .filter_map(|p| p.to_str().map(str::to_owned))
                .collect::<Vec<_>>()
        };
        let (regular, bold) = (s(&regular), s(&bold));
        let r: Vec<&str> = regular.iter().map(String::as_str).collect();
        let b: Vec<&str> = bold.iter().map(String::as_str).collect();
        Fonts::load(&r, &b)
    }
}

// ------------------------------------------------------------------ Renderer

struct Canvas {
    w: usize,
    h: usize,
    s: f32,
    px: Vec<Rgb>,
}

impl Canvas {
    fn new(w: usize, h: usize, scale: f32) -> Canvas {
        Canvas {
            w,
            h,
            s: scale,
            px: vec![BG; w * h],
        }
    }

    fn blend(&mut self, x: usize, y: usize, c: Rgb, a: f32) {
        if x >= self.w || y >= self.h || a <= 0.0 {
            return;
        }
        let a = a.min(1.0);
        let p = &mut self.px[y * self.w + x];
        for i in 0..3 {
            p[i] += (c[i] - p[i]) * a;
        }
    }

    /// Abgerundetes Rechteck mit analytischer Kantenglättung (Koordinaten logisch).
    #[allow(clippy::too_many_arguments)]
    fn rrect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, c: Rgb, alpha: f32) {
        let s = self.s;
        let (x0, y0, x1, y1) = (x * s, y * s, (x + w) * s, (y + h) * s);
        let r = r * s;
        let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        let (hw, hh) = ((x1 - x0) / 2.0, (y1 - y0) / 2.0);
        for py in (y0.floor().max(0.0) as usize)..(y1.ceil() as usize).min(self.h) {
            for px in (x0.floor().max(0.0) as usize)..(x1.ceil() as usize).min(self.w) {
                let qx = (px as f32 + 0.5 - cx).abs() - (hw - r);
                let qy = (py as f32 + 0.5 - cy).abs() - (hh - r);
                let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - r;
                let cov = (0.5 - outside).clamp(0.0, 1.0);
                self.blend(px, py, c, cov * alpha);
            }
        }
    }

    /// Rahmen eines abgerundeten Rechtecks.
    #[allow(clippy::too_many_arguments)]
    fn rrect_stroke(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, width: f32, c: Rgb) {
        let s = self.s;
        let (x0, y0, x1, y1) = (x * s, y * s, (x + w) * s, (y + h) * s);
        let (r, lw) = (r * s, width * s);
        let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        let (hw, hh) = ((x1 - x0) / 2.0, (y1 - y0) / 2.0);
        for py in ((y0 - 1.0).floor().max(0.0) as usize)..((y1 + 1.0).ceil() as usize).min(self.h) {
            for px in ((x0 - 1.0).floor().max(0.0) as usize)..((x1 + 1.0).ceil() as usize).min(self.w) {
                let qx = (px as f32 + 0.5 - cx).abs() - (hw - r);
                let qy = (py as f32 + 0.5 - cy).abs() - (hh - r);
                let d = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - r;
                // Linie liegt innen an der Kante
                let cov = (0.5 - (d + lw / 2.0).abs() + lw / 2.0).clamp(0.0, 1.0);
                self.blend(px, py, c, cov);
            }
        }
    }

    /// Flagge mit abgerundeten Ecken, 4×4-Supersampling.
    fn flag(&mut self, lang: Lang, x: f32, y: f32, w: f32, h: f32, r: f32) {
        let s = self.s;
        let (x0, y0, pw, ph) = (x * s, y * s, w * s, h * s);
        let rr = r * s;
        const SS: usize = 4;
        for py in (y0.floor().max(0.0) as usize)..((y0 + ph).ceil() as usize).min(self.h) {
            for px in (x0.floor().max(0.0) as usize)..((x0 + pw).ceil() as usize).min(self.w) {
                let mut acc = [0.0f32; 3];
                let mut n = 0.0;
                for sy in 0..SS {
                    for sx in 0..SS {
                        let fx = px as f32 + (sx as f32 + 0.5) / SS as f32 - x0;
                        let fy = py as f32 + (sy as f32 + 0.5) / SS as f32 - y0;
                        if fx < 0.0 || fy < 0.0 || fx > pw || fy > ph {
                            continue;
                        }
                        // abgerundete Ecken
                        let cx = fx.clamp(rr, pw - rr);
                        let cy = fy.clamp(rr, ph - rr);
                        if (fx - cx).powi(2) + (fy - cy).powi(2) > rr * rr {
                            continue;
                        }
                        let c = match lang {
                            Lang::De => german(fy / ph),
                            Lang::En => union_jack(fx / pw * 60.0, fy / ph * 30.0),
                        };
                        for i in 0..3 {
                            acc[i] += c[i];
                        }
                        n += 1.0;
                    }
                }
                if n > 0.0 {
                    let cov = n / (SS * SS) as f32;
                    self.blend(px, py, [acc[0] / n, acc[1] / n, acc[2] / n], cov);
                }
            }
        }
    }

    /// Weicher Schatten unter einer Fläche.
    fn shadow(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32) {
        for i in 1..=6 {
            let g = i as f32 * 1.2;
            self.rrect(
                x - g + 1.0,
                y - g + 4.0,
                w + 2.0 * g - 2.0,
                h + 2.0 * g - 2.0,
                r + g,
                [0.0; 3],
                0.045,
            );
        }
    }

    fn text_width(&self, font: &FontVec, size: f32, text: &str) -> f32 {
        let sf = font.as_scaled(PxScale::from(size * self.s));
        let mut w = 0.0;
        let mut prev = None;
        for ch in text.chars() {
            let id = sf.glyph_id(ch);
            if let Some(p) = prev {
                w += sf.kern(p, id);
            }
            w += sf.h_advance(id);
            prev = Some(id);
        }
        w / self.s
    }

    /// Text mit Grundlinie bei `baseline` (logische Koordinaten).
    fn text(&mut self, font: &FontVec, size: f32, x: f32, baseline: f32, text: &str, c: Rgb) {
        let sf = font.as_scaled(PxScale::from(size * self.s));
        let mut pen = x * self.s;
        let base = baseline * self.s;
        let mut prev = None;
        for ch in text.chars() {
            let id = sf.glyph_id(ch);
            if let Some(p) = prev {
                pen += sf.kern(p, id);
            }
            let glyph = id.with_scale_and_position(sf.scale(), ab_glyph::point(pen, base));
            pen += sf.h_advance(id);
            prev = Some(id);
            if let Some(outline) = font.outline_glyph(glyph) {
                let b = outline.px_bounds();
                outline.draw(|gx, gy, cov| {
                    let (xx, yy) = (b.min.x as i64 + gx as i64, b.min.y as i64 + gy as i64);
                    if xx >= 0 && yy >= 0 {
                        self.blend(xx as usize, yy as usize, c, cov);
                    }
                });
            }
        }
    }

    fn text_centered(&mut self, font: &FontVec, size: f32, cx: f32, baseline: f32, text: &str, c: Rgb) {
        let w = self.text_width(font, size, text);
        self.text(font, size, cx - w / 2.0, baseline, text, c);
    }

    /// RGBA-Bild (für das kleine Programmsymbol oben links), skaliert eingefügt.
    fn image(&mut self, rgba: &[u8], src: usize, x: f32, y: f32, size: f32) {
        let s = self.s;
        let dst = (size * s).round() as usize;
        for dy in 0..dst {
            for dx in 0..dst {
                let sx = (dx * src / dst).min(src - 1);
                let sy = (dy * src / dst).min(src - 1);
                let i = (sy * src + sx) * 4;
                let a = rgba[i + 3] as f32 / 255.0;
                let c = [
                    rgba[i] as f32 / 255.0,
                    rgba[i + 1] as f32 / 255.0,
                    rgba[i + 2] as f32 / 255.0,
                ];
                self.blend((x * s) as usize + dx, (y * s) as usize + dy, c, a);
            }
        }
    }

    fn into_xrgb(self) -> Vec<u32> {
        self.px
            .iter()
            .map(|p| {
                let to = |v: f32| ((v.clamp(0.0, 1.0) * 255.0).round() as u32) & 0xFF;
                (to(p[0]) << 16) | (to(p[1]) << 8) | to(p[2])
            })
            .collect()
    }
}

fn german(v: f32) -> Rgb {
    if v < 1.0 / 3.0 {
        DE_BLACK
    } else if v < 2.0 / 3.0 {
        DE_RED
    } else {
        DE_GOLD
    }
}

/// Union Jack im 60×30-Raster der offiziellen Konstruktion.
fn union_jack(u: f32, v: f32) -> Rgb {
    // Abstand zu den Diagonalen (in Flaggeneinheiten)
    let len = (60.0f32 * 60.0 + 30.0 * 30.0).sqrt();
    let d1 = (30.0 * u - 60.0 * v) / len; // oben links → unten rechts
    let d2 = (30.0 * u + 60.0 * v - 1800.0) / len; // unten links → oben rechts
    let mut c = UK_BLUE;
    if d1.abs() < 3.0 || d2.abs() < 3.0 {
        c = WHITE;
    }
    // Rotes Andreaskreuz, gegengewechselt: pro Viertel liegt der rote Streifen
    // auf einer Seite der Diagonale, gegenüberliegende Viertel spiegelbildlich.
    let left = u < 30.0;
    let top = v < 15.0;
    let in_band = |d: f32, below: bool| {
        if below {
            d > -2.0 && d <= 0.0
        } else {
            (0.0..2.0).contains(&d)
        }
    };
    let red = match (left, top) {
        (true, true) => in_band(d1, true),    // oben links: Streifen unterhalb
        (false, false) => in_band(d1, false), // unten rechts: oberhalb
        (false, true) => in_band(d2, true),   // oben rechts
        (true, false) => in_band(d2, false),  // unten links
    };
    if red {
        c = UK_RED;
    }
    if (u - 30.0).abs() < 5.0 || (v - 15.0).abs() < 5.0 {
        c = WHITE;
    }
    if (u - 30.0).abs() < 3.0 || (v - 15.0).abs() < 3.0 {
        c = UK_RED;
    }
    c
}

fn card_x(lang: Lang) -> f32 {
    let left = (WIDTH - (2.0 * CARD_W + CARD_GAP)) / 2.0;
    match lang {
        Lang::De => left,
        Lang::En => left + CARD_W + CARD_GAP,
    }
}

const ORDER: [Lang; 2] = [Lang::De, Lang::En];

/// Was liegt unter dem Mauszeiger (logische Koordinaten)?
pub fn hit_test(x: f32, y: f32) -> Option<Hit> {
    for lang in ORDER {
        let cx = card_x(lang);
        if (cx..=cx + CARD_W).contains(&x) && (CARD_Y..=CARD_Y + CARD_H).contains(&y) {
            return Some(Hit::Lang(lang));
        }
    }
    let (bx, bw) = autostart_bounds();
    if x >= bx - 6.0 && x <= bx + bw + 6.0 && (y - CHECK_Y).abs() <= 14.0 {
        return Some(Hit::Autostart);
    }
    None
}

#[cfg(windows)]
const AUTOSTART_LABEL: &str = "Mit Windows starten  ·  Start with Windows";
#[cfg(not(windows))]
const AUTOSTART_LABEL: &str = "Beim Anmelden starten  ·  Start at login";

fn autostart_bounds() -> (f32, f32) {
    // Breite grob geschätzt reicht fürs Klicken; die Zeichnung misst exakt.
    let w = 22.0 + AUTOSTART_LABEL.chars().count() as f32 * 6.6;
    ((WIDTH - w) / 2.0, w)
}

/// Zeichnet das komplette Fenster. Rückgabe: Pixel als 0x00RRGGBB, Zeile für Zeile.
pub fn render(width: usize, height: usize, scale: f32, view: &View, fonts: &Fonts) -> Vec<u32> {
    let mut c = Canvas::new(width, height, scale);

    // Kopfzeile: Programmsymbol + Name
    let ico = icon::render_rgba(Look::NewMail, 64);
    c.image(&ico, 64, 28.0, 22.0, 30.0);
    if let Some(b) = &fonts.bold {
        c.text(b, 21.0, 66.0, 45.0, "FlagPost", TEXT);
    }
    if let Some(r) = &fonts.regular {
        let w = c.text_width(r, 12.0, "Dr.ZeroTrace");
        c.text(r, 12.0, WIDTH - 28.0 - w, 43.0, "Dr.ZeroTrace", DIM);
        c.text_centered(
            r,
            15.5,
            WIDTH / 2.0,
            86.0,
            "Sprache wählen  ·  Choose your language",
            MUTED,
        );
    }

    // Karten
    for lang in ORDER {
        let x = card_x(lang);
        let hovered = view.hover == Some(Hit::Lang(lang));
        let focused = view.focus == lang;
        c.shadow(x, CARD_Y, CARD_W, CARD_H, 12.0);
        c.rrect(
            x,
            CARD_Y,
            CARD_W,
            CARD_H,
            12.0,
            if hovered { CARD_HOVER } else { CARD },
            1.0,
        );
        if hovered || focused {
            c.rrect_stroke(
                x,
                CARD_Y,
                CARD_W,
                CARD_H,
                12.0,
                2.0,
                if hovered { ACCENT } else { BORDER },
            );
        } else {
            c.rrect_stroke(x, CARD_Y, CARD_W, CARD_H, 12.0, 1.0, BORDER);
        }
        let fx = x + (CARD_W - FLAG_W) / 2.0;
        let fy = CARD_Y + 24.0;
        c.shadow(fx, fy, FLAG_W, FLAG_H, 6.0);
        c.flag(lang, fx, fy, FLAG_W, FLAG_H, 6.0);
        // feiner heller Rand, damit Schwarz-Rot-Gold auf dunklem Grund sauber absetzt
        c.rrect_stroke(fx, fy, FLAG_W, FLAG_H, 6.0, 1.0, [0.22, 0.25, 0.29]);
        if let Some(b) = &fonts.bold {
            c.text_centered(b, 17.0, x + CARD_W / 2.0, CARD_Y + 134.0, lang.native_name(), TEXT);
        }
        if hovered {
            // kleiner Akzentbalken unter dem Namen
            c.rrect(x + CARD_W / 2.0 - 14.0, CARD_Y + 144.0, 28.0, 3.0, 1.5, ACCENT, 1.0);
        }
    }

    // Autostart-Häkchen
    if let Some(r) = &fonts.regular {
        let label_w = c.text_width(r, 13.0, AUTOSTART_LABEL);
        let total = 22.0 + label_w;
        let bx = (WIDTH - total) / 2.0;
        let by = CHECK_Y - 8.0;
        let hovered = view.hover == Some(Hit::Autostart);
        if view.autostart {
            c.rrect(bx, by, 16.0, 16.0, 4.0, ACCENT, 1.0);
            // Haken aus zwei kurzen Balken
            for i in 0..=8 {
                let t = i as f32 / 8.0;
                c.rrect(bx + 3.5 + t * 3.0, by + 7.5 + t * 3.0, 2.2, 2.2, 1.1, BG, 1.0);
            }
            for i in 0..=12 {
                let t = i as f32 / 12.0;
                c.rrect(bx + 6.5 + t * 6.0, by + 10.5 - t * 7.0, 2.2, 2.2, 1.1, BG, 1.0);
            }
        } else {
            c.rrect_stroke(bx, by, 16.0, 16.0, 4.0, 1.5, if hovered { ACCENT } else { MUTED });
        }
        c.text(
            r,
            13.0,
            bx + 24.0,
            CHECK_Y + 5.0,
            AUTOSTART_LABEL,
            if hovered { TEXT } else { MUTED },
        );
        c.text_centered(
            r,
            11.5,
            WIDTH / 2.0,
            HEIGHT - 26.0,
            "Später im Menü änderbar  ·  Can be changed later in the menu",
            DIM,
        );
    }

    c.into_xrgb()
}

// ------------------------------------------------------------------ Fenster

pub enum Outcome {
    Chosen { lang: Lang, autostart: bool },
    Closed,
}

pub struct Picker {
    window: Rc<Window>,
    surface: softbuffer::Surface<Rc<Window>, Rc<Window>>,
    _context: softbuffer::Context<Rc<Window>>,
    fonts: Fonts,
    view: View,
    cursor: Option<PhysicalPosition<f64>>,
}

impl Picker {
    pub fn open(el: &ActiveEventLoop, default_lang: Lang) -> Result<Picker, String> {
        let icon = winit::window::Icon::from_rgba(icon::render_rgba(Look::NewMail, 32), 32, 32).ok();
        let mut attrs = Window::default_attributes()
            .with_title("FlagPost")
            .with_inner_size(LogicalSize::new(WIDTH as f64, HEIGHT as f64))
            .with_resizable(false)
            .with_theme(Some(Theme::Dark))
            .with_window_icon(icon)
            .with_visible(false);
        if let Some(mon) = el.primary_monitor() {
            let sf = mon.scale_factor();
            let size = mon.size();
            let pos = mon.position();
            let w = WIDTH as f64 * sf;
            let h = HEIGHT as f64 * sf;
            attrs = attrs.with_position(PhysicalPosition::new(
                pos.x as f64 + (size.width as f64 - w) / 2.0,
                pos.y as f64 + (size.height as f64 - h) / 2.0,
            ));
        }
        let window = Rc::new(el.create_window(attrs).map_err(|e| e.to_string())?);
        let context = softbuffer::Context::new(window.clone()).map_err(|e| e.to_string())?;
        let surface = softbuffer::Surface::new(&context, window.clone()).map_err(|e| e.to_string())?;
        let mut picker = Picker {
            window,
            surface,
            _context: context,
            fonts: Fonts::system(),
            view: View {
                hover: None,
                focus: default_lang,
                autostart: true,
            },
            cursor: None,
        };
        picker.redraw();
        picker.window.set_visible(true);
        picker.window.focus_window();
        Ok(picker)
    }

    pub fn id(&self) -> WindowId {
        self.window.id()
    }

    fn redraw(&mut self) {
        let size = self.window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
            return;
        };
        if self.surface.resize(w, h).is_err() {
            return;
        }
        let scale = self.window.scale_factor() as f32;
        let pixels = render(
            size.width as usize,
            size.height as usize,
            scale,
            &self.view,
            &self.fonts,
        );
        if let Ok(mut buf) = self.surface.buffer_mut() {
            if buf.len() == pixels.len() {
                buf.copy_from_slice(&pixels);
            }
            let _ = buf.present();
        }
    }

    fn set_hover(&mut self, hover: Option<Hit>) {
        if self.view.hover != hover {
            self.view.hover = hover;
            if let Some(Hit::Lang(l)) = hover {
                self.view.focus = l;
            }
            self.window.request_redraw();
        }
    }

    /// Verarbeitet ein Fensterereignis. `Some(..)` beendet die Auswahl.
    pub fn handle(&mut self, event: WindowEvent) -> Option<Outcome> {
        match event {
            WindowEvent::CloseRequested => return Some(Outcome::Closed),
            WindowEvent::RedrawRequested => self.redraw(),
            WindowEvent::ScaleFactorChanged { .. } | WindowEvent::Resized(_) => self.window.request_redraw(),
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = Some(position);
                let sf = self.window.scale_factor();
                self.set_hover(hit_test((position.x / sf) as f32, (position.y / sf) as f32));
            }
            WindowEvent::CursorLeft { .. } => {
                self.cursor = None;
                self.set_hover(None);
            }
            WindowEvent::MouseInput {
                state: ElementState::Released,
                button: MouseButton::Left,
                ..
            } => match self.view.hover {
                Some(Hit::Lang(lang)) => {
                    return Some(Outcome::Chosen {
                        lang,
                        autostart: self.view.autostart,
                    });
                }
                Some(Hit::Autostart) => {
                    self.view.autostart = !self.view.autostart;
                    self.window.request_redraw();
                }
                None => {}
            },
            WindowEvent::KeyboardInput {
                event:
                    KeyEvent {
                        logical_key,
                        state: ElementState::Pressed,
                        ..
                    },
                ..
            } => match logical_key {
                Key::Named(NamedKey::ArrowLeft) => {
                    self.view.focus = Lang::De;
                    self.window.request_redraw();
                }
                Key::Named(NamedKey::ArrowRight) | Key::Named(NamedKey::Tab) => {
                    self.view.focus = if self.view.focus == Lang::De {
                        Lang::En
                    } else {
                        Lang::De
                    };
                    self.window.request_redraw();
                }
                Key::Named(NamedKey::Space) => {
                    self.view.autostart = !self.view.autostart;
                    self.window.request_redraw();
                }
                Key::Named(NamedKey::Enter) => {
                    return Some(Outcome::Chosen {
                        lang: self.view.focus,
                        autostart: self.view.autostart,
                    });
                }
                Key::Named(NamedKey::Escape) => return Some(Outcome::Closed),
                _ => {}
            },
            _ => {}
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hit_areas() {
        let de = card_x(Lang::De) + 10.0;
        let en = card_x(Lang::En) + 10.0;
        assert_eq!(hit_test(de, CARD_Y + 10.0), Some(Hit::Lang(Lang::De)));
        assert_eq!(hit_test(en, CARD_Y + 10.0), Some(Hit::Lang(Lang::En)));
        assert_eq!(hit_test(WIDTH / 2.0, CHECK_Y), Some(Hit::Autostart));
        assert_eq!(hit_test(5.0, 5.0), None);
    }

    /// Erzeugt Vorschaubilder des Fensters: `FLAGPOST_PREVIEW=/pfad cargo test preview -- --ignored`
    #[test]
    #[ignore = "nur für Vorschaubilder"]
    fn preview() {
        let dir = std::env::var("FLAGPOST_PREVIEW").unwrap_or_else(|_| ".".into());
        let reg = std::env::var("FLAGPOST_FONT_REGULAR").unwrap_or_default();
        let bold = std::env::var("FLAGPOST_FONT_BOLD").unwrap_or_default();
        let fonts = Fonts::load(&[&reg], &[&bold]);
        let scale = 2.0;
        let (w, h) = ((WIDTH * scale) as usize, (HEIGHT * scale) as usize);
        let views = [
            (
                "idle",
                View {
                    hover: None,
                    focus: Lang::De,
                    autostart: true,
                },
            ),
            (
                "hover-en",
                View {
                    hover: Some(Hit::Lang(Lang::En)),
                    focus: Lang::En,
                    autostart: true,
                },
            ),
        ];
        for (name, view) in views {
            let px = render(w, h, scale, &view, &fonts);
            let mut out = Vec::with_capacity(px.len() * 3);
            for p in px {
                out.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, p as u8]);
            }
            std::fs::write(format!("{dir}/picker-{name}-{w}x{h}.rgb"), out).unwrap();
        }
    }
}
