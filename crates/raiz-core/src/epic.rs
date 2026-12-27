//! Los juegos del lanzador de Epic.
//!
//! El de siempre no los apunta en Windows: deja un archivo por juego en su carpeta de ProgramData y,
//! dentro de cada juego, la lista de lo que puso (`.egstore`). El nuevo sí crea una entrada por juego en
//! la lista de Windows, y esos se quitan como cualquier otro programa.
//!
//! En la carpeta de los apuntes escribe cualquiera, y Raíz trabaja como administrador. Por eso un apunte
//! solo sirve para encontrar el juego: lo que se borra lo dice la lista que está dentro de su carpeta,
//! solo vale para lo de ahí dentro, y esa carpeta pasa las mismas reglas que la de cualquier programa.

use std::collections::{HashMap, HashSet};
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use chrono::{DateTime, Local};
use serde_json::Value;

use crate::model::{EpicInfo, Hive, Program, ProgramSource};
use crate::platform::{FsEntry, Platform};
use crate::{personal, tasks, winpath};

/// Con uno abierto, los apuntes que se quiten podrían volver.
pub(crate) const LAUNCHER: [&str; 2] = ["epicgameslauncher.exe", "epicwebhelper.exe"];
pub(crate) const OPEN: &str = "Epic Games o el juego siguen abiertos. Ciérralos y prueba otra vez";
/// La carpeta que Epic deja en cada juego.
pub(crate) const STORE: &str = ".egstore";
const MAX_NOTE: usize = 4 << 20;
const MAX_LIST: usize = 256 << 20;
/// Una partida que cambió bastante después de instalar el juego es de quien juega.
const PLAYED: Duration = Duration::from_secs(24 * 3600);
/// Hasta dónde se entra en la carpeta de un juego.
const DEEP: usize = 64;

/// Un apunte del lanzador.
struct Note {
    file: String,
    app: String,
    /// El juego del que es complemento, si lo dice.
    main: String,
    title: String,
    dir: String,
    /// Cómo se llama su lista en `.egstore`.
    guid: String,
    exe: String,
    version: String,
    size: Option<u64>,
    /// Es un complemento de los que no se abren solos.
    extra: bool,
}

fn text(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or_default().trim().to_string()
}

fn number(v: &Value, key: &str) -> Option<u64> {
    let v = v.get(key)?;
    v.as_u64().or_else(|| v.as_str()?.trim().parse().ok()).filter(|n| *n > 0)
}

impl Note {
    /// Los `.item` de siempre.
    fn item(v: &Value) -> Self {
        let kinds: Vec<&str> = v.get("AppCategories").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
        let is = |k: &str| kinds.iter().any(|x| x.eq_ignore_ascii_case(k));
        let (app, main) = (text(v, "AppName"), text(v, "MainGameAppName"));
        // `MainGameAppName` puede faltar en el propio juego: vacío no dice nada.
        let other = !main.is_empty() && main != app && !is("games") && !is("engines");
        let extra = !is("addons/launchable") && (is("addons") || is("plugins") || is("plugins/engine") || is("digitalextras") || other);
        Self { file: String::new(), app, main, title: text(v, "DisplayName"), dir: text(v, "InstallLocation"), guid: text(v, "InstallationGuid"), exe: text(v, "LaunchExecutable"), version: text(v, "AppVersionString"), size: number(v, "InstallSize"), extra }
    }

    /// Los `.egi`, sin título: en algunos equipos solo están estos.
    fn record(v: &Value) -> Option<Self> {
        let v = v.get("v4")?;
        let (about, exe) = (v.get("manifestData").unwrap_or(&Value::Null), v.get("manifestData").map(|d| text(d, "launchExe")).unwrap_or_default());
        Some(Self { file: String::new(), app: text(v, "artifactId"), main: String::new(), title: String::new(), dir: text(v, "dir"), guid: text(v, "installationId"), version: text(about, "version"), size: number(about, "buildSize"), extra: exe.is_empty(), exe })
    }

    /// Lo que trae el archivo puede haberlo escrito cualquiera.
    fn checked(self, file: &str) -> Option<Self> {
        let dir = winpath::clean(&self.dir);
        let absolute = dir.as_bytes().get(1..3) == Some(b":\\") && winpath::depth(&dir) >= 1 && !winpath::has_short_name(&dir);
        let plain = |s: &str| !s.is_empty() && s.len() <= 200 && !s.chars().any(char::is_control);
        let guid = !self.guid.is_empty() && self.guid.len() <= 64 && self.guid.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
        let title = if plain(&self.title) { self.title } else { winpath::file_name(&dir) };
        // Todas las versiones del motor de Epic se llaman igual: «Unreal Engine».
        let title = match self.app.strip_prefix("UE_") {
            Some(v) if !title.contains(v) => format!("{title} {v}"),
            _ => title,
        };
        (absolute && guid && plain(&self.app)).then_some(Self { file: file.to_string(), dir, title, ..self })
    }

    fn store(&self) -> String {
        winpath::join(&self.dir, STORE)
    }

    /// La lista de lo que puso Epic.
    fn list(&self) -> String {
        winpath::join(&self.store(), &format!("{}.manifest", self.guid))
    }

    fn exe(&self) -> Option<String> {
        relative(&self.exe).map(|_| winpath::join(&self.dir, &self.exe.replace('/', "\\")))
    }

    /// ¿Sigue ahí? Epic deja apuntes de juegos que ya no están.
    fn is_here(&self, p: &Platform) -> bool {
        p.fs.stat(&self.dir).is_some_and(|e| e.is_dir && !e.is_link) && (p.fs.exists(&self.store()) || self.exe().is_some_and(|e| p.fs.exists(&e)))
    }

    /// ¿Se va con el juego `app` de `dir`? Sus propios apuntes y sus complementos (el editor de Fortnite
    /// se abre solo, pero vive en la carpeta del juego).
    fn goes_with(&self, app: &str, dir: &str) -> bool {
        if self.app == app { winpath::eq(&self.dir, dir) } else { (self.extra || self.main == app) && winpath::is_within(&self.dir, dir) }
    }

    fn program(&self, p: &Platform, notes: &[Note]) -> Program {
        // Hay versiones como `++Fortnite+Release-27.10-CL-28975951`, que no dicen nada a nadie.
        let version = Some(&self.version).filter(|v| v.len() <= 20 && v.trim_start_matches(['v', 'V']).starts_with(|c: char| c.is_ascii_digit()));
        Program {
            id: format!("epic:{}", self.app),
            name: self.title.clone(),
            version: version.cloned(),
            install_location: Some(self.dir.clone()),
            display_icon: self.exe().filter(|e| p.fs.exists(e)),
            install_date: p.fs.stat(&self.file).and_then(|e| e.created).map(|c| DateTime::<Local>::from(c).date_naive()),
            estimated_size: self.size,
            source: ProgramSource::Epic,
            epic: Some(EpicInfo { app: self.app.clone(), notes: notes.iter().filter(|n| n.goes_with(&self.app, &self.dir)).map(|n| n.file.clone()).collect() }),
            ..Default::default()
        }
    }
}

/// Dónde apunta sus juegos el lanzador, y cómo acaban los nombres de sus apuntes.
fn places(p: &Platform) -> Vec<(String, &'static str)> {
    let said = ["Epic Games", r"WOW6432Node\Epic Games"].iter().filter_map(|k| p.reg.string(Hive::LocalMachine, &format!(r"SOFTWARE\{k}\EpicGamesLauncher"), "AppDataPath"));
    let mut places: Vec<(String, &str)> = said.map(|d| (winpath::join(&p.expand_path(&d), "Manifests"), "item")).collect();
    for (dir, ext) in [(r"Epic\EpicGamesLauncher\Data\Manifests", "item"), (r"Epic\EpicOnlineServicesShared\InstallHelper\InstalledItems", "egi")] {
        places.push((winpath::join(&p.dirs.program_data, dir), ext));
    }
    places.dedup_by(|a, b| winpath::eq(&a.0, &b.0));
    places
}

/// Los apuntes de una carpeta. `None` si no se puede mirar.
fn files(p: &Platform, dir: &str, ext: &str) -> Option<Vec<String>> {
    match p.fs.try_list_dir(dir) {
        Ok(list) => Some(list.into_iter().filter(|e| !e.is_dir && !e.is_link && winpath::extension(&e.name).as_deref() == Some(ext)).map(|e| e.path).collect()),
        Err(_) => p.fs.missing(dir).then(Vec::new),
    }
}

/// `None` si no se entiende. Los hay vacíos: Epic los deja a veces.
fn read(p: &Platform, file: &str, ext: &str) -> Option<Note> {
    let v = serde_json::from_str(&tasks::decode_text(&p.fs.read_file(file, MAX_NOTE)?)).ok()?;
    if ext == "item" { Some(Note::item(&v)) } else { Note::record(&v) }?.checked(file)
}

fn notes(p: &Platform) -> Vec<Note> {
    places(p).into_iter().flat_map(|(dir, ext)| files(p, &dir, ext).unwrap_or_default().into_iter().filter_map(move |f| read(p, &f, ext))).collect()
}

/// Los juegos que el lanzador tiene apuntados, aunque ahora no esté su disco.
pub(crate) fn apps(p: &Platform) -> HashSet<String> {
    notes(p).into_iter().map(|n| n.app).collect()
}

/// Las carpetas que el lanzador tiene apuntadas, también las de lo que está instalando. `None` si un apunte
/// no se entiende: puede ser el de cualquiera.
pub(crate) fn noted(p: &Platform) -> Option<Vec<String>> {
    let mut out = Vec::new();
    for (dir, ext) in places(p) {
        for d in [winpath::join(&dir, "Pending"), dir] {
            for f in files(p, &d, ext)? {
                out.push(read(p, &f, ext)?.dir);
            }
        }
    }
    Some(out)
}

/// ¿Es la carpeta de un juego que puso Epic?
pub(crate) fn placed(p: &Platform, dir: &str) -> bool {
    let store = winpath::join(dir, STORE);
    p.fs.stat(&store).is_some_and(|e| e.is_dir && !e.is_link) && p.fs.list_dir(&store).iter().any(|e| !e.is_dir && matches!(winpath::extension(&e.name).as_deref(), Some("manifest" | "mancpn")))
}

/// Los juegos que Epic no apunta en Windows. `known`: los que Windows ya sabe que están; si uno sale en
/// los dos sitios, manda su entrada (los de Ubisoft o EA comprados en Epic, los del lanzador nuevo).
pub(crate) fn games(p: &Platform, known: &[Program]) -> Vec<Program> {
    let notes = notes(p);
    let goes = |n: &Note| n.extra || notes.iter().any(|o| o.app != n.app && n.goes_with(&o.app, &o.dir) && o.is_here(p));
    let mut here: Vec<&Note> = notes.iter().filter(|n| n.is_here(p) && !goes(n)).collect();
    // De dos apuntes del mismo juego, el que tiene su lista.
    here.sort_by_key(|n| !p.fs.exists(&n.list()));
    let mut out: Vec<Program> = Vec::new();
    for n in here {
        let entry = format!("EpicGames-{}", n.app);
        let listed = known.iter().any(|o| {
            o.install_location.as_deref().is_some_and(|d| winpath::eq(&p.expand_path(d), &n.dir)) || o.registry_key.as_ref().is_some_and(|k| winpath::file_name(&k.path).eq_ignore_ascii_case(&entry))
        });
        if !listed && !out.iter().any(|g| g.epic.as_ref().is_some_and(|e| e.app == n.app)) {
            out.push(n.program(p, &notes));
        }
    }
    out
}

/// ¿Lo sigue teniendo apuntado el lanzador?
pub(crate) fn is_noted(p: &Platform, game: &EpicInfo) -> bool {
    game.notes.iter().any(|n| !p.fs.missing(n))
}

// ---------------------------------------------------------------- La lista de cada juego

/// Una ruta de la lista, en minúsculas y con `\`. `None` si no es de dentro de la carpeta del juego: esa
/// lista no se cree.
fn relative(name: &str) -> Option<String> {
    let name = name.replace('/', "\\").to_lowercase();
    let fits = |s: &str| !s.is_empty() && s.len() <= 255 && !s.ends_with(['.', ' ']) && !s.contains(|c: char| c.is_control() || "<>:\"|?*".contains(c));
    name.split('\\').all(fits).then_some(name)
}

/// Lo que se va leyendo de una lista. `None` si se acaba antes de tiempo.
struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n)?;
        self.0 = b;
        Some(a)
    }
    fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    /// Largo y letras: con el largo en negativo son de dos bytes. Los dos cuentan el cero del final.
    fn string(&mut self) -> Option<String> {
        let len = self.u32()?.cast_signed();
        let n = len.unsigned_abs() as usize;
        if len < 0 {
            let units: Vec<u16> = self.take(n.checked_mul(2)?)?.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
            return String::from_utf16(units.strip_suffix(&[0])?).ok();
        }
        if len == 0 { Some(String::new()) } else { String::from_utf8(self.take(n)?.strip_suffix(&[0])?.to_vec()).ok() }
    }
    /// Un bloque: empieza por lo que mide, contando ese mismo número.
    fn block(&mut self) -> Option<Bytes<'a>> {
        let size = Bytes(self.0).u32()? as usize;
        let mut b = Bytes(self.take(size)?);
        b.u32()?;
        Some(b)
    }
}

const MAGIC: u32 = 0x44BE_C00C;
const ZIPPED: u8 = 1;
const ENCRYPTED: u8 = 2;

/// Los archivos que puso Epic, con lo que miden si la lista lo dice. `None` si no se entiende entera.
fn listed(data: &[u8]) -> Option<HashMap<String, Option<u64>>> {
    let mut head = Bytes(data);
    if head.u32()? != MAGIC {
        // Los juegos más viejos la tienen en JSON.
        let v: Value = serde_json::from_str(&tasks::decode_text(data)).ok()?;
        let names = v.get("FileManifestList")?.as_array()?.iter().map(|f| relative(f.get("Filename")?.as_str()?).map(|n| (n, None)));
        return names.collect::<Option<HashMap<_, _>>>().filter(|m| !m.is_empty());
    }
    let size = head.u32()? as usize;
    let whole = head.u32()? as usize;
    head.take(4 + 20)?;
    let how = head.u8()?;
    if how & ENCRYPTED != 0 || whole > MAX_LIST {
        return None;
    }
    let body = data.get(size..)?;
    let unzipped;
    let mut body = Bytes(if how & ZIPPED != 0 {
        unzipped = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(body, MAX_LIST).ok()?;
        &unzipped
    } else {
        body
    });
    // Los datos del juego y los trozos que se bajaron no hacen falta.
    body.block()?;
    body.block()?;
    let mut b = body.block()?;
    b.u8()?;
    let count = b.u32()? as usize;
    if count == 0 {
        return None;
    }
    let names = (0..count).map(|_| relative(&b.string()?)).collect::<Option<Vec<_>>>()?;
    let sizes = sizes(&mut b, count).map_or_else(|| vec![None; count], |s| s.into_iter().map(Some).collect());
    Some(names.into_iter().zip(sizes).collect())
}

/// Lo que mide cada archivo: la suma de sus trozos.
fn sizes(b: &mut Bytes, count: usize) -> Option<Vec<u64>> {
    for _ in 0..count {
        b.string()?; // a dónde lleva, si es un enlace
    }
    b.take(count.checked_mul(20 + 1)?)?; // su huella y sus marcas
    for _ in 0..count {
        for _ in 0..b.u32()? {
            b.string()?; // etiquetas
        }
    }
    (0..count)
        .map(|_| {
            let mut total = 0u64;
            for _ in 0..b.u32()? {
                let part = b.block()?;
                total = total.checked_add(u64::from(u32::from_le_bytes(part.0.get(16 + 4..16 + 8)?.try_into().ok()?)))?;
            }
            Some(total)
        })
        .collect()
}

// ---------------------------------------------------------------- Quitarlo

/// Lo que Epic puso en la carpeta de un juego.
pub(crate) struct Plan {
    dir: String,
    files: HashMap<String, Option<u64>>,
    /// Las carpetas en las que hay algo suyo.
    dirs: HashSet<String>,
    /// Cuándo se escribió la lista.
    since: Option<SystemTime>,
    notes: Vec<String>,
}

/// Qué hay que borrar para quitar el juego. `dir`: su carpeta, ya comprobada (no es la de otro). `None` si no
/// se puede saber: no está la lista o no se entiende.
pub(crate) fn plan(p: &Platform, game: &EpicInfo, dir: &str) -> Option<Plan> {
    let all = notes(p);
    let store = winpath::join(dir, STORE);
    p.fs.stat(&store).filter(|e| e.is_dir && !e.is_link)?;
    let mine: Vec<&Note> = all.iter().filter(|n| n.goes_with(&game.app, dir)).collect();
    let (mut files, mut since, mut sure) = (HashMap::new(), None, false);
    // Un complemento con su propia carpeta dentro del juego no entra: lo suyo sale después con lo que quede.
    for n in mine.iter().filter(|n| winpath::eq(&n.dir, dir)) {
        if let Some(e) = p.fs.stat(&n.list()).filter(|e| !e.is_dir && !e.is_link)
            && let Some(list) = p.fs.read_file(&n.list(), MAX_LIST).and_then(|d| listed(&d)) {
            files.extend(list);
            since = since.max(e.modified);
            sure |= n.app == game.app;
        }
    }
    if !sure {
        return None;
    }
    let dirs = files.keys().flat_map(|f| f.match_indices('\\').map(|(i, _)| f[..i].to_string())).collect();
    Some(Plan { dir: dir.to_string(), files, dirs, since, notes: mine.iter().map(|n| n.file.clone()).collect() })
}

impl Plan {
    /// Lo que ocupa lo que se quedaría en su carpeta.
    pub(crate) fn stays(&self, p: &Platform) -> u64 {
        let (mut total, mut stack) = (0u64, vec![(self.dir.clone(), String::new(), 0)]);
        while let Some((dir, rel, depth)) = stack.pop() {
            let list = p.fs.list_dir(&dir);
            let yours = personal::sorter(p, &dir, &list);
            for e in list {
                let name = inside(&rel, &e.name);
                if e.is_dir && !e.is_link && self.dirs.contains(&name) && depth <= DEEP {
                    stack.push((e.path, name, depth + 1));
                } else if name != STORE && (e.is_dir || !self.is_epics(&e, &name, &yours)) {
                    total = total.saturating_add(p.fs.dir_size(&e.path));
                }
            }
        }
        total
    }

    /// ¿Está en la lista y sigue como lo puso Epic? `name`: como en la lista.
    fn is_epics(&self, e: &FsEntry, name: &str, yours: &dyn Fn(&FsEntry) -> bool) -> bool {
        let Some(size) = self.files.get(name) else { return false };
        let later = || e.modified.zip(self.since).is_some_and(|(m, s)| m > s + PLAYED);
        size.is_none_or(|s| s == e.size) && !(yours(e) && later())
    }
}

/// Cómo está en la lista lo que hay en la carpeta `rel`.
fn inside(rel: &str, name: &str) -> String {
    let name = name.to_lowercase();
    if rel.is_empty() { name } else { format!(r"{rel}\{name}") }
}

/// Borra lo que puso Epic y, cuando ya no queda nada de ello, los apuntes del lanzador: si algo falla a la
/// mitad, Epic sigue viendo el juego y puede repararlo. Lo que ha cambiado desde que lo puso Epic (mods,
/// ajustes, partidas) se queda, como lo que nunca fue suyo. `false` si se ha dicho que no a la mitad.
pub(crate) fn remove(p: &Platform, plan: &Plan, cancel: &AtomicBool) -> io::Result<bool> {
    let mut work = Work { p, plan, cancel, failed: None };
    work.clear(&plan.dir, "", 0);
    if cancel.load(Ordering::Relaxed) {
        return Ok(false);
    }
    if let Some(e) = work.failed {
        return Err(e);
    }
    for note in &plan.notes {
        p.fs.remove_file(note).or_else(|e| if p.fs.missing(note) { Ok(()) } else { Err(e) })?;
    }
    // Si esto no se puede, sale después entre lo que quedó del juego.
    let _ = p.fs.remove_dir_all(&winpath::join(&plan.dir, STORE));
    let _ = p.fs.remove_dir(&plan.dir);
    Ok(true)
}

struct Work<'a> {
    p: &'a Platform,
    plan: &'a Plan,
    cancel: &'a AtomicBool,
    failed: Option<io::Error>,
}

impl Work<'_> {
    /// `rel`: la carpeta, como en la lista.
    fn clear(&mut self, dir: &str, rel: &str, depth: usize) {
        let list = match self.p.fs.try_list_dir(dir) {
            Ok(list) if depth <= DEEP => list,
            Ok(_) => return,
            Err(e) => {
                self.failed.get_or_insert(e);
                return;
            }
        };
        let yours = personal::sorter(self.p, dir, &list);
        for e in list {
            if self.cancel.load(Ordering::Relaxed) {
                return;
            }
            let name = inside(rel, &e.name);
            if e.is_dir {
                if !e.is_link && self.plan.dirs.contains(&name) {
                    self.clear(&e.path, &name, depth + 1);
                }
            } else if self.plan.is_epics(&e, &name, &yours)
                && let Err(err) = self.p.fs.remove_file(&e.path)
                && !self.p.fs.missing(&e.path) {
                self.failed.get_or_insert(io::Error::new(err.kind(), format!("{}: {err}", e.name)));
            }
        }
        if !rel.is_empty() {
            // Solo se va si se ha quedado vacía.
            let _ = self.p.fs.remove_dir(dir);
        }
    }
}

#[cfg(test)]
mod tests;
