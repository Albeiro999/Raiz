//! `raiz-cli disk`: en qué se va un disco.

use std::io::IsTerminal;

use anyhow::{Result, bail};
use chrono::Utc;
use raiz_core::disk::{Ground, Layer, Stone};
use raiz_core::model::{Drive, Program};
use raiz_core::text::{self, Lang};
use serde_json::json;

use crate::Ctx;
use crate::fmt::{pad, truncate};

/// Lo que se enseña de cada capa.
const BIGGEST: usize = 5;
const BAR: u64 = 20;
/// La primera columna: el nombre de cada capa.
const NAME: usize = 31;

/// `C`, `c:` y `C:\` son la misma.
fn letter(unit: &str) -> String {
    unit.trim().trim_end_matches(['\\', '/']).trim_end_matches(':').to_uppercase()
}

/// La pedida o, sin pedir ninguna, la de Windows.
fn pick(lang: Lang, mut drives: Vec<Drive>, wanted: Option<&str>) -> Result<Drive> {
    if drives.is_empty() {
        bail!("{}", lang.pick("No se ha encontrado ningún disco.", "No drive was found."));
    }
    let Some(wanted) = wanted else { return Ok(drives.swap_remove(0)) };
    match drives.iter().position(|d| letter(&d.root) == letter(wanted)) {
        Some(i) => Ok(drives.swap_remove(i)),
        None => {
            let there = drives.iter().map(|d| d.root.trim_end_matches('\\')).collect::<Vec<_>>().join(", ");
            bail!("{}", lang.fill("No hay ningún disco «{}». Los que hay: {}.", "There is no drive “{}”. These are the ones there are: {}.", &[&wanted, &there]))
        }
    }
}

/// Mide un disco. Da también los programas, que es de quien son las carpetas.
pub(crate) fn measure(cx: &Ctx, unit: Option<&str>, json: bool) -> Result<(Ground, Vec<Program>)> {
    let e = &cx.engine;
    let drive = pick(cx.lang, e.drives(), unit)?;
    let mut programs = e.programs();
    programs.extend(e.store_programs());
    cx.watch_ctrlc();
    // Puede llevar minutos: se ve por dónde va.
    let (lang, live) = (cx.lang, !json && std::io::stderr().is_terminal());
    let show = |done: u64| {
        if live {
            eprint!("\r{} {done} % ", lang.pick("Midiendo…", "Measuring…"));
        }
    };
    show(0);
    let ground = e.ground(&drive, &programs, &cx.cancel, &|g| show(measured(&g)));
    if live {
        eprint!("\r{:40}\r", "");
    }
    ground.map(|g| (g, programs)).ok_or_else(|| cx.cancelled())
}

pub(crate) fn cmd_disk(cx: &Ctx, unit: Option<&str>, json: bool) -> Result<()> {
    let (ground, _) = measure(cx, unit, json)?;
    if json {
        return cx.json(&json!(ground));
    }
    for line in draw(cx.lang, &ground, cx.engine.p.sys.is_elevated()) {
        cx.say(&line);
    }
    Ok(())
}

fn used(d: &Drive) -> u64 {
    d.total.saturating_sub(d.free)
}

/// Cuántas partes de `of` son de `bytes`, hacia abajo y sin pasarse.
fn parts(bytes: u64, of: u64, parts: u64) -> u64 {
    if of == 0 { 0 } else { (u128::from(bytes.min(of)) * u128::from(parts) / u128::from(of)) as u64 }
}

/// El tanto por ciento de lo ocupado que ya se ha mirado.
fn measured(g: &Ground) -> u64 {
    let used = used(&g.drive);
    parts(used.saturating_sub(g.pending), used, 100)
}

fn draw(lang: Lang, g: &Ground, elevated: bool) -> Vec<String> {
    let size = |b: u64| text::fmt_size(lang, b);
    let d = &g.drive;
    let used = used(d);
    let unit = d.root.trim_end_matches('\\');
    // Con su nombre, como lo escribe el Explorador: «Disco Juegos (D:): 10 GB…».
    let name = if d.label.trim().is_empty() { unit.to_string() } else { format!("{} ({unit}):", truncate(&d.label, 40)) };
    let mut out = vec![lang.fill("Disco {} {} ocupados de {}, {} libres.", "Drive {} {} used of {}, {} free.", &[&name, &size(used), &size(d.total), &size(d.free)])];
    let now = Utc::now();
    out.extend(text::free_since(lang, g, now));
    let row = |x: &Stone, size: &str| {
        // El nombre llega hasta donde acaba la barra: así los tamaños quedan en la misma columna.
        let wide = NAME + BAR as usize - 1;
        format!("  {} {} {}", pad(&truncate(&text::stone_label(lang, x), wide), wide), pad(size, 9), x.path).trim_end().to_string()
    };
    // De todo el disco, como en la ventana: el dibujo de las barras y el tanto por ciento.
    for s in &g.strata {
        let cells = parts(s.bytes, d.total, BAR).max(u64::from(s.bytes > 0));
        let share = text::percent(lang, s.bytes, d.total);
        out.push(String::new());
        out.push(format!("{} {} {} {share:>5}", pad(text::layer_label(lang, g, s.layer), NAME), pad(&"█".repeat(cells as usize), BAR as usize), pad(&size(s.bytes), 9)));
        for x in s.stones.iter().take(BIGGEST) {
            out.push(row(x, &size(x.bytes)));
        }
        let more = s.stones.len().saturating_sub(BIGGEST);
        if more > 0 {
            out.push(format!("  {}", lang.fill("y {} más", "and {} more", &[&lang.number(more as u64)])));
        }
    }
    let grown = g.grown();
    if let (Some(past), false) = (&g.past, grown.is_empty()) {
        out.push(String::new());
        out.push(lang.fill("Lo que más ha crecido desde {}:", "What has grown the most since {}:", &[&text::since_day(lang, past.when, now, false)]));
        out.extend(grown.iter().take(BIGGEST).map(|(_, x)| row(x, &format!("+{}", size(x.grown)))));
    }
    if g.unseen > 0 {
        out.push(String::new());
        let last = text::layer_label(lang, g, Layer::Windows);
        out.push(if g.unseen == 1 {
            lang.fill("1 carpeta no se deja leer: lo que ocupa cuenta en «{}».", "1 folder can't be read: what it takes up counts in “{}”.", &[&last])
        } else {
            lang.fill("{} carpetas no se dejan leer: lo que ocupan cuenta en «{}».", "{} folders can't be read: what they take up counts in “{}”.", &[&lang.number(g.unseen as u64), &last])
        });
        if !elevated {
            out.push(lang.pick("Si abres la consola como administrador, se ven más.", "If you open the console as administrator, you can see more.").to_string());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::Ordering;

    use raiz_core::disk::{Stratum, What};
    use raiz_core::engine::Engine;
    use raiz_core::mem::NullSystem;

    use super::*;
    use crate::fmt::width;
    use crate::tests::{cx, exec};

    const GB: u64 = 1 << 30;

    fn drive(root: &str, label: &str, total: u64, free: u64) -> Drive {
        Drive { root: root.into(), label: label.into(), total, free }
    }

    /// La demo con los discos que se digan.
    fn with_drives(drives: Vec<Drive>) -> Engine {
        let mut p = Engine::demo().p.clone();
        p.sys = Arc::new(NullSystem { drives, ..Default::default() });
        Engine::new(p)
    }

    fn two() -> Engine {
        with_drives(vec![drive(r"C:\", "Windows", 500 * GB, 200 * GB), drive(r"D:\", "", 100 * GB, 90 * GB)])
    }

    /// Lo que sale por la salida normal de `disk` en JSON, que no puede ser otra cosa.
    fn json(e: &Engine, args: &[&str]) -> Ground {
        let (r, out) = exec(e, Lang::Es, "", args);
        r.unwrap();
        serde_json::from_str(&out).unwrap_or_else(|err| panic!("{err}: {out}"))
    }

    #[test]
    fn la_unidad_se_puede_escribir_de_cualquier_forma() {
        let e = two();
        for unit in ["C", "c", "c:", r"C:\", "C:/"] {
            assert_eq!(json(&e, &["disk", unit, "--json"]).drive.root, r"C:\", "{unit}");
        }
        assert_eq!(json(&e, &["disk", "d:", "--json"]).drive.root, r"D:\");
        // Sin decir cuál, el primero: el de Windows.
        assert_eq!(json(&e, &["disk", "--json"]).drive.root, r"C:\");
    }

    #[test]
    fn la_que_no_esta_y_la_falta_de_discos_se_dicen() {
        let e = two();
        for unit in ["E:", "", "Windows", r"C:\Windows"] {
            let (r, out) = exec(&e, Lang::Es, "", &["disk", unit, "--json"]);
            let err = r.unwrap_err().to_string();
            assert!(err.contains("Los que hay: C:, D:.") && out.is_empty(), "{unit}: {err}{out}");
        }
        for (lang, said) in [(Lang::Es, "No se ha encontrado ningún disco."), (Lang::En, "No drive was found.")] {
            let (r, out) = exec(&with_drives(Vec::new()), lang, "", &["disk"]);
            assert!(r.unwrap_err().to_string() == said && out.is_empty());
        }
    }

    #[test]
    fn el_texto_empieza_por_el_disco_y_sigue_por_capas() {
        let (r, out) = exec(&two(), Lang::Es, "", &["disk"]);
        r.unwrap();
        assert!(out.starts_with("Disco Windows (C:): 300 GB ocupados de 500 GB, 200 GB libres."), "{out}");
        assert!(out.contains("\nWindows ") && out.contains('█'), "{out}");
        let (_, out) = exec(&two(), Lang::En, "", &["disk", "D"]);
        assert!(out.starts_with("Drive D: 10.0 GB used of 100 GB, 90.0 GB free."), "{out}");
    }

    #[test]
    fn si_se_para_no_sale_nada() {
        let e = two();
        let (c, out) = cx(&e, Lang::Es, "");
        c.cancel.store(true, Ordering::SeqCst);
        let err = cmd_disk(&c, None, true).unwrap_err();
        assert!(err.downcast_ref::<crate::Abort>().is_some() && out.text().is_empty());
    }

    fn stone(name: &str, path: &str, bytes: u64) -> Stone {
        Stone { name: name.into(), path: path.into(), bytes, what: What::Folder, inside: Vec::new(), grown: 0, twins: 0, held: 0 }
    }

    fn ground(used: u64, strata: Vec<Stratum>) -> Ground {
        Ground { drive: drive(r"C:\", "", used + GB, GB), windows: true, strata, pending: 0, unseen: 0, closed: Vec::new(), elsewhere: Vec::new(), no_points: false, past: None }
    }

    fn layer(layer: Layer, bytes: u64) -> Stratum {
        Stratum { layer, bytes, stones: Vec::new() }
    }

    #[test]
    fn barras_y_tantos_por_ciento() {
        // 999 GB ocupados de 1000.
        let g = ground(999 * GB, vec![layer(Layer::Yours, 506 * GB), layer(Layer::Games, 1), layer(Layer::Windows, 999 * GB)]);
        let out = draw(Lang::Es, &g, true);
        let line = |name: &str| out.iter().find(|l| l.starts_with(name)).unwrap().clone();
        let bar = |name: &str| line(name).matches('█').count();
        assert_eq!((bar("Tus cosas"), bar("Juegos"), bar("Windows")), (10, 1, 19));
        // Como en la ventana, al más cercano.
        assert!(line("Tus cosas").ends_with(" 51\u{a0}%") && line("Juegos").ends_with("<1\u{a0}%") && line("Windows").ends_with("100\u{a0}%"), "{out:?}");
        assert!(draw(Lang::En, &g, true).iter().any(|l| l.ends_with(" 51%")));
        // Un disco vacío, o cifras que no cuadran, no rompen nada.
        assert_eq!(draw(Lang::Es, &ground(0, Vec::new()), true).len(), 1);
        let none = Ground { drive: drive(r"D:\", "", 0, 0), ..ground(0, vec![layer(Layer::Other, 5)]) };
        assert!(draw(Lang::Es, &none, true)[2].ends_with("<1\u{a0}%"));
        let over = draw(Lang::Es, &ground(10, vec![layer(Layer::Other, u64::MAX)]), true);
        assert!(over[2].matches('█').count() == 20 && over[2].ends_with("100\u{a0}%"), "{over:?}");
        assert_eq!(measured(&Ground { pending: 25, ..ground(100, Vec::new()) }), 75);
        assert_eq!(measured(&ground(0, Vec::new())), 0);
    }

    #[test]
    fn de_cada_capa_las_cinco_mayores_en_columnas() {
        let names = ["corto".to_string(), "x".repeat(300), "游戏".repeat(60), "🎮 Juego\ncon salto".to_string(), "Ñandú".to_string(), "sexto".to_string(), "séptimo".to_string()];
        let stones = names.iter().enumerate().map(|(i, n)| stone(n, &format!(r"C:\{i}"), (9 - i as u64) * GB)).collect();
        let g = ground(100 * GB, vec![Stratum { layer: Layer::Games, bytes: 42 * GB, stones }]);
        for (lang, more) in [(Lang::Es, "  y 2 más"), (Lang::En, "  and 2 more")] {
            let out = draw(lang, &g, true);
            let rows: Vec<&String> = out.iter().filter(|l| l.contains(r"C:\")).collect();
            assert_eq!(rows.len(), 5);
            assert!(out.iter().any(|l| l == more) && !out.join("").contains("sexto"), "{out:?}");
            // Todas las rutas empiezan en la misma columna, y los tamaños de las capas en la suya.
            let columns: Vec<usize> = rows.iter().map(|l| width(&l[..l.find(r"C:\").unwrap()])).collect();
            assert!(columns.iter().all(|c| *c == columns[0]), "{columns:?}");
            let top = &out[2];
            assert_eq!(width(&top[..top.find("42").unwrap()]), width(&rows[0][..rows[0].find("9").unwrap()]), "{out:?}");
            assert!(out.iter().all(|l| !l.contains('\n')));
        }
    }

    /// Lo que ha crecido va al final, que es lo que se queda a la vista. Sin nada que contar, ni una línea.
    #[test]
    fn lo_que_ha_crecido_va_al_final() {
        let stones = (1..=7).map(|i| Stone { grown: if i > 1 { i * GB } else { 0 }, ..stone(&format!("cosa{i}"), &format!(r"C:\{i}"), 50 * GB) }).collect();
        let past = |free: u64| Some(raiz_core::disk::Past { when: Utc::now() - chrono::Duration::days(1), free: free * GB });
        let g = Ground { past: past(4), ..ground(400 * GB, vec![Stratum { layer: Layer::Other, bytes: 350 * GB, stones }]) };
        let out = draw(Lang::Es, &g, true);
        assert_eq!(out[1], "Tienes 3,0 GB libres menos que ayer.");
        let at = out.iter().position(|l| l == "Lo que más ha crecido desde ayer:").unwrap();
        let rows: Vec<(&str, bool)> = out[at + 1..].iter().map(|l| (l.split_whitespace().next().unwrap(), l.contains("+7,0 GB"))).collect();
        assert_eq!(rows, [("cosa7", true), ("cosa6", false), ("cosa5", false), ("cosa4", false), ("cosa3", false)]);
        assert_eq!(draw(Lang::En, &g, true)[1], "You have 3.0 GB less free space than yesterday.");
        let same = Ground { past: past(1), ..ground(GB, vec![layer(Layer::Other, GB)]) };
        assert_eq!(draw(Lang::Es, &same, true).len(), draw(Lang::Es, &Ground { past: None, ..same.clone() }, true).len());
        // En JSON, también.
        let g = json(&Engine::demo(), &["disk", "c:", "--json"]);
        assert!(g.past.is_some() && g.grown()[0].1.name == "Marea de Cobre");
    }

    #[test]
    fn lo_que_no_se_deja_leer_se_dice_y_como_ver_mas() {
        let g = Ground { unseen: 3, ..ground(GB, Vec::new()) };
        let out = draw(Lang::Es, &g, false).join("\n");
        assert!(out.contains("3 carpetas no se dejan leer: lo que ocupan cuenta en «Windows».") && out.contains("administrador"), "{out}");
        assert!(!draw(Lang::Es, &g, true).join("\n").contains("administrador"));
        assert!(draw(Lang::En, &Ground { unseen: 1, ..g }, true).join("\n").contains("1 folder can't be read"));
        assert!(!draw(Lang::Es, &ground(GB, Vec::new()), false).join("\n").contains("administrador"));
    }
}
