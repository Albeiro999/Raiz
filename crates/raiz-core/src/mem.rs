//! Registro, sistema de archivos y sistema en memoria. Se usan en las pruebas y en el
//! modo demo: permiten ejecutar el motor completo sin tocar ningún equipo real.

use std::collections::BTreeMap;
use std::io;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use crate::model::{DiskSpace, Drive, Hive, IconImage, ProcessInfo, StoreApp};
use crate::platform::{FileSystem, FsEntry, NAMED, RegValue, Registry, System, Weighed};
use crate::winpath;

fn not_found(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, format!("no existe: {what}"))
}

// ---------------------------------------------------------------- Registro

#[derive(Clone, Debug, Default)]
struct MemKey {
    /// Ruta con sus mayúsculas originales.
    path: String,
    values: Vec<RegValue>,
}

/// Registro en memoria.
#[derive(Debug, Default)]
pub struct MemRegistry {
    keys: Mutex<BTreeMap<(Hive, String), MemKey>>,
}

fn reg_norm(path: &str) -> String {
    path.trim_matches('\\').to_lowercase()
}

fn reg_clean(path: &str) -> String {
    path.trim_matches('\\').to_string()
}

impl MemRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Atajo para preparar datos: escribe un valor creando la clave.
    pub fn put(&self, hive: Hive, path: &str, value: RegValue) -> &Self {
        self.set_value(hive, path, &value).expect("memoria");
        self
    }

    /// Atajo: crea una clave vacía.
    pub fn key(&self, hive: Hive, path: &str) -> &Self {
        self.create_key(hive, path).expect("memoria");
        self
    }

    fn ensure(keys: &mut BTreeMap<(Hive, String), MemKey>, hive: Hive, path: &str) {
        let clean = reg_clean(path);
        let mut acc = String::new();
        for part in clean.split('\\').filter(|p| !p.is_empty()) {
            if !acc.is_empty() {
                acc.push('\\');
            }
            acc.push_str(part);
            keys.entry((hive, acc.to_lowercase()))
                .or_insert_with(|| MemKey { path: acc.clone(), values: Vec::new() });
        }
    }

    /// Número total de claves (para pruebas).
    pub fn key_count(&self) -> usize {
        self.keys.lock().unwrap().len()
    }
}

impl Registry for MemRegistry {
    fn subkeys(&self, hive: Hive, path: &str) -> Vec<String> {
        let keys = self.keys.lock().unwrap();
        let base = reg_norm(path);
        let prefix = if base.is_empty() { String::new() } else { format!("{base}\\") };
        let mut out = Vec::new();
        for ((h, k), v) in keys.range((hive, prefix.clone())..) {
            if *h != hive || !k.starts_with(&prefix) {
                break;
            }
            let rest = &k[prefix.len()..];
            if !rest.is_empty() && !rest.contains('\\') {
                out.push(v.path.rsplit('\\').next().unwrap_or(&v.path).to_string());
            }
        }
        out
    }

    fn values(&self, hive: Hive, path: &str) -> Vec<RegValue> {
        let keys = self.keys.lock().unwrap();
        keys.get(&(hive, reg_norm(path))).map(|k| k.values.clone()).unwrap_or_default()
    }

    fn key_exists(&self, hive: Hive, path: &str) -> bool {
        self.keys.lock().unwrap().contains_key(&(hive, reg_norm(path)))
    }

    fn create_key(&self, hive: Hive, path: &str) -> io::Result<()> {
        let mut keys = self.keys.lock().unwrap();
        Self::ensure(&mut keys, hive, path);
        Ok(())
    }

    fn set_value(&self, hive: Hive, path: &str, value: &RegValue) -> io::Result<()> {
        let mut keys = self.keys.lock().unwrap();
        Self::ensure(&mut keys, hive, path);
        let key = keys.get_mut(&(hive, reg_norm(path))).expect("recién creada");
        match key.values.iter_mut().find(|v| v.name.eq_ignore_ascii_case(&value.name)) {
            Some(v) => *v = value.clone(),
            None => key.values.push(value.clone()),
        }
        Ok(())
    }

    fn delete_value(&self, hive: Hive, path: &str, name: &str) -> io::Result<()> {
        let mut keys = self.keys.lock().unwrap();
        let key = keys.get_mut(&(hive, reg_norm(path))).ok_or_else(|| not_found(path))?;
        let before = key.values.len();
        key.values.retain(|v| !v.name.eq_ignore_ascii_case(name));
        if key.values.len() == before {
            return Err(not_found(name));
        }
        Ok(())
    }

    fn delete_key_tree(&self, hive: Hive, path: &str) -> io::Result<()> {
        let mut keys = self.keys.lock().unwrap();
        let base = reg_norm(path);
        if base.is_empty() {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "no se borra una raíz"));
        }
        if !keys.contains_key(&(hive, base.clone())) {
            return Err(not_found(path));
        }
        let prefix = format!("{base}\\");
        keys.retain(|(h, k), _| !(*h == hive && (*k == base || k.starts_with(&prefix))));
        Ok(())
    }
}

// ---------------------------------------------------------------- Archivos

#[derive(Clone, Debug)]
struct MemNode {
    path: String,
    is_dir: bool,
    is_link: bool,
    remote: bool,
    size: u64,
    data: Option<Vec<u8>>,
    created: SystemTime,
    modified: SystemTime,
    /// El número que comparten todos sus nombres. Cero si solo tiene uno.
    id: u64,
}

/// Todo lo que hay en una unidad en un momento dado.
#[derive(Clone, Debug)]
pub struct Image(BTreeMap<String, MemNode>);

/// Sistema de archivos en memoria con rutas de Windows.
#[derive(Debug, Default)]
pub struct MemFs {
    nodes: Mutex<BTreeMap<String, MemNode>>,
    /// Rutas programadas para borrarse al reiniciar.
    pub pending_reboot: Mutex<Vec<String>>,
    /// Rutas que fingen estar bloqueadas por otro proceso (no se pueden mover ni borrar).
    pub locked: Mutex<Vec<String>>,
    /// Bibliotecas cargadas por un programa abierto: se pueden mover, pero no borrar.
    pub loaded: Mutex<Vec<String>>,
    /// Rutas de las que no se sabe si existen (un disco desconectado, sin permiso).
    pub unknown: Mutex<Vec<String>>,
    /// Carpetas ocultas.
    pub hidden: Mutex<Vec<String>>,
    /// Carpetas a las que se les han puesto los permisos de Raíz, cada vez que se hace.
    pub private: Mutex<Vec<String>>,
    /// Rutas que puso un usuario sin permisos de administrador.
    pub foreign: Mutex<Vec<String>>,
    /// Los permisos de cada carpeta que los tiene propios.
    pub rules: Mutex<BTreeMap<String, String>>,
    /// Lo que ha vuelto a heredar los permisos de su sitio.
    pub inherited: Mutex<Vec<String>>,
    /// Discos en los que ya no cabe otra copia de nada.
    pub full: Mutex<Vec<String>>,
}

impl MemFs {
    pub fn new() -> Self {
        Self::default()
    }

    /// Otra copia de un archivo.
    fn duplicate(&self, from: &str, to: &str) -> io::Result<()> {
        let (from, to) = (&self.way(from)?, &self.way(to)?);
        let mut nodes = self.nodes.lock().unwrap();
        let mut node = nodes.get(&winpath::norm(from)).cloned().ok_or_else(|| not_found(from))?;
        if node.is_dir || node.remote {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "es una carpeta o solo está en la nube"));
        }
        let parent = winpath::parent(to).ok_or_else(|| not_found(to))?;
        if !nodes.get(&winpath::norm(&parent)).is_some_and(|n| n.is_dir) {
            return Err(not_found(&parent));
        }
        (node.path, node.id) = (winpath::clean(to), 0);
        nodes.insert(winpath::norm(to), node);
        Ok(())
    }

    fn ensure_dirs(nodes: &mut BTreeMap<String, MemNode>, path: &str, when: SystemTime) {
        let mut cur = Some(winpath::clean(path));
        let mut chain = Vec::new();
        while let Some(p) = cur {
            if nodes.contains_key(&winpath::norm(&p)) {
                break;
            }
            cur = winpath::parent(&p);
            chain.push(p);
        }
        for p in chain.into_iter().rev() {
            nodes.insert(
                winpath::norm(&p),
                MemNode { path: p, is_dir: true, is_link: false, remote: false, size: 0, data: None, created: when, modified: when, id: 0 },
            );
        }
    }

    /// Crea una carpeta (y sus padres) con fecha de creación.
    pub fn add_dir(&self, path: &str, created: SystemTime) -> &Self {
        let mut nodes = self.nodes.lock().unwrap();
        Self::ensure_dirs(&mut nodes, path, created);
        if let Some(n) = nodes.get_mut(&winpath::norm(path)) {
            n.created = created;
            n.modified = created;
        }
        self
    }

    /// Crea un archivo de un tamaño dado sin reservar memoria para su contenido.
    pub fn add_file(&self, path: &str, size: u64, created: SystemTime) -> &Self {
        let mut nodes = self.nodes.lock().unwrap();
        if let Some(parent) = winpath::parent(path) {
            Self::ensure_dirs(&mut nodes, &parent, created);
        }
        let clean = winpath::clean(path);
        nodes.insert(
            winpath::norm(&clean),
            MemNode { path: clean, is_dir: false, is_link: false, remote: false, size, data: None, created, modified: created, id: 0 },
        );
        self
    }

    /// Crea un archivo con contenido real (para `.lnk`, XML de tareas...).
    pub fn add_file_bytes(&self, path: &str, data: Vec<u8>, created: SystemTime) -> &Self {
        let mut nodes = self.nodes.lock().unwrap();
        if let Some(parent) = winpath::parent(path) {
            Self::ensure_dirs(&mut nodes, &parent, created);
        }
        let clean = winpath::clean(path);
        nodes.insert(
            winpath::norm(&clean),
            MemNode {
                path: clean,
                is_dir: false,
                is_link: false,
                remote: false,
                size: data.len() as u64,
                data: Some(data),
                created,
                modified: created,
                id: 0,
            },
        );
        self
    }

    /// Solo el principio de un archivo grande: ocupa `size` y al leerlo da `head`.
    pub fn add_file_head(&self, path: &str, head: Vec<u8>, size: u64, created: SystemTime) -> &Self {
        self.add_file_bytes(path, head, created);
        if let Some(n) = self.nodes.lock().unwrap().get_mut(&winpath::norm(path)) {
            n.size = size;
        }
        self
    }

    /// Un archivo de OneDrive que aquí solo es el nombre: con OneDrive cerrado no se puede ni leer.
    pub fn add_remote(&self, path: &str, size: u64, created: SystemTime) -> &Self {
        self.add_file(path, size, created);
        if let Some(n) = self.nodes.lock().unwrap().get_mut(&winpath::norm(path)) {
            n.remote = true;
        }
        self
    }

    /// Crea una unión (junction) que nunca se recorre.
    pub fn add_link(&self, path: &str, created: SystemTime) -> &Self {
        self.add_dir(path, created);
        if let Some(n) = self.nodes.lock().unwrap().get_mut(&winpath::norm(path)) {
            n.is_link = true;
        }
        self
    }

    /// Una unión de la que se sabe a dónde lleva: se puede mirar y cambiar lo de dentro pasando por ella.
    pub fn add_link_to(&self, path: &str, target: &str, created: SystemTime) -> &Self {
        self.add_link(path, created);
        if let Some(n) = self.nodes.lock().unwrap().get_mut(&winpath::norm(path)) {
            n.data = Some(target.as_bytes().to_vec());
        }
        self
    }

    /// Windows le da otra letra a un disco (`E:` → `F:`). Con una que no salga en `drives`, está quitado.
    pub fn change_letter(&self, from: &str, to: &str) {
        let mut nodes = self.nodes.lock().unwrap();
        let root = winpath::norm(from);
        for (_, mut n) in nodes.extract_if(.., |k, _| k.starts_with(&root)).collect::<Vec<_>>() {
            n.path = format!("{to}{}", &n.path[2..]);
            nodes.insert(winpath::norm(&n.path), n);
        }
    }

    pub fn image(&self, drive: &str) -> Image {
        let root = winpath::norm(drive);
        Image(self.nodes.lock().unwrap().iter().filter(|(k, _)| k.starts_with(&root)).map(|(k, n)| (k.clone(), n.clone())).collect())
    }

    /// La unidad vuelve a estar como entonces, como tras un corte de luz.
    pub fn put_image(&self, drive: &str, image: &Image) {
        let (mut nodes, root) = (self.nodes.lock().unwrap(), winpath::norm(drive));
        nodes.retain(|k, _| !k.starts_with(&root));
        nodes.extend(image.0.clone());
    }

    /// La ruta sin las uniones que tenga en medio, como la sigue Windows. La última parte se queda como está.
    fn follow(nodes: &BTreeMap<String, MemNode>, path: &str) -> String {
        let mut path = winpath::clean(path);
        for _ in 0..8 {
            let up = std::iter::successors(winpath::parent(&path), |d| winpath::parent(d));
            let link = up.filter_map(|d| nodes.get(&winpath::norm(&d)).filter(|n| n.is_link).and_then(|n| n.data.clone()).map(|to| (d.len(), to))).last();
            let Some((len, to)) = link else { break };
            path = format!("{}{}", String::from_utf8_lossy(&to), &path[len..]);
        }
        path
    }

    /// La carpeta en la que está lo de dentro: si `dir` es una unión, la de detrás.
    fn inside(nodes: &BTreeMap<String, MemNode>, dir: &str) -> String {
        winpath::parent(&Self::follow(nodes, &winpath::join(dir, "x"))).unwrap_or_default()
    }

    /// La ruta para cambiar algo. Como en Windows, Raíz solo pasa por las uniones que puso un administrador y por las de la
    /// Store.
    fn way(&self, path: &str) -> io::Result<String> {
        let nodes = self.nodes.lock().unwrap();
        let foreign = self.foreign.lock().unwrap().iter().any(|f| {
            let link = nodes.get(&winpath::norm(f)).filter(|n| n.is_link && winpath::is_strictly_within(path, f));
            link.is_some_and(|n| !crate::store::is_away(f, &String::from_utf8_lossy(n.data.as_deref().unwrap_or_default())))
        });
        if foreign { Err(io::Error::new(io::ErrorKind::PermissionDenied, "la ruta pasa por un enlace que no puso un administrador")) } else { Ok(Self::follow(&nodes, path)) }
    }

    fn is_locked(&self, path: &str) -> bool {
        let n = winpath::norm(path);
        self.locked.lock().unwrap().iter().any(|l| winpath::within_norm(&winpath::norm(l), &n))
    }

    /// ¿Hay una biblioteca cargada en `path` (o dentro, sin contar `path`, si `strict`)?
    fn is_loaded(&self, path: &str, strict: bool) -> bool {
        let n = winpath::norm(path);
        self.loaded.lock().unwrap().iter().map(|l| winpath::norm(l)).any(|l| winpath::within_norm(&l, &n) && !(strict && l == n))
    }

    fn entry(n: &MemNode) -> FsEntry {
        FsEntry {
            path: n.path.clone(),
            name: winpath::file_name(&n.path),
            is_dir: n.is_dir,
            is_link: n.is_link,
            remote: n.remote,
            size: if n.remote { 0 } else { n.size },
            created: Some(n.created),
            modified: Some(n.modified),
        }
    }
}

fn subtree_keys(nodes: &BTreeMap<String, MemNode>, base: &str) -> Vec<String> {
    let prefix = format!("{base}\\");
    nodes.keys().filter(|k| *k == base || k.starts_with(&prefix)).cloned().collect()
}

/// Como en Windows: nada se mueve ni se enlaza de una unidad a otra.
fn same_drive(a: &str, b: &str) -> io::Result<()> {
    let drive = |p: &str| winpath::norm(p).split('\\').next().map(str::to_string);
    if drive(a) == drive(b) { Ok(()) } else { Err(io::Error::new(io::ErrorKind::CrossesDevices, "es otra unidad")) }
}

impl FileSystem for MemFs {
    fn stat(&self, path: &str) -> Option<FsEntry> {
        let nodes = self.nodes.lock().unwrap();
        let real = Self::follow(&nodes, path);
        let e = nodes.get(&winpath::norm(&real)).map(Self::entry)?;
        // La ruta es la que se ha preguntado, no la de detrás de la unión.
        Some(if winpath::eq(&real, path) { e } else { FsEntry { path: winpath::join(&winpath::parent(path)?, &e.name), ..e } })
    }

    fn list_dir(&self, path: &str) -> Vec<FsEntry> {
        let nodes = self.nodes.lock().unwrap();
        let base = winpath::norm(&Self::inside(&nodes, path));
        let through = base != winpath::norm(path);
        match nodes.get(&base) {
            Some(n) if n.is_dir && !self.unknown.lock().unwrap().iter().any(|u| [base.clone(), winpath::norm(path)].contains(&winpath::norm(u))) => {}
            _ => return Vec::new(),
        }
        let prefix = if base.ends_with('\\') { base.clone() } else { format!("{base}\\") };
        nodes
            .range(prefix.clone()..)
            .take_while(|(k, _)| k.starts_with(&prefix))
            .filter(|(k, _)| !k[prefix.len()..].contains('\\') && k.len() > prefix.len())
            .map(|(_, n)| Self::entry(n))
            .map(|e| if through { FsEntry { path: winpath::join(path, &e.name), ..e } } else { e })
            .collect()
    }

    fn try_list_dir(&self, path: &str) -> io::Result<Vec<FsEntry>> {
        let n = winpath::norm(path);
        if self.unknown.lock().unwrap().iter().any(|u| winpath::norm(u) == n) { Err(io::ErrorKind::PermissionDenied.into()) } else { Ok(self.list_dir(path)) }
    }

    fn read_file(&self, path: &str, max_bytes: usize) -> Option<Vec<u8>> {
        let nodes = self.nodes.lock().unwrap();
        let n = nodes.get(&winpath::norm(&Self::follow(&nodes, path)))?;
        if n.is_dir || n.remote {
            return None;
        }
        let data = n.data.clone().unwrap_or_default();
        Some(data.into_iter().take(max_bytes).collect())
    }

    fn create_dir_all(&self, path: &str) -> io::Result<()> {
        let path = self.way(path)?;
        let mut nodes = self.nodes.lock().unwrap();
        Self::ensure_dirs(&mut nodes, &path, SystemTime::now());
        Ok(())
    }

    fn create_dir(&self, path: &str) -> io::Result<()> {
        let path = &self.way(path)?;
        if self.exists(path) {
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, format!("ya existe: {path}")));
        }
        self.private.lock().unwrap().push(winpath::clean(path));
        self.create_dir_all(path)
    }

    fn is_private(&self, path: &str) -> bool {
        self.private.lock().unwrap().iter().any(|d| winpath::eq(d, path))
    }

    fn inherit_again(&self, path: &str) -> io::Result<()> {
        self.inherited.lock().unwrap().push(winpath::clean(path));
        Ok(())
    }

    fn permissions(&self, path: &str) -> Option<String> {
        let real = Self::follow(&self.nodes.lock().unwrap(), path);
        self.rules.lock().unwrap().get(&winpath::norm(&real)).cloned()
    }

    fn create_dir_as(&self, path: &str, permissions: &str) -> io::Result<()> {
        self.create_dir(path)?;
        self.rules.lock().unwrap().insert(winpath::norm(&self.way(path)?), permissions.into());
        Ok(())
    }

    fn missing(&self, path: &str) -> bool {
        let n = winpath::norm(path);
        if self.exists(path) || self.unknown.lock().unwrap().iter().any(|u| winpath::within_norm(&n, &winpath::norm(u))) {
            return false;
        }
        // De lo que hay detrás de una unión a algo que no está, no se sabe.
        let up = std::iter::successors(winpath::parent(path), |d| winpath::parent(d)).find(|d| self.exists(d));
        let nodes = self.nodes.lock().unwrap();
        up.is_none_or(|d| nodes.contains_key(&winpath::norm(&Self::inside(&nodes, &d))))
    }

    fn is_trusted(&self, path: &str) -> bool {
        let n = winpath::norm(path);
        !self.foreign.lock().unwrap().iter().any(|f| winpath::norm(f) == n)
    }

    /// Si ya había una de otro, o un enlace, la aparta como en Windows. Donde no hay permisos (`foreign` sin
    /// que exista) también la nueva es de cualquiera.
    fn create_private_dir(&self, path: &str) -> io::Result<()> {
        self.private.lock().unwrap().push(winpath::clean(path));
        if self.stat(path).is_some_and(|e| !e.is_dir || e.is_link || !self.is_trusted(path)) {
            let aside = (0..).map(|n| format!("{}.apartada-{n}", winpath::clean(path))).find(|a| !self.exists(a)).unwrap_or_default();
            self.rename(path, &aside)?;
            self.foreign.lock().unwrap().iter_mut().filter(|f| winpath::norm(f) == winpath::norm(path)).for_each(|f| f.clone_from(&aside));
        }
        self.create_dir_all(path)
    }

    fn hide(&self, path: &str) {
        self.hidden.lock().unwrap().push(winpath::clean(path));
    }

    fn lock(&self, path: &str) -> io::Result<Box<dyn Send>> {
        if self.is_locked(path) { Err(io::Error::new(io::ErrorKind::PermissionDenied, "archivo en uso")) } else { Ok(Box::new(())) }
    }

    fn write_file(&self, path: &str, data: &[u8]) -> io::Result<()> {
        let path = &self.way(path)?;
        let parent = winpath::parent(path).ok_or_else(|| not_found(path))?;
        let mut nodes = self.nodes.lock().unwrap();
        if !nodes.get(&winpath::norm(&parent)).is_some_and(|n| n.is_dir) {
            return Err(not_found(&parent));
        }
        let now = SystemTime::now();
        let clean = winpath::clean(path);
        let created = nodes.get(&winpath::norm(&clean)).map(|n| n.created).unwrap_or(now);
        nodes.insert(
            winpath::norm(&clean),
            MemNode {
                path: clean,
                is_dir: false,
                is_link: false,
                remote: false,
                size: data.len() as u64,
                data: Some(data.to_vec()),
                created,
                modified: now,
                id: 0,
            },
        );
        Ok(())
    }

    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        let (from, to) = (&self.way(from)?, &self.way(to)?);
        same_drive(from, to)?;
        if self.is_locked(from) || self.is_loaded(from, true) {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "archivo en uso"));
        }
        let mut nodes = self.nodes.lock().unwrap();
        let src = winpath::norm(from);
        let dst = winpath::norm(to);
        if !nodes.contains_key(&src) {
            return Err(not_found(from));
        }
        if nodes.contains_key(&dst) {
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, format!("ya existe: {to}")));
        }
        let parent = winpath::parent(to).ok_or_else(|| not_found(to))?;
        if !nodes.get(&winpath::norm(&parent)).is_some_and(|n| n.is_dir) {
            return Err(not_found(&parent));
        }
        let dst_clean = winpath::clean(to);
        for key in subtree_keys(&nodes, &src) {
            let mut node = nodes.remove(&key).expect("existe");
            let suffix = &node.path[winpath::clean(from).len()..];
            node.path = format!("{dst_clean}{suffix}");
            nodes.insert(winpath::norm(&node.path), node);
        }
        Ok(())
    }

    fn copy_file(&self, from: &str, to: &str) -> io::Result<()> {
        if self.full.lock().unwrap().iter().any(|d| winpath::is_within(to, d)) {
            return Err(io::ErrorKind::StorageFull.into());
        }
        self.duplicate(from, to)
    }

    fn link_file(&self, from: &str, to: &str) -> io::Result<()> {
        let (from, to) = (&self.way(from)?, &self.way(to)?);
        same_drive(from, to)?;
        self.duplicate(from, to)?;
        let mut nodes = self.nodes.lock().unwrap();
        let id = nodes[&winpath::norm(from)].id;
        let id = if id == 0 { 1 + nodes.values().map(|n| n.id).max().unwrap_or(0) } else { id };
        for path in [from, to] {
            nodes.get_mut(&winpath::norm(path)).expect("están los dos").id = id;
        }
        Ok(())
    }
    fn weigh_dir(&self, path: &str) -> io::Result<Vec<Weighed>> {
        let list = self.try_list_dir(path)?;
        let nodes = self.nodes.lock().unwrap();
        let id = |e: &FsEntry| nodes.get(&winpath::norm(&e.path)).map_or(0, |n| if n.size >= NAMED { n.id } else { 0 });
        Ok(list.into_iter().map(|e| Weighed { is_dir: e.is_dir, is_link: e.is_link, bytes: if e.is_dir { 0 } else { e.size }, id: id(&e), name: e.name }).collect())
    }

    fn remove_file(&self, path: &str) -> io::Result<()> {
        let path = &self.way(path)?;
        if self.is_locked(path) || self.is_loaded(path, false) {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "archivo en uso"));
        }
        let mut nodes = self.nodes.lock().unwrap();
        match nodes.get(&winpath::norm(path)) {
            Some(n) if !n.is_dir => {
                nodes.remove(&winpath::norm(path));
                Ok(())
            }
            Some(_) => Err(io::Error::new(io::ErrorKind::InvalidInput, "es una carpeta")),
            None => Err(not_found(path)),
        }
    }

    fn remove_dir(&self, path: &str) -> io::Result<()> {
        let path = &self.way(path)?;
        let mut nodes = self.nodes.lock().unwrap();
        let base = winpath::norm(path);
        if !nodes.get(&base).is_some_and(|n| n.is_dir) {
            return Err(not_found(path));
        }
        if subtree_keys(&nodes, &base).len() > 1 {
            return Err(io::Error::new(io::ErrorKind::DirectoryNotEmpty, "carpeta no vacía"));
        }
        nodes.remove(&base);
        Ok(())
    }

    fn remove_dir_all(&self, path: &str) -> io::Result<()> {
        let path = &self.way(path)?;
        if self.is_locked(path) || self.is_loaded(path, false) {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "archivo en uso"));
        }
        let mut nodes = self.nodes.lock().unwrap();
        let base = winpath::norm(path);
        if !nodes.contains_key(&base) {
            return Err(not_found(path));
        }
        for key in subtree_keys(&nodes, &base) {
            nodes.remove(&key);
        }
        self.rules.lock().unwrap().retain(|dir, _| !winpath::within_norm(dir, &base));
        Ok(())
    }

    fn delete_on_reboot(&self, path: &str) -> io::Result<()> {
        self.pending_reboot.lock().unwrap().push(winpath::clean(path));
        Ok(())
    }

    fn real_path(&self, path: &str) -> Option<String> {
        let nodes = self.nodes.lock().unwrap();
        // De una unión sin destino no se sabe.
        nodes.get(&winpath::norm(&Self::follow(&nodes, path))).filter(|n| !n.is_link || n.data.is_some())?;
        Some(Self::inside(&nodes, path))
    }
}

// ---------------------------------------------------------------- Sistema nulo

/// Sistema que no hace nada: sin procesos, sin servicios. Para pruebas del motor.
#[derive(Debug, Default)]
pub struct NullSystem {
    /// Registro de las operaciones pedidas, para comprobarlas en las pruebas.
    pub calls: Mutex<Vec<String>>,
    /// Cuenta que está delante de la pantalla.
    pub sid: Mutex<Option<String>>,
    /// Los desinstaladores piden permisos de administrador.
    pub asks_admin: AtomicBool,
    /// Raíz se ha abierto sin ellos.
    pub plain: bool,
    /// Los desinstaladores están estropeados: Windows no los puede abrir.
    pub broken: bool,
    /// Windows tiene apagada la protección del sistema.
    pub no_points: AtomicBool,
    /// Nombre del equipo y número de serie de sus discos (`D:`).
    pub pc: Option<String>,
    pub serials: Vec<(String, u32)>,
    /// Accesos directos cuyo programa encuentra Windows en otro sitio.
    pub moved: Vec<String>,
    /// Programas abiertos.
    pub running: Vec<String>,
    /// Windows no quiere decir qué aplicaciones de la Store hay.
    pub no_store_list: bool,
    /// Cuentas que tienen las aplicaciones de la Store. `None`: Windows no lo quiere decir.
    pub store_users: Option<Vec<String>>,
    /// Sitio en el disco.
    pub disk: Mutex<Option<DiskSpace>>,
    /// Los discos del equipo.
    pub drives: Vec<Drive>,
    /// Lo que ocupan los puntos de restauración del de Windows.
    pub points: Option<u64>,
    /// Lo que guarda Windows para pasar actualizaciones a otros equipos.
    pub delivery: Mutex<Option<u64>>,
    /// Lo que hacen los desinstaladores, y Windows al quitar una aplicación de la Store.
    pub job: Job,
    /// Se deja de esperarlos antes de que acaben.
    pub left: AtomicBool,
    /// Lo que hay que hacer cuando se cierren esos.
    pub open: Mutex<Vec<Job>>,
}

/// Lo que hace un desinstalador de prueba.
#[derive(Default)]
pub struct Job(pub Option<crate::wait::Closed>);

impl std::fmt::Debug for Job {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(if self.0.is_some() { "Job" } else { "-" })
    }
}

impl NullSystem {
    fn log(&self, s: String) {
        self.calls.lock().unwrap().push(s);
    }
}

impl System for NullSystem {
    fn processes(&self) -> Vec<ProcessInfo> {
        self.running.iter().zip(1000..).map(|(e, pid)| ProcessInfo { pid, name: winpath::file_name(e), exe: Some(e.clone()), memory: 0 }).collect()
    }
    fn all_store_apps(&self) -> io::Result<Vec<StoreApp>> {
        if self.no_store_list { Err(io::ErrorKind::PermissionDenied.into()) } else { Ok(self.store_apps()) }
    }
    fn disk_space(&self, _: &str) -> Option<DiskSpace> {
        *self.disk.lock().unwrap()
    }
    fn drives(&self) -> Vec<Drive> {
        self.drives.clone()
    }
    fn restore_points_size(&self, drive: &str) -> Option<u64> {
        self.points.filter(|_| drive == r"C:\")
    }
    fn delivery_cache(&self) -> Option<u64> {
        *self.delivery.lock().unwrap()
    }
    fn clear_delivery_cache(&self) -> io::Result<()> {
        self.log("delivery-clear".into());
        self.delivery.lock().unwrap().as_mut().map(|b| *b = 0).ok_or(io::ErrorKind::PermissionDenied.into())
    }
    fn computer_name(&self) -> Option<String> {
        self.pc.clone()
    }
    fn volume_serial(&self, drive: &str) -> Option<u32> {
        self.serials.iter().find(|(d, _)| d.eq_ignore_ascii_case(drive)).map(|(_, s)| *s)
    }
    fn resolve_shortcut(&self, path: &str) -> Option<String> {
        self.moved.iter().find(|m| winpath::eq(m, path)).cloned()
    }
    fn kill_process(&self, pid: u32) -> io::Result<()> {
        self.log(format!("kill {pid}"));
        Ok(())
    }
    fn run_and_wait(&self, exe: &str, command_line: &str, ctx: &crate::wait::WaitCtx) -> io::Result<Option<i32>> {
        self.log(format!("run{} {exe} | {command_line}", if ctx.as_user { "-user" } else { "" }));
        if ctx.as_user && self.asks_admin.load(Ordering::Relaxed) {
            return Err(io::Error::from_raw_os_error(crate::wait::ELEVATION_REQUIRED));
        }
        if self.broken {
            return Err(io::ErrorKind::InvalidData.into());
        }
        if let Some(work) = &self.job.0 {
            work();
        }
        if self.left.load(Ordering::Relaxed) || ctx.cancel.load(Ordering::Relaxed) {
            self.open.lock().unwrap().push(Job(ctx.closed.clone()));
            return Err(io::ErrorKind::Interrupted.into());
        }
        if let Some(closed) = &ctx.closed {
            closed();
        }
        Ok(Some(0))
    }
    fn open_url(&self, url: &str) -> io::Result<()> {
        self.log(format!("open {url}"));
        Ok(())
    }
    fn stop_and_delete_service(&self, name: &str) -> io::Result<()> {
        self.log(format!("service-delete {name}"));
        Ok(())
    }
    fn delete_task(&self, name: &str) -> io::Result<()> {
        self.log(format!("task-delete {name}"));
        Ok(())
    }
    fn create_task_from_xml(&self, name: &str, xml_path: &str) -> io::Result<()> {
        self.log(format!("task-create {name} {xml_path}"));
        Ok(())
    }
    fn create_restore_point(&self, description: &str) -> io::Result<()> {
        self.log(format!("restore-point {description}"));
        self.no_restore_points().map_or(Ok(()), |why| Err(io::Error::new(io::ErrorKind::Unsupported, why)))
    }
    fn no_restore_points(&self) -> Option<&'static str> {
        self.no_points.load(Ordering::Relaxed).then_some(crate::platform::PROTECTION_OFF)
    }
    fn store_apps(&self) -> Vec<StoreApp> {
        Vec::new()
    }
    fn remove_store_app(&self, full_name: &str, last: bool) -> io::Result<()> {
        self.log(format!("store-remove{} {full_name}", if last { "-last" } else { "" }));
        if self.broken {
            return Err(io::Error::other("Windows no ha querido"));
        }
        self.job.0.iter().for_each(|work| work());
        Ok(())
    }
    fn store_app_users(&self, _: &str) -> io::Result<Vec<String>> {
        self.store_users.clone().ok_or(io::ErrorKind::PermissionDenied.into())
    }
    fn short_path(&self, _path: &str) -> Option<String> {
        None
    }
    fn file_icon(&self, _path: &str, _size: u32) -> Option<IconImage> {
        None
    }
    fn pick_window_process(&self, _timeout: Duration, _cancel: &AtomicBool) -> Option<ProcessInfo> {
        None
    }
    fn notify_changes(&self) {
        self.log("notify".into());
    }
    fn is_elevated(&self) -> bool {
        !self.plain
    }
    fn user_language(&self) -> String {
        "es-ES".into()
    }
    fn user_sid(&self) -> Option<String> {
        self.sid.lock().unwrap().clone()
    }
    fn device_drive(&self, device: &str) -> Option<String> {
        device.eq_ignore_ascii_case(r"\Device\HarddiskVolume3").then(|| "C:".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Hive::*;

    #[test]
    fn registry_basics() {
        let r = MemRegistry::new();
        r.put(LocalMachine, r"SOFTWARE\Foo\Bar", RegValue::sz("A", "1"));
        r.key(LocalMachine, r"SOFTWARE\Foo\Baz");
        let mut subs = r.subkeys(LocalMachine, r"software\foo");
        subs.sort();
        assert_eq!(subs, vec!["Bar", "Baz"]);
        assert_eq!(r.subkeys(LocalMachine, "SOFTWARE"), vec!["Foo"]);
        assert_eq!(r.string(LocalMachine, r"SOFTWARE\Foo\Bar", "a").as_deref(), Some("1"));
        r.delete_key_tree(LocalMachine, r"SOFTWARE\Foo").unwrap();
        assert!(!r.key_exists(LocalMachine, r"SOFTWARE\Foo\Bar"));
        assert!(r.key_exists(LocalMachine, "SOFTWARE"));
    }

    #[test]
    fn fs_basics() {
        let fs = MemFs::new();
        let t = SystemTime::UNIX_EPOCH;
        fs.add_file(r"C:\A\B\c.txt", 10, t).add_file(r"C:\A\d.txt", 5, t);
        assert_eq!(fs.dir_size(r"C:\A"), 15);
        // Lo que hay detrás de un enlace no se cuenta.
        fs.add_link(r"C:\A\B\fuera", t).add_file(r"C:\A\B\fuera\x.txt", 99, t);
        assert_eq!(fs.dir_size(r"C:\A"), 15);
        let names: Vec<_> = fs.list_dir(r"C:\A").into_iter().map(|e| e.name).collect();
        assert_eq!(names, vec!["B", "d.txt"]);
        fs.create_dir_all(r"C:\Q").unwrap();
        fs.rename(r"C:\A\B", r"C:\Q\B2").unwrap();
        assert!(fs.exists(r"C:\Q\B2\c.txt"));
        assert!(!fs.exists(r"C:\A\B"));
        assert!(fs.remove_dir(r"C:\A").is_err());
        fs.remove_dir_all(r"C:\A").unwrap();
        assert!(!fs.exists(r"C:\A\d.txt"));
    }
}
