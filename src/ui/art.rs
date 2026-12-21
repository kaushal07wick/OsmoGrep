//! Native rasterization of the approved artwork. Dimensions and retained buffers are bounded.
use std::{
    f64::consts::{PI, TAU},
    io::Write,
    sync::{Arc, LazyLock},
};

use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Deserialize;

const LOGO: [&[u8]; 10] = [
    b"...iiiii...",
    b".iiiiiiiii.",
    b".ii.....ii.",
    b"ii.......ii",
    b"ii.......aa",
    b"ii.......aa",
    b"ii.......ii",
    b".ii.....ii.",
    b".iiiiiiiii.",
    b"...iiiii...",
];
const BAYER: [usize; 16] = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5];

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
#[cfg_attr(test, derive(serde::Serialize))]
pub(super) enum Scene {
    #[default]
    Horizon,
    Interference,
    Life,
    Lorenz,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
#[cfg_attr(test, derive(serde::Serialize))]
pub(super) enum Kind {
    Intro,
    Orb,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(serde::Serialize))]
pub(super) struct Request {
    pub id: u32,
    pub kind: Kind,
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
    pub elapsed: u64,
    pub light: bool,
    #[serde(default)]
    pub scene: Scene,
    #[serde(default)]
    pub bright: bool,
    #[serde(default)]
    pub reduced: bool,
}

impl Request {
    pub fn valid(&self, width: u16, height: u16) -> bool {
        let dimensions = match self.kind {
            Kind::Intro => (1..=56).contains(&self.width) && (1..=26).contains(&self.height),
            Kind::Orb => self.width == 6 && self.height == 3,
        };
        dimensions
            && u32::from(self.x) + u32::from(self.width) <= u32::from(width)
            && u32::from(self.y) + u32::from(self.height) <= u32::from(height)
    }

    fn key(&self) -> Self {
        let mut key = self.clone();
        key.x = 0;
        key.y = 0;
        key.elapsed = match self.kind {
            Kind::Intro if self.elapsed >= 10_000 => {
                10_000 + (self.elapsed - 10_000) / 125 % 96 * 125
            }
            Kind::Orb => {
                if self.reduced {
                    0
                } else {
                    self.elapsed / 125 % 32 * 125
                }
            }
            _ => self.elapsed,
        };
        key
    }
}

#[derive(Default)]
enum Geometry {
    #[default]
    None,
    Life(Vec<Vec<[u8; 2]>>),
    Lorenz([Vec<[f32; 3]>; 2]),
}

#[derive(Clone, Copy)]
enum Dot {
    Empty,
    Neutral,
    Orange,
}

#[derive(Default)]
pub(super) struct Artwork {
    noise: Vec<f32>,
    geometry: Geometry,
    scene: Scene,
    depth: Vec<f32>,
    dots: Vec<Dot>,
    rgba: Vec<u8>,
    size: (usize, usize),
    settled: bool,
    last: Option<(Request, Arc<String>)>,
}

fn smooth(a: f64, b: f64, t: f64) -> f64 {
    let x = ((t - a) / (b - a)).clamp(0.0, 1.0);
    x * x * x * (x * (x * 6.0 - 15.0) + 10.0)
}
fn fract(value: f64) -> f64 {
    value - value.floor()
}
fn pixel(x: f64, y: f64) -> u8 {
    let row = ((y + 1.0) * 5.0).floor();
    let column = ((x / 1.1 + 1.0) * 5.5).floor();
    if row < 0.0 || column < 0.0 {
        return b'.';
    }
    LOGO.get(row as usize)
        .and_then(|line| line.get(column as usize))
        .copied()
        .unwrap_or(b'.')
}

fn lorenz(delta: f64) -> Vec<[f32; 3]> {
    let (mut x, mut y, mut z) = (0.1 + delta, 0.0, 0.0);
    // Ten seconds at 1,600 samples per second, starting at sample 18,000.
    const LENGTH: usize = 18_000 + 10 * 1_600;
    let mut points = Vec::with_capacity(LENGTH);
    let f = |a: f64, b: f64, c: f64| [10.0 * (b - a), a * (28.0 - c) - b, a * b - 8.0 * c / 3.0];
    let dt = 0.005;
    for i in 0..5_000 + LENGTH {
        let a = f(x, y, z);
        let b = f(
            x + a[0] * dt / 2.0,
            y + a[1] * dt / 2.0,
            z + a[2] * dt / 2.0,
        );
        let c = f(
            x + b[0] * dt / 2.0,
            y + b[1] * dt / 2.0,
            z + b[2] * dt / 2.0,
        );
        let d = f(x + c[0] * dt, y + c[1] * dt, z + c[2] * dt);
        x += dt * (a[0] + 2.0 * b[0] + 2.0 * c[0] + d[0]) / 6.0;
        y += dt * (a[1] + 2.0 * b[1] + 2.0 * c[1] + d[1]) / 6.0;
        z += dt * (a[2] + 2.0 * b[2] + 2.0 * c[2] + d[2]) / 6.0;
        if i >= 5_000 {
            points.push([
                (x / 22.0) as f32,
                (-(z - 25.0) / 25.0) as f32,
                (y / 30.0) as f32,
            ]);
        }
    }
    points
}

fn life() -> Vec<Vec<[u8; 2]>> {
    let mut cells = [0u8; 76 * 44];
    for (x, y) in [
        (24, 0),
        (22, 1),
        (24, 1),
        (12, 2),
        (13, 2),
        (20, 2),
        (21, 2),
        (34, 2),
        (35, 2),
        (11, 3),
        (15, 3),
        (20, 3),
        (21, 3),
        (34, 3),
        (35, 3),
        (0, 4),
        (1, 4),
        (10, 4),
        (16, 4),
        (20, 4),
        (21, 4),
        (0, 5),
        (1, 5),
        (10, 5),
        (14, 5),
        (16, 5),
        (17, 5),
        (22, 5),
        (24, 5),
        (10, 6),
        (16, 6),
        (24, 6),
        (11, 7),
        (15, 7),
        (12, 8),
        (13, 8),
    ] {
        cells[(y + 6) * 76 + x + 5] = 1;
    }
    let mut states = Vec::with_capacity(240);
    for _ in 0..240 {
        let mut alive = Vec::new();
        let mut next = [0u8; 76 * 44];
        for y in 1..43 {
            for x in 1..75 {
                let at = y * 76 + x;
                if cells[at] != 0 {
                    alive.push([x as u8, y as u8]);
                }
                let n = cells[at - 77]
                    + cells[at - 76]
                    + cells[at - 75]
                    + cells[at - 1]
                    + cells[at + 1]
                    + cells[at + 75]
                    + cells[at + 76]
                    + cells[at + 77];
                next[at] = u8::from(n == 3 || cells[at] != 0 && n == 2);
            }
        }
        states.push(alive);
        cells = next;
    }
    states
}

const SEGMENTS: usize = 384;
const SAMPLES: usize = 144;
// Braille uses the same mesh at one third of the samples on each axis.
const BRAILLE_BITS: [[u8; 2]; 4] = [[1, 8], [2, 16], [4, 32], [64, 128]];

fn braille(mask: u8) -> char {
    char::from_u32(0x2800 + u32::from(mask)).unwrap()
}

struct Ink {
    neutral: [f64; 3],
    orange: [f64; 3],
    gain: f64,
    phase: f64,
    morphing: bool,
}

impl Ink {
    fn warmth(&self, dot: Dot, x: f64, y: f64) -> f64 {
        if self.morphing {
            return f64::from(u8::from(matches!(dot, Dot::Orange)));
        }
        let delta = y.atan2(x) - self.phase;
        (1.0 - delta.sin().atan2(delta.cos()).abs() / 0.32)
            .max(0.0)
            .powf(0.4)
    }

    fn color(&self, warm: f64) -> ([f64; 3], f64) {
        let rgb = std::array::from_fn(|c| self.neutral[c] * (1.0 - warm) + self.orange[c] * warm);
        (rgb, (self.gain + warm * 0.24).min(1.0))
    }
}

// Store the ring and its cross section separately instead of 55,296 expanded vertices.
struct Segment {
    cos: f64,
    sin: f64,
    center: f64,
    radius: f64,
}

static RING: LazyLock<[Segment; SEGMENTS]> = LazyLock::new(|| {
    std::array::from_fn(|u| {
        let angle = u as f64 / SEGMENTS as f64 * TAU;
        let (cos, sin) = (angle.cos(), angle.sin());
        let (mut inner, mut outer): (f64, f64) = (1.5, 0.0);
        for i in 0..256 {
            let r = i as f64 / 256.0 * 1.5;
            if pixel(cos * r, sin * r) != b'.' {
                inner = inner.min(r);
                outer = r;
            }
        }
        Segment {
            cos,
            sin,
            center: (outer + inner) / 2.0,
            radius: (outer - inner) / 2.0,
        }
    })
});

static PROFILE: LazyLock<[(f64, f32, f32); SAMPLES]> = LazyLock::new(|| {
    std::array::from_fn(|v| {
        let b = v as f64 / SAMPLES as f64 * TAU;
        (
            b.cos(),
            (0.16 * b.sin()) as f32,
            (0.35 + 0.5 * b.sin().max(0.0)) as f32,
        )
    })
});

impl Artwork {
    pub fn clear(&mut self) {
        #[cfg(target_os = "macos")]
        let finished_intro = self.size != (0, 0);
        *self = Self::default();
        // Only after leaving the intro, give back the temporary raster and PNG pages.
        #[cfg(target_os = "macos")]
        if finished_intro {
            unsafe extern "C" {
                fn malloc_zone_pressure_relief(zone: *mut libc::c_void, goal: usize) -> usize;
            }
            // SAFETY: Darwin accepts a null zone for all zones and zero for unused pages.
            unsafe {
                malloc_zone_pressure_relief(std::ptr::null_mut(), 0);
            }
        }
    }

    fn prepare(&mut self, scene: Scene, morphing: bool, points: usize) {
        if !morphing {
            self.noise = Vec::new();
            self.geometry = Geometry::None;
            return;
        }
        if self.noise.len() != points {
            self.noise = (0..points)
                .map(|i| fract((i as f64 * 127.1 + 311.7).sin() * 43758.5453) as f32)
                .collect();
        }
        if self.scene != scene || matches!(self.geometry, Geometry::None) {
            self.geometry = Geometry::None;
            self.geometry = match scene {
                Scene::Life => Geometry::Life(life()),
                Scene::Lorenz => Geometry::Lorenz([lorenz(0.0), lorenz(0.00001)]),
                _ => Geometry::None,
            };
            self.scene = scene;
        }
    }

    fn target(&self, i: usize, seconds: f64) -> [f32; 6] {
        let count = self.noise.len() as f64;
        let (q, n) = (i as f64 / count, self.noise[i] as f64);
        let (x, y, z, shade, warm, alpha) = match self.scene {
            Scene::Horizon if q < 0.73 => {
                let r = 0.51 + n.powf(0.65) * 0.85;
                let a = q / 0.73 * TAU * 31.0 + seconds * (0.3 + 1.1 / (r * r));
                let (x, yy) = (r * a.cos(), r * a.sin());
                let (y, z) = (yy * 0.23, yy * 0.95);
                (
                    x,
                    y,
                    z,
                    0.28 + 0.6 * (1.0 - (r - 0.51) / 0.85),
                    ((0.86 - r) * 3.0).clamp(0.0, 1.0),
                    if x * x + y * y < 0.205 && z < 0.0 {
                        0.0
                    } else {
                        0.8
                    },
                )
            }
            Scene::Horizon => {
                let a = (q - 0.73) / 0.27 * TAU;
                let r = 0.46 + n * 0.065;
                (
                    a.cos() * r,
                    a.sin() * r,
                    0.08,
                    0.35 + 0.6 * (a - seconds * 0.5).sin().max(0.0).powi(3),
                    0.18,
                    1.0,
                )
            }
            Scene::Interference => {
                let cols = (count * 2.5).sqrt().ceil();
                let rows = (count / cols).ceil();
                let x = (i as f64 % cols / (cols - 1.0) - 0.5) * 2.5;
                let y = ((i as f64 / cols).floor() / (rows - 1.0) - 0.5) * 1.8;
                let wave = (17.0 * (x + 0.7).hypot(y - 0.28) - 3.0 * seconds).sin()
                    + (17.0 * (x + 0.7).hypot(y + 0.28) - 3.0 * seconds).sin();
                (
                    x,
                    y,
                    wave * 0.115,
                    0.35 + 0.3 * (1.0 + wave / 2.0),
                    (wave.abs() / 2.0).powi(5) * 0.7,
                    1.0,
                )
            }
            Scene::Life => {
                let Geometry::Life(states) = &self.geometry else {
                    unreachable!()
                };
                let alive = &states[(seconds * 18.0).floor() as usize % 240];
                let cell = alive[i % alive.len()];
                let face = i / alive.len();
                (
                    (f64::from(cell[0]) / 75.0 - 0.5) * 2.6 + (n - 0.5) * 0.025,
                    (f64::from(cell[1]) / 43.0 - 0.5) * 1.5 + (fract(n * 97.0) - 0.5) * 0.025,
                    (face % 3) as f64 * 0.025 - 0.025,
                    0.4 + 0.4 * fract(n * 13.0),
                    if cell[0] > 34 { 0.8 } else { 0.0 },
                    1.0,
                )
            }
            Scene::Lorenz => {
                let Geometry::Lorenz(paths) = &self.geometry else {
                    unreachable!()
                };
                let age = (i / 2) as f64 / (count / 2.0);
                let end = 18_000 + (seconds * 1600.0).floor() as usize % 36_000;
                let p = paths[i % 2][end - (age * 16000.0).floor() as usize];
                (
                    f64::from(p[0]) + (n - 0.5) * 0.008,
                    f64::from(p[1]) + (fract(n * 19.0) - 0.5) * 0.008,
                    f64::from(p[2]),
                    0.35 + 0.6 * (1.0 - age),
                    if i % 2 != 0 { 0.78 } else { 0.0 },
                    0.3 + 0.65 * (1.0 - age),
                )
            }
        };
        [
            x as f32,
            y as f32,
            z as f32,
            shade as f32,
            warm as f32,
            alpha as f32,
        ]
    }

    fn raster(&mut self, request: &Request, text: bool) -> Ink {
        let detail = if text { 1 } else { 6 };
        let width = usize::from(request.width) * 2 * detail;
        let height = usize::from(request.height) * 4 * detail;
        let step = if text { 3 } else { 1 };
        let points = SEGMENTS * SAMPLES / (step * step);
        let stride = if text { width } else { width / 2 };
        let samples = stride * if text { height } else { height / 2 };
        if self.size != (width, height) {
            self.depth = Vec::new();
            self.dots = vec![Dot::Empty; samples];
            self.size = (width, height);
            self.settled = false;
        }
        let t = (request.elapsed as f64 / 10_000.0).clamp(0.0, 1.0);
        let morph = smooth(0.12, 0.38, t) * (1.0 - smooth(0.64, 0.94, t));
        if request.elapsed < 10_000 || !self.settled {
            self.prepare(request.scene, morph > 0.0, points);
            self.depth.resize(samples, f32::NEG_INFINITY);
            self.depth.fill(f32::NEG_INFINITY);
            self.dots.fill(Dot::Empty);
            let turns = smooth(0.07, 0.38, t) + smooth(0.64, 0.95, t);
            let yaw = if turns == 2.0 { 0.0 } else { TAU * turns };
            let pitch = 0.15 * yaw.sin()
                + morph
                    * match request.scene {
                        Scene::Horizon => 0.0,
                        Scene::Interference => 1.02,
                        Scene::Life => 0.24,
                        Scene::Lorenz => -0.1,
                    };
            let (cy, sy, cx, sx) = (yaw.cos(), yaw.sin(), pitch.cos(), pitch.sin());
            let scale = 0.6
                * (1.0 + 0.025 * (TAU * t).sin() * morph)
                * (width as f64 / 2.7).min(height as f64 / 2.5);
            let curl = 0.18 * (PI * morph).sin() * (PI * t).sin();
            let mix = |a: f32, b: f32| f64::from(a) * (1.0 - morph) + f64::from(b) * morph;
            let (ring, profile) = (&*RING, &*PROFILE);
            let per_segment = SAMPLES / step;
            for i in 0..points {
                let segment = &ring[i / per_segment * step];
                let (cos, z, shade) = profile[i % per_segment * step];
                let r = segment.center + segment.radius * cos;
                let (rx, ry) = (segment.cos * r, segment.sin * r);
                let target = if morph > 0.0 {
                    self.target(i, request.elapsed as f64 / 1000.0)
                } else {
                    [0.0; 6]
                };
                let mx = mix(rx as f32, target[0]);
                let my = mix(ry as f32, target[1]);
                let (x, y) = if curl == 0.0 {
                    (mx, my)
                } else {
                    let angle = curl * (i as f64 * 2.399963).sin();
                    (
                        mx * angle.cos() - my * angle.sin(),
                        mx * angle.sin() + my * angle.cos(),
                    )
                };
                let z = mix(z, target[2]);
                let xx = x * cy + z * sy;
                let zz = z * cy - x * sy;
                let yy = y * cx - zz * sx;
                let rotated_z = y * sx + zz * cx;
                let perspective = 4.0 / (4.0 - rotated_z);
                let px = (width as f64 / 2.0 + xx * scale * perspective).floor() as i64;
                let py = (height as f64 / 2.0 + yy * scale * perspective).floor() as i64;
                let alpha = mix(1.0, target[5]);
                if alpha < 0.05 {
                    continue;
                }
                let illumination = (mix(shade, target[3]) * alpha) as f32;
                let mut plot = |x: usize, y: usize| {
                    let at = y * stride + x;
                    if rotated_z <= f64::from(self.depth[at]) {
                        return;
                    }
                    self.depth[at] = rotated_z as f32;
                    let threshold = (BAYER[(y % 4) * 4 + x % 4] as f32 + 0.5) / 16.0;
                    // Even a discarded foreground sample occludes dots behind it.
                    self.dots[at] = if illumination <= threshold {
                        Dot::Empty
                    } else if morph > 0.0
                        && mix(u8::from(pixel(rx, ry) == b'a') as f32, target[4]) > 0.45
                    {
                        Dot::Orange
                    } else {
                        Dot::Neutral
                    };
                };
                if text {
                    for y in py..=py + 1 {
                        for x in px..=px + 1 {
                            if (x as usize) < width && (y as usize) < height {
                                plot(x as usize, y as usize);
                            }
                        }
                    }
                } else {
                    // Only the even x/y sample of each projected 2x2 square reaches the PNG.
                    let x = (px + 1).div_euclid(2) as usize;
                    let y = (py + 1).div_euclid(2) as usize;
                    if x < stride && y < height / 2 {
                        plot(x, y);
                    }
                }
            }
            self.settled = request.elapsed >= 10_000;
            if self.settled {
                self.noise = Vec::new();
                self.depth = Vec::new();
                self.geometry = Geometry::None;
            }
        }
        let gain = 0.66
            + if request.bright {
                0.30 * (1.0 - smooth(0.82, 1.0, t))
            } else {
                0.0
            };
        let phase = ((request.elapsed.saturating_sub(10_000) / 125 % 96) as f64) / 96.0 * TAU;
        let (neutral, orange) = if request.light {
            ([65.0, 63.0, 59.0], [190.0, 65.0, 10.0])
        } else {
            ([205.0, 198.0, 185.0], [255.0, 110.0, 24.0])
        };
        Ink {
            neutral,
            orange,
            gain,
            phase,
            morphing: morph > 0.0,
        }
    }

    pub(super) fn intro_rows(&mut self, request: &Request) -> Vec<String> {
        use std::fmt::Write;
        let ink = self.raster(request, true);
        let (width, height) = self.size;
        let mut rows = Vec::with_capacity(height / 4);
        for y in (0..height).step_by(4) {
            let mut line = String::new();
            let mut last = None;
            for x in (0..width).step_by(2) {
                let mut mask = 0u8;
                let mut warmth = 0.0;
                for (dy, bits) in BRAILLE_BITS.iter().enumerate() {
                    for (dx, bit) in bits.iter().enumerate() {
                        let dot = self.dots[(y + dy) * width + x + dx];
                        if !matches!(dot, Dot::Empty) {
                            mask |= bit;
                            warmth += ink.warmth(
                                dot,
                                (x + dx) as f64 - width as f64 / 2.0,
                                (y + dy) as f64 - height as f64 / 2.0,
                            );
                        }
                    }
                }
                if mask == 0 {
                    line.push(' ');
                    continue;
                }
                let (rgb, level) = ink.color(warmth / f64::from(mask.count_ones()));
                // A terminal glyph has a solid foreground, unlike a PNG dot.
                let color = rgb.map(|v| {
                    let c = if request.light {
                        250.0 - (250.0 - v) * level
                    } else {
                        v * level
                    };
                    c.round() as u8
                });
                if last != Some(color) {
                    let [r, g, b] = color;
                    write!(line, "\x1b[38;2;{r};{g};{b}m").unwrap();
                    last = Some(color);
                }
                line.push(braille(mask));
            }
            line.push_str("\x1b[0m");
            rows.push(line);
        }
        rows
    }

    fn intro(&mut self, request: &Request) -> Result<Vec<u8>, png::EncodingError> {
        let ink = self.raster(request, false);
        let (width, height) = self.size;
        let stride = width / 2;
        // A row of dots and a transparent spacer row are enough to stream the PNG.
        self.rgba.resize(width * 2 * 4, 0);
        let mut png = Vec::new();
        let mut writer = png_encoder(&mut png, width as u32, height as u32, png::ColorType::Rgba)
            .write_header()?;
        let mut stream = writer.stream_writer()?;
        for y in (0..height).step_by(2) {
            self.rgba.fill(0);
            for x in (0..width).step_by(2) {
                let dot = self.dots[(y / 2) * stride + x / 2];
                if matches!(dot, Dot::Empty) {
                    continue;
                }
                let warm = ink.warmth(
                    dot,
                    x as f64 - width as f64 / 2.0,
                    y as f64 - height as f64 / 2.0,
                );
                let (rgb, level) = ink.color(warm);
                // Dithering selects the dots. The terminal applies their opacity once.
                let dot = &mut self.rgba[x * 4..][..4];
                dot[..3].copy_from_slice(&rgb.map(|c| c.round() as u8));
                dot[3] = (level * 255.0).round() as u8;
            }
            stream.write_all(&self.rgba)?;
        }
        stream.finish()?;
        writer.finish()?;
        Ok(png)
    }

    fn orb(&mut self, request: &Request) {
        if self.size != (0, 0) {
            self.clear();
        }
        self.rgba.resize(36 * 36 * 4, 0);
        self.rgba.fill(0);
        let frame = if request.reduced {
            0
        } else {
            request.elapsed / 125 % 32
        };
        let angle = frame as f64 * PI / 16.0;
        for y in (0..36).step_by(2) {
            for x in (0..36).step_by(2) {
                let u = (x as f64 - 17.5) / 16.0;
                let v = (y as f64 - 17.5) / 16.0;
                let r = u * u + v * v;
                if r >= 1.0 {
                    continue;
                }
                let z = (1.0 - r).sqrt();
                let longitude = u.atan2(z) + angle;
                let latitude = v.asin();
                let ribbons = 0.55
                    + 0.45
                        * (longitude * 5.0 + latitude * 3.0 + (latitude * 4.0 + angle).sin() * 0.4)
                            .sin()
                            .powi(2);
                let lightness = ((0.3 + z * 0.5 - u * 0.24 - v * 0.22) * ribbons).max(0.08);
                if lightness < 0.2 + ((x * 13 + y * 7) % 17) as f64 / 17.0 * 0.32 {
                    continue;
                }
                let shade = if request.light {
                    170.0 - lightness * 105.0
                } else {
                    55.0 + lightness * 145.0
                }
                .round() as u8;
                let at = (y * 36 + x) * 4;
                let dot = if request.light {
                    [shade, shade, shade, 255]
                } else {
                    [
                        shade,
                        shade.saturating_sub(8),
                        shade.saturating_sub(19),
                        255,
                    ]
                };
                self.rgba[at..at + 4].copy_from_slice(&dot);
            }
        }
    }

    pub(super) fn orb_rows(&mut self, request: &Request) -> [String; 3] {
        self.orb(request);
        let mut masks = [[0u8; 6]; 3];
        for y in (0..36).step_by(2) {
            for x in (0..36).step_by(2) {
                if self.rgba[(y * 36 + x) * 4 + 3] != 0 {
                    masks[y / 12][x / 6] |= BRAILLE_BITS[y / 3 % 4][x / 3 % 2];
                }
            }
        }
        masks.map(|row| row.into_iter().map(braille).collect())
    }

    pub fn image(&mut self, request: &Request) -> Result<Arc<String>, String> {
        if !request.valid(u16::MAX, u16::MAX) {
            return Err("Invalid native artwork dimensions".into());
        }
        let key = request.key();
        if let Some((cached, value)) = &self.last {
            if cached == &key {
                return Ok(value.clone());
            }
        }
        let png = match request.kind {
            Kind::Intro => self.intro(&key).map_err(|err| err.to_string())?,
            Kind::Orb => {
                self.orb(&key);
                encode_png(&self.rgba, 36, 36, png::ColorType::Rgba)?
            }
        };
        let sequence = Arc::new(kitty_graphic(
            &png,
            request.id,
            request.width,
            request.height,
        ));
        self.last = Some((key, sequence.clone()));
        Ok(sequence)
    }
}

pub(super) fn encode_png(
    pixels: &[u8],
    width: u32,
    height: u32,
    color: png::ColorType,
) -> Result<Vec<u8>, String> {
    let mut png = Vec::new();
    png_encoder(&mut png, width, height, color)
        .write_header()
        .and_then(|mut writer| writer.write_image_data(pixels))
        .map_err(|e| e.to_string())?;
    Ok(png)
}

pub(super) fn png_encoder(
    png: &mut Vec<u8>,
    width: u32,
    height: u32,
    color: png::ColorType,
) -> png::Encoder<'static, &mut Vec<u8>> {
    let mut encoder = png::Encoder::new(png, width, height);
    encoder.set_color(color);
    encoder.set_compression(png::Compression::Fast);
    encoder.set_filter(png::FilterType::NoFilter);
    encoder
}

pub(super) fn kitty_graphic(png: &[u8], id: u32, columns: u16, rows: u16) -> String {
    let header = format!("a=T,f=100,i={id},c={columns},r={rows},C=1,q=2");
    kitty_chunks(png, &header).collect()
}

// 3072 raw bytes produce one 4096-byte Kitty payload without intermediate padding.
pub(super) fn kitty_chunks<'a>(
    png: &'a [u8],
    header: &'a str,
) -> impl Iterator<Item = String> + 'a {
    png.chunks(3072).enumerate().map(move |(i, chunk)| {
        let mut sequence = String::with_capacity(chunk.len().div_ceil(3) * 4 + 96);
        sequence.push_str("\x1b_G");
        if i == 0 {
            sequence.push_str(header);
            sequence.push(',');
        }
        sequence.push_str(if (i + 1) * 3072 < png.len() {
            "m=1;"
        } else {
            "m=0;"
        });
        STANDARD.encode_string(chunk, &mut sequence);
        sequence.push_str("\x1b\\");
        sequence
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    #[derive(Deserialize)]
    struct Case {
        request: Request,
        rgba_sha256: String,
        text_sha256: String,
    }

    fn retained(art: &Artwork) -> usize {
        art.noise.capacity() * 4
            + art.depth.capacity() * 4
            + art.dots.capacity() * std::mem::size_of::<Dot>()
            + art.rgba.capacity()
            + art.last.as_ref().map_or(0, |(_, value)| value.capacity())
            + match &art.geometry {
                Geometry::None => 0,
                Geometry::Lorenz(paths) => paths
                    .iter()
                    .map(|p| p.capacity() * std::mem::size_of::<[f32; 3]>())
                    .sum(),
                Geometry::Life(states) => {
                    states.capacity() * std::mem::size_of::<Vec<[u8; 2]>>()
                        + states.iter().map(|s| s.capacity() * 2).sum::<usize>()
                }
            }
    }

    #[test]
    fn text_art_matches_the_original_renderer() {
        let cases: Vec<Case> =
            serde_json::from_str(include_str!("../../terminal-ui/fixtures/native-art.json"))
                .unwrap();
        let mut art = Artwork::default();
        for case in cases {
            let rows = match case.request.kind {
                Kind::Intro => art.intro_rows(&case.request).join("\n"),
                Kind::Orb => art.orb_rows(&case.request).join("\n"),
            };
            assert_eq!(
                hex::encode(Sha256::digest(rows)),
                case.text_sha256,
                "{:?}",
                case.request
            );
        }
    }

    #[test]
    fn native_art_matches_approved_rgba_and_bounds_its_buffers() {
        let cases: Vec<Case> =
            serde_json::from_str(include_str!("../../terminal-ui/fixtures/native-art.json"))
                .unwrap();
        assert_eq!(cases.len(), 160);
        let mut art = Artwork::default();
        for case in &cases {
            let png = decode_kitty_png(&art.image(&case.request).unwrap());
            let pixels = image::load_from_memory(&png).unwrap();
            assert_eq!(
                hex::encode(Sha256::digest(pixels.as_rgba8().unwrap().as_raw())),
                case.rgba_sha256,
                "{:?}",
                case.request
            );
            assert!(
                retained(&art) <= 2 * 1024 * 1024,
                "Native artwork buffers exceeded their budget: {}",
                retained(&art)
            );
            if case.request.kind == Kind::Intro && case.request.elapsed >= 10_000 {
                assert!(
                    retained(&art) < 512 * 1024,
                    "Settled artwork retained discarded scene geometry"
                );
            }
            if case.request.kind == Kind::Orb {
                assert!(
                    retained(&art) < 64 * 1024,
                    "Small orb retained intro buffers"
                );
            }
        }
        let replay = cases
            .iter()
            .find(|case| {
                case.request.kind == Kind::Intro
                    && case.request.scene == Scene::Lorenz
                    && case.request.width == 56
                    && case.request.light
                    && case.request.elapsed == 5000
            })
            .unwrap();
        let png = decode_kitty_png(&art.image(&replay.request).unwrap());
        let pixels = image::load_from_memory(&png).unwrap();
        assert_eq!(
            hex::encode(Sha256::digest(pixels.as_rgba8().unwrap().as_raw())),
            replay.rgba_sha256
        );
        art.clear();
        assert_eq!(retained(&art), 0);
    }

    fn decode_kitty_png(sequence: &str) -> Vec<u8> {
        let encoded = sequence
            .split("\x1b_G")
            .skip(1)
            .map(|chunk| chunk.split_once(';').unwrap().1.trim_end_matches("\x1b\\"))
            .collect::<String>();
        STANDARD.decode(encoded).unwrap()
    }

    #[test]
    fn artwork_transmits_straight_alpha_and_clears_previous_dots() {
        let cases: Vec<Case> =
            serde_json::from_str(include_str!("../../terminal-ui/fixtures/native-art.json"))
                .unwrap();
        let mut art = Artwork::default();
        for case in cases.iter().filter(|case| {
            let req = &case.request;
            req.kind == Kind::Orb || (req.scene == Scene::Horizon && req.width == 40)
        }) {
            let req = &case.request;
            let sequence = art.image(req).unwrap();
            assert!(sequence.starts_with("\x1b_Ga=T,f=100,"));
            let wrapped = crate::ui::terminal::graphic_at(&sequence, true, (4, 3), 1, 2);
            let forwarded = wrapped
                .strip_prefix("\x1bPtmux;")
                .unwrap()
                .strip_suffix("\x1b\\")
                .unwrap()
                .replace("\x1b\x1b", "\x1b");
            assert_eq!(forwarded, format!("\x1b7\x1b[6;6H{sequence}\x1b8"));
            let png = decode_kitty_png(&sequence);
            let image = image::load_from_memory(&png).unwrap();
            let rgba = image.as_rgba8().expect("straight RGBA8 artwork");
            assert_eq!(hex::encode(Sha256::digest(rgba.as_raw())), case.rgba_sha256);
            assert_eq!(rgba.get_pixel(0, 0).0, [0; 4]);
            assert_eq!(
                rgba.get_pixel(rgba.width() - 1, rgba.height() - 1).0,
                [0; 4]
            );
            assert!(rgba.pixels().any(|p| p[3] != 0));
            for (x, y, p) in rgba.enumerate_pixels() {
                if x % 2 != 0 || y % 2 != 0 || p[3] == 0 {
                    assert_eq!(p.0, [0; 4]);
                } else if req.kind == Kind::Orb {
                    assert_eq!(p[3], 255);
                }
            }
            if req.kind == Kind::Intro && req.elapsed >= 10_000 {
                assert_eq!(
                    rgba.get_pixel(rgba.width() / 2, rgba.height() / 2).0,
                    [0; 4]
                );
                let ink = if req.light {
                    [65, 63, 59, 168]
                } else {
                    [205, 198, 185, 168]
                };
                assert!(rgba.pixels().any(|p| p.0 == ink));
            }
        }
    }

    #[test]
    fn native_art_rejects_unbounded_requests_and_preserves_png_pixels() {
        let cases: Vec<Case> =
            serde_json::from_str(include_str!("../../terminal-ui/fixtures/native-art.json"))
                .unwrap();
        let mut request = cases[0].request.clone();
        let mut art = Artwork::default();
        assert!(request.valid(6, 3));
        assert!(!request.valid(5, 3));
        request.width = u16::MAX;
        assert!(art.image(&request).is_err());
        assert_eq!(retained(&art), 0);
        request = cases[0].request.clone();
        let sequence = art.image(&request).unwrap();
        let png = decode_kitty_png(&sequence);
        let pixels = image::load_from_memory(&png).unwrap().to_rgba8();
        assert_eq!(pixels.dimensions(), (36, 36));
        assert_eq!(
            hex::encode(Sha256::digest(pixels.as_raw())),
            cases[0].rgba_sha256
        );
        assert!(Arc::ptr_eq(&art.image(&request).unwrap(), &sequence));
        request.elapsed = u64::MAX;
        assert!(art.image(&request).is_ok());
        request.reduced = true;
        assert_eq!(art.image(&request).unwrap(), sequence);
    }
}
