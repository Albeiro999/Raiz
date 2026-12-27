//! La red: lo del usuario, a salvo mientras trabaja un desinstalador que no puede preguntar.
//!
//! Sin ventanas, hay desinstaladores que se llevan también las notas, las partidas o los ajustes: el
//! de Notepad++ borra hasta las notas sin guardar. Con las aplicaciones de la Store lo hace el propio
//! Windows, que borra su carpeta entera. Antes de empezar, cada archivo de esas carpetas
//! recibe un segundo nombre en la de Raíz de su disco (un enlace duro: ni se copia ni ocupa) y se apunta
//! lo que hay en el registro. Al acabar, si falta algo del usuario vuelve a su sitio y la red se quita.
//!
//! Si se deja de esperar con él trabajando, lo que falte vuelve en el momento y la red sigue puesta
//! hasta que acabe. Queda anotada en el disco antes de empezar: si se va la luz a la mitad, lo que
//! falte vuelve al abrir Raíz otra vez. Si entretanto se vuelve a quitar lo mismo hay dos: se recogen
//! juntas, y de lo que tengan las dos vuelve lo de la última.

use std::collections::{BTreeMap, HashSet};
use std::io;
use std::time::Duration;

use chrono::{NaiveDateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::model::{Leftover, Personal, Target};
use crate::platform::{FsEntry, Platform};
use crate::quarantine::{self, RegTree};
use crate::{personal, winpath};

const FOLDER: &str = "red";
const SHEET: &str = "red.json";
/// Con más archivos solo se guarda lo que es del usuario, sin lo que lo acompaña.
const MAX_FILES: usize = 20_000;
/// Donde no hay enlaces (exFAT, la red) se copia al disco de Windows, hasta aquí.
const MAX_COPY: u64 = 2 << 30;
/// Windows tarda un momento en soltar una carpeta recién borrada.
const PAUSE: Duration = Duration::from_millis(if cfg!(test) { 1 } else { 300 });
const PAUSES: usize = 10;
/// La hora a la que se puso, en el nombre de su carpeta.
const STAMP: &str = "%Y%m%d-%H%M%S-%3f";
/// Segundos en los que su desinstalador puede seguir trabajando aunque Raíz se haya cerrado.
const FRESH: i64 = 3600;

#[derive(Default, Serialize, Deserialize)]
struct Sheet {
    /// El programa que se quitaba.
    #[serde(default)]
    program: String,
    folders: Vec<Folder>,
    keys: Vec<Key>,
    /// Los permisos propios de cada carpeta por la que se llega a los archivos. Sin ellos, la
    /// aplicación de la Store que se vuelva a instalar no puede abrir lo que le devolvió Raíz.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    rules: BTreeMap<String, String>,
    /// La parte de la red que está en cada uno de los demás discos.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    homes: Vec<String>,
}

#[derive(Serialize, Deserialize)]
struct Folder {
    target: Target,
    files: Vec<File>,
}

#[derive(Serialize, Deserialize)]
struct File {
    /// Su nombre en la red.
    stored: String,
    path: String,
    /// Es del usuario. Si solo falta lo demás, no se devuelve nada.
    yours: bool,
    /// Es una copia: al volver toma los permisos de su sitio.
    #[serde(default)]
    copied: bool,
    /// Está en su propio disco, que no es el de Windows.
    #[serde(default)]
    there: bool,
}

#[derive(Serialize, Deserialize)]
struct Key {
    target: Target,
    tree: RegTree,
}

/// No se ha empezado a quitar un programa porque no se ha podido poner a salvo lo del usuario.
#[derive(Clone, Copy, Debug)]
pub struct Unsafe {
    pub kind: Personal,
    /// La quita Windows: no tiene unas ventanas que pregunten.
    pub store: bool,
}

impl std::fmt::Display for Unsafe {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(if self.store { UNSAFE_STORE } else { UNSAFE })
    }
}

impl std::error::Error for Unsafe {}

pub(crate) const UNSAFE: &str = "podría llevarse cosas tuyas y no se han podido poner a salvo. Quítalo con sus ventanas";
pub(crate) const UNSAFE_STORE: &str = "Windows borraría cosas tuyas y no se han podido poner a salvo. Cópialas a otro sitio y quítala desde la Configuración de Windows";

/// Una red puesta. Si se pierde sin recogerla, la recoge [`recover`].
pub(crate) struct Net {
    /// Su carpeta: no hay dos iguales.
    pub(crate) dir: String,
    sheet: Sheet,
}

fn base(p: &Platform) -> Option<String> {
    quarantine::store_dir(p).map(|d| winpath::join(&d, FOLDER))
}

/// Pone la red debajo de lo que hay del usuario en `items`, que son de `program`. `home`: sus carpetas.
/// `None` si no hay nada que guardar. Si algo suyo no se puede guardar, falla: sin red no se empieza.
pub(crate) fn cast(p: &Platform, program: &str, items: &[Leftover], home: &[String], game: bool) -> io::Result<Option<Net>> {
    let home: Vec<String> = home.iter().map(|d| winpath::norm(d)).collect();
    let at_home = |path: &str| {
        let n = winpath::norm(path);
        home.iter().any(|h| winpath::within_norm(&n, h))
    };
    let mut found = Vec::new();
    let mut sheet = Sheet { program: program.to_string(), ..Default::default() };
    for it in items.iter().filter(|i| i.personal.is_some()) {
        match &it.target {
            Target::Path { path, .. } => {
                let played = game && !at_home(path) && !p.dirs.user_profile.is_empty() && winpath::is_within(path, &p.dirs.user_profile);
                let mut files = personal::files(p, path, played);
                // En la carpeta del programa, lo demás es el programa. Lo que solo está en la nube ya está
                // a salvo: OneDrive guarda un mes lo que se borra.
                files.retain(|(e, yours)| !e.remote && (*yours || !at_home(&e.path)));
                if files.len() > MAX_FILES {
                    files.retain(|(_, yours)| *yours);
                }
                if files.iter().any(|(_, yours)| *yours) {
                    found.push((it.target.clone(), files));
                }
            }
            Target::RegKey { hive, path } => sheet.keys.push(Key { target: it.target.clone(), tree: quarantine::export_key(p, *hive, path).map_err(io::Error::other)? }),
            _ => {}
        }
    }
    if found.is_empty() && sheet.keys.is_empty() {
        return Ok(None);
    }
    let base = base(p).ok_or(io::ErrorKind::NotFound)?;
    quarantine::secure_store(p)?;
    p.fs.create_dir_all(&base)?;
    let dir = loop {
        let dir = winpath::join(&base, &format!("{}-{}", Utc::now().format(STAMP), std::process::id()));
        match p.fs.create_dir(&dir) {
            // Dos en el mismo instante: esta, un poco después.
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => std::thread::sleep(Duration::from_millis(1)),
            made => break made.map(|()| dir)?,
        }
    };
    let mut net = Net { dir, sheet };
    match net.fill(p, found) {
        Ok(()) => Ok(Some(net)),
        Err(e) => {
            net.remove(p);
            Err(e)
        }
    }
}

impl Net {
    /// El programa que se quitaba.
    pub(crate) fn program(&self) -> &str {
        &self.sheet.program
    }

    /// Prepara la red en los demás discos en los que hay algo suyo.
    fn spread(&mut self, p: &Platform, found: &[(Target, Vec<(FsEntry, bool)>)]) -> io::Result<()> {
        let own = quarantine::drive(&self.dir);
        let used: HashSet<String> = found.iter().flat_map(|(_, files)| files).map(|(e, _)| quarantine::drive(&e.path)).filter(|d| *d != own).collect();
        if used.is_empty() {
            return Ok(());
        }
        let name = winpath::file_name(&self.dir);
        self.sheet.homes = quarantine::other_drives(p).iter().filter(|d| used.contains(*d)).map(|d| quarantine::home_dir(d, &name)).collect();
        // Primero se apunta dónde: si se va la luz, no se queda nada perdido en otro disco.
        self.note(p)?;
        self.sheet.homes.retain(|h| quarantine::make_home(p, h).is_ok());
        Ok(())
    }

    fn home(&self, path: &str) -> Option<&String> {
        let d = quarantine::drive(path);
        self.sheet.homes.iter().find(|h| quarantine::drive(h) == d)
    }

    /// Dónde está en la red.
    fn place(&self, f: &File) -> String {
        winpath::join(self.home(&f.path).filter(|_| f.there).unwrap_or(&self.dir), &f.stored)
    }

    fn fill(&mut self, p: &Platform, found: Vec<(Target, Vec<(FsEntry, bool)>)>) -> io::Result<()> {
        self.spread(p, &found)?;
        let (mut count, mut room, mut seen) = (0usize, MAX_COPY, HashSet::new());
        for (target, files) in found {
            let mut folder = Folder { target, files: Vec::new() };
            for (e, yours) in files {
                count += 1;
                let stored = count.to_string();
                let there = self.home(&e.path).is_some_and(|h| p.fs.link_file(&e.path, &winpath::join(h, &stored)).is_ok());
                let to = winpath::join(&self.dir, &stored);
                let copied = !there && p.fs.link_file(&e.path, &to).is_err();
                if copied {
                    let copy = if e.size > room { Err(io::ErrorKind::FileTooLarge.into()) } else { p.fs.copy_file(&e.path, &to) };
                    match copy {
                        Ok(()) => room -= e.size,
                        // Se acaba de ir él solo: ya no hay nada que guardar.
                        Err(_) if p.fs.missing(&e.path) => continue,
                        Err(e) if yours => return Err(e),
                        Err(_) => continue,
                    }
                }
                let mut dir = winpath::parent(&e.path);
                while let Some(d) = dir.filter(|d| seen.insert(winpath::norm(d))) {
                    if let Some(rules) = p.fs.permissions(&d).and_then(|r| own_rules(&r)) {
                        self.sheet.rules.insert(winpath::norm(&d), rules);
                    }
                    dir = winpath::parent(&d);
                }
                folder.files.push(File { stored, path: e.path, yours, copied, there });
            }
            self.sheet.folders.push(folder);
        }
        // Sin apunte no hay red que valga: tras un corte de luz no se sabría de dónde es cada cosa.
        self.note(p)
    }

    /// Espera a que quede a salvo: lo que venga después puede ser en otro disco, que lleva su cuenta aparte.
    fn note(&self, p: &Platform) -> io::Result<()> {
        let data = serde_json::to_vec(&self.sheet).map_err(io::Error::other)?;
        p.fs.write_atomic(&winpath::join(&self.dir, SHEET), &data)?;
        quarantine::settle(p, &self.dir)
    }

    /// Devuelve a su sitio lo que falte. Con `last` el desinstalador ya ha acabado y la red se quita.
    /// `newer`: las más nuevas que siguen puestas, la última primero; lo que tengan ellas lo devuelven
    /// ellas. Da las carpetas y claves que han vuelto, y si ya no hay red.
    pub(crate) fn pull(&self, p: &Platform, last: bool, newer: &[&Net]) -> (Vec<Target>, bool) {
        self.bring(p, last, newer, PAUSES)
    }

    /// `pauses`: cuántas veces puede esperar a que Windows suelte algo.
    fn bring(&self, p: &Platform, last: bool, newer: &[&Net], mut pauses: usize) -> (Vec<Target>, bool) {
        let theirs: HashSet<String> = newer.iter().flat_map(|n| &n.sheet.folders).flat_map(|d| &d.files).map(|f| winpath::norm(&f.path)).collect();
        let mut back = Vec::new();
        let mut all = true;
        for folder in &self.sheet.folders {
            let (mut gone, mut unsure) = folder.look(p);
            while unsure && pauses > 0 {
                pauses -= 1;
                std::thread::sleep(PAUSE);
                (gone, unsure) = folder.look(p);
            }
            all &= !unsure;
            if !gone.iter().any(|f| f.yours) {
                continue;
            }
            // Lo suyo, lo último: si se va la luz, mientras falte se sigue la próxima vez.
            gone.sort_by_key(|f| f.yours);
            for f in gone {
                // Falta y lo tiene una más nueva: si vuelve el de esta, el último se pierde.
                if theirs.contains(&winpath::norm(&f.path)) {
                    all = false;
                    continue;
                }
                let mut done = self.put_back(p, f, last);
                while !done && pauses > 0 {
                    pauses -= 1;
                    std::thread::sleep(PAUSE);
                    done = self.put_back(p, f, last);
                }
                all &= done;
            }
            back.push(folder.target.clone());
        }
        for k in &self.sheet.keys {
            let Target::RegKey { hive, path } = &k.target else { continue };
            let now = if p.reg.key_exists(*hive, path) { quarantine::export_key(p, *hive, path).ok() } else { None };
            if lost(path, now.as_ref(), &k.tree) {
                // Los valores que ya están no se pisan: primero, los de las más nuevas.
                let theirs = newer.iter().flat_map(|n| &n.sheet.keys).filter(|o| o.target == k.target);
                all &= theirs.chain([k]).all(|o| quarantine::import_key(p, *hive, path, &o.tree).is_ok());
                back.push(k.target.clone());
            }
        }
        // Si algo no ha podido volver, se intenta otra vez al abrir Raíz. Lo que ha vuelto en otro disco tiene
        // que estar a salvo allí antes de tirar el apunte.
        let done = all && last && (back.is_empty() || self.sheet.homes.iter().all(|h| quarantine::settle(p, h).is_ok()));
        if done {
            self.remove(p);
        }
        (back, done)
    }

    fn put_back(&self, p: &Platform, f: &File, last: bool) -> bool {
        let from = self.place(f);
        if !p.fs.exists(&from) {
            return p.fs.missing(&from);
        }
        if f.there && self.home(&f.path).is_some_and(|h| quarantine::check_home(p, h).is_err()) {
            return false;
        }
        let Some(parent) = winpath::parent(&f.path) else { return false };
        if self.make_dir(p, &parent).is_err() {
            return false;
        }
        // De un corte de luz a media copia queda un trozo.
        let half = winpath::join(&parent, quarantine::COPYING);
        if p.fs.exists(&half) {
            let _ = p.fs.remove_file(&half);
        }
        // Mientras siga trabajando se lo puede llevar otra vez: la red se queda con el suyo.
        let back = || if last { p.fs.rename(&from, &f.path) } else { p.fs.link_file(&from, &f.path) };
        // El enlace conserva sus permisos; una copia toma los de su sitio.
        (!f.copied && back().is_ok()) || quarantine::copy_missing(p, &from, &f.path).is_ok()
    }

    /// Vuelve a hacer la carpeta de un archivo, y las de encima que falten, con los permisos que tenían.
    fn make_dir(&self, p: &Platform, dir: &str) -> io::Result<()> {
        if self.sheet.rules.is_empty() || p.fs.exists(dir) {
            return p.fs.create_dir_all(dir);
        }
        if let Some(up) = winpath::parent(dir) {
            self.make_dir(p, &up)?;
        }
        match self.sheet.rules.get(&winpath::norm(dir)) {
            Some(rules) if p.fs.create_dir_as(dir, rules).is_ok() => Ok(()),
            _ => p.fs.create_dir_all(dir),
        }
    }

    /// Se olvida de lo que el usuario quita a propósito: eso ya no vuelve. `true` si no queda nada
    /// suyo que guardar, y entonces la red se quita.
    pub(crate) fn forget(&mut self, p: &Platform, what: &[&Target]) -> bool {
        let taken = |f: &File| what.iter().any(|t| matches!(t, Target::Path { path, .. } if winpath::is_within(&f.path, path)));
        let held = |k: &Key| what.iter().any(|t| **t == k.target || crate::scan::covers(t, &k.target) || crate::scan::covers(&k.target, t));
        let keys = self.sheet.keys.len();
        self.sheet.keys.retain(|k| !held(k));
        let mut gone = Vec::new();
        for folder in &mut self.sheet.folders {
            gone.extend(folder.files.extract_if(.., |f| taken(f)));
        }
        self.sheet.folders.retain(|d| d.files.iter().any(|f| f.yours));
        if self.sheet.folders.is_empty() && self.sheet.keys.is_empty() {
            self.remove(p);
            return true;
        }
        if !gone.is_empty() || self.sheet.keys.len() != keys {
            let _ = self.note(p);
        }
        for f in gone {
            let _ = p.fs.remove_file(&self.place(&f));
        }
        false
    }

    /// Quita la red sin devolver nada. El apunte, lo primero: sin él ya no se devuelve. Si hay parte en otro
    /// disco, el apunte sigue hasta que se quite, y dice solo dónde está.
    pub(crate) fn remove(&self, p: &Platform) {
        if !self.sheet.homes.is_empty() {
            let rest = Net { dir: self.dir.clone(), sheet: Sheet { homes: self.sheet.homes.clone(), ..Default::default() } };
            let _ = rest.note(p);
            let mut all = true;
            for home in &self.sheet.homes {
                all &= p.fs.missing(home) || quarantine::empty_home(p, home).is_ok();
                quarantine::tidy(p, home);
            }
            if !all {
                return;
            }
        }
        let _ = p.fs.remove_file(&winpath::join(&self.dir, SHEET));
        let _ = p.fs.remove_dir_all(&self.dir);
    }
}

impl Folder {
    /// Los archivos que faltan, y si de alguno no se sabe: Windows lo está borrando o su disco no está puesto.
    fn look(&self, p: &Platform) -> (Vec<&File>, bool) {
        let (gone, unsure): (Vec<&File>, Vec<&File>) = self.files.iter().filter(|f| !p.fs.exists(&f.path)).partition(|f| p.fs.missing(&f.path));
        (gone, !unsure.is_empty())
    }
}

/// De los permisos de una carpeta, los que se le dieron a ella: los que hereda vuelven solos. `None` si
/// no tiene ninguno propio.
fn own_rules(sddl: &str) -> Option<String> {
    let (mut out, mut rest, mut own) = (String::new(), sddl, false);
    while let Some(open) = rest.find('(') {
        let mut depth = 0i32;
        let close = open + rest[open..].find(|c| {
            depth += i32::from(c == '(') - i32::from(c == ')');
            depth == 0
        })?;
        // `(A;OICIID;FA;;;SY)`: qué hace, cómo se hereda (`ID`: le viene de la de encima), qué deja y a quién.
        let inherited = rest[open..close].split(';').nth(1).is_some_and(|f| f.as_bytes().chunks(2).any(|c| c == b"ID"));
        out += &rest[..if inherited { open } else { close + 1 }];
        own |= !inherited;
        rest = &rest[close + 1..];
    }
    own.then(|| out + rest)
}

/// ¿Falta en `now` algo del usuario que había en `then`?
fn lost(path: &str, now: Option<&RegTree>, then: &RegTree) -> bool {
    let gone = |name: &str| !now.is_some_and(|n| n.values.iter().any(|v| v.name.eq_ignore_ascii_case(name)));
    let below = |name: &str| now.and_then(|n| n.subkeys.iter().find(|(x, _)| x.eq_ignore_ascii_case(name))).map(|(_, t)| t);
    (personal::of_key(path, &then.values).is_some() && (now.is_none() || then.values.iter().any(|v| gone(&v.name))))
        || then.subkeys.iter().any(|(name, sub)| lost(&format!(r"{path}\{name}"), below(name), sub))
}

/// Recoge las redes de un Raíz que se cerró a la mitad: lo que falte vuelve a su sitio. Da las que
/// siguen puestas, de la más vieja a la más nueva: si son de hace un momento, su desinstalador puede
/// no haber acabado; si no, es que algo no ha podido volver.
pub(crate) fn recover(p: &Platform) -> Vec<Net> {
    let mut left = Vec::new();
    let mut nets: Vec<_> = base(p).map(|d| p.fs.list_dir(&d)).unwrap_or_default().into_iter().filter(|e| e.is_dir && !e.is_link && p.fs.is_trusted(&e.path)).collect();
    if nets.is_empty() {
        return left;
    }
    // La última primero: si hay dos del mismo, tiene lo más nuevo. El nombre empieza por la hora.
    nets.sort_by(|a, b| b.name.cmp(&a.name));
    // La de otro Raíz que sigue abierto está en uso.
    let me = std::process::id();
    let open: Vec<u32> = p.sys.processes().into_iter().filter(|x| x.pid != me && x.name.to_lowercase().starts_with("raiz")).map(|x| x.pid).collect();
    for e in nets {
        let (stamp, owner) = e.name.rsplit_once('-').unwrap_or_default();
        if owner.parse().is_ok_and(|pid| open.contains(&pid)) {
            continue;
        }
        let last = NaiveDateTime::parse_from_str(stamp, STAMP).map_or(true, |t| (Utc::now() - t.and_utc()).num_seconds().abs() > FRESH);
        let note = winpath::join(&e.path, SHEET);
        let sheet = p.fs.read_file(&note, 256 << 20).and_then(|d| serde_json::from_slice(&d).ok());
        let net = Net { dir: e.path, sheet: Sheet::default() };
        match sheet {
            Some(sheet) => {
                let net = Net { sheet, ..net };
                // Con una de hace horas nadie acaba de borrar nada: no se hace esperar a la ventana.
                let (_, gone) = net.bring(p, last, &left.iter().collect::<Vec<_>>(), if last { 0 } else { PAUSES });
                if !gone {
                    left.push(net);
                }
            }
            // Sin apunte no se llegó a abrir ningún desinstalador.
            None if p.fs.missing(&note) => net.remove(p),
            // Lo hay y ahora no se puede leer: otra vez será.
            None => {}
        }
    }
    left.reverse();
    left
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::SystemTime;

    use super::*;
    use crate::engine::Engine;
    use crate::mem::{Job, MemFs, MemRegistry, NullSystem};
    use crate::model::*;
    use crate::platform::{FileSystem, KnownDirs, RegValue, Registry};

    const HOME: &str = r"C:\Program Files\Notepad++";
    const DATA: &str = r"C:\Users\Ana\AppData\Roaming\Notepad++";
    const NOTE: &str = r"C:\Users\Ana\AppData\Roaming\Notepad++\backup\new 1@2026-12-26_101010";
    const KEY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Notepad++";

    struct Pc {
        fs: Arc<MemFs>,
        reg: Arc<MemRegistry>,
        sys: std::sync::Mutex<Arc<NullSystem>>,
    }

    /// Notepad++ con una nota sin guardar, sus ajustes y una caché.
    fn pc() -> Pc {
        let (fs, now) = (Arc::new(MemFs::new()), SystemTime::now());
        for (path, data) in [
            (format!(r"{HOME}\notepad++.exe"), "programa"),
            (format!(r"{HOME}\uninstall.exe"), "adiós"),
            (NOTE.into(), "la lista de la compra"),
            (format!(r"{DATA}\session.xml"), "<nota/>"),
            (format!(r"{DATA}\config.xml"), "<ajustes/>"),
            (format!(r"{DATA}\cache\trozo.bin"), "caché"),
        ] {
            fs.add_file_bytes(&path, data.as_bytes().to_vec(), now);
        }
        let reg = Arc::new(MemRegistry::new());
        for (name, data) in [("DisplayName", "Notepad++ (64-bit x64)"), ("Publisher", "Notepad++ Team"), ("InstallLocation", HOME), ("UninstallString", r"C:\Program Files\Notepad++\uninstall.exe"), ("QuietUninstallString", r#""C:\Program Files\Notepad++\uninstall.exe" /S"#)] {
            reg.set_value(Hive::LocalMachine, KEY, &RegValue::sz(name, data)).unwrap();
        }
        Pc { fs, reg, sys: Default::default() }
    }

    impl Pc {
        /// Raíz en este equipo, que tiene dos discos, con lo que hace el desinstalador.
        fn raiz(&self, job: impl Fn(&MemFs, &MemRegistry) + Send + Sync + 'static) -> Engine {
            let dirs = KnownDirs::standard("Ana");
            let (fs, reg) = (self.fs.clone(), self.reg.clone());
            let drives = [r"C:\", r"D:\"].map(|root| Drive { root: root.into(), ..Default::default() }).to_vec();
            let sys = Arc::new(NullSystem { job: Job(Some(Arc::new(move || job(&fs, &reg)))), drives, ..Default::default() });
            *self.sys.lock().unwrap() = sys.clone();
            Engine::new(Platform { reg: self.reg.clone(), fs: self.fs.clone(), sys, env: Arc::new(dirs.env_map()), dirs, demo: false })
        }

        /// Acaba un desinstalador al que ya no se esperaba. `i`: cuál de los que siguen, si hay varios.
        fn ends(&self, i: usize) {
            let job = self.sys.lock().unwrap().open.lock().unwrap().remove(i);
            job.0.unwrap()();
        }

        /// Pasan unos días sin abrir Raíz.
        fn ages(&self) {
            for (i, net) in self.fs.list_dir(r"C:\ProgramData\Raiz\red").into_iter().enumerate() {
                self.fs.rename(&net.path, &format!(r"C:\ProgramData\Raiz\red\20260101-10101{i}-000-7")).unwrap();
            }
        }

        fn text(&self, path: &str) -> Option<String> {
            self.fs.read_file(path, 999).map(|d| String::from_utf8(d).unwrap())
        }
    }

    /// Lo que hace de verdad el de Notepad++ cuando no puede preguntar.
    fn takes_all(fs: &MemFs, reg: &MemRegistry) {
        fs.remove_dir_all(HOME).unwrap();
        fs.remove_dir_all(DATA).unwrap();
        reg.delete_key_tree(Hive::LocalMachine, KEY).unwrap();
    }

    fn nets(e: &Engine) -> usize {
        e.p.fs.list_dir(&base(&e.p).unwrap()).len()
    }

    /// Lo quita y mira lo que queda.
    fn quit(e: &Engine, silent: bool) -> ScanReport {
        let prog = e.programs().into_iter().find(|p| p.name.starts_with("Notepad++")).unwrap();
        let anchors = e.prepare(&prog);
        e.run_uninstaller(&prog, silent, false, &AtomicBool::new(false)).unwrap();
        e.scan(&prog, &anchors, ScanMode::AfterUninstall, &|_| {})
    }

    #[test]
    fn las_notas_que_borra_el_desinstalador_vuelven() {
        let pc = pc();
        let e = pc.raiz(takes_all);
        let r = quit(&e, true);
        assert_eq!(pc.text(NOTE).as_deref(), Some("la lista de la compra"));
        assert_eq!(pc.text(&format!(r"{DATA}\session.xml")).as_deref(), Some("<nota/>"), "sin ella, Notepad++ no enseñaría la nota");
        assert!(!pc.fs.exists(&format!(r"{DATA}\cache")) && !pc.fs.exists(HOME), "ni la caché ni el programa son del usuario");
        let it = r.items.iter().find(|i| i.location() == DATA).unwrap();
        assert_eq!((it.personal, it.selected, &it.evidence[0]), (Some(Personal::Documents), false, &Evidence::PutBack));
        assert_eq!(nets(&e), 0, "la red se quita");
    }

    /// En el disco de los juegos la red se pone en él: ni se copia al de Windows ni importa lo que ocupe.
    #[test]
    fn cada_disco_tiene_su_red() {
        const BIG: &str = r"D:\Notepad++\backup\new 2@2026-12-26_101010";
        const BOX: &str = r"D:\$Raiz";
        let pc = pc();
        pc.reg.set_value(Hive::LocalMachine, KEY, &RegValue::sz("InstallLocation", r"D:\Notepad++")).unwrap();
        pc.fs.add_file(r"D:\Notepad++\notepad++.exe", 1, SystemTime::now());
        pc.fs.add_file(BIG, 9 << 30, SystemTime::now());
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let look = seen.clone();
        let e = pc.raiz(move |fs, _| {
            let store = |dir: &str| fs.list_dir(dir).iter().flat_map(|net| fs.list_dir(&net.path)).map(|f| (f.name, f.size > 1 << 30)).collect::<Vec<_>>();
            look.lock().unwrap().extend([store(r"C:\ProgramData\Raiz\red"), store(BOX)]);
            fs.remove_dir_all(r"D:\Notepad++").unwrap();
            fs.remove_dir_all(DATA).unwrap();
        });
        quit(&e, true);
        assert_eq!(pc.fs.stat(BIG).map(|f| f.size), Some(9 << 30));
        assert!(pc.text(NOTE).is_some() && !pc.fs.exists(r"D:\Notepad++\notepad++.exe"));
        let seen = seen.lock().unwrap();
        assert!(seen[0].iter().all(|(_, big)| !big) && seen[1].iter().map(|(_, big)| *big).collect::<Vec<_>>() == [true], "{seen:?}");
        assert!(nets(&e) == 0 && !pc.fs.exists(BOX) && *pc.fs.hidden.lock().unwrap() == [BOX]);
    }

    /// En exFAT no se sabe de quién es cada cosa: ahí no se guarda nada, se copia al de Windows.
    #[test]
    fn donde_no_hay_permisos_se_copia() {
        const SAVE: &str = r"D:\Notepad++\backup\otra@2026-12-26_101010";
        let pc = pc();
        pc.reg.set_value(Hive::LocalMachine, KEY, &RegValue::sz("InstallLocation", r"D:\Notepad++")).unwrap();
        pc.fs.add_file_bytes(SAVE, b"otra lista".to_vec(), SystemTime::now());
        *pc.fs.foreign.lock().unwrap() = vec![r"D:\$Raiz".into()];
        let e = pc.raiz(|fs, _| fs.remove_dir_all(r"D:\Notepad++").unwrap());
        quit(&e, true);
        assert_eq!((pc.text(SAVE).as_deref(), nets(&e), pc.fs.exists(r"D:\$Raiz")), (Some("otra lista"), 0, false));
    }

    /// Se desenchufa ese disco con el desinstalador a medias, y se vuelve a enchufar otro día.
    #[test]
    fn la_red_espera_a_que_vuelva_su_disco() {
        const SAVE: &str = r"D:\Notepad++\backup\otra@2026-12-26_101010";
        let pc = pc();
        pc.reg.set_value(Hive::LocalMachine, KEY, &RegValue::sz("InstallLocation", r"D:\Notepad++")).unwrap();
        pc.fs.add_file(r"D:\Notepad++\notepad++.exe", 1, SystemTime::now());
        pc.fs.add_file_bytes(SAVE, b"otra lista".to_vec(), SystemTime::now());
        let e = pc.raiz(|_, _| {});
        leave(&pc, &e);
        pc.fs.remove_dir_all(r"D:\Notepad++").unwrap();
        pc.fs.remove_dir_all(DATA).unwrap();
        pc.ages();
        let letter = |from, to| pc.fs.change_letter(from, to);
        letter("D:", "X:");
        // No está; o está y no deja mirar su red.
        for away in [r"D:\", r"D:\", r"D:\$Raiz"] {
            *pc.fs.unknown.lock().unwrap() = vec![away.into()];
            assert!(recover(&e.p).len() == 1 && pc.text(NOTE).is_some(), "lo de los demás discos no espera");
        }
        letter("X:", "D:");
        pc.fs.unknown.lock().unwrap().clear();
        // Alguien ha puesto otra en su lugar: de esa no se devuelve nada.
        *pc.fs.foreign.lock().unwrap() = vec![r"D:\$Raiz".into()];
        assert!(recover(&e.p).len() == 1 && pc.text(SAVE).is_none());
        pc.fs.foreign.lock().unwrap().clear();
        assert!(recover(&e.p).is_empty());
        assert_eq!((pc.text(SAVE).as_deref(), nets(&e), pc.fs.exists(r"D:\$Raiz")), (Some("otra lista"), 0, false));
    }

    /// Con sus ventanas, el desinstalador pregunta: manda lo que se le conteste.
    #[test]
    fn si_pregunta_el_no_se_mete_nadie() {
        let pc = pc();
        let e = pc.raiz(takes_all);
        quit(&e, false);
        assert!(!pc.fs.exists(DATA));
    }

    #[test]
    fn lo_que_no_es_del_usuario_se_va() {
        let pc = pc();
        let e = pc.raiz(|fs, reg| {
            fs.remove_dir_all(HOME).unwrap();
            fs.remove_file(&format!(r"{DATA}\config.xml")).unwrap();
            fs.write_file(NOTE, b"otra cosa").unwrap();
            reg.delete_key_tree(Hive::LocalMachine, KEY).unwrap();
        });
        let r = quit(&e, true);
        assert!(!pc.fs.exists(&format!(r"{DATA}\config.xml")), "la nota sigue en su sitio: no hay nada que devolver");
        assert_eq!(pc.text(NOTE).as_deref(), Some("otra cosa"), "lo que está no se toca");
        assert!(r.items.iter().all(|i| !i.evidence.contains(&Evidence::PutBack)));
        assert_eq!(nets(&e), 0);
    }

    /// Los servidores apuntados en el registro son del usuario igual que un archivo.
    #[test]
    fn las_claves_tambien_vuelven() {
        let site = r"Software\Martin Prikryl\WinSCP 2\Sessions\casa";
        let app = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\winscp3_is1";
        let pc = pc();
        for (name, data) in [("DisplayName", "WinSCP 6.3.5"), ("Publisher", "Martin Prikryl"), ("InstallLocation", r"C:\Program Files (x86)\WinSCP"), ("UninstallString", r#""C:\Program Files (x86)\WinSCP\unins000.exe""#)] {
            pc.reg.set_value(Hive::LocalMachine, app, &RegValue::sz(name, data)).unwrap();
        }
        pc.fs.add_file(r"C:\Program Files (x86)\WinSCP\unins000.exe", 1, SystemTime::now());
        pc.reg.set_value(Hive::CurrentUser, site, &RegValue::sz("HostName", "example.com")).unwrap();
        pc.reg.set_value(Hive::CurrentUser, r"Software\Martin Prikryl\WinSCP 2\DragExt", &RegValue::dword("DDExtEnabled", 1)).unwrap();
        let winscp = |e: &Engine| e.programs().into_iter().find(|p| p.name.starts_with("WinSCP")).unwrap();
        let run = |job: fn(&MemRegistry)| {
            let e = pc.raiz(move |_, reg| job(reg));
            e.run_uninstaller(&winscp(&e), true, false, &AtomicBool::new(false)).unwrap();
            assert_eq!(nets(&e), 0);
        };
        run(|reg| reg.delete_key_tree(Hive::CurrentUser, r"Software\Martin Prikryl\WinSCP 2\DragExt").unwrap());
        assert!(!pc.reg.key_exists(Hive::CurrentUser, r"Software\Martin Prikryl\WinSCP 2\DragExt"), "eso es del programa");
        run(|reg| reg.delete_key_tree(Hive::CurrentUser, r"Software\Martin Prikryl").unwrap());
        assert_eq!(pc.reg.string(Hive::CurrentUser, site, "HostName").as_deref(), Some("example.com"));
        // Dos veces el mismo, y entre una y otra ha cambiado: vuelve lo último, acabe quien acabe antes.
        let e = pc.raiz(|_, _| {});
        pc.sys.lock().unwrap().left.store(true, Ordering::Relaxed);
        for host in ["uno.example", "dos.example"] {
            pc.reg.set_value(Hive::CurrentUser, site, &RegValue::sz("HostName", host)).unwrap();
            e.run_uninstaller(&winscp(&e), true, false, &AtomicBool::new(false)).unwrap();
        }
        for left in [2, 0] {
            assert_eq!(nets(&e), 2);
            pc.reg.delete_key_tree(Hive::CurrentUser, r"Software\Martin Prikryl").unwrap();
            pc.ends(0);
            assert_eq!(pc.reg.string(Hive::CurrentUser, site, "HostName").as_deref(), Some("dos.example"));
            assert_eq!(nets(&e), left);
        }
    }

    /// Se abre su desinstalador y se deja de esperarlo («Ya terminó») con él trabajando.
    fn leave(pc: &Pc, e: &Engine) -> (Program, Anchors) {
        let prog = e.programs().into_iter().find(|p| p.name.starts_with("Notepad++")).unwrap();
        let anchors = e.prepare(&prog);
        let before = nets(e);
        pc.sys.lock().unwrap().left.store(true, Ordering::Relaxed);
        assert_eq!(e.run_uninstaller(&prog, true, false, &AtomicBool::new(false)).unwrap(), UninstallOutcome::Cancelled);
        assert!(nets(e) == before + 1 && e.unfinished());
        (prog, anchors)
    }

    /// Se dice que no antes de que se abra: por ejemplo, al cerrar la ventana con el punto de
    /// restauración a medias.
    #[test]
    fn si_se_dice_que_no_a_tiempo_ni_se_abre() {
        let pc = pc();
        let e = pc.raiz(|_, _| panic!("se ha abierto"));
        let prog = e.programs().into_iter().find(|p| p.name.starts_with("Notepad++")).unwrap();
        for silent in [true, false] {
            assert_eq!(e.run_uninstaller(&prog, silent, false, &AtomicBool::new(true)).unwrap(), UninstallOutcome::Cancelled);
        }
        assert!(nets(&e) == 0 && !e.unfinished());
    }

    /// Si se deja de esperar, lo que falte vuelve en el momento; y lo que se lleve después, cuando acabe.
    #[test]
    fn aunque_se_deje_de_esperar_vuelve_todo() {
        let pc = pc();
        let e = pc.raiz(takes_all);
        let (prog, anchors) = leave(&pc, &e);
        assert_eq!(pc.text(NOTE).as_deref(), Some("la lista de la compra"));
        let r = e.scan(&prog, &anchors, ScanMode::AfterUninstall, &|_| {});
        assert_eq!(r.put_back().map(|i| i.location()).collect::<Vec<_>>(), [DATA]);
        pc.fs.remove_dir_all(DATA).unwrap();
        pc.ends(0);
        assert_eq!(pc.text(NOTE).as_deref(), Some("la lista de la compra"), "tenía otro nombre en la red");
        assert!(nets(&e) == 0 && !e.unfinished());
        e.finish(Duration::from_secs(999));
    }

    /// Se cierra Raíz de golpe (o se va la luz) con el desinstalador a medias.
    #[test]
    fn lo_que_se_quedo_a_medias_vuelve_al_abrir() {
        let pc = pc();
        let e = pc.raiz(takes_all);
        leave(&pc, &e);
        pc.fs.remove_dir_all(DATA).unwrap();
        // Otro Raíz abierto a la vez no la toca: ya se encarga él.
        let mine = e.p.fs.list_dir(&base(&e.p).unwrap())[0].path.clone();
        let theirs = format!("{}-1000", mine.rsplit_once('-').unwrap().0);
        pc.fs.rename(&mine, &theirs).unwrap();
        let mut p = e.p.clone();
        p.sys = Arc::new(NullSystem { running: vec![r"C:\Program Files\Raiz\raiz.exe".into()], ..Default::default() });
        assert!(recover(&p).is_empty() && !pc.fs.exists(NOTE));
        // Se cerró: lo que falta vuelve, y la que se quedó sin apuntar se tira. Pero es de hace un
        // momento: su desinstalador puede seguir trabajando.
        pc.fs.create_dir_all(r"C:\ProgramData\Raiz\red\20261226-101010-000-7").unwrap();
        pc.fs.add_file(r"C:\ProgramData\Raiz\red\20261226-101010-000-9\red.json", 9, SystemTime::now());
        let fresh = recover(&e.p);
        assert_eq!(pc.text(NOTE).as_deref(), Some("la lista de la compra"));
        assert!(fresh.len() == 1 && nets(&e) == 2, "la que no se entiende no se tira");
        pc.fs.remove_dir_all(r"C:\ProgramData\Raiz\red\20261226-101010-000-9").unwrap();
        pc.fs.remove_dir_all(DATA).unwrap();
        fresh[0].pull(&e.p, true, &[]);
        assert!(pc.fs.exists(NOTE) && nets(&e) == 0);
    }

    /// La de hace días se recoge al abrir, y listo.
    #[test]
    fn la_red_vieja_se_quita_al_abrir() {
        let pc = pc();
        let e = pc.raiz(takes_all);
        leave(&pc, &e);
        pc.fs.remove_dir_all(DATA).unwrap();
        pc.ages();
        // Algo ocupa su sitio: la red espera a que se quite.
        let backup = winpath::parent(NOTE).unwrap();
        pc.fs.add_file(&backup, 3, SystemTime::now());
        assert!(recover(&e.p).len() == 1 && nets(&e) == 1);
        pc.fs.remove_file(&backup).unwrap();
        assert!(recover(&e.p).is_empty() && nets(&e) == 0);
        assert_eq!(pc.text(NOTE).as_deref(), Some("la lista de la compra"));
    }

    /// Lo que el usuario quita después a propósito no resucita, tampoco si está en otro disco; lo demás sigue
    /// protegido.
    #[test]
    fn lo_quitado_a_proposito_no_vuelve() {
        for docs in [r"C:\Users\Ana\Documents", r"D:\Documentos"] {
            let folder = format!(r"{docs}\Notepad++");
            let letter = format!(r"{folder}\carta.txt");
            for (gone, stays) in [(vec![DATA, &folder], None), (vec![DATA], Some(&*letter)), (vec![&*folder], Some(NOTE))] {
                let pc = pc();
                pc.fs.add_file_bytes(&letter, b"querida Ana".to_vec(), SystemTime::now());
                let mut e = pc.raiz(|_, _| {});
                e.p.dirs.documents = docs.into();
                let (prog, anchors) = leave(&pc, &e);
                let mut r = e.scan(&prog, &anchors, ScanMode::Forced, &|_| {});
                r.items.retain(|i| i.personal.is_some());
                assert_eq!(r.items.len(), 2);
                r.items.iter_mut().for_each(|i| i.selected = gone.contains(&&*i.location()));
                e.execute(&prog, &r, &crate::engine::ExecuteOptions { permanent: true, forced: true }).unwrap();
                assert_eq!(nets(&e), stays.iter().len());
                // Lo borrado deja de ocupar en el momento.
                assert!(stays == Some(&*letter) || pc.fs.dir_size(r"D:\$Raiz") <= 1);
                if let Some(path) = stays {
                    let text = pc.text(path);
                    pc.fs.remove_file(path).unwrap();
                    recover(&e.p);
                    assert!(text.is_some() && pc.text(path) == text);
                    pc.fs.remove_file(path).unwrap();
                    pc.ends(0);
                    assert_eq!(pc.text(path), text);
                }
                recover(&e.p);
                assert!([NOTE, &*letter].iter().all(|x| pc.fs.exists(x) == (stays == Some(*x))) && nets(&e) == 0);
            }
        }
    }

    /// Si algo no pudo volver, la red se queda; y lo que después se quita a propósito no resucita.
    #[test]
    fn lo_que_no_pudo_volver_tampoco_resucita() {
        let pc = pc();
        let e = pc.raiz(|fs, reg| {
            takes_all(fs, reg);
            fs.add_file(&winpath::parent(NOTE).unwrap(), 3, SystemTime::now());
        });
        let mut r = quit(&e, true);
        assert!(nets(&e) == 1 && !e.unfinished() && !pc.fs.exists(NOTE));
        r.items.iter_mut().for_each(|i| i.selected = true);
        let prog = Program { name: "Notepad++ (64-bit x64)".into(), ..Default::default() };
        e.execute(&prog, &r, &crate::engine::ExecuteOptions { permanent: true, forced: false }).unwrap();
        assert!(recover(&e.p).is_empty() && nets(&e) == 0 && !pc.fs.exists(DATA));
    }

    /// Se deja de esperar y se vuelve a quitar. Entre una vez y otra la nota ha cambiado: vuelve la
    /// última, acabe quien acabe antes y también si Raíz se cierra de golpe con las dos redes puestas.
    #[test]
    fn dos_veces_el_mismo() {
        for first in [Some(0), Some(1), None] {
            let pc = pc();
            let e = pc.raiz(|_, _| {});
            let last = || {
                assert_eq!(pc.text(NOTE).as_deref(), Some("otra lista"));
                assert_eq!(pc.text(&format!(r"{DATA}\session.xml")).as_deref(), Some("<nota/>"));
                pc.fs.remove_dir_all(DATA).unwrap();
            };
            leave(&pc, &e);
            pc.fs.remove_file(NOTE).unwrap();
            pc.fs.add_file_bytes(NOTE, b"otra lista".to_vec(), SystemTime::now());
            leave(&pc, &e);
            last();
            if let Some(i) = first {
                pc.ends(i);
                last();
                assert!(nets(&e) == 2 && e.unfinished(), "uno sigue trabajando");
                pc.ends(0);
            } else {
                assert_eq!(recover(&e.p).len(), 2, "son de hace un momento");
                last();
                pc.ages();
                assert!(recover(&e.p).is_empty());
            }
            last();
            assert_eq!(nets(&e), 0);
        }
    }

    /// Raíz se cerró de golpe, se abre y se vuelve a quitar lo mismo: la red de antes cuenta como otra
    /// más, pero no se espera a quien no se sabe si sigue trabajando.
    #[test]
    fn otra_vez_despues_de_abrir() {
        let pc = pc();
        let e = pc.raiz(|_, _| {});
        leave(&pc, &e);
        let e = pc.raiz(|_, _| {});
        let late = e.recover().unwrap();
        assert!(!e.unfinished());
        pc.fs.remove_file(NOTE).unwrap();
        pc.fs.add_file_bytes(NOTE, b"otra lista".to_vec(), SystemTime::now());
        leave(&pc, &e);
        pc.fs.remove_dir_all(DATA).unwrap();
        pc.ends(0);
        assert!(nets(&e) == 2 && !e.unfinished());
        pc.fs.remove_dir_all(DATA).unwrap();
        late();
        assert_eq!(pc.text(NOTE).as_deref(), Some("otra lista"));
        assert_eq!(nets(&e), 0);
    }

    /// El segundo acaba antes que el primero, en silencio o con sus ventanas: la red del primero sigue
    /// puesta hasta que acabe él.
    #[test]
    fn la_red_del_primero_espera_al_primero() {
        for silent in [true, false] {
            let pc = pc();
            let e = pc.raiz(|_, _| {});
            let (prog, _) = leave(&pc, &e);
            pc.sys.lock().unwrap().left.store(false, Ordering::Relaxed);
            assert!(matches!(e.run_uninstaller(&prog, silent, false, &AtomicBool::new(false)).unwrap(), UninstallOutcome::Finished { .. }));
            assert!(nets(&e) == 1 + usize::from(silent) && e.unfinished());
            pc.fs.remove_dir_all(DATA).unwrap();
            pc.ends(0);
            assert_eq!(pc.text(NOTE).as_deref(), Some("la lista de la compra"));
            assert!(nets(&e) == 0 && !e.unfinished());
        }
    }

    /// Los datos que están en otra unidad se copian: allí no hay enlaces.
    #[test]
    fn en_otra_unidad_se_copia() {
        let pc = pc();
        let mut e = pc.raiz(|fs, _| fs.remove_dir_all(r"D:\Datos\Notepad++").unwrap());
        e.p.dirs.app_data = r"D:\Datos".into();
        let note = r"D:\Datos\Notepad++\backup\new 2@2026-12-26_111111";
        pc.fs.add_file_bytes(note, b"en otro disco".to_vec(), SystemTime::now());
        let prog = e.programs().into_iter().find(|p| p.name.starts_with("Notepad++")).unwrap();
        e.run_uninstaller(&prog, true, false, &AtomicBool::new(false)).unwrap();
        assert_eq!(pc.text(note).as_deref(), Some("en otro disco"));
    }

    /// Si la carpeta de datos tiene dentro la del programa, vuelven las partidas y no el programa.
    #[test]
    fn de_la_carpeta_del_programa_solo_vuelve_lo_tuyo() {
        let home = r"C:\Users\Ana\AppData\Local\osu!";
        let pc = pc();
        for f in ["osu!.exe", "osu!.db", "scores.db", r"Skins\Mía\cursor.png"] {
            pc.fs.add_file(&format!(r"{home}\{f}"), 9, SystemTime::now());
        }
        for (name, data) in [("DisplayName", "osu!"), ("Publisher", "ppy Pty Ltd"), ("InstallLocation", home), ("QuietUninstallString", r#""C:\Users\Ana\AppData\Local\osu!\osu!.exe" -uninstall -quiet"#), ("UninstallString", r#""C:\Users\Ana\AppData\Local\osu!\osu!.exe" -uninstall"#)] {
            pc.reg.set_value(Hive::CurrentUser, r"Software\Microsoft\Windows\CurrentVersion\Uninstall\osu", &RegValue::sz(name, data)).unwrap();
        }
        let e = pc.raiz(move |fs, _| fs.remove_dir_all(home).unwrap());
        let prog = e.programs().into_iter().find(|p| p.name == "osu!").unwrap();
        e.run_uninstaller(&prog, true, false, &AtomicBool::new(false)).unwrap();
        assert!(pc.fs.exists(&format!(r"{home}\scores.db")) && !pc.fs.exists(&format!(r"{home}\osu!.exe")) && !pc.fs.exists(&format!(r"{home}\osu!.db")));
    }

    /// Con OneDrive cerrado no se podría ni leer: no es motivo para no desinstalar.
    #[test]
    fn lo_que_solo_esta_en_la_nube_no_estorba() {
        let pc = pc();
        let mut e = pc.raiz(takes_all);
        e.p.dirs.documents = r"C:\Users\Ana\OneDrive\Documentos".into();
        pc.fs.add_remote(r"C:\Users\Ana\OneDrive\Documentos\Notepad++\lejos.txt", 5 << 30, SystemTime::now());
        let r = quit(&e, true);
        assert!(pc.fs.exists(NOTE) && nets(&e) == 0);
        let it = r.items.iter().find(|i| i.location().contains("OneDrive")).unwrap();
        assert_eq!((it.personal, it.size), (Some(Personal::Documents), 0), "aquí no ocupa");
    }

    /// Si no se pueden poner a salvo (en un disco de red no hay enlaces), el desinstalador ni se abre.
    #[test]
    fn sin_red_no_se_empieza() {
        let pc = pc();
        let mut e = pc.raiz(|_, _| panic!("se ha abierto"));
        e.p.dirs.app_data = r"Z:\Datos".into();
        pc.fs.add_file(r"Z:\Datos\Notepad++\backup\new 2@2026-12-26_111111", MAX_COPY + 1, SystemTime::now());
        let prog = e.programs().into_iter().find(|p| p.name.starts_with("Notepad++")).unwrap();
        let why = e.run_uninstaller(&prog, true, false, &AtomicBool::new(false)).unwrap_err();
        assert_eq!(why.downcast_ref::<Unsafe>().map(|u| (u.kind, u.store)), Some((Personal::Documents, false)));
        assert_eq!(nets(&e), 0);
        let english = crate::text::reason(crate::text::Lang::En, &why.to_string());
        assert!(english.starts_with("it could take"), "{english}");
    }

    const NOTES_APP: &str = r"C:\Users\Ana\AppData\Local\Packages\Notas_8wekyb3d8bbwe";

    /// Una aplicación de notas de la Store, con permisos propios en la carpeta donde las guarda.
    fn store_app(pc: &Pc) -> Program {
        for (file, data) in [
            (r"LocalState\Notas\plum.sqlite", "la lista"),
            (r"LocalState\Notas\fotos\1.png", "foto"),
            (r"LocalCache\Cache\x.bin", "caché"),
            (r"TempState\a-medias.tmp", "temporal"),
            (r"AC\INetCache\pagina.dat", "temporal"),
            (r"Settings\settings.dat", "ajustes"),
        ] {
            pc.fs.add_file_bytes(&format!(r"{NOTES_APP}\{file}"), data.as_bytes().to_vec(), SystemTime::now());
        }
        for (dir, rules) in [("", "D:AI(A;OICIID;FA;;;SY)"), (r"\LocalState", "D:AI(A;;FA;;;S-1-15-3-7)(A;OICIID;FA;;;SY)"), (r"\LocalState\Notas", "D:AI(A;ID;FA;;;S-1-15-3-7)")] {
            pc.fs.rules.lock().unwrap().insert(winpath::norm(&format!("{NOTES_APP}{dir}")), rules.into());
        }
        let store = StoreInfo { full_name: "Notas_1_x64__8wekyb3d8bbwe".into(), family_name: "Notas_8wekyb3d8bbwe".into() };
        Program { id: format!("store:{}", store.full_name), name: "Notas".into(), source: ProgramSource::Store, store: Some(store), ..Default::default() }
    }

    /// Windows borra la carpeta entera de una de la Store. Vuelve lo del usuario, y con permisos para que
    /// la aplicación lo encuentre si se vuelve a instalar.
    #[test]
    fn con_las_de_la_store_tambien() {
        let pc = pc();
        let prog = store_app(&pc);
        let mut e = pc.raiz(|fs, _| fs.remove_dir_all(NOTES_APP).unwrap());
        // Lo que tenga en otros sitios no lo toca Windows: no estorba, aunque no se pudiera guardar.
        e.p.dirs.app_data = r"D:\Datos".into();
        pc.fs.add_file(r"D:\Datos\Notas\Saves\1.sav", MAX_COPY + 1, SystemTime::now());
        let anchors = e.prepare(&prog);
        assert!(anchors.yours.is_none(), "no hay de qué avisar");
        assert_eq!(e.run_uninstaller(&prog, false, false, &AtomicBool::new(false)).unwrap(), UninstallOutcome::Finished { exit_code: Some(0) });
        assert_eq!((pc.text(&format!(r"{NOTES_APP}\LocalState\Notas\plum.sqlite")).as_deref(), pc.text(&format!(r"{NOTES_APP}\LocalState\Notas\fotos\1.png")).as_deref()), (Some("la lista"), Some("foto")));
        for gone in [r"LocalCache\Cache", "TempState", r"AC\INetCache"] {
            assert!(!pc.fs.exists(&format!(r"{NOTES_APP}\{gone}")), "{gone}: eso se vuelve a hacer solo");
        }
        assert!(pc.fs.exists(&format!(r"{NOTES_APP}\Settings\settings.dat")));
        let rules = pc.fs.rules.lock().unwrap().clone();
        assert_eq!(rules.into_iter().collect::<Vec<_>>(), [(winpath::norm(&format!(r"{NOTES_APP}\LocalState")), "D:AI(A;;FA;;;S-1-15-3-7)".to_string())], "los que hereda vuelven solos");
        assert_eq!(nets(&e), 0);
        let r = e.scan(&prog, &anchors, ScanMode::AfterUninstall, &|_| {});
        let it = r.items.iter().find(|i| i.location() == NOTES_APP).unwrap();
        assert_eq!((it.personal, it.selected, &it.evidence[0]), (Some(Personal::Documents), false, &Evidence::PutBack));
    }

    /// Una nota de texto basta. Si solo tiene ajustes y registros, no queda nada de ella.
    #[test]
    fn de_la_store_vuelve_lo_que_alguien_ha_escrito() {
        for (file, back) in [(r"LocalState\notas\mia.txt", true), (r"RoamingState\Diario.db", true), (r"LocalState\registro.log", false), (r"LocalState\Logs\hoy.txt", false), (r"LocalState\license.txt", false), (r"TempState\borrador.txt", false)] {
            let pc = pc();
            let prog = store_app(&pc);
            pc.fs.remove_file(&format!(r"{NOTES_APP}\LocalState\Notas\plum.sqlite")).unwrap();
            pc.fs.add_file_bytes(&format!(r"{NOTES_APP}\{file}"), b"algo".to_vec(), SystemTime::now());
            let e = pc.raiz(|fs, _| fs.remove_dir_all(NOTES_APP).unwrap());
            assert_eq!(e.run_uninstaller(&prog, false, false, &AtomicBool::new(false)).unwrap(), UninstallOutcome::Finished { exit_code: Some(0) });
            assert_eq!((pc.text(&format!(r"{NOTES_APP}\{file}")).as_deref(), pc.fs.exists(NOTES_APP), nets(&e)), (back.then_some("algo"), back, 0), "{file}");
        }
    }

    /// Windows no quiere quitarla, o se dice que no a tiempo: todo sigue igual.
    #[test]
    fn la_de_la_store_que_no_se_quita() {
        let pc = pc();
        let prog = store_app(&pc);
        let e = pc.raiz(|_, _| panic!("se ha quitado"));
        assert_eq!(e.run_uninstaller(&prog, false, false, &AtomicBool::new(true)).unwrap(), UninstallOutcome::Cancelled);
        let sys = Arc::new(NullSystem { broken: true, ..Default::default() });
        let e = Engine::new(Platform { sys: sys.clone(), ..e.p.clone() });
        assert!(e.run_uninstaller(&prog, false, false, &AtomicBool::new(false)).is_err());
        assert_eq!(sys.calls.lock().unwrap().len(), 1);
        assert!(pc.fs.exists(&format!(r"{NOTES_APP}\LocalCache\Cache\x.bin")) && nets(&e) == 0);
    }

    /// Lo suyo no se puede guardar: ni se empieza, y se dice qué hacer.
    #[test]
    fn sin_red_tampoco_se_quita_la_de_la_store() {
        let pc = pc();
        let prog = store_app(&pc);
        let mut e = pc.raiz(|_, _| panic!("se ha quitado"));
        e.p.dirs.local_app_data = r"Z:\Local".into();
        pc.fs.add_file(r"Z:\Local\Packages\Notas_8wekyb3d8bbwe\LocalState\ext4.vhdx", MAX_COPY + 1, SystemTime::now());
        let why = e.run_uninstaller(&prog, false, false, &AtomicBool::new(false)).unwrap_err();
        assert_eq!(why.downcast_ref::<Unsafe>().map(|u| (u.kind, u.store)), Some((Personal::Documents, true)));
        assert!(crate::text::reason(crate::text::Lang::En, &why.to_string()).starts_with("Windows would delete"));
        assert_eq!(nets(&e), 0);
    }

    #[test]
    fn de_los_permisos_solo_los_propios() {
        for (all, own) in [
            ("D:PAI(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)", Some("D:PAI(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)")),
            ("D:AI(A;OICIID;FA;;;SY)(A;ID;FA;;;BA)", None),
            ("D:AI(A;;FA;;;S-1-15-3-7)(A;OICIIOID;FA;;;SY)S:AI(ML;OICI;NW;;;LW)", Some("D:AI(A;;FA;;;S-1-15-3-7)S:AI(ML;OICI;NW;;;LW)")),
            (r#"D:(XA;;FX;;;S-1-1-0;(WIN://SYSAPPID Contains "a(b)"))(A;ID;FA;;;SY)"#, Some(r#"D:(XA;;FX;;;S-1-1-0;(WIN://SYSAPPID Contains "a(b)"))"#)),
            // Sin límites, o sin nadie: no se copia.
            ("D:NO_ACCESS_CONTROL", None),
            ("D:P", None),
            ("", None),
            // Cortado por la mitad: no se sabe.
            ("D:AI(A;;FA;;;SY", None),
        ] {
            assert_eq!(own_rules(all).as_deref(), own, "{all}");
        }
    }

    /// Dos programas con el mismo sitio: cuando el primero ya no está apuntado, sus cosas parecen del otro.
    /// El primero en acabar no devuelve lo suyo por encima de lo del último.
    #[test]
    fn dos_programas_con_el_mismo_sitio() {
        let pc = pc();
        let e = pc.raiz(|_, _| {});
        leave(&pc, &e);
        pc.reg.delete_key_tree(Hive::LocalMachine, KEY).unwrap();
        for (name, data) in [("DisplayName", "Notepad++ de Ana"), ("Publisher", "Notepad++ Team"), ("InstallLocation", r"C:\Notas\Notepad++"), ("QuietUninstallString", r#""C:\Notas\Notepad++\uninstall.exe" /S"#)] {
            pc.reg.set_value(Hive::CurrentUser, KEY, &RegValue::sz(name, data)).unwrap();
        }
        pc.fs.add_file(r"C:\Notas\Notepad++\uninstall.exe", 9, SystemTime::now());
        pc.fs.remove_file(NOTE).unwrap();
        pc.fs.add_file_bytes(NOTE, b"otra lista".to_vec(), SystemTime::now());
        e.invalidate();
        leave(&pc, &e);
        pc.fs.remove_dir_all(DATA).unwrap();
        pc.ends(0);
        assert!(pc.text(NOTE).is_none() && nets(&e) == 2, "la última la tiene la red del segundo");
        pc.ends(0);
        assert_eq!(pc.text(NOTE).as_deref(), Some("otra lista"));
        assert!(nets(&e) == 0 && !e.unfinished(), "la del primero ya no hace falta");
    }
}
