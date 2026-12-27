//! Crear una: lo que se manda, cómo acaba, y lo que pasa si se cierra antes.

use super::*;

/// Con lo de la última vez ya puesto, crear otra igual es escribir el nombre e Intro.
#[gpui::test]
fn el_nombre_e_intro_crean_otra_igual(cx: &mut TestAppContext) {
    let mut bench = Bench::ready(cx);
    assert_eq!((bench.focused(), bench.folder()), ("nombre", "/web".into()));
    bench.write("Arreglar el menú");
    bench.stroke("enter");
    let order = Order {
        id: id(100),
        agent: claude(),
        name: "Arreglar el menú".to_owned(),
        folder: "/web".into(),
        worktree: true,
        // La que se enseña, por su nombre: la de la carpeta puede cambiar mientras tanto.
        from: Some("refs/heads/main".to_owned()),
    };
    assert_eq!(bench.order(), order);
    assert_eq!(bench.shown().progress.as_deref(), Some("Creando…"));
    assert_eq!(bench.focused(), "cuadro");
    bench.photo(photo(going(100, Phase::Creating)));
    let progress = "Preparando su carpeta…";
    assert_eq!(bench.shown().progress.as_deref(), Some(progress));
    bench.photo(photo(going(100, Phase::Starting)));
    let said = bench.update(|new, _, _| new.state_text()).unwrap();
    assert!(said.starts_with("Lanzando Claude Code…"), "{said}");
    assert!(said.contains("Si cierras, se sigue creando"), "{said}");
    assert_eq!((bench.gone_to(), bench.is_open()), (vec![], true));

    // Se va cuando está creada, con el cuadro ya cerrado y el foco devuelto.
    bench.photo(photo(going(100, IDLE)));
    bench.created(100, Created::default());
    assert_eq!(bench.gone_to(), [(100, "terminal")]);
    assert_eq!((bench.is_open(), bench.listening.get()), (false, 0));

    // La siguiente empieza con lo mismo y sin nombre.
    bench.open();
    assert_eq!((bench.name(), bench.focused()), (String::new(), "nombre"));
    bench.looked("/web", repository(&[]));
    bench.sent();
    bench.stroke("enter");
    let next = bench.order();
    assert_eq!(
        (next.id, next.agent, next.worktree),
        (id(101), claude(), true)
    );
}

/// En blanco se manda en blanco, y el núcleo le pone el de la carpeta.
#[gpui::test]
fn el_nombre_se_manda_limpio(cx: &mut TestAppContext) {
    let mut bench = Bench::ready(cx);
    let long = "ñ".repeat(300);
    for (written, name) in [
        ("", ""),
        ("\u{200B}\u{202E}", ""),
        ("  dos   palabras ", "dos palabras"),
        (long.as_str(), long.as_str()),
    ] {
        bench.update(|new, window, cx| {
            new.name.update(cx, |name, cx| {
                name.set_value(written.to_owned(), window, cx)
            });
        });
        bench.stroke("enter");
        let order = bench.order();
        assert_eq!(order.name, name);
        bench.failed(Request::CreateSession(order.id), "no");
    }
}

/// Lo que se elige es lo que se manda.
#[gpui::test]
fn se_manda_lo_elegido(cx: &mut TestAppContext) {
    let mut bench = Bench::ready(cx);
    bench.click("agents-list-1");
    bench.update(|new, _, cx| {
        let value = Some("refs/heads/dev".to_owned());
        new.branch
            .update(cx, |_, cx| cx.emit(SelectEvent::Confirm(Some(value))));
    });
    bench.click("create");
    let order = bench.order();
    assert_eq!(order.agent.as_str(), "codex");
    assert_eq!(order.from.as_deref(), Some("refs/heads/dev"));
    bench.failed(Request::CreateSession(order.id), "no");

    // En la carpeta del proyecto no sale de ninguna rama.
    bench.click("places-list-1");
    assert!(bench.bounds("branch").is_none());
    bench.click("create");
    let order = bench.order();
    assert_eq!((order.worktree, order.from), (false, None));
}

/// La foto llega antes que el error: mientras tanto se está creando, y otro Intro no pide otra
/// con el mismo número.
#[gpui::test]
fn un_error_no_borra_nada(cx: &mut TestAppContext) {
    let mut bench = Bench::ready(cx);
    bench.write("Arreglar");
    bench.stroke("enter");
    assert_eq!(bench.order().id, id(100));
    bench.photo(photo(going(100, Phase::Creating)));
    bench.photo(photo([session(1, "/web", IDLE)]));
    assert!(bench.shown().is_creating());
    bench.stroke("enter");
    assert_eq!(bench.sent(), []);
    let why = "el repositorio todavía no tiene\nningún commit";
    bench.failed(Request::CreateSession(id(100)), why);
    let error = "El repositorio todavía no tiene ningún commit.";
    assert_eq!(bench.shown().error.as_deref(), Some(error));
    assert!(bench.bounds("error").is_some());
    assert_eq!(
        (bench.focused(), bench.name()),
        ("nombre", "Arreglar".into())
    );

    // Se vuelve a pedir con el mismo número: así el aviso de la ventana se quita solo.
    bench.stroke("enter");
    let order = bench.order();
    assert_eq!((order.id, &*order.name), (id(100), "Arreglar"));
    assert_eq!(bench.shown().error, None);
    bench.failed(Request::CreateSession(id(100)), why);
    // Al elegir otra cosa ya no viene a cuento. Escribiendo el nombre, sigue.
    bench.write("lo");
    assert!(bench.shown().error.is_some());
    bench.click("agents-list-1");
    assert_eq!(bench.shown().error, None);
    // Si ese número ya lo tiene una, va con otro.
    bench.photo(photo(going(100, IDLE)));
    bench.stroke("enter");
    assert_eq!(bench.order().id, id(101));
    bench.failed(Request::CreateSession(id(101)), why);
    bench.click("agents-list-0");
    // El error de otra no es de aquí.
    bench.failed(Request::CreateSession(id(7)), "no");
    assert_eq!(bench.shown().error, None);
}

/// Con avisos se queda y los cuenta, con el foco en ir.
#[gpui::test]
fn con_avisos_los_cuenta_antes_de_ir(cx: &mut TestAppContext) {
    let mut bench = Bench::ready(cx);
    bench.stroke("enter");
    bench.photo(photo(going(100, IDLE)));
    let mut created = warned();
    created.prepared = Some(Prepared {
        end: PrepareEnd::Failed(Some(1)),
        output: "\x1b[31mnpm ERR!\x1b[0m\r\n".to_owned(),
    });
    bench.created(100, created);
    bench.rest();
    assert_eq!((bench.gone_to(), bench.focused()), (vec![], "ir"));
    assert!(bench.bounds("form").is_none());
    let screen = bench.update(|new, _, _| new.screen.clone());
    let Screen::News(news) = screen else {
        panic!("no los cuenta")
    };
    assert_eq!(
        (news.warnings.len(), news.output),
        (2, vec!["npm ERR!".to_owned()])
    );
    assert!(bench.bounds("output").is_some());
    let title = bench.update(|new, _, _| new.title());
    assert_eq!(title, "Sesión creada, con avisos");
    // Nada apretado: Intro lo pulsa al soltarlo.
    bench.key("enter", false);
    assert_eq!(bench.gone_to(), []);
    bench.release("enter");
    assert_eq!(bench.gone_to(), [(100, "terminal")]);
    assert_eq!((bench.is_open(), bench.listening.get()), (false, 0));

    // El mismo aviso del mismo proyecto no vuelve a parar.
    bench.open();
    bench.looked("/web", repository(&[]));
    bench.sent();
    bench.stroke("enter");
    bench.photo(photo(going(101, IDLE)));
    bench.created(101, warned());
    assert_eq!(bench.gone_to(), [(101, "terminal")]);
}

/// Está creada, porque en su carpeta ya había algo, pero no hay agente.
#[gpui::test]
fn si_el_agente_no_arranca_es_lo_primero(cx: &mut TestAppContext) {
    let mut bench = Bench::ready(cx);
    bench.stroke("enter");
    let why = SessionError::Terminal("no hay memoria".to_owned());
    let phase = Phase::Stopped(Stopped::Failed(why));
    bench.photo(photo(going(100, phase)));
    bench.created(100, Created::default());
    let title = bench.update(|new, _, _| new.title());
    assert_eq!(title, "El agente no ha arrancado");
    // Escape se queda donde estaba.
    bench.stroke("escape");
    assert_eq!((bench.gone_to(), bench.focused()), (vec![], "terminal"));
}

/// Cerrarlo no la para. Lo que haya que contar sale en la barra, sin quitarle el teclado a nadie.
#[gpui::test]
fn la_que_sigue_con_el_cuadro_cerrado_avisa_en_la_barra(cx: &mut TestAppContext) {
    let mut bench = Bench::ready(cx);
    bench.write("Arreglar");
    bench.stroke("enter");
    bench.sent();
    bench.click("close");
    assert_eq!((bench.is_open(), bench.focused()), (false, "terminal"));
    assert_eq!(bench.listening.get(), 1);
    bench.photo(photo(going(100, Phase::Creating)));

    // Mientras, se puede pedir otra: el formulario está limpio y es otro número.
    bench.open();
    assert_eq!(
        (bench.name(), bench.shown().progress),
        (String::new(), None)
    );
    bench.looked("/web", repository(&[]));
    bench.write("Otra");
    bench.sent();
    bench.photo(photo(going(100, IDLE)));
    bench.created(100, warned());
    // Ni se cierra, ni se va a ella, ni cambia lo que se está escribiendo.
    assert_eq!((bench.gone_to(), bench.is_open()), (vec![], true));
    assert_eq!((bench.name(), bench.focused()), ("Otra".into(), "nombre"));
    bench.stroke("escape");
    bench.rest();
    assert_eq!(bench.listening.get(), 0);

    let untold = bench.find("untold");
    assert!(bench.find("agents").contains(&untold.center()));
    bench.click("show");
    bench.rest();
    assert_eq!((bench.is_open(), bench.focused()), (true, "ir"));
    assert!(bench.bounds("untold").is_none());
    assert!(bench.bounds("news").is_some());
    bench.click("go");
    assert_eq!(bench.gone_to(), [(100, "terminal")]);
    assert!(!bench.is_open());
    // Lo que se había escrito para la otra sigue ahí.
    bench.open();
    assert_eq!(bench.name(), "Otra");
}

/// Si falla con el cuadro cerrado, su nombre queda puesto para la próxima vez.
#[gpui::test]
fn la_que_falla_con_el_cuadro_cerrado_no_pierde_su_nombre(cx: &mut TestAppContext) {
    let mut bench = Bench::ready(cx);
    bench.write("Arreglar");
    bench.stroke("enter");
    bench.photo(photo(going(100, Phase::Creating)));
    bench.stroke("escape");
    bench.sent();
    // Deja de estar, y el error llega después.
    bench.photo(photo([session(1, "/web", IDLE)]));
    bench.wait(Duration::from_secs(1));
    bench.failed(Request::CreateSession(id(100)), "no");
    assert_eq!((bench.is_open(), bench.listening.get()), (false, 0));
    bench.open();
    assert_eq!(bench.name(), "Arreglar");
    bench.looked("/web", repository(&[]));
    bench.sent();
    bench.stroke("enter");
    assert_eq!(bench.order().id, id(100));

    // Con el cuadro abierto otra vez no se escribe nada debajo de los dedos.
    bench.stroke("escape");
    bench.open();
    assert_eq!(bench.name(), "");
    bench.failed(Request::CreateSession(id(100)), "no");
    assert_eq!((bench.name(), bench.shown().error), (String::new(), None));
}

/// La que para el usuario desde la barra no la contesta nadie: se la deja de esperar.
#[gpui::test]
fn la_que_se_para_no_deja_escuchando_para_siempre(cx: &mut TestAppContext) {
    let mut bench = Bench::ready(cx);
    bench.stroke("enter");
    bench.stroke("escape");
    // Todavía no había salido en ninguna foto.
    bench.photo(photo([session(1, "/web", IDLE)]));
    bench.wait(FORGET);
    assert_eq!(bench.listening.get(), 1);
    bench.photo(photo(going(100, Phase::Creating)));
    bench.photo(photo([session(1, "/web", IDLE)]));
    bench.wait(FORGET - FRAME);
    assert_eq!(bench.listening.get(), 1);
    bench.wait(FRAME);
    assert_eq!(bench.listening.get(), 0);
}

/// Si se cae quien las lleva no hay nada que esperar.
#[gpui::test]
fn si_se_cae_quien_las_lleva_lo_dice(cx: &mut TestAppContext) {
    let mut bench = Bench::ready(cx);
    // Con una pregunta sin contestar, que ya no se contestará.
    bench.stroke("enter");
    bench.update(NewSession::look_again);
    bench.failed(Request::LoadSessions, "ha fallado");
    let blocked = bench.blocked().unwrap();
    assert!(blocked.starts_with("Las sesiones han dejado de funcionar."));
    assert!(!bench.shown().is_creating());
    bench.sent();
    bench.stroke("enter");
    assert_eq!(bench.sent(), []);
    // Si a pesar de todo llega otra foto, vale ella.
    bench.photo(photo([session(1, "/web", IDLE)]));
    bench.update(NewSession::look_again);
    let folder = "/web".into();
    assert_eq!(bench.sent(), [SessionCommand::LookAt { folder }]);
    bench.looked("/web", repository(&[]));
    assert_eq!(bench.blocked(), None);

    bench.event(Event::Stopped);
    assert!(!bench.is_open());
}

/// Con respuestas perdidas se vuelve a preguntar, y de la que no se sabe cómo acabó se dice.
#[gpui::test]
fn si_se_pierden_respuestas_se_vuelve_a_preguntar(cx: &mut TestAppContext) {
    let mut bench = Bench::ready(cx);
    let asked = [
        SessionCommand::LookAt {
            folder: "/web".into(),
        },
        SessionCommand::FindAgents,
    ];
    bench.event(Event::Lost(3));
    assert_eq!(bench.sent(), asked);
    bench.looked("/web", repository(&[]));
    bench.stroke("enter");
    bench.sent();
    // Esta sigue en marcha.
    bench.photo(photo(going(100, Phase::Creating)));
    bench.event(Event::Lost(3));
    assert!(bench.shown().is_creating());
    bench.photo(photo(going(100, IDLE)));
    bench.event(Event::Lost(3));
    let error = bench.shown().error.unwrap();
    assert!(error.starts_with("No se sabe cómo ha acabado"), "{error}");
    // Puede que esté: la siguiente lleva otro número.
    bench.looked("/web", repository(&[]));
    bench.sent();
    bench.stroke("enter");
    assert_eq!(bench.order().id, id(101));
}

/// Con respuestas perdidas, la que seguía con el cuadro cerrado y ya ha acabado no va a decir nada.
#[gpui::test]
fn si_se_pierden_respuestas_no_se_espera_a_las_que_han_acabado(cx: &mut TestAppContext) {
    let mut bench = Bench::ready(cx);
    bench.stroke("enter");
    bench.stroke("escape");
    bench.photo(photo(going(100, Phase::Creating)));
    bench.event(Event::Lost(1));
    assert_eq!(bench.listening.get(), 1);
    bench.photo(photo(going(100, IDLE)));
    bench.event(Event::Lost(1));
    assert_eq!(bench.listening.get(), 0);
}

/// La que ya está creada ya ha dicho lo que tenía que decir: cerrar antes de soltar la tecla no
/// deja a nadie escuchando, ni lleva a ella después.
#[gpui::test]
fn cerrar_con_la_sesion_ya_creada_no_la_espera(cx: &mut TestAppContext) {
    let mut bench = Bench::ready(cx);
    bench.stroke("enter");
    bench.key("a", false);
    bench.photo(photo(going(100, IDLE)));
    bench.created(100, Created::default());
    // Ni que se pierdan otras respuestas la hace dudosa.
    bench.event(Event::Lost(1));
    assert_eq!(bench.shown().error, None);
    bench.click("close");
    assert_eq!((bench.is_open(), bench.listening.get()), (false, 0));
    bench.release("a");
    bench.open();
    bench.stroke("b");
    assert_eq!((bench.gone_to(), bench.is_open()), (vec![], true));
    assert_eq!(
        (bench.name(), bench.shown().progress),
        (String::new(), None)
    );
}

/// Lo que falla con el cuadro cerrado vuelve entero, de una en una y con su motivo: no se puede
/// crear en la carpeta que se haya puesto después para otra.
#[gpui::test]
fn las_que_fallan_con_el_cuadro_cerrado_vuelven_enteras(cx: &mut TestAppContext) {
    let mut bench = Bench::ready(cx);
    bench.write("Uno");
    bench.click("places-list-1");
    bench.stroke("enter");
    bench.stroke("escape");
    bench.open();
    bench.update(|new, window, cx| new.pick_folder("/otra".into(), window, cx));
    bench.looked("/otra", repository(&[]));
    bench.click("agents-list-1");
    bench.click("places-list-0");
    bench.update(|new, window, cx| new.name.update(cx, |name, cx| name.focus(window, cx)));
    bench.write("Dos");
    bench.stroke("enter");
    bench.stroke("escape");
    let orders = bench
        .sent()
        .into_iter()
        .filter_map(|command| match command {
            SessionCommand::Create(order) => Some(order),
            _ => None,
        });
    let orders: Vec<_> = orders.collect();
    assert_eq!(orders.len(), 2);
    for order in &orders {
        let why = format!("no se ha podido con {}", order.name);
        bench.failed(Request::CreateSession(order.id), &why);
    }
    assert_eq!(bench.listening.get(), 0);
    for order in orders {
        bench.open();
        let why = format!("No se ha podido con {}.", order.name);
        assert_eq!(bench.shown().error, Some(why));
        let folder = order.folder.display().to_string();
        assert_eq!(
            (bench.name(), bench.folder()),
            (order.name.clone(), folder.clone())
        );
        bench.looked(&folder, repository(&[]));
        bench.sent();
        bench.stroke("enter");
        assert_eq!(bench.order(), order);
        bench.stroke("escape");
    }
    bench.open();
    assert_eq!((bench.name(), bench.shown().error), (String::new(), None));
}

/// Lo que se está escribiendo no se cambia por una que falló: espera a que el nombre esté libre.
#[gpui::test]
fn lo_escrito_gana_a_lo_que_fallo(cx: &mut TestAppContext) {
    let mut bench = Bench::ready(cx);
    bench.write("Uno");
    bench.stroke("enter");
    bench.stroke("escape");
    bench.open();
    bench.write("Dos");
    bench.failed(Request::CreateSession(id(100)), "no");
    bench.stroke("escape");
    bench.open();
    assert_eq!((bench.name(), bench.shown().error), ("Dos".into(), None));
    bench.looked("/web", repository(&[]));
    bench.sent();
    bench.stroke("enter");
    assert_eq!(bench.order().id, id(101));
    bench.stroke("escape");
    bench.open();
    assert_eq!(bench.name(), "Uno");
}
