use tg_core::session::{Distance, Opening, Seen, SessionError};
use tg_types::WaitReason;

use super::*;
use crate::testing::{
    ALIVE, CLOSED, IDLE, UNKNOWN, WAITING, WORKING, id, leftover, photo, session,
};
use crate::when::tests::{moment, time};

const NOW: &str = "2026-12-27T14:35:00";

fn rows(photo: &Sessions) -> Rows {
    Rows::of(photo, photo.access.into(), Folds::default(), &moment(NOW))
}

fn unfolded(photo: &Sessions) -> Rows {
    let mut folds = Folds::default();
    folds.toggle(Fold::Archived);
    folds.toggle(Fold::Folders);
    Rows::of(photo, photo.access.into(), folds, &moment(NOW))
}

/// Las filas, escritas en corto.
fn outline(rows: &Rows) -> Vec<String> {
    let line = |row: &Row| match row {
        Row::Project { name, .. } => format!("# {name}"),
        Row::Session(row) => row.name.to_string(),
        Row::Fold {
            fold,
            count,
            is_open,
        } => format!("{} {fold:?} {count}", if *is_open { "v" } else { ">" }),
        Row::Folder(row) => format!("{} ({}, {})", row.name, row.repository, row.how()),
    };
    rows.list.iter().map(line).collect()
}

/// La línea de estado de una sesión, como se leería entera.
fn status_line(session: &SessionInfo, access: Access) -> String {
    let photo = Sessions {
        access,
        ..photo([session.clone()])
    };
    let rows = rows(&photo);
    let Some(Row::Session(row)) = rows.list.last() else {
        panic!("no está");
    };
    let name = row
        .label
        .map_or_else(|| session_label(row.state).to_string(), str::to_owned);
    let parts = row.tail.iter().map(|part| match part {
        Part::Since(text) | Part::Git(text) | Part::Branch(text) => text.to_string(),
        Part::Told(text) => (*text).to_owned(),
    });
    let parts: Vec<_> = std::iter::once(name).chain(parts).collect();
    parts.join(" · ")
}

#[test]
fn van_por_proyecto_y_dentro_de_la_mas_vieja_a_la_mas_nueva() {
    let photo = photo([
        session(1, "/a/web", IDLE),
        session(2, "/a/termigod", WORKING),
        session(3, "/a/Blog", WAITING),
        session(4, "/a/web", WAITING),
        session(5, "/a/termigod", CLOSED),
    ]);
    let expected = [
        "# Blog",
        "sesión 3",
        "# termigod",
        "sesión 2",
        "sesión 5",
        "# web",
        "sesión 1",
        "sesión 4",
    ];
    assert_eq!(outline(&rows(&photo)), expected);
    assert_eq!(rows(&photo).waiting, 2);
}

/// Con los estados que sean, las mismas filas en el mismo orden.
#[test]
fn nada_cambia_de_sitio_por_su_estado() {
    let phases = [WORKING, WAITING, IDLE, UNKNOWN, CLOSED, Phase::Starting];
    let expected =
        outline(&rows(&photo((1..=6).map(|at| {
            session(at, if at % 2 == 0 { "/a" } else { "/b" }, IDLE)
        }))));
    for turn in 0..phases.len() {
        let sessions = (1..=6).map(|at| {
            let project = if at % 2 == 0 { "/a" } else { "/b" };
            session(
                at,
                project,
                phases[(at as usize + turn) % phases.len()].clone(),
            )
        });
        assert_eq!(outline(&rows(&photo(sessions))), expected);
    }
}

#[test]
fn dos_proyectos_con_el_mismo_nombre_se_distinguen_por_lo_de_encima() {
    let photo = photo([
        session(1, "/casa/termigod", IDLE),
        session(2, "/trabajo/termigod", IDLE),
        session(3, "/x/uno/web", IDLE),
        session(4, "/y/uno/web", IDLE),
        session(5, "/casa/Blog", IDLE),
    ]);
    let expected = [
        "# Blog",
        "sesión 5",
        "# casa/termigod",
        "sesión 1",
        "# trabajo/termigod",
        "sesión 2",
        "# x/uno/web",
        "sesión 3",
        "# y/uno/web",
        "sesión 4",
    ];
    assert_eq!(outline(&rows(&photo)), expected);
    // La raíz de un disco no tiene nombre: es ella.
    assert_eq!(folder_name(Path::new("/")), "/");
}

#[test]
fn lo_apartado_va_plegado_al_final() {
    let archived = |number| SessionInfo {
        archived: true,
        ..session(number, "/a/web", CLOSED)
    };
    let photo = Sessions {
        leftovers: vec![
            leftover("menu", State::Ready),
            leftover("tema", State::Unfinished),
            leftover("api", State::Broken),
        ],
        ..photo([archived(1), session(2, "/a/web", IDLE), archived(3)])
    };
    let closed = ["# web", "sesión 2", "> Archived 2", "> Folders 3"];
    assert_eq!(outline(&rows(&photo)), closed);
    let open = [
        "# web",
        "sesión 2",
        "v Archived 2",
        "sesión 1",
        "sesión 3",
        "v Folders 3",
        "menu (termigod, sin sesión)",
        "tema (termigod, a medias)",
        "api (termigod, le faltan archivos)",
    ];
    assert_eq!(outline(&unfolded(&photo)), open);
}

#[test]
fn que_ocupa_la_barra_entera() {
    let one = || session(1, "/a", IDLE);
    let archived = SessionInfo {
        archived: true,
        ..one()
    };
    let with = |access, list: Vec<SessionInfo>| Sessions {
        access,
        ..photo(list)
    };
    let folders = Sessions {
        leftovers: vec![leftover("menu", State::Ready)],
        ..photo([])
    };
    for (photo, screen, can_create) in [
        // Antes de saberlo no se dice que no hay ninguna.
        (Sessions::default(), Screen::Loading, false),
        (with(Access::Loading, vec![one()]), Screen::Loading, false),
        (with(Access::Own, vec![]), Screen::Empty, true),
        (with(Access::OtherApp, vec![]), Screen::Empty, false),
        (with(Access::Own, vec![one()]), Screen::List, true),
        (with(Access::OtherApp, vec![one()]), Screen::List, false),
        (with(Access::Own, vec![archived]), Screen::List, true),
        (folders, Screen::List, true),
    ] {
        let rows = rows(&photo);
        assert_eq!((rows.screen, rows.can_create), (screen, can_create));
        assert_eq!(rows.list.is_empty(), screen != Screen::List);
        assert_eq!(rows.list.len(), rows.sizes.len());
    }
}

#[test]
fn cada_fase_dice_lo_suyo() {
    let ended = |exit_code| Phase::Agent(SessionState::Ended { exit_code });
    let failed = Phase::Stopped(Stopped::Failed(SessionError::NotReady));
    let interrupted = Phase::Stopped(Stopped::Interrupted);
    for (phase, expected) in [
        (Phase::Creating, "creando"),
        (Phase::Starting, "arrancando"),
        (WORKING, "trabajando · desde 14:32"),
        (WAITING, "necesita respuesta · desde 14:32"),
        (UNKNOWN, "sin estado · desde 14:32"),
        (ended(Some(1)), "terminada (código 1) · desde 14:32"),
        (CLOSED, "terminada"),
        (failed, "terminada · ha fallado"),
        (interrupted, "terminada · a medias"),
    ] {
        let session = SessionInfo {
            since: Some(time("2026-12-27T14:32:00")),
            ..session(1, "/a", phase)
        };
        assert_eq!(status_line(&session, Access::Own), expected);
        // Con otra ventana delante no se sabe, y no se inventa.
        let other = SessionInfo {
            can: Can::default(),
            ..session
        };
        assert_eq!(status_line(&other, Access::OtherApp), "en otra ventana");
    }
}

/// Mientras se para o se quita no se le puede hacer nada, y se dice por qué.
#[test]
fn mientras_se_cierra_o_se_quita_lo_dice() {
    for (phase, expected) in [
        (WORKING, "trabajando · cerrándose"),
        (IDLE, "inactiva · cerrándose"),
        (CLOSED, "terminada · quitándose"),
    ] {
        let session = SessionInfo {
            can: Can::default(),
            since: Some(time(NOW)),
            ..session(1, "/a", phase)
        };
        assert_eq!(status_line(&session, Access::Own), expected);
    }
}

#[test]
fn otra_conversacion_se_dice_mientras_el_agente_esta() {
    let with = |phase| SessionInfo {
        opening: Some(Opening::NotResumed),
        ..session(1, "/a", phase)
    };
    let line = |phase| status_line(&with(phase), Access::Own);
    assert_eq!(line(IDLE), "inactiva · otra conversación");
    assert_eq!(line(CLOSED), "terminada");
    assert_eq!(line(Phase::Starting), "arrancando");
}

#[test]
fn lo_de_git_va_detras_y_solo_si_dice_algo() {
    let with = |ahead, behind, changes: Option<usize>, branch: Option<&str>| {
        let session = SessionInfo {
            git: GitInfo {
                branch: branch.map(str::to_owned),
                distance: Some(Distance { ahead, behind }),
                changes: changes.map(|value| Seen {
                    value,
                    at: time(NOW),
                }),
                problem: None,
            },
            ..session(1, "/a", IDLE)
        };
        status_line(&session, Access::Own)
    };
    assert_eq!(with(0, 0, None, None), "inactiva");
    assert_eq!(with(0, 0, Some(0), Some("main")), "inactiva · main");
    assert_eq!(
        with(2, 1, Some(3), Some("termigod/me\nnu")),
        "inactiva · 3 sin guardar · ↑2 ↓1 · termigod/me nu"
    );
    assert_eq!(with(0, 4, None, None), "inactiva · ↓4");
}

#[test]
fn los_nombres_hostiles_quedan_en_una_linea() {
    let long = "a".repeat(5_000);
    for (name, expected) in [
        ("dos\nlíneas", "dos líneas"),
        ("fin\u{202E}txt", "fintxt"),
        ("\u{200B}\u{2067}", "sin nombre"),
        (long.as_str(), &format!("{}…", "a".repeat(200))),
    ] {
        let hostile = SessionInfo {
            name: name.to_owned(),
            agent_name: name.to_owned(),
            ..session(1, "/a", IDLE)
        };
        let rows = rows(&photo([hostile.clone()]));
        let Some(Row::Session(row)) = rows.list.last() else {
            panic!("no está");
        };
        assert_eq!([&row.name, &row.agent], [expected, expected]);
        let told = told(&hostile, Keeper::Us, &moment(NOW));
        for line in told.lines().iter().chain([&told.name]) {
            assert_eq!(&one_line(line), line);
        }
    }
}

#[test]
fn los_avisos_salen_cuando_tocan() {
    let kinds = |photo: &Sessions| rows(photo).notices;
    assert_eq!(kinds(&photo([])), []);
    let other = Sessions {
        access: Access::OtherApp,
        ..photo([])
    };
    assert_eq!(kinds(&other), [Notice::OtherApp]);

    // Hasta que se reanude alguna.
    let skipped = |phase| Sessions {
        restore_skipped: true,
        ..photo([session(1, "/a", phase)])
    };
    for (phase, is_told) in [
        (CLOSED, true),
        (Phase::Agent(SessionState::Ended { exit_code: None }), true),
        (Phase::Starting, false),
        (IDLE, false),
    ] {
        let expected = is_told.then_some(Notice::NotRestored);
        assert_eq!(kinds(&skipped(phase)), Vec::from_iter(expected));
    }
}

/// Lo que se oye es lo que se ve, y además lo que solo sale al pasar el ratón.
#[test]
fn una_sesion_se_cuenta_entera_con_palabras() {
    let session = SessionInfo {
        name: "Arreglar el menú".to_owned(),
        since: Some(time("2026-12-27T14:32:00")),
        version: Some(VersionCheck::Older(tg_core::session::AgentVersion::new(
            2, 0, 1,
        ))),
        opening: Some(Opening::NotResumed),
        git: GitInfo {
            branch: Some("termigod/menu".to_owned()),
            distance: Some(Distance {
                ahead: 2,
                behind: 1,
            }),
            changes: Some(Seen {
                value: 3,
                at: time("2026-12-27T14:20:00"),
            }),
            problem: None,
        },
        folder: Some("wt/menu".into()),
        ..session(1, "/a/termigod", WAITING)
    };
    let told = told(&session, Keeper::Us, &moment(NOW));
    let name = "Arreglar el menú, Claude Code, necesita respuesta, otra conversación, desde las \
                14:32";
    assert_eq!(told.name, name);
    let expected = [
        "Arreglar el menú",
        "Necesita respuesta desde el domingo 27 de diciembre, 14:32 (hace 3 minutos)",
        "Espera permiso para hacer algo",
        "No se pudo seguir la conversación anterior: el agente empezó otra",
        "Claude Code 2.0.1, una versión antigua que puede no decir en qué está",
        "Proyecto termigod, en /a/termigod",
        "Rama termigod/menu",
        "3 archivos sin guardar a las 14:20",
        "2 commits por delante y 1 por detrás",
        "Carpeta wt/menu",
    ];
    assert_eq!(told.lines(), expected);
    assert_eq!(told.description(), expected[2..].join(". "));
}

/// Que una haya fallado se ve en la fila, y por qué se oye sin pasar el ratón.
#[test]
fn el_motivo_de_un_fallo_se_oye() {
    let failed = Phase::Stopped(Stopped::Failed(SessionError::NoFolder("/a/b".into())));
    let session = session(1, "/a", failed);
    let ours = told(&session, Keeper::Us, &moment(NOW));
    assert_eq!(ours.name, "sesión 1, Claude Code, terminada, ha fallado");
    assert_eq!(ours.status, "Terminada");
    let why = "No existe la carpeta «/a/b»";
    assert!(ours.description().starts_with(why), "{ours:?}");
    let other = told(&session, Keeper::OtherApp, &moment(NOW));
    assert!(!other.description().contains(why));
}

#[test]
fn sin_estado_dice_por_que_y_creandose_no() {
    let told = |phase| {
        let session = session(1, "/a", phase);
        super::told(&session, Keeper::Us, &moment(NOW)).details[0].clone()
    };
    assert!(told(UNKNOWN).starts_with("El agente no ha dicho todavía"));
    assert_eq!(told(Phase::Creating), "Claude Code");
    let auth = SessionState::NeedsAnswer {
        reason: Some(WaitReason::Auth),
    };
    assert_eq!(told(Phase::Agent(auth)), "Espera que te identifiques");
}

#[test]
fn una_carpeta_sin_sesion_se_cuenta_con_palabras() {
    let photo = Sessions {
        leftovers: vec![leftover("menu", State::Unfinished)],
        ..photo([])
    };
    let rows = unfolded(&photo);
    let Some(Row::Folder(row)) = rows.list.last() else {
        panic!("no está");
    };
    let told = told_folder(row);
    assert_eq!(told.name, "menu, termigod, a medias");
    let path = Path::new("wt/menu").display();
    let expected = [
        "menu".to_owned(),
        "Termigod se cerró mientras la hacía".to_owned(),
        "Repositorio termigod".to_owned(),
        "Rama termigod/menu".to_owned(),
        format!("Carpeta {path}"),
    ];
    assert_eq!(told.lines(), expected);
}

// Comparar una foto con la anterior.

/// Diez sesiones de un proyecto: la fila `n` es la sesión `n`.
fn ten() -> Vec<SessionInfo> {
    (1..=10).map(|at| session(at, "/a", IDLE)).collect()
}

#[test]
fn solo_cuenta_lo_que_se_ve() {
    let before = rows(&photo(ten()));
    let seen = 1..5;
    let change = |at: usize, change: fn(&mut SessionInfo)| {
        let mut list = ten();
        change(&mut list[at - 1]);
        rows(&photo(list)).looks_like(&before, &seen)
    };
    assert!(change(1, |_| {}));
    assert!(!change(1, |one| one.name = "otra".to_owned()));
    assert!(!change(4, |one| one.phase = WORKING));
    assert!(change(5, |one| one.phase = WORKING), "no se ve");
    assert!(!change(9, |one| one.phase = WAITING), "cambia la cabecera");
    assert!(!change(9, |one| one.archived = true), "cambia la lista");
    // Lo que solo sale al pasar el ratón.
    assert!(change(1, |one| one.version = Some(VersionCheck::NoAnswer)));
    assert!(change(1, |one| {
        one.git.changes = Some(Seen {
            value: 0,
            at: time(NOW),
        });
    }));

    let mut other = photo(ten());
    other.leftovers = vec![leftover("menu", State::Ready)];
    let with_folder = rows(&other);
    assert!(!with_folder.looks_like(&before, &seen));
    // Un aviso, con las mismas filas.
    let quiet = Sessions {
        restore_skipped: true,
        ..photo([session(1, "/a", CLOSED)])
    };
    let told = Sessions {
        restore_skipped: false,
        ..quiet.clone()
    };
    assert!(!rows(&quiet).looks_like(&rows(&told), &seen));
    // Plegada, cuál es da igual.
    other.leftovers = vec![leftover("tema", State::Broken)];
    assert!(rows(&other).looks_like(&with_folder, &seen));
}

#[test]
fn lo_que_se_ve_se_queda_en_su_sitio() {
    let all = ten();
    let before = rows(&photo(all.clone()));
    let row = sizes::SESSION_ROW_HEIGHT;
    let head = sizes::ROW_HEIGHT;
    // Arriba asoma media sesión 3.
    let down = head + row * 2.5;
    let without = |gone: &[u64]| {
        let left = all.iter().filter(|one| !gone.contains(&one.id.get()));
        rows(&photo(left.cloned()))
    };
    assert_eq!(without(&[]).keep_still(&before, down), down);
    assert_eq!(without(&[8]).keep_still(&before, down), down);
    assert_eq!(without(&[1]).keep_still(&before, down), down - row);
    assert_eq!(without(&[1, 2]).keep_still(&before, down), down - row * 2.);
    // Si se va la que asomaba, manda la siguiente: la 4 estaba a media fila del borde.
    assert_eq!(without(&[3]).keep_still(&before, down), down - row);
    assert_eq!(without(&[2, 3]).keep_still(&before, down), down - row * 2.);
    // Un proyecto nuevo por encima.
    let mut more = all.clone();
    more.push(session(11, "/0", IDLE));
    let more = rows(&photo(more));
    assert_eq!(more.keep_still(&before, down), down + head + row);
    assert_eq!(more.keep_still(&before, Pixels::ZERO), head + row);
    // Sin ninguna de las de antes, lo que diga la lista.
    assert_eq!(rows(&photo([])).keep_still(&before, down), down);
}

#[test]
fn si_se_va_la_elegida_se_elige_la_que_ocupa_su_sitio() {
    let list = || {
        [
            session(1, "/a", IDLE),
            session(2, "/a", IDLE),
            session(3, "/a", IDLE),
            session(4, "/b", IDLE),
            session(5, "/c", IDLE),
        ]
    };
    let before = rows(&photo(list()));
    let heir = |gone: &[u64], of: u64| {
        let left = list().into_iter();
        let left = left.filter(|one| !gone.contains(&one.id.get()));
        rows(&photo(left)).heir(&before, &RowId::Session(id(of)))
    };
    let session = |number| Some(RowId::Session(id(number)));
    assert_eq!(heir(&[1], 1), session(2));
    assert_eq!(heir(&[2], 2), session(3));
    // La última de su proyecto: la de encima, y no la de otro.
    assert_eq!(heir(&[3], 3), session(2));
    // Si era la única, la de antes; y si no hay antes, la siguiente.
    assert_eq!(heir(&[4], 4), session(3));
    assert_eq!(heir(&[5], 5), session(4));
    assert_eq!(heir(&[1, 2, 3], 1), session(4));
    assert_eq!(heir(&[1, 2, 3, 4, 5], 1), None);
    // Una que no ha estado nunca no tiene sitio que heredar.
    assert_eq!(heir(&[], 9), None);
}

#[test]
fn cuantas_esperan() {
    assert_eq!(waiting_label(0), None);
    assert_eq!(waiting_label(1).unwrap(), "1 espera respuesta");
    assert_eq!(waiting_label(2).unwrap(), "2 esperan respuesta");
}

/// Se anuncia la que se pone a esperar, por su nombre, y no que quede una menos.
#[test]
fn se_anuncia_cual_se_pone_a_esperar() {
    let photo = |waiting: &[u64]| {
        let list = [1, 2, 3].map(|number| {
            let phase = if waiting.contains(&number) {
                WAITING
            } else {
                IDLE
            };
            session(number, "/a", phase)
        });
        photo(list)
    };
    let mut said = Announcement::default();
    let mut before = Sessions::default();
    let one = |number| format!("«\u{2068}sesión {number}\u{2069}» espera respuesta");
    for (waiting, is_new, number, text) in [
        (&[][..], false, 0, String::new()),
        (&[1], true, 1, one(1)),
        (&[1], false, 1, one(1)),
        // Una deja de esperar y otra empieza: son las mismas que antes.
        (&[2], true, 2, one(2)),
        // Otra más, y la primera sigue.
        (&[1, 2], true, 3, one(1)),
        // Queda una menos, y no es de la que se hablaba.
        (&[1], false, 3, one(1)),
        // Ya no espera ninguna: lo dicho no es verdad, y no se dice nada.
        (&[], true, 3, String::new()),
        // La misma otra vez se oye otra vez.
        (&[1], true, 4, one(1)),
        (
            &[1, 2, 3],
            true,
            5,
            "3 sesiones esperan respuesta".to_owned(),
        ),
        (&[1, 2], true, 5, String::new()),
    ] {
        let now = photo(waiting);
        assert_eq!(said.follow(&before, &now), is_new, "{waiting:?}");
        assert_eq!((said.number, &said.text), (number, &text), "{waiting:?}");
        before = now;
    }
    // Al abrir la barra con alguna ya esperando también se dice.
    let mut said = Announcement::default();
    assert!(said.follow(&Sessions::default(), &photo(&[3])));
    assert_eq!(said.text, one(3));
}

/// Si se cae quien las lleva, de ninguna se sabe nada, y no se puede empezar otra.
#[test]
fn sin_nadie_que_las_lleve_no_se_da_nada_por_bueno() {
    let of = |photo: &Sessions| Rows::of(photo, Keeper::Nobody, Folds::default(), &moment(NOW));
    let empty = of(&photo([]));
    assert_eq!((empty.screen, empty.can_create), (Screen::Loading, false));
    assert_eq!(empty.notices, [Notice::Down]);

    let failed = Phase::Stopped(Stopped::Failed(SessionError::NoFolder("/a/b".into())));
    for phase in [WORKING, WAITING, CLOSED, Phase::Creating, failed] {
        let session = session(1, "/a", phase);
        let rows = of(&Sessions {
            restore_skipped: true,
            ..photo([session.clone()])
        });
        assert_eq!((rows.screen, rows.can_create), (Screen::List, false));
        assert_eq!(rows.notices, [Notice::Down]);
        let Some(Row::Session(row)) = rows.list.last() else {
            panic!("no está");
        };
        assert_eq!(row.state, SessionState::Unknown);
        assert_eq!((row.label, &row.tail[..]), (Some("sin noticias"), &[][..]));
        let told = told(&session, Keeper::Nobody, &moment(NOW));
        assert_eq!(told.name, "sesión 1, Claude Code, sin noticias");
        assert_eq!(told.details[0], "Claude Code");
    }
}

/// Con qué se puede hacer algo.
#[test]
fn tienen_menu_las_que_ofrecen_algo() {
    let row = |can| {
        let session = SessionInfo {
            can,
            ..session(1, "/a", IDLE)
        };
        let rows = rows(&photo([session]));
        rows.list.last().unwrap().has_menu()
    };
    assert!(row(ALIVE));
    assert!(!row(Can::default()));
    let folder = Sessions {
        leftovers: vec![leftover("menu", State::Ready)],
        ..photo([])
    };
    let has_menu: Vec<_> = unfolded(&folder).list.iter().map(Row::has_menu).collect();
    assert_eq!(has_menu, [false, true]);
}
