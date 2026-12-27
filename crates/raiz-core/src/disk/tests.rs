use std::sync::Arc;
use std::time::SystemTime;

use super::*;
use crate::engine::Engine;
use crate::mem::{MemFs, MemRegistry, NullSystem};
use crate::model::*;
use crate::platform::{KnownDirs, RegValue, Registry};
use crate::text::{Lang, layer_label};

pub(super) const GB: u64 = 1 << 30;

pub(super) struct Pc {
    pub(super) fs: Arc<MemFs>,
    reg: Arc<MemRegistry>,
    pub(super) drives: Vec<Drive>,
    points: Option<u64>,
    /// Lo que dice Windows al acabar de medir.
    now: Option<DiskSpace>,
}

impl Pc {
    pub(super) fn new() -> Self {
        let drive = |root: &str, total, free| Drive { root: root.into(), label: String::new(), total: total * GB, free: free * GB };
        Self { fs: Arc::default(), reg: Arc::new(MemRegistry::new()), drives: vec![drive(r"C:\", 500, 100), drive(r"D:\", 1000, 900)], points: None, now: None }
    }

    pub(super) fn put(&self, path: &str, gb: u64) -> &Self {
        self.fs.add_file(path, gb * GB, SystemTime::now());
        self
    }

    pub(super) fn program(&self, name: &str, dir: &str, uninstall: &str) -> &Self {
        for (value, data) in [("DisplayName", name), ("InstallLocation", dir), ("UninstallString", uninstall)] {
            self.reg.set_value(Hive::LocalMachine, &format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\{name}"), &RegValue::sz(value, data)).unwrap();
        }
        self
    }

    pub(super) fn points(&mut self, points: Option<u64>) -> &mut Self {
        self.points = points;
        self
    }

    pub(super) fn engine(&self) -> Engine {
        self.engine_of("")
    }

    /// Con la cuenta de ese identificador.
    fn engine_of(&self, sid: &str) -> Engine {
        let dirs = KnownDirs::standard("Ana");
        let sid = Mutex::new(Some(sid.to_string()).filter(|s| !s.is_empty()));
        let sys = NullSystem { drives: self.drives.clone(), points: self.points, disk: Mutex::new(self.now), sid, ..Default::default() };
        Engine::new(Platform { reg: self.reg.clone(), fs: self.fs.clone(), sys: Arc::new(sys), env: Arc::new(dirs.env_map()), dirs, demo: false })
    }

    pub(super) fn ground(&self, drive: usize) -> Ground {
        let e = self.engine();
        e.ground(&self.drives[drive], &e.programs(), &AtomicBool::new(false), &|now| check(&now)).unwrap()
    }
}

/// Las cifras cuadran siempre, también a medias: lo que se enseña es lo que dice Windows.
fn check(g: &Ground) {
    let seen: u64 = g.strata.iter().map(|s| s.bytes).sum();
    assert_eq!(seen + g.pending, g.drive.total - g.drive.free, "{g:?}");
    fn below(bytes: u64, list: &[Stone]) {
        assert!(list.iter().map(|s| s.bytes).sum::<u64>() <= bytes, "{list:?}");
        assert!(list.is_sorted_by(|a, b| a.bytes >= b.bytes), "{list:?}");
        list.iter().for_each(|s| below(s.bytes, &s.inside));
    }
    g.strata.iter().for_each(|s| below(s.bytes, &s.stones));
}

/// Lo que hay en una capa, en gigas: `[("Discord", 2)]`.
fn layer(g: &Ground, layer: Layer) -> Vec<(&str, u64)> {
    g.strata.iter().filter(|s| s.layer == layer).flat_map(|s| &s.stones).map(|s| (s.name.as_str(), s.bytes / GB)).collect()
}

fn stone<'a>(list: &'a [Stone], name: &str) -> &'a Stone {
    list.iter().find(|s| s.name == name).unwrap_or_else(|| panic!("no está {name}: {list:?}"))
}

/// Un equipo con un poco de todo.
pub(super) fn pc() -> Pc {
    let pc = Pc::new();
    let home = r"C:\Users\Ana";
    pc.put(r"C:\Windows\System32\ntoskrnl.exe", 30).put(r"C:\Windows\Temp\cab_1.tmp", 1).put(r"C:\Windows\SoftwareDistribution\Download\x\y.cab", 3).put(r"C:\Windows\Installer\1a.msp", 2);
    pc.put(r"C:\hiberfil.sys", 12).put(r"C:\pagefile.sys", 8).put(r"C:\swapfile.sys", 1);
    pc.put(r"C:\Windows.old\Windows\System32\a.dll", 9).put(r"C:\Windows.old\Windows\WinSxS\a.dll", 9);
    pc.put(&format!(r"{home}\Documents\Tesis\datos.csv"), 5).put(&format!(r"{home}\Downloads\peli.mkv"), 20).put(&format!(r"{home}\OneDrive - Casa\Fotos\a.raw"), 4);
    pc.put(&format!(r"{home}\código\viejo\x.iso"), 2).put(&format!(r"{home}\.ollama\models\blobs\sha256"), 7).put(&format!(r"{home}\NTUSER.DAT"), 1);
    pc.put(r"C:\Users\Luis\Videos\boda.mp4", 15).put(r"C:\Users\Default\NTUSER.DAT", 1).put(r"C:\Users\Public\Videos\demo.mp4", 1);
    pc.program("Discord", &format!(r"{home}\AppData\Local\Discord"), &format!(r"{home}\AppData\Local\Discord\Update.exe --uninstall"));
    pc.put(&format!(r"{home}\AppData\Local\Discord\Discord.exe"), 1).put(&format!(r"{home}\AppData\Roaming\Discord\Cache\f_1"), 2);
    pc.put(&format!(r"{home}\AppData\Local\Temp\instalador.tmp"), 3).put(&format!(r"{home}\AppData\Local\Programs\Suelto\suelto.exe"), 1);
    pc.put(&format!(r"{home}\AppData\Local\Packages\Microsoft.WindowsStore_8wekyb3d8bbwe\LocalCache\x"), 1);
    pc.program("Steam", r"C:\Program Files (x86)\Steam", r"C:\Program Files (x86)\Steam\uninstall.exe").put(r"C:\Program Files (x86)\Steam\steam.exe", 1);
    pc.put(r"C:\Program Files (x86)\Steam\steamapps\workshop\content\730\a.vpk", 6);
    pc.program("Counter-Strike 2", r"C:\Program Files (x86)\Steam\steamapps\common\Counter-Strike Global Offensive", "\"C:\\Program Files (x86)\\Steam\\steam.exe\" steam://uninstall/730");
    pc.put(r"C:\Program Files (x86)\Steam\steamapps\common\Counter-Strike Global Offensive\game\pak01.vpk", 60);
    pc.put(r"C:\Program Files\Common Files\Adobe\x.dll", 1).put(r"C:\Program Files\WindowsApps\Microsoft.VCLibs_x64\y.dll", 1);
    pc.put(r"C:\ProgramData\Raiz\quarantine\1\0\resto", 4).put(r"C:\ProgramData\NVIDIA\x.bin", 2);
    pc.put(r"C:\$Recycle.Bin\S-1-5-21-1\$R1.zip", 10).put(r"C:\máquinas\ubuntu.vhdx", 25).put(r"C:\juego.iso", 6).put(r"C:\System Volume Information\{1}", 9);
    pc.put(r"D:\Fotos\2024\a.raw", 40).put(r"D:\$RECYCLE.BIN\x", 2).put(r"D:\$Raiz\1\0\juego", 30);
    pc
}

#[test]
fn cada_cosa_en_su_capa() {
    let pc = pc();
    let g = pc.ground(0);
    check(&g);
    assert_eq!((g.pending, g.unseen), (0, 0));
    assert_eq!(g.strata.iter().map(|s| s.layer).collect::<Vec<_>>(), Layer::ALL);
    assert_eq!(layer(&g, Layer::Yours), [("Downloads", 20), ("Documents", 5), ("OneDrive - Casa", 4), ("código", 2), ("NTUSER.DAT", 1), ("Public", 1)]);
    assert_eq!(layer(&g, Layer::Programs), [("Steam", 7), ("Common Files", 2), ("Discord", 1), ("Suelto", 1)]);
    assert_eq!(layer(&g, Layer::Games), [("Counter-Strike 2", 60)]);
    assert_eq!(layer(&g, Layer::Data), [(".ollama", 7), ("Discord", 2), ("NVIDIA", 2), ("WindowsStore", 1)]);
    assert_eq!(layer(&g, Layer::Trash), [("$Recycle.Bin", 10), ("Temp", 4)]);
    assert_eq!(layer(&g, Layer::Kept), [("quarantine", 4)]);
    assert_eq!(layer(&g, Layer::Other), [("máquinas", 25), ("Luis", 15), ("juego.iso", 6)]);
    // Lo que queda hasta los 400 ocupados: el propio Windows, los puntos de restauración y su otra copia de «a.dll».
    assert_eq!(layer(&g, Layer::Windows), [("Windows", 185), ("hiberfil.sys", 12), ("Windows.old", 9), ("pagefile.sys", 9), ("Download", 3), ("Installer", 2)]);

    let other = pc.ground(1);
    check(&other);
    assert_eq!((layer(&other, Layer::Other), layer(&other, Layer::Trash), layer(&other, Layer::Kept)), (vec![("Fotos", 40)], vec![("$RECYCLE.BIN", 2)], vec![("$Raiz", 30)]));
    assert_eq!(layer(&other, Layer::Windows), [("", 28)], "no es la carpeta de Windows");
}

/// Al excavar se ve lo que tiene cada cosa, sin lo que es de otro.
#[test]
fn lo_de_dentro() {
    let pc = pc();
    pc.put(r"C:\ProgramData\Discord\registro.bin", 3).put(r"C:\Users\Ana\.discord\x", 1).put(r"C:\Users\Ana\Documents\Tesis\fotos\1.tif", 2);
    let g = pc.ground(0);
    check(&g);
    let all = |layer: Layer| &g.strata.iter().find(|s| s.layer == layer).unwrap().stones;
    let steam = stone(all(Layer::Programs), "Steam");
    assert_eq!((steam.what.clone(), steam.path.as_str()), (What::Program("reg:HKLM64:Steam".into()), r"C:\Program Files (x86)\Steam"));
    let brief = |s: &Stone| s.inside.iter().map(|x| (x.name.clone(), x.bytes / GB, x.what.clone())).collect::<Vec<_>>();
    assert_eq!(brief(steam), [("steamapps".into(), 6, What::Folder), ("steam.exe".into(), 1, What::File)], "el juego va por su cuenta");
    let mods = &steam.inside[0].inside[0].inside[0].inside[0].inside[0];
    assert_eq!((mods.path.as_str(), mods.what.clone(), mods.bytes), (r"C:\Program Files (x86)\Steam\steamapps\workshop\content\730\a.vpk", What::File, 6 * GB));

    // Un programa con varias carpetas es una sola cosa, y dentro se ve cada una.
    let discord = stone(all(Layer::Data), "Discord");
    assert_eq!((discord.bytes, discord.path.as_str()), (6 * GB, ""));
    assert_eq!(discord.inside.iter().map(|s| (s.path.as_str(), s.inside[0].name.as_str())).collect::<Vec<_>>(), [(r"C:\ProgramData\Discord", "registro.bin"), (r"C:\Users\Ana\AppData\Roaming\Discord", "Cache"), (r"C:\Users\Ana\.discord", "x")]);
    assert_eq!(stone(all(Layer::Yours), "Documents").what, What::Place(Place::Documents));
    assert_eq!(brief(&stone(all(Layer::Yours), "Documents").inside[0]), [("datos.csv".into(), 5, What::File), ("fotos".into(), 2, What::Folder)]);
    assert_eq!(stone(all(Layer::Yours), "OneDrive - Casa").what, What::Place(Place::OneDrive));
    let part = |name: &str| stone(all(Layer::Windows), name).what.clone();
    assert_eq!((part("Windows"), part("hiberfil.sys"), part("Windows.old")), (What::Windows(Part::System), What::Windows(Part::Hibernation), What::Windows(Part::OldWindows)));
}

/// Los juegos de otros discos, los de Xbox y lo que guarda cada app de la Store.
#[test]
fn los_juegos_de_cada_tienda() {
    let pc = pc();
    pc.reg.set_value(Hive::CurrentUser, r"Software\Valve\Steam", &RegValue::sz("SteamPath", "c:/program files (x86)/steam")).unwrap();
    pc.fs.add_file_bytes(r"C:\Program Files (x86)\Steam\steamapps\libraryfolders.vdf", br#""libraryfolders" { "0" { "path" "C:\\Program Files (x86)\\Steam" } "1" { "path" "D:\\SteamLibrary" } }"#.to_vec(), SystemTime::now());
    pc.put(r"D:\SteamLibrary\steamapps\common\Suelto\x.pak", 5).put(r"D:\SteamLibrary\steamapps\shadercache\1\x", 2);
    pc.put(r"D:\XboxGames\Halo Infinite\Content\x.pak", 49).put(r"D:\XboxGames\Halo Infinite\x.xvc", 1).put(r"D:\XboxGames\Sin dueño\Content\x.pak", 3).put(r"C:\Users\Ana\AppData\Local\Packages\Halo_8wekyb3d8bbwe\SystemAppData\wgs\1", 1);
    let e = pc.engine();
    let mut all = e.programs();
    let store = StoreInfo { full_name: "Halo_1_x64__8wekyb3d8bbwe".into(), family_name: "Halo_8wekyb3d8bbwe".into() };
    all.push(Program { id: "store:Halo".into(), name: "Halo".into(), source: ProgramSource::Store, store: Some(store), install_location: Some(r"D:\XboxGames\Halo Infinite\Content".into()), ..Default::default() });
    let ground = |i: usize| e.ground(&pc.drives[i], &all, &AtomicBool::new(false), &|_| {}).unwrap();
    assert_eq!(layer(&ground(1), Layer::Games), [("Halo", 50), ("Suelto", 5), ("Sin dueño", 3), ("SteamLibrary", 2)]);
    let c = ground(0);
    assert!(layer(&c, Layer::Data).contains(&("Halo", 1)));
    // Lo demás de la carpeta de Steam es de Steam, aunque también sea una biblioteca.
    assert_eq!((layer(&c, Layer::Programs)[0], layer(&c, Layer::Games)), (("Steam", 7), vec![("Counter-Strike 2", 60)]));
}

/// Lo que no se deja leer no se pierde: cuenta en lo que queda, y se dice. Por los enlaces no se pasa.
#[test]
fn lo_que_no_se_deja_leer() {
    let pc = pc();
    pc.fs.add_link(r"C:\Users\Ana\Mi música", SystemTime::now());
    *pc.fs.unknown.lock().unwrap() = vec![r"C:\máquinas".into(), r"C:\Users\Luis".into(), r"C:\Users\Ana\Mi música".into()];
    let g = pc.ground(0);
    check(&g);
    assert_eq!((g.unseen, layer(&g, Layer::Other), layer(&g, Layer::Windows)[0]), (2, vec![("juego.iso", 6)], ("Windows", 225)));
}

/// Lo pequeño no se enseña, pero se suma.
#[test]
fn lo_pequeno_tambien_suma() {
    let pc = pc();
    let before = pc.ground(0).strata[0].bytes;
    for file in [r"C:\Users\Ana\nota.txt", r"C:\Users\Ana\Documents\carta.docx", r"C:\Users\Ana\Documents\Recetas\pan.txt", r"C:\Users\Ana\Música\1.mp3"] {
        pc.fs.add_file(file, 10 << 20, SystemTime::now());
    }
    let g = pc.ground(0);
    check(&g);
    assert_eq!(g.strata[0].bytes, before + (40 << 20));
    assert_eq!(g.strata[0].stones.len(), 6);
    let docs = stone(&g.strata[0].stones, "Documents");
    assert_eq!((docs.bytes, docs.inside.len()), (5 * GB + (20 << 20), 1));
}

/// Un archivo con varios nombres ocupa una vez, y siempre en la misma carpeta: se mire antes la que se mire.
#[test]
fn los_que_tienen_varios_nombres() {
    const MB: u64 = 1 << 20;
    let pc = Pc::new();
    pc.program("Git", r"C:\Program Files\Git", "");
    let (store, git) = (r"C:\Users\Ana\AppData\Local\pnpm\store\a", r"C:\Program Files\Git\bin\git.exe");
    pc.put(store, 6).put(r"C:\Proyectos\web\solo", 2).put(r"D:\copia.iso", 5).put(r"D:\zeta.iso", 3).put(r"D:\Fotos\otra", 1);
    // Los de Git, de los que no se enseñan sueltos. Lo minúsculo no se mira.
    pc.fs.add_file(git, 30 * MB, SystemTime::now()).add_file(r"C:\Program Files\Git\bin\sh.exe", 40 * MB, SystemTime::now()).add_file(r"C:\Program Files\Git\LICENSE", 1000, SystemTime::now());
    let name = |from: &str, to: &str| {
        pc.fs.create_dir_all(&winpath::parent(to).unwrap()).unwrap();
        pc.fs.link_file(from, to).unwrap();
    };
    for i in 0..10 {
        name(git, &format!(r"C:\Program Files\Git\libexec\{i}\git.exe"));
    }
    name(r"C:\Program Files\Git\LICENSE", r"C:\Program Files\Git\bin\LICENSE");
    for to in [r"C:\Proyectos\web\a", r"C:\Proyectos\web\a2", r"C:\Proyectos\otro\web\a"] {
        name(store, to);
    }
    name(r"D:\copia.iso", r"D:\Fotos\copia.iso");
    name(r"D:\zeta.iso", r"D:\Fotos\zeta.iso");
    name(r"D:\Fotos\otra", r"D:\Fotos\otra vez");
    for _ in 0..20 {
        let c = pc.ground(0);
        assert_eq!((layer(&c, Layer::Other), layer(&c, Layer::Data)), (vec![("Proyectos", 8)], vec![]));
        let work = &c.strata.iter().find(|s| s.layer == Layer::Other).unwrap().stones[0];
        let inside: Vec<(&str, Vec<&str>)> = work.inside.iter().map(|s| (s.name.as_str(), s.inside.iter().map(|x| x.name.as_str()).collect())).collect();
        assert_eq!(inside, [("otro", vec!["web"]), ("web", vec!["solo"])]);
        let git = c.strata.iter().find(|s| s.layer == Layer::Programs).unwrap();
        assert_eq!((git.bytes, git.stones[0].bytes), (70 * MB + 2000, 70 * MB + 2000));
        let d = pc.ground(1);
        assert_eq!(layer(&d, Layer::Other), [("copia.iso", 5), ("Fotos", 4)]);
        let other = d.strata.iter().find(|s| s.layer == Layer::Other).unwrap();
        assert_eq!((other.bytes, other.stones[1].inside.iter().map(|s| s.name.as_str()).collect::<Vec<_>>()), (9 * GB, vec!["zeta.iso", "otra"]));
    }
    assert_eq!(pc.fs.dir_size(r"C:\Program Files\Git"), 70 * MB + 2000);
    // Una copia sí ocupa otra vez.
    pc.fs.copy_file(r"D:\copia.iso", r"D:\Fotos\de verdad.iso").unwrap();
    assert_eq!(layer(&pc.ground(1), Layer::Other), [("Fotos", 9), ("copia.iso", 5)]);
}

/// Si se cambia de página se deja a medias.
#[test]
fn se_puede_dejar() {
    let pc = Pc::new();
    for i in 0..20_000 {
        pc.fs.add_file(&format!(r"C:\muchas\{}\{i}\x", i % 100), 1 << 20, SystemTime::now());
    }
    let (e, stop) = (pc.engine(), AtomicBool::new(false));
    assert!(e.ground(&pc.drives[0], &[], &stop, &|now| {
        check(&now);
        assert!(now.pending > 0 && now.strata.iter().all(|s| s.layer != Layer::Windows));
        stop.store(true, Ordering::Relaxed);
    }).is_none());
    // Sin dejarla, llega todo: son muchos los que miden, y ninguna carpeta se cuenta dos veces.
    let g = pc.ground(0);
    check(&g);
    assert_eq!((layer(&g, Layer::Other), g.strata[0].stones[0].inside.len()), (vec![("muchas", 19)], 100));
}

/// Mientras se mide el equipo sigue trabajando: mandan las cifras del final. De los puntos de restauración
/// se cree a Windows, sin pasar de lo que queda.
#[test]
fn lo_que_dice_windows_al_acabar() {
    for (points, want) in [(20, vec![("Windows", 175), ("", 20)]), (999, vec![("", 195)])] {
        let pc = Pc { now: Some(DiskSpace { total: 500 * GB, free: 90 * GB }), points: Some(points * GB), ..pc() };
        let g = pc.ground(0);
        check(&g);
        assert_eq!((g.drive.free, &layer(&g, Layer::Windows)[..want.len()]), (90 * GB, &want[..]));
    }
}

/// En un disco sin Windows, la última capa es lo que gasta él mismo, y así se llama. Se sabe desde el principio.
#[test]
fn el_disco_sin_windows_no_lo_nombra() {
    let mut pc = pc();
    for points in [None, Some(999 * GB)] {
        pc.points = points;
        for (i, windows, name) in [(0, true, "Windows"), (1, false, "El propio disco")] {
            let e = pc.engine();
            let half = |g: Ground| assert_eq!(g.windows, windows);
            let g = e.ground(&pc.drives[i], &e.programs(), &AtomicBool::new(false), &half).unwrap();
            assert_eq!((g.windows, layer_label(Lang::Es, &g, Layer::Windows)), (windows, name));
            assert_eq!(layer_label(Lang::Es, &g, Layer::Other), "Otras carpetas");
        }
    }
}

/// Un disco del que se ha borrado mientras se medía: las cuentas no pueden dar menos que cero.
#[test]
fn si_mide_mas_de_lo_ocupado() {
    let mut pc = Pc::new();
    pc.drives[1].free = 999 * GB;
    pc.put(r"D:\a\x", 3);
    let g = pc.engine().ground(&pc.drives[1], &[], &AtomicBool::new(false), &|_| {}).unwrap();
    assert_eq!((g.pending, g.strata.len(), layer(&g, Layer::Other)), (0, 1, vec![("a", 3)]));
}

/// Los sitios de Windows que se miran por su nombre pueden ser una unión a otro disco: ahí no se entra.
#[test]
fn una_union_de_windows_no_se_mide() {
    for link in [r"C:\Windows\Installer", r"C:\Windows\SoftwareDistribution"] {
        let pc = pc();
        pc.fs.add_link(link, SystemTime::now());
        let g = pc.ground(0);
        let windows: Vec<&str> = layer(&g, Layer::Windows).iter().map(|s| s.0).collect();
        assert_eq!(windows.contains(&"Installer"), !link.ends_with("Installer"), "{windows:?}");
        assert_eq!(windows.contains(&"Download"), !link.ends_with("SoftwareDistribution"), "{windows:?}");
    }
}

/// Las apps de la Store que viven en otro disco: ellas son piezas de Windows y lo que guardan, de cada una.
#[test]
fn las_apps_de_la_store_en_otro_disco() {
    let pc = pc();
    pc.put(r"D:\WindowsApps\Juego_1_x64__abc\j.pak", 8).put(r"D:\WpSystem\S-1-5-21-1\AppData\Local\Packages\Estudio.Juego_abc\LocalState\x", 3).put(r"D:\WpSystem\S-1-5-21-2\AppData\Local\Packages\Otro_abc\x", 2);
    let e = pc.engine_of("S-1-5-21-1");
    let g = e.ground(&pc.drives[1], &[], &AtomicBool::new(false), &|_| {}).unwrap();
    assert_eq!(layer(&g, Layer::Data), [("Juego", 3)]);
    assert_eq!(g.strata.iter().find(|s| s.layer == Layer::Data).unwrap().stones[0].what, What::Package);
    // Lo de la otra cuenta va con las apps, sin salir como una carpeta suelta.
    assert_eq!((layer(&g, Layer::Programs), layer(&g, Layer::Other)), (vec![("WindowsApps", 10)], vec![("Fotos", 40)]));
    // Si está en la lista, lo que guarda es suyo: se llega por los enlaces de su carpeta de C:.
    pc.fs.add_link_to(r"C:\Users\Ana\AppData\Local\Packages\Estudio.Juego_abc\LocalState", r"D:\WpSystem\S-1-5-21-1\AppData\Local\Packages\Estudio.Juego_abc\LocalState", SystemTime::now());
    let store = StoreInfo { full_name: "Estudio.Juego_1_x64__abc".into(), family_name: "Estudio.Juego_abc".into() };
    let listed = Program { id: "store:j".into(), name: "El juego".into(), source: ProgramSource::Store, store: Some(store), install_location: Some(r"D:\WindowsApps\Juego_1_x64__abc".into()), ..Default::default() };
    let g = e.ground(&pc.drives[1], &[listed], &AtomicBool::new(false), &|_| {}).unwrap();
    assert_eq!((layer(&g, Layer::Data), layer(&g, Layer::Programs)), (vec![("El juego", 3)], vec![("El juego", 8), ("WindowsApps", 2)]));
    assert_eq!(g.strata.iter().find(|s| s.layer == Layer::Data).unwrap().stones[0].what, What::Program("store:j".into()));
}
