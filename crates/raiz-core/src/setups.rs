//! Instaladores olvidados en Descargas. Se reconocen por lo que llevan dentro, nunca por su nombre, y
//! leyendo poco: la cabecera y, si es un programa, hasta donde acaban sus secciones.

use std::ops::Range;

use chrono::{DateTime, Utc};

use crate::cmdline::NSIS_SCAN_BYTES;
use crate::model::{Evidence, Program};
use crate::names::{NameKeys, NameMatch};
use crate::platform::{FsEntry, Platform};
use crate::usage::UsageIndex;
use crate::winpath;

/// Uno más reciente puede estar a punto de usarse. Y si se ha abierto después, no es un instalador
/// olvidado: hay programas que no se instalan y van empaquetados igual.
const MIN_DAYS: i64 = 30;
const HEAD: usize = 64 << 10;
const OLE: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
/// `{000C1084-0000-0000-C000-000000000046}`: un paquete. Los parches y las transformaciones llevan otro.
const MSI: [u8; 16] = [0x84, 0x10, 0x0C, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46];
const NSIS: &[u8] = b"\xEF\xBE\xAD\xDENullsoftInst";

pub(crate) struct Setup {
    pub path: String,
    pub owner: String,
    pub evidence: Vec<Evidence>,
}

pub(crate) fn find(p: &Platform, installed: &[Program], used: &UsageIndex) -> Vec<Setup> {
    if p.dirs.downloads.is_empty() {
        return Vec::new();
    }
    let running: Vec<String> = p.sys.processes().into_iter().filter_map(|x| x.exe).collect();
    let mut out = Vec::new();
    for e in p.fs.list_dir(&p.dirs.downloads) {
        // En la raíz de un disco no se podría quitar. Lo de la nube no se deja leer.
        if e.is_dir || e.is_link || winpath::depth(&e.path) < 2 || running.iter().any(|r| winpath::eq(r, &e.path)) {
            continue;
        }
        let Some(changed) = e.created.max(e.modified) else { continue };
        let ago = |t: DateTime<Utc>| (Utc::now() - t).num_days();
        let days = ago(changed.into());
        if days <= MIN_DAYS || used.last_used_in(std::slice::from_ref(&e.path)).is_some_and(|t| ago(t) <= MIN_DAYS) {
            continue;
        }
        let Some(made_with) = made_with(p, &e) else { continue };
        let product = p.sys.file_info(&e.path).and_then(|i| i.product).map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        let has = |name: &str| installed.iter().find(|o| !o.is_broken && NameKeys::new(o.search_name(), o.publisher.as_deref()).product_match(name) == NameMatch::Exact);
        let mut evidence = vec![Evidence::Setup { made_with: made_with.into() }, Evidence::Untouched { days }];
        evidence.extend(product.as_deref().and_then(has).map(|o| Evidence::AlreadyInstalled { name: o.name.clone() }));
        let stem = e.name.rsplit_once('.').map_or(e.name.as_str(), |(s, _)| s).to_string();
        out.push(Setup { path: e.path, owner: product.unwrap_or(stem), evidence });
    }
    out
}

/// Con qué está hecho el instalador. `None`: no consta que lo sea.
fn made_with(p: &Platform, e: &FsEntry) -> Option<&'static str> {
    let ext = winpath::extension(&e.name)?;
    if ext != "msi" && ext != "exe" {
        return None;
    }
    let head = p.fs.read_file(&e.path, HEAD)?;
    if ext == "msi" {
        return (head.starts_with(&OLE) && is_package(p, &e.path, &head)).then_some("Windows Installer");
    }
    let Sections { end, burn, resources } = sections(&head)?;
    if burn {
        return Some("WiX");
    }
    // Lo que instala va detrás de las secciones: no hace falta leerlo.
    let data = p.fs.read_file(&e.path, end.saturating_add(4096).min(NSIS_SCAN_BYTES))?;
    // Las firmas, donde las pone cada uno: los demás datos de un programa que sabe reconocerlas (Raíz,
    // un desempaquetador) también las llevan, y no lo hacen un instalador.
    if is_inno(&data, |at| at >= end || resources.contains(&at)) {
        return Some("Inno Setup");
    }
    // Los desinstaladores de NSIS llevan la misma firma, con la primera marca puesta.
    data.windows(NSIS.len()).enumerate().any(|(at, w)| w == NSIS && at >= end + 4 && data[at - 4] & 1 == 0).then_some("NSIS")
}

fn le(data: &[u8], at: usize, len: usize) -> Option<usize> {
    let bytes = data.get(at..at.checked_add(len)?)?;
    Some(bytes.iter().rev().fold(0, |n, b| n << 8 | usize::from(*b)))
}

/// Si la primera carpeta del archivo queda a mano, su identificador tiene que ser el de un paquete.
fn is_package(p: &Platform, path: &str, head: &[u8]) -> bool {
    let (Some(shift @ (9 | 12)), Some(sector)) = (le(head, 0x1E, 2), le(head, 0x30, 4)) else { return true };
    let at = (sector.saturating_add(1)).saturating_mul(1 << shift).saturating_add(80);
    if at > NSIS_SCAN_BYTES {
        return true;
    }
    p.fs.read_file(path, at + MSI.len()).is_none_or(|d| d.get(at..at + MSI.len()).is_none_or(|id| id == MSI))
}

struct Sections {
    /// Donde acaban.
    end: usize,
    /// Una es la de WiX.
    burn: bool,
    resources: Range<usize>,
}

/// Las secciones de un programa de Windows. `None`: no lo es.
fn sections(head: &[u8]) -> Option<Sections> {
    let pe = le(head, 0x3C, 4).filter(|_| head.starts_with(b"MZ"))?;
    if head.get(pe..pe.checked_add(4)?)? != b"PE\0\0" {
        return None;
    }
    let (count, table) = (le(head, pe + 6, 2)?, pe + 24 + le(head, pe + 20, 2)?);
    let (mut end, mut burn, mut resources) = (0, false, 0..0);
    for i in 0..count.min(96) {
        let at = table + i * 40;
        let (size, from) = (le(head, at + 16, 4)?, le(head, at + 20, 4)?);
        let (name, to) = (head.get(at..at + 8)?, from.saturating_add(size));
        end = end.max(to);
        burn |= name == b".wixburn";
        if name == b".rsrc\0\0\0" {
            resources = from..to;
        }
    }
    Some(Sections { end, burn, resources })
}

/// La tabla con la que Inno Setup se encuentra a sí mismo, de ahora o de las versiones viejas.
fn is_inno(data: &[u8], placed: impl Fn(usize) -> bool) -> bool {
    let table = |w: &[u8]| w == b"rDlPtS\xCD\xE6\xD7\x7B\x0B\x2A" || (w.starts_with(b"rDlPtS0") && (b'2'..=b'7').contains(&w[7]) && &w[8..] == b"\x87eVx");
    data.windows(12).enumerate().any(|(at, w)| table(w) && placed(at))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, SystemTime};

    use super::*;
    use crate::mem::{MemFs, MemRegistry, NullSystem};
    use crate::model::{FileInfo, InstallerKind, ProcessInfo};
    use crate::platform::KnownDirs;

    const DOWNLOADS: &str = r"C:\Users\Ana\Downloads";

    /// Un programa de Windows con una sección y algo detrás.
    fn pe(section: &[u8; 8], inside: &[u8], after: &[u8]) -> Vec<u8> {
        let mut b = vec![0u8; 0x400];
        b[..2].copy_from_slice(b"MZ");
        b[0x3C] = 0x80;
        b[0x80..0x84].copy_from_slice(b"PE\0\0");
        b[0x86] = 1;
        let table = 0x80 + 24;
        b[table..table + 8].copy_from_slice(section);
        b[table + 16..table + 20].copy_from_slice(&0x200u32.to_le_bytes());
        b[table + 20..table + 24].copy_from_slice(&0x200u32.to_le_bytes());
        b[0x200..0x200 + inside.len()].copy_from_slice(inside);
        b.extend_from_slice(after);
        b
    }

    fn nsis(flags: u8) -> Vec<u8> {
        pe(b".text\0\0\0", b"", &[&[flags, 0, 0, 0], NSIS].concat())
    }

    fn inno() -> Vec<u8> {
        pe(b".rsrc\0\0\0", b"rDlPtS\xCD\xE6\xD7\x7B\x0B\x2A", b"")
    }

    /// Un MSI de dos sectores: la carpeta raíz, en el segundo.
    fn msi(id: [u8; 16]) -> Vec<u8> {
        let mut b = vec![0u8; 1024];
        b[..8].copy_from_slice(&OLE);
        b[0x1E] = 9;
        b[592..608].copy_from_slice(&id);
        b
    }

    fn plat(fs: MemFs, sys: NullSystem) -> Platform {
        let dirs = KnownDirs::standard("Ana");
        Platform { reg: Arc::new(MemRegistry::new()), fs: Arc::new(fs), sys: Arc::new(sys), env: Arc::new(dirs.env_map()), dirs, demo: true }
    }

    fn days_ago(d: u64) -> SystemTime {
        SystemTime::now() - Duration::from_secs(d * 86_400)
    }

    fn what(name: &str, data: Vec<u8>) -> Option<String> {
        let fs = MemFs::new();
        fs.add_file_bytes(&format!(r"{DOWNLOADS}\{name}"), data, days_ago(31));
        find(&plat(fs, NullSystem::default()), &[], &UsageIndex::default()).pop().map(|s| match &s.evidence[0] {
            Evidence::Setup { made_with } => made_with.clone(),
            other => panic!("{other:?}"),
        })
    }

    #[test]
    fn se_reconocen_por_lo_que_llevan() {
        let mut patch = MSI;
        patch[0] = 0x86;
        let old_inno = pe(b".rsrc\0\0\0", b"rDlPtS05\x87eVx", b"");
        for (name, data, want) in [
            ("a.msi", msi(MSI), Some("Windows Installer")),
            ("corto.MSI", OLE.to_vec(), Some("Windows Installer")),
            ("parche.msi", msi(patch), None),
            ("a.doc", msi(MSI), None),
            ("falso.msi", b"no lo es".to_vec(), None),
            ("a.exe", inno(), Some("Inno Setup")),
            ("viejo.exe", old_inno, Some("Inno Setup")),
            ("b.exe", nsis(0), Some("NSIS")),
            ("unins.exe", nsis(1), None),
            ("c.exe", pe(b".wixburn", b"", b""), Some("WiX")),
            ("portatil.exe", pe(b".text\0\0\0", b"Nullsoft NSIS Inno Setup", b""), None),
            ("setup.exe", pe(b".text\0\0\0", b"", b""), None),
            ("texto.exe", [b"rDlPtS\xCD\xE6\xD7\x7B\x0B\x2A".as_slice(), NSIS].concat(), None),
            // Quien sabe reconocerlos lleva las firmas entre sus propios datos: Raíz, sin ir más lejos.
            ("raiz.exe", pe(b".rdata\0\0", b"rDlPtS\xCD\xE6\xD7\x7B\x0B\x2A", b""), None),
            ("desempaquetador.exe", pe(b".rdata\0\0", &[&[0, 0, 0, 0], NSIS].concat(), b""), None),
            ("a.zip", inno(), None),
            ("a.iso", nsis(0), None),
        ] {
            assert_eq!(what(name, data).as_deref(), want, "{name}");
        }
    }

    #[test]
    fn solo_los_viejos_sueltos_y_que_estan_aqui() {
        let at = |n: &str| format!(r"{DOWNLOADS}\{n}");
        let fs = MemFs::new();
        fs.add_file_bytes(&at("viejo.exe"), inno(), days_ago(31)).add_file_bytes(&at("nuevo.exe"), inno(), days_ago(30));
        fs.add_file_bytes(&at("abierto.exe"), inno(), days_ago(90)).add_file_bytes(&at(r"carpeta\dentro.exe"), inno(), days_ago(90));
        fs.add_file_bytes(&at("nube.exe"), inno(), days_ago(90)).add_remote(&at("nube.exe"), 10, days_ago(90));
        fs.add_file_bytes(&at("enlace.exe"), inno(), days_ago(90)).add_link(&at("enlace.exe"), days_ago(90));
        fs.add_file_bytes(&at("portatil.exe"), inno(), days_ago(90)).add_file_bytes(&at("usado.exe"), inno(), days_ago(90));
        let sys = NullSystem { running: vec![at("abierto.exe")], ..Default::default() };
        // Uno que se abre a menudo no es un instalador olvidado. Otro se abrió el día que se instaló.
        let entries = [("portatil.exe", 3), ("usado.exe", 89)].map(|(n, d)| (winpath::norm(&at(n)), days_ago(d).into())).to_vec();
        let used = UsageIndex { entries, tracking: true, ..Default::default() };
        let mut got: Vec<String> = find(&plat(fs, sys), &[], &used).into_iter().map(|s| s.path).collect();
        got.sort();
        assert_eq!(got, [at("usado.exe"), at("viejo.exe")]);
        // Sin Descargas no hay nada que mirar.
        assert!(find(&plat(MemFs::new(), NullSystem::default()), &[], &used).is_empty());
    }

    struct Named(NullSystem, Option<&'static str>);

    impl crate::platform::System for Named {
        fn file_info(&self, _: &str) -> Option<FileInfo> {
            Some(FileInfo { product: self.1.map(str::to_string), ..Default::default() })
        }
        fn processes(&self) -> Vec<ProcessInfo> {
            Vec::new()
        }
        fn kill_process(&self, pid: u32) -> std::io::Result<()> {
            self.0.kill_process(pid)
        }
        fn run_and_wait(&self, exe: &str, line: &str, ctx: &crate::wait::WaitCtx) -> std::io::Result<Option<i32>> {
            self.0.run_and_wait(exe, line, ctx)
        }
        fn open_url(&self, url: &str) -> std::io::Result<()> {
            self.0.open_url(url)
        }
        fn stop_and_delete_service(&self, n: &str) -> std::io::Result<()> {
            self.0.stop_and_delete_service(n)
        }
        fn delete_task(&self, n: &str) -> std::io::Result<()> {
            self.0.delete_task(n)
        }
        fn create_task_from_xml(&self, n: &str, x: &str) -> std::io::Result<()> {
            self.0.create_task_from_xml(n, x)
        }
        fn create_restore_point(&self, d: &str) -> std::io::Result<()> {
            self.0.create_restore_point(d)
        }
        fn store_apps(&self) -> Vec<crate::model::StoreApp> {
            Vec::new()
        }
        fn remove_store_app(&self, n: &str, last: bool) -> std::io::Result<()> {
            self.0.remove_store_app(n, last)
        }
        fn short_path(&self, _: &str) -> Option<String> {
            None
        }
        fn file_icon(&self, _: &str, _: u32) -> Option<crate::model::IconImage> {
            None
        }
        fn pick_window_process(&self, _: Duration, _: &std::sync::atomic::AtomicBool) -> Option<ProcessInfo> {
            None
        }
        fn notify_changes(&self) {}
        fn is_elevated(&self) -> bool {
            true
        }
        fn user_language(&self) -> String {
            "es-ES".into()
        }
    }

    #[test]
    fn dice_si_ya_lo_tienes() {
        let program = |name: &str, is_broken: bool| Program { name: name.into(), is_broken, installer: InstallerKind::Unknown, ..Default::default() };
        let found = |product: Option<&'static str>, installed: &[Program]| {
            let fs = MemFs::new();
            fs.add_file_bytes(&format!(r"{DOWNLOADS}\nebula-4.exe"), inno(), days_ago(40));
            let mut p = plat(fs, NullSystem::default());
            p.sys = Arc::new(Named(NullSystem::default(), product));
            find(&p, installed, &UsageIndex::default()).pop().map(|s| (s.owner, s.evidence)).unwrap()
        };
        let have = [program("Nebula Editor", false)];
        let (owner, evidence) = found(Some("Nebula Editor  "), &have);
        assert_eq!(owner, "Nebula Editor");
        assert_eq!(evidence, [Evidence::Setup { made_with: "Inno Setup".into() }, Evidence::Untouched { days: 40 }, Evidence::AlreadyInstalled { name: "Nebula Editor".into() }]);
        assert_eq!(found(Some("Nebula"), &have).1.len(), 2, "parecido no basta");
        assert_eq!(found(Some("Nebula Editor"), &[program("Nebula Editor", true)]).1.len(), 2, "de él solo queda la línea de la lista");
        assert_eq!(found(None, &have).0, "nebula-4");
    }
}
