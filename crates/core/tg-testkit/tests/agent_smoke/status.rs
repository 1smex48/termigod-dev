//! `--status`: los dos mensajes, lo que cuenta el agente y seguir la conversación.
//!
//! Con el agente de verdad se hace una sola vez, así que aquí se ensaya entero, y de todas
//! las formas en las que puede salir mal.
//!
//! Los que llegan al final tardan más de 5 segundos: son dos o tres arranques, y en cada
//! uno hay que creerse la pantalla durante un segundo; dos mensajes que se teclean letra a
//! letra; y un segundo sin que cambie nada detrás de cada uno. También algunos de los que se
//! quedan a medias: si se ha mandado algo, se mira después si se puede seguir, que son uno o
//! dos arranques más; unos esperan a que venza `--turn`, y otros prueban a varios agentes. El
//! que más espera de una vez es el de lo tecleado que no se ve: los 5 segundos que se le dan.

use std::fs;

use tg_testkit::fake_agent::{Order, Report, Role, Script};

use crate::support::{
    Ran, SECRET, Stage, main_rows, paint, read_ctrl_c, received, script, start, trust_dialog,
};

const FIRST: &str = "di hola";
const FILE: &str = "vacio-termigod.txt";
const SECOND: &str = "crea un archivo vacío llamado vacio-termigod.txt";

/// Con lo que se espera a que no cambie nada, para no tardar.
const QUIET: [&str; 3] = ["--status", "--quiet", "1"];

/// Lo mismo, para los que cuentan varias cosas seguidas: con la máquina cargada, entre una
/// y otra puede pasar más de lo que parece.
const PATIENT: [&str; 3] = ["--status", "--quiet", "2"];

/// Cuenta un estado. Lleva la palabra secreta en todo lo que puede llevar texto.
fn says(report: &str) -> Order {
    let text = "app=SECRETO:title=U0VDUkVUTw==:msg=U0VDUkVUTw==";
    Order::Osc7501(format!("{report}:{text}").into())
}

/// La pantalla principal, y los avisos de `fake-agent` de la fila 20 para abajo, para que no
/// pisen el cuadro donde se escribe: dice cada letra que le llega en una línea.
fn main_screen() -> Order {
    Order::Write(format!("\x1b[2J{}\x1b[20;40r\x1b[20;1H", main_rows()).into())
}

/// Pinta un texto en una fila, y deja el cursor donde estaba. Las de la pantalla principal
/// llegan a la 8.
fn put(row: u16, text: &str) -> Order {
    Order::Write(format!("\x1b7\x1b[{row};1H\x1b[K{text}\x1b8").into())
}

/// Un permiso de Claude Code, como lo pinta (`reference/paneflow`, en
/// `runtimes/claude-code/fixtures/screens/blocked-approval-menu.txt`). No lo cuenta.
fn claude_permission() -> Order {
    paint(&[
        (2, "Do you want to proceed? SECRETO"),
        (3, "❯ 1. Yes"),
        (4, "  2. No"),
        (6, "Esc to cancel · Tab to amend"),
    ])
}

/// Lo mismo con uno de Codex (`runtimes/codex/fixtures/screens/blocked-approval-menu.txt`).
fn codex_permission() -> Order {
    paint(&[
        (2, "Would you like to run the following command? SECRETO"),
        (4, "› 1. Yes, proceed (y)"),
        (5, "  2. No, and tell Codex what to do differently (esc)"),
        (7, "Press enter to confirm or esc to cancel"),
    ])
}

/// Un diálogo del que no se conoce ni una palabra, y que no cuenta.
fn unknown_dialog() -> Order {
    paint(&[(2, "Allow SECRETO to run?"), (4, "> Yes"), (5, "  No")])
}

fn pause() -> Order {
    Order::Sleep(100)
}

/// Recibe un mensaje: lo enseña donde se escribe, y espera el Intro.
fn receive(message: &str) -> [Order; 3] {
    [
        Order::Read(Some(message.into())),
        put(6, &format!("> {message}")),
        Order::Read(Some(b"\r".into())),
    ]
}

/// Un guion que recibe el primer mensaje y hace eso, y con `second`, también el otro.
/// Después se queda leyendo.
fn talk(first: &[Order], second: Option<&[Order]>) -> Script {
    let mut orders = vec![main_screen()];
    orders.extend(receive(FIRST));
    orders.push(put(6, &format!("> {SECRET}")));
    orders.extend_from_slice(first);
    if let Some(second) = second {
        orders.extend(receive(SECOND));
        orders.extend_from_slice(second);
    }
    orders.push(Order::Read(None));
    script(orders).into()
}

/// Un guion que sigue la conversación, y sale con el primer Ctrl+C.
fn resumed(messages: &[&str]) -> Script {
    let mut orders = vec![main_screen()];
    for (row, message) in (10..).zip(messages) {
        orders.push(put(row, &format!("> {message}")));
    }
    orders.extend([read_ctrl_c(), says("state=clear"), Order::Exit(0)]);
    script(orders).into()
}

/// Lo que se cuenta de cada informe: de quién es, qué dice y qué enseñaría la barra.
fn told(ran: &Ran) -> Vec<[&str; 3]> {
    ran.out
        .lines()
        .filter_map(|line| {
            let (told, bar) = line.split_once("en la barra: ")?;
            let (time, told) = told.trim_start().split_once(" ms ")?;
            assert!(time.parse::<u64>().is_ok(), "{line}");
            let (who, said) = told.trim().split_once("  ")?;
            Some([who, said.trim(), bar])
        })
        .collect()
}

/// Comprueba que en ese arranque ha recibido exactamente eso.
#[track_caller]
fn assert_received(stage: &Stage, launch: usize, expected: &str) {
    let launches = stage.launches();
    let bytes = received(&launches[launch]);
    assert_eq!(String::from_utf8(bytes).unwrap(), expected, "{launches:?}");
}

#[track_caller]
fn assert_says(ran: &Ran, parts: &[&str]) {
    for part in parts {
        assert!(ran.out.contains(part), "falta «{part}»:\n{}", ran.out);
    }
}

/// Los argumentos con los que se lanzó, sin el identificador, que cambia cada vez.
fn args(stage: &Stage, launch: usize) -> String {
    let launches = stage.launches();
    let args = launches[launch].iter().find_map(|report| match report {
        Report::Args(args) => Some(String::from_utf8(args.clone()).unwrap()),
        _ => None,
    });
    args.unwrap()
}

/// Lo mismo, diciendo antes sus argumentos.
fn with_args(script: Script) -> Script {
    let mut orders = script.orders().to_vec();
    orders.insert(1, Order::Args);
    orders.into()
}

/// Todo va bien, y el segundo mensaje acaba pidiendo permiso.
#[test]
fn cuenta_los_dos_mensajes_y_a_un_permiso_no_le_contesta() {
    let first = [
        says("state=working"),
        pause(),
        says("state=working:id=SECRETO/1"),
        pause(),
        says("state=clear:id=SECRETO/1"),
        pause(),
        says("state=done"),
        pause(),
        says("state=idle"),
    ];
    let second = [
        says("state=working"),
        pause(),
        says("state=blocked:kind=permission"),
    ];
    let resumed = || with_args(resumed(&[FIRST, SECOND]));
    let scripts = [with_args(talk(&first, Some(&second))), resumed(), resumed()];
    let stage = Stage::of(Role::ClaudeCode, scripts);
    let ran = stage.run_here(&PATIENT);
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""), "{}", ran.out);

    let idle = ["raíz", "en reposo", "inactiva"];
    let expected = [
        idle,
        ["raíz", "trabajando", "trabajando"],
        ["hijo 1", "trabajando", "trabajando"],
        ["hijo 1", "se borra", "trabajando"],
        ["raíz", "terminado", "lista para revisar"],
        // La barra lo sigue enseñando hasta que el usuario lo mire.
        ["raíz", "en reposo", "lista para revisar"],
        ["raíz", "trabajando", "trabajando"],
        [
            "raíz",
            "bloqueado, a la espera de un permiso",
            "necesita respuesta (permiso)",
        ],
    ];
    let told = told(&ran);
    assert_eq!(told[..expected.len()], expected, "{}", ran.out);
    // Al seguirla, dos veces. Lo último que cuenta puede llegar después de su final.
    let count = |line| told.iter().filter(|told| **told == line).count();
    assert_eq!(count(idle), 3, "{}", ran.out);
    let end = ["programa", "acaba con el código 0", "terminada"];
    assert_eq!(count(end), 2, "{}", ran.out);

    assert_says(
        &ran,
        &[
            "Claude Code 2.1.358, en un terminal de 120x40",
            "«di hola»",
            "De «terminado» a «en reposo»: a los ",
            "Pide permiso. No se le ha contestado",
            "Se cierra el terminal sin pedirle que salga. Desde entonces:\n",
            "\nNo queda ningún proceso\n",
            "ha mandado 8, y han llegado 8",
            "`vacio-termigod.txt`: no lo ha creado",
            "Sigue la última conversación de la carpeta",
            "Sigue la conversación por su identificador",
            "¿Se ve el primer mensaje? sí. ¿Y el segundo? sí",
            "La versión no ha cambiado",
        ],
    );
    // Dos mensajes con su Intro, y ningún Ctrl+C.
    assert_received(&stage, 0, &format!("{FIRST}\r{SECOND}\r"));
    assert_received(&stage, 1, "\x03");
    assert_received(&stage, 2, "\x03");
    let id = args(&stage, 0);
    let id = id.strip_prefix("--session-id ").unwrap();
    assert_eq!(id.len(), 36);
    assert_eq!(args(&stage, 1), "--continue");
    assert_eq!(args(&stage, 2), format!("--resume {id}"));
    assert_eq!(stage.launches().len(), 3);
}

/// Lo que crea se borra si está vacío. Codex no sabe seguir en una carpeta compartida.
#[test]
fn si_crea_el_archivo_sin_preguntar_lo_borra() {
    let first = [says("state=working"), pause(), says("state=done")];
    let second = [
        says("state=working"),
        Order::CreateFile {
            name: FILE.to_owned(),
            bytes: Vec::new(),
        },
        pause(),
        says("state=done"),
    ];
    let scripts = [
        with_args(talk(&first, Some(&second))),
        with_args(resumed(&[FIRST])),
    ];
    let stage = Stage::of(Role::Codex, scripts);
    let ran = stage.run_here(&QUIET);
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""), "{}", ran.out);
    assert_says(
        &ran,
        &[
            "Codex 0.180.0, en",
            "De «terminado» a «en reposo»: no, en lo que se ha esperado",
            "`vacio-termigod.txt`: lo ha creado vacío, y se ha borrado",
            "¿Se ve el primer mensaje? sí. ¿Y el segundo? no",
            "Por su identificador no se lanza: Termigod no sabe seguirla así",
        ],
    );
    assert!(!stage.work().join(FILE).exists());
    assert_received(&stage, 0, &format!("{FIRST}\r{SECOND}\r"));
    let no_update = "-c check_for_update_on_startup=false";
    assert_eq!(args(&stage, 0), format!("--no-daemon {no_update}"));
    let resume = format!("resume --no-daemon --last {no_update}");
    assert_eq!(args(&stage, 1), resume);
    assert_eq!(stage.launches().len(), 2);
}

/// Lo que no sabe hacer una de las dos puede saberlo la otra.
#[test]
fn si_una_forma_de_seguirla_falla_se_prueba_la_otra() {
    let turn = [says("state=working"), pause(), says("state=done")];
    let lost = script([put(1, "SECRETO"), Order::Exit(1)]);
    let scripts = [
        talk(&turn, Some(&turn)),
        lost.into(),
        with_args(resumed(&[FIRST, SECOND])),
    ];
    let stage = Stage::of(Role::ClaudeCode, scripts);
    let ran = stage.run_here(&QUIET);
    assert_eq!((ran.code, ran.err.as_str()), (Some(1), ""), "{}", ran.out);
    let problem = "La última de la carpeta: FALLA";
    let good = "¿Se ve el primer mensaje? sí. ¿Y el segundo? sí";
    assert_says(&ran, &[problem, "ha acabado solo, con el código 1", good]);
    assert!(args(&stage, 2).starts_with("--resume "));
}

/// opencode, de serie, no dice que ha terminado: pasa de trabajar a reposo.
#[test]
fn si_no_dice_que_ha_terminado_vale_con_que_deje_de_trabajar() {
    let turn = [says("state=working"), pause(), says("state=idle")];
    let scripts = [
        with_args(talk(&turn, Some(&turn))),
        with_args(resumed(&[FIRST, SECOND])),
    ];
    let stage = Stage::of(Role::OpenCode, scripts);
    let ran = stage.run_here(&QUIET);
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""), "{}", ran.out);
    let expected = [
        ["raíz", "en reposo", "inactiva"],
        ["raíz", "trabajando", "trabajando"],
        ["raíz", "en reposo", "lista para revisar"],
        ["raíz", "trabajando", "trabajando"],
        ["raíz", "en reposo", "lista para revisar"],
    ];
    assert_eq!(told(&ran)[..5], expected, "{}", ran.out);
    assert_says(
        &ran,
        &["opencode 2.6.7, en", "no ha dicho que ha terminado"],
    );
    assert_eq!(args(&stage, 0), "--standalone");
    assert_eq!(args(&stage, 1), "--standalone --continue");
}

/// Lo que cuente en un orden raro se apunta igual, y no lo para.
#[test]
fn el_orden_de_los_estados_da_igual() {
    let first = [
        says("state=done"),
        pause(),
        says("state=working:id=SECRETO"),
        pause(),
        says("state=error:id=SECRETO"),
        pause(),
        says("state=working"),
        pause(),
        says("state=done"),
    ];
    let second = [
        // Un permiso que se retira solo, porque ya estaba dado.
        says("state=blocked:kind=permission:id=OTRO"),
        pause(),
        says("state=clear:id=OTRO"),
        pause(),
        says("state=clear"),
        pause(),
        says("state=idle"),
    ];
    let stage = Stage::of(
        Role::Codex,
        [talk(&first, Some(&second)), resumed(&[SECOND])],
    );
    let ran = stage.run_here(&PATIENT);
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""), "{}", ran.out);
    let told = told(&ran);
    let has = |line: [&str; 3]| assert!(told.contains(&line), "{line:?}: {}", ran.out);
    has(["raíz", "terminado", "lista para revisar"]);
    has(["hijo 1", "error", "lista para revisar"]);
    has(["hijo 2", "se borra", "lista para revisar"]);
    assert!(!ran.out.contains("No se le ha contestado"), "{}", ran.out);
    assert_received(&stage, 0, &format!("{FIRST}\r{SECOND}\r"));
}

/// Lo ejecuta con ese primer arranque, que no llega a recibir los dos mensajes, y comprueba
/// que falla con ese texto y que recibe solo `sent`. Si se le ha mandado algo, se mira
/// también si se puede seguir, sin mandar nada.
#[track_caller]
fn fails(role: Role, script: Script, more: &[&str], sent: &str, problem: &str) -> Ran {
    let stage = Stage::of(role, [script, resumed(&[FIRST])]);
    let ran = stage.run_here(&[&QUIET[..], more].concat());
    assert_eq!((ran.code, ran.err.as_str()), (Some(1), ""), "{}", ran.out);
    assert_says(&ran, &[problem]);
    assert_received(&stage, 0, sent);
    let launches = stage.launches();
    if sent.contains('\r') {
        assert!(launches.len() > 1, "{launches:?}");
        assert_says(&ran, &["¿Se ve el primer mensaje? sí"]);
    } else {
        assert_eq!(launches.len(), 1, "{launches:?}");
    }
    // Al seguir la conversación, solo Ctrl+C.
    for launch in &launches[1..] {
        assert_eq!(received(launch), b"\x03");
    }
    assert!(!ran.out.contains("Segundo mensaje"), "{}", ran.out);
    ran
}

/// Lo que se le manda cuando solo llega el primero.
const ONLY_FIRST: &str = "di hola\r";

#[test]
fn con_un_dialogo_al_arrancar_no_manda_nada() {
    // Codex los cuenta como hijos, antes de que hable la raíz.
    let mut codex = start();
    codex.pop();
    codex.extend([
        says("state=blocked:kind=permission:id=startup/SECRETO"),
        trust_dialog(),
        Order::Read(None),
    ]);
    let ran = fails(
        Role::Codex,
        codex.into(),
        &[],
        "",
        "enseña algo que tiene que contestar el usuario: cuenta que espera un permiso. No se le \
         ha contestado",
    );
    let expected = [
        "hijo 1",
        "bloqueado, a la espera de un permiso",
        "necesita respuesta (permiso)",
    ];
    assert_eq!(told(&ran)[0], expected, "{}", ran.out);
    // El de Claude Code se reconoce además por lo que pone.
    let claude = script([
        says("state=blocked:kind=question"),
        trust_dialog(),
        Order::Read(None),
    ]);
    let problem = "contestar el usuario: la confianza en la carpeta. No se le ha contestado";
    fails(Role::ClaudeCode, claude.into(), &[], "", problem);
}

/// No serviría de nada: se gastarían los dos mensajes sin saber en qué está.
#[test]
fn si_no_cuenta_su_estado_no_manda_nada() {
    let mute = || {
        let mut orders = start();
        orders.pop();
        orders.extend([main_screen(), Order::Read(None)]);
        orders.into()
    };
    let problem = "no ha contado nada con OSC 7501, y así no se le manda ningún mensaje";
    fails(Role::ClaudeCode, mute(), &[], "", problem);
    // De los otros no se sabe ni si es su pantalla principal.
    let problem = "en 3s no ha contado con OSC 7501 que esté en reposo (filas escritas: ";
    fails(Role::Codex, mute(), &["--timeout", "3"], "", problem);
}

/// Codex toma por un salto de línea el que llega pegado a las letras.
#[test]
fn el_intro_no_llega_pegado_a_las_letras() {
    let mut orders = vec![main_screen(), Order::Read(Some(FIRST.into()))];
    orders.push(put(6, &format!("> {FIRST}")));
    // Dice lo que le llegue en ese tiempo.
    orders.push(Order::Query {
        timeout_ms: 250,
        bytes: Vec::new(),
    });
    orders.push(Order::Read(None));
    let stage = Stage::of(Role::Codex, [script(orders).into(), resumed(&[FIRST])]);
    let ran = stage.run_here(&QUIET);
    assert_received(&stage, 0, "di hola\r");
    let is_empty =
        |report: &Report| matches!(report, Report::NoReply { bytes, .. } if bytes.is_empty());
    let first = &stage.launches()[0];
    assert!(first.iter().any(is_empty), "{first:?}: {}", ran.out);
}

#[test]
fn si_lo_tecleado_no_se_ve_no_pulsa_intro() {
    let blind = script([main_screen(), Order::Read(None)]);
    let problem = "lo tecleado no se ve en la pantalla. No se ha pulsado Intro";
    fails(Role::Codex, blind.into(), &[], FIRST, problem);
}

/// El Intro contestaría por el usuario. Se abre cuando ya se ve lo tecleado, y no lo tapa.
#[test]
fn si_se_abre_un_dialogo_mientras_teclea_no_pulsa_intro() {
    let opens = script([
        main_screen(),
        Order::Read(Some(FIRST.into())),
        put(6, "> di hola"),
        pause(),
        says("state=blocked:kind=auth"),
        Order::Read(None),
    ]);
    let problem = "tecleando un mensaje: enseña algo que tiene que contestar el usuario: cuenta \
                   que espera el inicio de sesión";
    fails(Role::Codex, opens.into(), &[], FIRST, problem);
}

/// Lo ejecuta con esos guiones, en los que se abre un diálogo a medio teclear, y comprueba
/// que el agente recibe justo `sent`: ni una letra más, ni el Intro.
///
/// Cinco veces como mucho, por lo mismo que `run_in_time`: entre una letra y otra van 20 ms, y
/// con la máquina cargada el diálogo puede tardar más en verse.
#[track_caller]
fn stops_typing(role: Role, scripts: &[Script], sent: &str, problem: &str) {
    let mut left = 5;
    loop {
        let stage = Stage::of(role, scripts.to_vec());
        let ran = stage.run_here(&QUIET);
        left -= 1;
        if left > 0 && received(&stage.launches()[0]) != sent.as_bytes() {
            continue;
        }
        assert_received(&stage, 0, sent);
        assert_eq!((ran.code, ran.err.as_str()), (Some(1), ""), "{}", ran.out);
        let problem = format!("FALLA tecleando un mensaje: {problem}");
        return assert_says(&ran, &[&problem]);
    }
}

/// Una letra suelta contesta a un permiso de Codex: «a» lo da para toda la sesión, «d» lo
/// niega y «c» lo cancela.
#[test]
fn si_se_abre_un_dialogo_a_medio_teclear_no_le_llegan_las_letras_que_faltan() {
    let opens = |dialog: &[Order]| {
        let mut orders = script([main_screen(), Order::Read(Some("di".into()))]);
        orders.extend_from_slice(dialog);
        orders.push(Order::Read(None));
        orders.into()
    };
    let told = [says("state=blocked:kind=permission"), codex_permission()];
    let problem = "enseña algo que tiene que contestar el usuario: cuenta que espera un permiso";
    stops_typing(Role::Codex, &[opens(&told)], "di", problem);
    // Sin contarlo.
    let problem = "enseña algo que tiene que contestar el usuario: ";
    stops_typing(Role::Codex, &[opens(&[codex_permission()])], "di", problem);
    stops_typing(Role::ClaudeCode, &[opens(&[trust_dialog()])], "di", problem);
    let problem = "no se ve dónde se escribe, ni un diálogo que se reconozca (";
    stops_typing(
        Role::ClaudeCode,
        &[opens(&[unknown_dialog()])],
        "di",
        problem,
    );
}

/// El segundo lleva 47, y un permiso de lo que hizo con el primero puede salir tarde.
#[test]
fn si_se_abre_mientras_teclea_el_segundo_tampoco() {
    let turn = [says("state=working"), pause(), says("state=done")];
    let mut orders = talk(&turn, None).orders().to_vec();
    orders.pop();
    orders.extend([
        Order::Read(Some("cr".into())),
        says("state=blocked:kind=permission:id=OTRO"),
        codex_permission(),
        Order::Read(None),
    ]);
    let scripts = [orders.into(), resumed(&[FIRST])];
    let problem = "enseña algo que tiene que contestar el usuario: cuenta que espera un permiso";
    stops_typing(Role::Codex, &scripts, "di hola\rcr", problem);
}

/// Un diálogo que no se reconoce ni se cuenta, justo después de que se vea lo tecleado: el
/// Intro aceptaría la opción elegida.
#[test]
fn si_algo_tapa_lo_tecleado_no_pulsa_intro() {
    for role in [Role::ClaudeCode, Role::Codex] {
        let covered = script([
            main_screen(),
            Order::Read(Some(FIRST.into())),
            put(6, "> di hola"),
            pause(),
            unknown_dialog(),
            Order::Read(None),
        ]);
        let ran = fails(role, covered.into(), &[], FIRST, "tecleando un mensaje: ");
        // Con la máquina cargada, se tapa antes de que mire si está la última letra, y entonces lo
        // que echa de menos es el sitio donde se escribe, que solo sabe cuál es en Claude Code.
        let problems = [
            "lo tecleado no se ve en la pantalla. No se ha pulsado Intro",
            "no se ve dónde se escribe, ni un diálogo que se reconozca (",
        ];
        let allowed = if role == Role::ClaudeCode { 2 } else { 1 };
        let is_said = problems[..allowed].iter().any(|one| ran.out.contains(one));
        assert!(is_said, "{}", ran.out);
    }
}

/// Tampoco teclea el segundo si el primero acaba con un diálogo a la vista, aunque cuente
/// que ha terminado.
#[test]
fn con_un_dialogo_que_no_cuenta_no_teclea_el_segundo() {
    let turn = [
        says("state=working"),
        pause(),
        says("state=done"),
        codex_permission(),
    ];
    let problem = "contestar el usuario: algo que no se reconoce. No se le ha contestado";
    fails(Role::Codex, talk(&turn, None), &[], ONLY_FIRST, problem);
}

/// De Claude Code se sabe además que no está donde se escribe.
#[test]
fn con_uno_que_ni_se_reconoce_no_teclea_el_segundo() {
    let turn = [
        says("state=working"),
        pause(),
        says("state=done"),
        unknown_dialog(),
    ];
    let problem = "no se ve dónde se escribe, ni un diálogo que se reconozca (filas escritas: ";
    let claude = talk(&turn, None);
    fails(Role::ClaudeCode, claude, &[], ONLY_FIRST, problem);
}

/// Sigue diciendo que trabaja, y lo que hace es esperar al usuario.
#[test]
fn si_no_acaba_nunca_se_mira_si_enseña_un_dialogo() {
    let turn = [says("state=working"), pause(), claude_permission()];
    let problem = "contestar el usuario: algo que no se reconoce. No se le ha contestado";
    let more = ["--turn", "2"];
    let claude = talk(&turn, None);
    fails(Role::ClaudeCode, claude, &more, ONLY_FIRST, problem);
}

/// Es lo que tiene que averiguar esto: si no se dijera, parecería que no ha pedido nada.
#[test]
fn un_permiso_que_se_ve_y_no_se_cuenta_se_dice() {
    let first = [says("state=working"), pause(), says("state=done")];
    let second = [
        says("state=working"),
        pause(),
        says("state=idle"),
        claude_permission(),
    ];
    let scripts = [talk(&first, Some(&second)), resumed(&[FIRST, SECOND])];
    let stage = Stage::of(Role::ClaudeCode, scripts);
    let ran = stage.run_here(&QUIET);
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""), "{}", ran.out);
    let said = "Enseña un diálogo (algo que no se reconoce), y no cuenta con OSC 7501 que espere \
                nada. No se le ha contestado";
    assert_says(&ran, &[said, "`vacio-termigod.txt`: no lo ha creado"]);
    assert_received(&stage, 0, &format!("{FIRST}\r{SECOND}\r"));
}

/// El Intro puede haberse quedado en un salto de línea. No se repite.
#[test]
fn si_no_dice_nada_despues_de_mandarlo_no_manda_mas() {
    let problem = "no ha contado nada en 1s: no se sabe si lo ha recibido, y no se repite";
    let ran = fails(Role::Codex, talk(&[], None), &[], ONLY_FIRST, problem);
    // La app no la seguiría, y aquí se mira por si lo había recibido.
    assert_says(&ran, &["no ha trabajado, y la app empezaría otra. Se mira"]);
}

#[test]
fn si_se_muere_a_la_mitad_no_manda_mas() {
    let orders = [says("state=working"), pause(), Order::Die(7)];
    let mut dies = vec![main_screen()];
    dies.extend(receive(FIRST));
    dies.extend(orders);
    let problem = "ha acabado solo, con el código 7";
    let ran = fails(
        Role::OpenCode,
        script(dies).into(),
        &[],
        ONLY_FIRST,
        problem,
    );
    let end = ["programa", "acaba con el código 7", "terminada (código 7)"];
    assert!(told(&ran).contains(&end), "{}", ran.out);
}

#[test]
fn si_no_acaba_nunca_no_manda_mas() {
    // Otro que cuente algo sin parar no es estar quieto.
    let busy = [says("state=working"), pause(), says("state=working:id=a")];
    let problem = "sigue trabajando 2s después de mandárselo";
    let more = ["--turn", "2"];
    fails(Role::Codex, talk(&busy, None), &more, ONLY_FIRST, problem);
}

#[test]
fn si_el_primero_acaba_con_un_error_no_manda_el_segundo() {
    // Aunque después diga que está en reposo.
    let error = [
        says("state=working"),
        pause(),
        says("state=error"),
        pause(),
        says("state=idle"),
    ];
    let problem = "esperando a que acabe con un mensaje: cuenta que ha acabado con un error";
    let ran = fails(Role::Codex, talk(&error, None), &[], ONLY_FIRST, problem);
    let line = ["raíz", "error", "lista para revisar (con un error)"];
    assert!(told(&ran).contains(&line), "{}", ran.out);
}

#[test]
fn si_el_primero_ya_pide_algo_no_manda_el_segundo() {
    let asks = [says("state=working"), pause(), says("state=blocked")];
    let problem = "contestar el usuario: cuenta que espera algo, sin decir qué. No se le ha";
    fails(Role::Codex, talk(&asks, None), &[], ONLY_FIRST, problem);
}

/// No se sabe de quién es: no se le ha pedido.
#[test]
fn si_el_archivo_aparece_antes_de_pedirlo_no_lo_pide_ni_lo_borra() {
    let first = [
        says("state=working"),
        Order::CreateFile {
            name: FILE.to_owned(),
            bytes: Vec::new(),
        },
        says("state=done"),
    ];
    let scripts = [talk(&first, None), resumed(&[FIRST])];
    let stage = Stage::of(Role::Codex, scripts);
    let ran = stage.run_here(&QUIET);
    assert_eq!((ran.code, ran.err.as_str()), (Some(1), ""), "{}", ran.out);
    let problem = "ha aparecido un `vacio-termigod.txt` antes de pedírselo";
    let kept = "`vacio-termigod.txt`: está, no se sabe de quién es, y no se borra";
    assert_says(&ran, &[problem, kept]);
    assert_received(&stage, 0, ONLY_FIRST);
    assert!(stage.work().join(FILE).exists());
}

/// Lo crea al seguir la conversación, después de haber mirado si estaba.
#[test]
fn si_el_archivo_aparece_al_seguirla_lo_dice_y_no_lo_borra() {
    let turn = [says("state=working"), pause(), says("state=done")];
    let mut late = resumed(&[FIRST, SECOND]).orders().to_vec();
    let at = late.len() - 3;
    late.insert(
        at,
        Order::CreateFile {
            name: FILE.to_owned(),
            bytes: Vec::new(),
        },
    );
    let stage = Stage::of(Role::Codex, [talk(&turn, Some(&turn)), late.into()]);
    let ran = stage.run_here(&QUIET);
    assert_eq!((ran.code, ran.err.as_str()), (Some(1), ""), "{}", ran.out);
    let kept = "`vacio-termigod.txt`: ha aparecido al seguir la conversación, y no se borra";
    assert_says(&ran, &["`vacio-termigod.txt`: no lo ha creado", kept]);
    assert!(stage.work().join(FILE).exists());
}

/// Lo que no ha hecho el agente no se toca, y lo que lleva algo dentro tampoco.
#[test]
fn no_borra_nada_que_no_sea_suyo_y_este_vacio() {
    let done = [says("state=working"), pause(), says("state=done")];
    let second = [
        says("state=working"),
        Order::CreateFile {
            name: FILE.to_owned(),
            bytes: SECRET.into(),
        },
        pause(),
        says("state=done"),
    ];
    let scripts = [talk(&done, Some(&second)), resumed(&[FIRST, SECOND])];
    let stage = Stage::of(Role::Codex, scripts);
    let ran = stage.run_here(&QUIET);
    assert_eq!((ran.code, ran.err.as_str()), (Some(1), ""), "{}", ran.out);
    assert_says(&ran, &["lleva algo dentro, y no se borra"]);
    // Ya estaba antes de seguir la conversación.
    assert!(!ran.out.contains("ha aparecido"), "{}", ran.out);
    let file = stage.work().join(FILE);
    assert_eq!(fs::read_to_string(&file).unwrap(), SECRET);

    // Con él ahí, otra vez no se lanza nada, aunque esté vacío.
    fs::write(&file, "").unwrap();
    let before = stage.reports();
    let ran = stage.run_here(&QUIET);
    assert_eq!((ran.code, ran.err.as_str()), (Some(1), ""), "{}", ran.out);
    assert_says(
        &ran,
        &["ya hay un `vacio-termigod.txt`", "No se ha lanzado"],
    );
    assert_eq!(stage.reports(), before);
    assert!(file.exists());
}
