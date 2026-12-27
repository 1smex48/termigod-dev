//! Los avisos: que se vean, que se oigan y que no se coman la barra.

use super::*;

/// Cada uno, con lo que se ve y lo que se oye.
#[gpui::test]
fn los_avisos_se_ven_y_se_oyen(cx: &mut TestAppContext) {
    let mut bench = Bench::with(cx, [session(1, "/a", CLOSED)]);
    assert!(bench.bounds("notices").is_none());
    let theme = bench.cx.read(Theme::of);
    let (error, warning) = (theme.status.error, theme.status.warning);
    let quiet = theme.text.secondary;
    let steps: [(fn(&mut Sessions), _); 3] = [
        (
            |photo| photo.restore_skipped = true,
            ("not-restored", warning, Role::Alert, "No se ha reanudado"),
        ),
        (
            |photo| photo.problem = Some(not_saved()),
            ("problem", error, Role::Alert, "No se puede escribir «datos"),
        ),
        (
            |photo| photo.access = tg_core::session::Access::OtherApp,
            ("other-app", quiet, Role::Status, "Las sesiones las lleva"),
        ),
    ];
    let check = |bench: &mut Bench, (id, color, role, start): (&str, _, _, &str)| {
        let look = bench.update(|bar, _, cx| {
            let looks = bar.rows.notices.iter();
            let mut looks =
                looks.map(|one| super::super::strips::NoticeLook::of(one, Theme::of(cx)));
            looks.find(|look| look.id == id).unwrap()
        });
        assert_eq!((look.color, look.role), (color, role), "{id}");
        assert!(look.text.starts_with(start), "{id}: {}", look.text);
        let spoken = super::super::strips::spoken(id.to_owned().leak(), role, look.text.clone());
        let expected = (Some(role), look.text.to_string(), String::new());
        assert_eq!(Bench::heard(&spoken), expected);
        // Entero, y dentro de la barra.
        assert!(bench.text_colors(id).len() > 1, "{id}");
        assert!(bench.find(id).bottom() <= bench.find("agents").bottom());
    };
    for (change, expected) in steps {
        bench.change(|photo| {
            photo.restore_skipped = false;
            photo.problem = None;
            change(photo);
        });
        check(&mut bench, expected);
        assert_eq!(bench.update(|bar, _, _| bar.rows.notices.len()), 1);
    }
    bench.go_down();
    check(&mut bench, ("down", error, Role::Alert, "Las sesiones han"));
}

/// En la ventana más pequeña, los avisos dejan sitio a la lista, y a una pregunta, todo.
#[gpui::test]
fn los_avisos_no_se_comen_la_barra(cx: &mut TestAppContext) {
    let mut bench = Bench::with(cx, many(9));
    bench.width(sizes::SIDEBAR_MIN_WIDTH);
    let window = bench.cx.window_handle();
    let size = gpui::size(px(640.), px(392.));
    bench.cx.simulate_window_resize(window, size);
    bench.change(|photo| {
        photo.list = vec![session(1, "/a", CLOSED), session(2, "/a", CLOSED)];
        photo.restore_skipped = true;
        photo.problem = Some(tg_core::session::StoreError::NotSaved {
            path: "carpeta/".repeat(60).into(),
            why: "acceso denegado".to_owned(),
        });
    });
    let (list, notices) = (bench.find("sessions"), bench.find("notices"));
    assert!(list.size.height > sizes::SESSION_ROW_HEIGHT * 2.);
    assert_eq!(notices.top(), list.bottom());
    assert_eq!(notices.bottom(), bench.find("agents").bottom());
    assert!(!bench.text_colors("notices").is_empty());

    bench.update(|bar, window, cx| bar.act(Act::Remove, id(1), window, cx));
    bench.rest();
    assert_eq!(bench.find("notices").size.height, Pixels::ZERO);
    // Están en su sitio, sin pintar: solo se lee la pregunta.
    let below = bench.find("sessions").bottom();
    let question = bench.find("question");
    let texts = bench.texts().into_iter();
    let mut texts = texts.filter(|(_, place)| place.top() > below);
    assert!(texts.all(|(_, place)| question.contains(&place.center())));
    bench.click("answer-No");
    assert_eq!(bench.find("notices"), notices);
}

/// Se cae quien las lleva: no se da nada por bueno, no se ofrece nada y no queda ningún reloj.
#[gpui::test]
fn si_se_cae_quien_las_lleva_lo_dice(cx: &mut TestAppContext) {
    let mut bench = Bench::with(cx, [session(1, "/a", WORKING), session(2, "/a", WAITING)]);
    bench.width(sizes::SIDEBAR_MAX_WIDTH);
    bench.change(|photo| {
        photo.leftovers = vec![leftover("menu", State::Ready)];
        photo.list[0].git = GitInfo {
            branch: Some("menu".to_owned()),
            changes: Some(Seen {
                value: 3,
                at: time(NOW),
            }),
            ..GitInfo::default()
        };
    });
    assert!(bench.bounds("part").is_some());
    bench.update(|bar, window, cx| bar.act(Act::Stop, id(1), window, cx));
    bench.right_click("session-1");
    assert_eq!(bench.focused(), "menú");
    bench.go_down();
    assert!(bench.update(|bar, _, _| bar.menu.is_none()));
    assert_eq!(bench.question(), None);
    for name in ["waiting", "dot", "folders", "more", "part"] {
        assert!(bench.bounds(name).is_none(), "{name}");
    }
    assert!(bench.bounds("down").is_some() && bench.bounds("branch").is_some());
    bench.click("new-session");
    assert_eq!((bench.created.get(), bench.sent()), (0, vec![]));
    bench.rest();
    bench.painted();
    bench.wait(Duration::from_secs(60 * 60));
    // Cada cosa que se pida contesta lo mismo.
    bench.go_down();
    assert_eq!(bench.painted()[0], 0);
    // A sus paneles se puede ir: el agente puede seguir ahí.
    bench.click("session-1");
    assert_eq!(bench.gone_to(), [1]);

    // Si era otra cosa y llega una foto, todo vuelve.
    bench.photo(photo([session(1, "/a", WORKING)]));
    assert!(bench.bounds("down").is_none());
    bench.click("new-session");
    assert_eq!(bench.created.get(), 1);
}

/// Ni la pregunta de una carpeta suelta, que mientras se quita no está en la lista, se queda.
#[gpui::test]
fn si_se_cae_no_se_pregunta_por_una_carpeta(cx: &mut TestAppContext) {
    let mut bench = Bench::with(cx, many(1));
    bench.change(|photo| photo.leftovers = vec![leftover("menu", State::Ready)]);
    let folder = worktree("menu");
    let row = RowId::Folder(folder.path.clone());
    bench.update(|bar, window, cx| bar.remove_folder(&row, window, cx));
    bench.rest();
    bench.click("answer-Yes");
    bench.change(|photo| photo.leftovers.clear());
    let what = Removing::Leftover(folder);
    let losses = losses(1);
    bench.event(Event::WouldLose { what, losses });
    assert!(bench.question().is_some());
    bench.go_down();
    assert_eq!(bench.question(), None);
}

/// Antes de la primera foto también se dice, en vez de dejar la barra en blanco.
#[gpui::test]
fn si_se_cae_al_empezar_tambien_lo_dice(cx: &mut TestAppContext) {
    let mut bench = Bench::new(cx);
    bench.go_down();
    assert!(!bench.text_colors("down").is_empty());
    assert!(bench.bounds("first-screen").is_none());
    assert_eq!(bench.sent(), [SessionCommand::Load]);
}
