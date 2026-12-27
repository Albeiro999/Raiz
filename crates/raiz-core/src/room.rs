//! Hacer sitio: qué quitar de un disco para tener libres los gigas que hacen falta, de lo que menos duele a lo que más.
//!
//! Solo propone, y con lo que ya se sabe: el mapa del disco, lo que ha encontrado Limpieza y lo guardado por si acaso.
//! Lo del usuario no sale: eso lo decide él desde el mapa. No promete de más: lo que se queda guardado se cuenta aparte,
//! porque sigue ocupando hasta que se vacía, y lo que está dentro de otra cosa (una caché, en lo que guarda su programa)
//! se cuenta una vez.

use std::borrow::Cow;
use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{DateTime, Utc};

use crate::cleanup::{JunkGroup, JunkItem, JunkKind};
use crate::disk::{Ground, Layer, Part, Stone, Stratum, What};
use crate::model::{Confidence, Leftover, Program, ProgramStats, ScanReport, Target};
use crate::quarantine::drive;
use crate::{engine, startup, wait, winpath};

/// Desde cuándo se dice que un programa no se usa.
pub const IDLE_DAYS: i64 = 180;
/// Por menos no merece la pena quitar un programa para hacer sitio, ni lo demás.
const LEAST: u64 = 50 << 20;
/// Lo que es menos que esto no se nota.
pub const CRUMBS: u64 = 1 << 20;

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
    /// Lo que se gana en cuanto se quite, si solo se quita esto.
    pub now: u64,
    /// Lo que se queda guardado por si acaso: se gana al vaciarlo.
    pub later: u64,
    /// Los días que lleva sin abrirse.
    pub days: Option<i64>,
    /// De hace cuántos días es lo que hay en el disco.
    pub here: Option<i64>,
    pub ticked: bool,
}

/// Una piedra del mapa: su capa y cuál es de ella.
type Spot = (usize, usize);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum At {
    Stone(Spot),
    /// Entre lo pequeño, que no se ve: casi seguro de lo que guardan los programas.
    Small,
}

/// Por qué no se ofrece quitar algo que es de un programa.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// Es una pieza que usan otros.
    Shared,
    /// Es el propio Raíz.
    Raiz,
    /// En su carpeta viven otros, y se irían con él.
    Host,
    /// No tiene un desinstalador que funcione.
    NoUninstaller,
    /// Tiene dentro cosas del usuario: hay que mirarlo aparte.
    Yours,
    /// Esta carpeta, que no es la suya, tiene cosas del usuario.
    Mixed,
    /// Ocupa demasiado poco.
    Small,
}

/// Lo que ya se sabe del equipo, además del mapa.
pub struct Known<'a> {
    pub programs: &'a [Program],
    /// Lo que ha encontrado Limpieza.
    pub junk: &'a [JunkGroup],
    pub gone: &'a ScanReport,
    /// Lo que quita Raíz no se guarda.
    pub permanent: bool,
}

/// Lo que se mira en el momento.
pub struct Facts<'a> {
    pub stats: &'a HashMap<String, ProgramStats>,
    /// Lo que hay guardado en el disco que se puede vaciar: cada entrada, con lo que ocupa.
    pub kept: Vec<(String, u64)>,
    /// Lo que ocupa en el disco la papelera del usuario.
    pub bin: u64,
    /// Por qué no se podría quitar un programa junto con otros, si hay algo. Con las carpetas en las que está.
    pub snag: &'a dyn Fn(&Program, &[&str]) -> Option<Why>,
    /// Si una carpeta de fuera de la de un programa tiene cosas del usuario, que se quedan.
    pub mixed: &'a dyn Fn(&Program, &str) -> bool,
    /// Lo que se queda en la carpeta de un programa al quitarlo, si se sabe.
    pub leaves: &'a dyn Fn(&Program) -> u64,
}

impl Offer {
    /// ¿Puede marcarlo Raíz? Lo demás se ofrece, pero lo elige el usuario.
    pub fn is_easy(&self) -> bool {
        self.now > 0 && matches!(self.thing, Thing::Temp | Thing::Caches | Thing::Kept | Thing::Idle(_))
    }
}

/// ¿Trabaja sin que nadie lo abra? Un antivirus, un controlador, Java o lo de una impresora hacen falta aunque lleven meses
/// sin abrirse.
pub fn works_unseen(p: &Program) -> bool {
    const MAKERS: [&str; 11] = ["canon", "epson", "brother industries", "hp", "hewlett packard", "lexmark", "kyocera", "ricoh", "xerox", "konica minolta", "wacom"];
    const WORDS: [&str; 14] = ["driver", "drivers", "controlador", "controladores", "chipset", "firmware", "printer", "impresora", "codec", "codecs", "java", "jre", "openjdk", "runtime"];
    let from = |list: &[&str]| p.publisher.as_deref().is_some_and(|c| startup::is_from(c, list));
    !wait::is_game(p) && (from(&startup::KEEP_COMPANIES) || from(&MAKERS) || startup::words(&p.name).iter().any(|w| WORDS.contains(&w.as_str())))
}

/// ¿Lleva meses sin abrirse? De lo que usan otros, de lo que trabaja sin que lo abran y de lo que está abierto no se puede
/// decir. De lo que llegó al disco hace menos, tampoco: la fecha es de cuando estuvo instalado antes, o en otro equipo.
pub fn is_forgotten(p: &Program, s: &ProgramStats) -> bool {
    let long = |d| d >= IDLE_DAYS;
    days(s.last_used).is_some_and(long) && days(s.here_since).is_none_or(long) && !s.autostart && s.running_processes == 0 && !p.is_runtime && !works_unseen(p)
}

fn days(since: Option<DateTime<Utc>>) -> Option<i64> {
    since.map(|at| (Utc::now() - at).num_days())
}

/// De qué va un grupo de Limpieza. `None`: puede ser del usuario.
pub fn kind(g: &JunkGroup) -> Option<Thing> {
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

/// Lo que hay que limpiar del disco `root` para quitar `thing`. `windows`: es el de Windows.
pub fn junk(thing: &Thing, found: &[JunkGroup], root: &str, windows: bool) -> Vec<JunkGroup> {
    // Cada disco tiene la suya. Puede haberse llenado después de buscar, y lo que ocupa lo dice Windows aparte.
    if *thing == Thing::Bin {
        let it = JunkItem { path: winpath::join(root, "$Recycle.Bin"), is_dir: true, size: 0, modified: None };
        return vec![JunkGroup { kind: JunkKind::RecycleBin, app: None, items: vec![it], bytes: 0, selected: true, busy: None }];
    }
    let mine = found.iter().filter(|g| g.busy.is_none() && kind(g).as_ref() == Some(thing));
    mine.filter_map(|g| {
        let (items, bytes) = match g.kind {
            // De sus copias Windows solo dice cuánto ocupan, y las guarda en su disco.
            JunkKind::DeliveryCache => (Vec::new(), if windows { g.bytes } else { 0 }),
            _ => {
                let items: Vec<JunkItem> = g.items.iter().filter(|i| drive(&i.path) == drive(root)).cloned().collect();
                let bytes = items.iter().fold(0u64, |n, i| n.saturating_add(i.size));
                (items, bytes)
            }
        };
        (bytes > 0).then(|| JunkGroup { kind: g.kind, app: g.app.clone(), items, bytes, selected: true, busy: None })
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

/// Algo de lo que se ofrece: dónde está y lo que ocupa.
struct Bit {
    /// Normalizada. Vacía si solo se sabe cuánto ocupa.
    path: String,
    bytes: u64,
    /// Se queda guardado por si acaso.
    stays: bool,
    /// La piedra que es, si es de un programa o se vacía de una vez.
    spot: Option<Spot>,
}

impl Bit {
    fn new(path: &str, bytes: u64, stays: bool) -> Self {
        Self { path: winpath::norm(path), bytes, stays, spot: None }
    }
}

/// Lo que se va a ofrecer, antes de saber qué está dentro de qué.
struct Draft {
    thing: Thing,
    days: Option<i64>,
    here: Option<i64>,
    bits: Vec<Bit>,
}

impl Draft {
    fn new(thing: Thing, bits: impl IntoIterator<Item = Bit>) -> Self {
        let mut bits: Vec<Bit> = bits.into_iter().collect();
        // Lo que ya está dentro de otra cosa de la misma lista se va con ella. Una piedra, no: la de fuera no la cuenta.
        let all: HashSet<String> = bits.iter().map(|b| b.path.clone()).collect();
        let mut seen = HashSet::new();
        bits.retain(|b| b.path.is_empty() || (seen.insert(b.path.clone()) && (b.spot.is_some() || !up(&b.path).skip(1).any(|dir| all.contains(dir)))));
        Self { thing, days: None, here: None, bits }
    }

    fn sum(&self, stays: bool) -> u64 {
        self.bits.iter().filter(|b| b.stays == stays).fold(0, |n, b| n.saturating_add(b.bytes))
    }

    fn size(&self) -> u64 {
        self.sum(false).saturating_add(self.sum(true))
    }

    /// Lo que vale quitarlo: lo que ocupa por lo que lleva sin usarse.
    fn worth(&self) -> u128 {
        u128::from(self.sum(false)) * self.days.unwrap_or(0).max(1) as u128
    }
}

/// Una ruta normalizada y las carpetas en las que está, de dentro a fuera.
fn up(path: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(path), |p| p.rfind('\\').map(|i| &p[..i]))
}

fn bits(drafts: &[Draft]) -> impl Iterator<Item = (usize, &Bit)> {
    drafts.iter().enumerate().flat_map(|(d, x)| x.bits.iter().map(move |b| (d, b)))
}

fn stones(g: &Ground) -> impl Iterator<Item = (Spot, &Stone)> {
    g.strata.iter().enumerate().flat_map(|(l, s)| s.stones.iter().enumerate().map(move |(i, x)| ((l, i), x)))
}

/// Las carpetas de una piedra: ella misma o, si son varias de un mismo programa que se enseñan como una sola cosa, cada una.
fn folders(s: &Stone) -> &[Stone] {
    if s.path.is_empty() { &s.inside } else { std::slice::from_ref(s) }
}

/// Lo que distingue a una piedra de las demás de su capa, cambie lo que cambie de tamaño.
fn mark(s: &Stone) -> Cow<'_, str> {
    if s.path.is_empty() { format!("{:?}", s.what).into() } else { s.path.as_str().into() }
}

/// Un trozo del disco: con qué cosas de las que se ofrecen se va y de dónde sale en el mapa. Cuenta una vez, con la primera
/// que se lo lleve.
#[derive(Clone, Debug)]
struct Patch {
    /// En el orden en que se quitan. De cada una, si es de lo que se queda guardado.
    who: Vec<(usize, bool)>,
    /// `None`: es de Windows, que en el mapa es lo que queda.
    at: Option<At>,
    bytes: u64,
}

/// Una carpeta del mapa o de lo que se ofrece quitar entero.
struct Node<'a> {
    path: &'a str,
    bytes: u64,
    who: Option<(usize, bool)>,
    /// La piedra que es, si es del mapa.
    site: Option<Spot>,
}

/// Lo que se puede quitar de un disco, con la cuenta hecha.
#[derive(Clone, Debug)]
pub struct Room {
    /// El mapa con el que se hizo, sin lo que hay dentro de cada cosa.
    ground: Ground,
    offers: Vec<Offer>,
    patches: Vec<Patch>,
    /// De cada capa, con qué se va cada piedra, o por qué se queda.
    owners: BTreeMap<Layer, HashMap<String, Result<usize, Why>>>,
    /// Lo guardado que se vaciaría.
    kept: Vec<String>,
}

/// De cada carpeta del mapa, normalizada, qué piedra es y lo que ocupa.
type Sites = HashMap<String, (Spot, u64)>;

/// Con qué se va un trozo, y de dónde sale.
type Fate = (Vec<(usize, bool)>, Option<At>);

/// Hace la cuenta con el mapa `ground`, recién medido. No se ha marcado nada.
pub fn build(mut ground: Ground, known: &Known, facts: &Facts) -> Room {
    let sites: Sites = stones(&ground).flat_map(|(spot, x)| folders(x).iter().map(move |f| (winpath::norm(&f.path), (spot, f.bytes)))).filter(|(path, _)| !path.is_empty()).collect();
    let (drafts, whys) = drafts(&ground, known, facts);
    let patches = split(&sites, &drafts);

    // ---- Qué merece la pena. Lo que ya se va con los temporales y las cachés no es razón para quitar un programa.
    let easy: Vec<bool> = drafts.iter().map(|d| matches!(d.thing, Thing::Temp | Thing::Caches)).collect();
    let mut own = vec![0u64; drafts.len()];
    for ((who, _), bytes) in &patches {
        let cleaned = who.iter().any(|(d, _)| easy[*d]);
        who.iter().filter(|(d, _)| easy[*d] || !cleaned).for_each(|(d, _)| own[*d] = own[*d].saturating_add(*bytes));
    }
    let mut count = 0..;
    let at: Vec<Option<usize>> = drafts.iter().zip(own).map(|(d, own)| {
        let least = if matches!(d.thing, Thing::Maybe(_) | Thing::Idle(_) | Thing::Used(_)) { LEAST } else { CRUMBS };
        if own >= least { count.next() } else { None }
    }).collect();
    let patches = patches.into_iter().map(|((who, from), bytes)| Patch { who: who.into_iter().filter_map(|(d, stays)| Some((at[d]?, stays))).collect(), at: from, bytes });
    let patches: Vec<Patch> = patches.filter(|x| x.bytes > 0 && !x.who.is_empty()).collect();
    let alone = |i: usize, stays: bool| patches.iter().filter(|x| x.who.contains(&(i, stays))).fold(0u64, |n, x| n.saturating_add(x.bytes));
    let offers: Vec<Offer> = drafts.iter().zip(&at)
        .filter_map(|(d, i)| i.map(|i| Offer { thing: d.thing.clone(), now: alone(i, false), later: alone(i, true), days: d.days, here: d.here, ticked: false }))
        .collect();

    // ---- Con qué se va cada piedra
    let of_program: HashMap<&str, usize> = drafts.iter().enumerate().filter_map(|(d, x)| if let Thing::Idle(id) | Thing::Used(id) = &x.thing { Some((id.as_str(), d)) } else { None }).collect();
    let mut whole: HashMap<&str, usize> = HashMap::new();
    for (d, b) in bits(&drafts).filter(|(_, b)| b.spot.is_none()) {
        whole.entry(&b.path).or_insert(d);
    }
    let mut from: HashMap<Spot, Vec<&Patch>> = HashMap::new();
    for x in &patches {
        if let Some(At::Stone(spot)) = x.at {
            from.entry(spot).or_default().push(x);
        }
    }
    // Lo que se lleva de una piedra cada cosa.
    let takes = |spot: Spot, i: usize| from.get(&spot).into_iter().flatten().filter(|x| x.who.iter().any(|(who, _)| *who == i)).fold(0u64, |n, x| n.saturating_add(x.bytes));
    let mut owners: BTreeMap<Layer, HashMap<String, Result<usize, Why>>> = BTreeMap::new();
    for (spot, x) in stones(&ground) {
        let offer = |thing: Thing| offers.iter().position(|o| o.thing == thing).map(Ok);
        let who = match &x.what {
            // Lo que Windows guarda por ahí no es todo Windows.
            What::Windows(_) => None,
            // Puede ser que lo único que se limpia no esté en ella.
            What::Temp => offer(Thing::Temp).filter(|o| o.is_ok_and(|i| takes(spot, i) > 0)),
            What::Bin => offer(Thing::Bin),
            What::Kept => offer(Thing::Kept),
            What::Program(id) => match of_program.get(id.as_str()) {
                Some(d) if !drafts[*d].bits.iter().any(|b| b.spot == Some(spot)) => Some(Err(Why::Mixed)),
                Some(d) => Some(at[*d].ok_or(Why::Small)),
                None => whys.get(id.as_str()).map(|why| Err(*why)),
            },
            // Está dentro de algo que se quita, o es todo lo que tiene dentro lo que se quita.
            _ => up(&winpath::norm(&x.path)).filter_map(|dir| at[*whole.get(dir)?]).min().or_else(|| (0..offers.len()).find(|i| takes(spot, *i) >= x.bytes)).map(Ok),
        };
        if let Some(who) = who {
            owners.entry(ground.strata[spot.0].layer).or_default().insert(mark(x).into(), who);
        }
    }

    ground.strata.iter_mut().flat_map(|s| &mut s.stones).for_each(|x| x.inside = Vec::new());
    (ground.closed, ground.elsewhere) = (Vec::new(), Vec::new());
    Room { ground, offers, patches, owners, kept: facts.kept.iter().map(|(id, _)| id.clone()).collect() }
}

/// Lo que se puede quitar, en su orden, y por qué no se ofrecen los demás programas que salen en el mapa.
fn drafts<'a>(g: &Ground, known: &Known<'a>, facts: &Facts) -> (Vec<Draft>, HashMap<&'a str, Why>) {
    let root = &g.drive.root;
    let clean = |thing: Thing| {
        let bits = junk(&thing, known.junk, root, g.windows).into_iter().flat_map(|g| {
            let bare = g.items.is_empty().then(|| Bit::new("", g.bytes, false));
            g.items.into_iter().map(|i| Bit::new(&i.path, i.size, false)).chain(bare)
        });
        Draft::new(thing, bits)
    };
    let all = |thing: Thing, what: What, bytes: u64| {
        let spot = stones(g).find(|(_, x)| x.what == what).map(|(spot, _)| spot);
        Draft::new(thing, [Bit { spot, ..Bit::new("", bytes, false) }])
    };
    let left = |thing: Thing, items: &[&Leftover]| {
        let items = items.iter().filter(|i| takes(&thing, i, root, g.windows));
        let bits: Vec<Bit> = items.filter_map(|i| if let Target::Path { path, .. } = &i.target { Some(Bit::new(path, i.size, !known.permanent)) } else { None }).collect();
        Draft::new(thing, bits)
    };
    let kept = facts.kept.iter().fold(0u64, |n, (_, bytes)| n.saturating_add(*bytes));
    let gone: Vec<&Leftover> = known.gone.items.iter().collect();
    let mut out = vec![clean(Thing::Temp), clean(Thing::Caches), all(Thing::Kept, What::Kept, kept), all(Thing::Bin, What::Bin, facts.bin), left(Thing::Gone, &gone)];
    let mut owners: BTreeMap<String, Vec<&Leftover>> = BTreeMap::new();
    gone.iter().for_each(|i| owners.entry(owner(i)).or_default().push(i));
    let mut maybe: Vec<Draft> = owners.into_iter().map(|(who, items)| left(Thing::Maybe(who), &items)).collect();
    maybe.sort_by_key(|d| Reverse(d.size()));
    out.extend(maybe);
    out.push(left(Thing::Setups, &gone));

    // De un programa, su carpeta la quita su desinstalador. Lo que guarda fuera lo quita Raíz después, y lo guarda; lo de
    // una app de la Store lo borra Windows.
    let mut homes: HashMap<&str, Vec<(Spot, &Stone)>> = HashMap::new();
    for (spot, x) in stones(g) {
        if let What::Program(id) = &x.what {
            homes.entry(id).or_default().extend(folders(x).iter().map(|f| (spot, f)));
        }
    }
    let mut whys: HashMap<&str, Why> = HashMap::new();
    let (mut idle, mut used) = (Vec::new(), Vec::new());
    for p in known.programs {
        let Some(homes) = homes.get(p.id.as_str()) else { continue };
        let why = match homes.iter().map(|(_, f)| f.bytes).sum::<u64>() {
            _ if p.is_runtime => Some(Why::Shared),
            _ if engine::is_self(p) => Some(Why::Raiz),
            bytes if bytes < LEAST => Some(Why::Small),
            _ => (facts.snag)(p, &homes.iter().filter(|(spot, _)| g.strata[spot.0].layer != Layer::Data).map(|(_, f)| f.path.as_str()).collect::<Vec<_>>()),
        };
        if let Some(why) = why {
            whys.insert(&p.id, why);
            continue;
        }
        let mut leaves = (facts.leaves)(p);
        let bits: Vec<Bit> = homes.iter().filter_map(|&(spot, f)| {
            let data = g.strata[spot.0].layer == Layer::Data;
            // Lo que guarda fuera va después en el mapa: lo que deja en su carpeta ya se ha descontado.
            let less = leaves.min(f.bytes);
            leaves -= less;
            (!data || !(facts.mixed)(p, &f.path)).then(|| Bit { spot: Some(spot), ..Bit::new(&f.path, f.bytes - less, data && !known.permanent && !p.is_store()) })
        }).collect();
        let stats = facts.stats.get(&p.id);
        let forgotten = stats.is_some_and(|s| is_forgotten(p, s));
        let (used_at, here) = (days(stats.and_then(|s| s.last_used)), days(stats.and_then(|s| s.here_since)));
        let draft = Draft { days: used_at, here, ..Draft::new(if forgotten { Thing::Idle(p.id.clone()) } else { Thing::Used(p.id.clone()) }, bits) };
        if forgotten { idle.push(draft) } else { used.push(draft) }
    }
    idle.sort_by_key(|d| Reverse(d.worth()));
    used.sort_by_key(|d| Reverse((d.sum(false), d.sum(true))));
    out.extend(idle);
    out.extend(used);
    (out, whys)
}

/// Parte en trozos lo que se ofrece, según qué está dentro de qué, y dice lo que ocupa cada uno.
fn split(sites: &Sites, drafts: &[Draft]) -> HashMap<Fate, u64> {
    let of_programs: HashMap<&str, (usize, &Bit)> = bits(drafts).filter(|(_, b)| b.spot.is_some()).map(|(d, b)| (b.path.as_str(), (d, b))).collect();
    // Una piedra no cuenta lo que es de otra, aunque la tenga dentro. Aquí hace falta con todo.
    let mut full: HashMap<&str, u64> = sites.iter().map(|(path, (_, bytes))| (path.as_str(), *bytes)).collect();
    for (path, (_, bytes)) in sites {
        for dir in up(path).skip(1) {
            if let Some(all) = full.get_mut(dir) {
                *all = all.saturating_add(*bytes);
            }
        }
    }
    let mut nodes: Vec<Node> = sites.iter().map(|(path, (spot, _))| Node { path, bytes: full[path.as_str()], who: of_programs.get(path.as_str()).map(|(d, b)| (*d, b.stays)), site: Some(*spot) }).collect();
    nodes.extend(bits(drafts).filter(|(_, b)| b.spot.is_none() && !b.path.is_empty()).map(|(d, b)| Node { path: &b.path, bytes: b.bytes, who: Some((d, b.stays)), site: None }));
    let mut by_path: HashMap<&str, Vec<usize>> = HashMap::new();
    for (n, node) in nodes.iter().enumerate() {
        by_path.entry(node.path).or_default().push(n);
    }
    // Las que tienen dentro a una, de la más cercana a la más lejana. Si son la misma carpeta, la del mapa es la de dentro, y
    // lo que se quita antes va antes.
    let around = |n: usize| {
        let path = nodes[n].path;
        let all = up(path).flat_map(|dir| by_path.get(dir).into_iter().flatten().filter(move |o| **o > n || dir.len() < path.len()));
        all.copied().collect::<Vec<usize>>()
    };
    // De cada una, lo que no está en otra de dentro.
    let mut rest: Vec<u64> = nodes.iter().map(|n| n.bytes).collect();
    for (n, node) in nodes.iter().enumerate() {
        if let Some(o) = around(n).first() {
            rest[*o] = rest[*o].saturating_sub(node.bytes);
        }
    }
    let mut out: HashMap<Fate, u64> = HashMap::new();
    let mut add = |mut who: Vec<(usize, bool)>, at: Option<At>, bytes: u64| {
        who.sort_unstable();
        let all = out.entry((who, at)).or_default();
        *all = all.saturating_add(bytes);
    };
    for (n, rest) in rest.into_iter().enumerate() {
        let all = [vec![n], around(n)].concat();
        // De las del mapa, es de la más cercana.
        let site = all.iter().find(|o| nodes[**o].site.is_some());
        let at = Some(site.and_then(|o| nodes[*o].site).map_or(At::Small, At::Stone));
        let who = all.iter().filter(|o| nodes[**o].site.is_none()).chain(site).filter_map(|o| nodes[*o].who).collect();
        // De lo que tiene un programa en su carpeta puede quedarse algo.
        let less = of_programs.get(nodes[n].path).map_or(0, |(_, b)| sites[nodes[n].path].1.saturating_sub(b.bytes));
        add(who, at, rest.saturating_sub(less));
    }
    // Lo que se vacía de una vez, y lo que solo se sabe cuánto ocupa.
    for (d, b) in bits(drafts).filter(|(_, b)| b.path.is_empty()) {
        add(vec![(d, b.stays)], b.spot.map(At::Stone), b.bytes);
    }
    out
}

impl Room {
    /// El mapa con el que se hizo la cuenta.
    pub fn ground(&self) -> &Ground {
        &self.ground
    }

    pub fn offers(&self) -> &[Offer] {
        &self.offers
    }

    pub fn ticked(&self) -> impl Iterator<Item = &Offer> {
        self.offers.iter().filter(|o| o.ticked)
    }

    /// Lo guardado por si acaso que se vacía si se marca: lo que se guarde después no entra.
    pub fn kept(&self) -> &[String] {
        &self.kept
    }

    /// Marca o desmarca una cosa.
    pub fn flip(&mut self, i: usize) {
        if let Some(o) = self.offers.get_mut(i) {
            o.ticked = !o.ticked;
        }
    }

    /// Marca lo mismo que estaba marcado en la cuenta de antes.
    pub fn tick_like(&mut self, was: &Room) {
        let was: HashSet<&Thing> = was.ticked().map(|o| &o.thing).collect();
        self.offers.iter_mut().for_each(|o| o.ticked = was.contains(&o.thing));
    }

    /// Con qué se va una piedra del mapa, o por qué se queda. `None`: no es de nada que se conozca.
    pub fn whose(&self, layer: Layer, s: &Stone) -> Option<Result<usize, Why>> {
        self.owners.get(&layer)?.get(&*mark(s)).copied()
    }

    /// Lo que da cada cosa, en el momento y al vaciar lo que se guarda, con lo que está marcado: la suma de lo marcado es
    /// [`Room::gain`].
    pub fn shares(&self) -> Vec<(u64, u64)> {
        self.shares_if(&|o| o.ticked)
    }

    fn shares_if(&self, on: &dyn Fn(&Offer) -> bool) -> Vec<(u64, u64)> {
        let mut out = vec![(0u64, 0u64); self.offers.len()];
        for x in &self.patches {
            // Lo que se quita antes que todo lo marcado también se lo llevaría, si se marcara.
            for (i, stays) in &x.who {
                let part = if *stays { &mut out[*i].1 } else { &mut out[*i].0 };
                *part = part.saturating_add(x.bytes);
                if on(&self.offers[*i]) {
                    break;
                }
            }
        }
        out
    }

    /// Lo que se gana con lo marcado: en el momento, y al vaciar lo que se guarda.
    pub fn gain(&self) -> (u64, u64) {
        self.gain_if(&|o| o.ticked)
    }

    fn gain_if(&self, on: &dyn Fn(&Offer) -> bool) -> (u64, u64) {
        let all = self.offers.iter().zip(self.shares_if(on)).filter(|(o, _)| on(o));
        all.fold((0, 0), |(now, later), (_, s)| (u64::saturating_add(now, s.0), u64::saturating_add(later, s.1)))
    }

    /// Marca lo que hace falta para ganar `need`: primero lo que se vuelve a hacer solo, después lo guardado y al final los
    /// programas que no se usan. No marca más de lo necesario; si no se llega, todo eso. Da si llega.
    pub fn choose(&mut self, need: u64) -> bool {
        self.offers.iter_mut().for_each(|o| o.ticked = false);
        // Quitar un programa por una miga de lo que falta no lleva a ningún sitio: esos, solo si sin ellos no se llega.
        for last in [false, true] {
            for i in 0..self.offers.len() {
                if self.gain().0 >= need {
                    break;
                }
                let o = &mut self.offers[i];
                let crumb = matches!(o.thing, Thing::Idle(_)) && o.now < need / 50;
                o.ticked |= o.is_easy() && crumb == last;
            }
        }
        // Un juego enorme al final puede dejar sin falta lo de antes: se libra primero lo que más duele. Lo de paso no lo echa
        // de menos nadie.
        for i in (0..self.offers.len()).rev() {
            if self.offers[i].ticked && self.offers[i].thing != Thing::Temp {
                self.offers[i].ticked = false;
                self.offers[i].ticked = self.gain().0 < need;
            }
        }
        self.gain().0 >= need
    }

    /// Cuánto libre se puede querer: unas cuantas cifras redondas por encima de lo que hay, hasta donde se llega quitándolo
    /// todo.
    pub fn goals(&self) -> Vec<u64> {
        const GB: u64 = 1 << 30;
        const ROUND: [u64; 20] = [5, 10, 20, 30, 40, 50, 75, 100, 150, 200, 250, 300, 400, 500, 750, 1000, 1500, 2000, 3000, 4000];
        let free = self.ground.drive.free;
        let top = free.saturating_add(self.gain_if(&|_| true).0);
        // La que ya casi se tiene no sirve de nada.
        let least = free.saturating_add((free / 20).max(GB));
        ROUND.iter().map(|n| n * GB).filter(|n| (least..=top).contains(n)).take(4).collect()
    }

    /// Cómo quedará el disco sin lo marcado, para verlo antes de hacerlo.
    pub fn preview(&self) -> Ground {
        self.preview_if(&|o| o.ticked)
    }

    /// Cómo está el disco cuando ya se han quitado esas cosas.
    pub fn preview_of(&self, gone: &[Thing]) -> Ground {
        self.preview_if(&|o| gone.contains(&o.thing))
    }

    fn preview_if(&self, on: &dyn Fn(&Offer) -> bool) -> Ground {
        let mut g = self.ground.clone();
        let (now, later) = self.gain_if(on);
        let mut small = 0u64;
        for x in self.patches.iter().filter(|x| x.who.iter().any(|(i, _)| on(&self.offers[*i]))) {
            match x.at {
                Some(At::Stone((l, i))) => {
                    let s = &mut g.strata[l];
                    let gone = s.stones[i].bytes.min(x.bytes);
                    s.stones[i].bytes -= gone;
                    s.bytes = s.bytes.saturating_sub(gone);
                }
                Some(At::Small) => small = small.saturating_add(x.bytes),
                None => {}
            }
        }
        if let Some(s) = g.strata.iter_mut().find(|s| s.layer == Layer::Data) {
            s.bytes -= small.min(s.bytes.saturating_sub(s.stones.iter().map(|x| x.bytes).sum()));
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
}

/// La capa, aunque hasta ahora no tuviera nada.
fn strata(list: &mut Vec<Stratum>, layer: Layer) -> &mut Stratum {
    let at = list.iter().position(|s| s.layer >= layer).unwrap_or(list.len());
    if list.get(at).is_none_or(|s| s.layer != layer) {
        list.insert(at, Stratum { layer, bytes: 0, stones: Vec::new() });
    }
    &mut list[at]
}

#[cfg(test)]
mod tests;
