//! Draws vector icons. Path data is turned into an anti-aliased mask once per size, and the
//! mask is tinted with a theme color when painted.

use crate::theme;
use eframe::egui::{self, Color32, ColorImage, Pos2, Rect, TextureHandle, TextureOptions, pos2};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// Which theme color a layer uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Base,
    Alt,
    Accent,
    AccentContrast,
    /// A fixed color, for the few icons that are not theme colored.
    Fixed(u8, u8, u8),
}

pub struct Icon {
    /// The side of the square the path data is drawn in.
    pub size: f32,
    pub layers: &'static [(Tone, &'static str)],
}

type Cache = Arc<Mutex<HashMap<(usize, u32), TextureHandle>>>;

/// Paints `icon` into the square `rect`. `strength` below 1 fades it, for disabled buttons.
pub fn paint(ui: &egui::Ui, icon: &Icon, rect: Rect, strength: f32) {
    let colors = theme::colors(ui.visuals());
    let pixels = (rect.width() * ui.ctx().pixels_per_point())
        .round()
        .max(1.0) as u32;
    let cache: Cache = ui.data_mut(|data| {
        data.get_temp_mut_or_default::<Cache>(egui::Id::unique("icon-cache"))
            .clone()
    });
    for &(tone, data) in icon.layers {
        let color = match tone {
            Tone::Base => colors.icon_base,
            Tone::Alt => colors.icon_alt,
            Tone::Accent => colors.accent,
            Tone::AccentContrast => colors.on_accent,
            Tone::Fixed(r, g, b) => Color32::from_rgb(r, g, b),
        };
        let Ok(mut cache) = cache.lock() else { return };
        let texture = cache
            .entry((data.as_ptr() as usize, pixels))
            .or_insert_with(|| {
                let mask = rasterize(data, icon.size, pixels as usize);
                ui.ctx().load_texture("icon", mask, TextureOptions::LINEAR)
            });
        ui.painter().image(
            texture.id(),
            rect,
            Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
            color.gamma_multiply(strength),
        );
    }
}

/// A white image whose alpha is how much of each pixel the path covers (even-odd rule).
fn rasterize(data: &str, view: f32, pixels: usize) -> ColorImage {
    const SAMPLES: usize = 4;
    let scale = pixels as f32 / view;
    let mut edges = Vec::new();
    for polygon in flatten(data) {
        for (i, &from) in polygon.iter().enumerate() {
            let to = polygon[(i + 1) % polygon.len()];
            edges.push((
                (from.0 * scale, from.1 * scale),
                (to.0 * scale, to.1 * scale),
            ));
        }
    }
    let mut coverage = vec![0.0f32; pixels * pixels];
    let mut crossings = Vec::new();
    for line in 0..pixels * SAMPLES {
        let y = (line as f32 + 0.5) / SAMPLES as f32;
        crossings.clear();
        for &((x0, y0), (x1, y1)) in &edges {
            if (y0 <= y) != (y1 <= y) {
                crossings.push(x0 + (y - y0) / (y1 - y0) * (x1 - x0));
            }
        }
        crossings.sort_by(f32::total_cmp);
        let row = &mut coverage[line / SAMPLES * pixels..][..pixels];
        for span in crossings.as_chunks::<2>().0 {
            let (start, end) = (span[0].max(0.0), span[1].min(pixels as f32));
            let mut x = start;
            while x < end {
                let pixel = (x as usize).min(pixels - 1);
                let next = (pixel as f32 + 1.0).min(end);
                row[pixel] += (next - x) / SAMPLES as f32;
                x = pixel as f32 + 1.0;
            }
        }
    }
    let rgba = coverage
        .iter()
        .flat_map(|c| {
            let alpha = (c.clamp(0.0, 1.0) * 255.0).round() as u8;
            [alpha; 4]
        })
        .collect::<Vec<_>>();
    ColorImage::from_rgba_premultiplied([pixels, pixels], &rgba)
}

type Point = (f32, f32);

struct PathReader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl PathReader<'_> {
    fn skip_separators(&mut self) {
        while self
            .bytes
            .get(self.at)
            .is_some_and(|b| b.is_ascii_whitespace() || *b == b',')
        {
            self.at += 1;
        }
    }

    fn command(&mut self) -> Option<u8> {
        self.skip_separators();
        let next = *self.bytes.get(self.at)?;
        next.is_ascii_alphabetic().then(|| {
            self.at += 1;
            next
        })
    }

    /// Reads one number. Path data packs them tightly, as in "1.5.3-2".
    fn number(&mut self) -> Option<f32> {
        self.skip_separators();
        let start = self.at;
        let (mut dot, mut exponent) = (false, false);
        while let Some(&b) = self.bytes.get(self.at) {
            let part = match b {
                b'0'..=b'9' => true,
                b'+' | b'-' => self.at == start || matches!(self.bytes[self.at - 1], b'e' | b'E'),
                b'.' if !dot && !exponent => {
                    dot = true;
                    true
                }
                b'e' | b'E' if !exponent && self.at > start => {
                    exponent = true;
                    true
                }
                _ => false,
            };
            if !part {
                break;
            }
            self.at += 1;
        }
        std::str::from_utf8(&self.bytes[start..self.at])
            .ok()?
            .parse()
            .ok()
    }

    /// Arc flags may be written without separators.
    fn flag(&mut self) -> Option<bool> {
        self.skip_separators();
        let flag = *self.bytes.get(self.at)? == b'1';
        self.at += 1;
        Some(flag)
    }
}

/// Turns path data into closed polygons.
fn flatten(data: &str) -> Vec<Vec<Point>> {
    let mut reader = PathReader {
        bytes: data.as_bytes(),
        at: 0,
    };
    let mut polygons = Vec::new();
    let mut polygon: Vec<Point> = Vec::new();
    let mut current: Point = (0.0, 0.0);
    let mut start = current;
    // The second control point of the last curve, for the smooth commands.
    let mut control: Option<Point> = None;
    let mut command = 0;
    loop {
        if let Some(next) = reader.command() {
            command = next;
        } else if reader.at >= reader.bytes.len() {
            break;
        }
        let relative = command.is_ascii_lowercase();
        let base = if relative { current } else { (0.0, 0.0) };
        let point = |reader: &mut PathReader| {
            let x = reader.number()?;
            let y = reader.number()?;
            Some((base.0 + x, base.1 + y))
        };
        let done = (|| {
            match command.to_ascii_uppercase() {
                b'M' => {
                    let to = point(&mut reader)?;
                    if polygon.len() > 2 {
                        polygons.push(std::mem::take(&mut polygon));
                    }
                    polygon.clear();
                    polygon.push(to);
                    current = to;
                    start = to;
                    control = None;
                    // Further pairs after a move are lines.
                    command = if relative { b'l' } else { b'L' };
                }
                b'L' => {
                    current = point(&mut reader)?;
                    polygon.push(current);
                    control = None;
                }
                b'H' => {
                    current.0 = base.0 + reader.number()?;
                    polygon.push(current);
                    control = None;
                }
                b'V' => {
                    current.1 = base.1 + reader.number()?;
                    polygon.push(current);
                    control = None;
                }
                b'C' | b'S' => {
                    let first = if command.eq_ignore_ascii_case(&b'C') {
                        point(&mut reader)?
                    } else {
                        let c = control.unwrap_or(current);
                        (2.0 * current.0 - c.0, 2.0 * current.1 - c.1)
                    };
                    let second = point(&mut reader)?;
                    let end = point(&mut reader)?;
                    cubic(&mut polygon, current, first, second, end);
                    control = Some(second);
                    current = end;
                }
                b'Q' => {
                    let c = point(&mut reader)?;
                    let end = point(&mut reader)?;
                    let toward = |from: Point| {
                        (
                            from.0 + 2.0 / 3.0 * (c.0 - from.0),
                            from.1 + 2.0 / 3.0 * (c.1 - from.1),
                        )
                    };
                    cubic(&mut polygon, current, toward(current), toward(end), end);
                    control = None;
                    current = end;
                }
                b'A' => {
                    let radius = (reader.number()?, reader.number()?);
                    let rotation = reader.number()?;
                    let large = reader.flag()?;
                    let sweep = reader.flag()?;
                    let end = point(&mut reader)?;
                    arc(&mut polygon, current, radius, rotation, large, sweep, end);
                    control = None;
                    current = end;
                }
                b'Z' => {
                    if polygon.len() > 2 {
                        polygons.push(std::mem::take(&mut polygon));
                    }
                    polygon.clear();
                    current = start;
                    polygon.push(current);
                    control = None;
                    command = 0;
                }
                // "F0"/"F1" select the fill rule; the icons used here do not depend on it.
                b'F' => {
                    reader.number()?;
                }
                _ => return None,
            }
            Some(())
        })();
        if done.is_none() {
            break;
        }
    }
    if polygon.len() > 2 {
        polygons.push(polygon);
    }
    polygons
}

fn cubic(out: &mut Vec<Point>, from: Point, a: Point, b: Point, to: Point) {
    const STEPS: usize = 12;
    for step in 1..=STEPS {
        let t = step as f32 / STEPS as f32;
        let u = 1.0 - t;
        let weights = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
        let points = [from, a, b, to];
        out.push(
            points
                .iter()
                .zip(weights)
                .fold((0.0, 0.0), |sum, (p, w)| (sum.0 + p.0 * w, sum.1 + p.1 * w)),
        );
    }
}

/// The elliptical arc of SVG path data, converted to center form and sampled.
fn arc(
    out: &mut Vec<Point>,
    from: Point,
    (rx, ry): (f32, f32),
    rotation: f32,
    large: bool,
    sweep: bool,
    to: Point,
) {
    let (mut rx, mut ry) = (rx.abs(), ry.abs());
    if rx == 0.0 || ry == 0.0 {
        out.push(to);
        return;
    }
    let (sin, cos) = rotation.to_radians().sin_cos();
    let (dx, dy) = ((from.0 - to.0) / 2.0, (from.1 - to.1) / 2.0);
    let (x, y) = (cos * dx + sin * dy, -sin * dx + cos * dy);
    let stretch = (x * x) / (rx * rx) + (y * y) / (ry * ry);
    if stretch > 1.0 {
        rx *= stretch.sqrt();
        ry *= stretch.sqrt();
    }
    let denominator = rx * rx * y * y + ry * ry * x * x;
    let factor = if denominator == 0.0 {
        0.0
    } else {
        ((rx * rx * ry * ry - denominator) / denominator)
            .max(0.0)
            .sqrt()
    };
    let sign = if large == sweep { -1.0 } else { 1.0 };
    let (cx, cy) = (sign * factor * rx * y / ry, -sign * factor * ry * x / rx);
    let center = (
        cos * cx - sin * cy + (from.0 + to.0) / 2.0,
        sin * cx + cos * cy + (from.1 + to.1) / 2.0,
    );
    let first = ((y - cy) / ry).atan2((x - cx) / rx);
    let mut turn = ((-y - cy) / ry).atan2((-x - cx) / rx) - first;
    let full = std::f32::consts::TAU;
    if sweep && turn < 0.0 {
        turn += full;
    } else if !sweep && turn > 0.0 {
        turn -= full;
    }
    const STEPS: usize = 24;
    for step in 1..=STEPS {
        let angle = first + turn * step as f32 / STEPS as f32;
        let (px, py) = (rx * angle.cos(), ry * angle.sin());
        out.push((
            center.0 + cos * px - sin * py,
            center.1 + sin * px + cos * py,
        ));
    }
}

/// Icons that are not part of the ported set.
pub mod own {
    use super::{Icon, Tone};

    const fn base(data: &'static [(Tone, &'static str)]) -> Icon {
        Icon {
            size: 16.0,
            layers: data,
        }
    }

    pub const HOME: Icon = base(&[
        (Tone::Accent, "M2 7 8 2 14 7V14H10V10H6V14H2Z"),
        (Tone::Base, "M.3 7.3 8 .8 15.7 7.3 15 8.1 8 2.2 1 8.1Z"),
    ]);
    pub const DESKTOP: Icon = base(&[
        (Tone::Fixed(0, 120, 212), "M1 3H15V13H1Z"),
        (Tone::Fixed(80, 200, 240), "M2 4H14V11H2Z"),
    ]);
    pub const DOWNLOADS: Icon = base(&[(
        Tone::Fixed(16, 150, 136),
        "M7 1H9V9.6L11.8 6.8 13.2 8.2 8 13.4 2.8 8.2 4.2 6.8 7 9.6ZM2 14H14V15.5H2Z",
    )]);
    pub const DOCUMENTS: Icon = base(&[
        (Tone::Fixed(130, 150, 170), "M3 1H13V15H3Z"),
        (
            Tone::Fixed(255, 255, 255),
            "M5 4H11V5.2H5ZM5 7H11V8.2H5ZM5 10H9V11.2H5Z",
        ),
    ]);
    pub const MUSIC: Icon = base(&[
        (
            Tone::Fixed(197, 70, 140),
            "M8 .5A7.5 7.5 0 1 0 8 15.5 7.5 7.5 0 1 0 8 .5Z",
        ),
        (
            Tone::Fixed(255, 255, 255),
            "M7.5 4H11V5.8H8.8V10.6A2 1.7 0 1 1 7.5 9Z",
        ),
    ]);
    pub const PICTURES: Icon = base(&[
        (Tone::Fixed(0, 140, 190), "M1 2.5H15V13.5H1Z"),
        (
            Tone::Fixed(255, 255, 255),
            "M2.5 12 6 7 8.5 10 10.5 8 13.5 12Z",
        ),
    ]);
    pub const VIDEOS: Icon = base(&[
        (Tone::Fixed(130, 80, 200), "M1 2.5H15V13.5H1Z"),
        (Tone::Fixed(255, 255, 255), "M6 5 11 8 6 11Z"),
    ]);
    pub const RECYCLE: Icon = base(&[
        (Tone::Fixed(150, 165, 180), "M3 4H13L11.8 15H4.2Z"),
        (Tone::Fixed(100, 115, 135), "M2 2H14V3.4H2ZM6 .8H10V2H6Z"),
    ]);
    pub const DRIVE: Icon = base(&[
        (Tone::Fixed(120, 130, 140), "M1 7 3 5H13L15 7V12H1Z"),
        (Tone::Fixed(230, 235, 240), "M11 9H13V10.4H11Z"),
    ]);
    pub const CLOUD: Icon = base(&[(
        Tone::Fixed(0, 120, 212),
        "M4.2 13A3.4 3.4 0 0 1 3.8 6.3 4.4 4.4 0 0 1 12 6.6 3.3 3.3 0 0 1 11.8 13Z",
    )]);
    pub const NETWORK: Icon = base(&[(
        Tone::Base,
        "M5 1H11V6H8.6V8H13V10H14.5V14H10.5V10H12V9H4V10H5.5V14H1.5V10H3V8H7.4V6H5Z",
    )]);
    pub const TERMINAL: Icon = base(&[
        (Tone::Fixed(60, 60, 70), "M1 2H15V14H1Z"),
        (
            Tone::Fixed(255, 255, 255),
            "M3 5 4 4 7.5 7.5 4 11 3 10 5.5 7.5ZM8 10H12V11.3H8Z",
        ),
    ]);
    pub const CHEVRON_RIGHT: Icon =
        base(&[(Tone::Base, "M5.8 3 10.8 8 5.8 13 5 12.2 9.2 8 5 3.8Z")]);
    pub const CHEVRON_DOWN: Icon =
        base(&[(Tone::Base, "M3 5.8 8 10.8 13 5.8 12.2 5 8 9.2 3.8 5Z")]);
    pub const CHEVRON_UP: Icon =
        base(&[(Tone::Base, "M3 10.2 8 5.2 13 10.2 12.2 11 8 6.8 3.8 11Z")]);
    pub const CLOSE: Icon = base(&[(
        Tone::Base,
        "M3.7 3 8 7.3 12.3 3 13 3.7 8.7 8 13 12.3 12.3 13 8 8.7 3.7 13 3 12.3 7.3 8 3 3.7Z",
    )]);
    pub const PLUS: Icon = base(&[(
        Tone::Base,
        "M7.5 2H8.5V7.5H14V8.5H8.5V14H7.5V8.5H2V7.5H7.5Z",
    )]);
    pub const MINIMIZE: Icon = base(&[(Tone::Base, "M3 7.5H13V8.5H3Z")]);
    pub const MAXIMIZE: Icon = base(&[(Tone::Base, "M3 3H13V13H3ZM4 4V12H12V4Z")]);
    pub const RESTORE: Icon = base(&[(Tone::Base, "M3 5H11V13H3ZM4 6V12H10V6ZM5 3H13V11H12V4H5Z")]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ported_paths_parse_completely() {
        use crate::icon_data::*;
        for icon in [&NAVBACK, &REFRESH, &CUT, &COPY, &PASTE, &SETTINGS, &FOLDER] {
            for (_, data) in icon.layers {
                let polygons = flatten(data);
                assert!(!polygons.is_empty(), "{data}");
                for point in polygons.iter().flatten() {
                    assert!(
                        point.0 > -1.0 && point.0 < 17.0 && point.1 > -1.0 && point.1 < 17.0,
                        "{point:?} in {data}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_square_fills_its_pixels_and_a_hole_stays_empty() {
        let image = rasterize("M0 0H16V16H0ZM4 4H12V12H4Z", 16.0, 16);
        assert_eq!(image.pixels()[0].a(), 255);
        assert_eq!(image.pixels()[8 * 16 + 8].a(), 0);
    }
}
