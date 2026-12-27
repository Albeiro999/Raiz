use std::collections::HashMap;

use chrono::Duration as Days;
use raiz_core::Engine;
use raiz_core::cleanup::{JunkItem, JunkKind};
use raiz_core::disk::Stratum;
use raiz_core::model::{Program, ProgramStats};
use raiz_core::room::Known;

use super::*;

/// Un disco de 500 GB con 20 libres, un programa olvidado de 8 y otro que se usa de 30.
fn ground() -> Ground {
    let stone = |name: &str, gb: u64, what| Stone { name: name.into(), path: format!(r"C:\{name}"), bytes: gb * GB, what, inside: Vec::new(), grown: 0, twins: 0, held: 0 };
    let app = |id: &str, gb| stone(id, gb, What::Program(id.into()));
    let strata = vec![Stratum { layer: Layer::Programs, bytes: 474 * GB, stones: vec![app("usado", 30), app("viejo", 8)] }, Stratum { layer: Layer::Trash, bytes: 6 * GB, stones: vec![stone(r"Users\Ana\AppData\Local\Temp", 6, What::Temp)] }];
    Ground { strata, pending: 0, ..Ground::unknown(&Drive { root: r"C:\".into(), label: String::new(), total: 500 * GB, free: 20 * GB }) }
}

/// Lo que se ofrece: los temporales, si los hay, y los dos programas.
fn offers(g: &Ground, temp: u64) -> Vec<Offer> {
    let programs = ["usado", "viejo"].map(|id| Program { id: id.into(), name: id.into(), ..Default::default() });
    let stats: HashMap<String, ProgramStats> = [("usado", 2), ("viejo", 300)].map(|(id, days)| (id.to_string(), ProgramStats { last_used: Some(Utc::now() - Days::days(days)), ..Default::default() })).into();
    let items = vec![JunkItem { path: r"C:\Users\Ana\AppData\Local\Temp\a".into(), is_dir: true, size: temp * GB, modified: None }];
    let junk = [JunkGroup { kind: JunkKind::UserTemp, app: None, bytes: temp * GB, items, selected: false, busy: None }];
    let known = Known { programs: &programs, stats: &stats, junk: if temp > 0 { &junk } else { &[] }, gone: &ScanReport::default(), permanent: false };
    let mut list = Engine::demo().room(g, &known);
    // Lo que guarda la demo por si acaso no viene a cuento.
    list.retain(|o| o.thing != Thing::Kept);
    list
}

fn ticked(st: &RoomState) -> Vec<Thing> {
    st.ticked().map(|o| o.thing.clone()).collect()
}

fn old() -> Thing {
    Thing::Idle("viejo".into())
}

fn used() -> Thing {
    Thing::Used("usado".into())
}

#[test]
fn donde_se_suelta_la_hierba_es_lo_que_se_pide() {
    let canvas = Rect::from_min_size(pos2(10.0, 100.0), vec2(500.0, 640.0));
    for (total, step) in [(119 * GB + 7, GB), (931 * GB + 5_000, GB), (7452 * GB, 5 * GB)] {
        let mut last = 0;
        for y in 0..=640 {
            let goal = wished(canvas, 100.0 + y as f32, total);
            assert!(goal.is_multiple_of(step) && goal >= last && goal <= total + step, "{goal}");
            // Lo que se pide y donde se dibuja no se separan más de lo que se redondea.
            let slack = (total as f32 / 640.0).max(step as f32) / total as f32 * 640.0;
            assert!((level(canvas, goal, total) - (100.0 + y as f32)).abs() <= slack, "{y}: {goal}");
            last = goal;
        }
        assert_eq!((wished(canvas, -50.0, total), wished(canvas, 100.0, total)), (0, 0), "por encima del todo");
    }
    assert!(level(canvas, 5, 0).is_finite(), "un disco que no dice lo que mide");
}

#[test]
fn raiz_marca_lo_que_no_se_usa_o_lo_justo_para_llegar() {
    let g = ground();
    let mut st = RoomState::default();
    st.take(offers(&g, 3), &g);
    assert_eq!(ticked(&st), [Thing::Temp, old()], "todo lo que no se usa");
    assert_eq!((st.after.as_ref().unwrap().drive.free / GB, st.short()), (31, 0));
    for (goal, want, short) in [(22, vec![Thing::Temp], 0), (30, vec![Thing::Temp, old()], 0), (40, vec![Thing::Temp, old()], 9), (20, vec![], 0)] {
        st.goal = Some(goal * GB);
        st.settle(&g);
        assert_eq!((ticked(&st), st.short() / GB), (want, short), "{goal}");
    }
}

#[test]
fn lo_que_marca_el_usuario_sigue_marcado() {
    let g = ground();
    let mut st = RoomState::default();
    st.take(offers(&g, 3), &g);
    let turn = st.turn;
    // Quita los temporales y pone uno que sí usa.
    st.offers.iter_mut().flatten().filter(|o| o.thing != old()).for_each(|o| o.ticked = !o.ticked);
    st.own = true;
    st.settle(&g);
    assert_eq!((ticked(&st), st.after.as_ref().unwrap().drive.free / GB), (vec![old(), used()], 58));
    assert!(st.turn > turn, "el dibujo cambia");
    // Llega otra cuenta: los temporales han crecido, y lo suyo no se toca.
    st.take(offers(&g, 5), &g);
    assert_eq!(ticked(&st), [old(), used()]);
    // Ya no hay temporales, y tampoco pasa nada.
    st.take(offers(&g, 0), &g);
    assert_eq!(ticked(&st), [old(), used()]);
    // Otro disco: se empieza de cero, sin repetir número de dibujo.
    let turn = st.turn;
    st.restart();
    assert!(st.offers.is_none() && !st.own && st.goal.is_none() && st.turn > turn);
}

/// Lo que se está quitando se ve en el dibujo según se va, no antes.
#[test]
fn mientras_se_quita_el_dibujo_dice_la_verdad() {
    let g = ground();
    let mut st = RoomState::default();
    st.take(offers(&g, 3), &g);
    st.work = Some(Work { id: 1, root: r"C:\".into(), cancel: Arc::default(), now: vec![Thing::Temp], done: Vec::new(), programs: vec!["viejo".into()] });
    st.settle(&g);
    assert_eq!((st.after.as_ref().unwrap().drive.free / GB, ticked(&st).len()), (20, 2), "nada se ha ido, y lo elegido sigue elegido");
    st.work.as_mut().unwrap().done.push(Thing::Temp);
    st.settle(&g);
    assert_eq!(st.after.as_ref().unwrap().drive.free / GB, 23);
}

/// Primero lo que puede elegir Raíz y al final lo que se usa. Cada grupo tiene su título.
#[test]
fn los_grupos_van_de_menos_a_mas() {
    let g = ground();
    let list = offers(&g, 3);
    assert_eq!(list.iter().map(group).collect::<Vec<_>>(), [0, 1, 3]);
    assert!(list.iter().all(|o| group(o) < groups(Lang::Es).len() && (group(o) < 2) == o.is_easy()));
    let of = |s: &Stone| RoomState { offers: Some(list.clone()), ..Default::default() }.whose(s);
    assert_eq!(g.strata.iter().flat_map(|s| &s.stones).map(of).collect::<Vec<_>>(), [Some(2), Some(1), Some(0)], "cada piedra, con lo suyo");
}
