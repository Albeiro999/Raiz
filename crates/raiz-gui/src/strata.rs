//! El corte de tierra de la página «Disco»: capas, piedras y cómo se reparte el sitio entre ellas.
//!
//! Es un diagrama de áreas: el grueso de una capa y el área de una piedra son lo que ocupan. Lo
//! irregular de los bordes nunca se sale de su hueco.
//!
//! Un [`Scene`] dice dónde va cada cosa. Al cambiar de uno a otro ([`Shift`]) lo que está en los dos se
//! desliza de un sitio al otro, y al entrar en algo o salir de ello se mueve todo como con una lupa.

use std::f32::consts::TAU;

use egui::epaint::{Mesh, Vertex};
use egui::{Color32, Pos2, Rangef, Rect, Vec2, lerp, pos2, vec2};
use raiz_core::disk::{Ground, Layer, Stone};

use crate::garden::{Leaf, Plant, Rng, Roots, Vigor, disc, ease_out, leaf, ribbon};
use crate::theme::{self, Palette, Soil, hex};

/// Los colores de una capa: su tierra y sus piedras. Sobre los dos se lee la letra clara.
#[derive(Clone, Copy, Debug)]
pub struct Tone {
    pub earth: Color32,
    pub stone: Color32,
}

impl Tone {
    /// La tierra, arriba y abajo de su franja, y la línea que la separa de la de encima.
    fn shades(self) -> [Color32; 3] {
        let dim = |k| self.earth.lerp_to_gamma(Color32::BLACK, k);
        [self.earth.lerp_to_gamma(self.stone, 0.22), dim(0.12), dim(0.42)]
    }
}

/// Mantillo, arcilla, pizarra, ocre, ceniza, malaquita, turba y roca. `None`: lo que falta por mirar.
pub fn tone(layer: Option<Layer>, dark: bool) -> Tone {
    let (d, l) = match layer {
        Some(Layer::Yours) => ((0x394426, 0x505F36), (0x495832, 0x58673A)),
        Some(Layer::Programs) => ((0x5C3524, 0x7B4A34), (0x70442F, 0x87553D)),
        Some(Layer::Games) => ((0x48293A, 0x68405A), (0x63405A, 0x7D5573)),
        Some(Layer::Data) => ((0x56401B, 0x715527), (0x674C22, 0x7A5C2B)),
        Some(Layer::Trash) => ((0x423F3C, 0x5C5852), (0x514D47, 0x645F59)),
        Some(Layer::Kept) => ((0x22443D, 0x335F55), (0x2F574E, 0x3C6B5E)),
        Some(Layer::Other) => ((0x4C3826, 0x6A513A), (0x5F4934, 0x755C44)),
        Some(Layer::Windows) => ((0x29384A, 0x3F5268), (0x3B4D62, 0x4E647C)),
        None => ((0x15100C, 0x241B15), (0x3A3029, 0x4A3E35)),
    };
    let (earth, stone) = if dark { d } else { l };
    Tone { earth: hex(earth), stone: hex(stone) }
}

/// La letra de los tamaños: la atenuada de siempre no llega a leerse sobre las piedras.
pub fn quiet(s: &Soil) -> Color32 {
    s.dim.lerp_to_gamma(s.text, 0.75)
}

/// Lo que se aclara una piedra al señalarla.
const LIT: f32 = 0.05;

/// Reparte un rectángulo: a cada parte, un trozo tan grande como lo que le toca y lo más cuadrado que
/// se pueda. Sale mejor si van de mayor a menor.
pub fn share(area: Rect, parts: &[f64]) -> Vec<Rect> {
    let total: f64 = parts.iter().sum();
    let mut out = Vec::with_capacity(parts.len());
    let mut left = area;
    if total <= 0.0 || !area.is_positive() {
        return vec![Rect::from_min_size(area.min, Vec2::ZERO); parts.len()];
    }
    let scale = f64::from(area.area()) / total;
    while out.len() < parts.len() {
        let rest = &parts[out.len()..];
        // Cada tanda va pegada al lado corto, y crece mientras así sus trozos sean más cuadrados.
        let wide = left.width() >= left.height();
        let side = f64::from(if wide { left.height() } else { left.width() }).max(1e-3);
        let (mut n, mut sum, mut big, mut small, mut worst) = (0, 0.0, 0.0f64, f64::INFINITY, f64::INFINITY);
        for part in rest {
            let a = (part * scale).max(1e-9);
            let (s, b, m) = (sum + a, big.max(a), small.min(a));
            let shape = (side * side * b / (s * s)).max(s * s / (side * side * m));
            if n > 0 && shape > worst {
                break;
            }
            (n, sum, big, small, worst) = (n + 1, s, b, m, shape);
        }
        let thick = (sum / side) as f32;
        let mut at = if wide { left.top() } else { left.left() };
        for part in &rest[..n] {
            let len = ((part * scale).max(1e-9) / sum * side) as f32;
            out.push(if wide { Rect::from_min_size(pos2(left.left(), at), vec2(thick, len)) } else { Rect::from_min_size(pos2(at, left.top()), vec2(len, thick)) });
            at += len;
        }
        if wide {
            left.min.x += thick;
        } else {
            left.min.y += thick;
        }
    }
    out
}

/// Una piedra que llena su hueco: redondeada, algo irregular y más clara por arriba.
pub fn stone(mesh: &mut Mesh, r: Rect, seed: u64, color: Color32, alpha: f32, feather: f32) {
    if r.width() < 1.0 || r.height() < 1.0 || alpha < 0.02 {
        return;
    }
    let mut rng = Rng::new(seed);
    // Cada una con su tono: así se distinguen las que se tocan.
    let color = if rng.unit() < 0.5 { color.lerp_to_gamma(Color32::BLACK, rng.range(0.0, 0.07)) } else { color.lerp_to_gamma(Color32::WHITE, rng.range(0.0, 0.03)) };
    let (light, shade) = (color.lerp_to_gamma(Color32::WHITE, 0.045), color.lerp_to_gamma(Color32::BLACK, 0.16));
    let (c, half) = (r.center(), r.size() / 2.0);
    let n = (((r.width() + r.height()) / 5.0) as usize).clamp(16, 96);
    let (a, b, p, q) = (rng.range(0.004, 0.016), rng.range(0.002, 0.009), rng.range(0.0, TAU), rng.range(0.0, TAU));
    // Cuanto más grande, más cuadrada: el redondeo de la esquina no crece con ella.
    let round = 2.0 / (3.0 + half.min_elem() / 9.0).min(9.0);
    let outline: Vec<Vec2> = (0..n)
        .map(|i| {
            let t = i as f32 / n as f32 * TAU;
            let (s, co) = t.sin_cos();
            let k = 1.0 - a - b + a * (2.0 * t + p).sin() + b * (5.0 * t + q).sin();
            vec2(half.x * co.abs().powf(round).copysign(co), half.y * s.abs().powf(round).copysign(s)) * k
        })
        .collect();
    let shadow = Color32::from_black_alpha(46);
    for (off, fill) in [(vec2(0.0, 1.6), Some(shadow)), (Vec2::ZERO, None)] {
        let base = mesh.vertices.len() as u32;
        let tint = |d: Vec2| fill.unwrap_or_else(|| light.lerp_to_gamma(shade, (d.y / half.y + 1.0) / 2.0)).gamma_multiply(alpha);
        mesh.vertices.push(Vertex::untextured(c + off, tint(Vec2::ZERO)));
        for d in &outline {
            let out = d.normalized() * feather;
            mesh.vertices.push(Vertex::untextured(c + off + *d - out, tint(*d)));
            mesh.vertices.push(Vertex::untextured(c + off + *d, Color32::TRANSPARENT));
        }
        for i in 0..n as u32 {
            let (a, b) = (base + 1 + i * 2, base + 1 + (i + 1) % n as u32 * 2);
            mesh.indices.extend_from_slice(&[base, a, b, a, a + 1, b, b, a + 1, b + 1]);
        }
    }
    // Vetas y motas, dentro de la parte llana.
    let (flat, most) = (r.shrink2(half * 0.22 + Vec2::splat(1.5)), half.min_elem() * 0.09);
    for _ in 0..((r.area() / 900.0) as usize).min(26) {
        let at = pos2(rng.range(flat.left(), flat.right()), rng.range(flat.top(), flat.bottom()));
        let rad = rng.range(0.5, 1.6).min(most);
        let c = if rng.unit() < 0.5 { Color32::from_white_alpha(13) } else { Color32::from_black_alpha(26) }.gamma_multiply(alpha);
        disc(mesh, at, vec2(rad * rng.range(1.0, 2.4), rad), rng.range(-0.4, 0.4), c, c, feather);
    }
}

/// Una piedra señalada: más clara y con el borde encendido.
pub fn stone_lit(mesh: &mut Mesh, q: &Piece, p: &Palette, feather: f32) {
    let c = tone(Some(q.layer), p.dark).stone;
    stone(mesh, q.rect.expand(1.5), q.key, c.lerp_to_gamma(Soil::get(p.dark).text, 0.72), 1.0, feather);
    stone(mesh, q.rect, q.key, c.lerp_to_gamma(Color32::WHITE, LIT), 1.0, feather);
}

/// Lo pequeño: grava suelta.
pub fn gravel(mesh: &mut Mesh, r: Rect, seed: u64, color: Color32, alpha: f32, feather: f32) {
    if r.width() < 3.0 || r.height() < 3.0 || alpha < 0.02 {
        return;
    }
    let mut rng = Rng::new(seed);
    let big = (r.size().min_elem() * 0.28).clamp(0.8, 4.2);
    for _ in 0..((r.area() / (big * big * 13.0)) as usize).min(420) {
        let rad = vec2(rng.range(0.35, 1.0), rng.range(0.3, 0.75)) * big;
        let at = pos2(rng.range(r.left() + rad.x, (r.right() - rad.x).max(r.left() + rad.x)), rng.range(r.top() + rad.x, (r.bottom() - rad.x).max(r.top() + rad.x)));
        let c = color.lerp_to_gamma(Color32::BLACK, rng.range(0.0, 0.25)).gamma_multiply(rng.range(0.45, 0.95) * alpha);
        disc(mesh, at, rad, rng.range(-0.6, 0.6), c.lerp_to_gamma(Color32::WHITE, 0.05), c, feather);
    }
}

/// Lo que sube o baja el borde de arriba de la capa `k` en `x`, de -1 a 1.
pub fn wave(k: usize, x: f32) -> f32 {
    let s = 4.0 + k as f32 * 13.7;
    ((x * 0.013 + s).sin() + 0.55 * (x * 0.031 + s * 1.7).sin() + 0.25 * (x * 0.083 + s * 0.6).sin()) / 1.8
}

/// La tierra de una capa, entre dos bordes.
pub fn earth(mesh: &mut Mesh, x: Rangef, top: impl Fn(f32) -> f32, bottom: impl Fn(f32) -> f32, seed: u64, tone: Tone, feather: f32) {
    if x.span() < 2.0 {
        return;
    }
    let cols = ((x.span() / 8.0).ceil() as usize + 1).min(500);
    let xs: Vec<f32> = (0..cols).map(|i| lerp(x, i as f32 / (cols - 1) as f32)).collect();
    let [light, shade, edge] = tone.shades();
    let base = mesh.vertices.len() as u32;
    for &x in &xs {
        let y = top(x);
        mesh.vertices.push(Vertex::untextured(pos2(x, y), light));
        mesh.vertices.push(Vertex::untextured(pos2(x, bottom(x).max(y)), shade));
    }
    for i in 0..cols as u32 - 1 {
        let a = base + i * 2;
        mesh.indices.extend_from_slice(&[a, a + 1, a + 2, a + 2, a + 1, a + 3]);
    }
    let line: Vec<_> = xs.iter().map(|&x| pos2(x, top(x))).collect();
    ribbon(mesh, &line, |_| 0.7, |_| edge, feather);
    let mid = x.center();
    let tall = bottom(mid) - top(mid);
    if tall < 7.0 {
        return;
    }
    let mut rng = Rng::new(seed);
    for _ in 0..((x.span() * tall / 1300.0) as usize).min(500) {
        let at = lerp(x, rng.unit());
        let (a, b) = (top(at) + 2.5, bottom(at) - 2.5);
        let rad = rng.range(0.5, 1.5);
        let c = if rng.unit() < 0.55 { tone.stone } else { shade }.gamma_multiply(0.55);
        disc(mesh, pos2(at, lerp(a..=b.max(a), rng.unit())), Vec2::splat(rad), 0.0, c, c, feather);
    }
}

/// La banda que une una capa con su nombre: sale de un borde y se abre hasta el otro.
pub fn fan(mesh: &mut Mesh, x: Rangef, from: Rangef, to: Rangef, start: Color32, end: Color32, feather: f32) {
    const N: u32 = 20;
    let base = mesh.vertices.len() as u32;
    for i in 0..=N {
        let t = i as f32 / N as f32;
        let k = t * t * (3.0 - 2.0 * t);
        let (at, a, b) = (lerp(x, t), lerp(from.min..=to.min, k), lerp(from.max..=to.max, k));
        // Más fina que un píxel: mismo alto, menos opaca.
        let c = start.lerp_to_gamma(end, t).gamma_multiply(((b - a) / feather).clamp(0.0, 1.0));
        for (y, col) in [(a - feather * 0.5, Color32::TRANSPARENT), (a + feather * 0.5, c), (b - feather * 0.5, c), (b + feather * 0.5, Color32::TRANSPARENT)] {
            mesh.vertices.push(Vertex::untextured(pos2(at, y), col));
        }
    }
    for i in 0..N {
        let (a, b) = (base + i * 4, base + i * 4 + 4);
        for k in 0..3 {
            mesh.indices.extend_from_slice(&[a + k, a + k + 1, b + k, b + k, a + k + 1, b + k + 1]);
        }
    }
}

/// En cuántos pasos se deshace algo hacia la derecha, y cuánto queda en cada uno.
const FADE: u32 = 12;

fn fading(step: u32) -> f32 {
    let t = step as f32 / FADE as f32;
    1.0 - t * t * (3.0 - 2.0 * t)
}

/// Una franja que se deshace hacia la derecha: su color de arriba y el de abajo.
pub fn fade(mesh: &mut Mesh, x: Rangef, y: Rangef, colors: [Color32; 2]) {
    let base = mesh.vertices.len() as u32;
    for i in 0..=FADE {
        for (at, c) in [y.min, y.max].into_iter().zip(colors) {
            mesh.vertices.push(Vertex::untextured(pos2(lerp(x, i as f32 / FADE as f32), at), c.gamma_multiply(fading(i))));
        }
    }
    for a in (0..FADE).map(|i| base + i * 2) {
        mesh.indices.extend([a, a + 1, a + 2, a + 2, a + 1, a + 3]);
    }
}

/// Coloca nombres de alto `h` lo más cerca que se pueda de lo que nombran, sin montarse ni salirse.
/// Devuelve sus centros. `ideal` va de arriba abajo.
pub fn settle(ideal: &[f32], h: f32, room: Rangef) -> Vec<f32> {
    let mut y: Vec<f32> = ideal.to_vec();
    let mut low = room.min + h / 2.0;
    for v in &mut y {
        *v = v.max(low);
        low = *v + h;
    }
    let mut high = room.max - h / 2.0;
    for v in y.iter_mut().rev() {
        *v = v.min(high);
        high = *v - h;
    }
    y
}

// ================================================================== Qué hay en cada sitio

/// Una franja del corte.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Slice {
    /// El cielo.
    Free,
    Layer(Layer),
    /// Lo que está ocupado y aún no se ha mirado.
    Pending,
}

impl Slice {
    fn order(self) -> usize {
        match self {
            Slice::Free => 0,
            Slice::Layer(l) => 1 + l as usize,
            Slice::Pending => 9,
        }
    }

    pub fn tone(self, dark: bool) -> Tone {
        tone(if let Slice::Layer(l) = self { Some(l) } else { None }, dark)
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Band {
    pub what: Slice,
    pub top: f32,
    pub bottom: f32,
}

impl Band {
    pub fn height(&self) -> f32 {
        self.bottom - self.top
    }

    pub fn center(&self) -> f32 {
        (self.top + self.bottom) / 2.0
    }
}

/// Una cosa en su sitio.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Piece {
    /// La misma cosa lleva siempre la misma, esté en el corte que esté.
    pub key: u64,
    pub layer: Layer,
    pub rect: Rect,
    /// Cuál es de su lista. `None`: la grava de lo pequeño.
    pub item: Option<usize>,
}

/// Dónde va cada cosa en un corte.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Scene {
    pub bands: Vec<Band>,
    pub pieces: Vec<Piece>,
    /// Dónde va el nombre de cada franja. Dentro de algo no hay.
    pub names: Vec<Band>,
}

/// Lo menos que mide una franja: tiene que verse.
const THIN: f32 = 1.6;
/// Lo menos que mide una piedra, en puntos cuadrados. Lo demás es grava.
const SMALL: f64 = 130.0;

/// La huella de una cosa de una capa.
pub fn key(layer: Layer, s: &Stone) -> u64 {
    theme::hash(&format!("{layer:?}|{}|{}", s.path, s.name))
}

impl Scene {
    /// El disco entero. Los nombres van en `room`; `row` es lo menos y lo más que mide cada uno.
    pub fn whole(g: &Ground, canvas: Rect, room: Rangef, row: Rangef) -> Self {
        let used: u64 = g.strata.iter().map(|s| s.bytes).sum::<u64>() + g.pending;
        let total = g.drive.total.max(used).max(1) as f64;
        let mut slices = vec![(Slice::Free, total - used as f64)];
        slices.extend(g.strata.iter().map(|s| (Slice::Layer(s.layer), s.bytes as f64)));
        if g.pending > 0 {
            slices.push((Slice::Pending, g.pending as f64));
        }
        let mut tall: Vec<f32> = slices.iter().map(|(_, b)| (b / total) as f32 * canvas.height()).collect();
        // Lo que les falta a las más finas para verse sale de las gruesas, sin que se note.
        let short: f32 = tall[1..].iter().map(|h| (THIN - h).max(0.0)).sum();
        let thick: f32 = tall.iter().filter(|h| **h > THIN * 6.0).sum();
        for (i, h) in tall.iter_mut().enumerate() {
            if *h > THIN * 6.0 {
                *h -= short * *h / thick;
            } else if i > 0 {
                *h = h.max(THIN);
            }
        }
        let mut y = canvas.top();
        let mut out = Self::default();
        for ((what, _), h) in slices.iter().zip(&tall) {
            out.bands.push(Band { what: *what, top: y, bottom: y + h });
            y += h;
        }
        for (i, s) in g.strata.iter().enumerate() {
            let area = out.room(i + 1, canvas);
            lay(&mut out.pieces, area, s.layer, &s.stones, s.bytes);
        }
        let h = (room.span() / slices.len() as f32).clamp(row.min, row.max);
        let ideal: Vec<f32> = out.bands.iter().map(Band::center).collect();
        out.names = out.bands.iter().zip(settle(&ideal, h, room)).map(|(b, y)| Band { what: b.what, top: y - h / 2.0, bottom: y + h / 2.0 }).collect();
        out
    }

    /// Lo que hay dentro de algo que ocupa `bytes`: la tierra de su capa llena el corte.
    pub fn inside(g: &Ground, layer: Layer, stones: &[Stone], bytes: u64, canvas: Rect) -> Self {
        // Un poco de aire: el borde de arriba también es irregular.
        let surface = canvas.top() + 10.0;
        let mut out = Self { bands: vec![Band { what: Slice::Free, top: canvas.top(), bottom: surface }], ..Self::default() };
        let mut y = surface;
        for what in g.strata.iter().map(|s| Slice::Layer(s.layer)).chain([Slice::Pending]) {
            let bottom = if what == Slice::Layer(layer) { canvas.bottom() } else { y };
            out.bands.push(Band { what, top: y, bottom });
            y = bottom;
        }
        if let Some(i) = out.bands.iter().position(|b| b.what == Slice::Layer(layer)) {
            let room = out.room(i, canvas);
            lay(&mut out.pieces, room, layer, stones, bytes);
        }
        out
    }

    pub fn band(&self, what: Slice) -> Option<&Band> {
        self.bands.iter().find(|b| b.what == what)
    }

    /// Cuánto sube y baja el borde de arriba de la franja `i`.
    fn swell(&self, i: usize) -> f32 {
        let tall = |i: usize| self.bands.get(i).map_or(0.0, Band::height);
        if i == 0 { 0.0 } else { (tall(i - 1).min(tall(i)) * 0.2).clamp(0.0, 4.5) }
    }

    /// El borde de arriba de la franja `i`; el de la que va detrás de la última es el fondo.
    pub fn edge(&self, i: usize, x: f32) -> f32 {
        match self.bands.get(i) {
            Some(b) => b.top + self.swell(i) * wave(b.what.order(), x),
            None => self.bands.last().map_or(0.0, |b| b.bottom),
        }
    }

    /// El sitio de las piedras de la franja `i`: sin pisar sus bordes.
    fn room(&self, i: usize, canvas: Rect) -> Rect {
        let b = self.bands[i];
        Rect::from_min_max(pos2(canvas.left() + 4.0, b.top + self.swell(i) + 2.0), pos2(canvas.right() - 5.0, b.bottom - self.swell(i + 1) - 1.5))
    }

    /// Qué hay en un punto: una cosa o, si no, la franja.
    pub fn hit(&self, at: Pos2) -> (Option<Slice>, Option<Piece>) {
        let i = (0..self.bands.len()).rev().find(|i| self.edge(*i, at.x) <= at.y);
        (i.map(|i| self.bands[i].what), self.pieces.iter().find(|p| p.rect.contains(at)).copied())
    }

    fn blend(from: &Scene, to: &Scene, lens: Option<&Lens>, t: f32) -> Self {
        let slide = |a: &Band, b: &Band| Band { what: b.what, top: lerp(a.top..=b.top, t), bottom: lerp(a.bottom..=b.bottom, t) };
        let mut last = from.bands.first().map_or(0.0, |b| b.top);
        let bands = to
            .bands
            .iter()
            .map(|b| {
                // Lo último que se sabe es lo que ocupa Windows: sale de lo que faltaba por mirar.
                let was = from.band(b.what).or_else(|| from.band(Slice::Pending).filter(|_| b.what == Slice::Layer(Layer::Windows)));
                let a = was.copied().unwrap_or(Band { what: b.what, top: last, bottom: last });
                last = a.bottom;
                slide(&a, b)
            })
            .collect();
        let mut out = Self { bands, ..Self::default() };
        for p in &to.pieces {
            let start = match (from.pieces.iter().find(|q| q.key == p.key), lens) {
                (Some(q), _) => q.rect,
                (None, Some(l)) => l.carry(p, l.b, l.a, to, from),
                // Asoma de la tierra.
                (None, None) => Rect::from_center_size(p.rect.center(), Vec2::ZERO),
            };
            let rect = out.keep(p.layer, start.lerp_towards(&p.rect, t));
            out.pieces.push(Piece { rect, ..*p });
        }
        out.names = to.names.iter().map(|b| slide(from.names.iter().find(|a| a.what == b.what).unwrap_or(b), b)).collect();
        out
    }

    /// Lo que se ve de algo de una capa: lo que cabe en su franja.
    fn keep(&self, layer: Layer, r: Rect) -> Rect {
        self.band(Slice::Layer(layer)).map_or(r, |b| Rect::from_x_y_ranges(r.x_range(), r.top().clamp(b.top, b.bottom.max(b.top))..=r.bottom().clamp(b.top, b.bottom.max(b.top))))
    }
}

/// Coloca unas cosas en su sitio, y al final la grava de lo que no se distingue.
fn lay(out: &mut Vec<Piece>, area: Rect, layer: Layer, stones: &[Stone], bytes: u64) {
    if bytes == 0 || !area.is_positive() {
        return;
    }
    let dot = f64::from(area.area()) / bytes as f64;
    let big = stones.iter().take_while(|s| s.bytes as f64 * dot >= SMALL).count();
    let rest = bytes.saturating_sub(stones[..big].iter().map(|s| s.bytes).sum());
    let parts: Vec<f64> = stones[..big].iter().map(|s| s.bytes as f64).chain([rest as f64]).collect();
    for (i, cell) in share(area, &parts).into_iter().enumerate() {
        out.push(if i < big {
            Piece { key: key(layer, &stones[i]), layer, rect: cell.shrink(1.5), item: Some(i) }
        } else {
            Piece { key: theme::hash(&format!("{layer:?}")), layer, rect: cell, item: None }
        });
    }
}

/// De 0 a 1, lo cerca que está un disco de llenarse. `free`: qué parte queda libre.
pub fn alarm(free: f32) -> f32 {
    ((0.14 - free) / 0.1).clamp(0.0, 1.0)
}

/// La luz del cielo a ras de tierra.
fn glow(p: &Palette, free: f32) -> Color32 {
    let alarm = alarm(free);
    p.accent.lerp_to_gamma(p.danger, alarm).gamma_multiply(if p.dark { 0.07 } else { 0.13 } + 0.12 * alarm)
}

/// Dónde queda `r` si `a` pasa a ocupar el sitio de `b`.
fn zoom(r: Rect, a: Rect, b: Rect) -> Rect {
    let k = b.size() / a.size().max(Vec2::splat(0.5));
    Rect::from_min_size(b.min + (r.min - a.min) * k, r.size() * k)
}

// ================================================================== De un corte a otro

/// Entrar en algo o salir de ello.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Lens {
    /// Lo que ocupa `a` pasa a ocupar `b`.
    a: Rect,
    b: Rect,
    /// La capa en la que se está al entrar o antes de salir.
    layer: Layer,
    /// La cosa en la que se entra o de la que se sale. En una capa no hay: es la tierra misma.
    stone: Option<Piece>,
    into: bool,
}

impl Lens {
    pub fn into(from: Rect, canvas: Rect, layer: Layer, stone: Option<Piece>) -> Self {
        Self { a: from, b: canvas, layer, stone, into: true }
    }

    pub fn out(canvas: Rect, to: Rect, layer: Layer, stone: Option<Piece>) -> Self {
        Self { a: canvas, b: to, layer, stone, into: false }
    }

    /// Dónde queda algo de `here` si lo que ocupa `a` pasa a ocupar `b`. Lo de otras capas sube y baja con
    /// la suya, que se queda en nada o vuelve a salir.
    fn carry(&self, p: &Piece, a: Rect, b: Rect, here: &Scene, there: &Scene) -> Rect {
        let r = zoom(p.rect, a, b);
        match (here.band(Slice::Layer(p.layer)), there.band(Slice::Layer(p.layer))) {
            (Some(x), Some(y)) if p.layer != self.layer => {
                let to = |v: f32| y.top + (v - x.top) * y.height() / x.height().max(0.5);
                Rect::from_x_y_ranges(r.x_range(), to(p.rect.top())..=to(p.rect.bottom()))
            }
            _ => r,
        }
    }
}

pub struct Shift {
    from: Scene,
    start: f64,
    lens: Option<Lens>,
}

/// Lo que se ve en un momento.
pub struct Shown {
    pub scene: Scene,
    /// Lo que se va, y la cosa en la que se entra o de la que se sale, ya en su sitio de ahora.
    ghosts: Vec<Piece>,
    cover: Option<Piece>,
    into: bool,
    /// Lo que queda de la roca por mirar: al acabar de medir se vuelve la capa de Windows.
    rock: f32,
    /// De 0 a 1.
    pub t: f32,
}

impl Shift {
    pub fn new(from: Scene, start: f64, lens: Option<Lens>) -> Self {
        Self { from, start, lens }
    }

    pub fn is_zoom(&self) -> bool {
        self.lens.is_some()
    }

    pub fn at(&self, to: &Scene, now: f64) -> Shown {
        let secs = if self.lens.is_some() { 0.45 } else { 0.55 };
        let t = ((now - self.start) / secs).clamp(0.0, 1.0) as f32;
        let e = ease_out(t);
        let mut scene = Scene::blend(&self.from, to, self.lens.as_ref(), e);
        let (mut ghosts, mut cover, mut into) = (Vec::new(), None, true);
        if self.lens.is_none() {
            // Lo que ya no está se encoge en su sitio.
            let gone = self.from.pieces.iter().filter(|p| !to.pieces.iter().any(|q| q.key == p.key));
            ghosts = gone.map(|p| Piece { rect: scene.keep(p.layer, Rect::from_center_size(p.rect.center(), p.rect.size() * (1.0 - e))), ..*p }).collect();
        }
        if let Some(l) = self.lens {
            into = l.into;
            let gone = self.from.pieces.iter().filter(|p| !to.pieces.iter().any(|q| q.key == p.key) && l.stone.is_none_or(|s| s.key != p.key));
            ghosts = gone.map(|p| Piece { rect: scene.keep(p.layer, p.rect.lerp_towards(&l.carry(p, l.a, l.b, &self.from, to), e)), ..*p }).collect();
            cover = l.stone.map(|s| {
                // Por dentro es toda la tierra de su capa: las esquinas redondas quedan fuera del corte.
                let full = |scene: &Scene, r: Rect| Rect::from_min_max(pos2(r.left() - 16.0, scene.band(Slice::Layer(l.layer)).map_or(r.top(), |b| b.top)), r.right_bottom() + Vec2::splat(16.0));
                let (a, b) = if l.into { (l.a, full(to, l.b)) } else { (full(&self.from, l.a), l.b) };
                Piece { rect: a.lerp_towards(&b, e), ..s }
            });
            // Al salir de algo, su sitio es el de la piedra que se encoge.
            if let (false, Some(c)) = (l.into, cover) {
                scene.pieces.iter_mut().filter(|p| p.key == c.key).for_each(|p| p.rect = c.rect);
            }
        }
        let rock = match (self.from.band(Slice::Pending), to.band(Slice::Pending)) {
            (_, Some(_)) => 1.0,
            (Some(_), None) => 1.0 - e,
            (None, None) => 0.0,
        };
        Shown { scene, ghosts, cover, into, rock, t }
    }
}

impl Shown {
    pub fn still(scene: &Scene) -> Self {
        let rock = if scene.band(Slice::Pending).is_some() { 1.0 } else { 0.0 };
        Self { scene: scene.clone(), ghosts: Vec::new(), cover: None, into: true, rock, t: 1.0 }
    }

    /// `free`: qué parte del disco está libre. `plants`: desde dónde puede haber plantas sin tapar el texto.
    pub fn paint(&self, mesh: &mut Mesh, canvas: Rect, p: &Palette, free: f32, plants: f32, feather: f32) {
        let (s, soil) = (&self.scene, Soil::get(p.dark));
        if let Some(sky) = s.bands.first() {
            let glow = glow(p, free);
            let base = mesh.vertices.len() as u32;
            for (y, c) in [(sky.top, Color32::TRANSPARENT), (sky.bottom + 6.0, glow)] {
                mesh.vertices.push(Vertex::untextured(pos2(canvas.left(), y), c));
                mesh.vertices.push(Vertex::untextured(pos2(canvas.right(), y), c));
            }
            mesh.indices.extend([0, 1, 2, 2, 1, 3].map(|i| base + i));
        }
        self.plants(mesh, Rangef::new(plants, canvas.right()), &soil, free, feather);
        for (i, b) in s.bands.iter().enumerate().skip(1).filter(|(_, b)| b.height() > 0.2) {
            earth(mesh, canvas.x_range(), |x| s.edge(i, x), |x| s.edge(i + 1, x), 71 * b.what.order() as u64, self.tone_of(b, p.dark), feather);
        }
        self.grass(mesh, canvas, &soil, feather);
        let put = |mesh: &mut Mesh, q: &Piece, alpha: f32| {
            let color = tone(Some(q.layer), p.dark).stone;
            match q.item {
                _ if !q.rect.intersects(canvas) || self.cover.is_some_and(|c| c.key == q.key) => {}
                Some(_) => stone(mesh, q.rect, q.key, color, alpha, feather),
                None => gravel(mesh, q.rect, q.key, color, alpha, feather),
            }
        };
        let (here, gone) = ((&s.pieces, 1.0), (&self.ghosts, 1.0 - self.t));
        let (below, above) = if self.into { (gone, here) } else { (here, gone) };
        below.0.iter().for_each(|q| put(mesh, q, below.1));
        if let Some(c) = &self.cover {
            // Al entrar, la piedra se vuelve la tierra de lo que tiene dentro; al salir, al revés.
            let tone = tone(Some(c.layer), p.dark);
            let k = if self.into { self.t } else { 1.0 - self.t };
            stone(mesh, c.rect, c.key, tone.stone.lerp_to_gamma(tone.earth, k), ((1.0 - k) * 4.0).min(1.0), feather);
        }
        above.0.iter().for_each(|q| put(mesh, q, above.1));
    }

    fn tone_of(&self, b: &Band, dark: bool) -> Tone {
        let (tone, rock) = (b.what.tone(dark), Slice::Pending.tone(dark));
        if !self.is_rock(b) {
            return tone;
        }
        Tone { earth: tone.earth.lerp_to_gamma(rock.earth, self.rock), stone: tone.stone.lerp_to_gamma(rock.stone, self.rock) }
    }

    /// La franja de lo que falta por mirar, o la de Windows mientras sale de ella.
    fn is_rock(&self, b: &Band) -> bool {
        self.rock > 0.0 && b.what == if self.scene.band(Slice::Pending).is_some() { Slice::Pending } else { Slice::Layer(Layer::Windows) }
    }

    /// Unas raíces que bajan por lo que falta por mirar. `grow`, de 0 a 1.
    pub fn roots(&self, mesh: &mut Mesh, canvas: Rect, p: &Palette, grow: f32, feather: f32) {
        let Some(i) = self.scene.bands.iter().position(|b| self.is_rock(b)) else { return };
        let (deep, soil) = (self.scene.bands[i].height(), Soil::get(p.dark));
        for (k, (x, depth)) in [(0.2, 190.0), (0.53, 260.0), (0.84, 160.0)].into_iter().enumerate() {
            let at = lerp(canvas.x_range(), x);
            let scale = (deep * 0.85 / depth).min(1.0);
            let c = |c: Color32| c.gamma_multiply(0.6 * self.rock);
            Roots::new(90 + k as u64, depth, canvas.width() * 0.15).paint(mesh, pos2(at, self.scene.edge(i, at) + 1.0), grow, c(soil.root), c(soil.tip), scale, feather);
        }
    }

    /// Unas plantas al sol: cuanto menos sitio queda en el disco, más secas.
    fn plants(&self, mesh: &mut Mesh, x: Rangef, soil: &Soil, free: f32, feather: f32) {
        let sky = self.scene.bands.first().map_or(0.0, Band::height);
        let tall = ((sky - 44.0) / 16.0).clamp(0.0, 1.0);
        if tall == 0.0 || x.span() < 40.0 {
            return;
        }
        let days = 5.0 + ((0.2 - free) / 0.2).clamp(0.0, 1.0) * 190.0;
        let mut rng = Rng::new(7);
        let n = (x.span() / 74.0).clamp(1.0, 5.0) as usize;
        for i in 0..n {
            let at = lerp(x, (i as f32 + rng.range(0.3, 0.7)) / n as f32);
            let height = (sky * 0.66).min(74.0) * rng.range(0.62, 1.0) * tall;
            Plant { seed: 41 + i as u64 * 5, vigor: Vigor::Days(Some(days as i64)), height }.paint(mesh, pos2(at, self.scene.edge(1, at) + 2.0), 0.0, 1.0, soil, feather);
        }
    }

    /// Aclara una franja entera.
    pub fn veil(&self, mesh: &mut Mesh, canvas: Rect, what: Slice) {
        let s = &self.scene;
        let Some(i) = s.bands.iter().position(|b| b.what == what).filter(|_| what != Slice::Pending) else { return };
        let base = mesh.vertices.len() as u32;
        let n = (canvas.width() / 8.0).ceil().clamp(1.0, 500.0) as u32;
        let light = Color32::from_white_alpha(if what == Slice::Free { 8 } else { 12 });
        for k in 0..=n {
            let x = canvas.left() + canvas.width() * k as f32 / n as f32;
            mesh.vertices.push(Vertex::untextured(pos2(x, s.edge(i, x)), light));
            mesh.vertices.push(Vertex::untextured(pos2(x, s.edge(i + 1, x)), light));
        }
        for a in (0..n).map(|k| base + k * 2) {
            mesh.indices.extend_from_slice(&[a, a + 1, a + 2, a + 2, a + 1, a + 3]);
        }
    }

    /// La hierba de la superficie. Con poco cielo no cabe.
    fn grass(&self, mesh: &mut Mesh, canvas: Rect, soil: &Soil, feather: f32) {
        let s = &self.scene;
        let tall = s.bands.first().map_or(0.0, |b| ((b.height() - 14.0) / 26.0).clamp(0.0, 1.0));
        if tall == 0.0 || s.bands.len() < 2 {
            return;
        }
        let line: Vec<Pos2> = (0..=(canvas.width() / 9.0) as usize).map(|i| canvas.left() + i as f32 * 9.0).chain([canvas.right()]).map(|x| pos2(x, s.edge(1, x))).collect();
        ribbon(mesh, &line, |_| 1.5 * tall, |_| soil.grass.gamma_multiply(tall), feather);
        let mut rng = Rng::new(29);
        let mut x = canvas.left() + 3.0;
        while x < canvas.right() - 3.0 {
            for _ in 0..1 + rng.pick(3) {
                let at = x + rng.range(-3.0, 3.0);
                let (len, bend, lean) = (rng.range(4.0, 11.0) * tall, rng.range(-0.4, 0.4), rng.range(-0.5, 0.5));
                leaf(mesh, pos2(at, s.edge(1, at) + 1.0), vec2(lean.sin(), -lean.cos()), Leaf { len, width: 2.3, bend, light: soil.grass, shade: soil.grass, blade: true }, feather);
            }
            x += rng.range(6.0, 20.0);
        }
    }

    /// Las bandas que unen cada franja con su nombre. `x`: el hueco entre el corte y los nombres.
    pub fn pour(&self, mesh: &mut Mesh, x: Rangef, p: &Palette, alpha: f32, feather: f32) {
        for n in &self.scene.names {
            self.pour_one(mesh, x, n.what, p, 0.0, alpha, feather);
        }
    }

    /// Sin nombres al lado, el cielo y la tierra se deshacen en el hueco.
    pub fn crumble(&self, mesh: &mut Mesh, x: Rangef, p: &Palette, free: f32, feather: f32) {
        let s = &self.scene;
        for (i, b) in s.bands.iter().enumerate().filter(|(i, b)| *i == 0 || b.height() > 0.2) {
            if i == 0 {
                fade(mesh, x, Rangef::new(b.top, b.bottom + 6.0), [Color32::TRANSPARENT, glow(p, free)]);
                continue;
            }
            let [light, shade, edge] = self.tone_of(b, p.dark).shades();
            let y = Rangef::new(s.edge(i, x.min), s.edge(i + 1, x.min));
            fade(mesh, x, y, [light, shade]);
            let line = if i == 1 { Soil::get(p.dark).grass } else { edge };
            let pts: Vec<Pos2> = (0..=FADE).map(|k| pos2(lerp(x, k as f32 / FADE as f32), y.min)).collect();
            ribbon(mesh, &pts, |_| if i == 1 { 1.5 } else { 0.7 }, |k| line.gamma_multiply(fading(k as u32)), feather);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn pour_one(&self, mesh: &mut Mesh, x: Rangef, what: Slice, p: &Palette, lit: f32, alpha: f32, feather: f32) {
        let s = &self.scene;
        let (Some(i), Some(n)) = (s.bands.iter().position(|b| b.what == what), s.names.iter().find(|b| b.what == what)) else { return };
        let tone = what.tone(p.dark);
        let c = if what == Slice::Free { p.accent.gamma_multiply(if p.dark { 0.10 } else { 0.16 } + 0.1 * lit) } else { tone.earth.lerp_to_gamma(tone.stone, 0.12 + 0.6 * lit) };
        fan(mesh, x, Rangef::new(s.edge(i, x.min), s.edge(i + 1, x.min)), Rangef::new(n.top + 6.0, n.bottom - 6.0), c.gamma_multiply(alpha), c.gamma_multiply(0.34 * alpha), feather);
    }
}

#[cfg(test)]
mod tests {
    use raiz_core::model::Drive;

    use super::*;
    use crate::theme::Soil;

    /// Cada trozo mide lo que le toca, no se sale y no pisa a otro.
    #[test]
    fn el_area_es_lo_que_ocupa() {
        for (w, h) in [(600.0, 400.0), (900.0, 40.0), (30.0, 700.0)] {
            let area = Rect::from_min_size(pos2(10.0, 20.0), vec2(w, h));
            for parts in [vec![1.0], vec![60.0, 30.0, 20.0, 9.0, 9.0, 4.0, 1.0, 0.5], vec![1e12, 1.0, 1.0], vec![5.0, 0.0], (1..80).rev().map(f64::from).collect::<Vec<_>>(), vec![3.0, 2.0, 1.0, 40.0]] {
                let total: f64 = parts.iter().sum();
                let cells = share(area, &parts);
                assert_eq!(cells.len(), parts.len());
                for (i, (cell, part)) in cells.iter().zip(&parts).enumerate() {
                    let want = part / total * f64::from(area.area());
                    assert!((f64::from(cell.area()) - want).abs() <= 0.01 * want + 0.6, "{w}×{h}, {i}: {} y no {want}", cell.area());
                    assert!(area.expand(0.2).contains_rect(*cell), "{cell:?}");
                    for other in &cells[..i] {
                        let both = cell.intersect(*other);
                        assert!(!both.is_positive() || both.area() < 0.5, "{cell:?} pisa {other:?}");
                    }
                }
            }
        }
        let nothing = Rect::from_min_size(pos2(5.0, 5.0), Vec2::ZERO);
        assert!(share(nothing, &[3.0, 1.0]).iter().all(|r| r.area() == 0.0));
        assert_eq!(share(nothing, &[]), []);
        assert!(share(Rect::from_min_size(pos2(5.0, 5.0), vec2(50.0, 50.0)), &[0.0, 0.0]).iter().all(|r| r.area() == 0.0));
    }

    /// Una piedra nunca se sale de su hueco, y lo llena casi todo.
    #[test]
    fn cada_piedra_en_su_hueco() {
        for seed in 0..60 {
            for (w, h) in [(200.0, 120.0), (400.0, 18.0), (12.0, 12.0), (14.0, 300.0), (0.4, 50.0)] {
                let r = Rect::from_min_size(pos2(50.0, 60.0), vec2(w, h));
                let mut m = Mesh::default();
                stone(&mut m, r, seed, Color32::GRAY, 1.0, 1.0);
                gravel(&mut m, r, seed, Color32::GRAY, 1.0, 1.0);
                assert!(m.is_valid());
                let b = m.calc_bounds();
                assert!(m.vertices.is_empty() || r.expand2(vec2(1.0, 2.3)).contains_rect(b), "{w}×{h}: {b:?}");
                if w > 100.0 && h > 100.0 {
                    assert!(b.width() > w * 0.95 && b.height() > h * 0.95, "{b:?}");
                }
            }
        }
    }

    /// Sobre la tierra y las piedras se leen los nombres y los tamaños, en los dos temas.
    #[test]
    fn se_lee_sobre_cualquier_capa() {
        let light = |c: Color32| {
            let [r, g, b] = [c.r(), c.g(), c.b()].map(egui::ecolor::linear_f32_from_gamma_u8);
            0.2126 * r + 0.7152 * g + 0.0722 * b
        };
        for dark in [true, false] {
            let soil = Soil::get(dark);
            for layer in Layer::ALL.map(Some).into_iter().chain([None]) {
                let t = tone(layer, dark);
                // La piedra más clara que puede tocar.
                let stone = t.stone.lerp_to_gamma(Color32::WHITE, 0.03).lerp_to_gamma(Color32::WHITE, 0.0225);
                for (text, back) in [(soil.text, t.earth), (soil.text, stone), (quiet(&soil), stone), (soil.text, stone.lerp_to_gamma(Color32::WHITE, LIT))] {
                    let ratio = (light(text) + 0.05) / (light(back) + 0.05);
                    assert!(ratio >= 4.5, "{layer:?} {dark} {back:?}: {ratio}");
                }
            }
        }
    }

    #[test]
    fn los_nombres_no_se_montan() {
        for ideal in [vec![10.0, 12.0, 13.0, 200.0, 395.0, 399.0], vec![0.0; 7], vec![400.0; 7], vec![]] {
            let y = settle(&ideal, 50.0, Rangef::new(0.0, 400.0));
            assert_eq!(y.len(), ideal.len());
            assert!(y.windows(2).all(|w| w[1] - w[0] >= 49.99), "{y:?}");
            assert!(y.iter().all(|v| (24.99..=375.01).contains(v)), "{y:?}");
        }
        // Si hay sitio, cada uno a la altura de lo suyo.
        assert_eq!(settle(&[50.0, 180.0, 340.0], 50.0, Rangef::new(0.0, 400.0)), [50.0, 180.0, 340.0]);
    }

    const GB: u64 = 1 << 30;
    const CANVAS: Rect = Rect { min: pos2(0.0, 50.0), max: pos2(600.0, 550.0) };

    /// Un disco de 100 GB con 20 libres. A medio medir no se sabe lo que ocupa Windows.
    fn land(half: bool) -> Ground {
        let thing = |name: &str, bytes, inside| Stone { name: name.into(), path: format!(r"C:\{name}"), bytes, what: raiz_core::disk::What::Folder, inside, grown: 0, twins: 0, held: 0 };
        let photos = thing("fotos", 20 * GB, vec![thing("2024", 12 * GB, Vec::new()), thing("2023", 6 * GB, Vec::new())]);
        let mut strata = Vec::new();
        for (layer, loose, stones) in [
            (Layer::Yours, 2 * GB, vec![photos, thing("vídeos", 8 * GB, Vec::new())]),
            (Layer::Programs, 1 << 20, Vec::new()),
            (Layer::Games, 0, vec![thing("uno", 20 * GB, Vec::new()), thing("dos", 5 * GB, Vec::new())]),
            (Layer::Trash, 1, Vec::new()),
        ] {
            strata.push(raiz_core::disk::Stratum { layer, bytes: loose + stones.iter().map(|s: &Stone| s.bytes).sum::<u64>(), stones });
        }
        let rest = 80 * GB - strata.iter().map(|s| s.bytes).sum::<u64>();
        if !half {
            strata.push(raiz_core::disk::Stratum { layer: Layer::Windows, bytes: rest, stones: vec![thing("Windows", rest, Vec::new())] });
        }
        Ground { drive: Drive { root: r"C:\".into(), label: String::new(), total: 100 * GB, free: 20 * GB }, windows: true, strata, pending: if half { rest } else { 0 }, unseen: 0, closed: Vec::new(), elsewhere: Vec::new(), no_points: false, past: None }
    }

    fn whole(g: &Ground) -> Scene {
        Scene::whole(g, CANVAS, CANVAS.y_range(), Rangef::new(29.0, 64.0))
    }

    fn inside_its_band(s: &Scene, q: &Piece) -> bool {
        s.band(Slice::Layer(q.layer)).is_some_and(|b| q.rect.top() >= b.top - 0.01 && q.rect.bottom() <= b.bottom.max(b.top) + 0.01)
    }

    /// El dibujo no miente: el alto de cada franja es lo que ocupa. Lo minúsculo también se ve.
    #[test]
    fn cada_franja_mide_lo_que_ocupa() {
        for half in [false, true] {
            let g = land(half);
            let s = whole(&g);
            assert_eq!(s.bands.iter().map(|b| b.what).collect::<Vec<_>>()[..3], [Slice::Free, Slice::Layer(Layer::Yours), Slice::Layer(Layer::Programs)]);
            assert!(s.bands[0].top == CANVAS.top() && (s.bands.last().unwrap().bottom - CANVAS.bottom()).abs() < 0.01);
            assert!(s.bands.windows(2).all(|w| (w[0].bottom - w[1].top).abs() < 0.01), "{:?}", s.bands);
            for b in &s.bands {
                let bytes = match b.what {
                    Slice::Free => g.drive.free,
                    Slice::Pending => g.pending,
                    Slice::Layer(l) => g.strata.iter().find(|s| s.layer == l).unwrap().bytes,
                };
                let want = bytes as f32 / g.drive.total as f32 * CANVAS.height();
                assert!(if want < THIN { (b.height() - THIN).abs() < 0.01 } else { (b.height() - want).abs() <= want * 0.02 }, "{b:?}: {want}");
            }
            assert!(s.names.len() == s.bands.len() && s.names.windows(2).all(|w| w[1].top >= w[0].bottom - 0.01), "{:?}", s.names);
            assert!(s.names.iter().all(|n| n.top >= CANVAS.top() - 0.01 && n.bottom <= CANVAS.bottom() + 0.01), "{:?}", s.names);
            assert!(s.pieces.len() >= 4 && s.pieces.iter().all(|q| inside_its_band(&s, q)));
        }
        // Vacío, lleno o sin tamaño.
        for (total, free) in [(100 * GB, 100 * GB), (100 * GB, 0), (0, 0), (GB, 5 * GB)] {
            let s = whole(&Ground::unknown(&Drive { root: r"D:\".into(), label: String::new(), total, free }));
            assert!(s.bands.iter().all(|b| b.height() >= 0.0) && (s.bands.last().unwrap().bottom - CANVAS.bottom()).abs() < 0.01, "{:?}", s.bands);
        }
    }

    /// Al entrar en algo y al salir, lo de otras capas no se sale nunca de la suya, y todo acaba en su sitio.
    #[test]
    fn al_entrar_y_al_salir_cada_cosa_sigue_en_su_capa() {
        let g = land(false);
        let (all, photos) = (whole(&g), &g.strata[0].stones[0]);
        let deep = Scene::inside(&g, Layer::Yours, &photos.inside, photos.bytes, CANVAS);
        assert_eq!(deep.pieces.iter().filter(|q| q.item.is_some()).count(), 2);
        let stone = *all.pieces.iter().find(|q| q.key == key(Layer::Yours, photos)).unwrap();
        let into = Lens::into(stone.rect, CANVAS, Layer::Yours, Some(stone));
        let out = Lens::out(CANVAS, stone.rect, Layer::Yours, Some(stone));
        for (from, to, lens) in [(&all, &deep, into), (&deep, &all, out)] {
            let shift = Shift::new(from.clone(), 10.0, Some(lens));
            for i in 0..=20 {
                let shown = shift.at(to, 10.0 + 0.45 * f64::from(i) / 20.0);
                assert!((shown.scene.bands.last().unwrap().bottom - CANVAS.bottom()).abs() < 0.01);
                for q in shown.scene.pieces.iter().chain(&shown.ghosts).filter(|q| q.layer != Layer::Yours) {
                    assert!(inside_its_band(&shown.scene, q), "{i}: {q:?}");
                }
                let mut m = Mesh::default();
                shown.paint(&mut m, CANVAS, &Palette::dark(), 0.2, 200.0, 1.0);
                assert!(m.is_valid() && m.vertices.iter().all(|v| v.pos.is_finite()), "{i}");
            }
            let end = shift.at(to, 11.0);
            assert!(end.t == 1.0 && end.scene == *to);
        }
    }

    /// Al acabar de medir, la roca que faltaba por mirar se vuelve la capa de Windows, sin dar saltos.
    #[test]
    fn la_roca_por_mirar_se_vuelve_windows() {
        let (half, done) = (whole(&land(true)), whole(&land(false)));
        let shift = Shift::new(half.clone(), 0.0, None);
        let (start, middle, end) = (shift.at(&done, 0.0), shift.at(&done, 0.2), shift.at(&done, 1.0));
        let (rock, windows) = (half.band(Slice::Pending).unwrap(), start.scene.band(Slice::Layer(Layer::Windows)).unwrap());
        assert_eq!((windows.top, windows.bottom), (rock.top, rock.bottom));
        assert!(start.rock == 1.0 && middle.rock > 0.0 && middle.rock < 1.0 && end.rock == 0.0);
        assert!(Shown::still(&half).rock == 1.0 && Shown::still(&done).rock == 0.0);
    }

    #[test]
    fn bandas_validas_con_cualquier_medida() {
        let t = tone(Some(Layer::Games), true);
        for (w, h) in [(0.0, 10.0), (600.0, 0.0), (600.0, 0.3), (600.0, 300.0), (9000.0, 5.0)] {
            let mut m = Mesh::default();
            earth(&mut m, Rangef::new(0.0, w), |x| 100.0 + wave(1, x), |x| 100.0 + h + wave(2, x), 3, t, 1.0);
            fan(&mut m, Rangef::new(w, w + 40.0), Rangef::new(100.0, 100.0 + h), Rangef::new(50.0, 90.0), t.earth, Color32::TRANSPARENT, 1.0);
            assert!(m.is_valid() && m.vertices.iter().all(|v| v.pos.is_finite()));
        }
        assert!((0..5000).all(|x| wave(x % 9, x as f32).abs() <= 1.0));
    }
}
