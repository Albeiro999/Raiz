//! Las bibliotecas de Steam y los juegos que tiene apuntados cada una.
//!
//! Steam lo escribe en archivos de texto suyos: las bibliotecas, en `libraryfolders.vdf`; cada juego, en
//! un `appmanifest_<número>.acf` junto a su carpeta. Lo que dice Windows de un juego puede faltar (una
//! copia de seguridad, otro Windows en el mismo disco); estos apuntes son los que mira Steam.

use chrono::{DateTime, Utc};

use crate::model::Hive;
use crate::platform::Platform;
use crate::winpath;

const MAX_TEXT: usize = 8 << 20;
/// `StateFlags` de un juego instalado del todo, sin nada que bajar ni comprobar.
const READY: &str = "4";
/// Septiembre de 2003, cuando salió Steam. Pone 0, o el 2 de enero de 1970, donde no sabe la fecha.
const BORN: i64 = 1_063_324_800;

/// Un juego apuntado en una biblioteca.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Game {
    /// Su número en Steam.
    pub id: String,
    pub name: String,
    /// Su carpeta, dentro de `steamapps\common`.
    pub folder: String,
    /// Instalado del todo: ni se está bajando ni le falta una actualización.
    pub ready: bool,
    /// Cuándo se jugó por última vez. Los Steam de hace unos años no lo ponen aquí.
    pub played: Option<DateTime<Utc>>,
    /// Cuándo lo bajó Steam, si lo último que bajó de él fue el juego y no una actualización.
    pub fetched: Option<DateTime<Utc>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Library {
    /// `D:\SteamLibrary`
    pub dir: String,
    /// Se ha podido leer entera: está el disco y se entiende cada apunte.
    pub whole: bool,
    pub games: Vec<Game>,
}

impl Library {
    /// `D:\SteamLibrary\steamapps`
    pub fn apps(&self) -> String {
        winpath::join(&self.dir, "steamapps")
    }
    /// `D:\SteamLibrary\steamapps\common`
    pub fn common(&self) -> String {
        winpath::join(&self.apps(), "common")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Steam {
    /// Donde está instalado.
    pub home: String,
    /// La primera es la de su propia carpeta.
    pub libraries: Vec<Library>,
    /// Se conocen todas las bibliotecas y se han leído enteras: solo así se puede decir que un juego
    /// no está en ninguna.
    pub whole: bool,
}

impl Steam {
    /// ¿Lo tiene apuntado alguna biblioteca, sea cual sea? Al pasar un juego de disco hay un rato en que
    /// está en dos sitios con un solo apunte.
    pub fn has_folder(&self, name: &str) -> bool {
        self.libraries.iter().flat_map(|l| &l.games).any(|g| g.folder.eq_ignore_ascii_case(name) || g.folder.to_lowercase() == name.to_lowercase())
    }
    pub fn has_game(&self, id: &str) -> bool {
        self.libraries.iter().flat_map(|l| &l.games).any(|g| g.id == id)
    }
}

/// Steam, si está instalado.
pub fn find(p: &Platform) -> Option<Steam> {
    let home = home(p)?;
    let lists: Vec<Vec<String>> = ["steamapps", "config"].iter().filter_map(|d| folders(p, &winpath::join(&winpath::join(&home, d), "libraryfolders.vdf"))).collect();
    let mut dirs = vec![home.clone()];
    for d in lists.iter().flatten() {
        if !dirs.iter().any(|x| winpath::eq(x, d)) {
            dirs.push(d.clone());
        }
    }
    let libraries: Vec<Library> = dirs.into_iter().map(|d| library(p, d)).collect();
    let whole = !lists.is_empty() && libraries.iter().all(|l| l.whole);
    Some(Steam { home, libraries, whole })
}

fn home(p: &Platform) -> Option<String> {
    said(p).find_map(|d| p.fs.stat(&winpath::join(&d, "steam.exe")).filter(|e| !e.is_dir).map(|_| d.clone()).or_else(|| p.fs.exists(&winpath::join(&d, "steamapps")).then_some(d)))
}

/// Windows dice que Steam está en un sitio que ahora no responde (un disco sin poner): no está
/// desinstalado, y no se sabe qué bibliotecas conoce.
pub(crate) fn away(p: &Platform) -> bool {
    find(p).is_none() && said(p).any(|d| !p.fs.missing(&winpath::join(&d, "steam.exe")))
}

/// La carpeta (normalizada) de cada juego y una fecha.
type Dates = Vec<(String, DateTime<Utc>)>;

/// Lo que dice Steam de sus juegos: cuándo se jugó por última vez (lo más reciente de lo que dice el apunte de cada uno y de
/// lo que dice cada cuenta que haya entrado en este equipo) y cuándo se bajó.
pub(crate) fn dates(p: &Platform) -> (Dates, Dates) {
    let Some(steam) = find(p) else { return Default::default() };
    let users = p.fs.list_dir(&winpath::join(&steam.home, "userdata"));
    let accounts: Vec<_> = users.iter().filter(|e| e.is_dir).filter_map(|e| account(p, &winpath::join(&e.path, r"config\localconfig.vdf"))).collect();
    let (mut played, mut fetched) = (Vec::new(), Vec::new());
    for l in &steam.libraries {
        for g in &l.games {
            let dir = winpath::norm(&winpath::join(&l.common(), &g.folder));
            let said = accounts.iter().flatten().filter(|(id, _)| *id == g.id).map(|(_, at)| *at);
            played.extend(said.chain(g.played).max().map(|at| (dir.clone(), at)));
            fetched.extend(g.fetched.map(|at| (dir, at)));
        }
    }
    (played, fetched)
}

/// Los juegos de una cuenta, con la fecha de la última partida.
fn account(p: &Platform, file: &str) -> Option<Vec<(String, DateTime<Utc>)>> {
    let root = read(p, file)?;
    let apps = ["UserLocalConfigStore", "Software", "Valve", "Steam", "apps"].iter().try_fold(root.as_slice(), |g, key| group(g, key))?;
    Some(apps.iter().filter_map(|(id, app)| Some((id.clone(), date(app.group()?, "LastPlayed")?))).collect())
}

fn date(app: &[(String, Vdf)], key: &str) -> Option<DateTime<Utc>> {
    text(app, key)?.parse().ok().filter(|t| *t > BORN).and_then(|t| DateTime::from_timestamp(t, 0))
}

/// Donde dice Windows que está.
fn said(p: &Platform) -> impl Iterator<Item = String> + '_ {
    let places = [
        (Hive::CurrentUser, r"Software\Valve\Steam", "SteamPath"),
        (Hive::LocalMachine, r"SOFTWARE\WOW6432Node\Valve\Steam", "InstallPath"),
        (Hive::LocalMachine, r"SOFTWARE\Valve\Steam", "InstallPath"),
    ];
    places.into_iter().filter_map(|(h, k, v)| p.reg.string(h, k, v)).map(|d| winpath::clean(&d)).filter(|d| winpath::depth(d) >= 1)
}

/// Las carpetas de `libraryfolders.vdf`. `None` si no se puede leer.
fn folders(p: &Platform, file: &str) -> Option<Vec<String>> {
    let root = read(p, file)?;
    let list = group(&root, "libraryfolders")?;
    let numbered = list.iter().filter(|(k, _)| !k.is_empty() && k.bytes().all(|b| b.is_ascii_digit()));
    // Los Steam de antes de 2021 ponían la carpeta sin más.
    let dir = |v: &Vdf| match v {
        Vdf::Text(t) => Some(t.clone()),
        Vdf::Group(g) => text(g, "path").map(str::to_string),
    };
    numbered.map(|(_, v)| dir(v).map(|d| winpath::clean(&d)).filter(|d| winpath::depth(d) >= 1 || winpath::is_root(d))).collect()
}

/// Lo que hay apuntado en una biblioteca, la conozca Steam o no.
pub fn library(p: &Platform, dir: String) -> Library {
    let mut lib = Library { dir, whole: false, games: Vec::new() };
    let Ok(entries) = p.fs.try_list_dir(&lib.apps()) else { return lib };
    // Una carpeta sin nada es lo que se ve de un disco que falta en algunos sistemas de archivos.
    lib.whole = !entries.is_empty();
    for e in entries.iter().filter(|e| !e.is_dir) {
        let n = e.name.to_ascii_lowercase();
        if !n.strip_prefix("appmanifest_").is_some_and(|r| r.ends_with(".acf")) {
            continue;
        }
        match game(p, &e.path) {
            Some(g) => lib.games.push(g),
            None => lib.whole = false,
        }
    }
    lib
}

fn game(p: &Platform, file: &str) -> Option<Game> {
    let root = read(p, file)?;
    let app = group(&root, "AppState")?;
    let id = text(app, "appid").filter(|i| !i.is_empty() && i.bytes().all(|b| b.is_ascii_digit()))?.to_string();
    // Es una carpeta de `common`, no una ruta.
    let folder = text(app, "installdir").map(str::trim).filter(|f| !f.is_empty() && !f.contains(['\\', '/', ':']) && !f.chars().all(|c| c == '.'))?.to_string();
    let name = text(app, "name").map(str::trim).filter(|n| !n.is_empty()).unwrap_or(&folder).to_string();
    // Apunta cuánto bajó la última vez. El juego va comprimido, pero es buena parte de lo que ocupa; una actualización, no.
    let bytes = |key| text(app, key).and_then(|n| n.parse::<u64>().ok()).unwrap_or(0);
    let fetched = date(app, "LastUpdated").filter(|_| bytes("BytesDownloaded") > bytes("SizeOnDisk") / 4);
    Some(Game { ready: text(app, "StateFlags") == Some(READY), played: date(app, "LastPlayed"), fetched, id, name, folder })
}

// ---------------------------------------------------------------- KeyValues, el formato de Valve

#[derive(Debug, PartialEq, Eq)]
enum Vdf {
    Text(String),
    Group(Vec<(String, Vdf)>),
}

impl Vdf {
    fn group(&self) -> Option<&[(String, Vdf)]> {
        if let Vdf::Group(g) = self { Some(g) } else { None }
    }
}

fn group<'a>(g: &'a [(String, Vdf)], key: &str) -> Option<&'a [(String, Vdf)]> {
    g.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).and_then(|(_, v)| v.group())
}

fn text<'a>(g: &'a [(String, Vdf)], key: &str) -> Option<&'a str> {
    g.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).and_then(|(_, v)| if let Vdf::Text(t) = v { Some(t.as_str()) } else { None })
}

fn read(p: &Platform, file: &str) -> Option<Vec<(String, Vdf)>> {
    let bytes = p.fs.read_file(file, MAX_TEXT)?;
    parse(&String::from_utf8_lossy(&bytes))
}

#[derive(Debug, PartialEq)]
enum Token {
    Word(String),
    Open,
    Close,
}

fn tokens(s: &str) -> Option<Vec<Token>> {
    let mut out = Vec::new();
    let mut it = s.trim_start_matches('\u{feff}').chars().peekable();
    while let Some(c) = it.next() {
        match c {
            c if c.is_whitespace() => {}
            '{' => out.push(Token::Open),
            '}' => out.push(Token::Close),
            '/' if it.peek() == Some(&'/') => while it.next().is_some_and(|c| c != '\n') {},
            '"' => {
                let mut w = String::new();
                loop {
                    match it.next()? {
                        '"' => break,
                        '\\' => match it.next()? {
                            'n' => w.push('\n'),
                            't' => w.push('\t'),
                            c => w.push(c),
                        },
                        c => w.push(c),
                    }
                }
                out.push(Token::Word(w));
            }
            c => {
                let mut w = String::from(c);
                while let Some(c) = it.next_if(|c| !c.is_whitespace() && !matches!(c, '{' | '}' | '"')) {
                    w.push(c);
                }
                // `[$WIN32]`: para qué sistema es lo de antes.
                if !w.starts_with('[') {
                    out.push(Token::Word(w));
                }
            }
        }
    }
    Some(out)
}

/// `None` si está cortado o no se entiende.
fn parse(s: &str) -> Option<Vec<(String, Vdf)>> {
    let mut open: Vec<(String, Vec<(String, Vdf)>)> = vec![(String::new(), Vec::new())];
    let mut key: Option<String> = None;
    for t in tokens(s)? {
        match (t, key.take()) {
            (Token::Word(w), None) => key = Some(w),
            (Token::Word(w), Some(k)) => open.last_mut()?.1.push((k, Vdf::Text(w))),
            (Token::Open, Some(k)) if open.len() < 32 => open.push((k, Vec::new())),
            (Token::Close, None) if open.len() > 1 => {
                let (k, g) = open.pop()?;
                open.last_mut()?.1.push((k, Vdf::Group(g)));
            }
            _ => return None,
        }
    }
    (open.len() == 1 && key.is_none()).then(|| open.pop().map(|(_, g)| g)).flatten().filter(|g| !g.is_empty())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::SystemTime;

    use super::*;
    use crate::mem::{MemFs, MemRegistry, NullSystem};
    use crate::platform::{FileSystem, KnownDirs, RegValue};

    const STEAM: &str = r"C:\Program Files (x86)\Steam";

    fn pc(files: &[(&str, &str)]) -> (Platform, Arc<MemFs>) {
        let (reg, fs) = (MemRegistry::new(), Arc::new(MemFs::new()));
        reg.put(Hive::CurrentUser, r"Software\Valve\Steam", RegValue::sz("SteamPath", "c:/program files (x86)/steam"));
        reg.put(Hive::LocalMachine, r"SOFTWARE\WOW6432Node\Valve\Steam", RegValue::sz("InstallPath", STEAM));
        fs.add_file(&format!(r"{STEAM}\steam.exe"), 10, SystemTime::UNIX_EPOCH);
        for (path, text) in files {
            fs.add_file_bytes(path, text.as_bytes().to_vec(), SystemTime::UNIX_EPOCH);
        }
        let dirs = KnownDirs::standard("Ana");
        (Platform { reg: Arc::new(reg), fs: fs.clone(), sys: Arc::new(NullSystem::default()), env: Arc::new(dirs.env_map()), dirs, demo: true }, fs)
    }

    const TWO: &str = r#"
"libraryfolders"
{
	"0"
	{
		"path"		"C:\\Program Files (x86)\\Steam"
		"label"		""
		"apps"
		{
			"228980"		"400"
		}
	}
	"1"
	{
		"path"		"D:\\SteamLibrary"
		"label"		"Juegos \"grandes\""
	}
	"contentstatsid"		"-123"
}
"#;

    fn acf(id: &str, name: &str, folder: &str, flags: &str) -> String {
        format!("\"AppState\"\n{{\n\t\"appid\"\t\t\"{id}\"\n\t\"name\"\t\t\"{name}\"\n\t\"StateFlags\"\t\t\"{flags}\"\n\t\"installdir\"\t\t\"{folder}\"\n\t\"InstalledDepots\"\n\t{{\n\t}}\n}}\n")
    }

    #[test]
    fn las_bibliotecas_y_sus_juegos() {
        let (cs, hk) = (acf("730", "Counter-Strike 2", "Counter-Strike Global Offensive", "4"), acf("367520", "Hollow Knight", "Hollow Knight", "1026"));
        let (p, _) = pc(&[
            (r"C:\Program Files (x86)\Steam\steamapps\libraryfolders.vdf", TWO),
            (r"C:\Program Files (x86)\Steam\steamapps\appmanifest_730.acf", &cs),
            (r"D:\SteamLibrary\steamapps\appmanifest_367520.acf", &hk),
        ]);
        let s = find(&p).unwrap();
        assert!(s.whole && s.libraries.len() == 2, "la de su carpeta no sale dos veces: {s:?}");
        assert_eq!(s.libraries[1].common(), r"D:\SteamLibrary\steamapps\common");
        assert_eq!(s.libraries[0].games, [Game { id: "730".into(), name: "Counter-Strike 2".into(), folder: "Counter-Strike Global Offensive".into(), ready: true, played: None, fetched: None }]);
        assert!(!s.libraries[1].games[0].ready, "le falta una actualización");
        assert!(s.has_folder("hollow KNIGHT") && !s.has_folder("Hollow") && s.has_game("730") && !s.has_game("73"));
    }

    #[test]
    fn si_falta_algo_no_se_sabe() {
        let one = acf("730", "CS", "CS", "4");
        let first = (r"C:\Program Files (x86)\Steam\steamapps\appmanifest_730.acf", one.as_str());
        // Sin la lista de bibliotecas no se sabe cuántas hay.
        assert!(!find(&pc(&[first]).0).unwrap().whole);
        // El disco de la segunda no está puesto.
        let (p, fs) = pc(&[first, (r"C:\Program Files (x86)\Steam\config\libraryfolders.vdf", TWO)]);
        let s = find(&p).unwrap();
        assert!(!s.whole && s.libraries[0].whole && !s.libraries[1].whole);
        fs.add_file(r"D:\SteamLibrary\steamapps\common\Juego\juego.exe", 1, SystemTime::UNIX_EPOCH);
        assert!(find(&p).unwrap().whole);
        // Un apunte cortado a la mitad.
        fs.add_file_bytes(r"D:\SteamLibrary\steamapps\appmanifest_10.acf", one.as_bytes()[..40].to_vec(), SystemTime::UNIX_EPOCH);
        assert!(!find(&p).unwrap().whole);
        // Sin Steam no hay nada que decir.
        fs.remove_file(&format!(r"{STEAM}\steam.exe")).unwrap();
        fs.remove_dir_all(&format!(r"{STEAM}\steamapps")).unwrap();
        assert_eq!(find(&p), None);
    }

    /// La fecha está en el apunte del juego y en el archivo de cada cuenta. Vale la más reciente.
    #[test]
    fn la_ultima_partida() {
        let noted = |id: &str, folder: &str, at: &str| acf(id, "X", folder, "4").replace("\"appid\"", &format!("\"LastPlayed\" \"{at}\" \"appid\""));
        let user = |apps: &str| format!(r#""UserLocalConfigStore" {{ "friends" {{ "1" {{ "name" "LastPlayed" }} }} "Software" {{ "Valve" {{ "Steam" {{ "Apps" {{ {apps} }} }} }} }} }}"#);
        let said = |id: &str, at: &str| format!(r#""{id}" {{ "Playtime" "88" "lastplayed" "{at}" }}"#);
        let (ana, leo) = (user(&(said("1", "1700000000") + &said("2", "1710000000") + &said("4", "86400") + r#""5" { } "6" "1720000000""#)), user(&(said("1", "1705000000") + &said("2", "0") + &said("99", "1720000000"))));
        let (p, fs) = pc(&[
            (r"C:\Program Files (x86)\Steam\steamapps\libraryfolders.vdf", TWO),
            (r"C:\Program Files (x86)\Steam\steamapps\appmanifest_1.acf", &noted("1", "Uno", "1690000000")),
            (r"C:\Program Files (x86)\Steam\steamapps\appmanifest_2.acf", &acf("2", "X", "Dos", "4")),
            (r"D:\SteamLibrary\steamapps\appmanifest_3.acf", &noted("3", "Tres", "1715000000")),
            (r"D:\SteamLibrary\steamapps\appmanifest_4.acf", &noted("4", "Cuatro", "0")),
            (r"D:\SteamLibrary\steamapps\appmanifest_5.acf", &noted("5", "Cinco", "ayer")),
            (r"D:\SteamLibrary\steamapps\appmanifest_6.acf", &acf("6", "X", "Seis", "4")),
            (r"C:\Program Files (x86)\Steam\userdata\11\config\localconfig.vdf", &ana),
            (r"C:\Program Files (x86)\Steam\userdata\22\config\localconfig.vdf", &leo),
            (r"C:\Program Files (x86)\Steam\userdata\33\config\localconfig.vdf", &user(&said("3", "1720000000"))[..90]),
        ]);
        let dates = || dates(&p).0.into_iter().map(|(dir, at)| (dir, at.timestamp())).collect::<Vec<_>>();
        let all = [
            (r"c:\program files (x86)\steam\steamapps\common\uno".to_string(), 1_705_000_000),
            (r"c:\program files (x86)\steam\steamapps\common\dos".to_string(), 1_710_000_000),
            (r"d:\steamlibrary\steamapps\common\tres".to_string(), 1_715_000_000),
        ];
        assert_eq!(dates(), all, "nunca jugados, sin fecha y un archivo cortado no dicen nada");
        fs.remove_dir_all(&format!(r"{STEAM}\userdata")).unwrap();
        assert_eq!(dates(), [(all[0].0.clone(), 1_690_000_000), all[2].clone()]);
    }

    /// Una actualización baja un trozo; al instalar se baja casi todo. Las cifras son de apuntes de verdad.
    #[test]
    fn cuando_se_bajo_entero() {
        let fetched = |size: u64, got: u64| {
            let text = acf("1", "X", "Uno", "4").replace("\"appid\"", &format!("\"LastUpdated\" \"1574268433\" \"SizeOnDisk\" \"{size}\" \"BytesDownloaded\" \"{got}\" \"appid\""));
            let (p, _) = pc(&[(r"C:\Program Files (x86)\Steam\steamapps\appmanifest_1.acf", &text)]);
            dates(&p).1
        };
        let whole = [(r"c:\program files (x86)\steam\steamapps\common\uno".to_string(), DateTime::from_timestamp(1_574_268_433, 0).unwrap())];
        assert_eq!([fetched(30_058_681_256, 15_815_493_616), fetched(400, 101)], [&whole, &whole], "recién bajado");
        for (size, got) in [(37_321_355_248, 48_029_296), (1_643_043_886, 784), (54_861_122_182, 0), (400, 100), (0, 0)] {
            assert_eq!(fetched(size, got), [], "{got} de {size}");
        }
    }

    #[test]
    fn el_formato_de_valve() {
        let old = "\"LibraryFolders\"\n{\n\t\"TimeNextStatsReport\"\t\t\"1\"\n\t\"1\"\t\t\"E:\\\\Juegos\\\\Steam\" // la de siempre\n}\n";
        let (p, _) = pc(&[(r"C:\x.vdf", old)]);
        assert_eq!(folders(&p, r"C:\x.vdf"), Some(vec![r"E:\Juegos\Steam".to_string()]));
        assert_eq!(parse("a { b c [$WIN32] d { } }"), Some(vec![("a".into(), Vdf::Group(vec![("b".into(), Vdf::Text("c".into())), ("d".into(), Vdf::Group(vec![]))]))]));
        for bad in ["", "a", "a {", "a }", "{ }", "\"a", "a { b }", "a b }", "\"a\" \"b\\"] {
            assert_eq!(parse(bad), None, "{bad}");
        }
        assert_eq!(parse(&"a {".repeat(100)), None, "ni se cuelga ni revienta");
        // Una carpeta que se sale de `common` no es la de un juego.
        for folder in ["..", "a\\\\b", "a/b", "C:", " "] {
            let (p, _) = pc(&[(r"C:\x.acf", &acf("1", "X", folder, "4"))]);
            assert_eq!(game(&p, r"C:\x.acf"), None, "{folder}");
        }
    }
}
