# 0005 — S5: el puente IDE de Claude Code

- **Fecha:** 2026-12-01
- **Estado:** decidida el 2026-12-17, por delegación del usuario: extra, no cimiento; `tg-ide-mcp` nace en el hito 3 con `rmcp` y con el `EditorContext` ampliado, y el plan B se prueba con otro agente al empezar ese hito; ver "Decisiones (2026-12-17)", al final. Hasta entonces era una propuesta, pendiente de revisar junto con las otras decisiones del hito 0, y lo que sigue cuenta cómo se llegó. Verificada el 2026-12-01; ver "Verificación" al final. Revisada el 2026-12-18 en la revisión del hito 0, por delegación del usuario: aceptada sin cambios en lo decidido; se corrigió el punto 1 de "Decisiones (2026-12-18)", que contaba mal los tiempos del aviso y no decía que la matriz usó el par 1.24; ver "Decisiones (2026-12-18)", punto 5.
- **Prototipo:** S5 de `docs/plan.md` ("Puente IDE de Claude Code"). Código en `spikes/s5-ide-bridge/`.

## Resultado frente al criterio

El plan pide: "Claude Code en nuestro PTY informa de IDE conectado y `openDiff` hace ida y vuelta en Windows".

| Parte del criterio | Resultado |
|---|---|
| Claude Code, dentro de nuestro pseudoterminal, informa de IDE conectado | **Pasa**, en 2.1.278 y en 2.1.333. Conecta con el puente entre 0,5 y 1,1 s después de arrancar (0,5–0,7 s en la matriz, hasta 1,1 s en el ciclo de `openDiff`), manda el aviso `ide_connected`, enseña la selección que le anuncia el puente, lista "Termigod S5" como IDE conectado en `/ide` y acompaña cada mensaje de "Selected 1 lines from nota.txt in Termigod S5". |
| `openDiff`, ida y vuelta, aceptando | **Pasa**, en 2.1.333. Claude Code pide el diff, espera sin tocar el archivo, recibe `FILE_SAVED` y entonces escribe. Dos ejecuciones: una con el servidor a mano y otra con `rmcp`. |
| `openDiff`, ida y vuelta, rechazando | **Pasa**, en 2.1.333. Recibe `DIFF_REJECTED`, enseña "Rejected update to nota.txt" y el archivo queda igual. Una ejecución. |

Con tres matices que no invalidan el criterio pero lo acotan:

- Quien acepta y rechaza es el arnés, a los 2,6 s de recibir la petición. No hay editor ni persona detrás.
- En "auto mode" **no hay `openDiff`**: la edición se aplica sin preguntar. El criterio se cumple forzando `--permission-mode default`.
- Según la documentación oficial, otros dos ajustes pueden cambiar el resultado y no se midieron: `diffTool` decide si los diffs se enseñan en el IDE o en el terminal, y con `CLAUDE_CONFIG_DIR` el lock va a `$CLAUDE_CONFIG_DIR/ide/`.

Entorno: Windows 11 10.0.26100; par ConPTY 1.24.2610.1001 del prototipo S4; `rmcp` 3.12.0; `tungstenite` 0.30.0; Rust 1.98.0. Claude Code **2.1.278** en la primera matriz de conexión y **2.1.333** en la segunda y en todo el ciclo de `openDiff`: el CLI se actualizó solo entre medias. Modelo Haiku 5.5 (`--model haiku`), con la sesión iniciada.

## Decisión propuesta

**Extra, no cimiento** (decidido el 2026-12-17; ver "Decisiones (2026-12-17)", al final). `tg-ide-mcp` se construye en el hito 3 como estaba previsto, pero el puente con Claude Code es un adaptador que se puede apagar y del que no depende ningún otro crate.

En concreto:

1. **El cimiento es el trait `EditorContext` y un servidor MCP hecho con `rmcp`.** Ese servidor se ofrece de dos formas: con el protocolo IDE de Claude Code (WebSocket más archivo lock) y como servidor MCP normal para cualquier otro agente. Esto último no se ha ejercitado: el servidor normal solo se probó con Claude Code y por WebSocket. Por eso, al decidir, quedó como candidato a cimiento hasta probarlo con otro agente al empezar el hito 3; ver "Decisiones (2026-12-17)", puntos 1 y 4.
2. **El panel de revisión parte de los diffs del worktree, no de `openDiff`.** `openDiff` es una fuente más de propuestas, disponible solo con Claude Code y solo cuando Claude Code pide permiso antes de editar.
3. **Un ajuste apaga el puente.** Sin puente, Claude Code funciona igual dentro del terminal: es lo que pasa en todos los casos de la matriz en los que no conecta.

Por qué extra:

- **Los diffs que bloquean no existen en "auto mode".** Medido: en ese modo la edición se aplica y el puente no recibe ningún `openDiff`. Un panel de revisión que dependiera de ellos estaría vacío para quien lo use. La decisión no depende de este punto: los dos siguientes bastan.
- **El protocolo no es un contrato.** La documentación oficial solo lo describe de pasada en la página del plugin de JetBrains y llama al resto de herramientas del servidor RPC interno del CLI. La variable que mejor nos sirve para anunciarnos, `CLAUDE_CODE_SSE_PORT`, no aparece en la documentación oficial leída.
- **Cambia sin que nadie lo decida.** El CLI pasó de 2.1.278 a 2.1.333 durante el prototipo, sin que se le pidiera. Esta vez no se rompió nada; la próxima no lo sabremos hasta que pase.
- **Sirve a un solo agente.** Que Codex y opencode no lo hablan es lo que se desprende de la investigación; no se probó con ninguno de los dos.
- **Cuesta poco mantenerlo aislado.** Con `rmcp`, el adaptador de WebSocket son unas 60 líneas (unas 115 contando el registro del tráfico), más la comprobación del token al abrir la conexión (unas 50 con su registro), y el archivo lock otras 100 (124 en el prototipo).

Lo que el puente da cuando está, y por eso merece la pena tenerlo como extra: Claude Code ve la selección del editor, acepta menciones a archivos, pide los diagnósticos del editor después de cada edición y, si pregunta antes de editar, deja aceptar o rechazar desde nuestra interfaz, incluso retocando el contenido.

Qué cambiaría la decisión: que Anthropic documente el protocolo como interfaz pública para editores de terceros, o que otros agentes lo adopten.

## Cómo descubre Claude Code el IDE

Medido con `pwsh .\matriz.ps1`, dos veces: con 2.1.278 y con 2.1.333. Los 19 casos dan lo mismo en las dos versiones. En cada caso se lanza `claude` desde la raíz del repositorio, se espera a su pantalla principal y se mira si llega una conexión al puente en 6 s.

La matriz se lanzó con `--setting-sources project,local`, es decir, sin los ajustes de usuario; el ciclo de `openDiff`, en cambio, con los ajustes del usuario. Según la documentación, `autoConnectIde` es un ajuste global, por debajo de `CLAUDE_CODE_AUTO_CONNECT_IDE`. Se deduce que `--setting-sources` no lo aísla, así que el resultado "solo el lock: no conecta" puede depender de ese ajuste.

| Qué se le da a `claude` | ¿Conecta? |
|---|---|
| lock + `CLAUDE_CODE_SSE_PORT` + `ENABLE_IDE_INTEGRATION=true` | Sí |
| lock + `CLAUDE_CODE_SSE_PORT` | Sí |
| lock + `ENABLE_IDE_INTEGRATION=true` | No |
| lock + `CLAUDE_CODE_AUTO_CONNECT_IDE=true` | Sí |
| lock + `claude --ide` | Sí |
| solo el lock | No. Pero `/ide` lo lista como "Termigod S5" para elegirlo a mano. |
| las dos variables, sin lock | No |

Hace falta, entonces, el archivo `%USERPROFILE%\.claude\ide\<puerto>.lock` y una de tres señales. Según la documentación, si existe `CLAUDE_CONFIG_DIR` el lock va a `$CLAUDE_CONFIG_DIR/ide/`; no se midió, y `tg-ide-mcp` tendría que respetarlo. `ENABLE_IDE_INTEGRATION`, que la investigación daba por necesaria, no hace nada por sí sola.

Contenido del lock que funcionó:

```json
{"pid": 4056, "workspaceFolders": ["C:\\ruta\\a\\la\\carpeta"], "ideName": "Termigod S5", "transport": "ws", "runningInWindows": true, "authToken": "<32 caracteres hexadecimales>"}
```

Qué comprueba Claude Code de ese archivo, medido estropeando un campo cada vez:

| Campo estropeado | Con `CLAUDE_CODE_SSE_PORT` | Con `--ide` |
|---|---|---|
| `pid` de un proceso vivo que no es antepasado de `claude` | Conecta | Conecta |
| `pid` de un proceso que ya terminó | No conecta, y **el lock desaparece del disco** | Igual |
| `workspaceFolders` con otra carpeta | Conecta | No conecta |
| `authToken` distinto del que espera el servidor | Un intento, el puente contesta 401, no reintenta en 9 s y la pantalla no avisa de nada | No medido |

Del lock que desaparece: se midió que el archivo ya no estaba al terminar, las cuatro veces y solo en esos casos. Que lo borra Claude Code es una deducción.

No se probó si `runningInWindows` hace falta.

Antes de la pantalla principal no parece haber conexión; solo queda un registro que lo respalde. Lanzado en una carpeta donde `claude` abre primero un diálogo (aquí, "Allow external CLAUDE.md file imports?"), el puente no recibe nada mientras el diálogo está en pantalla. En el ensayo previo al ciclo de `openDiff`, el diálogo apareció a los 3,2 s y la conexión llegó 0,4 s después de contestarlo. Dos ejecuciones anteriores, con el diálogo sin contestar durante 15 s, no recibieron ninguna conexión; sus registros no se conservan porque eran de un binario anterior, y el caso ya no se puede repetir en este repositorio (ver "Lo que deja cambiado usar el prototipo").

Consecuencias para `tg-ide-mcp`, deducidas de las tablas:

- El terminal pone `CLAUDE_CODE_SSE_PORT=<puerto>` en el entorno de cada pseudoterminal. Es la única señal que elige el servidor por su puerto y no mira la carpeta. Es también la que no está documentada.
- Si deja de funcionar, la alternativa documentada es `CLAUDE_CODE_AUTO_CONNECT_IDE=true`. No se midió si mira `workspaceFolders`; `--ide` sí lo hace, así que lo prudente es que el lock liste todos los worktrees abiertos. La ayuda de `--ide` dice que solo conecta si hay exactamente un IDE válido: con VS Code abierto en la misma carpeta habría dos. No medido.
- El `pid` del lock tiene que ser de un proceso vivo, y no hace falta que sea antepasado de `claude`. El demonio del hito 4 puede ser el dueño del lock.
- El lock hay que borrarlo al salir. Si Termigod muere sin hacerlo, Claude Code lo limpia la próxima vez que lo ve.

## Qué llama Claude Code al conectar, y en qué orden

Medido. Es igual en los veinte casos de las dos matrices que conectan como IDE.

1. Petición HTTP de upgrade a WebSocket contra `/`, entre 570 y 640 ms después de lanzar `claude` en 2.1.278 y entre 510 y 530 ms en 2.1.333. Cabeceras propias: `sec-websocket-protocol: mcp`, `user-agent: claude-code/2.1.278 (cli)`, `sec-websocket-extensions: permessage-deflate; client_max_window_bits` y `x-claude-code-ide-authorization` con el token del lock.
2. `initialize`, con `protocolVersion: "2025-11-25"`, `capabilities: {roots: {listChanged: true}, elicitation: {}}` y `clientInfo` (`name: "claude-code"`, `version`). En 2.1.333 las capacidades llevan además `extensions: {"io.modelcontextprotocol/tasks": {}}`.
3. `notifications/initialized`.
4. `ide_connected`, con `{"pid": <pid de claude>}`.
5. `tools/list`.

Después, nada mientras `claude` espera en su pantalla principal (de 6 a 12 s por caso): ninguna llamada a herramientas, ningún ping. Al salir cierra el WebSocket, con código 1000 en 2.1.278 y sin código en 2.1.333.

El puente contestó a `initialize` con la misma versión que pedía el cliente y anunció solo la capacidad `tools`. No aceptó la compresión `permessage-deflate` y Claude Code siguió sin ella.

Qué enseña Claude Code:

- Tras recibir del puente un aviso `selection_changed`, el cuadro de texto muestra `[⧉ 1 line selected]`. Al enviar un mensaje, debajo aparece `⧉ Selected 1 lines from nota.txt in Termigod S5`.
- `/ide` muestra "Termigod S5" marcado como conectado. El texto del diálogo cambia entre versiones ("Select IDE" en 2.1.278, "Connect to an IDE" en 2.1.333).
- Tras un aviso `at_mentioned`, el cuadro de texto queda con `@spikes\s5-ide-bridge\trabajo\nota.txt#L1-2` escrito y sin enviar. La ruta sale relativa a la carpeta de `claude` y las líneas, que el aviso lleva contando desde 0, salen contando desde 1.

## El ciclo de `openDiff`

Medido en 2.1.333, en modo de permisos `default`. El mensaje enviado a `claude` fue siempre el mismo: "Usa la herramienta Edit para cambiar la palabra hola por adios en nota.txt. No hagas nada mas y no expliques nada."

Paso a paso, con los tiempos del caso en que el puente acepta:

1. **Al enviar el mensaje**, a los 94 ms de pulsar Enter, Claude Code llama a `closeAllDiffTabs`. Lo hace en las ocho ejecuciones, haya o no diffs abiertos, entre 94 y 109 ms después del Enter según sus `resumen.md` (corregido el 2026-12-17: decía «a los 70 ms»).
2. **El modelo lee el archivo y pide editarlo.** Unos 4 s después del envío llega `tools/call openDiff` con cuatro argumentos: `old_file_path` y `new_file_path` (la misma ruta absoluta), `new_file_contents` (el archivo entero como quedaría) y `tab_name`, que es `✻ [Claude Code] nota.txt (f5c2eb) ⧉`. El sufijo entre paréntesis cambia en cada petición.
3. **A la vez, el terminal pregunta lo mismo.** En pantalla: "Opened changes in Termigod S5 ⧉", "Do you want to make this edit to nota.txt?" y tres opciones: "Yes", "Yes, and switch to accept edits (…) for this session" y "No".
4. **Espera.** Durante los 2,6 s que el puente tardó en contestar no cruzó nada más por el WebSocket y `nota.txt` no cambió en disco.
5. **La respuesta decide.** Gana quien conteste primero, el puente o el terminal.

Qué pasa según quién conteste y qué:

| Caso | Respuesta del puente al `openDiff` | Qué llama Claude Code después | `nota.txt` |
|---|---|---|---|
| El puente acepta | `FILE_SAVED` y el contenido | `close_tab` dos veces, `getDiagnostics` dos veces | Cambiado |
| El puente rechaza | `DIFF_REJECTED` y el `tab_name` | `close_tab` dos veces. Pantalla: "Rejected update to nota.txt". El turno acaba ahí | Igual |
| Se acepta en el terminal (Enter) | Ninguna: la petición se queda sin contestar | `close_tab` una vez, `getDiagnostics` dos veces | Cambiado |
| Se rechaza en el terminal (Esc) | Ninguna | `close_tab` dos veces | Igual |
| El puente acepta con otro contenido | `FILE_SAVED` y un contenido distinto del propuesto | `close_tab` dos veces, `getDiagnostics` dos veces | **El del puente** |
| El puente muere con el diff abierto | — | Ver la sección siguiente | Igual |
| "auto mode" | No hay `openDiff` | `getDiagnostics` dos veces, tras aplicar la edición | Cambiado |

Lo que se saca de la tabla:

- **La forma de las respuestas es la de claudecode.nvim**: dos bloques de texto, `FILE_SAVED` más el contenido final, o `DIFF_REJECTED` más el nombre de la pestaña.
- **El contenido que devuelve el IDE manda.** Con un contenido retocado, Claude Code escribió en disco el del puente ("adios mundo retocado") y el modelo dijo que el usuario había cambiado su propuesta antes de aceptarla.
- **Si se contesta en el terminal, Claude Code no cancela el `openDiff`.** No manda `notifications/cancelled` ni espera la respuesta: solo manda `close_tab` con el nombre del diff. El servidor tiene que dar por cerrado el diff al recibir ese `close_tab`.
- **`close_tab` llega repetido**, casi siempre dos veces seguidas. Tiene que poder repetirse sin efecto.
- **Tras cada edición aplicada, Claude Code pide diagnósticos por su cuenta**, también en "auto mode": primero los del archivo editado y, entre 40 y 70 ms después, los de todos. El URI del primero llega como `file://C:\ruta\nota.txt`, con barras invertidas. Qué hace el modelo con ellos no se midió.

Cada caso se ejecutó una vez, salvo aceptar, que se ejecutó dos (una de ellas con otro contenido).

Mensajes enviados a `claude`: **8**. El primero, con 2.1.278, fue un ensayo; los otros 7 son los casos de la tabla.

## Qué pasa si el servidor muere a mitad

Medido una vez, en 2.1.333. El puente cortó la conexión sin trama de cierre y dejó de escuchar, con un `openDiff` esperando.

| Momento | Qué pasa |
|---|---|
| 23,8 s | El puente muere. |
| 23,8–31,9 s | En el terminal sigue el permiso de edición, todavía con el texto "Opened changes in Termigod S5". No aparece ningún aviso de desconexión. `nota.txt` igual. |
| 31,9 s | El puente vuelve a escuchar en el mismo puerto, con el mismo lock y el mismo token. |
| 40,5 s | **Claude Code reconecta solo**: upgrade, `initialize`, `notifications/initialized`, `ide_connected`, `tools/list`. Son 16,7 s después del corte y 8,6 s después de que el puente volviera. |
| 41,4 s | El arnés mata a `claude`. En ese segundo no volvió a pedir el `openDiff`. |

Con reservas: el arnés había pulsado Ctrl+C dos veces a los 33,4 s para salir, antes de la reconexión, y no se puede descartar que influyera. Con el permiso de edición en pantalla, `claude` no salió en 8 s.

Deducido: Termigod puede reiniciar su servidor sin reiniciar las sesiones de agente, y un diff que se quede huérfano no bloquea al usuario, que sigue pudiendo contestar en el terminal. Lo segundo no se probó: el arnés no contestó al permiso con el puente muerto. La reconexión solo se observó con el servidor hecho a mano: la variante con `rmcp`, que es la elegida, no sabe revivir en el prototipo porque el arnés no lo implementa, y no se probó; ver "Decisiones (2026-12-17)", punto 3.

Del lado contrario, medido en todas las ejecuciones: si es Claude Code el que sale, el puente recibe el cierre y no queda nada colgado.

## `rmcp`

Versión 3.12.0, del 2026-11-26, licencia Apache-2.0, Rust mínimo 1.88.

- **No trae transporte WebSocket.** En su `Cargo.toml` la feature `transport-ws` está comentada y `src/transport/ws.rs` es una línea de comentario. Leído en las fuentes descargadas por cargo.
- **Sí acepta un transporte a medida** con una pareja `(Sink, Stream)` de mensajes JSON-RPC. El WebSocket de `tokio-tungstenite` partido en dos encaja con unas 60 líneas de adaptador, unas 115 contando el registro del tráfico (`src/bridge_rmcp.rs`). A eso se suma la comprobación del token al abrir la conexión, que el prototipo comparte con el servidor a mano (`revisa_saludo`, en `src/bridge.rs`, unas 50 líneas con su registro).
- **Funciona contra Claude Code**, medido en las dos versiones para la conexión y en 2.1.333 para el ciclo entero:
  - Negocia la versión `2025-11-25`.
  - Entrega `ide_connected` al servidor como notificación a medida (`on_custom_notification`), y el `selection_changed` que el servidor manda como `CustomNotification` llega a Claude Code.
  - Atiende el `openDiff` que bloquea: la llamada estuvo 2,6 s esperando dentro de `call_tool` y mientras tanto no se cayó nada.
  - Leyó todos los mensajes de Claude Code, incluidos `_meta.progressToken` y la capacidad `extensions`: cero mensajes descartados.
- Añade `"isError": false` al resultado de `openDiff`, el único que el prototipo construye con el tipo de `rmcp`. Claude Code lo acepta.

Coste: el árbol del prototipo más o menos se duplica al activar `rmcp`, `tokio`, `tokio-tungstenite` y `futures`. Su `Cargo.lock` tiene 95 paquetes, de todas las plataformas; sin esas cuatro dependencias, el cierre sobre ese mismo lock es de 45 paquetes más el propio prototipo, contados con un script (corregido el 2026-12-17: decía que el árbol pasaba de 42 a 95 crates). El núcleo ya corre sobre tokio.

Decidido el 2026-12-17 (ver "Decisiones (2026-12-17)", punto 3): `tg-ide-mcp` usa `rmcp` y es también el crate dueño de `tokio-tungstenite` y de `tungstenite`. El JSON-RPC a mano del prototipo (`src/bridge.rs`, unas 700 líneas con las herramientas) sirvió para ver cada trama, no para quedarse.

## Plan B: las mismas herramientas como servidor MCP normal

El plan lo prevé para cuando "una versión de Claude Code deja de conectar".

Medido en las dos versiones: el mismo servidor, sin lock y sin variables, pasado a `claude` con `--mcp-config` y `{"type": "ws", "url": "ws://127.0.0.1:<puerto>", "headers": {...}}`:

- Conecta. `/mcp` enseña el servidor `termigod` conectado, con 11 herramientas.
- La secuencia es `initialize`, `notifications/initialized`, `tools/list`. No hay `ide_connected`.
- **La selección se pierde.** El puente mandó el mismo `selection_changed` y el cuadro de texto no enseñó nada.

Deducido, sin medir:

- **Los diffs que bloquean se pierden.** En el protocolo IDE es Claude Code, y no el modelo, quien llama a `openDiff` al pedir permiso para editar. Como servidor normal, `openDiff` sería una herramienta más que el modelo puede usar o no, y su resultado no decide si la edición se hace.
- Los diagnósticos tras cada edición se pierden por lo mismo: los pide Claude Code, no el modelo.
- Las menciones (`at_mentioned`) se pierden como la selección.
- Queda lo que el modelo quiera pedir: diagnósticos, editores abiertos, selección actual, abrir un archivo.
- El usuario tendría que registrar el servidor. En el protocolo IDE basta con una variable de entorno que pone el terminal; para un servidor MCP normal hay que pasar `--mcp-config`, y `claude` lo teclea el usuario.

No se comprobó en la documentación oficial que `"type": "ws"` esté admitido en `--mcp-config`; solo que funciona. El plan B con garantías sería HTTP, que `rmcp` trae como feature opcional (`transport-streamable-http-server`), no entre las de por defecto; no se probó (corregido el 2026-12-17: decía «de serie»). Se prueba al empezar el hito 3; ver "Decisiones (2026-12-17)", punto 4.

## Cambios que pediría a `EditorContext`

El trait del plan:

```rust
trait EditorContext: Send + Sync {
    async fn open_editors(&self) -> Vec<EditorInfo>;
    async fn current_selection(&self) -> Option<Selection>;
    async fn diagnostics(&self, uri: Option<Uri>) -> Vec<Diagnostic>;
    async fn open_file(&self, req: OpenFile) -> Result<()>;
    async fn open_diff(&self, req: DiffRequest) -> DiffOutcome;
}
```

Lo que Claude Code usó de verdad fueron cuatro herramientas (`openDiff`, `close_tab`, `closeAllDiffTabs`, `getDiagnostics`) y dos avisos (`selection_changed`, `at_mentioned`). De las cinco funciones del trait, solo dos se ejercitaron. Cambios, por orden de seguridad:

1. **`open_diff` devuelve el contenido final.** `DiffOutcome` distingue aceptado con contenido, rechazado y cerrado por el agente. Medido: el contenido aceptado es el que se escribe.
2. **Hacen falta `close_diff(id)` y `close_all_diffs()`.** Medido: es la única señal de que el diff se resolvió en el terminal, llega repetida, y `close_all_diffs` llega con cada mensaje del usuario. `DiffRequest` lleva el identificador, que es el `tab_name`.
3. **Falta el sentido contrario.** El trait solo deja que el agente pregunte. Hace falta una suscripción a sucesos del editor (cambio de selección, "mandar esto al agente") que el servidor convierta en `selection_changed` y `at_mentioned`. Medido: los dos avisos funcionan.
4. **`diagnostics` se llama dos veces por cada edición aplicada.** Tiene que ser barata y aceptar el archivo como llegue: `file://C:\ruta` no es un URI bien formado. En los registros, la llamada más frecuente es `close_tab`, con 9, frente a 8 de `getDiagnostics` (corregido el 2026-12-17: decía que `diagnostics` es la función que más se va a llamar, y eso era una proyección).
5. **Un contexto por sesión de agente, no uno global.** Cada `claude` conectado es un cliente distinto y Termigod da a cada sesión su worktree. Lo más simple es un puerto y un lock por sesión, con `CLAUDE_CODE_SSE_PORT` en el entorno de su terminal: la conexión dice sola de qué sesión es. Deducido; no se probaron dos clientes. Entra como hipótesis, que se confirma con dos clientes a la vez en el hito 3; ver "Decisiones (2026-12-17)", punto 2.
6. **No añadir nada más todavía.** El protocolo tiene más preguntas (carpetas del workspace, última selección, documento sin guardar, guardar) y Claude Code no llamó a ninguna. Tampoco a `openFile`, `getOpenEditors` ni `getCurrentSelection`, que sí están en el trait.

Cómo quedaría:

```rust
trait EditorContext: Send + Sync {
    // Lo que Claude Code llamó en el prototipo.
    async fn diagnostics(&self, file: Option<FileRef>) -> Vec<FileDiagnostics>;
    async fn open_diff(&self, req: DiffRequest) -> DiffOutcome; // DiffRequest { id, path, new_contents }
    async fn close_diff(&self, id: &DiffId);                    // repetible; resuelve el open_diff pendiente
    async fn close_all_diffs(&self) -> usize;
    // Del editor hacia el agente.
    fn events(&self) -> Receiver<EditorEvent>;                  // SelectionChanged, Mention
    // Del plan, sin ejercitar.
    async fn open_editors(&self) -> Vec<EditorInfo>;
    async fn current_selection(&self) -> Option<Selection>;
    async fn open_file(&self, req: OpenFile) -> Result<()>;
}

enum DiffOutcome { Accepted { final_contents: String }, Rejected, ClosedByAgent }
```

## Contraste con las fuentes

La investigación (`research:agent-protocols`) se apoyaba en un solo documento, el `PROTOCOL.md` de claudecode.nvim. Se contrastó con la documentación oficial de Claude Code y con lo medido.

| Afirmación | Documentación oficial | Medido |
|---|---|---|
| Lock en `~/.claude/ide/<puerto>.lock` | Lo confirma la página de JetBrains | Sí |
| Cabecera `x-claude-code-ide-authorization` con el token del lock | Lo confirma la página de JetBrains | Sí |
| Servidor MCP por `ws://` en `127.0.0.1` | Lo confirma la página de JetBrains | Sí |
| `CLAUDE_CODE_SSE_PORT` | No encontrada | Funciona, y basta |
| `ENABLE_IDE_INTEGRATION` | No encontrada | No hace nada sola |
| `--ide` y `CLAUDE_CODE_AUTO_CONNECT_IDE` (no estaban en la investigación) | Documentadas | Funcionan |
| Subprotocolo WebSocket | No dice nada | Claude Code pide `mcp` |
| Basado en MCP 2025-03-26 | No dice nada | El cliente pide `2025-11-25` |
| Aviso `ide_connected` con el pid | No dice nada | Sí |
| `openDiff` bloquea y devuelve `FILE_SAVED` o `DIFF_REJECTED` | Describe el efecto (aceptar o rechazar en el IDE), no el mensaje | Sí, con dos bloques de texto |
| Doce herramientas | Solo nombra `getDiagnostics` como visible para el modelo | Claude Code usa cuatro |
| El CLI no pide diagnósticos por su cuenta tras editar | Lo afirma la página de JetBrains, literalmente | **Sí los pide**, tras cada edición, contra este puente |
| `selection_changed` y `at_mentioned` | Describe el efecto, no el mensaje | Sí, los dos |

La documentación oficial se leyó a través de un resumen automático y solo en parte: "no encontrada" vale para la parte leída, y la fila de los diagnósticos merecía una segunda lectura. Se hizo en la verificación: la cita es literal, así que la documentación y lo medido no coinciden. Es otra señal de que el protocolo no es un contrato.

Una tercera fuente, el paquete para Emacs, no se llegó a consultar.

## Riesgos

1. **El protocolo cambia sin avisar, y el CLI se actualiza solo.** Mitigación: el puente es un adaptador que se apaga; `matriz.ps1` sirve de prueba contra cada versión nueva, y `ciclo-diff.ps1` también, pero solo con permiso expreso de la persona, porque gasta uso de su cuenta; el plan B queda detrás. Entre 2.1.278 y 2.1.333 cambiaron textos de pantalla, una capacidad y el código de cierre, y nada de lo que usa el puente.
2. **Los diffs que bloquean dependen del modo de permisos del usuario.** En "auto mode" no hay ninguno. Termigod no decide ese modo.
3. **El token está en un archivo que cualquier proceso del usuario puede leer.** Quien lo lea puede llamar a las herramientas del servidor, y `openDiff` aceptado escribe archivos. Mitigación: escuchar solo en `127.0.0.1`, exigir siempre la cabecera (una página web no puede ponerla en un WebSocket) y que aceptar un diff exija siempre un gesto del usuario en la interfaz.
4. **Varios IDE a la vez.** Con VS Code y su extensión abiertos habrá dos locks. Con `CLAUDE_CODE_SSE_PORT` gana el puerto; con las señales documentadas, no se sabe. No medido.
5. **Un diff abierto en nuestra interfaz puede quedar huérfano**: se contestó en el terminal, o se cortó la conexión. El servidor tiene que cerrarlo en los dos casos.
6. **Ajustes del usuario que cambian el puente.** Con `diffTool` en `terminal` puede no haber `openDiff`, y con `CLAUDE_CONFIG_DIR` el lock va a otra carpeta. `tg-ide-mcp` tiene que respetar lo segundo; lo primero no lo controla Termigod. No medido.

## Sin medir

- **Una persona decidiendo en un editor de verdad**, y esperas largas con el diff abierto. La más larga fue de 2,7 s.
- **Qué hace el modelo con los diagnósticos** que Claude Code pide tras editar, y si el modelo llama a `getDiagnostics` por su cuenta.
- **La reconexión sin interferencias**: cuántos intentos hace, cada cuánto, y si vuelve a pedir el `openDiff`. Y contestar al permiso en el terminal con el puente muerto.
- **Otras ediciones**: archivo nuevo, varios archivos en un turno, varios diffs abiertos a la vez, y la opción "Yes, and switch to accept edits".
- **Repeticiones.** Cada caso del ciclo se ejecutó una vez.
- **Versiones de Claude Code distintas de 2.1.278 y 2.1.333.** `openDiff` solo se midió en la segunda.
- **`claude` lanzado desde un shell** y no directamente. El entorno es el mismo; no se probó.
- **Elegir el IDE a mano en `/ide`** cuando solo hay lock. Se midió que lo lista; el arnés cerró el diálogo con Esc.
- **Varios `claude` contra un mismo servidor**, y varios locks a la vez.
- **Sesiones largas.** Ningún caso pasó de 45 s.
- **WSL, macOS y Linux.**
- **Los ajustes `autoConnectIde` y `diffTool` y la variable `CLAUDE_CONFIG_DIR`.**
- **La reconexión con el servidor hecho con `rmcp`.**
- **El servidor MCP normal con otro agente que no sea Claude Code, y por HTTP.**

## Lo que deja cambiado usar el prototipo

- **La respuesta al diálogo de imports vale para todo el repositorio.** Contestado desde una subcarpeta, `claude` deja de abrirlo también en las demás; con un «No», desde ninguna de ellas carga `AGENTS.md` ni vuelve a preguntar. Desde la raíz no cambia nada, porque ahí `AGENTS.md` no es un import externo. No se sabe con certeza dónde lo guarda Claude Code ni cómo se deshace. El prototipo no escribe en su configuración, pero si es el arnés quien pulsa la tecla, Claude Code guarda igual esa decisión.
- **Cada mensaje deja una sesión corta en el historial de `claude`.** Es una deducción: el arnés no mira el historial. Qué rastro deja un lanzamiento sin mensaje no se comprobó.
- **El CLI puede actualizarse solo**, como hizo de 2.1.278 a 2.1.333. No se midió si la actualización la provocaron los arranques del arnés.
- **`login.ps1` deja abierta la sesión de `claude` que lanza.** Se cierra con `/exit` en su terminal.

Fuera del prototipo, el arnés solo tocó `%USERPROFILE%\.claude\ide\<puerto>.lock`, creado y borrado en cada ejecución. No se leyó nada más de `.claude`, no se instaló nada y no se descargó ningún binario; cargo descargó las fuentes de los crates.

## Observaciones para otras notas

- **Nota 0003, trampa 12** ("Claude Code no sale a tiempo con Ctrl+C"). Desde la pantalla principal, `claude` sale con dos Ctrl+C en 0,7–1,1 s, las 50 veces. No salió en 8 s cuando tenía un diálogo en pantalla: el de imports, que es donde se quedaba S4, y el permiso de edición.
- **Nota 0003, pendiente** "volver a lanzar `claude` desde una carpeta ya aceptada": desde la raíz del repositorio llega a la pantalla principal sin diálogos.
- **Nota 0003, OSC 7501.** Con 2.1.333, `claude` manda la consulta `ESC]7501;?` al arrancar, en las 27 capturas de esa versión; con 2.1.278, en ninguna. El arnés no la contesta y `claude` arranca igual.
- Sin `--permission-mode`, `claude` puede arrancar en "auto mode".

## Cómo repetirlo

```powershell
cd spikes\s5-ide-bridge
```

La matriz de conexión. No contesta a ningún diálogo de `claude` ni le manda mensajes; lo lanza 19 veces y tarda unos 4 minutos. Crea y borra un lock en `%USERPROFILE%\.claude\ide` en cada lanzamiento, y el CLI puede actualizarse solo en esos arranques:

```powershell
pwsh .\matriz.ps1
```

El ciclo de `openDiff`. Le manda un mensaje a `claude` por caso, 7 en total, que gastan uso de la cuenta. Si aparece el diálogo de imports externos, lo contesta con «No», y esa respuesta vale para todo el repositorio. En dos casos contesta además en el terminal al permiso de edición. No hace nada sin `-Permiso`, que solo se pasa con permiso expreso de la persona, dado en el chat y para el número de mensajes que autorice: un agente no lo ejecuta por iniciativa propia. Necesita que `claude` tenga la sesión iniciada:

```powershell
pwsh .\ciclo-diff.ps1 -Permiso
```

Hace falta el par ConPTY de S4 en `spikes\s4-conpty\vendor\conpty\` (`spikes\s4-conpty\obtener-conpty.ps1`).

Dónde queda cada cosa:

- `spikes/s5-ide-bridge/registros/<fecha>-<caso>/puente.jsonl`: todo el tráfico del puente y lo que hizo el arnés. Va a git. El token y las rutas salen tachados. La primera línea de cada registro lista los nombres, sin valores, de las variables de entorno que el arnés quitó antes de lanzar `claude`.
- `spikes/s5-ide-bridge/capturas/`: bytes crudos del pseudoterminal y pantallas. **Fuera de git.** Las citas de pantalla de esta nota salen de ahí.

Qué ejecución es cuál. Cada `puente.jsonl` apunta en su primera línea la versión de `claude` y el binario del arnés (`binario_del_arnes`):

| Registros | Claude Code | Binario del arnés |
|---|---|---|
| Ensayo y primer mensaje | 2.1.278 | anterior |
| Matriz, 19 casos | 2.1.278 | anterior |
| Tres lanzamientos: dónde sigue saliendo el diálogo de imports | 2.1.278 | anterior |
| Segundo ensayo | 2.1.333 | anterior |
| `aceptar`, `rechazar`, `morir`, `terminal-si` y `terminal-no` | 2.1.333 | anterior |
| `rmcp` con contenido retocado, y "auto mode" | 2.1.333 | final |
| Matriz, 19 casos, otra vez | 2.1.333 | final |

La ejecución de referencia no es toda del código final, y no puede serlo: entre el binario anterior y el final solo hay una opción nueva (`--contenido-final`, que usa el caso de `rmcp`), pero repetir los cinco casos anteriores costaría cinco mensajes más, y la matriz de 2.1.278 no se puede repetir porque el CLI ya no es esa versión.

## Verificación (2026-12-01)

Dos revisores independientes intentaron tumbar esta nota. Uno contrastó las cifras y las afirmaciones principales con los 51 registros y con la documentación oficial; dejó sin comprobar unas pocas, de detalle. El otro revisó el código y los scripts contra las reglas de credenciales de `AGENTS.md`, lo que entraría en git y los efectos en la máquina. Tenían prohibido lanzar `claude`. Las correcciones están aplicadas en el texto de arriba, salvo cómo revisar o borrar las sesiones del historial, que sigue sin explicar. A diferencia de las notas 0001 a 0003, los hallazgos de esta no pasaron por un segundo verificador.

**Se sostiene:**

- Las siete filas de la tabla de `openDiff`, los 19 casos de la matriz en las dos versiones y los tiempos del corte del puente coinciden con los registros.
- Se enviaron exactamente 8 mensajes, con el mismo texto, `--model haiku`, sin hooks y sin otros servidores MCP. Siete en modo `default` y el octavo sin modo forzado, que es el caso de "auto mode". El permiso de edición se contestó en dos ejecuciones. Coincide con lo autorizado.
- La tabla de versiones y binarios, y que `rmcp` está fijado a `=3.12.0`.
- El código no lee ningún archivo de credenciales ni de configuración de un CLI. Dentro de `%USERPROFILE%\.claude` solo crea la carpeta `ide` si falta, crea y borra su propio lock y mira su fecha de modificación.
- El arnés quita del entorno las variables `CLAUDE*` y `ANTHROPIC_*` antes de lanzar `claude`. `login.ps1` no automatiza ningún login: lanza `claude` y explica a la persona qué teclear.
- El token es aleatorio, nuevo en cada ejecución, y sale tachado en los registros.
- No quedó ningún lock sin borrar ni procesos del prototipo vivos.

**La decisión "extra" se sostiene.** Se apoya sobre todo en que el protocolo no está documentado como interfaz pública y en que lo habla un solo agente.

**Qué decía de más la versión original:**

- Daba la matriz por una medida de cómo descubre Claude Code el IDE sin decir con qué fuentes de ajustes se lanzó.
- No nombraba `diffTool` ni `CLAUDE_CONFIG_DIR`. Según la documentación, el primero decide si los diffs se enseñan en el IDE o en el terminal, de lo que se deduce que puede decidir si llega el `openDiff`; el segundo cambia dónde va el lock.
- Proponía `rmcp` y a la vez deducía que el servidor se puede reiniciar sin reiniciar las sesiones; la reconexión solo se vio con el servidor hecho a mano.
- Presentaba como parte del cimiento un servidor MCP normal para otros agentes y un plan B por HTTP que no se ejercitaron.
- Dudaba de la cita de JetBrains sobre los diagnósticos. Es literal: la documentación dice una cosa y lo medido otra.

- `ciclo-diff.ps1 -Permiso` se podía leer como algo que un agente lanza solo. La nota, el `README.md` y la cabecera del script dicen ahora que hace falta permiso expreso de la persona.

**Sin comprobar**, porque exigiría leer la configuración de Claude Code: dónde guarda la respuesta al diálogo de imports y cómo se deshace, y qué deja en su historial cada lanzamiento.

Consultada después la documentación oficial sobre el diálogo de imports y la actualización: la pregunta se hace una vez por proyecto y, si se declina, no vuelve a salir; la documentación no dice dónde se guarda esa decisión ni cómo deshacerla. Desde la raíz del repositorio no afecta, porque ahí `AGENTS.md` no es un import externo. Para ver qué archivos de memoria cargó una sesión, la documentación da `/context all`. Y la variable `DISABLE_AUTOUPDATER=1` desactiva la actualización automática del CLI: el arnés debería ponerla para que una medida no cambie de versión a mitad.

**Decisiones que esto deja abiertas:**

- Si `tg-ide-mcp` nace en el hito 3 con el trait `EditorContext` ampliado como propone esta nota. Decidido el 2026-12-17: sí, con el contexto por sesión como hipótesis por confirmar; ver "Decisiones (2026-12-17)", punto 2. Cambiarlo después no exige nota de decisión: `AGENTS.md` solo la pide para los traits de `tg-vt`, `tg-pty` y `tg-agent`, y esa regla no se amplía (corregido el 2026-12-17: decía que la exigía).
- Qué crate es dueño de `tokio-tungstenite`; la nota propone `tg-ide-mcp`. Decidido el 2026-12-17: `tg-ide-mcp`, que lo es también de `tungstenite`; ver "Decisiones (2026-12-17)", punto 3.
- Si el servidor MCP normal y el transporte HTTP se prueban con otro agente antes de darlos por cimiento. Decidido el 2026-12-17: sí, al empezar el hito 3, y hasta entonces no son cimiento; ver "Decisiones (2026-12-17)", punto 4.

## Decisiones (2026-12-17)

Las decisiones que esta nota tenía abiertas las tomó un agente, por delegación del usuario, con lo que había en el repositorio a esa fecha, y las verificó otro antes de darlas por escritas. Lo que corrigió el verificador está aplicado aquí y, en su sitio, en el texto de arriba. Si el usuario no está de acuerdo con alguna, se cambia. Las rutas que empiezan por `src/` o por `registros/` son de `spikes/s5-ide-bridge/`, salvo las que se dicen de `rmcp`.

1. **Extra, no cimiento.** `tg-ide-mcp` se construye en el hito 3. El puente con Claude Code (el archivo lock, el WebSocket y el protocolo IDE) es un adaptador dentro de `tg-ide-mcp`: se apaga con un ajuste y ningún otro crate depende de él. Valen los tres puntos de "Decisión propuesta", con un matiz en el primero: el servidor MCP normal no cuenta como cimiento hasta probarlo con otro agente (punto 4).

   Por qué. El CLI cambió de versión a mitad del prototipo sin que se le pidiera: 24 registros son de 2.1.278 y 27 de 2.1.333 (`registros/*/resumen.md`). No se midió si lo provocaron los arranques del arnés. En la ejecución sin `--permission-mode` (el caso `diff-aceptar-env`) no llegó ningún `openDiff` y `nota.txt` cambió: un panel de revisión que dependiera de `openDiff` se habría quedado vacío. El protocolo solo lo habla Claude Code, y el plan quiere todos los agentes en una interfaz (`docs/plan.md:15` y `:25`); los diffs del worktree valen para cualquiera. Sin puente, `claude` funciona igual: en los casos de la matriz que no conectan, como `conexion-sin-lock`, llega a su pantalla principal y sale con código 0. Y aislarlo cuesta poco. Si una actualización rompe el protocolo, solo se rompe el adaptador: unas 115 líneas con el registro del tráfico (`src/bridge_rmcp.rs`, función `conexion`), unas 50 de la comprobación del token (`src/bridge.rs`, `revisa_saludo`) y las 124 del lock (`src/lock.rs`). Esa contención pesa más que los diffs que bloquean.

   Dos razones de la nota no se pueden comprobar desde el repositorio. Que en ese caso fuera el "auto mode" sale de las capturas, que están fuera de git; los registros solo muestran que, sin `--permission-mode`, no hubo `openDiff`. Y que el protocolo no esté documentado sale de una lectura parcial de la documentación (ver "Contraste con las fuentes"). La decisión no cambia: basta con que lo hable un solo agente y con que el CLI se actualice solo.

   Cambia: habrá un ajuste de `tg-settings` para apagar el puente y una capacidad "puente IDE" en `AgentCaps` (`docs/plan.md:247`). `tg-review` parte de los diffs del worktree; `openDiff` es una fuente opcional de propuestas, solo de Claude Code y solo cuando pide permiso. Hoy no hay código, así que revertirlo es editar esta nota y el plan. Se revisa si Anthropic documenta el protocolo IDE como interfaz pública para editores de terceros, o si otros agentes lo adoptan; si en el hito 3 el panel de revisión necesita diffs que bloquean para ser usable; y si una versión de Claude Code rompe el puente, que entonces se apaga y se pasa al plan B.
2. **`tg-ide-mcp` nace en el hito 3 con el `EditorContext` ampliado** de "Cambios que pediría a `EditorContext`", con los seis cambios. El quinto, un contexto por sesión de agente con un puerto y un lock por sesión, entra como hipótesis: se confirma con dos `claude` conectados a la vez antes de cerrar el trait. Y se añade una precisión: el servidor llama a `close_diff` también cuando pierde la conexión con un diff pendiente. Así cubre el riesgo 5.

   Por qué. Los cambios 1 a 4 están medidos. Con `rmcp`, el puente aceptó con «adios mundo retocado» y eso quedó en disco (caso `diff-aceptar-env+rmcp`). Si se contesta en el terminal, Claude Code no responde al `openDiff`: solo manda `close_tab` (casos `diff-terminal-si-env` y `diff-terminal-no-env`). De las 11 herramientas que anuncia el puente (`src/bridge.rs`, función `herramientas`), Claude Code llamó a cuatro, contadas en todos los `puente.jsonl`: `close_tab` 9 veces, `closeAllDiffTabs` 8, `getDiagnostics` 8 y `openDiff` 6. A `openFile`, `getOpenEditors` y `getCurrentSelection` no llamó nunca. `selection_changed` y `at_mentioned` se ven en pantalla (caso `conexion-env+mencion`). `getDiagnostics` llega con `file://` seguido de una ruta con barras invertidas. Las tres funciones del plan sin ejercitar se quedan: son lo que el modelo podría pedir en el plan B. Hoy el trait solo existe en el plan, así que fijarlo ahora o cambiarlo en el hito 3 cuesta lo mismo: editar texto.

   Corregido en su sitio: `closeAllDiffTabs` llega entre 94 y 109 ms después del Enter, no a los 70 ms; y la llamada más frecuente es `close_tab`, no `getDiagnostics`.

   Riesgo de la hipótesis, sin medir: con varios locks a la vez, `--ide` y `CLAUDE_CODE_AUTO_CONNECT_IDE` pueden no conectar si hay más de un IDE válido para la misma carpeta (ver "Cómo descubre Claude Code el IDE" y el riesgo 4). Con `CLAUDE_CODE_SSE_PORT` no afecta. Se prueba junto con los dos clientes. Si la hipótesis falla, se pasa a un servidor único que distingue la sesión por el `pid` que llega en `ide_connected`.

   Cambia el trait de `docs/plan.md:265-272` por el de arriba, con `DiffOutcome { Accepted { final_contents }, Rejected, ClosedByAgent }`. `tg-core` tiene que resolver el `open_diff` pendiente cuando llega `close_diff` o se corta la conexión. "Un único servidor MCP propio" (`docs/plan.md:71`) no choca con un listener y un lock por sesión: habla de una sola implementación para todos los agentes, no de una sola instancia. La regla de `AGENTS.md:63`, que pide nota de decisión al cambiar un trait, sigue cubriendo solo `tg-vt`, `tg-pty` y `tg-agent`; no se amplía a `EditorContext`. Se revisa en el hito 3, con dos `claude` conectados a la vez; si Claude Code empieza a llamar a `openFile`, `getOpenEditors`, `getCurrentSelection` u otras herramientas del protocolo; o si el panel de revisión necesita otro resultado de diff para ACP o Codex.
3. **`rmcp` sí, y `tg-ide-mcp` es el dueño de `tokio-tungstenite` y de `tungstenite`.** `tungstenite` se usa a través de su reexportación, `tokio_tungstenite::tungstenite`. `rmcp` se fija con `=x.y.z` al añadirlo en el hito 3; en el prototipo, `=3.12.0`. El adaptador WebSocket es código propio dentro de `tg-ide-mcp`. Condición: al empezar el hito 3, un test reinicia el servidor hecho con `rmcp` y comprueba que acepta una conexión nueva, con un cliente falso y sin cuenta.

   Por qué. `rmcp` funcionó contra Claude Code: conectó en las dos versiones (caso `conexion-env+rmcp`) e hizo el ciclo de `openDiff` entero, también con el contenido retocado (caso `diff-aceptar-env+rmcp`). Es Apache-2.0, compatible con GPL-3.0-or-later, y pide Rust 1.88, según su `Cargo.toml` en la caché de cargo. Acepta como transporte una pareja de `Sink` y `Stream` (`src/transport/sink_stream.rs:56` de `rmcp` 3.12.0). El JSON-RPC a mano son 727 líneas (`src/bridge.rs`) que habría que mantener al ritmo de MCP, y el cliente ya negocia `2025-11-25` y la extensión de tareas. Es mejor un SDK mantenido. Que la reconexión no se viera con `rmcp` es una limitación del arnés, no de `rmcp`: esa variante no implementa `revivir` (`src/bridge_rmcp.rs`), el código ya atiende cada conexión con un `serve` nuevo y quien reconecta es Claude Code. Aun así hay que probarlo: de ahí el test. `tokio-tungstenite` es 0.x (0.30) y su API cambia entre versiones menores, así que conviene que tenga un solo dueño. `rmcp` no lo arrastra, porque su feature `transport-ws` está comentada (`Cargo.toml.orig:211` de `rmcp` 3.12.0): no hay acoplamiento de versiones.

   Corregido en su sitio: el árbol no pasa "de 42 a 95". El `Cargo.lock` del prototipo tiene 95 paquetes de todas las plataformas; sin `rmcp`, `tokio`, `tokio-tungstenite` y `futures`, el cierre es de 45 más el prototipo. Más o menos se duplica. Y HTTP no viene "de serie" en `rmcp`: el servidor HTTP es una feature opcional.

   Cambia: se recoge en `AGENTS.md`, cambiando en su sitio la fila de `rmcp` de la tabla de dueños. Si más adelante otra pieza necesita WebSocket, como la vista previa de navegador del apartado "Después" del plan, tendrá que pasar por `tg-ide-mcp` o cambiar de dueño. Revertirlo es volver al JSON-RPC a mano dentro de `tg-ide-mcp`; queda contenido porque solo ese crate nombra `rmcp`. Se revisa si el test de reinicio falla; si `rmcp` saca una versión mayor que rompe el servidor a mitad de un hito; si añade un transporte WebSocket oficial, que haría sobrar el adaptador; o si Claude Code o MCP exigen algo que `rmcp` no soporte.
4. **El plan B, el servidor MCP normal, no cuenta como cimiento hasta el hito 3.** Al empezar el hito 3, antes de fijar el diseño de `tg-ide-mcp`, se prueba en dos pasos:
   - **(a) Sin cuenta.** Un test automatizado de `tg-ide-mcp` con el cliente MCP de `rmcp`, por HTTP streamable y por WebSocket. Lo puede hacer un agente solo.
   - **(b) Con un agente real.** Codex, por el transporte que admita, HTTP o stdio: la investigación no dice cuál. Codex recibe el servidor por argumentos de línea de órdenes; escribir en su configuración persistente es tocar la configuración de un CLI del usuario, y eso pide su permiso aparte. Solo se lanza con permiso expreso del usuario en el chat, para ese lanzamiento y ese número de mensajes: un agente no lo ejecuta por su cuenta. Va en `cargo xtask agent-smoke`, que todavía no existe (desde el 2026-12-25 sí, y de momento solo lanza Claude Code: nota 0003, «Decisiones (2026-12-25), paquete P25») y correrá en local con la cuenta de quien lo lanza, antes de cada etiqueta (`docs/plan.md:358`). El permiso se pide cada vez y no se da por hecho.

   Hasta que (b) pase, el plan B de `docs/plan.md:399` figura como "sin ejercitar".

   Por qué. No bloquea el hito 1, y `tg-ide-mcp` no existe hasta el hito 3. Probar ahora obligaría a escribir otro servidor desechable y a mandar mensajes a un agente de verdad, a cambio de un dato que solo hace falta si el protocolo IDE se rompe; hoy nada depende de él. El paso (a) cubre sin coste lo que no se ha probado nunca, HTTP. El (b) es la única forma de saber si otro agente lo usa. Que el servidor normal conecta ya está medido con Claude Code por WebSocket: `initialize`, `notifications/initialized` y `tools/list`, sin `ide_connected`, y la selección se pierde (caso `conexion-plan-b+mcp`).

   `docs/plan.md:399` se quedaba corto: en el plan B no solo se pierden los diffs que bloquean. También la selección, que está medido, y las menciones y los diagnósticos que Claude Code pide tras cada edición, que es deducción (ver "Plan B: las mismas herramientas como servidor MCP normal"). Y el usuario tiene que registrar el servidor. Esa fila del plan se corrigió el 2026-12-17.

   Cambia: el hito 3 añade los pasos (a) y (b) antes de cerrar el diseño de `tg-ide-mcp`. En los hitos 1 y 2 el plan B sigue sin ejercitar; si el protocolo se rompe antes, no pasa nada, porque todavía nada depende del puente. Se revisa si una versión de Claude Code rompe el protocolo IDE antes del hito 3, porque entonces el plan B pasa a ser urgente; si se prueba antes con Codex o con opencode; o si Anthropic documenta un transporte HTTP para IDE.

## Decisiones (2026-12-18)

Lo de esta sección lo decidió o lo hizo un agente por delegación del usuario; si el usuario no está de acuerdo, se cambia.

1. **Matriz de conexión con la versión actual (`S5-medir-mas`, opción B, y `S5-matriz-version-actual`): pasa entera con Claude Code 2.1.346.** Se ejecutó una vez `pwsh ./matriz.ps1` en `spikes/s5-ide-bridge`, con `DISABLE_AUTOUPDATER=1` en el entorno, sin mandar ningún mensaje al modelo. Los 19 casos dan lo esperado: aviso `ide_connected` en env, solo-puerto, auto-connect, flag-ide, env+pid-ajeno, flag-ide+pid-ajeno, env+otra-carpeta, env+ide, env+mencion y env+rmcp; ninguna conexión en solo-enable, solo-lock, sin-lock, env+pid-muerto, flag-ide+pid-muerto, flag-ide+otra-carpeta y solo-lock+ide; una rechazada en env+token-malo; y una abierta sin aviso en plan-b+mcp. El aviso llegó entre 393 y 918 ms después de arrancar el arnés, que lanza claude a los 10-28 ms, y entre 0 y 45 ms después de abrirse la conexión: en env y en solo-puerto la conexión se abrió a los 868 y 918 ms, y en los otros ocho, entre 393 y 433 ms. El pseudoterminal fue el cargador propio de S4 con el par 1.24 (`conpty.dll (1.24.2610.1001)` en la línea «claude lanzado» de cada `puente.jsonl`), no el 1.25 que fija la nota 0003. En los 19 casos claude llegó a su pantalla principal y salió con los dos Ctrl+C del arnés, con código 0, entre 794 y 1.493 ms. Los registros están en `spikes/s5-ide-bridge/registros/20261218-*-conexion-*`, con el token tachado. La versión no cambió durante la prueba.
2. **Ciclo de openDiff (`S5-ciclo-diff`, opción C): al empezar el hito 3.** Cada caso manda un mensaje al modelo, y el puente es un extra hasta ese hito; se pasa junto con el plan B del punto 4 de "Decisiones (2026-12-17)".
3. **Historial de S5 (`S5-historial-sesiones`): se deja como está.** Revisarlo o borrarlo exige tocar la configuración de Claude Code, que los agentes no leen.
4. **AGENTS.md desde una subcarpeta (`S5-agents-md-desde-subcarpeta`): no se comprueba.** La norma es abrir claude desde la raíz del repositorio, y vale sea cual sea el resultado; comprobarlo exige manejar a mano una sesión interactiva de claude.
5. **Revisión del hito 0 (`CIERRE-revision-conjunta`): aceptada sin cambios en lo decidido; se corrigió el punto 1 de esta sección.** Revisada el 2026-12-18, por la misma delegación, contra los 19 registros de la matriz, `docs/plan.md`, `AGENTS.md` y las notas 0003, 0004 y 0006. La matriz no contradice nada de "Decisiones (2026-12-17)": el puente sigue siendo un extra, `tg-ide-mcp` nace en el hito 3 con `rmcp` y es el dueño de `rmcp`, `tokio-tungstenite` y `tungstenite`, como ya dice `AGENTS.md`, y el plan B se prueba al empezar ese hito. El punto 1 decía que el aviso llegaba entre 393 y 918 ms «después de conectar»: esos milisegundos se cuentan desde que arranca el arnés, y desde la conexión son de 0 a 45 ms. Tampoco decía con qué par se hizo: con el 1.24, así que no cierra el riesgo de la nota 0003 de que claude con el 1.25 solo se ha visto hasta su primer diálogo. Las 19 salidas de claude se suman a la base del cierre de una sesión de agente (nota 0003, "Decisiones (2026-12-18)", punto 2). Los 19 registros están en el disco y aún no en git; van en el mismo cambio que esta sección. Para el plan del hito 1, de esta nota solo queda abrir claude desde la raíz del repositorio y con `--permission-mode default`; para el del hito 3, el ciclo de openDiff y el plan B al empezarlo, y el `EditorContext` ampliado.
