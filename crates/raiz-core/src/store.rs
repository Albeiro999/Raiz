//! Apps de la Store: su nombre, quién las hace, su icono y dónde están de verdad.
//!
//! Windows solo dice cómo se llaman las que salen en el menú Inicio. Del resto (códecs, piezas de
//! la barra de juegos, paquetes de idioma…) da un nombre técnico: lo demás está en su
//! `AppxManifest.xml`.
//!
//! Lo que guarda una que vive en otro disco está allí, en `D:\WpSystem\<cuenta>\AppData\Local\Packages\<app>`. En
//! su carpeta de siempre Windows deja un enlace a cada una de dentro, y al quitarla borra lo de los dos sitios. Está
//! cifrado con una clave que se va con ella: lo que se quede en ese disco ya no lo abre nadie.

use crate::model::{InstallerKind, Program, ProgramSource, StoreApp, StoreInfo};
use crate::platform::{FileSystem, Platform};
use crate::tasks::{decode_entities, decode_text, elements, text_of};
use crate::winpath;

const MAX_MANIFEST: usize = 4 << 20;
/// Referencia a los textos de la propia app, en cada idioma.
const RESOURCE: &str = "ms-resource:";
/// Carpeta del Explorador con todo lo que sale en el menú Inicio, cada cosa con su icono.
pub(crate) const APPS_FOLDER: &str = r"shell:AppsFolder\";

/// Lo que cuenta una app de sí misma.
#[derive(Debug, Default, PartialEq, Eq)]
struct Manifest {
    name: Option<String>,
    publisher: Option<String>,
    /// La primera que se abre desde el menú Inicio (`App`).
    opens: Option<String>,
}

fn starts_with_ignore_case(s: &str, prefix: &str) -> bool {
    s.get(..prefix.len()).is_some_and(|h| h.eq_ignore_ascii_case(prefix))
}

fn attribute(tag: &str, name: &str) -> Option<String> {
    let mut from = 0;
    while let Some(i) = tag[from..].find(name) {
        let (at, end) = (from + i, from + i + name.len());
        from = end;
        if !tag[..at].ends_with(|c: char| c.is_whitespace()) {
            continue;
        }
        let Some(value) = tag[end..].trim_start().strip_prefix('=').map(str::trim_start) else { continue };
        let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        return value[1..].split_once(quote).map(|(v, _)| decode_entities(v));
    }
    None
}

fn without_comments(xml: &str) -> String {
    let mut out = String::with_capacity(xml.len());
    let mut rest = xml;
    while let Some((before, after)) = rest.split_once("<!--") {
        out.push_str(before);
        rest = after.split_once("-->").map_or("", |(_, r)| r);
    }
    out + rest
}

/// `None` si no parece la ficha de una app.
fn manifest(bytes: &[u8]) -> Option<Manifest> {
    let xml = without_comments(&decode_text(bytes));
    let (_, about) = *elements(&xml, "Properties").first()?;
    // Sin `AppListEntry`, sale en el menú Inicio. El elemento lleva un prefijo que cambia con cada
    // versión de Windows (`uap:VisualElements`, `uap3:VisualElements`…).
    let hidden = |body: &str| body.split_once("VisualElements").is_none_or(|(_, t)| attribute(t.split('>').next().unwrap_or(t), "AppListEntry").is_some_and(|v| v.eq_ignore_ascii_case("none")));
    let opens = elements(&xml, "Application").into_iter().filter(|(_, body)| !hidden(body)).find_map(|(tag, _)| attribute(tag, "Id"));
    Some(Manifest { name: text_of(about, "DisplayName"), publisher: text_of(about, "PublisherDisplayName"), opens })
}

fn read_manifest(p: &Platform, dir: Option<&str>) -> Option<Manifest> {
    let dir = dir.filter(|d| !d.trim().is_empty())?;
    manifest(&p.fs.read_file(&winpath::join(dir, "AppxManifest.xml"), MAX_MANIFEST)?)
}

/// El texto tal cual o, si es una referencia, lo que Windows diga que pone.
fn words(p: &Platform, app: &StoreApp, text: Option<String>) -> Option<String> {
    let text = text?;
    let text = if starts_with_ignore_case(&text, RESOURCE) { p.sys.package_text(&app.full_name, &text)? } else { text };
    Some(text.trim().to_string()).filter(|t| !t.is_empty() && !starts_with_ignore_case(t, RESOURCE))
}

/// «Microsoft.Xbox.TCUI» → «Xbox TCUI»: quién la hace ya se dice al lado.
pub(crate) fn readable(raw: &str) -> String {
    let own = raw.split_once('.').map(|(_, r)| r).filter(|r| r.len() > 2 && r.starts_with(char::is_alphabetic)).unwrap_or(raw);
    own.replace(['.', '_'], " ")
}

/// Muchas firman con un código («24803D75-212C-…») que no dice nada a nadie.
fn is_code(s: &str) -> bool {
    s.len() == 36 && s.bytes().enumerate().all(|(i, b)| if matches!(i, 8 | 13 | 18 | 23) { b == b'-' } else { b.is_ascii_hexdigit() })
}

/// La app con lo que dice de sí misma. La que no se abre desde el menú Inicio es una pieza de otras.
pub(crate) fn describe(p: &Platform, app: StoreApp) -> Program {
    let m = read_manifest(p, app.install_location.as_deref());
    let piece = app.app_id.is_none()
        && match &m {
            Some(m) => m.opens.is_none(),
            None => app.in_start == Some(false),
        };
    let m = m.unwrap_or_default();
    let id = app.app_id.clone().or_else(|| m.opens.map(|o| format!("{}!{o}", app.family_name)));
    let (shown, own) = (app.display_name.clone().filter(|n| !n.trim().is_empty()), words(p, &app, m.name));
    let name = if app.opens_several { own.or(shown) } else { shown.or(own) }.unwrap_or_else(|| readable(&app.name));
    let publisher = words(p, &app, m.publisher).or_else(|| app.publisher.clone().filter(|s| !is_code(s)));
    Program { name, publisher, is_runtime: piece, display_icon: id.map(|i| format!("{APPS_FOLDER}{i}")), ..program(app) }
}

/// La app tal como la da Windows, sin mirar nada más.
pub(crate) fn program(a: StoreApp) -> Program {
    let name = a.display_name.clone().filter(|n| !n.trim().is_empty()).unwrap_or_else(|| a.name.clone());
    Program {
        id: format!("store:{}", a.full_name),
        is_runtime: false,
        name,
        publisher: a.publisher,
        version: a.version,
        install_location: a.install_location.map(|l| winpath::clean(&l)).filter(|l| !l.is_empty()),
        uninstall_string: None,
        quiet_uninstall_string: None,
        display_icon: None,
        install_date: None,
        estimated_size: None,
        registry_key: None,
        msi_product_code: None,
        installer: InstallerKind::Unknown,
        source: ProgramSource::Store,
        is_broken: false,
        store: Some(StoreInfo { full_name: a.full_name, family_name: a.family_name }),
        website: None,
        epic: None,
    }
}

/// La carpeta en la que está. Solo para medirla y saber si está abierta: quien la quita es Windows.
pub(crate) fn home(p: &Platform, prog: &Program) -> Option<String> {
    let dir = prog.install_location.as_deref().filter(|_| prog.is_store())?;
    let e = p.fs.stat(dir).filter(|e| e.is_dir)?;
    // Los juegos de Xbox están en `C:\XboxGames`, y aquí solo hay un enlace.
    let real = if e.is_link { p.fs.real_path(dir)? } else { dir.to_string() };
    (winpath::depth(&real) >= 1).then_some(real)
}

pub(crate) const FAR: &str = "guarda lo suyo en otro disco y ahora no se puede leer. Conéctalo y vuelve a intentarlo";

/// ¿Es `link` uno de los enlaces que deja Windows en la carpeta de una app que vive en otro disco? Lleva a la misma
/// carpeta de allí. Lo que haya detrás de los demás no lo borra Windows, y no se sigue.
pub(crate) fn is_away(link: &str, real: &str) -> bool {
    let (link, real) = (winpath::norm(link), winpath::norm(real));
    // De `d:\wpsystem\s-1-5-…\appdata\local\packages\app\localstate`, lo de detrás de la cuenta.
    let own = real.splitn(4, '\\').nth(3).filter(|own| is_far(&real) && own.split('\\').count() == 5);
    own.is_some_and(|own| link.strip_suffix(own).is_some_and(|d| d.ends_with('\\')))
}

/// ¿Es de lo que guardan en otro disco las apps que viven en él?
pub(crate) fn is_far(path: &str) -> bool {
    let n = winpath::norm(path);
    let mut parts = n.split('\\').skip(1);
    parts.next() == Some("wpsystem") && parts.skip(1).take(3).eq(["appdata", "local", "packages"])
}

/// A dónde lleva un enlace de esos.
pub(crate) fn away(fs: &(impl FileSystem + ?Sized), link: &str) -> Option<String> {
    let own = winpath::norm(link).contains(r"\appdata\local\packages\");
    fs.real_path(link).filter(|real| own && is_away(link, real))
}

/// Los enlaces que tiene la carpeta de una app que vive en otro disco, y a dónde llevan.
fn all_away(p: &Platform, dir: &str) -> Vec<(String, String)> {
    p.fs.list_dir(dir).into_iter().filter(|e| e.is_link).filter_map(|e| Some((away(&*p.fs, &e.path)?, e.path))).map(|(real, link)| (link, real)).collect()
}

/// La carpeta que tiene en otro disco la app que guarda lo suyo en `dir`.
pub(crate) fn far(p: &Platform, dir: &str) -> Option<String> {
    all_away(p, dir).first().and_then(|(_, real)| winpath::parent(real))
}

/// ¿Guarda algo en un disco que no está puesto o no se deja leer?
pub(crate) fn out_of_reach(p: &Platform, dir: &str) -> bool {
    // La carpeta que falta junto a las demás de la app ya no guarda nada: es el disco, y no está.
    let empty = |real: &str| p.fs.missing(real) && winpath::parent(real).is_some_and(|app| p.fs.exists(&app));
    all_away(p, dir).iter().any(|(link, real)| p.fs.try_list_dir(link).is_err() && !empty(real))
}

/// Lo que ocupa. `None` si no se puede mirar.
pub(crate) fn size(p: &Platform, prog: &Program) -> Option<u64> {
    home(p, prog).map(|d| p.fs.dir_size(&d)).filter(|b| *b > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn los_enlaces_de_las_que_viven_en_otro_disco() {
        const FAR: &str = r"D:\WpSystem\S-1-5-21-7-1001\AppData\Local\Packages\Notas_abc\LocalState";
        const HERE: &str = r"C:\Users\Ana\AppData\Local\Packages\Notas_abc\LocalState";
        assert!(is_away(HERE, FAR) && is_away(&HERE.to_uppercase(), FAR) && is_far(FAR));
        for (link, real) in [
            (HERE, FAR.replace("Notas_abc", "Otra_abc")),
            (HERE, FAR.replace("LocalState", "RoamingState")),
            (HERE, FAR.replace("WpSystem", "Mio")),
            (HERE, FAR.replace(r"D:\", r"D:\x\")),
            (HERE, r"C:\Windows\System32\config".to_string()),
            (HERE, HERE.to_string()),
            (&HERE[..HERE.len() - 11], FAR[..FAR.len() - 11].to_string()),
            (r"C:\Mio\LocalState", FAR.to_string()),
            (&HERE.replace(r"\AppData", r"\XAppData"), FAR.to_string()),
        ] {
            assert!(!is_away(link, &real), "{link} → {real}");
        }
        for path in [r"D:\WpSystem", r"D:\WpSystem\S-1-5-21-7-1001\AppData\Local\Otra", r"C:\x\WpSystem\S-1\AppData\Local\Packages\a", ""] {
            assert!(!is_far(path), "{path}");
        }
    }

    /// Recortes de fichas de verdad.
    const CALCULATOR: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<Package xmlns="http://schemas.microsoft.com/appx/manifest/foundation/windows10" IgnorableNamespaces="uap mp">
  <Identity Name="Microsoft.WindowsCalculator" Publisher="CN=Microsoft Corporation" Version="11.2502.2.0" ProcessorArchitecture="x64" />
  <Properties>
    <DisplayName>ms-resource:AppStoreName</DisplayName>
    <PublisherDisplayName>Microsoft Corporation</PublisherDisplayName>
    <Logo>Assets\CalculatorStoreLogo.png</Logo>
  </Properties>
  <!-- <Application Id="Vieja"><uap:VisualElements DisplayName="x" /></Application> -->
  <Applications>
    <Application Id="App" Executable="CalculatorApp.exe" EntryPoint="CalculatorApp.App">
      <uap:VisualElements DisplayName="ms-resource:AppName" Square44x44Logo="Assets\CalculatorAppList.png" BackgroundColor="transparent">
        <uap:DefaultTile Wide310x150Logo="x.png" />
      </uap:VisualElements>
    </Application>
  </Applications>
</Package>"#;
    const CODEC: &str = r#"<Package><Properties><DisplayName>Webp Image Extensions</DisplayName><PublisherDisplayName>Microsoft &amp; Co</PublisherDisplayName></Properties>
  <Applications><Application Id="App" Executable="codec.exe"><uap:VisualElements DisplayName="Webp"
      AppListEntry = 'none' Description="AppListEntry=&quot;default&quot;"/></Application></Applications></Package>"#;
    const TWO: &str = r#"<Package><Properties><DisplayName>Dos</DisplayName></Properties><Applications>
  <Application Id="Host"><uap3:VisualElements AppListEntry="none"/></Application>
  <Application StartPage="x.html" Id="Principal"><uap3:VisualElements AppListEntry="default"/></Application></Applications></Package>"#;

    #[test]
    fn lee_las_fichas() {
        let m = manifest(CALCULATOR.as_bytes()).unwrap();
        assert_eq!((m.name.as_deref(), m.publisher.as_deref(), m.opens.as_deref()), (Some("ms-resource:AppStoreName"), Some("Microsoft Corporation"), Some("App")));
        let m = manifest(CODEC.as_bytes()).unwrap();
        assert_eq!((m.name.as_deref(), m.publisher.as_deref(), m.opens), (Some("Webp Image Extensions"), Some("Microsoft & Co"), None));
        assert_eq!(manifest(TWO.as_bytes()).unwrap().opens.as_deref(), Some("Principal"));
        // Un paquete de idioma no lleva ninguna aplicación.
        let m = manifest(b"\xEF\xBB\xBF<Package><Properties><DisplayName>Idioma</DisplayName></Properties></Package>").unwrap();
        assert_eq!((m.name.as_deref(), m.opens), (Some("Idioma"), None));
        for bad in [&b""[..], b"<html>", b"<Package><Properties>", b"\xff\xfe\x00", b"<!-- <Properties></Properties>"] {
            assert_eq!(manifest(bad), None);
        }
    }

    #[test]
    fn atributos() {
        assert_eq!(attribute(r#" AppId="no" Id="si""#, "Id").as_deref(), Some("si"));
        assert_eq!(attribute(" Id = 'a&amp;b' ", "Id").as_deref(), Some("a&b"));
        for none in ["", " Id", " Id=", " Id=x", r#" Id="sin cerrar"#, r#"Otro="Id""#] {
            assert_eq!(attribute(none, "Id"), None, "{none}");
        }
    }

    #[test]
    fn nombres_que_se_leen() {
        assert_eq!(readable("Microsoft.Xbox.TCUI"), "Xbox TCUI");
        assert_eq!(readable("Microsoft.XboxSpeechToTextOverlay"), "XboxSpeechToTextOverlay");
        assert_eq!(readable("5319275A.WhatsAppDesktop"), "WhatsAppDesktop");
        assert_eq!(readable("SinPuntos"), "SinPuntos");
        assert_eq!(readable("Acme.2"), "Acme 2");
        assert!(is_code("24803D75-212C-471A-BC57-9EF86AB91435") && !is_code("Microsoft Corporation") && !is_code("24803D75-212C-471A-BC57-9EF86AB9143Z"));
    }
}
