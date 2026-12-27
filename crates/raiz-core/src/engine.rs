//! Fachada del motor: la única API que usan la interfaz y la CLI.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use chrono::Utc;

use crate::cleanup::{self, CleanOutcome, JunkGroup, JunkItem, JunkKind};
use crate::disk::{self, Ground, Layer, Rule, What};
use crate::history::{self, EventKind, Fate, HistoryEvent};
use crate::model::*;
use crate::platform::Platform;
use crate::quarantine::{self, Emptied, ItemStatus, Record, RecordItem, RestoreReport};
use crate::room::{self, Room, Why};
use crate::startup::{self, StartupEntry};
use crate::update::{self, Release};
use crate::usage::{self, UsageIndex};
use crate::{cmdline, epic, inventory, orphans, rescue, scan, wait, winpath};

/// Opciones al quitar los restos.
#[derive(Clone, Debug, Default)]
pub struct ExecuteOptions {
    /// Borrar definitivamente en vez de mover a la cuarentena (no se puede deshacer).
    pub permanent: bool,
    /// No se ejecutó el desinstalador (para el historial).
    pub forced: bool,
}

/// Cuánto vale lo calculado sobre el equipo (carpetas de programas, arranque automático).
const CACHE_TTL: Duration = Duration::from_secs(30);
/// Lo que se espera a que otra copia de Raíz termine lo que está haciendo.
const LOCK_WAIT: Duration = Duration::from_millis(if cfg!(test) { 300 } else { 10_000 });

/// Otra copia de Raíz está cambiando cosas.
#[derive(Clone, Copy, Debug)]
pub struct Busy;

impl std::fmt::Display for Busy {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Raíz ya está trabajando en otra ventana. Espera a que termine.")
    }
}

impl std::error::Error for Busy {}

/// Cálculos caros que comparten todas las llamadas a [`Engine::stats`].
#[derive(Default)]
struct Cache {
    at: Option<Instant>,
    /// Carpetas (sin validar) de cada programa, por id.
    dirs: HashMap<String, Vec<String>>,
    autostart: Option<Arc<Vec<String>>>,
    /// Ejecutables propios de cada programa (id → nombres): los que comparten dos programas no cuentan.
    exes: Option<Arc<HashMap<String, Vec<String>>>>,
    /// Lo que se sabe de todos, para buscar lo que guarda cada uno.
    rivals: Option<Arc<scan::Rivals>>,
}

/// Carpeta de un programa con otros instalados dentro (la de Steam, con sus juegos). Sirve para
/// medir y avisar, nunca para borrar.
struct Host {
    dir: String,
    /// (carpeta normalizada, nombre) de los que viven dentro.
    guests: Vec<(String, String)>,
}

impl Host {
    /// ¿Es del programa y no de los que viven dentro? `n`: ruta normalizada.
    fn owns(&self, n: &str) -> bool {
        winpath::within_norm(n, &winpath::norm(&self.dir)) && !self.guests.iter().any(|(g, _)| winpath::within_norm(n, g))
    }
}

/// Los que viven dentro de estas carpetas, por orden y sin repetir.
fn guests(hosts: Vec<Host>) -> Vec<(String, String)> {
    let mut all: Vec<_> = hosts.into_iter().flat_map(|h| h.guests).collect();
    all.sort_by_key(|(_, name)| name.to_lowercase());
    all.dedup_by(|a, b| a.1 == b.1);
    all
}

/// Motor de Raíz. Barato de clonar: compártelo entre hilos.
#[derive(Clone)]
pub struct Engine {
    pub p: Platform,
    cache: Arc<Mutex<Cache>>,
    /// Para que de varios hilos solo uno calcule `exes` o `rivals`.
    gate: Arc<Mutex<()>>,
    /// Por qué no habría punto de restauración, si es que Windows no los da.
    no_points: Arc<Mutex<Option<&'static str>>>,
    /// Lo del usuario que borró el desinstalador de cada programa (por id) y Raíz devolvió.
    put_back: Arc<Mutex<HashMap<String, Vec<Target>>>>,
    /// Las redes puestas: se quitan cuando el desinstalador se cierra del todo.
    nets: Arc<Mutex<Vec<Cast>>>,
}

/// Una red puesta.
struct Cast {
    net: rescue::Net,
    job: Job,
}

/// En qué anda el desinstalador para el que se puso una red.
#[derive(Clone, Copy, PartialEq)]
enum Job {
    /// Sigue trabajando.
    Working,
    /// Lo abrió un Raíz que se cerró a la mitad: no se sabe.
    Unknown,
    /// Ha acabado, o no se llegó a abrir.
    Over,
}

/// Lo que se le deja, después de abrir Raíz otra vez, a un desinstalador que podría seguir trabajando.
const LATE: Duration = Duration::from_secs(5 * 60);

/// ¿Es la propia Raíz, instalada con su instalador? No puede quitarse a sí misma: su programa está
/// en marcha y no podría borrar su propio archivo.
pub fn is_self(prog: &Program) -> bool {
    std::env::current_exe().is_ok_and(|e| lives_in(&e.to_string_lossy(), prog))
}

/// ¿Está `exe` justo en la carpeta de `prog`?
fn lives_in(exe: &str, prog: &Program) -> bool {
    let dir = winpath::parent(exe);
    prog.install_location.as_deref().filter(|d| !d.trim().is_empty()).is_some_and(|d| dir.is_some_and(|mine| winpath::eq(d, &mine)))
}

/// ¿No se sabe dónde está el programa, o solo dónde guarda Windows la copia de su instalador?
/// Entonces lo que ocupan esas carpetas no dice lo que ocupa él.
fn only_setup(dirs: &[String]) -> bool {
    let cached = |d: &String| d.split('\\').any(|s| s.eq_ignore_ascii_case("Package Cache") || s.eq_ignore_ascii_case("InstallShield Installation Information"));
    dirs.iter().all(cached)
}

impl Engine {
    pub fn new(p: Platform) -> Self {
        Self { p, cache: Arc::default(), gate: Arc::default(), no_points: Arc::default(), put_back: Arc::default(), nets: Arc::default() }
    }

    /// Olvida lo calculado (después de desinstalar o restaurar).
    pub fn invalidate(&self) {
        *self.cache.lock().unwrap_or_else(|e| e.into_inner()) = Cache::default();
    }

    fn with_cache<T>(&self, f: impl FnOnce(&mut Cache) -> T) -> T {
        let mut c = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        if c.at.is_none_or(|t| t.elapsed() > CACHE_TTL) {
            *c = Cache { at: Some(Instant::now()), ..Cache::default() };
        }
        f(&mut c)
    }

    fn raw_dirs(&self, prog: &Program) -> Vec<String> {
        if let Some(d) = self.with_cache(|c| c.dirs.get(&prog.id).cloned()) {
            return d;
        }
        let d = scan::raw_anchor_dirs(&self.p, prog);
        self.with_cache(|c| c.dirs.insert(prog.id.clone(), d.clone()));
        d
    }

    fn autostart_texts(&self) -> Arc<Vec<String>> {
        if let Some(a) = self.with_cache(|c| c.autostart.clone()) {
            return a;
        }
        let a = Arc::new(scan::autostart_texts(&self.p));
        self.with_cache(|c| c.autostart = Some(a.clone()));
        a
    }

    /// Ejecutables de cada programa que no lleva ningún otro: Prefetch solo dice el nombre.
    fn own_exes(&self, all: &[Program]) -> Arc<HashMap<String, Vec<String>>> {
        if let Some(e) = self.with_cache(|c| c.exes.clone()) {
            return e;
        }
        let _gate = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(e) = self.with_cache(|c| c.exes.clone()) {
            return e;
        }
        let mut per: HashMap<String, Vec<String>> = HashMap::new();
        for prog in all.iter().filter(|p| !p.is_store() && !scan::is_browser_app(p)) {
            let (mut dirs, mut guests) = (self.program_dirs(prog, all), Vec::new());
            for h in self.hosts(prog, all) {
                dirs.push(h.dir);
                guests.extend(h.guests.into_iter().map(|(g, _)| g));
            }
            per.insert(prog.id.clone(), usage::program_exes(&self.p, &dirs, &guests));
        }
        // Con el nombre recortado como lo guarda Prefetch: dos nombres largos iguales al principio son uno.
        let mut count: HashMap<String, usize> = HashMap::new();
        for name in per.values().flatten() {
            *count.entry(usage::prefetch_key(name)).or_default() += 1;
        }
        let own: HashMap<String, Vec<String>> = per.iter().map(|(id, v)| (id.clone(), v.iter().filter(|n| count[&usage::prefetch_key(n)] == 1).cloned().collect())).collect();
        let own = Arc::new(own);
        self.with_cache(|c| c.exes = Some(own.clone()));
        own
    }

    /// Motor sobre el equipo real (solo Windows).
    pub fn native() -> Result<Self> {
        let e = Self::new(crate::sys::native_platform()?);
        // Le devuelve los permisos a la carpeta de Raíz: el Explorador los abre si alguien
        // entra en ella con «Continuar».
        if e.p.sys.is_elevated() {
            let _ = quarantine::secure_store(&e.p);
            if let Some(late) = e.recover() {
                std::thread::spawn(move || {
                    std::thread::sleep(LATE);
                    late();
                });
            }
        }
        Ok(e)
    }

    /// Recoge las redes de un Raíz que se cerró a la mitad. Da lo que hay que hacer después con las
    /// que siguen puestas, si queda alguna.
    pub(crate) fn recover(&self) -> Option<impl FnOnce() + Send + 'static> {
        let left = rescue::recover(&self.p);
        let dirs: Vec<String> = left.iter().map(|n| n.dir.clone()).collect();
        self.nets.lock().unwrap_or_else(|e| e.into_inner()).extend(left.into_iter().map(|net| Cast { net, job: Job::Unknown }));
        let me = self.clone();
        (!dirs.is_empty()).then_some(move || dirs.iter().for_each(|net| me.pull(net, true)))
    }

    /// Una sola Raíz cambia cosas a la vez, sea la ventana o `raiz-cli`.
    fn lock(&self) -> Result<Box<dyn Send>> {
        let dir = quarantine::store_dir(&self.p).ok_or_else(|| anyhow!(quarantine::NO_STORE))?;
        quarantine::secure_store(&self.p)?;
        let path = winpath::join(&dir, "raiz.lock");
        let deadline = Instant::now() + LOCK_WAIT;
        loop {
            match self.p.fs.lock(&path) {
                Ok(l) => return Ok(l),
                Err(_) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(150)),
                Err(_) => return Err(Busy.into()),
            }
        }
    }

    /// Motor con datos de demostración: nada toca el equipo.
    pub fn demo() -> Self {
        Self::new(crate::demo::demo_platform())
    }

    pub fn is_demo(&self) -> bool {
        self.p.demo
    }

    // ------------------------------------------------------------ Inventario

    /// Los programas de la lista de Windows y los juegos de Epic. Rápido.
    pub fn programs(&self) -> Vec<Program> {
        inventory::programs(&self.p)
    }

    /// Aplicaciones de Microsoft Store. Lento (segundos): llamar en segundo plano.
    pub fn store_programs(&self) -> Vec<Program> {
        inventory::store_programs(&self.p)
    }

    /// Índice de «última vez usado» (UserAssist, BAM, Prefetch y Steam).
    pub fn usage_index(&self) -> UsageIndex {
        crate::usage::build(&self.p)
    }

    pub fn processes(&self) -> Vec<ProcessInfo> {
        self.p.sys.processes()
    }

    /// Carpetas de los demás programas: (normalizada, nombre).
    fn other_dirs(&self, prog: &Program, all: &[Program]) -> Vec<(String, String)> {
        all.iter().filter(|o| o.id != prog.id).flat_map(|o| self.raw_dirs(o).into_iter().map(|d| (winpath::norm(&d), o.name.clone()))).collect()
    }

    /// Carpetas del programa que se pueden usar como referencia (validadas).
    fn program_dirs(&self, prog: &Program, all: &[Program]) -> Vec<String> {
        scan::validate_with(&self.p, prog, &self.raw_dirs(prog), &self.other_dirs(prog, all))
    }

    /// Las carpetas del programa que tienen a otros dentro.
    fn hosts(&self, prog: &Program, all: &[Program]) -> Vec<Host> {
        let dirs: Vec<String> = self.raw_dirs(prog).into_iter().filter(|d| crate::safety::validate_anchor(&self.p, d, prog, &[]).is_ok()).collect();
        if dirs.is_empty() {
            return Vec::new();
        }
        let others = self.other_dirs(prog, all);
        let mut out: Vec<Host> = Vec::new();
        for dir in dirs {
            let n = winpath::norm(&dir);
            let guests: Vec<_> = others.iter().filter(|(o, _)| winpath::within_norm(o, &n)).cloned().collect();
            // Si otro dice vivir en la misma carpeta, no se sabe de quién es.
            if !guests.is_empty() && guests.iter().all(|(o, _)| *o != n) && !out.iter().any(|h| winpath::is_within(&dir, &h.dir)) {
                out.push(Host { dir, guests });
            }
        }
        out
    }

    /// Lo que ocupa la carpeta sin contar lo de los que viven dentro.
    fn own_size(&self, host: &Host) -> u64 {
        let mut total = 0u64;
        let mut stack = vec![host.dir.clone()];
        while let Some(dir) = stack.pop() {
            for e in self.p.fs.weigh_dir(&dir).unwrap_or_default() {
                let path = winpath::join(&dir, &e.name);
                let n = winpath::norm(&path);
                total = total.saturating_add(if e.is_link || host.guests.iter().any(|(g, _)| *g == n) {
                    0
                } else if !e.is_dir {
                    e.bytes
                } else if host.guests.iter().any(|(g, _)| winpath::within_norm(g, &n)) {
                    stack.push(path);
                    0
                } else {
                    self.p.fs.dir_size(&path)
                });
            }
        }
        total
    }

    fn rivals(&self, all: &[Program]) -> Arc<scan::Rivals> {
        if let Some(r) = self.with_cache(|c| c.rivals.clone()) {
            return r;
        }
        let _gate = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(r) = self.with_cache(|c| c.rivals.clone()) {
            return r;
        }
        // Lo de una app de la Store está en su paquete: no compite por las demás carpetas.
        let all: Vec<Program> = all.iter().filter(|o| !o.is_store()).cloned().collect();
        let r = Arc::new(scan::Rivals::new(&self.p, &all));
        self.with_cache(|c| c.rivals = Some(r.clone()));
        r
    }

    /// Las carpetas de fuera de la suya en las que guarda sus cosas, con lo que hay que descontar de
    /// cada una: los programas que viven dentro.
    fn data_hosts(&self, prog: &Program, all: &[Program]) -> Vec<Host> {
        let guests = |dir: &str| {
            let n = winpath::norm(dir);
            all.iter().flat_map(|o| self.raw_dirs(o).into_iter().map(|d| (winpath::norm(&d), o.name.clone()))).filter(|(d, _)| winpath::within_norm(d, &n)).collect()
        };
        scan::data_dirs(&self.p, prog, &self.rivals(all)).into_iter().map(|dir| Host { guests: guests(&dir), dir }).collect()
    }

    /// Lo que guarda fuera de su carpeta, lo mayor primero. Solo lo que es suyo sin ninguna duda: si hay
    /// error, que sea por poco. Puede tardar: llamar en segundo plano.
    pub fn data(&self, prog: &Program, all: &[Program]) -> Vec<DataDir> {
        let weigh = |h: Host| DataDir { bytes: if h.guests.is_empty() { self.p.fs.dir_size(&h.dir) } else { self.own_size(&h) }, path: h.dir };
        let mut out: Vec<DataDir> = self.data_hosts(prog, all).into_iter().map(weigh).filter(|d| d.bytes > 0).collect();
        out.sort_by_key(|d| std::cmp::Reverse(d.bytes));
        out
    }

    /// Los programas que no estaban la última vez que se abrió Raíz, y qué día fue esa vez.
    pub fn news(&self, programs: &[Program]) -> HashMap<String, chrono::DateTime<Utc>> {
        crate::news::check(&self.p, programs, Utc::now())
    }

    /// Los discos fijos del equipo, con el de Windows el primero.
    pub fn drives(&self) -> Vec<Drive> {
        self.p.sys.drives()
    }

    /// Cómo estaba un disco la última vez que se midió, y cuándo fue: para enseñar algo mientras se vuelve
    /// a medir. De lo que hay dentro de cada cosa, solo lo primero.
    pub fn last_ground(&self, drive: &Drive) -> Option<(chrono::DateTime<Utc>, Ground)> {
        disk::memory::last(&self.p, drive)
    }

    /// Mide en qué se va un disco. Tarda: la primera vez, minutos si es de los de plato. `progress` recibe
    /// cómo va, varias veces por segundo. `None` si se deja a medias.
    pub fn ground(&self, drive: &Drive, programs: &[Program], cancel: &AtomicBool, progress: &(dyn Fn(Ground) + Sync)) -> Option<Ground> {
        let mut map = disk::Map::new(&self.p, &drive.root);
        let mine = |prog: &Program| What::Program(prog.id.clone());
        let kind = |prog: &Program| if wait::is_game(prog) { Layer::Games } else { Layer::Programs };
        for prog in programs {
            let home = crate::store::home(&self.p, prog);
            // `C:\XboxGames\Halo\Content`: el juego es la carpeta de encima.
            let xbox = home.as_deref().and_then(winpath::parent).filter(|up| winpath::parent(up).is_some_and(|x| winpath::file_name(&x).eq_ignore_ascii_case("XboxGames")));
            let layer = if xbox.is_some() { Layer::Games } else { kind(prog) };
            let hosts = self.hosts(prog, programs).into_iter().map(|h| h.dir);
            for dir in xbox.or(home).into_iter().chain(self.program_dirs(prog, programs)).chain(hosts) {
                map.put(&dir, Rule::One(layer, mine(prog)), Some(&prog.name));
            }
        }
        // Si una carpeta es la de un programa y a la vez lo que guarda otro, es del primero.
        let rivals = self.rivals(programs);
        for prog in programs.iter().take_while(|_| !cancel.load(Ordering::Relaxed)) {
            for dir in scan::data_dirs(&self.p, prog, &rivals) {
                // Las apps de la Store que viven en otro disco guardan allí lo suyo.
                let far = prog.store.as_ref().and_then(|_| crate::store::far(&self.p, &dir));
                // Windows no siempre dice dónde está un programa: lo suyo en «Archivos de programa» es él, no lo que guarda.
                let layer = if self.p.dirs.in_program_files(&dir) { kind(prog) } else { Layer::Data };
                for dir in far.into_iter().chain([dir]) {
                    map.put(&dir, Rule::One(layer, mine(prog)), Some(&prog.name));
                }
            }
        }
        let mut ground = disk::measure(&self.p, drive.clone(), &map, cancel, progress)?;
        disk::memory::remember(&self.p, &mut ground, Utc::now());
        Some(ground)
    }

    /// Lo que se puede quitar de un disco recién medido para hacer sitio, de lo que menos duele a lo que más. Sin marcar.
    /// Puede tardar: llamar en segundo plano.
    pub fn room(&self, ground: Ground, known: &room::Known) -> Room {
        let all = known.programs;
        let (procs, usage) = (self.processes(), self.usage_index());
        let stats: HashMap<String, ProgramStats> = all.iter().map(|p| (p.id.clone(), self.activity(p, all, &procs, &usage))).collect();
        let inspect = |p: &Program| if wait::is_game(p) { crate::personal::inspect_game } else { crate::personal::inspect };
        let facts = room::Facts {
            stats: &stats,
            kept: quarantine::kept_on(&self.p, &ground.drive.root),
            bin: self.p.sys.recycle_bin(Some(&ground.drive.root)).map_or(0, |b| b.bytes),
            snag: &|p, homes| self.snag(p, homes, all, &stats[&p.id]),
            mixed: &|p, dir| inspect(p)(&self.p, dir).is_some(),
            leaves: &|p| p.epic.as_ref().and_then(|game| epic::plan(&self.p, game, self.program_dirs(p, all).first()?)).map_or(0, |plan| plan.stays(&self.p)),
        };
        room::build(ground, known, &facts)
    }

    /// Por qué no se quita un programa junto con otros, sin mirarlo antes, si hay algo. `homes`: donde se ha visto que está,
    /// que puede no ser lo que dice.
    fn snag(&self, prog: &Program, homes: &[&str], all: &[Program], stats: &ProgramStats) -> Option<Why> {
        if !stats.guests.is_empty() {
            return Some(Why::Host);
        }
        let dirs = self.program_dirs(prog, all);
        let can = match &prog.epic {
            Some(game) => dirs.first().is_some_and(|d| epic::plan(&self.p, game, d).is_some()),
            None => self.can_uninstall_silently(prog) || self.uninstall_command(prog, false).is_some(),
        };
        if can { self.yours(prog, dirs.iter().map(String::as_str).chain(homes.iter().copied())).map(|_| Why::Yours) } else { Some(Why::NoUninstaller) }
    }

    /// De unos programas que llevaban meses sin abrirse, los que ya no se puede decir que sigan así.
    pub fn awake(&self, ids: &[String]) -> Vec<String> {
        let (all, procs, usage) = (self.programs(), self.processes(), self.usage_index());
        all.iter().filter(|p| ids.contains(&p.id) && !room::is_forgotten(p, &self.activity(p, &all, &procs, &usage))).map(|p| p.id.clone()).collect()
    }

    /// Vacía para hacer sitio lo guardado que se dijo, `ids`, si sigue siendo de lo que se puede. Que una entrada falle no
    /// detiene a las demás.
    pub fn empty_kept(&self, root: &str, ids: &[String]) -> Result<Emptied> {
        let (mut total, mut failed) = (Emptied::default(), None);
        for (id, _) in quarantine::kept_on(&self.p, root).iter().filter(|(id, _)| ids.contains(id)) {
            match self.delete_record(id) {
                Ok(done) => total += done,
                Err(e) => failed = failed.or(Some(e)),
            }
        }
        failed.map_or(Ok(total), Err)
    }

    /// Tamaño, uso, procesos y arranque automático de un programa. Puede tardar (calcula
    /// el tamaño de la carpeta): llamar en segundo plano. Las carpetas de los programas y lo
    /// que arranca con Windows se calculan una vez y se reutilizan unos segundos.
    pub fn stats(&self, prog: &Program, all: &[Program], procs: &[ProcessInfo], usage: &UsageIndex) -> ProgramStats {
        let data = self.data(prog, all).iter().map(|d| d.bytes).sum();
        ProgramStats { size_bytes: self.size(prog, all), data_bytes: Some(data), ..self.activity(prog, all, procs, usage) }
    }

    /// Lo que ocupa en el disco o, si no se sabe dónde está, lo que declara su instalador.
    /// Recorre sus carpetas enteras: es la parte que tarda.
    pub fn size(&self, prog: &Program, all: &[Program]) -> Option<u64> {
        if prog.is_store() {
            return crate::store::size(&self.p, prog).or(prog.estimated_size);
        }
        let dirs = self.program_dirs(prog, all);
        let hosts = self.hosts(prog, all);
        let measured = dirs.iter().filter(|d| self.p.fs.exists(d)).map(|d| self.p.fs.dir_size(d)).chain(hosts.iter().map(|h| self.own_size(h))).reduce(u64::saturating_add);
        if hosts.is_empty() && only_setup(&dirs) { measured.max(prog.estimated_size) } else { measured.or(prog.estimated_size) }
    }

    /// Cuándo se usó, si está abierto y si arranca con Windows. El tamaño es el que declara su instalador.
    pub fn activity(&self, prog: &Program, all: &[Program], procs: &[ProcessInfo], usage: &UsageIndex) -> ProgramStats {
        let dirs = self.program_dirs(prog, all);
        let hosts = self.hosts(prog, all);
        let mut stats = ProgramStats { size_bytes: prog.estimated_size, ..Default::default() };
        let norms: Vec<String> = dirs.iter().chain(&crate::store::home(&self.p, prog)).map(|d| winpath::norm(d)).collect();
        let is_mine = |n: &str| norms.iter().any(|d| winpath::within_norm(n, d)) || hosts.iter().any(|h| h.owns(n));
        for proc_ in procs {
            if proc_.exe.as_ref().is_some_and(|e| is_mine(&winpath::norm(e))) {
                stats.running_processes += 1;
                stats.ram_bytes += proc_.memory;
            }
        }
        stats.last_used = if let Some(store) = &prog.store {
            usage.last_used_store(&store.family_name)
        } else if scan::is_browser_app(prog) {
            None // su ejecutable es el del navegador: no dice nada de la aplicación
        } else {
            // Sin su lista de ejecutables (no estaba en `all`), Prefetch no se usa: no se sabe de quién es.
            usage.last_used(&is_mine, self.own_exes(all).get(&prog.id).map_or(&[], Vec::as_slice))
        };
        if stats.running_processes > 0 {
            stats.last_used = Some(chrono::Utc::now());
        }
        // La carpeta de una app de la Store es nueva con cada versión; la de sus datos, no. De varias, vale la más nueva: si una
        // acaba de llegar, no se sabe. Y un juego de Steam que se instala encima de lo que dejó no estrena carpeta.
        let home = prog.store.as_ref().map_or_else(|| dirs.clone(), |s| scan::package_dir(&self.p, &s.family_name).into_iter().collect());
        let born = home.iter().filter_map(|d| self.p.fs.stat(d)?.created).max().map(Into::into);
        stats.here_since = born.max(crate::usage::latest(usage.fetched.iter().filter(|(d, _)| is_mine(d))));
        let texts = self.autostart_texts();
        stats.autostart = (!dirs.is_empty() && scan::references_any(&texts, &dirs))
            || hosts.iter().any(|h| {
                let dir = winpath::norm(&h.dir);
                texts.iter().any(|t| winpath::text_references(t, &dir) && !h.guests.iter().any(|(g, _)| winpath::text_references(t, g)))
            });
        // De un juego de Epic solo se va lo que puso Epic, y de una app de la Store, su paquete.
        if !prog.is_epic() && !prog.is_store() {
            stats.guests = guests(hosts).into_iter().map(|(_, name)| name).collect();
        }
        stats
    }

    /// Icono del programa: el que dice, el que guardó Windows Installer, el de su ejecutable o,
    /// a falta de otro, el de su desinstalador.
    pub fn icon(&self, prog: &Program, size: u32) -> Option<IconImage> {
        let from = |spec: String| self.p.sys.file_icon(self.p.expand(&spec).trim().trim_matches('"'), size);
        let of = prog.display_icon.clone().and_then(from).or_else(|| self.msi_icon(prog).and_then(from));
        of.or_else(|| self.main_exe(prog).and_then(from)).or_else(|| prog.uninstall_string.clone().and_then(from))
    }

    fn msi_icon(&self, prog: &Program) -> Option<String> {
        let packed = cmdline::pack_guid(prog.msi_product_code.as_deref()?)?;
        let places = [(Hive::LocalMachine, r"SOFTWARE\Classes\Installer\Products"), (Hive::CurrentUser, r"Software\Microsoft\Installer\Products")];
        places.iter().find_map(|(h, base)| self.p.reg.value(*h, &format!(r"{base}\{packed}"), "ProductIcon")?.as_string()).filter(|s| !s.trim().is_empty())
    }

    /// El ejecutable de su carpeta que más parece el suyo: el que se llama como él o, si no, el mayor.
    fn main_exe(&self, prog: &Program) -> Option<String> {
        if prog.is_store() || scan::is_browser_app(prog) {
            return None;
        }
        let plain = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
        let name = plain(&prog.name);
        let dirs = self.raw_dirs(prog).into_iter().filter(|d| crate::safety::validate_anchor(&self.p, d, prog, &[]).is_ok());
        dirs.flat_map(|d| [winpath::join(&d, "bin"), d])
            .flat_map(|d| self.p.fs.list_dir(&d))
            .filter(|e| !e.is_dir && winpath::extension(&e.name).as_deref() == Some("exe"))
            .filter_map(|e| {
                let stem = plain(&e.name[..e.name.len() - 4]);
                let other = ["unins", "setup", "updat", "crash", "report", "helper", "install"].iter().any(|w| stem.contains(w));
                (!other).then(|| ((stem.len() > 2 && name.contains(&stem), e.size), e.path))
            })
            .max_by(|a, b| a.0.cmp(&b.0))
            .map(|(_, path)| path)
    }

    // ------------------------------------------------------------ Desinstalación

    /// Lo del usuario que se iría con el programa: Windows borra los datos de una app de la Store, y
    /// hay desinstaladores que se llevan su carpeta entera.
    fn yours<'a>(&self, prog: &Program, dirs: impl Iterator<Item = &'a str>) -> Option<(String, Personal)> {
        // Steam solo quita lo que descargó: las partidas se quedan. Raíz hace lo mismo con los de Epic, y con
        // las de la Store guarda antes lo del usuario.
        if prog.is_store() || prog.is_epic() || self.launcher_of(prog, false).as_deref() == Some("Steam") {
            return None;
        }
        dirs.filter_map(|d| crate::personal::inspect(&self.p, d).map(|k| (d.to_string(), k))).max_by_key(|(_, k)| *k)
    }

    /// Guarda dónde vive el programa y cuánto ocupa ANTES de desinstalarlo (la carpeta
    /// desaparece después).
    pub fn prepare(&self, prog: &Program) -> Anchors {
        let mut a = scan::prepare(&self.p, prog);
        let all = self.programs();
        a.measured = crate::store::home(&self.p, prog).map_or_else(|| self.program_dirs(prog, &all), |d| vec![d]);
        // Windows borra también lo que guardaba una de la Store.
        let data = prog.store.as_ref().and_then(|s| scan::package_dir(&self.p, &s.family_name));
        a.far = data.as_ref().and_then(|d| crate::store::far(&self.p, d));
        a.measured.extend(data);
        a.size_before = a.measured.iter().map(|d| self.p.fs.dir_size(d)).sum();
        if let (false, true, Some(size)) = (prog.is_store(), only_setup(&a.measured), prog.estimated_size) {
            a.unseen = self.disk().map(|d| (d.free, size));
        }
        let hosts = self.hosts(prog, &all);
        a.yours = self.yours(prog, a.measured.iter().chain(hosts.iter().map(|h| &h.dir)).map(String::as_str));
        a.guests = guests(hosts);
        a
    }

    /// Procesos que hay que cerrar antes de desinstalar.
    pub fn blocking_processes(&self, prog: &Program, anchors: &Anchors) -> Vec<ProcessInfo> {
        // Hay instaladores que dicen vivir en «Archivos de programa»: lo de ahí no es suyo.
        let norms: Vec<String> = anchors.dirs.iter().filter(|d| crate::safety::validate_anchor(&self.p, d, prog, &[]).is_ok()).map(|d| winpath::norm(d)).collect();
        let me = std::process::id();
        self.p
            .sys
            .processes()
            .into_iter()
            .filter(|pr| pr.pid != me)
            .filter(|pr| {
                // Con su lanzador abierto, un juego de Epic volvería a salir como instalado.
                prog.is_epic() && epic::LAUNCHER.contains(&pr.name.to_lowercase().as_str()) || pr.exe.as_ref().is_some_and(|e| {
                    let e = winpath::norm(e);
                    norms.iter().any(|d| winpath::within_norm(&e, d))
                })
            })
            .collect()
    }

    pub fn kill(&self, pid: u32) -> Result<()> {
        Ok(self.p.sys.kill_process(pid)?)
    }

    /// Si el usuario tiene apagada la protección del sistema, no se pide: Windows la encendería.
    pub fn create_restore_point(&self, prog: &Program) -> Result<()> {
        self.look_restore_points();
        if let Some(why) = self.no_restore_points() {
            return Err(anyhow!(why));
        }
        Ok(self.p.sys.create_restore_point(&format!("Raíz: antes de desinstalar {}", prog.name))?)
    }

    /// Mira si Windows da puntos de restauración, sin pedirle ninguno. Pueden encenderlos o
    /// apagarlos sin cerrar Raíz.
    pub fn look_restore_points(&self) {
        *self.no_points.lock().unwrap_or_else(|e| e.into_inner()) = self.p.sys.no_restore_points();
    }

    /// Por qué no habría punto de restauración, según se vio la última vez. No tarda nada.
    pub fn no_restore_points(&self) -> Option<&'static str> {
        *self.no_points.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Comando del desinstalador oficial. `silent` intenta que no haga preguntas.
    pub fn uninstall_command(&self, prog: &Program, silent: bool) -> Option<UninstallCommand> {
        cmdline::build_uninstall_command(&self.p, prog, silent)
    }

    /// ¿Se puede desinstalar sin ventanas (para la desinstalación en lote)?
    pub fn can_uninstall_silently(&self, prog: &Program) -> bool {
        prog.is_store() || prog.is_epic() || self.uninstall_command(prog, true).is_some_and(|c| c.silent)
    }

    /// Ejecuta el desinstalador oficial y espera a que acabe del todo.
    ///
    /// Los programas instalados solo para un usuario se desinstalan con sus permisos, no con los
    /// de administrador: su orden la pudo cambiar cualquier programa. Si aun así los pide, se
    /// le dan cuando el archivo está donde solo escriben los administradores o cuando `admin`
    /// dice que el usuario ya ha aceptado.
    pub fn run_uninstaller(&self, prog: &Program, silent: bool, admin: bool, cancel: &AtomicBool) -> Result<UninstallOutcome> {
        if cancel.load(Ordering::Relaxed) {
            return Ok(UninstallOutcome::Cancelled);
        }
        if let Some(game) = &prog.epic {
            return self.remove_game(prog, game, cancel);
        }
        // Si se vuelve a quitar el mismo, lo que falte de la otra vez vuelve antes de empezar. Aquella
        // red sigue puesta, aunque esta vez sea con ventanas: su desinstalador puede seguir trabajando.
        self.put_back.lock().unwrap_or_else(|e| e.into_inner()).remove(&prog.id);
        let before = self.nets.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|c| c.net.program() == prog.id).map(|c| c.net.dir.clone());
        before.iter().for_each(|net| self.pull(net, false));
        if let Some(store) = &prog.store {
            if scan::package_dir(&self.p, &store.family_name).is_some_and(|d| crate::store::out_of_reach(&self.p, &d)) {
                return Err(anyhow!(crate::store::FAR));
            }
            // Windows borra su carpeta entera, también lo que haya hecho el usuario con ella.
            let net = self.cast_net(prog, &[])?;
            let removed = (!cancel.load(Ordering::Relaxed)).then(|| {
                // Windows guarda los archivos mientras la tenga otra cuenta, aunque ya se borrara, y
                // de las que trae de fábrica guarda una copia para las que se creen.
                let last = inventory::others_have(&self.p, &store.full_name) == Some(false);
                self.p.sys.remove_store_app(&store.full_name, last)
            });
            self.invalidate();
            net.iter().for_each(|net| self.pull(net, true));
            return match removed {
                None => Ok(UninstallOutcome::Cancelled),
                Some(done) => done.map(|()| UninstallOutcome::Finished { exit_code: Some(0) }).map_err(Into::into),
            };
        }
        let Some(cmd) = self.uninstall_command(prog, silent) else {
            return Ok(UninstallOutcome::NoUninstaller);
        };
        // Carpetas del programa (validadas: nunca las de otro programa, como la de Steam).
        let dirs = self.program_dirs(prog, &self.programs());
        let gone = || self.gone(prog, &dirs);
        // Sin ventanas no puede preguntar si se lleva también lo del usuario: se pone una red debajo.
        let net = match cmd.silent && cmd.url.is_none() {
            false => None,
            true => match self.cast_net(prog, &dirs) {
                // Quien lo quiere con sus ventanas no tiene otra forma de quitarlo.
                Err(_) if !silent => None,
                net => net?,
            },
        };
        // Eso lleva un momento: si entretanto se ha dicho que no, ni se abre.
        if cancel.load(Ordering::Relaxed) {
            net.iter().for_each(|net| self.pull(net, true));
            return Ok(UninstallOutcome::Cancelled);
        }
        // Se recoge cuando se cierre del todo, aunque se deje de esperar antes.
        let closed = net.clone().map(|net| {
            let me = self.clone();
            Arc::new(move || me.pull(&net, true)) as wait::Closed
        });
        let result = match &cmd.url {
            // Steam y compañía: se le pide al lanzador y se espera a que el juego desaparezca.
            Some(url) => self.p.sys.open_url(url).and_then(|()| wait::wait_for_launcher(cancel, &gone)).map(|_| None),
            None => {
                let per_user = prog.registry_key.as_ref().is_some_and(|k| k.hive == Hive::CurrentUser);
                let run = |as_user: bool| self.p.sys.run_and_wait(&cmd.exe, &cmd.command_line, &wait::WaitCtx { cancel, gone: &gone, own_dirs: &dirs, as_user, closed: closed.clone() });
                match run(per_user && !admin) {
                    Err(e) if wait::needs_admin(&e) && per_user && !admin && self.p.sys.is_elevated() && quarantine::admin_only(&self.p, &cmd.exe) => run(false),
                    r => r,
                }
            }
        };
        self.invalidate();
        if let Some(net) = net {
            // Si no se ha cerrado, lo que falte vuelve ya. Si no se llegó a abrir, no falta nada.
            self.pull(&net, matches!(&result, Err(e) if e.kind() != std::io::ErrorKind::Interrupted));
        }
        match result {
            Ok(code) => Ok(UninstallOutcome::Finished { exit_code: code }),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => Ok(UninstallOutcome::Cancelled),
            Err(e) if wait::needs_admin(&e) => Ok(UninstallOutcome::NeedsAdmin { exe: cmd.exe }),
            Err(e) => Err(e.into()),
        }
    }

    /// Un juego de Epic no tiene desinstalador: lo quita Raíz, con la lista que dejó Epic en su carpeta.
    fn remove_game(&self, prog: &Program, game: &EpicInfo, cancel: &AtomicBool) -> Result<UninstallOutcome> {
        let dirs = self.program_dirs(prog, &self.programs());
        let Some(plan) = dirs.first().and_then(|d| epic::plan(&self.p, game, d)) else { return Ok(UninstallOutcome::NoUninstaller) };
        if !self.blocking_processes(prog, &Anchors { dirs, ..Default::default() }).is_empty() {
            return Err(anyhow!(epic::OPEN));
        }
        let _lock = self.lock()?;
        let done = epic::remove(&self.p, &plan, cancel);
        self.invalidate();
        self.p.sys.notify_changes();
        Ok(if done? { UninstallOutcome::Finished { exit_code: Some(0) } } else { UninstallOutcome::Cancelled })
    }

    /// Pone a salvo lo del usuario mientras trabaja un desinstalador en silencio. Da cuál es la red.
    fn cast_net(&self, prog: &Program, dirs: &[String]) -> Result<Option<String>> {
        let others: Vec<Program> = self.programs().into_iter().filter(|o| o.id != prog.id).collect();
        let items = scan::yours(&self.p, prog, &others);
        let net = rescue::cast(&self.p, &prog.id, &items, dirs, wait::is_game(prog)).map_err(|e| match items.iter().filter_map(|i| i.personal).max() {
            Some(kind) => rescue::Unsafe { kind, store: prog.is_store() }.into(),
            None => anyhow::Error::from(e),
        })?;
        let Some(net) = net else { return Ok(None) };
        let dir = net.dir.clone();
        self.nets.lock().unwrap_or_else(|e| e.into_inner()).push(Cast { net, job: Job::Working });
        Ok(Some(dir))
    }

    /// Devuelve lo del usuario que falte. `over`: su desinstalador ha acabado.
    ///
    /// Si se ha vuelto a quitar el mismo programa hay varias redes. Se quitan juntas, cuando ya no
    /// trabaja nadie, y de lo que tengan dos vuelve lo de la última, aunque sea la de otro programa. Si
    /// algo no puede volver, las que lo tienen se quedan hasta que se abra Raíz otra vez.
    fn pull(&self, net: &str, over: bool) {
        let mut nets = self.nets.lock().unwrap_or_else(|e| e.into_inner());
        let Some(cast) = nets.iter_mut().find(|c| c.net.dir == net) else { return };
        if over {
            cast.job = Job::Over;
        }
        let program = cast.net.program().to_string();
        let busy: HashSet<String> = nets.iter().filter(|c| c.job != Job::Over).map(|c| c.net.program().to_string()).collect();
        let mut all = self.put_back.lock().unwrap_or_else(|e| e.into_inner());
        for i in (0..nets.len()).rev() {
            let owner = nets[i].net.program().to_string();
            // Las de otros que ya acabaron siguen puestas porque algo suyo lo tiene una más nueva, o no pudo volver.
            let last = !busy.contains(&owner);
            if owner != program && !last {
                continue;
            }
            let (old, newer) = nets.split_at_mut(i + 1);
            let newer: Vec<&rescue::Net> = newer.iter().rev().map(|c| &c.net).collect();
            let (targets, gone) = old[i].net.pull(&self.p, last, &newer);
            if gone {
                nets.remove(i);
            }
            let known = all.entry(owner).or_default();
            for t in targets {
                if !known.contains(&t) {
                    known.push(t);
                }
            }
        }
    }

    /// ¿Sigue trabajando algún desinstalador que podría llevarse cosas del usuario?
    pub fn unfinished(&self) -> bool {
        self.nets.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|c| c.job == Job::Working)
    }

    /// Los espera, para devolver lo que se lleven. Es lo último que se hace antes de cerrar Raíz: lo
    /// que quede después de `limit` vuelve al abrirla otra vez.
    pub fn finish(&self, limit: Duration) {
        let start = Instant::now();
        while self.unfinished() && start.elapsed() < limit {
            std::thread::sleep(Duration::from_millis(250));
        }
    }

    /// Si el programa se desinstala desde un lanzador (Steam...), su nombre: el usuario tendrá
    /// que confirmar en la ventana del lanzador.
    pub fn launcher_of(&self, prog: &Program, silent: bool) -> Option<String> {
        self.uninstall_command(prog, silent).and_then(|c| c.launcher)
    }

    /// ¿Queda rastro del programa? Su entrada de desinstalación y sus carpetas.
    fn gone(&self, prog: &Program, dirs: &[String]) -> wait::Gone {
        let Some(k) = &prog.registry_key else { return wait::Gone::No };
        if self.p.reg.key_exists(k.hive, &k.path) {
            return wait::Gone::No;
        }
        if dirs.iter().any(|d| !self.p.fs.list_dir(d).is_empty()) { wait::Gone::Entry } else { wait::Gone::All }
    }

    /// Busca los restos. `progress` recibe cada fase y cada hallazgo.
    pub fn scan(&self, prog: &Program, anchors: &Anchors, mode: ScanMode, progress: &dyn Fn(ScanEvent)) -> ScanReport {
        let others: Vec<Program> = self.programs().into_iter().filter(|o| o.id != prog.id).collect();
        let mut report = scan::scan(&self.p, prog, anchors, &others, mode, progress);
        let put_back = self.put_back.lock().unwrap_or_else(|e| e.into_inner());
        for t in put_back.get(&prog.id).into_iter().flatten() {
            for it in report.items.iter_mut().filter(|i| i.personal.is_some() && (i.target == *t || scan::covers(&i.target, t) || scan::covers(t, &i.target))) {
                let lived = anchors.far.as_ref().map(|d| Evidence::LivedElsewhere { disk: quarantine::drive(d) });
                it.evidence.splice(0..0, [Evidence::PutBack].into_iter().chain(lived));
            }
        }
        report
    }

    /// Quita los restos marcados (a la cuarentena, salvo `permanent`) y lo apunta en el
    /// historial. Sin nada marcado no crea ninguna entrada: el `id` del resultado queda vacío.
    pub fn execute(&self, prog: &Program, report: &ScanReport, opts: &ExecuteOptions) -> Result<Record> {
        let others: Vec<Program> = self.programs().into_iter().filter(|o| o.id != prog.id).collect();
        let kind = if opts.forced { EventKind::Forced } else { EventKind::Uninstall };
        self.remove(kind, &prog.name, prog.version.clone(), report, &others, opts.permanent)
    }

    /// Quita lo que se quedó al desinstalar un programa y el usuario ha marcado después. Si mientras
    /// tanto se ha vuelto a instalar, lo suyo queda protegido como lo de cualquier otro.
    pub fn execute_rest(&self, prog: &Program, report: &ScanReport, permanent: bool) -> Result<Record> {
        // Si de él solo queda su línea en la lista de Windows, no protege nada.
        let others: Vec<Program> = self.programs().into_iter().filter(|o| !(o.is_broken && o.id == prog.id)).collect();
        self.remove(EventKind::Orphans, &prog.name, prog.version.clone(), report, &others, permanent)
    }

    fn remove(&self, kind: EventKind, name: &str, version: Option<String>, report: &ScanReport, others: &[Program], permanent: bool) -> Result<Record> {
        let selected: Vec<Leftover> = report.items.iter().filter(|i| i.selected).cloned().collect();
        let _lock = self.lock()?;
        // Lo que se quita a propósito no puede volver de una red que sigue puesta.
        let gone: Vec<&Target> = selected.iter().map(|i| &i.target).collect();
        self.nets.lock().unwrap_or_else(|e| e.into_inner()).retain_mut(|c| !c.net.forget(&self.p, &gone));
        let record = if selected.is_empty() {
            Record { program_name: name.to_string(), created: Utc::now(), permanent, ..Default::default() }
        } else {
            quarantine::execute(&self.p, name, &selected, others, permanent)?
        };
        self.invalidate();
        if !selected.is_empty() {
            self.p.sys.notify_changes();
        }
        // El historial es informativo: si no se puede escribir, lo demás ya está hecho.
        let _ = history::add(&self.p, HistoryEvent {
            id: if record.id.is_empty() { record.created.format("%Y%m%d-%H%M%S-%3f").to_string() } else { record.id.clone() },
            when: record.created,
            kind,
            name: name.to_string(),
            version,
            items: record.items.iter().filter(|i| matches!(i.status, ItemStatus::Done | ItemStatus::PendingReboot)).count(),
            uninstaller_bytes: report.uninstaller_bytes,
            leftover_bytes: record.bytes,
            record: (!record.id.is_empty()).then(|| record.id.clone()),
            fate: if permanent || record.id.is_empty() { Fate::Freed } else { Fate::Kept },
        });
        Ok(record)
    }

    // ------------------------------------------------------------ Limpieza

    /// Sobras de programas que ya no están. Lento: llamar en segundo plano.
    pub fn orphans(&self, progress: &dyn Fn(ScanEvent)) -> ScanReport {
        let mut installed = self.programs();
        installed.extend(self.store_programs());
        orphans::find(&self.p, &installed, progress)
    }

    /// Quita las sobras marcadas. Todos los programas instalados quedan protegidos salvo los
    /// que ya solo son una entrada rota de la lista.
    ///
    /// Entre buscar y pulsar pueden pasar horas: antes de tocar nada se vuelve a juzgar todo con
    /// las mismas reglas, y lo que haya vuelto a la vida se salta y se dice.
    pub fn execute_orphans(&self, name: &str, report: &ScanReport, opts: &ExecuteOptions) -> Result<Record> {
        let now: std::collections::HashSet<Target> = self.orphans(&|_| {}).items.into_iter().map(|i| i.target).collect();
        let (report, back): (Vec<Leftover>, Vec<Leftover>) = report.items.iter().filter(|i| i.selected).cloned().partition(|i| now.contains(&i.target));
        let report = &ScanReport { items: report, ..Default::default() };
        let gone = |o: &Program| {
            o.registry_key.as_ref().is_some_and(|k| {
                report.items.iter().any(|i| i.selected && matches!(&i.target, Target::RegKey { hive, path } if *hive == k.hive && path.eq_ignore_ascii_case(&k.path)))
            })
        };
        let others: Vec<Program> = self.programs().into_iter().filter(|o| !(o.is_broken && gone(o))).collect();
        let mut record = if report.items.is_empty() {
            Record { program_name: name.to_string(), created: Utc::now(), permanent: opts.permanent, ..Default::default() }
        } else {
            self.remove(EventKind::Orphans, name, None, report, &others, opts.permanent)?
        };
        record.items.extend(back.iter().map(|i| RecordItem { kind: i.kind, location: i.location(), size: i.size, status: ItemStatus::Failed(quarantine::CAME_BACK.into()) }));
        Ok(record)
    }

    /// Archivos temporales que se pueden borrar.
    pub fn junk(&self, progress: &dyn Fn(JunkKind)) -> Vec<JunkGroup> {
        cleanup::find(&self.p, progress)
    }

    /// Borra los temporales marcados (para siempre) y lo apunta en el historial. Lo que podía
    /// ser del usuario no se borra: se guarda por si acaso.
    pub fn clean_junk(&self, groups: &[JunkGroup], cancel: &AtomicBool, progress: &dyn Fn(u64)) -> Result<CleanOutcome> {
        let mut out = {
            let _lock = self.lock()?;
            cleanup::clean(&self.p, groups, cancel, progress)
        };
        if out.removed > 0 {
            let when = Utc::now();
            let _ = history::add(&self.p, HistoryEvent {
                id: when.format("%Y%m%d-%H%M%S-%3f").to_string(),
                when,
                kind: EventKind::Junk,
                name: String::new(),
                version: None,
                items: out.removed,
                uninstaller_bytes: 0,
                leftover_bytes: out.freed,
                record: None,
                fate: Fate::Freed,
            });
        }
        let asked: Vec<&JunkItem> = groups.iter().filter(|g| g.selected && g.kind == JunkKind::TempDocuments).flat_map(|g| &g.items).collect();
        // Lo que llega de fuera no se cree: solo lo que de verdad está suelto en una carpeta Temp.
        let mine = cleanup::still_in_temp(&self.p, &asked);
        out.skipped += asked.len() - mine.len();
        if !mine.is_empty() && !cancel.load(std::sync::atomic::Ordering::Relaxed) {
            let items = mine.iter().zip(0..).map(|(i, id)| Leftover {
                id,
                kind: if i.is_dir { LeftoverKind::Folder } else { LeftoverKind::File },
                target: Target::Path { path: i.path.clone(), is_dir: i.is_dir },
                confidence: Confidence::Medium,
                evidence: Vec::new(),
                size: i.size,
                user_data: true,
                personal: Some(crate::personal::inspect(&self.p, &i.path).unwrap_or(Personal::Documents)),
                owner: None,
                selected: true,
            });
            let report = ScanReport { items: items.collect(), ..Default::default() };
            let record = self.remove(EventKind::Junk, "Temp", None, &report, &self.programs(), false)?;
            out.kept = record.bytes;
            out.skipped += record.items.iter().filter(|i| matches!(i.status, ItemStatus::Failed(_))).count();
        }
        Ok(out)
    }

    // ------------------------------------------------------------ Arranque, historial y avisos

    pub fn startup_entries(&self, programs: &[Program]) -> Vec<StartupEntry> {
        startup::entries(&self.p, programs)
    }

    pub fn set_startup_enabled(&self, entry: &StartupEntry, enabled: bool) -> Result<()> {
        startup::set_enabled(&self.p, entry, enabled)?;
        self.invalidate();
        Ok(())
    }

    /// Todo lo que se quitó alguna vez, lo último primero.
    pub fn history(&self) -> Vec<HistoryEvent> {
        history::load(&self.p)
    }

    /// La última versión publicada, si es más nueva que esta. En la demo nunca pregunta.
    pub fn check_update(&self) -> Result<Option<Release>> {
        if self.is_demo() { Ok(None) } else { update::check(&self.p) }
    }

    /// Espacio del disco de Windows.
    pub fn disk(&self) -> Option<DiskSpace> {
        self.p.sys.disk_space(&self.p.dirs.system_drive)
    }

    // ------------------------------------------------------------ Cuarentena

    pub fn records(&self) -> Vec<Record> {
        quarantine::list(&self.p)
    }

    pub fn restore(&self, record_id: &str) -> Result<RestoreReport> {
        let _lock = self.lock()?;
        let r = quarantine::restore(&self.p, record_id)?;
        self.invalidate();
        self.p.sys.notify_changes();
        Ok(r)
    }

    /// Vacía una entrada de la cuarentena.
    pub fn delete_record(&self, record_id: &str) -> Result<Emptied> {
        let _lock = self.lock()?;
        quarantine::delete(&self.p, record_id)
    }

    /// Vacía ahora lo que lleve más de `days` días.
    pub fn purge_older_than(&self, days: u32) -> Result<Emptied> {
        let _lock = self.lock()?;
        quarantine::purge_older_than(&self.p, days)
    }

    /// Avisa de lo caducado y vacía lo que ya se avisó hace un día. Para llamarlo al abrir.
    pub fn expire(&self, days: u32) -> Result<u64> {
        let _lock = self.lock()?;
        quarantine::expire(&self.p, days, Utc::now())
    }

    pub fn quarantine_bytes(&self) -> u64 {
        self.records().iter().filter(|r| !r.restored && !r.permanent).map(|r| r.bytes).sum()
    }

    // ------------------------------------------------------------ Modo cazador

    /// Programa al que pertenece un archivo, acceso directo o ejecutable.
    pub fn program_for_path(&self, programs: &[Program], path: &str) -> Option<usize> {
        let mut target = winpath::clean(path);
        let ext = winpath::extension(&target).unwrap_or_default();
        if ext == "lnk"
            && let Some(link) = crate::lnk::read(&self.p, &target) {
            if let Some(app) = link.app {
                return programs.iter().position(|p| p.store.as_ref().is_some_and(|s| s.family_name.eq_ignore_ascii_case(&app)));
            }
            if let Some(t) = link.target.or(link.working_dir) {
                target = self.p.expand_path(&t);
            }
        } else if ext == "url"
            && let Some(link) = crate::lnk::read_url(&self.p, &target) {
            // El icono de un juego: dice cuál es, o usa el dibujo de su programa.
            if let Some(game) = wait::launcher_game(&link.url)
                && let Some(i) = programs.iter().position(|p| wait::game_of(p).as_ref() == Some(&game)) {
                return Some(i);
            }
            if let Some(icon) = link.icon.filter(|i| winpath::extension(i).as_deref() == Some("exe")) {
                target = self.p.expand_path(&icon);
            }
        }
        let t = winpath::norm(&target);
        let mut best: Option<(usize, usize)> = None;
        for (i, prog) in programs.iter().enumerate() {
            let hosts = self.hosts(prog, programs).into_iter().filter(|h| h.owns(&t)).map(|h| h.dir);
            let store = [prog.install_location.clone().filter(|_| prog.is_store()), crate::store::home(&self.p, prog)].into_iter().flatten();
            for dir in self.program_dirs(prog, programs).into_iter().chain(hosts).chain(store) {
                let d = winpath::norm(&dir);
                if winpath::within_norm(&t, &d) && best.is_none_or(|(_, len)| d.len() > len) {
                    best = Some((i, d.len()));
                }
            }
        }
        best.map(|(i, _)| i)
    }

    /// Espera a que el usuario haga clic en una ventana y devuelve su proceso.
    pub fn pick_window(&self, timeout: Duration, cancel: &AtomicBool) -> Option<ProcessInfo> {
        self.p.sys.pick_window_process(timeout, cancel)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;

    use super::*;
    use crate::mem::{MemFs, MemRegistry, NullSystem};
    use crate::platform::{KnownDirs, RegValue};

    const USER: &str = r"C:\Users\Ana\AppData\Local\Foo\unins000.exe";
    const FILES: &str = r"C:\Program Files\Foo\unins000.exe";

    fn engine(asks_admin: bool) -> (Engine, Arc<NullSystem>) {
        let dirs = KnownDirs::standard("Ana");
        let sys = Arc::new(NullSystem::default());
        sys.asks_admin.store(asks_admin, Ordering::Relaxed);
        let fs = MemFs::new();
        fs.add_file(USER, 1, std::time::SystemTime::now()).add_file(FILES, 1, std::time::SystemTime::now());
        let p = Platform { reg: Arc::new(MemRegistry::new()), fs: Arc::new(fs), sys: sys.clone(), env: Arc::new(dirs.env_map()), dirs, demo: false };
        (Engine::new(p), sys)
    }

    fn program(hive: Hive, exe: &str) -> Program {
        Program {
            id: "x".into(),
            name: "Foo".into(),
            uninstall_string: Some(format!(r#""{exe}""#)),
            registry_key: Some(RegKeyRef::new(hive, r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Foo")),
            ..Default::default()
        }
    }

    /// Resultado y con qué permisos se intentó cada vez.
    fn run(asks_admin: bool, hive: Hive, exe: &str, admin: bool) -> (UninstallOutcome, Vec<bool>) {
        let (e, sys) = engine(asks_admin);
        let out = e.run_uninstaller(&program(hive, exe), false, admin, &AtomicBool::new(false)).unwrap();
        let calls = sys.calls.lock().unwrap().iter().filter(|c| c.starts_with("run")).map(|c| !c.starts_with("run-user")).collect();
        (out, calls)
    }

    const ROAMING: &str = r"C:\Users\Ana\AppData\Roaming";
    const LOCAL: &str = r"C:\Users\Ana\AppData\Local";

    /// Un equipo con estos programas (nombre, fabricante, carpeta) y estos archivos.
    fn pc(programs: &[(&str, &str, &str)], files: &[(&str, u64)]) -> Engine {
        let dirs = KnownDirs::standard("Ana");
        let (reg, fs, now) = (MemRegistry::new(), MemFs::new(), std::time::SystemTime::now());
        for (name, publisher, dir) in programs {
            let key = format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\{name}");
            for (value, data) in [("DisplayName", name.to_string()), ("Publisher", publisher.to_string()), ("InstallLocation", dir.to_string()), ("UninstallString", format!(r"{dir}\unins000.exe"))] {
                reg.put(Hive::LocalMachine, &key, RegValue::sz(value, &data));
            }
            fs.add_file(&format!(r"{dir}\unins000.exe"), 1, now);
        }
        for (path, size) in files {
            fs.add_file(path, *size, now);
        }
        Engine::new(Platform { reg: Arc::new(reg), fs: Arc::new(fs), sys: Arc::new(NullSystem::default()), env: Arc::new(dirs.env_map()), dirs, demo: false })
    }

    /// Lo que guarda fuera de su carpeta el programa `name`.
    fn data(e: &Engine, name: &str) -> Vec<(String, u64)> {
        let all = e.programs();
        let prog = all.iter().find(|p| p.name == name).expect("está");
        let out: Vec<_> = e.data(prog, &all).into_iter().map(|d| (d.path, d.bytes)).collect();
        assert_eq!(e.stats(prog, &all, &[], &UsageIndex::default()).data_bytes, Some(out.iter().map(|d| d.1).sum()));
        out
    }

    #[test]
    fn lo_que_guarda_cada_uno_fuera_de_su_carpeta() {
        let e = pc(
            &[("Discord", "Discord Inc.", r"C:\Users\Ana\AppData\Local\Discord"), ("Foo Player", "Foo", r"C:\Program Files\Foo Player"), ("Foo Editor", "Foo", r"C:\Program Files\Foo Editor")],
            &[
                (&format!(r"{LOCAL}\Discord\app\Discord.exe"), 90),
                (&format!(r"{ROAMING}\discord\Cache\uno"), 700),
                (&format!(r"{ROAMING}\discord\ajustes.json"), 5),
                // En la de temporales no se guarda nada.
                (&format!(r"{LOCAL}\Temp\Discord\x"), 40),
                (&format!(r"{ROAMING}\Foo Player\lista"), 90),
                (r"C:\ProgramData\Foo Player\datos", 60),
                // Del fabricante, y tiene dos programas: no se sabe de cuál es. Tampoco si solo se le parece.
                (&format!(r"{ROAMING}\Foo\comun"), 1000),
                (&format!(r"{ROAMING}\Foo Player Deluxe\x"), 2000),
                // Vacía: no hay nada que contar.
                (&format!(r"{LOCAL}\Foo Editor\nada"), 0),
            ],
        );
        assert_eq!(data(&e, "Discord"), [(format!(r"{ROAMING}\discord"), 705)]);
        assert_eq!(data(&e, "Foo Player"), [(format!(r"{ROAMING}\Foo Player"), 90), (r"C:\ProgramData\Foo Player".to_string(), 60)]);
        assert_eq!(data(&e, "Foo Editor"), []);
        // Una carpeta dentro de otra suya se cuenta una vez, y su propia carpeta no cuenta.
        let home = format!(r"{LOCAL}\Kingsoft\WPS Office\12.2");
        let e = pc(&[("WPS Office", "Kingsoft Corp.", &home)], &[(&format!(r"{ROAMING}\Kingsoft\WPS Office\x"), 100), (&format!(r"{ROAMING}\Kingsoft\office6\y"), 50), (&format!(r"{LOCAL}\Kingsoft\WPS Cloud\z"), 8), (&format!(r"{home}\wps.exe"), 900)]);
        assert_eq!(data(&e, "WPS Office"), [(format!(r"{ROAMING}\Kingsoft"), 150), (format!(r"{LOCAL}\Kingsoft"), 8)]);
    }

    #[test]
    fn lo_de_otro_que_vive_dentro_no_se_cuenta() {
        // Su propia carpeta y la de una app web, dentro de lo que guarda.
        let exe = format!(r"{LOCAL}\Acme Browser\Application\browser.exe");
        let inside = format!(r"{LOCAL}\Acme Browser\User Data\Default\Web Applications\_crx_abcdef");
        let e = pc(
            &[("Acme Browser", "Acme", &format!(r"{LOCAL}\Acme Browser\Application")), ("Notas Rosas", "Acme", &inside), ("Acme Suite", "Acme", r"C:\ProgramData\Acme")],
            &[
                (&exe, 200),
                (&format!(r"{LOCAL}\Acme Browser\User Data\Default\historial"), 50),
                (&format!(r"{inside}\Notas Rosas.ico"), 7),
                // Se llama como él, pero está en la carpeta de otro programa: es una pieza de ese.
                (r"C:\ProgramData\Acme\Acme Browser\pieza", 3000),
            ],
        );
        let key = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Notas Rosas";
        for (name, text) in [("UninstallString", format!(r#""{exe}" --profile-directory=Default --uninstall-app-id=abcdef"#)), ("DisplayIcon", format!(r"{inside}\Notas Rosas.ico"))] {
            e.p.reg.set_value(Hive::LocalMachine, key, &RegValue::sz(name, &text)).unwrap();
        }
        assert_eq!(data(&e, "Acme Browser"), [(format!(r"{LOCAL}\Acme Browser"), 50)]);
        let all = e.programs();
        let browser = all.iter().find(|p| p.name == "Acme Browser").unwrap();
        assert_eq!(e.size(browser, &all), Some(201));
        assert_eq!(data(&e, "Notas Rosas"), []);
        assert_eq!(e.size(all.iter().find(|p| p.name == "Notas Rosas").unwrap(), &all), Some(8));
    }

    #[test]
    fn lo_de_una_app_de_la_store_esta_en_su_paquete() {
        let family = "SpotifyAB.SpotifyMusic_zpdnekdrzrea0";
        let e = pc(&[], &[(&format!(r"{LOCAL}\Packages\{family}\LocalCache\x"), 400), (&format!(r"{ROAMING}\Spotify\otro"), 9)]);
        let mut app = Program { id: "s".into(), name: "Spotify".into(), source: ProgramSource::Store, ..Default::default() };
        app.store = Some(StoreInfo { family_name: family.into(), full_name: "SpotifyAB.SpotifyMusic_1.2_x64__zpdnekdrzrea0".into() });
        let got = |app: &Program| e.data(app, std::slice::from_ref(app)).into_iter().map(|d| (d.path, d.bytes)).collect::<Vec<_>>();
        assert_eq!(got(&app), [(format!(r"{LOCAL}\Packages\{family}"), 400)]);
        app.store.as_mut().unwrap().family_name = "Otra_123".into();
        assert_eq!(got(&app), []);
        // El mismo programa, también en su versión de siempre: lo de cada uno está en su sitio.
        let classic = Program { id: "c".into(), name: "Spotify".into(), install_location: Some(format!(r"{LOCAL}\Spotify")), ..Default::default() };
        assert_eq!(e.data(&classic, &[classic.clone(), app])[0].path, format!(r"{ROAMING}\Spotify"));
    }

    #[test]
    fn a_cada_desinstalador_sus_permisos() {
        let done = UninstallOutcome::Finished { exit_code: Some(0) };
        // De todo el equipo: su orden solo la escribe un administrador.
        assert_eq!(run(false, Hive::LocalMachine, FILES, false), (done.clone(), vec![true]));
        // Solo del usuario: con los permisos del usuario.
        assert_eq!(run(false, Hive::CurrentUser, USER, false), (done.clone(), vec![false]));
        // Pide permisos y su archivo solo lo cambian los administradores: se le dan.
        assert_eq!(run(true, Hive::CurrentUser, FILES, false), (done.clone(), vec![false, true]));
        // Pide permisos desde una carpeta donde escribe cualquiera: decide la persona.
        assert_eq!(run(true, Hive::CurrentUser, USER, false), (UninstallOutcome::NeedsAdmin { exe: USER.into() }, vec![false]));
        assert_eq!(run(true, Hive::CurrentUser, USER, true), (done, vec![true]));
    }

    #[test]
    fn lo_que_se_quedo_se_quita_despues() {
        let key = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Foo";
        let dirs = KnownDirs::standard("Ana");
        let (reg, fs) = (Arc::new(MemRegistry::new()), Arc::new(MemFs::new()));
        let left = r"C:\Users\Ana\AppData\Local\Foo\datos.bin";
        fs.add_file(left, 5, std::time::SystemTime::now()).add_file(FILES, 1, std::time::SystemTime::now());
        let p = Platform { reg: reg.clone(), fs: fs.clone(), sys: Arc::new(NullSystem::default()), env: Arc::new(dirs.env_map()), dirs, demo: false };
        let e = Engine::new(p);
        let folder = winpath::parent(left).unwrap();
        let thing = Leftover { id: 0, kind: LeftoverKind::Folder, target: Target::Path { path: folder.clone(), is_dir: true }, confidence: Confidence::Medium, evidence: Vec::new(), size: 5, user_data: false, personal: None, owner: Some("Foo".into()), selected: true };
        let report = ScanReport { items: vec![thing], ..Default::default() };

        // Se ha vuelto a instalar ahí mismo: ya no es una sobra.
        reg.put(Hive::LocalMachine, key, RegValue::sz("DisplayName", "Foo")).put(Hive::LocalMachine, key, RegValue::sz("UninstallString", FILES)).put(Hive::LocalMachine, key, RegValue::sz("InstallLocation", &folder));
        let prog = e.programs().into_iter().find(|p| p.name == "Foo").unwrap();
        assert_eq!(e.execute_rest(&prog, &report, false).unwrap().failed().len(), 1);
        assert!(e.p.fs.exists(left));

        // Solo queda su línea en la lista de Windows, sin nada detrás: eso no protege sus restos.
        reg.put(Hive::LocalMachine, key, RegValue::sz("UninstallString", r"C:\Vieja\unins000.exe")).put(Hive::LocalMachine, key, RegValue::sz("InstallLocation", r"C:\Vieja"));
        e.invalidate();
        assert!(e.programs().iter().any(|p| p.id == prog.id && p.is_broken));
        let rec = e.execute_rest(&prog, &report, false).unwrap();
        assert_eq!((rec.failed().len(), rec.items.len(), rec.program_name.as_str()), (0, 1, "Foo"));
        assert!(!e.p.fs.exists(left));
        assert_eq!(e.history()[0].name, "Foo");
    }

    #[test]
    fn si_no_hay_puntos_de_restauracion_se_sabe_sin_pedirlos() {
        let (e, sys) = engine(false);
        let prog = program(Hive::LocalMachine, FILES);
        e.look_restore_points();
        assert_eq!(e.no_restore_points(), None);
        sys.no_points.store(true, Ordering::Relaxed);
        let copy = e.clone();
        e.look_restore_points();
        assert_eq!(copy.no_restore_points(), Some(crate::platform::PROTECTION_OFF), "lo saben todas las copias");
        assert_eq!(e.create_restore_point(&prog).unwrap_err().to_string(), crate::platform::PROTECTION_OFF);
        assert!(sys.calls.lock().unwrap().iter().all(|l| !l.starts_with("restore-point")), "a Windows no se le pide ninguno");
        // La encienden sin cerrar Raíz.
        sys.no_points.store(false, Ordering::Relaxed);
        copy.create_restore_point(&prog).unwrap();
        assert_eq!(e.no_restore_points(), None);
    }

    /// Las apps de la Store se miden, se ven abiertas y cuentan lo que liberan. Los juegos de Xbox
    /// también, aunque estén detrás de un enlace.
    #[test]
    fn las_apps_de_la_store_ocupan_y_liberan() {
        const REAL: &str = r"C:\XboxGames\Carreras\Content";
        let t = std::time::SystemTime::now();
        let dirs = KnownDirs::standard("Ana");
        let fs = MemFs::new();
        fs.add_file(r"C:\Program Files\WindowsApps\Chat\chat.exe", 700, t)
            .add_file(&format!(r"{REAL}\juego.exe"), 9000, t)
            .add_file(r"C:\Users\Ana\AppData\Local\Packages\Carreras_abc\LocalCache\pistas.bin", 5000, t)
            .add_link_to(r"C:\Program Files\WindowsApps\Carreras", REAL, t)
            .add_link(r"C:\Program Files\WindowsApps\Rota", t);
        let e = Engine::new(Platform { reg: Arc::new(MemRegistry::new()), fs: Arc::new(fs), sys: Arc::new(NullSystem::default()), env: Arc::new(dirs.env_map()), dirs, demo: false });
        let app = |name: &str| Program {
            id: format!("store:{name}"),
            name: name.into(),
            source: ProgramSource::Store,
            install_location: Some(format!(r"C:\Program Files\WindowsApps\{name}")),
            store: Some(StoreInfo { full_name: format!("{name}_1_x64__abc"), family_name: format!("{name}_abc") }),
            ..Default::default()
        };
        let all = [app("Chat"), app("Carreras"), app("Rota"), app("NoEsta")];
        assert_eq!(all.each_ref().map(|p| e.size(p, &all)), [Some(700), Some(9000), None, None]);
        let procs = [ProcessInfo { pid: 7, name: "juego.exe".into(), exe: Some(format!(r"{REAL}\juego.exe")), memory: 5 }];
        let usage = e.usage_index();
        assert_eq!(all.each_ref().map(|p| e.activity(p, &all, &procs, &usage).running_processes), [0, 1, 0, 0]);
        // Son de Windows: se miden, pero nunca se ofrece quitar nada de ahí.
        assert!(e.program_dirs(&all[1], &all).is_empty());
        let anchors = e.prepare(&all[1]);
        assert_eq!(anchors.size_before, 14_000, "con lo que guarda, que Windows borra también");
        let after = || {
            let r = e.scan(&all[1], &anchors, ScanMode::AfterUninstall, &|_| {});
            (r.uninstaller_bytes, r.left_bytes)
        };
        assert_eq!(after(), (0, 9000), "sigue ahí: no se ha liberado nada");
        for dir in [REAL, r"C:\Program Files\WindowsApps\Carreras", r"C:\Users\Ana\AppData\Local\Packages\Carreras_abc"] {
            e.p.fs.remove_dir_all(dir).unwrap();
        }
        assert_eq!(after(), (14_000, 0));
        // Lo del usuario, que Raíz devuelve: ocupa, y no son los archivos de la app.
        let kept = r"C:\Users\Ana\AppData\Local\Packages\Carreras_abc\LocalState";
        e.p.fs.create_dir_all(kept).unwrap();
        e.p.fs.write_file(&format!(r"{kept}\mis-pistas.txt"), &[b'x'; 40]).unwrap();
        assert_eq!(after(), (13_960, 0));
    }

    /// Una app de la Store se reconoce por su ejecutable y por su icono del escritorio, que no lleva
    /// ninguna ruta. Windows lo deja roto al quitarla: también es un resto.
    #[test]
    fn el_icono_de_una_app_de_la_store() {
        let (dirs, fs, t) = (KnownDirs::standard("Ana"), MemFs::new(), std::time::SystemTime::now());
        let icon = |name: &str| format!(r"C:\Users\Ana\Desktop\{name}.lnk");
        for name in ["Chat", "Otra", "NoEsta"] {
            fs.add_file_bytes(&icon(name), crate::lnk::build_app(&format!("Acme.{name}_cv1g1gvanyjgm!App")), t);
        }
        fs.add_file(r"C:\Program Files\WindowsApps\Chat\chat.exe", 1, t);
        let e = Engine::new(Platform { reg: Arc::new(MemRegistry::new()), fs: Arc::new(fs), sys: Arc::new(NullSystem::default()), env: Arc::new(dirs.env_map()), dirs, demo: false });
        let app = |name: &str| Program {
            id: format!("store:{name}"),
            name: name.into(),
            source: ProgramSource::Store,
            install_location: Some(format!(r"C:\Program Files\WindowsApps\{name}")),
            store: Some(StoreInfo { full_name: format!("Acme.{name}_1_x64__cv1g1gvanyjgm"), family_name: format!("Acme.{name}_CV1G1GVANYJGM") }),
            ..Default::default()
        };
        let all = [app("Chat"), app("Otra")];
        assert_eq!([&icon("Chat"), &icon("Otra"), &icon("NoEsta"), r"C:\Program Files\WindowsApps\Chat\chat.exe", r"C:\Program Files\WindowsApps\x.exe"].map(|f| e.program_for_path(&all, f)), [Some(0), Some(1), None, Some(0), None]);
        let r = e.scan(&all[0], &e.prepare(&all[0]), ScanMode::Forced, &|_| {});
        assert_eq!(r.items.iter().map(|i| (i.location(), i.selected)).collect::<Vec<_>>(), [(icon("Chat"), true)]);
    }

    /// Windows no borra los archivos de una app mientras la tenga alguien, y cuenta también las
    /// cuentas que ya no existen. Lo que es de todo el equipo se queda si la usa otra cuenta.
    #[test]
    fn de_una_app_de_la_store_se_van_los_archivos_si_nadie_mas_la_usa() {
        let (ana, bob, old) = ("S-1-5-21-7-1001", "S-1-5-21-7-1002", "S-1-5-21-9-1000");
        let run = |having: Option<Vec<&str>>, me: Option<&str>| {
            let (dirs, reg, fs, t) = (KnownDirs::standard("Ana"), MemRegistry::new(), MemFs::new(), std::time::SystemTime::now());
            fs.add_file(r"C:\Program Files\WindowsApps\Clipper\clip.exe", 700, t).add_dir(r"C:\Users\Ana", t).add_dir(r"C:\Users\Bob", t);
            fs.add_file(r"C:\ProgramData\Clipper Studio\comun.db", 5, t).add_file(r"C:\Users\Ana\AppData\Local\Clipper Studio\mio.db", 5, t);
            for (sid, name) in [(ana, "Ana"), (bob, "Bob")] {
                reg.put(Hive::LocalMachine, &format!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList\{sid}"), RegValue::sz("ProfileImagePath", &format!(r"C:\Users\{name}")));
            }
            for hive in [Hive::LocalMachine, Hive::CurrentUser] {
                reg.put(hive, r"SOFTWARE\Clipper Studio", RegValue::sz("Idioma", "es"));
            }
            let sys = Arc::new(NullSystem { store_users: having.map(|l| l.iter().map(|s| s.to_string()).collect()), sid: std::sync::Mutex::new(me.map(str::to_string)), ..Default::default() });
            let e = Engine::new(Platform { reg: Arc::new(reg), fs: Arc::new(fs), sys: sys.clone(), env: Arc::new(dirs.env_map()), dirs, demo: false });
            let app = Program {
                id: "store:clip".into(),
                name: "Clipper Studio".into(),
                source: ProgramSource::Store,
                install_location: Some(r"C:\Program Files\WindowsApps\Clipper".into()),
                store: Some(StoreInfo { full_name: "Clipper_1_x64__abc".into(), family_name: "Clipper_abc".into() }),
                ..Default::default()
            };
            let anchors = e.prepare(&app);
            e.run_uninstaller(&app, true, false, &AtomicBool::new(false)).unwrap();
            let r = e.scan(&app, &anchors, ScanMode::AfterUninstall, &|_| {});
            let last = sys.calls.lock().unwrap().iter().any(|c| c.starts_with("store-remove-last "));
            assert_eq!(r.left_bytes, 700, "el Windows de mentira no borra nada");
            let found: Vec<String> = r.items.iter().map(|i| i.location()).collect();
            for (place, common) in [(r"C:\ProgramData\Clipper Studio", true), (r"HKLM\SOFTWARE\Clipper Studio", true), (r"C:\Users\Ana\AppData\Local\Clipper Studio", false), (r"HKCU\SOFTWARE\Clipper Studio", false)] {
                let kept = r.excluded.iter().any(|x| x.location.eq_ignore_ascii_case(place) && x.reason == ExcludeReason::OtherAccount);
                assert_eq!((found.iter().any(|f| f.eq_ignore_ascii_case(place)), kept), (last || !common, common && !last), "{place}: {found:?} {:?}", r.excluded);
            }
            // Con mi versión ya borrada del disco, lo que es de todos se sigue quedando, y se dice.
            let gone = ScanReport { left_bytes: 0, ..r.clone() }.stays();
            assert_eq!(gone, if last { Stays::Nothing } else { Stays::Common });
            (last, r.stays())
        };
        assert_eq!(run(Some(vec![ana]), Some(ana)), (true, Stays::Files));
        assert_eq!(run(Some(vec![old, ana]), Some("s-1-5-21-7-1001")), (true, Stays::Files), "la otra cuenta ya no existe");
        assert_eq!(run(Some(vec![]), None), (true, Stays::Files), "no la tiene nadie");
        assert_eq!(run(Some(vec![bob, ana]), Some(ana)), (false, Stays::OtherAccount), "la usa Bob: se la queda, y se dice");
        assert_eq!(run(Some(vec!["S-1-5-18", ana]), Some(ana)), (false, Stays::OtherAccount), "ni idea de quién es: no se toca");
        assert_eq!(run(None, Some(ana)), (false, Stays::Files), "Windows no lo quiere decir");
        assert_eq!(run(Some(vec![ana]), None), (false, Stays::Files), "no se sabe quién mira");
    }

    #[test]
    fn el_icono_que_no_se_dice_se_busca() {
        let (dirs, reg, fs, t) = (KnownDirs::standard("Ana"), MemRegistry::new(), MemFs::new(), std::time::SystemTime::now());
        for (file, size) in [("unins000.exe", 90), ("grande.exe", 80), ("FooPlayer.exe", 5), ("leeme.txt", 99), (r"bin\foo.exe", 6), (r"datos\otro.exe", 70)] {
            fs.add_file(&format!(r"C:\Program Files\Foo\{file}"), size, t);
        }
        fs.add_file(r"C:\Program Files\Bar\uno.exe", 1, t).add_file(r"C:\Program Files\Bar\dos.exe", 2, t);
        reg.put(Hive::LocalMachine, r"SOFTWARE\Classes\Installer\Products\68AB67CA330133017706CB5110E47A00", RegValue::sz("ProductIcon", r"C:\Windows\Installer\x.ico"));
        let e = Engine::new(Platform { reg: Arc::new(reg), fs: Arc::new(fs), sys: Arc::new(NullSystem::default()), env: Arc::new(dirs.env_map()), dirs, demo: false });
        let at = |name: &str, dir: &str| Program { id: name.into(), name: name.into(), install_location: Some(dir.into()), ..Default::default() };
        assert_eq!(e.main_exe(&at("Foo Player 2", r"C:\Program Files\Foo")).as_deref(), Some(r"C:\Program Files\Foo\bin\foo.exe"), "se llama como él, y es el mayor de los dos");
        assert_eq!(e.main_exe(&at("Bar", r"C:\Program Files\Bar")).as_deref(), Some(r"C:\Program Files\Bar\dos.exe"));
        // Un sitio que no es suyo no dice nada.
        assert_eq!(e.main_exe(&at("Mala", r"C:\Program Files")), None);
        let msi = Program { msi_product_code: Some("{AC76BA86-1033-1033-7760-BC15014EA700}".into()), ..at("Msi", "") };
        assert_eq!(e.msi_icon(&msi).as_deref(), Some(r"C:\Windows\Installer\x.ico"));
        assert_eq!(e.msi_icon(&at("Foo", "")), None);
    }

    /// Python y el SDK de Windows solo dicen dónde está la copia de su instalador: lo que ocupan
    /// es lo que declaran, y lo que se gana al quitarlos, lo que crece el sitio libre.
    #[test]
    fn lo_que_no_dice_donde_vive_tambien_ocupa() {
        const SETUP: &str = r"C:\ProgramData\Package Cache\{5a1b}\python-3.12.exe";
        let (dirs, fs, sys, t) = (KnownDirs::standard("Ana"), MemFs::new(), Arc::new(NullSystem::default()), std::time::SystemTime::now());
        fs.add_file(SETUP, 30, t).add_file(r"C:\Program Files\Foo\foo.exe", 30, t);
        let e = Engine::new(Platform { reg: Arc::new(MemRegistry::new()), fs: Arc::new(fs), sys: sys.clone(), env: Arc::new(dirs.env_map()), dirs, demo: false });
        let app = |id: &str, exe: &str, size: Option<u64>| Program { id: id.into(), name: id.into(), uninstall_string: Some(format!("\"{exe}\" /uninstall")), estimated_size: size, ..Default::default() };
        let all = [app("Python 3.12", SETUP, Some(900)), app("Pequeño", SETUP, Some(5)), app("Foo", r"C:\Program Files\Foo\foo.exe", Some(900)), app("Sin nada", r"C:\Program Files\Bar\x.exe", None)];
        assert_eq!(all.each_ref().map(|p| e.size(p, std::slice::from_ref(p))), [Some(900), Some(30), Some(30), None]);
        let gained = |p: &Program, before: u64, after: u64| {
            let disk = |free| *sys.disk.lock().unwrap() = Some(DiskSpace { total: 10_000, free });
            disk(before);
            let a = e.prepare(p);
            disk(after);
            e.scan(p, &a, ScanMode::AfterUninstall, &|_| {}).uninstaller_bytes
        };
        assert_eq!(gained(&all[0], 1000, 1600), 600);
        assert_eq!(gained(&all[0], 1000, 9000), 900, "no más de lo que dice ocupar");
        assert_eq!(gained(&all[0], 1000, 400), 0);
        assert_eq!(gained(&all[2], 1000, 1600), 0, "su carpeta sigue ahí");
    }

    // ------------------------------------------------------------ Uso

    fn age(t: Option<chrono::DateTime<Utc>>) -> Option<i64> {
        t.map(|t| (Utc::now() - t).num_days())
    }

    /// Equipo con Foo y Bar (los dos con `tool.exe`), una app web de Chrome y Prefetch.
    fn usage_machine(track: bool) -> (Engine, Vec<Program>) {
        let dirs = KnownDirs::standard("Ana");
        let reg = Arc::new(MemRegistry::new());
        let fs = MemFs::new();
        let now = std::time::SystemTime::now();
        let day = |d: u64| now - Duration::from_secs(d * 86_400);
        for f in ["Foo\\foo.exe", "Foo\\tool.exe", "Foo\\setup.exe", "Foo\\unins000.exe", "Bar\\bar.exe", "Bar\\bin\\tool.exe"] {
            fs.add_file(&format!(r"C:\Program Files\{f}"), 1, now);
        }
        fs.add_file(r"C:\Program Files\Google\Chrome\Application\chrome.exe", 1, now);
        fs.add_file(r"C:\Users\Ana\AppData\Local\Google\Chrome\User Data\Default\Web Applications\_crx_abc\app.ico", 1, now);
        for f in [r"Foo Setup\quitar.exe", r"Foo Setup\bin\foo.exe", r"Steam\steamapps\common\Viejo\mods\uno.pak"] {
            fs.add_file(&format!(r"C:\Program Files\{f}"), 1, day(900));
        }
        for (f, d) in [("FOO.EXE", 40), ("TOOL.EXE", 1), ("SETUP.EXE", 0), ("BAR.EXE", 400)] {
            fs.add_file(&format!(r"C:\Windows\Prefetch\{f}-1A2B3C4D.pf"), 1, day(d));
        }
        let un = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
        for (key, name, loc) in [("Foo", "Foo", r"C:\Program Files\Foo"), ("Bar", "Bar", r"C:\Program Files\Bar")] {
            reg.put(Hive::LocalMachine, &format!(r"{un}\{key}"), RegValue::sz("DisplayName", name));
            reg.put(Hive::LocalMachine, &format!(r"{un}\{key}"), RegValue::sz("InstallLocation", loc));
        }
        let app = format!(r"{un}\chrome-abc");
        reg.put(Hive::LocalMachine, &app, RegValue::sz("DisplayName", "Mi app"));
        reg.put(Hive::LocalMachine, &app, RegValue::sz("UninstallString", r#""C:\Program Files\Google\Chrome\Application\chrome.exe" --uninstall-app-id=abc"#));
        reg.put(Hive::LocalMachine, &app, RegValue::sz("DisplayIcon", r"C:\Users\Ana\AppData\Local\Google\Chrome\User Data\Default\Web Applications\_crx_abc\app.ico"));
        // Chrome se usó hoy, y una app de la Store hace 3 días.
        let ua = r"Software\Microsoft\Windows\CurrentVersion\Explorer\UserAssist\{CEBFF5CD-ACE2-4F4F-9178-9926F41749EA}\Count";
        for (name, d) in [(r"C:\Program Files\Google\Chrome\Application\chrome.exe", 0), ("Fam_abc!App", 3)] {
            let mut data = vec![0u8; 72];
            data[60..68].copy_from_slice(&crate::usage::utc_to_filetime(Utc::now() - chrono::Duration::days(d)).to_le_bytes());
            reg.put(Hive::CurrentUser, ua, RegValue::binary(&crate::usage::rot13(name), &data));
        }
        if !track {
            reg.put(Hive::CurrentUser, r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced", RegValue::dword("Start_TrackProgs", 0));
        }
        let p = Platform { reg, fs: Arc::new(fs), sys: Arc::new(NullSystem::default()), env: Arc::new(dirs.env_map()), dirs, demo: false };
        let e = Engine::new(p);
        let mut progs = e.programs();
        progs.push(Program { id: "store:fam".into(), name: "Tienda".into(), source: ProgramSource::Store, store: Some(StoreInfo { full_name: "Fam_1_x64__abc".into(), family_name: "FAM_abc".into() }), ..Default::default() });
        (e, progs)
    }

    #[test]
    fn el_uso_sale_de_prefetch_sin_confundir_programas() {
        let (e, progs) = usage_machine(true);
        let usage = e.usage_index();
        assert!(usage.tracking);
        let last = |name: &str| age(e.stats(progs.iter().find(|p| p.name == name).unwrap(), &progs, &[], &usage).last_used);
        // `tool.exe` lo llevan Foo y Bar: no es de ninguno. `setup.exe` y `unins000.exe` son genéricos.
        assert_eq!(last("Foo"), Some(40));
        assert_eq!(last("Bar"), Some(400));
        // Cada uno de los dos solo vale si el otro no lo comparte (con uno solo, sí contaría).
        let solo = [progs[1].clone()];
        e.invalidate();
        assert_eq!(age(e.stats(&solo[0], &solo, &[], &usage).last_used), Some(1));
        // Un programa que no está en la lista que se da no tiene lista de ejecutables: sin Prefetch.
        e.invalidate();
        assert_eq!(e.stats(&solo[0], &[], &[], &usage).last_used, None);
    }

    /// Windows no apunta lo que abre Steam; Steam sí, lleve o no la cuenta Windows.
    #[test]
    fn de_un_juego_de_steam_lo_dice_steam() {
        for tracking in [true, false] {
            let (e, mut progs) = usage_machine(tracking);
            let steam = r"C:\Program Files (x86)\Steam";
            let put = |path: &str, text: &str| {
                e.p.fs.create_dir_all(&winpath::parent(path).unwrap()).unwrap();
                e.p.fs.write_file(path, text.as_bytes()).unwrap();
            };
            put(&format!(r"{steam}\steam.exe"), "x");
            e.p.reg.set_value(Hive::LocalMachine, r"SOFTWARE\WOW6432Node\Valve\Steam", &RegValue::sz("InstallPath", steam)).unwrap();
            let days = |n: i64| (Utc::now() - chrono::Duration::days(n)).timestamp();
            for (id, folder, at) in [(1, "Viejo", days(300)), (2, "Nunca", 0), (3, "Mañana", days(-9))] {
                put(&format!(r"{steam}\steamapps\appmanifest_{id}.acf"), &format!(r#""AppState" {{ "appid" "{id}" "installdir" "{folder}" "StateFlags" "4" "LastPlayed" "{at}" }}"#));
                let dir = format!(r"{steam}\steamapps\common\{folder}");
                put(&format!(r"{dir}\juego.exe"), "x");
                progs.push(Program { id: folder.into(), name: folder.into(), install_location: Some(dir), ..Default::default() });
            }
            progs.push(Program { id: "steam".into(), name: "Steam".into(), install_location: Some(steam.into()), ..Default::default() });
            e.invalidate();
            let usage = e.usage_index();
            assert_eq!(usage.tracking, tracking);
            let last = |id: &str| age(e.stats(progs.iter().find(|p| p.id == id).unwrap(), &progs, &[], &usage).last_used);
            assert_eq!((last("Viejo"), last("Nunca"), last("Mañana")), (Some(300), None, None));
            assert_eq!(last("steam"), None, "la partida es del juego, no del programa que lo lleva dentro");
        }
    }

    /// Steam recuerda la última partida aunque se quite el juego. Si hoy se ha vuelto a instalar, no está olvidado.
    #[test]
    fn el_que_se_acaba_de_instalar_otra_vez_no_esta_olvidado() {
        let (e, mut progs) = usage_machine(true);
        // Uno que sigue donde siempre, y otro que ha estrenado carpeta aunque la de su desinstalador sea la de antes.
        for (id, dir) in [("de siempre", r"C:\Program Files\Foo Setup"), ("a medias", r"C:\Program Files\Foo")] {
            progs.push(Program { id: id.into(), name: "Foo Setup".into(), install_location: Some(dir.into()), uninstall_string: Some(r"C:\Program Files\Foo Setup\quitar.exe".into()), ..Default::default() });
        }
        let (day, usage) = (|n: i64| Utc::now() - chrono::Duration::days(n), e.usage_index());
        let stats = |who: &str| {
            let p = progs.iter().find(|p| p.name == who || p.id == who).unwrap();
            let s = e.activity(p, std::slice::from_ref(p), &[], &usage);
            (age(s.here_since), room::is_forgotten(p, &ProgramStats { last_used: Some(day(700)), ..s }))
        };
        assert_eq!((stats("Bar"), stats("Tienda"), stats("de siempre"), stats("a medias")), ((Some(0), false), (None, true), (Some(900), true), (Some(0), false)));
        // La carpeta de una app de la Store es otra con cada versión: cuenta la de sus datos.
        e.p.fs.create_dir_all(r"C:\Users\Ana\AppData\Local\Packages\FAM_abc").unwrap();
        assert_eq!(stats("Tienda"), (Some(0), false));
    }

    /// Al quitar un juego, Steam deja en su carpeta lo que no puso él, como los mods. Si se instala otra vez encima, la carpeta
    /// sigue teniendo la fecha de antes, pero Steam dice que lo acaba de bajar entero.
    #[test]
    fn el_juego_que_vuelve_a_su_carpeta_de_antes_no_esta_olvidado() {
        let (e, _) = usage_machine(true);
        let steam = r"C:\Program Files\Steam";
        e.p.reg.set_value(Hive::LocalMachine, r"SOFTWARE\WOW6432Node\Valve\Steam", &RegValue::sz("InstallPath", steam)).unwrap();
        let game = Program { id: "v".into(), name: "Viejo".into(), install_location: Some(format!(r"{steam}\steamapps\common\Viejo")), uninstall_string: Some(format!(r#""{steam}\steam.exe" steam://uninstall/1"#)), ..Default::default() };
        let other = Program { id: "o".into(), name: "Foo Setup".into(), install_location: Some(r"C:\Program Files\Foo Setup".into()), ..Default::default() };
        let at = |days: i64| (Utc::now() - chrono::Duration::days(days)).timestamp();
        let stats = |got: u32| {
            let note = format!(r#""AppState" {{ "appid" "1" "installdir" "Viejo" "LastPlayed" "{}" "LastUpdated" "{}" "SizeOnDisk" "1000" "BytesDownloaded" "{got}" }}"#, at(700), at(2));
            e.p.fs.write_file(&format!(r"{steam}\steamapps\appmanifest_1.acf"), note.as_bytes()).unwrap();
            e.invalidate();
            let s = |p: &Program| e.activity(p, &[game.clone(), other.clone()], &[], &e.usage_index());
            assert_eq!(age(s(&other).here_since), Some(900), "lo que dice Steam es del juego");
            let s = s(&game);
            (age(s.last_used), age(s.here_since), room::is_forgotten(&game, &s))
        };
        assert_eq!(stats(20), (Some(700), Some(900), true), "solo se ha actualizado");
        assert_eq!(stats(600), (Some(700), Some(2), false), "se ha bajado entero");
    }

    #[test]
    fn las_apps_de_la_tienda_van_por_familia_y_las_web_no_tienen_datos() {
        let (e, progs) = usage_machine(true);
        let usage = e.usage_index();
        let stats = |name: &str| e.stats(progs.iter().find(|p| p.name == name).unwrap(), &progs, &[], &usage);
        assert_eq!(age(stats("Tienda").last_used), Some(3));
        let web = stats("Mi app");
        assert_eq!(web.last_used, None, "Chrome se usó hoy, pero la app web no es Chrome");
        assert!(web.size_bytes.is_some_and(|s| s <= 1), "ni mide la carpeta del navegador");
    }

    /// Steam vive en la misma carpeta que sus juegos: se mide sin ellos, y se avisa.
    #[test]
    fn un_programa_con_otros_dentro() {
        let e = Engine::demo();
        let progs = e.programs();
        let find = |name: &str| progs.iter().find(|p| p.name == name).unwrap();
        let (steam, game) = (find("Steam"), find("Hollow Grove"));
        assert!(e.program_dirs(steam, &progs).is_empty(), "nunca se borra la carpeta de los juegos");
        let usage = e.usage_index();
        let procs = e.processes();
        let s = e.stats(steam, &progs, &procs, &usage);
        let all = e.p.fs.dir_size(r"C:\Program Files (x86)\Steam");
        let hollow = e.stats(game, &progs, &procs, &usage).size_bytes.unwrap();
        assert_eq!(s.size_bytes, Some(all - hollow));
        assert!(s.running_processes > 0 && s.autostart && s.last_used.is_some());

        let a = e.prepare(steam);
        assert_eq!(a.guests.iter().map(|(_, n)| n.as_str()).collect::<Vec<_>>(), ["Hollow Grove"]);
        assert_eq!(e.blocking_processes(steam, &a).iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["steam.exe"]);
        assert!(e.prepare(game).guests.is_empty());
        let at = |path: &str| e.program_for_path(&progs, path).map(|i| progs[i].name.as_str());
        assert_eq!(at(r"C:\Program Files (x86)\Steam\steam.exe"), Some("Steam"));
        assert_eq!(at(r"C:\Program Files (x86)\Steam\steamapps\common\Hollow Grove\HollowGrove.exe"), Some("Hollow Grove"));
        // Sus iconos del escritorio no son `.lnk`.
        let icon = |url: &str, icon: &str| {
            let path = r"C:\Users\Ana\Desktop\Juego.url";
            e.p.fs.write_file(path, format!("[InternetShortcut]\r\nURL={url}\r\nIconFile={icon}\r\n").as_bytes()).unwrap();
            at(path)
        };
        let ico = r"C:\Program Files (x86)\Steam\steam\games\e1f4c0b8a3d27690.ico";
        assert_eq!(icon("steam://rungameid/1234560", ico), Some("Hollow Grove"));
        assert_eq!(icon("steam://launch/1234560/dialog", ""), Some("Hollow Grove"));
        assert_eq!(icon("steam://rungameid/99", ico), None, "un juego que ya no está no es Steam");
        assert_eq!(icon("com.epicgames.launcher://apps/x", r"C:\Program Files (x86)\Steam\steamapps\common\Hollow Grove\HollowGrove.exe"), Some("Hollow Grove"));
        assert_eq!(icon("https://example.com", ico), None);
    }

    /// Lo del usuario que se podría borrar con el programa se avisa antes: después no hay vuelta atrás.
    #[test]
    fn avisa_de_lo_tuyo_que_se_iria_con_el() {
        let e = Engine::demo();
        let (progs, apps) = (e.programs(), e.store_programs());
        let find = |name: &str| progs.iter().find(|p| p.name == name).unwrap();
        let (app, steam, game) = (&apps[0], find("Steam"), find("Hollow Grove"));
        let put = |path: &str| {
            e.p.fs.create_dir_all(&winpath::parent(path).unwrap()).unwrap();
            e.p.fs.write_file(path, b"algo").unwrap();
        };
        assert_eq!(e.prepare(app).yours, None);
        assert_eq!(e.prepare(steam).yours, None);

        // Windows borraría también lo que hay en una de la Store, pero antes se guarda.
        put(&format!(r"C:\Users\Ana\AppData\Local\Packages\{}\LocalState\plum.sqlite", app.store.as_ref().unwrap().family_name));
        put(&format!(r"{}\saves\de muestra.sav", app.install_location.as_ref().unwrap()));
        assert_eq!(e.prepare(app).yours, None);

        // Steam solo quita de un juego lo que descargó. Al quitar Steam sí se va todo.
        let at = r"C:\Program Files (x86)\Steam";
        put(&format!(r"{at}\steamapps\common\Hollow Grove\saves\uno.dat"));
        assert_eq!(e.prepare(game).yours, None);
        assert_eq!(e.prepare(steam).yours, Some((at.to_string(), Personal::SavedGames)));
    }

    /// Un instalador que dice vivir en «Archivos de programa» no cierra los demás programas.
    #[test]
    fn solo_se_cierra_lo_suyo() {
        let e = Engine::demo();
        let mut prog = e.programs().into_iter().find(|p| p.name.contains("VLC")).unwrap();
        for dir in [r"C:\Program Files", r"C:\Program Files (x86)", r"C:\Users\Ana\AppData\Local", r"C:\"] {
            prog.install_location = Some(dir.into());
            let a = Anchors { dirs: vec![dir.into()], ..Default::default() };
            assert!(e.blocking_processes(&prog, &a).is_empty(), "{dir}");
        }
    }

    #[test]
    fn los_documentos_de_temp_se_guardan_y_solo_esos() {
        let e = Engine::demo();
        let mut groups = e.junk(&|_| {});
        groups.retain(|g| g.kind == JunkKind::TempDocuments);
        groups[0].selected = true;
        let real = groups[0].items.len();
        // Alguien cuela un documento que no está en Temp.
        let doc = r"C:\Users\Ana\Documents\tesis.docx";
        e.p.fs.create_dir_all(r"C:\Users\Ana\Documents").unwrap();
        e.p.fs.write_file(doc, b"tesis").unwrap();
        groups[0].items.push(JunkItem { path: doc.into(), is_dir: false, size: 5, modified: None });
        let out = e.clean_junk(&groups, &AtomicBool::new(false), &|_| {}).unwrap();
        assert!(e.p.fs.exists(doc));
        assert_eq!((out.freed, out.removed, out.skipped), (0, 0, 1));
        assert!(real > 0 && out.kept > 0 && !e.p.fs.exists(&groups[0].items[0].path));
        assert_eq!(e.records()[0].items.len(), real);
    }

    #[test]
    fn sin_seguimiento_lo_viejo_es_sin_datos() {
        let (e, progs) = usage_machine(false);
        let usage = e.usage_index();
        assert!(!usage.tracking);
        let foo = progs.iter().find(|p| p.name == "Foo").unwrap();
        assert_eq!(e.stats(foo, &progs, &[], &usage).last_used, None, "hace 40 días no se sabe, no es «sin usar»");
        let tienda = progs.iter().find(|p| p.name == "Tienda").unwrap();
        assert_eq!(age(e.stats(tienda, &progs, &[], &usage).last_used), Some(3), "pero lo de hace 3 días es verdad");
    }
}
