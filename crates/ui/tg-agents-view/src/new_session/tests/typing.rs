//! El teclado, el foco y la carpeta.

use super::*;

/// Ni Intro ni Escape hacen nada mientras no se sueltan: las repeticiones le llegarían al agente.
#[gpui::test]
fn nada_se_hace_con_la_tecla_apretada(cx: &mut TestAppContext) {
    let mut bench = Bench::ready(cx);
    bench.key("enter", false);
    for _ in 0..3 {
        bench.key("enter", true);
    }
    assert_eq!(bench.sent(), []);
    bench.release("enter");
    assert_eq!(bench.order().id, id(100));
    // Ya se está creando.
    bench.stroke("enter");
    assert_eq!(bench.sent(), []);
    bench.failed(Request::CreateSession(id(100)), "no");

    // Con otra por medio ya no se sabe qué quería.
    bench.key("enter", false);
    bench.key("a", false);
    bench.release("a");
    bench.release("enter");
    assert_eq!(bench.sent(), []);

    bench.key("escape", false);
    bench.key("escape", true);
    assert!(bench.is_open());
    bench.release("escape");
    assert_eq!((bench.is_open(), bench.focused()), (false, "terminal"));
    assert_eq!(bench.typed(), [""; 0]);
}

/// La tecla con la que se ha abierto puede seguir apretada: ni crea, ni se escribe.
#[gpui::test]
fn la_tecla_que_lo_abre_no_cuenta(cx: &mut TestAppContext) {
    for is_unsure in [false, true] {
        let cx = &mut TestAppContext::build(cx.dispatcher.clone(), None);
        let mut bench = Bench::ready(cx);
        bench.stroke("escape");
        // Con el teclado, desde la paleta.
        bench.key("enter", false);
        bench.typed();
        bench.open();
        if is_unsure {
            bench.update(|new, _, _| new.is_unsure = |_| true);
        }
        bench.looked("/web", repository(&[]));
        bench.sent();
        // En X11 las repeticiones no se distinguen de una pulsación.
        bench.key("enter", !is_unsure);
        bench.key("enter", !is_unsure);
        bench.release("enter");
        assert_eq!((bench.sent(), bench.is_open()), (vec![], true));
        bench.stroke("enter");
        assert_eq!(bench.order().agent, claude());
    }
}

/// La letra del atajo no se escribe en el nombre si se suelta antes el resto.
#[gpui::test]
fn la_letra_del_atajo_no_se_escribe(cx: &mut TestAppContext) {
    let mut bench = Bench::ready(cx);
    let hear = |bench: &mut Bench, key: &str, is_held| {
        let os = bench.cx.read(|cx| cx.platform_info().os);
        let event = PlatformInput::KeyDown(KeyDownEvent {
            keystroke: Keystroke::parse_with_os(key, os).unwrap(),
            is_held,
            prefer_character_input: false,
        });
        let result = (bench.cx).update(|window, cx| window.dispatch_event(event, cx));
        // Lo que se para aquí no llega a escribirse.
        !result.propagate
    };
    assert!(hear(&mut bench, "n", true));
    // Una letra apretada aquí se repite, como en cualquier campo.
    assert!(!hear(&mut bench, "a", false));
    assert!(!hear(&mut bench, "a", true));
}

/// Si la sesión llega con una tecla apretada, se va al soltarla.
#[gpui::test]
fn no_se_va_con_una_tecla_apretada(cx: &mut TestAppContext) {
    let mut bench = Bench::ready(cx);
    bench.stroke("enter");
    bench.key("enter", false);
    bench.photo(photo(going(100, IDLE)));
    bench.created(100, Created::default());
    assert_eq!((bench.gone_to(), bench.is_open()), (vec![], true));
    let progress = bench.shown().progress.unwrap();
    assert_eq!(progress, "Lanzando Claude Code…");
    bench.key("enter", true);
    bench.release("enter");
    assert_eq!(bench.gone_to(), [(100, "terminal")]);
    assert_eq!(bench.typed(), [""; 0]);

    // O si la ventana deja de estar delante: se soltará en otra.
    bench.open();
    bench.looked("/web", repository(&[]));
    bench.stroke("enter");
    bench.key("a", false);
    bench.photo(photo(going(101, IDLE)));
    bench.created(101, Created::default());
    assert_eq!(bench.gone_to(), []);
    bench.cx.deactivate_window();
    assert_eq!(bench.gone_to(), [(101, "terminal")]);
}

/// Abrirlo dos veces no hace dos, y no borra lo escrito.
#[gpui::test]
fn abrirlo_dos_veces_no_hace_dos(cx: &mut TestAppContext) {
    let mut bench = Bench::ready(cx);
    bench.write("Uno");
    bench.open();
    assert_eq!((bench.name(), bench.listening.get()), ("Uno".into(), 1));
    assert_eq!(bench.sent(), []);
    bench.stroke("escape");
    // Mientras se va, tampoco. Lo escrito sigue, seleccionado.
    bench.wait(FRAME);
    bench.open();
    bench.rest();
    assert_eq!((bench.is_open(), bench.focused()), (true, "nombre"));
    assert_eq!((bench.name(), bench.listening.get()), ("Uno".into(), 1));
    bench.write("Dos");
    assert_eq!(bench.name(), "Dos");
    bench.stroke("escape");
    bench.rest();
    assert_eq!((bench.focused(), bench.listening.get()), ("terminal", 0));
    assert!(bench.bounds("dialog").is_none());
}

/// Si el foco se lo lleva otro, como la pregunta de cerrar la ventana, se quita y se lo deja.
#[gpui::test]
fn si_se_va_el_foco_se_quita_y_no_lo_reclama(cx: &mut TestAppContext) {
    let mut bench = Bench::ready(cx);
    let bar = bench.host.read_with(bench.cx, |host, _| host.bar.clone());
    let bar = bar.read_with(bench.cx, |bar, cx| bar.focus_handle(cx));
    bench.cx.update(|window, cx| bar.focus(window, cx));
    bench.rest();
    assert!(!bench.is_open());
    assert!(
        bench
            .cx
            .update(|window, cx| bar.contains_focused(window, cx))
    );

    // Que otra ventana pase delante no es irse.
    bench.open();
    bench.rest();
    bench.cx.deactivate_window();
    bench.rest();
    assert_eq!((bench.is_open(), bench.focused()), (true, "nombre"));
}

/// Un clic en lo vacío no deja sin teclado, y fuera del cuadro no lo cierra.
#[gpui::test]
fn un_clic_en_lo_vacio_no_cambia_nada(cx: &mut TestAppContext) {
    let mut bench = Bench::ready(cx);
    let dialog = bench.find("dialog");
    for at in [
        dialog.origin + point(px(200.), px(20.)),
        dialog.origin - point(px(40.), px(10.)),
        point(px(5.), px(5.)),
    ] {
        bench.click_at(at);
        assert_eq!((bench.is_open(), bench.focused()), (true, "nombre"));
    }
}

/// Un botón que se quita con el foco puesto lo deja en el cuadro, y no en un panel.
#[gpui::test]
fn lo_que_se_quita_suelta_antes_el_foco(cx: &mut TestAppContext) {
    let mut bench = Bench::ready(cx);
    let mut unknown = loose_folder();
    unknown.problem = Some(no_git());
    bench.update(NewSession::look_again);
    bench.looked("/web", unknown);
    bench.update(|new, window, cx| new.buttons.look_again.clone().focus(window, cx));
    bench.sent();
    bench.stroke("enter");
    let asked = SessionCommand::LookAt {
        folder: "/web".into(),
    };
    assert_eq!(bench.sent(), [asked]);
    assert_eq!(bench.focused(), "volver a mirar");
    bench.looked("/web", repository(&[]));
    bench.rest();
    assert_eq!((bench.is_open(), bench.focused()), (true, "cuadro"));

    // La rama, igual.
    bench.update(|new, window, cx| new.branch.focus_handle(cx).focus(window, cx));
    assert_eq!(bench.focused(), "rama");
    bench.update(NewSession::look_again);
    bench.looked("/web", loose_folder());
    bench.rest();
    assert_eq!((bench.is_open(), bench.focused()), (true, "cuadro"));
    // Desde ahí Intro sigue creando, y Escape, cerrando.
    bench.sent();
    bench.stroke("enter");
    assert!(!bench.order().worktree);
}

/// El tabulador pasa por todo, en orden, y da la vuelta.
#[gpui::test]
fn el_tabulador_pasa_por_todo(cx: &mut TestAppContext) {
    let mut bench = Bench::ready(cx);
    let stops = [
        "agente", "carpeta", "elegir", "dónde", "rama", "cerrar", "crear", "nombre",
    ];
    let mut seen = Vec::new();
    for _ in stops {
        bench.stroke("tab");
        seen.push(bench.focused());
    }
    assert_eq!(seen, stops);
    bench.stroke("shift-tab");
    assert_eq!(bench.focused(), "crear");
    bench.stroke("enter");
    assert_eq!(bench.order().agent, claude());
}

/// En las listas, las flechas eligen saltándose lo que no se puede, e Intro crea.
#[gpui::test]
fn las_flechas_eligen(cx: &mut TestAppContext) {
    let mut bench = Bench::ready(cx);
    bench.stroke("tab");
    let chosen = |bench: &mut Bench| {
        let shown = bench.shown();
        (shown.agent.unwrap(), shown.place.unwrap())
    };
    for (key, expected) in [("down", 1), ("down", 0), ("up", 1), ("home", 0), ("end", 1)] {
        bench.stroke(key);
        assert_eq!(chosen(&mut bench), (expected, 0), "{key}");
    }
    for _ in 0..3 {
        bench.stroke("tab");
    }
    bench.stroke("down");
    assert_eq!(chosen(&mut bench), (1, 1));
    bench.sent();
    bench.stroke("enter");
    let order = bench.order();
    assert_eq!((order.agent.as_str(), order.worktree), ("codex", false));
    // Pulsar el que no se puede usar no lo elige.
    bench.failed(Request::CreateSession(order.id), "no");
    bench.click("agents-list-2");
    assert_eq!(chosen(&mut bench), (1, 1));
}

/// Si falta algo, Intro lleva a donde se arregla.
#[gpui::test]
fn intro_lleva_a_lo_que_falta(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx);
    bench.open_with([]);
    let asked = [SessionCommand::Load, SessionCommand::FindAgents];
    assert_eq!(bench.sent(), asked);
    // Todavía se están buscando: no hay a dónde ir, ni una lista vacía.
    assert!(bench.bounds("agents-list").is_none());
    bench.stroke("enter");
    assert_eq!(bench.focused(), "nombre");
    bench.agents(three());
    assert_eq!(bench.shown().agent, Some(0));
    bench.stroke("enter");
    assert_eq!(bench.focused(), "elegir");
    bench.update(|new, window, cx| new.pick_folder("/mal".into(), window, cx));
    bench.event(Event::FolderLooked {
        folder: "/mal".into(),
        found: Err("no existe la carpeta «/mal»".to_owned()),
    });
    bench.update(|new, window, cx| new.name.update(cx, |name, cx| name.focus(window, cx)));
    bench.stroke("enter");
    assert_eq!(bench.focused(), "carpeta");
    let mut unknown = loose_folder();
    unknown.problem = Some(no_git());
    bench.update(NewSession::look_again);
    bench.looked("/mal", unknown);
    bench.stroke("enter");
    assert_eq!(bench.focused(), "dónde");
    // Las flechas eligen la que se puede.
    bench.stroke("down");
    bench.sent();
    bench.stroke("enter");
    assert!(!bench.order().worktree);
}

/// Llegan tres respuestas al revés: vale la de la carpeta que está puesta.
#[gpui::test]
fn solo_cuenta_la_carpeta_que_sigue_puesta(cx: &mut TestAppContext) {
    let mut bench = Bench::ready(cx);
    let look = |folder: &str| SessionCommand::LookAt {
        folder: folder.into(),
    };
    for folder in ["/a", "/b", "/c"] {
        bench.update(|new, window, cx| new.pick_folder(folder.into(), window, cx));
        assert_eq!(bench.sent(), [look(folder)]);
        let blocked = bench.blocked();
        assert_eq!(blocked.as_deref(), Some("Mirando la carpeta…"));
    }
    bench.looked("/c", loose_folder());
    bench.looked("/b", repository(&[]));
    bench.looked("/a", repository(&[]));
    assert_eq!(bench.folder(), "/c");
    let note = bench.shown().folder_note.unwrap().text;
    assert_eq!(note, "No está en ningún repositorio de git.");
    assert_eq!(bench.blocked(), None);

    // De la misma no hay dos preguntas a la vez: se repite cuando conteste la primera.
    bench.update(|new, window, cx| new.pick_folder("/a".into(), window, cx));
    bench.update(|new, window, cx| new.pick_folder("/b".into(), window, cx));
    bench.update(|new, window, cx| new.pick_folder("/a".into(), window, cx));
    assert_eq!(bench.sent(), [look("/a"), look("/b")]);
    bench.looked("/a", loose_folder());
    assert_eq!(bench.sent(), [look("/a")]);
    assert_eq!(bench.blocked().as_deref(), Some("Mirando la carpeta…"));
    bench.looked("/a", repository(&[]));
    assert_eq!((bench.sent(), bench.blocked()), (vec![], None));
}

/// Al escribirla no se pregunta por cada letra, y se quitan las comillas de «Copiar como ruta».
#[gpui::test]
fn la_carpeta_se_puede_escribir(cx: &mut TestAppContext) {
    let mut bench = Bench::ready(cx);
    bench.stroke("tab");
    bench.stroke("tab");
    assert_eq!(bench.focused(), "carpeta");
    bench.update(|new, window, cx| {
        new.folder
            .update(cx, |folder, cx| folder.select_all(window, cx));
    });
    bench.write("\"/otra carpeta\" ");
    assert_eq!(bench.sent(), []);
    assert_eq!(bench.blocked().as_deref(), Some("Mirando la carpeta…"));
    bench.stroke("enter");
    assert_eq!(bench.sent(), []);
    bench.wait(motion::DELAY_TOOLTIP);
    let folder = PathBuf::from("/otra carpeta");
    let asked = SessionCommand::LookAt {
        folder: folder.clone(),
    };
    assert_eq!(bench.sent(), [asked]);
    bench.looked("/otra carpeta", repository(&[]));
    bench.stroke("enter");
    assert_eq!(bench.order().folder, folder);
}

/// La que se borra no se vuelve a escribir sola con la foto siguiente.
#[gpui::test]
fn la_carpeta_borrada_se_queda_borrada(cx: &mut TestAppContext) {
    let mut bench = Bench::ready(cx);
    bench.update(|new, window, cx| new.pick_folder(PathBuf::new(), window, cx));
    bench.photo(photo([session(1, "/web", IDLE), session(2, "/web", IDLE)]));
    assert_eq!(bench.folder(), "");
    let blocked = bench.blocked();
    assert_eq!(blocked.as_deref(), Some("Falta la carpeta del proyecto."));
    // Al volver a abrirlo, sí.
    bench.stroke("escape");
    bench.open();
    assert_eq!(bench.folder(), "/web");
}

/// Sin sesiones, «Elegir…» abre el cuadro del sistema, uno solo.
#[gpui::test]
fn elegir_abre_el_cuadro_del_sistema(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx);
    bench.open_with([]);
    bench.agents(three());
    bench.sent();
    bench.click("choose");
    assert!(bench.cx.did_prompt_for_paths());
    // Cancelarlo no cambia nada, y se puede volver a abrir.
    bench.cx.simulate_path_prompt_response(|options| {
        assert!(options.directories && !options.files && !options.multiple);
        None
    });
    bench.cx.run_until_parked();
    assert_eq!((bench.folder(), bench.shown().error), (String::new(), None));
    bench.click("choose");
    bench.click("choose");
    let picked = PathBuf::from("/nueva");
    let answer = picked.clone();
    (bench.cx).simulate_path_prompt_response(|_| Some(vec![answer]));
    bench.cx.run_until_parked();
    assert!(!bench.cx.did_prompt_for_paths());
    assert_eq!(bench.folder(), "/nueva");
    assert_eq!(bench.sent(), [SessionCommand::LookAt { folder: picked }]);

    // Si no se puede abrir lo dice, y se puede escribir.
    bench.update(|new, window, cx| new.on_picked(None, window, cx));
    let error = bench.shown().error.unwrap();
    assert!(
        error.starts_with("No se ha podido abrir el cuadro del sistema"),
        "{error}"
    );
    assert_eq!(bench.focused(), "carpeta");
    // Con el cuadro ya cerrado, el foco es de otro.
    bench.stroke("escape");
    bench.update(|new, window, cx| new.on_picked(None, window, cx));
    assert_eq!((bench.is_open(), bench.focused()), (false, "terminal"));
}

/// Con sesiones, un menú con sus carpetas y, al final, otra.
#[gpui::test]
fn elegir_ofrece_las_carpetas_de_las_sesiones(cx: &mut TestAppContext) {
    let mut bench = Bench::ready(cx);
    bench.photo(photo([
        session(1, "/a/web", IDLE),
        session(2, "/b/web", IDLE),
    ]));
    // Es del kit, y sus opciones no tienen nombre: se cuentan con las flechas.
    let choose = |bench: &mut Bench, down: usize| {
        bench.update(|new, window, cx| new.buttons.choose.clone().focus(window, cx));
        bench.stroke("enter");
        bench.rest();
        for _ in 0..down {
            bench.stroke("down");
        }
        bench.stroke("enter");
        bench.rest();
    };
    choose(&mut bench, 1);
    assert_eq!(bench.folder(), "/b/web");
    assert_eq!((bench.is_open(), bench.focused()), (true, "elegir"));
    choose(&mut bench, 2);
    assert_eq!(bench.folder(), "/a/web");
    choose(&mut bench, 3);
    assert!(bench.cx.did_prompt_for_paths());

    // Escape quita el menú, y no el cuadro.
    (bench.cx).simulate_path_prompt_response(|_| None);
    bench.stroke("enter");
    bench.rest();
    bench.stroke("escape");
    bench.rest();
    assert_eq!((bench.is_open(), bench.focused()), (true, "elegir"));
    bench.stroke("escape");
    assert!(!bench.is_open());
}

/// Las ramas se despliegan y se eligen con el teclado, sin crear ni cerrar nada.
#[gpui::test]
fn la_rama_se_elige_con_el_teclado(cx: &mut TestAppContext) {
    let mut bench = Bench::ready(cx);
    bench.update(|new, window, cx| new.branch.focus_handle(cx).focus(window, cx));
    bench.stroke("enter");
    bench.rest();
    bench.write("dev");
    bench.rest();
    bench.stroke("enter");
    bench.rest();
    assert_eq!((bench.is_open(), bench.focused()), (true, "rama"));
    let chosen = bench.update(|new, _, _| new.choice.from.clone());
    assert_eq!(chosen.as_deref(), Some("refs/heads/dev"));
    assert_eq!(bench.sent(), []);
    // Escape cierra la lista, y no el cuadro.
    bench.stroke("enter");
    bench.rest();
    bench.stroke("escape");
    bench.rest();
    assert_eq!((bench.is_open(), bench.focused()), (true, "rama"));
}

/// Lo que llega con el cuadro abierto no cambia lo elegido: se dice, y lo decide el usuario.
#[gpui::test]
fn lo_que_llega_no_elige_por_el_usuario(cx: &mut TestAppContext) {
    let mut bench = Bench::ready(cx);
    let mut agents = three();
    agents[0].found = Err(DetectError::NotInstalled);
    bench.agents(agents);
    assert_eq!(bench.shown().agent, Some(0));
    let blocked = bench.blocked();
    let text = "Claude Code no se puede usar. Elige otro.";
    assert_eq!(blocked.as_deref(), Some(text));
    bench.stroke("enter");
    assert_eq!((bench.sent(), bench.focused()), (vec![], "agente"));
    bench.agents(three());
    assert_eq!(bench.blocked(), None);

    // Con otros ajustes la orden puede ser otra: hasta que se sabe cuál, no se crea.
    let loaded = settings("[agents.claude-code]\nargs = [\"--model\", \"opus\"]\n");
    let loaded = Arc::new(loaded);
    bench.event(Event::Settings(Arc::clone(&loaded)));
    let asked = SessionCommand::LookAt {
        folder: "/web".into(),
    };
    assert_eq!(bench.sent(), [asked]);
    assert_eq!(bench.shown().runs.len(), 1);
    assert_eq!(bench.blocked().as_deref(), Some("Mirando la carpeta…"));
    let mut info = repository(&[]);
    info.prepare = Some("npm install".to_owned());
    bench.looked("/web", info);
    assert_eq!(bench.shown().runs[0].text, "npm install");
    assert!(bench.bounds("run-0").is_some());
    assert_eq!(bench.blocked(), None);
    bench.event(Event::Settings(loaded));
    assert_eq!(bench.sent(), []);
}

/// Si los agentes llegan antes que la foto, se espera a saber cuál fue el último.
#[gpui::test]
fn el_de_la_ultima_vez_gana_al_primero(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx);
    bench.open();
    bench.agents(three());
    assert_eq!(bench.shown().agent, None);
    bench.photo(Sessions::default());
    assert_eq!(bench.shown().agent, None);
    let mut last = session(1, "/web", IDLE);
    last.agent = AgentId::new("codex").unwrap();
    bench.photo(photo([last]));
    assert_eq!(bench.shown().agent, Some(1));

    // La primera vez no hay ninguno: el primero que se pueda usar.
    let cx = &mut TestAppContext::build(bench.cx.dispatcher.clone(), None);
    let mut bench = Bench::new(cx);
    bench.open_with([]);
    let mut agents = three();
    agents[0].found = Err(DetectError::NotInstalled);
    bench.agents(agents);
    assert_eq!(bench.shown().agent, Some(1));
}

/// Mientras se crea no se puede cambiar nada, ni con el ratón ni con las flechas.
#[gpui::test]
fn mientras_se_crea_no_se_cambia_nada(cx: &mut TestAppContext) {
    let mut bench = Bench::ready(cx);
    bench.stroke("enter");
    bench.rest();
    let before = bench.shown();
    for name in ["agents-list-1", "places-list-1", "choose"] {
        bench.click(name);
    }
    bench.rest();
    assert_eq!(bench.shown(), before);
    assert!(!bench.cx.did_prompt_for_paths());
    bench.update(|new, window, cx| new.agents.focus.clone().focus(window, cx));
    bench.stroke("down");
    assert_eq!(bench.shown(), before);
    // Y Escape sigue cerrando.
    bench.stroke("escape");
    assert!(!bench.is_open());
}

/// Lo primero que llega son los ajustes de ahora, y con ellos contesta ya lo que se ha
/// preguntado: no hace falta preguntarlo dos veces.
#[gpui::test]
fn los_ajustes_de_ahora_no_repiten_la_pregunta(cx: &mut TestAppContext) {
    let mut bench = Bench::ready(cx);
    bench.stroke("escape");
    bench.open();
    let look = SessionCommand::LookAt {
        folder: "/web".into(),
    };
    let asked = [SessionCommand::Load, SessionCommand::FindAgents, look];
    assert_eq!(bench.sent(), asked);
    let loaded = settings("[agents.claude-code]\nargs = [\"--model\", \"opus\"]\n");
    bench.event(Event::Settings(Arc::new(loaded)));
    bench.looked("/web", repository(&[]));
    assert_eq!((bench.sent(), bench.blocked()), (vec![], None));
}

/// Elegir una carpeta deja de esperar a la que se estaba escribiendo.
#[gpui::test]
fn elegirla_gana_a_lo_que_se_estaba_escribiendo(cx: &mut TestAppContext) {
    let mut bench = Bench::ready(cx);
    bench.update(|new, window, cx| {
        new.folder.update(cx, |folder, cx| folder.focus(window, cx));
    });
    bench.write("/a");
    bench.update(|new, window, cx| new.pick_folder("/b".into(), window, cx));
    let folder = PathBuf::from("/b");
    assert_eq!(bench.sent(), [SessionCommand::LookAt { folder }]);
    bench.looked("/b", repository(&[]));
    bench.wait(motion::DELAY_TOOLTIP);
    assert_eq!((bench.sent(), bench.blocked()), (vec![], None));
}

/// En Windows, si se suelta antes la de mayúsculas, baja «?» y sube «'». No se puede quedar por
/// apretada: el cuadro no se iría nunca.
#[gpui::test]
fn una_tecla_puede_subir_con_otro_nombre(cx: &mut TestAppContext) {
    let mut bench = Bench::ready(cx);
    let create = |bench: &mut Bench, number: u64, during: &dyn Fn(&mut Bench)| {
        bench.stroke("enter");
        assert_eq!(bench.order().id, id(number));
        during(bench);
        bench.photo(photo(going(number, IDLE)));
        bench.created(number, Created::default());
        bench.gone_to()
    };
    let gone = create(&mut bench, 100, &|bench| {
        bench.key("?", false);
        bench.release("'");
    });
    assert_eq!(gone, [(100, "terminal")]);

    // Soltar una de antes no suelta la última, que es la que se repite.
    let again = |bench: &mut Bench| {
        bench.open();
        bench.looked("/web", repository(&[]));
        bench.sent();
    };
    again(&mut bench);
    let gone = create(&mut bench, 101, &|bench| {
        bench.key("a", false);
        bench.key("b", false);
        bench.release("a");
    });
    assert_eq!(gone, []);
    bench.release("b");
    assert_eq!(bench.gone_to(), [(101, "terminal")]);

    // Intro no cambia de nombre: lo que suba mientras es de otra, y él sigue apretado.
    again(&mut bench);
    bench.key("?", false);
    bench.key("enter", false);
    bench.release("'");
    assert_eq!(bench.sent(), []);
    bench.release("enter");
    assert_eq!(bench.order().id, id(102));
}

/// De una que se suelta con Cmd apretado macOS no dice nada. Al pulsar «Crear» se olvida.
#[gpui::test]
fn una_tecla_que_no_se_sabe_que_se_ha_soltado_no_lo_para(cx: &mut TestAppContext) {
    let mut bench = Bench::ready(cx);
    bench.key("v", false);
    bench.click("create");
    bench.photo(photo(going(100, IDLE)));
    bench.created(100, Created::default());
    assert_eq!(bench.gone_to(), [(100, "terminal")]);

    // Y la de después cuenta por las dos, aunque sea la misma.
    bench.open();
    bench.looked("/web", repository(&[]));
    bench.key("v", false);
    bench.stroke("enter");
    bench.key("v", false);
    bench.stroke("v");
    bench.photo(photo(going(101, IDLE)));
    bench.created(101, Created::default());
    assert_eq!(bench.gone_to(), [(101, "terminal")]);
}

/// En una carpeta sin git no se podía elegir otra cosa: al pasar a un repositorio, lo de serie.
#[gpui::test]
fn lo_que_fue_obligado_no_vale_para_otra_carpeta(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx);
    let mut last = session(1, "/suelta", IDLE);
    last.own_folder = false;
    last.folder = Some("/suelta".into());
    bench.open_with([last]);
    bench.agents(three());
    bench.looked("/suelta", loose_folder());
    assert_eq!(bench.shown().place, Some(1));
    bench.update(|new, window, cx| new.pick_folder("/web".into(), window, cx));
    bench.looked("/web", repository(&[]));
    assert_eq!(bench.shown().place, Some(0));
    bench.sent();
    bench.stroke("enter");
    assert!(bench.order().worktree);
}

/// Lo que falta no se arregla pulsando «Crear», que está apagado.
#[gpui::test]
fn crear_esta_apagado_si_falta_algo(cx: &mut TestAppContext) {
    let mut bench = Bench::ready(cx);
    bench.update(|new, window, cx| new.pick_folder(PathBuf::new(), window, cx));
    bench.click("create");
    assert_eq!((bench.sent(), bench.focused()), (vec![], "nombre"));
}

/// Mientras se mira la carpeta, volver a pedirlo no apunta otra pregunta.
#[gpui::test]
fn volver_a_mirar_se_apaga_mientras_mira(cx: &mut TestAppContext) {
    let mut bench = Bench::ready(cx);
    let mut unknown = loose_folder();
    unknown.problem = Some(no_git());
    bench.update(NewSession::look_again);
    bench.looked("/web", unknown.clone());
    bench.rest();
    bench.sent();
    let asked = SessionCommand::LookAt {
        folder: "/web".into(),
    };
    bench.click("look-again");
    bench.click("look-again");
    assert_eq!(bench.sent(), [asked]);
    bench.looked("/web", unknown);
    assert_eq!(bench.sent(), []);
}

/// Si el foco no lo tiene nadie, se lo queda el cuadro: sin él no se oiría el teclado.
#[gpui::test]
fn si_no_lo_tiene_nadie_el_foco_vuelve(cx: &mut TestAppContext) {
    let mut bench = Bench::ready(cx);
    bench.update(|_, window, cx| window.blur(cx));
    bench.rest();
    assert_eq!((bench.is_open(), bench.focused()), (true, "cuadro"));
}

/// Al abrirlo otra vez se ve desde el principio.
#[gpui::test]
fn se_abre_por_arriba(cx: &mut TestAppContext) {
    let mut bench = Bench::ready(cx);
    bench.cx.simulate_resize(size(px(640.), px(480.)));
    let top = |bench: &mut Bench| bench.update(|new, _, _| new.scroll.offset().y);
    for _ in 0..4 {
        bench.stroke("tab");
    }
    bench.rest();
    assert!(top(&mut bench) < Pixels::ZERO);
    bench.stroke("escape");
    bench.rest();
    bench.open();
    assert_eq!(top(&mut bench), Pixels::ZERO);
}
