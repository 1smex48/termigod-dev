//! Lo que oye un lector de pantalla, y lo que sale al pasar el ratón, que es lo mismo.

use super::*;

#[gpui::test]
fn cada_fila_dice_lo_que_es(cx: &mut TestAppContext) {
    let archived = SessionInfo {
        archived: true,
        ..session(3, "/a", CLOSED)
    };
    let sessions = [
        SessionInfo {
            since: Some(time("2026-12-27T14:32:00")),
            ..session(1, "/a/web", WAITING)
        },
        session(2, "/a/zoo", IDLE),
        archived,
    ];
    let mut bench = Bench::with(cx, sessions);
    bench.focus_bar();
    bench.press("down");
    bench.rest();
    let heard = bench.update(|bar, window, cx| {
        let rows = 0..bar.rows.list.len();
        rows.map(|index| {
            let row = bar.row(index, window, cx);
            // El tipo es de `accesskit`, que aquí no se nombra: lo decide la llamada.
            let mut node = Default::default();
            row.write_a11y_info(&mut node);
            let name = node.label().or(node.value()).unwrap_or_default().to_owned();
            let set = (node.position_in_set(), node.size_of_set());
            let flags = (node.is_selected(), node.is_expanded());
            (row.a11y_role().unwrap(), name, set, flags)
        })
        .collect::<Vec<_>>()
    });
    let option = Role::ListBoxOption;
    let expected = [
        (Role::Label, "Proyecto web", (None, None), (None, None)),
        (
            option,
            "sesión 1, Claude Code, necesita respuesta, desde las 14:32",
            (Some(1), Some(3)),
            (Some(false), None),
        ),
        // Los proyectos no cuentan: no se pueden elegir.
        (Role::Label, "Proyecto zoo", (None, None), (None, None)),
        (
            option,
            "sesión 2, Claude Code, inactiva",
            (Some(2), Some(3)),
            (Some(true), None),
        ),
        (
            option,
            "Archivadas, 1",
            (Some(3), Some(3)),
            (Some(false), Some(false)),
        ),
    ];
    let expected = expected.map(|(role, name, set, flags)| (role, name.to_owned(), set, flags));
    assert_eq!(heard, expected);

    // Y además, lo que sale al pasar el ratón.
    let described = bench.update(|bar, window, cx| {
        let rows = [0, 1, 4].map(|index| bar.row(index, window, cx));
        rows.map(|row| Bench::heard(&row).2)
    });
    let start = "Espera permiso para hacer algo. Claude Code. Proyecto web, en /a/web.";
    assert_eq!(described[0], "/a/web");
    assert!(described[1].starts_with(start), "{}", described[1]);
    assert!(described[2].starts_with("Las sesiones que has apartado"));
}

/// Lo que no son filas también tiene nombre. El del «+» y los de los demás botones de GPUI Kit no
/// se pueden mirar: los pone un elemento suyo que no se ve desde aquí.
#[gpui::test]
fn cada_cosa_dice_como_se_llama(cx: &mut TestAppContext) {
    let mut bench = Bench::with(cx, [session(1, "/a", WAITING)]);
    bench.change(|photo| photo.leftovers = vec![leftover("menu", State::Ready)]);
    bench.click("folders");
    bench.update(|bar, window, cx| bar.act(Act::Stop, id(1), window, cx));
    let heard = bench.update(|bar, window, cx| {
        let look = super::super::list::Look::still();
        let more = bar.more_button(&bar.rows.list[1], &look, cx);
        let question =
            super::super::strips::question_strip(bar.asked.as_ref().unwrap(), window, cx);
        [
            Bench::heard(&bar.list(cx)),
            Bench::heard(&bar.waiting_button(cx).unwrap()),
            Bench::heard(&more),
            Bench::heard(&question),
        ]
    });
    let name = "«\u{2068}sesión 1\u{2069}»";
    let expected = [
        (Role::ListBox, "Sesiones".to_owned()),
        (Role::Button, "1 espera respuesta".to_owned()),
        (Role::Button, format!("Más acciones de {name}")),
        (
            Role::AlertDialog,
            format!("{name} espera tu respuesta. ¿La paro?"),
        ),
    ];
    assert_eq!(
        heard,
        expected.map(|(role, name)| (Some(role), name, String::new()))
    );

    // Los menús, el de una sesión y el de una carpeta.
    let folder = RowId::Folder(std::path::PathBuf::from("wt/menu"));
    for (row, name) in [(RowId::Session(id(1)), "sesión 1"), (folder, "menu")] {
        let heard = bench.update(|bar, window, cx| {
            bar.open_menu(&row, Point::default(), window, cx);
            let menu = bar.menu.as_ref().unwrap().view.clone();
            menu.update(cx, |menu, cx| {
                Bench::heard(&menu.render(window, cx).into_element())
            })
        });
        let name = format!("Acciones de «\u{2068}{name}\u{2069}»");
        assert_eq!(heard, (Some(Role::Menu), name, String::new()));
    }
}

/// La que se pone a esperar se anuncia, aunque no se esté mirando y aunque sean las mismas.
#[gpui::test]
fn la_que_se_pone_a_esperar_se_anuncia(cx: &mut TestAppContext) {
    let mut bench = Bench::with(cx, many(50));
    let said = |bench: &mut Bench| {
        let region = bench.update(|bar, _, _| bar.announced());
        (region.id(), Bench::heard(&region).1)
    };
    let quiet = said(&mut bench);
    assert_eq!(quiet.1, "");
    let wait = |number: usize| {
        move |photo: &mut Sessions| {
            for one in &mut photo.list {
                one.phase = IDLE;
            }
            photo.list[number - 1].phase = WAITING;
            photo.waiting = vec![id(number as u64)];
        }
    };
    bench.change(wait(45));
    let first = said(&mut bench);
    assert_eq!(first.1, "«\u{2068}sesión 45\u{2069}» espera respuesta");
    bench.update(|bar, _, _| bar.is_heard = |_| true);
    bench.painted();
    // Las dos están fuera de la vista, y el contador no cambia: solo se oye.
    bench.change(wait(46));
    let second = said(&mut bench);
    assert_eq!(second.1, "«\u{2068}sesión 46\u{2069}» espera respuesta");
    assert_ne!(first.0, second.0, "es otro elemento: se oye seguro");
    assert_eq!(bench.painted()[0], 1);
    // Sin nadie que lo oiga no se pinta.
    bench.update(|bar, _, _| bar.is_heard = |_| false);
    bench.change(wait(47));
    assert_eq!(bench.painted()[0], 0);
}

/// Con un lector de pantalla escuchando, también cuenta lo que solo se oye de una fila.
#[gpui::test]
fn lo_que_solo_se_oye_repinta_si_alguien_lo_oye(cx: &mut TestAppContext) {
    let mut bench = Bench::with(cx, many(50));
    bench.painted();
    let change = |number: usize, version| {
        move |photo: &mut Sessions| photo.list[number - 1].version = Some(version)
    };
    bench.change(change(1, VersionCheck::NoAnswer));
    assert_eq!(bench.painted()[0], 0);
    bench.update(|bar, _, _| bar.is_heard = |_| true);
    bench.change(change(1, VersionCheck::Unreadable));
    assert_eq!(bench.painted()[0], 1);
    // Ni lo que no cambia ni lo que no se ve.
    bench.change(|_| {});
    bench.change(change(45, VersionCheck::NoAnswer));
    assert_eq!(bench.painted()[0], 0);
}

/// Pasar el ratón enseña lo mismo que se oye, con la hora entera.
#[gpui::test]
fn al_pasar_el_raton_sale_todo(cx: &mut TestAppContext) {
    let one = SessionInfo {
        since: Some(time("2026-12-27T14:32:00")),
        ..session(1, "/a/web", WAITING)
    };
    let mut bench = Bench::with(cx, [one]);
    let row = RowId::Session(id(1));
    let lines = bench.update(|bar, _, _| bar.tip(&row));
    let when = "Necesita respuesta desde el domingo 27 de diciembre, 14:32 (hace 3 minutos)";
    assert_eq!(lines[..2], ["sesión 1", when]);
    let away = bench.find("terminal").center();
    // Lo que mide lo que sale al dejar el ratón en un sitio.
    let mut tip = |name: &str| {
        bench.cx.simulate_mouse_move(away, None, Modifiers::none());
        bench.rest();
        let at = bench.find(name).center();
        bench.cx.simulate_mouse_move(at, None, Modifiers::none());
        // El fondo de la fila ya está, y el tooltip todavía no.
        bench.wait(motion::DURATION_NORMAL);
        let before = bench.fills();
        bench.wait(motion::DELAY_TOOLTIP);
        let after = bench.fills().into_iter();
        let mut new = after.filter(|fill| !before.contains(fill));
        new.next().expect("no sale nada").1.size
    };
    // Encima del estado sale lo de la fila, y no lo suyo, que es una línea.
    let line = sizes::TEXT_SMALL.line_height;
    assert!(tip("status").height > line * lines.len() as f32);
    // Y encima de un proyecto, su ruta: los caracteres de los tests miden todos lo mismo.
    let path = "/a/web".len() as f32 * sizes::TEXT.size * 0.6;
    let project = tip("project-/a/web");
    assert!(
        project.width > path && project.height < line * 3.,
        "{project:?}"
    );
}
