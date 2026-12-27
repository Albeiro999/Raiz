//! Limpieza: las sobras de programas que ya no están y los archivos temporales.

use std::cell::OnceCell;
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use egui::{Align2, Color32, Context, CursorIcon, Frame, Id, Margin, Rect, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use raiz_core::cleanup::{CleanOutcome, JunkGroup, JunkKind};
use raiz_core::model::{Confidence, Leftover, LeftoverKind, ScanReport, ScanStage, Target};
use raiz_core::quarantine::Record;
use raiz_core::winpath;

use crate::app::{Confirm, RaizApp, ToastKind};
use crate::i18n::{self, Lang, fmt_size, junk_label, stage_label};
use crate::kit::{self, Tick};
use crate::theme::{self, Palette};
use crate::views::review::{self, By, ReviewState};
use crate::worker::{self, JunkMsg, OrphanMsg};
use crate::icons;

#[derive(Default)]
pub struct CleanupState {
    /// Búsqueda en marcha: lo que llega de otra se ignora.
    id: u64,
    junk: Option<Vec<JunkGroup>>,
    orphans: Option<ScanReport>,
    kind: Option<JunkKind>,
    stage: Option<ScanStage>,
    review: ReviewState,
    /// Limpiando temporales: para pararlo, y lo liberado hasta ahora.
    cleaning: Option<(Arc<AtomicBool>, u64)>,
    removing: bool,
    cleaned: Option<CleanOutcome>,
    /// Lo que hay según las dos búsquedas: se suma una vez, no en cada fotograma.
    total: OnceCell<Found>,
    /// Lo quitado desde que se abrió Raíz que se guarda por si acaso: sus entradas.
    kept: Vec<String>,
    /// Cambia cada vez que se encuentra algo.
    pub turn: u64,
    /// Haciendo sitio en un disco: mientras, aquí no se toca nada.
    pub held: bool,
}

/// Lo que se ha encontrado, marcado o no.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Found {
    /// Lo que se podría quitar.
    pub bytes: u64,
    /// Programas que ya no están y dejaron algo.
    pub owners: usize,
    /// En la lista queda algo que no cuenta en `bytes`: lo que no es seguro o es del usuario.
    pub rest: bool,
}

fn tally(junk: &[JunkGroup], orphans: &ScanReport) -> Found {
    let sure = |i: &Leftover| i.is_setup() || (i.confidence != Confidence::Low && i.personal.is_none());
    let owners: HashSet<&str> = orphans.items.iter().filter(|i| i.confidence != Confidence::Low && !i.is_setup()).filter_map(|i| i.owner.as_deref()).collect();
    let paths: Vec<(String, u64)> = orphans.items.iter().filter(|i| sure(i) && matches!(i.target, Target::Path { .. })).map(|i| (winpath::norm(&i.location()), i.size)).collect();
    // Los documentos olvidados pueden ser tuyos: no son basura.
    let (docs, junk): (Vec<&JunkGroup>, Vec<&JunkGroup>) = junk.iter().partition(|g| g.kind == JunkKind::TempDocuments);
    // Lo que está en las dos listas, una vez.
    let twice = junk.iter().flat_map(|g| &g.items).map(|it| {
        let item = winpath::norm(&it.path);
        if paths.iter().any(|(p, _)| winpath::within_norm(&item, p)) {
            it.size
        } else {
            worker::sum_bytes(paths.iter().filter(|(p, _)| winpath::within_norm(p, &item)).map(|(_, size)| *size))
        }
    });
    let all = worker::sum_bytes(orphans.items.iter().filter(|i| sure(i)).map(|i| i.size).chain(junk.iter().map(|g| g.bytes)));
    Found { bytes: all.saturating_sub(worker::sum_bytes(twice)), owners: owners.len(), rest: !docs.is_empty() || orphans.items.iter().any(|i| !sure(i)) }
}

/// De esas entradas, las que siguen guardadas: las que se pueden borrar ya, cuánto ocupan y cuánto
/// ocupan las que tienen cosas tuyas, que solo se vacían a mano desde Historial.
fn still_kept(ids: &[String], records: &[Record]) -> (Vec<String>, u64, u64) {
    let (mine, alive): (Vec<&Record>, Vec<&Record>) = records.iter().filter(|r| !r.restored && !r.permanent && ids.contains(&r.id)).partition(|r| r.personal);
    let bytes = |l: &[&Record]| worker::sum_bytes(l.iter().map(|r| r.bytes));
    (alive.iter().map(|r| r.id.clone()).collect(), bytes(&alive), bytes(&mine))
}

impl CleanupState {
    /// Empieza otra búsqueda: lo de antes ya no vale.
    pub fn start(&mut self, id: u64) {
        *self = Self { id, cleaned: self.cleaned.take(), kept: std::mem::take(&mut self.kept), turn: self.turn, ..Self::default() };
    }

    pub fn busy(&self) -> bool {
        self.cleaning.is_some() || self.removing || self.held
    }

    /// Se ha quitado algo que se guarda por si acaso.
    pub fn keep(&mut self, rec: &Record) {
        if !rec.permanent && rec.bytes > 0 {
            self.kept.push(rec.id.clone());
        }
    }

    /// Lo que se ha encontrado, cuando ya se sabe todo.
    pub fn seen(&self) -> Option<(&[JunkGroup], &ScanReport)> {
        Some((self.junk.as_deref()?, self.orphans.as_ref()?))
    }

    pub fn found(&self) -> Option<Found> {
        let (junk, orphans) = (self.junk.as_ref()?, self.orphans.as_ref()?);
        Some(*self.total.get_or_init(|| tally(junk, orphans)))
    }

    pub fn badge(&self, lang: Lang) -> Option<String> {
        self.found().filter(|f| f.bytes >= 1 << 20).map(|f| fmt_size(lang, f.bytes))
    }

    fn picked(&self) -> impl Iterator<Item = &JunkGroup> {
        self.junk.iter().flatten().filter(|g| g.selected && g.busy.is_none())
    }

    fn picked_bytes(&self) -> u64 {
        worker::sum_bytes(self.picked().map(|g| g.bytes))
    }

    /// Título y texto de la pregunta antes de borrar temporales.
    pub fn confirm_text(&self, lang: Lang) -> (String, String) {
        let has = |k: JunkKind| self.picked().any(|g| g.kind == k);
        let mut text = lang.pick("Son archivos temporales y cachés: los programas los crean otra vez si los necesitan. Se borran para siempre.", "These are temporary files and caches: programs create them again when they need them. They are deleted permanently.").to_string();
        if has(JunkKind::RecycleBin) {
            text += lang.pick("\n\nTambién se vacía la papelera: mira antes si hay algo que quieras.", "\n\nThe Recycle Bin is emptied too: check first if there is anything you want.");
        }
        if has(JunkKind::TempDocuments) {
            text += lang.pick("\n\nLos documentos olvidados no se borran: se guardan por si acaso.", "\n\nThe forgotten documents are not deleted: they are kept just in case.");
        }
        (lang.fill("¿Limpiar {}?", "Clean {}?", &[&fmt_size(lang, self.picked_bytes())]), text)
    }
}

/// Qué es cada cosa y qué pasa al quitarla.
fn junk_hint(lang: Lang, k: JunkKind) -> &'static str {
    match k {
        JunkKind::UserTemp => lang.pick("Archivos de paso que nadie toca desde hace más de una semana.", "Temporary files nobody has touched for over a week."),
        JunkKind::WindowsTemp => lang.pick("Lo que Windows y los instaladores ya no usan.", "What Windows and installers no longer use."),
        JunkKind::TempDocuments => lang.pick("Pueden ser tuyos: mira qué hay. Si los quitas, se guardan por si acaso.", "They may be yours: have a look. If you remove them, they are kept just in case."),
        JunkKind::CrashReports => lang.pick("Copias de la memoria de cuando algo se cerró de golpe.", "Memory copies from when something crashed."),
        JunkKind::DriverSetups => lang.pick("Los controladores ya están instalados: esto es solo su instalador.", "The drivers are already installed: this is only their installer."),
        JunkKind::BrowserCache => lang.pick("Copias de páginas visitadas. No toca contraseñas ni marcadores.", "Copies of visited pages. Passwords and bookmarks are not touched."),
        JunkKind::AppCache => lang.pick("Copias que se vuelven a descargar o a crear solas.", "Copies that are downloaded or created again by themselves."),
        JunkKind::GpuCache => lang.pick("Se vuelven a crear solos: el primer rato de un juego puede ir a tirones.", "They are created again: a game may stutter for the first few minutes."),
        JunkKind::SteamShaders => lang.pick("Se vuelven a crear solos: la primera vez que abras cada juego puede ir a tirones.", "They are created again: each game may stutter the first time you open it."),
        JunkKind::SteamDownloads => lang.pick("Restos de descargas que Steam ya no espera. Si le hacen falta, los baja otra vez.", "Leftovers of downloads Steam is no longer waiting for. If needed, it downloads them again."),
        JunkKind::DeliveryCache => lang.pick("Windows las guarda para pasarlas a otros equipos. Tu Windows ya no las necesita.", "Windows keeps them to share with other PCs. Your Windows does not need them any more."),
        JunkKind::RecycleBin => lang.pick("Lo que ya tiraste.", "What you already threw away."),
    }
}

impl RaizApp {
    pub fn rescan_cleanup(&mut self) {
        if self.cleanup.busy() {
            return;
        }
        let id = self.next_id();
        self.cleanup.start(id);
        self.cleanup.cleaned = None;
        worker::scan_cleanup(self.engine.clone(), self.tx.clone(), id);
    }

    pub fn clean_junk(&mut self) {
        let groups: Vec<JunkGroup> = self.cleanup.picked().cloned().collect();
        if groups.is_empty() || self.cleanup.busy() {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.cleanup.cleaning = Some((cancel.clone(), 0));
        self.cleanup.cleaned = None;
        worker::clean_junk(self.engine.clone(), self.tx.clone(), self.cleanup.id, groups, cancel);
    }

    fn remove_orphans(&mut self) {
        let lang = self.lang;
        let Some(report) = self.cleanup.orphans.clone().filter(|_| !self.cleanup.busy()) else { return };
        let name = removed_name(lang, &report);
        self.cleanup.removing = true;
        worker::remove_orphans(self.engine.clone(), self.tx.clone(), self.cleanup.id, name, report, self.settings.permanent_delete);
    }

    pub fn on_junk(&mut self, ctx: &Context, id: u64, msg: JunkMsg) {
        if id != self.cleanup.id {
            return;
        }
        let lang = self.lang;
        match msg {
            JunkMsg::Kind(k) => self.cleanup.kind = Some(k),
            JunkMsg::Found(g) => {
                self.cleanup.kind = None;
                self.cleanup.junk = Some(g);
                self.cleanup.total.take();
                self.cleanup.turn += 1;
            }
            JunkMsg::Freed(b) => {
                if let Some((_, freed)) = &mut self.cleanup.cleaning {
                    *freed = b;
                }
            }
            JunkMsg::Cleaned(res) => {
                self.cleanup.cleaning = None;
                self.cleanup.junk = None;
                self.land.outdated();
                crate::diary::junk(&res);
                match res {
                    Ok(out) => {
                        self.cleanup.cleaned = Some(out);
                        self.toast(ctx, ToastKind::Info, lang.fill("{} liberados.", "{} freed.", &[&fmt_size(lang, out.freed)]));
                    }
                    Err(e) => self.toast(ctx, ToastKind::Error, i18n::fail(lang, &e)),
                }
            }
        }
    }

    pub fn on_orphans(&mut self, ctx: &Context, id: u64, msg: OrphanMsg) {
        if id != self.cleanup.id {
            return;
        }
        let lang = self.lang;
        match msg {
            OrphanMsg::Stage(s) => self.cleanup.stage = Some(s),
            OrphanMsg::Report(r) => {
                self.cleanup.stage = None;
                self.cleanup.orphans = Some(*r);
                self.cleanup.total.take();
                self.cleanup.turn += 1;
            }
            OrphanMsg::Removed(res) => {
                self.cleanup.removing = false;
                self.cleanup.orphans = None;
                self.land.outdated();
                crate::diary::orphans(&res);
                match res {
                    Ok(rec) => {
                        self.cleanup.keep(&rec);
                        let failed = rec.failed().len();
                        let ok = rec.items.len() - failed;
                        let mut text = lang.count(ok, ("sobra quitada", "sobras quitadas"), ("leftover removed", "leftovers removed"));
                        if failed > 0 {
                            text += &lang.fill("; {} no se pudieron quitar", "; {} could not be removed", &[&failed]);
                        }
                        self.toast(ctx, if ok == 0 && failed > 0 { ToastKind::Error } else { ToastKind::Info }, text + ".");
                        self.forget_entries(&rec);
                    }
                    Err(e) => self.toast(ctx, ToastKind::Error, i18n::fail(lang, &e)),
                }
            }
        }
    }

    /// Si se fue una entrada rota de la lista de programas, la lista cambia.
    pub fn forget_entries(&mut self, rec: &Record) {
        if rec.items.iter().any(|i| i.kind == LeftoverKind::UninstallEntry) {
            self.inv.programs.retain(|p| p.registry_key.as_ref().is_none_or(|k| !rec.items.iter().any(|i| i.location.eq_ignore_ascii_case(&k.display()))));
            self.inv.revision += 1;
            self.home.settle();
        }
    }

    pub fn ui_cleanup(&mut self, ui: &mut Ui) {
        let lang = self.lang;
        kit::page(ui, 900.0, |ui| {
            let mut again = false;
            let busy = self.cleanup.busy() || self.cleanup.junk.is_none() || self.cleanup.orphans.is_none();
            kit::page_head(ui, lang.pick("Limpieza", "Clean-up"), lang.pick("Lo que dejaron los programas que ya no están, y los archivos que ya nadie usa.", "What programs that are gone left behind, and files nobody uses any more."), |ui| {
                again = kit::icon_btn(ui, icons::ARROWS_CLOCKWISE, lang.pick("Volver a buscar (F5)", "Search again (F5)"), !busy).clicked();
            });
            if again {
                self.rescan_cleanup();
            }
            ui.add_space(20.0);
            if self.cleanup.held {
                return working(ui, lang.pick("Haciendo sitio en un disco. Al acabar se vuelve a buscar.", "Making room on a drive. It searches again when done."));
            }
            self.kept_notice(ui);
            self.orphans_section(ui);
            ui.add_space(30.0);
            self.junk_section(ui);
        });
    }

    /// Lo quitado sigue en el disco: se dice, y se puede borrar desde aquí.
    fn kept_notice(&mut self, ui: &mut Ui) {
        let (p, lang) = (Palette::of(ui), self.lang);
        let (ids, bytes, mine) = still_kept(&self.cleanup.kept, &self.records);
        if mine >= 1 << 20 {
            kit::notice(ui, icons::INFO, p.info, &lang.fill("{} de lo que has quitado tienen cosas tuyas: se quedan en Historial hasta que los vacíes tú.", "{} of what you removed has things of yours: it stays in History until you empty it.", &[&fmt_size(lang, mine)]));
            ui.add_space(if bytes < 1 << 20 { 20.0 } else { 8.0 });
        }
        if bytes < 1 << 20 {
            return;
        }
        if ids.iter().any(|id| self.history.is_working(id)) {
            kit::notice(ui, icons::INFO, p.info, lang.pick("Vaciando…", "Emptying…"));
        } else {
            let text = lang.fill("{} de lo que has quitado siguen ocupando sitio: se guardan por si acaso.", "{} of what you removed still take up space: they are kept just in case.", &[&fmt_size(lang, bytes)]);
            if kit::offer(ui, icons::INFO, p.info, &text, lang.pick("Borrar ya…", "Delete now…")) {
                self.confirm = Some(Confirm::EmptyNow { bytes });
            }
        }
        ui.add_space(20.0);
    }

    /// Borra ya lo que se guardó al quitar sobras.
    pub fn cleanup_empty(&mut self) {
        let (ids, ..) = still_kept(&self.cleanup.kept, &self.records);
        if ids.is_empty() {
            return;
        }
        ids.iter().for_each(|id| self.history.working(id, true));
        worker::q_delete_all(self.engine.clone(), self.tx.clone(), ids);
    }

    fn orphans_section(&mut self, ui: &mut Ui) {
        let lang = self.lang;
        let days = if self.settings.permanent_delete { 0 } else { self.settings.quarantine_days as usize };
        section(ui, icons::GHOST, lang.pick("Sobras de programas que ya no están", "Leftovers from programs that are gone"));
        if self.cleanup.removing {
            return working(ui, lang.pick("Quitando… antes se comprueba otra vez que nada haya vuelto a usarse.", "Removing… first it checks again that nothing is back in use."));
        }
        let stage = self.cleanup.stage;
        let Some(report) = self.cleanup.orphans.as_mut() else {
            let text = stage.map_or(lang.pick("Buscando…", "Searching…").to_string(), |s| lang.fill("Buscando… {}", "Searching… {}", &[&stage_label(lang, s)]));
            return working(ui, &text);
        };
        if report.items.is_empty() {
            return clean(ui, lang.pick("Ningún programa ha dejado restos.", "No program left anything behind."));
        }
        if remove_list(ui, lang, report, &mut self.cleanup.review, days, true) {
            self.remove_orphans();
        }
    }

    fn junk_section(&mut self, ui: &mut Ui) {
        let (p, lang) = (Palette::of(ui), self.lang);
        section(ui, icons::BROOM, lang.pick("Archivos temporales y cachés", "Temporary files and caches"));
        if let Some((cancel, freed)) = &self.cleanup.cleaning {
            let stopping = cancel.load(Ordering::SeqCst);
            working(ui, &lang.fill("Limpiando… {} liberados", "Cleaning… {} freed", &[&fmt_size(lang, *freed)]));
            if kit::btn(if stopping { lang.pick("Parando…", "Stopping…") } else { lang.pick("Parar", "Stop") }).enabled(!stopping).show(ui).clicked() {
                cancel.store(true, Ordering::SeqCst);
            }
            return;
        }
        if let Some(out) = self.cleanup.cleaned {
            let mut text = lang.fill("{} liberados.", "{} freed.", &[&fmt_size(lang, out.freed)]);
            if out.kept > 0 {
                text += &lang.fill(" {} de documentos guardados por si acaso, en Historial.", " {} of documents kept just in case, in History.", &[&fmt_size(lang, out.kept)]);
            }
            if out.skipped > 0 {
                text.push(' ');
                text += &lang.count(out.skipped, ("archivo está en uso y se queda.", "archivos están en uso y se quedan."), ("file is in use and stays.", "files are in use and stay."));
            }
            kit::notice(ui, icons::CHECK_CIRCLE, p.accent, &text);
            ui.add_space(4.0);
        }
        let kind = self.cleanup.kind;
        let Some(groups) = self.cleanup.junk.as_mut() else {
            let text = kind.map_or(lang.pick("Buscando…", "Searching…").to_string(), |k| lang.fill("Buscando… {}", "Searching… {}", &[&junk_label(lang, k)]));
            return working(ui, &text);
        };
        if groups.is_empty() {
            return clean(ui, lang.pick("No hay nada que limpiar.", "There is nothing to clean."));
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        let last = groups.len() - 1;
        for (i, g) in groups.iter_mut().enumerate() {
            junk_row(ui, lang, g, i, i == 0, i == last);
        }
        ui.add_space(12.0);
        let bytes = self.cleanup.picked_bytes();
        let any = self.cleanup.picked().next().is_some();
        if kit::btn(&lang.fill("Limpiar {}", "Clean {}", &[&fmt_size(lang, bytes)])).icon(icons::BROOM).primary().enabled(any).show(ui).clicked() {
            self.confirm = Some(Confirm::CleanJunk);
        }
    }
}

/// La lista de lo que dejaron varios programas y el botón que lo quita. `days`: los que se guarda, 0
/// si se borra para siempre. `free`: nada está usando lo guardado. Devuelve si se pulsó.
pub(super) fn remove_list(ui: &mut Ui, lang: Lang, report: &mut ScanReport, st: &mut ReviewState, days: usize, free: bool) -> bool {
    let p = Palette::of(ui);
    review::list(ui, lang, report, st, By::Owner, true);
    let (n, bytes, permanent) = (report.selected_count(), report.selected_bytes(), days == 0);
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        let text = if n == 0 { lang.pick("Quitar lo marcado", "Remove what is ticked").to_string() } else { lang.fill("Quitar {}", "Remove {}", &[&lang.count(n, ("cosa", "cosas"), ("thing", "things"))]) };
        let b = kit::btn(&text).icon(icons::SHOVEL).enabled(n > 0 && free);
        let go = (if permanent { b.danger() } else { b.primary() }).show(ui).clicked();
        let size = if bytes > 0 { format!("{} · ", fmt_size(lang, bytes)) } else { String::new() };
        ui.label(egui::RichText::new(size + &review::afterwards(lang, report, days)).font(theme::body(14.0)).color(if permanent { p.danger } else { p.dim }));
        go
    })
    .inner
}

/// Cómo se llama en el historial lo que se quita de la lista de sobras.
pub(super) fn removed_name(lang: Lang, report: &ScanReport) -> String {
    let picked = || report.items.iter().filter(|i| i.selected);
    let owners: HashSet<&str> = picked().filter(|i| !i.is_setup()).filter_map(|i| i.owner.as_deref()).collect();
    let setups = picked().filter(|i| i.is_setup()).count();
    let programs = match owners.len() {
        1 => owners.into_iter().next().unwrap_or_default().to_string(),
        n => lang.count(n, ("programa que ya no está", "programas que ya no están"), ("program that is gone", "programs that are gone")),
    };
    let files = lang.count(setups, ("instalador olvidado", "instaladores olvidados"), ("forgotten installer", "forgotten installers"));
    match (picked().any(|i| !i.is_setup()), setups) {
        (_, 0) => programs,
        (false, _) => files,
        (true, _) => lang.fill("{} y {}", "{} and {}", &[&programs, &files]),
    }
}

pub(super) fn section(ui: &mut Ui, icon: &str, title: &str) {
    let p = Palette::of(ui);
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
    resp.widget_info(|| WidgetInfo::labeled(Role::Heading, true, title));
    ui.painter().text(pos2(r.left() + 10.0, r.center().y), Align2::CENTER_CENTER, icon, theme::icon(20.0), p.dim);
    ui.painter().text(pos2(r.left() + 30.0, r.center().y), Align2::LEFT_CENTER, title, theme::display(18.0), p.text);
    ui.add_space(4.0);
}

pub(super) fn working(ui: &mut Ui, text: &str) {
    let p = Palette::of(ui);
    ui.horizontal(|ui| {
        ui.set_min_height(48.0);
        ui.add(egui::Spinner::new().size(18.0).color(p.accent));
        ui.label(egui::RichText::new(text).font(theme::body(14.5)).color(p.dim));
    });
}

fn clean(ui: &mut Ui, text: &str) {
    let p = Palette::of(ui);
    Frame::new().fill(p.soft(p.accent)).corner_radius(12).inner_margin(Margin::symmetric(14, 12)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            kit::glyph(ui, icons::CHECK_CIRCLE, theme::icon_fill(19.0), p.accent);
            ui.label(egui::RichText::new(text).font(theme::body(14.5)).color(p.text));
        });
    });
}

fn junk_row(ui: &mut Ui, lang: Lang, g: &mut JunkGroup, i: usize, first: bool, last: bool) {
    let p = Palette::of(ui);
    let label = match &g.app {
        Some(app) => format!("{} · {app}", junk_label(lang, g.kind)),
        None => junk_label(lang, g.kind).to_string(),
    };
    let on = g.selected && g.busy.is_none();
    let size = fmt_size(lang, g.bytes);
    // La explicación pasa a dos líneas antes que cortarse.
    let (note, color) = match &g.busy {
        Some(app) => (lang.fill("Cierra {} para poder limpiarla.", "Close {} to clean it.", &[app]), p.warn),
        None => (junk_hint(lang, g.kind).to_string(), p.dim),
    };
    // 48 a la izquierda, 18 a la derecha y 14 antes del tamaño.
    let room = ui.available_width() - 80.0 - kit::galley(ui.painter(), size.as_str(), theme::strong(14.5), p.text).size().x;
    let note = kit::galley_rows(ui.painter(), &note, theme::body(13.0), color, room, 2);
    let line = note.rows.first().map_or(0.0, |r| r.height());
    let extra = note.size().y - line;
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 58.0 + extra), if g.busy.is_some() { Sense::hover() } else { Sense::click() });
    resp.widget_info(|| {
        let busy = g.busy.as_ref().map(|app| format!(", {}", lang.fill("Cierra {} para poder limpiarla.", "Close {} to clean it.", &[app])));
        WidgetInfo::selected(Role::CheckBox, g.busy.is_none(), on, format!("{label}, {size}{}", busy.unwrap_or_default()))
    });
    kit::described(&resp, junk_hint(lang, g.kind));
    let resp = if g.busy.is_none() { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp };
    let r = |b: bool| if b { 13 } else { 0 };
    let round = egui::CornerRadius { nw: r(first), ne: r(first), sw: r(last), se: r(last) };
    let hot = g.busy.is_none() && (resp.hovered() || resp.has_focus());
    let painter = ui.painter();
    painter.rect_filled(rect, round, if hot { p.card_hover } else { p.card });
    if !first {
        painter.hline(rect.shrink2(vec2(16.0, 0.0)).x_range(), rect.top(), Stroke::new(1.0, p.border.gamma_multiply(0.6)));
    }
    let y = rect.center().y;
    // Lo que no se puede limpiar ahora se atenúa sin transparencia: se sigue leyendo.
    let fade = |c: Color32| if g.busy.is_some() { p.dim } else { c };
    if g.busy.is_none() {
        kit::paint_tick(painter, pos2(rect.left() + 25.0, y), if on { Tick::On } else { Tick::Off }, resp.hovered(), &p);
    } else {
        painter.text(pos2(rect.left() + 25.0, y), Align2::CENTER_CENTER, icons::LOCK, theme::icon(17.0), p.warn);
    }
    let sr = painter.text(pos2(rect.right() - 18.0, y), Align2::RIGHT_CENTER, size, theme::strong(14.5), fade(p.text));
    let x = rect.left() + 48.0;
    let w = sr.left() - x - 14.0;
    kit::text_fit(painter, pos2(x, y - 9.5 - extra / 2.0), Align2::LEFT_CENTER, &label, theme::strong(14.5), fade(p.text), w);
    painter.galley(pos2(x, y + 10.0 - (extra + line) / 2.0), note, color);
    if resp.has_focus() {
        painter.rect_stroke(rect, round, Stroke::new(2.0, p.info), StrokeKind::Inside);
    }
    if resp.clicked() {
        g.selected = !g.selected;
    }
    let tip = Rect::from_min_max(pos2(x, rect.top()), pos2(sr.left(), rect.bottom()));
    if !g.items.is_empty() && ui.rect_contains_pointer(tip) {
        // De qué carpetas sale, para quien quiera saberlo.
        ui.interact(tip, Id::unique("basura").with(i), Sense::hover()).on_hover_ui_at_pointer(|ui| {
            ui.set_max_width(520.0);
            for it in g.items.iter().take(6) {
                ui.label(egui::RichText::new(kit::middle_truncate(&it.path, 80)).font(theme::mono(12.0)).color(p.dim));
            }
            if g.items.len() > 6 {
                ui.label(egui::RichText::new(lang.fill("y {} más", "and {} more", &[&lang.number(g.items.len() as u64 - 6)])).font(theme::body(12.5)).color(p.dim));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use raiz_core::Engine;
    use raiz_core::model::Leftover;

    #[test]
    fn cuentas_de_la_demo() {
        let e = Engine::demo();
        let mut st = CleanupState::default();
        assert_eq!(st.found(), None);
        st.junk = Some(e.junk(&|_| {}));
        st.orphans = Some(e.orphans(&|_| {}));
        let found = st.found().unwrap();
        assert!(found.bytes > 1 << 20 && found.owners > 0 && found.rest);
        for lang in [Lang::Es, Lang::En] {
            assert!(st.badge(lang).is_some());
            assert!(st.confirm_text(lang).0.contains(&fmt_size(lang, st.picked_bytes())));
        }
        // Un instalador no es de un programa que ya no está.
        let report = st.orphans.as_mut().unwrap();
        assert!(report.items.iter().any(|i| i.is_setup()));
        report.items.retain(|i| i.is_setup());
        st.total.take();
        assert_eq!(st.found().unwrap().owners, 0);
        // Lo ocupado no cuenta ni se manda a limpiar.
        for g in st.junk.as_mut().unwrap() {
            g.selected = true;
            g.busy = Some("Chrome".into());
        }
        assert_eq!(st.picked().count(), 0);
        st.start(9);
        assert!(st.found().is_none() && !st.busy());
    }

    #[test]
    fn cuanto_hay_de_verdad() {
        let base = Engine::demo().orphans(&|_| {}).items.into_iter().find(|i| !i.is_setup()).unwrap();
        let left = |path: &str, size, confidence, personal, selected| Leftover { target: Target::Path { path: path.into(), is_dir: true }, size, confidence, personal, selected, evidence: Vec::new(), owner: Some("X".into()), ..base.clone() };
        let item = |path: &str, size| raiz_core::cleanup::JunkItem { path: path.into(), is_dir: true, size, modified: None };
        let group = |items: Vec<raiz_core::cleanup::JunkItem>, selected, busy: Option<&str>| JunkGroup { kind: JunkKind::AppCache, app: None, bytes: items.iter().map(|i| i.size).sum(), items, selected, busy: busy.map(Into::into) };
        let found = |junk: &[JunkGroup], items| tally(junk, &ScanReport { items, ..ScanReport::default() });
        let junk = [group(vec![item(r"C:\t\a", 1)], true, None), group(vec![item(r"C:\t\b", 2)], false, None), group(vec![item(r"C:\t\c", 4)], true, Some("Chrome"))];
        let sure = vec![left(r"C:\p\a", 8, Confidence::High, None, true), left(r"C:\p\b", 16, Confidence::Medium, None, false)];
        assert_eq!(found(&junk, sure.clone()), Found { bytes: 31, owners: 1, rest: false });
        let dubious = left(r"C:\p\c", 32, Confidence::Low, None, false);
        let mine = left(r"C:\p\d", 64, Confidence::High, Some(raiz_core::model::Personal::Passwords), false);
        for other in [dubious, mine] {
            assert_eq!(found(&junk, [sure.clone(), vec![other.clone()]].concat()), Found { bytes: 31, owners: 1, rest: true });
            assert_eq!(found(&[], vec![other]).bytes, 0);
        }
        // Los documentos que aparecen entre los temporales pueden ser del usuario.
        let docs = JunkGroup { kind: JunkKind::TempDocuments, ..group(vec![item(r"C:\t\d", 128)], false, None) };
        assert_eq!(found(&[junk[0].clone(), docs.clone()], Vec::new()), Found { bytes: 1, owners: 0, rest: true });
        assert_eq!(found(&[docs], Vec::new()), Found { bytes: 0, owners: 0, rest: true });
        // Un archivo que sale en las dos listas cuenta una vez, sea cual sea la que lo abarca.
        let junk = [group(vec![item(r"C:\P\A\Cache", 3), item(r"C:\p", 100)], false, None)];
        assert_eq!(found(&junk[..], sure).bytes, 103 + 24 - 3 - 24);
    }

    #[test]
    fn lo_quitado_que_sigue_guardado() {
        let rec = |id: &str, bytes| Record { id: id.into(), bytes, ..Record::default() };
        let records = [rec("a", 5), rec("b", 7), rec("otra", 100), Record { restored: true, ..rec("c", 1) }, Record { permanent: true, ..rec("d", 1) }];
        let ids: Vec<String> = ["a", "b", "c", "d", "vaciada"].map(String::from).into();
        assert_eq!(still_kept(&ids, &records), (vec!["a".to_string(), "b".to_string()], 12, 0));
        // Lo que tiene cosas tuyas se cuenta aparte: «Borrar ya» no se lo lleva.
        let mine = [records.to_vec(), vec![Record { personal: true, ..rec("e", 40) }]].concat();
        let ids_mine = [ids.clone(), vec!["e".to_string()]].concat();
        assert_eq!(still_kept(&ids_mine, &mine), (vec!["a".to_string(), "b".to_string()], 12, 40));
        // Volver a buscar no lo olvida.
        let mut st = CleanupState { kept: ids.clone(), ..CleanupState::default() };
        st.start(3);
        assert_eq!(st.kept, ids);
    }

    #[test]
    fn el_nombre_de_lo_que_se_quita() {
        let mut report = Engine::demo().orphans(&|_| {});
        let mut name = |pick: &dyn Fn(&Leftover) -> bool| {
            report.items.iter_mut().for_each(|i| i.selected = pick(i));
            removed_name(Lang::Es, &report)
        };
        assert_eq!(name(&|i| i.is_setup() && i.location().contains("vlc")), "1 instalador olvidado");
        assert_eq!(name(&|i| i.is_setup()), "2 instaladores olvidados");
        assert_eq!(name(&|i| i.owner.as_deref() == Some("FaroHundido")), "FaroHundido");
        assert_eq!(name(&|i| i.is_setup() || i.owner.as_deref() == Some("FaroHundido")), "FaroHundido y 2 instaladores olvidados");
        assert!(name(&|i| !i.is_setup()).ends_with(" programas que ya no están"));
    }
}
