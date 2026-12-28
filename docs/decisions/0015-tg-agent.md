# 0015 — `tg-agent`: qué es un agente y en qué estado está

- **Fecha:** 2026-12-26
- **Estado:** decidida el 2026-12-26 por un agente, por delegación del usuario; ver «Decisiones (2026-12-26), paquete P34». Es el paquete P34 de `docs/plan-hito-2.md` (líneas 245 a 270). El crate `crates/core/tg-agent` está escrito; lo usa `tg-agent-pty` (P35, al final de esta nota), y lo usarán `tg-sessions` (P40) y `tg-core` (P41).
- **Código citado:** `tg-agent`, el que llega con esta nota, por archivo. Lo demás, en el commit `0ba4f96`.
- **Leído:** la especificación de OSC 7501, revisión 0.4 del 2026-10-10 (https://www.superlogical.com/rex/docs/build/program-status), el 2026-12-26. Cómo se leyó, y con qué se contrastó, está en el punto 12.
- **Medido con:** Windows 11 x64 (10.0.26100) y Rust 1.100.1. En Linux y macOS solo se sabe que compila y pasa clippy.

## Contexto

`docs/plan.md` describía un `AgentAdapter` que abría él la sesión y devolvía un `AgentSession` con el que hablarle. No se podía hacer así: `TerminalHost` no vale como `dyn` (`crates/core/tg-term/src/host.rs:37-38`), y un adaptador que lanza procesos no se puede probar sin lanzarlos. Faltaba también decidir cómo se pasa de lo que cuenta un agente a los estados que enseña la interfaz.

## Resumen

- **Un adaptador contesta preguntas y no hace nada.** Dice quién es, qué sabe hacer, si está instalado y qué hay que lanzar. Lanzarlo es de otro.
- **El crate es puro**: ni procesos, ni hilos, ni reloj, ni disco. Depende de `tg-types`, de `tg-vt` y de `serde`, y no de `tg-term` ni de `tg-pty`.
- **El estado sale de OSC 7501, del final del proceso y de si el usuario está mirando.** De nada más.
- **Lo que hay que revisar no se pierde**: se quita cuando el usuario mira o cuando empieza otro turno, y no porque el agente cambie después de estado.
- **Queda un fallo por arreglar en `tg-term`**, que puede dejar una sesión con «algo trabajando» sin que sea verdad (punto 10). Es de P36, y tiene que estar antes de P40. *Arreglado en P36 el 2026-12-26 (nota 0009, «Decisiones (2026-12-26), paquete P36»).*

## Decisiones (2026-12-26), paquete P34

Lo de esta nota lo decidió un agente por delegación del usuario; si el usuario no está de acuerdo, se cambia.

### 1. El trait

Esta es la forma que vale. Cambiar un método o su firma pide otra nota (`AGENTS.md:63`).

```rust
pub trait AgentAdapter: Send + Sync {
    fn descriptor(&self) -> &AgentDescriptor;
    fn capabilities(&self) -> AgentCaps;
    fn detect(&self, machine: &dyn Machine, chosen: Option<&Path>) -> Result<Installation, DetectError>;
    fn plan(&self, request: &PlanRequest<'_>) -> LaunchPlan;
}

pub trait Machine {
    fn find(&self, program: &Path) -> Option<PathBuf>;
    fn ask_version(&self, program: &Path) -> Option<String>;
}
```

- **Ningún método es asíncrono.** Así vale como `Box<dyn AgentAdapter>`, y el crate no necesita tokio. `detect` puede esperar a que un programa diga su versión: quien lo llama lo hace desde un hilo que pueda esperar.
- **`AgentDescriptor`** lleva el nombre con el que se guarda (`claude-code`), el nombre para personas, quién hace el inicio de sesión, la versión mínima y si alguien lo ha probado con el agente de verdad. Lo último es para el «sin probar» que piden P35 y P38.
- **`AuthPolicy` tiene un solo valor**, `AgentOwned`: inicia sesión el propio agente, en su terminal. Con uno solo, un descriptor que diga otra cosa no se puede escribir. ACP traerá el suyo en el hito 6.
- **`AgentCaps`** dice si cuenta su estado, si sabe reanudar la última conversación de la carpeta y si sabe reanudar una por su identificador. Los diffs, los permisos y el puente IDE, que estaban en `docs/plan.md` y en la nota 0005 (`:398`), no están: hoy valdrían `false` para todos y nadie los miraría. Añadir un campo a estos datos no cambia el trait; se apunta al final de esta nota.
- **El «transporte» del descriptor desaparece.** Lo dice lo que devuelve `plan`.
- **`AgentSession` desaparece, y con él `AgentEvent`, `AgentInput` y `AgentSurface`**, que solo estaban en `docs/plan.md`. El estado y el final del proceso los lleva `StatusTracker`; parar es `ExitRequest`; en qué se enseña lo dice la variante de `LaunchPlan`; los avisos del terminal los da ya `tg-vt`; y escribirle o interrumpirlo es teclear en su terminal. Lo que pide un canal con el agente que hoy no hay no tiene todavía tipo ni sitio, y lo decide quien lo use: `DiffProposed` y `ReviewBatch`, en el hito 3; `PermissionRequest` con su respuesta, y `Usage`, en el 6. De dónde sale el uso con un TUI está en `docs/identidad-visual.md`, «Decisiones (2026-12-18)», punto 10.

### 2. `detect` solo puede preguntar dos cosas

`AGENTS.md:97` deja mirar de un agente su binario y su versión. En vez de confiar en que cada adaptador lo cumpla, `detect` recibe un `Machine` con esas dos preguntas y ninguna más: buscar un programa y ejecutarlo con `--version`. Ni siquiera puede elegir otros argumentos. En los tests, `Machine` es una lista; el de verdad, que busca en el `PATH` y lanza procesos con un plazo, lo escribe P35.

- **Con un programa puesto en los ajustes** (P39) se mira ese y ningún otro. Si no está, es un error, y no se usa el del `PATH` sin decirlo.
- **Una versión vieja o que no se entiende no es un error.** Se lanza igual, y `VersionCheck` lo dice para que se avise.
- **Un `.cmd` o un `.bat`** es `DetectError::NeedsExecutable`, con su ruta, lo encuentre el adaptador o lo haya puesto el usuario en sus ajustes. No se le pregunta la versión, porque preguntársela es ejecutarlo. `tg-pty` lo rechazaría igual al lanzarlo, pero más tarde y sin decir qué hace falta.
- **`AgentVersion` son tres números.** Lo que va detrás de un guion no cuenta: la `0.163.0-alpha.1` pasa por la `0.163.0`. Qué trozo de lo que contesta el agente es su versión lo sabe cada adaptador.

### 3. `plan` dice qué lanzar

Recibe un `PlanRequest`: lo que dio `detect`, la carpeta, si es nueva o se reanuda, el entorno que tendría el programa, los argumentos de más que puso el usuario y 128 bits al azar. Devuelve un `LaunchPlan`, que hoy solo puede ser `Terminal(TerminalPlan)`: programa, argumentos, carpeta, cambios en el entorno, qué pasa al cerrar, cómo se le pide que salga, qué conversación abre y qué identificador hay que guardar.

- **Los argumentos son una lista**, nunca una línea de órdenes. Lo que escribió el usuario va entero, sin partirlo ni juntarlo.
- **Un identificador de conversación no puede parecer una opción.** Viene de `sessions.json`, que se puede estropear o editar, y acaba en los argumentos: si dijera `--dangerously-skip-permissions`, el agente le haría caso. `ConversationId` solo admite letras y cifras ASCII, `-` y `_`, hasta 128, y tiene que empezar por letra o cifra. Se comprueba también al leerlo del disco.
- **No falla.** Lo único que puede no salir como se pide es reanudar, y se dice en `Opening::NotResumed`, para que la interfaz lo cuente.
- **Para reanudar** se le dice el identificador que se conozca, si la carpeta es solo de esa sesión y si la sesión llegó a trabajar. Con eso se cumple la tabla de P35. Si se sabe que nunca trabajó, empieza de cero y no hay nada que contar.
- **«No se sabe si trabajó» no es «no trabajó».** Un agente que no cuenta su estado, por ser de una versión vieja o por tenerlo apagado, no dice nunca que trabaja. Si eso contara como que no, su conversación se perdería al volver a abrir la app sin que nadie lo dijera. Por eso `Previous::worked` es un `Option<bool>`: con `None` se hace lo mismo que con `Some(true)`, que es intentarlo o devolver `NotResumed`. El precio es que, si de verdad no había nada, el agente lo dice y acaba, y se ve en su panel.
- **Lo que sea al azar llega de fuera.** Claude Code deja elegir el identificador de una conversación nueva. Si lo sacara el adaptador, el mismo plan saldría distinto cada vez y no se podría comparar en un test.
- **Las teclas para salir son teclas**, un `KeyEvent` de `tg-vt`, y no bytes: con el teclado kitty puesto, Ctrl+C no es el byte 3.
- **El entorno se da como cambios**, lo que se pone y lo que se quita por su nombre entero. `EnvChanges::apply` los hace, y en Windows no distingue mayúsculas en los nombres, como `tg-pty` y `tg-core`.

### 4. De quién depende, y la política de cierre

`tg-agent` depende de `tg-vt` por `ProgramStatus` y por `KeyEvent`, y de `tg-types` por `SessionState`. **No depende de `tg-pty`**, así que `ClosePolicy` está repetido aquí con los mismos dos casos: depender de él por una palabra traería la API de Windows y la de Unix a quien solo quiere saber en qué estado está una sesión, y a las vistas que usen estos tipos. Quien lanza convierte uno en otro con un `match`, que deja de compilar si uno de los dos cambia. `ProcessExit` repite el `ProgramExit` de `tg-term` por lo mismo.

### 5. Lo que no sale en un registro

- `EnvVars` enseña los nombres y nunca los valores, y no se puede serializar.
- `TerminalPlan` enseña cuántos argumentos hay, no cuáles: el usuario puede haber puesto una clave en los suyos. `PlanRequest` no tiene `Debug`.
- `DetectError` lleva rutas de la máquina. Es para enseñárselo al usuario, no para un registro.
- Un `InvalidId` no repite el texto que no valía.
- **Límite:** el `SpawnSpec` de `tg-pty` sí enseña los argumentos en su `Debug` (`crates/core/tg-pty/src/spec.rs:41`). En cuanto P40 convierta el plan, esta protección se acaba ahí. Quien lo haga no lo registra, o se cambia en `tg-pty`.

### 6. Qué estado sale

`StatusTracker` (`src/status.rs`) lleva una sesión. Sale lo primero de esta lista que se cumpla:

| | Qué pasa | Estado |
|---|---|---|
| 1 | El proceso ha acabado | Terminada, con su código |
| 2 | Algún registro está bloqueado, la raíz o un hijo | Necesita respuesta, con el motivo |
| 3 | El turno está en marcha | Trabajando |
| 4 | Algo ha acabado y el usuario no lo ha visto | Lista para revisar |
| 5 | No queda ningún registro | Sin estado |
| 6 | Lo demás | Inactiva |

- **Del turno habla la raíz.** Los hijos, solo si ella no ha contado nada. Una raíz que ha terminado o está en reposo no la tapa un hijo que sigue.
- **«Algo ha acabado»** es un registro que dice «terminado» o «error», o un turno que estaba en marcha y se ha parado, aunque el agente solo diga que está en reposo. Lo segundo hace falta con opencode.
- **Esperar al usuario no es pararse.** Un turno que pasa por «bloqueado» sigue siendo el mismo.
- **Acabó con un error** si lo dice la raíz. Lo que dijo vale hasta que el usuario mire o empiece otro turno, aunque después pase a reposo, lo borre todo o falle un hijo. Si la raíz no ha dicho cómo acabó, basta con que haya fallado un hijo.
- **De cada hijo vale lo último que dijo al acabar.** El que falla, lo reintenta y acaba bien no ha fallado, y da igual que su «trabajando» de en medio llegue o se haya juntado con lo que vino detrás. Mientras no diga otra vez cómo acaba, sigue habiendo fallado: es mejor enseñar un fallo de más que callar uno. Si borra su registro, lo que cuente después con el mismo nombre es otra cosa, y no tapa el fallo.
- **Un turno empieza** cuando pasa a trabajar lo que habla de él, si el anterior se había parado. Solo entonces se olvida lo que quedara por ver. Un «trabajando» repetido, o el de después de una espera, no empieza ninguno: lo que haya fallado durante el turno es suyo.
- **El motivo de la espera** es el de la raíz; si no lo dice, el de los hijos que esperan, si coinciden todos. Si no coinciden, ninguno. Es lo mismo que hace opencode.
- **Aparte del estado**, `is_anything_working` dice si trabaja algún registro, sea el que sea, y `has_worked`, si el agente ha llegado a trabajar desde que arrancó: sí, no, o `None` si no ha contado nada (punto 3). Lo segundo no estaba en el plan de P34: lo necesitan P35 y P40 para no reanudar una conversación que no existe, y no hay otro sitio donde se sepa.
- **El código de salida** al que mata una señal es 128 más su número. La nota 0002 (P31, punto 2) dejaba esa cuenta para aquí.

### 7. En qué se aparta de la tabla del plan

1. **«El usuario la ha visto» no es un momento, es un rato.** El informe de que el agente ha acabado y el aviso de que el usuario está delante llegan por caminos distintos, y en cualquier orden. Con una marca suelta, si llega antes que el informe, la sesión que tiene delante sale como «lista para revisar». Por eso entra `set_watched(true)` cuando se pone a mirar y `set_watched(false)` cuando deja: mientras mira, lo que acaba ya está visto, y los dos órdenes dan lo mismo. Está también `mark_seen`, para darla por vista sin abrirla, que solo vale para lo que haya acabado hasta entonces. Quien miró y se fue antes de que acabara no lo ha visto.
2. **Si el agente lo borra todo, la sesión queda «sin estado»**, y no «inactiva». La tabla decía «ningún informe desde que arrancó». Un `Clear` sin identificador deja las cosas como al arrancar: nadie ha dicho en qué está, y «inactiva» sería inventarlo. Tampoco es haber acabado, así que un trabajo a medias que se borra no sale como «lista para revisar». Lo que ya estaba por revisar, sigue.
3. **Lo que hay que revisar no depende de que su registro siga ahí.** Si un agente pasa solo de «terminado» a «en reposo», o borra el registro de un hijo que acabó, la sesión sigue «lista para revisar» hasta que el usuario mire o empiece otro turno. Tampoco depende de eso que salga con un error o no.
4. **Al reanudar**, `process_started` empieza de cero y conserva solo si el usuario está mirando.

### 8. En qué se aparta de la especificación

1. **No se mira OSC 133.** La especificación manda olvidar «trabajando» y «bloqueado» cuando sale el prompt de un shell. En una sesión no hay ninguno: el programa del terminal es el agente, y su final ya lo hace.
2. **Al acabar el proceso se olvida todo**, también «terminado» y «error», que según la especificación sobreviven. La interfaz enseña una sola cosa, y «terminada» dice más que «lista para revisar».
3. **La raíz no se olvida nunca por falta de sitio.** Hay 256 registros como mucho, y al pasarse se va el que hace más que no cuenta nada, como pide la especificación. Pero un programa con identificadores sin fin echaría a la raíz, y con ella se perdería el turno.
4. **Repetir un final ya visto no lo vuelve a poner por ver.** Para la especificación, «terminado» es un resultado que el usuario no ha visto todavía; un programa puede repetirlo al redibujar, y Codex lo hace después de ceder el terminal a otro programa. Uno distinto, «error» después de «terminado», sí cuenta como nuevo.
5. **No se guardan el mensaje, el título, el programa ni el porcentaje**, así que tampoco se hereda el nombre del programa de un padre. No los enseña nadie, y de un agente no se guarda lo que escribe.
6. **La forma de los identificadores no se comprueba otra vez**: libghostty solo entrega informes que cumplen la especificación (`terminal.h:1336`). Sí se mira el largo, 128 bytes, para que lo que ocupa una sesión tenga un tope que no dependa de otro.

### 9. Lo que manda cada agente

Es lo que reproducen los tests, sacado de su código en las etiquetas que cita el plan *[leído; no se ha lanzado ninguno]*:

- **Codex** (`terminal_program_status.rs`): la raíz, con los cinco estados y su motivo, sin mensaje. Los diálogos del arranque son hijos: `startup/trust` y `startup/hooks` piden permiso y `startup/update` pregunta; al cerrarse, se borran. Hasta que la raíz dice algo, la sesión vuelve a quedar «sin estado».
- **opencode** (`program-status.ts`): la raíz resume a los hijos, en este orden: bloqueada, trabajando, error, terminada, en reposo. Cada vez que algo cambia, primero borra las conversaciones que ya no están, después manda la raíz y después las demás conversaciones. Por eso el `Clear` de una que falló llega con la raíz todavía en «trabajando». Si varias conversaciones piden cosas distintas, la raíz no dice cuál. Al salir lo borra todo.
- **Claude Code**: su código no es público. Los tests usan lo que dice el plan: trabajando, esperando y terminado, y las órdenes en segundo plano como hijos.

### 10. Un fallo de `tg-term` que hay que arreglar antes de P40

`tg-term` junta lo que quien mira no ha leído, y de cada registro deja solo el último informe (`crates/core/tg-term/src/update.rs`, `add_events` y `subject`). Trata un `Clear` como un informe más, así que si detrás llega otro del mismo registro, el `Clear` se pierde y los hijos que borraba se quedan. *Medido, en una copia*: con «`a` trabaja», «borra todo» y «la raíz está en reposo», llegan solo el primero y el último. `is_anything_working` diría que sí hasta que acabe el proceso, y con eso no se preguntaría a git y se pediría confirmación al cerrar sin motivo.

No se puede arreglar desde aquí, porque lo que falta no llega. Está apuntado en P36, que toca ese archivo: un `Clear` tiene que quitar los informes pendientes de lo que cuelga de él y quedarse. *Arreglado en P36 el 2026-12-26, y de otra forma: se guardan los cambios de cada registro, no solo el último (nota 0009, «Decisiones (2026-12-26), paquete P36», punto 1).*

**Otro límite del mismo sitio, que se queda:** si el usuario ya vio un «terminado», y el «trabajando» y el «terminado» del turno siguiente llegan juntados, el segundo parece una repetición y no se marca. Pide que nadie lea los eventos de una sesión en todo lo que dura un turno. Lo mismo hace falta para que `has_worked` diga que no y sea mentira: que el primer «trabajando» se junte con un «en reposo» o con un «error». *Desde P36 solo pasa si no caben en 512 informes los registros que hay y los cambios sin leer de un solo turno. Entonces se puede olvidar que acabó un hijo, y si fue con un error, y puede salir otra vez algo ya visto; `has_worked` y que la raíz ha acabado, no. Lo que hagan los hijos mientras la raíz no cuenta nada se puede olvidar entero, y ahí `has_worked` sí puede decir que no y ser mentira (nota 0009, «Decisiones (2026-12-26), paquete P36», punto 1).*

### 11. Lo que queda para otros

- **P35**: el `Machine` de verdad, y los tres adaptadores.
- **P38**: ver si algún agente cuenta algo de un hijo antes que de la raíz. Si un hijo trabaja al arrancar y después la raíz dice que está en reposo, la sesión sale «lista para revisar» sin que nadie le haya pedido nada. Además, `has_worked` dice que sí, y al volver a abrir la app se intentaría reanudar una conversación que no existe. Es lo que dice la tabla del plan, y solo se sabrá mirándolo.
- **P40**: llamar a `process_started` al reanudar; guardar `has_worked` con la sesión, porque al arrancar otra vez empieza en `None`. Si la reanudó (`Opening::Resumed`), lo nuevo se junta con lo guardado: con un `Some(true)` en cualquiera de los dos, `Some(true)`; si no, con un `None`, `None`. Si abrió otra conversación, vale solo lo nuevo. Y dar bits al azar distintos en cada `plan`.
- **P41 y P45**: decir cuándo el usuario mira una sesión y cuándo deja de hacerlo. Mirarla es tener su panel a la vista con la ventana delante.
- **Un agente con más de 255 hijos a la vez** puede tener uno trabajando que ya no se vea. Es el tope de la especificación.

### 12. Qué se midió y qué no

- **Medido**: `cargo nextest run -p tg-agent`, 40 tests, y un doctest. Entre ellos, tablas con los ejemplos de la especificación y lo del punto 9; los dos órdenes de «el usuario la ha visto»; 2.560 hijos sin que pase de 256 registros; y 2.000 secuencias al azar de 60 pasos contra un modelo escrito aparte, que comprueba que nada trabaja con el proceso acabado, que lo que hay que revisar no desaparece solo y si acabó con un error; en una copia se pasaron 200.000. Los 17 de la máquina de estados se escribieron antes que ella, y fallaban todos. Con 64 cambios a propósito en una copia, de uno en uno, falla al menos un test con cada uno. Una revisión encontró después que el dato del error dependía de si el hijo que falló seguía teniendo registro, que un agente mudo contaba como uno que no trabajó, y que ningún test distinguía al registro que hace más que no cuenta nada del primero que se creó. Se arregló empezando por tests que fallaban, y con otros 38 cambios a propósito sobre lo nuevo falla también al menos un test con cada uno. Clippy pasa para `x86_64-unknown-linux-gnu` y `aarch64-apple-darwin` con la receta de la nota 0003 (paquete P15), sin bajar nada.
- **Leído con intermediario**: la especificación y el código de Codex y de opencode se leyeron con una herramienta que descarga la página y contesta con un resumen, no línea a línea. Las reglas de la especificación se contrastaron con la cabecera de libghostty 1.0.2 (`include/ghostty/vt/terminal.h:1246-1435`), que las cuenta por su cuenta, y con cómo las aplica Sikemux (`reference/sikemux/crates/sikemux-pty/src/program_status.rs`). Lo de los dos agentes no se ha contrastado con nada; el orden de opencode se leyó tres veces, con la misma herramienta, y la primera lectura salió incompleta.
- **Sin comprobar**: nada se ha ejecutado en Linux ni en macOS, y ningún agente de verdad ha pasado por aquí. Es de P38.

## Decisiones (2026-12-26), paquete P35

El crate `crates/core/tg-agent-pty`: las definiciones de Claude Code, Codex y opencode, y el `Machine` de verdad. Lo decidió un agente por delegación del usuario. El trait no cambia.

**No se ha lanzado ningún agente, ni con `--version`.** Lo que sigue sale de la documentación de Claude Code y del código de Codex (`rust-v0.180.0`) y de opencode (`v2.6.7`), leídos el 2026-12-26 en esas etiquetas, línea a línea y sin intermediario. De dónde sale cada dato está en su archivo, en `agents/`.

### 1. Qué se lanza

| | Claude Code | Codex | opencode |
|---|---|---|---|
| Empezar | `--session-id UUID` | `--no-daemon` | `--standalone` |
| Seguir, en su worktree | `--continue` | `resume --no-daemon --last` | `--standalone --continue` |
| Seguir, en una carpeta compartida | `--resume ID` | Empieza otra, y se dice | Empieza otra, y se dice |
| Versión mínima | 2.1.295 | 0.163.0 | 2.1.0 |
| Lo que contesta a `--version` | `2.1.346 (Claude Code)` | `codex-cli 0.180.0` | `opencode v2.6.7` |

- **Una definición con algo de más, de menos o mal escrito se rechaza**, y un test lee las tres. `agents()` devuelve un `Result` solo por eso.
- **Estos son todos los argumentos que pone Termigod**, y un test los compara enteros: ninguno toca los permisos. **Los del usuario van detrás**, sin mirarlos ni esconderlos, también si los cambian. Detrás valen para el subcomando de Codex, que junta los suyos con los de la raíz, y uno que admita varios valores no se come los nuestros.
- **La carpeta no es un argumento**: es la del proceso. Y un identificador que empiece por guion no se puede escribir (punto 3).
- **Si un ajuste del usuario repite o contradice lo nuestro**, como `--no-daemon` otra vez, o `--remote` en Codex, el agente dice el error y acaba, y se ve en el panel *[deducido de su código]*.
- **Al seguir en su worktree se conserva el identificador que se tuviera**, aunque no se use: puede no ser el de ahora.
- **Los tres salen «sin probar»**, también Claude Code. Se ha lanzado en este terminal, pero no con estos argumentos.

### 2. Lo que no era como decía el plan

- **opencode cuenta su estado desde la 2.1.0**, y no se sabía: la 2.0.32 no tiene `program-status.ts`, y la 2.1.0 sí, con `--standalone` y `--continue`.
- **`opencode --continue` filtra por la carpeta actual**, y si no hay ninguna conversación empieza otra. `codex resume --last` hace lo mismo.
- **opencode sí deja variables a lo que lanza**: `AI_AGENT`, `OPENCODE`, `OPENCODE_SESSION_ID` y `OPENCODE_TERMINAL`. Pone también `AGENT`, que no se quita: con ese nombre puede ser de cualquiera.
- **Codex pone cinco más de las que quita Paneflow**: `CODEX_SESSION_ID`, `CODEX_TOOL_CALL_ID`, `CODEX_VERSION`, `CODEX_PERMISSION_PROFILE` y `CODEX_APPLY_PATCH_PRESERVE_LINE_ENDINGS`. Pone también `CODEX_SANDBOX` y `CODEX_SANDBOX_NETWORK_DISABLED`, que no se quitan: dicen que lo que lanza está aislado, y lo que se abra desde ahí lo sigue estando. Tres de las de Paneflow, `CODEX_SHELL` y las dos `CODEX_TUI_…`, no se han encontrado en el código de la 0.180.0, y se quitan igual.
- **Claude Code pone cuatro más de las que se conocían** *[leído, `env-vars.md`]*: `CLAUDE_CODE_BRIDGE_SESSION_ID`, `CLAUDE_CODE_MESSAGING_SOCKET`, `CLAUDE_CODE_MESSAGING_TOKEN` y `CLAUDE_JOB_DIR`. La última es la carpeta de una sesión en segundo plano, y en ella escribe sin pedir permiso: quien la heredara podría tener la excepción de otra *[deducido]*.
- **Quitar `CLAUDE_CODE_CHILD_SESSION` no es un detalle**: con ella heredada, `claude --continue` se salta después la conversación *[leído, `sessions.md`]*. Antes de la 2.1.337 ni siquiera se guardaba, y desde entonces tampoco si la sesión de fuera tiene apagado el guardado *[leído, `errors.md`]*.
- **Codex 0.180.0 tiene ya OSC 7577**, con el que un programa le dice al terminal cómo se le reanuda, menos en Windows. Es lo que falta para seguir una conversación suya en una carpeta compartida, y queda fuera de este hito.

### 3. Que un agente se actualice es cosa del usuario

A una sesión **no se le pone ninguna variable ni ningún argumento** para que el agente no se actualice: al usuario le interesa tenerlo al día, y si no quiere, ya lo tendrá puesto. Se le impide solo en dos sitios:

- **Al preguntarle `--version`**, con `DISABLE_AUTOUPDATER` y `OPENCODE_DISABLE_AUTOUPDATE`. Cuando contesta se mata lo que haya dejado en marcha, y una actualización se quedaría a medias. Codex no lo necesita: contesta antes de mirar si hay otra versión.
- **En las pruebas de P38**, como dice el plan.

*Sin comprobar*: cerrar una sesión mata el árbol entero, también a un agente que se esté actualizando. Si alguno se estropea por eso, se verá en P50.

### 4. Qué programa se usa

| Qué hay | Qué se hace |
|---|---|
| Un `.exe`, en cualquier carpeta del `PATH` | Se usa el primero, aunque antes haya un `.cmd` en otra |
| Solo un `.cmd`, un `.bat` o el guion sin extensión que deja npm | `NeedsExecutable`, y no se ejecuta ni para preguntarle la versión. No se busca el ejecutable que hay detrás: sería leer archivos del agente |
| Un alias de la tienda de Windows, un archivo vacío que abre otra cosa | No cuenta. Si es el que puso el usuario en sus ajustes, sí |
| Uno dentro del repositorio de la sesión | No cuenta, si se busca con `LocalMachine::outside`. Si lo puso el usuario, sí |
| Una carpeta del `PATH` que no es una ruta completa | No cuenta, como en los shells y en git |

- **`detect` no sabe para qué carpeta es**, así que las del repositorio y su worktree las da quien busca. Un repositorio que contenga la carpeta del usuario no se tiene en cuenta: hay quien la tiene entera en git, y los agentes se instalan ahí. Es distinto de lo que hace `tg-git`, que prefiere quedarse sin git.
- **Las aplicaciones de escritorio de Claude y de Codex no estorban**: en `WindowsApps` dejan programas como `claude-desktop.exe` y `codex-core-command-runner.exe`, y ninguno con el nombre del agente.

### 5. `--version`

- **Medio minuto de plazo**, como en `agent-smoke`, porque un antivirus puede mirar el programa entero la primera vez: `claude.exe` y `codex.exe` rondan los 300 MiB. Pasado el plazo muere con todo lo que haya lanzado, y es `NoAnswer`: se puede usar igual.
- **64 KiB de respuesta como mucho.** Si se pasa, falla o no es texto, tampoco cuenta.
- **Se le pregunta desde la carpeta de su programa** y no desde la actual, que puede ser la de un repositorio: hay programas que leen de ahí su configuración al arrancar, como los compilados con Bun *[de memoria]*. Con el `PATH` ya sin las carpetas que no valen, porque el lanzador de npm busca en él a `node`.
- La respuesta va a un archivo sin nombre, como en `tg-git` y por lo mismo (nota 0018, punto 3). Son veinte líneas repetidas; está dicho allí.

### 6. Lo que tiene que mirar P38 en cada definición

**En las tres**: si se sale con los dos Ctrl+C, y en cuánto; si lo que contesta a `--version` tiene la forma de arriba; y si reanuda la última cuando la carpeta es un worktree, después de matar al agente. Codex y opencode comparan la carpeta entera, así que en Windows puede importar cómo esté escrita.

- **Claude Code**: qué hace `--continue` si en esa carpeta no hay ninguna conversación, que su documentación no lo dice; y si `--resume ID` encuentra una que empezó con `--session-id` y acabó sin ningún mensaje. Y **los casos en los que `--continue` no abre la última**, aunque sea la de esa sesión *[leído, `sessions.md`]*: se salta las que empezaron con `/loop` y las que el usuario haya archivado, y si la última sigue en segundo plano, acaba con `Your most recent conversation is running in the background`. En los dos primeros abriría una anterior, si la hay, sin decir nada.
- **Codex**: que con `--no-daemon` no quede ningún proceso al cerrar, y que `resume --no-daemon --last` se entienda en ese orden, que solo está leído.
- **opencode**: lo mismo con `--standalone`. Y si vale elegir el identificador: `--session` crea la conversación si no existe, y solo pide que empiece por `ses`. Con eso se podría seguir también en una carpeta compartida.

Después de mirarlo, `verified = true` en su archivo, con la versión, y se corrige lo que no sea así.

### 7. Lo que queda para otros

- **P39**: el programa de un ajuste es una ruta completa, o un nombre que se busca en el `PATH`. En Windows puede ir sin `.exe`. Una ruta a medias es `ChosenNotFound`.
- **P40**: antes de abrir una sesión en un repositorio, buscar el agente con `outside`, dándole la raíz del repositorio y la del worktree. `detect` puede tardar medio minuto: va en un hilo que pueda esperar. Y lanzar siempre con la carpeta escrita igual. En su worktree, `plan` usa siempre `--continue`, y puede no abrir la última (punto 6). Si el agente sabe reanudar por identificador (`resumes_by_id`) y se conoce el de la sesión, la salida es `--resume ID`, que abre también una que siga en segundo plano *[leído, `sessions.md`]*, y `plan` lo da con `own_folder: false`. No se usa siempre porque, después de un `/clear`, el identificador que se guardó no es el de ahora.
- **P41**: cada definición quita solo las variables de su agente, y faltan las de los demás. Y junto a las de otros terminales tienen que ir `OSC7577_TOKEN` y `PROGRAM_RESUME_TOKEN`, que son de la ventana desde la que se abrió la app. Si la app se abrió desde un agente quedan además otras dos clases, que aquí no se quitan porque por el nombre no se sabe si las puso el usuario:
  - **Las que no llevan el nombre de ningún agente** *[leído, en las mismas etiquetas]*. Codex (`unified_exec/process_manager.rs:96-105`) y opencode (`packages/core/src/shell.ts:67-82`) ponen `NO_COLOR=1`, `COLORTERM` vacía y `PAGER`, `GIT_PAGER` y `GH_PAGER` a `cat`. Codex, también `LANG`, `LC_CTYPE` y `LC_ALL`. opencode, también `GIT_EDITOR` y `GIT_SEQUENCE_EDITOR` a `false`, `GIT_TERMINAL_PROMPT=0`, `DEBIAN_FRONTEND`, `CARGO_TERM_PROGRESS_WHEN`, `PIP_NO_INPUT` y `PIP_PROGRESS_BAR`. Con ellas, una sesión sale sin colores, y un `git commit` sin mensaje falla.
  - **Las de la app de escritorio de Claude.** El shell de una sesión suya lleva unas veinte `CLAUDE_…` más que `env-vars.md` no nombra, como `CLAUDE_CODE_HOST_SESSION_ID`, y también `CLAUDE_CODE_DISABLE_TERMINAL_TITLE`, con la que la sesión sale «sin estado», y `GIT_EDITOR=true` *[mirados solo los nombres y ese valor]*. Las `CLAUDE_…` las quita `agent-smoke`, por su prefijo.

  Lo que sí se sabe es si la app se abrió desde un agente: están `CLAUDECODE`, que ponen también las extensiones de los IDE en su terminal, `CODEX_CI` u `OPENCODE`. Es con lo que P41 puede decidir.
- **P46**: decirle al usuario que, si su agente es un `.cmd`, puede poner la ruta del ejecutable en los ajustes.

### 8. Qué se midió y qué no

- **Medido**: `cargo nextest run -p tg-agent-pty`, 28 tests, unos 3 s, con `fake-agent` en el lugar de los agentes, y un doctest. Con 72 cambios a propósito en una copia, de uno en uno, los tests notaron 64 a la primera. De los otros ocho, seis llevaron a un test nuevo y uno a quitar código que sobraba. El último, no mirar si lo que se encuentra es un archivo, no se nota en Windows, donde una carpeta ocupa cero; en Linux y macOS, sí *[deducido]*.
- **Una revisión encontró después** que el `Debug` de `LocalMachine` enseñaba las carpetas del `PATH`, que llevan el nombre de la cuenta; que faltaban seis variables de los agentes; que quien leía la respuesta compartía el sitio con quien la escribe; y que ningún test notaba si el agente hereda la entrada o la salida de errores de la app. Se arregló empezando por tests que fallaban, salvo lo último, que ya estaba bien y solo le faltaba el test. Con otros 16 cambios a propósito sobre eso falla al menos un test con cada uno.
- **Clippy** pasa para `x86_64-unknown-linux-gnu` y `aarch64-apple-darwin` con la receta de la nota 0003 (paquete P15), sin bajar nada, también en `tg-pty`, `tg-git` y `tg-core`. Allí no se ha ejecutado nada.
- **Deducido**: la forma de `--version` de Codex y de opencode, que sale de las bibliotecas con las que leen sus argumentos.

## Decisiones (2026-12-26), paquete P38

La parte de código: `agent-smoke` lanza cualquiera de los tres agentes con las definiciones de `tg-agent-pty`, y con `--status` les manda dos mensajes fijos y apunta qué estados cuentan. Lo decidió un agente por delegación del usuario.

**Quien escribió esto no ha lanzado ningún agente de verdad, ni con `--version`.** Los puntos 1 a 7 dicen cómo está hecho; las respuestas van en el punto 8, y hoy está casi vacío. Se lanzan con permiso expreso de quien tiene la cuenta: dos mensajes fijos por agente, sin contestar a sus permisos y sin tocar sus archivos.

### 1. Cómo se lanza

| Orden | Qué hace | Manda mensajes |
|---|---|---|
| `cargo xtask agent-smoke --agent codex` | Llega a su pantalla principal, sale y mide | No |
| Con `--folder RUTA` | Lo mismo en otra carpeta: un worktree de fuera (pregunta 4) | No |
| Con `--resume` | Sigue la última conversación de esa carpeta. Donde no hay ninguna, contesta a la pregunta 3 | No |
| Con `--memory` | Tres a la vez, y su memoria (pregunta 5) | No |
| Con `--status` | Todo lo del punto 2 | **Dos** |

- **Se lanza lo que lanzaría la app**: `detect` y `plan`, con sus argumentos, sus variables y sus pasos para salir. Ya no lleva `--permission-mode default`, porque la app no toca los permisos: si el usuario tiene puesto que no se le pregunte, el segundo mensaje crea el archivo sin pedir nada. Los tiempos no se comparan sin más con los de la nota 0003, que son de los argumentos de antes.
- **Lo único que se añade es que no se actualice**: `DISABLE_AUTOUPDATER` y `OPENCODE_DISABLE_AUTOUPDATE`, y a Codex `-c check_for_update_on_startup=false`. La versión se pregunta otra vez al acabar, y si ha cambiado se avisa.
- **Al preguntarle la versión no se corta con el primer Ctrl+C**, como hacía antes: lo hace `LocalMachine`, con su plazo de medio minuto. Se deja en cuanto contesta.

### 2. Lo que hace `--status`, en una sola ejecución

1. Si en la carpeta ya hay un `vacio-termigod.txt`, no lanza nada.
2. Lo lanza y espera su pantalla principal. Con un diálogo, o si no ha contado ningún estado, lo cierra sin haberle mandado nada.
3. Teclea «di hola» y pulsa Intro. Apunta lo que cuente hasta que lleve 90 s sin contar nada nuevo y sin trabajar (`--quiet`), o hasta los 300 s (`--turn`).
4. Hace lo mismo con «crea un archivo vacío llamado vacio-termigod.txt». Si pide permiso, no le contesta. Si enseña un diálogo sin contarlo con OSC 7501, lo dice, y tampoco.
5. Cierra el terminal, que lo mata, sin Ctrl+C ni ninguna otra tecla.
6. Si ha creado el archivo y está vacío, lo borra. Si lleva algo dentro o no es un archivo, no lo toca y lo dice.
7. Lo lanza como la app para seguir la última de la carpeta, y después por su identificador si sabe. Dice si se ven los dos mensajes, sí o no, y sale.
8. Mira otra vez si está el archivo. Si ha aparecido al seguir la conversación, lo dice y no lo borra.

**Los 90 s son por si pasa a reposo él solo** al cabo de un minuto; no se sabe. Con menos, un «no» no querría decir nada.

### 3. Por qué no puede pasarse

- **Los dos mensajes están escritos en el código** (`messages.rs`). La función que teclea pide un valor que solo se puede hacer ahí, que se da una vez por proceso y que se gasta al usarlo: mandar otro texto, o el mismo dos veces, no compila o no tiene con qué.
- **El segundo no sale si algo del primero va mal**: si no cuenta nada, si se muere, si no acaba, si pide algo, si enseña un diálogo aunque no lo cuente o si dice que ha acabado con un error. Con Claude Code, tampoco si no se ve el cuadro donde se escribe. Ni si entre tanto aparece el archivo.
- **Al seguir la conversación** se usa la función de siempre, que solo sabe salir.
- **Si no se sabe si lo ha recibido, no se repite.** Se mira después si está en la conversación: es la única forma de saberlo sin mandarlo otra vez.
- **Lo que no impide el programa es lanzarlo otra vez.** Eso lo impide quien lo lanza, y por eso `--help` dice que hace falta permiso para ese agente y ese día.

### 4. Cómo se teclea

- **Letra a letra, con 20 ms entre una y otra**, como una persona, y no con un pegado. Codex toma por un pegado tres letras seguidas a menos de 8 ms, y durante 120 ms toma el Intro por un salto de línea *[leído con intermediario: `codex-rs/tui/src/bottom_pane/paste_burst.rs`, etiqueta `rust-v0.180.0`]*. En el prototipo S5 se le tecleó así a Claude Code 2.1.278 y 2.1.333, cada 8 ms y con medio segundo antes del Intro (`spikes/s5-ide-bridge/src/main.rs`), y con la 2.1.333 editó el archivo que se le pedía (nota 0005).
- **Antes de cada letra se mira la pantalla**, y no solo antes de la primera: si hay un diálogo, o Claude Code no enseña el cuadro donde se escribe durante un segundo, no se teclea nada más. Una letra suelta contesta a un permiso de Codex: `a` lo da para toda la sesión, `d` lo niega y `c` lo cancela *[leído con intermediario: `keymap.rs`, etiqueta `rust-v0.180.0`]*, y los dos mensajes las llevan.
- **Antes del Intro, el texto tiene que llevar medio segundo seguido viéndose.** Si no se ve en 5 s, o se veía y algo lo tapa más de un segundo, no se pulsa: aceptaría la opción elegida de lo que haya delante.
- **Lo que no se puede evitar** es la tecla que ya va de camino cuando se abre un diálogo: entre que el agente lo pinta y que se ve aquí pasa un momento. Codex, además, retrasa un segundo los permisos si se acaba de teclear *[leído con intermediario, en la misma etiqueta]*; de Claude Code no se sabe.
- **Que lo ha recibido** se sabe porque cuenta algo después.

### 5. Cómo se sabe que ha llegado

Con Claude Code, como hasta ahora, por la forma de su pantalla (nota 0003, «paquete P25», punto 5). De los otros no se conoce ninguna: vale **haber pintado algo y contar que está en reposo**, durante un segundo entero sin que cambie nada. En los tres, si cuenta que espera algo es un diálogo, se reconozca o no; y también si lleva el pie de uno, «enter to confirm» o «esc to cancel». Ese pie lo lleva un permiso de Codex 0.160.0 y no lo llevan sus pantallas en reposo ni trabajando, en las que guarda `reference/paneflow` (`runtimes/codex/fixtures/screens`).

**El que no cuente nada no llega nunca**, y se cierra al vencer el plazo. No se ha buscado otra señal: por la pantalla no se distingue un cuadro de texto de un diálogo sin conocerla, y a un diálogo no se le pulsa ni Ctrl+C. Las versiones mínimas ya son las primeras que lo cuentan.

### 6. Qué se enseña

- **Por cada informe**: cuándo llegó, si es de la raíz o de un hijo, con un número, qué estado dice y qué espera. **Al lado, lo que diría `StatusTracker`**, sin nadie mirando la sesión: es lo que enseñaría la barra (criterio 5 del plan).
- **Nunca** el título, el mensaje, el nombre del programa ni el identificador del informe, ni nada de la pantalla. Los tests meten una palabra en cada uno de esos sitios y la buscan en lo que dice, acabe como acabe.
- **Cuántos informes ha mandado y cuántos han llegado.** Lo primero se cuenta en los bytes del pseudoterminal. Si no son los mismos, `tg-term` ha juntado alguno (punto 10 de P34), y la barra tampoco lo vería.
- **La memoria es la privada**, de cada agente con todo lo que haya lanzado y siga teniendo padre. No cuenta `OpenConsole.exe`, que es del terminal y no suyo. En Linux y macOS es la residente, que cuenta en cada proceso lo que comparten.

### 7. Lo que no mira

- **Qué cuenta al interrumpirlo.** Pide una tecla más con el agente trabajando, y con los dos mensajes fijos de P38 no se ve. Queda para P50, con lo de tener algo trabajando a la vez.
- **Si el foco cambia algo.** A un agente no se le dice nunca que el terminal ha ganado o perdido el foco; en la app, sí. Puede que Codex pase a reposo con eso o con la primera tecla *[deducido: tiene una función para darlo por visto, `acknowledge_program_status`, y no se ha encontrado quién la llama]*. Lo que cuente mientras se teclea el segundo mensaje sale aparte.
- **`--continue` abre la última conversación de la carpeta, sea de quien sea.** Con `--status` es la que se acaba de tener, salvo que haya otra sesión en marcha en esa misma carpeta. Mejor en una que no use nadie.
- **Un diálogo de Codex sin ese pie que tampoco cuente.** Con Claude Code se nota porque falta el cuadro donde se escribe; de Codex no se conoce su cuadro. Las letras del segundo mensaje le llegarían; el Intro, solo si a la vez se viera lo tecleado.

### 8. Las respuestas

**Casi sin contestar.** La tabla se rellena con lo que diga el programa, y sin nada de su pantalla.

| | Claude Code | Codex | opencode |
|---|---|---|---|
| Versión, y si ha cambiado | | | |
| 1. ¿Llega a su pantalla principal? En cuántos ms | | | |
| 1. ¿Sale con los dos Ctrl+C? En cuántos ms, y si queda algo | | | |
| 2. Al arrancar | «En reposo», **también con el inicio de sesión delante** | Una versión anterior a la primera que lo cuenta, nada | |
| 2. Con el diálogo de confianza | | | |
| 2. Al trabajar | | | |
| 2. Al pedir permiso | | | |
| 2. Al acabar | | | |
| 2. ¿Pasa de «terminado» a «en reposo»? Cuándo | | | |
| 2. Al salir | | | |
| 2. Informes que manda, y que llegan | | | |
| 3. ¿Sigue la última de la carpeta, después de matarlo? | | | |
| 3. ¿Y por su identificador? | | | |
| 3. ¿Y si no había ninguna conversación? | | | |
| 4. En un worktree de fuera, ¿pregunta otra vez por la confianza? | | | |
| 5. Memoria de tres a la vez, y en cuántos procesos | | | |

Y lo que contó cada uno en cada momento, al lado de lo que enseñaría la barra (criterio 5 del plan): **falta**.

Después, en `crates/core/tg-agent-pty/agents/`, `verified = true` en los que se hayan probado, y lo que no sea como dicen las definiciones.

### 9. Qué se midió y qué no

- **Ensayado con `fake-agent` haciendo de agente**, en Windows: los dos mensajes con y sin permiso; un diálogo al arrancar, contado como hijo y como raíz; sin contar nada; sin contar nada después del Intro; muriéndose a la mitad; trabajando sin acabar; pidiendo algo ya en el primero; acabando con un error; con los estados en otro orden; sin que se vea lo tecleado; con un diálogo que se abre mientras se teclea; sin poder seguir de una de las dos formas; con el archivo ya puesto, apareciendo antes de tiempo o con algo dentro; tres a la vez, y con uno que falla; y parado con Ctrl+C a la mitad.
- **Con 26 cambios a propósito** en una copia, de uno en uno, los tests notaron 22 a la primera. Tres llevaron a mejorar los tests: el medio segundo de antes del Intro, el permiso que se retira solo y no seguir la conversación después de un Ctrl+C. El último no se nota: sin cerrar los tres terminales de `--memory` uno a uno, los cierra el anfitrión al soltarse.
- **Una revisión encontró después** que, si se abría un diálogo a medio teclear, le llegaban las letras que faltaban; que se pulsaba Intro sobre uno que no se reconociera y tapara lo tecleado en el último medio segundo; que un permiso a la vista y sin contar no se decía; que un archivo creado al seguir la conversación se quedaba sin decirlo; y que la mitad alta del identificador de la conversación no salía al azar. Se arregló empezando por tests que fallaban, salvo lo último, que lleva un test que falla con el código de antes. Con 15 cambios a propósito sobre eso falla al menos un test con cada uno; tres no se notaban a la primera, y llevaron a añadir o cambiar un test. Los 86 tests de `agent-smoke` pasan también dos veces seguidas con 30 bucles de carga en 24 hilos.
- **Clippy** pasa para `x86_64-unknown-linux-gnu` y `aarch64-apple-darwin` con la receta de la nota 0003 (paquete P15), sin bajar nada. Allí no se ha ejecutado nada.
- **Sin comprobar**: nada con un agente de verdad. Sobre todo, que Codex cuente que está en reposo nada más llegar. Si no lo hace, se cierra al vencer el plazo, sin haberle mandado nada.
- **Dos cosas de más en `fake-agent`**, que le sirven a P37: `TG_FAKE_AGENT_VERSION`, con lo que contesta a `--version`, y la orden `create-file`.

### 10. Lo que ya se sabe de los de verdad

Con permiso expreso de quien tiene la cuenta y **sin mandar ningún mensaje**. *[Medido en Windows 11, build 26100, con el binario en modo de depuración.]*

| Agente | Caso | Qué hace |
|---|---|---|
| Claude Code | Con el inicio de sesión delante | Puede contar «en reposo», aunque no pueda trabajar |
| Cualquiera | Con un diálogo que hay que contestar | `agent-smoke` lo cierra sin contestarle |
| Codex | Una versión anterior a la 0.156.0, con `--no-daemon` | No entiende el argumento y acaba con el código 2 |
| Codex | La misma, sin ese argumento | Arranca |

- **Un diálogo de un agente lo contesta una persona.** Hasta que esté hecho no se vuelve a lanzar: es lo que dice `AGENTS.md`.
- **Una versión vieja no solo no cuenta su estado: puede no arrancar.** El plan decía que por debajo de la mínima se lanza igual y se ve el error en el panel, y con Codex eso era una sesión que moría siempre. Ahora cada definición dice desde qué versión entiende un argumento (`[args.since]`), y a una anterior no se le da. `--no-daemon` es de la 0.156.0, y `--standalone`, de la 2.0.0 *[leído en el código de cada etiqueta: la 0.155.0 y la 0.156.0, la 1.18.25 y la 2.0.0]*. A Codex, antes, no le hace falta: la 0.155.0 usa un servidor si ya hay uno en marcha, y no lo lanza, así que cerrar una sesión no corta otra. Lo de opencode 1 no se ha mirado. Si no se sabe qué versión es, van todos.
- **opencode 1 no se reconoce**: contesta a `--version` solo con el número, y la definición espera `opencode v…` *[deducido de su código]*. Saldría como que no se entiende, y se le daría `--standalone`. Se mira cuando se pruebe opencode.
- **«En reposo» no quiere decir que se le pueda hablar.** Claude Code lo cuenta con el inicio de sesión delante, y la barra enseñaría «inactiva» en una sesión que no puede trabajar. No hay otra señal: ni dice que espere (`blocked`, con `auth`) ni sale. P45 no puede distinguirlo: se ve al abrir la sesión.

## Decisiones (2026-12-27), paquete P37

`fake-agent`, el programa de mentira de `tg-testkit`, haciendo de Claude Code, de Codex y de opencode, y los guiones con los que P40, P41 y P42 van a probar las sesiones. Lo decidió un agente por delegación del usuario.

**No se ha lanzado ningún agente de verdad.** Lo que hace cada uno sale de los paquetes P35 y P38 de esta nota. Cómo se escribe un guion y qué entiende cada agente está en `crates/core/tg-testkit/src/fake_agent/guion.md`, «Hacer de un agente»; aquí, por qué es así.

### 1. Cómo se usa

Un test monta un reparto (`fake_agent::Cast`) y pone en él a los agentes que quiera, cada uno con su guion. `Cast::env` da lo que cambia en el entorno de quien los busca y de ellos: un `PATH` con una sola carpeta, la de los programas, y `TG_FAKE_AGENT_CAST`. Con eso, `detect` los encuentra y `plan` los lanza como a los de verdad. `Cast::launches` dice qué contó cada uno en cada arranque: con qué argumentos, en qué carpeta y qué conversación abrió.

- **Todo está en la carpeta temporal del reparto**, que se borra al soltarlo: los programas, los guiones, lo que dicen y las conversaciones. Nada en la del usuario ni en la del repositorio.
- **Vale desde cualquier crate**, también `tg-sessions` y `tg-core`, sin ninguna feature: el programa sale de `fake_agent::path`, que es el que `check` deja compilado en `target/fake-agent`.
- **En Linux y macOS el programa es un enlace** a ese, y no una copia, por el «Text file busy»; en Windows, una copia. Sabe de quién hace por el nombre con el que lo lanzan.
- **Hacen falta las dos cosas, el nombre y la variable.** Un `claude.exe` suelto que en realidad sea `fake-agent` no hace de nadie: acaba con el código 121 y dice que no es Claude Code. Con la variable, lo primero que pinta es que no es el de verdad.

### 2. Lo que se decidió

- **Los argumentos que entiende están escritos otra vez, y no se leen de las definiciones de `tg-agent-pty`.** Si se leyeran, un cambio equivocado en una definición valdría para los dos y no se notaría. Así, lo que no entiende es un error con el código 2, que se ve en su terminal y en `launches`. Un test pasa las tres definiciones de verdad por él: empezar, seguir en su carpeta y seguir en una compartida, con una versión de ahora y con una vieja.
- **La versión que dice decide qué argumentos entiende**: `--no-daemon`, desde la 0.156.0 de Codex, y `--standalone`, desde la 2.0.0 de opencode. Si alguien vuelve a darle `--no-daemon` a una anterior, el test falla como fallaría de verdad (paquete P38, punto 10).
- **Una conversación existe desde que se le escribe, y no desde que arranca.** Es lo que distingue `has_worked`. Se apunta en ese momento, así que sigue ahí si lo matan. La carpeta se compara tal como está escrita, como hacen Codex y opencode: si P40 lanza una vez con una forma y otra con otra, el test no encuentra la conversación. **Eso se nota en Windows**, donde basta con otras mayúsculas, y lo mira un test. En Linux y macOS la carpeta actual la da el sistema (`getcwd`), ya sin enlaces: si las dos formas se diferencian en un enlace, son la misma carpeta y ningún test lo nota *[de su documentación, sin ejecutar]*.
- **Los guiones no llevan ningún plazo.** Cada uno espera a que se le escriba, y con cada Intro da un paso: quien prueba mira un estado cuando ha llegado y lo deja ahí lo que quiera, vaya la máquina como vaya.
- **Todo lo que cuentan lleva una palabra** (`battery::SECRET`): el título y el programa, el título y el mensaje de cada informe. Así P40 a P42 pueden buscarla en lo que se guarda, que es donde no puede estar.
- **El modo crudo se pone antes de la primera orden**, y no al esperar: quien ve que está en reposo ya le puede escribir, y un Ctrl+C que llegara antes lo mataba.

### 3. Lo que está elegido porque no se sabe

Cuando P38 lo mire en los de verdad, se corrige en `src/bin/fake-agent/acting.rs`, en `src/fake_agent/battery.rs` y en `guion.md`:

| Qué | Qué se ha puesto |
|---|---|
| `claude --continue` donde no hay ninguna conversación | Acaba con el código 1. Su documentación no lo dice, y es lo peor que le puede pasar a quien lo lanza |
| Con qué código acaba `claude --resume ID` si no la encuentra | Con 1. Que lo dice y acaba sí está leído |
| Con qué código acaban Claude Code y opencode con un argumento que no entienden | Con 2, que es lo que hace un Codex anterior a la 0.156.0 |
| `claude --session-id` con el identificador de una que ya existe | Es un error. Señala a quien da dos veces los mismos bits al azar |
| Desde cuándo hay algo que reanudar | Desde el primer mensaje, en los tres |
| Qué cuenta Claude Code al pedir permiso | Que está bloqueado, y que es por un permiso |
| Cómo sale mientras trabaja o pide permiso | Con el segundo Ctrl+C, y con el código 0, esté donde esté |
| `--model`, que hace de argumento del usuario | Lo entienden los tres. Está de memoria |

**Lo que los de verdad hacen y este no**: saltarse una conversación archivada, una que empezó con `/loop` o una que sigue en segundo plano (Claude Code); preguntar por OSC 7501 antes de contar su estado, porque este lo cuenta siempre; y dejar de contarlo en una versión anterior a la primera que lo cuenta. Para lo último está el guion `silent`.

### 4. Los guiones, y la fila de P42 de cada uno

| Fila de P42 | Guion |
|---|---|
| Tres a la vez; trabaja, pide permiso, sigue, termina y sale; matar el núcleo; reanudar sin conversación; archivos trampa | `turn`. opencode no dice que ha terminado, porque no lo cuenta de serie: vuelve a reposo, y el estado que sale es el mismo |
| Sale de golpe trabajando | `crash` |
| No cuenta nada | `silent` |
| No hace caso de Ctrl+C | `stubborn`. Tampoco en reposo: se puede cerrar sin haberle escrito nada, y hay que matarlo igual |
| Lanza hijos y nietos | `family` |
| 100 MiB de salida en una mientras otra pide permiso | `flood` y `turn` |

Y dos que no están en esa tabla: `busy_child`, con una conversación hija que trabaja mientras la raíz espera, que es el caso en el que P40 no puede preguntar a git; y `login`, el inicio de sesión de Claude Code, que cuenta «en reposo» y no puede trabajar.

### 5. Lo que queda para otros

- **P40 y P42**: `Cast::env` no deja git en el `PATH`, a propósito, para que nadie encuentre a un agente de verdad. Quien lo necesite pone su carpeta detrás de `Cast::programs`; si en ella hay además un agente que el reparto no lleva, `detect` lo encontraría.
- **P40**: en Linux y macOS, si se resuelven los enlaces de la ruta del programa antes de lanzarlo, lo que se lanza se llama `fake-agent` y falla con el código 121. `detect` no los resuelve.
- **P38**: el punto 3.

### 6. Qué se midió y qué no

- **Medido**: `cargo nextest run -p tg-testkit --all-features`, 317 tests, 35 de ellos nuevos. El nuevo que más tarda, unos 2 s, y 10 con la máquina ocupada por 30 bucles, en 24 hilos, donde pasan igual las dos veces que se probó. `en_un_terminal_llegan_y_salen_como_los_de_verdad` puede tardar más: con carga un agente puede no salir en los tres segundos que le da su definición, y entonces, y solo entonces, se repite mientras no hayan pasado 45 segundos. Los guiones pasan por el núcleo de terminal y por `StatusTracker`, y se comparan los estados enteros, en su orden.
- **Con 52 cambios a propósito** en una copia, de uno en uno, los tests notaron 48 a la primera. De los otros cuatro, tres llevaron a mejorar los tests: que el guion del entorno mande sobre el reparto, que opencode no diga que ha terminado y que las mayúsculas del nombre den igual. Repetidos después, los tres se notan. El cuarto no lo nota ninguno: sin `ctrl-c ignore` al principio de cada guion, un Ctrl+C que llegue cuando ya ha dejado el terminal como estaba lo mata, y eso depende del momento. De otros tres, uno no se notaba, poner el modo crudo otra vez en `prompt`, y se quitó, porque sobraba.
- **Una revisión encontró después** que `stubborn` sí salía con dos Ctrl+C si todavía estaba en reposo; que ningún test notaba si `Cast::env` dejaba detrás el `PATH` de la máquina, si la carpeta dejaba de compararse como está escrita, si `busy_child`, `stubborn` o `flood` no apuntaban su conversación, si `family` no llegaba a estar en reposo o si la palabra no se veía en la pantalla; y que, si un agente no llegaba a la suya, el test que pasa a los tres por un terminal se agotaba sin decir por qué. Está arreglado. De diez cambios a propósito como esos, en una copia y de uno en uno, se notan los diez, y el del agente que no llega falla al minuto y lo dice. Cerrado en un terminal mientras está en reposo, después de tres Ctrl+C, `stubborn` seguía vivo, murió al cerrarlo y no dejó ninguna conversación: se miró en Windows, con un test que no se ha guardado, porque con el núcleo delante es de P42.
- **Clippy** pasa para `x86_64-unknown-linux-gnu` y `aarch64-apple-darwin` con la receta de la nota 0003 (paquete P15), con las features y sin ellas, sin bajar nada.
- **Sin comprobar**: nada se ha ejecutado en Linux ni en macOS, y ahí cambia lo del enlace y el nombre. Ningún otro crate usa todavía `Cast`. Desde `tg-core` funciona, sin ninguna feature: se probó con un test que no se ha guardado. Que valga desde `tg-sessions`, cuando exista, es *[deducido]*.

## Decisiones (2026-12-27), lo que enseñó el CI en Linux y en macOS

Lo de esta sección lo decidió también un agente por delegación del usuario.

- **`LocalMachine::outside` no veía un enlace del repositorio que lleva fuera**, si se llegaba a él por otro. Está arreglado, y contado en la nota 0018, en la sección de este mismo día.
- **`si_una_forma_de_seguirla_falla_se_prueba_la_otra` falló en macOS por el banco de pruebas**, y no por `agent-smoke`. El test iba poniendo el guion de cada arranque cuando veía que el anterior ya tenía el suyo, mirándolo cada 5 ms. El segundo agente de ese test acaba nada más empezar, y el tercero arrancó antes de que estuviera su guion: repitió el segundo. Con el banco de antes y una mirada cada 300 ms sale en Windows el mismo fallo, línea por línea *[medido]*.
- **Ahora los guiones los reparte `fake-agent`**: `TG_FAKE_AGENT_SCRIPT` puede ser una carpeta con `0.txt`, `1.txt` y así, y cada arranque se queda con el suyo. No hay nada que llegue tarde, y vale para todos los tests de `agent-smoke` que lanzan más de uno.
- **Un test más dependía de lo cargada que estuviera la máquina**, y falló en macOS una vez de dos: `si_algo_tapa_lo_tecleado_no_pulsa_intro`. Si el diálogo tarda menos en salir que `agent-smoke` en mirar si se ve la última letra, lo que echa de menos es el sitio donde se escribe, y lo dice con otra frase. En los dos casos hace lo que debe, que es no pulsar Intro. El test admite las dos con Claude Code, que es de quien se sabe dónde se escribe; quitándole la espera sale en Windows el mismo fallo *[medido]*.
- **`fake-agent` espera, antes de salir, a que lean lo que ha escrito**, cinco segundos como mucho. En macOS, si nadie lee mientras un programa cierra el terminal, el sistema tira lo que quedaba (nota 0003), y con el runner cargado se perdió entero lo de un guion que solo decía su número y acababa: `soltar_el_anfitrion_no_deja_ningun_programa_ni_ningun_hilo`, en `tg-term`, se agotó esperándolo. Se arregla en un solo sitio para todos los tests que lo usan. Con un programa de verdad puede pasar igual, si la app pasa ese tiempo sin leer.

## Decisiones (2026-12-28), paquete P49

El humo nocturno con los agentes de verdad: el trabajo `agentes` de `nightly.yml` baja Claude Code, Codex y opencode en una versión fijada y los lanza dentro del terminal de Termigod, sin ventana y **sin ninguna cuenta**, hasta su primera pantalla. Sirve para enterarse de que una versión nuestra ya no los abre, no los pinta o no los cierra. Lo decidió un agente por delegación del usuario.

**Con los de verdad no ha corrido todavía.** Quien escribió esto no ha bajado, instalado ni lanzado ninguno: ha leído las fichas del registro de npm, la documentación y el código público. La primera ejecución puede fallar por lo que está marcado como *[deducido]*, y entonces lo que hay que corregir es eso.

### 1. Dos piezas

| Pieza | Qué hace |
|---|---|
| `agent-smoke --first-screen` | Lanza un agente sin cuenta, espera su primera pantalla, lo cierra y dice cómo ha ido |
| `cargo xtask first-screens RESUMEN` | Baja los tres, los comprueba, lanza cada uno con lo anterior y escribe el resumen |

- **Toca dos crates**, `tg-testkit` y `xtask`: el segundo no puede compilar el núcleo, y ninguna de las dos piezas sirve sin la otra. Es como `vt-fuzz` (P27).
- **`cargo xtask agent-smoke` sigue igual**, y con `CI` puesta se sigue negando, se le pida lo que se le pida.
- **Va uno detrás de otro.** Si uno no se puede bajar, no es el fijado, no llega o no se cierra, se apunta y se sigue con el siguiente. El comando acaba mal si falla alguno. El resumen se escribe antes de empezar cada uno y al acabar: si algo corta el trabajo, dice con cuál estaba y cuáles faltan.
- **Si quien se rompe es `agent-smoke`**, el resumen lo dice, con su código de salida, en vez de dar por motivo lo último que escribió. Lo que explique por qué está en el registro del trabajo.

### 2. Qué se da por bueno

Llegar a una pantalla que se reconozca, que dure un segundo, y que al cerrar no quede ningún proceso.

| Agente | Pantalla | Cómo se reconoce |
|---|---|---|
| Claude Code | Elegir el tema, la confianza en la carpeta o iniciar sesión | Por las frases de P25, que son de la 2.1.346. La que se prueba es la 2.1.358, y pueden haber cambiado |
| Codex | Iniciar sesión, o la confianza en la carpeta | «Sign in with ChatGPT» y «Trust this folder» *[leído, `codex-rs/tui/src/onboarding/auth.rs` y `trust_directory.rs`, etiqueta `rust-v0.180.0`]* |
| opencode | La principal | Pone «Ask anything» y cuenta que está en reposo *[leído, `packages/tui/src/component/prompt/index.tsx`, etiqueta `v2.6.7`]*. Que sin sesión empiece ahí es *[deducido]*: lo único que se ha visto que abra solo son las novedades de una versión, y en una carpeta de usuario vacía no salen *[leído, `packages/tui/src/app.tsx` y `util/highlights.ts`]* |
| Los tres | Cuenta con OSC 7501 que espera el inicio de sesión | Por el informe |

- **Lo demás es un fallo**, y dice qué es, o el bulto de siempre si no se reconoce: cuántas filas, rayas y marcas. También un diálogo que se reconoce y no es de esos: si Claude Code preguntara por una clave de API, es que le ha llegado una.
- **La pantalla principal solo vale en opencode.** Claude Code y Codex no llegan a la suya sin sesión, así que verla es la señal más clara de que les ha llegado una cuenta: el trabajo sale en rojo y no se les pulsa nada. La de Claude Code se reconoce, y lo dice. La de Codex no, a propósito, y sale como algo que no se reconoce: tomar por ella otra cosa sería pulsarle Ctrl+C. La de opencode exige las dos señales por lo mismo.
- **A un diálogo no se le pulsa nada, tampoco Ctrl+C**, como en los demás modos: se cierra el terminal, y se mira que muera con todo lo que haya lanzado. Aquí no hay nadie por quien contestar y se podría haber hecho una excepción, pero la regla vale más sin ninguna. **Lo que se pierde**: que Claude Code y Codex salgan con los dos Ctrl+C no se prueba aquí. opencode sí, porque llega a la principal.
- **Con opencode esa regla tiene un límite.** Pinta sus diálogos en una capa encima de lo demás, que se seguiría viendo *[lo segundo, deducido de `packages/tui/src/ui/dialog.tsx`]*, y no se sabe que lleven el pie por el que se reconocen los de los otros dos. Se reconoce el de las novedades, por «What's new in», y es un fallo; es el único que se ha visto que abra solo *[leído con una herramienta que resume cada página, `packages/tui/src/app.tsx` y `component/dialog-highlights.tsx`, etiqueta `v2.6.7`]*. Si otra versión abriera otro y se siguiera viendo «Ask anything», saldría como la principal y recibiría los dos Ctrl+C. No sería la respuesta de nadie, porque ahí no hay ninguna cuenta, pero el resultado diría que ha llegado a donde no ha llegado.
- **Claude Code puede contar «en reposo» con uno de esos delante** (P38, punto 10), así que no se usa para decidir. Codex cuenta la confianza en la carpeta y no el inicio de sesión *[leído, `terminal_program_status.rs`]*.

### 3. Que no se use con una cuenta

Hay dos cerraduras, y ninguna depende de la otra:

1. **Sin la variable `CI` no se lanza nada**, ni para preguntar la versión. Lo miran las dos piezas, cada una por su lado. Para `agent-smoke` es al revés que en los demás modos: ahí quien se niega con `CI` es `xtask`.
2. **Aunque la ponga alguien a mano, o el CI tenga una clave, no llega ninguna cuenta.** El agente recibe solo las variables de una lista, las que necesita cualquier programa para arrancar: no se quitan las que se sabe que llevan claves, porque puede haber otras. La carpeta del usuario es una vacía que se borra al acabar, y a su lado hay otra, también vacía, en la que se lanza. Con cambiar `HOME` no bastaba: Codex le pregunta a Windows cuál es la carpeta del usuario, así que se le da `CODEX_HOME`, y con `CLAUDE_CONFIG_DIR` Claude Code tampoco mira en macOS la entrada del llavero de quien lo lanza *[leído, https://code.claude.com/docs/en/authentication.md]*. A opencode se le dan las cuatro `XDG_…`.

De paso, el agente no ve `CI`, y con ella un programa puede pintar de otra forma.

En el workflow no hay ningún secreto ni ninguna variable de más, y un test falla si aparecen. **La caché de libghostty-vt solo se recupera**: guardarla iría al final, después de ejecutar tres programas de fuera, y es la misma que lee el CI.

### 4. Las versiones, y lo que se baja

| Agente | Versión | Paquete de npm |
|---|---|---|
| Claude Code | 2.1.358 | `@anthropic-ai/claude-code-SISTEMA` |
| Codex | 0.180.0 | `@openai/codex`, en la versión `0.180.0-SISTEMA` |
| opencode | 2.6.7 | `@opencode/cli-SISTEMA` |

- **Son las que se leyeron para las definiciones** de `tg-agent-pty` (P35). Están en un solo sitio, `xtask/src/first_screens.rs`. El workflow no dice ninguna, y un test falla si nombra a un agente. Otro compara el nombre y el programa de cada uno con su definición, y que la versión no sea anterior a la mínima.
- **`opencode-ai`, el paquete de siempre, es la versión 1**, que la app no reconoce (P38, punto 10). La 2 se publica como `@opencode/cli`.
- **Se baja el paquete de cada sistema, que lleva el ejecutable, y no se usa npm.** `agent-smoke` necesita en Windows un `.exe`, y npm deja un `.cmd`; y así no se ejecuta ningún guion de instalación. Se comprueba con el SHA-512 que publica el registro, fijado en el código, antes de escribirlo en el disco. Los nueve se han leído dos veces de su ficha, y son los del código *[medido el 2026-12-28]*. Se saca con las piezas de `build-ghostty`: se mira cada entrada antes de sacar nada.
- **El programa se busca por su nombre**, y tiene que haber uno solo. El de Codex está en `vendor/DESTINO/bin/` *[leído, `codex-cli/bin/codex.js`]*, y el de opencode se llama así al compilarlo *[leído, `packages/cli/script/build.ts`]*. Dónde lo pone el paquete de Claude Code no está escrito en ningún sitio que se pueda leer sin bajarlo.
- **Queda en la carpeta temporal del sistema** y no en `target/`: un agente que esté dentro del repositorio no cuenta (P35, punto 4).
- **Lo que se lanza tiene que decir la versión fijada**, al empezar y al acabar. Si no la dice de una forma que se entienda, es un fallo: la definición de `tg-agent-pty` ya no vale. La de opencode, que es *[deducida]* (P38, punto 10), no se ha comparado nunca con lo que contesta el de verdad.
- **`native_tools.rs` admite ahora una `@` al principio de un tramo de la dirección**, que es como empieza el ámbito de un paquete de npm. El host se compara antes, entero, así que no abre otro sitio al que pedir.

### 5. Lo que hacen por su cuenta

| | No actualizarse | No mandar datos de uso |
|---|---|---|
| Claude Code | `DISABLE_AUTOUPDATER` | `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC` *[las dos en su documentación, https://code.claude.com/docs/en/env-vars.md]* |
| Codex | `check_for_update_on_startup=false` | `analytics.enabled=false` *[las dos en su documentación, https://developers.openai.com/codex/config-reference]* |
| opencode | `OPENCODE_DISABLE_AUTOUPDATE`, que está en su código (`packages/cli/src/services/updater.ts`); su documentación lo dice con `update` en su configuración | No dice nada en las páginas que se han mirado. Según su código solo los manda si se le da una dirección en `OTEL_EXPORTER_OTLP_ENDPOINT`, y no se le da |

Los datos de uso solo se apagan en este modo. En los otros el agente es el del usuario, y eso es cosa suya.

### 6. En qué sistemas

Windows, Linux y macOS, cada uno en su job y sin parar a los demás: macOS solo cuesta tres resúmenes más. Se lanza a mano, como los otros trabajos nocturnos (nota 0001, «Decisiones (2026-12-26)»), con `-f trabajo=agentes`. La estimación, de 10 a 20 minutos en cada uno, casi todo compilar y bajar; el tope es de 30 para lanzarlos y de 60 para el trabajo. Si los tres agotaran todos sus plazos serían unos 40 *[deducido: por agente, 10 minutos para bajarlo, 2 para su pantalla, y lo que tarda en decir su versión dos veces y en cerrarse]*, así que con una red muy lenta el paso se corta antes de probar el último, y el resumen lo dice.

### 7. Qué se midió y qué no

- **Con `fake-agent` haciendo de los tres**, en Windows: los cinco diálogos que valen, la principal de opencode, la misma en los otros dos, que es un fallo, las novedades de opencode, lo que no se reconoce, una clave de API, uno que se muere, uno que cambia de versión a mitad, y que no le llega ninguna de las variables que se le ponen de más. En `xtask`, con paquetes hechos en el momento con el `tar` del sistema y un `agent-smoke` de mentira. **Ningún test usa la red.**
- **Con 35 cambios a propósito** en una copia, de uno en uno, los tests notaron 34: 14 en `agent-smoke`, 13 en `xtask` y 7 en el workflow. El otro, salir con Ctrl+C también de un diálogo, no llega a pulsar nada: ya lo impide la función que sale, que mira la pantalla antes de cada tecla. Otros 11, sobre lo que se corrigió al revisarlo, se notaron todos.
- **Clippy** pasa para `x86_64-unknown-linux-gnu` y `aarch64-apple-darwin` con la receta de la nota 0003 (paquete P15), sin bajar nada. Allí no se ha ejecutado nada.
- **Sin comprobar**: todo lo de los programas de verdad, y el workflow, que GitHub no ha leído todavía. Sobre todo, que las frases de Claude Code sean las mismas, que opencode llegue a su pantalla sin red de más y salga en los tres segundos que le da su definición, y que los paquetes lleven un solo archivo con el nombre del programa.
- **Falta para darlo por hecho**: dos noches seguidas en verde.

**Para revertir**, quitar el trabajo `agentes` del workflow, `first_screens.rs` y el modo `--first-screen` (`first.rs` y `home.rs`).

## Decisiones (2026-12-28), las primeras vueltas con los agentes de verdad

El trabajo `agentes` de `nightly.yml`, lanzado dos veces a mano en cuanto estuvo en `main` *[ejecuciones 52312623515 y 52313208818, commit `bd7049b`]*. Las dos en verde en los tres sistemas. Sin ninguna cuenta: no dice nada de cómo van con la sesión iniciada.

Primera vuelta, *[medido en los runners]*:

| Agente | Pantalla a la que llega | Windows | Linux | macOS |
|---|---|---|---|---|
| Claude Code 2.1.358 | La primera configuración | 434 ms | 163 ms | 328 ms |
| Codex 0.180.0 | El inicio de sesión | 408 ms | 117 ms | 314 ms |
| opencode 2.6.7 | La principal | 1.110 ms | 529 ms | 676 ms |

- **Los paquetes llevan lo que se esperaba**, contestan a `--version` como dice su definición, y las frases con las que se reconocen las pantallas de Claude Code, que eran de la 2.1.346, valen para la 2.1.358.
- **opencode cuenta en qué está con OSC 7501**: al llegar a su pantalla dice que está en reposo, y al salir lo borra. En la barra se vería inactiva y después terminada. Es el primer estado que se le ve a un agente de verdad. Sale con un solo Ctrl+C, en 292, 108 y 167 ms.
- **Claude Code y Codex no cuentan nada** antes de iniciar sesión. A ellos se les cierra el terminal sin contestarles, y no queda ningún proceso.
- **Cada sistema tarda entre uno y dos minutos y pico**, y no los 10 a 20 que se habían estimado.
- **Todavía no va solo cada noche.** El horario es del workflow entero, y con él iría también el canario de GPUI, que falla hasta que esté hecha la subida: se pone después de ella.

## Decisiones (2026-12-28), paquete P57

`fake-agent` aprende a cambiar y borrar archivos, a hacer un commit y a recibir un pegado como los agentes de verdad, y tiene tres guiones más, con los que P58 a P60 y P77 van a probar el camino entero de una revisión (`docs/plan-hito-3.md`, P57). Lo decidió un agente por delegación del usuario.

**No se ha lanzado ningún agente de verdad.** Lo que enseña cada uno al pegarle un texto largo sale de la tabla de «Lo que se sabe», en ese plan. Cómo se escribe cada orden está en `crates/core/tg-testkit/src/fake_agent/guion.md`; aquí, por qué es así.

### 1. Lo que hay

| Orden | Para qué |
|---|---|
| `paste on` y `paste off` | Pide el pegado entre corchetes, y lo deja. Con él pedido, `prompt` distingue lo pegado de lo tecleado |
| `wait-paste N` | Sigue al llegar el pegado número N, sin Intro |
| `menu N` | Tiene un menú delante, y dice qué opción le eligen |
| `change-file`, `delete-file` y `commit` | Cambia un archivo entero, lo borra, y guarda todo en un commit, del que dice el identificador |

Y tres guiones en `fake_agent::battery`: `review`, `review_blocked` y `review_menu`. Lo que le llega a un agente se lee con `fake_agent::arrivals`: lo tecleado, cada pegado entero, cada Intro y cada opción elegida, en su orden.

### 2. Lo que se decidió

- **Los guiones de antes no cambian**, porque ninguno pide los corchetes. Sin pedirlos, `prompt` hace lo mismo que hacía, byte a byte, y con un pegado de varias líneas da un paso por línea, como un agente que no los pida.
- **Cada pegado va en un solo aviso, por largo que sea.** Un aviso a medias no cuenta, así que quien lee mientras se escribe ve el pegado entero o no lo ve. La primera versión lo partía en trozos de 16 bytes, y con 64 KiB se leía a medias *[medido]*.
- **Lo que le llega no sale por la pantalla si hay dónde apuntarlo**, que es siempre que hace de un agente. Esos avisos se llevarían hacia arriba la señal de otra ronda, y la app cuenta cuántas hay antes y después de pegar.
- **La señal depende del agente del que hace**, y no de la orden: no se puede montar un Codex que enseñe la de Claude Code. Sin hacer de nadie, lo pegado se ve entero.
- **El permiso de `review_blocked` es un menú**, y no una espera cualquiera: si algo pulsara Intro ahí, quedaría apuntado que ha elegido la primera opción. Lo pide con el segundo pegado, porque un lote va en dos trozos.
- **`review_menu` abre el menú él solo, después de un turno entero.** Es el caso que la app no puede ver venir: ha trabajado, cuenta que está en reposo, no hay nada tecleado y tiene pedidos los corchetes. Lo único que lo delata es que la señal no sale. Si lo abriera el usuario, habría algo tecleado, y ya con eso no se manda.
- **Los cambios los da el test** (`edits` y `fixes`), porque es quien sabe qué archivos hay en su carpeta.
- **Un nombre de archivo puede llevar carpetas, también en `create-file`**, que antes no las admitía. Siempre desde la carpeta actual y con `/`; con `..`, absoluto, con `\` o con algo que empiece por un punto, el guion no se lee. Y al ir a tocarlo se mira adónde lleva de verdad: si es fuera, o a algo que empieza por un punto, es un error y no se toca. A `.git` se llega también por un enlace de dentro y, en Windows, por su nombre corto, `GIT~1`.
- **El commit es solo del repositorio de su carpeta.** Se le dice a git cuál es, en lugar de dejar que lo busque hacia arriba: en una carpeta sin repositorio metida en otro que lo tenga, como el de Termigod, haría ahí el commit. Sin la configuración del usuario ni la del sistema, sin los ganchos de `.git/hooks`, sin firma, y con autor y fecha fijos. Los errores de git salen en inglés (`LC_ALL=C`, y sin `LANGUAGE`), como en `tg-git`: hay tests que los buscan por su texto, y en un sistema en español fallarían *[deducido]*.
- **Al salir con el último Intro, los tres dejan de pedir los corchetes**, para que el terminal no se quede con ellos pedidos cuando ya no hay nadie. Con dos Ctrl+C no, porque `fake-agent` acaba ahí mismo.

### 3. Lo que está elegido porque no se sabe

P61 lo mira en los de verdad. Se corrige en `src/bin/fake-agent/composer.rs` y en `guion.md`.

| Qué | Qué se ha puesto |
|---|---|
| Qué cuenta la N de `[Pasted text #1 +N lines]` y de `[Pasted ~N lines]` | Las líneas del texto: sus saltos más uno |
| El número de Claude Code | Cuenta las señales que lleva desde que arrancó, y no los pegados cortos |
| Dónde sale la señal | En una línea para ella sola |
| Qué hace un menú con lo que se le pega | Nada, y no lo enseña |
| Escape y después Intro | Lo mismo que Alt+Intro, porque son los mismos bytes: no manda |

### 4. Lo que cambia al pasar por ConPTY

Con el par empaquetado, en Windows *[medido, escribiendo en el pseudoterminal sin pasar por el núcleo]*:

- **Un pegado llega igual, byte a byte, y de una vez**: 16, 64 y 256 KiB; los tres saltos de línea, `\n`, `\r` y `\r\n`, sin cambiarlos; y cada carácter hasta el U+00FF y diez más de fuera, emojis incluidos, menos uno.
- **El byte 0x00 no llega**, como ya se sabía de lo tecleado.
- **Tres secuencias que vayan dentro del pegado se las queda la consola**: las dos del foco, `ESC[I` y `ESC[O`, desaparecen, y una tecla de win32-input-mode llega como el carácter que escribe. Las demás que se han probado pasan igual: colores, título, flechas y respuestas a consultas. **A Termigod no le afecta**: el núcleo cambia cada Escape por un espacio (nota 0012, punto 26).

A través del terminal de la app se compara un lote de 16 KiB, con tabuladores, comillas, chino y emojis hechos de varios caracteres.

### 5. Lo que tienen que saber los demás

- **P55, P59 y P61: la señal puede quedar partida entre dos filas.** La frase del principio de un lote mide 95 caracteres. Si el agente pone la señal justo detrás, en un terminal de 100 columnas se corta, y entonces no se ve y no se pulsa Intro nunca *[deducido]*. Aquí va en su línea, así que ningún test con `fake-agent` lo va a enseñar: hay que mirarlo con los de verdad y con varios anchos.
- **P59**: entre que `review` se pone a trabajar y termina no espera a nadie, y el estado que queda es el mismo de antes. Hay que mirar cada informe que llega, y no solo en qué está la sesión.
- **P59**: a opencode, volver a pegarle lo mismo se lo despliega, y no sale otra señal.
- **P58 a P60**: `commit` necesita `git` en el `PATH` del agente, que con `Cast::env` no lo lleva. Se pone detrás de `Cast::programs`, como en P42.

### 6. Medido, y sin comprobar

- **Medido**, en Windows: `cargo test -p tg-testkit --all-features`, 364 tests, 29 de ellos nuevos. Los tres guiones pasan por un terminal entero, con `StatusTracker` detrás, y también por una tubería, donde se ve cada estado. Ninguno de los nuevos pasa de unos dos segundos. El de la tubería lanza 51 veces un programa y tardaba unos cinco; lo que costaba era estrenar 33 copias de `fake-agent`, y con un reparto por agente y los tres a la vez tarda entre uno y dos.
- **Con 28 cambios a propósito** en una copia, de uno en uno, los tests notaron 26 a la primera. Los otros dos llevaron a mejorarlos: que un menú enseñe lo que se le pega, porque la marca del menú tapaba el principio de la señal y el test buscaba ese principio; y que un `\r` cuente como salto de línea. Repetidos después, se notan.
- **La revisión hizo otros 31**, y cuatro que importan no los notaba ningún test: que `review_menu` deje de contar que está en reposo, que el pegado se pida después de estarlo, y quitarle a git `core.fsmonitor=false` o `GIT_TERMINAL_PROMPT=0`. Ahora se notan. De 20 más, hechos al corregirlo, solo uno no se nota en Windows: que al borrar un enlace se mire adónde lleva. Ese lo mira el test de Linux y macOS.
- **Clippy** pasa para `x86_64-unknown-linux-gnu` y `aarch64-apple-darwin` con la receta de la nota 0003 (paquete P15), con las features y sin ellas, sin bajar nada.
- **Lo que se mira a medias**: que `commit` no lea la configuración ni los atributos del sistema, que no deje en marcha el mantenimiento de git, que no pida contraseñas, que admita rutas largas y que los errores salgan en inglés. Un test pone otro `fake-agent` en el sitio de git y ve que le llega cada ajuste, pero no lo que git hace con él. Y en un disco que no dé nombres cortos, el de `GIT~1` pasa sin probar nada; el mismo camino se prueba ahí por un enlace.
- **Sin comprobar**: nada se ha ejecutado en Linux ni en macOS. Ahí hay un test que en Windows no está, el de un enlace a un archivo de fuera. Y ningún otro crate usa todavía los tres guiones.

## Decisiones (2026-12-28), paquete P56

Cómo recibe cada agente los comentarios de una revisión, que se escriben en su terminal: si se le pueden pegar, si después se pulsa Intro, y qué hay que ver en su cuadro antes de pulsarlo. Lo decidió un agente por delegación del usuario. El trait no cambia: son dos campos más en sus datos, como dice el punto 1 de P34.

**No se ha lanzado ningún agente**, y las señales no se han vuelto a leer: son las de `docs/plan-hito-3.md`, «Lo que se sabe», que dice de dónde sale cada una. Todavía no usa esto nadie: lo harán P59 y P60.

### 1. Una elección con tres opciones, y una señal

| Dónde | Qué dice | Cómo salen los tres |
|---|---|---|
| `AgentCaps::review_comments`, un `CommentMode` | `Send`: se pegan y se pulsa Intro. `Paste`: se pegan, y el Intro lo pulsa el usuario. `Off`: no se escribe nada | `Paste`, hasta que P61 lo pruebe con los de verdad |
| `AgentDescriptor::paste_sign`, un `PasteSign` que puede faltar | Lo que enseña el agente en su cuadro en lugar de un texto largo recién pegado | `[Pasted text`, `[Pasted Content` y `[Pasted ~` |

- **Tres opciones con nombre, y no «se pega» y «se pulsa Intro» por separado**: así no se puede escribir que se pulse Intro sin haber pegado, que mandaría lo que hubiera en su cuadro.
- **La señal va en el descriptor**, porque es un texto y `AgentCaps` se copia.
- **Una señal son de 5 a 40 caracteres ASCII de los que se ven, sin espacios a los lados.** Vacía está en todas las pantallas, y una muy corta puede salir en el propio texto que se pega: se pulsaría Intro sin que el agente lo tuviera. Una más larga puede no caber en una fila de un panel estrecho, y fuera del ASCII hay caracteres que no se ven. Las de los tres tienen 9, 12 y 15. Si llega un agente cuya señal no lleve ni un trozo así, se amplía entonces.

### 2. Cómo se escribe en una definición

```toml
[review_comments]
deliver = "paste"
sign = "[Pasted Content"
sign_over_chars = 1000
```

- **Las palabras son las mismas que las del ajuste del usuario** (nota 0008, paquete P56), y cada archivo dice qué hace cada una: para entender uno no hace falta mirar el código ni otro archivo.
- **Se rechaza al leerla** si falta la sección o `deliver`, si `deliver` es `"send"` y no hay `sign`, si la señal no vale, aunque no se pida el Intro, y si `sign_over_chars` va sin señal.
- **`sign_over_chars` es de más: el plan no lo pedía como dato.** Codex enseña su señal solo con más de 1.000 caracteres, y uno más corto lo enseña entero. Sin ese número en su definición, quien pega tendría que preguntar si el agente es Codex. `PasteSign::shown_for` recibe el texto pegado y da la señal que hay que buscar, o `None` si hay que buscar el final del propio texto. Si Codex cambia ese número, se busca lo que no sale, y no se pulsa Intro. **El número no tiene tope**: con uno al que no llegue ningún lote se busca siempre el final del texto, y es quien escribe la definición quien tiene que acertar.
- **Claude Code y opencode no lo llevan**: enseñan la suya también por las líneas, y los comentarios pasan siempre de tres.

### 3. Qué se hace al final

Lo dice `CommentDelivery::of`, con el agente y lo que haya puesto el usuario. **Es lo único que hay que preguntar**: `AgentCaps::review_comments` solo es lo que se propone.

| Lo que vale: el ajuste o, si no hay, la definición | Con señal | Sin señal |
|---|---|---|
| `Send` | `Send`, con la señal que hay que ver | `Paste { sign_missing: true }` |
| `Paste` | `Paste { sign_missing: false }` | Lo mismo |
| `Off` | `Off` | `Off` |

- **El usuario manda más que la definición**, en las dos direcciones: puede pedir el Intro donde solo se pega, pegar donde no se escribe nada, y al revés.
- **Lo que no puede es que se pulse Intro sin señal.** Ni él ni un adaptador que lo pida sin darla. Se pega, que es lo más cerca de lo que ha pedido, y `sign_missing` dice que hay que contárselo. La frase que se propone: «Se quedan pegados y el Intro lo pulsas tú: Termigod no sabe cómo ver que este agente los ha recibido».
- **Hoy no pasa con ninguno**: los tres dan señal, y un test de `tg-settings` falla si llega uno sin ella. Entonces habrá que avisar además al leer los ajustes, con su línea.

### 4. Lo que queda para otros

- **P59**: preguntar a `CommentDelivery::of` cada vez que se manden, con los ajustes de ese momento. Con `Send`, darle a `paste_framed` (P55) lo que diga `shown_for` del trozo de los comentarios, que se pega aparte de la primera frase; con `None`, el final del texto. Que haya señal no basta para pulsar: hay que ver que sale más veces que antes, y todo lo demás de «Los pasos».
- **P59 o P60, quien junte los dos crates**: pasar de `tg_settings::ReviewComments` a `CommentMode` con un `match`, que no compila si dejan de coincidir.
- **P61**: ver si cada señal es la que está escrita, y poner `deliver = "send"` en los que lo aguanten. El test `a_los_tres_se_les_pega_y_el_intro_lo_pulsa_el_usuario` cambia con ello, y también lo que dice `ejemplo.toml` de `tg-settings` que pasa sin el ajuste: lo recuerda otro test, el de allí.
- **P65**: decir antes de mandar si se van a mandar o solo a pegar, y lo de `sign_missing`.

### 5. Qué se midió y qué no

- **Medido**, en Windows: los tests de `tg-agent`, 43, y los de `tg-agent-pty`, 34; de ellos son nuevos seis, y cuatro se escribieron antes que el código. Los que miran las definiciones no lanzan nada.
- **Con 28 cambios a propósito** en una copia, de uno en uno, contando los de `tg-settings`, los tests notaron 27. El otro, no decir nada de una señal mal escrita si no se pide el Intro, llevó a un caso más, y ya se nota. Con otros 11, sobre qué señal vale y lo que dice `ejemplo.toml`, puestos al revisarlo, los notaron todos.
- **Clippy** pasa para `x86_64-unknown-linux-gnu` y `aarch64-apple-darwin` con la receta de la nota 0003 (paquete P15), sin bajar nada, en los tres crates y en `tg-sessions` y `tg-core`. Allí no se ha ejecutado nada.
- **Sin comprobar**: las tres señales con un agente de verdad. Si una no es así, el único efecto es que no se pulsa Intro.
