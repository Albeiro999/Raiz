//! Textos de la interfaz: los que comparte con la CLI (`raiz_core::text`) y los grupos de restos.
//!
//! El resto se escribe donde se usa, con sus dos idiomas juntos: `lang.pick("Quitar", "Remove")`.

use chrono::{DateTime, Utc};
use raiz_core::model::*;
use raiz_core::platform::POINT_RECENT;
pub use raiz_core::text::*;

/// Con mayúscula al empezar.
pub fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// Un fallo del motor dicho como una frase entera.
pub fn fail(lang: Lang, why: &str) -> String {
    ended(capital(reason(lang, why).trim()))
}

/// Por qué se desinstala sin el punto de restauración que se pidió.
pub fn no_restore_point(lang: Lang, why: &str) -> String {
    if why == POINT_RECENT {
        return lang.pick("No hace falta otro punto de restauración: Windows ya tiene uno de hace menos de un día.", "No new restore point is needed: Windows already has one less than a day old.").into();
    }
    ended(lang.fill("Sin punto de restauración: {}", "No restore point: {}", &[&reason(lang, why).trim()]))
}

pub fn at_restart(lang: Lang) -> &'static str {
    lang.pick("Algo estaba en uso: se quitará la próxima vez que reinicies Windows.", "Something was in use: it will be removed next time you restart Windows.")
}

/// Para qué sirve el punto de restauración, o por qué no puede haberlo.
pub fn restore_point_hint(lang: Lang, why: Option<&str>) -> String {
    match why {
        Some(why) => ended(lang.fill("Ahora no se puede: {}", "Not possible right now: {}", &[&reason(lang, why).trim()])),
        None => lang.pick("Tarda un minuto. Sirve para volver atrás todo Windows si algo sale mal.", "Takes a minute. It lets you roll back all of Windows if something goes wrong.").to_string(),
    }
}

/// «A y B», «A, B y 3 más». Nunca «y 1 más»: su nombre ocupa lo mismo.
pub fn some_names(lang: Lang, names: &[&str], max: usize) -> String {
    let max = if names.len() == max + 1 { max + 1 } else { max };
    let short: Vec<String> = names.iter().take(max).map(|n| crate::kit::truncate_chars(n, 40)).collect();
    let more = names.len().saturating_sub(max);
    match short.split_last() {
        Some((last, rest)) if more == 0 && !rest.is_empty() => lang.fill("{} y {}", "{} and {}", &[&rest.join(", "), last]),
        _ if more == 0 => short.concat(),
        _ => lang.fill("{} y {} más", "{} and {} more", &[&short.join(", "), &more]),
    }
}

/// «hoy» o «mañana»: lo guardado que caduca espera un día desde que se avisa.
pub fn leaving_day(lang: Lang, from: DateTime<Utc>) -> &'static str {
    let day = |t: DateTime<Utc>| t.with_timezone(&chrono::Local).date_naive();
    if day(from) <= day(Utc::now()) { lang.pick("hoy", "today") } else { lang.pick("mañana", "tomorrow") }
}

/// El aviso de que lo guardado de esos programas se va a borrar.
pub fn leaving(lang: Lang, names: &[&str], day: &str) -> String {
    lang.fill(
        "Desde {}, Raíz borrará al abrirse lo que guardó de {}. Si echas algo en falta, devuélvelo antes en Historial.",
        "From {} on, Raíz will delete what it kept from {} when it opens. If you miss anything, put it back in History first.",
        &[&day, &some_names(lang, names, 2)],
    )
}

/// Con su punto, si no acaba ya en algo que lo valga.
fn ended(text: String) -> String {
    if text.ends_with(['.', '!', '?', ')', '…']) { text } else { text + "." }
}

use crate::icons;
use crate::settings::LangPref;

/// Idioma según la preferencia; en automático, el del sistema.
pub fn resolve(pref: LangPref) -> Lang {
    match pref {
        LangPref::Es => Lang::Es,
        LangPref::En => Lang::En,
        LangPref::Auto => crate::sys::system_language().map_or(Lang::En, |l| Lang::from_tag(&l)),
    }
}

/// De un programa que ha aparecido: `when` es la última vez que se abrió Raíz sin él.
pub fn not_there(lang: Lang, when: DateTime<Utc>, now: DateTime<Utc>) -> String {
    match since_day(lang, when, now, true).as_str() {
        "hoy" | "today" => lang.pick("No estaba antes, cuando miraste hoy.", "It was not there when you looked earlier today.").into(),
        day => lang.fill("No estaba {}, la última vez que abriste Raíz.", "It was not there {}, the last time you opened Raíz.", &[&day]),
    }
}

/// Grupo de restos. El orden es el de aparición.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Category {
    /// Cosas del usuario: siempre aparte y sin marcar.
    Personal,
    Files,
    Shortcuts,
    Startup,
    Registry,
    Types,
    Traces,
}

impl Category {
    pub const ALL: [Category; 7] = [Category::Personal, Category::Files, Category::Shortcuts, Category::Startup, Category::Registry, Category::Types, Category::Traces];

    pub fn of(it: &Leftover) -> Category {
        if it.personal.is_some() { Category::Personal } else { Self::of_kind(it.kind) }
    }

    pub fn of_kind(kind: LeftoverKind) -> Category {
        use LeftoverKind::*;
        match kind {
            Folder | File => Category::Files,
            Shortcut => Category::Shortcuts,
            Startup | Service | ScheduledTask => Category::Startup,
            RegistryKey | RegistryValue | UninstallEntry | InstallerData | PathEntry | FirewallRule => Category::Registry,
            FileAssociation | ComObject | ShellExtension => Category::Types,
            Trace => Category::Traces,
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Category::Personal => icons::USER,
            Category::Files => icons::FOLDER,
            Category::Shortcuts => icons::LINK,
            Category::Startup => icons::POWER,
            Category::Registry => icons::TREE_STRUCTURE,
            Category::Types => icons::FILE,
            Category::Traces => icons::FOOTPRINTS,
        }
    }

    pub fn label(self, lang: Lang) -> &'static str {
        match self {
            Category::Personal => lang.pick("Cosas tuyas", "Your things"),
            Category::Files => lang.pick("Carpetas y archivos", "Folders and files"),
            Category::Shortcuts => lang.pick("Accesos directos", "Shortcuts"),
            Category::Startup => lang.pick("Lo que arranca solo", "Things that start on their own"),
            Category::Registry => lang.pick("Ajustes en Windows", "Settings in Windows"),
            Category::Types => lang.pick("Tipos de archivo y menús", "File types and menus"),
            Category::Traces => lang.pick("Rastros de uso", "Usage traces"),
        }
    }

    /// Una línea que explica qué son.
    pub fn hint(self, lang: Lang) -> &'static str {
        match self {
            Category::Personal => lang.pick("Raíz nunca las marca sola. Si las quitas, se guardan hasta que tú las borres.", "Raíz never ticks these. If you remove them, they are kept until you delete them."),
            Category::Files => lang.pick("Lo que ocupa sitio en el disco.", "What takes up disk space."),
            Category::Shortcuts => lang.pick("Iconos del menú Inicio y del escritorio que ya no abren nada.", "Start menu and desktop icons that no longer open anything."),
            Category::Startup => lang.pick("Servicios, tareas y programas que se abren con Windows.", "Services, tasks and programs that open with Windows."),
            Category::Registry => lang.pick("Lo que el programa dejó apuntado en el registro.", "What the program wrote in the registry."),
            Category::Types => lang.pick("«Abrir con…» y opciones del botón derecho.", "“Open with…” and right-click options."),
            Category::Traces => lang.pick("Notas que guarda Windows sobre programas que se usaron.", "Notes Windows keeps about programs that were used."),
        }
    }
}

/// La letra («D:») de una carpeta que no está en el disco de Windows.
pub fn other_drive(system: &str, location: Option<&str>) -> Option<String> {
    let d = location?.get(..2)?;
    let letter = d.ends_with(':') && d.as_bytes()[0].is_ascii_alphabetic();
    (letter && !system.get(..2).is_some_and(|s| s.eq_ignore_ascii_case(d))).then(|| d.to_ascii_uppercase())
}

/// En qué disco se ha ganado el sitio, según dónde estaban los programas. Sin saberlo, «en tu disco».
pub fn won_on<'a>(lang: Lang, system: &str, locations: impl IntoIterator<Item = Option<&'a str>>) -> String {
    let all: Vec<Option<&str>> = locations.into_iter().collect();
    let drives: Vec<Option<String>> = all.iter().map(|l| other_drive(system, *l)).collect();
    // Los discos que se conocen: el de Windows es uno más.
    let known: std::collections::BTreeSet<String> = all.iter().zip(&drives).filter_map(|(l, d)| d.clone().or_else(|| l.filter(|l| l.get(..2).is_some_and(|x| system.get(..2).is_some_and(|s| s.eq_ignore_ascii_case(x)))).map(|_| system[..2].to_ascii_uppercase()))).collect();
    match drives.first() {
        _ if known.len() > 1 => lang.pick("entre tus discos", "across your drives").to_string(),
        Some(Some(d)) if drives.iter().all(|x| x.as_deref() == Some(d)) => lang.fill("en el disco {}", "on drive {}", &[d]),
        _ => lang.pick("en tu disco", "on your disk").to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_disco_en_el_que_se_gana() {
        let on = |l: &[Option<&str>]| won_on(Lang::Es, r"C:\", l.iter().copied());
        assert_eq!(other_drive(r"C:\", Some(r"d:\Juegos\x")).as_deref(), Some("D:"));
        for none in [None, Some(r"c:\Archivos"), Some(r"\\nas\x"), Some("")] {
            assert_eq!(other_drive(r"C:\", none), None);
        }
        assert_eq!(on(&[Some(r"D:\a")]), "en el disco D:");
        assert_eq!(on(&[Some(r"D:\a"), Some(r"d:\b")]), "en el disco D:");
        assert_eq!(on(&[Some(r"D:\a"), Some(r"E:\b")]), "entre tus discos");
        assert_eq!(on(&[Some(r"D:\a"), Some(r"C:\b")]), "entre tus discos");
        for unsure in [&[None][..], &[Some(r"C:\a")], &[Some(r"D:\a"), None], &[]] {
            assert_eq!(on(unsure), "en tu disco", "{unsure:?}");
        }
        assert_eq!(won_on(Lang::En, r"C:\", [Some(r"D:\a")]), "on drive D:");
    }

    #[test]
    fn desde_cuando_no_estaba() {
        let now = "2026-12-27T12:00:00Z".parse().unwrap();
        let say = |days| [Lang::Es, Lang::En].map(|l| not_there(l, now - chrono::Duration::days(days), now));
        assert_eq!(say(7), ["No estaba el 20 de diciembre, la última vez que abriste Raíz.", "It was not there on December 20, the last time you opened Raíz."]);
        assert_eq!(say(372), ["No estaba el 20/12/2025, la última vez que abriste Raíz.", "It was not there on 20 Dec 2025, the last time you opened Raíz."]);
        assert_eq!(say(1), ["No estaba ayer, la última vez que abriste Raíz.", "It was not there yesterday, the last time you opened Raíz."]);
        assert_eq!(say(0), ["No estaba antes, cuando miraste hoy.", "It was not there when you looked earlier today."]);
    }

    #[test]
    fn varios_nombres_en_una_frase() {
        let say = |names: &[&str]| [some_names(Lang::Es, names, 2), some_names(Lang::En, names, 2)];
        assert_eq!(say(&["A"]), ["A", "A"]);
        assert_eq!(say(&["A", "B"]), ["A y B", "A and B"]);
        assert_eq!(say(&["A", "B", "C"]), ["A, B y C", "A, B and C"]);
        assert_eq!(say(&["A", "B", "C", "D"]), ["A, B y 2 más", "A, B and 2 more"]);
        let (now, day) = (Utc::now(), chrono::Duration::hours(24));
        // Lo que ya tocaba (Raíz lleva días abierta) también es «hoy».
        assert_eq!([now - day * 3, now, now + day].map(|t| leaving_day(Lang::Es, t)), ["hoy", "hoy", "mañana"]);
        assert!(leaving(Lang::En, &["A", "B"], leaving_day(Lang::En, now)).starts_with("From today on, Raíz will delete what it kept from A and B "));
    }
}
