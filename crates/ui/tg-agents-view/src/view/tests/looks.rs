//! Lo que cabe en una fila, y de qué color va.

use super::*;

// Lo que cabe.

/// Si un trozo se ve entero en esa línea: no se sale por los lados ni ha bajado a la siguiente.
fn is_whole(part: Bounds<Pixels>, line: Bounds<Pixels>) -> bool {
    line.left() <= part.left() && part.right() <= line.right() && part.top() < line.bottom()
}

/// A cualquier ancho, el estado se lee entero y nada sale a medias.
#[gpui::test]
fn a_cualquier_ancho_nada_sale_a_medias(cx: &mut TestAppContext) {
    let names = [
        "a".to_owned(),
        "Arreglar el menú de la ventana".to_owned(),
        "M".repeat(300),
        "修正メニューの表示を直してください".to_owned(),
        "👨\u{200D}👩\u{200D}👧 familia 🇪🇸".to_owned(),
        "dos\nlíneas\u{202E}al revés".to_owned(),
    ];
    let git = GitInfo {
        branch: Some("termigod/arreglar-el-menu".to_owned()),
        distance: Some(Distance {
            ahead: 2,
            behind: 1,
        }),
        changes: Some(Seen {
            value: 3,
            at: time(NOW),
        }),
        problem: None,
    };
    let mut bench = Bench::with(cx, []);
    for name in names {
        for phase in [WORKING, WAITING, IDLE, Phase::Creating] {
            let one = SessionInfo {
                name: name.clone(),
                since: Some(time("2026-12-27T14:32:00")),
                git: git.clone(),
                ..session(1, "/a", phase)
            };
            bench.photo(photo([one]));
            for width in [200., 230., 260., 480., 700.] {
                bench.width(px(width));
                let row = bench.find("session-1");
                assert_eq!(row.size.height, sizes::SESSION_ROW_HEIGHT);
                assert_eq!(row.size.width, px(width) - px(8.));
                let inside = row.size.width - sizes::ROW_PADDING_X * 2. - sizes::HIT_AREA;
                // El nombre está siempre, y el estado, entero y en su línea.
                let title = bench.find("name");
                assert_eq!(title.top(), row.top() + sizes::SESSION_ROW_PADDING_Y);
                assert!(
                    title.size.width >= px(72.).min(inside),
                    "{width}: {title:?}"
                );
                let status = bench.find("status");
                let line = Bounds::from_corners(
                    status.origin,
                    point(row.left() + sizes::ROW_PADDING_X + inside, status.bottom()),
                );
                assert_eq!(status.bottom(), row.bottom() - sizes::SESSION_ROW_PADDING_Y);
                assert!(is_whole(status, line), "{width}: {status:?}");
                // Lo demás, o entero en su línea o en otra más abajo, que no se ve.
                for (part, line_top) in [
                    ("beside", title.top()),
                    ("part", status.top()),
                    ("branch", status.top()),
                ] {
                    let Some(part_at) = bench.bounds(part) else {
                        continue;
                    };
                    let is_below = part_at.top() >= line_top + sizes::SESSION_STATUS_HEIGHT;
                    let is_in = part_at.right() <= line.right() + px(0.5);
                    assert!(is_below || is_in, "{width}, {part}: {part_at:?}, {line:?}");
                }
            }
        }
    }
}

/// Una rama sale solo si queda sitio para reconocerla.
#[gpui::test]
fn una_rama_no_sale_con_dos_letras(cx: &mut TestAppContext) {
    let git = GitInfo {
        branch: Some("termigod/arreglar-el-menu".to_owned()),
        ..GitInfo::default()
    };
    let one = SessionInfo {
        git,
        ..session(1, "/a", WAITING)
    };
    let mut bench = Bench::with(cx, [one]);
    let mut seen = [0; 2];
    for width in (200..=320).step_by(8) {
        bench.width(px(width as f32));
        let (branch, status) = (bench.find("branch"), bench.find("status"));
        let is_shown = branch.top() < status.bottom();
        seen[usize::from(is_shown)] += 1;
        assert!(!is_shown || branch.size.width >= px(64.), "{branch:?}");
    }
    assert!(seen.iter().all(|&times| times > 2), "{seen:?}");
}

/// Al elegirla ni se mueve lo que lleva ni el botón que sale tapa nada.
#[gpui::test]
fn elegir_una_fila_no_mueve_nada(cx: &mut TestAppContext) {
    for width in [200., 260., 480.] {
        let mut bench = Bench::with(cx, [session(1, "/a", WAITING)]);
        bench.width(px(width));
        let parts = ["name", "beside", "status", "dot"];
        let before = parts.map(|part| bench.find(part));
        bench.focus_bar();
        assert!(bench.bounds("more").is_some());
        assert_eq!(parts.map(|part| bench.find(part)), before, "{width}");
        let (dot, row) = (bench.find("dot"), bench.find("session-1"));
        assert_eq!(dot.size.width, sizes::ATTENTION_DOT);
        assert_eq!(dot.center().y, bench.find("status").center().y);
        assert!(dot.right() <= row.right());
        // Ni el anillo del botón tapa lo que tiene al lado.
        bench.press("shift-tab");
        assert_eq!(bench.focused(), "más");
        let ring = bench.find("ring");
        assert!(ring.contains(&bench.find("more").center()));
        assert!(!ring.intersects(&dot));
        assert!(ring.left() >= bench.find("beside").right() - px(1.));
    }
}

// Los colores.

/// La elegida: con foco, el relleno granate; sin él, el fondo de la que está bajo el ratón. Y su
/// barra. En los dos modos.
#[gpui::test]
fn la_elegida_lleva_sus_colores(cx: &mut TestAppContext) {
    for theme in [tg_settings::Theme::Dark, tg_settings::Theme::Light] {
        let mut bench = Bench::with(cx, many(2));
        let settings = AppearanceSettings {
            theme,
            ..AppearanceSettings::default()
        };
        bench.cx.update(|_, cx| tg_ui::set_appearance(settings, cx));
        bench.set_current(Some(1));
        bench.rest();
        let theme = bench.cx.read(Theme::of);
        let row = bench.find("session-1");
        let fill = |bench: &mut Bench| {
            let fills = bench.fills().into_iter();
            let mut fills = fills.filter(|(_, place)| place.center() == row.center());
            fills.next_back().map(|(color, _)| color)
        };
        assert_eq!(fill(&mut bench), Some(theme.surface.hover.into()));
        bench.focus_bar();
        assert_eq!(fill(&mut bench), Some(theme.accent.fill.into()));
    }
}

/// Y lo que lleva encima también: sobre el granate, los textos, el punto y la barra son otros.
#[gpui::test]
fn sobre_el_granate_todo_cambia_de_color(cx: &mut TestAppContext) {
    for mode in [tg_settings::Theme::Dark, tg_settings::Theme::Light] {
        let one = SessionInfo {
            since: Some(time("2026-12-27T14:32:00")),
            ..session(1, "/a", WAITING)
        };
        let mut bench = Bench::with(cx, [one, session(2, "/a", IDLE)]);
        bench.width(sizes::SIDEBAR_MAX_WIDTH);
        let settings = AppearanceSettings {
            theme: mode,
            ..AppearanceSettings::default()
        };
        bench.cx.update(|_, cx| tg_ui::set_appearance(settings, cx));
        bench.set_current(Some(1));
        bench.rest();
        let theme = bench.cx.read(Theme::of);
        let (text, accent) = (theme.text, theme.accent);
        let see = |bench: &mut Bench| {
            let parts = ["name", "beside", "status", "part"];
            let row = bench.find("session-1");
            // La otra fila lleva los mismos nombres, y va debajo: se mira por dónde cae.
            let texts = bench.texts().into_iter();
            let texts = texts.filter(|(_, place)| row.contains(&place.center()));
            let mut texts: Vec<_> = texts.collect();
            assert_eq!(texts.len(), parts.len());
            let middle = row.center().y;
            texts.sort_by_key(|(_, place)| (place.top() > middle, place.left()));
            let texts: Vec<_> = texts.into_iter().map(|(color, _)| color).collect();
            let dot = bench.find("dot");
            let fills = bench.fills().into_iter();
            let mut dots = fills.filter(|(_, place)| *place == dot);
            let dot = dots.next().unwrap().0;
            let bars = bench.side_bars(row);
            (texts, dot, bars)
        };
        let tones = |tones: [Tone; 4]| tones.map(Hsla::from).to_vec();
        // Sin foco, los de siempre, y la barra de la elegida.
        let quiet = tones([text.primary, text.secondary, text.secondary, text.secondary]);
        let bar = vec![Hsla::from(theme.selection.bar_unfocused)];
        assert_eq!(see(&mut bench), (quiet, accent.line.into(), bar));
        // Con foco, los de encima del granate.
        bench.focus_bar();
        let (on, second) = (text.on_accent, text.on_accent_secondary);
        let bar = vec![Hsla::from(accent.line)];
        let expected = (tones([on, second, on, second]), on.into(), bar);
        assert_eq!(see(&mut bench), expected);
    }
}

/// «ha fallado» hay que leerlo para decidir: no va en el color de lo que da igual.
#[gpui::test]
fn lo_que_hay_que_leer_no_va_en_terciario(cx: &mut TestAppContext) {
    let failed =
        tg_core::session::Stopped::Failed(tg_core::session::SessionError::NoFolder("/a/b".into()));
    let mut bench = Bench::with(cx, [session(1, "/a", Phase::Stopped(failed))]);
    let text = bench.cx.read(Theme::of).text;
    let told = |bench: &mut Bench| (bench.text_colors("status"), bench.text_colors("part"));
    let quiet = Hsla::from(text.tertiary);
    let expected = (vec![quiet], vec![text.secondary.into()]);
    assert_eq!(told(&mut bench), expected);
    bench.focus_bar();
    let on_accent = text.on_accent.into();
    let expected = (vec![on_accent], vec![text.on_accent_secondary.into()]);
    assert_eq!(told(&mut bench), expected);
}
