//! Inicio: el jardín. Cada programa es una planta: la raíz es más honda cuanto más ocupa y la
//! mata está más seca cuanto más hace que no se abre.
//!
//! En reposo no se repinta nada, y cada planta guarda su malla hasta que cambia de aspecto.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use chrono::{DateTime, Datelike, Local, Utc};
use egui::epaint::Mesh;
use egui::text::LayoutJob;
use egui::Galley;
use egui::{Align, Align2, Color32, CursorIcon, Rect, Response, RichText, Role, Sense, Shape, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use raiz_core::model::Program;

use crate::app::{IDLE_DAYS, Inventory, Page, RaizApp, plant_seed};
use crate::garden::{Ground, Plant, Plot, Roots, Vigor, disc, sky};
use crate::i18n::{Lang, fmt_ago, fmt_date, fmt_size};
use crate::theme::{self, Palette, Soil};
use crate::views::programs::Filter;
use crate::{icons, kit, worker};

/// Sitio que ocupa cada planta con su nombre debajo.
const COLUMN: f32 = 98.0;
/// Fronteras entre las capas de tierra.
const MARKS: [(u64, &str); 3] = [(100 << 20, "100 MB"), (1 << 30, "1 GB"), (10 << 30, "10 GB")];
/// Del pie de la planta al nacimiento de la raíz: en medio va el icono.
pub(super) const SEED: f32 = 34.0;
/// Alto de las tarjetas de hallazgos cuando cada texto va en una línea.
const FINDINGS: f32 = 104.0;
/// Con menos alto que esto (letra muy grande en una ventana pequeña) todo se aprieta.
const LOW: f32 = 520.0;

/// Hondura de una raíz a escala 1. Logarítmica: un juego de 100 GB cabe junto a una utilidad de 5 MB.
pub(super) fn depth(bytes: u64) -> f32 {
    let mb = bytes as f32 / (1024.0 * 1024.0);
    if mb <= 100.0 { 44.0 + 66.0 * (1.0 + mb).log10() / 101f32.log10() } else { 110.0 + 95.0 * (mb / 100.0).log10() }
}

/// Con qué se dibujó una planta: mientras no cambie, sirve la misma malla.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Pose {
    pub foot: egui::Pos2,
    pub depth: f32,
    pub spread: f32,
    pub height: f32,
    pub grow: f32,
    pub sway: f32,
    pub lit: f32,
    pub vigor: Vigor,
    pub dark: bool,
    pub feather: f32,
}

struct Slot {
    id: String,
    seed: u64,
    /// Cuándo empieza a crecer (segundos de la interfaz).
    born: f64,
    drawn: Option<(Pose, Arc<Mesh>)>,
}

#[derive(Default)]
pub struct HomeState {
    slots: Vec<Slot>,
    /// Hay que volver a elegir qué plantas salen.
    choose: bool,
    /// Los brotes que había al elegirlas: pueden llegar después que la lista.
    news: HashMap<String, DateTime<Utc>>,
    plot: Plot,
}

impl HomeState {
    /// Llegó una lista nueva de programas.
    pub fn restart(&mut self) {
        self.choose = true;
    }

    /// Ya está todo medido: cada planta va a su sitio definitivo.
    pub fn settle(&mut self) {
        self.choose = true;
    }

    /// Los que más ocupan, con el más hondo en el centro, como los tubos de un órgano. A la
    /// derecha, los brotes que no estén entre ellos.
    fn pick(&mut self, inv: &Inventory, n: usize, now: f64) {
        let mut all: Vec<(&Program, u64)> = inv.real().map(|p| (p, inv.size(p).unwrap_or(0))).collect();
        all.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.name.cmp(&b.0.name)));
        let (top, sprouts) = choose(all.into_iter().map(|(p, _)| p).collect(), &inv.news, n);
        let mut order = VecDeque::new();
        for (i, p) in top.into_iter().enumerate() {
            if i % 2 == 0 { order.push_back(p) } else { order.push_front(p) }
        }
        order.extend(sprouts);
        self.news.clone_from(&inv.news);
        let mut old = std::mem::take(&mut self.slots);
        let middle = order.len() as f64 / 2.0;
        self.slots = order
            .into_iter()
            .enumerate()
            .map(|(i, p)| match old.iter().position(|s| s.id == p.id) {
                Some(k) => old.swap_remove(k),
                None => Slot { id: p.id.clone(), seed: plant_seed(p), born: now + (i as f64 - middle).abs() * 0.07, drawn: None },
            })
            .collect();
        self.choose = false;
    }
}

/// (los mayores, los brotes aparte) para `n` sitios, a partir de todos por tamaño. A los brotes
/// se les guardan hasta tres sitios, o uno si hay pocas columnas.
fn choose<'a>(all: Vec<&'a Program>, news: &HashMap<String, DateTime<Utc>>, n: usize) -> (Vec<&'a Program>, Vec<&'a Program>) {
    let max = if n <= 5 { 1 } else { 3 };
    let mut apart = 0;
    // Al guardar sitio a uno, otro brote puede quedarse fuera de los mayores: se cuenta otra vez.
    loop {
        let top = n.saturating_sub(apart).min(all.len());
        let mut rest: Vec<&Program> = all[top..].iter().copied().filter(|p| news.contains_key(&p.id)).collect();
        rest.sort_by(|a, b| news[&b.id].cmp(&news[&a.id]).then_with(|| a.name.cmp(&b.name)));
        rest.truncate(max);
        if rest.len() <= apart {
            return (all[..top].to_vec(), rest);
        }
        apart = rest.len();
    }
}

/// «hoy», «ayer» o «el 20 de diciembre».
fn since_day(lang: Lang, when: DateTime<Utc>, now: DateTime<Utc>, after: bool) -> String {
    const ES: [&str; 12] = ["enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre", "noviembre", "diciembre"];
    const EN: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    let day = |t: DateTime<Utc>| t.with_timezone(&Local).date_naive();
    let d = day(when);
    let m = d.month0() as usize;
    let days = (day(now) - d).num_days();
    match days {
        ..=0 => return lang.pick("hoy", "today").into(),
        1 => return lang.pick("ayer", "yesterday").into(),
        _ => {}
    }
    // Sin el año, una fecha de hace casi un año parecería de ahora.
    let text = if days >= 330 {
        lang.pick(format!("el {}", fmt_date(lang, d)), fmt_date(lang, d))
    } else {
        lang.pick(format!("el {} de {}", d.day(), ES[m]), format!("{} {}", EN[m], d.day()))
    };
    // «desde el 20…» / «no estaba el 20…»; en inglés, «since December 20» / «on December 20».
    if after && lang == Lang::En { format!("on {text}") } else { text }
}

fn new_tip(lang: Lang, when: DateTime<Utc>, now: DateTime<Utc>) -> String {
    lang.fill("Nuevo: no estaba {}, la última vez que abriste Raíz.", "New: it was not there {}, the last time you opened Raíz.", &[&since_day(lang, when, now, true)])
}

/// El nombre sin la versión ni lo que va entre paréntesis al final: en una frase sobra.
fn short_name(name: &str) -> &str {
    let mut out = name.trim();
    loop {
        let cut = if out.ends_with(')') { out.rfind(" (") } else { out.rfind(' ').filter(|i| {
            let w = out[i + 1..].trim_start_matches('v');
            w.starts_with(|c: char| c.is_ascii_digit()) && w.contains('.') && w.chars().all(|c| c.is_ascii_digit() || c == '.')
        }) };
        match cut.map(|i| out[..i].trim_end()) {
            Some(less) if !less.is_empty() => out = less,
            _ => return out,
        }
    }
}

/// «2 programas nuevos desde ayer: A y B.» Como mucho `max` nombres; con cero, sin ellos.
fn news_line(lang: Lang, names: &[&str], max: usize, since: DateTime<Utc>, now: DateTime<Utc>) -> String {
    let count = lang.count(names.len(), ("programa nuevo", "programas nuevos"), ("new program", "new programs"));
    let day = since_day(lang, since, now, false);
    if max == 0 {
        return lang.fill("{} desde {}.", "{} since {}.", &[&count, &day]);
    }
    let short: Vec<String> = names.iter().take(max).map(|n| kit::truncate_chars(short_name(n), 40)).collect();
    let list = match short.split_last() {
        _ if names.len() > max => lang.fill("{} y {} más", "{} and {} more", &[&short.join(", "), &(names.len() - max)]),
        Some((last, rest)) if !rest.is_empty() => lang.fill("{} y {}", "{} and {}", &[&rest.join(", "), last]),
        _ => short.concat(),
    };
    lang.fill("{} desde {}: {}.", "{} since {}: {}.", &[&count, &day, &list])
}

enum Go {
    Program(String),
    Idle,
    New,
    Page(Page),
}

impl RaizApp {
    pub fn ui_home(&mut self, ui: &mut Ui) {
        let mut st = std::mem::take(&mut self.home);
        let go = self.garden(ui, &mut st);
        self.home = st;
        match go {
            Some(Go::Program(id)) => self.focus_program(&id),
            Some(Go::Idle) => {
                self.page = Page::Programs;
                self.list.show(Filter::Idle);
            }
            Some(Go::New) => {
                self.page = Page::Programs;
                self.list.show(Filter::New);
            }
            Some(Go::Page(p)) => self.page = p,
            None => {}
        }
    }

    fn garden(&self, ui: &mut Ui, st: &mut HomeState) -> Option<Go> {
        let r = ui.max_rect();
        let (p, s, lang) = (Palette::of(ui), Soil::of(ui), self.lang);
        let f = kit::feather(ui);
        let now = ui.input(|i| i.time);
        let still = ui.style().animation_time == 0.0;
        let mut go = None;

        // ---- Medidas
        let low = r.height() < LOW;
        let surface = r.top() + (r.height() * 0.31).clamp(if low { 180.0 } else { 196.0 }, 320.0);
        let (left, right) = (r.left() + 84.0, r.right() - 26.0);
        let n = (((right - left) / COLUMN) as usize).clamp(4, 16);
        if st.choose || st.news != self.inv.news || (self.inv.loaded && st.slots.len() != n.min(self.inv.real().count())) {
            st.pick(&self.inv, n, now);
        }
        let cols = st.slots.len().max(1);
        let col = ((right - left) / cols as f32).min(COLUMN * 1.5);
        let start = (left + right) / 2.0 - col * cols as f32 / 2.0;
        let gap = 14.0;
        let w = (r.width() - 52.0 - gap * 2.0) / 3.0;
        let cards = self.findings(lang);
        let faces: Vec<CardText> = cards.iter().map(|c| card_text(ui.painter(), c, w, &s)).collect();
        // Las tres igual de altas: lo que pida la que más líneas tiene.
        let tall = faces.iter().map(|t| t.height(low)).fold(0.0, f32::max);
        let floor = r.bottom() - if low { 10.0 } else { 24.0 } - tall;
        // Lo que puede bajar la raíz más honda dejando sitio a su nombre.
        let sprouting = st.slots.iter().any(|s| self.inv.news.contains_key(&s.id));
        let room = floor - if sprouting { 76.0 } else { 62.0 } - surface - SEED;
        let deepest = st.slots.iter().filter_map(|s| self.inv.get(&s.id)).filter_map(|q| self.inv.size(q)).max().unwrap_or(0);
        // Antes una raíz corta que un nombre escondido detrás de las tarjetas.
        let k = (room / depth(deepest).max(300.0)).clamp(0.1, 1.7);

        // ---- Cielo y tierra
        let mut air = Mesh::default();
        sky(&mut air, r, surface, p.bg, p.horizon());
        ui.painter().add(Shape::mesh(air));
        let ctx = ui.ctx().clone();
        let glide = |id: egui::Id, v: f32| if still { v } else { ctx.animate_value_with_time(id, v, 0.7) };
        let id = egui::Id::unique("jardin");
        let xs: Vec<f32> = st.slots.iter().enumerate().map(|(i, slot)| glide(id.with(("x", &slot.id)), start + col * (i as f32 + 0.5))).collect();
        let ground = Ground {
            rect: Rect::from_min_max(pos2(r.left(), surface), r.max),
            surface,
            bounds: MARKS.iter().map(|(b, _)| surface + SEED + depth(*b) * k).collect(),
            mounds: xs.clone(),
            seed: 11,
        };
        let (soil, grass) = st.plot.meshes(&ground, p.dark, f);
        ui.painter().add(Shape::Mesh(soil));
        let mut last = f32::NEG_INFINITY;
        for ((_, name), y) in MARKS.iter().zip(&ground.bounds) {
            // Con las raíces muy cortas las capas se juntan: mejor sin un rótulo que dos montados.
            if *y < floor - 24.0 && *y - last >= 16.0 {
                last = *y;
                ui.painter().text(pos2(r.left() + 26.0, y - 5.0), Align2::LEFT_BOTTOM, name, theme::strong(12.0), s.dim);
            }
        }

        // ---- Titulares: antes que las plantas, para que el tabulador vaya de arriba abajo.
        self.headline(ui, r, &p, &mut go);

        // ---- Plantas
        let mut texts = Vec::new();
        for (slot, x) in st.slots.iter_mut().zip(&xs) {
            let Some(prog) = self.inv.get(&slot.id) else { continue };
            let size = self.inv.size(prog);
            let deep = glide(id.with(("hondo", &slot.id)), depth(size.unwrap_or(0)) * k);
            let foot = pos2(*x, ground.top(*x) + 2.0);
            let hit = Rect::from_min_max(pos2(x - col / 2.0 + 2.0, foot.y - 78.0), pos2(x + col / 2.0 - 2.0, (foot.y + SEED + deep + if sprouting { 70.0 } else { 56.0 }).min(floor - 4.0)));
            let resp = ui.interact(hit, id.with(&slot.id), Sense::click());
            let size_text = size.map(|b| fmt_size(lang, b));
            let used = self.used_text(prog);
            let new = self.inv.news.get(&prog.id).copied();
            let mark = if new.is_some() { lang.pick(", nuevo", ", new") } else { "" };
            resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("{}, {}, {used}{mark}", prog.name, size_text.clone().unwrap_or_default())));
            let t = ui.ctx().animate_bool_with_time(resp.id, resp.hovered() || resp.has_focus(), if still { 0.0 } else { 0.8 });
            let grow = if still { 1.0 } else { ((now - slot.born) / 1.3).clamp(0.0, 1.0) as f32 };
            if grow < 1.0 {
                ui.ctx().request_repaint();
            }
            let pose = Pose {
                foot,
                depth: deep,
                // Las de uno pequeño también son estrechas: si no, parecen aplastadas.
                spread: (col * 0.42).min(deep * 1.15),
                height: if low { 60.0 } else { 72.0 },
                grow,
                sway: (t * std::f32::consts::PI * 3.0).sin() * (1.0 - t) * 0.55,
                lit: t,
                // Uno roto sigue siendo un tocón, aunque sea nuevo.
                vigor: if new.is_some() && !prog.is_broken { Vigor::Sprout } else { self.inv.vigor(prog) },
                dark: p.dark,
                feather: f,
            };
            if slot.drawn.as_ref().is_none_or(|(d, _)| *d != pose) {
                slot.drawn = Some((pose, Arc::new(draw(slot.seed, &pose, &s, &p))));
            }
            if let Some((_, mesh)) = &slot.drawn {
                ui.painter().add(Shape::Mesh(mesh.clone()));
            }
            texts.push((*x, foot, deep, grow, t, prog, size_text));
            if resp.has_focus() {
                kit::soil_focus_ring(ui.painter(), hit, 12, &p, &s);
            }
            if resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_ui(|ui| self.plant_tip(ui, prog, &used)).clicked() {
                go = Some(Go::Program(prog.id.clone()));
            }
        }
        ui.painter().add(Shape::Mesh(grass));
        for (x, foot, deep, grow, lit, prog, size) in texts {
            let c = pos2(x, foot.y + 18.0);
            let a = (grow * 3.0).min(1.0);
            let side = 32.0 + 3.0 * lit;
            if a > 0.05 {
                kit::seed(ui.painter(), Rect::from_center_size(c, vec2(side, side) * a), &prog.name, self.inv.icons.get(&prog.id), p.dark);
            }
            let show = ((grow - 0.7) / 0.3).clamp(0.0, 1.0);
            if show > 0.0 {
                let new = self.inv.news.contains_key(&prog.id).then(|| lang.pick("nuevo", "new"));
                name_under(ui, pos2(x, foot.y + SEED + deep + 7.0), col - 10.0, &prog.name, size.as_deref(), new, show, &s);
            }
        }

        if self.inv.loaded && self.inv.programs.is_empty() {
            ui.painter().text(pos2(r.center().x, surface + 90.0), Align2::CENTER_CENTER, lang.pick("Aquí no hay ningún programa que quitar.", "There are no programs to remove here."), theme::strong(16.0), s.text);
        }

        // ---- Hallazgos
        for (i, (card, text)) in cards.into_iter().zip(faces).enumerate() {
            let rect = Rect::from_min_size(pos2(r.left() + 26.0 + (w + gap) * i as f32, floor), vec2(w, tall));
            if finding(ui, rect, i, &card, text, low, &s, &p).clicked() {
                go = Some(card.go);
            }
        }
        go
    }

    /// «usado hace 3 días», «sin datos de uso»…
    fn used_text(&self, prog: &Program) -> String {
        let st = self.inv.stats.get(&prog.id);
        match st.and_then(|s| s.last_used) {
            Some(t) => self.lang.fill("usado {}", "used {}", &[&fmt_ago(self.lang, t)]),
            None if st.is_none() => self.lang.pick("mirando su uso…", "checking its use…").into(),
            None => self.lang.pick("Windows no sabe cuándo se usó", "Windows does not know when it was used").into(),
        }
    }

    fn plant_tip(&self, ui: &mut Ui, prog: &Program, used: &str) {
        let p = Palette::of(ui);
        ui.set_max_width(300.0);
        ui.spacing_mut().item_spacing.y = 3.0;
        ui.label(RichText::new(&prog.name).font(theme::strong(15.0)).color(p.text));
        if let Some(who) = &prog.publisher {
            ui.label(RichText::new(who).font(theme::body(13.0)).color(p.dim));
        }
        let mut facts = String::new();
        if let Some(b) = self.inv.size(prog) {
            facts = format!("{} · ", fmt_size(self.lang, b));
        }
        ui.label(RichText::new(facts + used).font(theme::body(13.5)).color(p.text));
        if let Some((own, data)) = self.inv.parts(prog) {
            let text = self.lang.fill("{} el programa · {} lo que guarda", "{} the program · {} what it stores", &[&fmt_size(self.lang, own), &fmt_size(self.lang, data)]);
            ui.label(RichText::new(text).font(theme::body(13.5)).color(p.dim));
        }
        if let Some(since) = self.inv.news.get(&prog.id) {
            ui.label(RichText::new(new_tip(self.lang, *since, Utc::now())).font(theme::body(13.5)).color(p.text));
        }
        if prog.is_broken {
            ui.label(RichText::new(self.lang.pick("Su desinstalador ya no existe.", "Its uninstaller is gone.")).font(theme::body(13.5)).color(p.warn));
        }
    }

    fn headline(&self, ui: &mut Ui, r: Rect, p: &Palette, go: &mut Option<Go>) {
        let lang = self.lang;
        let real = || self.inv.real();
        // Los brotes, lo último primero.
        let mut news: Vec<(&Program, DateTime<Utc>)> = real().filter_map(|q| Some((q, *self.inv.news.get(&q.id)?))).collect();
        news.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.name.cmp(&b.0.name)));
        let oldest = news.iter().map(|n| n.1).min().filter(|_| self.inv.loaded && !self.inv.measuring);
        let (title, sub) = if !self.inv.loaded {
            (lang.pick("Mirando tus programas…", "Looking at your programs…").to_string(), String::new())
        } else {
            let total = worker::sum_bytes(real().filter_map(|q| self.inv.size(q)));
            let count = if total > 0 {
                lang.count(real().count(), ("programa ocupa", "programas ocupan"), ("program takes up", "programs take up"))
            } else {
                lang.count(real().count(), ("programa instalado", "programas instalados"), ("program installed", "programs installed"))
            };
            let idle = real().filter(|q| self.inv.idle(q)).count();
            let sub = if let Some(since) = oldest {
                let names: Vec<&str> = news.iter().map(|n| n.0.name.as_str()).collect();
                let mut line = news_line(lang, &names, 3, since, Utc::now());
                // Con poco alto, menos nombres antes que otra línea: empujaría el disco sobre las plantas.
                for max in [2, 1, 0] {
                    if r.height() < LOW && kit::galley(ui.painter(), line.as_str(), theme::body(15.0), Color32::WHITE).size().x > r.width() - 56.0 {
                        line = news_line(lang, &names, max, since, Utc::now());
                    }
                }
                line
            } else if self.inv.measuring {
                lang.fill("Midiendo… {}\u{a0}%", "Measuring… {}%", &[&self.inv.progress()])
            } else if idle > 0 {
                let who = lang.count(idle, ("lleva", "llevan"), ("has not", "have not"));
                lang.fill("{} más de {} meses sin abrirse, según Windows.", "{} been opened in more than {} months, according to Windows.", &[&who, &(IDLE_DAYS / 30)])
            } else {
                lang.pick("Cuanto más honda la raíz, más ocupa.", "The deeper the root, the more space it takes.").to_string()
            };
            (format!("{count} {}", fmt_size(lang, total)), sub)
        };
        let painter = ui.painter().clone();
        let beside = r.width() - 60.0 - 250.0;
        let fits = |text: &str, font, width: f32| kit::galley(&painter, text, font, p.text).size().x <= width;
        // Si no caben junto al disco, el disco pasa debajo y el titular tiene todo el ancho.
        // La frase de los brotes es larga: puede ir en dos líneas sin bajar el disco.
        let two = |text: &str| !kit::galley_rows(&painter, text, theme::body(15.0), p.text, beside, 2).elided;
        let below = !fits(&title, theme::display(33.0), beside) || if oldest.is_some() { !two(&sub) } else { !fits(&sub, theme::body(15.0), beside) };
        let wide = if below { r.width() - 56.0 } else { beside };
        let size = if !below || fits(&title, theme::display(33.0), wide) { 33.0 } else { 27.0 };
        let g = kit::galley_rows(&painter, &title, theme::display(size), p.text, wide, 2);
        let big = Rect::from_min_size(pos2(r.left() + 30.0, r.top() + if below { 16.0 } else { 24.0 }), g.size());
        painter.galley(big.min, g, p.text);
        let g = kit::galley_rows(&painter, &sub, theme::body(15.0), p.dim, wide, if oldest.is_some() { 3 } else { 2 });
        let under = big.bottom() + 5.0 + g.size().y;
        let at = pos2(r.left() + 31.0, big.bottom() + 5.0);
        // Con brotes, la frase es un enlace y se lee aparte del titular.
        let heading = if oldest.is_some() { title.clone() } else { format!("{title}. {sub}") };
        ui.interact(big, egui::Id::unique("titular"), Sense::hover()).widget_info(|| WidgetInfo::labeled(Role::Heading, true, &heading));
        let mut brotes = None;
        if oldest.is_some() { brotes = Some(g) } else { painter.galley(at, g, p.dim) }
        // El tabulador sigue lo que se ve: con el disco al lado, que está más arriba, el enlace va detrás.
        let mut new_link = |ui: &Ui, go: &mut Option<Go>| {
            if brotes.take().is_some_and(|g| link(ui, egui::Id::unique("brotes"), at, g, &sub, p.dim, p)) {
                *go = Some(Go::New);
            }
        };
        if below || self.disk.is_none_or(|d| d.total == 0) {
            new_link(ui, go);
        }

        // Sitio en el disco, a la derecha.
        let Some(d) = self.disk.filter(|d| d.total > 0) else { return };
        let w = 208.0;
        let (x1, y) = if below { (r.left() + 31.0 + w, under + 6.0) } else { (r.right() - 30.0, r.top() + 34.0) };
        let free = kit::galley(&painter, lang.fill("{} libres", "{} free", &[&fmt_size(lang, d.free)]), theme::strong(15.0), p.text);
        let of = kit::galley(&painter, lang.fill(" de {}", " of {}", &[&fmt_size(lang, d.total)]), theme::body(13.5), p.dim);
        let x0 = x1 - w;
        let fw = free.size().x;
        // Debajo del titular no sobra alto: la barra va al lado del texto, no debajo.
        let bar = if below { Rect::from_min_size(pos2(x0 + fw + of.size().x + 14.0, y + 7.0), vec2(120.0, 7.0)) } else { Rect::from_min_size(pos2(x0, y + 26.0), vec2(w, 7.0)) };
        let all = Rect::from_min_size(pos2(x0, y), vec2(fw + of.size().x, 22.0)).union(bar);
        let resp = ui.interact(all.expand(5.0), egui::Id::unique("disco"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        resp.widget_info(|| WidgetInfo::labeled(Role::Link, true, lang.fill("{} libres de {}. Ver en qué se va tu disco", "{} free of {}. See what fills your disk", &[&fmt_size(lang, d.free), &fmt_size(lang, d.total)])));
        let lit = if resp.hovered() || resp.has_focus() { p.text } else { p.dim };
        painter.galley(pos2(x0, y), free, p.text);
        painter.galley_with_override_text_color(pos2(x0 + fw, y + 1.5), of, lit);
        if !below {
            painter.text(pos2(x1, y + 10.0), Align2::RIGHT_CENTER, icons::ARROW_RIGHT, theme::icon(15.0), lit);
        }
        if resp.has_focus() {
            painter.rect_stroke(all.expand(5.0), 6, Stroke::new(2.0, p.info), StrokeKind::Outside);
        }
        if resp.on_hover_text(lang.pick("Ver en qué se va tu disco", "See what fills your disk")).clicked() {
            *go = Some(Go::Page(Page::Disk));
        }
        new_link(ui, go);
        let used = 1.0 - d.free as f32 / d.total as f32;
        kit::bar(&painter, bar, used, p.border, if used > 0.9 { p.danger } else { p.accent });
        let (count, bytes) = self.kept();
        if count > 0 {
            // Lo que está a punto de borrarse corre más prisa.
            let leaving = self.leaving().into_iter().map(|(day, list)| (day, worker::sum_bytes(list.iter().map(|r| r.bytes)))).find(|(_, b)| *b > 0);
            let (text, calm) = match leaving {
                Some((day, b)) => (lang.fill("{} se borran desde {}", "{} deleted from {} on", &[&fmt_size(lang, b), &day]), p.warn),
                None => (lang.fill("{} guardados por si acaso", "{} kept just in case", &[&fmt_size(lang, bytes)]), p.dim),
            };
            let g = kit::galley(&painter, text.clone(), theme::body(13.5), calm);
            let at = if below { pos2(bar.right() + 18.0, y + 1.5) } else { pos2(x0, y + 42.0) };
            if link(ui, egui::Id::unique("guardado"), at, g, &text, calm, p) {
                *go = Some(Go::Page(Page::History));
            }
        }
    }

    fn findings(&self, lang: Lang) -> [Finding; 3] {
        let looking = lang.pick("Mirando…", "Looking…");
        let idle: Vec<&Program> = self.inv.real().filter(|p| self.inv.idle(p)).collect();
        // Con saber cuándo se abrió cada uno y lo que ocupan los olvidados, basta.
        let ready = self.inv.usage_known() && idle.iter().all(|p| self.inv.sized.contains(&p.id));
        let unused = if !ready {
            (looking.to_string(), lang.pick("Cuándo se abrió cada programa", "When each program was opened").to_string())
        } else if idle.is_empty() {
            (lang.pick("Nada", "Nothing").to_string(), lang.pick("No hay programas olvidados", "There are no forgotten programs").to_string())
        } else {
            let bytes = worker::sum_bytes(idle.iter().filter_map(|p| self.inv.size(p)));
            (fmt_size(lang, bytes), lang.count(idle.len(), ("programa sin abrir desde hace meses", "programas sin abrir desde hace meses"), ("program not opened for months", "programs not opened for months")))
        };
        let clean = match self.cleanup.found() {
            None => (looking.to_string(), lang.pick("Restos y archivos temporales", "Leftovers and temporary files").to_string()),
            Some((0, 0)) => (lang.pick("Limpio", "Clean").to_string(), lang.pick("No hay sobras ni temporales", "No leftovers or temporary files").to_string()),
            Some((bytes, 0)) => (fmt_size(lang, bytes), lang.pick("en archivos temporales", "in temporary files").to_string()),
            Some((0, ghosts)) => (lang.count(ghosts, ("programa", "programas"), ("program", "programs")), lang.pick(if ghosts == 1 { "que ya no está dejó cosas" } else { "que ya no están dejaron cosas" }, "gone, but left things").to_string()),
            Some((bytes, ghosts)) => (
                fmt_size(lang, bytes),
                lang.count(ghosts, ("programa que ya no está dejó cosas", "programas que ya no están dejaron cosas"), ("program that is gone left things", "programs that are gone left things")),
            ),
        };
        let boot = match self.startup.enabled() {
            None => (looking.to_string(), lang.pick("Lo que se abre solo", "What opens by itself").to_string()),
            Some(0) => (lang.pick("Nada", "Nothing").to_string(), lang.pick("Ningún programa se abre solo", "No program opens by itself").to_string()),
            Some(n) => (
                lang.count(n, ("programa", "programas"), ("program", "programs")),
                lang.pick(if n == 1 { "se abre solo al encender" } else { "se abren solos al encender" }, if n == 1 { "opens by itself at startup" } else { "open by themselves at startup" }).to_string(),
            ),
        };
        [
            Finding { icon: icons::LEAF, title: lang.pick("No los usas", "Not in use"), value: unused.0, detail: unused.1, go: Go::Idle },
            Finding { icon: icons::BROOM, title: lang.pick("Sobras y temporales", "Leftovers and temporary files"), value: clean.0, detail: clean.1, go: Go::Page(Page::Cleanup) },
            Finding { icon: icons::POWER, title: lang.pick("Arranca con Windows", "Starts with Windows"), value: boot.0, detail: boot.1, go: Go::Page(Page::Startup) },
        ]
    }
}

struct Finding {
    icon: &'static str,
    title: &'static str,
    value: String,
    detail: String,
    go: Go,
}

/// Una frase subrayada que lleva a otro sitio. Devuelve si se ha pulsado.
fn link(ui: &Ui, id: egui::Id, at: egui::Pos2, g: Arc<Galley>, text: &str, calm: Color32, p: &Palette) -> bool {
    let rect = Rect::from_min_size(at, g.size());
    let resp = ui.interact(rect.expand(4.0), id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    resp.widget_info(|| WidgetInfo::labeled(Role::Link, true, text));
    let c = if resp.hovered() || resp.has_focus() { p.text } else { calm };
    for row in &g.rows {
        let line = row.rect().translate(at.to_vec2());
        ui.painter().hline(line.x_range(), line.bottom(), Stroke::new(1.0, c.gamma_multiply(0.5)));
    }
    ui.painter().galley_with_override_text_color(at, g, c);
    if resp.has_focus() {
        ui.painter().rect_stroke(rect.expand(4.0), 6, Stroke::new(2.0, p.info), StrokeKind::Outside);
    }
    resp.clicked()
}

pub(super) fn draw(seed: u64, d: &Pose, s: &Soil, p: &Palette) -> Mesh {
    let mut m = Mesh::default();
    let warm = |c: Color32| c.lerp_to_gamma(p.accent.lerp_to_gamma(s.tip, 0.5), 0.45 * d.lit);
    // La raíz crece después de la mata.
    Roots::new(seed, d.depth, d.spread).paint(&mut m, d.foot + vec2(0.0, SEED), (d.grow - 0.15) / 0.85, warm(s.root), warm(s.tip), 1.0, d.feather);
    Plant { seed, vigor: d.vigor, height: d.height }.paint(&mut m, d.foot, d.sway, (d.grow * 1.6).min(1.0), s, d.feather);
    m
}

/// Nombre (hasta dos líneas), tamaño y, si lo es, «nuevo», centrados bajo la punta de la raíz.
#[allow(clippy::too_many_arguments)]
fn name_under(ui: &Ui, top: egui::Pos2, width: f32, name: &str, size: Option<&str>, new: Option<&str>, alpha: f32, s: &Soil) {
    let mut job = LayoutJob::simple(kit::truncate_chars(name, 60), theme::strong(12.5), s.text, width);
    job.wrap.max_rows = 2;
    job.halign = Align::Center;
    let g = ui.painter().layout_job(job);
    let h = g.size().y;
    // Un poco de tierra detrás: las líneas de las capas no cruzan las letras.
    let mut back = Mesh::default();
    let c = s.layers[1].lerp_to_gamma(s.layers[2], 0.7).gamma_multiply(0.92 * alpha);
    disc(&mut back, top + vec2(0.0, h / 2.0 + 8.0), vec2(g.size().x / 2.0 + 20.0, h / 2.0 + 20.0), 0.0, c, c.gamma_multiply(0.0), 1.0);
    ui.painter().add(Shape::mesh(back));
    ui.painter().add(egui::epaint::TextShape::new(top, g, s.text).with_opacity_factor(alpha));
    if let Some(size) = size {
        ui.painter().text(top + vec2(0.0, h + 1.0), Align2::CENTER_TOP, size, theme::body(12.0), s.dim.gamma_multiply(alpha));
    }
    if let Some(new) = new {
        let y = h + if size.is_some() { 15.0 } else { 1.0 };
        ui.painter().text(top + vec2(0.0, y), Align2::CENTER_TOP, new, theme::strong(12.0), s.leaf_light.lerp_to_gamma(s.text, 0.25).gamma_multiply(alpha));
    }
}

/// Los textos de una tarjeta, ya partidos para su ancho.
struct CardText {
    /// Falso si el título necesita todo el ancho y no hay sitio para el icono.
    icon: bool,
    title: Arc<Galley>,
    value: Arc<Galley>,
    detail: Arc<Galley>,
}

/// Lo que ocupan las líneas que pasan de la primera.
fn more_rows(g: &Galley) -> f32 {
    g.size().y - g.rows.first().map_or(0.0, |r| r.height())
}

impl CardText {
    fn height(&self, low: bool) -> f32 {
        let base = if low { FINDINGS - 26.0 } else { FINDINGS };
        base + more_rows(&self.title) + more_rows(&self.detail)
    }
}

fn card_text(painter: &egui::Painter, card: &Finding, width: f32, s: &Soil) -> CardText {
    // Junto al icono (24) y sin llegar a la flecha, que ocupa 36 por la derecha.
    let room = width - 80.0;
    let icon = kit::galley(painter, card.title, theme::strong(13.5), s.dim).size().x <= room;
    let value_w = width - 34.0;
    let big = if kit::galley(painter, card.value.as_str(), theme::display(23.0), s.text).size().x <= value_w { 23.0 } else { 18.0 };
    CardText {
        icon,
        title: kit::galley_rows(painter, card.title, theme::strong(13.5), s.dim, if icon { room } else { width - 58.0 }, 2),
        value: kit::galley_fit(painter, &card.value, theme::display(big), s.text, value_w),
        detail: kit::galley_rows(painter, &card.detail, theme::body(13.0), s.dim, value_w, 3),
    }
}

#[allow(clippy::too_many_arguments)]
fn finding(ui: &Ui, rect: Rect, i: usize, card: &Finding, text: CardText, low: bool, s: &Soil, p: &Palette) -> Response {
    let resp = ui.interact(rect, egui::Id::unique("hallazgo").with(i), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("{}: {}, {}", card.title, card.value, card.detail)));
    let t = ui.ctx().animate_bool_with_time(resp.id, resp.hovered() || resp.has_focus(), ui.style().animation_time);
    let painter = ui.painter();
    let base = s.layers[3].lerp_to_gamma(Color32::BLACK, if p.dark { 0.28 } else { 0.18 });
    painter.rect(rect, 15, base.lerp_to_gamma(s.layers[2], t * 0.8), Stroke::new(1.0, s.line.gamma_multiply(0.45 + 0.4 * t)), StrokeKind::Inside);
    let x = rect.left() + 18.0;
    // Centros de la primera línea de cada texto, apretados si la ventana es baja.
    let (head, value, detail) = if low { (17.0, 40.0, 62.0) } else { (23.0, 53.0, 81.0) };
    let extra = more_rows(&text.title);
    let put = |g: Arc<Galley>, x: f32, center: f32, color: Color32| {
        let first = g.rows.first().map_or(0.0, |r| r.height());
        painter.galley(pos2(x, rect.top() + center - first / 2.0), g, color);
    };
    if text.icon {
        painter.text(pos2(x + 8.0, rect.top() + head), Align2::CENTER_CENTER, card.icon, theme::icon(17.0), s.dim);
    }
    put(text.title, if text.icon { x + 24.0 } else { x }, head, s.dim);
    put(text.value, x, value + extra, s.text);
    put(text.detail, x, detail + extra, s.dim);
    painter.text(pos2(rect.right() - 24.0 + 3.0 * t, rect.top() + head), Align2::CENTER_CENTER, icons::ARROW_RIGHT, theme::icon(17.0), s.dim.lerp_to_gamma(s.text, t));
    if resp.has_focus() {
        kit::soil_focus_ring(painter, rect, 15, p, s);
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn las_tarjetas_no_cortan_sus_textos() {
        let s = Soil::get(true);
        let es = [("No los usas", "6,7 GB", "6 programas sin abrir desde hace meses"), ("Sobras y temporales", "1,7 GB", "5 programas que ya no están dejaron cosas"), ("Arranca con Windows", "6 programas", "se abren solos al encender")];
        let en = [("Not in use", "6.7 GB", "6 programs not opened for months"), ("Leftovers and temporary files", "1.7 GB", "5 programs that are gone left things"), ("Starts with Windows", "6 programs", "open by themselves at startup")];
        // 168: la ventana mínima con letra muy grande. 253: la mínima normal. 366: la de serie.
        for width in [168.0, 253.0, 366.0] {
            for (title, value, detail) in es.into_iter().chain(en) {
                kit::measure(900.0, |ui| {
                    let card = Finding { icon: icons::LEAF, title, value: value.into(), detail: detail.into(), go: Go::Idle };
                    let t = card_text(ui.painter(), &card, width, &s);
                    assert!(!t.title.elided && !t.value.elided && !t.detail.elided, "{width}: {title} / {value} / {detail}");
                    // El título acaba antes de donde empieza la flecha.
                    let left = if t.icon { 42.0 } else { 18.0 };
                    assert!(left + t.title.size().x <= width - 34.0, "{width}: {title} pisa la flecha");
                    // En la de serie, una línea cada uno: la tarjeta no cambia de alto.
                    if width > 300.0 {
                        assert_eq!(t.height(false), FINDINGS, "{title}");
                    }
                });
            }
        }
    }

    #[test]
    fn los_brotes_tienen_su_sitio_a_la_derecha() {
        let all: Vec<Program> = (0..12).map(|i| Program { id: i.to_string(), name: format!("P{i:02}"), ..Program::default() }).collect();
        let at = |d: i64| DateTime::<Utc>::default() + chrono::Duration::days(d);
        let pick = |new: &[(usize, i64)], n: usize| {
            let news: HashMap<String, DateTime<Utc>> = new.iter().map(|(i, d)| (i.to_string(), at(*d))).collect();
            let (top, apart) = choose(all.iter().collect(), &news, n);
            let ids = |v: Vec<&Program>| v.iter().map(|p| p.id.parse::<usize>().unwrap()).collect::<Vec<_>>();
            (ids(top), ids(apart))
        };
        assert_eq!(pick(&[], 6), ((0..6).collect(), vec![]));
        // Entre los mayores no se repite; fuera, los más recientes primero y hasta tres.
        assert_eq!(pick(&[(1, 1), (7, 1), (8, 3), (9, 2), (10, 0)], 6), ((0..3).collect(), vec![8, 9, 7]));
        // El que se queda fuera al hacer sitio también cuenta.
        assert_eq!(pick(&[(5, 1), (9, 2)], 6), ((0..4).collect(), vec![9, 5]));
        // Con pocas columnas, solo uno.
        assert_eq!(pick(&[(8, 1), (9, 2)], 5), ((0..4).collect(), vec![9]));
    }

    #[test]
    fn la_frase_de_los_brotes() {
        let now = Local::now().with_timezone(&Utc);
        let days = |n| now - chrono::Duration::days(n);
        assert_eq!(news_line(Lang::Es, &["A"], 3, days(0), now), "1 programa nuevo desde hoy: A.");
        assert_eq!(news_line(Lang::En, &["A", "B"], 3, days(1), now), "2 new programs since yesterday: A and B.");
        assert_eq!(news_line(Lang::Es, &["A", "B", "C"], 3, days(1), now), "3 programas nuevos desde ayer: A, B y C.");
        assert!(news_line(Lang::Es, &["A", "B", "C", "D", "E", "F", "G"], 3, days(1), now).ends_with("A, B, C y 4 más."));
        assert_eq!(news_line(Lang::Es, &["A", "B", "C"], 1, days(1), now), "3 programas nuevos desde ayer: A y 2 más.");
        // Sin sitio ni para un nombre, ninguno.
        assert_eq!(news_line(Lang::Es, &["A", "B"], 0, days(1), now), "2 programas nuevos desde ayer.");
        assert_eq!(news_line(Lang::En, &["A"], 0, days(1), now), "1 new program since yesterday.");
        // De hace casi un año va con el año, y sigue siendo una frase.
        let old = "2025-12-20T12:00:00Z".parse().unwrap();
        let later = "2026-12-27T12:00:00Z".parse().unwrap();
        assert_eq!(new_tip(Lang::Es, old, later), "Nuevo: no estaba el 20/12/2025, la última vez que abriste Raíz.");
        assert_eq!(new_tip(Lang::En, old, later), "New: it was not there on 20 Dec 2025, the last time you opened Raíz.");
        assert_eq!(news_line(Lang::Es, &["A"], 3, old, later), "1 programa nuevo desde el 20/12/2025: A.");
        for (long, short) in [("WinRAR 7.01 (64-bit)", "WinRAR"), ("Free PDF Converter 3.2", "Free PDF Converter"), ("Mozilla Firefox (x64 es-ES)", "Mozilla Firefox"), ("Portal 2", "Portal 2"), ("2048", "2048"), ("(x64)", "(x64)")] {
            assert_eq!(short_name(long), short);
        }
        let when = "2026-12-20T12:00:00Z".parse().unwrap();
        let later = "2026-12-27T12:00:00Z".parse().unwrap();
        assert_eq!(new_tip(Lang::Es, when, later), "Nuevo: no estaba el 20 de diciembre, la última vez que abriste Raíz.");
        assert_eq!(new_tip(Lang::En, when, later), "New: it was not there on December 20, the last time you opened Raíz.");
    }

    #[test]
    fn mas_grande_mas_hondo() {
        let mut last = 0.0;
        for mb in [0u64, 1, 30, 99, 100, 101, 800, 5_000, 120_000, 9_000_000] {
            let d = depth(mb << 20);
            assert!(d > last && d < 700.0, "{mb} MB: {d}");
            last = d;
        }
    }
}
