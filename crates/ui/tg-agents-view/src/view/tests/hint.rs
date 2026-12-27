//! Quedarse quieto con el teclado es como dejar el ratón encima.

use super::*;

#[gpui::test]
fn al_quedarse_quieto_con_el_teclado_sale_lo_del_raton(cx: &mut TestAppContext) {
    let failed =
        tg_core::session::Stopped::Failed(tg_core::session::SessionError::NoFolder("/a/b".into()));
    let mut bench = Bench::with(cx, many(2));
    bench.change(|photo| photo.list[1] = session(2, "/a/web", Phase::Stopped(failed)));
    bench.focus_bar();
    assert!(bench.hint().is_none(), "no ha sido con el teclado");
    bench.press("down");
    bench.wait(motion::DELAY_TOOLTIP / 2);
    assert!(bench.hint().is_none());
    bench.wait(motion::DELAY_TOOLTIP / 2);
    // Al lado de la barra y a la altura de su fila, con una línea por cosa.
    let (hint, row) = (bench.hint().unwrap(), bench.find("session-2"));
    assert!(hint.right() <= bench.find("agents").left(), "{hint:?}");
    assert_eq!(hint.top(), row.top());
    let lines = bench.update(|bar, _, _| bar.tip(&RowId::Session(id(2))));
    assert_eq!(lines[2], "No existe la carpeta «/a/b»");
    assert_eq!(bench.text_colors("hint").len(), lines.len());
    // Y no cuesta nada tenerlo ahí. Si cambia lo que dice, se pone al día.
    bench.painted();
    bench.wait(Duration::from_secs(60 * 60));
    assert_eq!(bench.painted()[0], 0);
    bench.change(|photo| photo.list[1].git.problem = Some("sin git".to_owned()));
    assert_eq!(bench.text_colors("hint").len(), lines.len() + 1);

    // Al moverse se quita, y se vuelve a esperar.
    bench.press("up");
    assert!(bench.hint().is_none());
    bench.wait(motion::DELAY_TOOLTIP);
    assert_eq!(bench.hint().unwrap().top(), bench.find("session-1").top());
    // Con Esc se quita, y no vuelve hasta que se mueva.
    bench.press("escape");
    assert!(bench.hint().is_none());
    bench.wait(motion::DELAY_TOOLTIP);
    assert!(bench.hint().is_none());

    // Con el ratón, sale donde esté el ratón; y con un menú o en otro sitio, nada.
    let away = bench.find("terminal").center();
    let mouse = move |bench: &mut Bench| {
        bench.cx.simulate_mouse_move(away, None, Modifiers::none());
        bench.cx.run_until_parked();
    };
    type Leave = dyn Fn(&mut Bench);
    let steps: [(&str, &Leave); 4] = [
        ("otra app", &|bench| {
            bench.cx.deactivate_window();
            bench.cx.run_until_parked();
        }),
        ("el ratón", &mouse),
        ("un menú", &|bench| bench.press("menu")),
        ("otro sitio", &|bench| bench.focus_terminal()),
    ];
    for (what, leave) in steps {
        bench.focus_bar();
        bench.press("home down");
        bench.wait(motion::DELAY_TOOLTIP);
        assert!(bench.hint().is_some(), "{what}");
        leave(&mut bench);
        assert!(bench.hint().is_none(), "{what}");
        bench.wait(motion::DELAY_TOOLTIP);
        assert!(bench.hint().is_none(), "{what}");
        bench.press("escape");
        bench.cx.update(|window, _| window.activate_window());
        bench.cx.run_until_parked();
    }
}

/// Lo demás que solo se sabía con el ratón: qué es lo plegado, y qué es el «+».
#[gpui::test]
fn lo_plegado_y_el_mas_tambien_se_cuentan(cx: &mut TestAppContext) {
    let archived = SessionInfo {
        archived: true,
        ..session(2, "/a", CLOSED)
    };
    let mut bench = Bench::with(cx, [session(1, "/a", IDLE), archived]);
    bench.focus_bar();
    bench.press("end");
    bench.wait(motion::DELAY_TOOLTIP);
    assert_eq!(bench.hint().unwrap().top(), bench.find("archived").top());
    assert!(!bench.text_colors("hint").is_empty());
    bench.press("tab");
    assert_eq!(bench.focused(), "nueva");
    assert!(bench.hint().is_none());
    bench.wait(motion::DELAY_TOOLTIP);
    let header = bench.find("agents").top();
    assert_eq!(bench.hint().unwrap().top(), header);
    assert_eq!(bench.text_colors("hint").len(), 1);
}

/// En la ventana más pequeña cabe en lo que deja la barra, y no la tapa ni se sale por abajo.
#[gpui::test]
fn lo_que_sale_con_el_teclado_no_tapa_la_barra(cx: &mut TestAppContext) {
    let long = many(9).into_iter().map(|one| SessionInfo {
        name: "Arreglar el menú de la ventana ".repeat(6),
        ..one
    });
    let mut bench = Bench::with(cx, long);
    let window = bench.cx.window_handle();
    let size = gpui::size(px(640.), px(392.));
    bench.cx.simulate_window_resize(window, size);
    for width in [200., 260., 300.] {
        bench.width(px(width));
        bench.focus_terminal();
        bench.focus_bar();
        bench.press("end");
        bench.wait(motion::DELAY_TOOLTIP);
        let (hint, bar) = (bench.hint().unwrap(), bench.find("agents"));
        assert!(hint.left() >= Pixels::ZERO, "{width}: {hint:?}");
        assert!(hint.right() <= bar.left(), "{width}: {hint:?}");
        assert!(hint.bottom() <= bar.bottom(), "{width}: {hint:?}");
    }
}
