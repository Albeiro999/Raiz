use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::SystemTime;

use super::*;
use crate::engine::{Engine, ExecuteOptions};
use crate::mem::{MemFs, MemRegistry, NullSystem};
use crate::platform::{FileSystem, KnownDirs, Registry};

fn mem_platform() -> (Platform, Arc<MemRegistry>, Arc<MemFs>) {
    let reg = Arc::new(MemRegistry::new());
    let fs = Arc::new(MemFs::new());
    let dirs = KnownDirs::standard("Ana");
    for d in [&dirs.windows, &dirs.system32, &dirs.program_files, &dirs.program_data, &dirs.app_data, &dirs.local_app_data] {
        fs.add_dir(d, SystemTime::now());
    }
    let p = Platform {
        reg: reg.clone(),
        fs: fs.clone(),
        sys: Arc::new(NullSystem::default()),
        env: Arc::new(dirs.env_map()),
        dirs,
        demo: false,
    };
    (p, reg, fs)
}

fn leftover(kind: LeftoverKind, target: Target) -> Leftover {
    Leftover {
        id: 0,
        kind,
        target,
        confidence: Confidence::High,
        evidence: vec![Evidence::UninstallEntry],
        size: 0,
        user_data: false,
        personal: None,
        owner: None,
        selected: true,
    }
}

fn folder(path: &str) -> Leftover {
    leftover(LeftoverKind::Folder, Target::Path { path: path.into(), is_dir: true })
}

#[test]
fn firefox_full_cycle_and_restore() {
    let e = Engine::demo();
    let d = e.p.dirs.clone();
    let prog = e.programs().into_iter().find(|p| p.name.starts_with("Mozilla Firefox")).unwrap();
    let anchors = e.prepare(&prog);
    e.run_uninstaller(&prog, false, false, &AtomicBool::new(false)).unwrap();
    let mut report = e.scan(&prog, &anchors, ScanMode::AfterUninstall, &|_| {});
    // El perfil (marcadores, contraseñas) no va marcado: aquí se quita a propósito.
    for it in report.items.iter_mut().filter(|i| i.personal.is_some()) {
        assert!(!it.selected);
        it.selected = true;
    }
    let profile = winpath::join(&d.app_data, r"Mozilla\Firefox");
    let prefs = winpath::join(&profile, r"Profiles\x1y2z3.default-release\prefs.js");
    let prefs_before = e.p.fs.read_file(&prefs, 1 << 20).expect("perfil");
    let ow = r"SOFTWARE\Classes\.html\OpenWithProgids";
    let ow_name = "FirefoxHTML-308046B0AF4A39CB";
    assert!(e.p.reg.value(Hive::LocalMachine, ow, ow_name).is_some());
    let task_name = report
        .items
        .iter()
        .find_map(|i| match &i.target {
            Target::Task { name } => Some(name.clone()),
            _ => None,
        })
        .expect("tarea");

    let rec = e.execute(&prog, &report, &ExecuteOptions::default()).unwrap();
    assert!(!rec.permanent);
    for it in &rec.items {
        assert_eq!(it.status, ItemStatus::Done, "{} → {:?}", it.location, it.status);
    }
    assert!(rec.bytes > 0);
    assert!(!e.p.fs.exists(&profile));
    assert!(e.p.reg.value(Hive::LocalMachine, ow, ow_name).is_none());
    assert!(!e.p.reg.key_exists(Hive::LocalMachine, r"SOFTWARE\Clients\StartMenuInternet\Firefox-308046B0AF4A39CB"));
    assert!(tasks::list_tasks(&e.p).iter().all(|t| t.name != task_name));
    // Lo que no era de Firefox sigue en su sitio.
    assert!(e.p.fs.exists(&winpath::join(&d.app_data, r"Mozilla\Extensions")));
    assert!(e.p.reg.key_exists(Hive::LocalMachine, r"SOFTWARE\Mozilla\MaintenanceService\308046B0AF4A39CB"));
    assert_eq!(e.quarantine_bytes(), rec.bytes);

    let records = e.records();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0], rec);
    // Tiene cosas del usuario: no se vacía sola por mucho tiempo que pase.
    assert!(rec.personal);
    assert_eq!(e.purge_older_than(0).unwrap(), Emptied::default());
    assert_eq!(e.records().len(), 1);

    let rep = e.restore(&rec.id).unwrap();
    assert!(rep.failed.is_empty(), "{:?}", rep.failed);
    assert_eq!(rep.restored, rec.items.len());
    assert_eq!(e.p.fs.read_file(&prefs, 1 << 20).unwrap(), prefs_before);
    assert!(e.p.reg.value(Hive::LocalMachine, ow, ow_name).is_some());
    assert!(e.p.reg.key_exists(Hive::LocalMachine, r"SOFTWARE\Clients\StartMenuInternet\Firefox-308046B0AF4A39CB"));
    assert!(e.p.reg.string(Hive::LocalMachine, r"SOFTWARE\Classes\FirefoxHTML-308046B0AF4A39CB", "").is_some());
    assert!(tasks::list_tasks(&e.p).iter().any(|t| t.name == task_name));
    let after = e.records();
    assert!(after[0].restored);
    assert!(after[0].items.iter().all(|i| i.status == ItemStatus::Restored));
    assert_eq!(e.quarantine_bytes(), 0);
}

/// Una tarea con contraseña guardada no se podría volver a crear: se apaga y se enciende.
#[test]
fn tarea_con_clave() {
    let e = Engine::demo();
    let file = format!(r"{}\Tasks\Copia diaria", e.p.dirs.system32);
    let xml = "\u{feff}<Task><Principals><Principal><LogonType>Password</LogonType></Principal></Principals><Settings><Enabled>true</Enabled></Settings><Actions><Exec><Command>C:\\Foo\\a.exe</Command></Exec></Actions></Task>";
    e.p.fs.write_file(&file, &xml.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>()).unwrap();
    let on = || tasks::list_tasks(&e.p).into_iter().find(|t| t.name == r"\Copia diaria").map(|t| t.enabled);
    assert_eq!(on(), Some(true));
    let task = leftover(LeftoverKind::ScheduledTask, Target::Task { name: r"\Copia diaria".into() });
    let rec = execute(&e.p, "Foo", std::slice::from_ref(&task), &[], false).unwrap();
    assert_eq!((on(), &rec.items[0].status), (Some(false), &ItemStatus::Done));
    assert!(restore(&e.p, &rec.id).unwrap().failed.is_empty());
    assert_eq!(on(), Some(true));
    // Si ya estaba apagada, sigue apagada al devolver lo demás.
    e.p.sys.set_task_enabled(r"\Copia diaria", false).unwrap();
    let rec = execute(&e.p, "Foo", std::slice::from_ref(&task), &[], false).unwrap();
    assert!(restore(&e.p, &rec.id).unwrap().failed.is_empty());
    assert_eq!((on(), &rec.items[0].status), (Some(false), &ItemStatus::Done));
    // Para siempre es para siempre.
    execute(&e.p, "Foo", &[task], &[], true).unwrap();
    assert_eq!(on(), None);
}

/// Carpeta con un archivo normal y otro que tiene abierto un programa.
fn busy_dir(fs: &MemFs, base: &str) -> (String, String, String) {
    let dir = winpath::join(base, "Foo");
    let (free, busy) = (winpath::join(&dir, "a.dat"), winpath::join(&dir, "in-use.dll"));
    let now = SystemTime::now();
    fs.add_file(&free, 100, now);
    fs.add_file(&busy, 50, now);
    (dir, free, busy)
}

#[test]
fn en_archivos_de_programa_se_borra_al_reiniciar() {
    let (p, _reg, fs) = mem_platform();
    let (dir, free, busy) = busy_dir(&fs, &p.dirs.program_files);
    fs.locked.lock().unwrap().push(busy.clone());

    let rec = execute(&p, "Foo", &[folder(&dir)], &[], false).unwrap();
    assert_eq!(rec.items[0].status, ItemStatus::PendingReboot);
    assert_eq!(rec.items[0].size, 150);
    assert!(!fs.exists(&free));
    let pending = fs.pending_reboot.lock().unwrap().clone();
    assert!(pending.iter().any(|x| x.ends_with("in-use.dll")), "{pending:?}");
    // La copia está en la cuarentena.
    assert!(fs.exists(&winpath::join(&winpath::join(&p.dirs.quarantine, &rec.id), r"files\0\Foo\in-use.dll")));
    // Restaurar antes de reiniciar: avisa en vez de pisar nada.
    let rep = restore(&p, &rec.id).unwrap();
    assert_eq!(rep.failed.len(), 1);
    assert!(rep.failed[0].1.contains("reinicia"));
}

#[test]
fn en_la_carpeta_del_usuario_no_se_programa_nada_para_el_reinicio() {
    // Allí escribe cualquier programa: hasta el reinicio podría cambiar la carpeta por un enlace
    // a Windows. Lo que está en uso se deja, y se puede devolver lo que ya se había quitado.
    let (p, _reg, fs) = mem_platform();
    let (dir, free, busy) = busy_dir(&fs, &p.dirs.app_data);
    fs.locked.lock().unwrap().push(busy.clone());

    let rec = execute(&p, "Foo", &[folder(&dir)], &[], false).unwrap();
    assert_eq!(rec.items[0].status, ItemStatus::Failed(IN_USE.into()));
    assert!(fs.pending_reboot.lock().unwrap().is_empty());
    assert!(!fs.exists(&free) && fs.exists(&busy));
    let rep = restore(&p, &rec.id).unwrap();
    assert_eq!((rep.restored, rep.failed.len()), (1, 0), "{rep:?}");
    assert!(fs.exists(&free) && fs.exists(&busy));
}

#[test]
fn una_biblioteca_cargada_se_aparta() {
    let (p, _reg, fs) = mem_platform();
    let (dir, _free, busy) = busy_dir(&fs, &p.dirs.app_data);
    fs.loaded.lock().unwrap().push(busy.clone());

    let rec = execute(&p, "Foo", &[folder(&dir)], &[], false).unwrap();
    assert_eq!(rec.items[0].status, ItemStatus::Done);
    assert!(!fs.exists(&dir));
    let entry = winpath::join(&p.dirs.quarantine, &rec.id);
    assert_eq!(fs.list_dir(&winpath::join(&entry, "en-uso")).len(), 1);
    // Lo que se programa para el reinicio es lo apartado, donde solo llegan los administradores.
    assert!(fs.pending_reboot.lock().unwrap().iter().all(|x| winpath::is_strictly_within(x, &entry)));
    let rep = restore(&p, &rec.id).unwrap();
    assert!(rep.failed.is_empty(), "{rep:?}");
    assert!(fs.exists(&busy));
}

/// Quita una carpeta con un archivo y devuelve la entrada y la carpeta.
fn removed(p: &Platform, fs: &MemFs, name: &str) -> (Record, String) {
    let dir = winpath::join(&p.dirs.app_data, name);
    fs.add_file(&winpath::join(&dir, "a.dat"), 100, SystemTime::now());
    (execute(p, name, &[folder(&dir)], &[], false).unwrap(), dir)
}

#[test]
fn dos_a_la_vez_nunca_comparten_entrada() {
    let (p, _reg, fs) = mem_platform();
    let ids: std::collections::HashSet<String> = (0..40).map(|i| removed(&p, &fs, &format!("P{i}")).0.id).collect();
    assert_eq!(ids.len(), 40);
    assert!(ids.iter().all(|i| valid_id(i)));
}

/// Cambia el manifiesto guardado, como si lo hubiera escrito otro.
fn tamper(p: &Platform, id: &str, f: impl Fn(&mut Manifest)) {
    let dir = record_dir(p, id).unwrap();
    let mut m = load(p, &dir).unwrap();
    f(&mut m);
    save(p, &dir, &m).unwrap();
}

#[test]
fn las_copias_no_salen_de_su_entrada() {
    for bad in [r"..\..\..\Windows\win.ini", r"files\..\..\x", r"C:\Windows\win.ini", r"files\0\a:b", "files", r"otros\0\x", r"files\\x", "files/0/x"] {
        assert!(stored_path(r"C:\q\id", bad).is_err(), "{bad}");
        let (p, _reg, fs) = mem_platform();
        let (rec, dir) = removed(&p, &fs, "Foo");
        tamper(&p, &rec.id, |m| m.entries[0].backup = Backup::Moved { stored: bad.into(), copied: false, disk: None });
        let rep = restore(&p, &rec.id).unwrap();
        assert_eq!((rep.restored, rep.failed.len()), (0, 1), "{bad}");
        assert!(!fs.exists(&dir));
    }
    assert_eq!(stored_path(r"C:\q\id", r"files\0\Foo").unwrap(), r"C:\q\id\files\0\Foo");
}

/// El código es el nombre de su carpeta: si el apunte dijera el de otra, vaciar esta se llevaría la otra.
#[test]
fn un_apunte_no_se_hace_pasar_por_otra_entrada() {
    let (p, _reg, fs) = mem_platform();
    let [old, new] = ["Foo", "Bar"].map(|name| removed(&p, &fs, name).0);
    tamper(&p, &old.id, |m| (m.id, m.created) = (new.id.clone(), m.created - chrono::Duration::days(9)));
    purge_older_than(&p, 7).unwrap();
    assert_eq!(list(&p).into_iter().map(|r| r.program_name).collect::<Vec<_>>(), ["Bar"]);
}

#[test]
fn devolver_no_escribe_en_windows() {
    let (p, _reg, fs) = mem_platform();
    let (rec, _) = removed(&p, &fs, "Foo");
    let victim = winpath::join(&p.dirs.system32, "drivers");
    tamper(&p, &rec.id, |m| m.entries[0].target = Target::Path { path: victim.clone(), is_dir: true });
    let rep = restore(&p, &rec.id).unwrap();
    assert_eq!((rep.restored, rep.failed.len()), (0, 1));
    assert!(!fs.exists(&victim));
}

#[test]
fn lo_que_puso_otra_cuenta_no_cuenta() {
    let (p, _reg, fs) = mem_platform();
    let (rec, _) = removed(&p, &fs, "Foo");
    fs.foreign.lock().unwrap().push(winpath::join(&p.dirs.quarantine, &rec.id));
    assert!(list(&p).is_empty());
    assert!(restore(&p, &rec.id).is_err());
}

#[test]
fn una_entrada_rota_se_ve_y_no_se_vacia_sola() {
    let (p, _reg, fs) = mem_platform();
    let (rec, _) = removed(&p, &fs, "Foo");
    fs.write_file(&winpath::join(&winpath::join(&p.dirs.quarantine, &rec.id), MANIFEST), b"{\"version\":1,").unwrap();
    let l = list(&p);
    assert!(l.len() == 1 && l[0].damaged && l[0].bytes >= 100, "{l:?}");
    assert!(restore(&p, &rec.id).is_err());
    assert_eq!(purge_older_than(&p, 0).unwrap(), Emptied::default());
    assert_eq!(expire(&p, 0, Utc::now() + chrono::Duration::days(90)).unwrap(), 0);
    assert!(delete(&p, &rec.id).unwrap().bytes >= 100);
    assert!(list(&p).is_empty());
}

#[test]
fn lo_caducado_avisa_antes_de_irse() {
    let (p, _reg, fs) = mem_platform();
    let (rec, dir) = removed(&p, &fs, "Foo");
    let day = chrono::Duration::days(1);
    let t0 = rec.created;
    let notice = || list(&p)[0].expiry_notice;
    assert_eq!(expire(&p, 7, t0 + day * 6).unwrap(), 0);
    assert_eq!(notice(), None);
    // Aunque Raíz lleve un año sin abrirse, primero avisa.
    let t1 = t0 + day * 365;
    assert_eq!(expire(&p, 7, t1).unwrap(), 0);
    assert_eq!(notice(), Some(t1));
    assert_eq!(expire(&p, 7, t1 + chrono::Duration::hours(23)).unwrap(), 0);
    // El reloj estaba adelantado y se ha corregido: avisa otra vez.
    let t2 = t0 + day * 10;
    assert_eq!(expire(&p, 7, t2).unwrap(), 0);
    assert_eq!(notice(), Some(t2));
    // Con más días por delante, el aviso ya no vale: ni se borra ni se dice que ha caducado.
    assert_eq!((expire(&p, 90, t2 + day).unwrap(), list(&p)[0].warned(90, t2 + day), list(&p)[0].warned(7, t2)), (0, None, Some(t2)));
    // Lo que se dice al abrir: desde cuándo. De lo que no se va solo, nada.
    let r = list(&p).remove(0);
    assert_eq!((r.leaves(7, t2), r.leaves(90, t2)), (Some(t2 + day), None));
    assert_eq!(r.leaves(7, t0 + day), None, "se avisó con el reloj adelantado: aún no toca");
    for stays in [Record { personal: true, ..r.clone() }, Record { restored: true, ..r.clone() }, Record { other_account: true, ..r.clone() }, Record { damaged: true, ..r }] {
        assert_eq!(stays.leaves(7, t2), None);
    }
    assert!(expire(&p, 7, t2 + day).unwrap() >= 100);
    assert!(list(&p).is_empty() && !fs.exists(&dir));
}

#[test]
fn lo_de_otra_cuenta_lo_devuelve_ella() {
    let (mut p, reg, fs) = mem_platform();
    let sys = Arc::new(NullSystem::default());
    p.sys = sys.clone();
    let who = |sid: &str| *sys.sid.lock().unwrap() = Some(format!("S-1-5-21-1-2-3-{sid}"));
    reg.put(Hive::CurrentUser, r"Software\Foo", RegValue::sz("Theme", "dark"));
    let dir = winpath::join(&p.dirs.app_data, "Foo");
    fs.add_file(&winpath::join(&dir, "a.dat"), 100, SystemTime::now());
    let key = leftover(LeftoverKind::RegistryKey, Target::RegKey { hive: Hive::CurrentUser, path: r"Software\Foo".into() });
    who("1001");
    let rec = execute(&p, "Foo", &[key, folder(&dir)], &[], false).unwrap();
    who("1002");
    let rep = restore(&p, &rec.id).unwrap();
    assert_eq!((rep.restored, rep.failed.len()), (1, 1), "{rep:?}");
    assert_eq!(rep.failed[0].1, OTHER_ACCOUNT);
    assert!(!reg.key_exists(Hive::CurrentUser, r"Software\Foo"));
    // Desde la suya sí vuelve lo que faltaba.
    who("1001");
    let rep = restore(&p, &rec.id).unwrap();
    assert_eq!((rep.restored, rep.failed.len()), (1, 0), "{rep:?}");
    assert_eq!(reg.string(Hive::CurrentUser, r"Software\Foo", "Theme").as_deref(), Some("dark"));
}

#[test]
fn de_uno_en_uno() {
    let (p, _reg, fs) = mem_platform();
    let dir = winpath::join(&p.dirs.app_data, "Foo");
    fs.add_file(&winpath::join(&dir, "a.dat"), 100, SystemTime::now());
    let lock = winpath::join(&store_dir(&p).unwrap(), "raiz.lock");
    fs.locked.lock().unwrap().push(lock);
    let e = Engine::new(p);
    let err = e.purge_older_than(0).unwrap_err();
    assert!(err.downcast_ref::<crate::engine::Busy>().is_some(), "{err}");
}

#[test]
fn guard_blocks_protected_and_shared() {
    let (p, reg, fs) = mem_platform();
    let now = SystemTime::now();
    let vendor = winpath::join(&p.dirs.program_files, "Acme");
    let other_dir = winpath::join(&vendor, "Other App");
    fs.add_dir(&other_dir, now);
    let other = Program {
        id: "reg:HKLM64:Other".into(),
        name: "Other App".into(),
        install_location: Some(other_dir.clone()),
        registry_key: Some(RegKeyRef::new(Hive::LocalMachine, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Other")),
        ..Default::default()
    };
    reg.key(Hive::LocalMachine, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Other");
    let items = [
        folder(&p.dirs.system32),
        folder(&vendor),
        leftover(LeftoverKind::RegistryKey, Target::RegKey { hive: Hive::LocalMachine, path: r"SOFTWARE\Microsoft".into() }),
        leftover(
            LeftoverKind::UninstallEntry,
            Target::RegKey { hive: Hive::LocalMachine, path: r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Other".into() },
        ),
        leftover(LeftoverKind::Trace, Target::RegValue { hive: Hive::CurrentUser, path: "Environment".into(), name: "TEMP".into() }),
    ];
    let rec = execute(&p, "X", &items, std::slice::from_ref(&other), false).unwrap();
    assert_eq!(rec.items.len(), items.len());
    for it in &rec.items {
        assert!(matches!(it.status, ItemStatus::Failed(_)), "{} → {:?}", it.location, it.status);
    }
    assert!(fs.exists(&other_dir));
    assert!(reg.key_exists(Hive::LocalMachine, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Other"));
}

#[test]
fn path_entry_keeps_kind_and_position() {
    let (p, reg, _fs) = mem_platform();
    let env = r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment";
    reg.put(Hive::LocalMachine, env, RegValue::expand_sz("Path", r"%SystemRoot%\system32;C:\Foo\bin;C:\Bar"));
    let item = leftover(
        LeftoverKind::PathEntry,
        Target::PathEntry { hive: Hive::LocalMachine, path: env.into(), name: "Path".into(), entry: r"C:\Foo\bin".into() },
    );
    let rec = execute(&p, "Foo", &[item], &[], false).unwrap();
    assert_eq!(rec.items[0].status, ItemStatus::Done);
    let v = reg.value(Hive::LocalMachine, env, "Path").unwrap();
    assert_eq!(v.kind, REG_EXPAND_SZ);
    assert_eq!(v.as_string().unwrap(), r"%SystemRoot%\system32;C:\Bar");
    restore(&p, &rec.id).unwrap();
    let v = reg.value(Hive::LocalMachine, env, "Path").unwrap();
    assert_eq!(v.as_string().unwrap(), r"%SystemRoot%\system32;C:\Foo\bin;C:\Bar");
}

#[test]
fn path_con_huecos_vuelve_identico() {
    let (p, reg, _fs) = mem_platform();
    let env = r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment";
    let before = r"C:\A;;C:\Foo\bin;C:\Bar;";
    reg.put(Hive::LocalMachine, env, RegValue::expand_sz("Path", before));
    let item = leftover(
        LeftoverKind::PathEntry,
        Target::PathEntry { hive: Hive::LocalMachine, path: env.into(), name: "Path".into(), entry: r"C:\Foo\bin".into() },
    );
    let rec = execute(&p, "Foo", &[item], &[], false).unwrap();
    assert_eq!(reg.string(Hive::LocalMachine, env, "Path").unwrap(), r"C:\A;;C:\Bar;");
    restore(&p, &rec.id).unwrap();
    assert_eq!(reg.string(Hive::LocalMachine, env, "Path").unwrap(), before);
}

#[test]
fn empty_containers_only_when_empty() {
    let (p, reg, fs) = mem_platform();
    let now = SystemTime::now();
    let a = winpath::join(&p.dirs.app_data, "VendorA");
    let b = winpath::join(&p.dirs.app_data, "VendorB");
    fs.add_dir(&a, now);
    fs.add_file(&winpath::join(&a, "desktop.ini"), 1, now);
    fs.add_dir(&b, now);
    fs.add_file(&winpath::join(&b, "other.txt"), 1, now);
    reg.key(Hive::CurrentUser, r"Software\VendorA");
    reg.put(Hive::CurrentUser, r"Software\VendorB\Other", RegValue::dword("x", 1));
    let items = [
        leftover(LeftoverKind::Folder, Target::DirIfEmpty { path: a.clone() }),
        leftover(LeftoverKind::Folder, Target::DirIfEmpty { path: b.clone() }),
        leftover(LeftoverKind::RegistryKey, Target::KeyIfEmpty { hive: Hive::CurrentUser, path: r"Software\VendorA".into() }),
        leftover(LeftoverKind::RegistryKey, Target::KeyIfEmpty { hive: Hive::CurrentUser, path: r"Software\VendorB".into() }),
    ];
    let rec = execute(&p, "X", &items, &[], false).unwrap();
    // Solo se anota lo que se quitó; lo que tenía más cosas se conserva sin error.
    assert_eq!(rec.items.len(), 2, "{:?}", rec.items);
    assert!(!fs.exists(&a) && fs.exists(&b));
    assert!(!reg.key_exists(Hive::CurrentUser, r"Software\VendorA"));
    assert!(reg.key_exists(Hive::CurrentUser, r"Software\VendorB\Other"));
}

/// El `desktop.ini` guarda el icono o el nombre que alguien le puso a la carpeta.
#[test]
fn una_carpeta_vacia_vuelve_con_su_desktop_ini() {
    let (p, _reg, fs) = mem_platform();
    let dir = winpath::join(&p.dirs.app_data, "Vendor");
    let ini = winpath::join(&dir, "desktop.ini");
    let item = || [leftover(LeftoverKind::Folder, Target::DirIfEmpty { path: dir.clone() })];
    let put = |text: &[u8]| {
        fs.add_dir(&dir, SystemTime::now());
        fs.add_file_bytes(&ini, text.to_vec(), SystemTime::now());
    };
    put(b"[.ShellClassInfo]");
    let rec = execute(&p, "X", &item(), &[], false).unwrap();
    assert!(!fs.exists(&dir) && rec.items[0].status == ItemStatus::Done);
    assert!(restore(&p, &rec.id).unwrap().failed.is_empty());
    assert_eq!(fs.read_file(&ini, 99).unwrap(), b"[.ShellClassInfo]");
    // Si la carpeta ya está otra vez, solo se pone lo que falte: nada se pisa ni se queja.
    for now in [None, Some(b"otro".to_vec())] {
        let rec = execute(&p, "X", &item(), &[], false).unwrap();
        fs.add_dir(&dir, SystemTime::now());
        if let Some(text) = &now {
            put(text);
        }
        assert_eq!(restore(&p, &rec.id).unwrap().failed, []);
        assert_eq!(fs.read_file(&ini, 99).unwrap(), now.unwrap_or(b"[.ShellClassInfo]".to_vec()));
    }
    // En definitivo no se guarda nada.
    execute(&p, "X", &item(), &[], true).unwrap();
    assert!(!fs.exists(&dir));
    // Un enlace que hayan puesto en su sitio no se quita.
    put(b"[.ShellClassInfo]");
    let rec = execute(&p, "X", &item(), &[], false).unwrap();
    fs.add_link(&dir, SystemTime::now());
    assert_eq!(restore(&p, &rec.id).unwrap().failed, []);
    assert!(fs.stat(&dir).unwrap().is_link && fs.exists(&ini));
}

/// Mientras estaba en la carpeta de una versión anterior perdió los permisos que heredaba de su sitio.
#[test]
fn lo_que_guardo_una_version_anterior_vuelve_a_heredar_los_permisos() {
    let (p, _reg, fs) = mem_platform();
    let dir = winpath::join(&p.dirs.program_files, "Foo");
    for old in [false, true] {
        fs.add_file(&winpath::join(&dir, "foo.exe"), 9, SystemTime::now());
        let rec = execute(&p, "Foo", &[folder(&dir)], &[], false).unwrap();
        if old {
            fs.private.lock().unwrap().clear();
        }
        assert_eq!(restore(&p, &rec.id).unwrap().restored, 1);
        assert_eq!(*fs.inherited.lock().unwrap(), if old { vec![dir.clone()] } else { Vec::new() });
    }
}

#[test]
fn permanent_cannot_be_restored_and_purge() {
    let (p, _reg, fs) = mem_platform();
    let now = SystemTime::now();
    let dir = winpath::join(&p.dirs.local_app_data, "Junk");
    fs.add_dir(&dir, now);
    fs.add_file(&winpath::join(&dir, "big.bin"), 5000, now);
    let rec = execute(&p, "Junk", &[folder(&dir)], &[], true).unwrap();
    assert!(rec.permanent);
    assert_eq!(rec.items[0].status, ItemStatus::Done);
    assert!(!fs.exists(&dir));
    assert!(restore(&p, &rec.id).is_err());

    let dir2 = winpath::join(&p.dirs.local_app_data, "Junk2");
    fs.add_dir(&dir2, now);
    fs.add_file(&winpath::join(&dir2, "big.bin"), 7000, now);
    let rec2 = execute(&p, "Junk2", &[folder(&dir2)], &[], false).unwrap();
    assert_ne!(rec.id, rec2.id);
    assert_eq!(list(&p).len(), 2);
    let freed = purge_older_than(&p, 0).unwrap();
    assert!(freed.bytes >= 7000 && !freed.later, "{freed:?}");
    assert!(list(&p).is_empty());
    assert!(delete(&p, "../../Windows").is_err());
}

#[test]
fn never_moves_without_a_full_copy() {
    // No se puede renombrar (algo en uso) y dentro hay un enlace o un archivo de la nube:
    // la copia no sería completa, así que no se toca nada.
    let (p, _reg, fs) = mem_platform();
    let now = SystemTime::now();
    let dir = winpath::join(&p.dirs.app_data, "Foo");
    fs.add_file(&winpath::join(&dir, "a.dat"), 100, now);
    fs.add_link(&winpath::join(&dir, "cloud.docx"), now);
    fs.locked.lock().unwrap().push(winpath::join(&dir, "a.dat"));
    let rec = execute(&p, "Foo", &[folder(&dir)], &[], false).unwrap();
    assert!(matches!(rec.items[0].status, ItemStatus::Failed(_)), "{:?}", rec.items[0].status);
    assert!(fs.exists(&winpath::join(&dir, "a.dat")));
    assert!(fs.exists(&winpath::join(&dir, "cloud.docx")));
    assert!(fs.pending_reboot.lock().unwrap().is_empty());
}

#[test]
fn restore_never_overwrites_newer_data() {
    let (p, reg, _fs) = mem_platform();
    let run = r"Software\Microsoft\Windows\CurrentVersion\Run";
    reg.put(Hive::CurrentUser, run, RegValue::sz("Foo", r"C:\Foo\old.exe"));
    reg.put(Hive::CurrentUser, r"Software\Foo", RegValue::sz("Theme", "dark"));
    let items = [
        leftover(LeftoverKind::Startup, Target::RegValue { hive: Hive::CurrentUser, path: run.into(), name: "Foo".into() }),
        leftover(LeftoverKind::RegistryKey, Target::RegKey { hive: Hive::CurrentUser, path: r"Software\Foo".into() }),
    ];
    let rec = execute(&p, "Foo", &items, &[], false).unwrap();
    assert!(rec.items.iter().all(|i| i.status == ItemStatus::Done));
    // El programa se reinstala y escribe valores nuevos.
    reg.put(Hive::CurrentUser, run, RegValue::sz("Foo", r"C:\Foo\new.exe"));
    reg.put(Hive::CurrentUser, r"Software\Foo", RegValue::sz("Theme", "light"));
    let rep = restore(&p, &rec.id).unwrap();
    // Fallan los dos: en la clave hay un valor distinto y la copia con el viejo aún hace falta.
    assert_eq!(rep.failed.len(), 2, "{rep:?}");
    assert!(rep.failed.iter().all(|f| f.1 == NEWER_VALUE), "{rep:?}");
    assert!(!list(&p)[0].restored);
    assert_eq!(reg.string(Hive::CurrentUser, run, "Foo").unwrap(), r"C:\Foo\new.exe");
    assert_eq!(reg.string(Hive::CurrentUser, r"Software\Foo", "Theme").unwrap(), "light");
    // Una restauración fallida no se vacía sola.
    assert_eq!(purge_older_than(&p, 0).unwrap(), Emptied::default());
    assert_eq!(list(&p).len(), 1);
}

#[test]
fn completar_lo_a_medias_no_tira_la_copia_de_lo_que_ha_cambiado() {
    // Algo en uso deja la carpeta a medias; el programa vuelve a escribir un archivo que ya se
    // había quitado. Devolver no lo pisa, pero la copia con lo de antes tiene que quedarse.
    let (p, _reg, fs) = mem_platform();
    let (dir, free, busy) = busy_dir(&fs, &p.dirs.app_data);
    fs.locked.lock().unwrap().push(busy.clone());
    let rec = execute(&p, "Foo", &[folder(&dir)], &[], false).unwrap();
    assert_eq!(rec.items[0].status, ItemStatus::Failed(IN_USE.into()));
    fs.write_file(&free, b"ajustes de fabrica").unwrap();

    let rep = restore(&p, &rec.id).unwrap();
    assert_eq!(rep.failed.len(), 1, "{rep:?}");
    assert_eq!(rep.failed[0].1, OCCUPIED);
    assert_eq!(fs.read_file(&free, 100).unwrap(), b"ajustes de fabrica");
    let copy = winpath::join(&winpath::join(&p.dirs.quarantine, &rec.id), r"files\0\Foo\a.dat");
    assert_eq!(fs.stat(&copy).unwrap().size, 100, "se ha tirado la única copia del original");
    // Quitado el nuevo, se puede devolver el de antes.
    fs.remove_file(&free).unwrap();
    assert!(restore(&p, &rec.id).unwrap().failed.is_empty());
    assert_eq!(fs.stat(&free).unwrap().size, 100);
}

#[test]
fn lo_tuyo_quitado_a_medias_tampoco_caduca() {
    // Una carpeta con partidas guardadas y un archivo en uso: parte ya solo está en la copia.
    let (p, _reg, fs) = mem_platform();
    let (dir, free, busy) = busy_dir(&fs, &p.dirs.app_data);
    fs.locked.lock().unwrap().push(busy);
    let mut mine = folder(&dir);
    mine.personal = Some(Personal::SavedGames);
    let rec = execute(&p, "Foo", &[mine], &[], false).unwrap();
    assert!(matches!(rec.items[0].status, ItemStatus::Failed(_)) && !fs.exists(&free));
    assert!(rec.personal, "tiene cosas del usuario guardadas");
    assert_eq!(rec.bytes, 150, "la copia ocupa sitio y hay que decirlo");
    let later = Utc::now() + chrono::Duration::days(200);
    expire(&p, 7, later).unwrap();
    assert_eq!(expire(&p, 7, later + chrono::Duration::days(2)).unwrap(), 0);
    assert_eq!(list(&p).len(), 1);
}

#[test]
fn una_cuenta_no_vacia_antes_de_tiempo_lo_de_otra() {
    // Ana tiene puesto 90 días; Leo, los 7 de serie. Leo abre Raíz dos días seguidos.
    let (mut p, _reg, fs) = mem_platform();
    let sys = Arc::new(NullSystem::default());
    p.sys = sys.clone();
    *sys.sid.lock().unwrap() = Some("S-1-5-21-1-1001".into());
    removed(&p, &fs, "DeAna");
    *sys.sid.lock().unwrap() = Some("S-1-5-21-1-1002".into());
    let later = Utc::now() + chrono::Duration::days(8);
    expire(&p, 7, later).unwrap();
    expire(&p, 7, later + chrono::Duration::days(2)).unwrap();
    let kept = list(&p);
    assert!(kept.len() == 1 && kept[0].other_account && kept[0].expiry_notice.is_none(), "a Ana aún le quedaban 80 días");
    // Cuando Raíz se abre desde la cuenta de Ana, mandan sus días.
    *sys.sid.lock().unwrap() = Some("S-1-5-21-1-1001".into());
    assert!(!list(&p)[0].other_account);
    let late = Utc::now() + chrono::Duration::days(91);
    expire(&p, 90, late).unwrap();
    assert!(expire(&p, 90, late + chrono::Duration::days(2)).unwrap() > 0 && list(&p).is_empty());
}

// ------------------------------------------------------------------ Cada disco guarda lo suyo

/// El número de serie del disco de los juegos.
const GAMES: u32 = 0x1D15_C0DE;

/// Los discos puestos y su número de serie. El de Windows está siempre, y el primero.
fn plug(p: &mut Platform, disks: &[(&str, u32)]) -> Arc<NullSystem> {
    let all: Vec<(String, u32)> = [("C:", 1)].iter().chain(disks).map(|(d, s)| (d.to_string(), *s)).collect();
    let drives = all.iter().map(|(d, _)| Drive { root: format!(r"{d}\"), ..Default::default() }).collect();
    let sys = Arc::new(NullSystem { drives, serials: all, ..Default::default() });
    p.sys = sys.clone();
    sys
}

/// Todo lo que hay en una carpeta, con sus tamaños.
fn inside(fs: &MemFs, dir: &str) -> Vec<(String, u64)> {
    let mut out = Vec::new();
    let mut todo = fs.list_dir(dir);
    while let Some(e) = todo.pop() {
        todo.extend(fs.list_dir(&e.path));
        out.push((e.path, e.size));
    }
    out.sort();
    out
}

/// Un juego de 150 bytes en `disk`, solo en la carpeta de su empresa, y 30 de ajustes en el de Windows.
fn install(p: &Platform, fs: &MemFs, disk: &str) -> [Leftover; 3] {
    let (game, prefs) = (format!(r"{disk}\Juegos\Acme\Foo"), winpath::join(&p.dirs.app_data, "Foo"));
    let then = SystemTime::UNIX_EPOCH;
    fs.add_file(&format!(r"{game}\a.dat"), 100, then).add_file(&format!(r"{game}\sub\b.dat"), 50, then).add_file(&format!(r"{prefs}\c.ini"), 30, then);
    [folder(&prefs), folder(&game), leftover(LeftoverKind::Folder, Target::DirIfEmpty { path: format!(r"{disk}\Juegos\Acme") })]
}

/// Lo instala y lo quita.
fn uninstalled(p: &Platform, fs: &MemFs, disk: &str) -> Record {
    let items = install(p, fs, disk);
    let rec = execute(p, "Foo", &items, &[], false).unwrap();
    assert!(rec.items.len() == 3 && rec.items.iter().all(|i| i.status == ItemStatus::Done), "{:?}", rec.items);
    rec
}

fn entry_dir(p: &Platform, rec: &Record) -> String {
    winpath::join(&p.dirs.quarantine, &rec.id)
}

#[test]
fn cada_disco_guarda_lo_suyo() {
    let (mut p, _reg, fs) = mem_platform();
    plug(&mut p, &[("D:", GAMES)]);
    install(&p, &fs, "D:");
    let before = inside(&fs, r"D:\");
    let rec = uninstalled(&p, &fs, "D:");
    let there = format!(r"D:\$Raiz\{}\1\Foo", rec.id);
    assert_eq!(inside(&fs, r"D:\$Raiz").iter().filter(|(_, size)| *size > 0).map(|(f, _)| f.clone()).collect::<Vec<_>>(), [format!(r"{there}\a.dat"), format!(r"{there}\sub\b.dat")]);
    assert!(!fs.exists(r"D:\Juegos\Acme"));
    // Al de Windows no se ha copiado nada.
    assert_eq!(fs.list_dir(&winpath::join(&entry_dir(&p, &rec), "files")).len(), 1);
    assert_eq!((rec.bytes, list(&p)[0].bytes), (180, 180));
    // Nadie se la encuentra por casualidad ni se ofrece como resto.
    assert!(fs.hidden.lock().unwrap().iter().all(|d| d == r"D:\$Raiz") && !fs.hidden.lock().unwrap().is_empty());
    assert!(safety::is_protected_path(&p, &there));
    assert_eq!(restore(&p, &rec.id).unwrap().failed, []);
    assert_eq!(inside(&fs, r"D:\"), before, "todo en su sitio y ni rastro de Raíz");
    assert!(list(&p)[0].restored);
}

/// Lo que entiende la 1.0: lo que no conoce de una entrada lo pasa por alto, y así llega a mirar la versión.
#[test]
fn la_version_anterior_entiende_lo_de_siempre_y_ve_que_lo_demas_es_mas_nuevo() {
    #[derive(Deserialize)]
    #[serde(tag = "type", rename_all = "snake_case")]
    enum Old {
        Moved {
            stored: String,
            #[serde(default)]
            copied: bool,
        },
        Container,
    }
    #[derive(Deserialize)]
    struct OldEntry {
        backup: Old,
    }
    #[derive(Deserialize)]
    struct OldManifest {
        version: u32,
        entries: Vec<OldEntry>,
    }
    for (disk, version) in [("C:", 1), ("D:", 2)] {
        let (mut p, _reg, fs) = mem_platform();
        plug(&mut p, &[("D:", GAMES)]);
        let dir = entry_dir(&p, &uninstalled(&p, &fs, disk));
        let data = fs.read_file(&winpath::join(&dir, MANIFEST), 1 << 20).unwrap();
        let m: OldManifest = serde_json::from_slice(&data).unwrap();
        assert_eq!((m.version, m.entries.len()), (version, 3), "{disk}");
        // Y aunque no la mirase, no iría a buscar lo guardado a donde no está.
        let known = m.entries.iter().all(|e| match &e.backup {
            Old::Moved { stored, copied } => !copied && stored.starts_with(r"files\"),
            Old::Container => true,
        });
        assert_eq!((known, String::from_utf8_lossy(&data).contains("disk")), (version == 1, version == 2), "{disk}");
    }
}

#[test]
fn lo_de_una_version_mas_nueva_ni_se_devuelve_ni_se_vacia() {
    let (mut p, _reg, fs) = mem_platform();
    plug(&mut p, &[("D:", GAMES)]);
    let rec = uninstalled(&p, &fs, "D:");
    tamper(&p, &rec.id, |m| m.version = MANIFEST_VERSION + 1);
    let before = (inside(&fs, r"C:\"), inside(&fs, r"D:\"));
    for r in [restore(&p, &rec.id).map(|_| Emptied::default()), delete(&p, &rec.id), purge_older_than(&p, 0).and_then(|_| delete(&p, &rec.id))] {
        assert!(r.unwrap_err().to_string().starts_with(NEWER_RAIZ));
    }
    assert_eq!((inside(&fs, r"C:\"), inside(&fs, r"D:\")), before);
    assert!(list(&p)[0].damaged);
}

#[test]
fn el_disco_vuelve_con_otra_letra() {
    // La suya puede haber quedado libre o ser ahora de otro. Y pudo guardarlo él o copiarse al de Windows.
    for (taken, copied) in [(false, false), (false, true), (true, false), (true, true)] {
        let (mut p, _reg, fs) = mem_platform();
        plug(&mut p, &[("E:", GAMES)]);
        if copied {
            fs.foreign.lock().unwrap().extend([r"E:\$Raiz", r"F:\$Raiz"].map(String::from));
        }
        let recs = [uninstalled(&p, &fs, "E:"), uninstalled(&p, &fs, "E:")];
        fs.change_letter("E:", "F:");
        plug(&mut p, if taken { &[("E:", 7), ("F:", GAMES)] } else { &[("F:", GAMES)] });
        if taken {
            fs.add_file(r"E:\Fotos\1.jpg", 9, SystemTime::UNIX_EPOCH);
        }
        let other = inside(&fs, r"E:\");
        assert_eq!(restore(&p, &recs[0].id).unwrap().failed, []);
        assert_eq!(fs.dir_size(r"F:\Juegos\Acme\Foo"), 150);
        assert!(delete(&p, &recs[1].id).unwrap().bytes >= 180);
        assert!(!fs.exists(r"F:\$Raiz") && fs.dir_size(r"F:\Juegos\Acme\Foo") == 150);
        assert_eq!(inside(&fs, r"E:\"), other, "ese disco es otro");
    }
}

/// Lo que se copió al de Windows no depende de que su disco vuelva: si se cambió por otro o se ha
/// formateado, va a la letra de siempre.
#[test]
fn lo_copiado_vuelve_aunque_el_disco_ya_no_sea_el_mismo() {
    let (mut p, _reg, fs) = mem_platform();
    plug(&mut p, &[("E:", GAMES)]);
    fs.foreign.lock().unwrap().push(r"E:\$Raiz".into());
    let rec = uninstalled(&p, &fs, "E:");
    plug(&mut p, &[("E:", 7)]);
    assert_eq!(restore(&p, &rec.id).unwrap().failed, []);
    assert_eq!(fs.dir_size(r"E:\Juegos\Acme\Foo"), 150);
    // Ni aunque otra cosa sí se quedara en él: espera esa sola.
    fs.foreign.lock().unwrap().clear();
    fs.loaded.lock().unwrap().push(r"E:\Juegos\Acme\Foo\a.dat".into());
    fs.add_file(r"E:\Juegos\Bar\b.dat", 5, SystemTime::now());
    let rec = execute(&p, "Foo", &[folder(r"E:\Juegos\Acme\Foo"), folder(r"E:\Juegos\Bar")], &[], false).unwrap();
    fs.change_letter("E:", "Z:");
    plug(&mut p, &[("E:", 8)]);
    assert_eq!(restore(&p, &rec.id).unwrap().failed, [(r"E:\Juegos\Bar".to_string(), NO_DISK.to_string())]);
    assert_eq!(fs.dir_size(r"E:\Juegos"), 150);
}

/// Tras un corte de luz, su disco puede tener otra vez parte de lo que ya se había borrado de él. Si todo
/// es igual que lo guardado, es suyo y se completa. Si algo no lo es, es de otro y no se mezcla.
#[test]
fn lo_que_sigue_igual_en_su_sitio_se_completa() {
    let then = SystemTime::UNIX_EPOCH;
    let (a, b) = (("a.dat", Some((100, then))), (r"sub\b.dat", Some((50, then))));
    for (left, link, own) in [
        (&[][..], false, true),
        (&[a], false, true),
        (&[a, b], false, true),
        (&[("a.dat", Some((101, then)))], false, false),
        (&[(r"sub\b.dat", Some((50, SystemTime::now())))], false, false),
        (&[a, ("nuevo.dat", Some((1, then)))], false, false),
        (&[("a.dat", None)], false, false),
        (&[("sub", Some((0, then)))], false, false),
        (&[b], true, false),
    ] {
        for copied in [false, true] {
            let (mut p, _reg, fs) = mem_platform();
            plug(&mut p, &[("D:", GAMES)]);
            if copied {
                fs.foreign.lock().unwrap().push(r"D:\$Raiz".into());
            }
            let rec = uninstalled(&p, &fs, "D:");
            let foo = r"D:\Juegos\Acme\Foo";
            fs.add_dir(foo, then);
            if link {
                fs.add_link(&format!(r"{foo}\sub"), then);
            }
            for (name, file) in left {
                let at = format!(r"{foo}\{name}");
                file.map_or_else(|| fs.add_dir(&at, then), |(size, date)| fs.add_file(&at, size, date));
            }
            let before = inside(&fs, foo);
            let failed = restore(&p, &rec.id).unwrap().failed;
            assert_eq!(failed, if own { vec![] } else { vec![(foo.to_string(), OCCUPIED.to_string())] }, "{left:?}");
            assert!(if own { fs.dir_size(foo) == 150 } else { inside(&fs, foo) == before }, "{left:?}");
        }
    }
}

/// Lo que se copió porque algo estaba en uso vuelve copiándose, para que tome los permisos de su sitio:
/// movido, traería los de la carpeta de Raíz. Lo que se movió aún tiene los suyos.
#[test]
fn lo_copiado_vuelve_copiandose() {
    for copied in [false, true] {
        let (p, _reg, fs) = mem_platform();
        let [_, game, _] = install(&p, &fs, "C:");
        fs.add_file(r"C:\Juegos\Bar\b.dat", 5, SystemTime::now());
        if copied {
            fs.loaded.lock().unwrap().push(r"C:\Juegos\Acme\Foo\a.dat".into());
        }
        let rec = execute(&p, "Foo", &[game, folder(r"C:\Juegos\Bar")], &[], false).unwrap();
        fs.loaded.lock().unwrap().clear();
        // Con algo que no puede volver, lo guardado no se limpia y se ve qué queda.
        fs.add_file(r"C:\Juegos\Bar\otro.dat", 1, SystemTime::now());
        assert_eq!(restore(&p, &rec.id).unwrap().failed.len(), 1);
        assert_eq!(fs.dir_size(r"C:\Juegos\Acme\Foo"), 150);
        assert_eq!(fs.exists(&winpath::join(&entry_dir(&p, &rec), r"files\0\Foo")), copied);
    }
}

/// Una carpeta vacía que hayan vuelto a crear no deja mover, y copiarlo todo en el mismo disco pide otro tanto de
/// sitio.
#[test]
fn sobre_una_carpeta_vacia_vuelve_sin_copiarse() {
    for (disk, kept) in [("C:", r"C:\ProgramData\Raiz\quarantine\{}\files"), ("D:", r"D:\$Raiz\{}")] {
        let (mut p, _reg, fs) = mem_platform();
        plug(&mut p, &[("D:", GAMES)]);
        let rec = uninstalled(&p, &fs, disk);
        let (game, kept) = (format!(r"{disk}\Juegos\Acme\Foo"), format!(r"{}\1\Foo", kept.replace("{}", &rec.id)));
        assert_eq!(fs.dir_size(&kept), 150);
        fs.add_dir(&game, SystemTime::now());
        // Con algo que no puede volver, lo guardado no se limpia y se ve qué queda.
        fs.add_file(&winpath::join(&p.dirs.app_data, r"Foo\otro.ini"), 1, SystemTime::now());
        restore(&p, &rec.id).unwrap();
        assert_eq!((fs.dir_size(&game), fs.exists(&kept)), (150, false));
    }
}

#[test]
fn dos_discos_con_las_letras_cambiadas_entre_si() {
    let (mut p, _reg, fs) = mem_platform();
    plug(&mut p, &[("D:", 0xD), ("E:", 0xE)]);
    fs.add_file(r"D:\Juegos\Uno\a", 10, SystemTime::now()).add_file(r"E:\Juegos\Dos\b", 20, SystemTime::now());
    let rec = execute(&p, "Foo", &[folder(r"D:\Juegos\Uno"), folder(r"E:\Juegos\Dos")], &[], false).unwrap();
    for (from, to) in [("D:", "Z:"), ("E:", "D:"), ("Z:", "E:")] {
        fs.change_letter(from, to);
    }
    plug(&mut p, &[("D:", 0xE), ("E:", 0xD)]);
    assert_eq!(restore(&p, &rec.id).unwrap().failed, []);
    assert!(fs.exists(r"E:\Juegos\Uno\a") && fs.exists(r"D:\Juegos\Dos\b"));
    assert!(!fs.exists(r"D:\Juegos\Uno") && !fs.exists(r"E:\Juegos\Dos"));
}

/// Un disco nuevo con todo lo del viejo tiene otro número de serie: se reconoce por lo que guarda.
#[test]
fn todo_copiado_a_un_disco_nuevo() {
    let (mut p, _reg, fs) = mem_platform();
    plug(&mut p, &[("D:", GAMES)]);
    let rec = uninstalled(&p, &fs, "D:");
    fs.change_letter("D:", "G:");
    plug(&mut p, &[("D:", 5), ("G:", 6)]);
    assert_eq!(restore(&p, &rec.id).unwrap().failed, []);
    assert_eq!(fs.dir_size(r"G:\Juegos\Acme\Foo"), 150);
    assert_eq!(inside(&fs, r"D:\"), []);
}

/// Y el viejo puede seguir puesto, ya vacío, y con otra cosa en su sitio. Lo guardado vuelve al disco donde está.
#[test]
fn todo_copiado_a_un_disco_nuevo_con_el_viejo_puesto() {
    for status in [ItemStatus::Done, ItemStatus::Failed(INTERRUPTED.into())] {
        for reused in [false, true] {
            let (mut p, _reg, fs) = mem_platform();
            plug(&mut p, &[("D:", GAMES)]);
            let rec = uninstalled(&p, &fs, "D:");
            tamper(&p, &rec.id, |m| {
                m.entries[1].status = status.clone();
                // De lo que se copió al de Windows solo se sabe el número del viejo.
                let copied = Backup::Moved { stored: r"files\9\Bar".into(), copied: true, disk: Some(GAMES) };
                let bar = Entry { target: folder(r"D:\Juegos\Bar").target, status: ItemStatus::Restored, backup: copied, ..m.entries[1].clone() };
                m.entries.insert(0, bar.clone());
                m.entries.push(bar);
            });
            fs.change_letter("D:", "G:");
            plug(&mut p, &[("D:", GAMES), ("G:", 6)]);
            if reused {
                fs.add_file(r"D:\Juegos\Acme\Foo\otro.dat", 7, SystemTime::now());
            }
            let old = inside(&fs, r"D:\");
            assert_eq!(restore(&p, &rec.id).unwrap().failed, []);
            assert_eq!((fs.dir_size(r"G:\Juegos\Acme\Foo"), inside(&fs, r"D:\")), (150, old), "{status:?} {reused}");
        }
    }
}

/// Un clon tiene el mismo número y guarda lo mismo: con los dos puestos vale el que tiene la letra apuntada.
#[test]
fn con_un_clon_puesto_vuelve_al_de_siempre() {
    let (mut p, _reg, fs) = mem_platform();
    plug(&mut p, &[("D:", GAMES)]);
    let rec = uninstalled(&p, &fs, "D:");
    for (file, size) in inside(&fs, r"D:\").into_iter().filter(|(_, size)| *size > 0) {
        fs.add_file(&file.replacen("D:", "F:", 1), size, SystemTime::UNIX_EPOCH);
    }
    plug(&mut p, &[("D:", GAMES), ("F:", GAMES)]);
    assert_eq!(restore(&p, &rec.id).unwrap().failed, []);
    assert!(fs.dir_size(r"D:\Juegos\Acme\Foo") == 150 && !fs.exists(r"F:\Juegos"));
}

#[test]
fn con_su_disco_quitado_no_se_pierde() {
    let (mut p, _reg, fs) = mem_platform();
    plug(&mut p, &[("E:", GAMES)]);
    let rec = uninstalled(&p, &fs, "E:");
    fs.change_letter("E:", "Z:");
    // En su letra hay ahora otro.
    plug(&mut p, &[("E:", 7)]);
    let before = (inside(&fs, r"E:\"), inside(&fs, r"Z:\"));
    // Lo del disco de Windows no tiene por qué esperar. Lo otro se queda como estaba.
    let rep = restore(&p, &rec.id).unwrap();
    assert_eq!((rep.restored, rep.failed.iter().map(|(at, why)| (at.as_str(), why.as_str())).collect::<Vec<_>>()), (1, vec![(r"E:\Juegos\Acme", NO_DISK), (r"E:\Juegos\Acme\Foo", NO_DISK)]));
    let now = list(&p).remove(0);
    assert_eq!(now.items.iter().map(|i| i.status.clone()).collect::<Vec<_>>(), [ItemStatus::Restored, ItemStatus::Done, ItemStatus::Done]);
    assert!(!now.restored && now.bytes == 150);
    assert_eq!((inside(&fs, r"E:\"), inside(&fs, r"Z:\")), before);
    // Se vuelve a poner, con la letra que sea.
    fs.change_letter("Z:", "G:");
    plug(&mut p, &[("E:", 7), ("G:", GAMES)]);
    assert_eq!(restore(&p, &rec.id).unwrap().failed, []);
    assert!(fs.dir_size(r"G:\Juegos\Acme\Foo") == 150 && list(&p)[0].restored);
    // Devuelto todo, ya no guarda nada en él: para vaciarla no hace falta que esté.
    plug(&mut p, &[]);
    delete(&p, &rec.id).unwrap();
    assert!(list(&p).is_empty());
}

/// Lo que se manda borrar deja de verse y de ocupar en el momento. Lo del disco que falta se borra cuando
/// vuelve, tenga la letra que tenga, sin tocar el que se haya puesto en su lugar.
#[test]
fn vaciar_con_su_disco_quitado() {
    for all in [false, true] {
        let (mut p, _reg, fs) = mem_platform();
        plug(&mut p, &[("E:", GAMES)]);
        let [rec, other] = [uninstalled(&p, &fs, "E:"), uninstalled(&p, &fs, "E:")];
        let (home, stays) = (format!(r"\$Raiz\{}", rec.id), format!(r"\$Raiz\{}", other.id));
        fs.change_letter("E:", "Z:");
        fs.add_file(r"E:\$Raiz\de otra\1\a.dat", 5, SystemTime::now());
        plug(&mut p, &[("E:", 7)]);
        let (dir, away) = (entry_dir(&p, &rec), inside(&fs, r"Z:\"));
        let done = if all { purge_older_than(&p, 0) } else { delete(&p, &rec.id) }.unwrap();
        assert!(done.later && done.bytes >= if all { 60 } else { 30 }, "{done:?}");
        assert_eq!(list(&p).iter().map(|r| &r.id).collect::<Vec<_>>(), if all { vec![] } else { vec![&other.id] });
        // De ella solo queda el apunte.
        assert_eq!(fs.list_dir(&dir).iter().map(|e| e.name.clone()).collect::<Vec<_>>(), [MANIFEST]);
        assert_eq!(restore(&p, &rec.id).unwrap_err().to_string(), NOT_KEPT);
        assert_eq!(inside(&fs, r"Z:\"), away);
        // Mientras no vuelva no pasa nada, se abra Raíz las veces que se abra.
        for _ in 0..2 {
            assert_eq!(expire(&p, 9000, Utc::now()).unwrap(), 0);
            assert_eq!(delete(&p, &rec.id).unwrap(), Emptied { bytes: 0, later: true });
        }
        fs.change_letter("Z:", "G:");
        plug(&mut p, &[("E:", 7), ("G:", GAMES)]);
        let freed = if all { purge_older_than(&p, 9000).map(|e| e.bytes) } else { expire(&p, 9000, Utc::now()) };
        assert!(freed.unwrap() >= if all { 300 } else { 150 });
        assert!(!fs.exists(&dir) && !fs.exists(&format!("G:{home}")));
        assert_eq!((fs.dir_size(&format!("G:{stays}")), list(&p).len()), if all { (0, 0) } else { (150, 1) });
        assert_eq!(fs.dir_size(r"E:\"), 5, "ese disco es otro");
    }
}

/// Para hacer sitio solo se vacía lo que se podría devolver entero: sin uno de sus discos, o devuelto a medias, vaciarlo
/// sería perder la única copia de algo.
#[test]
fn para_hacer_sitio_solo_lo_que_esta_entero() {
    let (mut p, _reg, fs) = mem_platform();
    plug(&mut p, &[("E:", GAMES)]);
    let [whole, half] = [uninstalled(&p, &fs, "E:"), uninstalled(&p, &fs, "E:")];
    let ids = |p: &Platform, root: &str| kept_on(p, root).into_iter().collect::<BTreeMap<_, _>>();
    let there = |recs: &[&Record], bytes| recs.iter().map(|r| (r.id.clone(), bytes)).collect::<BTreeMap<_, _>>();
    // Vaciar una es vaciarla entera: de los 150 bytes de E: y los 30 de Windows, se dice en E:.
    assert_eq!([ids(&p, r"C:\"), ids(&p, r"E:\")], [BTreeMap::new(), there(&[&whole, &half], 150)]);
    // Con más en el de Windows, en el de Windows.
    let items = install(&p, &fs, "E:");
    fs.add_file(&winpath::join(&p.dirs.app_data, r"Foo\d.bin"), 9000, SystemTime::UNIX_EPOCH);
    let here = execute(&p, "Foo", &items, &[], false).unwrap();
    assert_eq!((ids(&p, r"C:\").into_keys().collect::<Vec<_>>(), ids(&p, r"E:\").len()), (vec![here.id.clone()], 2));
    assert!((9030..12_000).contains(&ids(&p, r"C:\")[&here.id]), "{:?}", ids(&p, r"C:\"));
    // Con cosas en más discos, en el que más tenga.
    plug(&mut p, &[("E:", GAMES), ("G:", 5)]);
    fs.add_file(r"G:\Juegos\Acme\Foo\gordo.bin", 40_000, SystemTime::UNIX_EPOCH);
    let items: Vec<Leftover> = ["E:", "G:"].iter().flat_map(|d| install(&p, &fs, d)).filter(|i| i.location().ends_with(r"\Acme\Foo")).enumerate().map(|(n, i)| Leftover { id: n as u32, ..i }).collect();
    let spread = execute(&p, "Foo", &items, &[], false).unwrap();
    assert!([r"E:\$Raiz", r"G:\$Raiz"].iter().all(|d| fs.dir_size(d) > 0));
    assert_eq!([r"C:\", r"E:\", r"G:\"].map(|d| ids(&p, d).contains_key(&spread.id)), [false, false, true]);
    delete(&p, &spread.id).unwrap();
    // Lo del usuario solo lo vacía él.
    let mut items = install(&p, &fs, "E:");
    items[1].personal = Some(Personal::SavedGames);
    let his = execute(&p, "Foo", &items, &[], false).unwrap();
    assert!(his.personal && !ids(&p, r"E:\").contains_key(&his.id));
    delete(&p, &his.id).unwrap();
    // Lo suyo del disco de Windows no puede volver: hay otra cosa en su sitio.
    let prefs = winpath::join(&p.dirs.app_data, r"Foo\c.ini");
    fs.add_file(&prefs, 99, SystemTime::now());
    assert!(!restore(&p, &half.id).unwrap().failed.is_empty() && list(&p).iter().any(|r| r.id == half.id && r.half_restored()));
    assert_eq!(ids(&p, r"E:\"), there(&[&whole], 150));
    // Se quita el disco de los juegos.
    fs.change_letter("E:", "Z:");
    plug(&mut p, &[]);
    assert_eq!(ids(&p, r"C:\"), BTreeMap::new());
}

/// Con cosas en dos discos y uno quitado, lo del que está se borra en el momento.
#[test]
fn vaciar_con_uno_de_sus_discos_quitado() {
    let (mut p, _reg, fs) = mem_platform();
    plug(&mut p, &[("E:", GAMES), ("G:", 5)]);
    let items: Vec<Leftover> = ["E:", "G:"].iter().flat_map(|d| install(&p, &fs, d)).filter(|i| i.location().ends_with(r"\Acme\Foo")).enumerate().map(|(n, i)| Leftover { id: n as u32, ..i }).collect();
    let rec = execute(&p, "Foo", &items, &[], false).unwrap();
    assert!([r"E:\$Raiz", r"G:\$Raiz"].iter().all(|d| fs.dir_size(d) > 0) && rec.items.iter().all(|i| i.status == ItemStatus::Done), "{:?}", rec.items);
    fs.change_letter("E:", "Z:");
    plug(&mut p, &[("G:", 5)]);
    assert!(delete(&p, &rec.id).unwrap().later);
    assert!(!fs.exists(r"G:\$Raiz") && fs.dir_size(r"Z:\$Raiz") > 0);
    assert_eq!(fs.list_dir(&entry_dir(&p, &rec)).iter().map(|e| e.name.clone()).collect::<Vec<_>>(), [MANIFEST]);
    // Ya está dicho que se borre: al volver el disco no se ofrece otra vez.
    fs.change_letter("Z:", "E:");
    plug(&mut p, &[("E:", GAMES), ("G:", 5)]);
    assert!([r"C:\", r"E:\", r"G:\"].iter().all(|d| kept_on(&p, d).is_empty()) && fs.dir_size(r"E:\$Raiz") > 0);
}

#[test]
fn con_su_disco_quitado_no_corre_el_plazo() {
    let (mut p, _reg, fs) = mem_platform();
    plug(&mut p, &[("E:", GAMES)]);
    let rec = uninstalled(&p, &fs, "E:");
    let day = chrono::Duration::days(1);
    let notice = |p: &Platform| list(p)[0].expiry_notice;
    let t = rec.created + day * 10;
    assert_eq!((expire(&p, 7, t).unwrap(), notice(&p)), (0, Some(t)));
    fs.change_letter("E:", "Z:");
    plug(&mut p, &[]);
    // El aviso era para que diera tiempo a devolverlo, y así no se puede.
    for n in [2, 90] {
        assert_eq!((expire(&p, 7, t + day * n).unwrap(), notice(&p)), (0, None));
    }
    // El día que se vuelve a poner avisa otra vez: no se lo lleva nada más abrir.
    fs.change_letter("Z:", "E:");
    plug(&mut p, &[("E:", GAMES)]);
    let back = t + day * 91;
    assert_eq!((expire(&p, 7, back).unwrap(), notice(&p)), (0, Some(back)));
    assert!(expire(&p, 7, back + day).unwrap() >= 180);
    assert!(list(&p).is_empty() && inside(&fs, r"E:\$Raiz").is_empty());
}

#[test]
fn si_alguien_borra_a_mano_la_carpeta_del_disco() {
    let (mut p, _reg, fs) = mem_platform();
    plug(&mut p, &[("D:", GAMES)]);
    let recs = [uninstalled(&p, &fs, "D:"), uninstalled(&p, &fs, "D:")];
    fs.remove_dir_all(r"D:\$Raiz").unwrap();
    // El disco está: lo que falta es la copia. Y la entrada no se queda ahí para siempre.
    let rep = restore(&p, &recs[0].id).unwrap();
    assert_eq!((rep.restored, rep.failed), (2, vec![(r"D:\Juegos\Acme\Foo".to_string(), GONE_COPY.to_string())]));
    for r in &recs {
        delete(&p, &r.id).unwrap();
    }
    assert!(list(&p).is_empty());
}

#[test]
fn lo_guardado_en_otro_disco_no_sale_de_su_carpeta() {
    let (mut p, _reg, fs) = mem_platform();
    plug(&mut p, &[("D:", GAMES)]);
    fs.add_file(r"D:\$Raiz\otra-entrada\1\Foo\a.dat", 5, SystemTime::now());
    let before = inside(&fs, r"D:\$Raiz");
    for bad in [r"..\otra-entrada\1\Foo", r"1\..\..\otra-entrada\1\Foo", r"1\a:b", "1", "1/Foo", r"1\\Foo", r"\1\Foo", r"C:\Windows\win.ini", r"\Foo"] {
        let rec = uninstalled(&p, &fs, "D:");
        tamper(&p, &rec.id, |m| m.entries[1].backup = Backup::Moved { stored: bad.into(), copied: false, disk: Some(GAMES) });
        let rep = restore(&p, &rec.id).unwrap();
        assert_eq!((rep.restored, rep.failed), (2, vec![(r"D:\Juegos\Acme\Foo".to_string(), "copia dañada".to_string())]), "{bad}");
        assert_eq!(inside(&fs, r"D:\Juegos\Acme"), []);
        // Y lo que no tiene entrada que lo nombre no se toca nunca.
        delete(&p, &rec.id).unwrap();
        assert_eq!(inside(&fs, r"D:\$Raiz"), before, "{bad}");
    }
}

#[test]
fn en_otro_disco_tampoco_se_cree_lo_que_puso_otra_cuenta() {
    // Se lo ha quedado otra cuenta, o es un enlace a otro sitio: ni se devuelve ni se da por vaciado.
    for link in [false, true] {
        for at in [r"D:\$Raiz", "la entrada"] {
            let (mut p, _reg, fs) = mem_platform();
            plug(&mut p, &[("D:", GAMES)]);
            let rec = uninstalled(&p, &fs, "D:");
            let home = format!(r"D:\$Raiz\{}", rec.id);
            let at = if at.starts_with("D:") { at } else { &home };
            if link {
                fs.add_link(at, SystemTime::now());
            } else {
                fs.foreign.lock().unwrap().push(at.into());
            }
            let before = inside(&fs, r"D:\");
            let why = format!("no lo escribió Raíz: {home}");
            assert_eq!(delete(&p, &rec.id).unwrap_err().to_string(), why);
            let rep = restore(&p, &rec.id).unwrap();
            assert_eq!((rep.restored, &rep.failed[0].1), (2, &why), "{at}");
            assert_eq!(delete(&p, &rec.id).unwrap_err().to_string(), why);
            fs.remove_dir(r"D:\Juegos\Acme").unwrap();
            assert_eq!(inside(&fs, r"D:\"), before);
            // Tampoco sin apunte, que es cuando se mira en todos los discos.
            fs.write_file(&winpath::join(&entry_dir(&p, &rec), MANIFEST), b"{").unwrap();
            assert_eq!(list(&p)[0].bytes, 1);
            delete(&p, &rec.id).unwrap();
            assert_eq!(inside(&fs, r"D:\"), before);
        }
    }
}

/// En exFAT no se sabe de quién es cada cosa: cualquiera podría cambiar lo guardado.
#[test]
fn donde_no_hay_permisos_se_copia_como_siempre() {
    let (mut p, _reg, fs) = mem_platform();
    // Ni en un lápiz USB (no sale entre los fijos) ni en un disco sin número: no se podría volver a encontrar.
    let sys = NullSystem { drives: [r"C:\", r"D:\", r"F:\"].map(|r| Drive { root: r.into(), ..Default::default() }).to_vec(), serials: vec![("D:".into(), GAMES), ("E:".into(), 9)], ..Default::default() };
    p.sys = Arc::new(sys);
    fs.foreign.lock().unwrap().push(r"D:\$Raiz".into());
    for disk in ["D:", "E:", "F:"] {
        let root = format!(r"{disk}\");
        install(&p, &fs, disk);
        let before = inside(&fs, &root);
        let rec = uninstalled(&p, &fs, disk);
        assert_eq!(fs.dir_size(&winpath::join(&entry_dir(&p, &rec), r"files\1\Foo")), 150);
        assert_eq!(inside(&fs, &root).len(), 1, "solo queda Juegos: {disk}");
        assert_eq!(load(&p, &entry_dir(&p, &rec)).unwrap().version, 1);
        assert_eq!(restore(&p, &rec.id).unwrap().failed, []);
        assert_eq!(inside(&fs, &root), before);
    }
    assert!(make_home(&p, r"D:\$Raiz\x").is_err() && !fs.exists(r"D:\$Raiz"), "no deja nada");
}

/// Una `$Raiz` que puso otro se aparta con lo suyo. Pero con lo de una entrada dentro, o si no se puede ver qué
/// tiene, no se mueve: diría que la copia ya no está, y se daría por vaciada con todo ahí.
#[test]
fn la_carpeta_de_otro_se_aparta_si_no_guarda_nada() {
    let root = r"D:\$Raiz";
    for (link, whole) in [(false, true), (false, false), (true, true), (true, false)] {
        let (mut p, _reg, fs) = mem_platform();
        plug(&mut p, &[("D:", GAMES)]);
        let take = |at: &str| {
            if link {
                fs.add_link(at, SystemTime::now());
            } else {
                fs.foreign.lock().unwrap().push(at.into());
            }
        };
        // Una carpeta con algo, o un archivo que se llama igual.
        fs.add_file(if whole { r"D:\$Raiz\suyo.txt" } else { root }, 1, SystemTime::now());
        if whole {
            take(root);
        }
        let rec = uninstalled(&p, &fs, "D:");
        let home = format!(r"{root}\{}", rec.id);
        // Lo que hay detrás de un enlace no se cuenta.
        assert_eq!((fs.dir_size(r"D:\$Raiz.apartada-0"), fs.dir_size(&home)), (if link && whole { 0 } else { 1 }, 150));
        take(if whole { root } else { &home });
        let before = inside(&fs, root);
        // Otra cosa del mismo disco se guarda y vuelve igual, en el de Windows si hace falta.
        for unknown in [&[root.to_string()][..], &[]] {
            *fs.unknown.lock().unwrap() = unknown.to_vec();
            assert_eq!(restore(&p, &uninstalled(&p, &fs, "D:").id).unwrap().failed, []);
            fs.remove_dir_all(r"D:\Juegos").unwrap();
        }
        assert_eq!(restore(&p, &rec.id).unwrap().failed[0].1, format!("no lo escribió Raíz: {home}"));
        assert!(delete(&p, &rec.id).is_err());
        assert_eq!(inside(&fs, root), before, "{link} {whole}");
    }
}

/// Los de `$Raiz` se vuelven a poner siempre: que sea de un administrador no quita que la pueda cambiar
/// cualquiera. Los de la entrada, solo al hacerla: Windows se los cambiaría a todo lo guardado.
#[test]
fn los_permisos_se_ponen_sin_cambiar_los_de_lo_guardado() {
    let (mut p, _reg, fs) = mem_platform();
    plug(&mut p, &[("D:", GAMES)]);
    let [_, game, company] = install(&p, &fs, "D:");
    fs.add_file(r"D:\Juegos\Acme\Bar\b.dat", 5, SystemTime::now());
    let made = |act: &dyn Fn()| {
        fs.private.lock().unwrap().clear();
        act();
        fs.private.lock().unwrap().iter().filter(|d| d.starts_with("D:")).cloned().collect::<Vec<_>>()
    };
    let root = r"D:\$Raiz".to_string();
    for _ in 0..2 {
        let two = made(&|| assert!(execute(&p, "Foo", &[game.clone(), folder(r"D:\Juegos\Acme\Bar"), company.clone()], &[], false).is_ok()));
        let rec = &list(&p)[0];
        let home = format!(r"{root}\{}", rec.id);
        assert_eq!(two, [root.clone(), home.clone(), root.clone()]);
        let back = made(&|| assert!(restore(&p, &rec.id).unwrap().failed.is_empty()));
        assert!(back.len() > 1 && back.iter().all(|d| *d == root), "{back:?}");
        delete(&p, &rec.id).unwrap();
    }
}

#[test]
fn si_no_cabe_en_el_de_windows_no_se_empieza() {
    // De otro disco, con un giga de holgura. Del suyo basta con que quepa: allí el original se borra después.
    for (disk, need) in [("D:", 150 + (1 << 30)), ("C:", 150)] {
        for (free, fits) in [(need - 1, false), (need, true)] {
            let (mut p, _reg, fs) = mem_platform();
            *plug(&mut p, &[("D:", GAMES)]).disk.lock().unwrap() = Some(DiskSpace { total: 1 << 40, free });
            let [_, game, _] = install(&p, &fs, disk);
            // Con algo abierto no se puede mover de una vez, y hay que copiar.
            fs.locked.lock().unwrap().push(format!(r"{disk}\Juegos\Acme\Foo\a.dat"));
            let all = || (inside(&fs, &format!(r"{disk}\Juegos")), inside(&fs, r"D:\"));
            let before = all();
            let rec = execute(&p, "Foo", &[game], &[], false).unwrap();
            let kept = inside(&fs, &winpath::join(&entry_dir(&p, &rec), "files"));
            if fits {
                assert!(kept.len() == 5, "{kept:?}");
                continue;
            }
            assert!(matches!(&rec.items[0].status, ItemStatus::Failed(why) if why.starts_with("no cabe en el disco de Windows: ")), "{:?}", rec.items[0].status);
            assert_eq!((all(), kept, rec.bytes), (before.clone(), vec![], 0));
            // No se quitó, así que no hay nada que devolver ni que falle.
            assert_eq!(restore(&p, &rec.id).unwrap().failed, []);
            assert_eq!(all(), before);
        }
    }
}

/// Un enlace no se copia. Se ve antes de empezar, y lo que tiene detrás no cuenta: ni es suyo ni se acaba.
#[test]
fn con_un_enlace_dentro_no_se_empieza_a_copiar() {
    let (mut p, _reg, fs) = mem_platform();
    *plug(&mut p, &[]).disk.lock().unwrap() = Some(DiskSpace { total: 1 << 40, free: 2 << 30 });
    let [_, game, _] = install(&p, &fs, "D:");
    let link = r"D:\Juegos\Acme\Foo\enlace";
    fs.add_link(link, SystemTime::now()).add_file(&format!(r"{link}\todo.dat"), 1 << 40, SystemTime::now());
    let rec = execute(&p, "Foo", &[game], &[], false).unwrap();
    assert_eq!(rec.items[0].status, ItemStatus::Failed(has_link(link).to_string()));
}

#[test]
fn lo_que_esta_en_uso_en_otro_disco_se_aparta_en_el() {
    for permanent in [false, true] {
        let (mut p, _reg, fs) = mem_platform();
        plug(&mut p, &[("D:", GAMES)]);
        let items = install(&p, &fs, "D:");
        fs.loaded.lock().unwrap().push(r"D:\Juegos\Acme\Foo\a.dat".into());
        let rec = execute(&p, "Foo", &items, &[], permanent).unwrap();
        assert!(rec.items.iter().all(|i| i.status == ItemStatus::Done), "{:?}", rec.items);
        assert!(!fs.exists(r"D:\Juegos\Acme"));
        let home = format!(r"D:\$Raiz\{}", rec.id);
        let aside = format!(r"{home}\en-uso\1");
        assert!(fs.private.lock().unwrap().contains(&home), "ahí solo llegan los administradores");
        assert_eq!((fs.stat(&aside).unwrap().size, fs.pending_reboot.lock().unwrap().clone()), (100, vec![aside]));
        fs.loaded.lock().unwrap().clear();
        if !permanent {
            assert_eq!(restore(&p, &rec.id).unwrap().failed, []);
            assert_eq!(fs.dir_size(r"D:\Juegos\Acme\Foo"), 150);
        } else {
            delete(&p, &rec.id).unwrap();
        }
        assert!(!fs.exists(r"D:\$Raiz"), "no queda nada suyo: {permanent}");
    }
}

#[test]
fn vaciar_cuenta_lo_de_los_dos_sitios() {
    for broken in [false, true] {
        let (mut p, _reg, fs) = mem_platform();
        plug(&mut p, &[("D:", GAMES)]);
        let recs = [uninstalled(&p, &fs, "D:"), uninstalled(&p, &fs, "D:")];
        if broken {
            // Sin apunte no se sabe en qué discos tiene algo: se mira en todos.
            fs.write_file(&winpath::join(&entry_dir(&p, &recs[0]), MANIFEST), b"{").unwrap();
            assert_eq!(list(&p).iter().find(|r| r.id == recs[0].id).map(|r| (r.damaged, r.bytes)), Some((true, 181)));
        }
        let other = inside(&fs, &format!(r"D:\$Raiz\{}", recs[1].id));
        assert!(delete(&p, &recs[0].id).unwrap().bytes >= 180);
        assert!(!fs.exists(&format!(r"D:\$Raiz\{}", recs[0].id)));
        assert_eq!(inside(&fs, &format!(r"D:\$Raiz\{}", recs[1].id)), other);
        assert_eq!(list(&p).len(), 1);
    }
}

#[test]
fn mientras_quede_algo_en_su_disco_la_entrada_sigue() {
    // Con algo abierto que ni se mueve, y con algo que se aparta y se borra al reiniciar.
    for locked in [true, false] {
        let (mut p, _reg, fs) = mem_platform();
        plug(&mut p, &[("D:", GAMES)]);
        let rec = uninstalled(&p, &fs, "D:");
        let busy = if locked { &fs.locked } else { &fs.loaded };
        busy.lock().unwrap().push(format!(r"D:\$Raiz\{}\1\Foo\a.dat", rec.id));
        let why = format!("{:#}", delete(&p, &rec.id).unwrap_err());
        assert!(why.ends_with(IN_USE), "{why}");
        assert_eq!((fs.dir_size(&format!(r"D:\$Raiz\{}", rec.id)), list(&p).len()), (100, 1));
        // Solo se programa para el reinicio lo que está donde nadie más puede escribir.
        assert!(fs.pending_reboot.lock().unwrap().iter().all(|x| winpath::is_strictly_within(x, r"D:\$Raiz")));
        busy.lock().unwrap().clear();
        delete(&p, &rec.id).unwrap();
        assert!(list(&p).is_empty() && !fs.exists(r"D:\$Raiz"));
    }
}

/// Si se quita el disco a mitad de vaciar, no contesta: eso no es que ya no tenga nada.
#[test]
fn un_disco_que_deja_de_contestar_no_esta_vacio() {
    let (mut p, _reg, fs) = mem_platform();
    plug(&mut p, &[("D:", GAMES)]);
    let rec = uninstalled(&p, &fs, "D:");
    let home = format!(r"D:\$Raiz\{}", rec.id);
    fs.change_letter("D:", "Z:");
    fs.unknown.lock().unwrap().push(r"D:\$Raiz".into());
    assert!(delete(&p, &rec.id).is_err());
    assert!(restore(&p, &rec.id).unwrap().failed.iter().any(|(at, _)| at == r"D:\Juegos\Acme\Foo"));
    fs.unknown.lock().unwrap().clear();
    fs.change_letter("Z:", "D:");
    assert_eq!(fs.dir_size(&home), 150);
    // Ni aunque en su sitio haya otra cosa: no se da por devuelto.
    let (kept, hole) = (format!(r"{home}\1\Foo"), r"D:\no se lee");
    fs.rename(&kept, hole).unwrap();
    fs.unknown.lock().unwrap().push(kept.clone());
    fs.add_file(r"D:\Juegos\Acme\Foo\nuevo.dat", 1, SystemTime::now());
    assert_eq!(restore(&p, &rec.id).unwrap().failed, [(r"D:\Juegos\Acme\Foo".to_string(), OCCUPIED.to_string())]);
    fs.unknown.lock().unwrap().clear();
    fs.rename(hole, &kept).unwrap();
    fs.remove_dir_all(r"D:\Juegos\Acme\Foo").unwrap();
    assert_eq!(restore(&p, &rec.id).unwrap().failed, []);
    assert_eq!(fs.dir_size(r"D:\Juegos\Acme\Foo"), 150);
}
