use std::sync::atomic::AtomicBool;

use chrono::{Duration, Utc};

use super::*;
use crate::demo::demo_platform;
use crate::engine::Engine;
use crate::model::{Drive, Evidence, Hive, LeftoverKind, Personal};

const GB: u64 = 1 << 30;

fn stone(name: &str, path: &str, gb: u64, what: What) -> Stone {
    Stone { name: name.into(), path: path.into(), bytes: gb * GB, what, inside: Vec::new(), grown: 0, twins: 0, held: 0 }
}

fn app(id: &str) -> What {
    What::Program(id.into())
}

/// Un disco de 500 GB con 20 libres.
fn ground() -> Ground {
    let layer = |layer, stones: Vec<Stone>, small: u64| Stratum { layer, bytes: stones.iter().map(|s| s.bytes).sum::<u64>() + small * GB, stones };
    let two = Stone { inside: vec![stone("Uno", r"C:\Uno", 7, What::Folder), stone("Dos", r"C:\Dos", 3, What::Folder)], ..stone("Dos sitios", "", 10, app("dos")) };
    let strata = vec![
        layer(Layer::Yours, vec![stone("Vídeos", r"C:\Users\Ana\Videos", 100, What::Place(crate::disk::Place::Videos))], 0),
        layer(Layer::Programs, vec![stone("Usado", r"C:\Program Files\Usado", 30, app("usado")), two, stone("Olvidado", r"C:\Program Files\Olvidado", 8, app("olvidado"))], 2),
        layer(Layer::Games, vec![stone("Juego", r"C:\Program Files\Usado\Juegos\Juego", 90, app("juego"))], 0),
        layer(Layer::Data, vec![stone("Viejo", r"C:\ProgramData\Viejo", 12, What::Folder), stone("Olvidado", r"C:\Users\Ana\AppData\Roaming\Olvidado", 6, app("olvidado"))], 1),
        layer(Layer::Trash, vec![stone("Temp", r"C:\Users\Ana\AppData\Local\Temp", 5, What::Temp), stone("Papelera", r"C:\$Recycle.Bin", 4, What::Bin)], 0),
        layer(Layer::Kept, vec![stone("", r"C:\ProgramData\Raiz\quarantine", 9, What::Kept)], 0),
        layer(Layer::Windows, vec![stone("Windows", r"C:\Windows", 193, What::Windows(Part::System)), stone("", "", 10, What::Windows(Part::RestorePoints))], 0),
    ];
    let g = Ground { windows: true, strata, pending: 0, ..Ground::unknown(&Drive { root: r"C:\".into(), label: String::new(), total: 500 * GB, free: 20 * GB }) };
    square(&g);
    g
}

/// La suma da lo que está ocupado, y nada tiene dentro más de lo que ocupa.
fn square(g: &Ground) {
    assert_eq!(g.strata.iter().map(|s| s.bytes).sum::<u64>(), g.drive.total - g.drive.free, "{g:#?}");
    for s in &g.strata {
        assert!(s.stones.iter().map(|x| x.bytes).sum::<u64>() <= s.bytes, "{s:#?}");
        assert!(s.stones.is_sorted_by(|a, b| a.bytes >= b.bytes));
        assert!(s.stones.iter().all(|x| x.bytes > 0 && x.inside.iter().map(|i| i.bytes).sum::<u64>() <= x.bytes));
    }
    assert!(g.strata.is_sorted_by(|a, b| a.layer < b.layer));
}

struct Pc {
    programs: Vec<Program>,
    stats: HashMap<String, ProgramStats>,
    junk: Vec<JunkGroup>,
    gone: ScanReport,
    permanent: bool,
}

fn pc() -> Pc {
    let prog = |id: &str| Program { id: id.into(), name: id.into(), ..Default::default() };
    let used = |days: i64| ProgramStats { last_used: Some(Utc::now() - Duration::days(days)), ..Default::default() };
    let item = |path: &str, gb: u64| JunkItem { path: path.into(), is_dir: true, size: gb * GB, modified: None };
    let group = |kind, items: Vec<JunkItem>| JunkGroup { kind, app: None, bytes: items.iter().map(|i| i.size).sum(), items, selected: false, busy: None };
    Pc {
        programs: ["dos", "usado", "olvidado", "juego"].map(prog).into(),
        stats: [("usado", 3), ("olvidado", 400), ("juego", 200)].map(|(id, days)| (id.to_string(), used(days))).into(),
        junk: vec![
            group(JunkKind::UserTemp, vec![item(r"C:\Users\Ana\AppData\Local\Temp\a", 2), item(r"C:\Users\Ana\AppData\Local\Temp\b", 1)]),
            group(JunkKind::BrowserCache, vec![item(r"C:\Users\Ana\AppData\Local\Google\Chrome\User Data\Default\Cache", 1), item(r"D:\Otro\Cache", 50)]),
        ],
        gone: ScanReport { items: vec![left(1, r"C:\ProgramData\Viejo", 12, Confidence::High), left(2, r"D:\Viejo", 40, Confidence::High)], ..Default::default() },
        permanent: false,
    }
}

fn left(id: u32, path: &str, gb: u64, confidence: Confidence) -> Leftover {
    let target = Target::Path { path: path.into(), is_dir: true };
    Leftover { id, kind: LeftoverKind::Folder, target, confidence, evidence: Vec::new(), size: gb * GB, user_data: false, personal: None, selected: true, owner: None }
}

impl Pc {
    fn offers(&self, g: &Ground, kept: u64) -> Vec<Offer> {
        let known = Known { programs: &self.programs, stats: &self.stats, junk: &self.junk, gone: &self.gone, permanent: self.permanent };
        offers(g, &known, kept * GB, &|dir| dir.contains("Partidas"))
    }
}

fn list(offers: &[Offer]) -> Vec<(Thing, u64, u64)> {
    offers.iter().map(|o| (o.thing.clone(), o.now / GB, o.later / GB)).collect()
}

fn ticked(offers: &[Offer]) -> Vec<Thing> {
    offers.iter().filter(|o| o.ticked).map(|o| o.thing.clone()).collect()
}

fn id(s: &str) -> String {
    s.to_string()
}

#[test]
fn de_lo_que_menos_duele_a_lo_que_mas() {
    let offers = pc().offers(&ground(), 9);
    assert_eq!(
        list(&offers),
        [
            (Thing::Temp, 3, 0),
            (Thing::Caches, 1, 0), // lo del otro disco no cuenta
            (Thing::Kept, 9, 0),
            (Thing::Bin, 4, 0),
            (Thing::Gone, 0, 12), // se queda guardado: se gana al vaciarlo
            (Thing::Idle(id("juego")), 90, 0), // ocupa por lo que lleva sin abrirse
            (Thing::Idle(id("olvidado")), 8, 6),
            (Thing::Used(id("usado")), 30, 0),
            (Thing::Used(id("dos")), 10, 0),
        ]
    );
    assert!(offers.iter().all(|o| !o.ticked));
}

#[test]
fn si_no_se_guarda_se_gana_todo_en_el_momento() {
    let offers = Pc { permanent: true, ..pc() }.offers(&ground(), 9);
    assert!(offers.iter().all(|o| o.later == 0), "{offers:?}");
    assert!(list(&offers).contains(&(Thing::Gone, 12, 0)) && list(&offers).contains(&(Thing::Idle(id("olvidado")), 14, 0)));
}

#[test]
fn lo_del_usuario_no_se_ofrece_ni_se_promete() {
    let mut pc = pc();
    let mine = |mut l: Leftover| {
        l.personal = Some(Personal::SavedGames);
        l
    };
    pc.gone.items = vec![mine(left(1, r"C:\ProgramData\Viejo", 12, Confidence::High)), mine(left(2, r"C:\Juegos\Otro", 60, Confidence::Medium)), left(3, r"C:\Juegos\Raro", 70, Confidence::Low)];
    pc.junk = vec![
        JunkGroup { kind: JunkKind::TempDocuments, ..pc.junk[0].clone() },
        // Un `%TEMP%` puesto a mano.
        JunkGroup { items: vec![JunkItem { path: r"C:\Mis cosas\a".into(), ..pc.junk[0].items[0].clone() }], ..pc.junk[0].clone() },
    ];
    let mut g = ground();
    g.strata[3].stones[1].path = r"C:\Users\Ana\AppData\Roaming\Partidas".into();
    let offers = pc.offers(&g, 0);
    assert_eq!(list(&offers)[..2], [(Thing::Bin, 4, 0), (Thing::Idle(id("juego")), 90, 0)]);
    assert!(list(&offers).contains(&(Thing::Idle(id("olvidado")), 8, 0)), "sus partidas se quedan: {offers:?}");
}

#[test]
fn lo_que_no_es_seguro_se_ofrece_por_quien_lo_dejo() {
    let mut pc = pc();
    let setup = Leftover { evidence: vec![Evidence::Setup { made_with: "Inno Setup".into() }], ..left(9, r"C:\Users\Ana\Downloads\instalador.exe", 2, Confidence::Medium) };
    let of = |who: &str, l: Leftover| Leftover { owner: Some(who.into()), ..l };
    pc.gone.items = vec![left(1, r"C:\Juegos\A", 5, Confidence::Medium), of("Be", left(2, r"C:\Juegos\B", 20, Confidence::Medium)), of("Be", left(3, r"C:\ProgramData\B", 1, Confidence::Medium)), setup];
    pc.gone.items.push(Leftover { size: 20 << 20, ..left(4, r"C:\Juegos\Poco", 0, Confidence::Medium) });
    let offers = pc.offers(&ground(), 0);
    let maybe: Vec<_> = list(&offers).into_iter().filter(|(t, ..)| matches!(t, Thing::Maybe(_) | Thing::Setups)).collect();
    assert_eq!(maybe, [(Thing::Maybe(id("Be")), 0, 21), (Thing::Maybe(id("A")), 0, 5), (Thing::Setups, 0, 2)]);
    assert!(!offers.iter().any(|o| o.is_easy() && matches!(o.thing, Thing::Maybe(_) | Thing::Setups)));
    let takes = |t: &Thing| pc.gone.items.iter().filter(|i| takes(t, i, r"C:\", true)).map(|i| i.id).collect::<Vec<_>>();
    assert_eq!((takes(&Thing::Maybe(id("Be"))), takes(&Thing::Setups), takes(&Thing::Gone)), (vec![2, 3], vec![9], vec![]));
}

#[test]
fn las_sobras_del_registro_son_del_disco_de_windows() {
    let target = Target::RegKey { hive: Hive::CurrentUser, path: r"Software\Viejo".into() };
    let reg = Leftover { kind: LeftoverKind::RegistryKey, target, ..left(1, "", 0, Confidence::High) };
    assert!(takes(&Thing::Gone, &reg, r"C:\", true));
    assert!(!takes(&Thing::Gone, &reg, r"D:\", false));
}

#[test]
fn el_que_no_se_puede_desinstalar_se_guarda_entero_y_no_lo_elige_raiz() {
    let mut pc = pc();
    pc.programs[2].is_broken = true;
    assert!(list(&pc.offers(&ground(), 0)).contains(&(Thing::Used(id("olvidado")), 0, 14)));
}

#[test]
fn los_que_trabajan_solos_o_estan_abiertos_no_estan_olvidados() {
    let mut pc = pc();
    pc.stats.get_mut("juego").unwrap().running_processes = 1;
    pc.stats.get_mut("olvidado").unwrap().autostart = true;
    assert!(!pc.offers(&ground(), 0).iter().any(|o| matches!(o.thing, Thing::Idle(_))));
}

#[test]
fn las_piezas_que_usan_otros_no_se_ofrecen() {
    let mut pc = pc();
    pc.programs[1].is_runtime = true;
    assert!(!pc.offers(&ground(), 0).iter().any(|o| o.thing == Thing::Used(id("usado"))));
}

#[test]
fn se_marca_lo_justo() {
    let mut offers = pc().offers(&ground(), 9);
    assert!(choose(&mut offers, 0));
    assert_eq!(ticked(&offers), []);
    assert!(choose(&mut offers, 2 * GB));
    assert_eq!(ticked(&offers), [Thing::Temp]);
    assert!(choose(&mut offers, 13 * GB));
    assert_eq!(ticked(&offers), [Thing::Temp, Thing::Caches, Thing::Kept]);
    // Con el juego ya sobra lo demás, menos lo de paso.
    assert!(choose(&mut offers, 20 * GB));
    assert_eq!(ticked(&offers), [Thing::Temp, Thing::Idle(id("juego"))]);
    assert_eq!(gain(&offers), (93 * GB, 0));
    // Lo de paso, las cachés, lo guardado y los dos olvidados son 111.
    assert!(choose(&mut offers, 111 * GB));
    assert_eq!(ticked(&offers).len(), 5);
    assert_eq!(gain(&offers), (111 * GB, 6 * GB));
    // Lo que solo puede elegir el usuario no se marca aunque no llegue.
    assert!(!choose(&mut offers, 112 * GB));
    assert_eq!(gain(&offers).0, 111 * GB);
}

#[test]
fn una_miga_no_se_quita_si_no_lleva_a_nada() {
    let mut pc = pc();
    pc.programs.push(Program { id: id("miga"), name: id("miga"), ..Default::default() });
    pc.stats.insert(id("miga"), pc.stats["olvidado"].clone());
    let mut g = ground();
    // Un giga de los dos pequeños que había entre los programas.
    g.strata[1].stones.push(stone("Miga", r"C:\Program Files\Miga", 1, app("miga")));
    let mut offers = pc.offers(&g, 9);
    let miga = |offers: &[Offer]| ticked(offers).contains(&Thing::Idle(id("miga")));
    // Sin ella se llega a 111.
    assert!(choose(&mut offers, 100 * GB) && !miga(&offers));
    assert!(choose(&mut offers, 112 * GB) && miga(&offers), "con ella se llega");
    assert!(!choose(&mut offers, 113 * GB) && !miga(&offers), "ni con ella");
    // Si lo que falta es poco, también cuenta.
    offers.retain(|o| o.thing == Thing::Idle(id("miga")));
    assert!(choose(&mut offers, GB) && miga(&offers));
}

#[test]
fn las_cifras_que_se_ofrecen_estan_por_encima_de_lo_libre_y_se_alcanzan() {
    let offers = pc().offers(&ground(), 9);
    // Hay 20 libres y se podría llegar a 175.
    assert_eq!(goals(20 * GB, &offers).iter().map(|n| n / GB).collect::<Vec<_>>(), [30, 40, 50, 75]);
    assert_eq!(goals(29 * GB, &offers).iter().map(|n| n / GB).collect::<Vec<_>>(), [40, 50, 75, 100], "30 ya casi están");
    assert!(goals(20 * GB, &[]).is_empty());
}

#[test]
fn se_ve_como_quedara_antes_de_hacerlo() {
    let g = ground();
    let mut offers = pc().offers(&g, 9);
    square(&preview(&g, &offers));
    assert_eq!(preview(&g, &offers), g, "sin nada marcado es el mismo disco");

    // Cada cosa por su lado, y todas a la vez.
    let windows = |g: &Ground| g.strata.iter().find(|s| s.layer == Layer::Windows).map(|s| s.bytes);
    for i in 0..offers.len() {
        offers.iter_mut().enumerate().for_each(|(n, o)| o.ticked = n == i);
        let after = preview(&g, &offers);
        square(&after);
        assert_eq!(after.drive.free, g.drive.free + gain(&offers).0, "{:?}", offers[i].thing);
        assert_eq!(windows(&after), windows(&g), "{:?} sale de donde está", offers[i].thing);
    }
    offers.iter_mut().for_each(|o| o.ticked = true);
    let after = preview(&g, &offers);
    square(&after);
    assert_eq!(after.drive.free, 175 * GB);
    let of = |l: Layer| after.strata.iter().find(|s| s.layer == l).map(|s| s.bytes / GB);
    assert_eq!(of(Layer::Yours), Some(100), "lo del usuario sigue entero");
    assert_eq!((of(Layer::Programs), of(Layer::Games), of(Layer::Trash)), (Some(2), None, Some(2)));
    assert_eq!(of(Layer::Kept), Some(18), "se vacía y entra lo que se quita después");
    assert_eq!((of(Layer::Data), of(Layer::Windows)), (None, Some(203)), "la caché no estaba a la vista: era de lo pequeño");
    let programs: Vec<_> = after.strata.iter().flat_map(|s| &s.stones).filter(|s| matches!(s.what, What::Program(_))).collect();
    assert!(programs.is_empty(), "{programs:?}");
}

#[test]
fn de_quien_es_una_piedra() {
    let (g, offers) = (ground(), pc().offers(&ground(), 9));
    let whose = |name: &str| stones(&g).find(|(_, s)| s.name == name).and_then(|(_, s)| offers.iter().find(|o| o.is_of(s))).map(|o| o.thing.clone());
    assert_eq!(whose("Juego"), Some(Thing::Idle(id("juego"))), "no es de la tienda que lo tiene dentro");
    assert_eq!(whose("Usado"), Some(Thing::Used(id("usado"))));
    assert_eq!(whose("Dos sitios"), Some(Thing::Used(id("dos"))));
    assert_eq!((whose("Viejo"), whose("Papelera")), (Some(Thing::Gone), Some(Thing::Bin)));
    assert_eq!((whose("Vídeos"), whose("Windows")), (None, None));
    assert_eq!(whose("Temp"), Some(Thing::Temp), "aunque no se vaya entera");
}

#[test]
fn de_cada_disco_se_limpia_solo_lo_suyo() {
    let pc = pc();
    let of = |thing: Thing, root: &str| junk(&thing, &pc.junk, root).iter().map(|g| (g.kind, g.items.len(), g.bytes / GB, g.selected)).collect::<Vec<_>>();
    assert_eq!(of(Thing::Temp, r"C:\"), [(JunkKind::UserTemp, 2, 3, true)]);
    assert_eq!(of(Thing::Temp, r"D:\"), []);
    assert_eq!(of(Thing::Caches, r"C:\"), [(JunkKind::BrowserCache, 1, 1, true)]);
    assert_eq!(of(Thing::Caches, r"D:\"), [(JunkKind::BrowserCache, 1, 50, true)]);
    let busy: Vec<_> = pc.junk.iter().map(|g| JunkGroup { busy: Some("Chrome".into()), ..g.clone() }).collect();
    assert!(junk(&Thing::Caches, &busy, r"C:\").is_empty());
}

/// Todo de verdad, con el equipo de la demostración: medir, ofrecer, marcar y ver cómo quedará.
#[test]
fn en_el_equipo_de_la_demostracion() {
    let e = Engine::new(demo_platform());
    let programs = e.programs();
    let usage = e.usage_index();
    let procs = e.processes();
    let stats: HashMap<String, ProgramStats> = programs.iter().map(|x| (x.id.clone(), e.activity(x, &programs, &procs, &usage))).collect();
    let junk = e.junk(&|_| {});
    let gone = e.orphans(&|_| {});
    for drive in e.drives() {
        let g = e.ground(&drive, &programs, &AtomicBool::new(false), &|_| {}).unwrap();
        square(&g);
        let mut offers = e.room(&g, &Known { programs: &programs, stats: &stats, junk: &junk, gone: &gone, permanent: false });
        assert!(!offers.is_empty(), "{}", drive.root);
        // Un programa sale de sus piedras, y ninguna de otro se toca: tampoco la de la tienda que lo tiene dentro.
        let others = |g: &Ground, id: &str| stones(g).filter(|(l, s)| *l != Layer::Windows && s.what != What::Kept && s.what != What::Program(id.into())).map(|(_, s)| (s.path.clone(), s.bytes)).collect::<Vec<_>>();
        for i in 0..offers.len() {
            let (Thing::Idle(id) | Thing::Used(id)) = offers[i].thing.clone() else { continue };
            offers.iter_mut().enumerate().for_each(|(n, o)| o.ticked = n == i);
            let after = preview(&g, &offers);
            assert_eq!(others(&after, &id), others(&g, &id), "{id}");
            assert!(!stones(&after).any(|(l, s)| matches!(l, Layer::Programs | Layer::Games) && offers[i].is_of(s)), "{id}");
            assert!(stones(&g).any(|(_, s)| offers[i].is_of(s)), "{id}");
        }
        for goal in goals(g.drive.free, &offers) {
            let enough = choose(&mut offers, goal - g.drive.free);
            let after = preview(&g, &offers);
            square(&after);
            assert_eq!(enough, after.drive.free >= goal);
        }
    }
}
