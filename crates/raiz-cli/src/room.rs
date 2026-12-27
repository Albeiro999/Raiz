//! `raiz-cli room`: qué quitar de un disco para hacer sitio. Solo lo propone.

use std::sync::atomic::Ordering;

use anyhow::{Result, bail};
use raiz_core::room::{CRUMBS, Known, Offer, Thing};
use raiz_core::text;
use serde_json::json;

use crate::Ctx;
use crate::disk::{measure, pick};
use crate::fmt::{pad, truncate};

/// Los programas que sí se usan, y los demás que Raíz no puede elegir: los mayores bastan.
const BIGGEST: usize = 10;
/// Con esto, una fila cabe en una ventana de 120 columnas.
const NAME: usize = 32;
const BYTES: usize = 17;

fn key(t: &Thing) -> &'static str {
    match t {
        Thing::Temp => "temp",
        Thing::Caches => "caches",
        Thing::Kept => "kept",
        Thing::Bin => "bin",
        Thing::Gone => "gone",
        Thing::Maybe(_) => "maybe",
        Thing::Setups => "setups",
        Thing::Idle(_) => "idle",
        Thing::Used(_) => "used",
    }
}

/// `free`: los gigas que se quieren tener libres.
pub(crate) fn cmd_room(cx: &Ctx, unit: Option<&str>, free: Option<u64>, json: bool) -> Result<()> {
    let e = &cx.engine;
    let drive = pick(cx.lang, e.drives(), unit)?;
    let (unit, size) = (drive.root.trim_end_matches('\\'), |b: u64| cx.size(b));
    let goal = free.map(|n| n.saturating_mul(1 << 30));
    // Antes de medir, que puede llevar minutos.
    if let (Some(n), true) = (free, goal.is_some_and(|goal| goal > drive.total)) {
        bail!("{}", cx.lang.fill("En {} caben {}: no puede tener {} GB libres.", "{} holds {}: it can't have {} GB free.", &[&unit, &size(drive.total), &n]));
    }
    let (g, programs) = measure(cx, &drive, json)?;
    let free = g.drive.free;
    let go = || if cx.cancel.load(Ordering::SeqCst) { Err(cx.cancelled()) } else { Ok(()) };
    let junk = e.junk(&|_| {});
    go()?;
    let gone = e.orphans(&|_| {});
    go()?;
    let mut room = e.room(g, &Known { programs: &programs, junk: &junk, gone: &gone, permanent: false });
    go()?;
    // Sin decir cuánto, todo lo que puede elegir Raíz.
    let enough = room.choose(goal.map_or(u64::MAX, |goal| goal.saturating_sub(free))) || goal.is_none();
    let ((now, later), after) = (room.gain(), room.preview().drive.free);
    let list: Vec<(&Offer, (u64, u64))> = room.offers().iter().zip(room.shares()).collect();
    let text = |o: &Offer| text::offer_text(cx.lang, o, &programs);
    if json {
        let list: Vec<_> = list.iter().map(|(o, (now, later))| {
            let id = if let Thing::Idle(id) | Thing::Used(id) = &o.thing { Some(id) } else { None };
            json!({ "what": key(&o.thing), "id": id, "name": text(o).0, "now": now, "later": later, "days": o.days, "here": o.here, "ticked": o.ticked })
        }).collect();
        // El disco, como estaba al medirlo: es de donde salen las demás cifras.
        return cx.json(&json!({ "drive": room.ground().drive, "goal": goal, "enough": enough, "free_after": after, "later": later, "kept": room.kept(), "offers": list }));
    }

    cx.say(&cx.lang.fill("{} tiene {} libres.", "{} has {} free.", &[&unit, &size(free)]));
    // Lo que se queda guardado no se gana en el momento: va entre paréntesis.
    let aside = |(now, later): (u64, u64)| later >= CRUMBS || now == 0;
    let row = |(o, bytes): &(&Offer, (u64, u64))| {
        let ((name, note), (now, later)) = (text(o), *bytes);
        let bytes = [(now > 0).then(|| size(now)), aside(*bytes).then(|| format!("({})", size(later)))].into_iter().flatten().collect::<Vec<_>>().join(" ");
        format!("  {} {} {} {note}", if o.ticked { "[x]" } else { "[ ]" }, pad(&truncate(&name, NAME), NAME), pad(&bytes, BYTES)).trim_end().to_string()
    };
    let (used, first): (Vec<_>, Vec<_>) = list.iter().partition(|(o, _)| matches!(o.thing, Thing::Used(_)));
    for (title, list) in [("", first), (cx.t("Los demás programas:", "The other programs:"), used)] {
        if list.is_empty() {
            continue;
        }
        cx.say("");
        if !title.is_empty() {
            cx.say(title);
        }
        let most = if title.is_empty() { list.len() } else { BIGGEST };
        list.iter().take(most).for_each(|o| cx.say(&row(o)));
        if list.len() > most {
            cx.say(&format!("  {}", cx.lang.fill("y {} más", "and {} more", &[&cx.lang.number((list.len() - most) as u64)])));
        }
    }
    cx.say("");
    if now > 0 {
        cx.say(&cx.lang.fill("Con lo marcado, {} tendrá {} libres.", "With what is ticked, {} will have {} free.", &[&unit, &size(after)]));
    } else if goal.is_none() {
        cx.say(cx.t("Raíz no marca nada por su cuenta: elige tú.", "Raíz ticks nothing on its own: the choice is yours."));
    } else if enough {
        cx.say(cx.t("No hace falta quitar nada.", "There is no need to remove anything."));
    }
    if let Some(goal) = goal.filter(|_| !enough) {
        cx.say(&cx.lang.fill("Faltan {} para llegar a {}: eso tienes que elegirlo tú.", "{} short of {}: the rest is for you to choose.", &[&size(goal.saturating_sub(after)), &size(goal)]));
    }
    if later >= CRUMBS {
        cx.say(&cx.lang.fill("Al vaciar lo guardado por si acaso, {} más.", "When you empty what is kept just in case, {} more.", &[&size(later)]));
    }
    if list.iter().any(|(_, bytes)| aside(*bytes)) {
        cx.say(cx.t("Entre paréntesis, lo que se queda guardado por si acaso: ese sitio se gana al vaciarlo.", "In brackets, what is kept just in case: you gain that space when you empty it."));
    }
    cx.say("");
    // Con qué se quita lo que marca Raíz. Las cachés se llevan también lo que ya no sirve.
    let has = |thing: Thing| room.ticked().any(|o| o.thing == thing);
    let how = [
        (has(Thing::Caches), "clean --caches".to_string()),
        (has(Thing::Temp) && !has(Thing::Caches), "clean".into()),
        // Solo lo que se ha contado: lo que tiene cosas del usuario no está.
        (has(Thing::Kept), format!("quarantine delete {}", room.kept().join(" "))),
        (room.ticked().any(|o| matches!(o.thing, Thing::Idle(_))), cx.t("uninstall <programa>", "uninstall <program>").into()),
    ];
    if now == 0 {
        cx.say(cx.t("Esta orden no quita nada: solo hace la cuenta.", "This command removes nothing: it only does the sums."));
        return Ok(());
    }
    cx.say(cx.t("Esta orden no quita nada. Lo marcado se quita desde la ventana, en Disco, o así:", "This command removes nothing. Remove what is ticked from the window, in Disk, or like this:"));
    how.iter().filter(|(on, _)| *on).for_each(|(_, how)| cx.say(&format!("  raiz-cli {how}")));
    Ok(())
}

#[cfg(test)]
mod tests {
    use raiz_core::engine::Engine;
    use raiz_core::text::Lang;
    use serde_json::Value;

    use crate::tests::exec;

    fn json(args: &[&str]) -> Value {
        let (r, out) = exec(&Engine::demo(), Lang::Es, "", args);
        r.unwrap();
        serde_json::from_str(&out).unwrap_or_else(|e| panic!("{e}: {out}"))
    }

    fn sum(v: &Value, what: &str) -> u64 {
        v["offers"].as_array().unwrap().iter().filter(|o| o["ticked"] == true).map(|o| o[what].as_u64().unwrap()).sum()
    }

    /// Lo marcado, sin repetir.
    fn ticked(v: &Value) -> Vec<String> {
        let mut out: Vec<String> = v["offers"].as_array().unwrap().iter().filter(|o| o["ticked"] == true).map(|o| o["what"].as_str().unwrap().into()).collect();
        out.dedup();
        out
    }

    #[test]
    fn sin_decir_cuanto_marca_todo_lo_que_no_se_usa() {
        let v = json(&["room", "C:", "--json"]);
        assert_eq!((v["goal"].clone(), v["enough"].clone(), ticked(&v)), (Value::Null, true.into(), ["temp", "caches", "idle"].map(String::from).to_vec()));
        assert_eq!(v["free_after"].as_u64().unwrap(), v["drive"]["free"].as_u64().unwrap() + sum(&v, "now"));
        // De los programas dice también de hace cuántos días es lo que hay en el disco.
        for o in v["offers"].as_array().unwrap() {
            assert_eq!(o["here"].is_i64(), ["idle", "used"].contains(&o["what"].as_str().unwrap()), "{o}");
        }
    }

    #[test]
    fn marca_hasta_llegar_y_las_cifras_cuadran() {
        let free = json(&["room", "C:", "--json"])["drive"]["free"].as_u64().unwrap();
        let goal = (free >> 30) + 5;
        let v = json(&["room", "C:", "--free", &goal.to_string(), "--json"]);
        assert_eq!(v["enough"], true, "{v:#}");
        let after = v["free_after"].as_u64().unwrap();
        assert!(after >= goal << 30 && after == free + sum(&v, "now") && v["later"].as_u64().unwrap() == sum(&v, "later"), "{v:#}");
        // Lo que tiene que elegir el usuario no se marca nunca.
        let v = json(&["room", "C:", "--free", "400", "--json"]);
        assert_eq!((v["enough"].clone(), ticked(&v)), (false.into(), ["temp", "caches", "idle"].map(String::from).to_vec()));
        // Lo que no cabe en el disco no se puede pedir.
        for n in ["477", "18446744073709551615"] {
            let (r, out) = exec(&Engine::demo(), Lang::Es, "", &["room", "C:", "--free", n, "--json"]);
            assert!(r.unwrap_err().to_string().contains(&format!("no puede tener {n} GB libres")) && out.is_empty());
        }
    }

    #[test]
    fn el_texto_dice_cuanto_habra_y_que_no_quita_nada() {
        for (lang, said) in [(Lang::Es, ["tiene", "tendrá", "Faltan 26,5 GB para llegar a 100 GB", "Entre paréntesis", "Esta orden no quita nada"]), (Lang::En, ["has", "will have", "26.5 GB short of 100 GB", "In brackets", "This command removes nothing"])] {
            let (r, out) = exec(&Engine::demo(), lang, "", &["room", "--free", "100"]);
            r.unwrap();
            assert!(said.iter().all(|s| out.contains(s)) && out.contains("[x]") && !out.contains("{}"), "{out}");
            // Dice con qué se quita lo marcado, y de Spotify, lo que se gana ahora y lo que se queda guardado.
            assert!(out.contains("raiz-cli clean --caches\n  raiz-cli uninstall <progra") && out.lines().any(|l| l.contains("Spotify") && l.contains(" 280 MB (4")), "{out}");
        }
        let (_, out) = exec(&Engine::demo(), Lang::Es, "", &["room", "--free", "70"]);
        assert!(out.contains("tendrá") && !out.contains("Faltan"), "{out}");
    }

    /// Lo guardado que se cuenta es lo que se dice que hay que vaciar, y la orden vale tal cual.
    #[test]
    fn dice_que_guardado_ha_contado() {
        let e = Engine::demo();
        let run = |args: &[&str]| {
            let (r, out) = exec(&e, Lang::Es, "", args);
            r.unwrap();
            out
        };
        let room = || serde_json::from_str::<Value>(&run(&["room", "C:", "--json"])).unwrap();
        assert_eq!(room()["kept"], serde_json::json!([]));
        // Hollow Grove deja partidas: lo suyo no se vacía así.
        for name in ["Spotify", "Discord", "Hollow Grove"] {
            run(&["uninstall", name, "--yes", "--force"]);
        }
        let ids: Vec<String> = serde_json::from_value(room()["kept"].clone()).unwrap();
        let all = e.records();
        assert!(ids.len() == 2 && ids.iter().all(|id| all.iter().any(|r| r.id == *id && r.program_name != "Hollow Grove")), "{ids:?}");
        let text = run(&["room", "C:"]);
        let order = text.lines().find_map(|l| l.trim().strip_prefix("raiz-cli quarantine delete ")).unwrap_or_else(|| panic!("{text}"));
        assert_eq!(order.split(' ').collect::<Vec<_>>(), ids);
        run(&[&["quarantine", "delete"], &order.split(' ').collect::<Vec<_>>()[..]].concat());
        assert_eq!(room()["kept"], serde_json::json!([]));
    }

    /// Sin nada que marcar por su cuenta no se dice que no haga falta: hay más donde elegir.
    #[test]
    fn si_no_puede_marcar_nada_lo_dice() {
        let e = Engine::demo();
        exec(&e, Lang::Es, "", &["uninstall", "Vastlands of Oru", "--yes", "--force"]).0.unwrap();
        for (lang, said, not) in [(Lang::Es, "Raíz no marca nada por su cuenta: elige tú.", "No hace falta"), (Lang::En, "Raíz ticks nothing on its own: the choice is yours.", "no need")] {
            let (r, out) = exec(&e, lang, "", &["room", "D:"]);
            r.unwrap();
            assert!(out.contains("[ ] Neon Caravan") && !out.contains("[x]") && out.contains(said) && !out.contains(not), "{out}");
        }
        // Con una meta que ya se cumple, sí.
        let (r, out) = exec(&e, Lang::Es, "", &["room", "D:", "--free", "1"]);
        r.unwrap();
        assert!(out.contains("No hace falta quitar nada."), "{out}");
    }

    /// `clean` borra lo mismo que se ha contado.
    #[test]
    fn clean_puede_con_las_caches_y_la_papelera() {
        let picked = |args: &[&str]| {
            let v = json(&[&["clean", "--json"], args].concat());
            let groups = v["groups"].as_array().unwrap().clone();
            assert!(groups.iter().all(|g| g["selected"] == false || g["busy"].is_null()), "{v:#}");
            groups.iter().filter(|g| g["selected"] == true).map(|g| g["kind"].as_str().unwrap().to_string()).collect::<Vec<_>>()
        };
        let (few, caches, bin) = (picked(&[]), picked(&["--caches"]), picked(&["--bin"]));
        assert!(!few.iter().any(|k| k.contains("Cache") && k != "DeliveryCache") && few.iter().all(|k| caches.contains(k) && bin.contains(k)));
        assert!(["BrowserCache", "AppCache", "GpuCache"].iter().all(|k| caches.contains(&k.to_string())) && !caches.contains(&"RecycleBin".to_string()), "{caches:?}");
        assert_eq!((bin.len(), bin.last().map(String::as_str)), (few.len() + 1, Some("RecycleBin")));
    }
}
