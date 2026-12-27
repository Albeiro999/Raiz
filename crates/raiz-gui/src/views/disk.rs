//! Disco: en qué se va, dibujado como un corte de tierra.
//!
//! Cada capa es tan gruesa como lo que ocupa y cada piedra es una cosa. Lo que se pulsa pasa a llenar el
//! corte y enseña lo que tiene dentro. A la derecha va lo mismo en filas: por ellas pasan el teclado y el
//! lector de pantalla. En reposo no se repinta nada.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use chrono::{DateTime, Utc};
use egui::epaint::Mesh;
use egui::text::LayoutJob;
use egui::{Align, Align2, Context, CursorIcon, Frame, Galley, Key, Layout, Margin, Modifiers, Painter, PointerButton, Rangef, Rect, Response, RichText, Role, Sense, Shape, Stroke, Ui, Vec2, WidgetInfo, pos2, vec2};
use raiz_core::disk::{Ground, Layer, Part, Stone, Stratum, What};
use raiz_core::model::Drive;
use raiz_core::text::{layer_label, percent, stone_label};

use crate::app::{Page, RaizApp, ToastKind};
use crate::i18n::{self, Lang, fmt_size};
use crate::strata::{self, Lens, Piece, Scene, Shift, Shown, Slice};
use crate::theme::{self, Palette, Soil};
use crate::worker::{self, GroundMsg};
use crate::{icons, kit};

mod room;

/// Hueco entre el corte y los nombres: por ahí pasan las bandas que los unen.
const GAP: f32 = 46.0;
/// Lo menos y lo más que mide el nombre de una capa.
const ROW: Rangef = Rangef { min: 29.0, max: 64.0 };
/// Con menos alto, el nombre va en una línea.
const TWO_LINES: f32 = 45.0;
/// Con menos alto que esto (letra muy grande en una ventana pequeña) todo se aprieta.
const LOW: f32 = 520.0;
/// Segundos entre un paso y el siguiente mientras se mide.
const STEP: f64 = 1.2;

/// Lo que se sabe de un disco.
struct Land {
    ground: Ground,
    /// Lo último que se sabe mientras se mide. Se enseña a pasos: así da tiempo a leerlo.
    next: Option<Box<Ground>>,
    /// Se está midiendo: su número y cuánto lleva, de 0 a 1.
    work: Option<(u64, f32)>,
    /// Cuándo se midió entero.
    done: Option<DateTime<Utc>>,
    /// Lo que se enseña es lo que se recuerda de otra vez que se abrió Raíz.
    recalled: bool,
    /// Desde entonces se ha quitado algo.
    old: bool,
}

/// Por dónde se ha bajado: la capa y, dentro, cada cosa.
#[derive(Clone, PartialEq, Debug)]
struct Spot {
    layer: Layer,
    keys: Vec<u64>,
}

impl Spot {
    /// La capa y las cosas por las que se pasa. `None` si alguna ya no está.
    fn walk<'a>(&self, g: &'a Ground) -> Option<(&'a Stratum, Vec<&'a Stone>)> {
        let layer = g.strata.iter().find(|s| s.layer == self.layer)?;
        let (mut list, mut path) = (&layer.stones, Vec::new());
        for k in &self.keys {
            let s = list.iter().find(|s| strata::key(self.layer, s) == *k)?;
            path.push(s);
            list = &s.inside;
        }
        Some((layer, path))
    }

    /// Entra en una cosa de las que se ven. Si dentro solo hay otra que es casi toda ella, sigue.
    fn enter(&mut self, mut s: &Stone) {
        self.keys.push(strata::key(self.layer, s));
        while let Some(only) = corridor(s) {
            self.keys.push(strata::key(self.layer, only));
            s = only;
        }
    }

    /// Sale a donde se veía lo de ahora. `None`: al disco entero.
    fn leave(&self, g: &Ground) -> Option<Spot> {
        let (_, path) = self.walk(g)?;
        let mut keys = self.keys.clone();
        loop {
            keys.pop()?;
            if keys.is_empty() || corridor(path[keys.len() - 1]).is_none() {
                return Some(Spot { layer: self.layer, keys });
            }
        }
    }
}

/// Lo único que tiene dentro, si es casi toda ella y a su vez tiene algo.
fn corridor(s: &Stone) -> Option<&Stone> {
    match s.inside.as_slice() {
        [only] if !only.inside.is_empty() && only.bytes >= s.bytes / 20 * 19 => Some(only),
        _ => None,
    }
}

/// En qué se entró para llegar a lo último de `path`: el principio de su pasillo.
fn entrance(path: &[&Stone]) -> usize {
    let last = path.len().saturating_sub(1);
    (0..last).rev().take_while(|i| corridor(path[*i]).is_some()).last().unwrap_or(last)
}

/// Con qué se hizo el corte: mientras no cambie, vale.
#[derive(Clone, PartialEq)]
struct Made {
    canvas: Rect,
    room: Rangef,
    root: String,
    spot: Option<Spot>,
    /// Cambia cada vez que llegan medidas o, haciendo sitio, lo que se va.
    news: (u64, Option<u64>),
    dark: bool,
    feather: f32,
}

/// El corte ya dibujado.
#[derive(Default)]
struct Cut {
    made: Option<Made>,
    scene: Scene,
    shift: Option<Shift>,
    /// La tierra y las bandas, en reposo.
    meshes: Option<(Arc<Mesh>, Arc<Mesh>)>,
    /// Cuándo se enseñó el último paso de una medida.
    step: f64,
}

impl Cut {
    fn update(&mut self, made: Made, g: &Ground, now: f64, still: bool) {
        if self.made.as_ref() == Some(&made) {
            return;
        }
        let scene = build(g, &made);
        let before = self.made.replace(made.clone());
        self.shift = match before.filter(|b| b.root == made.root) {
            _ if still => None,
            // Un disco que no se había visto: las capas salen de la roca.
            None => {
                Some(Shift::new(build(&Ground::unknown(&g.drive), &Made { spot: None, ..made.clone() }), now, None))
            }
            // La ventana, de otro tamaño.
            Some(b) if (b.canvas, b.room) != (made.canvas, made.room) => None,
            // Solo ha cambiado el tema: lo que se movía sigue.
            Some(b) if b.spot == made.spot && b.news == made.news => self.shift.take(),
            Some(b) => {
                let from = self.shift.take().map_or_else(|| self.scene.clone(), |s| s.at(&self.scene, now).scene);
                let lens = lens(b.spot.as_ref(), made.spot.as_ref(), &from, &scene, made.canvas);
                Some(Shift::new(from, now, lens))
            }
        };
        self.scene = scene;
        self.meshes = None;
    }

    /// Lo que se ve ahora, y si todavía se mueve.
    fn shown(&mut self, now: f64) -> Shown {
        match self.shift.as_ref().map(|s| s.at(&self.scene, now)).filter(|s| s.t < 1.0) {
            Some(s) => s,
            None => {
                if self.shift.take().is_some() {
                    self.meshes = None;
                }
                Shown::still(&self.scene)
            }
        }
    }
}

fn build(g: &Ground, m: &Made) -> Scene {
    match m.spot.as_ref().and_then(|s| Some((s, s.walk(g)?))) {
        None => Scene::whole(g, m.canvas, m.room, ROW),
        Some((s, (layer, path))) => match path.last() {
            Some(x) => Scene::inside(g, s.layer, &x.inside, x.bytes, m.canvas),
            None => Scene::inside(g, s.layer, &layer.stones, layer.bytes, m.canvas),
        },
    }
}

/// Qué se agranda o se encoge al pasar de un sitio a otro.
fn lens(from: Option<&Spot>, to: Option<&Spot>, old: &Scene, new: &Scene, canvas: Rect) -> Option<Lens> {
    let depth = |s: Option<&Spot>| s.map_or(0, |s| 1 + s.keys.len());
    let (small, big, into) = if depth(from) < depth(to) { (from, to?, true) } else { (to, from?, false) };
    if from == to || small.is_some_and(|s| s.layer != big.layer || !big.keys.starts_with(&s.keys)) {
        return None;
    }
    // El corte en el que se ve entero aquello en lo que se entra o de lo que se sale.
    let scene = if into { old } else { new };
    let band = scene.band(Slice::Layer(big.layer)).map(|b| Rect::from_x_y_ranges(canvas.x_range(), b.top..=b.bottom.max(b.top + 1.0)))?;
    let key = big.keys.get(small.map_or(0, |s| s.keys.len()));
    let stone = key.map(|k| {
        // Lo que era demasiado pequeño para verse está entre la grava.
        let seen = scene.pieces.iter().find(|p| p.key == *k);
        let rect = seen.map_or_else(|| Rect::from_center_size(scene.pieces.iter().find(|p| p.layer == big.layer && p.item.is_none()).map_or(band.center(), |p| p.rect.center()), Vec2::splat(6.0)), |p| p.rect);
        Piece { key: *k, layer: big.layer, rect, item: Some(0) }
    });
    let at = stone.map_or(band, |s| s.rect);
    Some(if into { Lens::into(at, canvas, big.layer, stone) } else { Lens::out(canvas, at, big.layer, stone) })
}

#[derive(Default)]
pub struct DiskState {
    /// Los del equipo, el de Windows el primero. `None`: aún no se sabe cuáles hay.
    drives: Option<Vec<Drive>>,
    asked: bool,
    /// El que se está viendo.
    root: String,
    lands: HashMap<String, Land>,
    spot: Option<Spot>,
    /// Cambia cada vez que llegan medidas.
    news: u64,
    /// Haciendo sitio en ese disco.
    room: Option<room::RoomState>,
    /// Lo que se ganó la última vez.
    won: Option<room::Won>,
    cut: Cut,
    /// A qué se le da el foco del teclado, que estaba en algo que ya no está.
    focus: Option<Focus>,
    /// En el fotograma anterior había algo enfocado. Escape lo suelta antes de que se vea aquí.
    keyboard: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Focus {
    Back,
    /// El botón «Hacer sitio».
    Room,
    /// La fila de la que se sale.
    Layer(Layer),
    Stone(u64),
}

impl DiskState {
    /// Se ha quitado algo: lo que se midió ya no vale.
    pub fn outdated(&mut self) {
        self.lands.values_mut().for_each(|l| l.old = true);
    }

    fn drive(&self) -> Option<&Drive> {
        let all = self.drives.as_ref()?;
        all.iter().find(|d| d.root == self.root).or(all.first())
    }

    /// Llega algo de la medida `id`.
    pub fn on_ground(&mut self, id: u64, msg: GroundMsg) {
        let Some(land) = self.lands.values_mut().find(|l| l.work.is_some_and(|(w, _)| w == id)) else { return };
        match msg {
            GroundMsg::Before(when, g) => {
                if land.done.is_none() {
                    (land.ground, land.done, land.recalled) = (*g, Some(when), true);
                    self.news();
                }
            }
            GroundMsg::Partial(g) => {
                let used: u64 = g.strata.iter().map(|s| s.bytes).sum::<u64>() + g.pending;
                land.work = Some((id, 1.0 - g.pending as f32 / used.max(1) as f32));
                // Al volver a medir, lo de antes vale hasta que esté lo nuevo.
                land.next = land.done.is_none().then_some(g);
            }
            GroundMsg::Done(g) => {
                land.work = None;
                match (g, land.next.take()) {
                    (Some(g), _) => {
                        crate::crash::log(&format!("Medido un disco: {} capas.", g.strata.len()));
                        (land.ground, land.done, land.recalled) = (*g, Some(Utc::now()), false);
                    }
                    (None, Some(half)) => land.ground = *half,
                    (None, None) => return,
                }
                self.news();
            }
        }
    }

    /// Llegan medidas nuevas. Puede que ya no esté aquello que se estaba mirando.
    fn news(&mut self) {
        self.news += 1;
        let Some(land) = self.lands.get(&self.root) else { return };
        while let Some(spot) = self.spot.as_mut().filter(|s| s.walk(&land.ground).is_none()) {
            if spot.keys.pop().is_none() {
                self.spot = None;
            }
        }
    }

    /// Enseña cómo va la medida, si ya toca.
    fn step(&mut self, ctx: &Context) {
        let now = ctx.input(|i| i.time);
        let Some(land) = self.lands.get_mut(&self.root).filter(|l| l.next.is_some()) else { return };
        let left = self.cut.step + STEP - now;
        if left > 0.0 && left <= STEP {
            return ctx.request_repaint_after(std::time::Duration::from_secs_f64(left));
        }
        if let Some(g) = land.next.take() {
            (land.ground, self.cut.step) = (*g, now);
            self.news();
        }
    }

    /// Se mira otra página: lo que se ganó, si ya se ha dicho, no hace falta repetirlo.
    pub fn leave(&mut self) {
        self.won.take_if(|w| w.told);
    }

    /// Al disco entero.
    pub fn top(&mut self) {
        self.spot = None;
        self.room.take_if(|r| !r.busy());
    }

    /// Sube un piso.
    fn up(&mut self, focus: bool) {
        let Some(spot) = self.spot.take() else { return };
        let up = self.lands.get(&self.root).and_then(|l| spot.leave(&l.ground));
        if focus {
            self.focus = Some(spot.keys.get(up.as_ref().map_or(0, |u| u.keys.len())).map_or(Focus::Layer(spot.layer), |k| if up.is_none() { Focus::Layer(spot.layer) } else { Focus::Stone(*k) }));
        }
        self.spot = up;
    }
}

enum Act {
    Room(room::Act),
    Drive(String),
    Again,
    Go(Option<Spot>),
    Up,
    Do(Deed),
}

/// Lo que se puede hacer con algo del disco.
#[derive(Clone, PartialEq, Debug)]
enum Deed {
    Uninstall(String),
    Program(String),
    Folder(String),
    Cleanup,
    History,
    /// La pantalla de Windows donde se borran las actualizaciones viejas.
    Storage,
    Protection,
    Copy(&'static str),
}

impl RaizApp {
    pub fn on_drives(&mut self, list: Vec<Drive>) {
        let st = &mut self.land;
        if !list.iter().any(|d| d.root == st.root) {
            st.root = list.first().map(|d| d.root.clone()).unwrap_or_default();
            st.spot = None;
            st.room.iter_mut().filter(|r| !r.busy()).for_each(room::RoomState::restart);
        }
        st.drives = Some(list);
    }

    /// Mide el disco que se está viendo, si hace falta o si se pide.
    pub fn look_disk(&mut self, again: bool) {
        let st = &mut self.land;
        if again {
            st.leave();
        }
        if !std::mem::replace(&mut st.asked, true) {
            worker::load_drives(self.engine.clone(), self.tx.clone());
        }
        // De quién es cada carpeta solo se sabe con la lista entera. Haciendo sitio, lo que se mida cambia enseguida.
        let busy = st.room.as_ref().is_some_and(room::RoomState::busy);
        let Some(drive) = st.drive().filter(|_| self.inv.complete && !busy).cloned() else { return };
        if st.lands.get(&drive.root).is_some_and(|l| l.work.is_some() || !(again || l.old)) {
            return;
        }
        let id = self.next_id();
        let land = self.land.lands.entry(drive.root.clone()).or_insert_with(|| Land { ground: Ground::unknown(&drive), next: None, work: None, done: None, recalled: false, old: false });
        (land.work, land.old) = (Some((id, 0.0)), false);
        worker::measure_disk(self.engine.clone(), self.tx.clone(), id, drive, self.inv.programs.clone(), Arc::new(AtomicBool::new(false)));
    }

    /// Hacer sitio en el disco de Windows, que es el primero.
    pub fn open_room(&mut self) {
        self.page = Page::Disk;
        let st = &mut self.land;
        if st.room.as_ref().is_some_and(room::RoomState::busy) {
            return;
        }
        if let Some(d) = st.drives.iter().flatten().next() {
            st.root.clone_from(&d.root);
        }
        st.room = None;
        self.room_act(room::Act::Open);
    }

    pub fn ui_disk(&mut self, ui: &mut Ui) {
        self.look_disk(false);
        self.land.step(ui.ctx());
        let wait = self.look_room();
        let mut st = std::mem::take(&mut self.land);
        let act = self.disk_page(ui, &mut st, wait.as_ref());
        if st.room.is_none() && self.room_won(&st).is_some() {
            st.won.iter_mut().for_each(|w| w.told = true);
        }
        self.land = st;
        // Volver, como en el Explorador: Escape, Retroceso, Alt+izquierda o el botón del ratón.
        let back = self.confirm.is_none() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape) || i.consume_key(Modifiers::NONE, Key::Backspace) || i.consume_key(Modifiers::ALT, Key::ArrowLeft) || i.pointer.button_clicked(PointerButton::Extra1));
        let focused = ui.memory(|m| m.focused().is_some());
        let focus = std::mem::replace(&mut self.land.keyboard, focused) || focused;
        let act = act.or((back && self.land.room.is_some()).then_some(Act::Room(room::Act::Close)));
        match act {
            Some(Act::Room(act)) => {
                self.room_act(act);
                match act {
                    room::Act::Open => self.land.focus = focus.then_some(Focus::Back),
                    room::Act::Close => self.land.focus = focus.then_some(Focus::Room),
                    _ => {}
                }
            }
            Some(Act::Drive(root)) => {
                (self.land.root, self.land.spot) = (root, None);
                self.land.room.iter_mut().for_each(room::RoomState::restart);
            }
            Some(Act::Again) => self.look_disk(true),
            Some(Act::Go(spot)) => {
                (self.land.focus, self.land.spot) = (focus.then_some(Focus::Back), spot);
            }
            Some(Act::Up) => self.land.up(focus),
            None if back => self.land.up(focus),
            Some(Act::Do(deed)) => return self.deed(ui.ctx(), deed),
            None => return,
        }
        ui.ctx().request_repaint();
    }

    fn deed(&mut self, ctx: &Context, deed: Deed) {
        let lang = self.lang;
        let opened = match deed {
            Deed::Uninstall(id) => {
                if let Some(prog) = self.inv.get(&id).cloned() {
                    self.uninstall(prog);
                }
                return;
            }
            Deed::Program(id) => return self.focus_program(&id),
            Deed::Cleanup => return self.page = Page::Cleanup,
            Deed::History => return self.page = Page::History,
            Deed::Copy(text) => {
                ctx.copy_text(text.into());
                return self.toast(ctx, ToastKind::Info, lang.pick("Copiado.", "Copied."));
            }
            Deed::Folder(path) => self.engine.p.sys.show_in_explorer(&path),
            Deed::Storage => self.engine.p.sys.open_storage(),
            Deed::Protection => self.engine.p.sys.open_protection(),
        };
        if let Err(e) = opened {
            self.toast(ctx, ToastKind::Error, i18n::fail(lang, &e.to_string()));
        }
    }

    /// `wait`: lo que falta por saber para hacer sitio.
    fn disk_page(&self, ui: &mut Ui, st: &mut DiskState, wait: Option<&room::Wait>) -> Option<Act> {
        let (r, p, lang) = (ui.max_rect(), Palette::of(ui), self.lang);
        let low = r.height() < LOW;
        let mut act = None;
        let margin = Margin { left: 28, right: 28, top: if low { 12 } else { 22 }, bottom: 0 };
        let head = Frame::new().inner_margin(margin).show(ui, |ui| self.disk_head(ui, st, &mut act)).response.rect.bottom();
        let Some(drives) = &st.drives else {
            kit::waiting(ui, lang.pick("Mirando tus discos…", "Looking at your drives…"));
            return act;
        };
        let Some(drive) = st.drive().cloned() else {
            debug_assert!(drives.is_empty());
            kit::empty(ui, "disco", lang.pick("No se ve ningún disco", "No drives in sight"), lang.pick("Windows no ha dicho qué discos tiene este equipo.", "Windows did not say which drives this computer has."));
            return act;
        };
        let nothing = Ground::unknown(&drive);
        let land = st.lands.get(&drive.root);
        let real = land.map_or(&nothing, |l| &l.ground);
        let making = st.room.as_ref();
        let g = making.and_then(|r| r.after.as_ref()).unwrap_or(real);

        // ---- Medidas
        let top = head + if low { 20.0 } else { 34.0 };
        let wide = (r.width() * 0.4).clamp(286.0, 392.0);
        let column = Rect::from_min_max(pos2(r.right() - 28.0 - wide, top), pos2(r.right() - 28.0, r.bottom() - if low { 8.0 } else { 18.0 }));
        let canvas = Rect::from_min_max(pos2(r.left(), top), pos2(column.left() - GAP, r.bottom()));
        let feather = kit::feather(ui);
        let now = ui.input(|i| i.time);
        let still = ui.style().animation_time == 0.0;
        let made = Made { canvas, room: column.y_range(), root: drive.root.clone(), spot: st.spot.clone(), news: (st.news, making.map(|r| r.turn)), dark: p.dark, feather };
        st.cut.update(made, g, now, still);
        let shown = st.cut.shown(now);
        if shown.t < 1.0 {
            ui.ctx().request_repaint();
        }

        // ---- Tierra
        let free = g.drive.free as f32 / g.drive.total.max(1) as f32;
        // Las plantas, donde acaba el letrero del cielo.
        let plants = canvas.left() + 28.0 + sky_sign(ui.painter(), canvas, lang, g, p.text).0.size().x + 22.0;
        let gap = Rangef::new(canvas.right(), column.left());
        // Cuánto se está dentro de algo: los nombres de las capas se van y llega la ficha.
        let zooming = st.cut.shift.as_ref().is_some_and(Shift::is_zoom);
        let deep = match (&st.spot, zooming) {
            (Some(_), true) => shown.t,
            (Some(_), false) => 1.0,
            (None, _) => 0.0,
        };
        // Al salir de todo, los nombres vuelven poco a poco.
        let back = if zooming { shown.t } else { 1.0 };
        let draw = |shown: &Shown| {
            let (mut soil, mut fans) = (Mesh::default(), Mesh::default());
            shown.paint(&mut soil, canvas, &p, free, plants, feather);
            if making.is_some() {
                shown.crumble(&mut fans, gap, &p, free, feather);
                return (Arc::new(soil), Arc::new(fans));
            }
            shown.pour(&mut fans, gap, &p, back, feather);
            if let Some(s) = &st.spot {
                // La tierra se deshace hacia la ficha.
                let c = Slice::Layer(s.layer).tone(p.dark).earth.gamma_multiply(0.8 * deep);
                let y = Rangef::new(canvas.top() + 10.0, canvas.bottom());
                strata::fan(&mut fans, gap, y, y, c, egui::Color32::TRANSPARENT, feather);
            }
            (Arc::new(soil), Arc::new(fans))
        };
        let (soil, fans) = if shown.t < 1.0 { draw(&shown) } else { st.cut.meshes.get_or_insert_with(|| draw(&shown)).clone() };
        let ground = ui.painter().with_clip_rect(canvas.intersect(ui.clip_rect()));
        ui.painter().add(Shape::Mesh(fans));
        ground.add(Shape::Mesh(soil));
        // Mientras se mide, unas raíces van bajando por lo que falta.
        let k = land.and_then(|l| l.work).map_or(1.0, |(_, k)| 0.3 + 0.7 * (k * 1.7).min(1.0));
        let k = ui.ctx().animate_value_with_time(ui.scope_id().with(("raíces", &drive.root)), k, if still { 0.0 } else { 1.0 });
        let mut m = Mesh::default();
        shown.roots(&mut m, canvas, &p, k, feather);
        if !m.is_empty() {
            ground.add(Shape::mesh(m));
        }

        if let Some(making) = making {
            st.focus = None;
            self.room_ui(ui, &ground, canvas, column, &shown, making, real, wait, &mut act);
            return act;
        }

        // ---- Qué hay bajo el ratón
        let resp = ui.interact(canvas, ui.scope_id().with("corte"), Sense::CLICK);
        resp.widget_info(|| WidgetInfo::labeled(Role::Image, true, lang.fill("Dibujo del disco {}", "Drawing of drive {}", &[&letter(&drive)])));
        let walk = st.spot.as_ref().and_then(|s| s.walk(g));
        let hover = resp.hover_pos().filter(|_| shown.t >= 1.0).map(|at| shown.scene.hit(at));
        let stone_of = |q: &Piece| -> Option<&Stone> {
            let list = match &walk {
                Some((layer, path)) => path.last().map_or(&layer.stones, |s| &s.inside),
                None => &g.strata.iter().find(|s| s.layer == q.layer)?.stones,
            };
            list.get(q.item?)
        };
        let mut lit = None;
        let (mut lit_slice, mut lit_key) = (None, None);
        if let Some((slice, piece)) = hover {
            let stone = piece.as_ref().and_then(stone_of);
            lit = piece.filter(|_| stone.is_some());
            lit_slice = slice.filter(|_| walk.is_none());
            let target = match (&st.spot, slice, stone) {
                (None, Some(Slice::Layer(layer)), s) => {
                    let mut spot = Spot { layer, keys: Vec::new() };
                    s.into_iter().for_each(|s| spot.enter(s));
                    Some(spot)
                }
                (Some(here), _, Some(s)) => {
                    let mut spot = here.clone();
                    spot.enter(s);
                    Some(spot)
                }
                _ => None,
            };
            if target.is_some() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            let name = stone.map(|s| (stone_label(lang, s), s.bytes, more_than(lang, g, s))).or_else(|| match (slice, &walk) {
                (Some(Slice::Layer(l)), None) => Some((layer_label(lang, g, l).into(), g.strata.iter().find(|s| s.layer == l)?.bytes, None)),
                _ => None,
            });
            if let Some((name, bytes, more)) = name {
                resp.clone().on_hover_ui_at_pointer(|ui| {
                    ui.set_max_width(320.0);
                    ui.spacing_mut().item_spacing.y = 3.0;
                    ui.label(RichText::new(name).font(theme::strong(15.0)).color(p.text));
                    ui.label(RichText::new(lang.fill("{} · {} del disco", "{} · {} of the drive", &[&fmt_size(lang, bytes), &percent(lang, bytes, g.drive.total)])).font(theme::body(13.5)).color(p.dim));
                    if let Some(more) = more {
                        ui.label(RichText::new(more).font(theme::strong(13.5)).color(p.warn));
                    }
                });
            }
            if resp.clicked() && target.is_some() {
                act = Some(Act::Go(target));
            }
        }

        // ---- Nombres de las capas, o la ficha de donde se está
        match (&st.spot, &walk) {
            (Some(spot), Some((layer, path))) => {
                let wait = g.pending > 0 || land.is_some_and(|l| l.recalled);
                let at = self.spot_ui(ui, column, spot, layer, path, g, wait, deep, &mut st.focus, &mut act);
                lit_key = at;
            }
            _ => {
                let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(column).id_salt("capas"));
                ui.set_opacity(back);
                for name in shown.scene.names.clone() {
                    let rect = Rect::from_x_y_ranges(column.x_range(), name.top..=name.bottom);
                    let row = self.layer_row(&ui, rect, name.what, g, lit_slice == Some(name.what), &p);
                    if name.what == Slice::Free && land.is_some() {
                        // Junto al nombre, en su misma línea.
                        let y = rect.center().y - if rect.height() >= TWO_LINES { 9.5 } else { 0.0 };
                        let left = rect.left() + 32.0 + kit::galley(ui.painter(), lang.pick("Libre", "Free"), theme::strong(15.0), p.text).size().x;
                        let slot = Rect::from_min_max(pos2(left, y - 13.0), pos2(rect.right(), y + 13.0));
                        let open = ui.scope_builder(egui::UiBuilder::new().max_rect(slot), |ui| kit::btn(lang.pick("Hacer sitio", "Make room")).icon(icons::SHOVEL).primary().small().tall(26.0).show(ui)).inner;
                        if st.focus.take_if(|f| *f == Focus::Room).is_some() {
                            open.request_focus();
                        }
                        if open.clicked() {
                            act = Some(Act::Room(room::Act::Open));
                        }
                    }
                    if let Slice::Layer(l) = name.what {
                        if st.focus.take_if(|f| *f == Focus::Layer(l)).is_some() {
                            row.request_focus();
                        }
                        if row.hovered() || row.has_focus() {
                            lit_slice = Some(name.what);
                        }
                        if row.clicked() {
                            act = Some(Act::Go(Some(Spot { layer: l, keys: Vec::new() })));
                        }
                    }
                }
            }
        }

        // ---- Lo que se enciende
        if shown.t >= 1.0 {
            if let Some(slice) = lit_slice {
                let mut m = Mesh::default();
                shown.pour_one(&mut m, gap, slice, &p, 1.0, 1.0, feather);
                ui.painter().add(Shape::mesh(m));
                let mut m = Mesh::default();
                shown.veil(&mut m, canvas, slice);
                ground.add(Shape::mesh(m));
            }
            if let Some(q) = lit.or_else(|| shown.scene.pieces.iter().find(|q| Some(q.key) == lit_key && q.item.is_some()).copied()) {
                let mut m = Mesh::default();
                strata::stone_lit(&mut m, &q, &p, feather);
                ground.add(Shape::mesh(m));
            }
        }

        self.stone_signs(ui, &ground, &shown, &stone_of, if zooming { ((shown.t - 0.55) / 0.45).clamp(0.0, 1.0) } else { 1.0 }, Rect::NOTHING);
        if st.spot.is_none() {
            self.sky_text(&ground, ui.painter(), canvas, &shown, g, &p, back);
        }
        act
    }

    /// Los letreros sobre las piedras. En `cover` no se escribe ninguno.
    #[allow(clippy::too_many_arguments)]
    fn stone_signs<'a>(&self, ui: &Ui, ground: &Painter, shown: &Shown, stone_of: &dyn Fn(&Piece) -> Option<&'a Stone>, alpha: f32, cover: Rect) {
        let (s, lang, dark) = (Soil::of(ui), self.lang, ui.visuals().dark_mode);
        for q in &shown.scene.pieces {
            if let Some(x) = stone_of(q) {
                let icon = if let What::Program(id) = &x.what { self.inv.icons.get(id).map(Some).or(Some(None)) } else { None };
                let size = fmt_size(lang, x.bytes);
                let more = (x.grown > 0).then(|| format!("{size} · {}", plus(lang, x.grown)));
                sign(ground, q.rect, &stone_label(lang, x), &[more, Some(size)].into_iter().flatten().collect::<Vec<_>>(), icon, &s, dark, alpha, cover);
            }
        }
    }

    fn disk_head(&self, ui: &mut Ui, st: &DiskState, act: &mut Option<Act>) {
        let (p, lang) = (Palette::of(ui), self.lang);
        let low = ui.max_rect().height() < LOW;
        let land = st.lands.get(&st.root);
        let working = land.and_then(|l| l.work);
        // ---- Título, discos y volver a medir, de izquierda a derecha
        ui.horizontal(|ui| {
            let busy = st.room.as_ref().is_some_and(room::RoomState::busy);
            let drives = st.drives.as_deref().filter(|_| !busy).unwrap_or_default();
            let tabs: Vec<(usize, String)> = if drives.len() > 1 { drives.iter().enumerate().map(|(i, d)| (i, if drives.len() > 3 || low { letter(d) } else { drive_name(d) })).collect() } else { Vec::new() };
            let tabs: Vec<(usize, &str)> = tabs.iter().map(|(i, s)| (*i, s.as_str())).collect();
            let wide: f32 = tabs.iter().map(|(_, s)| kit::galley(ui.painter(), *s, theme::strong(13.5), p.text).size().x + 28.0).sum::<f32>() + if tabs.is_empty() { 0.0 } else { 16.0 };
            let all = ui.available_width();
            ui.vertical(|ui| {
                ui.set_width((all - wide - 44.0).max(120.0));
                let title = if st.room.is_some() { lang.pick("¿Cuánto sitio necesitas?", "How much space do you need?") } else { lang.pick("¿En qué se va tu disco?", "What fills your disk?") };
                kit::title(ui, title, if low { 21.0 } else { 27.0 });
            });
            if !tabs.is_empty() {
                let mut at = drives.iter().position(|d| d.root == st.root).unwrap_or(0);
                if kit::segmented(ui, lang.pick("Disco", "Drive"), &tabs, &mut at) {
                    *act = Some(Act::Drive(drives[at].root.clone()));
                }
            }
            if kit::icon_btn(ui, icons::ARROWS_CLOCKWISE, lang.pick("Volver a medir (F5)", "Measure again (F5)"), self.inv.complete && land.is_some() && working.is_none() && !busy).clicked() {
                *act = Some(Act::Again);
            }
        });
        if let Some(making) = &st.room {
            return self.room_head(ui, st, making, act);
        }
        // ---- Dónde se está, o lo que más ocupa
        if let Some((land, spot, (_, path))) = st.spot.as_ref().zip(land).and_then(|(s, l)| Some((l, s, s.walk(&l.ground)?))) {
            return self.crumbs(ui, st, &land.ground, spot, &path, act);
        }
        ui.allocate_ui_with_layout(vec2(ui.available_width(), 30.0), Layout::left_to_right(Align::Center), |ui| {
            let done = working.map_or(0, |(_, k)| (k * 100.0) as u32);
            if let Some(won) = self.room_won(st) {
                let p = Palette::of(ui);
                ui.spacing_mut().item_spacing.x = 6.0;
                kit::glyph(ui, icons::CHECK_CIRCLE, theme::icon_fill(18.0), p.accent);
                ui.label(RichText::new(won).font(theme::strong(14.0)).color(p.text));
                return;
            }
            let text = match (land, land.and_then(|l| l.done)) {
                _ if !self.inv.complete => lang.pick("Mirando qué programas tienes…", "Looking at which programs you have…").to_string(),
                (None, _) => String::new(),
                (_, None) if working.is_some() => lang.fill("Midiendo… {}\u{a0}%. Puedes seguir a lo tuyo: no hace falta quedarse aquí.", "Measuring… {}%. Feel free to do something else: no need to stay here.", &[&done]),
                (_, None) => lang.pick("No se ha podido medir entero. Prueba otra vez.", "It could not be measured in full. Try again.").into(),
                (Some(l), Some(when)) if l.recalled && working.is_some() => lang.fill("Así estaba {}. Midiendo cómo está ahora… {}\u{a0}%.", "This is how it was {}. Measuring how it is now… {}%.", &[&ago(lang, when), &done]),
                (Some(l), Some(when)) => {
                    let tail = if working.is_some() { lang.fill("Midiendo otra vez… {}\u{a0}%.", "Measuring again… {}%.", &[&done]) } else { lang.fill("Medido {}.", "Measured {}.", &[&ago(lang, when)]) };
                    if l.ground.strata.iter().flat_map(|s| &s.stones).any(|s| s.grown > 0) {
                        return self.growth(ui, &l.ground, &tail, act);
                    }
                    let (top, change) = (insight(lang, &l.ground), i18n::free_since(lang, &l.ground, Utc::now()));
                    let all = [Some(top.as_str()), change.as_deref(), Some(&tail)].into_iter().flatten().collect::<Vec<_>>().join(" ");
                    // Si no cabe todo, lo que ha cambiado dice más que lo que más ocupa.
                    match change {
                        Some(change) if kit::galley(ui.painter(), &all, theme::body(14.0), p.dim).size().x > ui.available_width() => format!("{change} {tail}"),
                        _ => all,
                    }
                }
            };
            kit::dim(ui, text);
        });
    }

    /// Lo que más ha crecido desde la otra vez, para ir a verlo.
    fn growth(&self, ui: &mut Ui, g: &Ground, tail: &str, act: &mut Option<Act>) {
        let (lang, now) = (self.lang, Utc::now());
        let Some(past) = g.past else { return };
        ui.spacing_mut().item_spacing.x = 4.0;
        let wide = |ui: &Ui, t: &str| kit::galley(ui.painter(), t, theme::body(14.0), egui::Color32::PLACEHOLDER).size().x + 4.0;
        let list: Vec<(Spot, Hop)> = g.grown().into_iter().take(3).map(|(layer, s)| {
            let mut spot = Spot { layer, keys: Vec::new() };
            spot.enter(s);
            (spot, Hop { text: kit::truncate_chars(&stone_label(lang, s), 40), more: plus(lang, s.grown), here: false })
        }).collect();
        let links: Vec<f32> = list.iter().map(|(_, h)| h.width(ui) + 4.0).collect();
        let mut room = ui.available_width() - wide(ui, tail);
        let short = lang.fill("Lo que más ha crecido desde {}:", "What has grown the most since {}:", &[&i18n::since_day(lang, past.when, now, false)]);
        // Con sitio, también cuánto se ha perdido.
        let long = i18n::free_since(lang, g, now).filter(|_| past.free > g.drive.free).map(|t| format!("{t} {}", lang.pick("Lo que más ha crecido:", "What has grown the most:")));
        let lead = long.filter(|t| wide(ui, t) + links.iter().sum::<f32>() <= room).unwrap_or(short);
        room -= wide(ui, &lead);
        // Sin sitio para el primero entero, lo que sobra es cuándo se midió.
        let tight = links.first().is_some_and(|w| *w > room);
        if tight {
            room += wide(ui, tail);
        }
        kit::dim(ui, lead);
        for (i, ((spot, hop), w)) in list.into_iter().zip(links).enumerate() {
            // El primero siempre, aunque su nombre no quepa entero.
            if i > 0 && w > room {
                break;
            }
            if hop.show(ui, room).clicked() {
                *act = Some(Act::Go(Some(spot)));
            }
            room -= w;
        }
        if !tight {
            kit::dim(ui, tail);
        }
    }

    /// «‹ Volver   C: › Juegos › Cyberpunk 2077». Se puede pulsar cada uno.
    fn crumbs(&self, ui: &mut Ui, st: &DiskState, g: &Ground, spot: &Spot, path: &[&Stone], act: &mut Option<Act>) {
        let (p, lang) = (Palette::of(ui), self.lang);
        ui.allocate_ui_with_layout(vec2(ui.available_width(), 30.0), Layout::left_to_right(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let back = kit::btn(lang.pick("Volver", "Back")).icon(icons::ARROW_LEFT).small().show(ui);
            if st.focus == Some(Focus::Back) {
                back.request_focus();
            }
            if back.clicked() {
                *act = Some(Act::Up);
            }
            ui.add_space(8.0);
            let mut all = vec![(st.drive().map(letter).unwrap_or_default(), None), (layer_label(lang, g, spot.layer).to_string(), Some(Spot { layer: spot.layer, keys: Vec::new() }))];
            all.extend(path.iter().enumerate().map(|(i, s)| (kit::truncate_chars(&stone_label(lang, s), 40), Some(Spot { layer: spot.layer, keys: spot.keys[..=i].to_vec() }))));
            // Si no caben todos, los del medio sobran.
            let wide = |ui: &Ui, t: &str| kit::galley(ui.painter(), t, theme::strong(14.0), p.text).size().x + 26.0;
            let mut room = ui.available_width() - all.iter().map(|(t, _)| wide(ui, t)).sum::<f32>();
            let mut cut = false;
            while room < 0.0 && all.len() > 2 {
                room += wide(ui, &all.remove(1).0) - if cut { 0.0 } else { 40.0 };
                cut = true;
            }
            let last = all.len() - 1;
            for (i, (text, to)) in all.into_iter().enumerate() {
                if i > 0 {
                    kit::glyph(ui, icons::CARET_RIGHT, theme::icon(12.0), p.faint);
                    if i == 1 && cut {
                        ui.label(RichText::new("…").color(p.faint));
                        kit::glyph(ui, icons::CARET_RIGHT, theme::icon(12.0), p.faint);
                    }
                }
                let room = ui.available_width();
                if (Hop { text, more: String::new(), here: i == last }).show(ui, room).clicked() {
                    *act = Some(Act::Go(to));
                }
            }
        });
    }

    /// Una capa: su color, su nombre, lo que ocupa y lo mayor que tiene.
    fn layer_row(&self, ui: &Ui, rect: Rect, what: Slice, g: &Ground, lit: bool, p: &Palette) -> Response {
        let lang = self.lang;
        let layer = g.strata.iter().find(|s| what == Slice::Layer(s.layer));
        let alarm = if what == Slice::Free { strata::alarm(g.drive.free as f32 / g.drive.total.max(1) as f32) } else { 0.0 };
        let (name, bytes, hint) = match (what, layer) {
            (Slice::Layer(l), Some(s)) => (layer_label(lang, g, l), s.bytes, self.layer_hint(s)),
            (Slice::Pending, _) => (lang.pick("Por mirar", "Not measured yet"), g.pending, String::new()),
            // Desde que queda la décima parte, como en Inicio.
            _ => (lang.pick("Libre", "Free"), g.drive.free, if alarm >= 0.4 { lang.pick("Casi lleno", "Almost full").into() } else { String::new() }),
        };
        let button = layer.is_some();
        let resp = ui.interact(rect.shrink2(vec2(0.0, 1.0)), ui.scope_id().with(("capa", what)), if button { Sense::click() } else { Sense::hover() });
        let (size, share) = (fmt_size(lang, bytes), percent(lang, bytes, g.drive.total));
        resp.widget_info(|| WidgetInfo::labeled(if button { Role::Button } else { Role::Label }, true, format!("{name}, {size}, {share}")));
        if !hint.is_empty() {
            kit::described(&resp, hint.as_str());
        }
        let painter = ui.painter();
        let t = ui.ctx().animate_bool_with_time(resp.id, button && (lit || resp.hovered() || resp.has_focus()), ui.style().animation_time);
        let tone = what.tone(p.dark);
        let color = match what {
            Slice::Free => p.accent.lerp_to_gamma(p.danger, alarm),
            Slice::Pending => p.faint,
            Slice::Layer(_) => tone.stone,
        };
        let loud = |c: egui::Color32| c.lerp_to_gamma(p.danger, alarm);
        let body = rect.shrink2(vec2(0.0, 2.0));
        painter.rect_filled(body, 10, p.card_hover.gamma_multiply(t));
        painter.rect_filled(Rect::from_min_max(pos2(rect.left(), rect.top() + 6.0), pos2(rect.left() + 5.0, rect.bottom() - 6.0)), 2, color);
        let two = rect.height() >= TWO_LINES;
        let (x0, x1) = (rect.left() + 18.0, rect.right() - 10.0);
        let y = rect.center().y - if two { 9.5 } else { 0.0 };
        let big = kit::galley(painter, size, theme::strong(15.0), loud(p.text));
        let small = kit::galley(painter, share, theme::body(13.0), p.dim);
        let mut right = x1 - big.size().x;
        painter.galley(pos2(right, y - big.size().y / 2.0), big, loud(p.text));
        if two {
            let w = small.size().x;
            painter.galley(pos2(x1 - w, y + 19.5 - small.size().y / 2.0), small, p.dim);
            kit::text_fit(painter, pos2(x0, y + 19.5), Align2::LEFT_CENTER, &hint, theme::body(13.0), loud(p.dim), x1 - w - x0 - 12.0);
        } else if rect.width() > 330.0 {
            right -= 48.0;
            painter.galley(pos2(right + 38.0 - small.size().x, y - small.size().y / 2.0), small, p.dim);
        }
        kit::text_fit(painter, pos2(x0, y), Align2::LEFT_CENTER, name, theme::strong(15.0), p.text, right - x0 - 10.0);
        if resp.has_focus() {
            painter.rect_stroke(body, 10, Stroke::new(2.0, p.info), egui::StrokeKind::Outside);
        }
        if button { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp }
    }

    /// Lo mayor que tiene una capa, en una línea.
    fn layer_hint(&self, s: &Stratum) -> String {
        let lang = self.lang;
        match s.layer {
            Layer::Kept => lang.fill("Se borra a los {} días, menos lo tuyo", "Deleted after {} days, except what is yours", &[&self.settings.quarantine_days]),
            _ => s.stones.iter().take(4).map(|x| stone_label(lang, x)).collect::<Vec<_>>().join(", "),
        }
    }

    /// Lo que se está mirando: qué es, qué se puede hacer y qué tiene dentro. `wait`: aún se está midiendo.
    /// Da la fila encendida.
    #[allow(clippy::too_many_arguments)]
    fn spot_ui(&self, ui: &mut Ui, column: Rect, spot: &Spot, layer: &Stratum, path: &[&Stone], g: &Ground, wait: bool, alpha: f32, focus: &mut Option<Focus>, act: &mut Option<Act>) -> Option<u64> {
        let (p, lang) = (Palette::of(ui), self.lang);
        // Quien pulsa `.ollama` busca esa carpeta, aunque lo que se vea sea lo que hay al final de su pasillo.
        let inside = path.last().map_or(&layer.stones, |s| &s.inside);
        let path = path.get(..=entrance(path)).unwrap_or_default();
        let stone = path.last().copied();
        let (name, bytes) = stone.map_or_else(|| (layer_label(lang, g, layer.layer).to_string(), layer.bytes), |s| (stone_label(lang, s), s.bytes));
        let mut lit = None;
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(column).id_salt(("ficha", spot.layer as usize, spot.keys.clone())));
        ui.set_opacity(alpha);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(&mut ui, |ui| {
            ui.set_width(ui.available_width() - 6.0);
            ui.spacing_mut().item_spacing.y = 4.0;
            kit::title(ui, &name, 23.0);
            ui.label(RichText::new(lang.fill("{} · {} del disco", "{} · {} of the drive", &[&fmt_size(lang, bytes), &percent(lang, bytes, g.drive.total)])).font(theme::strong(15.0)).color(p.text));
            if let Some(more) = stone.and_then(|s| more_than(lang, g, s)) {
                ui.label(RichText::new(more).font(theme::strong(14.0)).color(p.warn));
            }
            if let Some(s) = stone.filter(|s| !s.path.is_empty()) {
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
                kit::read(ui, r, "ruta", s.path.as_str());
                kit::paint_path(ui.painter(), r.left_center(), Align2::LEFT_CENTER, &s.path, 12.0, p.dim, r.width());
            }
            let about = match stone {
                Some(_) => about(lang, layer.layer, path),
                None => about_layer(lang, g, layer.layer, self.settings.quarantine_days),
            };
            if !about.is_empty() {
                ui.add_space(4.0);
                kit::dim(ui, about);
            }
            let deeds = self.deeds(layer.layer, path);
            if !deeds.is_empty() {
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                    for (i, (text, icon, deed)) in deeds.into_iter().enumerate() {
                        let b = kit::btn(text).icon(icon).small();
                        if (if i == 0 { b.primary() } else { b }).show(ui).clicked() {
                            *act = Some(Act::Do(deed));
                        }
                    }
                });
            }
            ui.add_space(14.0);
            if inside.is_empty() {
                let text = if wait { lang.pick("Lo que hay dentro se verá al acabar de medir.", "You will see what is inside once the measuring ends.") } else { lang.pick("No hay nada grande dentro.", "There is nothing big inside.") };
                kit::dim(ui, text);
                return;
            }
            ui.label(RichText::new(lang.pick("Lo que más ocupa dentro", "What takes up most inside")).font(theme::strong(13.5)).color(p.dim));
            ui.spacing_mut().item_spacing.y = 0.0;
            for s in inside {
                let key = strata::key(layer.layer, s);
                let row = self.stone_row(ui, layer.layer, s, bytes, key);
                if focus.take_if(|f| *f == Focus::Stone(key)).is_some() {
                    row.request_focus();
                }
                if row.hovered() || row.has_focus() {
                    lit = Some(key);
                }
                if row.clicked() {
                    let mut to = spot.clone();
                    to.enter(s);
                    *act = Some(Act::Go(Some(to)));
                }
            }
            let rest = bytes.saturating_sub(worker::sum_bytes(inside.iter().map(|s| s.bytes)));
            // Menos de una milésima no cambia ninguna cuenta.
            if rest > bytes / 1000 {
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
                let (text, size) = (lang.pick("Cosas pequeñas", "Small things"), fmt_size(lang, rest));
                resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{text}, {size}")));
                ui.painter().text(pos2(r.left() + 38.0, r.center().y), Align2::LEFT_CENTER, text, theme::body(13.5), p.dim);
                ui.painter().text(pos2(r.right() - 10.0, r.center().y), Align2::RIGHT_CENTER, size, theme::body(13.5), p.dim);
            }
            kit::follow_focus(ui);
        });
        focus.take_if(|f| *f == Focus::Back);
        lit
    }

    /// Algo de dentro: qué es, cómo se llama y cuánto de lo que se mira es suyo.
    fn stone_row(&self, ui: &mut Ui, layer: Layer, s: &Stone, of: u64, key: u64) -> Response {
        let (p, lang) = (Palette::of(ui), self.lang);
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::click());
        let (name, size, more) = (stone_label(lang, s), fmt_size(lang, s.bytes), (s.grown > 0).then(|| plus(lang, s.grown)));
        resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, [Some(name.as_str()), Some(&size), more.as_deref()].into_iter().flatten().collect::<Vec<_>>().join(", ")));
        if !s.path.is_empty() {
            kit::described(&resp, s.path.as_str());
        }
        if !ui.is_rect_visible(rect) {
            return resp;
        }
        let t = ui.ctx().animate_bool_with_time(ui.scope_id().with(("dentro", key)), resp.hovered() || resp.has_focus(), ui.style().animation_time);
        let painter = ui.painter();
        painter.rect_filled(rect.shrink2(vec2(0.0, 1.0)), 9, p.card_hover.gamma_multiply(t));
        let c = pos2(rect.left() + 19.0, rect.center().y);
        match &s.what {
            What::Program(id) => kit::seed(painter, Rect::from_center_size(c, Vec2::splat(22.0)), &s.name, self.inv.icons.get(id), p.dark),
            what => drop(painter.text(c, Align2::CENTER_CENTER, glyph(what), theme::icon(19.0), p.dim)),
        }
        let g = kit::galley(painter, size, theme::strong(13.5), p.text);
        let (x0, x1) = (rect.left() + 38.0, rect.right() - 10.0);
        let mut left = x1 - g.size().x;
        painter.galley(pos2(left, c.y - 6.0 - g.size().y / 2.0), g, p.text);
        if let Some(more) = more {
            let g = kit::galley(painter, more, theme::strong(13.0), p.warn);
            left -= g.size().x + 8.0;
            painter.galley(pos2(left, c.y - 6.0 - g.size().y / 2.0), g, p.warn);
        }
        kit::text_fit(painter, pos2(x0, c.y - 6.0), Align2::LEFT_CENTER, &name, theme::strong(13.5), p.text, left - x0 - 12.0);
        let bar = Rect::from_min_max(pos2(x0, c.y + 9.0), pos2(x1, c.y + 12.0));
        kit::bar(painter, bar, s.bytes as f32 / of.max(1) as f32, p.border.gamma_multiply(0.55), strata::tone(Some(layer), p.dark).stone.lerp_to_gamma(p.text, if p.dark { 0.25 } else { 0.0 }));
        if resp.has_focus() {
            painter.rect_stroke(rect.shrink2(vec2(2.0, 1.0)), 9, Stroke::new(2.0, p.info), egui::StrokeKind::Inside);
        }
        resp.on_hover_cursor(CursorIcon::PointingHand)
    }

    /// Lo que se puede hacer con lo que se está mirando, lo más útil primero.
    fn deeds(&self, layer: Layer, path: &[&Stone]) -> Vec<(&'static str, &'static str, Deed)> {
        let (lang, stone) = (self.lang, path.last().copied());
        let mut out = Vec::new();
        let clean = (lang.pick("Ir a Limpieza", "Go to Clean-up"), icons::BROOM, Deed::Cleanup);
        match (layer, stone.map(|s| &s.what)) {
            (Layer::Trash, _) => out.push(clean),
            (Layer::Kept, _) => out.push((lang.pick("Ir al Historial", "Go to History"), icons::CLOCK_COUNTER_CLOCKWISE, Deed::History)),
            (_, Some(What::Program(id))) => {
                if let Some(q) = self.inv.get(id) {
                    if !q.is_runtime && !raiz_core::engine::is_self(q) {
                        out.push((lang.pick("Desinstalar", "Uninstall"), icons::TRASH, Deed::Uninstall(id.clone())));
                    }
                    out.push((lang.pick("Ver en Programas", "See in Programs"), icons::APP_WINDOW, Deed::Program(id.clone())));
                }
            }
            // Dentro de lo de un programa: quitarlo no es quitar solo esta carpeta, así que se va a su ficha.
            (_, Some(What::Folder | What::File)) => {
                if let Some(What::Program(id)) = whose(path).map(|s| &s.what)
                    && self.inv.get(id).is_some() {
                    out.push((lang.pick("Ver en Programas", "See in Programs"), icons::APP_WINDOW, Deed::Program(id.clone())));
                }
            }
            (_, Some(What::Windows(Part::OldWindows | Part::Updates))) => out.push((lang.pick("Abrir Almacenamiento", "Open Storage"), icons::GEAR_SIX, Deed::Storage)),
            (_, Some(What::Windows(Part::RestorePoints))) => out.push((lang.pick("Abrir Protección del sistema", "Open System Protection"), icons::SHIELD_CHECK, Deed::Protection)),
            (_, Some(What::Windows(Part::Hibernation))) => out.push((lang.pick("Copiar la orden", "Copy the command"), icons::COPY, Deed::Copy("powercfg /h off"))),
            _ => {}
        }
        // Las carpetas de Windows no se abren: ahí no hay nada que hacer a mano.
        if let Some(s) = stone.filter(|s| !s.path.is_empty() && layer != Layer::Kept && !matches!(s.what, What::Windows(_) | What::Bin | What::Account)) {
            let text = if s.what == What::File { lang.pick("Ver en el Explorador", "Show in Explorer") } else { lang.pick("Abrir la carpeta", "Open the folder") };
            out.push((text, icons::FOLDER_OPEN, Deed::Folder(s.path.clone())));
        }
        out
    }

    /// Lo libre, escrito en el cielo, y hasta dónde llegaría la tierra con el disco lleno.
    #[allow(clippy::too_many_arguments)]
    fn sky_text(&self, ground: &Painter, page: &Painter, canvas: Rect, shown: &Shown, g: &Ground, p: &Palette, alpha: f32) {
        let lang = self.lang;
        full_mark(page, canvas, lang, g, p.faint.gamma_multiply(alpha));
        let Some(sky) = shown.scene.band(Slice::Free).filter(|b| b.height() >= 38.0) else { return };
        let color = p.text.lerp_to_gamma(p.danger, strata::alarm(g.drive.free as f32 / g.drive.total.max(1) as f32)).gamma_multiply(alpha);
        let (free, of) = sky_sign(ground, canvas, lang, g, color);
        let at = pos2(canvas.left() + 28.0, sky.center() - 4.0 - free.size().y / 2.0 - if of.is_some() { 9.0 } else { 0.0 });
        if let Some(of) = of {
            ground.galley_with_override_text_color(at + vec2(1.0, free.size().y - 2.0), of, p.dim.gamma_multiply(alpha));
        }
        ground.galley_with_override_text_color(at, free, color);
    }
}

/// Hasta dónde llegaría la tierra con el disco lleno.
fn full_mark(page: &Painter, canvas: Rect, lang: Lang, g: &Ground, color: egui::Color32) {
    page.extend(Shape::dashed_line(&[canvas.left_top() + vec2(28.0, 0.0), canvas.right_top()], Stroke::new(1.0, color.gamma_multiply(0.55)), 4.0, 5.0));
    page.text(pos2(canvas.right(), canvas.top() - 4.0), Align2::RIGHT_BOTTOM, lang.fill("Lleno: {}", "Full: {}", &[&fmt_size(lang, g.drive.total)]), theme::body(12.5), color);
}

/// «61,4 GB libres» y, si hay cielo de sobra, «13 % de 476 GB».
fn sky_sign(painter: &Painter, canvas: Rect, lang: Lang, g: &Ground, color: egui::Color32) -> (Arc<Galley>, Option<Arc<Galley>>) {
    let tall = canvas.height() * g.drive.free as f32 / g.drive.total.max(1) as f32;
    let (w, free) = (canvas.width() - 40.0, lang.fill("{} libres", "{} free", &[&fmt_size(lang, g.drive.free)]));
    let size = if tall >= 96.0 && w > 300.0 { 34.0 } else { 21.0 };
    let of = (tall >= 96.0).then(|| {
        let of = lang.fill("{} de {}", "{} of {}", &[&percent(lang, g.drive.free, g.drive.total), &fmt_size(lang, g.drive.total)]);
        kit::galley_fit(painter, &of, theme::body(14.0), color, w)
    });
    // En un cielo estrecho (letra muy grande, ventana mínima) la cifra se achica antes que cortarse.
    let size = [size, 17.0].into_iter().find(|s| kit::galley(painter, free.as_str(), theme::display(*s), color).size().x <= w).unwrap_or(14.0);
    (kit::galley_fit(painter, &free, theme::display(size), color, w), of)
}

/// El nombre de una cosa sobre su piedra, si cabe, y debajo el primero de `sizes` que quepa. `icon`: es un
/// programa, con su icono o sin él.
#[allow(clippy::too_many_arguments)]
fn sign(painter: &Painter, r: Rect, name: &str, sizes: &[String], icon: Option<Option<&egui::TextureHandle>>, s: &Soil, dark: bool, alpha: f32, cover: Rect) {
    let small = r.size().min_elem();
    let room = r.shrink2(vec2((r.width() * 0.06).clamp(5.0, 16.0), (r.height() * 0.06).clamp(3.0, 12.0))).size();
    if room.x < 46.0 || room.y < 15.0 || alpha <= 0.0 {
        return;
    }
    // Ninguna palabra se parte: antes, la letra algo más pequeña o el nombre cortado.
    let widest = |f: f32| name.split_whitespace().map(|w| kit::galley(painter, w, theme::strong(f), s.text).size().x).fold(0.0, f32::max);
    let big = (small * 0.105).clamp(12.5, 19.0);
    let whole = [big, 14.0, 12.5, 11.5].into_iter().find(|f| *f <= big && widest(*f) <= room.x);
    let font = whole.unwrap_or(12.5);
    let lay = |rows: usize| {
        let mut job = LayoutJob::simple(kit::truncate_chars(name, 80), theme::strong(font), s.text, room.x);
        job.wrap.max_rows = rows;
        job.wrap.break_anywhere = rows == 1;
        job.halign = Align::Center;
        painter.layout_job(job)
    };
    let mut g = lay(if whole.is_some() && room.y > font * 4.6 { 2 } else { 1 });
    // Mejor el nombre entero que cortado y con su tamaño.
    if g.elided && whole.is_some() {
        let two = lay(2);
        if !two.elided && two.size().y <= room.y {
            g = two;
        }
    }
    let quiet = strata::quiet(s);
    let under = sizes.iter().map(|t| kit::galley(painter, t.as_str(), theme::body((font * 0.9).max(11.5)), quiet)).find(|u| u.size().x <= room.x && g.size().y + u.size().y <= room.y);
    let pic = if icon.is_some() && small >= 96.0 { (small * 0.2).clamp(24.0, 44.0) } else { 0.0 };
    let size = vec2(under.as_ref().map_or(0.0, |u| u.size().x).max(g.size().x).max(pic), g.size().y + under.as_ref().map_or(0.0, |u| u.size().y) + if pic > 0.0 { pic + 7.0 } else { 0.0 });
    let all = Rect::from_center_size(r.center(), size);
    if all.intersects(cover) {
        return;
    }
    let mut y = all.top();
    if pic > 0.0 {
        if alpha >= 1.0 {
            kit::seed(painter, Rect::from_center_size(pos2(r.center().x, y + pic / 2.0), Vec2::splat(pic)), name, icon.flatten(), dark);
        }
        y += pic + 7.0;
    }
    let tall = g.size().y;
    painter.galley_with_override_text_color(pos2(r.center().x, y), g, s.text.gamma_multiply(alpha));
    if let Some(under) = under {
        let at = pos2(r.center().x - under.size().x / 2.0, y + tall);
        painter.galley_with_override_text_color(at, under, quiet.gamma_multiply(alpha));
    }
}

/// Un nombre al que se puede ir. `more`: lo que ha crecido, si es por eso.
struct Hop {
    text: String,
    more: String,
    /// Ya se está ahí.
    here: bool,
}

impl Hop {
    /// Lo que va detrás del nombre y lo que ocupa eso, márgenes incluidos.
    fn tail(&self, ui: &Ui, p: &Palette) -> (Option<Arc<Galley>>, f32) {
        let g = (!self.more.is_empty()).then(|| kit::galley(ui.painter(), self.more.as_str(), theme::strong(14.0), p.warn));
        let wide = g.as_ref().map_or(8.0, |g| g.size().x + 14.0);
        (g, wide)
    }

    fn width(&self, ui: &Ui) -> f32 {
        let p = Palette::of(ui);
        kit::galley(ui.painter(), self.text.as_str(), theme::strong(14.0), p.text).size().x + self.tail(ui, &p).1
    }

    fn show(self, ui: &mut Ui, room: f32) -> Response {
        let p = Palette::of(ui);
        let (more, tail) = self.tail(ui, &p);
        let g = kit::galley_fit(ui.painter(), &self.text, theme::strong(14.0), p.text, (room - tail).max(48.0));
        let (rect, resp) = ui.allocate_exact_size(vec2(g.size().x + tail, 28.0), if self.here { Sense::hover() } else { Sense::click() });
        let label = if self.more.is_empty() { self.text } else { format!("{}, {}", self.text, self.more) };
        resp.widget_info(|| WidgetInfo::labeled(if self.here { Role::Label } else { Role::Link }, true, &label));
        let on = !self.here && (resp.hovered() || resp.has_focus());
        if on {
            ui.painter().rect_filled(rect, 6, p.card_hover);
        }
        let x = rect.left() + 4.0;
        let wide = g.size().x;
        ui.painter().galley_with_override_text_color(pos2(x, rect.center().y - g.size().y / 2.0), g, if on || self.here || more.is_some() { p.text } else { p.dim });
        if let Some(more) = more {
            ui.painter().galley(pos2(x + wide + 6.0, rect.center().y - more.size().y / 2.0), more, p.warn);
        }
        if resp.has_focus() {
            ui.painter().rect_stroke(rect, 6, Stroke::new(2.0, p.info), egui::StrokeKind::Outside);
        }
        if self.here { resp } else { resp.on_hover_cursor(CursorIcon::PointingHand) }
    }
}

/// «+24,0 GB»
fn plus(lang: Lang, bytes: u64) -> String {
    format!("+{}", fmt_size(lang, bytes))
}

/// «24,0 GB más que el 3 de diciembre», si ha crecido.
fn more_than(lang: Lang, g: &Ground, s: &Stone) -> Option<String> {
    let past = g.past.filter(|_| s.grown > 0)?;
    Some(lang.fill("{} más que {}", "{} more than {}", &[&fmt_size(lang, s.grown), &i18n::since_day(lang, past.when, Utc::now(), true)]))
}

/// «C:»
fn letter(d: &Drive) -> String {
    d.root.trim_end_matches('\\').to_string()
}

/// «C: Windows», como lo llama el Explorador.
fn drive_name(d: &Drive) -> String {
    if d.label.trim().is_empty() { letter(d) } else { format!("{} {}", letter(d), kit::truncate_chars(d.label.trim(), 16)) }
}

/// Lo que más ocupa, sin contar Windows: con él no se puede hacer gran cosa.
fn insight(lang: Lang, g: &Ground) -> String {
    let Some(top) = g.strata.iter().filter(|s| s.layer != Layer::Windows).max_by_key(|s| s.bytes) else {
        return lang.pick("Aquí no hay casi nada.", "There is hardly anything here.").into();
    };
    let args: [&dyn std::fmt::Display; 3] = [&layer_label(lang, g, top.layer), &fmt_size(lang, top.bytes), &percent(lang, top.bytes, g.drive.total)];
    if g.strata.iter().any(|s| s.bytes > top.bytes) {
        lang.fill("Después de Windows, lo que más ocupa es «{}»: {}, el {} del disco.", "After Windows, what takes up most is “{}”: {}, {} of the drive.", &args)
    } else {
        lang.fill("Lo que más ocupa es «{}»: {}, el {} del disco.", "What takes up most is “{}”: {}, {} of the drive.", &args)
    }
}

/// «hace 5 min». A partir de un día, como en el resto del programa.
fn ago(lang: Lang, when: DateTime<Utc>) -> String {
    match (Utc::now() - when).num_minutes() {
        ..1 => lang.pick("ahora mismo", "just now").into(),
        m @ 1..60 => lang.fill("hace {} min", "{} min ago", &[&m]),
        m @ 60..1440 => lang.fill("hace {} h", "{} h ago", &[&(m / 60)]),
        _ => i18n::fmt_ago(lang, when),
    }
}

fn glyph(what: &What) -> &'static str {
    match what {
        What::File => icons::FILE,
        What::Program(_) => icons::APP_WINDOW,
        What::Package => icons::STOREFRONT,
        What::Account => icons::USER,
        What::Shared => icons::PUZZLE_PIECE,
        What::Bin => icons::TRASH,
        What::Temp => icons::WIND,
        What::Kept => icons::CLOCK_COUNTER_CLOCKWISE,
        What::Windows(_) => icons::GEAR,
        What::Folder | What::Place(_) => icons::FOLDER,
    }
}

fn about_layer(lang: Lang, g: &Ground, l: Layer, days: u32) -> String {
    match l {
        Layer::Yours => lang.pick("Tus documentos, fotos y descargas. Raíz nunca marca nada de aquí por su cuenta: lo que te sobre, bórralo tú desde el Explorador.", "Your documents, photos and downloads. Raíz never ticks anything here on its own: delete what you no longer need from Explorer.").into(),
        Layer::Programs => lang.pick("Los programas que tienes instalados.", "The programs you have installed.").into(),
        Layer::Games => lang.pick("Suelen ser lo que más ocupa. Si quitas alguno y luego lo echas de menos, casi siempre se puede volver a descargar.", "They usually take up the most. If you remove one and miss it later, you can almost always download it again.").into(),
        Layer::Data => lang.pick("Lo que los programas van dejando fuera de su carpeta, casi siempre en carpetas escondidas. Lo de un programa de tu lista se va con él, menos lo que sea tuyo.", "What programs leave outside their own folder, almost always in hidden folders. What belongs to a program in your list goes with it, except what is yours.").into(),
        Layer::Trash => lang.pick("Lo que ya tiraste y los archivos de paso. Se quita en Limpieza.", "What you already threw away and temporary files. You can remove it in Clean-up.").into(),
        Layer::Kept => lang.fill("Lo que ha quitado Raíz y aún se puede devolver. Se borra a los {} días, al abrir Raíz. Lo tuyo se queda hasta que tú lo borres.", "What Raíz has removed and can still be put back. It is deleted after {} days, when you open Raíz. What is yours stays until you delete it.", &[&days]),
        Layer::Other => lang.pick("Lo que hay en el disco y no es de Windows, ni de un programa, ni está en tus carpetas de siempre.", "What is on the drive and belongs neither to Windows, nor to a program, nor to your usual folders.").into(),
        Layer::Windows => {
            let mut t = if g.windows {
                lang.pick("Raíz no toca Windows, pero hay partes que él mismo sabe reducir.", "Raíz does not touch Windows, but there are parts Windows itself knows how to shrink.").to_string()
            } else {
                lang.pick("Lo que gasta el propio disco para saber qué tiene y dónde.", "What the drive itself uses to know what it holds and where.").to_string()
            };
            if g.unseen > 0 {
                t.push(' ');
                t += &lang.count(g.unseen, ("carpeta que no se deja leer también cuenta aquí.", "carpetas que no se dejan leer también cuentan aquí."), ("folder that cannot be read counts here too.", "folders that cannot be read count here too."));
            }
            t
        }
    }
}

/// De quién es una carpeta corriente: de la primera que lo diga de las que la llevan dentro. `path`: por dónde se
/// ha llegado, con ella al final.
fn whose<'a>(path: &[&'a Stone]) -> Option<&'a Stone> {
    let (last, above) = path.split_last()?;
    let plain = |s: &Stone| matches!(s.what, What::Folder | What::File);
    if plain(last) { above.iter().rev().copied().find(|s| !plain(s)) } else { None }
}

/// Qué es una cosa, si no se explica sola. `path`: por dónde se ha llegado, con ella al final.
fn about(lang: Lang, layer: Layer, path: &[&Stone]) -> String {
    let Some(s) = path.last() else { return String::new() };
    match whose(path) {
        Some(a) if layer == Layer::Data && matches!(a.what, What::Program(_)) => return lang.fill("Es de {}. Al desinstalarlo con Raíz se va también, menos lo que sea tuyo.", "It belongs to {}. When you uninstall it with Raíz it goes too, except what is yours.", &[&stone_label(lang, a)]),
        Some(a) => return about(lang, layer, &[a]),
        None => {}
    }
    let (es, en) = match (&s.what, layer) {
        (What::Program(_), Layer::Data) => ("Lo que guarda este programa fuera de su carpeta. Al desinstalarlo con Raíz se va también, menos lo que sea tuyo.", "What this program stores outside its folder. When you uninstall it with Raíz it goes too, except what is yours."),
        (What::Package, _) => ("Es de una app de la Store que no sale en tu lista: de Windows o de otra cuenta.", "It belongs to a Store app that is not in your list: part of Windows or from another account."),
        (What::Account, _) => ("Las cosas de otra persona que usa este equipo.", "The things of another person who uses this computer."),
        (What::Shared, _) => ("Las usan varios programas a la vez: quitarlas rompería alguno.", "Several programs use them at once: removing them would break some."),
        (What::Bin, _) => ("Lo que ya tiraste. Sigue ocupando hasta que se vacía.", "What you already threw away. It takes up space until it is emptied."),
        (What::Temp, _) => ("Archivos de paso de Windows y de los programas.", "Temporary files from Windows and your programs."),
        (What::Windows(Part::Hibernation), _) => (
            "Aquí guarda Windows lo que tienes abierto al hibernar y para encender más rápido. Si te hace falta el sitio, se puede apagar: abre «Símbolo del sistema» como administrador, pega la orden y pulsa Intro. En un portátil es mejor dejarlo.",
            "Windows keeps what you have open here when it hibernates, and to start faster. If you need the space you can turn it off: open “Command Prompt” as administrator, paste the command and press Enter. On a laptop it is better left on.",
        ),
        (What::Windows(Part::PageFile), _) => ("La usa Windows cuando la memoria se queda corta. Es mejor no tocarla.", "Windows uses it when memory runs short. It is better left alone."),
        (What::Windows(Part::OldWindows), _) => (
            "El que tenías antes de la última actualización grande, por si quieres volver atrás. Windows lo borra solo a los pocos días; en Almacenamiento, «Archivos temporales», se puede quitar ya.",
            "The one you had before the last big update, in case you want to go back. Windows deletes it by itself after a few days; in Storage, “Temporary files”, you can remove it now.",
        ),
        (What::Windows(Part::RestorePoints), _) => ("Sirven para volver atrás si algo falla. En «Configurar» se les puede poner un tope.", "They let you go back if something breaks. In “Configure” you can set a limit for them."),
        (What::Windows(Part::Updates), _) => ("Windows las borra solo cuando ya no le hacen falta. También se pueden quitar en Almacenamiento, «Archivos temporales».", "Windows deletes them by itself when it no longer needs them. You can also remove them in Storage, “Temporary files”."),
        (What::Windows(Part::Installers), _) => ("Windows los necesita para reparar, actualizar o quitar programas. No conviene borrarlos a mano.", "Windows needs them to repair, update or remove programs. Do not delete them by hand."),
        (What::Windows(Part::System), _) if s.path.is_empty() => ("Con ellos sabe qué archivos tiene y dónde están.", "They tell it which files it holds and where they are."),
        (What::Windows(Part::System), _) => ("El propio Windows y lo que no se deja leer.", "Windows itself and what cannot be read."),
        (What::Folder | What::File, Layer::Data) => ("No se sabe de qué programa es. Si Raíz encuentra pruebas de que es de uno que ya no está, saldrá en Limpieza.", "It is not known which program it belongs to. If Raíz finds proof that it is from one that is gone, it will show up in Clean-up."),
        _ => return String::new(),
    };
    lang.pick(es, en).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOT: &str = r"C:\";

    fn stone(name: &str, bytes: u64, inside: Vec<Stone>) -> Stone {
        Stone { name: name.into(), path: format!(r"C:\{name}"), bytes, what: What::Folder, inside, grown: 0, twins: 0, held: 0 }
    }

    fn land(layer: Layer, stones: Vec<Stone>) -> Land {
        let strata = vec![Stratum { layer, bytes: stones.iter().map(|s| s.bytes).sum(), stones }];
        let ground = Ground { strata, ..Ground::unknown(&Drive { root: ROOT.into(), label: String::new(), total: 1000, free: 100 }) };
        Land { ground, next: None, work: None, done: None, recalled: false, old: false }
    }

    fn names(s: &Spot, g: &Ground) -> Vec<String> {
        s.walk(g).unwrap().1.iter().map(|x| x.name.clone()).collect()
    }

    /// Con la letra muy grande en la ventana mínima el cielo es estrecho: la cifra se achica, no se corta.
    #[test]
    fn lo_libre_se_lee_entero_en_un_cielo_estrecho() {
        let g = Ground::unknown(&Drive { root: ROOT.into(), label: String::new(), total: 476 << 30, free: 61 << 30 });
        for lang in [Lang::Es, Lang::En] {
            kit::measure(600.0, |ui| {
                let canvas = Rect::from_min_size(egui::Pos2::ZERO, vec2(165.0, 280.0));
                let (free, _) = sky_sign(ui.painter(), canvas, lang, &g, egui::Color32::WHITE);
                assert!(!free.elided, "{}", free.text());
            });
        }
    }

    /// Una carpeta que solo tiene otra es un pasillo: se pasa de largo al entrar y también al salir.
    #[test]
    fn los_pasillos_se_pasan_de_largo() {
        let room = stone("sala", 98, vec![stone("uno", 60, vec![stone("x", 5, Vec::new())]), stone("dos", 38, Vec::new())]);
        let g = land(Layer::Data, vec![stone("a", 100, vec![stone("b", 99, vec![room])]), stone("z", 10, Vec::new())]).ground;
        let top = Spot { layer: Layer::Data, keys: Vec::new() };
        let mut spot = top.clone();
        spot.enter(&g.strata[0].stones[0]);
        assert_eq!(names(&spot, &g), ["a", "b", "sala"]);
        let mut deep = spot.clone();
        // «x» no tiene nada dentro: ahí no se entra solo.
        deep.enter(&spot.walk(&g).unwrap().1[2].inside[0]);
        assert_eq!(names(&deep, &g), ["a", "b", "sala", "uno"]);
        // La ficha lleva el nombre de lo que se pulsó.
        let at = |s: &Spot| entrance(&s.walk(&g).unwrap().1);
        assert_eq!((at(&spot), at(&deep), entrance(&[])), (0, 3, 0));
        assert_eq!(deep.leave(&g), Some(spot.clone()));
        assert_eq!(spot.leave(&g), Some(top.clone()));
        assert_eq!(top.leave(&g), None);
        assert!(Spot { layer: Layer::Games, keys: Vec::new() }.walk(&g).is_none());
    }

    #[test]
    fn si_ya_no_esta_lo_que_se_miraba_se_sube() {
        let (last, this) = (|| stone("2023", 20, Vec::new()), stone("2024", 30, vec![stone("x", 5, Vec::new())]));
        let mut st = DiskState { root: ROOT.into(), ..DiskState::default() };
        let put = |st: &mut DiskState, l: Land| {
            st.lands.insert(ROOT.into(), l);
            st.news();
        };
        put(&mut st, land(Layer::Yours, vec![stone("fotos", 50, vec![this.clone(), last()])]));
        let mut spot = Spot { layer: Layer::Yours, keys: Vec::new() };
        let g = st.lands[ROOT].ground.clone();
        spot.enter(&g.strata[0].stones[0]);
        spot.enter(&this);
        st.spot = Some(spot.clone());
        st.news();
        assert_eq!(st.spot, Some(spot.clone()));
        put(&mut st, land(Layer::Yours, vec![stone("fotos", 20, vec![last(), stone("2022", 1, Vec::new())])]));
        assert_eq!(st.spot.as_ref().map(|s| &s.keys[..]), Some(&spot.keys[..1]));
        put(&mut st, land(Layer::Games, vec![last()]));
        assert_eq!(st.spot, None);
    }

    /// Mientras se mide, las cifras no bailan: cada paso dura lo bastante para leerlo.
    #[test]
    fn lo_que_se_va_midiendo_se_ensena_a_pasos() {
        let ctx = Context::default();
        let at = |t: f64| ctx.run_ui(egui::RawInput { time: Some(t), ..Default::default() }, |_| {}).textures_delta.clear();
        let mut st = DiskState { root: ROOT.into(), ..DiskState::default() };
        st.lands.insert(ROOT.into(), land(Layer::Yours, Vec::new()));
        let mut look = |t: f64, bytes: u64| {
            at(t);
            st.lands.get_mut(ROOT).unwrap().next = Some(Box::new(land(Layer::Yours, vec![stone("x", bytes, Vec::new())]).ground));
            st.step(&ctx);
            (st.lands[ROOT].ground.strata[0].bytes, st.news)
        };
        assert_eq!(look(10.0, 1), (1, 1), "lo primero se enseña en cuanto se sabe");
        assert_eq!([look(10.4, 2), look(10.9, 3)], [(1, 1); 2]);
        assert_eq!(look(11.3, 4), (4, 2));
    }

    /// Al abrir la página se ve cómo estaba, y ahí sigue hasta que se acaba de medir.
    #[test]
    fn mientras_se_mide_se_ve_lo_de_la_otra_vez() {
        let ground = |bytes: u64| Box::new(land(Layer::Yours, vec![stone("x", bytes, Vec::new())]).ground);
        let then = Utc::now() - chrono::Duration::days(3);
        let mut st = DiskState { root: ROOT.into(), ..DiskState::default() };
        st.lands.insert(ROOT.into(), Land { work: Some((7, 0.0)), ..land(Layer::Yours, Vec::new()) });
        let mut tell = |id: u64, msg: GroundMsg| {
            st.on_ground(id, msg);
            let l = st.lands.get_mut(ROOT).unwrap();
            let seen = (l.ground.strata[0].bytes, l.done.is_some_and(|d| d == then), l.recalled, l.next.is_some(), l.work.is_some());
            // Se vuelve a medir.
            l.work = l.work.or(Some((id + 1, 0.0)));
            (seen, st.news)
        };
        assert_eq!(tell(6, GroundMsg::Before(then, ground(1))), ((0, false, false, false, true), 0), "es de otra medida");
        assert_eq!(tell(7, GroundMsg::Before(then, ground(1))), ((1, true, true, false, true), 1));
        assert_eq!(tell(7, GroundMsg::Partial(ground(2))), ((1, true, true, false, true), 1));
        assert_eq!(tell(7, GroundMsg::Done(None)), ((1, true, true, false, false), 1), "no se ha podido medir");
        assert_eq!(tell(8, GroundMsg::Done(Some(ground(3)))), ((3, false, false, false, false), 2));
        // Lo que ya se sabe vale más que lo que se recuerda.
        assert_eq!(tell(9, GroundMsg::Before(then, ground(1))), ((3, false, false, false, true), 2));
    }

    /// Solo se agranda o se encoge algo al entrar en ello o al salir.
    #[test]
    fn de_una_capa_a_otra_no_hay_lupa() {
        let canvas = Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 400.0));
        let g = land(Layer::Yours, vec![stone("fotos", 800, vec![stone("2024", 500, Vec::new())]), stone("nada", 1, Vec::new())]).ground;
        let made = |spot: Option<&Spot>| Made { canvas, room: canvas.y_range(), root: ROOT.into(), spot: spot.cloned(), news: (0, None), dark: true, feather: 1.0 };
        let layer = Spot { layer: Layer::Yours, keys: Vec::new() };
        let inside = |i: usize| Spot { layer: Layer::Yours, keys: vec![strata::key(Layer::Yours, &g.strata[0].stones[i])] };
        let (big, tiny) = (inside(0), inside(1));
        let go = |from: Option<&Spot>, to: Option<&Spot>| lens(from, to, &build(&g, &made(from)), &build(&g, &made(to)), canvas);
        for (from, to) in [(None, Some(&layer)), (Some(&layer), Some(&big)), (None, Some(&big)), (Some(&layer), Some(&tiny))] {
            assert!(go(from, to).is_some() && go(to, from).is_some(), "{from:?} {to:?}");
        }
        let games = Spot { layer: Layer::Games, keys: Vec::new() };
        for (from, to) in [(None, None), (Some(&big), Some(&tiny)), (Some(&layer), Some(&games)), (Some(&big), Some(&games))] {
            assert_eq!(go(from, to), None);
        }
    }
}
