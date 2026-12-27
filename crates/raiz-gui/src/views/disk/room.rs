//! Hacer sitio: se dice cuánto se quiere tener libre, con los botones o arrastrando la hierba, y Raíz propone qué quitar.
//!
//! Es otra forma de ver la página «Disco»: el corte enseña cómo quedará antes de tocar nada, y la columna de la derecha,
//! qué se va. Lo que se elige y lo que se gana lo decide `raiz_core::room`; aquí se enseña y se hace.

use std::sync::atomic::Ordering;

use egui::accesskit::Action;
use raiz_core::cleanup::JunkGroup;
use raiz_core::model::ScanReport;
use raiz_core::room::{self, Offer, Thing};
use raiz_core::text::offer_text;

use super::*;
use crate::app::Confirm;
use crate::kit::Tick;
use crate::views::cleanup;
use crate::worker::{Did, RoomMsg, RoomStep};

/// Los programas que sí se usan que se enseñan de entrada.
const FEW: usize = 5;
const GB: u64 = 1 << 30;

/// Con qué se hizo la cuenta: si algo de esto cambia, se hace otra vez.
#[derive(Clone, PartialEq)]
struct Basis {
    root: String,
    news: u64,
    found: u64,
    programs: (u64, usize),
    permanent: bool,
}

#[derive(Default)]
pub(super) struct RoomState {
    /// La última cuenta que se pidió, y con qué.
    asked: Option<(u64, Basis)>,
    /// Lo que se puede quitar. `None`: aún no se sabe.
    offers: Option<Vec<Offer>>,
    goals: Vec<u64>,
    /// Lo que se quiere tener libre. `None`: lo que dé todo lo que no se usa.
    goal: Option<u64>,
    /// El usuario ha tocado lo marcado: Raíz ya no elige por él.
    own: bool,
    /// Cómo quedará el disco.
    pub(super) after: Option<Ground>,
    /// Cambia cada vez que cambia `after`.
    pub(super) turn: u64,
    /// Se ven todos los programas que sí se usan.
    all: bool,
    work: Option<Work>,
}

/// Lo que se está haciendo.
struct Work {
    id: u64,
    root: String,
    cancel: Arc<AtomicBool>,
    now: Vec<Thing>,
    done: Vec<Thing>,
    /// Los programas, que se quitan después, uno detrás de otro.
    programs: Vec<String>,
}

/// Lo que se hizo la última vez.
pub(super) struct Won {
    root: String,
    /// Lo que había libre antes.
    free: u64,
    /// Lo que no se pudo quitar.
    stuck: usize,
}

/// Lo que se coge para arrastrar la hierba.
struct Grip {
    pill: Rect,
    text: Arc<Galley>,
    resp: Response,
}

/// Lo que falta por saber para poder proponer algo. `on`: se está mirando.
pub(super) struct Wait {
    text: String,
    on: bool,
}

#[derive(Clone, Copy)]
pub(super) enum Act {
    Open,
    Close,
    /// `None`: todo lo que no se usa.
    Goal(Option<u64>),
    Tick(usize),
    All,
    Ask,
    Stop,
}

impl RoomState {
    pub(super) fn busy(&self) -> bool {
        self.work.is_some()
    }

    /// Otro disco: lo que se quería del de antes no vale.
    pub(super) fn restart(&mut self) {
        *self = Self { turn: self.turn + 1, ..Self::default() };
    }

    /// Llega lo que se puede quitar. Lo que haya marcado el usuario sigue marcado.
    fn take(&mut self, mut offers: Vec<Offer>, g: &Ground) {
        if self.own {
            let was: Vec<&Thing> = self.offers.iter().flatten().filter(|o| o.ticked).map(|o| &o.thing).collect();
            offers.iter_mut().for_each(|o| o.ticked = was.contains(&&o.thing));
        }
        self.goals = room::goals(g.drive.free, &offers);
        self.offers = Some(offers);
        self.settle(g);
    }

    /// Marca lo que haga falta, si no lo ha hecho el usuario, y mira cómo quedará.
    fn settle(&mut self, g: &Ground) {
        let Some(offers) = &mut self.offers else { return };
        if self.work.is_none() && !self.own {
            match self.goal {
                Some(goal) => drop(room::choose(offers, goal.saturating_sub(g.drive.free))),
                None => offers.iter_mut().for_each(|o| o.ticked = o.is_easy()),
            }
        }
        // Mientras se hace, en el dibujo solo falta lo que ya se ha ido.
        self.after = Some(match &self.work {
            Some(w) => {
                let mut gone = offers.clone();
                gone.iter_mut().for_each(|o| o.ticked = w.done.contains(&o.thing));
                room::preview(g, &gone)
            }
            None => room::preview(g, offers),
        });
        self.turn += 1;
    }

    fn ticked(&self) -> impl Iterator<Item = &Offer> {
        self.offers.iter().flatten().filter(|o| o.ticked)
    }

    /// Lo que falta para llegar a lo que se quiere.
    fn short(&self) -> u64 {
        self.goal.zip(self.after.as_ref()).map_or(0, |(goal, after)| goal.saturating_sub(after.drive.free))
    }

    /// Cuál de las cosas que se ofrecen es una piedra.
    fn whose(&self, s: &Stone) -> Option<usize> {
        self.offers.as_ref()?.iter().position(|o| o.is_of(s))
    }
}

/// Lo que se quiere tener libre si la hierba llega hasta `y`: gigas enteros.
fn wished(canvas: Rect, y: f32, total: u64) -> u64 {
    let step = if total > 2000 * GB { 5 * GB } else { GB };
    let free = f64::from(((y - canvas.top()) / canvas.height().max(1.0)).clamp(0.0, 1.0)) * total as f64;
    (free / step as f64).round() as u64 * step
}

/// Hasta dónde llega la hierba con esos bytes libres.
fn level(canvas: Rect, free: u64, total: u64) -> f32 {
    canvas.top() + canvas.height() * (free as f64 / total.max(1) as f64).min(1.0) as f32
}

/// En qué grupo se enseña cada cosa: primero lo que puede elegir Raíz.
fn group(o: &Offer) -> usize {
    match o.thing {
        Thing::Temp | Thing::Caches | Thing::Kept => 0,
        Thing::Idle(_) => 1,
        Thing::Bin | Thing::Gone | Thing::Maybe(_) | Thing::Setups => 2,
        Thing::Used(_) => 3,
    }
}

fn groups(lang: Lang) -> [&'static str; 4] {
    [
        lang.pick("No se echa en falta", "You won't miss it"),
        lang.pick("Sin abrir desde hace meses", "Not opened for months"),
        lang.pick("Míralo antes", "Check it first"),
        lang.pick("Tus otros programas", "Your other programs"),
    ]
}

/// «75 GB»: lo que se pide va en gigas enteros.
fn gigs(lang: Lang, bytes: u64) -> String {
    format!("{} GB", lang.number(bytes / GB))
}

fn thing_icon(t: &Thing) -> &'static str {
    match t {
        Thing::Temp => icons::WIND,
        Thing::Caches => icons::STACK,
        Thing::Kept => icons::CLOCK_COUNTER_CLOCKWISE,
        Thing::Bin => icons::TRASH,
        Thing::Gone | Thing::Maybe(_) => icons::GHOST,
        Thing::Setups => icons::PACKAGE,
        Thing::Idle(_) | Thing::Used(_) => icons::APP_WINDOW,
    }
}

/// Por qué no se puede quitar desde aquí una piedra.
fn why_not(lang: Lang, layer: Layer) -> &'static str {
    match layer {
        Layer::Yours => lang.pick("Es tuyo: Raíz no lo toca.", "It is yours: Raíz does not touch it."),
        Layer::Windows => lang.pick("Raíz no toca Windows.", "Raíz does not touch Windows."),
        _ => lang.pick("Raíz no sabe si se puede quitar, así que lo deja.", "Raíz doesn't know if it can be removed, so it leaves it."),
    }
}

impl RaizApp {
    /// Con qué se hace la cuenta, o qué falta por saber.
    fn room_basis(&self) -> Result<Basis, Wait> {
        let (st, lang) = (&self.land, self.lang);
        let wait = |text: String| Err(Wait { text, on: true });
        if !self.inv.complete {
            return wait(lang.pick("Mirando qué programas tienes…", "Looking at which programs you have…").into());
        }
        match st.lands.get(&st.root) {
            Some(Land { work: Some((_, k)), .. }) => return wait(lang.fill("Midiendo tu disco… {}\u{a0}%", "Measuring your drive… {}%", &[&((k * 100.0) as u32)])),
            Some(l) if l.done.is_none() || l.recalled => return Err(Wait { text: lang.pick("No se ha podido medir entero. Prueba otra vez.", "It could not be measured in full. Try again.").into(), on: false }),
            Some(l) if !l.old => {}
            _ => return wait(lang.pick("Midiendo tu disco…", "Measuring your drive…").into()),
        }
        if !self.inv.usage_known() || self.cleanup.seen().is_none() {
            return wait(lang.pick("Mirando qué se puede quitar…", "Looking at what can be removed…").into());
        }
        Ok(Basis { root: st.root.clone(), news: st.news, found: self.cleanup.turn, programs: (self.inv.load, self.inv.programs.len()), permanent: self.settings.permanent_delete })
    }

    /// Pide la cuenta si algo ha cambiado. Da qué se está esperando.
    pub(super) fn look_room(&mut self) -> Option<Wait> {
        // Mientras se quitan cosas vale lo que ya se eligió.
        let st = self.land.room.as_ref().filter(|r| !r.busy())?;
        let basis = match self.room_basis() {
            Ok(b) => b,
            Err(wait) => return Some(wait),
        };
        if st.asked.as_ref().is_none_or(|(_, b)| *b != basis) {
            let id = self.next_id();
            let (junk, gone) = self.cleanup.seen().map(|(j, g)| (j.to_vec(), g.clone()))?;
            let g = self.land.lands.get(&basis.root)?.ground.clone();
            worker::look_room(self.engine.clone(), self.tx.clone(), id, g, self.inv.programs.clone(), self.inv.stats.clone(), (junk, gone), basis.permanent);
            self.land.room.as_mut()?.asked = Some((id, basis));
        }
        self.land.room.as_ref()?.offers.is_none().then(|| Wait { text: self.lang.pick("Mirando qué se puede quitar…", "Looking at what can be removed…").into(), on: true })
    }

    pub fn on_room(&mut self, ctx: &Context, id: u64, msg: RoomMsg) {
        crate::diary::room(&msg);
        let lang = self.lang;
        let Some(st) = self.land.room.as_mut() else { return };
        if let RoomMsg::Offers(offers) = msg {
            let Some((_, basis)) = st.asked.as_ref().filter(|(a, _)| *a == id && !st.busy()) else { return };
            if let Some(l) = self.land.lands.get(&basis.root) {
                st.take(offers, &l.ground);
            }
            return;
        }
        let Some(work) = st.work.as_mut().filter(|w| w.id == id) else { return };
        match msg {
            RoomMsg::Offers(_) => {}
            RoomMsg::Doing(things) => work.now = things,
            RoomMsg::Did(things, did) => {
                work.now.clear();
                let (error, stuck) = match &did {
                    Did::Cleaned(r) => (r.as_ref().err(), r.as_ref().map_or(0, |o| o.skipped)),
                    Did::Emptied(r) => (r.as_ref().err(), 0),
                    Did::Removed(r) => (r.as_ref().err(), r.as_ref().map_or(0, |r| r.failed().len())),
                };
                let error = error.map(|e| i18n::fail(lang, e));
                if error.is_none() {
                    work.done.extend(things);
                }
                if let Some(w) = &mut self.land.won {
                    w.stuck += stuck;
                }
                if let Some(l) = self.land.lands.get(&work.root) {
                    st.settle(&l.ground);
                }
                if let Did::Removed(Ok(rec)) = &did {
                    self.cleanup.keep(rec);
                    self.forget_entries(rec);
                }
                if let Some(e) = error {
                    self.toast(ctx, ToastKind::Error, e);
                }
            }
            RoomMsg::Finished => {
                let programs = if work.cancel.load(Ordering::SeqCst) { Vec::new() } else { std::mem::take(&mut work.programs) };
                self.land.room = None;
                self.cleanup.held = false;
                self.history.all_done();
                self.rescan_cleanup();
                self.land.outdated();
                if programs.is_empty() {
                    return;
                }
                self.list.checked = programs.into_iter().collect();
                if self.wizard.is_some() || self.batch.is_some() {
                    self.toast(ctx, ToastKind::Note, lang.pick("Los programas que elegiste siguen marcados en Programas.", "The programs you chose are still ticked in Programs."));
                } else {
                    self.start_batch();
                }
            }
        }
    }

    pub(super) fn room_act(&mut self, act: Act) {
        let g = self.land.lands.get(&self.land.root).map(|l| &l.ground);
        match (act, &mut self.land.room) {
            (Act::Open, room @ None) => {
                (self.land.spot, self.land.won) = (None, None);
                *room = Some(RoomState { turn: 1, ..RoomState::default() });
            }
            (Act::Close, room) if room.as_ref().is_some_and(|r| !r.busy()) => *room = None,
            (Act::All, Some(st)) => st.all = !st.all,
            (Act::Stop, Some(RoomState { work: Some(w), .. })) => w.cancel.store(true, Ordering::SeqCst),
            (_, Some(st)) if st.busy() => {}
            (Act::Goal(goal), Some(st)) if st.own || st.goal != goal => {
                (st.goal, st.own) = (goal, false);
                g.into_iter().for_each(|g| st.settle(g));
            }
            (Act::Tick(i), Some(st)) => {
                if let Some(o) = st.offers.iter_mut().flatten().nth(i) {
                    (o.ticked, st.own) = (!o.ticked, true);
                    g.into_iter().for_each(|g| st.settle(g));
                }
            }
            (Act::Ask, Some(st)) if st.ticked().next().is_some() => self.confirm = Some(Confirm::Room),
            _ => {}
        }
    }

    /// Título y texto de la pregunta antes de hacer sitio, y si se va algo que no tiene vuelta atrás.
    pub fn room_text(&self) -> (String, String, bool) {
        let (lang, forever) = (self.lang, self.settings.permanent_delete);
        let title = lang.fill("¿Hacer sitio en {}?", "Make room on {}?", &[&self.land.root.trim_end_matches('\\')]);
        let Some(st) = &self.land.room else { return (title, String::new(), false) };
        let of = |f: fn(&Thing) -> bool| st.ticked().filter(|o| f(&o.thing)).collect::<Vec<_>>();
        let size = |list: &[&Offer]| fmt_size(lang, worker::sum_bytes(list.iter().map(|o| o.size())));
        let mut out = Vec::new();
        let programs = of(|t| matches!(t, Thing::Idle(_) | Thing::Used(_)));
        if !programs.is_empty() {
            const SHOWN: usize = 5;
            let names: Vec<String> = programs.iter().map(|o| kit::truncate_chars(&offer_text(lang, o, &self.inv.programs).0, 48)).collect();
            let mut who = names.iter().take(SHOWN).cloned().collect::<Vec<_>>().join(", ");
            if names.len() > SHOWN {
                who += &lang.fill(" y {} más", " and {} more", &[&(names.len() - SHOWN)]);
            }
            out.push(if names.len() == 1 {
                lang.fill("Desinstala {}. Si abre su ventana, contesta ahí. Para volver a usarlo habrá que instalarlo.", "Uninstalls {}. If it opens its window, answer there. To use it again you will have to install it.", &[&who])
            } else {
                lang.fill("Desinstala {} programas: {}. Van uno detrás de otro; si alguno abre su ventana, contesta ahí. Para volver a usarlos habrá que instalarlos.", "Uninstalls {} programs: {}. They go one after another; if one opens its window, answer there. To use them again you will have to install them.", &[&names.len(), &who])
            });
        }
        let easy = of(|t| matches!(t, Thing::Temp | Thing::Caches));
        if !easy.is_empty() {
            out.push(lang.fill("Borra {} de archivos temporales y cachés. Los programas los crean otra vez si les hacen falta.", "Deletes {} of temporary files and caches. Programs create them again if they need them.", &[&size(&easy)]));
        }
        let kept = of(|t| *t == Thing::Kept);
        if !kept.is_empty() {
            out.push(lang.fill("Vacía los {} que Raíz guardaba por si acaso: ya no se podrán devolver.", "Empties the {} Raíz kept just in case: they can no longer be put back.", &[&size(&kept)]));
        }
        let bin = of(|t| *t == Thing::Bin);
        if !bin.is_empty() {
            out.push(lang.pick("Vacía la papelera de todos los discos: mira antes si hay algo que quieras.", "Empties the Recycle Bin of every drive: check first if there is anything you want.").into());
        }
        let left = of(|t| matches!(t, Thing::Gone | Thing::Maybe(_) | Thing::Setups));
        if !left.is_empty() {
            out.push(if forever {
                lang.fill("Borra para siempre {} de sobras.", "Permanently deletes {} of leftovers.", &[&size(&left)])
            } else {
                lang.fill("Guarda por si acaso {} de sobras: ese sitio se gana al vaciarlo.", "Keeps {} of leftovers just in case: you gain that space when you empty it.", &[&size(&left)])
            });
        }
        (title, out.join("\n\n"), !kept.is_empty() || !bin.is_empty() || (forever && !(left.is_empty() && programs.is_empty())))
    }

    /// Hace lo que se ha elegido: primero lo que quita Raíz y después los programas.
    pub fn make_room(&mut self) {
        let (id, lang) = (self.next_id(), self.lang);
        let Some((junk, gone)) = self.cleanup.seen().filter(|_| !self.cleanup.busy()) else { return };
        let Some(g) = self.land.lands.get(&self.land.root).map(|l| &l.ground) else { return };
        let Some(st) = self.land.room.as_mut().filter(|r| !r.busy()) else { return };
        let (root, mut steps, mut programs) = (g.drive.root.clone(), Vec::new(), Vec::new());
        // Las sobras se quitan de una vez: en el Historial son una sola cosa.
        let mut left: Option<(Vec<Thing>, ScanReport)> = None;
        for t in st.offers.iter().flatten().filter(|o| o.ticked).map(|o| &o.thing) {
            match t {
                Thing::Idle(id) | Thing::Used(id) => programs.push(id.clone()),
                Thing::Kept => {
                    steps.push((vec![t.clone()], RoomStep::Empty));
                    self.records.iter().for_each(|r| self.history.working(&r.id, true));
                }
                Thing::Temp | Thing::Caches | Thing::Bin => {
                    let groups: Vec<JunkGroup> = room::junk(t, junk, &root);
                    steps.push((vec![t.clone()], RoomStep::Clean(groups)));
                }
                Thing::Gone | Thing::Maybe(_) | Thing::Setups => {
                    let (things, report) = left.get_or_insert_with(|| {
                        let mut all = gone.clone();
                        all.items.iter_mut().for_each(|i| i.selected = false);
                        (Vec::new(), all)
                    });
                    things.push(t.clone());
                    report.items.iter_mut().filter(|i| room::takes(t, i, &root, g.windows)).for_each(|i| i.selected = true);
                }
            }
        }
        if let Some((things, report)) = left {
            steps.push((things, RoomStep::Remove { name: cleanup::removed_name(lang, &report), report: Box::new(report) }));
        }
        let cancel = Arc::new(AtomicBool::new(false));
        st.work = Some(Work { id, root: root.clone(), cancel: cancel.clone(), now: Vec::new(), done: Vec::new(), programs });
        st.settle(g);
        self.land.won = Some(Won { root: root.clone(), free: g.drive.free, stuck: 0 });
        self.cleanup.held = true;
        worker::make_room(self.engine.clone(), self.tx.clone(), id, root, steps, self.settings.permanent_delete, cancel);
    }

    /// «‹ Volver   Quiero libres:  75 GB   100 GB   Todo lo que no uso».
    pub(super) fn room_head(&self, ui: &mut Ui, st: &DiskState, room: &RoomState, act: &mut Option<super::Act>) {
        let (p, lang) = (Palette::of(ui), self.lang);
        ui.allocate_ui_with_layout(vec2(ui.available_width(), 32.0), Layout::left_to_right(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let back = kit::btn(lang.pick("Volver", "Back")).icon(icons::ARROW_LEFT).small().enabled(!room.busy()).show(ui);
            if st.focus == Some(Focus::Back) {
                back.request_focus();
            }
            if back.clicked() {
                *act = Some(super::Act::Room(Act::Close));
            }
            if room.offers.as_ref().is_none_or(Vec::is_empty) || room.busy() {
                return;
            }
            ui.add_space(6.0);
            let all = lang.pick("Todo lo que no uso", "Everything I don't use");
            let wide = |ui: &Ui, t: &str| kit::galley(ui.painter(), t, theme::strong(13.5), p.text).size().x + 34.0;
            let mut left = ui.available_width() - wide(ui, all);
            for goal in &room.goals {
                let text = lang.fill("{} libres", "{} free", &[&gigs(lang, *goal)]);
                left -= wide(ui, &text);
                // Las que piden más sobran antes que la última.
                if left < 0.0 {
                    break;
                }
                if kit::chip(ui, &text, None, room.goal == Some(*goal)).clicked() {
                    *act = Some(super::Act::Room(Act::Goal(Some(*goal))));
                }
            }
            if kit::chip(ui, all, None, !room.own && room.goal.is_none()).clicked() {
                *act = Some(super::Act::Room(Act::Goal(None)));
            }
        });
    }

    /// El corte como quedará y, al lado, lo que se va.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn room_ui(&self, ui: &mut Ui, ground: &Painter, canvas: Rect, column: Rect, shown: &Shown, room: &RoomState, g: &Ground, wait: Option<&Wait>, act: &mut Option<super::Act>) {
        let (p, lang) = (Palette::of(ui), self.lang);
        let after = room.after.as_ref().unwrap_or(g);
        let stone_of = |q: &Piece| after.strata.iter().find(|s| s.layer == q.layer)?.stones.get(q.item?);
        let resp = ui.interact(canvas, ui.scope_id().with("corte"), Sense::CLICK);
        resp.widget_info(|| WidgetInfo::labeled(Role::Image, true, lang.fill("Dibujo de cómo quedará el disco {}", "Drawing of how drive {} will look", &[&letter(&g.drive)])));
        // Hecha la cuenta, una piedra se marca pulsándola. Mientras se quitan cosas, nada.
        let ready = room.offers.is_some() && !room.busy() && wait.is_none();
        let mut lit = None;
        if let Some((q, s)) = resp.hover_pos().filter(|_| ready && shown.t >= 1.0).and_then(|at| shown.scene.hit(at).1).and_then(|q| Some((q, stone_of(&q)?))) {
            lit = room.whose(s);
            let text = match lit.and_then(|i| room.offers.as_ref()?.get(i)) {
                Some(o) if o.ticked => lang.pick("Pulsa para dejarlo.", "Click to leave it."),
                Some(_) => lang.pick("Pulsa para quitarlo.", "Click to remove it."),
                None => why_not(lang, q.layer),
            };
            resp.clone().on_hover_ui_at_pointer(|ui| {
                ui.set_max_width(320.0);
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.label(RichText::new(stone_label(lang, s)).font(theme::strong(15.0)).color(p.text));
                ui.label(RichText::new(fmt_size(lang, s.bytes)).font(theme::body(13.5)).color(p.dim));
                ui.label(RichText::new(text).font(theme::body(13.5)).color(p.dim));
            });
            if let Some(i) = lit {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                if resp.clicked() {
                    *act = Some(super::Act::Room(Act::Tick(i)));
                }
            }
        }
        let line = shown.scene.band(Slice::Free).map_or(canvas.top(), |b| b.bottom);
        let aim = room.goal.map_or(line, |goal| level(canvas, goal, g.drive.total)).clamp(canvas.top() + 15.0, canvas.bottom() - 15.0);
        // Antes que la lista, para que el tabulador siga lo que se ve.
        let grip = ready.then(|| self.room_grip(ui, canvas, aim, room, g, act));
        lit = self.room_column(ui, column, room, g, wait, lit, act).or(lit);
        if let Some(o) = lit.filter(|_| shown.t >= 1.0).and_then(|i| room.offers.as_ref()?.get(i)) {
            let mut m = Mesh::default();
            shown.scene.pieces.iter().filter(|q| stone_of(q).is_some_and(|s| o.is_of(s))).for_each(|q| strata::stone_lit(&mut m, q, &p, kit::feather(ui)));
            ground.add(Shape::mesh(m));
        }
        // Hasta dónde se quiere que baje la hierba, por debajo de los nombres.
        if ready && room.goal.is_some() && (aim - line).abs() > 3.0 {
            // La tierra es oscura en los dos temas.
            let c = if aim > line { Palette::dark().warn } else { p.accent };
            ground.extend(Shape::dashed_line(&[pos2(canvas.left() + 28.0, aim), pos2(canvas.right(), aim)], Stroke::new(1.5, c), 6.0, 5.0));
        }
        self.stone_signs(ui, ground, shown, &stone_of, 1.0);
        self.room_sky(ui, ground, canvas, column.left(), line, room, g);
        let Some(grip) = grip else { return };
        let on = ui.ctx().animate_bool_with_time(grip.resp.id, grip.resp.hovered() || grip.resp.dragged() || grip.resp.has_focus(), ui.style().animation_time);
        ground.rect(grip.pill, 14, p.accent.lerp_to_gamma(p.accent_hover, on), Stroke::new(1.5, p.bg.gamma_multiply(0.5)), egui::StrokeKind::Outside);
        for (icon, dy) in [(icons::CARET_UP, -5.0), (icons::CARET_DOWN, 5.0)] {
            ground.text(pos2(grip.pill.left() + 18.0, aim + dy), Align2::CENTER_CENTER, icon, theme::icon(11.0), p.on_accent);
        }
        ground.galley(pos2(grip.pill.left() + 30.0, aim - grip.text.size().y / 2.0), grip.text, p.on_accent);
        if grip.resp.has_focus() {
            ground.rect_stroke(grip.pill.expand(3.0), 17, Stroke::new(2.0, p.info), egui::StrokeKind::Outside);
        }
    }

    /// Por dónde se coge la hierba, con el ratón, el teclado o un lector de pantalla. Se pinta después, encima de todo.
    fn room_grip(&self, ui: &Ui, canvas: Rect, aim: f32, st: &RoomState, g: &Ground, act: &mut Option<super::Act>) -> Grip {
        const STEP: u64 = 5 * GB;
        let (p, lang) = (Palette::of(ui), self.lang);
        let (now, total) = (g.drive.free, g.drive.total);
        let text = st.goal.map_or_else(|| lang.pick("Arrastra", "Drag").to_string(), |goal| gigs(lang, goal));
        let text = kit::galley(ui.painter(), text, theme::strong(13.5), p.on_accent);
        let w = text.size().x + 42.0;
        let pill = Rect::from_center_size(pos2(canvas.right() - 20.0 - w / 2.0, aim), vec2(w, 28.0));
        let resp = ui.interact(pill.expand2(vec2(8.0, 4.0)), ui.scope_id().with("hierba"), Sense::drag());
        let value = st.goal.or(st.after.as_ref().map(|a| a.drive.free)).unwrap_or(now);
        resp.widget_info(|| WidgetInfo::slider(true, value as f64 / GB as f64, lang.fill("Cuánto quieres tener libre: {}", "How much free space you want: {}", &[&fmt_size(lang, value)])));
        ui.ctx().accesskit_node_builder(resp.id, |n| {
            n.add_action(Action::Increment);
            n.add_action(Action::Decrement);
        });
        let mut goal = resp.interact_pointer_pos().filter(|_| resp.dragged()).map(|at| wished(canvas, at.y, total));
        if resp.has_focus() {
            ui.memory_mut(|m| m.set_focus_lock_filter(resp.id, egui::EventFilter { vertical_arrows: true, horizontal_arrows: true, ..Default::default() }));
        }
        // Más sitio es la hierba más abajo.
        let presses = |keys: [Key; 2], action: Action| {
            let pressed = if resp.has_focus() { ui.input_mut(|i| keys.map(|k| i.count_and_consume_key(Modifiers::NONE, k)).iter().sum::<usize>()) } else { 0 };
            (pressed + ui.input(|i| i.num_accesskit_action_requests(resp.id, action))) as u64
        };
        let (more, less) = (presses([Key::ArrowDown, Key::ArrowRight], Action::Increment), presses([Key::ArrowUp, Key::ArrowLeft], Action::Decrement));
        // Al múltiplo de cinco que toca: de 61,4 se pasa a 65, no a 66,4.
        match more.cmp(&less) {
            std::cmp::Ordering::Greater => goal = Some((value / STEP).saturating_add(more - less) * STEP),
            std::cmp::Ordering::Less => goal = Some(value.div_ceil(STEP).saturating_sub(less - more) * STEP),
            std::cmp::Ordering::Equal => {}
        }
        if let Some(goal) = goal {
            // Ni menos de lo que hay ni más de lo que cabe.
            *act = Some(super::Act::Room(Act::Goal(Some(goal.clamp(now, total)))));
        }
        Grip { pill, text, resp: resp.on_hover_cursor(CursorIcon::ResizeVertical) }
    }

    /// La columna: qué se puede quitar y, abajo, cómo quedará. `lit`: lo señalado en el corte. Da la fila señalada.
    #[allow(clippy::too_many_arguments)]
    fn room_column(&self, ui: &mut Ui, column: Rect, st: &RoomState, g: &Ground, wait: Option<&Wait>, lit: Option<usize>, act: &mut Option<super::Act>) -> Option<usize> {
        let (p, lang) = (Palette::of(ui), self.lang);
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(column).id_salt("hacer-sitio"));
        if let Some(wait) = wait {
            if wait.on { cleanup::working(&mut ui, &wait.text) } else { kit::notice(&mut ui, icons::WARNING, p.warn, &wait.text) }
            return None;
        }
        let offers = st.offers.as_deref().unwrap_or_default();
        if offers.is_empty() {
            kit::dim(&mut ui, lang.pick("Aquí no hay nada que Raíz sepa quitar.", "There is nothing here Raíz knows how to remove."));
            return None;
        }
        let lines = self.room_result(&ui, column.width(), st, g);
        let foot = 38.0 + 12.0 + lines.iter().map(|(g, _)| g.size().y + 2.0).sum::<f32>() + 12.0;
        let list = Rect::from_min_max(column.min, pos2(column.right(), column.bottom() - foot - 6.0));
        let mut seen = None;
        ui.scope_builder(egui::UiBuilder::new().max_rect(list), |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.set_width(ui.available_width() - 6.0);
                ui.spacing_mut().item_spacing.y = 0.0;
                let mut used = 0;
                for (at, title) in groups(lang).into_iter().enumerate() {
                    let list: Vec<(usize, &Offer)> = offers.iter().enumerate().filter(|(_, o)| group(o) == at).collect();
                    if list.is_empty() {
                        continue;
                    }
                    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
                    resp.widget_info(|| WidgetInfo::labeled(Role::Heading, true, title));
                    kit::text_fit(ui.painter(), r.left_center(), Align2::LEFT_CENTER, title, theme::strong(13.5), p.dim, r.width());
                    used = list.len();
                    for (n, (i, o)) in list.into_iter().enumerate() {
                        // De los que sí se usan, los mayores; lo marcado y lo señalado se ven siempre.
                        if at == 3 && n >= FEW && !(st.all || o.ticked || lit == Some(i)) {
                            continue;
                        }
                        let row = self.offer_row(ui, st, o, i, lit == Some(i));
                        if row.hovered() || row.has_focus() {
                            seen = Some(i);
                        }
                        if row.clicked() {
                            *act = Some(super::Act::Room(Act::Tick(i)));
                        }
                    }
                    ui.add_space(14.0);
                }
                if offers.iter().any(|o| group(o) == 3) && used > FEW && !st.busy() {
                    ui.add_space(-8.0);
                    let text = if st.all { lang.pick("Ver menos", "Show fewer").to_string() } else { lang.fill("Ver los {}", "Show all {}", &[&used]) };
                    if kit::btn(&text).ghost().small().icon(if st.all { icons::CARET_UP } else { icons::CARET_DOWN }).show(ui).clicked() {
                        *act = Some(super::Act::Room(Act::All));
                    }
                }
                ui.add_space(6.0);
                kit::follow_focus(ui);
            });
        });

        // ---- Cómo quedará, y el botón que lo hace
        let mut y = column.bottom() - foot;
        ui.painter().hline(column.x_range(), y, Stroke::new(1.0, p.border));
        y += 12.0;
        let said: Vec<&str> = lines.iter().map(|(g, _)| g.text()).collect();
        kit::read(&ui, Rect::from_min_max(pos2(column.left(), y), pos2(column.right(), column.bottom() - 50.0)), "queda", said.join(". "));
        for (g, color) in lines {
            let h = g.size().y;
            ui.painter().galley(pos2(column.left(), y), g, color);
            y += h + 2.0;
        }
        ui.scope_builder(egui::UiBuilder::new().max_rect(Rect::from_min_max(pos2(column.left(), column.bottom() - 38.0), column.max)), |ui| match &st.work {
            Some(work) => {
                let stopping = work.cancel.load(Ordering::SeqCst);
                if kit::btn(if stopping { lang.pick("Parando…", "Stopping…") } else { lang.pick("Parar", "Stop") }).icon(icons::STOP).enabled(!stopping).width(column.width()).show(ui).clicked() {
                    *act = Some(super::Act::Room(Act::Stop));
                }
            }
            None => {
                if kit::btn(lang.pick("Hacer sitio", "Make room")).icon(icons::SHOVEL).primary().enabled(st.ticked().next().is_some()).width(column.width()).show(ui).clicked() {
                    *act = Some(super::Act::Room(Act::Ask));
                }
            }
        });
        seen
    }

    /// Una cosa que se puede quitar, con su casilla.
    fn offer_row(&self, ui: &mut Ui, st: &RoomState, o: &Offer, i: usize, lit: bool) -> Response {
        let (p, lang) = (Palette::of(ui), self.lang);
        let (name, mut note) = offer_text(lang, o, &self.inv.programs);
        // Lo que se queda guardado no se gana en el momento.
        if o.now == 0 {
            note += lang.pick(" Se guarda por si acaso.", " It is kept just in case.");
        }
        let size = fmt_size(lang, o.size());
        let state = st.work.as_ref().map(|w| (w.now.contains(&o.thing), w.done.contains(&o.thing)));
        let free = state.is_none();
        let wide = ui.available_width();
        let big = kit::galley(ui.painter(), size.as_str(), theme::strong(13.5), p.text);
        let g = kit::galley_rows(ui.painter(), &note, theme::body(12.5), p.dim, wide - 70.0, 3);
        // Un nombre largo pasa a la línea de abajo: cortado, no se sabe qué se quita.
        let title = kit::galley_rows(ui.painter(), &name, theme::strong(13.5), p.text, wide - 82.0 - big.size().x, 2);
        let more = title.size().y - big.size().y;
        let (rect, resp) = ui.allocate_exact_size(vec2(wide, 36.0 + more + g.size().y), if free { Sense::click() } else { Sense::hover() });
        resp.widget_info(|| WidgetInfo::selected(Role::CheckBox, free, o.ticked, format!("{name}, {size}")));
        kit::described(&resp, note.as_str());
        if !ui.is_rect_visible(rect) {
            return resp;
        }
        let t = ui.ctx().animate_bool_with_time(ui.scope_id().with(("ofrece", i)), free && (lit || resp.hovered() || resp.has_focus()), ui.style().animation_time);
        ui.painter().rect_filled(rect.shrink2(vec2(0.0, 1.0)), 9, p.card_hover.gamma_multiply(t));
        let y = rect.top() + 17.0;
        let tick = pos2(rect.left() + 14.0, y);
        match state {
            Some((true, _)) => drop(ui.put(Rect::from_center_size(tick, Vec2::splat(16.0)), egui::Spinner::new().size(16.0).color(p.accent))),
            Some((_, true)) => drop(ui.painter().text(tick, Align2::CENTER_CENTER, icons::CHECK_CIRCLE, theme::icon_fill(19.0), p.accent)),
            _ => kit::paint_tick(ui.painter(), tick, if o.ticked { Tick::On } else { Tick::Off }, resp.hovered(), &p),
        }
        let (painter, c) = (ui.painter(), pos2(rect.left() + 42.0, y));
        match &o.thing {
            Thing::Idle(id) | Thing::Used(id) => kit::seed(painter, Rect::from_center_size(c, Vec2::splat(20.0)), &name, self.inv.icons.get(id), p.dark),
            t => drop(painter.text(c, Align2::CENTER_CENTER, thing_icon(t), theme::icon(18.0), p.dim)),
        }
        let (x0, top) = (rect.left() + 60.0, y - big.size().y / 2.0);
        painter.galley(pos2(x0, top), title, p.text);
        // Lo que no se gana ahora va más apagado.
        painter.galley_with_override_text_color(pos2(rect.right() - 10.0 - big.size().x, top), big, if o.now == 0 { p.dim } else { p.text });
        painter.galley(pos2(x0, y + 11.0 + more), g, p.dim);
        if resp.has_focus() {
            painter.rect_stroke(rect.shrink2(vec2(2.0, 1.0)), 9, Stroke::new(2.0, p.info), egui::StrokeKind::Inside);
        }
        if free { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp }
    }

    /// Cómo quedará el disco, en pocas palabras.
    fn room_result(&self, ui: &Ui, w: f32, st: &RoomState, g: &Ground) -> Vec<(Arc<Galley>, egui::Color32)> {
        let (p, lang, painter) = (Palette::of(ui), self.lang, ui.painter());
        let free = st.after.as_ref().map_or(g.drive.free, |a| a.drive.free);
        let line = |text: &str, color: egui::Color32| (kit::galley_rows(painter, text, theme::body(13.5), color, w, 2), color);
        let mut out = vec![(kit::galley_fit(painter, &lang.fill("{} libres", "{} free", &[&fmt_size(lang, free)]), theme::display(23.0), p.text, w), p.text)];
        if st.busy() {
            out.push(line(lang.pick("Haciendo sitio…", "Making room…"), p.dim));
            return out;
        }
        let (more, short, later) = (free.saturating_sub(g.drive.free), st.short(), room::gain(st.offers.as_deref().unwrap_or_default()).1);
        if short > 0 {
            out.push(line(&lang.fill("Faltan {} para tener {}. Elige tú algo más.", "{} more needed to have {}. Choose something else yourself.", &[&fmt_size(lang, short), &gigs(lang, st.goal.unwrap_or(0))]), p.warn));
        } else if more > 0 {
            out.push(line(&lang.fill("{} más que ahora.", "{} more than now.", &[&fmt_size(lang, more)]), p.dim));
        } else if later == 0 {
            out.push(line(lang.pick("Marca lo que quieras quitar.", "Tick what you want to remove."), p.dim));
        }
        if later > 0 {
            out.push(line(&lang.fill("Y otros {} al vaciar lo que se guarda.", "And another {} when you empty what is kept.", &[&fmt_size(lang, later)]), p.dim));
        }
        out
    }

    /// Lo que se ve en el cielo: cuánto quedará libre y cuánto se gana. `line`: por dónde va la hierba.
    #[allow(clippy::too_many_arguments)]
    fn room_sky(&self, ui: &Ui, ground: &Painter, canvas: Rect, beside: f32, line: f32, st: &RoomState, g: &Ground) {
        let (p, lang) = (Palette::of(ui), self.lang);
        let (now, total) = (g.drive.free, g.drive.total);
        let after = st.after.as_ref().unwrap_or(g);
        let free = after.drive.free;
        full_mark(ui.painter(), canvas, lang, g, p.faint);
        // ---- Lo que se gana: desde donde está ahora la hierba
        let was = level(canvas, now, total);
        if line - was > 3.0 {
            let won = p.accent.gamma_multiply(if p.dark { 0.10 } else { 0.12 });
            ground.rect_filled(Rect::from_x_y_ranges(canvas.x_range(), was..=line), 0, won);
            let mut m = Mesh::default();
            strata::fade(&mut m, Rangef::new(canvas.right(), beside), Rangef::new(was, line), [won, won]);
            ui.painter().add(Shape::mesh(m));
            ground.extend(Shape::dashed_line(&[pos2(canvas.left() + 28.0, was), pos2(canvas.right(), was)], Stroke::new(1.0, p.accent.gamma_multiply(0.7)), 3.0, 4.0));
        }
        let sky = line - canvas.top();
        let (title, _) = sky_sign(ground, canvas, lang, after, p.text);
        if sky >= 38.0 {
            let color = p.text.lerp_to_gamma(p.danger, strata::alarm(free as f32 / total.max(1) as f32));
            let sub = (free > now && sky >= title.size().y + 42.0).then(|| kit::galley_fit(ground, &lang.fill("ahora hay {}", "{} now", &[&fmt_size(lang, now)]), theme::body(14.0), p.dim, canvas.width() - 40.0));
            let tall = title.size().y + sub.as_ref().map_or(0.0, |s| s.size().y);
            let at = pos2(canvas.left() + 28.0, canvas.top() + (sky - tall) / 2.0 - 4.0);
            if let Some(sub) = sub {
                ground.galley(at + vec2(1.0, title.size().y - 2.0), sub, p.dim);
            }
            ground.galley_with_override_text_color(at, title, color);
        }
    }

    /// Lo que se ha ganado la última vez, en cuanto se sabe.
    pub(super) fn room_won(&self, st: &DiskState) -> Option<String> {
        let (won, now, lang) = (st.won.as_ref()?, st.drive()?, self.lang);
        if now.root != won.root || now.free < won.free + GB / 10 {
            return None;
        }
        let text = lang.fill("Has hecho sitio: tenías {} libres y ahora {}.", "You made room: you had {} free and now {}.", &[&fmt_size(lang, won.free), &fmt_size(lang, now.free)]);
        let stuck = (won.stuck > 0).then(|| lang.count(won.stuck, ("archivo estaba en uso y se queda.", "archivos estaban en uso y se quedan."), ("file was in use and stays.", "files were in use and stay.")));
        Some([Some(text), stuck].into_iter().flatten().collect::<Vec<_>>().join(" "))
    }
}

#[cfg(test)]
mod tests;
