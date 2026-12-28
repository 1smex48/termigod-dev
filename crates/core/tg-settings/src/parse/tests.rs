use std::path::Path;

use super::*;
use crate::{
    Binding, FontSize, Motion, Notifications, PrepareCommands, ProblemKind, ReviewComments, Theme,
};

const EXAMPLE: &str = include_str!("../../ejemplo.toml");

fn load(text: &str) -> LoadedSettings {
    parse(text.as_bytes()).unwrap_or_else(|problem| panic!("{problem}\n{text}"))
}

/// Carga un texto que no tiene ningún problema.
fn clean(text: &str) -> Settings {
    let loaded = load(text);
    assert_eq!(loaded.problems, [], "{text}");
    loaded.settings
}

fn rejected(bytes: &[u8]) -> Problem {
    let problem = parse(bytes).unwrap_err();
    assert_eq!(problem.kind(), ProblemKind::FileRejected);
    problem
}

/// Los problemas de un texto, como los lee el usuario.
fn messages(text: &str) -> Vec<String> {
    let problems = load(text).problems;
    for problem in &problems {
        assert_eq!(problem.kind(), ProblemKind::EntryIgnored);
    }
    problems.iter().map(ToString::to_string).collect()
}

/// Una ruta absoluta en el sistema en el que corre el test.
const ABSOLUTE: &str = if cfg!(windows) {
    r"D:\sesiones"
} else {
    "/var/tmp/sesiones"
};

#[test]
fn sin_nada_escrito_vale_todo_lo_de_serie() {
    for text in ["", "\n\n", "# solo un comentario", "[font]\n[terminal]\n"] {
        assert_eq!(clean(text), Settings::default(), "{text:?}");
    }
}

#[test]
fn los_valores_de_serie_de_los_ajustes() {
    let settings = Settings::default();
    assert_eq!(settings.appearance.theme, Theme::System);
    assert_eq!(settings.appearance.motion, Motion::System);
    assert!(settings.appearance.cursor_blink);
    assert_eq!(settings.font.family.as_str(), "Lilex");
    assert_eq!(settings.font.size.get(), 14.0);
    assert_eq!(settings.terminal.min_contrast.get(), 4.5);
    assert_eq!(settings.terminal.scrollback_lines.get(), 10_000);
    assert_eq!(settings.shell, None);
    assert!(settings.input.kitty_keyboard);
    assert!(settings.input.win32_input);
    assert!(!settings.recording.enabled);
    assert_eq!(settings.recording.directory, None);
    assert!(settings.sessions.resume_on_start);
    assert_eq!(settings.sessions.notifications, Notifications::All);
    assert_eq!(settings.worktrees.root, None);
    assert_eq!(settings.worktrees.prepare, PrepareCommands::default());
    for id in AGENT_IDS {
        assert_eq!(*settings.agents.get(id), AgentSettings::default());
    }
    assert!(settings.keybindings.is_empty());
}

/// El ejemplo dice los valores de serie: cargarlo no cambia nada.
#[test]
fn el_ejemplo_es_la_configuracion_de_serie() {
    assert_eq!(clean(EXAMPLE), Settings::default());
}

/// El ejemplo nombra todas las claves, y lo que lleva comentado también vale
/// al quitarle el `#`.
#[test]
fn el_ejemplo_nombra_todas_las_claves_y_lo_comentado_vale() {
    let mut uncommented = String::new();
    for line in EXAMPLE.lines() {
        let line = match line.strip_prefix("# ") {
            // Una clave: lo de antes del igual no lleva espacios.
            Some(rest)
                if rest
                    .split_once(" = ")
                    .is_some_and(|(key, _)| !key.contains(' ')) =>
            {
                rest
            }
            _ => line,
        };
        uncommented.push_str(line);
        uncommented.push('\n');
    }
    let root = if cfg!(windows) { r"D:\" } else { "/" };
    let uncommented = uncommented.replace(r"D:\", root);
    let settings = clean(&uncommented);
    assert!(settings.shell.is_some());
    assert!(settings.recording.directory.is_some());
    assert!(settings.worktrees.root.is_some());
    let repository = format!(r"{root}proyectos\web");
    let prepare = &settings.worktrees.prepare;
    assert!(prepare.for_repository(Path::new(&repository)).is_some());
    assert_eq!(settings.keybindings.iter().count(), 2);
    let has_line = |start: String| uncommented.lines().any(|line| line.starts_with(&start));
    for (section, keys) in SECTIONS {
        // La de los agentes solo lleva las suyas.
        if *section != AGENTS {
            assert!(has_line(format!("[{section}]")), "falta [{section}]");
        }
        for key in *keys {
            let is_there = has_line(format!("{key} = ")) || has_line(format!("[{section}.{key}]"));
            assert!(is_there, "falta {section}.{key}");
        }
    }
    for id in AGENT_IDS {
        assert!(has_line(format!("[{AGENTS}.{id}]")), "falta {id}");
    }
    // Las claves de un agente se enseñan en el primero.
    let claude = settings.agents.get("claude-code");
    assert!(claude.program.is_some() && !claude.args.is_empty());
    assert!(claude.review_comments.is_some());
    // Lo que pide permiso para todo no se enseña como algo normal.
    assert!(!uncommented.contains("--dangerously"));
}

/// Los agentes que se conocen aquí son los que tienen una definición, que están en otro
/// crate: `tg-settings` no depende de él, así que se leen sus archivos.
#[test]
fn los_agentes_son_los_que_se_saben_lanzar() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tg-agent-pty/agents");
    let files = std::fs::read_dir(folder).unwrap();
    let ids = files.map(|file| {
        let text = std::fs::read_to_string(file.unwrap().path()).unwrap();
        let table = DeTable::parse(&text).unwrap();
        let id = table.get_ref().get("id").unwrap().get_ref();
        id.as_str().unwrap().to_owned()
    });
    let mut ids: Vec<_> = ids.collect();
    ids.sort();
    assert_eq!(ids, AGENT_IDS);
}

/// El ejemplo dice qué se hace con cada agente si no se pone nada, que lo deciden las
/// definiciones: si cambia una, cambia también lo que dice. Y todas dan la señal sin la que no se
/// pulsa Intro, así que `"send"` se puede cumplir siempre: si llega una que no la dé, hay que
/// avisar aquí, al leer el archivo.
#[test]
fn lo_que_se_puede_pedir_con_los_comentarios_lo_admite_cada_agente() {
    assert!(EXAMPLE.contains("hoy, \"paste\" en los tres."));
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tg-agent-pty/agents");
    for id in AGENT_IDS {
        let text = std::fs::read_to_string(folder.join(format!("{id}.toml"))).unwrap();
        let table = DeTable::parse(&text).unwrap();
        let comments = table.get_ref().get("review_comments").unwrap().get_ref();
        let comments = comments.as_table().unwrap();
        let deliver = comments.get("deliver").unwrap().get_ref();
        let deliver = ReviewComments::from_toml(deliver);
        assert_eq!(deliver, Some(ReviewComments::Paste), "{id}");
        assert!(comments.get("sign").is_some(), "{id}");
    }
}

#[test]
fn se_leen_todos_los_ajustes() {
    let settings = clean(&format!(
        r#"
        [appearance]
        theme = "dark"
        motion = "reduced"
        cursor_blink = false
        [font]
        family = "Cascadia Mono"
        size = 13.5
        [terminal]
        min_contrast = 1
        scrollback_lines = 50_000
        [shell]
        program = "pwsh"
        args = ["-NoLogo", "-NoProfile"]
        [input]
        kitty_keyboard = false
        win32_input = false
        [recording]
        enabled = true
        directory = '{ABSOLUTE}'
        [sessions]
        resume_on_start = false
        notifications = "waiting"
        [worktrees]
        root = '{ABSOLUTE}'
        [worktrees.prepare]
        '{ABSOLUTE}' = " npm ci && npm run build "
        [agents.codex]
        program = '{ABSOLUTE}'
        args = ["--model", "a b", ""]
        [agents.opencode]
        program = "opencode"
        review_comments = "off"
        [keybindings]
        "Shift+Ctrl+T" = "terminal.new"
        "ctrl+shift+w" = false
        f11 = "window.full_screen"
        "#
    ));
    assert_eq!(settings.appearance.theme, Theme::Dark);
    assert_eq!(settings.appearance.motion, Motion::Reduced);
    assert!(!settings.appearance.cursor_blink);
    assert_eq!(settings.font.family.as_str(), "Cascadia Mono");
    assert_eq!(settings.font.size.get(), 13.5);
    assert!(settings.terminal.min_contrast.is_off());
    assert_eq!(settings.terminal.scrollback_lines.get(), 50_000);
    let shell = settings.shell.unwrap();
    assert_eq!(shell.program(), "pwsh");
    assert_eq!(shell.args(), ["-NoLogo", "-NoProfile"]);
    assert!(!settings.input.kitty_keyboard);
    assert!(!settings.input.win32_input);
    assert!(settings.recording.enabled);
    assert_eq!(
        settings.recording.directory.unwrap().as_path(),
        Path::new(ABSOLUTE)
    );
    assert!(!settings.sessions.resume_on_start);
    assert_eq!(settings.sessions.notifications, Notifications::Waiting);
    let absolute = Path::new(ABSOLUTE);
    assert_eq!(settings.worktrees.root.unwrap().as_path(), absolute);
    assert_eq!(
        settings.worktrees.prepare.for_repository(absolute),
        Some("npm ci && npm run build")
    );
    let codex = settings.agents.get("codex");
    assert_eq!(codex.program.as_ref().unwrap().as_path(), absolute);
    // Tal cual, cada uno entero.
    assert_eq!(codex.args, ["--model", "a b", ""]);
    // Sin poner, decide la definición de cada agente, que aquí no se conoce.
    assert_eq!(codex.review_comments, None);
    let opencode = settings.agents.get("opencode");
    assert_eq!(opencode.program.as_ref().unwrap().as_str(), "opencode");
    assert_eq!(opencode.args, [""; 0]);
    assert_eq!(opencode.review_comments, Some(ReviewComments::Off));
    let claude = settings.agents.get("claude-code");
    assert_eq!(*claude, AgentSettings::default());
    let bindings: Vec<_> = settings
        .keybindings
        .iter()
        .map(|(combo, binding)| (combo.to_string(), binding.clone()))
        .collect();
    let action = |name: &str| Binding::Action(name.parse().unwrap());
    assert_eq!(bindings.len(), 3);
    assert!(bindings.contains(&("ctrl+shift+t".to_owned(), action("terminal.new"))));
    assert!(bindings.contains(&("ctrl+shift+w".to_owned(), Binding::Unbound)));
    assert!(bindings.contains(&("f11".to_owned(), action("window.full_screen"))));
}

#[test]
fn los_demas_valores_de_los_enumerados() {
    let settings = clean("[appearance]\ntheme = \"light\"\nmotion = \"full\"");
    assert_eq!(settings.appearance.theme, Theme::Light);
    assert_eq!(settings.appearance.motion, Motion::Full);
    for (text, expected) in [
        ("all", Notifications::All),
        ("waiting", Notifications::Waiting),
        ("off", Notifications::Off),
    ] {
        let settings = clean(&format!("[sessions]\nnotifications = \"{text}\""));
        assert_eq!(settings.sessions.notifications, expected);
    }
    for (text, expected) in [
        ("send", ReviewComments::Send),
        ("paste", ReviewComments::Paste),
        ("off", ReviewComments::Off),
    ] {
        // Basta con eso para que un agente tenga algo puesto, y es solo suyo.
        let settings = clean(&format!("[agents.codex]\nreview_comments = \"{text}\""));
        let codex = settings.agents.get("codex");
        assert_eq!(codex.review_comments, Some(expected));
        assert_eq!(settings.agents.get("opencode").review_comments, None);
    }
}

/// Fusionar es cambiar solo lo escrito: cada clave, sola, deja las demás como
/// estaban.
#[test]
fn una_clave_escrita_no_cambia_las_demas() {
    let mut expected = Settings::default();
    expected.font.size = FontSize::new(20.0).unwrap();
    assert_eq!(clean("[font]\nsize = 20"), expected);

    let mut expected = Settings::default();
    expected.input.win32_input = false;
    assert_eq!(clean("[input]\nwin32_input = false"), expected);
}

/// Las tres formas de TOML de escribir lo mismo.
#[test]
fn vale_cualquier_forma_de_toml() {
    let expected = clean("[font]\nsize = 20\nfamily = \"Consolas\"");
    for text in [
        "font.size = 20\nfont.family = \"Consolas\"",
        "font = { size = 20, family = \"Consolas\" }",
        "\"font\".\"size\" = 0x14\nfont.family = 'Consolas'",
        "[font]\r\nsize = 20\r\nfamily = \"Consolas\"\r\n",
        "\u{feff}[font]\nsize = 2e1\nfamily = \"Consolas\"",
    ] {
        assert_eq!(clean(text), expected, "{text:?}");
    }
}

/// Un valor que no vale se cambia por el de serie, el aviso dice dónde está y
/// qué vale, y lo demás del archivo se usa.
#[test]
fn un_valor_que_no_vale_se_dice_y_no_estropea_lo_demas() {
    let size = "`font.size` tiene que ser un número de 6 a 72; se usa 14";
    let contrast = "`terminal.min_contrast` tiene que ser un número de 1 a 21; se usa 4.5";
    let lines =
        "`terminal.scrollback_lines` tiene que ser un número entero de 0 a 100000; se usa 10000";
    let theme =
        "`appearance.theme` tiene que ser \"system\", \"light\" o \"dark\"; se usa \"system\"";
    let motion =
        "`appearance.motion` tiene que ser \"system\", \"reduced\" o \"full\"; se usa \"system\"";
    let blink = "`appearance.cursor_blink` tiene que ser true o false; se usa true";
    let family = "`font.family` tiene que ser el nombre de una fuente; se usa \"Lilex\"";
    let enabled = "`recording.enabled` tiene que ser true o false; se usa false";
    let resume = "`sessions.resume_on_start` tiene que ser true o false; se usa true";
    let notifications = "`sessions.notifications` tiene que ser \"all\", \"waiting\" o \"off\"; \
                         se usa \"all\"";
    for (section, key, value, message) in [
        ("font", "size", "0", size),
        ("font", "size", "-1", size),
        ("font", "size", "nan", size),
        ("font", "size", "inf", size),
        ("font", "size", "10_000", size),
        ("font", "size", "99999999999999999999999", size),
        ("font", "size", "1e999", size),
        ("font", "size", "\"14\"", size),
        ("font", "size", "true", size),
        ("font", "size", "[14]", size),
        ("font", "size", "{}", size),
        ("font", "size", "2026-12-22", size),
        ("terminal", "min_contrast", "0", contrast),
        ("terminal", "min_contrast", "21.1", contrast),
        ("terminal", "min_contrast", "nan", contrast),
        ("terminal", "scrollback_lines", "-1", lines),
        ("terminal", "scrollback_lines", "100_001", lines),
        ("terminal", "scrollback_lines", "10000.0", lines),
        (
            "terminal",
            "scrollback_lines",
            "99999999999999999999",
            lines,
        ),
        ("appearance", "theme", "\"Dark\"", theme),
        ("appearance", "theme", "\"\"", theme),
        ("appearance", "theme", "1", theme),
        ("appearance", "motion", "\"none\"", motion),
        ("appearance", "motion", "false", motion),
        ("appearance", "cursor_blink", "\"true\"", blink),
        ("appearance", "cursor_blink", "0", blink),
        ("font", "family", "\"\"", family),
        ("font", "family", "[\"Lilex\"]", family),
        ("recording", "enabled", "1", enabled),
        ("sessions", "resume_on_start", "\"no\"", resume),
        ("sessions", "notifications", "false", notifications),
        ("sessions", "notifications", "\"none\"", notifications),
    ] {
        let text = format!("# á\n[{section}]\n{key} = {value}\n[shell]\nprogram = \"fish\"\n");
        let column = key.len() + 4;
        assert_eq!(
            messages(&text),
            [format!("línea 3, columna {column}: {message}")],
            "{value}"
        );
        let settings = load(&text).settings;
        assert_eq!(settings.shell.as_ref().unwrap().program(), "fish");
        let expected = Settings {
            shell: settings.shell.clone(),
            ..Settings::default()
        };
        assert_eq!(settings, expected, "{value}");
    }
}

#[test]
fn un_shell_que_no_vale_no_se_usa_ni_deja_argumentos_sueltos() {
    for (text, expected) in [
        (
            "[shell]\nprogram = './fish'",
            vec![
                "línea 2, columna 11: `shell.program` tiene que ser el nombre de un programa \
                 o su ruta absoluta",
            ],
        ),
        (
            "[shell]\nprogram = 7\nargs = [\"-l\"]",
            vec![
                "línea 2, columna 11: `shell.program` tiene que ser",
                "línea 3, columna 8: `shell.args` no se usa: falta un `shell.program` que valga",
            ],
        ),
        (
            "[shell]\nargs = [\"-l\"]",
            vec!["línea 2, columna 8: `shell.args` no se usa: falta"],
        ),
    ] {
        let found = messages(text);
        assert_eq!(found.len(), expected.len(), "{found:?}");
        for (found, expected) in found.iter().zip(expected) {
            assert!(found.starts_with(expected), "{found}");
        }
        assert_eq!(load(text).settings, Settings::default());
    }
    for args in ["\"-l\"", "[\"-l\", 3]", "[\"a\\u0000b\"]"] {
        let text = format!("[shell]\nprogram = \"fish\"\nargs = {args}");
        let found = messages(&text);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(
            found[0].starts_with("línea 3, columna 8: `shell.args` tiene que ser una lista"),
            "{found:?}"
        );
        assert_eq!(load(&text).settings.shell.unwrap().args(), [""; 0]);
    }
}

#[test]
fn una_carpeta_de_grabaciones_que_no_vale_deja_la_de_serie() {
    // La segunda lleva un tabulador: es "D:\temp" sin escapar.
    for value in ["'sesiones'", "\"D:\\temp\"", "true"] {
        let text = format!("[recording]\nenabled = true\ndirectory = {value}");
        let found = messages(&text);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(
            found[0].starts_with(
                "línea 3, columna 13: `recording.directory` tiene que ser una ruta absoluta"
            ),
            "{found:?}"
        );
        let recording = load(&text).settings.recording;
        assert!(recording.enabled);
        assert_eq!(recording.directory, None);
    }
}

/// Una que ya valía antes de que hubiera worktrees: con otra, lo grabado iría a un sitio que el
/// usuario no eligió.
#[test]
fn la_carpeta_de_grabaciones_puede_subir() {
    let up = format!("{ABSOLUTE}/../otra");
    let recording = clean(&format!("[recording]\ndirectory = '{up}'\n")).recording;
    assert_eq!(recording.directory.unwrap().as_path(), Path::new(&up));
}

/// Con `..`, qué carpeta es depende de los enlaces que haya por el camino.
#[test]
fn una_raiz_de_worktrees_que_no_vale_deja_la_de_serie() {
    let up = format!("'{ABSOLUTE}/../wt'");
    for value in ["'wt'", "'~/wt'", "\"D:\\temp\"", "7", up.as_str()] {
        let text = format!("[worktrees]\nroot = {value}\n[font]\nsize = 20\n");
        let found = messages(&text);
        assert_eq!(found.len(), 1, "{found:?}");
        let start = "línea 2, columna 8: `worktrees.root` tiene que ser una ruta absoluta";
        assert!(found[0].starts_with(start), "{found:?}");
        assert!(found[0].contains("sin `..`"), "{found:?}");
        assert!(found[0].ends_with("; se usa la carpeta de datos de Termigod"));
        let settings = load(&text).settings;
        assert_eq!(settings.worktrees.root, None);
        assert_eq!(settings.font.size.get(), 20.0);
    }
}

/// Dos carpetas absolutas que no están en ningún disco.
fn two_repositories() -> [String; 2] {
    ["uno", "dos"].map(|name| format!("{ABSOLUTE}/no-existe/{name}"))
}

/// Cada orden vale para su repositorio. Una que no vale no se usa, y las demás sí.
#[test]
fn una_orden_de_preparacion_que_no_vale_se_dice_y_las_demas_se_usan() {
    let [one, two] = two_repositories();
    let order = "la orden de esta carpeta no se usa: tiene que ser un texto de una sola línea, \
                 como \"npm install\"";
    for value in [
        "\"\"",
        "\"  \"",
        "true",
        "[\"npm\"]",
        "\"a\\nb\"",
        "'''\na\nb'''",
    ] {
        let text = format!("[worktrees.prepare]\n'{one}' = {value}\n'{two}' = \"make\"\n");
        let column = one.chars().count() + 6;
        let expected = format!("línea 2, columna {column}: {order}");
        assert_eq!(messages(&text), [expected], "{value}");
        let prepare = load(&text).settings.worktrees.prepare;
        assert_eq!(prepare.for_repository(Path::new(&one)), None);
        assert_eq!(prepare.for_repository(Path::new(&two)), Some("make"));
    }
    let up = format!("{ABSOLUTE}/../web").replace('\\', "/");
    for folder in ["web", "./web", "~/web", "C:\temp", "", up.as_str()] {
        let key = folder.replace('\t', "\\t");
        let text = format!("[worktrees.prepare]\n\"{key}\" = \"npm ci\"\n'{two}' = \"make\"\n");
        let found = messages(&text);
        assert_eq!(found.len(), 1, "{found:?}");
        let start = "línea 2, columna 1: la orden de esta carpeta no se usa: la carpeta tiene \
                     que ser una ruta absoluta";
        assert!(found[0].starts_with(start), "{found:?}");
        let prepare = load(&text).settings.worktrees.prepare;
        assert_eq!(prepare.for_repository(Path::new(&two)), Some("make"));
    }
}

/// Es fácil escribirla en la sección de al lado, o al final del archivo, y ahí también lleva
/// el nombre de la cuenta del usuario.
#[test]
fn una_orden_de_preparacion_fuera_de_su_seccion_dice_donde_va_sin_la_carpeta() {
    let [one, _] = two_repositories();
    for section in [
        "",
        "[worktrees]",
        "[font]",
        "[agents]",
        "[agents.codex]",
        "[keybindings]",
    ] {
        assert_eq!(
            messages(&format!("{section}\n'{one}' = \"npm install\"\n")),
            [
                "línea 2, columna 1: la orden de esta carpeta no se usa: tiene que ir en \
                 [worktrees.prepare]"
            ],
            "{section}"
        );
    }
    // Una combinación con la barra no es una carpeta.
    let found = messages("[keybindings]\n\"/\" = 1\n\"ctrl+/\" = 1\n");
    assert!(!found.concat().contains("carpeta"), "{found:?}");
}

/// La misma carpeta escrita de dos formas: vale la primera del archivo, aunque la tabla
/// de TOML las ordene por su texto.
#[test]
fn de_dos_ordenes_para_la_misma_carpeta_vale_la_primera() {
    let [one, two] = two_repositories();
    let again = one.replace("no-existe", "/no-existe/.");
    let text = format!(
        "[worktrees.prepare]\n'{one}/' = \"make\"\n\n'{two}' = \"npm ci\"\n'{again}' = \"rm\"\n"
    );
    assert_eq!(
        messages(&text),
        [
            "línea 5, columna 1: la orden de esta carpeta no se usa: es la misma carpeta que la \
             de la línea 2"
        ]
    );
    let prepare = load(&text).settings.worktrees.prepare;
    assert_eq!(prepare.for_repository(Path::new(&one)), Some("make"));
    assert_eq!(prepare.for_repository(Path::new(&two)), Some("npm ci"));
    // Una que no vale no ocupa la carpeta.
    let text = format!("[worktrees.prepare]\n'{one}/' = 1\n'{one}' = \"make\"\n");
    assert_eq!(messages(&text).len(), 1);
    let prepare = load(&text).settings.worktrees.prepare;
    assert_eq!(prepare.for_repository(Path::new(&one)), Some("make"));
}

/// Con decenas de miles de carpetas, leerlas no puede costar el cuadrado: esto se lee en
/// cada cambio del archivo.
#[test]
fn miles_de_ordenes_se_leen_enseguida() {
    let lines = (0..20_000).map(|n| format!("'{ABSOLUTE}/{n}' = 'a'\n'{ABSOLUTE}//{n}' = 'b'\n"));
    let text = format!("[worktrees.prepare]\n{}", lines.collect::<String>());
    let loaded = load(&text);
    assert_eq!(loaded.problems.len(), MAX_PROBLEMS + 1);
    let last = format!("{ABSOLUTE}/19999");
    assert_eq!(
        loaded
            .settings
            .worktrees
            .prepare
            .for_repository(Path::new(&last)),
        Some("a")
    );
}

/// Lo de un agente que no vale se dice con su sitio, y lo demás suyo se usa.
#[test]
fn lo_que_no_vale_de_un_agente_se_dice_y_lo_demas_se_usa() {
    let program = "`agents.codex.program` tiene que ser el nombre de un programa o su ruta \
                   absoluta; se usa el que encuentre Termigod";
    for value in ["\"./codex\"", "\"bin/codex\"", "'~/codex'", "\"\"", "true"] {
        let text = format!("[agents.codex]\nprogram = {value}\nargs = [\"-a\"]");
        let expected = format!("línea 2, columna 11: {program}");
        assert_eq!(messages(&text), [expected], "{value}");
        let settings = load(&text).settings;
        let codex = settings.agents.get("codex");
        assert_eq!(codex.program, None);
        // Al revés que en el shell: el programa que se encuentre es el mismo agente.
        assert_eq!(codex.args, ["-a"]);
    }
    let args = "`agents.codex.args` tiene que ser una lista de textos, como [\"-l\"]; se usa \
                ninguno";
    for value in ["\"-a\"", "[\"-a\", 3]", "[\"a\\u0000b\"]", "{ a = 1 }"] {
        let text = format!("[agents.codex]\nargs = {value}\nprogram = \"codex\"");
        let expected = format!("línea 2, columna 8: {args}");
        assert_eq!(messages(&text), [expected], "{value}");
        let settings = load(&text).settings;
        let codex = settings.agents.get("codex");
        assert_eq!(codex.program.as_ref().unwrap().as_str(), "codex");
        // Ni siquiera los que sí eran textos: a medias podrían querer decir otra cosa.
        assert_eq!(codex.args, [""; 0]);
    }
    let comments = "`agents.codex.review_comments` tiene que ser \"send\", \"paste\" o \"off\"; \
                    se usa lo de serie de ese agente";
    for value in ["\"Paste\"", "\"enter\"", "\"\"", "false", "[\"send\"]"] {
        let text = format!("[agents.codex]\nreview_comments = {value}\nargs = [\"-a\"]");
        let expected = format!("línea 2, columna 19: {comments}");
        assert_eq!(messages(&text), [expected], "{value}");
        let settings = load(&text).settings;
        let codex = settings.agents.get("codex");
        assert_eq!(codex.review_comments, None);
        assert_eq!(codex.args, ["-a"]);
    }
}

#[test]
fn un_agente_que_no_se_conoce_se_dice() {
    let agents = "los agentes son claude-code, codex y opencode, cada uno en su sección, como \
                  [agents.codex]";
    let text = concat!(
        "[agents]\n",
        "program = \"claude\"\n",
        "codex = \"C\"\n",
        "[agents.claude]\n",
        "args = [\"-a\"]\n",
        "[agents.Codex]\n",
        "[agents.opencode]\n",
        "args = [\"-b\"]\n",
        "model = \"x\"\n",
    );
    assert_eq!(
        messages(text),
        [
            format!("línea 2, columna 1: no se conoce `agents.program`; {agents}"),
            "línea 3, columna 9: `agents.codex` tiene que ser una sección, [agents.codex], con \
             program, args y review_comments debajo"
                .to_owned(),
            format!("línea 4, columna 9: no se conoce `agents.claude`; {agents}"),
            format!("línea 6, columna 9: no se conoce `agents.Codex`; {agents}"),
            "línea 9, columna 1: no se conoce `agents.opencode.model`; en [agents.opencode] \
             valen program, args y review_comments"
                .to_owned(),
        ]
    );
    let agents = load(text).settings.agents;
    assert_eq!(agents.get("opencode").args, ["-b"]);
    // Lo de uno que no se conoce no vale para nadie.
    for id in ["claude", "claude-code", "codex", "Codex"] {
        assert_eq!(*agents.get(id), AgentSettings::default(), "{id}");
    }
}

/// Una versión anterior de la app lee así el archivo de una posterior: usa lo
/// que conoce y avisa de lo demás.
#[test]
fn una_clave_desconocida_se_dice_y_lo_demas_se_usa() {
    let text = "nueva = 1\n[font]\nsize = 20\nweight = 500\n[panels]\na = 1\nb = 2\n[[mas]]\n";
    assert_eq!(
        messages(text),
        [
            "línea 1, columna 1: no se conoce `nueva`; las secciones son [appearance], [font], \
             [terminal], [shell], [input], [recording], [sessions], [worktrees], [agents] y \
             [keybindings]",
            "línea 4, columna 1: no se conoce `font.weight`; en [font] valen family y size",
            "línea 5, columna 2: no se conoce `panels`; las secciones son [appearance], [font], \
             [terminal], [shell], [input], [recording], [sessions], [worktrees], [agents] y \
             [keybindings]",
            "línea 8, columna 3: no se conoce `mas`; las secciones son [appearance], [font], \
             [terminal], [shell], [input], [recording], [sessions], [worktrees], [agents] y \
             [keybindings]",
        ]
    );
    assert_eq!(load(text).settings.font.size.get(), 20.0);
}

#[test]
fn una_clave_fuera_de_su_seccion_dice_donde_va() {
    assert_eq!(
        messages("theme = \"dark\"\n[terminal]\ncursor_blink = false\n"),
        [
            "línea 1, columna 1: no se conoce `theme`; esa clave va en [appearance]",
            "línea 3, columna 1: no se conoce `terminal.cursor_blink`; esa clave va en [appearance]",
        ]
    );
}

#[test]
fn una_seccion_que_no_es_una_tabla_se_dice() {
    for (text, message) in [
        (
            "font = \"Lilex\"",
            "línea 1, columna 8: `font` tiene que ser una sección, [font], con family y size debajo",
        ),
        (
            "[[font]]\nsize = 20",
            "línea 1, columna 1: `font` tiene que ser una sección, [font], con family y size debajo",
        ),
        (
            "keybindings = false",
            "línea 1, columna 15: `keybindings` tiene que ser una sección, [keybindings], con los \
             atajos debajo",
        ),
        (
            "agents = \"codex\"",
            "línea 1, columna 10: `agents` tiene que ser una sección, [agents], con una sección \
             por agente, como [agents.codex], debajo",
        ),
        // Una sola orden para todos los repositorios no se puede poner.
        (
            "[worktrees]\nprepare = \"npm ci\"",
            "línea 2, columna 11: `worktrees.prepare` tiene que ser una sección, \
             [worktrees.prepare], con la carpeta de cada repositorio y su orden debajo",
        ),
    ] {
        assert_eq!(messages(text), [message], "{text}");
        assert_eq!(load(text).settings, Settings::default());
    }
}

#[test]
fn un_atajo_que_no_vale_se_dice_y_los_demas_se_usan() {
    let text = concat!(
        "[keybindings]\n",
        "\"ctrl+shft+t\" = \"grupo.uno\"\n",
        "\"ctrl+n\" = \"Nueva\"\n",
        "\"ctrl+m\" = true\n",
        "\"ctrl+o\" = [\"grupo.uno\"]\n",
        "\"ctrl+b\" = \"grupo.dos\"\n",
    );
    let found = messages(text);
    assert_eq!(found.len(), 4, "{found:?}");
    assert!(found[0].starts_with(
        "línea 2, columna 1: la combinación `ctrl+shft+t` no vale: no se conoce el modificador \
         `shft`"
    ));
    for (message, line, combo) in [
        (&found[1], 3, "ctrl+n"),
        (&found[2], 4, "ctrl+m"),
        (&found[3], 5, "ctrl+o"),
    ] {
        assert_eq!(
            *message,
            format!(
                "línea {line}, columna 12: el atajo `{combo}` no se usa: su valor tiene que ser el \
                 nombre de una acción, como \"grupo.accion\", o false para quitarlo"
            )
        );
    }
    let bindings = load(text).settings.keybindings;
    assert_eq!(bindings.iter().count(), 1);
    assert_eq!(
        bindings.get("ctrl+b".parse().unwrap()),
        Some(&Binding::Action("grupo.dos".parse().unwrap()))
    );
}

/// Dos formas de la misma combinación: vale la primera del archivo, aunque la
/// tabla de TOML las ordene por su texto.
#[test]
fn de_dos_atajos_iguales_vale_el_primero_del_archivo() {
    let text = concat!(
        "[keybindings]\n",
        "f1 = \"grupo.dos\"\n",
        "\"shift+ctrl+t\" = \"grupo.uno\"\n",
        "\n",
        "\"Ctrl+Shift+T\" = false\n",
    );
    assert_eq!(
        messages(text),
        [
            "línea 5, columna 1: el atajo `Ctrl+Shift+T` no se usa: es el mismo que el de la \
             línea 3"
        ]
    );
    assert_eq!(
        load(text)
            .settings
            .keybindings
            .get("ctrl+shift+t".parse().unwrap()),
        Some(&Binding::Action("grupo.uno".parse().unwrap()))
    );
    // Una entrada que no vale no ocupa la combinación.
    let text = "[keybindings]\n\"shift+ctrl+t\" = 1\n\"ctrl+shift+t\" = false\n";
    assert_eq!(messages(text).len(), 1);
    assert_eq!(
        load(text)
            .settings
            .keybindings
            .get("ctrl+shift+t".parse().unwrap()),
        Some(&Binding::Unbound)
    );
}

/// Los errores que hacen que el archivo entero no se entienda, con su sitio y
/// en español.
#[test]
fn un_archivo_que_no_es_toml_se_rechaza_entero() {
    for (text, line, column, message) in [
        (
            "[font]\nfamily = Lilex",
            2,
            10,
            "un texto va entre comillas",
        ),
        ("[font]\nsize = 14 px", 2, 8, "sin unidades"),
        ("[font]\nsize = 14px", 2, 8, "sin unidades"),
        ("[font]\nsize =", 2, 7, "falta el valor"),
        ("[font]\nsize = \n[input]", 2, 8, "falta el valor"),
        ("a = \"Lilex\nb = 1", 1, 11, "faltan las comillas"),
        ("a = 'Lilex\nb = 1", 1, 11, "faltan las comillas"),
        ("a = \"C:\\Users\\yo\"", 1, 10, "usa comillas simples"),
        ("a = \"D:\\sesiones\"", 1, 9, "usa comillas simples"),
        ("[font]\nsize = 1\nsize = 2", 3, 1, "está repetida"),
        ("[font]\nsize = 1\n[font]\n", 3, 2, "está repetida"),
        ("font = 1\nfont.size = 1", 2, 1, "ya tiene un valor"),
        ("[font]\nsize", 2, 5, "falta el `=`"),
        ("[font]\nsize 14", 2, 6, "falta el `=`"),
        ("[font]\n= 14", 2, 1, "falta el nombre"),
        ("[font\nsize = 14", 1, 6, "cierra el nombre de la sección"),
        ("[[font]\nsize = 14", 1, 8, "cierra el nombre de la sección"),
        ("[keybindings]\nctrl+t = false", 2, 5, "va entre comillas"),
        ("a = [\"a\" \"b\"]", 1, 10, "falta una coma"),
        ("a = [1,,2]", 1, 8, "sobra una coma"),
        ("a = [\"a\"", 1, 9, "cierra la lista"),
        ("a = { b = 1", 1, 12, "falta el `}`"),
        ("[font]\nsize = 14,5", 2, 10, "los decimales llevan punto"),
        ("a = True", 1, 5, "en minúsculas"),
        ("a = 014", 1, 5, "no puede empezar por cero"),
        ("a = 1\rb = 2", 1, 7, "retorno de carro"),
        // Uno de los que no se reconocen: queda el sitio.
        ("a = 2026-13-45", 1, 5, "esto no es TOML válido"),
    ] {
        let problem = rejected(text.as_bytes());
        let shown = problem.to_string();
        assert!(
            shown.starts_with(&format!("línea {line}, columna {column}: ")),
            "{text:?}: {shown}"
        );
        assert!(shown.contains(message), "{text:?}: {shown}");
        assert!(
            shown.ends_with("el archivo no se usa hasta que se corrija"),
            "{shown}"
        );
    }
}

#[test]
fn un_archivo_que_no_es_utf8_dice_como_guardarlo() {
    let utf16: Vec<u8> = "\u{feff}[font]"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    let problem = rejected(&utf16).to_string();
    assert!(problem.contains("UTF-16"), "{problem}");
    assert!(problem.contains("guárdalo como UTF-8"), "{problem}");
    let big_endian: Vec<u8> = utf16
        .chunks(2)
        .flat_map(|pair| [pair[1], pair[0]])
        .collect();
    assert!(rejected(&big_endian).to_string().contains("UTF-16"));

    // «fuente ñ» en Latin-1.
    let problem = rejected(b"[font]\nfamily = \"fuente \xf1\"").to_string();
    assert!(
        problem.starts_with("línea 2, columna 18: el archivo no está en UTF-8"),
        "{problem}"
    );
}

/// La columna cuenta caracteres, no bytes.
#[test]
fn la_columna_cuenta_caracteres() {
    let found = messages("font = { family = \"ñññ\", size = 0 }");
    assert!(found[0].starts_with("línea 1, columna 33: "), "{found:?}");
    // La marca BOM no es una columna: ningún editor la enseña.
    let found = messages("\u{feff}nueva = 1");
    assert!(found[0].starts_with("línea 1, columna 1: "), "{found:?}");
    // Tampoco si el archivo no es UTF-8, ni si no es TOML.
    for bytes in [&b"a = \"\xf1\""[..], b"a = x"] {
        let marked = [b"\xef\xbb\xbf", bytes].concat();
        assert_eq!(rejected(&marked), rejected(bytes));
    }
    let problem = rejected(b"\xef\xbb\xbfa = \"\xf1\"");
    assert_eq!(problem.position(), Some(Position { line: 1, column: 6 }));
}

/// Un valor puede ser privado: ningún mensaje lo repite.
#[test]
fn ningun_mensaje_lleva_valores_del_archivo() {
    let secret = "SECRETO";
    for text in [
        format!("[font]\nfamily = [\"{secret}\"]\nsize = \"{secret}\""),
        format!("[appearance]\ntheme = \"{secret}\"\nmotion = \"{secret}\""),
        format!("[shell]\nprogram = \"./{secret}\"\nargs = [\"{secret}\"]"),
        format!("[shell]\nprogram = \"a\"\nargs = [\"{secret}\", 1]"),
        format!("[recording]\ndirectory = \"{secret}\""),
        format!("[keybindings]\n\"ctrl+a\" = \"{secret}\""),
        format!("[sessions]\nnotifications = \"{secret}\""),
        format!("[worktrees]\nroot = \"{secret}\"\nprepare = \"{secret}\""),
        // La carpeta es una clave, y lleva el nombre de la cuenta del usuario.
        format!("[worktrees.prepare]\n\"{secret}\" = \"{secret}\""),
        format!("[worktrees.prepare]\n'{ABSOLUTE}/{secret}' = [\"{secret}\"]"),
        format!(
            "[worktrees.prepare]\n'{ABSOLUTE}/{secret}' = \"a\"\n'{ABSOLUTE}//{secret}' = \"{secret}\""
        ),
        format!("[worktrees]\n'{ABSOLUTE}/{secret}' = \"{secret}\""),
        format!("[agents.codex]\nprogram = \"./{secret}\"\nargs = [\"{secret}\", 1]"),
        format!("[agents]\ncodex = \"{secret}\""),
        format!("[agents.codex]\nreview_comments = \"{secret}\""),
        format!("otra = \"{secret}\""),
    ] {
        let found = messages(&text);
        assert!(!found.is_empty(), "{text}");
        assert!(!found.concat().contains(secret), "{found:?}");
    }
    for text in [
        format!("a = {secret}"),
        format!("a = \"{secret}"),
        format!("a = 1 # {secret}\na = 2 # {secret}"),
        format!("a = \"{secret}\\q\""),
        format!("a = [1 \"{secret}\"]"),
    ] {
        let found = rejected(text.as_bytes()).to_string();
        assert!(!found.contains(secret), "{found}");
    }
}

/// Una clave se cita recortada y sin caracteres de control.
#[test]
fn una_clave_enorme_se_cita_recortada() {
    let found = messages(&format!("{} = 1", "k".repeat(100_000)));
    assert!(found[0].chars().count() < 300, "{}", found[0]);
    let found = messages("\"a\\nb\\u001b[31m\" = 1");
    assert!(!found[0].contains(['\n', '\u{1b}']), "{found:?}");
}

/// Con miles de claves mal, los avisos se cortan y se dice cuántos faltan.
#[test]
fn los_avisos_tienen_un_tope() {
    let text: String = (0..2_000).map(|n| format!("k{n} = 1\n")).collect();
    let loaded = load(&text);
    assert_eq!(loaded.problems.len(), MAX_PROBLEMS + 1);
    // Salen los primeros del archivo, no los primeros por orden alfabético.
    for (index, problem) in loaded.problems[..MAX_PROBLEMS].iter().enumerate() {
        assert_eq!(problem.position().unwrap().line, index + 1);
    }
    let last = loaded.problems.last().unwrap();
    assert_eq!(last.position(), None);
    assert_eq!(
        last.to_string(),
        format!("y {} avisos más", 2_000 - MAX_PROBLEMS)
    );
    // Con uno de más, en singular; sin ninguno, nada.
    let unknown = |count| -> String { (0..count).map(|n| format!("k{n} = 1\n")).collect() };
    let found = messages(&unknown(MAX_PROBLEMS + 1));
    assert_eq!(found.len(), MAX_PROBLEMS + 1);
    assert_eq!(found[MAX_PROBLEMS], "y 1 aviso más");
    assert_eq!(messages(&unknown(MAX_PROBLEMS)).len(), MAX_PROBLEMS);
}

/// Cualquier corte del ejemplo, que es lo que se ve si se lee a medio
/// escribir, se acepta o se rechaza; nunca un pánico. Y un archivo con un
/// byte cambiado, igual.
#[test]
fn un_archivo_cortado_o_estropeado_nunca_es_un_panico() {
    let bytes = EXAMPLE.as_bytes();
    for end in 0..=bytes.len() {
        let _ = parse(&bytes[..end]);
    }
    for index in 0..bytes.len() {
        for byte in [0, b'"', b'\\', b'[', b'=', 0xff] {
            let mut broken = bytes.to_vec();
            broken[index] = byte;
            let _ = parse(&broken);
        }
    }
}

/// Ni mil corchetes anidados desbordan la pila.
#[test]
fn un_archivo_muy_anidado_se_rechaza() {
    let deep = format!("a = {}", "[".repeat(100_000));
    rejected(deep.as_bytes());
    let dotted = format!("{}a = 1", "a.".repeat(100_000));
    rejected(dotted.as_bytes());
}
