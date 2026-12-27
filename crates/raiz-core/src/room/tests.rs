use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use chrono::{Duration, Utc};

use super::*;
use crate::demo::demo_platform;
use crate::engine::Engine;
use crate::mem::{MemFs, MemRegistry, NullSystem};
use crate::model::{Drive, Evidence, Hive, LeftoverKind, Personal, ProgramSource, StoreInfo, UninstallOutcome};
use crate::platform::{KnownDirs, Platform};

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
    /// Los gigas guardados por si acaso y los de la papelera.
    kept: u64,
    bin: u64,
    snags: Vec<(&'static str, Why)>,
    /// Los gigas que deja en su carpeta cada uno.
    leaves: Vec<(&'static str, u64)>,
}

fn item(path: &str, gb: u64) -> JunkItem {
    JunkItem { path: path.into(), is_dir: true, size: gb * GB, modified: None }
}

fn group(kind: JunkKind, items: Vec<JunkItem>) -> JunkGroup {
    JunkGroup { kind, app: None, bytes: items.iter().map(|i| i.size).sum(), items, selected: false, busy: None }
}

fn pc() -> Pc {
    let prog = |id: &str| Program { id: id.into(), name: id.into(), ..Default::default() };
    let used = |days: i64| ProgramStats { last_used: Some(Utc::now() - Duration::days(days)), ..Default::default() };
    Pc {
        programs: ["dos", "usado", "olvidado", "juego"].map(prog).into(),
        stats: [("usado", 3), ("olvidado", 400), ("juego", 200)].map(|(id, days)| (id.to_string(), used(days))).into(),
        junk: vec![
            group(JunkKind::UserTemp, vec![item(r"C:\Users\Ana\AppData\Local\Temp\a", 2), item(r"C:\Users\Ana\AppData\Local\Temp\b", 1)]),
            group(JunkKind::BrowserCache, vec![item(r"C:\Users\Ana\AppData\Local\Google\Chrome\User Data\Default\Cache", 1), item(r"D:\Otro\Cache", 50)]),
        ],
        gone: ScanReport { items: vec![left(1, r"C:\ProgramData\Viejo", 12, Confidence::High), left(2, r"D:\Viejo", 40, Confidence::High)], ..Default::default() },
        permanent: false,
        kept: 9,
        bin: 4,
        snags: Vec::new(),
        leaves: Vec::new(),
    }
}

fn left(id: u32, path: &str, gb: u64, confidence: Confidence) -> Leftover {
    let target = Target::Path { path: path.into(), is_dir: true };
    Leftover { id, kind: LeftoverKind::Folder, target, confidence, evidence: Vec::new(), size: gb * GB, user_data: false, personal: None, selected: true, owner: None }
}

impl Pc {
    fn room(&self, g: &Ground) -> Room {
        let known = Known { programs: &self.programs, junk: &self.junk, gone: &self.gone, permanent: self.permanent };
        let facts = Facts {
            stats: &self.stats,
            kept: vec![(id("a"), self.kept * GB)],
            bin: self.bin * GB,
            snag: &|p, _| self.snags.iter().find(|(id, _)| *id == p.id).map(|(_, why)| *why),
            mixed: &|_, dir| dir.contains("Partidas"),
            leaves: &|p| self.leaves.iter().find(|(id, _)| *id == p.id).map_or(0, |(_, gb)| gb * GB),
        };
        build(g.clone(), &known, &facts)
    }
}

fn list(room: &Room) -> Vec<(Thing, u64, u64)> {
    room.offers().iter().map(|o| (o.thing.clone(), o.now / GB, o.later / GB)).collect()
}

fn ticked(room: &Room) -> Vec<Thing> {
    room.ticked().map(|o| o.thing.clone()).collect()
}

/// Marca justo eso.
fn tick(room: &mut Room, things: &[Thing]) {
    room.offers.iter_mut().for_each(|o| o.ticked = things.contains(&o.thing));
}

/// Los gigas de una capa.
fn of(g: &Ground, layer: Layer) -> Option<u64> {
    g.strata.iter().find(|s| s.layer == layer).map(|s| s.bytes / GB)
}

fn id(s: &str) -> String {
    s.to_string()
}

#[test]
fn de_lo_que_menos_duele_a_lo_que_mas() {
    let room = pc().room(&ground());
    assert_eq!(
        list(&room),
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
    // De los olvidados cuenta también desde cuándo; de los demás, antes lo que se gana en el momento que lo que se guarda.
    let order = |days: i64| {
        let mut pc = pc();
        pc.stats.get_mut("olvidado").unwrap().last_used = Some(Utc::now() - Duration::days(days));
        list(&pc.room(&ground())).into_iter().filter_map(|(t, ..)| if let Thing::Idle(id) | Thing::Used(id) = t { Some(id) } else { None }).collect::<Vec<_>>()
    };
    assert_eq!((order(3000), order(3)), (["olvidado", "juego", "usado", "dos"].map(id).to_vec(), ["juego", "usado", "dos", "olvidado"].map(id).to_vec()));
    assert!(room.ticked().next().is_none());
    assert_eq!(room.kept(), ["a"]);
}

#[test]
fn si_no_se_guarda_se_gana_todo_en_el_momento() {
    let room = Pc { permanent: true, ..pc() }.room(&ground());
    assert!(room.offers().iter().all(|o| o.later == 0), "{room:?}");
    assert!(list(&room).contains(&(Thing::Gone, 12, 0)) && list(&room).contains(&(Thing::Idle(id("olvidado")), 14, 0)));
}

/// Lo de una app de la Store lo borra Windows, también sus datos.
#[test]
fn lo_que_borra_windows_no_se_queda_guardado() {
    let mut pc = pc();
    pc.programs[2].store = Some(StoreInfo { full_name: id("Olvidado_1.0_x64__abc"), family_name: id("Olvidado_abc") });
    pc.programs[2].source = ProgramSource::Store;
    assert!(list(&pc.room(&ground())).contains(&(Thing::Idle(id("olvidado")), 14, 0)));
}

#[test]
fn lo_del_usuario_no_se_ofrece_ni_se_promete() {
    let mut pc = Pc { kept: 0, ..pc() };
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
    let room = pc.room(&g);
    assert_eq!(list(&room)[..2], [(Thing::Bin, 4, 0), (Thing::Idle(id("juego")), 90, 0)]);
    assert!(list(&room).contains(&(Thing::Idle(id("olvidado")), 8, 0)), "sus partidas se quedan: {room:?}");
    let of = |layer: Layer, name: &str| stones(&g).find(|(s, x)| g.strata[s.0].layer == layer && x.name == name).and_then(|(_, x)| room.whose(layer, x));
    assert_eq!(of(Layer::Data, "Olvidado"), Some(Err(Why::Mixed)), "y en el dibujo se dice por qué");
    assert!(matches!(of(Layer::Programs, "Olvidado"), Some(Ok(_))));
    // Con todo marcado, siguen en el dibujo.
    let mut room = room;
    room.offers.iter_mut().for_each(|o| o.ticked = true);
    assert!(room.preview().strata.iter().any(|s| s.stones.iter().any(|x| x.path.contains("Partidas") && x.bytes == 6 * GB)));
}

#[test]
fn lo_que_no_es_seguro_se_ofrece_por_quien_lo_dejo() {
    let mut pc = pc();
    let setup = Leftover { evidence: vec![Evidence::Setup { made_with: "Inno Setup".into() }], ..left(9, r"C:\Users\Ana\Downloads\instalador.exe", 2, Confidence::Medium) };
    let of = |who: &str, l: Leftover| Leftover { owner: Some(who.into()), ..l };
    pc.gone.items = vec![left(1, r"C:\Juegos\A", 5, Confidence::Medium), of("Be", left(2, r"C:\Juegos\B", 20, Confidence::Medium)), of("Be", left(3, r"C:\ProgramData\B", 1, Confidence::Medium)), setup];
    pc.gone.items.push(Leftover { size: 20 << 20, ..left(4, r"C:\Juegos\Poco", 0, Confidence::Medium) });
    // Un instalador no se va con las sobras aunque sea seguro lo que es.
    let sure = Leftover { id: 10, size: 0, confidence: Confidence::High, ..pc.gone.items[3].clone() };
    pc.gone.items.push(sure);
    let room = pc.room(&ground());
    let maybe: Vec<_> = list(&room).into_iter().filter(|(t, ..)| matches!(t, Thing::Maybe(_) | Thing::Setups)).collect();
    assert_eq!(maybe, [(Thing::Maybe(id("Be")), 0, 21), (Thing::Maybe(id("A")), 0, 5), (Thing::Setups, 0, 2)]);
    assert!(!room.offers().iter().any(|o| o.is_easy() && matches!(o.thing, Thing::Maybe(_) | Thing::Setups)));
    let takes = |t: &Thing| pc.gone.items.iter().filter(|i| takes(t, i, r"C:\", true)).map(|i| i.id).collect::<Vec<_>>();
    assert_eq!((takes(&Thing::Maybe(id("Be"))), takes(&Thing::Setups), takes(&Thing::Gone)), (vec![2, 3], vec![9, 10], vec![]));
}

#[test]
fn las_sobras_del_registro_son_del_disco_de_windows() {
    let target = Target::RegKey { hive: Hive::CurrentUser, path: r"Software\Viejo".into() };
    let reg = Leftover { kind: LeftoverKind::RegistryKey, target, ..left(1, "", 0, Confidence::High) };
    assert!(takes(&Thing::Gone, &reg, r"C:\", true));
    assert!(!takes(&Thing::Gone, &reg, r"D:\", false));
}

/// Lo que «varios a la vez» no puede quitar no se ofrece, y se dice por qué.
#[test]
fn los_que_hay_que_mirar_aparte_no_se_ofrecen() {
    let pc = Pc { snags: vec![("usado", Why::Host), ("olvidado", Why::NoUninstaller), ("juego", Why::Yours)], ..pc() };
    let g = ground();
    let room = pc.room(&g);
    assert_eq!(list(&room).into_iter().filter(|(t, ..)| matches!(t, Thing::Idle(_) | Thing::Used(_))).collect::<Vec<_>>(), [(Thing::Used(id("dos")), 10, 0)]);
    let whys: Vec<_> = stones(&g).filter_map(|(s, x)| room.whose(g.strata[s.0].layer, x)?.err().map(|why| (x.name.as_str(), why))).collect();
    assert_eq!(whys, [("Usado", Why::Host), ("Olvidado", Why::NoUninstaller), ("Juego", Why::Yours), ("Olvidado", Why::NoUninstaller)]);
    // Del que ocupa poco basta con eso: ni se mira lo demás.
    let mut g = ground();
    g.strata[1].stones[0].bytes = 40 << 20;
    assert_eq!(pc.room(&g).whose(Layer::Programs, &g.strata[1].stones[0]), Some(Err(Why::Small)));
}

/// Raíz no puede quitarse a sí misma.
#[test]
fn raiz_no_se_ofrece() {
    let mut pc = pc();
    pc.programs[1].install_location = winpath::parent(&std::env::current_exe().unwrap().to_string_lossy());
    let (g, room) = (ground(), pc.room(&ground()));
    assert!(!room.offers().iter().any(|o| o.thing == Thing::Used(id("usado"))));
    assert_eq!(room.whose(Layer::Programs, &g.strata[1].stones[0]), Some(Err(Why::Raiz)));
}

#[test]
fn los_que_trabajan_solos_o_estan_abiertos_no_estan_olvidados() {
    let mut pc = pc();
    pc.stats.get_mut("juego").unwrap().running_processes = 1;
    pc.stats.get_mut("olvidado").unwrap().autostart = true;
    assert!(!pc.room(&ground()).offers().iter().any(|o| matches!(o.thing, Thing::Idle(_))));
}

/// Un controlador, una impresora o un antivirus hacen falta aunque nadie los abra: se ofrecen, pero no los marca Raíz, y se dice
/// por qué.
#[test]
fn lo_que_trabaja_sin_abrirse_no_esta_olvidado() {
    let how = |name: &str, publisher: &str, uninstall: &str, opened: bool| {
        let mut pc = pc();
        (pc.programs[2].name, pc.programs[2].publisher, pc.programs[2].uninstall_string) = (id(name), Some(id(publisher)), Some(id(uninstall)));
        if !opened {
            pc.stats.get_mut("olvidado").unwrap().last_used = None;
        }
        said_of(&pc, "olvidado")
    };
    let (said, plain) = ("Se abrió hace 1 año, pero trabaja sin que lo abras: puede hacer falta.", "Se abrió por última vez hace 1 año.");
    for (name, publisher) in [("NVIDIA Graphics Driver 551.23", "NVIDIA Corporation"), ("Realtek Audio", "Realtek Semiconductor Corp."), ("Norton 360", "Gen Digital Inc."), ("DeskJet 2700", "HP Inc."), ("Controlador de la tableta", "Otra casa"), ("K-Lite Codec Pack", "KLCP"), ("Java 8 Update 401 (64-bit)", "Oracle Corporation")] {
        assert_eq!(how(name, publisher, "quitar.exe", true), (false, id(said)), "{name}");
    }
    assert_eq!(how("Realtek Audio", "Realtek Semiconductor Corp.", "quitar.exe", false), (false, id("Trabaja sin que lo abras: puede hacer falta.")));
    assert_eq!(how("Editor", "Una casa", "quitar.exe", false), (false, id("No se sabe cuándo se abrió.")));
    // Ni el que se parece ni el juego que se llama así.
    for (name, publisher, uninstall) in [("Editor", "Intelligent Systems", "quitar.exe"), ("JavaScript Screwdriver", "Una casa", "quitar.exe"), ("Taxi Driver", "Una casa", "steam://uninstall/5")] {
        assert_eq!(how(name, publisher, uninstall, true), (true, id(plain)), "{name}");
    }
    // Lo que usan otros programas tampoco está olvidado.
    let old = pc().stats["olvidado"].clone();
    assert_eq!([false, true].map(|is_runtime| is_forgotten(&Program { is_runtime, ..Default::default() }, &old)), [true, false]);
    // De un controlador que se abrió hace poco no hay nada que explicar.
    let mut pc = pc();
    (pc.programs[2].publisher, pc.stats.get_mut("olvidado").unwrap().last_used) = (Some(id("NVIDIA Corporation")), Some(Utc::now() - Duration::days(3)));
    assert_eq!(said_of(&pc, "olvidado"), (false, id("Se abrió por última vez hace 3 días.")));
}

/// La última partida puede ser de cuando el juego estuvo instalado antes: el que acaba de llegar al disco no lo marca Raíz.
#[test]
fn lo_que_acaba_de_llegar_no_esta_olvidado() {
    let since = |days: i64| {
        let mut pc = pc();
        pc.stats.get_mut("olvidado").unwrap().here_since = Some(Utc::now() - Duration::days(days));
        said_of(&pc, "olvidado")
    };
    assert_eq!(since(3), (false, id("Se abrió hace 1 año, pero lo que hay en el disco es de hace 3 días.")));
    assert_eq!((since(179).0, since(180)), (false, (true, id("Se abrió por última vez hace 1 año."))));
}

/// Si puede marcarlo Raíz, y lo que se dice de él.
fn said_of(pc: &Pc, who: &str) -> (bool, String) {
    let room = pc.room(&ground());
    let o = room.offers().iter().find(|o| matches!(&o.thing, Thing::Idle(x) | Thing::Used(x) if x == who)).unwrap();
    (o.is_easy(), crate::text::offer_text(crate::text::Lang::Es, o, &pc.programs).1)
}

#[test]
fn las_piezas_que_usan_otros_no_se_ofrecen() {
    let mut pc = pc();
    pc.programs[1].is_runtime = true;
    let (g, room) = (ground(), pc.room(&ground()));
    assert!(!room.offers().iter().any(|o| o.thing == Thing::Used(id("usado"))));
    assert_eq!(room.whose(Layer::Programs, &g.strata[1].stones[0]), Some(Err(Why::Shared)));
}

#[test]
fn se_marca_lo_justo() {
    let mut room = pc().room(&ground());
    assert!(room.choose(0));
    assert_eq!(ticked(&room), []);
    assert!(room.choose(2 * GB));
    assert_eq!(ticked(&room), [Thing::Temp]);
    assert!(room.choose(13 * GB));
    assert_eq!(ticked(&room), [Thing::Temp, Thing::Caches, Thing::Kept]);
    // Con el juego ya sobra lo demás, menos lo de paso.
    assert!(room.choose(20 * GB));
    assert_eq!(ticked(&room), [Thing::Temp, Thing::Idle(id("juego"))]);
    assert_eq!(room.gain(), (93 * GB, 0));
    // Lo de paso, las cachés, lo guardado y los dos olvidados son 111.
    assert!(room.choose(111 * GB));
    assert_eq!(ticked(&room).len(), 5);
    assert_eq!(room.gain(), (111 * GB, 6 * GB));
    // Lo que solo puede elegir el usuario no se marca aunque no llegue.
    assert!(!room.choose(112 * GB));
    assert_eq!(room.gain().0, 111 * GB);
    // Sin tope es todo lo que puede marcar Raíz.
    room.choose(u64::MAX);
    assert_eq!(ticked(&room), room.offers().iter().filter(|o| o.is_easy()).map(|o| o.thing.clone()).collect::<Vec<_>>());
}

#[test]
fn una_miga_no_se_quita_si_se_llega_sin_ella() {
    let mut pc = pc();
    pc.programs.push(Program { id: id("miga"), name: id("miga"), ..Default::default() });
    // Lleva tanto sin abrirse que va antes que el otro, que ocupa ocho veces más.
    pc.stats.insert(id("miga"), ProgramStats { last_used: Some(Utc::now() - Duration::days(4000)), ..Default::default() });
    let mut g = ground();
    // Un giga de los dos pequeños que había entre los programas.
    g.strata[1].stones.push(stone("Miga", r"C:\Program Files\Miga", 1, app("miga")));
    let mut room = pc.room(&g);
    let miga = |room: &Room| ticked(room).contains(&Thing::Idle(id("miga")));
    // Sin ella se llega a 111.
    assert!([100, 104, 111].iter().all(|n| room.choose(n * GB) && !miga(&room)));
    assert!(room.choose(112 * GB) && miga(&room), "con ella se llega");
    assert!(!room.choose(113 * GB) && miga(&room), "pedir más no da menos");
    // Si lo que falta es poco, también cuenta.
    let mut room = Pc { junk: Vec::new(), kept: 0, snags: vec![("juego", Why::Host), ("olvidado", Why::Host)], ..pc }.room(&g);
    assert!(room.choose(GB) && miga(&room));
}

/// Con cualquier lista: llega si se puede, no marca de más y solo marca lo que puede.
#[test]
fn elegir_con_listas_al_azar() {
    let mut dice = Dice(12345);
    for round in 0..3000 {
        let offers: Vec<Offer> = (0..1 + dice.roll(12)).map(|i| {
            let thing = match dice.roll(6) { 0 => Thing::Temp, 1 => Thing::Caches, 2 => Thing::Kept, 3 => Thing::Bin, 4 => Thing::Used(i.to_string()), _ => Thing::Idle(i.to_string()) };
            Offer { thing, now: if dice.roll(8) == 0 { 0 } else { dice.roll(100) }, later: dice.roll(9), days: None, here: None, ticked: false }
        }).collect();
        let total: u64 = offers.iter().filter(|o| o.is_easy()).map(|o| o.now).sum();
        let patches = offers.iter().enumerate().flat_map(|(i, o)| [Patch { who: vec![(i, false)], at: None, bytes: o.now }, Patch { who: vec![(i, true)], at: None, bytes: o.later }]).collect();
        let mut room = Room { ground: ground(), offers, patches, owners: BTreeMap::new(), kept: Vec::new() };
        let need = dice.roll(total * 2 + 2);
        assert_eq!(room.choose(need), total >= need, "{round}");
        assert!(room.ticked().all(|o| o.is_easy() && o.now > 0));
        if total < need {
            assert_eq!(room.gain().0, total, "{round}: si no se llega, todo");
        } else {
            assert!(room.ticked().filter(|o| o.thing != Thing::Temp).all(|o| room.gain().0 - o.now < need), "{round}: sobra algo de {room:?}");
        }
    }
}

/// Números al azar, siempre los mismos.
struct Dice(u64);

impl Dice {
    /// De 0 a `n - 1`.
    fn roll(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
}

#[test]
fn las_cifras_que_se_ofrecen_estan_por_encima_de_lo_libre_y_se_alcanzan() {
    let mut room = pc().room(&ground());
    let mut goals = |free: u64| {
        room.ground.drive.free = free * GB;
        room.goals().iter().map(|n| n / GB).collect::<Vec<_>>()
    };
    // Hay 20 libres y se podría llegar a 175.
    assert_eq!(goals(20), [30, 40, 50, 75]);
    assert_eq!(goals(29), [40, 50, 75, 100], "30 ya casi están");
    room.offers.clear();
    assert!(Room { patches: Vec::new(), ..room }.goals().is_empty());
}

#[test]
fn se_ve_como_quedara_antes_de_hacerlo() {
    let g = ground();
    let mut room = pc().room(&g);
    let mut flat = g.clone();
    flat.strata.iter_mut().flat_map(|s| &mut s.stones).for_each(|x| x.inside.clear());
    assert_eq!(room.preview(), flat, "sin nada marcado es el mismo disco");

    // Cada cosa por su lado, y todas a la vez.
    for i in 0..room.offers().len() {
        let thing = room.offers()[i].thing.clone();
        tick(&mut room, std::slice::from_ref(&thing));
        let after = room.preview();
        square(&after);
        assert_eq!(after.drive.free, g.drive.free + room.gain().0, "{thing:?}");
        assert_eq!(of(&after, Layer::Windows), of(&g, Layer::Windows), "{thing:?} sale de donde está");
        assert_eq!(room.preview_of(&[thing]), after);
    }
    room.offers.iter_mut().for_each(|o| o.ticked = true);
    let after = room.preview();
    square(&after);
    assert_eq!(after.drive.free, 175 * GB);
    assert_eq!(of(&after, Layer::Yours), Some(100), "lo del usuario sigue entero");
    assert_eq!((of(&after, Layer::Programs), of(&after, Layer::Games), of(&after, Layer::Trash)), (Some(2), None, Some(2)));
    assert_eq!(of(&after, Layer::Kept), Some(18), "se vacía y entra lo que se quita después");
    assert_eq!(stones(&after).find(|(_, s)| s.what == What::Kept).unwrap().1.bytes, 18 * GB);
    assert_eq!((of(&after, Layer::Data), of(&after, Layer::Windows)), (None, Some(203)), "la caché no estaba a la vista: era de lo pequeño");
    let programs: Vec<_> = stones(&after).filter(|(_, s)| matches!(s.what, What::Program(_))).collect();
    assert!(programs.is_empty(), "{programs:?}");
}

/// Una caché que está en lo que guarda su programa, o en una sobra, se gana una vez.
#[test]
fn lo_que_esta_dentro_de_otra_cosa_cuenta_una_vez() {
    let mut pc = pc();
    pc.junk = vec![group(JunkKind::AppCache, vec![item(r"C:\Program Files\Usado\cache", 20), item(r"C:\Users\Ana\AppData\Roaming\Olvidado\Cache", 4), item(r"C:\ProgramData\Viejo\x\Cache", 5)])];
    let (g, mut room) = (ground(), pc.room(&ground()));
    let (usado, olvidado) = (Thing::Used(id("usado")), Thing::Idle(id("olvidado")));
    for (things, now, later) in [
        (vec![Thing::Caches], 29, 0),
        (vec![usado.clone()], 30, 0),
        (vec![usado.clone(), Thing::Caches], 29 + 10, 0),
        (vec![olvidado.clone()], 8, 6),
        (vec![olvidado.clone(), Thing::Caches], 29 + 8, 2), // la caché ya no hay que guardarla
        (vec![Thing::Gone], 0, 12),
        (vec![Thing::Gone, Thing::Caches], 29, 7),
        (vec![usado.clone(), olvidado, Thing::Gone, Thing::Caches], 29 + 10 + 8, 2 + 7),
    ] {
        tick(&mut room, &things);
        assert_eq!(room.gain(), (now * GB, later * GB), "{things:?}");
        let after = room.preview();
        square(&after);
        assert_eq!((after.drive.free / GB, of(&after, Layer::Windows)), (20 + now, of(&g, Layer::Windows)), "{things:?}");
        let sum = room.offers().iter().zip(room.shares()).filter(|(o, _)| o.ticked).fold((0, 0), |n, (_, s)| (n.0 + s.0, n.1 + s.1));
        assert_eq!(sum, room.gain(), "lo que dice cada fila suma lo que dice el total");
    }
    // Lo que daría una sin marcar tiene en cuenta lo marcado.
    let share = |room: &Room, t: &Thing| room.offers().iter().zip(room.shares()).find(|(o, _)| o.thing == *t).map(|(_, s)| (s.0 / GB, s.1 / GB)).unwrap();
    tick(&mut room, &[]);
    assert_eq!(share(&room, &usado), (30, 0));
    tick(&mut room, &[Thing::Caches]);
    assert_eq!(share(&room, &usado), (10, 0));
    // Y para llegar a algo no se cuenta con lo que ya se ha ido.
    assert!(room.goals().iter().all(|goal| *goal <= 20 * GB + (29 + 10 + 8 + 9 + 4 + 90 + 10) * GB));
}

/// Una sobra puede estar dentro de otra del mismo grupo: se va con ella, y lo que ocupa ya está contado.
#[test]
fn una_sobra_dentro_de_otra_no_suma() {
    let mut pc = pc();
    pc.gone.items.push(left(3, r"C:\ProgramData\Viejo\datos", 5, Confidence::High));
    let mut room = pc.room(&ground());
    for on in [vec![], vec![Thing::Gone]] {
        tick(&mut room, &on);
        let gone = room.offers().iter().position(|o| o.thing == Thing::Gone).unwrap();
        assert_eq!((room.offers()[gone].later, room.shares()[gone]), (12 * GB, (0, 12 * GB)), "{on:?}");
    }
    // Y al ordenar tampoco: el que más ocupa va primero.
    let of = |who: &str, l: Leftover| Leftover { owner: Some(who.into()), ..l };
    pc.gone.items = vec![of("Dos veces", left(1, r"C:\Juegos\A", 6, Confidence::Medium)), of("Dos veces", left(2, r"C:\Juegos\A\b", 5, Confidence::Medium)), of("Una", left(3, r"C:\Juegos\C", 8, Confidence::Medium))];
    let maybe: Vec<_> = list(&pc.room(&ground())).into_iter().filter(|(t, ..)| matches!(t, Thing::Maybe(_))).collect();
    assert_eq!(maybe, [(Thing::Maybe(id("Una")), 0, 8), (Thing::Maybe(id("Dos veces")), 0, 6)]);
}

/// Un programa del que solo ocupa la caché no se ofrece: con quitar la caché basta.
#[test]
fn si_solo_ocupa_la_cache_no_hace_falta_quitar_el_programa() {
    let mut pc = pc();
    pc.junk = vec![group(JunkKind::AppCache, vec![item(r"C:\Users\Ana\AppData\Roaming\Olvidado\Cache", 6)])];
    let mut g = ground();
    // Su carpeta es tan pequeña que no sale.
    g.strata[1].stones.retain(|x| x.name != "Olvidado");
    g.strata[1].bytes -= 8 * GB;
    g.drive.free += 8 * GB;
    let room = pc.room(&g);
    assert!(!room.offers().iter().any(|o| o.thing == Thing::Idle(id("olvidado"))));
    assert_eq!(room.whose(Layer::Data, &g.strata[3].stones[1]), Some(Err(Why::Small)));
}

/// Un equipo inventado: carpetas unas dentro de otras, y cachés, sobras y programas donde caigan. Lo que se gana es lo que
/// ocupan las que se quitan, contada cada una una vez.
#[test]
fn las_cuentas_salen_con_cualquier_mezcla() {
    let mut dice = Dice(987_654_321);
    for round in 0..400 {
        // Cada carpeta tiene un archivo con lo suyo y cuelga de otra de antes, o de la raíz.
        let mut dirs: Vec<(String, u64)> = Vec::new();
        for i in 0..4 + dice.roll(20) {
            let up = if i == 0 || dice.roll(3) == 0 { "C:".to_string() } else { dirs[dice.roll(i) as usize].0.clone() };
            dirs.push((format!(r"{up}\d{i}"), (1 + dice.roll(9)) * GB));
        }
        // De cuál es cada una: de un programa, una carpeta del mapa sin dueño, una caché, algo de paso o una sobra.
        let kinds: Vec<u64> = dirs.iter().map(|_| dice.roll(7)).collect();
        let under = |dir: &str| dirs.iter().filter(|(p, _)| up(p).any(|u| u == dir)).map(|(p, _)| p.clone()).collect::<Vec<_>>();
        let size = |paths: &[String]| paths.iter().map(|p| dirs.iter().find(|(q, _)| q == p).unwrap().1).sum::<u64>();
        let is_stone = |i: usize| kinds[i] <= 2;
        // Lo de una piedra es lo que tiene dentro que no es de otra.
        let own = |i: usize| -> Vec<String> {
            let nearest = |p: &str| up(p).find_map(|u| (0..dirs.len()).find(|n| dirs[*n].0 == u && is_stone(*n)));
            under(&dirs[i].0).into_iter().filter(|p| nearest(p) == Some(i)).collect()
        };
        // Raíz no llama sobra a lo que tiene dentro un programa.
        let hosts = |i: usize| (0..dirs.len()).any(|n| kinds[n] <= 1 && up(&dirs[n].0).any(|u| u == dirs[i].0));
        let mut g = ground();
        g.strata = vec![Stratum { layer: Layer::Programs, bytes: 0, stones: Vec::new() }, Stratum { layer: Layer::Data, bytes: 0, stones: Vec::new() }, Stratum { layer: Layer::Windows, bytes: 0, stones: Vec::new() }];
        let (mut pc, mut truth) = (Pc { junk: Vec::new(), kept: 0, bin: 0, ..pc() }, Vec::new());
        (pc.programs, pc.gone.items) = (Vec::new(), Vec::new());
        let (mut temp, mut caches) = (Vec::new(), Vec::new());
        for (i, (path, _)) in dirs.iter().enumerate() {
            let whole = under(path);
            let l = match kinds[i] { 0 => 0, 1 | 2 => 1, _ => 9 };
            if l < 9 {
                // Puede ser de un programa que ya ha salido: donde vive y lo que guarda, una dentro de otra o cada una por su lado.
                let known = pc.programs.get(dice.roll(3) as usize).map_or(path, |p: &Program| &p.id).clone();
                let (own, what) = (own(i), if kinds[i] == 2 { What::Folder } else { app(&known) });
                g.strata[l].bytes += size(&own);
                g.strata[l].stones.push(Stone { bytes: size(&own), ..stone(path, path, 0, what) });
                if kinds[i] <= 1 {
                    if known == *path {
                        pc.programs.push(Program { id: path.clone(), name: path.clone(), ..Default::default() });
                    }
                    truth.push((Thing::Used(known), own, l == 1));
                }
                continue;
            }
            let it = JunkItem { size: size(&whole), ..item(path, 0) };
            match kinds[i] {
                3 => caches.push(it),
                4 => temp.push(it),
                _ if hosts(i) => continue,
                _ => pc.gone.items.push(Leftover { size: size(&whole), ..left(i as u32, path, 0, if kinds[i] == 5 { Confidence::High } else { Confidence::Medium }) }),
            }
            let thing = match kinds[i] { 3 => Thing::Caches, 4 => Thing::Temp, 5 => Thing::Gone, _ => Thing::Maybe(winpath::file_name(path)) };
            truth.push((thing, whole, kinds[i] > 4));
        }
        pc.junk = vec![group(JunkKind::CrashReports, temp), group(JunkKind::AppCache, caches)];
        let total = dirs.iter().map(|(_, b)| b).sum::<u64>();
        // Lo que no está en ninguna piedra es pequeño.
        let seen: u64 = g.strata.iter().map(|s| s.bytes).sum();
        g.strata[1].bytes += total - seen;
        g.strata[2].bytes = 100 * GB;
        g.drive.total = total + 100 * GB + g.drive.free;
        g.strata.iter_mut().for_each(|s| s.stones.sort_by_key(|x| Reverse(x.bytes)));

        let mut room = pc.room(&g);
        for _ in 0..12 {
            room.offers.iter_mut().for_each(|o| o.ticked = dice.roll(2) == 0);
            // De verdad: se quita primero lo de paso, después las cachés, las sobras y al final los programas.
            let (mut gone, mut won) = (HashSet::new(), (0, 0));
            for thing in room.ticked().map(|o| o.thing.clone()).collect::<Vec<_>>() {
                for (_, paths, stays) in truth.iter().filter(|(t, ..)| *t == thing) {
                    for p in paths.iter().filter(|p| gone.insert((*p).clone())) {
                        *(if *stays { &mut won.1 } else { &mut won.0 }) += size(std::slice::from_ref(p));
                    }
                }
            }
            assert_eq!(room.gain(), won, "{round}: {dirs:?} {kinds:?} {:?}", ticked(&room));
            let after = room.preview();
            assert_eq!(after.strata.iter().map(|s| s.bytes).sum::<u64>(), after.drive.total - after.drive.free);
            assert_eq!((after.drive.free, of(&after, Layer::Windows)), (g.drive.free + won.0, Some(100)), "{round}: {dirs:?} {kinds:?} {:?}", ticked(&room));
        }
    }
}

/// Si las cifras no cuadran (el disco ha cambiado, o hay algo que no se ha podido medir), el dibujo no se rompe.
#[test]
fn aunque_las_cifras_no_cuadren() {
    // Una caché que no sale en el mapa, mayor que lo pequeño que hay en los datos: lo demás sale de Windows.
    let mut room = Pc { junk: vec![group(JunkKind::AppCache, vec![item(r"C:\Sin mapa\Cache", 5)])], ..pc() }.room(&ground());
    tick(&mut room, &[Thing::Caches]);
    let after = room.preview();
    square(&after);
    assert_eq!((of(&after, Layer::Data), of(&after, Layer::Windows), after.drive.free), (Some(18), Some(199), 25 * GB));
    // Se quita más de lo que hay ocupado.
    let mut g = ground();
    g.drive.free = 450 * GB;
    let mut room = pc().room(&g);
    room.offers.iter_mut().for_each(|o| o.ticked = true);
    assert_eq!(room.preview().drive.free, 500 * GB);
}

/// De sus copias de las actualizaciones Windows solo dice cuánto ocupan: salen de lo suyo.
#[test]
fn las_copias_de_windows_salen_de_windows() {
    let copies = JunkGroup { bytes: 2 * GB, ..group(JunkKind::DeliveryCache, Vec::new()) };
    let mut room = Pc { junk: vec![copies], ..pc() }.room(&ground());
    assert_eq!(list(&room)[0], (Thing::Temp, 2, 0));
    tick(&mut room, &[Thing::Temp]);
    let after = room.preview();
    assert_eq!((of(&after, Layer::Windows), after.drive.free), (Some(201), 22 * GB));
}

#[test]
fn de_quien_es_una_piedra() {
    let (g, room) = (ground(), pc().room(&ground()));
    let whose = |name: &str| stones(&g).find(|(_, s)| s.name == name).and_then(|(at, s)| room.whose(g.strata[at.0].layer, s)?.ok()).map(|i| room.offers()[i].thing.clone());
    assert_eq!(whose("Juego"), Some(Thing::Idle(id("juego"))), "no es de la tienda que lo tiene dentro");
    assert_eq!(whose("Usado"), Some(Thing::Used(id("usado"))));
    assert_eq!(whose("Dos sitios"), Some(Thing::Used(id("dos"))));
    assert_eq!((whose("Viejo"), whose("Papelera")), (Some(Thing::Gone), Some(Thing::Bin)));
    assert_eq!((whose("Vídeos"), whose("Windows")), (None, None));
    assert_eq!(whose("Temp"), Some(Thing::Temp), "aunque no se vaya entera");
    // De dos que se la llevan, la que se quita primero.
    let room = Pc { junk: vec![group(JunkKind::AppCache, vec![item(r"C:\ProgramData\Viejo", 12)])], ..pc() }.room(&g);
    let old = stones(&g).find(|(_, s)| s.name == "Viejo").unwrap().1;
    assert_eq!(room.whose(Layer::Data, old).map(|w| room.offers()[w.unwrap()].thing.clone()), Some(Thing::Caches));
    let mut up = Pc { junk: vec![group(JunkKind::AppCache, vec![item(r"C:\ProgramData\Viejo", 12)])], ..pc() };
    up.gone.items = vec![left(1, r"C:\ProgramData", 13, Confidence::High)];
    let room = up.room(&g);
    assert_eq!(room.whose(Layer::Data, old).map(|w| room.offers()[w.unwrap()].thing.clone()), Some(Thing::Caches), "aunque la otra esté más arriba");
    // Si lo único de paso está en otro sitio, marcarlo no se lleva nada de ella.
    let room = Pc { junk: vec![group(JunkKind::CrashReports, vec![item(r"C:\Windows\Minidump\a.dmp", 1)])], ..pc() }.room(&g);
    let temp = stones(&g).find(|(_, s)| s.name == "Temp").unwrap().1;
    assert_eq!((room.offers()[0].thing.clone(), room.whose(Layer::Trash, temp)), (Thing::Temp, None));
}

/// Hay programas que se instalan dentro de la carpeta en la que guardan sus cosas: lo uno lo quita su desinstalador, y lo otro
/// se queda guardado.
#[test]
fn un_programa_dentro_de_lo_que_guarda() {
    let mut g = ground();
    g.strata[1].stones[2].path = r"C:\Users\Ana\AppData\Roaming\Olvidado\app".into();
    let mut room = pc().room(&g);
    assert_eq!(list(&room).last_chunk::<3>().unwrap()[0], (Thing::Idle(id("olvidado")), 8, 6));
    assert!(stones(&g).filter(|(_, s)| s.what == app("olvidado")).all(|(at, s)| room.whose(g.strata[at.0].layer, s).is_some_and(|w| w.is_ok())));
    tick(&mut room, &[Thing::Idle(id("olvidado"))]);
    assert_eq!((room.gain(), stones(&room.preview()).filter(|(_, s)| s.what == app("olvidado")).count()), ((8 * GB, 6 * GB), 0));
}

/// Al quitar un juego de Epic se queda en su carpeta lo que no puso Epic: no se promete. Lo que haya dentro que se quite
/// por otro lado, sí.
#[test]
fn lo_que_deja_un_juego_no_se_promete() {
    let g = ground();
    let saves = r"C:\Program Files\Usado\Juegos\Juego\Cache";
    let mut pc = Pc { leaves: vec![("juego", 3)], ..pc() };
    let game = |room: &Room| list(room).into_iter().find(|(t, ..)| *t == Thing::Idle(id("juego"))).unwrap();
    let mut room = pc.room(&g);
    assert_eq!(game(&room), (Thing::Idle(id("juego")), 87, 0));
    tick(&mut room, &[Thing::Idle(id("juego"))]);
    let after = room.preview();
    assert_eq!((room.gain(), of(&after, Layer::Games), after.drive.free), ((87 * GB, 0), Some(3), 107 * GB));
    square(&after);
    assert_eq!(room.whose(Layer::Games, &g.strata[2].stones[0]).unwrap().map(|i| room.offers()[i].thing.clone()), Ok(Thing::Idle(id("juego"))));
    pc.junk.push(group(JunkKind::AppCache, vec![item(saves, 10)]));
    let mut room = pc.room(&g);
    assert_eq!(game(&room).1, 87);
    tick(&mut room, &[Thing::Caches, Thing::Idle(id("juego"))]);
    assert_eq!((room.gain(), of(&room.preview(), Layer::Games)), ((88 * GB, 0), Some(3)), "y el giga de la caché del navegador");
    // Si se queda todo no hay nada que ganar.
    pc.leaves[0].1 = 90;
    assert!(!pc.room(&g).offers().iter().any(|o| o.thing == Thing::Idle(id("juego"))));
    // Se descuenta una vez, aunque tenga dos carpetas, y no de lo que guarda fuera.
    let two = list(&Pc { leaves: vec![("dos", 3), ("olvidado", 5)], ..pc }.room(&g));
    assert!([(Thing::Used(id("dos")), 7, 0), (Thing::Idle(id("olvidado")), 3, 6)].iter().all(|x| two.contains(x)), "{two:?}");
}

/// Una carpeta del mapa puede no tener más que lo que se limpia de ella: entonces se va con ello.
#[test]
fn una_carpeta_que_solo_tiene_lo_que_se_limpia() {
    let dumps = r"C:\Users\Ana\AppData\Local\CrashDumps";
    let mut g = ground();
    g.strata[3].stones[0] = Stone { bytes: 12 * GB, ..stone("CrashDumps", dumps, 0, What::Folder) };
    let whose = |some: u64| {
        let room = Pc { junk: vec![group(JunkKind::CrashReports, vec![item(&format!(r"{dumps}\a.dmp"), some), item(&format!(r"{dumps}\b.dmp"), 2)])], ..pc() }.room(&g);
        room.whose(Layer::Data, &g.strata[3].stones[0]).map(|w| room.offers()[w.unwrap()].thing.clone())
    };
    assert_eq!((whose(10), whose(9)), (Some(Thing::Temp), None));
}

#[test]
fn de_cada_disco_se_limpia_solo_lo_suyo() {
    let mut pc = pc();
    let copies = |bytes| JunkGroup { bytes, ..group(JunkKind::DeliveryCache, Vec::new()) };
    pc.junk.extend([copies(2 * GB), group(JunkKind::CrashReports, vec![item(r"D:\Volcados\a", 1)]), JunkGroup { bytes: 7 * GB, ..group(JunkKind::RecycleBin, Vec::new()) }]);
    let of = |thing: Thing, root: &str| junk(&thing, &pc.junk, root, root == r"C:\").iter().map(|g| (g.kind, g.items.len(), g.bytes / GB, g.selected)).collect::<Vec<_>>();
    assert_eq!(of(Thing::Temp, r"C:\"), [(JunkKind::UserTemp, 2, 3, true), (JunkKind::DeliveryCache, 0, 2, true)]);
    assert_eq!(of(Thing::Temp, r"D:\"), [(JunkKind::CrashReports, 1, 1, true)], "las copias de Windows están en el suyo");
    assert_eq!(of(Thing::Caches, r"C:\"), [(JunkKind::BrowserCache, 1, 1, true)]);
    assert_eq!(of(Thing::Caches, r"D:\"), [(JunkKind::BrowserCache, 1, 50, true)]);
    let bin = |root: &str| junk(&Thing::Bin, &pc.junk, root, root == r"C:\").iter().flat_map(|g| &g.items).map(|i| i.path.clone()).collect::<Vec<_>>();
    assert_eq!((bin(r"C:\"), bin(r"D:\")), (vec![id(r"C:\$Recycle.Bin")], vec![id(r"D:\$Recycle.Bin")]), "cada disco tiene la suya");
    assert_eq!(junk(&Thing::Bin, &[], r"C:\", true).len(), 1, "aunque estuviera vacía al buscar");
    let busy: Vec<_> = pc.junk.iter().map(|g| JunkGroup { busy: Some("Chrome".into()), ..g.clone() }).collect();
    assert!(junk(&Thing::Caches, &busy, r"C:\", true).is_empty());
}

/// La cifra de la papelera es la del usuario en ese disco: la carpeta tiene también las de las otras cuentas.
#[test]
fn la_papelera_es_la_del_usuario() {
    let room = Pc { bin: 1, ..pc() }.room(&ground());
    assert!(list(&room).contains(&(Thing::Bin, 1, 0)));
    let mut room = room;
    tick(&mut room, &[Thing::Bin]);
    assert_eq!(of(&room.preview(), Layer::Trash), Some(8), "la de los demás se queda");
    assert!(!Pc { bin: 0, ..pc() }.room(&ground()).offers().iter().any(|o| o.thing == Thing::Bin));
}

/// Otra cuenta del mismo disco: lo que había marcado el usuario sigue marcado, y lo que ya no está, no.
#[test]
fn lo_marcado_pasa_a_la_cuenta_siguiente() {
    let mut was = pc().room(&ground());
    tick(&mut was, &[Thing::Bin, Thing::Caches, Thing::Idle(id("juego"))]);
    let mut pc = Pc { bin: 0, ..pc() };
    pc.stats.get_mut("juego").unwrap().running_processes = 1;
    let mut room = pc.room(&ground());
    room.tick_like(&was);
    assert_eq!(ticked(&room), [Thing::Caches], "el juego se ha abierto: ya no es lo que se marcó");
    room.flip(0);
    room.flip(99);
    assert_eq!(ticked(&room), [Thing::Temp, Thing::Caches]);
}

fn everything(e: &Engine) -> (Vec<Program>, Vec<JunkGroup>, ScanReport) {
    (e.programs(), e.junk(&|_| {}), e.orphans(&|_| {}))
}

/// Todo de verdad, con el equipo de la demostración: medir, ofrecer, marcar y ver cómo quedará.
#[test]
fn en_el_equipo_de_la_demostracion() {
    let e = Engine::new(demo_platform());
    let (programs, junk, gone) = everything(&e);
    let known = Known { programs: &programs, junk: &junk, gone: &gone, permanent: false };
    for drive in e.drives() {
        let g = e.ground(&drive, &programs, &AtomicBool::new(false), &|_| {}).unwrap();
        square(&g);
        let mut room = e.room(g.clone(), &known);
        assert!(!room.offers().is_empty(), "{}", drive.root);
        assert_eq!(room.offers().iter().any(|o| o.thing == Thing::Bin), drive.root == r"C:\", "la papelera es la de ese disco");
        // Un programa sale de sus piedras, y ninguna de otro se toca: tampoco la de la tienda que lo tiene dentro.
        let others = |g: &Ground, id: &str| stones(g).filter(|(at, s)| g.strata[at.0].layer != Layer::Windows && s.what != What::Kept && s.what != What::Program(id.into())).map(|(_, s)| (s.path.clone(), s.bytes)).collect::<Vec<_>>();
        for i in 0..room.offers().len() {
            let (Thing::Idle(id) | Thing::Used(id)) = room.offers()[i].thing.clone() else { continue };
            assert_ne!(id, "reg:hklm32:Steam", "se llevaría sus juegos");
            room.offers.iter_mut().enumerate().for_each(|(n, o)| o.ticked = n == i);
            let after = room.preview();
            assert_eq!(others(&after, &id), others(&g, &id), "{id}");
            // De lo que guarda fuera pueden quedar cosas del usuario, y en la carpeta de uno de Epic, lo que no puso Epic.
            let mine = |g: &Ground| stones(g).filter(|(at, s)| room.whose(g.strata[at.0].layer, s) == Some(Ok(i))).map(|(at, s)| (g.strata[at.0].layer, s.bytes)).collect::<Vec<_>>();
            assert!(!mine(&g).is_empty() && mine(&after).iter().all(|(l, _)| *l == Layer::Data || id.starts_with("epic:")), "{id}");
            if let Some((_, left)) = [("epic:Orbita", 240 << 20), ("epic:Cobre", 0)].iter().find(|(epic, _)| *epic == id) {
                assert_eq!(mine(&after).iter().filter(|(l, _)| *l != Layer::Data).map(|(_, bytes)| bytes).sum::<u64>(), *left, "{id}: su mod se queda");
            }
        }
        for goal in room.goals() {
            let enough = room.choose(goal - g.drive.free);
            let after = room.preview();
            square(&after);
            assert_eq!(enough, after.drive.free >= goal);
        }
        room.choose(u64::MAX);
        let after = room.preview();
        square(&after);
        // De Windows solo falta lo que estaba en Windows: sus copias de las descargas y lo suyo de paso.
        let windows = |g: &Ground| g.strata.iter().find(|s| s.layer == Layer::Windows).map_or(0, |s| s.bytes);
        let its = room.patches.iter().filter(|x| x.who.iter().any(|(i, _)| room.offers[*i].ticked) && !matches!(x.at, Some(At::Small)) && !matches!(x.at, Some(At::Stone((l, _))) if g.strata[l].layer != Layer::Windows));
        assert_eq!(windows(&g) - windows(&after), its.map(|x| x.bytes).sum::<u64>(), "{}", drive.root);
    }
}

/// Un programa que no se puede quitar junto con otros no se marca solo ni se promete.
#[test]
fn lo_que_no_quitaria_varios_a_la_vez_no_se_ofrece() {
    let dirs = KnownDirs::standard("Ana");
    let (fs, now) = (Arc::new(MemFs::new()), std::time::SystemTime::now());
    let p = Platform { reg: Arc::new(MemRegistry::new()), fs: fs.clone(), sys: Arc::new(NullSystem::default()), env: Arc::new(dirs.env_map()), dirs, demo: true };
    let home = |name: &str| format!(r"C:\Program Files\{name}");
    let prog = |name: &str, uninstall: Option<String>| Program { id: id(name), name: id(name), install_location: Some(home(name)), uninstall_string: uninstall, ..Default::default() };
    for name in ["Sano", "Guarda", "Manco", "Perdido", "Casa"] {
        fs.add_file(&format!(r"{}\{name}.exe", home(name)), 100 << 20, now).add_file(&format!(r"{}\unins000.exe", home(name)), 1000, now);
    }
    fs.add_file(&format!(r"{}\saves\partida1.sav", home("Guarda")), 1 << 20, now).add_file(&format!(r"{}\Juegos\Dentro\dentro.exe", home("Casa")), 100 << 20, now);
    let own = |name: &str| Some(format!(r#""{}\unins000.exe""#, home(name)));
    let mut programs = vec![prog("Sano", own("Sano")), prog("Guarda", own("Guarda")), prog("Manco", None), prog("Perdido", Some(format!(r#""{}\no-existe.exe""#, home("Perdido")))), prog("Casa", own("Casa"))];
    programs.push(Program { install_location: Some(format!(r"{}\Juegos\Dentro", home("Casa"))), ..prog("Dentro", own("Sano")) });
    let e = Engine::new(p);
    let stones = programs.iter().map(|x| Stone { bytes: 100 << 20, ..stone(&x.name, x.install_location.as_deref().unwrap(), 0, app(&x.id)) }).collect::<Vec<_>>();
    let mut g = ground();
    g.strata = vec![Stratum { layer: Layer::Programs, bytes: 600 << 20, stones }];
    let room = e.room(g.clone(), &Known { programs: &programs, junk: &[], gone: &ScanReport::default(), permanent: false });
    let said: Vec<_> = g.strata[0].stones.iter().map(|x| room.whose(Layer::Programs, x).unwrap().map(|i| room.offers()[i].thing.clone())).collect();
    assert_eq!(said, [Ok(Thing::Used(id("Sano"))), Err(Why::Yours), Err(Why::NoUninstaller), Err(Why::NoUninstaller), Err(Why::Host), Ok(Thing::Used(id("Dentro")))]);
    // Es lo mismo que diría al ir a quitarlos.
    assert!(e.prepare(&programs[1]).yours.is_some());
    assert!(matches!(e.run_uninstaller(&programs[2], false, false, &AtomicBool::new(false)), Ok(UninstallOutcome::NoUninstaller)));
}

/// Se mira si hay cosas del usuario en la carpeta del programa, que se la lleva su desinstalador, esté en el disco que esté. En
/// lo que guarda fuera no hace falta: eso lo quita Raíz después, y lo del usuario se queda.
#[test]
fn donde_se_mira_si_hay_cosas_del_usuario() {
    let dirs = KnownDirs::standard("Ana");
    let (fs, now) = (Arc::new(MemFs::new()), std::time::SystemTime::now());
    let p = Platform { reg: Arc::new(MemRegistry::new()), fs: fs.clone(), sys: Arc::new(NullSystem::default()), env: Arc::new(dirs.env_map()), dirs, demo: true };
    let home = |name: &str| format!(r"D:\{name}");
    let data = |name: &str| format!(r"C:\Users\Ana\AppData\Roaming\{name}");
    let programs = ["Sereno", "Lejano"].map(|name| {
        fs.add_file(&format!(r"{}\{name}.exe", home(name)), 200 << 20, now).add_file(&format!(r"{}\unins000.exe", home(name)), 1000, now).add_file(&format!(r"{}\datos.bin", data(name)), 100 << 20, now);
        Program { id: id(name), name: id(name), install_location: Some(home(name)), uninstall_string: Some(format!(r#""{}\unins000.exe""#, home(name))), ..Default::default() }
    });
    // Las partidas de uno están en lo que guarda fuera; las del otro, en su carpeta, que está en otro disco.
    for dir in [data("Sereno"), home("Lejano")] {
        fs.add_file(&format!(r"{dir}\saves\partida1.sav"), 1 << 20, now);
    }
    let e = Engine::new(p);
    let room = |root: &str| {
        let drive = Drive { root: root.into(), label: String::new(), total: 500 * GB, free: 20 * GB };
        let g = e.ground(&drive, &programs, &AtomicBool::new(false), &|_| {}).unwrap();
        let room = e.room(g.clone(), &Known { programs: &programs, junk: &[], gone: &ScanReport::default(), permanent: false });
        stones(&g).filter_map(|(at, s)| Some((s.name.clone(), room.whose(g.strata[at.0].layer, s)?.err()))).collect::<BTreeMap<_, _>>()
    };
    assert_eq!(room(r"C:\"), [(id("Lejano"), Some(Why::Yours)), (id("Sereno"), Some(Why::Mixed))].into(), "del segundo no se ofrece lo de fuera, pero el programa sí");
    assert_eq!(room(r"D:\"), [(id("Lejano"), Some(Why::Yours)), (id("Sereno"), None)].into());
}

/// Los que se instalan con Windows Installer muchas veces no dicen dónde están. Lo suyo en «Archivos de programa» lo quita su
/// desinstalador, como lo de cualquier otro, y si tiene dentro cosas del usuario tampoco se ofrece.
#[test]
fn el_que_no_dice_donde_esta() {
    let dirs = KnownDirs::standard("Ana");
    let (fs, now) = (Arc::new(MemFs::new()), std::time::SystemTime::now());
    let p = Platform { reg: Arc::new(MemRegistry::new()), fs: fs.clone(), sys: Arc::new(NullSystem::default()), env: Arc::new(dirs.env_map()), dirs, demo: true };
    let home = |name: &str| format!(r"C:\Program Files\Fabricante {name}\{name}");
    let msi = |name: &str, code: &str| Program { id: id(name), name: id(name), publisher: Some(format!("Fabricante {name}")), uninstall_string: Some(format!("MsiExec.exe /X{{{code}}}")), msi_product_code: Some(format!("{{{code}}}")), ..Default::default() };
    let programs = [msi("Navegante", "11111111-2222-3333-4444-555555555555"), msi("Aventurero", "66666666-7777-8888-9999-000000000000")];
    for x in &programs {
        fs.add_file(&format!(r"{}\{}.exe", home(&x.name), x.name), 500 << 20, now).add_file(&format!(r"C:\ProgramData\Fabricante {0}\{0}\datos.bin", x.name), 100 << 20, now);
    }
    fs.add_file(&format!(r"{}\saves\partida1.sav", home("Aventurero")), 1 << 20, now);
    let e = Engine::new(p);
    let drive = Drive { root: r"C:\".into(), label: String::new(), total: 500 * GB, free: 20 * GB };
    let g = e.ground(&drive, &programs, &AtomicBool::new(false), &|_| {}).unwrap();
    let of = |layer| g.strata.iter().find(|s| s.layer == layer).unwrap().stones.iter().map(|s| (s.name.as_str(), s.bytes >> 20)).collect::<Vec<_>>();
    assert_eq!((of(Layer::Programs), of(Layer::Data)), (vec![("Aventurero", 501), ("Navegante", 500)], vec![("Aventurero", 100), ("Navegante", 100)]));
    let room = e.room(g.clone(), &Known { programs: &programs, junk: &[], gone: &ScanReport::default(), permanent: false });
    assert_eq!(room.offers().iter().map(|o| (o.thing.clone(), o.now >> 20, o.later >> 20)).collect::<Vec<_>>(), [(Thing::Used(id("Navegante")), 500, 100)]);
    assert_eq!(room.whose(Layer::Programs, &g.strata.iter().find(|s| s.layer == Layer::Programs).unwrap().stones[0]), Some(Err(Why::Yours)));
}

/// El que se abre después de hacer la cuenta deja de estar olvidado.
#[test]
fn los_que_se_han_abierto_despues_se_dicen() {
    let e = Engine::new(demo_platform());
    let (programs, junk, gone) = everything(&e);
    let g = e.ground(&e.drives()[0], &programs, &AtomicBool::new(false), &|_| {}).unwrap();
    let room = e.room(g, &Known { programs: &programs, junk: &junk, gone: &gone, permanent: false });
    let idle: Vec<String> = room.offers().iter().filter_map(|o| if let Thing::Idle(id) = &o.thing { Some(id.clone()) } else { None }).collect();
    assert!(idle.len() > 2 && e.awake(&idle).is_empty(), "{idle:?}");
    let used = programs.iter().find(|p| p.name == "Spotify").unwrap();
    assert_eq!(e.awake(&[idle[0].clone(), used.id.clone()]).concat(), used.id);
}
