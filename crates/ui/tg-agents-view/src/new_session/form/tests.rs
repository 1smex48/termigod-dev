//! Lo que se decide, sin ventana.

use tg_core::session::{AgentVersion, DetectError, Head, VersionCheck};

use super::*;
use crate::testing::{IDLE, agent, id, loose_folder, no_git, photo, repository, session, settings};

const FINE: Result<VersionCheck, DetectError> =
    Ok(VersionCheck::Supported(AgentVersion::new(2, 1, 3)));

fn agent_id(id: &str) -> AgentId {
    AgentId::new(id).unwrap()
}

/// Claude Code en `/web`, y nada más elegido.
fn choice() -> Choice {
    Choice {
        agent: Some(agent_id("claude-code")),
        folder: "/web".into(),
        ..Choice::default()
    }
}

/// Lo que se sabe con todo contestado.
fn known(found: Result<FolderInfo, String>) -> Known {
    Known {
        photo: Arc::new(photo([])),
        agents: Some(vec![agent("Claude Code", FINE), agent("Codex", FINE)]),
        looked: Some(("/web".into(), found)),
        ..Known::default()
    }
}

fn shown(choice: &Choice, known: &Known) -> Shown {
    Shown::of(choice, known, None, None)
}

fn blocked(shown: &Shown) -> Option<(&str, Option<Spot>)> {
    let blocker = shown.blocker.as_ref();
    blocker.map(|blocker| (blocker.text.as_str(), blocker.spot))
}

/// Cada cosa que puede haber en la carpeta: qué se dice, si puede ir en la suya, dónde trabajaría
/// y qué falta.
#[test]
fn cada_carpeta_dice_lo_que_se_puede() {
    let head = |branch: Option<&str>, commit: Option<&str>| {
        let mut info = repository(&[]);
        info.repository.as_mut().unwrap().head = Head {
            branch: branch.map(str::to_owned),
            commit: commit.map(str::to_owned),
        };
        info
    };
    let own = "Una copia del proyecto";
    let caution = Some("Trabajará en tu carpeta, sobre tus archivos.");
    for (info, note, first, place, caution) in [
        (
            repository(&[]),
            "Repositorio de git, en la rama main.",
            own,
            0,
            None,
        ),
        (
            head(None, Some("a1")),
            "Repositorio de git, en un commit suelto.",
            own,
            0,
            None,
        ),
        (
            head(Some("main"), None),
            "Repositorio de git, todavía sin ningún commit.",
            "Hace falta algo guardado en git",
            1,
            caution,
        ),
        (
            loose_folder(),
            "No está en ningún repositorio de git.",
            "Hace falta un repositorio de git.",
            1,
            caution,
        ),
    ] {
        let shown = shown(&choice(), &known(Ok(info)));
        let said = shown.folder_note.as_ref().unwrap();
        assert_eq!((said.text.as_str(), said.mood), (note, Mood::Fine));
        assert!(!shown.can_look_again, "{note}");
        assert!(shown.places[0].note.starts_with(first), "{note}");
        assert_eq!(shown.places[0].can_be_chosen, place == 0, "{note}");
        assert!(shown.places[1].can_be_chosen);
        assert_eq!(shown.place, Some(place), "{note}");
        assert_eq!(shown.caution, caution, "{note}");
        assert_eq!(shown.branches.is_some(), place == 0, "{note}");
        assert!(shown.can_create(), "{note}");
    }
}

/// Si git no ha podido mirar la carpeta no se pasa solo a trabajar sobre lo del usuario: lo tiene
/// que decir él, y vale solo para esa carpeta.
#[test]
fn si_git_no_puede_mirar_no_se_decide_solo() {
    let mut info = loose_folder();
    info.problem = Some(no_git());
    let known = known(Ok(info));
    let mut choice = choice();
    let before = shown(&choice, &known);
    assert_eq!((before.place, before.caution), (None, None));
    let note = before.folder_note.as_ref().unwrap();
    assert_eq!(note.mood, Mood::Doubtful);
    assert!(
        note.text.starts_with("No se encuentra git"),
        "{}",
        note.text
    );
    assert!(
        note.text
            .ends_with(". Si lo instalas, cierra Termigod y vuelve a abrirlo.")
    );
    assert!(before.can_look_again);
    assert_eq!(
        blocked(&before),
        Some((
            "Git no ha podido mirar la carpeta. Elige dónde trabaja.",
            Some(Spot::Places)
        ))
    );

    choice.set_place(Place::Folder, &known);
    let after = shown(&choice, &known);
    assert_eq!((after.place, after.caution), (Some(1), None));
    assert!(after.can_create());
    // En otra en la que sí se puede, vuelve a la suya.
    choice.set_folder("/otra".into());
    assert_eq!(known.place(&choice), Some(Place::Own));
    choice.set_folder("/web".into());
    assert_eq!(known.place(&choice), None);
}

/// Lo que se elige pudiendo elegir, en cambio, se queda.
#[test]
fn lo_que_se_elige_vale_para_las_demas_carpetas() {
    let known = known(Ok(repository(&["refs/heads/dev"])));
    let mut choice = choice();
    choice.set_place(Place::Folder, &known);
    choice.from = Some("refs/heads/dev".to_owned());
    choice.set_folder("/otra".into());
    assert_eq!(known.place(&choice), Some(Place::Folder));
    // La rama no: es de la otra, aunque aquí haya una que se llame igual.
    assert_eq!(choice.from, None);
    choice.set_place(Place::Own, &known);
    assert_eq!(known.place(&choice), Some(Place::Own));
}

#[test]
fn una_carpeta_que_no_vale_no_deja_crear() {
    let why = "no existe la carpeta «/web»".to_owned();
    let shown = shown(&choice(), &known(Err(why)));
    let note = shown.folder_note.as_ref().unwrap();
    assert_eq!(note.text, "No existe la carpeta «/web».");
    assert_eq!(note.mood, Mood::Wrong);
    assert!(shown.can_look_again);
    let expected = ("No se puede usar esa carpeta.", Some(Spot::Folder));
    assert_eq!(blocked(&shown), Some(expected));
    assert_eq!(shown.branches, None);
}

/// Lo que se sabe de otra no vale, y lo que se ha vuelto a preguntar se ve pero no deja crear.
#[test]
fn solo_vale_lo_de_la_carpeta_que_esta_puesta() {
    let looking = Some(("Mirando la carpeta…", None));
    let mut known = known(Ok(repository(&[])));
    let mut choice = choice();
    choice.set_folder("/otra".into());
    let other = shown(&choice, &known);
    assert_eq!(
        other.folder_note.as_ref().unwrap().text,
        "Mirando la carpeta…"
    );
    assert_eq!((blocked(&other), &other.branches), (looking, &None));

    choice.set_folder("/web".into());
    known.is_looking = true;
    let again = shown(&choice, &known);
    let note = again.folder_note.as_ref().unwrap();
    assert_eq!(note.text, "Repositorio de git, en la rama main.");
    assert_eq!(blocked(&again), looking);
    known.is_looking = false;
    assert!(shown(&choice, &known).can_create());
}

/// Lo que falta, por orden, y dónde se arregla.
#[test]
fn lo_que_falta_se_dice_de_uno_en_uno() {
    let mut known = Known::default();
    let mut choice = Choice::default();
    let check = |known: &Known, choice: &Choice, text: &str, spot: Option<Spot>| {
        assert_eq!(blocked(&shown(choice, known)), Some((text, spot)));
    };
    known.is_down = true;
    let down = "Las sesiones han dejado de funcionar. Cierra Termigod y vuelve a abrirlo.";
    check(&known, &choice, down, None);
    known.is_down = false;
    check(&known, &choice, "Leyendo las sesiones guardadas…", None);
    let mut other = photo([]);
    other.access = Access::OtherApp;
    known.photo = Arc::new(other);
    let text = "Las sesiones las lleva otra ventana de Termigod.";
    check(&known, &choice, text, None);
    known.photo = Arc::new(photo([]));
    check(&known, &choice, "Buscando agentes…", None);
    let missing = || Err(DetectError::NotInstalled);
    known.agents = Some(vec![agent("Codex", missing())]);
    let text = "No hay ningún agente que se pueda usar.";
    check(&known, &choice, text, None);
    known.agents = Some(vec![agent("Codex", missing()), agent("opencode", FINE)]);
    check(&known, &choice, "Elige un agente.", Some(Spot::Agents));
    choice.agent = Some(agent_id("codex"));
    let text = "Codex no se puede usar. Elige otro.";
    check(&known, &choice, text, Some(Spot::Agents));
    choice.agent = Some(agent_id("opencode"));
    let text = "Falta la carpeta del proyecto.";
    check(&known, &choice, text, Some(Spot::Choose));
    choice.folder = "/web".into();
    check(&known, &choice, "Mirando la carpeta…", None);
    known.looked = Some(("/web".into(), Ok(loose_folder())));
    assert_eq!(blocked(&shown(&choice, &known)), None);
}

#[test]
fn lo_de_la_ultima_vez_sale_de_la_foto() {
    let mut old = session(1, "/viejo", IDLE);
    old.agent = agent_id("codex");
    let own = session(2, "/web", IDLE);
    let mut known = known(Ok(repository(&[])));
    assert_eq!(known.last_choice(), None);
    known.photo = Arc::new(photo([old.clone(), own.clone()]));
    assert_eq!(known.last_choice(), Some(choice()));
    assert_eq!(known.projects(), [Path::new("/web"), Path::new("/viejo")]);

    // Sin carpeta propia, en la suya, aunque sea una de dentro del repositorio. Vale solo para esa:
    // puede que no se pudiera otra cosa.
    let mut inside = session(3, "/web", IDLE);
    inside.own_folder = false;
    inside.folder = Some("/web/docs".into());
    known.photo = Arc::new(photo([old, own, inside]));
    let last = known.last_choice().unwrap();
    assert_eq!(&*last.folder, Path::new("/web/docs"));
    assert_eq!(known.place(&last), Some(Place::Folder));
    let mut other = last.clone();
    other.set_folder("/web".into());
    assert_eq!(known.place(&other), Some(Place::Own));
    let folders = ["/web/docs", "/web", "/viejo"].map(PathBuf::from);
    assert_eq!(known.projects(), folders);

    // Lo que ya se hubiera elegido no se toca.
    let mut chosen = Choice {
        folder: "/otra".into(),
        ..Choice::default()
    };
    chosen.fill(last.clone());
    assert_eq!(chosen.agent, Some(agent_id("claude-code")));
    assert_eq!(&*chosen.folder, Path::new("/otra"));
    assert_eq!(known.place(&chosen), Some(Place::Own));
    // Sin carpeta, la de la última vez y lo que valía en ella.
    let mut empty = Choice::default();
    empty.fill(last.clone());
    assert_eq!(empty, last);
}

/// Mientras se buscan se puede crear con el de la última vez; después, con el motivo de cada uno.
#[test]
fn los_agentes_salen_con_lo_que_les_pasa() {
    let mut known = known(Ok(repository(&[])));
    known.photo = Arc::new(photo([session(1, "/web", IDLE)]));
    let found = known.agents.take();
    let early = shown(&choice(), &known);
    assert_eq!(early.agents.len(), 1);
    let line = &early.agents[0].line;
    let line = (line.name.as_str(), line.note.as_deref());
    assert_eq!(line, ("Claude Code", Some("El de la última vez")));
    assert_eq!(early.agent, Some(0));
    assert_eq!(early.agents_note, Some("Buscando agentes…"));
    assert!(early.is_searching);
    assert!(early.can_create());
    // La primera vez no hay ninguno que enseñar.
    assert!(shown(&Choice::default(), &known).agents.is_empty());

    known.agents = found;
    known.agents.as_mut().unwrap()[0].agent.verified = true;
    known
        .agents
        .as_mut()
        .unwrap()
        .push(agent("opencode", Err(DetectError::NotInstalled)));
    let later = shown(&choice(), &known);
    let lines = later.agents.iter();
    let lines = lines.map(|one| {
        let note = one.line.note.as_deref().unwrap();
        (one.line.name.as_str(), note, one.can_be_chosen)
    });
    let expected = [
        ("Claude Code", "2.1.3", true),
        ("Codex", "2.1.3 · sin probar todavía con Termigod", true),
        ("opencode", "No está en el PATH", false),
    ];
    assert_eq!(lines.collect::<Vec<_>>(), expected);
    assert_eq!((later.agents_note, later.is_searching), (None, false));
    assert_eq!(known.first_agent(), Some(agent_id("claude-code")));

    known.agents = Some(vec![agent("Codex", Err(DetectError::NotInstalled))]);
    let none = shown(&choice(), &known).agents_note.unwrap();
    assert!(none.starts_with("No se puede usar ninguno."), "{none}");
}

/// Se manda la rama que se enseña, y no «la de ahora», que puede cambiar con el cuadro abierto.
#[test]
fn las_ramas_empiezan_por_la_de_ahora() {
    let others = [
        "refs/heads/dev",
        "refs/heads/-f",
        "refs/heads/a\u{202E}txt.exe",
        "refs/heads/no-es-\u{FFFD}",
        "refs/remotes/origin/main",
    ];
    let mut known = known(Ok(repository(&others)));
    let mut choice = choice();
    let branches = known.branches(&choice).unwrap();
    let titles: Vec<_> = branches.items.iter().map(|one| &*one.title).collect();
    let expected = ["main, la de ahora", "dev", "-f", "atxt.exe", "origin/main"];
    assert_eq!(titles, expected);
    assert_eq!(branches.from().as_deref(), Some("refs/heads/main"));

    choice.from = Some("refs/heads/-f".to_owned());
    let chosen = known.branches(&choice).unwrap();
    assert_eq!((chosen.chosen, chosen.from()), (2, choice.from.clone()));
    // La que ya no está vuelve a la de ahora.
    choice.from = Some("refs/heads/borrada".to_owned());
    let gone = known.branches(&choice).unwrap();
    assert_eq!((gone.chosen, gone.from()), (0, branches.from()));

    // En un commit suelto, y en una rama que no es texto, el commit de la carpeta.
    choice.from = None;
    for (branch, title) in [
        (None, "El commit de ahora"),
        (Some("no-es-\u{FFFD}"), "no-es-\u{FFFD}, la de ahora"),
    ] {
        let mut info = repository(&["refs/heads/dev"]);
        info.repository.as_mut().unwrap().head.branch = branch.map(str::to_owned);
        known.looked = Some(("/web".into(), Ok(info)));
        let branches = known.branches(&choice).unwrap();
        assert_eq!((&*branches.items[0].title, branches.from()), (title, None));
        assert_eq!(branches.items.len(), 3);
    }
}

/// Lo que no se ve se marca: un salto de línea y un `\n` escrito se leen igual, y no son lo mismo.
#[test]
fn el_codigo_de_lo_que_no_se_ve_va_aparte() {
    let codes = |order: &str| {
        let mut run = Run::new(String::new());
        run.push(order);
        let codes = run
            .codes
            .iter()
            .map(|code| run.text[code.clone()].to_owned());
        (codes.collect::<Vec<_>>(), run.text)
    };
    let text = r"copy a C:\t\next".to_owned();
    assert_eq!(codes(&text), (vec![], text.clone()));
    let code = vec![r"\n".to_owned()];
    assert_eq!(codes("copy a C:\\t\next"), (code, text));
    let codes = codes("é\u{202E}\u{200B}ñ").0;
    assert_eq!(codes, [r"\u{202e}", r"\u{200b}"]);
}

/// El programa que ponen los ajustes también se ejecuta: se dice, con sus argumentos o solo.
#[test]
fn el_programa_de_los_ajustes_se_dice() {
    let program = if cfg!(windows) {
        "C:/otro sitio/agente.exe"
    } else {
        "/otro sitio/agente"
    };
    for (args, more) in [
        ("", ""),
        ("args = [\"--model\", \"opus\"]\n", " --model opus"),
    ] {
        let text = format!("[agents.claude-code]\nprogram = \"{program}\"\n{args}");
        let mut known = known(Ok(repository(&[])));
        known.settings = Arc::new(settings(&text));
        let runs = shown(&choice(), &known).runs;
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].label, "Tus ajustes abren Claude Code con");
        assert_eq!(runs[0].text, format!("\"{program}\"{more}"));
    }
}

/// Lo que se va a ejecutar se ve entero, también lo que no se ve.
#[test]
fn lo_que_se_ejecuta_se_ve_antes() {
    let text = "[agents.claude-code]\nargs = [\"--model\", \"opus 5\", \"\", \"a\\u202eb\"]\n";
    let with_order = |order: &str| {
        let mut info = repository(&[]);
        info.prepare = Some(order.to_owned());
        let mut known = known(Ok(info));
        known.settings = Arc::new(settings(text));
        known
    };
    let runs = |choice: &Choice, known: &Known| {
        let runs = shown(choice, known).runs.into_iter();
        runs.map(|run| (run.label, run.text)).collect::<Vec<_>>()
    };
    let order = "Tus ajustes ejecutan antes".to_owned();
    let args = "Tus ajustes abren Claude Code con".to_owned();
    let args = (args, r#"--model "opus 5" "" a\u{202e}b"#.to_owned());
    for (written, seen) in [
        ("npm install", "npm install"),
        (r"C:\a\b.cmd  --x", r"C:\a\b.cmd  --x"),
        ("npm i\nrm -rf /", r"npm i\nrm -rf /"),
        ("a\u{200B}b é", r"a\u{200b}b é"),
    ] {
        let expected = [(order.clone(), seen.to_owned()), args.clone()];
        assert_eq!(runs(&choice(), &with_order(written)), expected);
    }
    // En la carpeta del usuario no se ejecuta, y con otro agente los argumentos no son esos.
    let mut choice = choice();
    choice.wants_own = false;
    assert_eq!(runs(&choice, &with_order("npm install")), [args]);
    choice.agent = Some(agent_id("codex"));
    assert_eq!(runs(&choice, &with_order("npm install")), []);
}

#[test]
fn el_nombre_en_blanco_dice_cual_sera() {
    let known = known(Ok(repository(&[])));
    let hint = |choice: &Choice| shown(choice, &known).name_hint;
    assert_eq!(hint(&choice()), "En blanco, se llama «\u{2068}web\u{2069}»");
    let none = hint(&Choice::default());
    assert_eq!(none, "En blanco, se llama como la carpeta");
}

#[test]
fn por_donde_va_lo_dice_la_foto() {
    let mut known = known(Ok(repository(&[])));
    let progress = |known: &Known| {
        let shown = Shown::of(&choice(), known, Some(id(1)), Some("dos\nlíneas"));
        assert!(shown.is_creating() && !shown.can_create());
        assert_eq!(shown.error.as_deref(), Some("Dos líneas."));
        shown.progress.unwrap()
    };
    assert_eq!(progress(&known), "Creando…");
    for (phase, said) in [
        (Phase::Creating, "Preparando su carpeta…"),
        (Phase::Starting, "Lanzando Claude Code…"),
        (IDLE, "Lanzando Claude Code…"),
    ] {
        known.photo = Arc::new(photo([session(1, "/web", phase)]));
        assert_eq!(progress(&known), said);
    }
}
