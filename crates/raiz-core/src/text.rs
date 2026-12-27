//! Textos que comparten la interfaz y la CLI, en español e inglés: tamaños, fechas, nombres
//! de las cosas y pruebas. Cada texto se escribe una sola vez, con sus dos idiomas juntos.

use std::borrow::Cow;
use std::fmt::Display;

use chrono::{DateTime, Datelike, NaiveDate, Utc};

use crate::cleanup::JunkKind;
use crate::disk::{Ground, Layer, Part, Place, Stone, What};
use crate::history::{EventKind, Fate, HistoryEvent};
use crate::model::*;
use crate::platform::KnownDirs;
use crate::quarantine::{self, ItemStatus};
use crate::room::{IDLE_DAYS, Offer, Thing, Why, works_unseen};
use crate::startup::StartupSource;
use crate::usage;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Es,
    En,
}

impl Lang {
    /// A partir de la etiqueta de Windows (`es-AR`, `en-US`...): lo que no es español, inglés.
    pub fn from_tag(tag: &str) -> Lang {
        if tag.trim().to_ascii_lowercase().starts_with("es") { Lang::Es } else { Lang::En }
    }

    pub fn pick<T>(self, es: T, en: T) -> T {
        if self == Lang::Es { es } else { en }
    }

    /// Como [`Lang::pick`], y cambia cada `{}` por el siguiente argumento.
    pub fn fill(self, es: &str, en: &str, args: &[&dyn Display]) -> String {
        let mut out = String::new();
        let mut it = args.iter();
        let mut rest = self.pick(es, en);
        while let Some(i) = rest.find("{}") {
            out.push_str(&rest[..i]);
            if let Some(a) = it.next() {
                out.push_str(&a.to_string());
            }
            rest = &rest[i + 2..];
        }
        out.push_str(rest);
        out
    }

    /// «1 programa», «12 programas»: cada idioma da su singular y su plural.
    pub fn count(self, n: usize, es: (&str, &str), en: (&str, &str)) -> String {
        let (one, many) = self.pick(es, en);
        format!("{} {}", self.number(n as u64), if n == 1 { one } else { many })
    }

    /// Número con separador de miles.
    pub fn number(self, n: u64) -> String {
        let digits = n.to_string();
        // En español, los números de cuatro cifras van seguidos.
        if digits.len() < 4 || (self == Lang::Es && digits.len() == 4) {
            return digits;
        }
        let sep = self.pick('.', ',');
        let mut out = String::new();
        for (i, c) in digits.chars().enumerate() {
            if i > 0 && (digits.len() - i).is_multiple_of(3) {
                out.push(sep);
            }
            out.push(c);
        }
        out
    }
}

// ---------------------------------------------------------------- formatos

/// «1,2 GB» en español, «1.2 GB» en inglés.
pub fn fmt_size(lang: Lang, bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = bytes as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    let s = if u == 0 || v >= 100.0 { format!("{v:.0}") } else { format!("{v:.1}") };
    let s = if lang == Lang::Es { s.replace('.', ",") } else { s };
    format!("{s} {}", UNITS[u])
}

/// «36 %». Lo que no llega a uno se dice.
pub fn percent(lang: Lang, part: u64, total: u64) -> String {
    let k = part.min(total) as f64 * 100.0 / total.max(1) as f64;
    let n = if part > 0 && k < 1.0 { "<1".to_string() } else { format!("{k:.0}") };
    n + lang.pick("\u{a0}%", "%")
}

pub fn days_since(when: DateTime<Utc>) -> i64 {
    (Utc::now() - when).num_days().max(0)
}

/// «hace 3 días» / «3 days ago».
pub fn fmt_ago(lang: Lang, when: DateTime<Utc>) -> String {
    let days = days_since(when);
    let (es, en) = match days {
        0 => ("hoy".to_string(), "today".to_string()),
        1 => ("ayer".to_string(), "yesterday".to_string()),
        2..=29 => (format!("hace {days} días"), format!("{days} days ago")),
        30..=364 => {
            let m = (days / 30).max(1);
            if m == 1 {
                ("hace 1 mes".to_string(), "1 month ago".to_string())
            } else {
                (format!("hace {m} meses"), format!("{m} months ago"))
            }
        }
        _ => {
            let y = days / 365;
            if y == 1 {
                ("hace 1 año".to_string(), "1 year ago".to_string())
            } else {
                (format!("hace {y} años"), format!("{y} years ago"))
            }
        }
    };
    lang.pick(es, en)
}

pub fn fmt_date(lang: Lang, d: NaiveDate) -> String {
    d.format(lang.pick("%d/%m/%Y", "%-d %b %Y")).to_string()
}

/// La conversión a hora local falla (o entra en pánico) con fechas fuera de lo que admite el
/// sistema: solo se convierte en un rango seguro.
fn local(d: DateTime<Utc>) -> Option<DateTime<chrono::Local>> {
    (1971..=2999).contains(&d.year()).then(|| d.with_timezone(&chrono::Local))
}

pub fn fmt_datetime(lang: Lang, d: DateTime<Utc>) -> String {
    let pat = lang.pick("%d/%m/%Y %H:%M", "%-d %b %Y %H:%M");
    local(d).map_or_else(|| d.format(pat).to_string(), |l| l.format(pat).to_string())
}

/// El día en que cae `d` aquí, unos `days` días después.
pub fn fmt_day(lang: Lang, d: DateTime<Utc>, days: u32) -> String {
    let d = d.checked_add_signed(chrono::Duration::days(i64::from(days))).unwrap_or(d);
    fmt_date(lang, local(d).map_or_else(|| d.date_naive(), |l| l.date_naive()))
}

fn month(lang: Lang, d: NaiveDate) -> &'static str {
    const ES: [&str; 12] = ["enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre", "noviembre", "diciembre"];
    const EN: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    lang.pick(ES, EN)[d.month0() as usize]
}

/// «marzo de 2025» / «March 2025».
pub fn fmt_month(lang: Lang, d: DateTime<Utc>) -> String {
    let m = month(lang, d.date_naive());
    lang.pick(format!("{m} de {}", d.year()), format!("{m} {}", d.year()))
}

/// Para seguir una frase: «hoy», «ayer» o «el 20 de diciembre». `on`: detrás no va «since», sino la fecha
/// sola, y en inglés le falta su «on».
pub fn since_day(lang: Lang, when: DateTime<Utc>, now: DateTime<Utc>, on: bool) -> String {
    let day = |t: DateTime<Utc>| local(t).map_or_else(|| t.date_naive(), |l| l.date_naive());
    let d = day(when);
    let days = (day(now) - d).num_days();
    let text = match days {
        ..=0 => return lang.pick("hoy", "today").into(),
        1 => return lang.pick("ayer", "yesterday").into(),
        2..330 => lang.pick(format!("el {} de {}", d.day(), month(lang, d)), format!("{} {}", month(lang, d), d.day())),
        // Sin el año, una fecha de hace casi un año parecería de ahora.
        _ => lang.pick(format!("el {}", fmt_date(lang, d)), fmt_date(lang, d)),
    };
    if on && lang == Lang::En { format!("on {text}") } else { text }
}

/// «Tienes 50 GB libres menos que el 3 de diciembre.» Nada, si es casi lo mismo o no hay con qué comparar.
pub fn free_since(lang: Lang, g: &Ground, now: DateTime<Utc>) -> Option<String> {
    let past = g.past?;
    let change = past.free.abs_diff(g.drive.free);
    let (size, day) = (fmt_size(lang, change), since_day(lang, past.when, now, true));
    let text = if past.free > g.drive.free {
        lang.fill("Tienes {} libres menos que {}.", "You have {} less free space than {}.", &[&size, &day])
    } else {
        lang.fill("Tienes {} libres más que {}.", "You have {} more free space than {}.", &[&size, &day])
    };
    (change >= crate::disk::memory::enough(g.drive.total)).then_some(text)
}

// ---------------------------------------------------------------- nombres de las cosas

pub fn installer_label(lang: Lang, p: &Program) -> &'static str {
    if p.is_store() {
        return "Microsoft Store";
    }
    if p.is_epic() {
        return "Epic Games";
    }
    // Un juego de Steam no tiene desinstalador propio: lo quita Steam.
    if p.uninstall_string.as_deref().is_some_and(|u| u.to_lowercase().contains("steam://uninstall/")) {
        return "Steam";
    }
    match p.installer {
        InstallerKind::Msi => "Windows Installer (MSI)",
        InstallerKind::Inno => "Inno Setup",
        InstallerKind::Nsis => "NSIS",
        InstallerKind::Squirrel => "Squirrel",
        InstallerKind::InstallShield => "InstallShield",
        InstallerKind::Unknown => lang.pick("Propio del programa", "The program's own"),
    }
}

/// Las capas de un disco. En uno sin Windows, la suya es lo que gasta el propio disco.
pub fn layer_label(lang: Lang, g: &Ground, l: Layer) -> &'static str {
    match l {
        Layer::Yours => lang.pick("Tus cosas", "Your things"),
        Layer::Programs => lang.pick("Programas", "Programs"),
        Layer::Games => lang.pick("Juegos", "Games"),
        Layer::Data => lang.pick("Lo que guardan los programas", "What programs store"),
        Layer::Trash => lang.pick("Papelera y temporales", "Recycle Bin and temporary files"),
        Layer::Kept => lang.pick("Guardado por si acaso", "Kept just in case"),
        Layer::Other => lang.pick("Otras carpetas", "Other folders"),
        Layer::Windows if g.windows => "Windows",
        Layer::Windows => lang.pick("El propio disco", "The drive itself"),
    }
}

/// Cómo se llama algo de un disco. Lo de siempre, con el nombre que le da el Explorador.
pub fn stone_label(lang: Lang, s: &Stone) -> String {
    let (es, en) = match s.what {
        What::Folder | What::File | What::Program(_) | What::Package | What::Place(Place::OneDrive) => return s.name.clone(),
        What::Account => return lang.fill("Cuenta de {}", "{}'s account", &[&s.name]),
        What::Place(Place::Documents) => ("Documentos", "Documents"),
        What::Place(Place::Pictures) => ("Imágenes", "Pictures"),
        What::Place(Place::Videos) => ("Vídeos", "Videos"),
        What::Place(Place::Music) => ("Música", "Music"),
        What::Place(Place::Desktop) => ("Escritorio", "Desktop"),
        What::Place(Place::Downloads) => ("Descargas", "Downloads"),
        What::Place(Place::SavedGames) => ("Partidas guardadas", "Saved games"),
        What::Shared => ("Piezas que comparten varios programas", "Parts shared by several programs"),
        What::Bin => ("Papelera", "Recycle Bin"),
        What::Temp => ("Archivos temporales", "Temporary files"),
        What::Kept => ("Guardado por si acaso", "Kept just in case"),
        What::Windows(Part::Hibernation) => ("Hibernación", "Hibernation"),
        What::Windows(Part::PageFile) => ("Memoria de reserva", "Virtual memory"),
        What::Windows(Part::OldWindows) => ("El Windows anterior", "The previous Windows"),
        What::Windows(Part::RestorePoints) => ("Puntos de restauración", "Restore points"),
        What::Windows(Part::Updates) => ("Actualizaciones descargadas", "Downloaded updates"),
        What::Windows(Part::Installers) => ("Instaladores que guarda Windows", "Installers Windows keeps"),
        // En un disco sin Windows solo quedan sus índices y lo que no se deja leer.
        What::Windows(Part::System) if s.path.is_empty() => ("Índices del disco", "Drive records"),
        What::Windows(Part::System) => ("Windows", "Windows"),
    };
    lang.pick(es, en).into()
}

/// Qué tan seguro es que algo sea del programa, dicho para cualquiera.
pub fn confidence_label(lang: Lang, c: Confidence) -> &'static str {
    match c {
        Confidence::High => lang.pick("Es suyo", "Belongs to it"),
        Confidence::Medium => lang.pick("Parece suyo", "Looks like it"),
        Confidence::Low => lang.pick("No es seguro", "Not sure"),
    }
}

pub fn stage_label(lang: Lang, s: ScanStage) -> &'static str {
    match s {
        ScanStage::Files => lang.pick("Carpetas y archivos", "Folders and files"),
        ScanStage::Shortcuts => lang.pick("Accesos directos", "Shortcuts"),
        ScanStage::Registry => lang.pick("Registro de Windows", "Windows registry"),
        ScanStage::Classes => lang.pick("Tipos de archivo y menús", "File types and menus"),
        ScanStage::Services => lang.pick("Servicios", "Services"),
        ScanStage::Tasks => lang.pick("Tareas programadas", "Scheduled tasks"),
        ScanStage::Finishing => lang.pick("Comprobando que nada sea de otro programa", "Checking nothing belongs to another program"),
    }
}

/// Nombre de un tipo de resto.
pub fn kind_label(lang: Lang, k: LeftoverKind) -> &'static str {
    use LeftoverKind::*;
    let (es, en) = match k {
        Folder => ("Carpeta", "Folder"),
        File => ("Archivo", "File"),
        Shortcut => ("Acceso directo", "Shortcut"),
        RegistryKey => ("Ajustes en el registro", "Registry settings"),
        RegistryValue => ("Dato en el registro", "Registry value"),
        UninstallEntry => ("Entrada en la lista de programas", "Entry in the list of programs"),
        InstallerData => ("Datos de su instalador", "Installer data"),
        Startup => ("Arranca con Windows", "Starts with Windows"),
        Service => ("Servicio", "Service"),
        ScheduledTask => ("Tarea programada", "Scheduled task"),
        PathEntry => ("Entrada de la variable PATH", "PATH entry"),
        FirewallRule => ("Regla del cortafuegos", "Firewall rule"),
        FileAssociation => ("Tipo de archivo", "File type"),
        ComObject => ("Componente para otros programas", "Component for other programs"),
        ShellExtension => ("Opción del menú del botón derecho", "Right-click menu item"),
        Trace => ("Rastro de uso", "Usage trace"),
    };
    lang.pick(es, en)
}

/// Lo que hay del usuario en un resto.
pub fn personal_label(lang: Lang, k: Personal) -> &'static str {
    match k {
        Personal::Added => lang.pick("Añadido después", "Added later"),
        Personal::Creations => lang.pick("Cosas hechas por ti", "Things you made"),
        Personal::Servers => lang.pick("Servidores guardados", "Saved servers"),
        Personal::Documents => lang.pick("Documentos tuyos", "Your documents"),
        Personal::SavedGames => lang.pick("Partidas guardadas", "Saved games"),
        Personal::BrowserProfile => lang.pick("Marcadores y contraseñas", "Bookmarks and passwords"),
        Personal::Mail => lang.pick("Correo", "Email"),
        Personal::Messages => lang.pick("Mensajes", "Messages"),
        Personal::Passwords => lang.pick("Contraseñas", "Passwords"),
        Personal::Wallet => lang.pick("Cartera de criptomonedas", "Crypto wallet"),
    }
}

/// Lo mismo, dentro de una frase.
pub fn personal_things(lang: Lang, k: Personal) -> &'static str {
    match k {
        Personal::Added => lang.pick("cosas añadidas después, como mods", "things added later, such as mods"),
        Personal::Creations => lang.pick("perfiles, listas o plantillas que hiciste", "profiles, lists or templates you made"),
        Personal::Servers => lang.pick("servidores guardados", "saved servers"),
        Personal::Documents => lang.pick("documentos o notas", "documents or notes"),
        Personal::SavedGames => lang.pick("partidas guardadas", "saved games"),
        Personal::BrowserProfile => lang.pick("marcadores y contraseñas", "bookmarks and passwords"),
        Personal::Mail => lang.pick("correo", "email"),
        Personal::Messages => lang.pick("mensajes", "messages"),
        Personal::Passwords => lang.pick("contraseñas", "passwords"),
        Personal::Wallet => lang.pick("una cartera de criptomonedas", "a crypto wallet"),
    }
}

/// Lo que se cuenta cuando Raíz ha devuelto lo que se llevó el desinstalador. `None` si no hizo falta.
pub fn put_back(lang: Lang, report: &ScanReport) -> Option<String> {
    let kind = report.put_back().filter_map(|i| i.personal).max()?;
    let said = lang.fill(
        "Al desinstalar se borraron sin preguntar cosas tuyas ({}). Raíz las había guardado antes y las ha devuelto a su sitio.",
        "The uninstall deleted things of yours without asking ({}). Raíz had saved them first and put them back.",
        &[&personal_things(lang, kind)],
    );
    Some(said + &lived_elsewhere(lang, &report.items))
}

/// Lo que hay que saber si una app de la Store que vivía en otro disco se vuelve a instalar.
pub fn lived_elsewhere(lang: Lang, items: &[Leftover]) -> String {
    let e = items.iter().flat_map(|i| &i.evidence).find(|e| matches!(e, Evidence::LivedElsewhere { .. }));
    e.map_or_else(String::new, |e| format!(" {}", evidence_text(lang, e)))
}

/// Con el programa se irían cosas del usuario.
pub fn yours_warning(lang: Lang, k: Personal) -> String {
    lang.fill("En su carpeta hay cosas tuyas: {}. Su desinstalador puede llevárselas. Si las quieres, cópialas antes.", "There are things of yours in its folder: {}. Its uninstaller may take them. If you want them, copy them first.", &[&personal_things(lang, k)])
}

pub fn exclude_reason(lang: Lang, r: &ExcludeReason) -> String {
    match r {
        ExcludeReason::Protected => lang.pick("Es de Windows: nunca se toca", "Part of Windows: never touched").into(),
        ExcludeReason::SharedWith { program } => lang.fill("También lo usa «{}»", "“{}” uses it too", &[program]),
        ExcludeReason::SharedDll => lang.pick("Lo comparten varios programas", "Shared by several programs").into(),
        ExcludeReason::OtherAccount => lang.pick("Puede usarlo otra cuenta de este equipo", "Another account on this computer may use it").into(),
    }
}

/// Dónde está un resto, con los textos en el idioma de la interfaz.
pub fn location(lang: Lang, t: &Target) -> String {
    match t {
        Target::RegValue { hive, path, name } if name.is_empty() => format!("{}\\{path} → {}", hive.short(), lang.pick("(Predeterminado)", "(Default)")),
        Target::Service { name } => lang.fill("Servicio {}", "Service {}", &[name]),
        Target::Task { name } => lang.fill("Tarea {}", "Task {}", &[name]),
        _ => shown_place(&KnownDirs::default(), &t.location()).into_owned(),
    }
}

/// Una ubicación ya escrita (la del historial, la de un fallo) tal como se enseña: los rastros de
/// UserAssist, leídos. Solo para enseñar: lo guardado y lo que se toca sigue con el nombre de verdad.
pub fn shown_place<'a>(dirs: &KnownDirs, place: &'a str) -> Cow<'a, str> {
    let read = || {
        let (path, name) = place.strip_prefix(r"HKCU\")?.split_once(" → ")?;
        let real = usage::userassist_name(path, name)?;
        Some(format!(r"HKCU\{path} → {}", usage::resolve_known_folder(dirs, &real)))
    };
    read().map_or(Cow::Borrowed(place), Cow::Owned)
}

/// El archivo del que habla un rastro de UserAssist: la prueba lo trae descifrado y con su carpeta.
pub fn usage_file(it: &Leftover) -> Option<&str> {
    let Target::RegValue { path, name, .. } = &it.target else { return None };
    usage::userassist_name(path, name)?;
    it.evidence.iter().find_map(|e| if let Evidence::UsageTrace { data } = e { Some(data.as_str()) } else { None })
}

/// Dónde está un resto encontrado, como se enseña.
pub fn leftover_location(lang: Lang, it: &Leftover) -> String {
    match (usage_file(it), &it.target) {
        (Some(file), Target::RegValue { hive, path, .. }) => format!("{}\\{path} → {file}", hive.short()),
        _ => location(lang, &it.target),
    }
}

pub fn evidence_text(lang: Lang, e: &Evidence) -> String {
    use Evidence::*;
    match e {
        UninstallEntry => lang.pick("Es su entrada en la lista de programas de Windows.", "It is its entry in the Windows list of programs.").into(),
        IsInstallDir => lang.pick("Es la carpeta donde se instaló.", "It is the folder where it was installed.").into(),
        InsideInstallDir { dir } => lang.fill("Está dentro de su carpeta: {}", "It is inside its folder: {}", &[dir]),
        ReferencesInstallDir { data } => lang.fill("Apunta a su carpeta: {}", "It points to its folder: {}", &[data]),
        ShortcutTarget { target } => lang.fill("Abre {}", "It opens {}", &[target]),
        ServiceBinary { image } => lang.fill("Ejecuta un archivo suyo: {}", "It runs one of its files: {}", &[image]),
        TaskCommand { command } => lang.fill("Ejecuta un archivo suyo: {}", "It runs one of its files: {}", &[command]),
        ExactName { name } => lang.fill("Se llama exactamente igual: «{}»", "It has exactly the same name: “{}”", &[name]),
        VendorAndProduct { vendor, product } => lang.fill("Coinciden el fabricante y el programa: {}\\{}", "The maker and the program match: {}\\{}", &[vendor, product]),
        CreatedWithInstall { delta_secs } => {
            let s = delta_secs.abs();
            let apart = if s < 90 { format!("{s} s") } else { format!("{} min", (s + 30) / 60) };
            lang.fill("Se creó a la vez que el programa ({} de diferencia).", "It was created together with the program ({} apart).", &[&apart])
        }
        PartialName { name } => lang.fill("El nombre se parece («{}»), pero no hay más pruebas.", "The name looks similar (“{}”), but there is no other proof.", &[name]),
        EmptyAfterCleanup => lang.pick("Quedará vacía al quitar lo demás. Si le queda algo, no se toca.", "It will be empty once the rest is gone. If anything is left in it, it stays.").into(),
        MsiProductCode { code } => lang.fill("Lo apuntó Windows al instalarlo ({}).", "Windows wrote it when installing it ({}).", &[code]),
        ProgIdOfProgram { progid } => lang.fill("Es un tipo de archivo suyo ({}).", "It is one of its file types ({}).", &[progid]),
        ClsidOfProgram { clsid } => lang.fill("Es un componente suyo ({}).", "It is one of its components ({}).", &[clsid]),
        StoreFamily { family } => lang.fill("Son los datos de la app de la Store ({}).", "It is the Store app's data ({}).", &[family]),
        FirewallRule { rule, app } => lang.fill("Es la regla «{}», para un archivo suyo: {}", "It is the rule “{}”, for one of its files: {}", &[rule, app]),
        UsageTrace { data } => lang.fill("Windows apuntó que se usó: {}", "Windows noted it was used: {}", &[data]),
        ExeName { exe } => lang.fill("Lleva el nombre de un archivo suyo: {}", "It carries the name of one of its files: {}", &[exe]),
        MissingTarget { path } => lang.fill("Apunta a algo que ya no existe: {}", "It points to something that is gone: {}", &[path]),
        GhostProgram { name, exe } => lang.fill("Windows recuerda «{}» en {}, y ya no está.", "Windows remembers “{}” at {}, and it is gone.", &[name, exe]),
        Untouched { days } => lang.fill("Nada ha cambiado dentro desde hace {} días.", "Nothing inside has changed for {} days.", &[days]),
        SameAsFolder { dir } => lang.fill("Se llama como su carpeta: {}", "It has the same name as its folder: {}", &[dir]),
        KnownPlace { shared: false } => lang.pick("Es donde este programa guarda lo suyo.", "It is where this program keeps its things.").into(),
        KnownPlace { shared: true } => lang.pick("Este programa guarda cosas ahí, pero puede que otros también.", "This program keeps things there, but others may too.").into(),
        LivedElsewhere { disk } => lang.fill(
            "La app vivía en {}. Si la vuelves a instalar ahí, Windows 11 puede borrar lo que hay en su carpeta: cópialo antes a otro sitio.",
            "The app lived on {}. If you install it there again, Windows 11 may delete what is in its folder: copy it somewhere else first.",
            &[disk],
        ),
        PutBack => lang.pick("Al desinstalar se borró sin preguntar. Raíz lo había guardado y lo ha devuelto a su sitio.", "It was deleted without asking during the uninstall. Raíz had saved it and put it back.").into(),
        Cache => lang.pick("Se vuelve a hacer o a descargar solo. Lo tuyo, que está al lado, se queda.", "It gets made or downloaded again by itself. What is yours, next to it, stays.").into(),
        LauncherNote { store } => lang.fill("Con esto sabe {} que el juego está instalado.", "This is how {} knows the game is installed.", &[store]),
        NoGame { store } => lang.fill("Está donde {} pone sus juegos, y ya no lo tiene apuntado.", "It is where {} puts its games, and {} no longer lists it.", &[store, store]),
        LostLibrary { store } => lang.fill("Es una biblioteca de juegos que {} ya no conoce.", "It is a game library {} no longer knows about.", &[store]),
        Setup { made_with } => lang.fill("Es un instalador ({}): solo hace falta para volver a instalar.", "It is an installer ({}): it is only needed to install again.", &[made_with]),
        AlreadyInstalled { name } => lang.fill("Lo que instala ya lo tienes: {}", "You already have what it installs: {}", &[name]),
    }
}

/// Fallos de fuera de la cuarentena que puede ver el usuario. Los que acaban en espacio llevan detrás el detalle.
const REASONS: &[(&str, &str)] = &[
    ("Raíz ya está trabajando en otra ventana. Espera a que termine.", "Raíz is already working in another window. Wait for it to finish."),
    (crate::rescue::UNSAFE, "it could take things of yours and they could not be saved. Remove it with its own windows"),
    (crate::rescue::UNSAFE_STORE, "Windows would delete things of yours and they could not be saved. Copy them somewhere else and remove it from Windows Settings"),
    (crate::store::FAR, "it keeps its things on another drive that can't be read right now. Connect it and try again"),
    (crate::epic::OPEN, "Epic Games or the game is still open. Close them and try again"),
    ("Windows no contestó a tiempo", "Windows did not answer in time"),
    ("Windows no ha guardado el cambio", "Windows did not save the change"),
    ("Windows no dijo qué había abierto", "Windows did not say what it had opened"),
    ("este Windows no deja vaciar las copias de actualizaciones", "this Windows cannot empty the update copies"),
    ("Windows no pudo vaciar la papelera ", "Windows could not empty the Recycle Bin "),
    ("Raíz se ejecuta con otra cuenta de Windows: la papelera que vería no es la de quien mira la pantalla", "Raíz runs with another Windows account: the Recycle Bin it would see is not the one of whoever is looking at the screen"),
    ("ya no está: quizá lo quitó el propio programa", "it is gone: the program itself may have removed it"),
    ("la protección del sistema está apagada en Windows", "System Protection is turned off in Windows"),
    ("este Windows no tiene puntos de restauración", "this Windows has no restore points"),
    ("Windows ya tiene uno de hace menos de un día", "Windows already has one less than a day old"),
    ("Windows no lo ha guardado", "Windows did not keep it"),
    ("Windows no dijo por qué", "Windows did not say why"),
    ("código ", "code "),
    ("lo decide quien administra este equipo", "whoever manages this PC decides it"),
    ("los servicios solo se enseñan", "services are only shown"),
    ("clave de arranque desconocida", "unknown startup key"),
    ("archivo de la carpeta Inicio no válido", "not a valid file of the Startup folder"),
    ("tarea no válida", "not a valid task"),
    ("app de la Store no válida", "not a valid Store app"),
    ("estado desconocido", "unknown state"),
    ("la tarea no quedó como se pidió", "the task did not end up as asked"),
    ("carpeta de tareas: ", "task folder: "),
    ("servicio de tareas: ", "task service: "),
    ("conectar con las tareas: ", "connecting to the task service: "),
    ("estado de la tarea: ", "task state: "),
    ("cambiar la tarea: ", "changing the task: "),
    ("tarea: ", "task: "),
    ("COM no arrancó ", "COM did not start "),
    ("el hilo de COM se cortó", "the COM thread stopped"),
    ("no se encontró la carpeta de Windows", "the Windows folder was not found"),
    ("no se pudieron leer las apps de la Store", "the Store apps could not be read"),
    ("CreateProcessW devolvió handles inválidos", "CreateProcessW returned invalid handles"),
    ("dirección no válida: ", "not a valid address: "),
    ("tipo de valor no soportado: ", "unsupported value type: "),
    ("no se pudo leer el historial", "the history could not be read"),
    ("el historial es una carpeta", "the history is a folder"),
    ("no se pudo consultar la última versión", "could not ask for the latest version"),
    ("GitHub respondió algo que no se entiende", "GitHub answered something unexpected"),
    ("GitHub no dio ninguna versión", "GitHub gave no version"),
    ("el servidor respondió ", "the server answered "),
    ("la respuesta es más grande de lo esperado", "the answer is bigger than expected"),
    ("la respuesta tarda demasiado", "the answer takes too long"),
];

/// Lo más que se enseña de un motivo: detrás de los de Windows viene a veces un informe entero.
const MAX_REASON: usize = 500;

/// En una línea y con `max` letras como mucho.
pub fn brief(msg: &str, max: usize) -> String {
    let mut out = if msg.contains(['\n', '\r']) { msg.split_whitespace().collect::<Vec<_>>().join(" ") } else { msg.to_string() };
    if let Some((cut, _)) = out.char_indices().nth(max) {
        // Por una palabra entera, si hay alguna cerca.
        let end = out[..cut].rfind(' ').filter(|i| cut - i < 60).unwrap_or(cut);
        out.truncate(end);
        out.truncate(out.trim_end_matches([' ', ',', ';', ':', '.']).len());
        out.push('…');
    }
    out
}

/// La causa de un fallo al quitar una app de la Store. Windows la da en la segunda línea: antes va
/// el código general y después, cómo encontrarlo en el registro de sucesos.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn store_reason(msg: &str) -> &str {
    let mut lines = msg.lines().map(str::trim).filter(|l| !l.is_empty() && !l.contains("ActivityI"));
    let first = lines.next().unwrap_or(msg);
    lines.next().unwrap_or(first)
}

/// Motivo de un fallo del motor en el idioma de la interfaz. Los de Windows ya vienen en el
/// idioma del equipo y se dejan como están.
pub fn reason(lang: Lang, msg: &str) -> String {
    let msg = &*brief(msg, MAX_REASON);
    if lang == Lang::En {
        for (es, en) in REASONS.iter().chain(quarantine::REASONS) {
            let Some(rest) = msg.strip_prefix(es) else { continue };
            if rest.is_empty() || es.ends_with(' ') {
                return format!("{en}{rest}");
            }
            // `qué se hacía: por qué falló`
            if let Some(cause) = rest.strip_prefix(": ") {
                return format!("{en}: {}", reason(lang, cause));
            }
        }
    }
    msg.to_string()
}

pub fn item_status(lang: Lang, s: &ItemStatus) -> String {
    match s {
        ItemStatus::Done => lang.pick("Quitado", "Removed").into(),
        ItemStatus::PendingReboot => lang.pick("Se quitará al reiniciar", "Will be removed on restart").into(),
        ItemStatus::Failed(e) => lang.fill("No se pudo: {}", "Couldn't: {}", &[&reason(lang, e)]),
        ItemStatus::Restored => lang.pick("Devuelto a su sitio", "Put back").into(),
        ItemStatus::RestoreFailed(e) => lang.fill("No se pudo devolver: {}", "Couldn't put it back: {}", &[&reason(lang, e)]),
    }
}

/// Qué se limpia en la pantalla «Limpieza».
pub fn junk_label(lang: Lang, k: JunkKind) -> &'static str {
    let (es, en) = match k {
        JunkKind::UserTemp => ("Temporales del usuario", "Your temporary files"),
        JunkKind::WindowsTemp => ("Temporales de Windows", "Windows temporary files"),
        JunkKind::TempDocuments => ("Documentos olvidados entre los temporales", "Documents left among temporary files"),
        JunkKind::CrashReports => ("Volcados e informes de errores", "Crash dumps and error reports"),
        JunkKind::DriverSetups => ("Instaladores de controladores ya usados", "Used driver installers"),
        JunkKind::BrowserCache => ("Caché de navegadores", "Browser cache"),
        JunkKind::AppCache => ("Caché de otros programas", "Other programs' cache"),
        JunkKind::GpuCache => ("Sombreadores de la tarjeta gráfica", "Graphics card shader cache"),
        JunkKind::SteamShaders => ("Sombreadores de los juegos de Steam", "Steam games' shader cache"),
        JunkKind::SteamDownloads => ("Descargas de Steam a medias", "Unfinished Steam downloads"),
        JunkKind::DeliveryCache => ("Copias de actualizaciones para otros equipos", "Update copies for other PCs"),
        JunkKind::RecycleBin => ("Papelera", "Recycle Bin"),
    };
    lang.pick(es, en)
}

/// De dónde arranca algo con Windows.
pub fn startup_source_label(lang: Lang, s: &StartupSource) -> &'static str {
    let (es, en) = match s {
        StartupSource::Run { .. } => ("Orden de arranque", "Startup entry"),
        StartupSource::Folder { .. } => ("Carpeta Inicio", "Startup folder"),
        StartupSource::Task { .. } => ("Tarea programada", "Scheduled task"),
        StartupSource::Store { .. } => ("App de la Store", "Store app"),
        StartupSource::Service { .. } => ("Servicio (solo se enseña)", "Service (view only)"),
    };
    lang.pick(es, en)
}

/// Lo que se ofrece quitar para hacer sitio: cómo se llama y qué pasa al quitarlo.
pub fn offer_text(lang: Lang, o: &Offer, programs: &[Program]) -> (String, String) {
    let (es, en) = match &o.thing {
        Thing::Temp => (("Archivos que ya no sirven", "Temporales, informes de fallos y copias de instaladores."), ("Files no longer needed", "Temporary files, crash reports and installer copies.")),
        Thing::Caches => (("Cachés", "Se vuelven a crear solas: algo irá más lento la primera vez."), ("Caches", "They are created again: something will be slower the first time.")),
        Thing::Kept => (("Guardado por si acaso", "Lo que ya quitó Raíz. Al vaciarlo, no se podrá devolver."), ("Kept just in case", "What Raíz already removed. Once emptied, it can't be put back.")),
        Thing::Bin => (("Papelera", "Lo que ya tiraste."), ("Recycle Bin", "What you already threw away.")),
        Thing::Gone => (("Sobras de programas que ya no están", "No le hacen falta a nadie."), ("Leftovers of programs that are gone", "Nobody needs them.")),
        Thing::Setups => (("Instaladores en Descargas", "Si te hacen falta, los descargas otra vez."), ("Installers in Downloads", "If you need them, you can download them again.")),
        Thing::Maybe(who) => return (who.clone(), lang.pick("Parece una sobra suya, pero no es seguro.", "It looks like a leftover of it, but it is not certain.").into()),
        Thing::Idle(id) | Thing::Used(id) => {
            let prog = programs.iter().find(|p| p.id == *id);
            let ago = |days| fmt_ago(lang, Utc::now() - chrono::Duration::days(days));
            let note = match (o.days, prog.is_some_and(works_unseen)) {
                (Some(days), true) if days >= IDLE_DAYS => lang.fill("Se abrió {}, pero trabaja sin que lo abras: puede hacer falta.", "Last opened {}, but it works without you opening it: it may be needed.", &[&ago(days)]),
                (None, true) => lang.pick("Trabaja sin que lo abras: puede hacer falta.", "It works without you opening it: it may be needed.").into(),
                (Some(days), _) if days >= IDLE_DAYS && o.here.is_some_and(|d| d < IDLE_DAYS) => {
                    lang.fill("Se abrió {}, pero lo que hay en el disco es de {}.", "Last opened {}, but what is on the disk is from {}.", &[&ago(days), &ago(o.here.unwrap_or(0))])
                }
                (Some(days), _) => lang.fill("Se abrió por última vez {}.", "Last opened {}.", &[&ago(days)]),
                (None, _) => lang.pick("No se sabe cuándo se abrió.", "It is not known when it was opened.").into(),
            };
            return (prog.map(|p| p.name.clone()).unwrap_or_default(), note);
        }
    };
    let (name, note) = lang.pick(es, en);
    (name.into(), note.into())
}

/// Por qué no se ofrece quitar algo de un programa para hacer sitio.
pub fn why_text(lang: Lang, why: Why) -> &'static str {
    let (es, en) = match why {
        Why::Shared => ("Lo usan otros programas: si lo quitas, alguno puede dejar de abrirse.", "Other programs use it: if you remove it, some may stop opening."),
        Why::Raiz => ("Es el propio Raíz.", "This is Raíz itself."),
        Why::Host => ("Dentro de su carpeta viven otros programas. Quítalo desde Programas: ahí ves cuáles.", "Other programs live inside its folder. Remove it from Programs: there you see which."),
        Why::NoUninstaller => ("No tiene desinstalador. Quítalo desde Programas: Raíz puede hacerlo sin él.", "It has no uninstaller. Remove it from Programs: Raíz can do it without one."),
        Why::Yours => ("Dentro hay cosas tuyas. Quítalo desde Programas: ahí decides qué pasa con ellas.", "There are things of yours inside. Remove it from Programs: there you decide what happens to them."),
        Why::Mixed => ("Aquí hay cosas tuyas, así que no se cuenta.", "There are things of yours here, so this is not counted."),
        Why::Small => ("Ocupa muy poco: quitarlo no haría sitio.", "It takes up very little: removing it would not make room."),
    };
    lang.pick(es, en)
}

/// Qué clase de cosa quitó Raíz, para el historial.
pub fn event_label(lang: Lang, k: EventKind) -> &'static str {
    let (es, en) = match k {
        EventKind::Uninstall => ("Desinstalado", "Uninstalled"),
        EventKind::Forced => ("Quitado sin desinstalador", "Removed without an uninstaller"),
        EventKind::Orphans => ("Sobras quitadas", "Leftovers removed"),
        EventKind::Junk => ("Archivos temporales", "Temporary files"),
    };
    lang.pick(es, en)
}

/// Qué pasa con lo que se ha borrado sin tener su disco puesto.
pub fn emptied_later(lang: Lang) -> &'static str {
    lang.pick("Lo que guarda un disco que no está puesto se borrará la próxima vez que abras Raíz con él.", "What is kept on a drive that isn't connected will be deleted the next time you open Raíz with it.")
}

/// Qué fue de lo que se quitó.
pub fn fate_label(lang: Lang, f: Fate) -> &'static str {
    match f {
        Fate::Kept => lang.pick("Guardado por si acaso", "Kept just in case"),
        Fate::Freed => lang.pick("Liberado", "Freed"),
        Fate::Restored => lang.pick("Devuelto a su sitio", "Put back"),
    }
}

/// Qué fue de lo que quitó Raíz esa vez. Si el programa lo quitó su desinstalador, lo que vuelve
/// son sus restos.
pub fn event_fate(lang: Lang, e: &HistoryEvent) -> &'static str {
    if e.fate == Fate::Restored && e.stays() { lang.pick("Restos devueltos", "Leftovers put back") } else { fate_label(lang, e.fate) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;

    #[test]
    fn los_avisos_no_usan_palabras_que_no_se_dicen() {
        for (es, _) in REASONS {
            let es = es.to_lowercase();
            assert!(["cuarentena", "huérfan", "proceso", "lote"].iter().all(|w| !es.contains(w)), "{es}");
        }
    }

    /// Windows guarda los nombres de UserAssist girados: se enseñan leídos, y lo demás como está.
    #[test]
    fn los_rastros_de_uso_se_leen() {
        use crate::usage::rot13;
        const UA: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\UserAssist\{CEBFF5CD-ACE2-4F4F-9178-9926F41749EA}\Count";
        let dirs = KnownDirs { program_files: r"C:\Program Files".into(), ..KnownDirs::default() };
        let name = rot13(r"{6D809377-6AF0-444B-8957-A3773F02200E}\Foo\foo.exe");
        let t = Target::RegValue { hive: Hive::CurrentUser, path: UA.into(), name: name.clone() };
        let kept = t.location();
        assert_eq!(shown_place(&dirs, &kept), format!(r"HKCU\{UA} → C:\Program Files\Foo\foo.exe"));
        // Sin saber las carpetas, al menos se lee.
        for lang in [Lang::Es, Lang::En] {
            assert_eq!(location(lang, &t), format!(r"HKCU\{UA} → {{6D809377-6AF0-444B-8957-A3773F02200E}}\Foo\foo.exe"));
        }
        let mut it = Leftover { id: 1, kind: LeftoverKind::Trace, target: t, confidence: Confidence::High, evidence: vec![Evidence::UsageTrace { data: r"C:\Program Files\Foo\foo.exe".into() }], size: 0, user_data: false, personal: None, selected: false, owner: None };
        assert_eq!(leftover_location(Lang::Es, &it), format!(r"HKCU\{UA} → C:\Program Files\Foo\foo.exe"));
        assert_eq!(usage_file(&it), Some(r"C:\Program Files\Foo\foo.exe"));
        // Fuera de UserAssist no se descifra nada.
        for other in [r"HKCU\Software\X → P:\Nop", r"HKLM\Software\Microsoft\Windows\CurrentVersion\Explorer\UserAssist\{X}\Count → P:\Nop", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\UserAssistant\{X}\Count → P:\Nop", r"C:\P:\Nop"] {
            assert_eq!(shown_place(&dirs, other), other);
        }
        it.target = Target::RegValue { hive: Hive::CurrentUser, path: r"Software\X".into(), name: r"C:\a.exe".into() };
        assert_eq!((usage_file(&it), leftover_location(Lang::Es, &it)), (None, r"HKCU\Software\X → C:\a.exe".to_string()));
    }

    #[test]
    fn tantos_por_ciento() {
        for (part, total, es) in [(0, 0, "0"), (0, 9, "0"), (1, 1000, "<1"), (999, 1000, "100"), (506, 1000, "51"), (9, 5, "100"), (5, 0, "<1"), (u64::MAX, u64::MAX, "100")] {
            assert_eq!(percent(Lang::Es, part, total), format!("{es}\u{a0}%"), "{part} de {total}");
        }
        assert_eq!(percent(Lang::En, 1, 4), "25%");
    }

    #[test]
    fn sizes_extremes() {
        assert_eq!(fmt_size(Lang::En, 0), "0 B");
        assert_eq!(fmt_size(Lang::Es, 1536), "1,5 KB");
        assert_eq!(fmt_size(Lang::En, 1023), "1023 B");
        assert_eq!(fmt_size(Lang::Es, 640 * 1024 * 1024), "640 MB");
        for lang in [Lang::Es, Lang::En] {
            let s = fmt_size(lang, u64::MAX);
            assert!(s.ends_with(" TB") && !s.contains("inf") && !s.contains("NaN"), "{s}");
        }
        assert_eq!(fmt_size(Lang::En, 3 * 1024u64.pow(4)), "3.0 TB");
    }

    #[test]
    fn dates_extremes() {
        let now = Utc::now();
        for d in [DateTime::<Utc>::MIN_UTC, DateTime::<Utc>::MAX_UTC, now + Duration::days(100_000), now - Duration::days(200_000), DateTime::UNIX_EPOCH] {
            for lang in [Lang::Es, Lang::En] {
                assert!(!fmt_datetime(lang, d).is_empty());
                assert!(!fmt_day(lang, d, u32::MAX).is_empty());
                assert!(!fmt_ago(lang, d).is_empty());
                assert!(!fmt_month(lang, d).is_empty());
                assert!(!since_day(lang, d, now, true).is_empty() && !since_day(lang, now, d, false).is_empty());
            }
        }
        assert_eq!(fmt_ago(Lang::En, now + Duration::days(5)), "today");
        assert!(!fmt_date(Lang::Es, NaiveDate::MIN).is_empty());
        assert!(!fmt_date(Lang::En, NaiveDate::MAX).is_empty());
        assert_eq!(fmt_date(Lang::Es, NaiveDate::from_ymd_opt(2024, 3, 9).unwrap()), "09/03/2024");
        assert_eq!(fmt_date(Lang::En, NaiveDate::from_ymd_opt(2024, 3, 9).unwrap()), "9 Mar 2024");
    }

    #[test]
    fn desde_que_dia() {
        let now = "2026-12-27T12:00:00Z".parse::<DateTime<Utc>>().unwrap();
        let say = |days: i64, on: bool| [Lang::Es, Lang::En].map(|l| since_day(l, now - Duration::days(days), now, on));
        assert_eq!([say(-3, true), say(0, true), say(1, true)], [["hoy", "today"], ["hoy", "today"], ["ayer", "yesterday"]]);
        assert_eq!((say(24, false), say(24, true)), (["el 3 de diciembre".to_string(), "December 3".into()], ["el 3 de diciembre".into(), "on December 3".into()]));
        assert_eq!([say(329, false), say(330, true)], [["el 1 de febrero", "February 1"], ["el 31/01/2026", "on 31 Jan 2026"]]);
    }

    /// Solo se dice si es como para notarlo.
    #[test]
    fn lo_libre_de_mas_o_de_menos() {
        let now = "2026-12-27T12:00:00Z".parse::<DateTime<Utc>>().unwrap();
        let say = |total: u64, was: u64, is: u64| {
            let past = Some(crate::disk::Past { when: now - Duration::days(24), free: was << 20 });
            let g = Ground { past, ..Ground::unknown(&Drive { root: r"C:\".into(), label: String::new(), total: total << 30, free: is << 20 }) };
            [Lang::Es, Lang::En].map(|l| free_since(l, &g, now).unwrap_or_default())
        };
        assert_eq!(say(476, 110_000, 60_000), ["Tienes 48,8 GB libres menos que el 3 de diciembre.", "You have 48.8 GB less free space than on December 3."]);
        assert_eq!(say(476, 60_000, 60_500), ["Tienes 500 MB libres más que el 3 de diciembre.", "You have 500 MB more free space than on December 3."]);
        assert_eq!([say(476, 60_000, 60_499), say(476, 60_000, 59_501), say(1000, 60_000, 61_023)], [["", ""]; 3]);
        assert!(free_since(Lang::Es, &Ground::unknown(&Drive { root: String::new(), label: String::new(), total: 9, free: 9 }), now).is_none());
    }

    #[test]
    fn numeros_y_plurales() {
        assert_eq!(Lang::Es.number(0), "0");
        assert_eq!(Lang::Es.number(4210), "4210");
        assert_eq!(Lang::Es.number(12_345_678), "12.345.678");
        assert_eq!(Lang::En.number(4210), "4,210");
        assert_eq!(Lang::Es.count(1, ("programa", "programas"), ("program", "programs")), "1 programa");
        assert_eq!(Lang::En.count(0, ("programa", "programas"), ("program", "programs")), "0 programs");
    }

    #[test]
    fn idioma_del_sistema() {
        assert_eq!(Lang::from_tag("es-AR"), Lang::Es);
        assert_eq!(Lang::from_tag(" ES "), Lang::Es);
        assert_eq!(Lang::from_tag("pt-BR"), Lang::En);
        assert_eq!(Lang::from_tag(""), Lang::En);
    }

    #[test]
    fn motivos_en_los_dos_idiomas() {
        let of = |s: &str| (item_status(Lang::Es, &ItemStatus::Failed(s.into())), item_status(Lang::En, &ItemStatus::Failed(s.into())));
        assert_eq!(of("lo tiene abierto otro programa"), ("No se pudo: lo tiene abierto otro programa".into(), "Couldn't: another program has it open".into()));
        assert_eq!(of("contiene un programa instalado: Git").1, "Couldn't: it contains an installed program: Git");
        assert_eq!(of("Acceso denegado. (os error 5)").1, "Couldn't: Acceso denegado. (os error 5)");
        assert_eq!(reason(Lang::En, "Windows no contestó a tiempo: tarea no válida"), "Windows did not answer in time: not a valid task");
        assert_eq!(reason(Lang::En, "Windows no dijo por qué: código 7"), "Windows did not say why: code 7");
        for (es, en) in REASONS.iter().chain(quarantine::REASONS) {
            assert_eq!(es.ends_with(' '), en.ends_with(' '), "{es}");
        }
    }

    #[test]
    fn un_motivo_larguisimo_no_llena_la_pantalla() {
        let ps = "Checkpoint-Computer : No se puede ejecutar.\r\nEn línea: 1 Carácter: 32\r\n+ ... nce='Stop'; Checkpoint-Computer\r\n+   ~~~~\r\n";
        for lang in [Lang::Es, Lang::En] {
            assert_eq!(reason(lang, ps), "Checkpoint-Computer : No se puede ejecutar. En línea: 1 Carácter: 32 + ... nce='Stop'; Checkpoint-Computer + ~~~~");
            let long = reason(lang, &"Acción denegada por el sistema. ".repeat(40));
            assert!(long.ends_with("sistema…") || long.ends_with("el…") || long.ends_with("por…"), "{long}");
            assert!(long.chars().count() <= MAX_REASON + 1 && !long.contains('\n'));
            assert_eq!(reason(lang, &"ñ".repeat(900)).chars().count(), MAX_REASON + 1, "sin espacios por los que cortar");
            // Lo corto se queda como está, espacios incluidos.
            assert_eq!(reason(lang, "Acceso denegado. (os error 5) "), "Acceso denegado. (os error 5) ");
        }
    }

    #[test]
    fn la_causa_de_un_fallo_de_la_store() {
        let general = "Deployment failed with HRESULT: 0x80073CFA, Removal failed. Please contact your software vendor. (Exception from HRESULT: 0x80073CFA)";
        let cause = r"error 0x80070032: AppX Deployment Remove operation on package Contoso.App_1.0.0.0_x64__8wekyb3d8bbwe from: C:\Program Files\WindowsApps\Contoso.App_1.0.0.0_x64__8wekyb3d8bbwe failed. An administrator has to remove it.";
        let more = "NOTE: For additional information, look for [ActivityId] 2f4f2b25 in the Event Log or use the command line Get-AppPackageLog -ActivityID 2f4f2b25";
        assert_eq!(store_reason(&format!("{general}\r\n{cause}\r\n{more}")), cause);
        assert_eq!(store_reason(&format!("{general}\r\n\r\n{more}\r\n")), general, "sin causa, el general");
        assert_eq!(store_reason("Acceso denegado."), "Acceso denegado.");
        assert_eq!(store_reason(""), "");
        assert!(reason(Lang::Es, cause).ends_with("An administrator has to remove it."), "cabe entera");
    }

    /// Un fallo escrito solo en español saldría así en la interfaz inglesa.
    #[test]
    fn todo_fallo_tiene_su_pareja_en_ingles() {
        let files = [
            include_str!("engine.rs"),
            include_str!("history.rs"),
            include_str!("quarantine.rs"),
            include_str!("startup.rs"),
            include_str!("update.rs"),
            include_str!("sys/session.rs"),
            include_str!("sys/shell.rs"),
            include_str!("sys/windows.rs"),
        ];
        let marks = ["bail!(", "anyhow!(", ".context(", "with_context(|| format!(", "Error::other(", "Error::other(format!(", "Err(", "Failed(", "invalid(", "com_error(", "NotFound, ", "InvalidInput, ", "InvalidInput, format!(", "InvalidData, ", "TimedOut, ", "Unsupported, ", "PermissionDenied, "];
        // Lo que nunca llega a la pantalla.
        let inner = ["no se puede borrar la raíz de una rama", "acceso directo", "leer el acceso directo", "resolver el acceso directo", "destino del acceso directo"];
        let (mut seen, mut bad) = (0, Vec::new());
        for code in files {
            let code = code.split("\nmod tests").next().unwrap_or(code);
            for line in code.lines().filter(|l| !l.trim_start().starts_with("//")) {
                for (at, _) in line.match_indices('"') {
                    if !marks.iter().any(|m| line[..at].ends_with(m)) {
                        continue;
                    }
                    let text = line[at + 1..].split('"').next().unwrap_or("");
                    let fixed = text.split('{').next().unwrap_or("");
                    if fixed.is_empty() || inner.contains(&fixed) {
                        continue;
                    }
                    seen += 1;
                    let shown = if line[..at].ends_with("com_error(") { format!("{fixed}: ") } else { fixed.to_string() };
                    if reason(Lang::En, &shown) == shown {
                        bad.push(text.to_string());
                    }
                }
            }
        }
        assert!(seen > 25, "solo {seen}");
        assert!(bad.is_empty(), "sin pareja en inglés: {bad:#?}");
    }

    #[test]
    fn huecos_con_cualquier_texto() {
        let name = "Configuración 测试程序 🎮 {} {}";
        for lang in [Lang::Es, Lang::En] {
            assert!(lang.fill("Quitar {}", "Remove {}", &[&name]).contains("测试程序"));
            // Menos o más argumentos que huecos no debe fallar.
            assert_eq!(lang.fill("{} y {}", "{} y {}", &[]), " y ");
            assert_eq!(lang.fill("solo", "solo", &[&1, &2]), "solo");
        }
    }

    #[test]
    fn palabras_del_diseno_en_los_nombres_nuevos() {
        use crate::cleanup::JunkKind::*;
        for k in [UserTemp, WindowsTemp, TempDocuments, CrashReports, DriverSetups, BrowserCache, AppCache, GpuCache, SteamShaders, SteamDownloads, DeliveryCache, RecycleBin] {
            assert_ne!(junk_label(Lang::Es, k), junk_label(Lang::En, k));
        }
        for f in [Fate::Kept, Fate::Freed, Fate::Restored] {
            assert!(!fate_label(Lang::Es, f).to_lowercase().contains("cuarentena"));
        }
        assert_eq!(fate_label(Lang::Es, Fate::Kept), "Guardado por si acaso");
        assert_eq!(event_label(Lang::En, EventKind::Orphans), "Leftovers removed");
        assert_eq!(startup_source_label(Lang::En, &StartupSource::Task { name: "x".into() }), "Scheduled task");
    }
}
