use std::sync::Arc;

use super::*;
use crate::demo::epic::list;
use crate::engine::{Engine, ExecuteOptions};
use crate::mem::{MemFs, MemRegistry, NullSystem};
use crate::model::*;
use crate::platform::{FileSystem, KnownDirs, RegValue};

const NOTES: &str = r"C:\ProgramData\Epic\EpicGamesLauncher\Data\Manifests";
const RECORDS: &str = r"C:\ProgramData\Epic\EpicOnlineServicesShared\InstallHelper\InstalledItems";
const DIR: &str = r"D:\Epic Games\NuclearThrone";
const GUID: &str = "0B5BCCB6454D17D42D663B9E3C28B935";
const DLC: &str = "1C6CDDC7565E28E53E774CAF4D39CA46";

/// El apunte de la demo, con el ejecutable de estas pruebas.
fn item(app: &str, title: &str, dir: &str, guid: &str, kinds: &str, main: &str) -> String {
    crate::demo::epic::item(app, title, dir, guid, kinds, main).replace("juego.exe", "nuclearthrone.exe")
}

struct Pc {
    fs: Arc<MemFs>,
    reg: Arc<MemRegistry>,
    e: Engine,
    now: SystemTime,
}

impl Pc {
    fn new() -> Self {
        let (fs, reg, sys) = (Arc::new(MemFs::new()), Arc::new(MemRegistry::new()), Arc::new(NullSystem::default()));
        Self::with(fs, reg, sys)
    }

    fn with(fs: Arc<MemFs>, reg: Arc<MemRegistry>, sys: Arc<NullSystem>) -> Self {
        let dirs = KnownDirs::standard("Ana");
        let e = Engine::new(Platform { reg: reg.clone(), fs: fs.clone(), sys, env: Arc::new(dirs.env_map()), dirs, demo: false });
        Self { fs, reg, e, now: SystemTime::now() - Duration::from_secs(90 * 24 * 3600) }
    }

    fn file(&self, path: &str, size: u64) -> &Self {
        self.fs.add_file(path, size, self.now);
        self
    }

    fn bytes(&self, path: &str, data: impl Into<Vec<u8>>) -> &Self {
        self.fs.add_file_bytes(path, data.into(), self.now);
        self
    }

    /// Nuclear Throne, con un complemento, un mod y dos partidas.
    fn game() -> Self {
        let pc = Self::new();
        pc.bytes(&format!(r"{NOTES}\{GUID}.item"), item("Turaco", "Nuclear Throne", "D:\\\\Epic Games\\\\NuclearThrone", GUID, r#""public","games","applications""#, "Turaco"));
        pc.bytes(&format!(r"{NOTES}\{DLC}.item"), item("Turaco2", "Más tronos", "D:/Epic Games/NuclearThrone", DLC, r#""public","addons""#, "Turaco"));
        pc.bytes(&format!(r"{DIR}\.egstore\{GUID}.manifest"), list(&[("nuclearthrone.exe", 900), ("Data/Música/uno.ogg", 50), ("Data/pak.bin", 7000), ("options.ini", 40), ("Saves/slot0.sav", 64), ("Saves/ejemplo.sav", 32), ("Vacio/nada.txt", 0)], 1, 21));
        pc.bytes(&format!(r"{DIR}\.egstore\{DLC}.manifest"), list(&[("Data/dlc.bin", 300)], 0, 17));
        pc.bytes(&format!(r"{DIR}\.egstore\{GUID}.mancpn"), "{}");
        pc.file(&format!(r"{DIR}\NuclearThrone.exe"), 900).file(&format!(r"{DIR}\Data\Música\uno.ogg"), 50).file(&format!(r"{DIR}\Data\pak.bin"), 7000);
        pc.file(&format!(r"{DIR}\Data\dlc.bin"), 300).file(&format!(r"{DIR}\Vacio\nada.txt"), 0);
        // Ha cambiado sus ajustes y ha seguido jugando.
        pc.file(&format!(r"{DIR}\options.ini"), 45);
        pc.file(&format!(r"{DIR}\Saves\ejemplo.sav"), 32).fs.add_file(&format!(r"{DIR}\Saves\slot0.sav"), 64, SystemTime::now());
        pc.file(&format!(r"{DIR}\Data\mods\mio.bin"), 10);
        pc
    }

    fn prog(&self) -> Program {
        self.e.programs().into_iter().find(|p| p.is_epic()).expect("sale el juego")
    }

    fn quit(&self) -> anyhow::Result<UninstallOutcome> {
        self.e.run_uninstaller(&self.prog(), true, false, &AtomicBool::new(false))
    }

    fn has(&self, path: &str) -> bool {
        self.fs.exists(path)
    }

    /// Lo que se quedará en su carpeta al quitarlo.
    fn stays(&self) -> u64 {
        let p = Platform { reg: self.reg.clone(), fs: self.fs.clone(), sys: Arc::new(NullSystem::default()), env: Arc::default(), dirs: KnownDirs::standard("Ana"), demo: false };
        plan(&p, self.prog().epic.as_ref().unwrap(), DIR).unwrap().stays(&p)
    }
}

const DONE: UninstallOutcome = UninstallOutcome::Finished { exit_code: Some(0) };

#[test]
fn un_juego_de_epic_sale_en_la_lista() {
    let pc = Pc::game();
    // Apuntes que no valen: vacío, a medias, de un juego que ya no está, con una carpeta que no lo es.
    pc.bytes(&format!(r"{NOTES}\vacio.item"), "").bytes(&format!(r"{NOTES}\roto.item"), r#"{"AppName":"#);
    pc.bytes(&format!(r"{NOTES}\viejo.item"), item("Viejo", "Viejo", "D:/Epic Games/Viejo", "AA", r#""games""#, ""));
    pc.bytes(&format!(r"{NOTES}\raro.item"), item("Raro", "Raro", "NuclearThrone", "BB", r#""games""#, "")).file(r"NuclearThrone\nuclearthrone.exe", 1);
    pc.bytes(&format!(r"{NOTES}\enlace.item"), item("Enlace", "Enlace", "D:/Enlace", "DD", r#""games""#, "")).file(r"D:\Enlace\nuclearthrone.exe", 1).fs.add_link(r"D:\Enlace", pc.now);
    pc.bytes(&format!(r"{NOTES}\fuga.item"), item("Fuga", "Fuga", "D:/Epic Games/NuclearThrone", r"..\\..\\x", r#""games""#, ""));
    let all = pc.e.programs();
    assert_eq!(all.len(), 1, "{all:?}");
    let p = &all[0];
    assert_eq!((p.id.as_str(), p.name.as_str(), p.version.as_deref(), p.estimated_size), ("epic:Turaco", "Nuclear Throne", Some("1.2"), Some(164_670_619)));
    assert_eq!(p.install_location.as_deref(), Some(DIR));
    assert_eq!(p.display_icon.as_deref(), Some(r"D:\Epic Games\NuclearThrone\nuclearthrone.exe"));
    assert!(p.install_date.is_some() && crate::wait::is_game(p) && pc.e.can_uninstall_silently(p));
    // Su complemento va con él.
    assert_eq!(p.epic.as_ref().unwrap().notes.len(), 2);
    assert_eq!(pc.e.size(p, &all), Some(pc.fs.dir_size(DIR)));
}

#[test]
fn de_dos_apuntes_del_mismo_juego_vale_el_que_tiene_su_lista() {
    let pc = Pc::game();
    // Se cambió de sitio y quedó el apunte de antes, con parte del juego.
    pc.bytes(&format!(r"{NOTES}\0.item"), item("Turaco", "Viejo", "C:/Juegos/Nuclear", "EE", "", "")).file(r"C:\Juegos\Nuclear\nuclearthrone.exe", 900);
    let p = pc.prog();
    assert_eq!((p.name.as_str(), p.epic.as_ref().unwrap().notes.len()), ("Nuclear Throne", 2));
    assert_eq!(pc.quit().unwrap(), DONE);
    // Lo del otro sitio no se toca: ahora es ese el que sale.
    assert!(pc.has(r"C:\Juegos\Nuclear\nuclearthrone.exe") && !pc.has(&format!(r"{DIR}\NuclearThrone.exe")));
    assert_eq!(pc.prog().name, "Viejo");
}

#[test]
fn el_lanzador_dice_donde_apunta() {
    let pc = Pc::new();
    pc.reg.put(Hive::LocalMachine, r"SOFTWARE\Epic Games\EpicGamesLauncher", RegValue::sz("AppDataPath", r"E:\Epic\Data\"));
    let bom = [b"\xEF\xBB\xBF".to_vec(), item("Uno", "", "E:/Juegos/Uno Dos", "AA", r#""games""#, "").into_bytes()].concat();
    pc.bytes(r"E:\Epic\Data\Manifests\AA.item", bom).file(r"E:\Juegos\Uno Dos\nuclearthrone.exe", 5);
    // Sin título, el de su carpeta.
    assert_eq!(pc.e.programs().iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Uno Dos"]);
}

#[test]
fn si_windows_ya_lo_tiene_manda_su_entrada() {
    let key = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
    for (hive, sub, value) in [(Hive::LocalMachine, "Uplay Install 635", Some(DIR)), (Hive::CurrentUser, "EpicGames-Turaco", None)] {
        let pc = Pc::game();
        let key = format!(r"{key}\{sub}");
        pc.reg.put(hive, &key, RegValue::sz("DisplayName", "Nuclear Throne")).put(hive, &key, RegValue::sz("UninstallString", "com.epicgames.launcher://apps/a:b:Turaco?action=uninstall"));
        if let Some(dir) = value {
            pc.reg.put(hive, &key, RegValue::sz("InstallLocation", dir));
        }
        let all = pc.e.programs();
        assert_eq!((all.len(), all[0].is_epic()), (1, false), "{sub}");
    }
}

#[test]
fn en_algunos_equipos_solo_hay_egi() {
    let pc = Pc::new();
    let egi = |id: &str, app: &str, exe: &str| format!(r#"{{"v4":{{"installationId":"{id}","state":"Installed","dir":"D:/Epic Games/NuclearThrone","artifactId":"{app}","manifestData":{{"version":"++X+Release-1","launchExe":"{exe}","buildSize":"8250"}}}}}}"#);
    pc.bytes(&format!(r"{RECORDS}\aa.egi"), egi(GUID, "Turaco", "nuclearthrone.exe")).bytes(&format!(r"{RECORDS}\bb.egi"), egi(DLC, "Turaco2", ""));
    pc.bytes(&format!(r"{RECORDS}\Revision.json"), "{}");
    pc.bytes(&format!(r"{DIR}\.egstore\{GUID}.manifest"), list(&[("nuclearthrone.exe", 900)], 1, 23)).file(&format!(r"{DIR}\nuclearthrone.exe"), 900);
    let p = pc.prog();
    assert_eq!((p.name.as_str(), p.version.as_deref(), p.estimated_size), ("NuclearThrone", None, Some(8250)));
    assert_eq!(pc.quit().unwrap(), DONE);
    assert!(!pc.has(DIR) && !pc.has(&format!(r"{RECORDS}\aa.egi")) && !pc.has(&format!(r"{RECORDS}\bb.egi")) && pc.has(&format!(r"{RECORDS}\Revision.json")));
}

#[test]
fn quita_lo_que_puso_epic_y_nada_mas() {
    let pc = Pc::game();
    pc.file(r"D:\Epic Games\Otro\nuclearthrone.exe", 900);
    let prog = pc.prog();
    let anchors = pc.e.prepare(&prog);
    assert_eq!(anchors.yours, None);
    let stays = pc.stays();
    assert_eq!(pc.quit().unwrap(), DONE);
    assert_eq!((stays, pc.fs.dir_size(DIR)), (45 + 64 + 10, stays), "se sabe antes");
    for gone in [r"NuclearThrone.exe", r"Saves\ejemplo.sav", r"Data\Música", r"Data\pak.bin", r"Data\dlc.bin", "Vacio", ".egstore"] {
        assert!(!pc.has(&format!(r"{DIR}\{gone}")), "{gone}");
    }
    // Un mod, los ajustes cambiados y la partida no son de Epic.
    for kept in [r"Data\mods\mio.bin", "options.ini", r"Saves\slot0.sav"] {
        assert!(pc.has(&format!(r"{DIR}\{kept}")), "{kept}");
    }
    assert!(pc.has(r"D:\Epic Games\Otro\nuclearthrone.exe"));
    assert!(pc.fs.list_dir(NOTES).is_empty() && pc.e.programs().is_empty());
    // Lo que queda se revisa como lo de cualquier programa: hay una partida, así que no va marcado.
    let left = pc.e.scan(&prog, &anchors, ScanMode::AfterUninstall, &|_| {});
    assert!(!left.still_installed);
    let folder = left.items.iter().find(|i| i.location() == DIR).expect("sale su carpeta");
    assert_eq!((folder.personal, folder.selected), (Some(Personal::SavedGames), false));
    assert_eq!(left.uninstaller_bytes, anchors.size_before - 45 - 64 - 10);
}

/// Lo que no puso Epic puede ser un mod: se queda sin marcar. Lo que el juego escribe solo se va con él.
#[test]
fn lo_anadido_despues_no_se_marca_solo() {
    let (added, saved) = (Some(Personal::Added), Some(Personal::SavedGames));
    // Sin partidas, mods ni ajustes cambiados.
    let plain = || {
        let pc = Pc::game();
        pc.fs.remove_file(&format!(r"{DIR}\options.ini")).unwrap();
        ["Saves", r"Data\mods"].iter().for_each(|d| pc.fs.remove_dir_all(&format!(r"{DIR}\{d}")).unwrap());
        pc
    };
    let cases = [
        (r"mods\gordo.pak", added), (r"Data\Paks\sonidos.pak", added), (r"Data\dialog.txt", added), (r"Data\catalog.json", added), (r"Screenshots\1.png", added), (r"Mods\Uno\config.ini", added), (r"Saves\slot0.sav", saved),
        ("options.ini", None), (r"Saved\Logs\hoy.bin", None), (r"Data\GameUserSettings.json", None), ("output_log.txt", None), (r"Crashes\1\mini.dmp", None), (r"Data\ShaderCache\x.bin", None), ("Desktop.ini", None),
    ];
    for (file, kind) in cases {
        let pc = plain();
        pc.file(&format!(r"{DIR}\{file}"), 20);
        let prog = pc.prog();
        let anchors = pc.e.prepare(&prog);
        assert_eq!(pc.quit().unwrap(), DONE);
        let left = pc.e.scan(&prog, &anchors, ScanMode::AfterUninstall, &|_| {});
        let folder = left.items.iter().find(|i| i.location() == DIR).expect("sale su carpeta");
        assert_eq!((folder.confidence, folder.personal, folder.selected), (Confidence::High, kind, kind.is_none()), "{file}");
        pc.e.execute(&prog, &left, &ExecuteOptions { permanent: true, ..Default::default() }).unwrap();
        assert_eq!(pc.has(&format!(r"{DIR}\{file}")), kind.is_some(), "{file}");
    }
    // Un enlace tampoco lo puso Epic.
    let pc = plain();
    pc.fs.add_link_to(&format!(r"{DIR}\Data\extra"), r"E:\Mods", pc.now);
    let prog = pc.prog();
    let anchors = pc.e.prepare(&prog);
    assert_eq!(pc.quit().unwrap(), DONE);
    assert!(pc.e.scan(&prog, &anchors, ScanMode::AfterUninstall, &|_| {}).items.iter().any(|i| i.location() == DIR && i.personal == added && !i.selected));
}

#[test]
fn lo_que_epic_reparo_despues_sigue_siendo_suyo() {
    let pc = Pc::game();
    // «Verificar» vuelve a bajar los archivos y no toca la lista.
    for f in [r"Data\pak.bin", "NuclearThrone.exe", r"Data\dlc.bin"] {
        let size = pc.fs.stat(&format!(r"{DIR}\{f}")).unwrap().size;
        pc.fs.add_file(&format!(r"{DIR}\{f}"), size, SystemTime::now());
    }
    assert_eq!(pc.quit().unwrap(), DONE);
    assert!(!pc.has(&format!(r"{DIR}\Data\pak.bin")) && !pc.has(&format!(r"{DIR}\NuclearThrone.exe")) && pc.has(&format!(r"{DIR}\Saves\slot0.sav")));
}

#[test]
fn el_editor_que_vive_en_la_carpeta_del_juego_va_con_el() {
    let pc = Pc::new();
    let dir = "C:/Program Files/Epic Games/Fortnite";
    let note = |app: &str, title: &str, dir: &str, guid: &str, kinds: &str| (format!(r"{NOTES}\{guid}.item"), item(app, title, dir, guid, kinds, "Fortnite"));
    for (path, text) in [note("Fortnite", "Fortnite", dir, "AA", r#""games""#), note("Fortnite_Studio", "Editor de Fortnite", dir, "BB", r#""addons","addons/launchable""#), note("Aparte", "Aparte", "E:/Aparte", "CC", r#""addons","addons/launchable""#)] {
        pc.bytes(&path, text);
    }
    pc.bytes(&format!(r"{dir}\.egstore\AA.manifest"), list(&[("juego.pak", 70)], 1, 21)).bytes(&format!(r"{dir}\.egstore\BB.manifest"), list(&[("editor.pak", 30)], 1, 21));
    pc.file(&format!(r"{dir}\juego.pak"), 70).file(&format!(r"{dir}\editor.pak"), 30).file(r"E:\Aparte\nuclearthrone.exe", 5);
    // El que tiene su propia carpeta sí sale por su cuenta.
    assert_eq!(pc.e.programs().iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Aparte", "Fortnite"]);
    let game = pc.e.programs().remove(1);
    assert_eq!(pc.e.run_uninstaller(&game, true, false, &AtomicBool::new(false)).unwrap(), DONE);
    assert!(!pc.has(dir) && !pc.has(&format!(r"{NOTES}\BB.item")) && pc.has(&format!(r"{NOTES}\CC.item")) && pc.has(r"E:\Aparte\nuclearthrone.exe"));
}

#[test]
fn cada_version_del_motor_con_su_nombre() {
    let pc = Pc::new();
    for (v, title) in [("5.3", "Unreal Engine"), ("5.4", "Unreal Engine 5.4")] {
        let dir = format!("C:/Program Files/Epic Games/UE_{v}");
        let note = item(&format!("UE_{v}"), title, &dir, &v.replace('.', "-"), r#""engines""#, "").replace(r#""1.2""#, r#""5.3.2-29314046+++UE5+Release-5.3-Windows""#);
        pc.bytes(&format!(r"{NOTES}\{v}.item"), note).file(&format!(r"{dir}\.egstore\x"), 1);
        // Los del motor dicen ser de él y viven dentro.
        pc.bytes(&format!(r"{NOTES}\p{v}.item"), item("Plugin", "Plugin", &dir, "PP", r#""plugins/engine""#, &format!("UE_{v}")));
    }
    let all = pc.e.programs();
    assert_eq!(all.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Unreal Engine 5.3", "Unreal Engine 5.4"]);
    assert!(all.iter().all(|p| !crate::wait::is_game(p) && p.version.is_none() && p.epic.as_ref().unwrap().notes.len() == 2));
}

#[test]
fn con_epic_o_el_juego_abiertos_no_se_toca() {
    for exe in [r"C:\Program Files\Epic Games\Launcher\Portal\Binaries\Win64\EpicGamesLauncher.exe".to_string(), format!(r"{DIR}\NuclearThrone.exe")] {
        let pc = Pc::game();
        let open = Pc::with(pc.fs, pc.reg, Arc::new(NullSystem { running: vec![exe.clone(), r"C:\Program Files\Foo\foo.exe".into()], ..Default::default() }));
        let prog = open.prog();
        assert_eq!(open.e.blocking_processes(&prog, &open.e.prepare(&prog)).len(), 1, "{exe}");
        let before = open.fs.dir_size("D:\\");
        assert_eq!(open.quit().unwrap_err().to_string(), OPEN, "{exe}");
        assert_eq!(open.fs.dir_size("D:\\"), before);
    }
}

#[test]
fn si_algo_falla_epic_lo_sigue_viendo() {
    let pc = Pc::game();
    let stuck = format!(r"{DIR}\Data\pak.bin");
    pc.fs.locked.lock().unwrap().push(stuck.clone());
    assert!(pc.quit().is_err());
    assert!(pc.has(&stuck) && pc.has(&format!(r"{NOTES}\{GUID}.item")) && pc.has(&format!(r"{DIR}\.egstore\{GUID}.manifest")));
    // Se suelta y se vuelve a pedir: sigue donde iba.
    pc.fs.locked.lock().unwrap().clear();
    assert_eq!(pc.quit().unwrap(), DONE);
    assert!(!pc.has(&stuck) && pc.fs.list_dir(NOTES).is_empty());
    // Y si se dice que no, el juego sigue apuntado.
    let pc = Pc::game();
    let no = AtomicBool::new(true);
    assert_eq!(pc.e.run_uninstaller(&pc.prog(), true, false, &no).unwrap(), UninstallOutcome::Cancelled);
    assert!(!remove(&pc.e.p, &plan(&pc.e.p, pc.prog().epic.as_ref().unwrap(), DIR).unwrap(), &no).unwrap());
    assert!(pc.has(&stuck) && pc.fs.list_dir(NOTES).len() == 2);
}

#[test]
fn no_pasa_por_enlaces() {
    let pc = Pc::game();
    pc.fs.remove_dir_all(&format!(r"{DIR}\Data")).unwrap();
    pc.file(r"C:\Fotos\pak.bin", 7000);
    pc.fs.add_link_to(&format!(r"{DIR}\Data"), r"C:\Fotos", pc.now);
    pc.file(&format!(r"{DIR}\Data\pak.bin"), 7000).file(&format!(r"{DIR}\Data\mio.bin"), 5);
    let stays = pc.stays();
    assert_eq!(pc.quit().unwrap(), DONE);
    assert!(pc.has(&format!(r"{DIR}\Data\pak.bin")) && pc.has(r"C:\Fotos\pak.bin"));
    assert_eq!((stays, pc.fs.dir_size(DIR)), (45 + 64, stays), "lo que hay al otro lado no ocupa en su carpeta");
    // Tampoco si el enlace es la carpeta de las listas.
    let pc = Pc::game();
    pc.fs.remove_dir_all(&format!(r"{DIR}\.egstore")).unwrap();
    pc.fs.add_link(&format!(r"{DIR}\.egstore"), pc.now);
    pc.bytes(&format!(r"{DIR}\.egstore\{GUID}.manifest"), list(&[("nuclearthrone.exe", 900)], 1, 21));
    assert_eq!(pc.quit().unwrap(), UninstallOutcome::NoUninstaller);
}

#[test]
fn sin_una_lista_de_fiar_no_se_adivina() {
    let bad: [(&str, Vec<u8>); 5] = [
        ("cifrada", list(&[("nuclearthrone.exe", 900)], 3, 22)),
        ("rota", b"\x0C\xC0\xBE\x44 y nada".to_vec()),
        ("vacía", list(&[], 1, 21)),
        ("se sale", list(&[("nuclearthrone.exe", 900), (r"../../Windows/System32/drivers/etc/hosts", 1)], 1, 21)),
        ("otra unidad", list(&[("C:/Windows/notepad.exe", 1)], 0, 21)),
    ];
    for (why, data) in bad {
        let pc = Pc::game();
        pc.bytes(&format!(r"{DIR}\.egstore\{GUID}.manifest"), data);
        let before = pc.fs.dir_size("D:\\");
        assert_eq!(pc.quit().unwrap(), UninstallOutcome::NoUninstaller, "{why}");
        assert_eq!(pc.fs.dir_size("D:\\"), before, "{why}");
    }
    // Dos juegos que dicen vivir en la misma carpeta: no se sabe de quién es cada cosa.
    let pc = Pc::game();
    pc.bytes(&format!(r"{NOTES}\otro.item"), item("Otro", "Otro", "D:/Epic Games/NuclearThrone", "CC", r#""games""#, ""));
    for p in pc.e.programs() {
        assert_eq!(pc.e.run_uninstaller(&p, true, false, &AtomicBool::new(false)).unwrap(), UninstallOutcome::NoUninstaller);
    }
}

#[test]
fn un_apunte_no_abre_ninguna_puerta() {
    // Lo puede escribir cualquiera: que diga vivir en una carpeta de Windows o de otro no sirve de nada.
    for dir in [r"C:\Windows\System32", r"C:\Program Files", r"C:\Users\Ana\Documents", r"C:\Program Files\Foo"] {
        let pc = Pc::new();
        let key = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Foo";
        pc.reg.put(Hive::LocalMachine, key, RegValue::sz("DisplayName", "Foo")).put(Hive::LocalMachine, key, RegValue::sz("UninstallString", r"C:\Program Files\Foo\bin\unins000.exe")).put(Hive::LocalMachine, key, RegValue::sz("InstallLocation", r"C:\Program Files\Foo\bin"));
        pc.file(r"C:\Program Files\Foo\bin\unins000.exe", 3);
        pc.bytes(&format!(r"{NOTES}\{GUID}.item"), item("Turaco", "Nuclear Throne", &dir.replace('\\', "/"), GUID, r#""games""#, ""));
        pc.bytes(&format!(r"{dir}\.egstore\{GUID}.manifest"), list(&[("nuclearthrone.exe", 900)], 1, 21)).file(&format!(r"{dir}\nuclearthrone.exe"), 900);
        assert_eq!(pc.quit().unwrap(), UninstallOutcome::NoUninstaller, "{dir}");
        assert!(pc.has(&format!(r"{dir}\nuclearthrone.exe")), "{dir}");
    }
}

#[test]
fn un_juego_en_la_raiz_de_un_disco() {
    let pc = Pc::new();
    pc.bytes(&format!(r"{NOTES}\A.item"), item("Turaco", "Nuclear Throne", "E:/Turaco", "AA", r#""games""#, ""));
    pc.bytes(r"E:\Turaco\.egstore\AA.manifest", list(&[("nuclearthrone.exe", 900)], 1, 21)).file(r"E:\Turaco\nuclearthrone.exe", 900);
    // Se llame como se llame su carpeta, es la suya: lo dice el lanzador y tiene su lista.
    let report = pc.e.scan(&pc.prog(), &pc.e.prepare(&pc.prog()), ScanMode::Forced, &|_| {});
    assert!(report.items.iter().any(|i| i.location() == r"E:\Turaco" && i.confidence == Confidence::High && i.selected), "{:?}", report.items);
    assert_eq!(pc.quit().unwrap(), DONE);
    assert!(!pc.has(r"E:\Turaco"));
}

#[test]
fn quitarlo_sin_su_lista_se_puede_deshacer() {
    let pc = Pc::game();
    let prog = pc.prog();
    pc.fs.remove_dir_all(&format!(r"{DIR}\Saves")).unwrap();
    let report = pc.e.scan(&prog, &pc.e.prepare(&prog), ScanMode::Forced, &|_| {});
    let picked: Vec<String> = report.items.iter().filter(|i| i.selected).map(Leftover::location).collect();
    for want in [DIR.to_string(), format!(r"{NOTES}\{GUID}.item"), format!(r"{NOTES}\{DLC}.item")] {
        assert!(picked.contains(&want), "{want}: {picked:?}");
    }
    let record = pc.e.execute(&prog, &report, &ExecuteOptions { forced: true, ..Default::default() }).unwrap();
    assert!(!pc.has(DIR) && pc.e.programs().is_empty());
    assert_eq!(pc.e.restore(&record.id).unwrap().failed.len(), 0);
    assert_eq!(pc.prog().name, "Nuclear Throne");
}

/// Con partidas dentro, la carpeta no se marca. Si se fuera solo el apunte, el juego dejaría de salir en la
/// lista con todo dentro.
#[test]
fn si_su_carpeta_se_queda_su_apunte_tambien() {
    let pc = Pc::game();
    let prog = pc.prog();
    let report = pc.e.scan(&prog, &pc.e.prepare(&prog), ScanMode::Forced, &|_| {});
    let dir = report.items.iter().find(|i| i.location() == DIR).unwrap();
    assert!(dir.confidence == Confidence::High && dir.personal.is_some() && !dir.selected);
    assert_eq!(report.items.iter().filter(|i| i.is_note()).map(|i| i.selected).collect::<Vec<_>>(), [false, false]);
    pc.e.execute(&prog, &report, &ExecuteOptions { forced: true, ..Default::default() }).unwrap();
    assert!(pc.has(DIR) && pc.prog().name == "Nuclear Throne");
}

#[test]
fn su_acceso_directo_es_suyo() {
    let pc = Pc::game();
    let url = |app: &str| format!("[InternetShortcut]\r\nURL=com.epicgames.launcher://apps/742f%3A3524%3A{app}?action=launch&silent=true\r\nIconFile={DIR}\\nuclearthrone.exe\r\n");
    pc.bytes(r"C:\Users\Ana\Desktop\Nuclear Throne.url", url("Turaco")).bytes(r"C:\Users\Ana\Desktop\Otro juego.url", url("Otro").replace("NuclearThrone", "Otro"));
    let prog = pc.prog();
    let report = pc.e.scan(&prog, &pc.e.prepare(&prog), ScanMode::Forced, &|_| {});
    let links: Vec<String> = report.items.iter().filter(|i| i.kind == LeftoverKind::Shortcut).map(Leftover::location).collect();
    assert_eq!(links, [r"C:\Users\Ana\Desktop\Nuclear Throne.url"]);
    assert_eq!(pc.e.program_for_path(&pc.e.programs(), r"C:\Users\Ana\Desktop\Nuclear Throne.url"), Some(0));
}

#[test]
fn el_lanzador_no_se_lleva_los_juegos() {
    // Los juegos van dentro de la carpeta del lanzador, si nadie dice otra cosa.
    let pc = Pc::new();
    let (key, home) = (r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\{0716D12C-C7A6-4C1B-A5BB-E23B7160250D}", r"C:\Program Files\Epic Games");
    for (name, data) in [("DisplayName", "Epic Games Launcher"), ("Publisher", "Epic Games, Inc."), ("InstallLocation", r"C:\Program Files\Epic Games\"), ("UninstallString", "MsiExec.exe /X{0716D12C-C7A6-4C1B-A5BB-E23B7160250D}")] {
        pc.reg.put(Hive::LocalMachine, key, RegValue::sz(name, data));
    }
    pc.file(&format!(r"{home}\Launcher\Portal\Binaries\Win64\EpicGamesLauncher.exe"), 100);
    pc.bytes(&format!(r"{NOTES}\{GUID}.item"), item("Turaco", "Nuclear Throne", "C:/Program Files/Epic Games/NuclearThrone", GUID, r#""games""#, ""));
    pc.file(&format!(r"{home}\NuclearThrone\nuclearthrone.exe"), 900).file(&format!(r"{home}\NuclearThrone\.egstore\x"), 1);
    let all = pc.e.programs();
    let launcher = all.iter().find(|p| p.name.starts_with("Epic")).unwrap();
    assert_eq!(pc.e.size(launcher, &all), Some(100));
    let anchors = pc.e.prepare(launcher);
    assert_eq!(anchors.guests.iter().map(|g| g.1.as_str()).collect::<Vec<_>>(), ["Nuclear Throne"]);
    let report = pc.e.scan(launcher, &anchors, ScanMode::Forced, &|_| {});
    assert!(!report.items.iter().any(|i| winpath::is_within(&format!(r"{home}\NuclearThrone"), &i.location())), "{:?}", report.items);
    // Y el juego se puede quitar sin que se note en el lanzador.
    pc.bytes(&format!(r"{home}\NuclearThrone\.egstore\{GUID}.manifest"), list(&[("nuclearthrone.exe", 900)], 1, 21));
    assert_eq!(pc.quit().unwrap(), DONE);
    assert!(!pc.has(&format!(r"{home}\NuclearThrone")) && pc.has(&format!(r"{home}\Launcher\Portal\Binaries\Win64\EpicGamesLauncher.exe")));
}

#[test]
fn se_entiende_la_lista_de_cada_version() {
    let files = [("a.exe", 900u64), ("Data/ñandú/日本.pak", 5_000_000), ("vacio.txt", 0)];
    for (how, version) in [(0, 17), (1, 18), (1, 21), (0, 22), (1, 24)] {
        let got = listed(&list(&files, how, version)).unwrap_or_else(|| panic!("versión {version}"));
        assert_eq!(got.len(), 3);
        assert_eq!((got["a.exe"], got[r"data\ñandú\日本.pak"], got["vacio.txt"]), (Some(900), Some(5_000_000), Some(0)), "versión {version}");
    }
    let old = r#"{"ManifestFileVersion":"013000000000","FileManifestList":[{"Filename":"Bin/a.exe","FileHash":"1","FileChunkParts":[]},{"Filename":"b.pak"}]}"#;
    assert_eq!(listed(old.as_bytes()).unwrap().into_iter().collect::<std::collections::BTreeMap<_, _>>(), [("b.pak".to_string(), None), (r"bin\a.exe".to_string(), None)].into());
    // Cortada por donde sea, no se lee a medias ni revienta.
    let whole = list(&files, 0, 21);
    let names = 41 + 4 + 5 + 5 + 11 + 8 + 22 + 4 + 4 + 5 + 2 * 57 + 4 + 5 + 10 + 4 + 2 * 19;
    for cut in 0..names {
        assert!(listed(&whole[..cut]).is_none(), "{cut}");
    }
    for bad in [&b""[..], b"{}", br#"{"FileManifestList":[]}"#, br#"{"FileManifestList":[{"Filename":"../x"}]}"#, br#"{"FileManifestList":[{"Nombre":"x"}]}"#] {
        assert_eq!(listed(bad), None);
    }
}

#[test]
fn rutas_que_no_son_de_dentro() {
    assert_eq!(relative("Engine/Binaries/Win64/UE4.dll").as_deref(), Some(r"engine\binaries\win64\ue4.dll"));
    for bad in ["", "/", "/a", "a/", "a//b", ".", "..", "a/../b", "../a", "./a", r"C:\a", "C:a", r"\\server\x", "a.txt:oculto", "a.", "a ", "a/ /b", "a\0b", "a?b", "a*"] {
        assert_eq!(relative(bad), None, "{bad:?}");
    }
}
