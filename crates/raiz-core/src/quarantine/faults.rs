//! Fallos provocados: la operación número N que cambia algo falla, sola o como un corte de luz
//! (todo lo de después también falla y luego se abre Raíz otra vez con el mismo disco). Se
//! recorren todas las N y se comprueba que nada de lo elegido se pierde y que lo demás no cambia.
//!
//! Hay dos discos, y cada uno guarda sus cambios por su cuenta: tras un corte, uno puede haber vuelto a
//! lo último que tenía a salvo y el otro no.

use std::collections::BTreeMap;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use super::*;
use crate::engine::Engine;
use crate::mem::{Image, MemFs, MemRegistry, NullSystem};
use crate::platform::{FileSystem, FsEntry, KnownDirs, Registry, System};

/// Qué operación falla y cómo.
#[derive(Default)]
struct Fault {
    fs: Arc<MemFs>,
    count: AtomicUsize,
    /// 0: ninguna.
    at: AtomicUsize,
    /// Cuántas más fallan seguidas después de esa.
    more: AtomicUsize,
    cut: AtomicBool,
    dead: AtomicBool,
    /// Nada se puede mover (otra unidad, algo en uso): se va por el camino de copiar.
    no_rename: AtomicBool,
    /// El disco que está lleno: se puede mover, pero no escribir nada nuevo.
    full: Mutex<&'static str>,
    /// Escritos sin asegurarlos en el disco: tras un corte de luz aparecen vacíos.
    unsynced: Mutex<Vec<String>>,
    /// En la operación N no falla nada: justo antes, otro programa hace esto.
    meanwhile: Mutex<Option<Box<dyn Fn() + Send>>>,
    /// La letra del disco de los juegos. Vacía: está quitado.
    games: Mutex<String>,
    /// Se ha preguntado por los discos.
    asked: AtomicBool,
    /// Las veces que Windows aún no sabe decir si algo está: lo está borrando.
    slow: AtomicUsize,
    /// Los que en un corte vuelven a lo último que tenían a salvo: el de Windows y el de los juegos.
    back: Mutex<[bool; 2]>,
    safe: Mutex<BTreeMap<String, Image>>,
}

enum Hit {
    No,
    /// Es la que falla: puede dejar el trabajo a medias.
    Now,
    Dead,
}

impl Fault {
    fn hit(&self) -> Hit {
        if self.dead.load(Ordering::SeqCst) {
            return Hit::Dead;
        }
        let n = self.count.fetch_add(1, Ordering::SeqCst) + 1;
        let at = self.at.load(Ordering::SeqCst);
        if at == 0 || !(at..=at + self.more.load(Ordering::SeqCst)).contains(&n) {
            return Hit::No;
        }
        if let Some(act) = &*self.meanwhile.lock().unwrap() {
            act();
            return Hit::No;
        }
        if self.cut.load(Ordering::SeqCst) {
            self.dead.store(true, Ordering::SeqCst);
        }
        Hit::Now
    }

    fn op(&self) -> io::Result<()> {
        match self.hit() {
            Hit::No => Ok(()),
            _ => Err(boom()),
        }
    }

    /// Los discos que vuelven atrás en un corte.
    fn lazy(&self) -> Vec<String> {
        let disks = ["C:".to_string(), self.games.lock().unwrap().clone()];
        disks.into_iter().zip(*self.back.lock().unwrap()).filter(|(_, back)| *back).map(|(d, _)| d).collect()
    }

    /// El disco de `path` tiene a salvo todo lo que se le ha hecho hasta ahora.
    fn flushed(&self, path: &str) {
        let d = drive(path);
        if self.lazy().contains(&d) {
            let now = self.fs.image(&d);
            self.safe.lock().unwrap().insert(d, now);
        }
    }

    /// Falla si `path` está en el disco de los juegos y lo han quitado.
    fn plugged(&self, path: &str) -> io::Result<()> {
        if drive(path) == "C:" || drive(path) == *self.games.lock().unwrap() { Ok(()) } else { Err(io::ErrorKind::NotFound.into()) }
    }
}

fn boom() -> io::Error {
    io::Error::other("fallo provocado")
}

/// El registro está en el disco de Windows y se guarda detrás de lo que ya se había hecho en él.
struct Reg {
    r: Arc<MemRegistry>,
    f: Arc<Fault>,
}

impl Registry for Reg {
    fn subkeys(&self, h: Hive, p: &str) -> Vec<String> {
        self.r.subkeys(h, p)
    }
    fn values(&self, h: Hive, p: &str) -> Vec<RegValue> {
        self.r.values(h, p)
    }
    fn key_exists(&self, h: Hive, p: &str) -> bool {
        self.r.key_exists(h, p)
    }
    fn create_key(&self, h: Hive, p: &str) -> io::Result<()> {
        self.f.op()?;
        self.f.flushed("C:");
        self.r.create_key(h, p)
    }
    fn set_value(&self, h: Hive, p: &str, v: &RegValue) -> io::Result<()> {
        self.f.op()?;
        self.f.flushed("C:");
        self.r.set_value(h, p, v)
    }
    fn delete_value(&self, h: Hive, p: &str, n: &str) -> io::Result<()> {
        self.f.op()?;
        self.f.flushed("C:");
        self.r.delete_value(h, p, n)
    }
    fn delete_key_tree(&self, h: Hive, p: &str) -> io::Result<()> {
        match self.f.hit() {
            Hit::No => {
                self.f.flushed("C:");
                self.r.delete_key_tree(h, p)
            }
            Hit::Now => {
                self.f.flushed("C:");
                // A medias: la primera subclave ya se había ido.
                if let Some(s) = self.r.subkeys(h, p).first() {
                    let _ = self.r.delete_key_tree(h, &format!(r"{p}\{s}"));
                }
                Err(boom())
            }
            Hit::Dead => Err(boom()),
        }
    }
}

struct Fs {
    fs: Arc<MemFs>,
    f: Arc<Fault>,
}

impl FileSystem for Fs {
    fn stat(&self, p: &str) -> Option<FsEntry> {
        self.fs.stat(p)
    }
    fn list_dir(&self, p: &str) -> Vec<FsEntry> {
        self.fs.list_dir(p)
    }
    fn read_file(&self, p: &str, n: usize) -> Option<Vec<u8>> {
        self.fs.read_file(p, n)
    }
    fn missing(&self, p: &str) -> bool {
        if self.f.slow.load(Ordering::SeqCst) > 0 {
            self.f.slow.fetch_sub(1, Ordering::SeqCst);
            return false;
        }
        self.f.plugged(p).is_ok() && !self.fs.exists(p)
    }
    fn is_trusted(&self, p: &str) -> bool {
        self.fs.is_trusted(p)
    }
    fn try_list_dir(&self, p: &str) -> io::Result<Vec<FsEntry>> {
        self.fs.stat(p).ok_or(io::ErrorKind::NotFound)?;
        Ok(self.fs.list_dir(p))
    }
    fn create_dir_all(&self, p: &str) -> io::Result<()> {
        self.f.op()?;
        self.f.plugged(p)?;
        self.fs.create_dir_all(p)
    }
    fn create_dir(&self, p: &str) -> io::Result<()> {
        self.f.op()?;
        self.f.plugged(p)?;
        self.fs.create_dir(p)
    }
    fn write_file(&self, p: &str, d: &[u8]) -> io::Result<()> {
        match self.f.hit() {
            Hit::No => {
                self.f.unsynced.lock().unwrap().push(p.to_string());
                self.fs.write_file(p, d)
            }
            Hit::Now => {
                let _ = self.fs.write_file(p, &d[..d.len() / 2]);
                Err(boom())
            }
            Hit::Dead => Err(boom()),
        }
    }
    fn write_atomic(&self, p: &str, d: &[u8]) -> io::Result<()> {
        self.f.op()?;
        if drive(p) == *self.f.full.lock().unwrap() {
            return Err(io::ErrorKind::StorageFull.into());
        }
        self.f.unsynced.lock().unwrap().retain(|x| x != p);
        // Se asegura lo nuevo, y con ello todo lo de antes. Que ya tenga el nombre bueno, todavía no.
        self.f.flushed(p);
        self.fs.write_file(p, d)
    }
    fn rename(&self, a: &str, b: &str) -> io::Result<()> {
        self.f.op()?;
        // Dentro de la misma carpeta siempre se puede.
        if self.f.no_rename.load(Ordering::SeqCst) && winpath::parent(a) != winpath::parent(b) {
            return Err(io::ErrorKind::CrossesDevices.into());
        }
        self.fs.rename(a, b)
    }
    fn copy_file(&self, a: &str, b: &str) -> io::Result<()> {
        match self.f.hit() {
            Hit::No => self.fs.copy_file(a, b).map(|()| self.f.flushed(b)),
            Hit::Now => {
                // Se va la luz o se llena el disco a media copia: queda un trozo.
                if self.fs.stat(b).is_none() {
                    let data = self.fs.read_file(a, usize::MAX).unwrap_or_default();
                    let _ = self.fs.write_file(b, &data[..data.len() / 2]);
                }
                Err(boom())
            }
            Hit::Dead => Err(boom()),
        }
    }
    fn link_file(&self, a: &str, b: &str) -> io::Result<()> {
        self.f.op()?;
        self.fs.link_file(a, b)
    }
    fn remove_file(&self, p: &str) -> io::Result<()> {
        self.f.op()?;
        self.fs.remove_file(p)
    }
    fn remove_dir(&self, p: &str) -> io::Result<()> {
        self.f.op()?;
        self.fs.remove_dir(p)
    }
    fn remove_dir_all(&self, p: &str) -> io::Result<()> {
        match self.f.hit() {
            Hit::No => self.fs.remove_dir_all(p),
            Hit::Now => {
                // A medias: lo primero de dentro ya se había borrado.
                if let Some(e) = self.fs.list_dir(p).first() {
                    let _ = if e.is_dir { self.fs.remove_dir_all(&e.path) } else { self.fs.remove_file(&e.path) };
                }
                Err(boom())
            }
            Hit::Dead => Err(boom()),
        }
    }
    fn delete_on_reboot(&self, p: &str) -> io::Result<()> {
        self.f.op()?;
        self.fs.delete_on_reboot(p)
    }
}

/// Servicios y tareas que de verdad desaparecen y vuelven.
struct Sys {
    inner: NullSystem,
    reg: Arc<dyn Registry>,
    fs: Arc<dyn FileSystem>,
    f: Arc<Fault>,
    tasks: String,
}

impl System for Sys {
    fn processes(&self) -> Vec<ProcessInfo> {
        Vec::new()
    }
    fn kill_process(&self, _: u32) -> io::Result<()> {
        Ok(())
    }
    fn run_and_wait(&self, _: &str, _: &str, _: &crate::wait::WaitCtx) -> io::Result<Option<i32>> {
        Ok(Some(0))
    }
    fn open_url(&self, _: &str) -> io::Result<()> {
        Ok(())
    }
    fn stop_and_delete_service(&self, name: &str) -> io::Result<()> {
        self.reg.delete_key_tree(Hive::LocalMachine, &service_key(name))
    }
    fn delete_task(&self, name: &str) -> io::Result<()> {
        self.fs.remove_file(&format!("{}{name}", self.tasks))
    }
    fn create_task_from_xml(&self, name: &str, xml: &str) -> io::Result<()> {
        self.f.op()?;
        let data = self.inner_read(xml)?;
        self.fs.write_atomic(&format!("{}{name}", self.tasks), &data)
    }
    fn create_restore_point(&self, _: &str) -> io::Result<()> {
        Ok(())
    }
    fn store_apps(&self) -> Vec<crate::model::StoreApp> {
        Vec::new()
    }
    fn remove_store_app(&self, _: &str, _: bool) -> io::Result<()> {
        Ok(())
    }
    fn short_path(&self, _: &str) -> Option<String> {
        None
    }
    fn file_icon(&self, _: &str, _: u32) -> Option<crate::model::IconImage> {
        None
    }
    fn pick_window_process(&self, _: Duration, _: &AtomicBool) -> Option<ProcessInfo> {
        None
    }
    fn notify_changes(&self) {}
    fn is_elevated(&self) -> bool {
        self.inner.is_elevated()
    }
    fn user_language(&self) -> String {
        self.inner.user_language()
    }
    fn drives(&self) -> Vec<Drive> {
        self.f.asked.store(true, Ordering::SeqCst);
        // También puede pasar algo justo antes de mirar qué discos hay.
        if self.f.meanwhile.lock().unwrap().is_some() {
            self.f.hit();
        }
        let games = self.f.games.lock().unwrap().clone();
        ["C:".into(), games].iter().filter(|d| !d.is_empty()).map(|d| Drive { root: format!(r"{d}\"), ..Default::default() }).collect()
    }
    fn volume_serial(&self, d: &str) -> Option<u32> {
        [("C:", 1), (&*self.f.games.lock().unwrap(), 2)].iter().find(|(x, _)| *x == d).map(|(_, n)| *n)
    }
}

impl Sys {
    fn inner_read(&self, path: &str) -> io::Result<Vec<u8>> {
        self.fs.read_file(path, usize::MAX).filter(|d| !d.is_empty()).ok_or_else(boom)
    }
}

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const ENV: &str = r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment";

struct World {
    p: Platform,
    reg: Arc<MemRegistry>,
    fs: Arc<MemFs>,
    f: Arc<Fault>,
    items: Vec<Leftover>,
}

fn item(kind: LeftoverKind, target: Target) -> Leftover {
    Leftover { id: 0, kind, target, confidence: Confidence::High, evidence: vec![Evidence::UninstallEntry], size: 0, user_data: false, personal: None, owner: None, selected: true }
}

fn world(no_rename: bool) -> World {
    let reg = Arc::new(MemRegistry::new());
    let f = Arc::new(Fault { games: Mutex::new("D:".into()), ..Default::default() });
    let fs = f.fs.clone();
    f.no_rename.store(no_rename, Ordering::SeqCst);
    let dirs = KnownDirs::standard("Ana");
    let then = SystemTime::UNIX_EPOCH + Duration::from_secs(1_600_000_000);
    for d in [&dirs.windows, &dirs.system32, &dirs.program_files, &dirs.program_data, &dirs.app_data, &dirs.local_app_data] {
        fs.add_dir(d, then);
    }
    let foo = winpath::join(&dirs.app_data, "Foo");
    fs.add_file_bytes(&format!(r"{foo}\a.dat"), b"ajustes del usuario".to_vec(), then);
    fs.add_file_bytes(&format!(r"{foo}\sub\b.dat"), b"partida guardada".to_vec(), then);
    fs.add_file_bytes(&format!(r"{foo}\sub\c.dat"), b"otra cosa mas".to_vec(), then);
    let single = winpath::join(&dirs.program_data, "Foo.cfg");
    fs.add_file_bytes(&single, b"config compartida".to_vec(), then);
    let empty = winpath::join(&dirs.local_app_data, "FooVendor");
    fs.add_dir(&empty, then);
    fs.add_file_bytes(&winpath::join(&dirs.app_data, r"Otro\no.dat"), b"de otro programa".to_vec(), then);
    let game = r"D:\Juegos\Acme\Foo".to_string();
    fs.add_file_bytes(&format!(r"{game}\juego.pak"), b"el juego entero".to_vec(), then);
    fs.add_file_bytes(&format!(r"{game}\mods\uno.pak"), b"un mod".to_vec(), then);
    fs.add_dir(r"D:\Juegos\Acme\Vacia", then);
    fs.add_file_bytes(r"D:\Juegos\Acme\desktop.ini", b"su icono".to_vec(), then);
    fs.add_file_bytes(r"D:\Juegos\Otro\o.pak", b"de otro juego".to_vec(), then);
    let tasks = format!(r"{}\Tasks", dirs.system32);
    let xml = "<Task><Actions><Exec><Command>C:\\Foo\\a.exe</Command></Exec></Actions></Task>";
    fs.add_file_bytes(&format!(r"{tasks}\FooTask"), xml.as_bytes().to_vec(), then);

    use Hive::{CurrentUser as Cu, LocalMachine as Lm};
    reg.put(Cu, r"Software\Foo", RegValue::sz("Theme", "dark"));
    reg.put(Cu, r"Software\Foo", RegValue::binary("", &[0, 1, 2]));
    reg.put(Cu, r"Software\Foo\Deep\Er", RegValue::multi_sz("m", &["a", "b"]));
    reg.put(Cu, r"Software\Foo\Deep", RegValue::qword("q", 7));
    reg.key(Cu, r"Software\Foo\Empty");
    reg.key(Cu, r"Software\FooVendor");
    reg.put(Cu, RUN, RegValue::sz("Foo", r"C:\Foo\a.exe"));
    reg.put(Cu, RUN, RegValue::sz("Otro", r"C:\Otro\o.exe"));
    reg.put(Lm, ENV, RegValue::expand_sz("Path", r"%SystemRoot%;C:\Foo\bin;C:\Bar;C:\Foo\bin\;"));
    reg.put(Lm, &service_key("FooSvc"), RegValue::expand_sz("ImagePath", r"C:\Program Files\Foo\svc.exe"));
    reg.put(Lm, &format!(r"{}\Parameters", service_key("FooSvc")), RegValue::dword("x", 3));

    let dynreg: Arc<dyn Registry> = Arc::new(Reg { r: reg.clone(), f: f.clone() });
    let dynfs: Arc<dyn FileSystem> = Arc::new(Fs { fs: fs.clone(), f: f.clone() });
    let p = Platform {
        sys: Arc::new(Sys { inner: NullSystem::default(), reg: dynreg.clone(), fs: dynfs.clone(), f: f.clone(), tasks }),
        reg: dynreg,
        fs: dynfs,
        env: Arc::new(dirs.env_map()),
        dirs,
        demo: false,
    };
    let items = vec![
        item(LeftoverKind::Service, Target::Service { name: "FooSvc".into() }),
        item(LeftoverKind::ScheduledTask, Target::Task { name: r"\FooTask".into() }),
        item(LeftoverKind::Startup, Target::RegValue { hive: Cu, path: RUN.into(), name: "Foo".into() }),
        item(LeftoverKind::PathEntry, Target::PathEntry { hive: Lm, path: ENV.into(), name: "Path".into(), entry: r"C:\Foo\bin".into() }),
        item(LeftoverKind::RegistryKey, Target::RegKey { hive: Cu, path: r"Software\Foo".into() }),
        item(LeftoverKind::Folder, Target::Path { path: foo, is_dir: true }),
        item(LeftoverKind::File, Target::Path { path: single, is_dir: false }),
        item(LeftoverKind::Folder, Target::Path { path: game, is_dir: true }),
        item(LeftoverKind::Folder, Target::DirIfEmpty { path: r"D:\Juegos\Acme\Vacia".into() }),
        item(LeftoverKind::Folder, Target::DirIfEmpty { path: r"D:\Juegos\Acme".into() }),
        item(LeftoverKind::Folder, Target::DirIfEmpty { path: empty }),
        item(LeftoverKind::RegistryKey, Target::KeyIfEmpty { hive: Cu, path: r"Software\FooVendor".into() }),
    ];
    World { p, reg, fs, f, items }
}

/// Todo lo que hay fuera de las carpetas de Raíz: ruta → contenido (y fecha, en los archivos). El disco
/// de los juegos sale siempre como `d:`.
type Snapshot = BTreeMap<String, String>;

fn snapshot(w: &World) -> Snapshot {
    let mut out = Snapshot::new();
    let games = w.f.games.lock().unwrap().to_lowercase();
    let stores = [winpath::norm(&store_dir(&w.p).unwrap()), winpath::norm(&stash(w))];
    let name = |path: &str| path.to_lowercase().replacen(&games, "d:", 1);
    let mut stack = vec![r"C:\".to_string()];
    let mut roots = w.fs.list_dir(r"C:\");
    if roots.is_empty() {
        roots = ["Windows", "Program Files", "ProgramData", "Users"].iter().filter_map(|d| w.fs.stat(&format!(r"C:\{d}"))).collect();
    }
    stack.clear();
    roots.extend(w.fs.list_dir(&format!(r"{games}\")));
    while let Some(e) = roots.pop() {
        if stores.contains(&winpath::norm(&e.path)) {
            continue;
        }
        if e.is_dir {
            out.insert(name(&e.path), "carpeta".into());
            roots.extend(w.fs.list_dir(&e.path));
        } else {
            // Una tarea la vuelve a crear Windows: su archivo es nuevo.
            let date = if e.path.ends_with("FooTask") { None } else { e.modified };
            out.insert(name(&e.path), format!("{:?} {date:?}", w.fs.read_file(&e.path, usize::MAX)));
        }
    }
    for hive in [Hive::CurrentUser, Hive::LocalMachine] {
        let mut keys: Vec<String> = w.reg.subkeys(hive, "");
        while let Some(k) = keys.pop() {
            let mut values = w.reg.values(hive, &k);
            values.sort_by(|a, b| a.name.cmp(&b.name));
            out.insert(format!("{hive:?}:{}", k.to_lowercase()), format!("{values:?}"));
            keys.extend(w.reg.subkeys(hive, &k).into_iter().map(|s| format!(r"{k}\{s}")));
        }
    }
    out
}

/// Lo que guarda el disco de los juegos.
fn stash(w: &World) -> String {
    format!(r"{}\$Raiz", w.f.games.lock().unwrap())
}

fn diff(a: &Snapshot, b: &Snapshot) -> Vec<String> {
    let mut d: Vec<String> = a.iter().filter(|(k, v)| b.get(*k) != Some(v)).map(|(k, _)| format!("falta o cambia {k}")).collect();
    d.extend(b.keys().filter(|k| !a.contains_key(*k)).map(|k| format!("sobra {k}")));
    d
}

/// Se abre Raíz otra vez con el mismo disco y registro.
fn reboot(w: &World) {
    let cut = w.f.dead.load(Ordering::SeqCst);
    w.f.at.store(0, Ordering::SeqCst);
    w.f.dead.store(false, Ordering::SeqCst);
    if cut {
        w.f.lazy().iter().for_each(|d| w.fs.put_image(d, &w.f.safe.lock().unwrap()[d]));
    }
    let pending: Vec<String> = std::mem::take(&mut *w.fs.pending_reboot.lock().unwrap());
    for p in pending {
        let _ = w.fs.remove_file(&p).or_else(|_| w.fs.remove_dir(&p));
    }
    let unsynced: Vec<String> = std::mem::take(&mut *w.f.unsynced.lock().unwrap());
    if cut {
        for p in unsynced {
            if w.fs.exists(&p) {
                let _ = w.fs.write_file(&p, b"");
            }
        }
    }
}

fn arm(w: &World, n: usize, cut: bool) {
    w.f.lazy().iter().for_each(|d| w.f.flushed(d));
    w.f.count.store(0, Ordering::SeqCst);
    w.f.at.store(n, Ordering::SeqCst);
    w.f.cut.store(cut, Ordering::SeqCst);
}

fn only_entry(w: &World) -> Option<String> {
    list(&w.p).first().map(|r| r.id.clone())
}

/// Devuelve sin fallos y comprueba que todo queda como al principio.
fn check_restores(w: &World, before: &Snapshot, what: &str, bad: &mut Vec<String>) {
    let Some(id) = only_entry(w) else {
        let d = diff(before, &snapshot(w));
        if !d.is_empty() {
            bad.push(format!("{what}: sin entrada y {d:?}"));
        }
        return;
    };
    let report = restore(&w.p, &id);
    let d = diff(before, &snapshot(w));
    if !d.is_empty() {
        bad.push(format!("{what}: al devolver {d:?} · {report:?}"));
    }
}

/// Cómo falla: solo una operación o un corte de luz, y en ese caso qué discos vuelven atrás.
const WAYS: [(bool, [bool; 2]); 4] = [(false, [false, false]), (true, [false, false]), (true, [true, false]), (true, [false, true])];

/// Ejecuta `run` fallando en cada operación N, de las dos maneras y con y sin poder mover. En los cortes,
/// además, con cada disco vuelto atrás o no.
fn every_n(prepare: impl Fn(&World), run: impl Fn(&World), check: impl Fn(&World, &Snapshot, &str, &mut Vec<String>)) {
    let mut bad = Vec::new();
    for no_rename in [false, true] {
        for (cut, back) in WAYS {
            for n in 1.. {
                let w = world(no_rename);
                let before = snapshot(&w);
                prepare(&w);
                *w.f.back.lock().unwrap() = back;
                arm(&w, n, cut);
                run(&w);
                let reached = w.f.count.load(Ordering::SeqCst) >= n;
                reboot(&w);
                let what = format!("N={n} corte={cut} atrás={back:?} copiando={no_rename}");
                check(&w, &before, &what, &mut bad);
                // Sin una entrada que lo nombre, nadie volvería a ver lo que guarda un disco.
                let known: Vec<String> = list(&w.p).into_iter().map(|r| r.id).collect();
                for home in w.fs.list_dir(&stash(&w)).iter().filter(|h| !known.contains(&h.name) && w.fs.dir_size(&h.path) > 1) {
                    bad.push(format!("{what}: sin entrada {}", home.path));
                }
                if !reached {
                    break;
                }
                assert!(n < 500);
            }
        }
    }
    none(&bad);
}

fn none(bad: &[String]) {
    assert!(bad.is_empty(), "{} fallos:\n{}", bad.len(), bad[..bad.len().min(12)].join("\n"));
}

fn remove_all(w: &World) {
    let _ = execute(&w.p, "Foo", &w.items, &[], false);
}

#[test]
fn quitar_con_fallos_no_pierde_nada() {
    every_n(
        |_| {},
        remove_all,
        |w, before, what, bad| {
            let now = snapshot(w);
            let entries = only_entry(w).and_then(|id| load(&w.p, &record_dir(&w.p, &id).ok()?).ok()).map_or(Vec::new(), |m| m.entries);
            for e in &entries {
                let (Backup::Moved { copied: false, .. }, Target::Path { path, .. }) = (&e.backup, &e.target) else { continue };
                let part = |s: &Snapshot| s.clone().into_iter().filter(|(k, _)| winpath::within_norm(k, &winpath::norm(path))).collect::<Vec<_>>();
                let moved = !w.fs.exists(path) && !w.f.no_rename.load(Ordering::SeqCst);
                // Consta antes de borrar nada: si volviera como algo movido, traería los permisos de Raíz.
                if !moved && part(&now) != part(before) {
                    bad.push(format!("{what}: falta algo de {path} y no consta que lo guardado sea una copia"));
                }
            }
            check_restores(w, before, what, bad);
        },
    );
}

#[test]
fn devolver_con_fallos_se_puede_repetir() {
    every_n(
        remove_all,
        |w| {
            let _ = restore(&w.p, &only_entry(w).unwrap());
        },
        |w, before, what, bad| {
            check_restores(w, before, what, bad);
            // Y queda como devuelta, sin nada que falle para siempre.
            if let Some(r) = list(&w.p).first().filter(|r| !r.restored) {
                bad.push(format!("{what}: no consta como devuelta {:?}", r.items.iter().filter(|i| i.status != ItemStatus::Restored).collect::<Vec<_>>()));
            }
        },
    );
}

#[test]
fn devolver_a_medias_no_caduca() {
    // Se corta a media devolución y no se vuelve a pedir en meses: lo que falta sigue ahí.
    every_n(
        remove_all,
        |w| {
            let _ = restore(&w.p, &only_entry(w).unwrap());
        },
        |w, before, what, bad| {
            let started = list(&w.p).first().is_some_and(|r| r.items.iter().any(|i| matches!(i.status, ItemStatus::Restored | ItemStatus::RestoreFailed(_))));
            if !started || diff(before, &snapshot(w)).is_empty() {
                return;
            }
            let later = Utc::now() + chrono::Duration::days(200);
            let _ = expire(&w.p, 3, later);
            let _ = expire(&w.p, 3, later + chrono::Duration::days(2));
            check_restores(w, before, what, bad);
        },
    );
}

#[test]
fn vaciar_con_fallos_no_toca_nada_de_fuera() {
    for days in [false, true] {
        every_n(
            remove_all,
            |w| {
                if days {
                    let later = Utc::now() + chrono::Duration::days(30);
                    let _ = expire(&w.p, 7, later);
                    let _ = expire(&w.p, 7, later + chrono::Duration::days(2));
                } else {
                    let _ = delete(&w.p, &only_entry(w).unwrap());
                }
            },
            |w, _, what, bad| {
                // Vaciar solo toca la carpeta de Raíz: fuera queda como justo después de quitar.
                let other = world(w.f.no_rename.load(Ordering::SeqCst));
                remove_all(&other);
                let d = diff(&snapshot(&other), &snapshot(w));
                if !d.is_empty() {
                    bad.push(format!("{what}: {d:?}"));
                }
                // Lo que no dio tiempo a vaciar sigue en la lista, y a la siguiente no queda nada.
                let again: Vec<String> = list(&w.p).iter().filter_map(|r| delete(&w.p, &r.id).err()).map(|e| format!("{e:#}")).collect();
                let left: u64 = [stash(w), w.p.dirs.quarantine.clone()].iter().map(|d| w.fs.dir_size(d)).sum();
                if !again.is_empty() || left > 1 {
                    bad.push(format!("{what}: quedan {left} bytes {again:?}"));
                }
            },
        );
    }
}

/// Se manda vaciar con el disco de los juegos quitado, y vuelve con otra letra. Falle entonces o falle al
/// acabar, no queda nada suyo; y si no llegó a apuntarse, sigue entero.
#[test]
fn vaciar_sin_su_disco_y_con_fallos() {
    let empty = |w: &World| drop(delete(&w.p, &only_entry(w).unwrap()));
    let open = |w: &World| drop(expire(&w.p, 9000, Utc::now()));
    let plug = |w: &World| {
        w.fs.change_letter("Z:", "F:");
        *w.f.games.lock().unwrap() = "F:".into();
    };
    for finishing in [false, true] {
        every_n(
            |w| {
                remove_all(w);
                w.fs.change_letter("D:", "Z:");
                w.f.games.lock().unwrap().clear();
                if finishing {
                    empty(w);
                    plug(w);
                }
            },
            |w| if finishing { open(w) } else { empty(w) },
            |w, before, what, bad| {
                if !finishing {
                    plug(w);
                }
                // Lo que se copió al de Windows no espera a ningún disco: se vacía como siempre.
                let copied = w.f.no_rename.load(Ordering::SeqCst);
                match only_entry(w) {
                    Some(_) if finishing => return bad.push(format!("{what}: ha vuelto a la lista")),
                    Some(_) if !copied => return check_restores(w, before, what, bad),
                    Some(id) => drop(delete(&w.p, &id)),
                    None => open(w),
                }
                let other = world(copied);
                remove_all(&other);
                new_letter(&other);
                let d = diff(&snapshot(&other), &snapshot(w));
                let left: u64 = [stash(w), w.p.dirs.quarantine.clone()].iter().map(|d| w.fs.dir_size(d)).sum();
                if !d.is_empty() || left > 1 {
                    bad.push(format!("{what}: quedan {left} bytes, {d:?}"));
                }
            },
        );
    }
}

/// Al hacer sitio, que algo no se pueda vaciar no deja sin vaciar lo demás, y se dice. Lo que se guardó después de hacer
/// la cuenta no entra.
#[test]
fn hacer_sitio_vacia_lo_que_puede() {
    for n in 1.. {
        let w = world(false);
        let quit = |name: &str| {
            let path = winpath::join(&w.p.dirs.app_data, name);
            w.fs.add_file_bytes(&format!(r"{path}\a.dat"), b"lo suyo".to_vec(), SystemTime::now());
            execute(&w.p, name, &[item(LeftoverKind::Folder, Target::Path { path, is_dir: true })], &[], false).unwrap().id
        };
        let ids = ["Uno", "Dos", "Tres"].map(quit);
        let late = quit("Cuatro");
        arm(&w, n, false);
        let done = Engine::new(w.p.clone()).empty_kept(r"C:\", &ids);
        let all = w.f.count.load(Ordering::SeqCst) < n;
        arm(&w, 0, false);
        let mut left: Vec<String> = list(&w.p).into_iter().map(|r| r.id).collect();
        assert!(left.contains(&late), "{n}");
        left.retain(|id| *id != late);
        assert!(left.is_empty() || (done.is_err() && left.len() == 1), "{n}: {done:?} {left:?}");
        assert!(done.is_ok_and(|e| e.bytes > 0) || !all, "{n}");
        if all {
            assert!(n > 6, "{n}");
            break;
        }
    }
}

/// Preguntar por los discos despierta a los que duermen: para lo del de Windows no hace falta.
#[test]
fn lo_del_disco_de_windows_no_despierta_a_los_demas() {
    let w = world(false);
    let items: Vec<Leftover> = w.items.iter().filter(|i| !i.location().starts_with("D:")).cloned().collect();
    let quit = || execute(&w.p, "Foo", &items, &[], false).unwrap().id;
    assert_eq!(restore(&w.p, &quit()).unwrap().failed, []);
    let id = quit();
    expire(&w.p, 7, Utc::now() + chrono::Duration::days(9)).unwrap();
    delete(&w.p, &id).unwrap();
    assert!(list(&w.p).len() == 1 && !w.f.asked.load(Ordering::SeqCst));
}

/// Windows le ha dado otra letra al disco, y la suya no la tiene nadie.
fn new_letter(w: &World) {
    w.fs.change_letter("D:", "F:");
    *w.f.games.lock().unwrap() = "F:".into();
}

#[test]
fn con_otra_letra_y_con_fallos_vuelve_todo() {
    every_n(
        |w| {
            remove_all(w);
            new_letter(w);
        },
        |w| {
            let _ = restore(&w.p, &only_entry(w).unwrap());
        },
        |w, before, what, bad| {
            check_restores(w, before, what, bad);
            if w.fs.exists(r"D:\") || !list(&w.p)[0].restored {
                bad.push(format!("{what}: algo va a la letra de antes"));
            }
        },
    );
}

/// En exFAT no hay permisos y lo de ese disco se copia al de Windows, pero para darlo por devuelto también hay
/// que esperar a que lo tenga a salvo.
#[test]
fn donde_no_hay_permisos_y_con_fallos_vuelve_todo() {
    every_n(
        |w| {
            w.fs.foreign.lock().unwrap().push(r"D:\$Raiz".into());
            remove_all(w);
        },
        |w| {
            let _ = restore(&w.p, &only_entry(w).unwrap());
        },
        check_restores,
    );
}

/// Alguien desenchufa el disco de los juegos en mitad de cada paso y luego lo vuelve a poner. Si se lo quitan
/// sin avisar, el disco puede perder lo último que se le había hecho.
#[test]
fn quitar_el_disco_a_medias_no_pierde_nada() {
    let run = |job: &str, w: &World| {
        let id = only_entry(w).unwrap_or_default();
        match job {
            "quitar" => remove_all(w),
            "quitar para siempre" => drop(execute(&w.p, "Foo", &w.items, &[], true)),
            "devolver" => drop(restore(&w.p, &id)),
            _ => drop(delete(&w.p, &id)),
        }
    };
    let mut bad = Vec::new();
    for (no_rename, back) in [(false, false), (false, true), (true, false), (true, true)] {
        for job in ["quitar", "quitar para siempre", "devolver", "vaciar"] {
            for n in 1.. {
                let w = world(no_rename);
                let before = snapshot(&w);
                if !job.starts_with("quitar") {
                    remove_all(&w);
                }
                let f = w.f.clone();
                *w.f.meanwhile.lock().unwrap() = Some(Box::new(move || {
                    f.safe.lock().unwrap().iter().for_each(|(d, image)| f.fs.put_image(d, image));
                    f.fs.change_letter("D:", "Z:");
                    f.games.lock().unwrap().clear();
                }));
                *w.f.back.lock().unwrap() = [false, back];
                arm(&w, n, false);
                run(job, &w);
                let reached = w.f.count.load(Ordering::SeqCst) >= n;
                w.f.at.store(0, Ordering::SeqCst);
                if reached {
                    w.fs.change_letter("Z:", "D:");
                    *w.f.games.lock().unwrap() = "D:".into();
                }
                let what = format!("{job} N={n} copiando={no_rename}");
                // Lo que se vació sin él se acaba de borrar al abrir Raíz.
                expire(&w.p, 9000, Utc::now()).unwrap();
                let done = list(&w.p).into_iter().flat_map(|r| r.items).filter(|i| i.status == ItemStatus::Done);
                let what = format!("{what} atrás={back}");
                bad.extend(done.filter(|i| !back && w.fs.exists(&i.location)).map(|i| format!("{what}: consta como quitado y sigue ahí {}", i.location)));
                match job {
                    "quitar" | "devolver" => check_restores(&w, &before, &what, &mut bad),
                    "vaciar" if only_entry(&w).is_none() && w.fs.dir_size(&stash(&w)) > 1 => bad.push(format!("{what}: consta como vacía y queda algo")),
                    _ => {}
                }
                if !reached {
                    break;
                }
                assert!(n < 500);
            }
        }
    }
    none(&bad);
}

#[test]
fn definitivo_con_fallos_solo_toca_lo_elegido() {
    every_n(
        |_| {},
        |w| {
            let _ = execute(&w.p, "Foo", &w.items, &[], true);
        },
        |w, before, what, bad| {
            let after = snapshot(w);
            for (k, v) in before.iter().filter(|(k, _)| !k.contains("foo") && !k.ends_with("environment") && !k.ends_with(r"\run") && !k.contains(r"\acme")) {
                if after.get(k) != Some(v) {
                    bad.push(format!("{what}: cambia {k}"));
                }
            }
        },
    );
}

#[test]
fn quitado_a_medias_se_devuelve_aunque_la_primera_vez_falle() {
    // Un archivo en uso deja la carpeta a medias, y al devolver falla además otra operación.
    let lock = |w: &World| w.fs.locked.lock().unwrap().push(winpath::join(&w.p.dirs.app_data, r"Foo\sub\c.dat"));
    let mut bad = Vec::new();
    for n in 1.. {
        let w = world(true);
        let before = snapshot(&w);
        lock(&w);
        remove_all(&w);
        let id = only_entry(&w).unwrap();
        arm(&w, n, false);
        let _ = restore(&w.p, &id);
        let reached = w.f.count.load(Ordering::SeqCst) >= n;
        reboot(&w);
        check_restores(&w, &before, &format!("N={n}"), &mut bad);
        if !reached {
            break;
        }
        assert!(n < 500);
    }
    none(&bad);
}

#[test]
fn devolver_con_el_disco_lleno_no_deja_un_fallo_para_siempre() {
    for disk in ["C:", "D:"] {
        let w = world(false);
        let before = snapshot(&w);
        remove_all(&w);
        let id = only_entry(&w).unwrap();
        *w.f.full.lock().unwrap() = disk;
        // Mueve las cosas a su sitio, pero no puede anotarlo o no sabe si están a salvo.
        let first = restore(&w.p, &id);
        assert!(if disk == "C:" { first.is_err() } else { first.unwrap().failed.len() == 3 });
        // Para apuntarlo hay que hacerle sitio al de Windows. Que el otro siga lleno da igual.
        if disk == "C:" {
            *w.f.full.lock().unwrap() = "";
        }
        let report = restore(&w.p, &id).unwrap();
        assert!(report.failed.is_empty(), "{report:?}");
        assert_eq!(diff(&before, &snapshot(&w)), [""; 0]);
    }
}

/// Lo que se instaló en el disco de los juegos.
const GAME: &str = r"D:\Juegos\Acme\Foo";

/// Unas partidas en la carpeta de Foo, otras en la del otro disco y otra en su clave. Da la carpeta y las tres cosas.
fn games(w: &World) -> (String, Vec<Leftover>) {
    let foo = winpath::join(&w.p.dirs.app_data, "Foo");
    play(w, &foo, "doscientas horas");
    let mut items: Vec<Leftover> = w.items.iter().filter(|i| [&foo, GAME, r"HKCU\Software\Foo"].contains(&&*i.location())).cloned().collect();
    items.iter_mut().for_each(|i| i.personal = Some(Personal::SavedGames));
    assert_eq!(items.len(), 3);
    (foo, items)
}

/// Se juega y se guarda: archivos nuevos con el nombre de siempre.
fn play(w: &World, foo: &str, state: &str) {
    for save in [format!(r"{foo}\saves\uno.sav"), format!(r"{GAME}\saves\uno.sav")] {
        let _ = w.fs.remove_file(&save);
        w.fs.add_file_bytes(&save, state.as_bytes().to_vec(), SystemTime::UNIX_EPOCH);
    }
    w.reg.put(Hive::CurrentUser, r"Software\Foo\Juego", RegValue::sz("SaveGame0_h1867918426", state));
}

/// Se lo lleva todo.
fn wipe(fs: &MemFs, reg: &MemRegistry, foo: &str) {
    let _ = fs.remove_dir_all(foo);
    let _ = fs.remove_dir_all(GAME);
    let _ = reg.delete_key_tree(Hive::CurrentUser, r"Software\Foo");
}

/// En ningún disco queda nada de ninguna red. Una carpeta vacía, si justo entonces se fue la luz, no ocupa.
fn no_nets(w: &World) -> bool {
    w.fs.list_dir(r"C:\ProgramData\Raiz\red").is_empty() && w.fs.dir_size(r"D:\$Raiz") <= 1
}

/// Dos redes de lo mismo, y entre una y otra se ha seguido jugando: vuelve la última partida aunque al
/// recogerlas falle justo esa y la vieja sí pudiera volver.
#[test]
fn de_dos_redes_vuelve_la_ultima() {
    let mut tried = 0;
    for (no_rename, cut) in [(false, false), (false, true), (true, false), (true, true)] {
        for n in 1.. {
            let w = world(no_rename);
            let (foo, items) = games(&w);
            for (i, state) in ["doscientas horas", "trescientas horas"].into_iter().enumerate() {
                play(&w, &foo, state);
                let net = crate::rescue::cast(&w.p, "Foo", &items, &[], false).unwrap().unwrap();
                // De hace días. En cada disco, la misma carpeta.
                for red in [r"C:\ProgramData\Raiz\red", r"D:\$Raiz"] {
                    w.fs.rename(&winpath::join(red, &winpath::file_name(&net.dir)), &format!(r"{red}\20260101-10101{i}-000-7")).unwrap();
                }
            }
            let before = snapshot(&w);
            wipe(&w.fs, &w.reg, &foo);
            arm(&w, n, cut);
            crate::rescue::recover(&w.p);
            let hit = w.f.count.load(Ordering::SeqCst) >= n;
            reboot(&w);
            assert!(crate::rescue::recover(&w.p).is_empty() && no_nets(&w), "queda una red: operación {n}, sin mover: {no_rename}, corte: {cut}");
            // De lo que no es del usuario no se responde: si falla él solo, no se insiste.
            let mut wrong = diff(&before, &snapshot(&w));
            wrong.retain(|d| d.contains("uno.sav") || d.contains(r"software\foo\juego") || d.starts_with("sobra"));
            assert_eq!(wrong, Vec::<String>::new(), "operación {n}, sin mover: {no_rename}, corte: {cut}");
            if !hit {
                break;
            }
            tried += 1;
        }
    }
    assert!(tried > 60, "{tried}");
}

/// Lo mismo al abrir Raíz con los dos desinstaladores todavía trabajando. O Windows no suelta algo en un
/// buen rato, o uno de ellos se lo lleva todo otra vez mientras se devuelve.
#[test]
fn de_dos_redes_recientes_vuelve_la_ultima() {
    for thief in [false, true] {
        for n in 1.. {
            let w = world(false);
            let (foo, items) = games(&w);
            let other = format!(r"{foo}\saves\dos.sav");
            for state in ["doscientas horas", "trescientas horas"] {
                play(&w, &foo, state);
                let _ = w.fs.remove_file(&other);
                w.fs.add_file_bytes(&other, state.as_bytes().to_vec(), SystemTime::UNIX_EPOCH);
                crate::rescue::cast(&w.p, "Foo", &items, &[], false).unwrap();
            }
            let before = snapshot(&w);
            if thief {
                w.fs.remove_file(&format!(r"{foo}\saves\uno.sav")).unwrap();
                let (fs, reg) = (w.fs.clone(), w.reg.clone());
                *w.f.meanwhile.lock().unwrap() = Some(Box::new(move || {
                    wipe(&fs, &reg, &foo);
                }));
            } else {
                w.f.more.store(30, Ordering::SeqCst);
                wipe(&w.fs, &w.reg, &foo);
            }
            arm(&w, n, false);
            let late = Engine::new(w.p.clone()).recover().expect("son de hace un momento");
            let hit = |w: &World| w.f.count.load(Ordering::SeqCst) >= n;
            let mut done = !hit(&w);
            if thief {
                // Cuando ya han acabado no se lleva nada nadie.
                reboot(&w);
            }
            late();
            done &= !hit(&w);
            reboot(&w);
            if let Some(late) = Engine::new(w.p.clone()).recover() {
                late();
            }
            let mut wrong = diff(&before, &snapshot(&w));
            // Con tantos fallos seguidos, hasta el trozo de una copia a medias se resiste.
            wrong.retain(|d| d.contains(".sav") || d.contains(r"software\foo\juego") || (d.starts_with("sobra") && !d.ends_with(COPYING)));
            assert_eq!(wrong, Vec::<String>::new(), "operación {n}, borrando: {thief}");
            assert!(no_nets(&w), "queda una red: operación {n}, borrando: {thief}");
            if done {
                assert!(n > 3, "{n}");
                break;
            }
        }
    }
}

/// Si justo al acabar Windows aún está borrando, se le espera un momento. Y a los demás discos solo se les
/// pregunta si hay algo en ellos: despertar a uno que duerme son varios segundos.
#[test]
fn la_red_espera_lo_justo() {
    let w = world(false);
    let (foo, mut items) = games(&w);
    let before = snapshot(&w);
    for other_disk in [true, false] {
        w.f.asked.store(false, Ordering::SeqCst);
        let mut net = crate::rescue::cast(&w.p, "", &items, &[], false).unwrap().unwrap();
        assert_eq!(w.f.asked.load(Ordering::SeqCst), other_disk);
        if other_disk {
            wipe(&w.fs, &w.reg, &foo);
        }
        w.f.slow.store(5, Ordering::SeqCst);
        assert!(net.pull(&w.p, true, &[]).1 && no_nets(&w));
        w.f.slow.store(0, Ordering::SeqCst);
        assert_eq!(diff(&before, &snapshot(&w)), [""; 0]);
        items.retain(|i| i.location() != GAME);
    }
}

/// En un disco lleno no se puede pedir que lo devuelto quede a salvo: la red se queda por si acaso hasta que se pueda.
#[test]
fn la_red_espera_a_que_quede_a_salvo() {
    for exfat in [false, true] {
        let w = world(false);
        if exfat {
            *w.fs.foreign.lock().unwrap() = vec![r"D:\$Raiz".into()];
        }
        let (foo, items) = games(&w);
        let before = snapshot(&w);
        let mut net = crate::rescue::cast(&w.p, "", &items, &[], false).unwrap().unwrap();
        wipe(&w.fs, &w.reg, &foo);
        *w.f.full.lock().unwrap() = "D:";
        assert!(!net.pull(&w.p, true, &[]).1 && !no_nets(&w));
        assert_eq!(diff(&before, &snapshot(&w)), [""; 0]);
        *w.f.full.lock().unwrap() = "";
        assert!(net.pull(&w.p, true, &[]).1 && no_nets(&w));
    }
}

/// La red de `rescue`: falle lo que falle y se vaya la luz cuando se vaya, lo del usuario acaba en su sitio
/// y de la red no queda nada en ningún disco.
#[test]
fn la_red_aguanta_cualquier_corte() {
    let (mut tried, mut bad) = (0, Vec::new());
    for no_rename in [false, true] {
        for (cut, back) in WAYS {
            for n in 1.. {
                let w = world(no_rename);
                let (foo, items) = games(&w);
                let before = snapshot(&w);
                *w.f.back.lock().unwrap() = back;
                arm(&w, n, cut);
                // Sin red no se abre el desinstalador. Con ella, se lo lleva todo: antes de que se deje de
                // esperar y después.
                if let Ok(net) = crate::rescue::cast(&w.p, "", &items, &[], false) {
                    let mut net = net.expect("hay partidas");
                    for last in [false, true] {
                        wipe(&w.fs, &w.reg, &foo);
                        net.pull(&w.p, last, &[]);
                    }
                }
                let hit = w.f.count.load(Ordering::SeqCst) >= n;
                reboot(&w);
                for mut net in crate::rescue::recover(&w.p) {
                    net.pull(&w.p, true, &[]);
                }
                let what = format!("N={n} corte={cut} atrás={back:?} sin mover={no_rename}");
                let d = diff(&before, &snapshot(&w));
                if !d.is_empty() || !no_nets(&w) {
                    bad.push(format!("{what}: {d:?} · {:?} {:?}", w.fs.list_dir(r"C:\ProgramData\Raiz\red"), w.fs.list_dir(r"D:\$Raiz")));
                }
                if !hit {
                    break;
                }
                tried += 1;
            }
        }
    }
    none(&bad);
    assert!(tried > 200, "{tried}");
}
