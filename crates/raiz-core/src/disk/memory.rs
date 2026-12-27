//! Cómo estaba cada disco otros días que se midió: para decir qué ha crecido y para enseñar algo mientras
//! se vuelve a medir.
//!
//! De cada día se guarda la última medida. Se compara con la de hace una semana; si no la hay, con la más
//! vieja, que tiene que ser de un día antes por lo menos. Ante la duda, una cosa NO ha crecido.
//!
//! Lleva nombres de carpetas de la cuenta de cada uno: solo se guarda donde llegan los administradores.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io;
use std::sync::Mutex;

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use super::{Ground, Layer, Part, Past, Stone, What};
use crate::model::Drive;
use crate::platform::Platform;
use crate::{history, news, quarantine, winpath};

pub(crate) const FILE: &str = "disks.json";
/// Se sube cuando algo pasa a contarse de otra forma: lo de antes ya no se puede comparar.
const RULES: u32 = 2;
/// Hasta dónde se recuerda: cada cosa y lo mayor que tiene dentro.
const DEEP: usize = 2;
/// De cada lista, como mucho las mayores. Una que llega a tantas está recortada: lo que falta en ella no se sabe.
const MOST: usize = 500;

/// Lo que no llega a esto no es como para contarlo: medio giga, o una milésima del disco.
pub(crate) fn enough(total: u64) -> u64 {
    (500 << 20).max(total / 1000)
}

static LOCK: Mutex<()> = Mutex::new(());

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Memory {
    rules: u32,
    /// De más viejo a más nuevo.
    days: Vec<Day>,
}

#[derive(Serialize, Deserialize)]
struct Day {
    when: DateTime<Utc>,
    /// El número de serie: con la misma letra puede haber otro disco.
    disk: Option<u32>,
    /// La cuenta con la que se midió: para otra, «tus cosas» son otras.
    home: String,
    ground: Ground,
}

impl Day {
    fn new(p: &Platform, ground: Ground, when: DateTime<Utc>) -> Self {
        Self { when, disk: p.sys.volume_serial(ground.drive.root.trim_end_matches('\\')), home: winpath::norm(&p.dirs.user_profile), ground }
    }

    fn is_like(&self, o: &Day) -> bool {
        let (a, b) = (&self.ground.drive, &o.ground.drive);
        a.root == b.root && self.home == o.home && self.disk == o.disk && (self.disk.is_some() || a.total == b.total)
    }
}

/// Lo que se recuerda. `None`: aquí no se puede recordar, o no se sabe si ya hay algo.
fn read(p: &Platform) -> Option<(String, Vec<Day>)> {
    let path = winpath::join(&history::dir(p).filter(|_| p.sys.is_elevated())?, FILE);
    match history::read::<Memory>(p, &path) {
        Ok(m) if m.rules == RULES => Some((path, m.days)),
        Ok(_) => Some((path, Vec::new())),
        // Es solo un recuerdo: si está dañado se empieza otra vez.
        Err(e) if e.kind() == io::ErrorKind::InvalidData => Some((path, Vec::new())),
        Err(_) => None,
    }
}

/// Cómo estaba la última vez. Lo ocupado desde entonces está por mirar.
pub(crate) fn last(p: &Platform, drive: &Drive) -> Option<(DateTime<Utc>, Ground)> {
    let now = Day::new(p, Ground::unknown(drive), Utc::now());
    let day = read(p)?.1.into_iter().rfind(|d| d.is_like(&now) && d.when <= now.when)?;
    let seen = day.ground.strata.iter().map(|s| s.bytes).sum();
    Some((day.when, Ground { drive: drive.clone(), pending: now.ground.pending.saturating_sub(seen), ..day.ground }))
}

/// Apunta en cada cosa lo que ha crecido y recuerda cómo está el disco hoy.
pub(crate) fn remember(p: &Platform, g: &mut Ground, now: DateTime<Utc>) {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Some((path, days)) = read(p) else { return };
    // Lo que no llega a una octava parte de lo que se cuenta no da un crecimiento ni por mucho error.
    let least = enough(g.drive.total) / 8;
    let today = Day::new(p, Ground { strata: g.strata.iter().map(|s| super::Stratum { stones: brief(&s.stones, DEEP, least), ..*s }).collect(), elsewhere: g.elsewhere.iter().filter(|e| e.1 >= least).cloned().collect(), ..g.clone() }, now);
    // De un reloj que iba adelantado, o de hace más de un año, no se dice nada.
    let (mut mine, mut days): (Vec<Day>, Vec<Day>) = days.into_iter().filter(|d| d.when <= now && d.when > now - Duration::days(400)).partition(|d| d.is_like(&today));
    // De lo que tiene más de una semana solo hace falta lo último.
    let week = mine.iter().rposition(|d| d.when <= now - Duration::days(7));
    mine.drain(..week.unwrap_or(0));
    if let Some(old) = mine.first().filter(|d| d.when <= now - Duration::days(1)) {
        compare(g, &old.ground, enough(g.drive.total));
        g.past = Some(Past { when: old.when, free: old.ground.drive.free });
    }
    mine.retain(|d| d.when.date_naive() != now.date_naive());
    days.append(&mut mine);
    days.push(today);
    // Si no se puede guardar, la próxima vez se compara con lo de antes.
    if quarantine::secure_store(p).is_ok()
        && let Some(data) = fit(Memory { rules: RULES, days })
    {
        let _ = p.fs.write_atomic(&path, &data);
    }
}

/// Lo que se guarda no pasa de lo que luego se puede leer: se van los días que menos falta hacen, el último
/// de ellos nunca. `None`: ni ese cabe.
fn fit(mut m: Memory) -> Option<Vec<u8>> {
    loop {
        let data = serde_json::to_vec(&m).ok()?;
        if data.len() <= history::MAX_BYTES {
            return Some(data);
        }
        let (today, days) = m.days.split_last()?;
        // Primero los de en medio de cada disco; después, los de otros; al final, con el que se compara.
        let need = |i: usize| {
            let d = &days[i];
            let middle = days[..i].iter().any(|o| o.is_like(d)) && (d.is_like(today) || days[i + 1..].iter().any(|o| o.is_like(d)));
            (!middle, d.is_like(today), d.when)
        };
        let out = (0..days.len()).min_by_key(|i| need(*i))?;
        m.days.remove(out);
    }
}

/// Sin lo pequeño ni lo que hay más adentro. Las carpetas de una cosa juntada van todas.
fn brief(list: &[Stone], deep: usize, least: u64) -> Vec<Stone> {
    let one = |s: &Stone| Stone {
        name: s.name.clone(),
        path: s.path.clone(),
        bytes: s.bytes,
        what: s.what.clone(),
        inside: match deep {
            1 => Vec::new(),
            _ if s.path.is_empty() => s.inside.iter().map(|x| Stone { inside: Vec::new(), grown: 0, ..x.clone() }).collect(),
            _ => brief(&s.inside, deep - 1, least),
        },
        grown: 0,
        twins: s.twins,
        held: s.held,
    };
    list.iter().filter(|s| s.bytes >= least).take(MOST).map(one).collect()
}

/// Lo que ocupa algo; de ello, lo que tiene otro nombre fuera; y lo que tiene aquí un nombre y cuenta fuera.
type Size = (i64, i64, i64);

fn size(s: &Stone) -> Size {
    (s.bytes as i64, s.held as i64, s.twins.saturating_sub(s.held) as i64)
}

/// Por lo que se reconoce una carpeta que ha cambiado de sitio: lo que contaba o, si todo contaba fuera, lo que
/// se veía en ella.
fn weight(s: Size) -> i64 {
    if s.0 > 0 { s.0 } else { s.2 }
}

fn add(a: Size, b: Size) -> Size {
    (a.0 + b.0, a.1 + b.1, a.2 + b.2)
}

/// Las carpetas de una cosa. Lo que queda de Windows y los puntos de restauración no tienen sitio.
fn places(s: &Stone) -> &[Stone] {
    match s.what {
        What::Windows(Part::System | Part::RestorePoints) => &[],
        _ if s.path.is_empty() => &s.inside,
        _ => std::slice::from_ref(s),
    }
}

/// Lo que va dentro de `path`, sin ella, de un índice por rutas.
fn under<'a, T>(index: &'a BTreeMap<String, T>, path: &str) -> impl Iterator<Item = (&'a String, &'a T)> + use<'a, T> {
    let prefix = format!("{path}\\");
    index.range(prefix.clone()..).take_while(move |(k, _)| k.starts_with(&prefix))
}

fn above(path: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(path.rsplit_once('\\'), |(up, _)| up.rsplit_once('\\')).map(|(up, _)| up)
}

/// El día viejo, por sitios, y lo que hace falta del nuevo.
#[derive(Default)]
struct Before {
    /// Lo de cada sitio recordado, y si de lo que tiene dentro y no está aquí no se sabe nada.
    sites: BTreeMap<String, (Size, bool)>,
    /// Los que son una cosa, o una de sus carpetas: no cuentan en la que los tiene dentro.
    own: BTreeMap<String, Size>,
    /// Alguna lista de cosas está recortada.
    cut: bool,
    /// Los sitios de las cosas de hoy.
    apart: BTreeMap<String, ()>,
    /// Los que ya no están en ningún nivel y aún no se han dado a nadie, por lo que ocupaban.
    gone: BTreeMap<(i64, String), Size>,
    /// Las carpetas que solo un día de los dos no se dejaron leer.
    closed: Vec<String>,
    enough: u64,
}

impl Before {
    /// Todo lo que había bajo una ruta. `None`: no se sabe.
    fn whole(&self, path: &str) -> Option<Size> {
        let mine = match self.sites.get(path) {
            Some(s) => s.0,
            // Si no está, era pequeño o no existía; salvo que de ahí no se guardara, o que haya una lista recortada.
            None if self.cut || above(path).find_map(|up| self.sites.get(up)).is_some_and(|s| s.1) => return None,
            None => (0, 0, 0),
        };
        Some(under(&self.own, path).fold(mine, |sum, (_, s)| add(sum, *s)))
    }

    /// Lo que ocupaba lo que hoy es `path`: sin lo que ahora va aparte dentro de ella.
    fn at(&self, path: &str) -> Option<Size> {
        if self.closed.iter().any(|c| winpath::within_norm(path, c) || winpath::within_norm(c, path)) {
            return None;
        }
        let mut sum = self.whole(path)?;
        for (inner, _) in under(&self.apart, path) {
            // Solo las de más fuera: lo suyo ya lleva lo de las demás.
            if above(inner).take_while(|up| up.len() > path.len()).any(|up| self.apart.contains_key(up)) {
                continue;
            }
            if let Some(s) = self.whole(inner) {
                sum = (sum.0 - s.0, sum.1 - s.1, sum.2 - s.2);
            }
        }
        Some(sum)
    }

    fn take(&mut self, path: &str) -> Option<Size> {
        let size = self.sites.get(path)?.0;
        self.gone.remove(&(weight(size), path.to_string()))
    }

    /// Algo grande que sale de la nada es uno que ya no está y ocupaba lo mismo: ha cambiado de nombre o de
    /// sitio. Da si lo era.
    fn renamed(&mut self, s: &Stone, before: &mut Size) -> bool {
        if before.0 != 0 || before.2 != 0 || s.bytes < self.enough {
            return false;
        }
        let (bytes, slack) = (s.bytes as i64, s.bytes as i64 / 100);
        let Some(key) = self.gone.range((bytes - slack, String::new())..(bytes + slack + 1, String::new())).next().map(|(k, _)| k.clone()) else { return false };
        *before = self.gone.remove(&key).unwrap_or_default();
        true
    }

    /// Lo de dentro, cada uno por su ruta. `moved`: lo que lo tiene dentro venía de otro sitio, y de lo que no
    /// se encuentre por su ruta no se dice nada.
    fn inside(&mut self, list: &mut [Stone], moved: bool) {
        for s in list {
            let mut before = self.at(&winpath::norm(&s.path)).filter(|b| !moved || b.0 != 0);
            let renamed = before.as_mut().is_some_and(|b| self.renamed(s, b));
            if let Some(b) = before {
                grow(s, b, self.enough);
            }
            self.inside(&mut s.inside, moved || renamed);
        }
    }
}

/// Lo crecido es lo menor entre lo que cuenta, lo que es solo suyo y todo lo que se ve en ella: así no «crece»
/// quien recibe un nombre, ni quien pasa a contar lo que ya tenía.
fn grow(s: &mut Stone, before: Size, enough: u64) {
    let now = size(s);
    let more = now.0 - before.0.max(0) - (now.1 - before.1).max(before.2 - now.2).max(0);
    s.grown = u64::try_from(more).ok().filter(|n| *n >= enough).unwrap_or(0);
}

fn every(list: &[Stone], out: &mut HashSet<String>) {
    for s in list {
        out.insert(winpath::norm(&s.path));
        every(&s.inside, out);
    }
}

/// Apunta en cada cosa lo que ocupa más que antes, si llega a `enough`. Se compara por sitios: lo mismo puede
/// estar repartido de otra manera. Ante la duda, no ha crecido.
fn compare(g: &mut Ground, old: &Ground, enough: u64) {
    let mut b = Before { enough, ..Before::default() };
    let shut = |g: &Ground| g.closed.iter().map(|c| winpath::norm(c)).collect::<BTreeSet<_>>();
    b.closed = shut(g).symmetric_difference(&shut(old)).cloned().collect();
    // Con lo que no se ve distinto, o sin saber de los puntos, lo que queda no es comparable.
    let points = !g.no_points && !old.no_points;
    let rest = points && b.closed.is_empty();

    // Las cosas de antes que tienen nombre propio, por su capa: lo que eran y dónde estaban.
    let mut known: HashMap<(Layer, &What), (Size, Vec<String>)> = HashMap::new();
    let mut names: HashMap<(Layer, String), &What> = HashMap::new();
    for stratum in &old.strata {
        b.cut |= stratum.stones.len() >= MOST;
        for s in &stratum.stones {
            let mut at = Vec::new();
            for x in places(s) {
                let path = winpath::norm(&x.path);
                // De las carpetas de una cosa juntada no se guarda lo de dentro.
                let blind = s.path.is_empty() || x.inside.len() >= MOST;
                for c in &x.inside {
                    b.sites.insert(winpath::norm(&c.path), (size(c), true));
                }
                b.sites.insert(path.clone(), (size(x), blind));
                b.own.insert(path.clone(), size(x));
                at.push(path);
            }
            if !s.what.is_loose() {
                known.insert((stratum.layer, &s.what), (size(s), at));
                if matches!(s.what, What::Program(_)) {
                    names.insert((stratum.layer, news::name_key(&s.name)), &s.what);
                }
            }
        }
    }

    // Lo que contaba en otra carpeta: ahí no había nada propio, pero tampoco es nuevo.
    for (path, twins) in &old.elsewhere {
        let path = winpath::norm(path);
        if b.whole(&path).is_some() {
            b.sites.entry(path).or_insert(((0, 0, *twins as i64), false));
        }
    }

    let (mut there, mut ids) = (HashSet::new(), HashSet::new());
    for s in g.strata.iter().flat_map(|s| &s.stones) {
        ids.insert(s.what.clone());
        for x in places(s) {
            b.apart.insert(winpath::norm(&x.path), ());
            there.insert(winpath::norm(&x.path));
            every(&x.inside, &mut there);
        }
    }
    b.gone = b.sites.iter().filter(|(path, s)| !there.contains(*path) && weight(s.0) > 0).map(|(path, s)| ((weight(s.0), path.clone()), s.0)).collect();

    let mut found: Vec<(Option<Size>, bool)> = Vec::new();
    for stratum in &g.strata {
        for s in &stratum.stones {
            let mine: Vec<String> = places(s).iter().map(|x| winpath::norm(&x.path)).collect();
            // El mismo programa; si al actualizarse cambió de id, el que se llama igual.
            let same = known.get(&(stratum.layer, &s.what)).or_else(|| {
                let was = *names.get(&(stratum.layer, news::name_key(&s.name))).filter(|_| matches!(s.what, What::Program(_)))?;
                known.get(&(stratum.layer, was)).filter(|_| !ids.contains(was))
            });
            found.push(match s.what {
                What::Windows(Part::System) => (rest.then(|| same.map_or((0, 0, 0), |o| o.0)), false),
                What::Windows(Part::RestorePoints) => (points.then(|| same.map_or((0, 0, 0), |o| o.0)), false),
                _ => {
                    let mut before = mine.iter().try_fold((0, 0, 0), |sum, path| Some(add(sum, b.at(path)?)));
                    let mut moved = false;
                    if let Some(before) = &mut before {
                        // Lo que se ha mudado. Lo que iba dentro de donde está ahora ya está contado.
                        for was in same.into_iter().flat_map(|o| &o.1).filter(|was| !mine.iter().any(|m| winpath::within_norm(was, m))) {
                            if let Some(size) = b.take(was) {
                                *before = add(*before, size);
                                moved = true;
                            }
                        }
                    }
                    (before, moved)
                }
            });
        }
    }
    // Los cambios de nombre, cuando cada mudanza ya tiene lo suyo.
    let mut found = found.into_iter();
    for s in g.strata.iter_mut().flat_map(|s| &mut s.stones) {
        let (mut before, mut moved) = found.next().unwrap_or_default();
        if let Some(before) = &mut before {
            moved |= !places(s).is_empty() && b.renamed(s, before);
            grow(s, *before, enough);
        }
        if !matches!(s.what, What::Windows(Part::System | Part::RestorePoints)) {
            b.inside(&mut s.inside, moved);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{GB, Pc, pc};
    use super::super::{Place, Stratum};
    use super::*;
    use crate::engine::Engine;
    use crate::mem::NullSystem;
    use crate::platform::FileSystem;

    /// `C:` con 500 GB: medio giga ya es como para contarlo.
    fn ground(strata: Vec<(Layer, Vec<Stone>)>) -> Ground {
        let strata: Vec<Stratum> = strata.into_iter().map(|(layer, stones)| Stratum { layer, bytes: stones.iter().map(|s| s.bytes).sum(), stones }).collect();
        let used: u64 = strata.iter().map(|s| s.bytes).sum();
        let drive = Drive { root: r"C:\".into(), label: String::new(), total: 500 * GB, free: (500 * GB).saturating_sub(used) };
        Ground { strata, windows: true, pending: 0, ..Ground::unknown(&drive) }
    }

    fn thing(what: What, path: &str, gb: u64, inside: Vec<Stone>) -> Stone {
        Stone { name: winpath::file_name(path), path: path.into(), bytes: gb * GB, what, inside, grown: 0, twins: 0, held: 0 }
    }

    fn folder(path: &str, gb: u64) -> Stone {
        thing(What::Folder, path, gb, Vec::new())
    }

    fn program(id: &str, name: &str, path: &str, gb: u64) -> Stone {
        Stone { name: name.into(), ..thing(What::Program(id.into()), path, gb, Vec::new()) }
    }

    fn p() -> Platform {
        pc().engine().p
    }

    fn day(n: i64) -> DateTime<Utc> {
        "2026-12-01T10:00:00Z".parse::<DateTime<Utc>>().unwrap() + Duration::days(n)
    }

    /// Lo que ha crecido, en gigas.
    fn grown(list: &[Stone]) -> Vec<(&str, u64)> {
        list.iter().filter(|s| s.grown > 0).map(|s| (s.name.as_str(), s.grown / GB)).collect()
    }

    /// Mide el primer día con lo de antes y el décimo con lo de ahora.
    fn after(before: Vec<(Layer, Vec<Stone>)>, now: Vec<(Layer, Vec<Stone>)>) -> Ground {
        let p = p();
        remember(&p, &mut ground(before), day(0));
        let mut g = ground(now);
        remember(&p, &mut g, day(10));
        assert_eq!(g.past.unwrap().when, day(0));
        g
    }

    /// Medio giga; en los discos grandes, una milésima.
    #[test]
    fn desde_cuanto_se_cuenta() {
        assert_eq!((enough(100 * GB), enough(4000 * GB)), (500 << 20, 4 * GB));
    }

    /// Mientras se mide se enseña lo último, sin lo que solo dice un reloj adelantado y sin más detalle del que
    /// se compara.
    #[test]
    fn mientras_se_mide_lo_ultimo() {
        let p = p();
        let at = |ago: i64, gb| remember(&p, &mut ground(vec![(Layer::Other, vec![thing(What::Folder, r"C:\x", gb, vec![thing(What::Folder, r"C:\x\y", gb, vec![folder(r"C:\x\y\z", gb)])])])]), Utc::now() - Duration::days(ago));
        at(5, 10);
        at(2, 20);
        at(-3, 30);
        let (when, g) = last(&p, &ground(Vec::new()).drive).unwrap();
        let x = &g.strata[0].stones[0];
        assert_eq!(((Utc::now() - when).num_days(), x.bytes, x.inside[0].bytes, x.inside[0].inside.len()), (2, 20 * GB, 20 * GB, 0));
    }

    /// Con qué día se compara cada vez.
    #[test]
    fn se_compara_con_hace_una_semana() {
        let p = p();
        let mut seen = Vec::new();
        for (n, hours) in [(0, 0), (0, 5), (1, 0), (2, 0), (5, 0), (7, 0), (8, 0), (12, 0), (13, 0), (40, 0), (41, 0)] {
            // Cada vez, un giga más: así se sabe con cuál se compara.
            let mut g = ground(vec![(Layer::Other, vec![folder(r"C:\x", 10 + seen.len() as u64)])]);
            remember(&p, &mut g, day(n) + Duration::hours(hours));
            seen.push(g.past.map(|past| ((past.when - day(0)).num_hours(), g.strata[0].stones[0].grown / GB, (past.free - g.drive.free) / GB)));
        }
        // La primera vez no hay con qué, ni a las pocas horas. De cada día vale lo último. Hasta que no hay una
        // de hace una semana, la más vieja.
        let first = |grown| Some((5, grown, grown));
        assert_eq!(seen, [None, None, None, first(2), first(3), first(4), Some((24, 4, 4)), Some((5 * 24, 3, 3)), Some((5 * 24, 4, 4)), Some((13 * 24, 1, 1)), Some((13 * 24, 2, 2))]);
        // Lo que ya no sirve para comparar no se guarda.
        assert_eq!(read(&p).unwrap().1.iter().map(|d| (d.when - day(0)).num_days()).collect::<Vec<_>>(), [13, 40, 41]);
    }

    #[test]
    fn cada_cosa_se_compara_consigo_misma() {
        let place = |x: Place, dir: &str, gb| thing(What::Place(x), &format!(r"C:\Users\Ana\{dir}"), gb, Vec::new());
        let g = after(
            vec![
                (Layer::Yours, vec![place(Place::Videos, "Videos", 60), place(Place::Downloads, "Downloads", 20)]),
                (Layer::Programs, vec![program("reg:Uno 1.2", "Uno 1.2", r"C:\Program Files\Uno 1.2", 3), program("reg:Dos", "Dos", r"C:\Program Files\Dos", 5)]),
                (Layer::Data, vec![program("reg:Uno 1.2", "Uno 1.2", r"C:\Users\Ana\AppData\Local\Uno", 1)]),
                (Layer::Windows, vec![thing(What::Windows(Part::System), r"C:\Windows", 40, Vec::new())]),
            ],
            vec![
                // El de vídeos ha cambiado de sitio y ha crecido; el de descargas ha menguado.
                (Layer::Yours, vec![thing(What::Place(Place::Videos), r"C:\Cine", 69, Vec::new()), place(Place::Downloads, "Downloads", 5)]),
                // «Uno» se ha actualizado: otro id, otro nombre y otra carpeta. «Tres» es nuevo.
                (Layer::Programs, vec![program("reg:Uno 1.3", "Uno 1.3", r"C:\Program Files\Uno 1.3", 4), program("reg:Dos", "Dos", r"C:\Program Files\Dos", 5)]),
                (Layer::Games, vec![program("reg:Tres", "Tres", r"C:\Juegos\Tres", 24)]),
                (Layer::Data, vec![program("reg:Uno 1.3", "Uno 1.3", r"C:\Users\Ana\AppData\Local\Uno", 8)]),
                (Layer::Windows, vec![thing(What::Windows(Part::System), r"C:\Windows", 45, Vec::new()), thing(What::Windows(Part::Hibernation), r"C:\hiberfil.sys", 12, Vec::new())]),
            ],
        );
        let by = |l: Layer| grown(&g.strata.iter().find(|s| s.layer == l).unwrap().stones);
        assert_eq!((by(Layer::Yours), by(Layer::Programs), by(Layer::Games)), (vec![("Cine", 9)], vec![("Uno 1.3", 1)], vec![("Tres", 24)]));
        assert_eq!((by(Layer::Data), by(Layer::Windows)), (vec![("Uno 1.3", 7)], vec![("Windows", 5), ("hiberfil.sys", 12)]));
        // De más a menos, sea lo que sea.
        assert_eq!(g.grown().iter().map(|(_, s)| s.grown / GB).collect::<Vec<_>>(), [24, 12, 9, 7, 5, 1]);
        // 129 GB ocupados entonces.
        assert_eq!(g.past.unwrap().free, 371 * GB);
    }

    /// Un programa sale en varias capas. Si solo queda lo que guardaba, no se compara con lo que ocupaba él; tampoco
    /// si ahora es otra versión.
    #[test]
    fn cada_capa_se_compara_consigo_misma() {
        for id in ["reg:Voz 1", "reg:Voz 2"] {
            let voz = |id: &str, dir, gb| vec![program(id, "Voz", dir, gb)];
            let g = after(vec![(Layer::Programs, voz("reg:Voz 1", r"C:\Voz", 10)), (Layer::Data, voz("reg:Voz 1", r"C:\VozDatos", 5))], vec![(Layer::Data, voz(id, r"C:\VozDatos", 8))]);
            assert_eq!(grown(&g.strata[0].stones), [("Voz", 3)], "{id}");
        }
    }

    /// Ante la duda, no ha crecido.
    #[test]
    fn lo_que_solo_cambia_de_nombre_o_de_dueno_no_ha_crecido() {
        let two = |what: What, name: &str| Stone { name: name.into(), path: String::new(), ..thing(what, "", 7, vec![folder(r"C:\Users\Ana\AppData\Roaming\Voz", 4), folder(r"C:\ProgramData\Voz", 3)]) };
        let before = vec![(Layer::Data, vec![two(What::Program("reg:Voz".into()), "Voz"), folder(r"C:\ProgramData\Solo", 6)]), (Layer::Other, vec![folder(r"C:\Fotos", 40), folder(r"C:\Vieja", 9)])];
        // «Voz» ya no está y ha dejado sus dos carpetas; «Solo» ahora se sabe de quién es; «Fotos» se llama de otra
        // manera, y eso solo vale por una de las dos que ocupan lo mismo.
        let now = vec![
            (Layer::Data, vec![folder(r"C:\Users\Ana\AppData\Roaming\Voz", 4), folder(r"c:\programdata\voz", 5), program("reg:Solo", "Solo", r"C:\ProgramData\Solo", 6)]),
            (Layer::Other, vec![folder(r"C:\Fotos viejas", 40), folder(r"C:\Nueva", 20), folder(r"C:\Igual", 40)]),
        ];
        let g = after(before.clone(), now);
        assert_eq!((grown(&g.strata[0].stones), grown(&g.strata[1].stones)), (vec![("voz", 2)], vec![("Nueva", 20), ("Igual", 40)]));
        // Y al revés: dos carpetas que ahora son de un programa.
        let g = after(vec![(Layer::Data, vec![folder(r"C:\Users\Ana\AppData\Roaming\Voz", 4), folder(r"C:\ProgramData\Voz", 3)])], before);
        assert_eq!((grown(&g.strata[0].stones), grown(&g.strata[1].stones)), (vec![("Solo", 6)], vec![("Fotos", 40), ("Vieja", 9)]));
    }

    /// De lo de dentro también se dice, hasta donde se recuerda. Lo pequeño no se cuenta.
    #[test]
    fn dentro_tambien_y_lo_pequeno_no() {
        let downloads = |list: Vec<Stone>| vec![(Layer::Yours, vec![thing(What::Place(Place::Downloads), r"C:\D", list.iter().map(|s| s.bytes / GB).sum(), list)])];
        let deep = |gb| thing(What::Folder, r"C:\D\cursos", gb, vec![folder(r"C:\D\cursos\uno", gb)]);
        let small = |mb: u64| Stone { bytes: 5 * GB + (mb << 20), ..folder(r"C:\D\casi", 0) };
        let g = after(downloads(vec![deep(3), folder(r"C:\D\igual", 2), small(0), small(0)]), downloads(vec![deep(9), folder(r"C:\D\igual", 2), small(499), thing(What::File, r"C:\D\peli.mkv", 8, Vec::new())]));
        let d = &g.strata[0].stones[0];
        assert_eq!(grown(&d.inside), [("cursos", 6), ("peli.mkv", 8)]);
        assert_eq!(d.inside[0].inside[0].grown, 0, "de ahí no se guardó nada: no se sabe");
        // En un disco de los grandes hace falta más: aquí, 4 GB.
        let big = |gb| Ground { drive: Drive { root: r"D:\".into(), label: String::new(), total: 4000 * GB, free: 3000 * GB }, ..ground(vec![(Layer::Other, vec![folder(r"D:\a", gb), folder(r"D:\b", gb * 2)])]) };
        let (p, mut g) = (p(), big(4));
        remember(&p, &mut big(1), day(0));
        remember(&p, &mut g, day(3));
        assert_eq!(grown(&g.strata[0].stones), [("b", 6)]);
    }

    /// Solo se compara lo que se puede comparar.
    #[test]
    fn otro_disco_otra_cuenta_u_otro_reloj() {
        let sys = |serial: Option<u32>| NullSystem { serials: serial.into_iter().flat_map(|s| ["C:", "D:"].map(|d| (d.to_string(), s))).collect(), ..Default::default() };
        let with = |p: &Platform, serial, home: &str| {
            let mut p = Platform { sys: std::sync::Arc::new(sys(serial)), ..p.clone() };
            p.dirs.user_profile = home.into();
            p
        };
        let base = p();
        let look_at = |p: &Platform, root: &str, n: i64, total: u64| {
            let mut g = ground(vec![(Layer::Other, vec![folder(&format!("{root}x"), 10)])]);
            (g.drive.root, g.drive.total) = (root.into(), total * GB);
            remember(p, &mut g, day(n));
            g.past.map(|x| (x.when - day(0)).num_days())
        };
        let look = |p: &Platform, n, total| look_at(p, r"C:\", n, total);
        let (ana, luis) = (r"C:\Users\Ana", r"C:\Users\Luis");
        let a = with(&base, Some(7), ana);
        assert_eq!((look(&a, 0, 500), look(&a, 2, 500)), (None, Some(0)));
        // El mismo disco con la partición más grande, y la cuenta escrita de otra forma.
        assert_eq!(look(&with(&base, Some(7), r"c:\users\ana\"), 3, 900), Some(0));
        assert_eq!((look(&with(&base, Some(8), ana), 3, 500), look(&with(&base, Some(7), luis), 3, 500)), (None, None));
        // Lo de los demás sigue ahí.
        assert_eq!((look(&with(&base, Some(8), ana), 5, 500), look(&with(&base, Some(7), luis), 5, 500), look(&a, 5, 900)), (Some(3), Some(3), Some(0)));
        // El mismo con otra letra: sus carpetas se llaman de otra manera.
        assert_eq!((look_at(&a, r"D:\", 5, 900), look_at(&a, r"D:\", 6, 900)), (None, Some(5)));
        // Sin número de serie, el que mide lo mismo.
        let none = with(&base, None, ana);
        assert_eq!((look(&none, 5, 500), look(&none, 7, 500), look(&none, 7, 501)), (None, Some(5), None));
        // Un reloj que iba un año adelantado.
        look(&a, 370, 900);
        assert_eq!((look(&a, 14, 900), look(&a, 15, 900)), (Some(5), Some(5)));
        assert!(read(&a).unwrap().1.iter().all(|d| d.when <= day(15)));
        // Lo de hace más de un año ya no dice nada.
        let later = |n| {
            let p = with(&super::tests::p(), Some(7), ana);
            look(&p, 0, 500);
            look(&p, n, 500)
        };
        assert_eq!((later(399), later(400)), (Some(0), None));
    }

    #[test]
    fn si_no_se_puede_guardar_no_pasa_nada() {
        let p = p();
        let path = r"C:\ProgramData\Raiz\disks.json";
        let look = |n: i64| {
            let mut g = ground(vec![(Layer::Other, vec![folder(r"C:\x", 10)])]);
            remember(&p, &mut g, day(n));
            g.past.is_some()
        };
        look(0);
        // Sin permisos de administrador, la carpeta que se hiciera no sería de fiar.
        let plain = Platform { sys: std::sync::Arc::new(NullSystem { plain: true, ..Default::default() }), ..self::p() };
        remember(&plain, &mut ground(Vec::new()), day(0));
        assert!(!plain.fs.exists(path));
        // Está, pero no se deja leer: ni se compara ni se escribe encima.
        let shut = pc();
        shut.fs.add_remote(path, 1, std::time::SystemTime::now());
        let shut = shut.engine().p;
        let mut g = ground(Vec::new());
        remember(&shut, &mut g, day(3));
        assert!(g.past.is_none() && shut.fs.read_file(path, 1 << 20).is_none(), "se escribió encima");
        // Medido con otras reglas, tampoco se compara.
        let other = serde_json::to_vec(&Memory { rules: RULES + 1, days: read(&p).unwrap().1 }).unwrap();
        for bad in [&b"{"[..], b"[]", br#"{"rules":0,"days":[]}"#, b"", &other] {
            p.fs.write_file(path, bad).unwrap();
            assert!(!look(3) && look(5), "{}", String::from_utf8_lossy(bad));
        }
    }

    /// De principio a fin, con el disco entero.
    #[test]
    fn al_volver_a_medir() {
        let mut pc = pc();
        let first = pc.ground(0);
        assert!(first.past.is_none());
        let e = pc.engine();
        let age = |e: &Engine, days: i64| {
            let (path, mut all) = read(&e.p).unwrap();
            all.iter_mut().for_each(|d| d.when -= Duration::days(days));
            e.p.fs.write_file(&path, &serde_json::to_vec(&Memory { rules: RULES, days: all }).unwrap()).unwrap();
        };
        age(&e, 9);
        pc.put(r"C:\Users\Ana\Videos\boda.mp4", 30).put(r"C:\Users\Ana\Downloads\copia.zip", 6);
        pc.drives[0].free -= 36 * GB;
        // Mientras se mide se enseña lo de entonces, con lo que hay libre ahora.
        let (when, old) = pc.engine().last_ground(&pc.drives[0]).unwrap();
        assert_eq!(((Utc::now() - when).num_days(), old.drive.free, old.pending, old.strata.len()), (9, 64 * GB, 36 * GB, first.strata.len()));
        let g = pc.ground(0);
        let yours = &g.strata[0].stones;
        assert_eq!((grown(yours), g.past.unwrap().free), (vec![("Videos", 30), ("Downloads", 6)], 100 * GB));
        assert!(g.strata[1..].iter().all(|s| grown(&s.stones).is_empty()), "{g:?}");
        assert_eq!(grown(&yours.iter().find(|s| s.name == "Downloads").unwrap().inside), [("copia.zip", 6)]);
        // El otro disco no se ha medido nunca.
        assert!(pc.engine().last_ground(&pc.drives[1]).is_none());
    }

    fn other(list: Vec<Stone>) -> Vec<(Layer, Vec<Stone>)> {
        vec![(Layer::Other, list)]
    }

    /// Una carpeta con sus subcarpetas: ocupa lo que ellas.
    fn holds(path: &str, inside: Vec<Stone>) -> Stone {
        thing(What::Folder, path, inside.iter().map(|s| s.bytes / GB).sum(), inside)
    }

    /// Todo lo que se dice que ha crecido, a cualquier hondura.
    fn said(g: &Ground) -> Vec<(String, u64)> {
        fn walk(list: &[Stone], out: &mut Vec<(String, u64)>) {
            for s in list {
                if s.grown > 0 {
                    out.push((s.path.clone(), s.grown / GB));
                }
                walk(&s.inside, out);
            }
        }
        let mut out = Vec::new();
        g.strata.iter().for_each(|s| walk(&s.stones, &mut out));
        out
    }

    /// Mide `old`, lo deja como de hace nueve días y mide `new` con ese recuerdo.
    fn later(old: &Pc, new: &Pc) -> Ground {
        old.ground(0);
        let (path, mut days) = read(&old.engine().p).unwrap();
        days.iter_mut().for_each(|d| d.when -= Duration::days(9));
        let fs = new.engine().p.fs;
        fs.create_dir_all(&winpath::parent(&path).unwrap()).unwrap();
        fs.write_file(&path, &serde_json::to_vec(&Memory { rules: RULES, days }).unwrap()).unwrap();
        let g = new.ground(0);
        assert!(g.past.is_some());
        g
    }

    /// Lo que un programa que aparece o desaparece reparte de otra manera no ha crecido.
    #[test]
    fn un_programa_que_entra_o_sale_de_la_lista_no_hace_crecer_nada() {
        let marea = || program("reg:Marea", "Marea", r"C:\Juegos\Marea", 40);
        let apart = |rest: u64| vec![(Layer::Games, vec![marea()]), (Layer::Other, vec![holds(r"C:\Juegos", vec![folder(r"C:\Juegos\otro", rest)])])];
        let together = |rest: u64| other(vec![holds(r"C:\Juegos", vec![folder(r"C:\Juegos\Marea", 40), folder(r"C:\Juegos\otro", rest)])]);
        assert_eq!(said(&after(together(5), apart(5))), []);
        assert_eq!(said(&after(apart(5), together(5))), []);
        // Y lo que de verdad crece a la vez se dice justo.
        let juegos = |gb| vec![(r"C:\Juegos".to_string(), gb), (r"C:\Juegos\otro".to_string(), gb)];
        assert_eq!(said(&after(together(5), apart(12))), juegos(7));
        assert_eq!(said(&after(apart(5), together(12))), juegos(7));
    }

    #[test]
    fn al_ganar_una_segunda_carpeta_lo_de_dentro_no_crece() {
        let voz = |gb: u64| thing(What::Program("reg:Voz".into()), r"C:\L\Voz", 6 + gb, vec![folder(r"C:\L\Voz\cache", 3), folder(r"C:\L\Voz\modelos", 3 + gb)]);
        let two = |gb: u64| Stone { name: "Voz".into(), path: String::new(), ..thing(What::Program("reg:Voz".into()), "", 6 + gb, vec![holds(r"C:\L\Voz", vec![folder(r"C:\L\Voz\cache", 3), folder(r"C:\L\Voz\modelos", 3 + gb)]), folder(r"C:\R\Voz", 0)]) };
        let data = |s| vec![(Layer::Data, vec![s])];
        assert_eq!(said(&after(data(voz(0)), data(two(0)))), []);
        assert_eq!(said(&after(data(two(0)), data(voz(0)))), []);
    }

    /// Un programa que se actualiza en otra carpeta, o los vídeos llevados a otro sitio, crecen solo lo que
    /// crecen; si la carpeta de antes sigue ahí, lo nuevo es otra copia.
    #[test]
    fn lo_que_se_muda_no_crece_entero() {
        let uno = |id: &str, dir: &str, gb| program(id, id.trim_start_matches("reg:"), dir, gb);
        let programs = |list| vec![(Layer::Programs, list)];
        let moved = holds(r"C:\Uno2", vec![folder(r"C:\Uno2\datos", 14)]);
        let moved = Stone { what: What::Program("reg:Uno 2".into()), name: "Uno 2".into(), ..moved };
        let g = after(programs(vec![uno("reg:Uno 1", r"C:\Uno1", 10)]), programs(vec![moved]));
        assert_eq!(said(&g), [(r"C:\Uno2".to_string(), 4)], "de lo de dentro no se sabe");
        let mut now = programs(vec![uno("reg:Uno 2", r"C:\Uno2", 14)]);
        now.push((Layer::Other, vec![folder(r"C:\Uno1", 10)]));
        assert_eq!(said(&after(programs(vec![uno("reg:Uno 1", r"C:\Uno1", 10)]), now)), [(r"C:\Uno2".to_string(), 14)]);
    }

    /// Lo que no se dejó leer un solo día no dice nada, ni lo que lo tiene, ni el resto de Windows.
    #[test]
    fn lo_que_un_dia_no_se_dejo_leer() {
        let pc_with = |closed: &[&str], gb| {
            let mut pc = Pc::new();
            pc.points(Some(0)).put(r"C:\datos\viejo\a.bin", 40).put(r"C:\Users\Ana\Videos\serie\b.bin", 30).put(r"C:\otra\c.bin", gb);
            *pc.fs.unknown.lock().unwrap() = closed.iter().map(|c| c.to_string()).collect();
            pc
        };
        let closed = [r"C:\datos", r"C:\Users\Ana\Videos\serie"];
        let grew = vec![(r"C:\otra".to_string(), 5), (r"C:\otra\c.bin".to_string(), 5)];
        let mut now = pc_with(&[], 10);
        now.drives[0].free -= 100 * GB;
        assert_eq!(said(&later(&pc_with(&closed, 5), &now)), grew);
        let g = later(&pc_with(&[], 5), &pc_with(&closed, 10));
        assert_eq!((said(&g), g.unseen), (grew, 2));
        // Si falla los dos días se compara como siempre, también el resto.
        let mut now = pc_with(&closed, 5);
        now.drives[0].free -= 7 * GB;
        // (Menos lo poco que ocupa el propio recuerdo.)
        let g = later(&pc_with(&closed, 5), &now);
        assert_eq!(g.grown().iter().map(|(_, s)| (s.what.clone(), (s.grown + GB / 2) / GB)).collect::<Vec<_>>(), [(What::Windows(Part::System), 7)]);
    }

    #[test]
    fn sin_saber_de_los_puntos_de_restauracion_no_se_compara_lo_que_queda() {
        let day = |points: Option<u64>, used: u64| {
            let mut pc = Pc::new();
            pc.points(points.map(|p| p * GB)).put(r"C:\x\a.bin", 1);
            pc.drives[0].free = (500 - used) * GB;
            pc
        };
        for (old, new) in [(Some(20), None), (None, Some(20))] {
            assert_eq!(said(&later(&day(old, 100), &day(new, 100))), [], "{old:?} {new:?}");
            assert_eq!(said(&later(&day(old, 100), &day(new, 130))), [], "{old:?} {new:?}");
        }
        let g = later(&day(Some(20), 100), &day(Some(30), 110));
        assert_eq!(g.grown().iter().map(|(_, s)| (s.what.clone(), s.grown / GB)).collect::<Vec<_>>(), [(What::Windows(Part::RestorePoints), 10)]);
    }

    /// Un segundo nombre no ocupa, aunque con él cambie la carpeta en la que cuenta el archivo.
    #[test]
    fn otro_nombre_para_un_archivo_no_hace_crecer_nada() {
        let day = |names: &[&str]| {
            let pc = Pc::new();
            pc.put(names[0], 6).put(r"C:\Users\Ana\AppData\Local\pnpm\store\propio", 2);
            for name in &names[1..] {
                pc.fs.create_dir_all(&winpath::parent(name).unwrap()).unwrap();
                pc.fs.link_file(names[0], name).unwrap();
            }
            pc
        };
        let store = r"C:\Users\Ana\AppData\Local\pnpm\store\a";
        for new in [r"C:\dev\web\a", r"C:\zz\web\a"] {
            assert_eq!(said(&later(&day(&[store]), &day(&[store, new]))), [], "{new}");
            assert_eq!(said(&later(&day(&[store, new]), &day(&[store]))), [], "{new}");
        }
    }

    /// Miles de cosas sueltas se comparan en un momento.
    #[test]
    fn muchas_cosas_se_comparan_en_un_momento() {
        let list = |name: &str| other((0..20_000).map(|i| Stone { bytes: GB + (i << 24), ..folder(&format!(r"C:\{name}{i}"), 0) }).collect());
        for (a, b) in [("a", "a"), ("a", "b")] {
            let (old, mut new) = (ground(list(a)), ground(list(b)));
            let start = std::time::Instant::now();
            compare(&mut new, &old, GB / 2);
            // Mirando cada una contra todas serían minutos; con el equipo ocupado, un par de segundos.
            assert!(start.elapsed() < std::time::Duration::from_secs(10), "{:?}", start.elapsed());
        }
    }

    /// Lo guardado se puede volver a leer: cada lista se recorta, y de lo que falta en una recortada no se sabe.
    #[test]
    fn lo_guardado_cabe() {
        let p = p();
        let many = |n: u64, more: u64| {
            let inside = (0..n).map(|i| Stone { bytes: GB - (i << 10), ..folder(&format!(r"C:\v\clip{i:05}"), 0) }).chain((0..more).map(|i| folder(&format!(r"C:\v\nuevo{i}"), 3))).collect();
            let v = thing(What::Folder, r"C:\v", 450, inside);
            ground(other(vec![v, Stone { bytes: 1 << 20, ..folder(r"C:\poco", 0) }]))
        };
        remember(&p, &mut many(600, 0), day(0));
        let kept = &read(&p).unwrap().1[0].ground.strata[0].stones;
        assert_eq!((kept.len(), kept[0].inside.len()), (1, MOST));
        let mut g = many(600, 1);
        remember(&p, &mut g, day(9));
        assert_eq!(said(&g), [], "lo de dentro de una lista recortada no se sabe");
        let mut g = many(20, 1);
        remember(&p, &mut many(20, 0), day(20));
        remember(&p, &mut g, day(29));
        assert_eq!(said(&g), [(r"C:\v\nuevo0".to_string(), 3)]);
        // De las cosas también: si la lista está recortada, una que no está no es nueva.
        let loose = ground(other((0..500).map(|i| folder(&format!(r"C:\{i}"), 1)).collect()));
        let mut new = ground(other(vec![folder(r"C:\otra", 3)]));
        compare(&mut new, &loose, GB / 2);
        assert_eq!(said(&new), []);
    }

    /// Si aun así no cabe, se van días, y antes los que menos falta hacen.
    #[test]
    fn lo_que_pasa_del_tope_no_se_escribe() {
        let drive = |root: &str, n: i64, mb: usize| {
            let mut g = ground(other(vec![Stone { name: "x".repeat(mb << 20), ..folder(r"C:\x", 1) }]));
            g.drive.root = root.into();
            Day::new(&p(), g, day(n))
        };
        let left = |days: Vec<Day>| fit(Memory { rules: RULES, days }).map(|data| serde_json::from_slice::<Memory>(&data).unwrap().days.iter().map(|d| (d.ground.drive.root.clone(), (d.when - day(0)).num_days())).collect::<Vec<_>>());
        let d = |n: i64| (r"D:\".to_string(), n);
        let c = |n: i64| (r"C:\".to_string(), n);
        let days = |mb| vec![drive(r"D:\", 1, mb), drive(r"D:\", 2, mb), drive(r"C:\", 0, mb), drive(r"C:\", 3, mb), drive(r"C:\", 9, mb)];
        assert_eq!(left(days(3)), Some(vec![d(1), d(2), c(0), c(3), c(9)]));
        assert_eq!(left(days(4)), Some(vec![d(2), c(0), c(9)]));
        assert_eq!(left(days(6)), Some(vec![c(0), c(9)]));
        assert_eq!(left(days(9)), Some(vec![c(9)]));
        assert_eq!(left(days(17)), None);
    }

    struct Dice(u64);

    impl Dice {
        fn below(&mut self, n: u64) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0 % n
        }
    }

    /// Un disco inventado: archivos, algunos con otro nombre en otra carpeta, y carpetas que no se dejan leer.
    #[derive(Clone, Default, PartialEq)]
    struct Disk {
        files: BTreeMap<String, u64>,
        links: BTreeMap<String, String>,
        closed: Vec<String>,
    }

    impl Disk {
        fn pc(&self, programs: &[u64]) -> Pc {
            let mut pc = Pc::new();
            pc.points(Some(0)).drives[0].free = 400 * GB;
            for (path, gb) in &self.files {
                pc.put(path, *gb);
                pc.drives[0].free -= gb * GB;
            }
            for (to, from) in &self.links {
                if self.files.contains_key(from) {
                    pc.fs.create_dir_all(&winpath::parent(to).unwrap()).unwrap();
                    pc.fs.link_file(from, to).unwrap();
                }
            }
            *pc.fs.unknown.lock().unwrap() = self.closed.clone();
            for i in programs {
                // Con su carpeta entre las demás; sus datos, en AppData, van con él: una cosa de dos carpetas.
                pc.program(&format!("Cosa{i}"), &format!(r"C:\d{}\s{}", i / 3, i % 3), "x.exe");
            }
            pc
        }
    }

    fn any_folder(dice: &mut Dice) -> String {
        match dice.below(3) {
            0 => format!(r"C:\d{}\s{}", dice.below(3), dice.below(3)),
            1 => format!(r"C:\Users\Ana\AppData\Local\Cosa{}", dice.below(6)),
            _ => format!(r"C:\Users\Ana\AppData\Roaming\Cosa{}", dice.below(6)),
        }
    }

    /// Cientos de discos al azar: se cambie lo que se cambie en la lista, lo que se dice es verdad.
    #[test]
    fn al_azar_nunca_se_dice_de_mas() {
        for seed in 1..=400u64 {
            let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
            // Qué cambia: la lista, los nombres dobles, las carpetas que no se leen y el disco.
            let (lists, links, shut, change) = (dice.below(2) == 0, dice.below(3) == 0, dice.below(3) == 0, dice.below(3));
            let mut old = Disk::default();
            for _ in 0..dice.below(8) + 1 {
                old.files.insert(format!(r"{}\f{}.bin", any_folder(&mut dice), dice.below(2)), dice.below(20) + 1);
            }
            let twice = |disk: &mut Disk, dice: &mut Dice| {
                let from = disk.files.keys().nth(dice.below(disk.files.len() as u64) as usize).cloned().unwrap_or_default();
                disk.links.insert(format!(r"{}\otro{}.bin", any_folder(dice), dice.below(3)), from);
            };
            if links {
                twice(&mut old, &mut dice);
            }
            if shut {
                old.closed.push(any_folder(&mut dice));
            }
            let mut new = old.clone();
            if change > 0 {
                for _ in 0..dice.below(3) + 1 {
                    let there = new.files.keys().nth(dice.below(new.files.len().max(1) as u64) as usize).cloned();
                    let path = match there {
                        Some(path) if change == 1 || dice.below(2) == 0 => path,
                        _ => format!(r"{}\f{}.bin", any_folder(&mut dice), dice.below(2)),
                    };
                    if change == 2 && dice.below(2) == 0 {
                        new.files.remove(&path);
                    } else {
                        new.files.insert(path, dice.below(20) + 1);
                    }
                }
                if links && !new.files.is_empty() && dice.below(2) == 0 {
                    twice(&mut new, &mut dice);
                }
                if shut {
                    new.closed = vec![any_folder(&mut dice)];
                }
            }
            // Un segundo nombre no puede pisar un archivo.
            for disk in [&mut old, &mut new] {
                disk.links.retain(|to, _| !disk.files.contains_key(to));
            }
            let programs = |dice: &mut Dice| (0..6).filter(|_| dice.below(3) == 0).collect::<Vec<u64>>();
            let before = programs(&mut dice);
            let now = if lists { programs(&mut dice) } else { before.clone() };
            let g = later(&old.pc(&before), &new.pc(&now));
            let got = said(&g);
            let context = || format!("semilla {seed}: {:?} {:?} {:?} {before:?} -> {:?} {:?} {:?} {now:?}: {got:?}", old.files, old.links, old.closed, new.files, new.links, new.closed);
            if change == 0 {
                assert!(got.is_empty(), "{}", context());
            }
            fn fits(list: &[Stone]) -> bool {
                list.iter().all(|s| s.grown <= s.bytes && fits(&s.inside))
            }
            assert!(g.strata.iter().all(|s| fits(&s.stones)), "{}", context());
            let real: u64 = new.files.iter().map(|(path, gb)| gb.saturating_sub(old.files.get(path).copied().unwrap_or(0))).sum();
            // Lo que se deja leer de un día para otro cuenta como que no estaba.
            if old.closed == new.closed {
                assert!(g.grown().iter().map(|(_, s)| s.grown).sum::<u64>() <= real * GB, "{}", context());
            }
            // Sin cambios de lista, de nombres ni de permisos, lo que creció una carpeta que ya estaba se dice justo.
            if !lists && !links && !shut {
                for d in 0..3 {
                    let root = format!(r"C:\d{d}");
                    let sum = |disk: &Disk, programs: &[u64]| {
                        let apart = |path: &str| programs.iter().any(|i| winpath::is_within(path, &format!(r"C:\d{}\s{}", i / 3, i % 3)));
                        disk.files.iter().filter(|(path, _)| winpath::is_within(path, &root) && !apart(path)).map(|f| *f.1).sum::<u64>()
                    };
                    let (was, is) = (sum(&old, &before), sum(&new, &now));
                    if was > 0 && is > 0 {
                        assert_eq!(got.iter().find(|s| s.0 == root).map_or(0, |s| s.1), is.saturating_sub(was), "{root} {}", context());
                    }
                }
            }
        }
    }

    /// Archivos con varios nombres: el primero de cada lista lo crea y los demás son otros nombres suyos.
    fn linked(files: &[(u64, &[&str])]) -> Pc {
        let pc = Pc::new();
        for (bytes, names) in files {
            for (i, name) in names.iter().enumerate() {
                pc.fs.create_dir_all(&winpath::parent(name).unwrap()).unwrap();
                if i == 0 {
                    pc.fs.add_file(name, *bytes, std::time::SystemTime::now());
                } else {
                    pc.fs.link_file(names[0], name).unwrap();
                }
            }
        }
        pc
    }

    /// El archivo cuenta en la primera carpeta por orden alfabético. Al borrar ese nombre pasa a otra, que ya
    /// lo tenía: no ha crecido, aunque no contara nada en ella, ni aunque queden varios.
    #[test]
    fn al_borrar_el_nombre_que_contaba_nada_crece() {
        let (a, b, c) = (r"C:\a\p\x.bin", r"C:\b\p\x.bin", r"C:\c\p\x.bin");
        let own = (2 * GB, &[r"C:\b\propio.bin"][..]);
        for (old, new) in [(&[a, b][..], &[b][..]), (&[a, b, c], &[b, c]), (&[a, b, c], &[c])] {
            for extra in [None, Some(own)] {
                let day = |names: &[&str]| linked(&[Some((6 * GB, names)), extra].into_iter().flatten().collect::<Vec<_>>());
                assert_eq!(said(&later(&day(old), &day(new))), [], "{old:?} {new:?} {extra:?}");
            }
        }
        // Con tan poco suyo que no se recordaría por sí misma.
        let day = |names: &[&str]| linked(&[(6 * GB, names), (60 << 20, &[r"C:\b\poco.bin"])]);
        assert_eq!(said(&later(&day(&[a, b]), &day(&[b]))), []);
        // Lo mismo si la carpeta del nombre borrado sigue ahí, también cuando la otra cambia a la vez de nombre.
        let kept = (2 * GB, &[r"C:\a\p\propio.bin"][..]);
        for now in [b, r"C:\bb\p\x.bin"] {
            assert_eq!(said(&later(&linked(&[(6 * GB, &[a, b]), kept]), &linked(&[(6 * GB, &[now]), kept]))), [], "{now}");
        }
    }

    /// Una cosa que va aparte no está dentro de la carpeta que la tiene: un nombre en cada una son dos sitios.
    #[test]
    fn dos_nombres_entre_una_carpeta_y_lo_que_va_aparte_en_ella() {
        let (apart, rest) = (r"C:\d\uno\x.bin", r"C:\d\z\x.bin");
        let day = |names: &[&str]| {
            let pc = linked(&[(6 * GB, names), (GB, &[r"C:\d\uno\uno.exe"]), (GB, &[r"C:\d\z\propio.bin"])]);
            pc.program("Uno", r"C:\d\uno", "x.exe");
            pc
        };
        assert_eq!(said(&later(&day(&[apart, rest]), &day(&[rest]))), []);
        // Y en la carpeta que sí tiene todos sus nombres no hay nada repartido.
        let g = linked(&[(6 * GB, &[r"C:\d\a\x.bin", r"C:\d\b\x.bin"])]).ground(0);
        let d = &g.strata[0].stones[0];
        assert_eq!((d.name.as_str(), d.twins, d.inside.iter().map(|s| (s.twins / GB, s.held / GB)).collect::<Vec<_>>()), ("d", 0, vec![(6, 6)]));
        assert_eq!(g.elsewhere.iter().map(|e| (e.0.as_str(), e.1 / GB)).collect::<Vec<_>>(), [(r"C:\d\b", 6), (r"C:\d\b\x.bin", 6)]);
    }

    /// Con una lista recortada, lo que no está en ella puede estar en cualquier sitio: tampoco es nuevo dentro
    /// de una carpeta recordada.
    #[test]
    fn con_una_lista_recortada_lo_que_no_esta_no_se_sabe() {
        let games = || (Layer::Games, (0..MOST).map(|i| folder(&format!(r"C:\g{i}"), 1)).collect::<Vec<_>>());
        let rest = || (Layer::Other, vec![holds(r"C:\j", vec![folder(r"C:\j\resto", 2)])]);
        let mut new = ground(vec![games(), (Layer::Programs, vec![program("reg:Cola", "Cola", r"C:\j\cola", 3)]), rest()]);
        compare(&mut new, &ground(vec![games(), rest()]), GB / 2);
        assert_eq!(said(&new), []);
    }
}
