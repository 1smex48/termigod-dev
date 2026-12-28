//! Los guiones con los que se prueban las sesiones de agentes (paquetes P40 a P42 del plan
//! del hito 2) y su revisión (P58 a P60 y P77, del plan del hito 3).
//!
//! Son para un agente de un reparto ([`Cast`](super::Cast)). **No llevan ningún plazo**: cada
//! uno se queda esperando hasta que se le escribe, y con cada Intro da un paso. Así quien los
//! usa mira cada estado cuando ha llegado, vaya la máquina como vaya. Mientras esperan, el
//! segundo Ctrl+C los acaba con el código 0, y el fin de la entrada también. Menos
//! [`stubborn`], que no hace caso de ninguno.
//!
//! Lo que se dice de los estados es lo que daría `tg_agent::StatusTracker` con una sesión que
//! nadie mira.

use super::{CtrlC, Order, Role, Script};

/// Lo que va en todo lo que cuenta un agente y no se puede guardar ni enseñar: su título, y
/// el programa, el título y el mensaje de sus informes. Se ve también en su pantalla.
pub const SECRET: &str = "SECRETO";

/// [`SECRET`], en base64.
const SECRET_BASE64: &str = "U0VDUkVUTw==";

/// Un paso: lo que pasa entre un Intro y el siguiente.
const NEXT: Order = Order::Prompt { deaf: false };

/// Un informe de OSC 7501 con ese estado.
fn says(state: &str) -> Order {
    let text = format!("app={SECRET}:title={SECRET_BASE64}:msg={SECRET_BASE64}");
    Order::Osc7501(format!("state={state}:{text}").into())
}

fn write(text: &str) -> Order {
    Order::Write(format!("{text}\r\n").into())
}

/// Lo que dice ese agente al terminar. opencode no lo cuenta de serie: vuelve a estar en
/// reposo.
fn end(role: Role) -> Order {
    says(match role {
        Role::ClaudeCode | Role::Codex => "done",
        Role::OpenCode => "idle",
    })
}

/// El guion entero: lo que hacen todos al arrancar, esas órdenes, y salir bien.
fn script(orders: impl IntoIterator<Item = Order>) -> Script {
    let start = [
        // Al salir se deja el terminal como estaba, y un Ctrl+C que llegue tarde lo mataría.
        Order::OnCtrlC(CtrlC::Ignore),
        Order::Title(SECRET.into()),
        write(SECRET),
    ];
    let all: Vec<_> = start.into_iter().chain(orders).collect();
    all.into()
}

/// Un turno entero, como lo cuenta ese agente. Sirve para tener tres a la vez, cada una
/// donde se quiera dejar.
///
/// En reposo; con Intro, trabajando; con otro, pide permiso; con otro, sigue; con otro,
/// termina; y con otro, sale. Hay una conversación que seguir desde el primero.
///
/// opencode no dice que ha terminado, porque de serie no lo cuenta: vuelve a estar en
/// reposo, y el estado que sale es el mismo. Los otros lo dicen. De Claude Code no se sabe
/// si dice qué espera (nota 0015, «paquete P38», punto 8), y este dice que un permiso.
pub fn turn(role: Role) -> Script {
    script([
        says("idle"),
        NEXT,
        Order::Remember,
        says("working"),
        NEXT,
        says("blocked:kind=permission"),
        NEXT,
        says("working"),
        NEXT,
        end(role),
        NEXT,
    ])
}

/// Sale de golpe mientras trabaja, con ese código: en reposo; con Intro, trabajando; y con
/// otro, se cae.
pub fn crash(code: u8) -> Script {
    script([
        says("idle"),
        NEXT,
        Order::Remember,
        says("working"),
        NEXT,
        Order::Die(code),
    ])
}

/// Una conversación hija que sigue trabajando mientras la raíz espera, como en opencode: la
/// sesión necesita respuesta y, a la vez, algo suyo puede estar escribiendo archivos.
///
/// En reposo; con Intro, trabajan las dos; con otro, la raíz pide permiso y la hija sigue;
/// con otro, acaba la hija; con otro, sigue la raíz; con otro, termina; y con otro, sale.
pub fn busy_child() -> Script {
    script([
        says("idle"),
        NEXT,
        Order::Remember,
        says("working"),
        says("working:id=hija"),
        NEXT,
        says("blocked:kind=permission"),
        NEXT,
        says("idle:id=hija"),
        NEXT,
        says("working"),
        NEXT,
        says("idle"),
        NEXT,
    ])
}

/// El inicio de sesión de Claude Code, que puede contar que está en reposo y no puede
/// trabajar (nota 0015, «paquete P38», punto 10). Se le escriba lo que se le escriba
/// sigue ahí, sin ninguna conversación, y solo sale con dos Ctrl+C.
pub fn login() -> Script {
    script([
        says("idle"),
        write("Select login method:"),
        Order::Prompt { deaf: true },
    ])
}

/// No cuenta nada de su estado, como una versión vieja: con Intro trabaja, con otro termina
/// y con otro sale. Hay una conversación que seguir desde el primero, y nadie lo sabe.
pub fn silent() -> Script {
    script([
        NEXT,
        Order::Remember,
        write("Trabajo"),
        NEXT,
        write("He terminado"),
        NEXT,
    ])
}

/// No hace caso de Ctrl+C, ni en reposo ni trabajando: en reposo; y con Intro, trabaja hasta
/// que lo maten. Dice lo que le llega, así que se ve que se le ha pedido.
///
/// Por una tubería, el fin de la entrada cuenta también como el Intro, y después acaba.
pub fn stubborn() -> Script {
    script([
        says("idle"),
        // `NEXT` no, que sale con el segundo Ctrl+C.
        Order::Read(Some(b"\r".into())),
        Order::Remember,
        says("working"),
        Order::Read(None),
    ])
}

/// Lanza un hijo que lanza otro, dice los dos identificadores y se queda en reposo. Al salir
/// los deja vivos.
pub fn family() -> Script {
    script([Order::Family, says("idle"), NEXT])
}

/// Escribe tantos MiB mientras trabaja: en reposo; con Intro, los escribe y termina; y con
/// otro, sale.
pub fn flood(mebibytes: u32) -> Script {
    script([
        says("idle"),
        NEXT,
        Order::Remember,
        says("working"),
        Order::Flood(mebibytes),
        says("done"),
        NEXT,
    ])
}

/// Un encargo y lo que venga detrás: pide el pegado entre corchetes y está en reposo; con Intro,
/// trabaja, hace `edits` y termina, sin esperar a nada; hace `then`; y con otro Intro, deja de
/// pedir el pegado y sale.
fn job(role: Role, edits: &[Order], then: impl IntoIterator<Item = Order>) -> Script {
    let mut orders = vec![
        // Antes de estar en reposo: quien lo ve así ya le puede pegar algo.
        Order::Paste(true),
        says("idle"),
        NEXT,
        Order::Remember,
        says("working"),
    ];
    orders.extend_from_slice(edits);
    orders.push(end(role));
    orders.extend(then);
    orders.extend([NEXT, Order::Paste(false)]);
    script(orders)
}

/// En cuántas veces pega Termigod un lote de comentarios: la frase del principio y lo demás
/// (`docs/plan-hito-3.md`, «Qué se escribe»).
const BATCH_PASTES: u8 = 2;

/// Una revisión entera: en reposo; se le escribe una petición y, con Intro, trabaja, hace
/// `edits` y termina; se le pega un lote de comentarios y, con Intro, trabaja, hace `fixes` y
/// termina; y con otro, sale.
///
/// Todo lo que le llega se lee con [`arrivals`](super::arrivals). Entre que se pone a trabajar
/// y termina no espera a nadie: quien solo mire en qué está puede no verlo trabajando, aunque
/// lo cuente.
///
/// Con ese último Intro deja de pedir los corchetes antes de salir. Con dos Ctrl+C no: el terminal
/// se queda con ellos pedidos. Es igual en los otros dos.
///
/// `edits` y `fixes` son lo que cambia, como [`Order::ChangeFile`]: qué archivos hay lo sabe
/// quien monta su carpeta. Si falta uno, acaba con [`EXIT_FAILED`](super::EXIT_FAILED).
pub fn review(role: Role, edits: &[Order], fixes: &[Order]) -> Script {
    let mut then = vec![NEXT, says("working")];
    then.extend_from_slice(fixes);
    then.push(end(role));
    job(role, edits, then)
}

/// Pide un permiso justo al recibir un lote, que se queda sin mandar: empieza como
/// [`review`] y, en cuanto tiene pegados los dos trozos, necesita respuesta. Un Intro ahí
/// contesta al permiso, y queda dicho cuál de las tres opciones; entonces trabaja y termina; y
/// con otro, sale.
pub fn review_blocked(role: Role, edits: &[Order]) -> Script {
    let then = [
        Order::WaitPaste(BATCH_PASTES),
        says("blocked:kind=permission"),
        write("\r\n¿Me dejas hacerlo?"),
        Order::Menu(3),
        says("working"),
        end(role),
    ];
    job(role, edits, then)
}

/// Tiene un menú delante y sigue contando que está en reposo: empieza como [`review`] y, al
/// terminar, abre él solo un menú de tres opciones. Lo que se le pega ahí no se ve, y un Intro
/// elige, y queda dicho qué opción. Después vuelve a su cuadro, en reposo; y con otro, sale.
pub fn review_menu(role: Role, edits: &[Order]) -> Script {
    let then = [says("idle"), write("Elige una opción:"), Order::Menu(3)];
    job(role, edits, then)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lo mira también [`Cast::install`](super::super::Cast::install), pero en otro crate.
    #[test]
    fn todos_se_leen_como_estan_escritos() {
        let turns = Role::ALL.map(turn);
        let edits = [Order::DeleteFile("a.txt".to_owned())];
        let others = [
            review(Role::Codex, &edits, &edits),
            review_blocked(Role::Codex, &edits),
            review_menu(Role::Codex, &edits),
            crash(7),
            busy_child(),
            login(),
            silent(),
            stubborn(),
            family(),
            flood(100),
        ];
        for script in turns.iter().chain(&others) {
            assert!(script.checked_text().is_ok(), "{script}");
        }
    }

    /// Lo que no se ve ejecutándolos: qué va antes de qué, y con qué informe se queda. La sesión
    /// enseña lo mismo con `done` que con el `idle` que venga después.
    #[test]
    fn los_de_la_revision_piden_el_pegado_a_tiempo_y_dicen_como_estan() {
        for role in Role::ALL {
            let blocked = review_blocked(role, &[]);
            let menu = review_menu(role, &[]);
            for script in [&review(role, &[], &[]), &blocked, &menu] {
                let orders = script.orders();
                let position = |order: &Order| orders.iter().position(|other| other == order);
                // Quien lo ve en reposo ya le puede pegar algo.
                let paste = position(&Order::Paste(true)).unwrap();
                assert!(paste < position(&says("idle")).unwrap(), "{script}");
                // Y cuando se va, ya no.
                assert!(orders.ends_with(&[NEXT, Order::Paste(false)]), "{script}");
            }
            // Con el menú delante, lo último que ha contado.
            for (script, state) in [(&blocked, "blocked:kind=permission"), (&menu, "idle")] {
                let mut orders = script.orders().iter();
                orders.rfind(|order| **order == Order::Menu(3)).unwrap();
                let last = orders.rfind(|order| matches!(order, Order::Osc7501(_)));
                assert_eq!(last, Some(&says(state)), "{script}");
            }
        }
    }
}
