//! Zeichnet das Fahnen-Symbol zur Laufzeit – auflösungsunabhängig, ohne Bilddateien.
//!
//! Alle Formen sind in einem 32×32-Einheitenraster definiert und werden mit
//! 4×4-Supersampling auf die Zielgröße gerastert.

/// Darstellungszustand des Symbols.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    /// Alles in Ordnung, keine neue Post: Fahne grün und gehisst.
    Idle,
    /// Neue Post: Fahne rot und gehisst.
    NewMail,
    /// Keine Verbindung / nicht eingerichtet: Fahne grau, eingeholt und blass.
    Offline,
}

#[derive(Clone, Copy)]
struct Rgba(f32, f32, f32, f32);

const fn hex(rgb: u32) -> Rgba {
    Rgba(
        ((rgb >> 16) & 0xFF) as f32 / 255.0,
        ((rgb >> 8) & 0xFF) as f32 / 255.0,
        (rgb & 0xFF) as f32 / 255.0,
        1.0,
    )
}

const OUTLINE: Rgba = hex(0x1C2329);
const POLE: Rgba = hex(0xECEFF1);
const BASE: Rgba = hex(0xB0BEC5);
const FLAG_RED: Rgba = hex(0xE53935);
const FLAG_RED_SHADE: Rgba = hex(0xB71C1C);
const FLAG_GREEN: Rgba = hex(0x43A047);
const FLAG_GREEN_SHADE: Rgba = hex(0x2E7D32);
const FLAG_GREY: Rgba = hex(0x78909C);
const FLAG_GREY_SHADE: Rgba = hex(0x546E7A);

const OUTLINE_WIDTH: f32 = 1.4;

type Pt = (f32, f32);

const FLAG_RAISED: [Pt; 5] = [(9.0, 4.0), (28.5, 4.0), (24.0, 9.75), (28.5, 15.5), (9.0, 15.5)];
const FLAG_DROP: f32 = 10.5;

fn in_rect(p: Pt, x0: f32, y0: f32, x1: f32, y1: f32) -> bool {
    p.0 >= x0 && p.0 <= x1 && p.1 >= y0 && p.1 <= y1
}

fn in_circle(p: Pt, c: Pt, r: f32) -> bool {
    let (dx, dy) = (p.0 - c.0, p.1 - c.1);
    dx * dx + dy * dy <= r * r
}

fn in_polygon(p: Pt, poly: &[Pt], dy: f32) -> bool {
    let mut inside = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let (xi, yi) = (poly[i].0, poly[i].1 + dy);
        let (xj, yj) = (poly[j].0, poly[j].1 + dy);
        if (yi > p.1) != (yj > p.1) && p.0 < (xj - xi) * (p.1 - yi) / (yj - yi) + xi {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn in_pole(p: Pt) -> bool {
    in_rect(p, 6.75, 3.0, 9.0, 28.0)
}
fn in_knob(p: Pt) -> bool {
    in_circle(p, (7.875, 2.9), 1.9)
}
fn in_base(p: Pt) -> bool {
    in_rect(p, 3.5, 27.0, 12.25, 30.0)
}

/// Farbe einer einzelnen Abtaststelle (oder `None` = transparent).
fn sample(p: Pt, look: Look) -> Option<Rgba> {
    let (flag_dy, flag, shade) = match look {
        Look::NewMail => (0.0, FLAG_RED, FLAG_RED_SHADE),
        Look::Idle => (0.0, FLAG_GREEN, FLAG_GREEN_SHADE),
        Look::Offline => (FLAG_DROP, FLAG_GREY, FLAG_GREY_SHADE),
    };

    if in_polygon(p, &FLAG_RAISED, flag_dy) {
        // Untere Hälfte leicht abgedunkelt → wirkt wie gewelltes Tuch.
        let mid = 9.75 + flag_dy;
        return Some(if p.1 > mid + 2.0 { shade } else { flag });
    }
    if in_knob(p) || in_pole(p) {
        return Some(POLE);
    }
    if in_base(p) {
        return Some(BASE);
    }

    // Kontur: Punkt liegt in der Nähe irgendeiner Form.
    let w = OUTLINE_WIDTH;
    let d = w * std::f32::consts::FRAC_1_SQRT_2;
    let offsets = [
        (w, 0.0),
        (-w, 0.0),
        (0.0, w),
        (0.0, -w),
        (d, d),
        (d, -d),
        (-d, d),
        (-d, -d),
    ];
    let near = offsets.iter().any(|&(ox, oy)| {
        let q = (p.0 + ox, p.1 + oy);
        in_polygon(q, &FLAG_RAISED, flag_dy) || in_knob(q) || in_pole(q) || in_base(q)
    });
    near.then_some(OUTLINE)
}

/// Rendert das Symbol als RGBA8-Puffer (nicht vormultipliziert) der Größe `size`×`size`.
pub fn render_rgba(look: Look, size: u32) -> Vec<u8> {
    const SS: u32 = 4;
    let scale = 32.0 / size as f32;
    let fade = if look == Look::Offline { 0.5 } else { 1.0 };
    let mut out = Vec::with_capacity((size * size * 4) as usize);

    for py in 0..size {
        for px in 0..size {
            let (mut r, mut g, mut b, mut a) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
            for sy in 0..SS {
                for sx in 0..SS {
                    let ux = (px as f32 + (sx as f32 + 0.5) / SS as f32) * scale;
                    let uy = (py as f32 + (sy as f32 + 0.5) / SS as f32) * scale;
                    if let Some(c) = sample((ux, uy), look) {
                        r += c.0 * c.3;
                        g += c.1 * c.3;
                        b += c.2 * c.3;
                        a += c.3;
                    }
                }
            }
            let n = (SS * SS) as f32;
            let alpha = a / n;
            let (r, g, b) = if a > 0.0 {
                (r / a, g / a, b / a)
            } else {
                (0.0, 0.0, 0.0)
            };
            out.extend_from_slice(&[
                (r * 255.0).round() as u8,
                (g * 255.0).round() as u8,
                (b * 255.0).round() as u8,
                (alpha * fade * 255.0).round() as u8,
            ]);
        }
    }
    out
}

/// Liefert das fertige Tray-Symbol. 32 px deckt 100–200 % Skalierung sauber ab.
#[cfg(any(windows, mf_win_check))]
pub fn tray_icon(look: Look) -> tray_icon::Icon {
    const SIZE: u32 = 32;
    tray_icon::Icon::from_rgba(render_rgba(look, SIZE), SIZE, SIZE)
        .expect("intern erzeugtes Symbol hat immer gültige Maße")
}

#[cfg(test)]
mod export {
    /// Erzeugt die Linux-Symbole (hicolor) aus dem Renderer:
    /// `FLAGPOST_ICON_DIR=assets/linux/icons cargo test export_icons -- --ignored`
    #[test]
    #[ignore]
    fn export_icons() {
        let dir = std::path::PathBuf::from(std::env::var("FLAGPOST_ICON_DIR").expect("FLAGPOST_ICON_DIR"));
        for size in [16u32, 22, 24, 32, 48, 64, 128, 256] {
            let out = dir.join(size.to_string());
            std::fs::create_dir_all(&out).unwrap();
            let png = crate::notify::encode_png(&super::render_rgba(super::Look::NewMail, size), size, size);
            std::fs::write(out.join("flagpost.png"), png).unwrap();
        }
    }
}
