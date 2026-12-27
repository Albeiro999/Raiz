//! Cómo estaba cada disco otros días que se midió: para decir qué ha crecido y para enseñar algo mientras
//! se vuelve a medir.
//!
//! De cada día se guarda la última medida. Se compara con la de hace una semana; si no la hay, con la más
//! vieja, que tiene que ser de un día antes por lo menos. Ante la duda, una cosa NO ha crecido.
//!
//! Lleva nombres de carpetas de la cuenta de cada uno: solo se guarda donde llegan los administradores.

use std::io;
use std::sync::Mutex;

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use super::{Ground, Layer, Past, Stone, What};
use crate::model::Drive;
use crate::platform::Platform;
use crate::{history, news, quarantine, winpath};

pub(crate) const FILE: &str = "disks.json";
/// Se sube cuando algo pasa a contarse de otra forma: lo de antes ya no se puede comparar.
const RULES: u32 = 1;
/// Hasta dónde se recuerda: cada cosa y lo mayor que tiene dentro.
const DEEP: usize = 2;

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
    let today = Day::new(p, Ground { strata: g.strata.iter().map(|s| super::Stratum { stones: brief(&s.stones, DEEP), ..*s }).collect(), ..g.clone() }, now);
    // De un reloj que iba adelantado, o de hace más de un año, no se dice nada.
    let (mut mine, mut days): (Vec<Day>, Vec<Day>) = days.into_iter().filter(|d| d.when <= now && d.when > now - Duration::days(400)).partition(|d| d.is_like(&today));
    // De lo que tiene más de una semana solo hace falta lo último.
    let week = mine.iter().rposition(|d| d.when <= now - Duration::days(7));
    mine.drain(..week.unwrap_or(0));
    if let Some(old) = mine.first().filter(|d| d.when <= now - Duration::days(1)) {
        let new = g.strata.iter_mut().flat_map(|s| s.stones.iter_mut().map(|x| (s.layer, x))).collect();
        let before = old.ground.strata.iter().flat_map(|s| s.stones.iter().map(|x| (s.layer, x))).collect();
        compare(new, before, enough(g.drive.total), DEEP);
        g.past = Some(Past { when: old.when, free: old.ground.drive.free });
    }
    mine.retain(|d| d.when.date_naive() != now.date_naive());
    days.append(&mut mine);
    days.push(today);
    // Si no se puede guardar, la próxima vez se compara con lo de antes.
    if quarantine::secure_store(p).is_ok()
        && let Ok(data) = serde_json::to_vec(&Memory { rules: RULES, days })
    {
        let _ = p.fs.write_atomic(&path, &data);
    }
}

/// Sin lo que hay más adentro.
fn brief(list: &[Stone], deep: usize) -> Vec<Stone> {
    list.iter().map(|s| Stone { name: s.name.clone(), path: s.path.clone(), bytes: s.bytes, what: s.what.clone(), inside: if deep > 1 { brief(&s.inside, deep - 1) } else { Vec::new() }, grown: 0 }).collect()
}

/// Las carpetas de una cosa y lo que ocupa cada una.
fn places(s: &Stone) -> Vec<(String, u64)> {
    let all = if s.path.is_empty() { s.inside.as_slice() } else { std::slice::from_ref(s) };
    all.iter().map(|x| (winpath::norm(&x.path), x.bytes)).collect()
}

/// Apunta en cada cosa lo que ocupa más que antes, si llega a `enough`.
fn compare(new: Vec<(Layer, &mut Stone)>, mut old: Vec<(Layer, &Stone)>, enough: u64, deep: usize) {
    let grow = |s: &mut Stone, before: u64| s.grown = Some(s.bytes.saturating_sub(before)).filter(|n| *n >= enough).unwrap_or(0);
    // Primero, ella misma. Las que no tienen nombre propio son la que está en ese sitio.
    let same = |l: Layer, s: &Stone, o: &(Layer, &Stone)| o.0 == l && o.1.what == s.what && (!s.what.is_loose() || winpath::eq(&o.1.path, &s.path));
    // Después, un programa que al actualizarse ha cambiado de id.
    let updated = |l: Layer, s: &Stone, o: &(Layer, &Stone)| o.0 == l && matches!((&o.1.what, &s.what), (What::Program(_), What::Program(_))) && news::name_key(&o.1.name) == news::name_key(&s.name);
    let mut left = new;
    for way in [&same as &dyn Fn(Layer, &Stone, &(Layer, &Stone)) -> bool, &updated] {
        let mut rest = Vec::new();
        for (layer, s) in left {
            let Some(i) = old.iter().position(|o| way(layer, s, o)) else {
                rest.push((layer, s));
                continue;
            };
            let before = old.swap_remove(i).1;
            grow(s, before.bytes);
            if deep > 1 {
                compare(s.inside.iter_mut().map(|x| (layer, x)).collect(), before.inside.iter().map(|x| (layer, x)).collect(), enough, deep - 1);
            }
        }
        left = rest;
    }
    // Lo que cambió de dueño (un programa que se quitó y dejó sus carpetas) sigue en su sitio.
    let mut there: Vec<(String, u64)> = old.into_iter().flat_map(|o| places(o.1)).collect();
    left.retain_mut(|(_, s)| {
        let mine = places(s);
        let found: Vec<(String, u64)> = there.extract_if(.., |t| mine.iter().any(|m| m.0 == t.0)).collect();
        if !found.is_empty() {
            grow(s, found.iter().map(|f| f.1).sum());
        }
        found.is_empty()
    });
    for (_, s) in left {
        // Lo que falta y ocupaba lo mismo es esto: se ha cambiado de nombre o de sitio.
        let moved = there.iter().position(|t| t.1.abs_diff(s.bytes) <= s.bytes / 100);
        grow(s, moved.map_or(0, |i| there.swap_remove(i).1));
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{GB, pc};
    use super::super::{Part, Place, Stratum};
    use super::*;
    use crate::engine::Engine;
    use crate::mem::NullSystem;

    /// `C:` con 500 GB: medio giga ya es como para contarlo.
    fn ground(strata: Vec<(Layer, Vec<Stone>)>) -> Ground {
        let strata: Vec<Stratum> = strata.into_iter().map(|(layer, stones)| Stratum { layer, bytes: stones.iter().map(|s| s.bytes).sum(), stones }).collect();
        let used: u64 = strata.iter().map(|s| s.bytes).sum();
        let drive = Drive { root: r"C:\".into(), label: String::new(), total: 500 * GB, free: 500 * GB - used };
        Ground { strata, windows: true, pending: 0, ..Ground::unknown(&drive) }
    }

    fn thing(what: What, path: &str, gb: u64, inside: Vec<Stone>) -> Stone {
        Stone { name: winpath::file_name(path), path: path.into(), bytes: gb * GB, what, inside, grown: 0 }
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
            let voz = |id: &str, gb| vec![program(id, "Voz", r"C:\Voz", gb)];
            let g = after(vec![(Layer::Programs, voz("reg:Voz 1", 10)), (Layer::Data, voz("reg:Voz 1", 5))], vec![(Layer::Data, voz(id, 8))]);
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
}
