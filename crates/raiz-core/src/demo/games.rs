//! Demo: la segunda biblioteca de Steam, el lanzador de Epic con sus juegos y lo que quedó de otros.

use super::*;

const LIB: &str = r"D:\SteamLibrary";
const EPIC_GUIDS: [&str; 2] = ["7C1E5A0B4F2D4A8E9B3C6D1F0A2E4B7C", "2A9F4D6B8C1E4F3A95D07B2C4E6A8F10"];
/// (número, nombre y carpeta, ejecutable, lo que ocupa, días desde la última partida).
pub(super) const STEAM_GAMES: [(u32, &str, &str, u64, u64); 2] = [(2_210_480, "Vastlands of Oru", "Vastlands.exe", 94 * GB + 300 * MB, 215), (1_875_630, "Cumbres de Ferralón", "Ferralon.exe", 58 * GB + 100 * MB, 1)];

fn ago(days: u64) -> SystemTime {
    SystemTime::now() - Duration::from_secs(days * 86_400)
}

/// Lo que Steam apunta de un juego. Devuelve la ruta del apunte.
pub(super) fn manifest(c: &Ctx, lib: &str, id: u32, folder: &str, days: u64) -> String {
    let played = chrono::DateTime::<Utc>::from(ago(days)).timestamp();
    let path = format!(r"{lib}\steamapps\appmanifest_{id}.acf");
    c.text(&path, &format!(r#""AppState" {{ "appid" "{id}" "name" "{folder}" "installdir" "{folder}" "StateFlags" "4" "LastPlayed" "{played}" }}"#), ago(300));
    path
}

fn steam(c: &Ctx, out: &mut Vec<Official>) {
    let home = format!(r"{}\Steam", c.d.program_files_x86);
    let vdf = format!(r#""libraryfolders" {{ "0" {{ "path" "{}" }} "1" {{ "path" "{}" }} }}"#, home.replace('\\', r"\\"), LIB.replace('\\', r"\\"));
    c.text(&format!(r"{home}\steamapps\libraryfolders.vdf"), &vdf, ago(300));
    for (i, (id, name, exe, size, days)) in STEAM_GAMES.into_iter().enumerate() {
        let t = at(2025, 3 + i as u32 * 4, 9, 20, 12, 0);
        let dir = format!(r"{LIB}\steamapps\common\{name}");
        c.bulk(&dir, &[(exe, 1), (r"Data\mundo.pak", 700), (r"Data\sonido.pak", 90), (r"Data\video.pak", 160)], size, t);
        let note = manifest(c, LIB, id, name, days);
        let un = c.uninstall(&Entry {
            branch: Branch::Hklm64,
            key: &format!("Steam App {id}"),
            name,
            publisher: if i == 0 { "Tallgrass Interactive" } else { "Ferro Loco" },
            version: "",
            location: &dir,
            uninstall: &format!(r#""{home}\steam.exe" steam://uninstall/{id}"#),
            icon: &format!(r"{dir}\{exe}"),
            when: t,
            size_kb: 0,
            msi: false,
        });
        let mut o = off(name, &[], &[&dir, &note], vec![un]);
        o.markers.push(format!("steam://uninstall/{id}"));
        out.push(o);
        let shaders = format!(r"{LIB}\steamapps\shadercache\{id}");
        c.bulk(&shaders, &[(r"fozpipelinesv6\steam_pipeline_cache.foz", 5), (r"nvidiav1\shaders.bin", 2)], (2_300 - 1_400 * i as u64) * MB, ago(2));
    }
    // Un juego que ya no está en ninguna biblioteca.
    let dir = format!(r"{LIB}\steamapps\common\Neon Caravan");
    c.bulk(&dir, &[("NeonCaravan.exe", 1), (r"content\city.pak", 400), (r"content\music.pak", 40)], 23 * GB + 200 * MB, ago(410));
}

/// Un juego del lanzador de siempre: su apunte y, dentro, la lista de lo que puso.
fn epic_game(c: &Ctx, app: &str, title: &str, dir: &str, guid: &str, exe: &str, files: &[(&str, u64)]) {
    let t = at(2025, 4, 2, 17, 40, 0);
    for (name, size) in files {
        c.file(&winpath::join(dir, name), *size, t);
    }
    let total: u64 = files.iter().map(|f| f.1).sum();
    let note = super::epic::item(app, title, &dir.replace('\\', "/"), guid, r#""public","games","applications""#, app)
        .replace("juego.exe", exe)
        .replace("164670619", &total.to_string());
    let notes = format!(r"{}\Epic\EpicGamesLauncher\Data\Manifests", c.d.program_data);
    c.text(&format!(r"{notes}\{guid}.item"), &note, t);
    let names: Vec<(String, u64)> = files.iter().map(|(n, s)| (n.replace('\\', "/"), *s)).collect();
    let refs: Vec<(&str, u64)> = names.iter().map(|(n, s)| (n.as_str(), *s)).collect();
    c.bytes(&format!(r"{dir}\.egstore\{guid}.manifest"), super::epic::list(&refs, 1, 21), t);
    c.text(&format!(r"{dir}\.egstore\{guid}.mancpn"), "{}", t);
}

fn epic(c: &Ctx, out: &mut Vec<Official>) {
    let d = &c.d;
    let t = at(2025, 4, 2, 17, 20, 0);
    let root = format!(r"{}\Epic Games\Launcher", d.program_files_x86);
    let exe = format!(r"{root}\Portal\Binaries\Win64\EpicGamesLauncher.exe");
    c.bulk(&root, &[(r"Portal\Binaries\Win64\EpicGamesLauncher.exe", 1), (r"Engine\Binaries\Win64\libcef.dll", 4), (r"Portal\Content\Paks\portal.pak", 3)], 640 * MB, t);
    c.sz(LM, r"SOFTWARE\WOW6432Node\Epic Games\EpicGamesLauncher", "AppDataPath", &format!(r"{}\Epic\EpicGamesLauncher\Data\", d.program_data));
    c.bulk(&format!(r"{}\EpicGamesLauncher\Saved\webcache_4430", d.local_app_data), &[(r"Cache\Cache_Data\data_1", 1), (r"Cache\Cache_Data\data_2", 3)], 420 * MB, ago(8));
    let code = "{A2FB1E1A-55D9-4511-A0BF-DEAE0493FBBC}";
    let uninstall = format!("MsiExec.exe /X{code}");
    let mut keys = c.msi_keys(code, "Epic Games Launcher", "1.3.93.0", &format!(r"{root}\"), &uninstall);
    keys.push(c.uninstall(&Entry {
        branch: Branch::Hklm32,
        key: code,
        name: "Epic Games Launcher",
        publisher: "Epic Games, Inc.",
        version: "1.3.93.0",
        location: &root,
        uninstall: &uninstall,
        icon: &exe,
        when: t,
        size_kb: 655_360,
        msi: true,
    }));
    let mut o = off("Epic Games Launcher", &[], &[&root], keys);
    o.markers.push(code.to_lowercase());
    out.push(o);

    let dir = format!(r"{}\Epic Games\MareaDeCobre", d.program_files);
    epic_game(c, "Cobre", "Marea de Cobre", &dir, EPIC_GUIDS[0], "Marea.exe", &[("Marea.exe", 180 * MB), (r"Content\Paks\mar.pak", 41 * GB), (r"Content\Paks\ciudad.pak", 22 * GB + 500 * MB), (r"Content\Movies\intro.bk2", 4 * GB)]);
    let dir = r"D:\Epic Games\JardinesEnOrbita";
    epic_game(c, "Orbita", "Jardines en órbita", dir, EPIC_GUIDS[1], "Jardines.exe", &[("Jardines.exe", 96 * MB), (r"Content\Paks\estaciones.pak", 29 * GB), (r"Content\Paks\plantas.pak", 9 * GB + 300 * MB)]);
    // Un mod suyo: no está en la lista.
    c.file(&format!(r"{dir}\Mods\mas-semillas.pak"), 240 * MB, ago(40));

    // La carpeta de un juego que el lanzador ya no conoce.
    let old = r"D:\Epic Games\FaroHundido";
    c.bulk(old, &[("Faro.exe", 1), (r"Content\Paks\faro.pak", 300)], 17 * GB + 400 * MB, ago(380));
    c.bytes(&format!(r"{old}\.egstore\9E3B7A1C5D2F4E6A8B0C1D2E3F4A5B6C.manifest"), super::epic::list(&[("Faro.exe", 1)], 1, 21), ago(380));
}

pub(super) fn add(c: &Ctx, out: &mut Vec<Official>) {
    steam(c, out);
    epic(c, out);
}
