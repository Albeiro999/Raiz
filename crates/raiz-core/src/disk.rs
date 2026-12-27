//! En qué se va un disco: cada carpeta medida una vez, y en el sitio que le toca.
//!
//! Lo ocupado y lo libre los dice Windows. Lo demás se mide carpeta a carpeta, sin pasar por enlaces.
//! Cada cosa cuenta en una sola capa, la del sitio conocido más hondo por el que se pasa para llegar a
//! ella: un juego de Steam es del juego y no de Steam. Windows no se mide, es lo que queda: así la suma
//! siempre cuadra y no se cuentan dos veces los archivos que tiene con dos nombres.

use std::collections::{HashMap, HashSet};
use std::collections::hash_map::Entry;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::model::Drive;
use crate::platform::{FileSystem, Platform, Weighed};
use crate::{steam, store, winpath};

pub(crate) mod memory;

/// Las capas, de arriba abajo. Encima está el cielo: lo libre.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Layer {
    /// Documentos, fotos, descargas y las demás carpetas de su cuenta.
    Yours,
    Programs,
    Games,
    /// Lo que guardan los programas fuera de su carpeta.
    Data,
    /// La papelera y los temporales.
    Trash,
    /// Lo que guarda Raíz por si acaso.
    Kept,
    /// Lo que hay suelto en el disco.
    Other,
    /// Lo que queda.
    Windows,
}

impl Layer {
    pub const ALL: [Layer; 8] = [Layer::Yours, Layer::Programs, Layer::Games, Layer::Data, Layer::Trash, Layer::Kept, Layer::Other, Layer::Windows];
}

/// Las carpetas de siempre de una cuenta.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    Documents,
    Pictures,
    Videos,
    Music,
    Desktop,
    Downloads,
    SavedGames,
    OneDrive,
}

/// Lo que ocupa Windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    /// Lo que había en la memoria al hibernar.
    Hibernation,
    /// La memoria de reserva.
    PageFile,
    /// El Windows de antes de la última versión.
    OldWindows,
    RestorePoints,
    /// Actualizaciones descargadas.
    Updates,
    /// Los instaladores con los que repara o quita programas.
    Installers,
    /// Lo que queda, con lo que no se deja leer.
    System,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum What {
    Folder,
    File,
    Place(Place),
    /// Un programa de la lista, por su id.
    Program(String),
    /// La carpeta de una app de la Store que no está en la lista.
    Package,
    /// La carpeta de otra persona que usa el equipo.
    Account,
    /// Piezas que comparten varios programas.
    Shared,
    Bin,
    Temp,
    Kept,
    Windows(Part),
}

impl What {
    /// Puede haber varias en una capa: solo se distinguen por dónde están.
    fn is_loose(&self) -> bool {
        matches!(self, What::Folder | What::File | What::Account | What::Package)
    }
}

/// Una cosa que ocupa.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stone {
    /// El del programa o, si no se sabe de quién es, el de la carpeta.
    pub name: String,
    /// Vacía si no es una carpeta que se pueda abrir.
    pub path: String,
    pub bytes: u64,
    pub what: What,
    /// Lo mayor que tiene dentro, de más a menos. Lo que falta hasta `bytes` son cosas pequeñas.
    pub inside: Vec<Stone>,
    /// Lo que ha crecido desde lo que dice [`Ground::past`], si es como para contarlo.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub grown: u64,
    /// Lo que de `bytes` tiene además otro nombre fuera de aquí: con quién cuenta puede cambiar de un día a otro.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub twins: u64,
    /// Lo de `twins` que está contado en `bytes`: lo demás cuenta en otra carpeta.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub held: u64,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stratum {
    pub layer: Layer,
    pub bytes: u64,
    /// Lo mayor, de más a menos. Lo que falta hasta `bytes` son cosas pequeñas.
    pub stones: Vec<Stone>,
}

/// Un disco, visto como un corte de tierra.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ground {
    pub drive: Drive,
    /// Es el de Windows.
    pub windows: bool,
    /// Las que ocupan algo, de arriba abajo.
    pub strata: Vec<Stratum>,
    /// Lo que está ocupado y aún no se ha mirado.
    pub pending: u64,
    /// Carpetas que no se dejan leer: cuentan en la capa de Windows.
    pub unseen: usize,
    /// Cuáles son: de lo que solo falló un día de los dos no se dice que haya crecido.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub closed: Vec<String>,
    /// Lo que no sale como cosa porque cuenta en otra carpeta, con otro nombre: su ruta y lo que ocupa. Sin ello,
    /// el día que pase a contar aquí parecería nuevo.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub elsewhere: Vec<(String, u64)>,
    /// Windows no ha dicho lo que ocupan los puntos de restauración: van dentro de lo que queda.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_points: bool,
    /// El otro día con el que se compara. `None`: es la primera vez, o aún no se ha acabado de medir.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub past: Option<Past>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Past {
    pub when: DateTime<Utc>,
    pub free: u64,
}

/// Qué se hace al llegar a un sitio conocido.
#[derive(Clone, Debug)]
pub(crate) enum Rule {
    /// Es una cosa, con todo lo que tenga dentro menos lo que tenga su propia regla.
    One(Layer, What),
    /// Es un cajón: cada cosa de dentro va por su cuenta.
    Many(Layer, What),
    /// No se entra: es de Windows y cuenta en lo que queda.
    Skip,
}

#[derive(Default)]
struct Site {
    rule: Option<(Rule, Option<String>)>,
    inside: HashMap<String, usize>,
}

/// Los sitios conocidos de un disco, por carpetas.
pub(crate) struct Map {
    /// `C:\`
    root: String,
    sites: Vec<Site>,
    /// Los que están dentro de algo en lo que no se entra.
    apart: Vec<String>,
}

/// Lo que deja Windows en la raíz de un disco. `None`: tan poco que no se cuenta aparte.
const AT_ROOT: &[(&str, Option<Part>)] = &[
    ("hiberfil.sys", Some(Part::Hibernation)),
    ("pagefile.sys", Some(Part::PageFile)),
    ("swapfile.sys", Some(Part::PageFile)),
    ("windows.old", Some(Part::OldWindows)),
    ("windows.old.000", Some(Part::OldWindows)),
    ("windows.old.001", Some(Part::OldWindows)),
    ("$windows.~bt", Some(Part::Updates)),
    ("$windows.~ws", Some(Part::Updates)),
    ("$winreagent", Some(Part::Updates)),
    ("$getcurrent", Some(Part::Updates)),
    ("windows10upgrade", Some(Part::Updates)),
    // Aquí dentro solo entra Windows. Lo que ocupan los puntos de restauración lo dice él.
    ("system volume information", None),
    ("recovery", None),
    ("$sysreset", None),
    ("perflogs", None),
    ("config.msi", None),
    ("boot", None),
];

impl Map {
    /// Los sitios que hay en cualquier Windows.
    pub(crate) fn new(p: &Platform, root: &str) -> Self {
        use {Layer::*, Rule::*};
        let d = &p.dirs;
        let mut m = Self { root: root.to_string(), sites: vec![Site::default()], apart: Vec::new() };
        let at = |dir: &str, name: &str| if dir.is_empty() { String::new() } else { winpath::join(dir, name) };

        m.put(&d.windows, Skip, None);
        for (name, part) in AT_ROOT {
            m.put(&at(root, name), part.map_or(Skip, |x| One(Windows, What::Windows(x))), None);
            if *part == Some(Part::OldWindows) {
                // Sus archivos están también, con otro nombre, en las demás carpetas.
                m.put(&at(root, &format!(r"{name}\Windows\WinSxS")), Skip, None);
            }
        }
        m.aside(&at(&d.windows, "Temp"), One(Trash, What::Temp));
        m.aside(&at(&d.windows, r"SoftwareDistribution\Download"), One(Windows, What::Windows(Part::Updates)));
        m.aside(&at(&d.windows, "Installer"), One(Windows, What::Windows(Part::Installers)));
        m.put(&at(root, "$Recycle.Bin"), One(Trash, What::Bin), None);
        m.put(&d.quarantine, One(Kept, What::Kept), None);
        m.put(&at(root, "$Raiz"), One(Kept, What::Kept), None);
        m.put(&d.temp, One(Trash, What::Temp), None);

        let home = &d.user_profile;
        for (dir, place) in [
            (&d.documents, Place::Documents),
            (&d.pictures, Place::Pictures),
            (&d.videos, Place::Videos),
            (&d.music, Place::Music),
            (&d.desktop, Place::Desktop),
            (&d.downloads, Place::Downloads),
            (&at(home, "Saved Games"), Place::SavedGames),
        ] {
            m.put(dir, One(Yours, What::Place(place)), None);
        }
        m.put(home, Many(Yours, What::Folder), None);
        m.put(&d.public, One(Yours, What::Folder), None);
        // El molde de las cuentas nuevas.
        m.put(&at(&d.users, "Default"), Skip, None);
        m.put(&d.users, Many(Other, What::Account), None);

        for dir in [&at(home, "AppData"), &d.app_data, &d.local_app_data, &d.local_low, &d.program_data] {
            m.put(dir, Many(Data, What::Folder), None);
        }
        m.put(&at(&d.local_app_data, "Packages"), Many(Data, What::Package), None);
        m.put(&at(&d.local_app_data, "Programs"), Many(Programs, What::Folder), None);
        for dir in [&d.common_files, &d.common_files_x86, &at(&d.program_files, "WindowsApps")] {
            m.put(dir, One(Programs, What::Shared), None);
        }
        for dir in [&d.program_files, &d.program_files_x86] {
            m.put(dir, Many(Programs, What::Folder), None);
        }
        m.put(&at(root, "XboxGames"), Many(Games, What::Folder), None);
        // Las apps de la Store que se instalan en otro disco, y lo que guardan. De las otras cuentas no se abre nada.
        m.put(&at(root, "WindowsApps"), One(Programs, What::Shared), None);
        m.put(&at(root, "WpSystem"), One(Programs, What::Shared), None);
        if let Some(sid) = p.sys.user_sid() {
            m.put(&at(root, &format!(r"WpSystem\{sid}\AppData\Local\Packages")), Many(Data, What::Package), None);
        }
        for (steam, lib) in steam::find(p).iter().flat_map(|s| s.libraries.iter().map(move |l| (s, l))) {
            m.put(&lib.common(), Many(Games, What::Folder), None);
            // Lo demás de una biblioteca: mods y descargas. En la carpeta de Steam es de Steam.
            if !winpath::eq(&lib.dir, &steam.home) {
                m.put(&lib.dir, One(Games, What::Folder), None);
            }
        }
        m
    }

    /// Apunta un sitio. Si ya lo estaba, se queda como estaba. `name`: cómo se llama lo que hay en él.
    pub(crate) fn put(&mut self, path: &str, rule: Rule, name: Option<&str>) {
        let (path, root) = (winpath::norm(path), winpath::norm(&self.root));
        let Some(rest) = path.strip_prefix(&root).filter(|r| !r.is_empty()) else { return };
        let mut site = 0;
        for part in rest.split('\\') {
            let next = self.sites.len();
            site = *self.sites[site].inside.entry(part.to_string()).or_insert(next);
            if site == next {
                self.sites.push(Site::default());
            }
        }
        self.sites[site].rule.get_or_insert_with(|| (rule, name.map(str::to_string)));
    }

    /// Lo mismo, para lo que está dentro de algo en lo que no se entra.
    fn aside(&mut self, path: &str, rule: Rule) {
        if winpath::is_within(path, &self.root) {
            self.put(path, rule, None);
            self.apart.push(path.to_string());
        }
    }

    fn find(&self, from: Option<usize>, name: &str) -> Option<usize> {
        // Casi ninguna carpeta tiene sitios conocidos dentro: no se gasta ni en las minúsculas.
        let inside = &self.sites[from?].inside;
        if inside.is_empty() { None } else { inside.get(&name.to_lowercase()).copied() }
    }

    fn rule(&self, site: Option<usize>) -> Option<&(Rule, Option<String>)> {
        self.sites[site?].rule.as_ref()
    }

    /// El sitio de una ruta entera.
    fn at(&self, path: &str) -> Option<usize> {
        let (path, root) = (winpath::norm(path), winpath::norm(&self.root));
        path.strip_prefix(&root)?.split('\\').filter(|part| !part.is_empty()).try_fold(0, |site, part| self.find(Some(site), part))
    }
}

/// Una carpeta medida. Las de dentro van siempre después.
struct Node {
    /// `NONE` si es una cosa por sí misma.
    parent: u32,
    name: Box<str>,
    /// Lo de sus propios archivos.
    bytes: u64,
    root: u32,
}

const NONE: u32 = u32::MAX;

/// Lo que hay dentro de cada cosa, por su número.
type Inside = HashMap<u32, Vec<Stone>>;

/// Una cosa: el principio de un trozo que va por su cuenta.
struct Root {
    layer: Layer,
    what: What,
    name: String,
    path: String,
    /// Lo que lleva medido.
    bytes: u64,
    node: u32,
}

struct Job {
    dir: String,
    site: Option<usize>,
    into: Into,
}

/// A dónde va lo que hay en una carpeta.
#[derive(Clone)]
enum Into {
    Node(u32),
    /// Cada cosa, por su cuenta.
    Loose(Layer, What),
}

#[derive(Default)]
struct State {
    jobs: Vec<Job>,
    /// Cuántos están leyendo una carpeta, y cuántos esperan a que haya otra.
    busy: usize,
    idle: usize,
    nodes: Vec<Node>,
    roots: Vec<Root>,
    /// Los archivos grandes, con la carpeta en la que están y su número.
    files: Vec<(u32, String, u64, u64)>,
    /// La carpeta en la que se ha visto cada archivo que puede tener más nombres, por su número y lo que
    /// ocupa.
    first: HashMap<(u64, u64), u32>,
    /// Otra vez el mismo, con otro nombre, y la carpeta en la que está.
    again: Vec<((u64, u64), u32)>,
    /// Los archivos sueltos de los cajones, por capas.
    loose: HashMap<Layer, u64>,
    /// Las carpetas que no se han dejado leer.
    closed: Vec<String>,
    /// Lo de cada carpeta que tiene además otro nombre fuera de ella, y lo que de eso cuenta en ella. Casi
    /// ninguna tiene.
    twins: HashMap<u32, (u64, u64)>,
    /// Los archivos con nombres en más de una carpeta.
    spread: HashSet<(u64, u64)>,
    /// Ver [`Ground::elsewhere`].
    elsewhere: Vec<(String, u64)>,
}

struct Walk<'a> {
    fs: &'a dyn FileSystem,
    map: &'a Map,
    /// Lo que no llega a esto no se cuenta aparte.
    min: u64,
    cancel: &'a AtomicBool,
    state: Mutex<State>,
    /// Hay más carpetas.
    more: Condvar,
    /// No queda ninguna.
    over: Condvar,
}

/// Cada cuánto se enseña cómo va.
const EVERY: Duration = Duration::from_millis(if cfg!(test) { 1 } else { 150 });

/// Mide un disco. `progress` recibe cómo va cada poco, sin lo que hay dentro de cada cosa. `None` si se
/// ha dejado a medias.
pub(crate) fn measure(p: &Platform, drive: Drive, map: &Map, cancel: &AtomicBool, progress: &(dyn Fn(Ground) + Sync)) -> Option<Ground> {
    let min = (drive.total.saturating_sub(drive.free) / 8000).clamp(4 << 20, 64 << 20);
    let walk = Walk { fs: &*p.fs, map, min, cancel, state: Mutex::default(), more: Condvar::new(), over: Condvar::new() };
    {
        let mut st = walk.lock();
        for dir in &map.apart {
            let site = map.at(dir);
            // Una unión lleva a otro disco, o a otra carpeta que ya se cuenta.
            if std::iter::successors(Some(dir.clone()), |d| winpath::parent(d)).any(|d| p.fs.stat(&d).is_some_and(|s| s.is_link)) {
                continue;
            }
            if let Some((Rule::One(layer, what), _)) = map.rule(site) {
                let node = st.start(*layer, what.clone(), winpath::file_name(dir), dir.clone());
                st.jobs.push(Job { dir: dir.clone(), site, into: Into::Node(node) });
            }
        }
        st.jobs.push(Job { dir: map.root.clone(), site: Some(0), into: Into::Loose(Layer::Other, What::Folder) });
    }
    let hands = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(2, 8);
    std::thread::scope(|s| {
        // Windows tarda unos segundos en decirlo.
        let points = s.spawn(|| p.sys.restore_points_size(&drive.root));
        for _ in 0..hands {
            s.spawn(|| walk.work());
        }
        let mut st = walk.lock();
        while !(st.jobs.is_empty() && st.busy == 0) && !cancel.load(Ordering::Relaxed) {
            let (now, wait) = walk.over.wait_timeout(st, EVERY).unwrap_or_else(PoisonError::into_inner);
            st = now;
            if wait.timed_out() {
                let so_far = Ground::draw(&drive, &st, &p.dirs.windows, min, None);
                drop(st);
                progress(so_far);
                st = walk.lock();
            }
        }
        // A los que esperan se les dice que ya no hay más.
        walk.more.notify_all();
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        drop(st);
        let points = points.join().ok().flatten();
        let mut st = walk.lock();
        // Mientras se medía, el equipo ha seguido trabajando.
        let now = p.sys.disk_space(&drive.root).map_or(drive.clone(), |d| Drive { total: d.total, free: d.free, ..drive.clone() });
        let inside = st.gather(min);
        Some(Ground::draw(&now, &st, &p.dirs.windows, min, Some((inside, points))))
    })
}

impl State {
    /// Empieza una cosa y da la carpeta en la que se apunta lo que tiene.
    fn start(&mut self, layer: Layer, what: What, name: String, path: String) -> u32 {
        let (node, root) = (self.nodes.len() as u32, self.roots.len() as u32);
        self.nodes.push(Node { parent: NONE, name: name.as_str().into(), bytes: 0, root });
        self.roots.push(Root { layer, what, name, path, bytes: 0, node });
        node
    }

    /// Cuenta un archivo en su carpeta. Si ya se ha contado con otro nombre, solo se apunta.
    fn add(&mut self, node: u32, bytes: u64, id: u64) {
        if id != 0 {
            match self.first.entry((id, bytes)) {
                Entry::Vacant(v) => drop(v.insert(node)),
                Entry::Occupied(_) => return self.again.push(((id, bytes), node)),
            }
        }
        let n = &mut self.nodes[node as usize];
        n.bytes += bytes;
        self.roots[n.root as usize].bytes += bytes;
    }

    /// Un archivo con varios nombres pasa a contar en la primera de sus carpetas por orden alfabético, y no
    /// en la que se miró antes: así es siempre la misma y no parece que otra haya crecido.
    fn settle(&mut self) {
        let mut names: HashMap<(u64, u64), Vec<u32>> = HashMap::new();
        for (file, node) in std::mem::take(&mut self.again) {
            names.entry(file).or_insert_with(|| vec![self.first[&file]]).push(node);
        }
        let mut home = HashMap::new();
        for (file, nodes) in names {
            let Some(best) = nodes.iter().copied().min_by_key(|n| self.path(*n).to_lowercase()) else { continue };
            self.share(file, best, &nodes);
            let old = &mut self.nodes[nodes[0] as usize];
            old.bytes -= file.1;
            self.roots[old.root as usize].bytes -= file.1;
            self.add(best, file.1, 0);
            home.insert(file, Some(best));
        }
        // De los grandes, que se enseñan uno a uno, también queda uno.
        let (stay, gone): (Vec<_>, Vec<_>) = std::mem::take(&mut self.files).into_iter().partition(|(node, _, bytes, id)| home.get_mut(&(*id, *bytes)).is_none_or(|h| h.take_if(|n| n == node).is_some()));
        self.files = stay;
        self.elsewhere = gone.into_iter().map(|(node, name, bytes, _)| (winpath::join(&self.path(node), &name), bytes)).collect();
    }

    /// Apunta, una vez en cada carpeta, que el archivo está además fuera de ella: en las que van desde cada
    /// nombre hasta la más honda que los tiene a todos, sin esa. Una cosa que va aparte no está dentro de
    /// ninguna otra. `best`: la carpeta en la que cuenta.
    fn share(&mut self, file: (u64, u64), best: u32, nodes: &[u32]) {
        if nodes.iter().all(|n| *n == nodes[0]) {
            return;
        }
        self.spread.insert(file);
        let up = |n: u32| std::iter::successors(Some(n), |n| Some(self.nodes[*n as usize].parent).filter(|p| *p != NONE));
        let mut common: HashSet<u32> = up(best).collect();
        for n in nodes {
            let mine: HashSet<u32> = up(*n).collect();
            common.retain(|c| mine.contains(c));
        }
        // Primero la que cuenta: así lo de sus carpetas queda apuntado como contado en ellas.
        let mut seen = HashSet::new();
        for (node, held) in std::iter::once((best, file.1)).chain(nodes.iter().map(|n| (*n, 0))) {
            for node in up(node).take_while(|n| !common.contains(n)) {
                if seen.insert(node) {
                    let twins = self.twins.entry(node).or_default();
                    *twins = (twins.0 + file.1, twins.1 + held);
                }
            }
        }
    }

    /// Lo que hay dentro de cada cosa: suma a cada carpeta las que tiene dentro y se queda con lo grande.
    fn gather(&mut self, min: u64) -> Inside {
        self.settle();
        let mut inside: HashMap<u32, Vec<Stone>> = HashMap::new();
        for (node, name, bytes, id) in std::mem::take(&mut self.files) {
            let twins = if self.spread.contains(&(id, bytes)) { bytes } else { 0 };
            let path = winpath::join(&self.path(node), &name);
            inside.entry(node).or_default().push(Stone { name, path, bytes, what: What::File, inside: Vec::new(), grown: 0, twins, held: twins });
        }
        // Las de dentro van después que la suya: del final al principio, cada una llega ya sumada.
        for i in (0..self.nodes.len() as u32).rev() {
            let (parent, bytes) = (self.nodes[i as usize].parent, self.nodes[i as usize].bytes);
            if parent == NONE {
                continue;
            }
            self.nodes[parent as usize].bytes += bytes;
            if bytes >= min {
                let (name, path) = (self.nodes[i as usize].name.to_string(), self.path(i));
                let (twins, held) = self.twins.get(&i).copied().unwrap_or_default();
                let stone = Stone { name, path, bytes, what: What::Folder, inside: sorted(inside.remove(&i).unwrap_or_default()), grown: 0, twins, held };
                inside.entry(parent).or_default().push(stone);
            }
        }
        // Las que no llegan a ser una cosa porque lo suyo cuenta en otra.
        let hidden: Vec<_> = self.twins.iter().filter(|(i, _)| self.nodes[**i as usize].bytes < min).map(|(i, twins)| (self.path(*i), twins.0)).collect();
        self.elsewhere.extend(hidden);
        self.elsewhere.sort();
        // De las que quedan, las que son una cosa por sí mismas.
        let nodes = &self.nodes;
        inside.into_iter().filter(|(i, _)| nodes[*i as usize].parent == NONE).map(|(i, list)| (nodes[i as usize].root, sorted(list))).collect()
    }

    fn path(&self, node: u32) -> String {
        let n = &self.nodes[node as usize];
        if n.parent == NONE { self.roots[n.root as usize].path.clone() } else { winpath::join(&self.path(n.parent), &n.name) }
    }
}

/// De mayor a menor.
fn sorted(mut list: Vec<Stone>) -> Vec<Stone> {
    list.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
    list
}

impl Walk<'_> {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Lee carpetas hasta que no queden.
    fn work(&self) {
        let mut st = self.lock();
        while !self.cancel.load(Ordering::Relaxed) {
            let Some(job) = st.jobs.pop() else {
                if st.busy == 0 {
                    break;
                }
                st.idle += 1;
                st = self.more.wait(st).unwrap_or_else(PoisonError::into_inner);
                st.idle -= 1;
                continue;
            };
            st.busy += 1;
            drop(st);
            let list = self.fs.weigh_dir(&job.dir);
            st = self.lock();
            self.sort(&mut st, job, list);
            st.busy -= 1;
            for _ in 0..st.idle.min(st.jobs.len()) {
                self.more.notify_one();
            }
        }
        self.more.notify_all();
        self.over.notify_all();
    }

    /// Reparte lo que hay en una carpeta.
    fn sort(&self, st: &mut State, job: Job, list: io::Result<Vec<Weighed>>) {
        let list = list.unwrap_or_else(|e| {
            if e.kind() != io::ErrorKind::NotFound {
                st.closed.push(job.dir.clone());
            }
            Vec::new()
        });
        let mut small = 0;
        for e in list.into_iter().filter(|e| !e.is_link) {
            let site = self.map.find(job.site, &e.name);
            let (rule, name) = self.map.rule(site).cloned().unzip();
            let path = winpath::join(&job.dir, &e.name);
            let name = name.flatten().unwrap_or(e.name);
            if !e.is_dir {
                let node = match (rule, &job.into) {
                    (Some(Rule::One(layer, what)), _) => st.start(layer, what, name, path),
                    (_, Into::Loose(layer, _)) if e.bytes >= self.min => st.start(*layer, What::File, name, path),
                    (_, Into::Loose(..)) => {
                        small += e.bytes;
                        continue;
                    }
                    (_, Into::Node(n)) => {
                        if e.bytes >= self.min {
                            st.files.push((*n, name, e.bytes, e.id));
                        }
                        *n
                    }
                };
                st.add(node, e.bytes, e.id);
                continue;
            }
            let into = match (rule, &job.into) {
                (Some(Rule::Skip), _) => continue,
                (Some(Rule::Many(layer, what)), _) => Into::Loose(layer, what),
                (Some(Rule::One(layer, what)), _) => Into::Node(st.start(layer, what, name, path.clone())),
                (None, Into::Node(n)) => {
                    let (parent, root) = (*n, st.nodes[*n as usize].root);
                    st.nodes.push(Node { parent, name: name.into(), bytes: 0, root });
                    Into::Node(st.nodes.len() as u32 - 1)
                }
                (None, Into::Loose(layer, what)) => {
                    let (layer, what, name) = match layer {
                        // `.gradle`, `.ollama`: ahí guardan sus cosas los programas.
                        Layer::Yours if name.starts_with('.') => (Layer::Data, What::Folder, name),
                        Layer::Yours if name.starts_with("OneDrive") => (Layer::Yours, What::Place(Place::OneDrive), name),
                        // `Microsoft.WindowsStore_8wekyb3d8bbwe`
                        _ if *what == What::Package => (*layer, What::Package, store::readable(name.rsplit_once('_').map_or(&name, |(n, _)| n))),
                        _ => (*layer, what.clone(), name),
                    };
                    Into::Node(st.start(layer, what, name, path.clone()))
                }
            };
            st.jobs.push(Job { dir: path, site, into });
        }
        if let Into::Loose(layer, _) = job.into {
            *st.loose.entry(layer).or_default() += small;
        }
    }
}

impl Ground {
    /// Lo que más ha crecido, de más a menos.
    pub fn grown(&self) -> Vec<(Layer, &Stone)> {
        let mut out: Vec<_> = self.strata.iter().flat_map(|s| s.stones.iter().map(|x| (s.layer, x))).filter(|(_, x)| x.grown > 0).collect();
        out.sort_by_key(|(_, x)| std::cmp::Reverse(x.grown));
        out
    }

    /// Un disco del que todavía no se ha mirado nada.
    pub fn unknown(drive: &Drive) -> Self {
        Self { drive: drive.clone(), windows: false, strata: Vec::new(), pending: drive.total.saturating_sub(drive.free), unseen: 0, closed: Vec::new(), elsewhere: Vec::new(), no_points: false, past: None }
    }

    /// Lo que se lleva medido, por capas. Al acabar, con lo que hay dentro de cada cosa y lo que ocupan
    /// los puntos de restauración; lo que falta para llegar a lo ocupado es de Windows.
    fn draw(drive: &Drive, st: &State, windows: &str, min: u64, end: Option<(Inside, Option<u64>)>) -> Self {
        let mut strata: Vec<Stratum> = Layer::ALL.map(|layer| Stratum { layer, bytes: st.loose.get(&layer).copied().unwrap_or(0), stones: Vec::new() }).into();
        let at = |layer: Layer| Layer::ALL.iter().position(|l| *l == layer).unwrap_or(0);
        let home = if winpath::is_within(windows, &drive.root) { windows } else { "" };
        let (mut inside, points, done) = end.map_or((HashMap::new(), None, false), |(inside, points)| (inside, points, true));
        // Las carpetas de un mismo programa, o las dos papeleras, son una sola cosa.
        let mut known: HashMap<(Layer, &What), usize> = HashMap::new();
        for (i, root) in st.roots.iter().enumerate() {
            let layer = &mut strata[at(root.layer)];
            layer.bytes += root.bytes;
            let (twins, held) = st.twins.get(&root.node).copied().unwrap_or_default();
            let stone = Stone { name: root.name.clone(), path: root.path.clone(), bytes: root.bytes, what: root.what.clone(), inside: inside.remove(&(i as u32)).unwrap_or_default(), grown: 0, twins, held };
            match known.get(&(root.layer, &root.what)) {
                Some(same) if !root.what.is_loose() => layer.stones[*same].join(stone),
                _ => {
                    known.insert((root.layer, &root.what), layer.stones.len());
                    layer.stones.push(stone);
                }
            }
        }
        let no_points = points.is_none();
        let used = drive.total.saturating_sub(drive.free);
        let mut left = used.saturating_sub(strata.iter().map(|s| s.bytes).sum());
        if done {
            let rest = &mut strata[at(Layer::Windows)];
            rest.bytes += left;
            let points = points.unwrap_or(0).min(left);
            for (part, bytes, path) in [(Part::RestorePoints, points, ""), (Part::System, left - points, home)] {
                rest.stones.push(Stone { name: winpath::file_name(path), path: path.into(), bytes, what: What::Windows(part), inside: Vec::new(), grown: 0, twins: 0, held: 0 });
            }
            left = 0;
        }
        for s in &mut strata {
            s.stones.retain(|x| x.bytes >= min);
            s.stones = sorted(std::mem::take(&mut s.stones));
        }
        strata.retain(|s| s.bytes > 0);
        let mut closed = st.closed.clone();
        closed.sort();
        Self { drive: drive.clone(), windows: !home.is_empty(), strata, pending: left, unseen: closed.len(), closed, elsewhere: st.elsewhere.clone(), no_points: done && no_points, past: None }
    }
}

impl Stone {
    /// Junta dos carpetas de lo mismo. Dentro, cada una se ve por separado.
    fn join(&mut self, other: Stone) {
        let folder = |s: &Stone| Stone { name: winpath::file_name(&s.path), what: What::Folder, ..s.clone() };
        // La primera vez, ella misma pasa a ser una de las de dentro.
        if !self.path.is_empty() {
            self.inside = vec![folder(self)];
            self.path.clear();
        }
        self.bytes += other.bytes;
        self.twins += other.twins;
        self.held += other.held;
        self.inside.push(folder(&other));
        self.inside = sorted(std::mem::take(&mut self.inside));
    }
}

#[cfg(test)]
mod tests;
