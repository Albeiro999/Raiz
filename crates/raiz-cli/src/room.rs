//! `raiz-cli room`: qué quitar de un disco para hacer sitio. Solo lo propone.

use std::collections::HashMap;

use anyhow::Result;
use raiz_core::room::{self, Known, Offer, Thing};
use raiz_core::text;
use serde_json::json;

use crate::Ctx;
use crate::disk::measure;
use crate::fmt::{pad, truncate};

/// Los programas que sí se usan, y los demás que Raíz no puede elegir: los mayores bastan.
const BIGGEST: usize = 10;
const NAME: usize = 46;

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
    let (g, programs) = measure(cx, unit, json)?;
    let (procs, usage) = (e.processes(), e.usage_index());
    let stats: HashMap<_, _> = programs.iter().map(|p| (p.id.clone(), e.activity(p, &programs, &procs, &usage))).collect();
    let (junk, gone) = (e.junk(&|_| {}), e.orphans(&|_| {}));
    let mut offers = e.room(&g, &Known { programs: &programs, stats: &stats, junk: &junk, gone: &gone, permanent: false });
    let goal = free.map(|n| n.saturating_mul(1 << 30));
    let enough = goal.is_none_or(|goal| room::choose(&mut offers, goal.saturating_sub(g.drive.free)));
    let (now, later) = room::gain(&offers);
    let after = room::preview(&g, &offers).drive.free;
    let text = |o: &Offer| text::offer_text(cx.lang, o, &programs);
    if json {
        let list: Vec<_> = offers.iter().map(|o| {
            let id = if let Thing::Idle(id) | Thing::Used(id) = &o.thing { Some(id) } else { None };
            json!({ "what": key(&o.thing), "id": id, "name": text(o).0, "now": o.now, "later": o.later, "days": o.days, "ticked": o.ticked })
        }).collect();
        return cx.json(&json!({ "drive": g.drive, "goal": goal, "enough": enough, "free_after": after, "later": later, "offers": list }));
    }

    let unit = g.drive.root.trim_end_matches('\\');
    let size = |b: u64| cx.size(b);
    cx.say(&cx.lang.fill("{} tiene {} libres.", "{} has {} free.", &[&unit, &size(g.drive.free)]));
    let row = |o: &Offer| {
        let (name, note) = text(o);
        // Lo que se queda guardado no se gana en el momento.
        let bytes = if o.now > 0 { size(o.now) } else { format!("({})", size(o.later)) };
        format!("  {} {} {} {note}", if o.ticked { "[x]" } else { "[ ]" }, pad(&truncate(&name, NAME), NAME), pad(&bytes, 10)).trim_end().to_string()
    };
    let (used, first): (Vec<_>, Vec<_>) = offers.iter().partition(|o| matches!(o.thing, Thing::Used(_)));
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
    if let Some(goal) = goal {
        if now > 0 {
            cx.say(&cx.lang.fill("Con lo marcado, {} tendrá {} libres.", "With what is ticked, {} will have {} free.", &[&unit, &size(after)]));
        }
        if !enough {
            cx.say(&cx.lang.fill("Faltan {} para llegar a {}: eso tienes que elegirlo tú.", "{} short of {}: the rest is for you to choose.", &[&size(goal.saturating_sub(after)), &size(goal)]));
        } else if now == 0 {
            cx.say(cx.t("No hace falta quitar nada.", "There is no need to remove anything."));
        }
        if later > 0 {
            cx.say(&cx.lang.fill("Al vaciar lo guardado por si acaso, {} más.", "When you empty what is kept just in case, {} more.", &[&size(later)]));
        }
    }
    cx.say(cx.t("Entre paréntesis, lo que se queda guardado por si acaso: ese sitio se gana al vaciarlo.", "In brackets, what is kept just in case: you gain that space when you empty it."));
    cx.say(cx.t("Esta orden no quita nada: solo hace la cuenta.", "This command removes nothing: it only does the sums."));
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

    #[test]
    fn sin_decir_cuanto_no_marca_nada() {
        let v = json(&["room", "C:", "--json"]);
        assert_eq!((v["goal"].clone(), v["enough"].clone(), sum(&v, "now")), (Value::Null, true.into(), 0));
        assert_eq!(v["free_after"], v["drive"]["free"]);
        assert!(!v["offers"].as_array().unwrap().is_empty());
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
        let v = json(&["room", "C:", "--free", "100000", "--json"]);
        assert_eq!(v["enough"], false);
        assert!(v["offers"].as_array().unwrap().iter().all(|o| o["ticked"] == false || ["temp", "caches", "kept", "idle"].contains(&o["what"].as_str().unwrap())), "{v:#}");
    }

    #[test]
    fn el_texto_dice_cuanto_habra_y_que_no_quita_nada() {
        for (lang, said) in [(Lang::Es, ["tiene", "tendrá", "Esta orden no quita nada"]), (Lang::En, ["has", "will have", "This command removes nothing"])] {
            let (r, out) = exec(&Engine::demo(), lang, "", &["room", "--free", "100"]);
            r.unwrap();
            assert!(said.iter().all(|s| out.contains(s)) && out.contains("[x]") && !out.contains("{}"), "{out}");
        }
    }
}
