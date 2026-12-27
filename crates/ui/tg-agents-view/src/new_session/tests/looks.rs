//! Lo que se ve, lo que se oye y cuándo se pinta.

use super::*;
use gpui_component::live_region::LiveRegion;

use crate::new_session::choices::Which;
use crate::new_session::render::{Off, agent_line, place_line, run_text};

/// Una fila de una de las dos listas, como la oye un lector: además de lo de todos, cuál es de
/// cuántas y si está elegida.
type Heard = (Option<Role>, String, String, (usize, usize, bool));

impl Bench<'_> {
    fn rows(&mut self, which: Which) -> Vec<Heard> {
        self.update(|new, window, cx| {
            let (lines, chosen): (Vec<_>, _) = match which {
                Which::Agents => {
                    let lines = new.shown.agents.iter().map(|one| agent_line(one, cx));
                    (lines.collect(), new.shown.agent)
                }
                Which::Places => {
                    let lines = new.shown.places.iter().map(place_line);
                    (lines.collect(), new.shown.place)
                }
            };
            let count = lines.len();
            let rows = lines.iter().enumerate().map(|(index, line)| {
                let is_chosen = chosen == Some(index);
                let row = new.choice_row(which, line, (index, count), is_chosen, window, cx);
                let mut node = Default::default();
                row.write_a11y_info(&mut node);
                let place = node.position_in_set().zip(node.size_of_set());
                let (at, count) = place.unwrap();
                let is_chosen = match node.toggled().map(|toggled| format!("{toggled:?}")) {
                    Some(toggled) => toggled == "True",
                    None => panic!("no dice si está elegida"),
                };
                let (role, name, description) = heard(&row);
                (role, name, description, (at, count, is_chosen))
            });
            rows.collect()
        })
    }
}

/// Cada opción dice qué es, su sitio y, si no se puede elegir, por qué.
#[gpui::test]
fn cada_opcion_se_oye(cx: &mut TestAppContext) {
    let mut bench = Bench::ready(cx);
    let radio = Some(Role::RadioButton);
    let untested = "2.1.3 · sin probar todavía con Termigod";
    let agents = [
        (radio, "Claude Code", untested, (1, 3, true)),
        (radio, "Codex", untested, (2, 3, false)),
        (
            radio,
            "opencode, no se puede elegir",
            "No está en el PATH",
            (3, 3, false),
        ),
    ];
    let owned = |(role, name, description, place): (_, &str, &str, _)| {
        (role, name.to_owned(), description.to_owned(), place)
    };
    assert_eq!(bench.rows(Which::Agents), agents.map(owned));

    bench.update(NewSession::look_again);
    bench.looked("/web", loose_folder());
    bench.rest();
    let places = [
        (
            radio,
            "En su propia carpeta y su rama, no se puede elegir",
            "Hace falta un repositorio de git.",
            (1, 2, false),
        ),
        (
            radio,
            "En la carpeta del proyecto",
            "Toca tus archivos, también los que tengas a medias.",
            (2, 2, true),
        ),
    ];
    assert_eq!(bench.rows(Which::Places), places.map(owned));
    // Lo que decide el cuadro, dicho donde siempre se ve.
    assert!(bench.bounds("caution").is_some());

    let lists = bench.update(|new, window, cx| {
        [Which::Agents, Which::Places]
            .map(|which| heard(&new.choice_list(which, &[], None, window, cx)))
    });
    let names = ["Agente", "Dónde trabaja"];
    let expected = names.map(|name| (Some(Role::RadioGroup), name.to_owned(), String::new()));
    assert_eq!(lists, expected);
}

/// La elegida va sobre el granate solo si su lista tiene el foco, y sus textos con ella.
#[gpui::test]
fn la_elegida_se_ve_con_foco_y_sin_el(cx: &mut TestAppContext) {
    let mut bench = Bench::ready(cx);
    bench.rest();
    let theme = bench.cx.read(Theme::of);
    let text = theme.text;
    let quiet = [text.primary.into(), text.secondary.into()];
    let lit = [text.on_accent.into(), text.on_accent_secondary.into()];
    // La nota ocupa varias líneas.
    let colors = |bench: &mut Bench, name: &str| {
        let mut colors: Vec<Hsla> = bench.text_colors(name);
        colors.dedup();
        colors
    };
    assert_eq!(colors(&mut bench, "places-list-0"), quiet);
    for _ in 0..4 {
        bench.stroke("tab");
    }
    bench.rest();
    assert_eq!(bench.focused(), "dónde");
    assert_eq!(colors(&mut bench, "places-list-0"), lit);
    assert_eq!(colors(&mut bench, "places-list-1"), quiet);
    // Al moverse, la otra.
    bench.stroke("down");
    bench.rest();
    assert_eq!(colors(&mut bench, "places-list-0"), quiet);
    assert_eq!(colors(&mut bench, "places-list-1"), lit);
    // La que no se puede elegir se lee, y no como las demás.
    assert_eq!(colors(&mut bench, "agents-list-2"), [text.secondary.into()]);
}

/// En la ventana más pequeña los botones y lo que se va a ejecutar están siempre a la vista, y lo
/// que tiene el foco también.
#[gpui::test]
fn en_la_ventana_mas_pequena_cabe_lo_que_importa(cx: &mut TestAppContext) {
    let mut bench = Bench::ready(cx);
    let text = "[agents.claude-code]\nargs = [\"--model\", \"opus\"]\n";
    bench.event(Event::Settings(Arc::new(settings(text))));
    let mut info = repository(&["refs/heads/dev"]);
    info.prepare = Some("npm install && ".repeat(40));
    bench.looked("/web", info);
    bench.stroke("enter");
    bench.failed(
        Request::CreateSession(id(100)),
        &"no ha podido ser ".repeat(60),
    );
    bench.cx.simulate_resize(size(px(640.), px(480.)));
    bench.rest();
    let window = Bounds::new(Point::default(), size(px(640.), px(480.)));
    let is_seen = |bench: &mut Bench, name: &str| {
        let place = bench.find(name);
        window.contains(&place.origin) && window.contains(&place.bottom_right())
    };
    for name in [
        "dialog", "foot", "create", "close", "run-0", "run-1", "error",
    ] {
        assert!(is_seen(&mut bench, name), "{name}");
    }
    let form = bench.find("form");
    assert!(form.size.height > sizes_of_a_group(), "{form:?}");
    // Cada grupo, al llegar a él con el tabulador.
    for name in [
        "agents-list",
        "folder-field",
        "choose",
        "places-list-0",
        "branch",
    ] {
        bench.stroke("tab");
        bench.rest();
        let place = bench.find(name);
        assert!(
            form.top() <= place.top() + px(1.),
            "{name}: {place:?} en {form:?}"
        );
        assert!(place.top() < form.bottom(), "{name}: {place:?} en {form:?}");
    }
}

/// Lo menos que se le deja al formulario: una etiqueta con su campo.
fn sizes_of_a_group() -> Pixels {
    tg_ui::sizes::CONTROL + tg_ui::sizes::TEXT_SMALL.line_height
}

/// Entra en 280 ms desde 8 px más abajo, y se va en 180; mientras se va no recibe el ratón.
#[gpui::test]
fn entra_y_se_va_poco_a_poco(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx);
    bench.open();
    let start = bench.find("dialog").top();
    bench.wait(FRAME);
    let middle = bench.find("dialog").top();
    bench.wait(motion::DURATION_SLOW - FRAME);
    let end = bench.find("dialog").top();
    assert_eq!(start - end, motion::DISTANCE_MEDIUM);
    assert!(end < middle && middle < start, "{start} {middle} {end}");

    bench.stroke("escape");
    let field = bench.find("name-field").center();
    bench.wait(motion::DURATION_FAST);
    assert!(bench.bounds("dialog").is_some());
    bench.click_at(field);
    assert_eq!(bench.focused(), "terminal");
    bench.wait(motion::DURATION_NORMAL - motion::DURATION_FAST);
    assert!(bench.bounds("dialog").is_none());
    // Cerrado no tapa nada.
    bench.click("terminal");
    assert_eq!(bench.focused(), "terminal");

    // Con el movimiento reducido está ya en su sitio, y se quita de golpe.
    bench.cx.update(|_, cx| cx.set_reduce_motion(true));
    bench.open();
    assert_eq!(bench.find("dialog").top(), end);
    bench.stroke("escape");
    assert!(bench.bounds("dialog").is_none());
}

/// Una foto que no cambia nada no repinta, y lo que se pinte debajo tampoco.
#[gpui::test]
fn lo_que_no_se_ve_no_repinta(cx: &mut TestAppContext) {
    let mut bench = Bench::ready(cx);
    // Sin el cursor de un campo parpadeando.
    bench.stroke("tab");
    bench.rest();
    bench.wait(motion::BLINK_IDLE_TIMEOUT);
    bench.rest();
    bench.painted();
    let mut other = session(1, "/web", IDLE);
    other.is_working = true;
    bench.photo(photo([other]));
    bench.agents(three());
    bench.looked("/web", repository(&["refs/heads/dev"]));
    assert_eq!(bench.painted(), 0);
    let host = bench.host.clone();
    for _ in 0..10 {
        host.update(bench.cx, |_, cx| cx.notify());
        bench.wait(FRAME);
    }
    assert_eq!(bench.painted(), 0);
    bench.wait(Duration::from_secs(3600));
    assert_eq!(bench.painted(), 0);
    // Y lo que sí cambia, una vez.
    bench.looked("/web", loose_folder());
    assert_eq!(bench.painted(), 1);

    // Cerrado no escucha a nadie.
    bench.stroke("escape");
    bench.rest();
    assert_eq!(bench.listening.get(), 0);
    bench.painted();
    bench.wait(Duration::from_secs(3600));
    assert_eq!(bench.painted(), 0);
}

/// Lo de quien ha elegido el nombre de una carpeta o de una rama sale en una línea.
#[gpui::test]
fn el_cuadro_no_se_ensancha_ni_se_descoloca(cx: &mut TestAppContext) {
    let mut bench = Bench::ready(cx);
    let dialog = bench.find("dialog");
    let long = format!("refs/heads/{}", "rama-larga-".repeat(30));
    let mut info = repository(&[&long]);
    let head = &mut info.repository.as_mut().unwrap().head;
    head.branch = Some("M\u{202E}".repeat(90));
    bench.looked_again(info);
    let place = bench.find("dialog");
    assert_eq!(place.size.width, dialog.size.width);
    let branch = bench.find("branch");
    assert!(branch.right() < place.right() && branch.left() > place.left());
    assert_eq!(branch.size.height, tg_ui::sizes::CONTROL);
}

impl Bench<'_> {
    /// Vuelve a mirar la carpeta que está puesta, y contesta esto.
    fn looked_again(&mut self, info: FolderInfo) {
        self.update(NewSession::look_again);
        self.looked("/web", info);
        self.rest();
    }
}

/// Lo que pasa sin que cambie el foco se anuncia, y lo mismo otra vez se vuelve a oír.
#[gpui::test]
fn lo_que_pasa_se_anuncia(cx: &mut TestAppContext) {
    let mut bench = Bench::ready(cx);
    // Cuál es, lo que dice y cómo: `Polite` espera, y `Assertive` interrumpe.
    let live = |region: &LiveRegion| {
        let mut node = Default::default();
        region.write_a11y_info(&mut node);
        let how = format!("{:?}", node.live().unwrap());
        (region.id(), heard(region).1, how)
    };
    let announced = |bench: &mut Bench| bench.update(|new, _, _| live(&new.announced()));
    let error = |bench: &mut Bench| bench.update(|new, _, _| new.error().as_ref().map(live));
    let (quiet, polite) = (String::new(), "Polite".to_owned());
    let (start, text, how) = announced(&mut bench);
    assert_eq!((text, how), (quiet.clone(), polite.clone()));
    assert_eq!(error(&mut bench), None);

    bench.stroke("enter");
    for (phase, said) in [
        (None, "Creando…"),
        (Some(Phase::Creating), "Preparando su carpeta…"),
        (Some(Phase::Starting), "Lanzando Claude Code…"),
    ] {
        if let Some(phase) = phase {
            bench.photo(photo(going(100, phase)));
        }
        let expected = (start.clone(), said.to_owned(), polite.clone());
        assert_eq!(announced(&mut bench), expected);
    }
    bench.failed(Request::CreateSession(id(100)), "no cabe");
    let (first, text, how) = error(&mut bench).unwrap();
    assert_eq!((&*text, &*how), ("No cabe.", "Assertive"));
    assert_eq!(announced(&mut bench).1, quiet);
    // El mismo, que sigue a la vista: con otro número, y pintado.
    bench.rest();
    bench.painted();
    bench.update(|new, window, cx| {
        new.fail("no cabe".to_owned(), cx);
        new.refresh(window, cx);
    });
    assert!(bench.painted() > 0);
    let (second, text, _) = error(&mut bench).unwrap();
    assert_eq!(text, "No cabe.");
    assert_ne!(first, second);

    // Lo que falta, al faltar y cada vez que se intenta.
    bench.update(NewSession::look_again);
    let looking = "Mirando la carpeta…".to_owned();
    let expected = (start.clone(), looking.clone(), polite.clone());
    assert_eq!(announced(&mut bench), expected);
    bench.rest();
    bench.painted();
    bench.update(NewSession::create);
    assert!(bench.painted() > 0);
    let (again, text, _) = announced(&mut bench);
    assert_eq!(text, looking);
    assert_ne!(start, again);

    // Con los avisos a la vista ya no falta nada.
    bench.photo(photo([session(1, "/web", IDLE)]));
    bench.looked("/web", repository(&[]));
    bench.stroke("enter");
    bench.photo(photo(going(100, IDLE)));
    bench.created(100, warned());
    bench.update(NewSession::look_again);
    assert_eq!(announced(&mut bench).1, quiet);
}

/// El cuadro dice que lo es, y lo que se va a ejecutar se oye con lo que es.
#[gpui::test]
fn el_cuadro_y_lo_que_se_ejecuta_se_oyen(cx: &mut TestAppContext) {
    let mut bench = Bench::ready(cx);
    let text = "[agents.claude-code]\nargs = [\"--model\", \"opus\"]\n";
    bench.event(Event::Settings(Arc::new(settings(text))));
    let (panel, run) = bench.update(|new, window, cx| {
        let panel = heard(&new.panel(Off(0.), window, cx));
        (panel, heard(&run_text(0, &new.shown.runs[0], cx)))
    });
    let expected =
        |role, name: &str, description: &str| (Some(role), name.to_owned(), description.to_owned());
    assert_eq!(panel, expected(Role::Dialog, "Nueva sesión", ""));
    let label = "Tus ajustes abren Claude Code con";
    assert_eq!(run, expected(Role::Label, "--model opus", label));
}

/// Lo que se va a ejecutar se puede leer entero con el teclado, y se dice si queda algo.
#[gpui::test]
fn a_una_orden_larga_se_llega_con_el_teclado(cx: &mut TestAppContext) {
    let mut bench = Bench::ready(cx);
    let mut info = repository(&["refs/heads/dev"]);
    let stops = |bench: &mut Bench| {
        bench.update(|new, window, cx| new.buttons.close.clone().focus(window, cx));
        bench.stroke("shift-tab");
        bench.focused()
    };
    info.prepare = Some("npm install".to_owned());
    bench.looked_again(info.clone());
    assert_eq!(stops(&mut bench), "rama");
    assert!(bench.bounds("more").is_none());
    // Con una corta, la etiqueta va al lado.
    let short = bench.find("run-0");
    // Y pulsarla no se lleva el foco, que ahí no sirve de nada.
    bench.click("run-0");
    assert_eq!(bench.focused(), "rama");
    assert!(short.top() == bench.find("run").top() && short.left() > bench.find("form").left());

    info.prepare = Some("npm run uno && ".repeat(40));
    bench.looked_again(info);
    let long = bench.find("run-0");
    assert!(long.top() >= bench.find("run").bottom());
    assert!(long.size.width > short.size.width);
    assert!(bench.bounds("more").is_some());
    assert_eq!(stops(&mut bench), "orden");
    let top = |bench: &mut Bench| bench.update(|new, _, _| new.runs[0].top());
    let line = tg_ui::sizes::TEXT_SMALL.line_height;
    assert_eq!(top(&mut bench), Pixels::ZERO);
    let page = long.size.height - line;
    for (key, expected) in [
        ("up", px(0.)),
        ("down", line),
        ("pagedown", line + page),
        ("pageup", line),
    ] {
        bench.stroke(key);
        assert_eq!(top(&mut bench), expected, "{key}");
        assert!(bench.bounds("more").is_some(), "{key}");
    }
    bench.stroke("end");
    let last = top(&mut bench);
    assert!(last > line + page && bench.bounds("more").is_none());
    bench.stroke("down");
    assert_eq!(top(&mut bench), last);
    // Y el cuadro no se descoloca al llegar al final.
    assert_eq!(bench.find("run-0"), long);
    for key in ["home", "ctrl-end"] {
        bench.stroke(key);
        assert_eq!(top(&mut bench), Pixels::ZERO, "{key}");
    }
    bench.stroke("end");

    // Intro desde ahí crea, y con otra orden se empieza por arriba y sin el foco en ella.
    bench.sent();
    bench.stroke("enter");
    let order = bench.order();
    bench.failed(Request::CreateSession(order.id), &"no cabe ".repeat(90));
    bench.rest();
    assert_eq!(stops(&mut bench), "error");
    let error_top = |bench: &mut Bench| bench.update(|new, _, _| new.mishap.top());
    bench.stroke("end");
    assert!(error_top(&mut bench) > Pixels::ZERO);
    bench.stroke("shift-tab");
    assert_eq!(bench.focused(), "orden");
    let mut other = repository(&[]);
    other.prepare = Some("npm run dos && ".repeat(40));
    bench.looked_again(other);
    assert_eq!((bench.focused(), top(&mut bench)), ("cuadro", Pixels::ZERO));

    // El error, igual: también si se quita al elegir otra cosa.
    bench.update(|new, window, cx| {
        new.fail("no llega ".repeat(90), cx);
        new.refresh(window, cx);
    });
    assert_eq!(error_top(&mut bench), Pixels::ZERO);
    bench.update(|new, window, cx| new.mishap.focus.clone().focus(window, cx));
    bench.update(|new, window, cx| new.pick_folder("/otra".into(), window, cx));
    bench.rest();
    assert_eq!((bench.is_open(), bench.focused()), (true, "cuadro"));
}

/// Si deja de hacer falta con el foco puesto, porque la ventana ha crecido, no lo pierde: el
/// cuadro creería que se lo ha llevado otro, y se quitaría.
#[gpui::test]
fn si_un_texto_pasa_a_caber_no_pierde_el_foco(cx: &mut TestAppContext) {
    let mut bench = Bench::ready(cx);
    bench.cx.simulate_resize(size(px(300.), px(800.)));
    let mut info = repository(&[]);
    info.prepare = Some("orden ".repeat(35));
    bench.looked_again(info);
    assert!(bench.bounds("more").is_some());
    bench.update(|new, window, cx| new.runs[0].focus.clone().focus(window, cx));
    bench.cx.simulate_resize(size(px(1280.), px(800.)));
    bench.rest();
    assert!(bench.bounds("more").is_none());
    assert_eq!((bench.is_open(), bench.focused()), (true, "orden"));
}

/// El código de lo que no se ve lleva otro color, y lo que está escrito así, no.
#[gpui::test]
fn lo_que_no_se_ve_se_distingue(cx: &mut TestAppContext) {
    let mut bench = Bench::ready(cx);
    let theme = bench.cx.read(Theme::of);
    let (text, code) = (theme.text.primary.into(), theme.status.warning.into());
    for (order, expected) in [("a\nb", vec![text, code, text]), (r"a\nb", vec![text])] {
        let mut info = repository(&[]);
        info.prepare = Some(order.to_owned());
        bench.looked_again(info);
        assert_eq!(bench.text_colors("run-0"), expected, "{order:?}");
    }
}

/// Lo que escribió la orden de preparación, igual.
#[gpui::test]
fn a_lo_que_escribio_la_orden_se_llega_con_el_teclado(cx: &mut TestAppContext) {
    let mut bench = Bench::ready(cx);
    bench.stroke("enter");
    bench.photo(photo(going(100, IDLE)));
    let mut created = warned();
    created.prepared = Some(Prepared {
        end: PrepareEnd::Failed(Some(1)),
        output: "npm ERR!\n".repeat(12),
    });
    bench.created(100, created);
    bench.rest();
    assert!(bench.bounds("more").is_some());
    bench.stroke("shift-tab");
    bench.stroke("shift-tab");
    assert_eq!(bench.focused(), "salida");
    bench.stroke("end");
    assert!(bench.bounds("more").is_none());

    // Lo de la siguiente se ve desde el principio.
    bench.stroke("escape");
    bench.rest();
    bench.open();
    let top = bench.update(|new, _, _| new.output.top());
    assert_eq!(top, Pixels::ZERO);
}

/// Lo que se estaba arrastrando se suelta: con el cuadro encima ya no se puede.
#[gpui::test]
fn abrirlo_deja_lo_que_se_arrastra(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx);
    let at = bench.find("terminal").center();
    bench
        .cx
        .simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    let to = at + point(px(40.), px(40.));
    bench
        .cx
        .simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    assert!(bench.cx.update(|_, cx| cx.has_active_drag()));
    bench.open();
    assert!(!bench.cx.update(|_, cx| cx.has_active_drag()));
}

/// Buscar los agentes puede tardar segundos, y lo que hay debajo ya se puede usar: no se mueve al
/// llegar, ni con un botón a medio pulsar.
#[gpui::test]
fn al_llegar_los_agentes_no_se_mueve_nada(cx: &mut TestAppContext) {
    let sessions = [vec![], vec![session(1, "/web", IDLE)]];
    for sessions in sessions {
        let is_first = sessions.is_empty();
        let mut bench = Bench::new(cx);
        bench.open_with(sessions);
        let places = ["choose", "places-list", "create"];
        let before = places.map(|place| bench.find(place));
        let at = bench.find("choose").center();
        bench
            .cx
            .simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
        bench.agents(three());
        bench.rest();
        assert_eq!(places.map(|place| bench.find(place)), before, "{is_first}");
        bench
            .cx
            .simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
        if is_first {
            assert!(bench.cx.did_prompt_for_paths());
        }
    }
}
