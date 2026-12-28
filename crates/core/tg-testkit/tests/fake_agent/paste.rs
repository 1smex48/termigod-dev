//! Lo que recibe con el pegado entre corchetes pedido, y lo que enseña de ello.

use std::fs;
use std::process::Command;

use tg_testkit::fake_agent::{
    Arrival, Cast, EXIT_FAILED, Order, REPORTS_VAR, Report, Role, Script, arrivals, reports,
};

use crate::support::{Agent, Finished, command, contains, run};

const PROMPT: Order = Order::Prompt { deaf: false };

fn typed(text: &str) -> Arrival {
    Arrival::Typed(text.into())
}

fn pasted(text: &str) -> Arrival {
    Arrival::Pasted(text.into())
}

/// Ese texto, como lo manda un terminal al pegarlo.
fn paste(text: &str) -> String {
    format!("\x1b[200~{text}\x1b[201~")
}

/// Lo ejecuta con esa entrada, ya escrita, y sin nada más detrás.
fn play(orders: impl Into<Script>, input: &str) -> Finished {
    let mut agent = Agent::start(orders);
    agent.send(input.as_bytes());
    agent.finish()
}

/// Lo que ha dicho que le ha llegado.
fn arrived(finished: &Finished) -> Vec<Arrival> {
    arrivals(&finished.reports())
}

#[test]
fn distingue_lo_pegado_de_lo_tecleado() {
    // Tres órdenes: cada Intro es un paso, y ninguno de los saltos de lo pegado lo es.
    let next = |text: &str| Order::Write(format!("[{text}]").into());
    let orders = [
        Order::Paste(true),
        PROMPT,
        next("uno"),
        PROMPT,
        next("dos"),
        PROMPT,
        next("tres"),
        Order::Exit(5),
    ];
    let text = "a\r\nb\rc\nd\t\u{3}\u{3}\x1b[A ñ😀";
    let input = [
        "ho\x1b[Dla",
        &paste(text),
        &paste("frase"),
        &paste("frase"),
        "\r",
        // Ctrl+J y Alt+Intro no mandan.
        "x\ny\x1b\rz\r",
        &paste(""),
        "\r",
    ]
    .concat();
    let expected = [
        typed("ho\x1b[Dla"),
        pasted(text),
        pasted("frase"),
        pasted("frase"),
        Arrival::Sent,
        typed("x\ny\x1b\rz"),
        Arrival::Sent,
        pasted(""),
        Arrival::Sent,
    ];
    let finished = play(orders.clone(), &input);
    assert_eq!(finished.code, Some(5), "{finished:?}");
    assert_eq!(arrived(&finished), expected);
    for step in ["[uno]", "[dos]", "[tres]"] {
        assert!(contains(&finished.output, step.as_bytes()), "{finished:?}");
    }

    // Y llegue como llegue: de byte en byte, cada uno cuando el anterior ya se ha escrito.
    let mut agent = Agent::start(orders);
    for byte in input.as_bytes() {
        agent.send(&[*byte]);
        std::thread::yield_now();
    }
    assert_eq!(arrived(&agent.finish()), expected);
}

/// Un trozo se queda esperando al resto, por muy tarde que llegue.
#[test]
fn junta_un_pegado_que_llega_en_varias_lecturas() {
    let mut agent = Agent::start([Order::Paste(true), PROMPT, Order::Exit(5)]);
    let count = |output: &[u8]| arrivals(&reports(output)).len();
    // El corchete de apertura partido, y el de cierre también.
    for (chunk, seen) in [
        ("a", 1),
        ("\x1b", 1),
        ("[20", 1),
        ("0~uno\r", 1),
        ("dos\x1b[2", 1),
        ("01~", 2),
        ("b", 3),
    ] {
        agent.send(chunk.as_bytes());
        // Con lo que ya se ve basta para saber que lo ha leído; con lo que no, se le da un rato.
        agent.wait_for(chunk, |output| (count(output) == seen).then_some(()));
        std::thread::sleep(std::time::Duration::from_millis(30));
        assert_eq!(count(&agent.output()), seen, "{chunk:?}");
    }
    agent.send(b"\r");
    let finished = agent.finish();
    let expected = [typed("a"), pasted("uno\rdos"), typed("b"), Arrival::Sent];
    assert_eq!(arrived(&finished), expected);
    assert_eq!(finished.code, Some(5));
}

#[test]
fn sale_con_dos_ctrl_c_tecleados_y_no_con_los_pegados() {
    let orders = |deaf| [Order::Paste(true), Order::Prompt { deaf }, Order::Exit(5)];
    for deaf in [false, true] {
        let finished = play(orders(deaf), &[&paste("\x03\x03"), "a\x03b\x03\r"].concat());
        assert_eq!(finished.code, Some(0), "{finished:?}");
        let expected = [pasted("\x03\x03"), typed("a\x03b\x03")];
        assert_eq!(arrived(&finished), expected);
    }
    // Sordo, no hay Intro que valga, aunque se dice.
    let finished = play(orders(true), "a\rb\r");
    assert_eq!(finished.code, Some(0));
    let expected = [typed("a"), Arrival::Sent, typed("b"), Arrival::Sent];
    assert_eq!(arrived(&finished), expected);
    // Lo que no llega a cerrarse se dice tal como llegó.
    let finished = play(orders(false), "a\x1b[200~uno\rdos");
    assert_eq!(finished.code, Some(0));
    assert_eq!(arrived(&finished), [typed("a\x1b[200~uno\rdos")]);
}

/// Sin pedirlo no cambia nada: es como están escritos los guiones de antes.
#[test]
fn sin_pedir_el_pegado_todo_son_teclas() {
    let input = ["a", &paste("uno\rdos"), "\r"].concat();
    for orders in [
        &[PROMPT, Order::Exit(5)][..],
        &[
            Order::Paste(true),
            Order::Paste(false),
            PROMPT,
            Order::Exit(5),
        ],
    ] {
        let finished = play(orders, &input);
        let last = finished.reports().pop();
        // El salto de lo pegado es un Intro.
        let received = Report::Received(b"a\x1b[200~uno\r".into());
        assert_eq!(last, Some(received), "{finished:?}");
        assert_eq!(finished.code, Some(5));
    }
}

#[test]
fn espera_a_que_le_peguen_algo_unas_cuantas_veces() {
    let orders = [
        Order::Paste(true),
        Order::WaitPaste(2),
        Order::Write("[ya]".into()),
        PROMPT,
        Order::Exit(5),
    ];
    // Un Intro de antes no vale por un pegado, y lo de después es de la orden siguiente.
    let input = ["a\r", &paste("uno"), "b", &paste("dos\n"), "c\r"].concat();
    let finished = play(orders, &input);
    assert_eq!(finished.code, Some(5), "{finished:?}");
    let expected = [
        typed("a"),
        Arrival::Sent,
        pasted("uno"),
        typed("b"),
        pasted("dos\n"),
        typed("c"),
        Arrival::Sent,
    ];
    assert_eq!(arrived(&finished), expected);
    let output = String::from_utf8(finished.output).unwrap();
    let (before, after) = output.split_once("[ya]").unwrap();
    assert!(before.contains(r"dos\x0a>>"), "{output}");
    assert!(after.contains("typed:c>>"), "{output}");

    // Sin pedir los corchetes no llegaría nunca ninguno.
    let finished = run([Order::WaitPaste(1)]);
    assert_eq!(finished.code, Some(EXIT_FAILED.into()));
    assert!(finished.errors.contains("`paste on`"), "{finished:?}");
}

#[test]
fn un_menu_dice_que_opcion_se_elige() {
    let menu = |input: &str| {
        let orders = [Order::Paste(true), Order::Menu(3), Order::Exit(5)];
        let finished = play(orders, input);
        (arrived(&finished), finished.code)
    };
    const UP: &str = "\x1b[A";
    const DOWN: &str = "\x1b[B";
    for (keys, option) in [
        (String::new(), 1),
        (DOWN.to_owned(), 2),
        ("\x1bOB\x1bOB\x1bOA".to_owned(), 2),
        // No da la vuelta.
        (DOWN.repeat(5), 3),
        ([&UP.repeat(3), DOWN].concat(), 2),
        // Ni un número ni una letra eligen.
        ("3a".to_owned(), 1),
    ] {
        let (mut said, code) = menu(&format!("{keys}\r"));
        assert_eq!(code, Some(5));
        assert_eq!(said.pop(), Some(Arrival::Chosen(option)), "{keys:?}");
        let expected = (!keys.is_empty()).then(|| typed(&keys));
        assert_eq!(said, Vec::from_iter(expected), "{keys:?}");
    }
    // Lo pegado no elige nada, por muchos saltos que lleve, y el Intro de detrás, sí.
    let text = format!("uno\r\n{DOWN}\rdos\n");
    let expected = vec![pasted(&text), Arrival::Chosen(1)];
    assert_eq!(menu(&[&paste(&text), "\r"].concat()), (expected, Some(5)));
    // Si no se elige, acaba como `prompt`.
    let expected = vec![typed("\x03\x03")];
    assert_eq!(menu("\x03\x03\r"), (expected, Some(0)));
    assert_eq!(menu(""), (vec![], Some(0)));
}

/// Con un agente que no ha pedido los corchetes, el primer salto de línea de un pegado elige.
#[test]
fn en_un_menu_sin_corchetes_un_salto_de_linea_elige() {
    let finished = play([Order::Menu(2), Order::Exit(5)], "uno\rdos\r");
    assert_eq!(finished.code, Some(5));
    assert_eq!(arrived(&finished), [typed("uno"), Arrival::Chosen(1)]);
}

/// Lo que se ve de lo que se le escribe, en esos trozos, haciendo de ese agente.
fn seen(role: Role, orders: &[Order], input: &[&[u8]]) -> String {
    let cast = Cast::new().unwrap();
    let program = cast.install(role, &Script::from(orders)).unwrap();
    let mut command = Command::new(program);
    command.envs(cast.env()).current_dir(cast.dir());
    let mut agent = Agent::spawn(command);
    for chunk in input {
        agent.send(chunk);
        // Para que los lea en dos veces. Si los lee en una, se ve lo mismo.
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let finished = agent.finish();
    assert_eq!(finished.code, Some(0), "{finished:?}");
    // Lo que le llega está en su reparto, y no en la pantalla.
    let said = cast.launches(role).unwrap().remove(0);
    assert!(!arrivals(&said).is_empty());
    assert_eq!(arrivals(&finished.reports()), []);
    let output = String::from_utf8(finished.output).unwrap();
    output.split_once("\x1b[?2004h").unwrap().1.to_owned()
}

/// Los umbrales los miran los tests del binario: aquí, que se ve cuando se pega.
#[test]
fn ensena_lo_que_se_le_escribe_o_la_senal_de_su_agente() {
    let orders = [Order::Paste(true), PROMPT, PROMPT];
    let long = "línea\n".repeat(200);
    for (role, sign) in [
        (Role::ClaudeCode, "[Pasted text #1 +201 lines]"),
        (Role::Codex, "[Pasted Content 1200 chars]"),
        (Role::OpenCode, "[Pasted ~201 lines]"),
    ] {
        // La frase y el lote, como los manda Termigod.
        let input = [&paste("Una frase"), &paste(&long), "\r"].concat();
        let expected = format!("Una frase\r\n{sign}\r\n");
        assert_eq!(seen(role, &orders, &[input.as_bytes()]), expected);
        // Lo corto se ve entero, y de lo tecleado, lo que escribe algo, aunque un carácter
        // llegue partido.
        let input = ["ñ\x1b[A\tb", &paste("uno\r\ndos\t\x07."), "c\nd\r"].concat();
        let (first, rest) = input.as_bytes().split_at(1);
        let expected = "ñbuno\r\ndos.c\r\nd\r\n";
        assert_eq!(seen(role, &orders, &[first, rest]), expected);
    }
}

#[test]
fn cada_agente_cuenta_sus_senales_a_su_manera() {
    let orders = [Order::Paste(true), PROMPT, PROMPT];
    // Cada terminal manda los saltos a su manera.
    let long = paste("a\rb\r\nc\nd");
    let input = [&long, &long, "\r", &long, "x", &long, "\r"].concat();
    let input = [input.as_bytes()];
    // Claude Code las numera.
    let signs = [1, 2, 3, 4].map(|number| format!("[Pasted text #{number} +4 lines]"));
    let [one, two, three, four] = signs;
    let expected = format!("{one}\r\n{two}\r\n{three}x\r\n{four}\r\n");
    assert_eq!(seen(Role::ClaudeCode, &orders, &input), expected);
    // opencode despliega la segunda, si no ha llegado nada entre las dos.
    let sign = "[Pasted ~4 lines]";
    let text = "a\r\nb\r\nc\r\nd";
    let expected = format!("{sign}{text}\r\n{sign}x\r\n{sign}\r\n");
    assert_eq!(seen(Role::OpenCode, &orders, &input), expected);
}

/// Sin hacer de nadie no hay señal, y con un archivo de avisos la pantalla queda limpia igual.
#[test]
fn sin_hacer_de_nadie_lo_pegado_se_ve_entero() {
    let script = Script::from([Order::Paste(true), PROMPT]);
    let file = script.save_temp().unwrap();
    let copy = file.dir().join("avisos.txt");
    let mut command = command();
    command.arg(file.path()).env(REPORTS_VAR, &copy);
    let mut agent = Agent::spawn(command);
    let text = "línea\n".repeat(500);
    agent.send([&paste(&text), "\r"].concat().as_bytes());
    let finished = agent.finish();
    let expected = format!("\x1b[?2004h{}", text.replace('\n', "\r\n"));
    assert_eq!(String::from_utf8(finished.output).unwrap(), expected);
    let said = arrivals(&reports(&fs::read(copy).unwrap()));
    assert_eq!(said, [pasted(&text), Arrival::Sent]);
}
