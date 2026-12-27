//! Brotes nuevos: qué programas han aparecido desde la última vez que se abrió Raíz.
//!
//! Ante la duda, un programa NO es nuevo.

use std::collections::{HashMap, HashSet};
use std::io;
use std::sync::Mutex;

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use crate::history::{self, Fate};
use crate::model::Program;
use crate::platform::Platform;
use crate::{engine, epic, winpath};

const FILE: &str = "programs.json";
const BROKEN: &str = "programs.dañado.json";
/// Cuánto sigue siendo nuevo desde que se vio.
const DAYS: i64 = 14;

static LOCK: Mutex<()> = Mutex::new(());

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct State {
    /// La última vez que se miró.
    seen: Option<DateTime<Utc>>,
    known: Vec<Known>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Known {
    id: String,
    /// El nombre sin versión ni arquitectura.
    name: String,
    /// De las apps de la Store: no cambia al actualizarse.
    family: Option<String>,
    new: Option<Sprout>,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
struct Sprout {
    /// Cuándo se vio por primera vez.
    found: DateTime<Utc>,
    /// La última vez que se miró y no estaba.
    before: DateTime<Utc>,
}

/// El nombre sin lo que cambia al actualizarse.
pub(crate) fn name_key(name: &str) -> String {
    let full = name.trim().to_lowercase();
    let noise = |w: &str| {
        let number = w.strip_prefix('v').unwrap_or(w);
        // Detrás de la versión puede ir lo que dice que aún no es la definitiva: 3.13.0rc1, 1.2.3a.
        let tail = number.trim_start_matches(|c: char| c.is_ascii_digit() || matches!(c, '.' | '-' | '_'));
        let early = number.contains('.') && matches!(tail.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.'), "a" | "b" | "rc" | "alpha" | "beta");
        !w.chars().any(char::is_alphanumeric)
            || (number.starts_with(|c: char| c.is_ascii_digit()) && (tail.is_empty() || early))
            || matches!(w, "x64" | "x86" | "x32" | "x86_64" | "amd64" | "arm64" | "64-bit" | "32-bit" | "64bit" | "32bit" | "bit" | "bits")
    };
    let words: Vec<&str> = full.split(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | '[' | ']' | ',')).filter(|w| !w.is_empty() && !noise(w)).collect();
    if words.is_empty() { full } else { words.join(" ") }
}

/// De qué lista sale: la de la Store o la de Epic pueden fallar enteras por su cuenta.
fn source(id: &str) -> &str {
    match id.split_once(':') {
        Some((s @ ("store" | "epic"), _)) => s,
        _ => "reg",
    }
}

fn known(p: &Program) -> Known {
    Known { id: p.id.clone(), name: name_key(&p.name), family: p.store.as_ref().map(|s| s.family_name.to_lowercase()), new: None }
}

/// Los ids de los nuevos y el día en que Raíz miró por última vez sin verlos.
pub(crate) fn check(p: &Platform, programs: &[Program], now: DateTime<Utc>) -> HashMap<String, DateTime<Utc>> {
    let none = HashMap::new;
    // Una lista vacía es que no se pudo leer: ni se mira ni se escribe.
    let Some(dir) = history::dir(p).filter(|_| !programs.is_empty()) else { return none() };
    let path = winpath::join(&dir, FILE);
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let old: Option<State> = match history::read(p, &path) {
        Ok(state) => state,
        Err(e) if e.kind() == io::ErrorKind::InvalidData => {
            let aside = winpath::join(&dir, BROKEN);
            let _ = p.fs.remove_file(&aside);
            let _ = p.fs.rename(&path, &aside);
            None
        }
        Err(_) => return none(),
    };
    let state = match old {
        None => State { seen: Some(now), known: programs.iter().map(known).collect() },
        Some(old) => State { seen: Some(now), known: compare(p, old, programs, now) },
    };
    let ids: HashSet<&str> = programs.iter().map(|q| q.id.as_str()).collect();
    let news = state.known.iter().filter(|k| ids.contains(k.id.as_str())).filter_map(|k| Some((k.id.clone(), k.new.filter(|n| n.before <= now)?.before))).collect();
    if let Ok(data) = serde_json::to_vec(&state) {
        // Si no se puede escribir, la próxima vez se vuelve a mirar desde lo de antes.
        let _ = p.fs.create_dir_all(&dir).and_then(|()| p.fs.write_atomic(&path, &data));
    }
    news
}

/// Lo que se sabe ahora, a partir de lo que se sabía.
fn compare(p: &Platform, old: State, programs: &[Program], now: DateTime<Utc>) -> Vec<Known> {
    // Un reloj que va unos minutos atrás no importa; con una fecha muy del futuro no se dice nada.
    let before = old.seen.filter(|t| *t <= now + Duration::days(1)).map(|t| t.min(now));
    let mut out: Vec<Known> = programs.iter().map(known).collect();
    let mut from: Vec<Option<usize>> = vec![None; out.len()];
    let mut taken = vec![false; old.known.len()];
    // Primero por su id; después lo que cambió de id al actualizarse.
    type Same = fn(&Known, &Known) -> bool;
    let ways: [Same; 3] = [|a, b| a.id == b.id, |a, b| a.family.is_some() && a.family == b.family, |a, b| a.name == b.name];
    for same in ways {
        for (i, k) in out.iter().enumerate() {
            if from[i].is_none()
                && let Some(j) = (0..old.known.len()).find(|&j| !taken[j] && same(&old.known[j], k))
            {
                (from[i], taken[j]) = (Some(j), true);
            }
        }
    }
    let mut restored: Option<HashSet<String>> = None;
    for i in 0..out.len() {
        let prog = &programs[i];
        let counts = !prog.is_runtime && !engine::is_self(prog);
        out[i].new = match from[i] {
            Some(j) => old.known[j].new,
            None => {
                let k = &out[i];
                let twin = old.known.iter().chain(&out[..i]).any(|o| o.name == k.name || (k.family.is_some() && o.family == k.family));
                // La primera vez que se lee la lista de Windows o la de la Store, lo que trae ya estaba.
                let listed = source(&k.id) == "epic" || old.known.iter().any(|o| source(&o.id) == source(&k.id));
                before.filter(|_| counts && !twin && listed).and_then(|before| {
                    // Lo que Raíz devolvió a su sitio no acaba de llegar.
                    let back = restored.get_or_insert_with(|| history::load(p).into_iter().filter(|e| e.fate == Fate::Restored).map(|e| name_key(&e.name)).collect());
                    (!back.contains(&k.name)).then_some(Sprout { found: now, before })
                })
            }
        }
        .filter(|n| counts && now.signed_duration_since(n.found) < Duration::days(DAYS) && n.found <= now + Duration::days(1));
    }
    // Lo que ya no está se olvida, salvo que falte de golpe todo lo de su lista, o el disco del juego.
    let present: HashSet<String> = out.iter().map(|k| source(&k.id).to_string()).collect();
    let noted = std::cell::LazyCell::new(|| epic::apps(p));
    let away = |k: &Known| !present.contains(source(&k.id)) || k.id.strip_prefix("epic:").is_some_and(|app| noted.contains(app));
    out.extend(old.known.into_iter().zip(taken).filter(|(k, taken)| !taken && away(k)).map(|(k, _)| k));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Engine;
    use crate::history::{EventKind, HistoryEvent};
    use crate::model::{ProgramSource, StoreInfo};

    /// La demo sin lo que ya sabe de sus programas.
    fn clean() -> Platform {
        let p = Engine::demo().p;
        p.fs.remove_file(&file(&p)).unwrap();
        p
    }

    fn file(p: &Platform) -> String {
        winpath::join(&history::dir(p).unwrap(), FILE)
    }

    fn day(n: i64) -> DateTime<Utc> {
        "2026-03-01T12:00:00Z".parse::<DateTime<Utc>>().unwrap() + Duration::days(n)
    }

    fn prog(id: &str, name: &str) -> Program {
        Program { id: format!("reg:{id}"), name: name.into(), ..Program::default() }
    }

    fn app(full: &str, family: &str, name: &str) -> Program {
        Program { id: format!("store:{full}"), name: name.into(), source: ProgramSource::Store, store: Some(StoreInfo { full_name: full.into(), family_name: family.into() }), ..Program::default() }
    }

    fn game(id: &str) -> Program {
        Program { id: format!("epic:{id}"), name: format!("Juego {id}"), source: ProgramSource::Epic, ..Program::default() }
    }

    fn ids(news: &HashMap<String, DateTime<Utc>>) -> Vec<&str> {
        let mut v: Vec<&str> = news.keys().map(String::as_str).collect();
        v.sort_unstable();
        v
    }

    #[test]
    fn el_ciclo_entero() {
        let p = clean();
        let (a, b) = (prog("a", "Alfa"), prog("b", "Beta"));
        assert!(check(&p, std::slice::from_ref(&a), day(0)).is_empty(), "la primera vez no hay brotes");
        let both = [a.clone(), b.clone()];
        assert_eq!(check(&p, &both, day(3)), HashMap::from([("reg:b".to_string(), day(0))]));
        for n in 1..=5 {
            assert_eq!(check(&p, &both, day(3 + n))["reg:b"], day(0), "la fecha no cambia");
        }
        assert_eq!(check(&p, &both, day(16)).len(), 1);
        assert!(check(&p, &both, day(17)).is_empty(), "a los 14 días ya no");
        assert!(check(&p, std::slice::from_ref(&a), day(20)).is_empty());
        assert_eq!(check(&p, &both, day(21))["reg:b"], day(20), "volvió: es nuevo");
    }

    #[test]
    fn el_nombre_sin_version_ni_arquitectura() {
        for (name, key) in [("Python 3.12.1 (64-bit)", "python"), ("7-Zip 23.01 (x64)", "7-zip"), ("Foo v2 - 2024 x86", "foo"), ("Mozilla Firefox (x64 es-ES)", "mozilla firefox es-es"), ("2048", "2048"), ("Notepad++", "notepad++"), ("Python 3.13.0rc1 (64-bit)", "python"), ("Foo v1.0.0-beta.2", "foo"), ("Bar 1.2.3a", "bar"), ("Estudio 2.5D", "estudio 2.5d")] {
            assert_eq!(name_key(name), key);
        }
    }

    #[test]
    fn una_actualizacion_no_es_un_brote() {
        let p = clean();
        let old = [prog("{1}", "Python 3.12.1 (64-bit)"), prog("fijo", "Nombre Viejo"), app("Acme.App_1.0_x64__h", "Acme.App_h", "Notas")];
        check(&p, &old, day(0));
        // Cambian el id, el nombre o la versión que lleva el id de la Store.
        let new = [prog("{2}", "Python 3.12.2 (64-bit)"), prog("fijo", "Nombre Nuevo"), app("Acme.App_2.0_x64__h", "Acme.App_h", "Notas Pro")];
        assert!(check(&p, &new, day(1)).is_empty());
    }

    #[test]
    fn el_segundo_con_el_mismo_nombre_no_es_nuevo() {
        let p = clean();
        let a = prog("a", "Cosa 1.0");
        check(&p, std::slice::from_ref(&a), day(0));
        assert!(check(&p, &[a.clone(), prog("b", "Cosa 2.0")], day(1)).is_empty());
        let news = check(&p, &[a, prog("c", "Otra (x86)"), prog("d", "Otra (x64)")], day(2));
        assert_eq!(ids(&news), ["reg:c"]);
    }

    #[test]
    fn una_actualizacion_de_un_brote_sigue_siendo_brote() {
        let p = clean();
        let a = prog("a", "Alfa");
        check(&p, std::slice::from_ref(&a), day(0));
        check(&p, &[a.clone(), prog("b1", "Beta 1.0")], day(2));
        assert_eq!(check(&p, &[a.clone(), prog("b2", "Beta 1.1")], day(5))["reg:b2"], day(0));
        // En la Store, aunque cambien el id y el nombre: vale la familia.
        let old = app("N_1", "N", "Notas");
        check(&p, &[a.clone(), old.clone(), app("Z_1", "Z", "Zeta")], day(6));
        check(&p, &[a.clone(), app("Z_1", "Z", "Zeta")], day(7));
        check(&p, &[a.clone(), old, app("Z_1", "Z", "Zeta")], day(8));
        assert!(check(&p, &[a.clone(), app("N_2", "N", "Notas Pro"), app("Z_1", "Z", "Zeta")], day(9)).contains_key("store:N_2"));
        // Y si resulta ser un componente, deja de serlo.
        assert!(check(&p, &[a, Program { is_runtime: true, ..app("N_2", "N", "Notas Pro") }], day(10)).is_empty());
    }

    #[test]
    fn ni_componentes_ni_raiz_ni_lo_devuelto() {
        let p = clean();
        let a = prog("a", "Alfa");
        check(&p, std::slice::from_ref(&a), day(0));
        let runtime = Program { is_runtime: true, ..prog("r", "Runtime") };
        let exe = std::env::current_exe().unwrap().to_string_lossy().into_owned();
        let me = Program { install_location: winpath::parent(&exe), ..prog("yo", "Raíz") };
        assert!(engine::is_self(&me), "la prueba no vale si no se reconoce");
        let event = |name: &str, fate| HistoryEvent { id: name.into(), when: day(0), kind: EventKind::Forced, name: name.into(), version: None, items: 1, uninstaller_bytes: 0, leftover_bytes: 1, record: None, fate };
        history::add(&p, event("Vuelto 1.0", Fate::Restored)).unwrap();
        history::add(&p, event("Quitado", Fate::Freed)).unwrap();
        let news = check(&p, &[a, runtime, me, prog("v", "Vuelto 1.1"), prog("q", "Quitado")], day(1));
        assert_eq!(ids(&news), ["reg:q"]);
    }

    #[test]
    fn si_falta_de_golpe_una_lista_entera_no_se_olvida() {
        for gone in [app("A_1", "A", "A"), game("g"), prog("w", "De Windows")] {
            let p = clean();
            let rest: Vec<Program> = [app("B_1", "B", "B"), game("h"), prog("x", "Equis")].into_iter().filter(|q| source(&q.id) != source(&gone.id)).collect();
            let all: Vec<Program> = rest.iter().cloned().chain([gone.clone()]).collect();
            check(&p, &all, day(0));
            assert!(check(&p, &rest, day(1)).is_empty());
            assert!(check(&p, &all, day(2)).is_empty(), "{}", gone.id);
        }
        // Si queda alguno de su lista, el que falta se olvida y al volver es nuevo.
        let p = clean();
        let all = [app("A_1", "A", "A"), app("B_1", "B", "B")];
        check(&p, &all, day(0));
        check(&p, &all[1..], day(1));
        assert_eq!(ids(&check(&p, &all, day(2))), ["store:A_1"]);
    }

    #[test]
    fn un_juego_en_un_disco_que_se_desenchufa_no_brota_al_volver() {
        let p = clean();
        let noted = epic::apps(&p).into_iter().next().unwrap();
        let (stays, away, gone) = (game("siempre"), game(&noted), game("quitado"));
        let all = [stays.clone(), away, gone];
        check(&p, &all, day(0));
        // El lanzador sigue teniendo apuntado uno de los dos que faltan.
        check(&p, &[stays], day(1));
        assert_eq!(ids(&check(&p, &all, day(2))), ["epic:quitado"]);
    }

    #[test]
    fn una_lista_de_la_store_que_fallo_la_primera_vez_no_brota_entera() {
        let p = clean();
        let a = prog("a", "Alfa");
        check(&p, std::slice::from_ref(&a), day(0));
        assert!(check(&p, &[a.clone(), app("A_1", "A", "A")], day(1)).is_empty());
        // El primer juego de Epic de alguien sí es nuevo.
        assert_eq!(ids(&check(&p, &[a, app("A_1", "A", "A"), game("g")], day(2))), ["epic:g"]);
    }

    #[test]
    fn con_una_lista_vacia_no_se_escribe() {
        let p = clean();
        assert!(check(&p, &[], day(0)).is_empty());
        assert!(!p.fs.exists(&file(&p)));
    }

    #[test]
    fn roto_se_aparta_y_lo_ilegible_no_se_pisa() {
        let p = clean();
        let a = [prog("a", "Alfa")];
        check(&p, &a, day(0));
        p.fs.write_file(&file(&p), b"{ roto").unwrap();
        assert!(check(&p, &[a[0].clone(), prog("b", "Beta")], day(1)).is_empty());
        let aside = winpath::join(&history::dir(&p).unwrap(), BROKEN);
        assert_eq!(p.fs.read_file(&aside, 100).unwrap(), b"{ roto");
        assert!(p.fs.read_file(&file(&p), 1000).unwrap().starts_with(b"{\"seen\""));
    }

    #[test]
    fn un_archivo_que_no_se_deja_leer_no_se_pisa() {
        let mut p = clean();
        let fs = std::sync::Arc::new(crate::mem::MemFs::new());
        // Está, pero no se puede leer.
        fs.add_dir(&history::dir(&p).unwrap(), std::time::SystemTime::now());
        fs.add_remote(&file(&p), 7, std::time::SystemTime::now());
        p.fs = fs.clone();
        assert!(check(&p, &[prog("a", "Alfa")], day(1)).is_empty());
        assert!(p.fs.exists(&file(&p)) && p.fs.read_file(&file(&p), 100).is_none(), "se ha escrito encima");
    }

    #[test]
    fn relojes_raros() {
        let p = clean();
        let both = [prog("a", "Alfa"), prog("b", "Beta")];
        // La fecha guardada es muy del futuro: no se dice nada.
        check(&p, &both[..1], day(100));
        assert!(check(&p, &both, day(1)).is_empty());
        // El reloj vuelve atrás después de ver un brote: no sale una fecha que aún no ha llegado.
        check(&p, &both[..1], day(2));
        assert_eq!(check(&p, &both, day(2) + Duration::hours(2)).len(), 1);
        assert!(check(&p, &both, day(2) - Duration::hours(1)).is_empty());
        assert!(check(&p, &both, day(-30)).is_empty());
    }

    #[test]
    fn la_demo_tiene_dos_brotes_de_hace_ocho_dias() {
        let e = Engine::demo();
        let mut all = e.programs();
        all.extend(e.store_programs());
        for _ in 0..2 {
            let news = e.news(&all);
            let mut names: Vec<&str> = all.iter().filter(|q| news.contains_key(&q.id)).map(|q| q.name.as_str()).collect();
            names.sort_unstable();
            assert!(names.len() == 2 && names[0].starts_with("Free PDF") && names[1].starts_with("WinRAR"), "{names:?}");
            assert!(news.values().all(|d| (Utc::now() - *d).num_days() == 8));
        }
    }
}
