//! Hacer sitio: qué quitar de un disco para tener libres los gigas que hacen falta, de lo que menos duele a lo que más.
//!
//! Solo propone, y con lo que ya se sabe: el mapa del disco, lo que ha encontrado Limpieza y lo guardado por si acaso.
//! Lo del usuario no sale: eso lo decide él desde el mapa. No promete de más: lo que se queda guardado se cuenta aparte,
//! porque sigue ocupando hasta que se vacía.

use std::cmp::Reverse;
use std::collections::{BTreeSet, HashMap};

use crate::cleanup::{JunkGroup, JunkItem, JunkKind};
use crate::disk::{Ground, Layer, Part, Stone, Stratum, What};
use crate::model::{Confidence, Leftover, Program, ProgramStats, ScanReport, Target};
use crate::quarantine::drive;
use crate::{engine, winpath};

/// Desde cuándo se dice que un programa no se usa.
pub const IDLE_DAYS: i64 = 180;
/// Por menos no merece la pena quitar un programa para hacer sitio, ni lo demás.
const LEAST: u64 = 50 << 20;
const CRUMBS: u64 = 1 << 20;

/// Lo que se puede quitar, en el orden en que se enseña.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Thing {
    /// Archivos de paso.
    Temp,
    /// Se vuelven a hacer solas, pero algo irá más lento la primera vez.
    Caches,
    /// Lo que Raíz guardaba por si acaso.
    Kept,
    /// Ya se tiró, pero lo tiró el usuario.
    Bin,
    /// Lo que dejaron programas que ya no están.
    Gone,
    /// Lo que parece que dejó uno de ellos, por su nombre, sin ser seguro.
    Maybe(String),
    /// Los instaladores que siguen en Descargas.
    Setups,
    /// Un programa o un juego que lleva meses sin abrirse, por su id.
    Idle(String),
    /// Los demás.
    Used(String),
}

/// Una cosa que se ofrece quitar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub thing: Thing,
    /// Lo que se gana en cuanto se quite.
    pub now: u64,
    /// Lo que se queda guardado por si acaso: se gana al vaciarlo.
    pub later: u64,
    /// Los días que lleva sin abrirse.
    pub days: Option<i64>,
    pub ticked: bool,
    cuts: Vec<Cut>,
}

/// Lo que falta en el mapa al quitar una cosa.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Cut {
    of: Of,
    bytes: u64,
    /// Se queda guardado por si acaso.
    stays: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Of {
    Path(String),
    What(What),
}

/// Lo que se sabe del equipo, además del mapa.
pub struct Known<'a> {
    pub programs: &'a [Program],
    pub stats: &'a HashMap<String, ProgramStats>,
    /// Lo que ha encontrado Limpieza.
    pub junk: &'a [JunkGroup],
    pub gone: &'a ScanReport,
    /// Lo que quita Raíz no se guarda.
    pub permanent: bool,
}

impl Offer {
    fn new(thing: Thing, cuts: Vec<Cut>) -> Self {
        let sum = |stays: bool| cuts.iter().filter(|c| c.stays == stays).fold(0u64, |n, c| n.saturating_add(c.bytes));
        Self { thing, now: sum(false), later: sum(true), days: None, ticked: false, cuts }
    }

    /// ¿Puede marcarlo Raíz? Lo demás se ofrece, pero lo elige el usuario.
    pub fn is_easy(&self) -> bool {
        self.now > 0 && matches!(self.thing, Thing::Temp | Thing::Caches | Thing::Kept | Thing::Idle(_))
    }

    /// ¿Se va con esto una piedra del mapa?
    pub fn is_of(&self, s: &Stone) -> bool {
        match (&s.what, &self.thing) {
            // Un juego está en la carpeta de Steam, pero no es Steam.
            (What::Program(of), thing) => matches!(thing, Thing::Idle(id) | Thing::Used(id) if id == of),
            // Lo que Windows guarda por ahí no es todo Windows.
            (What::Windows(_), _) => false,
            (What::Temp, thing) => *thing == Thing::Temp,
            (what, _) => self.cuts.iter().any(|c| match &c.of {
                Of::What(of) => of == what,
                Of::Path(path) => !s.path.is_empty() && winpath::is_within(&s.path, path),
            }),
        }
    }

    /// Lo que ocupa.
    pub fn size(&self) -> u64 {
        self.now.saturating_add(self.later)
    }

    /// Lo que vale quitarlo: lo que ocupa por lo que lleva sin usarse.
    fn worth(&self) -> u128 {
        u128::from(self.now) * self.days.unwrap_or(0).max(1) as u128
    }
}

/// De qué va un grupo de Limpieza. `None`: puede ser del usuario.
fn kind(g: &JunkGroup) -> Option<Thing> {
    // Un `%TEMP%` puesto a mano puede tener cosas suyas: solo cuenta el de siempre.
    let usual = |i: &JunkItem| winpath::parent(&i.path).is_some_and(|up| winpath::norm(&up).ends_with(r"\appdata\local\temp"));
    match g.kind {
        JunkKind::UserTemp => g.items.iter().all(usual).then_some(Thing::Temp),
        JunkKind::WindowsTemp | JunkKind::CrashReports | JunkKind::DriverSetups | JunkKind::DeliveryCache => Some(Thing::Temp),
        JunkKind::BrowserCache | JunkKind::AppCache | JunkKind::GpuCache | JunkKind::SteamShaders | JunkKind::SteamDownloads => Some(Thing::Caches),
        JunkKind::RecycleBin => Some(Thing::Bin),
        JunkKind::TempDocuments => None,
    }
}

/// Lo que hay que limpiar del disco `root` para quitar `thing`.
pub fn junk(thing: &Thing, found: &[JunkGroup], root: &str) -> Vec<JunkGroup> {
    let mine = found.iter().filter(|g| g.busy.is_none() && kind(g).as_ref() == Some(thing));
    mine.filter_map(|g| {
        let items: Vec<JunkItem> = g.items.iter().filter(|i| drive(&i.path) == drive(root)).cloned().collect();
        let bytes = if g.items.is_empty() { g.bytes } else { items.iter().fold(0u64, |n, i| n.saturating_add(i.size)) };
        (bytes > 0).then(|| JunkGroup { items, bytes, selected: true, ..g.clone() })
    })
    .collect()
}

/// De quién es una sobra: el programa que la dejó o, si no se sabe, lo que pone en la carpeta.
fn owner(it: &Leftover) -> String {
    it.owner.clone().unwrap_or_else(|| winpath::file_name(&it.location()))
}

/// ¿Se quita esta sobra con `thing`? Del disco `root`; lo que no está en ninguno es del de Windows.
pub fn takes(thing: &Thing, it: &Leftover, root: &str, windows: bool) -> bool {
    let here = match &it.target {
        Target::Path { path, .. } | Target::DirIfEmpty { path } => drive(path) == drive(root),
        _ => windows,
    };
    here && it.personal.is_none()
        && match thing {
            Thing::Gone => it.confidence == Confidence::High && !it.is_setup(),
            Thing::Setups => it.is_setup(),
            Thing::Maybe(who) => it.confidence == Confidence::Medium && !it.is_setup() && *who == owner(it),
            _ => false,
        }
}

/// Lo que se puede quitar del disco de `g`. `kept`: lo que hay en él guardado por si acaso y se puede vaciar. `yours`: si
/// una carpeta tiene cosas del usuario, que se quedan.
pub(crate) fn offers(g: &Ground, known: &Known, kept: u64, yours: &dyn Fn(&str) -> bool) -> Vec<Offer> {
    let root = &g.drive.root;
    let mut out = Vec::new();

    let clean = |thing: Thing| {
        let mut cuts = Vec::new();
        for group in junk(&thing, known.junk, root) {
            // De estas Windows solo dice cuánto ocupan, y las guarda en su disco.
            if group.kind == JunkKind::DeliveryCache && g.windows {
                cuts.push(Cut { of: Of::What(What::Windows(Part::System)), bytes: group.bytes, stays: false });
            }
            cuts.extend(group.items.into_iter().map(|i| Cut { of: Of::Path(i.path), bytes: i.size, stays: false }));
        }
        Offer::new(thing, cuts)
    };
    let whole = |thing: Thing, what: What, bytes: u64| Offer::new(thing, vec![Cut { of: Of::What(what), bytes, stays: false }]);
    let bin = stones(g).filter(|(_, s)| s.what == What::Bin).fold(0, |n, (_, s)| n + s.bytes);
    out.extend([clean(Thing::Temp), clean(Thing::Caches), whole(Thing::Kept, What::Kept, kept), whole(Thing::Bin, What::Bin, bin)]);

    let left = |thing: Thing| {
        let items = known.gone.items.iter().filter(|i| takes(&thing, i, root, g.windows));
        let cuts = items.filter_map(|i| if let Target::Path { path, .. } = &i.target { Some(Cut { of: Of::Path(path.clone()), bytes: i.size, stays: !known.permanent }) } else { None });
        Offer::new(thing.clone(), cuts.collect())
    };
    out.push(left(Thing::Gone));
    let owners: BTreeSet<String> = known.gone.items.iter().map(owner).collect();
    let mut maybe: Vec<Offer> = owners.into_iter().map(|who| left(Thing::Maybe(who))).filter(|o| o.size() >= LEAST).collect();
    maybe.sort_by_key(|o| Reverse(o.size()));
    out.extend(maybe);
    out.push(left(Thing::Setups));
    out.retain(|o| o.size() >= CRUMBS);

    // De un programa, su carpeta la quita su desinstalador. Lo que guarda fuera lo quita Raíz después, y lo guarda.
    let mut homes: HashMap<&str, Vec<Cut>> = HashMap::new();
    for (layer, s) in stones(g) {
        let What::Program(id) = &s.what else { continue };
        let cuts = homes.entry(id).or_default();
        // Varias carpetas de un mismo programa se enseñan como una sola cosa, con ellas dentro.
        let folders = if s.path.is_empty() { &s.inside[..] } else { std::slice::from_ref(s) };
        for f in folders.iter().filter(|f| layer != Layer::Data || !yours(&f.path)) {
            cuts.push(Cut { of: Of::Path(f.path.clone()), bytes: f.bytes, stays: layer == Layer::Data && !known.permanent });
        }
    }
    let (mut idle, mut used) = (Vec::new(), Vec::new());
    for p in known.programs.iter().filter(|p| !p.is_runtime && !engine::is_self(p)) {
        let Some(mut cuts) = homes.remove(p.id.as_str()) else { continue };
        // Sin desinstalador lo quita todo Raíz, que lo guarda.
        cuts.iter_mut().for_each(|c| c.stays |= p.is_broken && !known.permanent);
        let stats = known.stats.get(&p.id);
        let days = stats.and_then(|s| s.last_used).map(|at| (chrono::Utc::now() - at).num_days());
        let sleeps = !p.is_broken && days.is_some_and(|d| d >= IDLE_DAYS) && stats.is_some_and(|s| !s.autostart && s.running_processes == 0);
        let offer = Offer { days, ..Offer::new(if sleeps { Thing::Idle(p.id.clone()) } else { Thing::Used(p.id.clone()) }, cuts) };
        if offer.size() >= LEAST {
            if sleeps { idle.push(offer) } else { used.push(offer) }
        }
    }
    idle.sort_by_key(|o| Reverse(o.worth()));
    used.sort_by_key(|o| Reverse(o.size()));
    out.extend(idle);
    out.extend(used);
    out
}

fn stones(g: &Ground) -> impl Iterator<Item = (Layer, &Stone)> {
    g.strata.iter().flat_map(|s| s.stones.iter().map(|x| (s.layer, x)))
}

/// Marca lo que hace falta para ganar `need`: primero lo que se vuelve a hacer solo, después lo guardado y al final los
/// programas que no se usan. No marca más de lo necesario. Da si llega.
pub fn choose(offers: &mut [Offer], need: u64) -> bool {
    let mut won = 0u64;
    // Quitar un programa por una miga de lo que falta no lleva a ningún sitio: esos, solo si con ellos se llega.
    let crumb = |o: &Offer| matches!(o.thing, Thing::Idle(_)) && o.now < need / 50;
    for o in offers.iter_mut() {
        o.ticked = o.is_easy() && !crumb(o) && won < need;
        won = won.saturating_add(if o.ticked { o.now } else { 0 });
    }
    let crumbs = offers.iter().filter(|o| crumb(o)).fold(0, |n, o| o.now.saturating_add(n));
    if won < need && won.saturating_add(crumbs) >= need {
        for o in offers.iter_mut().filter(|o| crumb(o)) {
            o.ticked = won < need;
            won = won.saturating_add(if o.ticked { o.now } else { 0 });
        }
    }
    // Un juego enorme al final puede dejar sin falta lo de antes: se libra primero lo que más duele. Lo de paso no lo echa
    // de menos nadie.
    for o in offers.iter_mut().rev().filter(|o| o.ticked && o.thing != Thing::Temp) {
        if won.saturating_sub(o.now) >= need {
            o.ticked = false;
            won -= o.now;
        }
    }
    won >= need
}

/// Lo que se gana con lo marcado: en el momento, y al vaciar lo que se guarda.
pub fn gain(offers: &[Offer]) -> (u64, u64) {
    offers.iter().filter(|o| o.ticked).fold((0, 0), |(now, later), o| (u64::saturating_add(now, o.now), u64::saturating_add(later, o.later)))
}

/// Cuánto libre se puede querer: unas cuantas cifras redondas por encima de lo que hay, hasta donde se llega quitándolo
/// todo.
pub fn goals(free: u64, offers: &[Offer]) -> Vec<u64> {
    const GB: u64 = 1 << 30;
    const ROUND: [u64; 20] = [5, 10, 20, 30, 40, 50, 75, 100, 150, 200, 250, 300, 400, 500, 750, 1000, 1500, 2000, 3000, 4000];
    let top = offers.iter().fold(free, |n, o| n.saturating_add(o.now));
    // La que ya casi se tiene no sirve de nada.
    let least = free.saturating_add((free / 20).max(GB));
    ROUND.iter().map(|n| n * GB).filter(|n| (least..=top).contains(n)).take(4).collect()
}

/// Cómo quedará el disco sin lo marcado, para verlo antes de hacerlo.
pub fn preview(g: &Ground, offers: &[Offer]) -> Ground {
    let mut g = g.clone();
    let (now, later) = gain(offers);
    for cut in offers.iter().filter(|o| o.ticked).flat_map(|o| &o.cuts) {
        remove(&mut g.strata, cut);
    }
    let kept = strata(&mut g.strata, Layer::Kept);
    kept.bytes += later;
    match kept.stones.iter_mut().find(|x| x.what == What::Kept) {
        Some(x) => x.bytes += later,
        None => kept.stones.push(Stone { name: String::new(), path: String::new(), bytes: later, what: What::Kept, inside: Vec::new(), grown: 0, twins: 0, held: 0 }),
    }
    // Lo que se ha dicho que se gana es lo que se ve libre. Como en el mapa, Windows es lo que queda.
    g.drive.free = g.drive.free.saturating_add(now).min(g.drive.total);
    let used = g.drive.total - g.drive.free;
    let others: u64 = g.pending + g.strata.iter().filter(|s| s.layer != Layer::Windows).map(|s| s.bytes).sum::<u64>();
    let rest = strata(&mut g.strata, Layer::Windows);
    let named: u64 = rest.stones.iter().filter(|x| x.what != What::Windows(Part::System)).map(|x| x.bytes).sum();
    rest.bytes = used.saturating_sub(others);
    if let Some(x) = rest.stones.iter_mut().find(|x| x.what == What::Windows(Part::System)) {
        x.bytes = rest.bytes.saturating_sub(named);
    }
    for s in &mut g.strata {
        s.stones.retain(|x| x.bytes > 0);
        s.stones.sort_by_key(|x| Reverse(x.bytes));
    }
    g.strata.retain(|s| s.bytes > 0);
    g
}

/// La capa, aunque hasta ahora no tuviera nada.
fn strata(list: &mut Vec<Stratum>, layer: Layer) -> &mut Stratum {
    let at = list.iter().position(|s| s.layer >= layer).unwrap_or(list.len());
    if list.get(at).is_none_or(|s| s.layer != layer) {
        list.insert(at, Stratum { layer, bytes: 0, stones: Vec::new() });
    }
    &mut list[at]
}

/// Quita del mapa una cosa. Lo pequeño, que no se ve, se quita de su capa.
fn remove(strata: &mut [Stratum], cut: &Cut) {
    /// Cuánto de `path` es la carpeta de esta piedra, si está en ella. Un juego está en la carpeta de Steam, pero en el
    /// mapa es otra cosa: gana la más larga.
    fn near(s: &Stone, path: &str) -> Option<usize> {
        // Sin carpeta son varias de lo mismo.
        if s.path.is_empty() { s.inside.iter().filter_map(|x| near(x, path)).max() } else { winpath::is_within(path, &s.path).then_some(s.path.len()) }
    }
    fn nearest(list: &[Stone], path: &str) -> Option<(usize, usize)> {
        list.iter().enumerate().filter_map(|(i, s)| Some((near(s, path)?, i))).max()
    }
    /// Lo que se ha quitado de una de estas, o de lo que tienen dentro.
    fn from(list: &mut Vec<Stone>, path: &str, bytes: u64) -> Option<u64> {
        let at = nearest(list, path)?.1;
        let s = &mut list[at];
        let gone = if winpath::eq(&s.path, path) { s.bytes } else { from(&mut s.inside, path, bytes).unwrap_or(bytes).min(s.bytes) };
        s.bytes -= gone;
        list.retain(|s| s.bytes > 0);
        Some(gone)
    }
    match &cut.of {
        Of::Path(path) => {
            let at = strata.iter().enumerate().filter_map(|(i, s)| Some((nearest(&s.stones, path)?.0, i))).max().map(|(_, i)| i);
            if let Some(s) = at.map(|i| &mut strata[i]) {
                s.bytes = s.bytes.saturating_sub(from(&mut s.stones, path, cut.bytes).unwrap_or(0));
                return;
            }
            // No se ve: está entre lo pequeño, y casi seguro de lo que guardan los programas.
            if let Some(s) = strata.iter_mut().find(|s| s.layer == Layer::Data) {
                let small = s.bytes.saturating_sub(s.stones.iter().map(|x| x.bytes).sum());
                s.bytes -= cut.bytes.min(small);
            }
        }
        Of::What(what) => {
            for s in strata {
                if let Some(x) = s.stones.iter_mut().find(|x| x.what == *what) {
                    let gone = cut.bytes.min(x.bytes);
                    x.bytes -= gone;
                    x.inside.clear();
                    s.bytes = s.bytes.saturating_sub(gone);
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
