//! La interfaz construida de verdad, sin ventana, para comprobar lo que oye un lector de pantalla
//! y por dónde va el tabulador.

use std::time::{Duration, Instant};

use egui::accesskit::{Action, ActionRequest, Node, NodeId, Role, Toggled, TreeId};
use egui::{Context, Event, Key, Modifiers, RawInput, Rect, pos2, vec2};
use raiz_core::Engine;
use raiz_core::room::Thing;

use crate::app::{Page, RaizApp};
use crate::i18n::Lang;
use crate::worker::{Did, RoomMsg};

struct Ui {
    ctx: Context,
    app: RaizApp,
    time: f64,
    nodes: Vec<(NodeId, Node)>,
    focus: NodeId,
    shapes: Vec<egui::epaint::ClippedShape>,
    size: egui::Vec2,
    /// Dentro de cuánto se vuelve a pintar sin que pase nada.
    rest: Duration,
}

impl Ui {
    fn new(page: Page) -> Self {
        Self::open(page, None)
    }

    /// Con `shot`, la vista que piden las capturas de la demo (asistente, historial con algo...).
    fn open(page: Page, shot: Option<&str>) -> Self {
        let ctx = Context::default();
        ctx.enable_accesskit();
        let mut app = RaizApp::new(&eframe::CreationContext::_new_kittest(ctx.clone()), Engine::demo(), None);
        app.lang = Lang::Es;
        app.page = page;
        app.shot = shot.map(Into::into);
        ctx.all_styles_mut(|s| s.animation_time = 0.0);
        ctx.set_zoom_factor(1.0);
        let mut ui = Ui { ctx, app, time: 0.0, nodes: Vec::new(), focus: NodeId(0), shapes: Vec::new(), size: vec2(1240.0, 800.0), rest: Duration::ZERO };
        let start = Instant::now();
        loop {
            ui.run(Vec::new());
            let a = &ui.app;
            if a.inv.loaded && !a.inv.measuring && a.cleanup.found().is_some() && a.startup.enabled().is_some() {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(60), "la demo no termina de cargar");
            std::thread::sleep(Duration::from_millis(5));
        }
        ui.settle();
        ui
    }

    fn run(&mut self, events: Vec<Event>) {
        self.time += 0.1;
        let input = RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), self.size)), time: Some(self.time), focused: true, events, ..Default::default() };
        let mut frame = eframe::Frame::_new_kittest();
        eframe::App::logic(&mut self.app, &self.ctx, &mut frame);
        let app = &mut self.app;
        let mut out = self.ctx.run_ui(input, |ui| eframe::App::ui(app, ui, &mut frame));
        out.textures_delta.clear();
        self.shapes = out.shapes;
        self.rest = out.viewport_output.get(&egui::ViewportId::ROOT).map_or(Duration::ZERO, |v| v.repaint_delay);
        if let Some(update) = out.platform_output.accesskit_update {
            self.nodes = update.nodes;
            self.focus = update.focus;
        }
    }

    fn settle(&mut self) {
        for _ in 0..4 {
            self.run(Vec::new());
        }
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) {
        self.run(vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }]);
        self.run(vec![Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers }]);
        self.settle();
    }

    /// Lo que se oye de un nodo: su nombre.
    fn name(n: &Node) -> &str {
        n.label().or(n.value()).unwrap_or("")
    }

    /// Deja pasar fotogramas hasta que aparezca algo que empieza así.
    fn wait_for(&mut self, start: &str) {
        self.wait(start, &|_| true);
    }

    /// Lo mismo, hasta que se pueda pulsar.
    fn wait_to_click(&mut self, start: &str) {
        self.wait(start, &|n| n.supports_action(Action::Click) && !n.is_disabled());
        self.click(start);
    }

    fn wait(&mut self, start: &str, ready: &dyn Fn(&Node) -> bool) {
        let from = Instant::now();
        while !self.find(start).into_iter().any(ready) {
            assert!(from.elapsed() < Duration::from_secs(60), "no aparece «{start}»:\n{}", self.dump());
            std::thread::sleep(Duration::from_millis(5));
            self.run(Vec::new());
        }
        self.settle();
    }

    fn find(&self, start: &str) -> Vec<&Node> {
        self.nodes.iter().map(|(_, n)| n).filter(|n| !n.is_hidden() && Self::name(n).starts_with(start)).collect()
    }

    fn focused(&self) -> Option<&Node> {
        self.nodes.iter().find(|(id, _)| *id == self.focus).map(|(_, n)| n)
    }

    fn focused_name(&self) -> &str {
        self.focused().map_or("", |n| Self::name(n))
    }

    /// Pulsa algo como lo haría un lector de pantalla.
    fn click(&mut self, start: &str) {
        let id = self.nodes.iter().find(|(_, n)| Self::name(n).starts_with(start) && n.supports_action(Action::Click)).unwrap_or_else(|| panic!("no hay nada que pulsar llamado «{start}»:\n{}", self.dump())).0;
        self.run(vec![Event::AccessKitActionRequest(ActionRequest { action: Action::Click, target_tree: TreeId::ROOT, target_node: id, data: None })]);
        self.settle();
    }

    /// Hacer sitio en un disco ya medido.
    fn open_room(&mut self) {
        self.click("Hacer sitio");
        self.wait_for("Archivos que ya no sirven, ");
    }

    /// Pulsa con el ratón, tarda en soltar y mientras tanto le tiembla la mano.
    fn slow_click(&mut self, start: &str) {
        let b = self.find(start)[0].bounds().expect("se ve");
        let at = pos2((b.x0 + b.x1) as f32 / 2.0, (b.y0 + b.y1) as f32 / 2.0);
        let button = |pos, pressed| Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        self.run(vec![Event::PointerMoved(at)]);
        self.run(vec![button(at, true)]);
        for i in 0..30 {
            self.run(vec![Event::PointerMoved(at + vec2((i % 3) as f32 * 4.0, 2.0))]);
        }
        self.run(vec![button(at + vec2(8.0, 2.0), false)]);
        self.settle();
    }

    /// Pulsa Tab hasta llegar a lo que empieza así.
    fn tab_to(&mut self, start: &str) {
        for _ in 0..300 {
            if self.focused_name().starts_with(start) {
                return;
            }
            self.key(Key::Tab, Modifiers::NONE);
        }
        panic!("el tabulador no llega a «{start}»:\n{}", self.dump());
    }

    fn dump(&self) -> String {
        self.nodes
            .iter()
            .filter(|(_, n)| !n.is_hidden() && !Self::name(n).is_empty())
            .map(|(_, n)| format!("{:?} {:?} «{}»\n", n.role(), n.toggled(), Self::name(n)))
            .collect()
    }

    /// Lo que se va enfocando al pulsar Tab, en orden, hasta volver al principio. Las posiciones
    /// son las de antes de desplazar nada.
    fn tab_order(&mut self) -> Vec<(Rect, String)> {
        let before = self.nodes.clone();
        let mut seen = Vec::new();
        let mut out = Vec::new();
        for _ in 0..300 {
            self.key(Key::Tab, Modifiers::NONE);
            if seen.contains(&self.focus) {
                break;
            }
            seen.push(self.focus);
            if let Some((_, n)) = before.iter().find(|(id, _)| *id == self.focus) {
                let r = n.bounds().expect("sin sitio");
                out.push((Rect::from_min_max(pos2(r.x0 as f32, r.y0 as f32), pos2(r.x1 as f32, r.y1 as f32)), Self::name(n).to_string()));
            }
        }
        out
    }
}

/// Todas las pantallas, con las del asistente.
fn every_screen() -> Vec<(&'static str, Ui)> {
    let mut v: Vec<(&str, Ui)> = Page::ALL.iter().zip(["Inicio", "Programas", "Disco", "Limpieza", "Arranque", "Historial vacío", "Ajustes"]).map(|(p, n)| (n, Ui::new(*p))).collect();
    let mut ui = Ui::new(Page::Disk);
    ui.open_room();
    v.push(("Hacer sitio", ui));
    for (shot, ready) in [("history", "Devolver "), ("wizard-prepare", "1. "), ("wizard", "Quitar "), ("wizard-look", "Cerrar"), ("wizard-done", "Listo")] {
        let mut ui = Ui::open(Page::Home, Some(shot));
        ui.wait_for(ready);
        v.push((shot, ui));
    }
    v
}

/// Ningún control sin nombre, ni dos con el mismo nombre y el mismo papel (harían cosas distintas).
#[test]
fn cada_control_tiene_su_nombre() {
    for (screen, ui) in every_screen() {
        let mut names: Vec<(String, String)> = Vec::new();
        for (_, n) in ui.nodes.iter().filter(|(_, n)| !n.is_hidden() && n.supports_action(Action::Click) && n.role() != Role::ScrollBar) {
            let name = Ui::name(n);
            // Los iconos son letras de una zona privada de la fuente: no se pueden leer.
            assert!(name.chars().any(char::is_alphanumeric), "{screen}: un {:?} sin nombre («{name}») en {:?}", n.role(), n.bounds());
            let key = (format!("{:?}", n.role()), name.to_string());
            assert!(!names.contains(&key), "{screen}: dos {key:?}");
            names.push(key);
        }
    }
}

/// De arriba abajo y de izquierda a derecha, como se ve. La barra lateral va primero y la ficha,
/// que es otra columna, después de su lista.
#[test]
fn el_tabulador_sigue_lo_que_se_ve() {
    for (screen, mut ui) in every_screen() {
        let side = if screen.starts_with("wizard") { 0.0 } else { 212.0 };
        let order: Vec<(Rect, String)> = ui.tab_order().into_iter().filter(|(r, _)| r.left() >= side).collect();
        for w in order.windows(2) {
            let ((a, an), (b, bn)) = (&w[0], &w[1]);
            let same_row = (a.top() - b.top()).abs() < 22.0;
            // La hierba se coge en el dibujo y la lista es otra columna, con su botón siempre a la vista debajo.
            if screen == "Hacer sitio" && (an.starts_with("Cuánto quieres tener libre") || bn == "Hacer sitio") {
                continue;
            }
            // La casilla de un grupo está a la izquierda de su cabecera.
            assert!(if same_row { b.left() > a.left() } else { b.top() > a.top() }, "{screen}: de «{an}» {a:?} se salta a «{bn}» {b:?}");
        }
    }
}

#[test]
fn cada_casilla_de_la_revision_dice_que_quita() {
    let mut ui = Ui::new(Page::Cleanup);
    ui.click("Pixel Forge Studio, ");
    let boxes: Vec<(String, Option<Toggled>)> = ui.find("Pixel Forge Studio, ").iter().filter(|n| n.role() == Role::CheckBox).map(|n| (Ui::name(n).to_string(), n.toggled())).collect();
    assert!(boxes.len() >= 3, "{boxes:?}");
    for (name, toggled) in &boxes {
        assert!([", es suyo, ", ", parece suyo, ", ", no es seguro, "].iter().any(|t| name.contains(t)), "{name}");
        assert!(name.contains('\\') && toggled.is_some(), "{name}");
    }
    let data = boxes.iter().find(|(n, _)| n.ends_with(r"C:\ProgramData\Pixel Forge Studio")).expect("falta la de ProgramData");
    assert!(data.0.contains(" 1,2 GB, "), "{data:?}");
    assert_eq!(ui.find("Marcar todo: Pixel Forge Studio")[0].toggled(), Some(Toggled::Mixed));

    // Lo que se despliega en «¿Por qué?» se puede leer.
    let read = |ui: &Ui| ui.nodes.iter().filter(|(_, n)| n.role() == Role::Label).map(|(_, n)| Ui::name(n).to_string()).collect::<Vec<_>>();
    let before = read(&ui);
    ui.click("¿Por qué? Pixel Forge Studio, C:\\ProgramData");
    let new: Vec<String> = read(&ui).into_iter().filter(|t| !before.contains(t)).collect();
    assert!(new.len() >= 2, "{new:?}");
    assert!(new.iter().any(|t| t.ends_with("suyo.")), "{new:?}");
}

#[test]
fn la_lista_de_programas_dice_si_esta_marcado() {
    let mut ui = Ui::new(Page::Programs);
    ui.tab_to("Programas");
    while ui.focused().is_some_and(|n| n.role() != Role::List) {
        ui.key(Key::Tab, Modifiers::NONE);
        ui.tab_to("Programas");
    }
    // Sin ninguno elegido, el anillo rodea la lista.
    let info = crate::theme::Palette::of_ctx(&ui.ctx).info;
    let ring = |ui: &Ui| ui.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Rect(r) if r.stroke.color == info && r.rect.width() > 500.0));
    assert!(ring(&ui), "no se ve el foco en la lista");
    ui.key(Key::ArrowDown, Modifiers::NONE);
    // La primera de la lista es el juego que más ocupa.
    assert!(ui.focused_name().starts_with("Vastlands of Oru, 94,3 GB, ") && ui.focused_name().contains(", sin marcar, 1 de "), "{}", ui.focused_name());
    ui.key(Key::Space, Modifiers::NONE);
    assert!(ui.focused_name().contains(", marcado, "), "{}", ui.focused_name());
    let tick = ui.find("Marcar Vastlands of Oru");
    assert!(tick.len() == 1 && tick[0].role() == Role::CheckBox && tick[0].toggled() == Some(Toggled::True));
    assert_eq!(ui.find("Desinstalar: Vastlands of Oru")[0].role(), Role::Button);
    // Del que guarda cosas aparte se dice cuánto.
    assert!(!ui.find("Hollow Grove, ocupa 6,0 GB: ").is_empty());
    // Los datos de la ficha y lo que no está bien.
    assert!(!ui.find("Ocupa: 94,3 GB").is_empty() && !ui.find("Instalador: ").is_empty());
    assert!(ui.nodes.iter().any(|(_, n)| n.role() == Role::ListItem && Ui::name(n).ends_with(", se desinstala mal")) || {
        ui.click("Se desinstalan mal");
        ui.nodes.iter().any(|(_, n)| n.role() == Role::ListItem && Ui::name(n).ends_with(", se desinstala mal"))
    });
}

#[test]
fn la_ficha_parte_lo_que_ocupa_y_abre_sus_carpetas() {
    let mut ui = Ui::new(Page::Programs);
    let id = ui.app.inv.programs.iter().find(|p| p.name == "Discord").expect("en la demo").id.clone();
    let dirs: Vec<raiz_core::model::DataDir> = (1..=7u64).rev().map(|n| raiz_core::model::DataDir { path: format!(r"C:\Datos\{n}"), bytes: n << 20 }).collect();
    ui.app.inv.stats.get_mut(&id).unwrap().size_bytes = Some(480 << 20);
    ui.app.inv.stats.get_mut(&id).unwrap().data_bytes = Some(28 << 20);
    ui.app.inv.data.insert(id.clone(), dirs);
    ui.app.inv.news.insert(id.clone(), chrono::Utc::now() - chrono::Duration::days(1));
    ui.app.inv.revision += 1;
    ui.app.list.focus(&id);
    ui.settle();
    let row = ui.nodes.iter().map(|(_, n)| n).find(|n| n.role() == Role::ListItem && Ui::name(n).starts_with("Discord, ")).map(|n| Ui::name(n).to_string()).expect("la fila");
    assert!(row.contains("ocupa 508 MB: 480 MB el programa y 28,0 MB lo que guarda") && row.ends_with(", nuevo"), "{row}");
    assert!(!ui.find("Ocupa: 508 MB").is_empty() && !ui.find("480 MB el programa · 28,0 MB lo que guarda").is_empty(), "{}", ui.dump());
    let mut found = ui.find(r"Abrir C:\");
    found.sort_by(|a, b| a.bounds().unwrap().y0.total_cmp(&b.bounds().unwrap().y0));
    let open: Vec<&str> = found.into_iter().map(Ui::name).collect();
    assert_eq!(open, [r"Abrir C:\Datos\7: 7,0 MB", r"Abrir C:\Datos\6: 6,0 MB", r"Abrir C:\Datos\5: 5,0 MB", r"Abrir C:\Datos\4: 4,0 MB"]);
    assert_eq!(ui.find("y 3 más").len(), 1);
    assert_eq!(ui.find("No estaba ayer, la última vez que abriste Raíz.").len(), 1, "{}", ui.dump());
    ui.tab_to(r"Abrir C:\Datos\4");
}

/// En una ventana estrecha la ficha va encima de la lista: la rueda es de la ficha, no de lo que tapa.
#[test]
fn la_rueda_sobre_la_ficha_no_mueve_la_lista_de_debajo() {
    let mut ui = Ui::new(Page::Programs);
    // La ventana mínima con letra muy grande.
    ui.size = vec2(643.0, 443.0);
    let id = ui.app.inv.programs.iter().find(|p| p.name == "Discord").expect("en la demo").id.clone();
    ui.app.focus_program(&id);
    ui.settle();
    let y = |ui: &Ui, start: &str| ui.find(start)[0].bounds().unwrap().y0;
    let size = y(&ui, "Ocupa: ");
    let rows = |ui: &Ui| ui.nodes.iter().filter(|(_, n)| !n.is_hidden() && n.role() == Role::ListItem).map(|(_, n)| Ui::name(n).to_string()).collect::<Vec<_>>();
    let before = rows(&ui);
    ui.run(vec![Event::PointerMoved(pos2(540.0, 300.0))]);
    let wheel = |ui: &mut Ui, by: f32| {
        ui.run(vec![Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, by), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel, modifiers: Modifiers::NONE }]);
        for _ in 0..3 {
            ui.settle();
        }
    };
    // Se abre por arriba: el foco de la fila, que queda debajo, no la desplaza.
    wheel(&mut ui, 900.0);
    assert_eq!(y(&ui, "Ocupa: "), size, "la ficha se abrió desplazada");
    wheel(&mut ui, -200.0);
    assert_eq!(rows(&ui), before, "se ha movido la lista de debajo");
    assert!(y(&ui, "Ocupa: ") < size, "la ficha no se ha movido");
}

/// Las tres salidas de «sigue instalado» caben, con letra muy grande en la ventana mínima.
#[test]
fn las_salidas_de_sigue_instalado_caben() {
    use crate::worker::WizMsg;
    use raiz_core::model::ProgramSource;
    for (lang, source) in [(Lang::Es, ProgramSource::Epic), (Lang::En, ProgramSource::Epic), (Lang::Es, ProgramSource::Registry), (Lang::En, ProgramSource::Registry)] {
        let mut ui = Ui::new(Page::Home);
        ui.size = vec2(643.0, 443.0);
        ui.app.lang = lang;
        let prog = raiz_core::model::Program { id: "x".into(), name: "Juego".into(), source, ..Default::default() };
        ui.app.start_wizard(prog, crate::views::wizard::Mode::Normal);
        ui.wait_for("1. ");
        let id = ui.app.wizard.as_ref().unwrap().id;
        let ctx = ui.ctx.clone();
        let report = raiz_core::model::ScanReport { still_installed: true, ..Default::default() };
        ui.app.on_wiz_msg(&ctx, id, WizMsg::Report(Box::new(report)));
        ui.settle();
        let out: Vec<&str> = ui.nodes.iter().map(|(_, n)| n).filter(|n| !n.is_hidden() && n.role() == Role::Button && n.bounds().is_some_and(|b| b.x1 > 623.5)).map(Ui::name).filter(|n| !n.contains("pantalla") && !n.contains("screen")).collect();
        assert!(out.is_empty(), "{lang:?} {source:?}: se salen {out:?}");
    }
}

#[test]
fn un_juego_de_epic_no_habla_de_su_desinstalador() {
    use crate::worker::{WizMsg, WizNote};
    let mut ui = Ui::new(Page::Home);
    let prog = raiz_core::model::Program { id: "epic".into(), name: "Juego".into(), source: raiz_core::model::ProgramSource::Epic, ..Default::default() };
    ui.app.start_wizard(prog, crate::views::wizard::Mode::Normal);
    ui.wait_for("1. ");
    let all = |ui: &Ui| ui.dump();
    let id = ui.app.wizard.as_ref().unwrap().id;
    assert!(!ui.find("1. Raíz borra los archivos que puso Epic").is_empty() && ui.find("Sin preguntas").is_empty(), "{}", all(&ui));
    assert!(!ui.find("Quitar y guardarlo todo").is_empty() && !all(&ui).contains("desinstalador"), "{}", all(&ui));
    let ctx = ui.ctx.clone();
    ui.app.on_wiz_msg(&ctx, id, WizMsg::Uninstalling);
    ui.settle();
    assert!(!ui.find("Quitando el juego…").is_empty(), "{}", all(&ui));
    assert!(ui.find("Mostrar su ventana").is_empty() && ui.find("Ya terminó").is_empty(), "{}", all(&ui));
    assert!(ui.find("Cerrar esta pantalla")[0].is_disabled(), "cerrar lo dejaría a medias");

    // Sin poder leer su lista no se ha quitado nada: no es «se ha desinstalado».
    ui.app.on_wiz_msg(&ctx, id, WizMsg::Note(WizNote::NoUninstaller));
    ui.app.on_wiz_msg(&ctx, id, WizMsg::Report(Box::default()));
    ui.settle();
    assert!(!ui.find("Juego sigue instalado").is_empty() && !ui.find("Quitar y guardarlo todo").is_empty(), "{}", all(&ui));
    assert!(!all(&ui).contains("desinstalador"), "{}", all(&ui));
    ui.app.on_wiz_msg(&ctx, id, WizMsg::Note(WizNote::UninstallFailed("Epic Games o el juego siguen abiertos. Ciérralos y prueba otra vez".into())));
    ui.settle();
    assert!(!ui.find("Raíz no ha podido quitarlo.").is_empty() && !ui.find("Epic Games o el juego siguen abiertos").is_empty(), "{}", all(&ui));
    assert!(!all(&ui).contains("desinstalador"), "{}", all(&ui));
}

#[test]
fn los_interruptores_de_arranque_dicen_de_que_son() {
    let ui = Ui::new(Page::Startup);
    let s = ui.find("Discord, arranca con Windows");
    assert!(s.len() == 1 && s[0].role() == Role::Switch && s[0].toggled() == Some(Toggled::True));
}

/// Lo apuntado en el historial guarda los nombres girados de Windows: se ven y se oyen leídos.
#[test]
fn el_historial_lee_los_rastros_de_uso() {
    let mut ui = Ui::open(Page::Home, Some("history"));
    ui.wait_for("Devolver ");
    assert!(ui.app.records.iter().flat_map(|r| &r.items).any(|i| i.location.contains(r"UserAssist") && i.location.contains(r"P:\")), "la demo ya no tiene el caso");
    ui.click("Ver qué hay de Node");
    let said: Vec<&str> = ui.nodes.iter().map(|(_, n)| Ui::name(n)).filter(|n| n.contains("UserAssist")).collect();
    assert!(!said.is_empty() && said.iter().all(|n| !n.contains(r"P:\") && n.contains(r"→ C:\")), "{said:?}");
}

#[test]
fn devolver_va_antes_que_borrar_y_el_dialogo_no_pierde_el_foco() {
    let mut ui = Ui::open(Page::Home, Some("history"));
    ui.wait_for("Devolver ");
    let order: Vec<String> = ui.tab_order().into_iter().map(|(_, n)| n).collect();
    let at = |s: &str| order.iter().position(|n| n.starts_with(s)).unwrap_or_else(|| panic!("{s}: {order:?}"));
    assert!(at("Devolver ") < at("Vaciar ya ") && at("Devolver ") < at("Vaciar todo"), "{order:?}");
    assert!(order.iter().rposition(|n| n.starts_with("Devolver ")).unwrap() < at("Vaciar todo"), "{order:?}");

    ui.tab_to("Vaciar todo");
    ui.key(Key::Enter, Modifiers::NONE);
    // Se abre en la respuesta que no borra, y el tabulador no sale del diálogo.
    assert_eq!(ui.focused_name(), "Cancelar");
    for (modifiers, want) in [(Modifiers::SHIFT, "Vaciar todo"), (Modifiers::NONE, "Cancelar")] {
        ui.key(Key::Tab, modifiers);
        assert_eq!(ui.focused_name(), want);
    }
    assert!(ui.nodes.iter().any(|(_, n)| n.role() == Role::AlertDialog && Ui::name(n) == "¿Vaciar todo lo guardado?"));
    ui.key(Key::Escape, Modifiers::NONE);
    assert!(ui.find("¿Vaciar todo").is_empty());
    assert_eq!(ui.focused_name(), "Vaciar todo");
}

/// Un aviso flotante se pone por encima de la barra de abajo: no tapa sus botones.
#[test]
fn un_aviso_no_tapa_los_botones_de_abajo() {
    let mut ticked = Ui::new(Page::Programs);
    ticked.app.list.checked = ticked.app.inv.programs.iter().take(3).map(|p| p.id.clone()).collect();
    let mut screens = vec![("programs", ticked)];
    for (shot, ready) in [("wizard-prepare", "1. "), ("wizard", "Quitar "), ("wizard-done", "Listo"), ("batch", "Volver a la lista")] {
        let mut ui = Ui::open(Page::Home, Some(shot));
        ui.wait_for(ready);
        screens.push((shot, ui));
    }
    for (screen, mut ui) in screens {
        let ctx = ui.ctx.clone();
        ui.app.toast(&ctx, crate::app::ToastKind::Error, "El disco está lleno y no cabe nada más. ".repeat(9));
        ui.settle();
        let notice = ui.find("Cerrar el aviso: ")[0].bounds().expect("se ve");
        let buttons: Vec<f64> = ui.nodes.iter().filter(|(_, n)| !n.is_hidden() && n.role() == Role::Button).filter_map(|(_, n)| n.bounds()).map(|b| b.y0).filter(|y| *y > 725.0).collect();
        assert!(!buttons.is_empty(), "{screen}: no hay barra");
        assert!(buttons.iter().all(|y| notice.y1 < *y), "{screen}: el aviso llega a {} y hay botones en {buttons:?}", notice.y1);
    }
}

/// Antes de borrar lo guardado que ya caducó, se dice al abrir Raíz, no solo en el historial.
#[test]
fn lo_que_se_va_a_borrar_se_dice_al_abrir() {
    let mut ui = Ui::new(Page::Home);
    let now = chrono::Utc::now();
    let kept = |id: &str, name: &str, notice, personal| raiz_core::quarantine::Record { id: id.into(), program_name: name.into(), created: now - chrono::Duration::days(8), bytes: 3 << 20, expiry_notice: notice, personal, ..Default::default() };
    let some = vec![kept("a", "Foo", Some(now), false), kept("b", "Bar", Some(now), false), kept("c", "Bar", Some(now), false), kept("d", "Mío", None, true), kept("e", "Nuevo", None, false)];
    let notice = "Cerrar el aviso: Desde ";
    for _ in 0..2 {
        // Se vuelve a leer lo guardado a menudo: se dice una sola vez.
        ui.app.tx.send(crate::worker::Msg::Records(some.clone()));
        ui.settle();
        let said: Vec<&str> = ui.find(notice).into_iter().map(Ui::name).collect();
        assert!(said.len() == 1 && said[0].contains(" lo que guardó de Foo y Bar. "), "{said:?}");
        assert!(!ui.find("9,0 MB se borran desde ").is_empty(), "{}", ui.dump());
    }
    // Si luego caduca algo más, también.
    ui.click(notice);
    assert!(ui.find(notice).is_empty());
    ui.app.tx.send(crate::worker::Msg::Records(vec![kept("a", "Foo", Some(now), false), kept("e", "Nuevo", Some(now), false)]));
    ui.settle();
    assert!(Ui::name(ui.find(notice)[0]).contains(" lo que guardó de Nuevo. "));
    // Cada cosa con su día: primero, y en Inicio solo, lo que se borra antes.
    let ago = |h: i64| Some(now - chrono::Duration::hours(h));
    ui.app.tx.send(crate::worker::Msg::Records(vec![kept("f", "Tarde", ago(0), false), kept("g", "Pronto", ago(24), false)]));
    ui.settle();
    let said: Vec<&str> = ui.find(notice).into_iter().map(Ui::name).collect();
    assert!(said.iter().any(|t| t.contains("Desde hoy, ") && t.contains(" lo que guardó de Pronto. ")), "{said:?}");
    assert!(said.iter().any(|t| t.contains("Desde mañana, ") && t.contains(" lo que guardó de Tarde. ")), "{said:?}");
    assert!(!ui.find("3,0 MB se borran desde hoy").is_empty(), "{}", ui.dump());
    // Sin nada a punto de irse, Inicio dice lo de siempre.
    ui.app.tx.send(crate::worker::Msg::Records(vec![kept("e", "Nuevo", None, false)]));
    ui.settle();
    assert!(!ui.find("3,0 MB guardados por si acaso").is_empty(), "{}", ui.dump());
}

/// Hay quien tarda en soltar el botón, y equipos en los que entre dos imágenes pasa un segundo.
#[test]
fn un_clic_lento_tambien_es_un_clic() {
    let mut ui = Ui::new(Page::Home);
    ui.slow_click("Programas");
    assert!(ui.app.page == Page::Programs, "{}", ui.dump());
}

#[test]
fn lo_que_se_busca_y_esta_en_otro_filtro_se_encuentra() {
    let mut ui = Ui::new(Page::Programs);
    ui.app.list.query = "visual c++".into();
    ui.settle();
    assert_eq!(ui.find("No está en este filtro").len(), 1, "{}", ui.dump());
    ui.click("Ver en «Componentes»");
    assert!(!ui.find("Microsoft Visual C++").is_empty(), "{}", ui.dump());
    ui.app.list.query = "no hay nada que se llame así".into();
    ui.settle();
    assert_eq!((ui.find("Nada con ese nombre").len(), ui.find("Ver en ").len()), (1, 0));
}

/// También al terminar con un programa: lo que no se puede deshacer se pregunta antes.
#[test]
fn borrar_ya_lo_guardado_se_pregunta() {
    let mut ui = Ui::open(Page::Home, Some("wizard-done"));
    ui.wait_for("Borrar ya esos");
    ui.click("Borrar ya esos");
    assert_eq!(ui.focused_name(), "Cancelar");
    ui.key(Key::Escape, Modifiers::NONE);
    assert_eq!((ui.find("¿Borrar esos").len(), ui.find("Borrar ya esos").len()), (0, 1), "cancelar lo deja como estaba");
    ui.click("Borrar ya esos");
    ui.key(Key::Tab, Modifiers::NONE);
    assert_eq!(ui.focused_name(), "Borrar");
    ui.key(Key::Enter, Modifiers::NONE);
    let from = Instant::now();
    while !ui.find("Borrar ya esos").is_empty() {
        assert!(from.elapsed() < Duration::from_secs(60), "no lo borra:\n{}", ui.dump());
        std::thread::sleep(Duration::from_millis(5));
        ui.run(Vec::new());
    }
    assert!(ui.find("Devolver los restos").is_empty(), "ya no hay nada que devolver");
}

#[test]
fn el_tabulador_desplaza_hasta_lo_que_no_se_ve() {
    for (page, last) in [(Page::Cleanup, "Limpiar "), (Page::Startup, "2 servicios"), (Page::Settings, "Licencias")] {
        let mut ui = Ui::new(page);
        ui.tab_to(last);
        ui.settle();
        let r = ui.focused().and_then(|n| n.bounds()).expect("sin foco");
        assert!(r.y0 >= 0.0 && r.y1 <= 800.0, "«{last}» se queda fuera: {r:?}");
    }
}

/// Cada capa del disco es un botón que dice lo que ocupa. Al entrar, el foco va a «Volver»; al salir, a lo
/// que se había abierto.
#[test]
fn el_disco_se_recorre_con_el_teclado() {
    let mut ui = Ui::new(Page::Disk);
    // Antes de acabar se ve cómo estaba la última vez.
    ui.wait_for("Medido ");
    ui.tab_to("Juegos, ");
    let games = ui.focused_name().to_string();
    assert!(games.ends_with(" GB, 15\u{a0}%"), "{games}");
    ui.key(Key::Enter, Modifiers::NONE);
    assert_eq!(ui.focused_name(), "Volver");
    assert!(ui.find("Juegos, ").is_empty(), "ya no se ven las capas");
    ui.tab_to("Marea de Cobre, ");
    let game = ui.focused_name().to_string();
    ui.key(Key::Enter, Modifiers::NONE);
    assert!(ui.focused_name() == "Volver" && !ui.find("Desinstalar").is_empty(), "{}", ui.dump());
    ui.key(Key::Escape, Modifiers::NONE);
    assert_eq!(ui.focused_name(), game);
    ui.key(Key::Backspace, Modifiers::NONE);
    assert_eq!(ui.focused_name(), games);
    // Arriba del todo ya no hay adónde volver.
    ui.key(Key::Escape, Modifiers::NONE);
    assert!(ui.app.page == Page::Disk && ui.find("Juegos, ").len() == 1);
    // Una carpeta que solo lleva a otra se enseña con su nombre y lo que hay al final. «Disco» lleva arriba.
    ui.click("Lo que guardan los programas, ");
    ui.click(".ollama, ");
    assert!(ui.find("blobs").len() == 1 && ui.find(".ollama").iter().any(|n| n.role() == Role::Heading), "{}", ui.dump());
    ui.key(Key::Num3, Modifiers::COMMAND);
    assert!(ui.find("Volver").iter().all(|n| Ui::name(n) != "Volver") && ui.find("Juegos, ").len() == 1, "{}", ui.dump());
    // El otro disco.
    ui.click("Disco: D:");
    ui.wait_for("El propio disco, ");
    assert!(ui.find("Windows, ").is_empty() && ui.find("Lo que guardan los programas, ").is_empty(), "{}", ui.dump());
}

/// Hacer sitio de principio a fin, sin ratón: se dice cuánto, se ve qué se va, se pregunta y se hace.
#[test]
fn se_hace_sitio_sin_raton() {
    let mut ui = Ui::new(Page::Home);
    ui.open_room();
    assert_eq!(ui.app.page, Page::Disk);
    let on = |ui: &Ui, names: [&str; 5]| names.map(|n| match ui.find(&format!("{n}, "))[..] {
        [n] => n.role() == Role::CheckBox && n.toggled() == Some(Toggled::True),
        _ => panic!("{n}: {}", ui.dump()),
    });
    let list = ["Archivos que ya no sirven", "Cachés", "Hollow Grove", "Papelera", "Marea de Cobre"];
    // De entrada, lo que no se usa y nada más.
    assert_eq!(on(&ui, list), [true, true, true, false, false]);
    assert_eq!(ui.find("73,5 GB libres. 12,1 GB más que ahora").len(), 1, "{}", ui.dump());

    // La hierba se mueve con las flechas y con lo que pida un lector de pantalla: de cinco en cinco, y Raíz marca lo justo.
    ui.tab_to("Cuánto quieres tener libre: ");
    assert_eq!(ui.focused().map(|n| n.role()), Some(Role::Slider));
    ui.key(Key::ArrowUp, Modifiers::NONE);
    ui.key(Key::ArrowUp, Modifiers::NONE);
    assert_eq!(ui.focused_name(), "Cuánto quieres tener libre: 65,0 GB");
    assert_eq!(on(&ui, list), [true, false, false, false, false]);
    let grass = ui.focus;
    ui.run(vec![Event::AccessKitActionRequest(ActionRequest { action: Action::Increment, target_tree: TreeId::ROOT, target_node: grass, data: None })]);
    ui.settle();
    assert_eq!(ui.focused_name(), "Cuánto quieres tener libre: 70,0 GB");
    assert_eq!(on(&ui, list), [true, false, true, false, false], "con el juego, las cachés ya no hacen falta");
    for _ in 0..5 {
        ui.key(Key::ArrowUp, Modifiers::NONE);
    }
    assert_eq!((ui.focused_name(), on(&ui, list)), ("Cuánto quieres tener libre: 61,4 GB", [false; 5]), "nunca menos de lo que hay");
    ui.key(Key::ArrowDown, Modifiers::NONE);
    assert_eq!(ui.focused_name(), "Cuánto quieres tener libre: 65,0 GB");

    // Lo que no llega se dice, y lo que falta lo elige quien la usa.
    ui.click("100 GB libres");
    assert_eq!(ui.find("73,5 GB libres. Faltan 26,5 GB para tener 100 GB. Elige tú algo más").len(), 1, "{}", ui.dump());
    ui.click("Marea de Cobre, ");
    assert_eq!(on(&ui, list), [true, true, true, false, true]);
    assert_eq!(ui.find("141 GB libres. 79,8 GB más que ahora").len(), 1, "{}", ui.dump());
    // Al pedir otra cosa vuelve a elegir Raíz.
    ui.click("Todo lo que no uso");
    assert_eq!(on(&ui, list), [true, true, true, false, false]);

    // Se pregunta, y Escape lo deja todo como estaba.
    ui.click("Hacer sitio");
    assert_eq!(ui.focused_name(), "Cancelar");
    let asked = ui.nodes.iter().find(|(_, n)| n.role() == Role::AlertDialog).map(|(_, n)| (Ui::name(n).to_string(), n.description().unwrap_or_default().to_string())).expect("no pregunta");
    assert!(asked.0 == "¿Hacer sitio en C:?" && asked.1.starts_with("Desinstala 4 programas: ") && asked.1.contains("Borra 5,7 GB de archivos temporales y cachés."), "{asked:?}");
    ui.key(Key::Escape, Modifiers::NONE);
    assert_eq!(on(&ui, list), [true, true, true, false, false]);
    ui.click("Hacer sitio");
    ui.key(Key::Tab, Modifiers::NONE);
    assert_eq!(ui.focused_name(), "Hacer sitio");
    ui.key(Key::Enter, Modifiers::NONE);
    ui.wait_for("Ver cómo queda el disco");
    assert_eq!(ui.find("4 programas ya no están").len(), 1, "{}", ui.dump());
    ui.click("Ver cómo queda el disco");
    ui.wait_for("Has hecho sitio: tenías 61,4 GB libres y ahora 73,5 GB.");
    // Hecho, ya no hay nada de eso que ofrecer.
    ui.wait_for("Hacer sitio");
    ui.click("Hacer sitio");
    ui.wait_for("Marea de Cobre, ");
    assert!(["Archivos que ya no sirven, ", "Cachés, ", "Hollow Grove, "].iter().all(|n| ui.find(n).is_empty()), "{}", ui.dump());
    ui.key(Key::Escape, Modifiers::NONE);
    assert_eq!(ui.find("¿En qué se va tu disco?").len(), 1);
}

/// Un programa que se quitó antes de abrir la página: lo suyo está guardado por si acaso.
fn keep(ui: &mut Ui, name: &str) -> String {
    let e = &ui.app.engine;
    let prog = ui.app.inv.programs.iter().find(|p| p.name.contains(name)).unwrap();
    let report = e.scan(prog, &e.prepare(prog), raiz_core::model::ScanMode::Forced, &|_| {});
    let id = e.execute(prog, &report, &raiz_core::engine::ExecuteOptions { permanent: false, forced: true }).unwrap().id;
    ui.app.records = ui.app.engine.records();
    id
}

/// La pregunta que hay abierta.
fn asked(ui: &Ui) -> Option<String> {
    ui.nodes.iter().find(|(_, n)| n.role() == Role::AlertDialog).map(|(_, n)| n.description().unwrap_or_default().to_string())
}

/// Al hacer sitio se vacía lo que se dijo. Lo que se guarda con la pregunta ya abierta se queda.
#[test]
fn se_vacia_lo_que_se_dijo_y_nada_mas() {
    let mut ui = Ui::new(Page::Disk);
    let before = keep(&mut ui, "Free PDF");
    ui.open_room();
    ui.wait_for("Guardado por si acaso, ");
    ui.click("Volver a medir");
    // Hasta que esté la cuenta nueva no se puede pulsar.
    ui.wait_to_click("Hacer sitio");
    assert!(asked(&ui).unwrap().contains(" que Raíz guardaba por si acaso: ya no se podrán devolver."), "{:?}", asked(&ui));
    let after = keep(&mut ui, "Acrobat");
    ui.key(Key::Tab, Modifiers::NONE);
    ui.key(Key::Enter, Modifiers::NONE);
    ui.wait_for("Ver cómo queda el disco");
    let left: Vec<String> = ui.app.engine.records().into_iter().map(|r| r.id).collect();
    assert!(left.contains(&after) && !left.contains(&before) && !ui.app.history.is_working(&before), "{left:?}");
}

/// Sin saber aún qué programas hay, o cuándo se abrieron, no se propone nada.
#[test]
fn hasta_saberlo_todo_no_se_propone_nada() {
    let mut ui = Ui::new(Page::Disk);
    ui.open_room();
    let waits = |ui: &Ui, what: &str| ui.find(what).len() == 1 && ui.find("Hacer sitio").is_empty() && ui.find("Cachés, ").is_empty();
    ui.app.inv.complete = false;
    ui.settle();
    assert!(waits(&ui, "Mirando qué programas tienes…"), "{}", ui.dump());
    ui.app.inv.complete = true;
    let (id, stats) = ui.app.inv.stats.iter().next().map(|(id, s)| (id.clone(), s.clone())).unwrap();
    ui.app.inv.stats.remove(&id);
    ui.app.inv.measuring = true;
    ui.settle();
    assert!(waits(&ui, "Mirando qué se puede quitar…"), "{}", ui.dump());
    ui.app.inv.stats.insert(id, stats);
    ui.app.inv.measuring = false;
    ui.wait_for("Hacer sitio");
}

/// Mientras se hace sitio no se sale de ahí ni cambia lo elegido, lo que falla no cuenta como hecho, y una cuenta que llega
/// tarde no se mira. Al parar, los programas se quedan.
#[test]
fn mientras_se_hace_sitio() {
    let mut ui = Ui::new(Page::Disk);
    ui.open_room();
    let ctx = ui.ctx.clone();
    ui.app.on_room(&ctx, 0, RoomMsg::Offers(Err("Tarde".into())));
    let id = ui.app.next_id() + 1;
    ui.app.make_room(&ctx);
    assert!(ui.app.cleanup.held, "Limpieza espera");
    let before = ui.app.promised();
    ui.app.press('m');
    ui.app.press('e');
    ui.app.on_room(&ctx, id, RoomMsg::Did(vec![Thing::Bin], Did::Cleaned(Err("No se ha podido".into()))));
    assert!(before.is_some() && ui.app.promised() == before);
    ui.app.press('p');
    ui.wait_for("¿En qué se va tu disco?");
    assert!(ui.find("Tarde").is_empty() && ui.find("No se ha podido").len() == 1 && ui.app.batch.is_none(), "{}", ui.dump());
}

/// Si al acabar hay otra tanda en marcha, los programas no se le ponen encima: siguen marcados para después.
#[test]
fn no_se_pone_encima_de_otra_tanda() {
    let mut ui = Ui::new(Page::Disk);
    ui.open_room();
    let (ctx, spotify) = (ui.ctx.clone(), ui.app.inv.programs.iter().find(|p| p.name == "Spotify").unwrap().id.clone());
    ui.app.make_room(&ctx);
    ui.app.start_batch(&[spotify.clone()].into());
    ui.wait_for("Los programas que elegiste siguen marcados en Programas.");
    assert!(ui.app.list.checked.len() == 4 && !ui.app.list.checked.contains(&spotify), "{:?}", ui.app.list.checked);
    ui.wait_for("1 programa ya no está");
}

/// Al acabar se vuelve a medir el disco, aunque no se haya quitado ningún programa.
#[test]
fn al_acabar_se_mide_otra_vez() {
    let mut ui = Ui::new(Page::Disk);
    ui.open_room();
    ["Archivos que ya no sirven, ", "Hollow Grove, ", "Zoom Workplace, ", "Node.js, ", "VLC media player, "].iter().for_each(|n| ui.click(n));
    assert_eq!(ui.find("63,4 GB libres. 2,0 GB más que ahora").len(), 1, "{}", ui.dump());
    ui.click("Hacer sitio");
    ui.key(Key::Tab, Modifiers::NONE);
    ui.key(Key::Enter, Modifiers::NONE);
    ui.wait_for("Has hecho sitio: tenías 61,4 GB libres y ahora 63,4 GB.");
    ui.click("Disco: D:");
    assert!(ui.find("Has hecho sitio").is_empty(), "ha sido en el otro");
    ui.click("Disco: C:");
    ui.wait_to_click("Hacer sitio");
    ui.wait_for("Archivos que ya no sirven, ");
    assert!(ui.find("Cachés, ").is_empty() && ui.find("73,5 GB libres. 10,1 GB más que ahora").len() == 1, "{}", ui.dump());
}

/// Mientras Limpieza borra, la cuenta estaría mal: se espera, y no hay un botón que no hace nada. Y al revés, mientras se
/// hace sitio no se ofrece borrar lo guardado.
#[test]
fn limpieza_y_hacer_sitio_no_se_pisan() {
    let mut ui = Ui::new(Page::Disk);
    ui.open_room();
    ui.app.cleanup.held = true;
    ui.settle();
    assert!(ui.find("Hacer sitio").is_empty() && ui.find("Esperando a que acabe Limpieza").len() == 1, "{}", ui.dump());
    ui.app.cleanup.held = false;
    ui.wait_for("Hacer sitio");
    let id = keep(&mut ui, "Free PDF");
    let rec = ui.app.records.iter().find(|r| r.id == id).unwrap().clone();
    ui.app.cleanup.keep(&rec);
    ui.app.page = Page::Cleanup;
    ui.settle();
    assert_eq!(ui.find("Borrar ya").len(), 1, "{}", ui.dump());
    ui.app.cleanup.held = true;
    ui.settle();
    assert!(ui.find("Borrar ya").is_empty() && ui.find("Haciendo sitio en un disco.").len() == 1, "{}", ui.dump());
}

/// Tocar la hierba sin arrastrarla no cambia lo elegido. Al arrastrarla va con el ratón desde donde se cogió.
#[test]
fn la_hierba_solo_se_mueve_si_se_arrastra() {
    let mut ui = Ui::new(Page::Disk);
    ui.open_room();
    let grass = |ui: &Ui| {
        let n = ui.find("Cuánto quieres")[0];
        let b = n.bounds().unwrap();
        (Ui::name(n).to_string(), pos2((b.x0 + b.x1) as f32 / 2.0, b.y0 as f32 + 4.0))
    };
    let button = |pos, pressed| Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    let (before, at) = grass(&ui);
    let seen = ui.dump();
    // Cogida por arriba, a unos puntos de donde está la línea.
    for events in [vec![Event::PointerMoved(at)], vec![button(at, true)], vec![], vec![button(at, false)], vec![]] {
        ui.run(events);
    }
    assert_eq!(grass(&ui).0, before);
    let sorted = |s: &str| { let mut l: Vec<String> = s.lines().map(String::from).collect(); l.sort(); l };
    assert_eq!(sorted(&ui.dump()), sorted(&seen));
    ui.run(vec![button(at, true)]);
    ui.run(vec![Event::PointerMoved(at + vec2(0.0, 1.0))]);
    ui.run(vec![button(at + vec2(0.0, 1.0), false)]);
    ui.settle();
    // De 73,8 GB, un punto más abajo son menos de dos gigas más.
    assert!(["74,0 GB", "75,0 GB"].iter().any(|g| grass(&ui).0.ends_with(g)), "{}", grass(&ui).0);
}

/// Lo que se ha ganado se dice una vez: al volver a la página, o al medir otra vez, está lo de siempre.
#[test]
fn lo_ganado_no_se_repite() {
    let mut ui = Ui::new(Page::Disk);
    ui.wait_for("Lo que más ha crecido");
    ui.open_room();
    ui.click("Hacer sitio");
    ui.key(Key::Tab, Modifiers::NONE);
    ui.key(Key::Enter, Modifiers::NONE);
    ui.wait_for("Ver cómo queda el disco");
    // Se mira otra cosa antes de verlo: sigue ahí.
    ui.app.batch = None;
    ui.app.page = Page::Home;
    ui.settle();
    ui.app.page = Page::Disk;
    ui.wait_for("Has hecho sitio: tenías 61,4 GB libres y ahora ");
    ui.app.page = Page::Home;
    ui.settle();
    ui.app.page = Page::Disk;
    ui.wait_for("Lo que más ha crecido");
    assert!(ui.find("Has hecho sitio").is_empty(), "{}", ui.dump());
}

/// El que estaba olvidado y se abre justo antes de aceptar se queda, y se dice.
#[test]
fn el_que_se_acaba_de_abrir_se_queda() {
    use raiz_core::model::Hive;
    const UA: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\UserAssist\{CEBFF5CD-ACE2-4F4F-9178-9926F41749EA}\Count";
    let mut ui = Ui::new(Page::Disk);
    ui.open_room();
    ui.click("Hacer sitio");
    // Windows apunta que se ha abierto: el nombre va girado y la fecha, en los bytes 60 a 67.
    let reg = &ui.app.engine.p.reg;
    let mut seen = reg.values(Hive::CurrentUser, UA).into_iter().find(|v| v.name.to_lowercase().ends_with("iyp.rkr")).expect("VLC se ha abierto alguna vez");
    let now = (chrono::Utc::now().timestamp() + 11_644_473_600) as u64 * 10_000_000;
    seen.data[60..68].copy_from_slice(&now.to_le_bytes());
    reg.set_value(Hive::CurrentUser, UA, &seen).unwrap();
    ui.key(Key::Tab, Modifiers::NONE);
    ui.key(Key::Enter, Modifiers::NONE);
    ui.wait_for("VLC media player se queda: se ha abierto hace poco.");
    ui.wait_for("Ver cómo queda el disco");
    assert_eq!(ui.find("3 programas ya no están").len(), 1, "{}", ui.dump());
    assert!(ui.app.engine.programs().iter().any(|p| p.name == "VLC media player"));
}

/// Al preguntar se dicen todos los que se van, y antes los que ha elegido el usuario.
#[test]
fn se_pregunta_por_todos_los_que_se_van() {
    let mut ui = Ui::new(Page::Disk);
    ui.open_room();
    let mine = ["Marea de Cobre", "Adobe Acrobat (64-bit)", "Discord", "Epic Games Launcher", "NVIDIA Graphics Driver 560.94", "Clipchamp"];
    ui.click("Ver los ");
    mine.iter().for_each(|n| ui.click(&format!("{n}, ")));
    // Con la lista corta, lo marcado se sigue viendo.
    ui.click("Ver menos");
    assert!(mine.iter().all(|n| ui.find(&format!("{n}, ")).len() == 1) && ui.find("Xbox, ").is_empty(), "{}", ui.dump());
    ui.click("Hacer sitio");
    let text = asked(&ui).unwrap();
    assert!(text.starts_with("Desinstala 10 programas: Marea de Cobre, "), "{text}");
    let at: Vec<usize> = mine.iter().chain(&["Hollow Grove", "Zoom Workplace", "Node.js", "VLC media player"]).map(|n| text.find(n).unwrap_or_else(|| panic!("{n}: {text}"))).collect();
    assert!(at[..6].iter().max() < at[6..].iter().min() && !text.contains(" más. "), "{text}");
    assert!(!text.contains("::"), "{text}");
}

/// Lo que se marca en el dibujo se ve en la lista: su piedra ya no está, y es donde se puede deshacer.
#[test]
fn lo_que_se_pulsa_en_el_dibujo_se_ve_en_la_lista() {
    let mut ui = Ui::new(Page::Disk);
    ui.open_room();
    let bounds = |ui: &Ui, n: &str| ui.find(n)[0].bounds().map(|b| egui::Rect::from_min_max(pos2(b.x0 as f32, b.y0 as f32), pos2(b.x1 as f32, b.y1 as f32))).unwrap();
    let canvas = bounds(&ui, "Dibujo de cómo quedará");
    // Se pasa el ratón por el dibujo hasta dar con la piedra.
    let spots = (0..40).flat_map(|y| (0..12).map(move |x| (x, y))).map(|(x, y)| canvas.lerp_inside(vec2(x as f32 / 12.0 + 0.04, y as f32 / 40.0 + 0.01)));
    let say = "Pulsa para desinstalar Marea de Cobre.";
    let at = spots.into_iter().find(|at| {
        ui.run(vec![Event::PointerMoved(*at)]);
        ui.settle();
        !ui.find(say).is_empty()
    });
    let at = at.expect("la piedra no está en el dibujo");
    let button = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    ui.run(vec![button(true)]);
    ui.run(vec![button(false)]);
    ui.settle();
    let (row, foot) = (bounds(&ui, "Marea de Cobre, "), bounds(&ui, "141 GB libres. 79,8 GB más que ahora"));
    assert_eq!(ui.find("Marea de Cobre, ")[0].toggled(), Some(Toggled::True));
    assert!(row.top() >= canvas.top() && row.bottom() <= foot.top(), "{row:?} {foot:?}");
}

/// Con la pregunta abierta no cambia lo que se está diciendo, y mientras se rehace la cuenta no se puede aceptar la de antes.
#[test]
fn lo_que_se_pregunta_no_cambia_solo() {
    let mut ui = Ui::new(Page::Disk);
    ui.open_room();
    ui.click("Hacer sitio");
    let text = asked(&ui).unwrap();
    keep(&mut ui, "Free PDF");
    for _ in 0..20 {
        ui.settle();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(asked(&ui).as_deref(), Some(text.as_str()));
    // La cuenta nueva se acaba de pedir: lo que se ve es lo de antes, y se dice.
    let main = |ui: &Ui| ui.find("Hacer sitio").iter().any(|n| n.role() == Role::Button && !n.is_disabled());
    ui.run(vec![Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
    let old = (0..3).any(|_| {
        ui.run(Vec::new());
        !main(&ui) && ui.nodes.iter().any(|(_, n)| Ui::name(n).ends_with("Algo ha cambiado: haciendo la cuenta otra vez…"))
    });
    assert!(old, "{}", ui.dump());
    ui.wait_for("Guardado por si acaso, ");
    ui.settle();
    assert!(main(&ui), "{}", ui.dump());
}

/// Si al aceptar ya no se puede, se dice: no hay un botón que no hace nada. Y al acabar solo se suelta lo que era de esto.
#[test]
fn si_al_aceptar_ya_no_se_puede_se_dice() {
    let mut ui = Ui::new(Page::Disk);
    ui.open_room();
    ui.click("Hacer sitio");
    ui.app.cleanup.held = true;
    ui.key(Key::Tab, Modifiers::NONE);
    ui.key(Key::Enter, Modifiers::NONE);
    assert_eq!(ui.find("Algo ha cambiado mientras tanto.").len(), 1, "{}", ui.dump());
    ui.app.cleanup.held = false;
    ui.app.history.working("otra", true);
    ui.wait_to_click("Hacer sitio");
    ui.key(Key::Tab, Modifiers::NONE);
    ui.key(Key::Enter, Modifiers::NONE);
    ui.wait_for("Ver cómo queda el disco");
    assert!(ui.app.history.is_working("otra"));
}

/// Lo que solo se guarda no da sitio en el momento: al acabar se dice qué ha pasado con ello.
#[test]
fn siempre_se_dice_como_ha_acabado() {
    let mut ui = Ui::new(Page::Disk);
    ui.open_room();
    for n in ["Archivos que ya no sirven, ", "Cachés, ", "Hollow Grove, ", "Zoom Workplace, ", "Node.js, ", "VLC media player, ", "Nimbus Backup, "] {
        ui.click(n);
    }
    ui.click("Hacer sitio");
    assert_eq!(asked(&ui).as_deref(), Some("Guarda por si acaso 86,0 MB de sobras: ese sitio se gana al vaciarlo."));
    ui.key(Key::Tab, Modifiers::NONE);
    ui.key(Key::Enter, Modifiers::NONE);
    ui.wait_for("86,0 MB se guardan por si acaso: ese sitio se gana al vaciarlos en Historial.");
    // Y nada más: lo que Limpieza trae marcado de otros sigue en su sitio.
    let kept: Vec<String> = ui.app.engine.records().iter().flat_map(|r| &r.items).map(|i| i.location.clone()).collect();
    assert!(!kept.is_empty() && kept.iter().all(|t| t.contains("Nimbus")), "{kept:?}");
}

/// Lo que no tiene vuelta atrás se pregunta como tal: vaciar lo guardado o la papelera, y todo si el borrado es definitivo.
/// Y si apenas se gana nada, no se dice que se ha hecho sitio.
#[test]
fn lo_que_no_vuelve_se_pregunta_como_tal() {
    let mut ui = Ui::new(Page::Disk);
    keep(&mut ui, "Free PDF");
    ui.open_room();
    ui.wait_for("Guardado por si acaso, ");
    let danger = |ui: &Ui| ui.app.room_text().2;
    assert!(danger(&ui), "vacía lo guardado");
    ui.click("Guardado por si acaso, ");
    assert!(!danger(&ui), "temporales, cachés y programas");
    ui.click("Papelera, ");
    assert!(danger(&ui), "vacía la papelera");
    for n in ["Papelera, ", "Archivos que ya no sirven, ", "Cachés, ", "Hollow Grove, ", "Zoom Workplace, ", "Node.js, ", "VLC media player, ", "Instaladores en Descargas, "] {
        ui.click(n);
    }
    assert!(!danger(&ui), "se guarda por si acaso");
    (ui.app.settings.permanent_delete, ui.app.settings.language) = (true, crate::settings::LangPref::Es);
    ui.settle();
    ui.wait_to_click("Hacer sitio");
    assert!(danger(&ui) && asked(&ui).as_deref() == Some("Borra para siempre 57,0 MB de sobras."), "{:?}", asked(&ui));
    ui.key(Key::Tab, Modifiers::NONE);
    ui.key(Key::Enter, Modifiers::NONE);
    ui.wait_for("Hecho: 57,0 MB liberados.");
    ui.wait_for("¿En qué se va tu disco?");
    assert!(ui.find("Has hecho sitio").is_empty(), "{}", ui.dump());
}

/// Un aviso largo se queda lo que se tarda en leerlo.
#[test]
fn un_aviso_dura_lo_que_se_tarda_en_leerlo() {
    let mut ui = Ui::new(Page::Home);
    let ctx = ui.ctx.clone();
    let lasts = |ui: &mut Ui, letters: usize| {
        ui.app.toast(&ctx, crate::app::ToastKind::Info, "a".repeat(letters));
        let from = ui.time;
        ui.wait_for("Cerrar el aviso: aaa");
        while !ui.find("Cerrar el aviso: aaa").is_empty() {
            ui.run(Vec::new());
        }
        (ui.time - from).round() as i64
    };
    assert_eq!((lasts(&mut ui, 20), lasts(&mut ui, 180)), (5, 13));
}

/// Pedir otra cosa en Programas mientras se hace sitio no mezcla las dos listas.
#[test]
fn lo_marcado_en_programas_no_se_mezcla() {
    let mut ui = Ui::new(Page::Disk);
    ui.open_room();
    ui.click("Hacer sitio");
    ui.key(Key::Tab, Modifiers::NONE);
    let mine: std::collections::HashSet<String> = ui.app.inv.programs.iter().filter(|p| ["Discord", "Spotify"].contains(&p.name.as_str())).map(|p| p.id.clone()).collect();
    ui.app.list.checked = mine.clone();
    ui.app.make_room(&ui.ctx.clone());
    ui.app.confirm = Some(crate::app::Confirm::BatchStart);
    ui.wait_for("Ver cómo queda el disco");
    assert!(ui.app.confirm.is_none() && ui.app.list.checked == mine);
    assert_eq!(ui.find("4 programas ya no están").len(), 1, "{}", ui.dump());
}

/// Con la hierba en un extremo, la pastilla no llega hasta ella: al cogerla y moverla un punto, la cuenta va desde la hierba.
#[test]
fn arrastrar_desde_un_extremo_no_da_un_salto() {
    let mut ui = Ui::new(Page::Disk);
    ui.open_room();
    let grass = ui.find("Cuánto quieres")[0].clone();
    let id = ui.nodes.iter().find(|(_, n)| Ui::name(n) == Ui::name(&grass)).unwrap().0;
    let more = Event::AccessKitActionRequest(ActionRequest { action: Action::Increment, target_tree: TreeId::ROOT, target_node: id, data: None });
    ui.run(vec![more; 100]);
    ui.settle();
    let n = ui.find("Cuánto quieres")[0].clone();
    assert!(Ui::name(&n).ends_with(": 476 GB"), "{}", Ui::name(&n));
    let b = n.bounds().unwrap();
    let at = pos2((b.x0 + b.x1) as f32 / 2.0, (b.y0 + b.y1) as f32 / 2.0);
    let button = |pos, pressed| Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    for events in [vec![Event::PointerMoved(at)], vec![button(at, true)], vec![Event::PointerMoved(at - vec2(0.0, 1.0))], vec![button(at - vec2(0.0, 1.0), false)]] {
        ui.run(events);
    }
    ui.settle();
    let now = Ui::name(ui.find("Cuánto quieres")[0]).to_string();
    assert!(["476 GB", "475 GB", "474 GB"].iter().any(|g| now.ends_with(g)), "{now}");
}

/// Quitando varios a la vez también se avisa de los que viven dentro de otro, y ese va el último.
#[test]
fn el_que_tiene_otros_dentro_va_el_ultimo() {
    let mut ui = Ui::new(Page::Programs);
    let id = |ui: &Ui, name: &str| ui.app.inv.programs.iter().find(|p| p.name == name).unwrap_or_else(|| panic!("{name}")).id.clone();
    let (steam, game, spotify) = (id(&ui, "Steam"), id(&ui, "Hollow Grove"), id(&ui, "Spotify"));
    let ask = |ui: &mut Ui, ids: &[&String]| {
        ui.app.list.checked = ids.iter().map(|id| id.to_string()).collect();
        ui.app.confirm = Some(crate::app::Confirm::BatchStart);
        ui.settle();
        let text = asked(ui).unwrap();
        ui.key(Key::Escape, Modifiers::NONE);
        text
    };
    let warn = "Dentro de la carpeta de Steam viven otros programas: Hollow Grove. Su desinstalador puede llevárselos también.";
    assert!(ask(&mut ui, &[&steam, &spotify]).contains(warn));
    let both = ask(&mut ui, &[&steam, &game]);
    assert!(both.starts_with("Hollow Grove y Steam.") && !both.contains(warn), "{both}");
    ui.app.list.checked = [steam, game, spotify].into();
    let ids = std::mem::take(&mut ui.app.list.checked);
    ui.app.start_batch(&ids);
    ui.settle();
    let mut seen = ["Steam", "Spotify", "Hollow Grove"].map(|n| (ui.find(n).first().unwrap_or_else(|| panic!("{}", ui.dump())).bounds().unwrap().y0 as i64, n));
    seen.sort();
    assert_eq!(seen.map(|(_, n)| n), ["Hollow Grove", "Spotify", "Steam"]);
}

/// Haciendo sitio, cada disco tiene lo suyo, y en el que no hay nada que quitar se dice.
#[test]
fn cada_disco_ofrece_lo_suyo() {
    let mut ui = Ui::new(Page::Disk);
    ui.open_room();
    ui.click("Marea de Cobre, ");
    ui.click("Disco: D:");
    ui.wait_for("Vastlands of Oru, ");
    assert!(ui.find("Archivos que ya no sirven, ").is_empty() && ui.find("Marea de Cobre, ").is_empty(), "{}", ui.dump());
    let of = |ui: &Ui, n: &str| ui.find(n).first().and_then(|n| n.toggled());
    assert_eq!((of(&ui, "Vastlands of Oru, "), of(&ui, "Cumbres de Ferralón, ")), (Some(Toggled::True), Some(Toggled::False)));
    // Lo que se marcó en el otro no viene con uno.
    ui.click("Disco: C:");
    ui.wait_for("Marea de Cobre, ");
    assert_eq!(of(&ui, "Marea de Cobre, "), Some(Toggled::False));
}

/// Lo que se dice antes es lo que hay después, aunque se marque todo. Lo que deje un desinstalador en su carpeta no se sabe
/// hasta que acaba (en la demo, 22 MB): se queda guardado, y entre las dos cosas nunca es menos de lo que se dijo, salvo lo
/// que ocupan los apuntes de Raíz.
#[test]
fn se_cumple_lo_prometido() {
    for (n, first) in ["Archivos que ya no sirven, ", "Vastlands of Oru, "].into_iter().enumerate() {
        let mut ui = Ui::new(Page::Disk);
        ui.open_room();
        if n == 1 {
            ui.click("Disco: D:");
            ui.wait_for(first);
        }
        let boxes = |ui: &Ui, on: Toggled| ui.nodes.iter().map(|(_, n)| n).filter(|n| n.role() == Role::CheckBox && n.toggled() == Some(on)).map(|n| Ui::name(n).to_string()).collect::<Vec<_>>();
        for name in boxes(&ui, Toggled::False) {
            ui.click(&name);
        }
        assert!(boxes(&ui, Toggled::False).is_empty() && boxes(&ui, Toggled::True).len() >= 5, "{}", ui.dump());
        let (free, (_, later)) = ui.app.promised().unwrap();
        ui.click("Hacer sitio");
        ui.key(Key::Tab, Modifiers::NONE);
        ui.key(Key::Enter, Modifiers::NONE);
        ui.wait_for("Ver cómo queda el disco");
        let (now, kept) = (ui.app.engine.drives()[n].free, ui.app.engine.records().iter().map(|r| r.bytes).sum::<u64>());
        let short = if n == 0 { 23 << 20 } else { 1 << 20 };
        assert!(now + kept + (100 << 10) >= free + later && free.abs_diff(now) < short, "{first}{free} + {later}, {now} + {kept}");
    }
}

/// Lo que ha crecido está arriba y lleva a verlo. Fuera de la portada del disco también se dice cuánto.
#[test]
fn lo_que_ha_crecido_se_pulsa() {
    let mut ui = Ui::new(Page::Disk);
    ui.wait_for("Marea de Cobre, +24,0 GB");
    let line = |ui: &Ui, start: &str| ui.find(start).iter().map(|n| (n.role(), Ui::name(n).to_string())).collect::<Vec<_>>();
    assert!(line(&ui, "Lo que más ha crecido desde el ")[0].1.ends_with(':') && line(&ui, "Medido ").len() == 1, "{}", ui.dump());
    assert_eq!(line(&ui, "Vídeos, +13,6 GB"), [(Role::Link, "Vídeos, +13,6 GB".to_string())]);
    ui.tab_to("Marea de Cobre, +24,0 GB");
    ui.key(Key::Enter, Modifiers::NONE);
    assert!(ui.focused_name() == "Volver" && ui.find("24,0 GB más que el ").len() == 1 && !ui.find("Desinstalar").is_empty(), "{}", ui.dump());
    ui.key(Key::Escape, Modifiers::NONE);
    assert_eq!(ui.focused_name(), "Marea de Cobre, 67,7 GB, +24,0 GB");
    assert!(ui.find("Hollow Grove, 6,0 GB").iter().all(|n| !Ui::name(n).contains('+')));
    // Con la ventana estrecha caben menos nombres, pero siempre lo que más.
    ui.key(Key::Escape, Modifiers::NONE);
    ui.size = vec2(900.0, 620.0);
    ui.settle();
    assert!(ui.find("Marea de Cobre, +24,0 GB").len() == 1 && ui.find("Descargas, +").is_empty(), "{}", ui.dump());
    for n in ui.find("Medido ") {
        assert!(n.bounds().unwrap().x1 <= 900.0 - 28.0, "se sale");
    }
}

/// Con todo quieto no se gasta nada: ni en la portada con sus plantas, ni en el dibujo del disco.
#[test]
fn en_reposo_no_se_repinta() {
    for page in [Page::Home, Page::Programs, Page::Disk, Page::Cleanup, Page::Startup, Page::History, Page::Settings] {
        let mut ui = Ui::new(page);
        if page == Page::Disk {
            ui.wait_for("Medido ");
        }
        // Con las animaciones de verdad, que tienen que acabar.
        ui.ctx.all_styles_mut(|s| s.animation_time = 0.12);
        for _ in 0..60 {
            ui.run(Vec::new());
        }
        assert!(ui.rest >= Duration::from_secs(1), "{page:?}: {:?}", ui.rest);
    }
}

/// Lo borrado que está en un disco quitado: se dice cuándo se irá, y no que se han liberado «0 B».
#[test]
fn al_borrar_sin_su_disco_se_dice_que_pasa() {
    use crate::worker::{Msg, QOp};
    use raiz_core::quarantine::Emptied;
    let mut ui = Ui::new(Page::History);
    for (bytes, later, seen) in [(0, true, [0, 1]), (5 << 20, true, [1, 1]), (0, false, [1, 0])] {
        // Los avisos de antes ya se han ido.
        ui.time += 20.0;
        ui.settle();
        ui.app.tx.send(Msg::Quarantine(QOp::Deleted { id: "x".into(), name: "Marea de Cobre".into(), result: Ok(Emptied { bytes, later }) }));
        ui.settle();
        assert_eq!(["Vaciado lo de Marea de Cobre: ", "Lo que guarda un disco que no está puesto se borrará "].map(|t| ui.find(t).len()), seen, "{}", ui.dump());
    }
}
