# 0009 — El actor de terminal y `TerminalHost`

- **Fecha:** 2026-12-24
- **Estado:** decidida el 2026-12-24 por un agente, por delegación del usuario; ver «Decisiones (2026-12-24)». Es el primero de los dos cambios del paquete P16 de `docs/plan-hito-1.md` (líneas 237 a 246). El crate `crates/core/tg-term` está escrito; todavía no lo usa nadie: lo usará `tg-core` (P18). El segundo cambio es el grabador de sesiones y el filtro de consultas.
- **Código citado:** `tg-term`, el que llega con esta nota, por archivo; los números de línea de los documentos son del commit `8977530`.
- **Medido con:** Windows 11 x64 (10.0.26100), 24 hilos de CPU, Rust 1.100.1, tokio 1.55.0, libghostty-vt 1.0.2 y el par de ConPTY 1.25.261109001, el 2026-12-24. En Linux y macOS, solo en el CI: ahí pasan sus tests, y no se ha medido nada.

## Contexto

El plan pide un actor por terminal, con un hilo que sea dueño del núcleo y del pseudoterminal (`docs/plan.md:180`), y una costura, `TerminalHost`, que en el hito 4 se pueda cumplir desde otro proceso (`docs/plan.md:210` y `:236`). Las notas 0003 y 0004 le habían dejado condiciones: el orden al redimensionar, el plazo de cierre, a quién se contesta y cuándo, y la cuenta de lo que le falta a cada consumidor. Lo que faltaba por decidir era la forma del trait, cuándo se hacen los fotogramas, qué se junta y qué se tira cuando alguien no lee, y qué se ve cuando algo falla.

## Resumen

- **Los fotogramas se piden.** Quien mira un terminal llama a `Updates::next()`, y el fotograma se hace en ese momento, con todo lo que haya cambiado. Si nadie pide, no se hace ninguno.
- **Lo que no se lee se junta en una sola actualización**, con la pantalla más nueva y los eventos con un tope. Un consumidor lento no acumula nada ni frena a nadie.
- **Las órdenes no esperan detrás de los datos.** Entre dos trozos de 64 KiB se atienden todas. Hay como mucho 1 MiB leído y sin procesar.
- **Un terminal que falla lo dice y se cierra solo.** Nadie se queda esperando, tampoco si el hilo entra en pánico, y cómo acabó el programa no se pierde.
- La consola de Windows y el núcleo coinciden en 34 de 36 textos y en el cursor tras cada cambio de tamaño. **Al estrechar, sus filas pueden no coincidir** (punto 10). *Corregido el 2026-12-25: sí coinciden (sección del final).*
- Con la máquina muy cargada, **el par de ConPTY arranca a veces sordo**. No es de `tg-term`, y queda descrito para `tg-pty` (punto 11).

## Decisiones (2026-12-24)

Lo de esta nota lo decidió un agente por delegación del usuario; si el usuario no está de acuerdo, se cambia.

### 1. Las piezas

`InProcHost` recibe un `PtySystem` y una función que crea el núcleo, que se llama ya en el hilo del terminal porque el núcleo no se puede mover. `tg-term` depende de `tg-pty`, `tg-vt`, `tg-types`, `serde` y los canales de tokio; `tg-vt-ghostty` y `tg-testkit`, solo en los tests.

Cada terminal tiene tres hilos: el actor, uno que lee lo que escribe el programa y otro que espera a que salga. En cada vuelta (`src/actor.rs`), el actor atiende todas las órdenes, procesa un trozo de bytes, contesta en el acto a lo que el programa haya preguntado y le da a quien espera lo que haya cambiado.

Lo que llega está en dos colas (`src/inbox.rs`). La de los bytes tiene un límite de 1 MiB: al llenarse se para el lector y, con él, el programa. Por eso no hace falta ninguna prioridad: una orden espera, como mucho, a que se procese un trozo.

### 2. El trait

```rust
pub trait TerminalHost: Send + Sync {
    type Updates: Updates;
    fn open(&self, spec: OpenSpec) -> impl Future<Output = Result<TerminalId>> + Send;
    fn attach(&self, id: TerminalId) -> impl Future<Output = Result<(Frame, Self::Updates)>> + Send;
    fn input(&self, id: TerminalId, event: InputEvent) -> impl Future<Output = Result<()>> + Send;
    fn resize(&self, id: TerminalId, size: GridSize, cell_px: CellPixels) -> impl Future<Output = Result<()>> + Send;
    fn set_theme(&self, theme: Theme) -> impl Future<Output = Result<()>> + Send;
    fn scrollback_text(&self, id: TerminalId, range: LineRange) -> impl Future<Output = Result<String>> + Send;
    fn close(&self, id: TerminalId) -> impl Future<Output = Result<()>> + Send;
}

pub trait Updates: Send + 'static {
    fn next(&mut self) -> impl Future<Output = Option<TermUpdate>> + Send;
}
```

| Cambia respecto a `docs/plan.md:236-242` | Por qué |
|---|---|
| `open` recibe un `OpenSpec`, no un `SpawnSpec` | Lleva dentro el `SpawnSpec` y lo que hoy se sabe que falta: tamaño de celda, opciones del núcleo, regla de entrada, y colores y tema. Así no hay ningún momento en el que un terminal exista sin sus colores |
| `attach` da unas `Updates`, no un `Receiver` | Un canal guarda todo lo que se manda. A `Updates` se le pide lo siguiente cuando se quiere (punto 3) |
| `resize` lleva el tamaño de celda | Lo pide el `resize` del núcleo, y cambia al cambiar la fuente |
| `set_theme` y `scrollback_text`, nuevos | Lo primero vale para todos los terminales abiertos. Lo segundo lo necesita quien copie o busque |

- **`Updates` es otro trait**, y cada anfitrión pone el suyo; el de `InProcHost` es `InProcUpdates`. En la primera versión era una estructura con los campos privados, y ningún otro crate habría podido cumplir `TerminalHost`: ni el `PtyHostClient` del hito 4 ni un anfitrión de mentira en los tests de `tg-core`. Lo encontró la revisión. `tests/otro_anfitrion.rs` cumple los dos traits desde fuera, con todo lo que entra y sale pasado por JSON.
- **`line_bounds` no está**: `Frame::lines` ya lo lleva, y es del mismo instante que la pantalla que se ve.
- **`async fn` con futuros `Send`, y genéricos.** Se escriben como `impl Future + Send` en el trait y como `async fn` al cumplirlo. `async-trait` daría `dyn` a cambio de una dependencia más, y no hace falta: `tg-core` usa un solo anfitrión, que se elige al compilar. Si algún día hay que elegirlo en marcha, un `enum` de dos variantes lo resuelve.
- **tokio** entra con la versión 1.55.0 y solo `sync`. El crate no necesita ningún runtime: los hilos son del sistema y los canales funcionan con cualquiera. Trae `pin-project-lite`, y `deny.toml` no cambia.
- **Los errores** (`Error`) dicen qué se pedía y por qué no pudo ser, se pueden serializar, y `is_closed()` distingue «el terminal ya no admite nada» de lo demás.

### 3. Los fotogramas

- **Uno por petición.** El actor hace un fotograma solo si algo ha cambiado, alguien está esperando en `next()` y no hay una retención del modo 2026. Con el programa escribiendo sin parar salen al ritmo de quien los lee; en reposo no sale nada. **Un eco no espera a ningún temporizador**: si ya había alguien esperando, el fotograma se hace en cuanto vuelve `feed`.
- **La cuenta es por consumidor.** El núcleo solo sabe dar lo cambiado desde el último fotograma, lo pidiera quien lo pidiera. Cada uno que se hace se añade a lo pendiente de todos: por fila vale la última, y uno completo lo sustituye todo. Aplicando en orden lo que recibe, cada uno tiene la pantalla entera; lo comprueba un test con guiones al azar y varios consumidores que leen, tardan, se van y llegan.
- **Una pregunta que no cambia nada no da fotograma**, aunque el núcleo haya procesado bytes: se compara con el anterior.
- **Durante una retención** no se hacen, porque saldrían sin nada nuevo. El siguiente sale cuando el programa la cierra o a los 150 ms, aunque no escriba nada más. Hay dos excepciones: `attach`, que da la pantalla que se ve en ese momento, y un cambio de tamaño o de tema, que tiene que mirar los modos. Los eventos sí llegan durante una retención.
- **Un programa que repinta sin parar con el modo 2026 no congela la pantalla.** Sus escrituras no casan con los trozos de 64 KiB, así que casi todos acaban a medias de una pantalla, y como cada una cierra la retención anterior no vence ninguna. Por eso, si alguien está esperando y el trozo acaba con una retención abierta después de haber cerrado otra, `Actor::process` lo parte ahí: da lo anterior al núcleo, reparte el fotograma y sigue con el resto. La primera versión no lo hacía, y la revisión lo midió. Con `fake-agent` en un ConPTY de verdad, 750 pantallas de 20 KB, en `--release` y tres pasadas de cada:

  | Escrituras de | Antes | Ahora | Lo más que pasa entre dos, antes | Ahora |
  |---|---|---|---|---|
  | 65.000 bytes | 3 fotogramas | 145 a 162 | 46 a 49 ms (casi toda la pasada, de 50) | 2,7 a 3,0 ms |
  | 8.192 bytes | 2 a 4 | 282 a 319 | 68 a 78 ms (casi toda la pasada) | 2,9 a 3,2 ms |
  | 65.000 bytes, sin el modo 2026 | 122 o 123 | 121 a 123 | 2,9 a 3,2 ms | 2,9 a 3,4 ms |

  Buscar por dónde partir cuesta 5 µs por trozo con esas pantallas y 32 µs con uno que no lleva ninguna, y solo se hace si alguien está esperando *(una medida)*.
- **`next()` se puede dejar a medias** sin perder nada, así que cabe en un `select!`.

Se descartó mandar fotogramas por un canal con un temporizador de 8 o 16 ms. Con el temporizador, un eco esperaría sin motivo, y habría que decidir aquí un ritmo que solo sabe quien pinta.

### 4. `TermUpdate`

Es una sola estructura con todo lo que ha pasado desde la última vez, y no una lista de avisos, porque lo que no se lee se junta. Se serializa con serde y no lleva nunca los bytes del programa.

| Campo | Qué se junta | Se puede perder |
|---|---|---|
| `frame` | La pantalla más nueva | No |
| `events` | Del título, la carpeta, la campana y cada registro de estado, lo último. De los avisos y las marcas de prompt, todos. *Desde el 2026-12-26, de cada registro de estado llegan los cambios, y no solo lo último (última sección)* | Sí, los más antiguos a partir de 256, y `lost_events` dice cuántos |
| `lost_replies` | Las veces que no se pudo contestar al programa | No |
| `exit`, `output_ended`, `failure`, `ended` | No cambian una vez dichos | No |

- **Orden.** Un evento es de antes del fotograma que lo acompaña o de su mismo instante. `exit` no tiene orden con lo demás: el sistema lo cuenta por otro lado, y lo último que escribió el programa puede llegar después.
- **Sin nadie enganchado**, los eventos se guardan con el mismo tope y los recibe el primero que llega. Quien llega después recibe el estado (título, carpeta, estado del programa, salida), y no lo que pasó. Si quien miraba se suelta sin leer, sus eventos se pierden.
- **`ProgramExit`** es `Code`, `Signal` o `Unknown`, porque `ExitStatus` no puede ir a otro proceso. Es el del programa que se lanzó; `output_ended` dice que ya no queda ninguno en el terminal. Puede llegar uno antes que el otro, en cualquier orden.
- **Cuando el programa acaba solo, el terminal sigue abierto**: se puede mirar y leer su texto hasta que alguien lo cierre.

### 5. La entrada y las respuestas

- Una tecla se codifica con los modos de ese momento, así que cuenta lo que el programa haya pedido en los bytes ya procesados.
- **Las respuestas se escriben en cuanto vuelve `feed`**, haya o no quien mire, y antes de hacer ningún fotograma.
- Si el programa no lee y la cola de `tg-pty` está llena, no se manda nada de esa vez: `input` da un error, y una respuesta que no cabe se cuenta en `lost_replies`. El terminal sigue funcionando.
- El escritor no se suelta hasta el final, porque soltarlo es cerrar la ventana.

### 6. Redimensionar

- Primero el núcleo, después el pseudoterminal y, si el programa lo pidió, el aviso del modo 2048 (0003:353).
- **El primero de una ráfaga se hace en el acto; después, uno cada 50 ms como mucho, siempre el último.** Un cambio suelto no espera. Cada petición se contesta cuando se ha hecho la suya o una posterior.
- El mismo tamaño otra vez no llega al programa. Si solo cambia lo que mide una celda, se entera el núcleo y no el pseudoterminal.
- **Si el pseudoterminal da un error, se le pide otra vez.** En Windows, `tg-pty` hace los cambios en otro hilo y da el error de uno al pedir el siguiente, que entonces no se hace (nota 0003, «Decisiones (2026-12-24), paquete P14», punto 9): sin repetirlo, el último tamaño de una ráfaga podía no llegar. Si tampoco sale a la segunda, la orden da el error, el núcleo se queda con el tamaño nuevo y el programa con el viejo, y no se le manda el aviso del modo 2048. Pedir otra vez el mismo tamaño hace lo que falte. Si el que falla es el último de todos, no se sabe hasta que se pida otro.

### 7. Los colores

Al abrir, los colores y el tema van antes de lanzar el programa. Al cambiar: colores, `set_color_scheme` y, solo si es distinto del que había y el programa lo pidió con el modo 2031, el aviso. Así, quien pregunta al recibirlo lee ya los nuevos.

### 8. Cerrar

1. `close` cierra el pseudoterminal según su `ClosePolicy` y vuelve en el acto, sin esperar a que muera nadie. Desde ahí las órdenes dan un error, y cerrar otra vez no hace nada.
2. Quien mira sigue recibiendo lo que quede por salir.
3. A los **10 segundos**, si queda alguien, `kill`. Se dan otros 10 para que muera.
4. `ended` llega cuando ha salido el programa y se ha acabado la salida, y es la última actualización. Si ni matándolo acaba, llega igual, y `failure` dice que quedan programas vivos. En ese caso los hilos que esperan a ese programa se quedan hasta que acabe.

**Soltar el `InProcHost` los cierra todos a la vez y espera.** Es lo único que asegura que no queda ninguna sesión de agente viva. El precio es que puede tardar hasta 20 segundos, así que no se suelta desde el hilo de la interfaz ni desde una tarea.

Dejar de esperar a `open` cierra ese terminal: nadie sabría su número.

El segundo plazo se separó del primero al probar con la máquina cargada: con uno corto de cierre, matar tarda a veces más de medio segundo.

### 9. Lo que falla

Si el núcleo da un error, el lector falla o el hilo entra en pánico, `failure` lo dice en el acto, el núcleo no se vuelve a tocar y el terminal se cierra solo por el camino de siempre. Las órdenes dan ese mismo motivo. La última pantalla la conserva quien la tenía. Los demás terminales no se enteran.

**Un pánico no se lleva lo que llegó con él.** Lo que el actor recoge en cada vuelta se guarda en `Actor::todo` y se quita según se hace, así que al volver sigue con lo que faltaba: cómo acabó el programa, el fin de flujo y las órdenes de detrás. La primera versión lo perdía, y un programa corto que llegara a la vez que el pánico tardaba 20 segundos en cerrarse y salía sin su código; lo encontró la revisión. Si hay un segundo pánico al cerrar, se deja como esté.

No se intenta seguir con el núcleo después de un error, porque no se sabe cómo ha quedado y enseñaría una pantalla falsa.

### 10. Lo medido en Windows

Los tests están en `crates/core/tg-term/src/tests/`. Los que comparan con la consola lanzan Windows PowerShell con un guion que dice dónde tiene el cursor y qué hay en sus filas (`real/sonda.ps1`).

| Qué | Resultado |
|---|---|
| Sección A de S3c por grafemas (0004:576) | **34 de 36**, con `WriteConsoleW` y con `WriteFile`. La familia de cuatro ocupa 2 columnas en los dos. Los dos que no coinciden son U+200B y U+200D sueltos: 1 en la consola y 0 en el núcleo |
| E/filas, 40×6 → 40×4 → 40×10, sin traer filas del historial (0004:596) | Cursores iguales y **todas las filas iguales**. Hasta ahora estaba deducido |
| E/redimensionar, 40×10 → 20×10 → 60×10 | Cursores iguales. **Las filas, no** (abajo). Corregido el 2026-12-25: las filas también (nota 0004, «Encoger la pantalla (2026-12-25)») |
| Tres ráfagas de 41 tamaños, dos con el programa escribiendo (0003:353) | El cursor acaba en el mismo sitio en los dos, y lo que se escribe después también |
| `ESC[6n` después de cada cambio (0003:482) | Se pregunta y se contesta siempre |
| Primera salida, límite de 1 segundo (0003:128) | Se cumple; el test entero dura entre 0,1 y 0,2 s. Con este par y estas opciones no esperaría de todas formas (0003:503) |
| Cerrar un terminal de usuario con un programa parado | Sale con `0xC000013A` a los 66 ms, y `ended` llega a los 101 ms *(una medida)* |

*(Corregido el 2026-12-25: era un error de `tg-vt-ghostty`, y ya coinciden; está en la sección del final.)* **Al estrechar, las filas pueden no coincidir.** Con 40×10 y tres líneas, al pasar a 20 columnas la segunda se parte en dos. La consola baja las de debajo, porque hay sitio; libghostty manda la primera al historial. Los cursores coinciden, así que lo que se escribe después sale donde se ve que tiene que salir. En la copia de la consola, no: ahí esa posición es de otra línea, y escribe encima (al volver a 60 columnas, el usuario ve `fin#` y la consola tiene `012#456…` y `fin`). Un programa que lea la pantalla de la consola, o que escriba en una fila contada desde arriba, trabaja con otra pantalla que la que ve el usuario. Era lo que 0004:596 dejó sin medir. El test fija lo que tiene cada uno en los dos cambios de ancho y después de escribir, salvo los emojis de la consola, que leídos celda a celda salen partidos. Arreglarlo pide cambiar el reajuste de libghostty o esperar a otra versión.

**El par no pregunta por el cursor nada más cambiar de tamaño**, sino cuando vuelve a haber actividad: con la consola parada, en 500 ms no había preguntado. Un programa que mire el cursor justo entonces ve el tamaño o el sitio de antes. Es de la consola, y aquí no se puede evitar.

### 11. Un fallo que no es de `tg-term`: el par arranca a veces sordo

Con la máquina muy cargada, algún terminal de Windows nace mal: el anfitrión no manda su saludo (`ESC[1t`, `ESC[c`…), lo que escribe el programa sí sale, y **lo que se teclea no le llega nunca**, ni se entera de un cambio de tamaño. Cerrar funciona. Apareció en los tests de este crate, y se repite solo con `tg-pty`, en una copia desechable:

- **Cómo**: varios procesos con varios hilos. Cada hilo repite: lanzar con `ConptySystem` un `fake-agent` con el guion `raw`, `write hola`, `read x`, `write adios`, `exit 0`; contestar a `ESC[c`; escribir `x` al ver `hola`; y esperar `adios` 15 o 20 segundos. Durante unos 30 segundos, en 24 hilos de CPU.

| A la vez | Arranques | Sordos |
|---|---|---|
| 1 proceso × 16 hilos | 9.970 | 0 |
| 2 × 12 | 8.267 | 0 |
| 4 × 12 | 7.996 | 3 |
| 1 × 96 | 9.283 | 5 |
| 8 × 12, tres veces | 8.175, 8.041 y 7.115 | 14, 24 y 28 |
| 8 × 12, sin `ReleasePseudoConsole` | 7.799 | 8 |
| 8 × 12, con tuberías de `CreatePipe` | 7.496 | 7 |
| 8 × 12, con esas tuberías, sin `ReleasePseudoConsole` y sin job | 7.269 | 8 |

En todos los casos faltaban a la vez el saludo y la tecla. No depende de las tuberías, del job ni de `ReleasePseudoConsole`, que es casi todo lo que pone `tg-pty`; lo que queda es la creación del pseudoterminal y del programa. *[Deducido: es del par, un arranque de `OpenConsole.exe` a medias. No se ha leído su código ni se ha probado sin `tg-pty`.]*

Hace falta tener a la vez bastantes más arranques que hilos de CPU, así que una persona casi no lo verá. Aun así: quien reabra muchos terminales al arrancar la app no debería abrirlos todos de golpe. Y hay una forma de detectarlo, porque el par siempre saluda primero: si lo primero que sale no es `ESC[1t`, ese terminal está sordo. Hacer algo con eso toca a `tg-pty`, y aquí no se ha cambiado nada.

### 12. Los tests

83 en Windows, en unos 3 segundos con cargo-nextest; el más largo dura 2,5. Los de unidad usan un pseudoterminal de mentira y el núcleo de verdad con un espía delante. Los de integración usan `fake-agent` y los shells: pwsh, Windows PowerShell, cmd y Git Bash en Windows, y `/bin/sh` en los otros dos. Los shells van sin perfil ni historial y con las cachés en una carpeta temporal; se comprobó que no cambia ningún archivo de PowerShell ni de bash del usuario.

- **Se escribieron después del código**, no antes. Para compensarlo se probaron 45 errores puestos a propósito en el código: los tests detectan esos 45, dos de ellos porque no acaban, y eso no quiere decir que detecten cualquiera. La revisión probó otros 24 y se escaparon 7: los plazos de serie, los errores de `close`, `kill` y `resize` del pseudoterminal y los pánicos de los dos hilos que avisan al actor. Ahora cada uno tiene su test, y se detectan. Los tests de lo que corrigió la revisión sí se escribieron antes que el arreglo, y se vieron fallar. Con aquellos 45, en la primera vuelta se escaparon algunos más: uno enseñó que sobraba una línea del actor, que ya no está, y dos llevaron a ampliar un test cada uno. Y repetir los tests con la máquina cargada enseñó un fallo de verdad: si el núcleo no podía dar un fotograma, el terminal no se cerraba hasta que pasaba cualquier otra cosa.
- **Con muchas copias de los tests a la vez**, a veces falla alguna por el punto 11: con 10 a la vez, 2 de las últimas 30, con tres terminales sordos entre las dos. Con cargo-nextest y una sola copia no se ha visto nunca.

## Límites

- **Ni Linux ni macOS**: el crate y sus tests pasan clippy para los dos desde Windows, sin enlazar (la receta está en la nota 0003, «paquete P15»). Lo ejecuta por primera vez el CI.
- **No se ha medido de bytes a fotograma** a través de `tg-term`. Es de P19, y el presupuesto está en `docs/plan.md:381`.
- **Con el modo 2026, un trozo da como mucho un fotograma más**, el de la última pantalla entera; de las otras que lleve dentro no se ve ninguna. Las secuencias que abren y cierran la retención se buscan como texto: si las corta justo el final de un trozo, ese fotograma sale en el siguiente; y si un programa las junta siempre con otro modo (`ESC[?2026;25l`), no se reconocen y le pasa lo de antes, que no se ve nada hasta que acabe un trozo sin retención abierta. Un texto suelto que llega en el mismo trozo que una pantalla a medias, sin que se haya cerrado otra antes, espera a que se cierre esa o venza: 150 ms como mucho.
- `lost_events` cuenta los que se tiran por el tope, y no los del título o la campana que se sustituyen por otro más nuevo.
- Si la cola está llena justo al mandar el aviso del tema o del tamaño, la orden da un error aunque el cambio ya está hecho en el núcleo.
- **Mover la pantalla por el historial no se puede todavía**: pide cambiar el trait de `tg-vt` (0004:780). Se puede desde el 2026-12-25: «Decisiones (2026-12-25), mover la pantalla por el historial».

## Lo que tienen que saber los demás

- **El segundo cambio de P16.** El grabador y el filtro van al principio de `Actor::feed`, antes de `core.feed`: por ahí pasan todos los bytes, en orden y en el hilo del terminal, aunque un trozo puede llegar en dos partes (punto 3). Los cambios de tamaño, en `Actor::change_size`. Las opciones, en `OpenSpec`.
- **P18 (`tg-core`).**
  - `next()` da lo siguiente a uno solo: hace falta una tarea por terminal, o pasarle el `Updates` a quien pinta.
  - `TERM`, `COLORTERM` y `LANG` van en el entorno del `SpawnSpec`; aquí no se añade nada.
  - `GlyphWidth::Grapheme` va siempre con `grapheme_clustering: true`, y `resize_pulls_scrollback` es `RESIZE_PULLS_SCROLLBACK`.
  - Que sea genérico sobre `TerminalHost`; sus tests pueden cumplirlo con un anfitrión de mentira, como `tests/otro_anfitrion.rs`. Para llamar a `next()` hay que traer el trait `Updates`. La ruta de `tg-term` en `[workspace.dependencies]` la añade P18: hoy cargo avisaría de que no la usa nadie.
  - El `InProcHost` se suelta desde un hilo que se pueda parar.
- **P19.** Para medir de bytes a fotograma basta darle a `InProcHost` un `PtySystem` propio, que apunte cuándo entrega los bytes, y esperar en `next()`.
- **P22 (la vista).** Se llama a `next()` cuando ya se ha pintado el fotograma anterior: ese es el freno. Al enganchar se pinta el `Frame` que da `attach`; a partir de ahí, `Frame::apply`. Los rangos de `scrollback_text` se calculan con `Frame::lines`.
- **Hito 4.** `OpenSpec`, `TermUpdate`, `Theme`, `ProgramExit`, `InputEvent` y `Error` se serializan. `Updates` es un pedir y recibir, que cabe igual en un canal con otro proceso: `PtyHostClient` pone su propio tipo. Las rutas y las variables que no son texto también viajan, pero solo entre procesos del mismo sistema.

## Decisiones (2026-12-24), segundo cambio

El grabador de sesiones y el filtro de consultas. Lo de esta sección lo decidió un agente por delegación del usuario. No cambia nada de lo de arriba. De la API pública solo cambia `OpenSpec`, que gana dos campos, `record_to` y `hidden_queries`; son nuevos `HiddenQueries` y el módulo `recording`.

### 1. Grabar

- **Se enciende al abrir**, con la carpeta en `OpenSpec::record_to`. Sin ella no se crea ningún hilo ni archivo. Qué carpeta es, y si está encendido, lo decide quien abre: `tg-term` no lee ajustes.
- **Se graba lo que se le da al núcleo, justo antes de dárselo**, no lo que llega del pseudoterminal. Las dos cosas solo se distinguen si se esconde alguna consulta (punto 4), y entonces la reproducción sale bien sin filtrar nada; en el archivo pone cuáles se quitaron. Si el núcleo falla o entra en pánico con un trozo, ese trozo es lo último del archivo.
- **Las respuestas del núcleo y los eventos no van enteros**, solo su cuenta en cada resumen. Al reproducir salen otra vez del núcleo, así que guardarlos no añade nada, y la cuenta basta para saber que han cambiado.
- **Un resumen cada segundo**, si ha pasado algo desde el anterior, y otro al acabarse la salida del programa. Durante una retención del modo 2026 se espera a que acabe: mientras dura, el núcleo repite la pantalla que dio antes, y al reproducir nadie se la habría pedido. Un programa que encadena retenciones no los impide, porque el trozo se parte entre dos, como para un fotograma (punto 3 de la primera parte).
- **La hora de cada cosa es la última que se le dio al núcleo.** Con eso una retención que venció por tiempo vence también al reproducir, sin esperar.
- **La grabación acaba con la salida del programa**, no al cerrar el terminal. Lo que se cambie después, como el tema, no va.

**El archivo lleva todo lo que sale por el terminal**, también lo que el programa repite al teclear, así que puede tener datos privados: contraseñas no, si el programa no las enseña, pero sí nombres, rutas y texto. Está dicho en la documentación de `record_to`. Aparte de eso no lleva lo que se teclea, ni el programa, sus argumentos, su carpeta o su entorno: un test los busca en el archivo. Si el propio programa los escribe, como un shell que pone su ruta en el título, sí están.

**No estorba.** El actor deja cada cosa en una cola y no toca el disco; lo hace un hilo de esa grabación. Se corta, y el terminal sigue igual, si:

| Qué pasa | Lo que dice |
|---|---|
| No se puede crear la carpeta o el archivo, o escribir en él | El error del sistema, sin la ruta |
| Hay más de 16 MiB sin escribir | «el disco va demasiado lento» |
| El archivo pasa de 256 MiB | «ha llegado al tamaño máximo» |
| Al cerrar, lo que falta no se ha escrito en 2 segundos, o en lo que quede del plazo de cierre si es menos | «el disco va demasiado lento» |

Se dice una sola vez, con un evento `TermEvent::Notification` cuyo título es «La grabación se ha cortado», que es por donde llegan ya los avisos a quien mira. Se descartó un campo nuevo en `TermUpdate`: `tg-core` se está escribiendo a la vez sobre esa estructura, y un aviso es lo que es. Lo de antes del corte vale. Los límites no se pueden cambiar desde fuera, porque nadie lo ha pedido.

**Cada terminal, su archivo**: `term-<hora>-<proceso>-<número>.tgrec`, con la hora en milisegundos desde 1970. Se crea solo si no existe, y si existe se prueba el número siguiente: nunca se escribe encima de otro. En Linux y macOS, la carpeta que se crea y el archivo solo los puede abrir su dueño; en Windows tienen los permisos de la carpeta de arriba. No se borra ninguno: eso toca a quien elige la carpeta.

### 2. El archivo

Los números van en binario, con el byte de menos peso delante. Empieza con doce bytes:

| Bytes | Qué |
|---|---|
| 8 | `tgrecord` |
| 4 | La versión del formato: 1. Desde el 2026-12-25 es la 2, con una cosa más en el JSON, `Scroll`: «Decisiones (2026-12-25), mover la pantalla por el historial», punto 3. Y desde ese mismo día, la 3, con la misma forma: cambia lo que cuenta un resumen del cursor, que de serie parpadea (nota 0004, «El cursor de serie parpadea (2026-12-25)», punto 4) |

Detrás van registros, uno tras otro, hasta el final:

| Bytes | Qué |
|---|---|
| 1 | El tipo: 0 es salida del programa y 1 es JSON |
| 8 | La hora: nanosegundos desde que se abrió. Nunca es menor que la anterior |
| 4 | Cuánto ocupa el contenido, que no puede pasar de 256 KiB |
| los que diga | El contenido |
| 8 | La suma de este registro y de todos los anteriores |

El contenido de la salida son los bytes, sin envolver. El JSON es una de estas cosas, con los nombres de los campos que tienen los tipos en el código:

| JSON | Qué |
|---|---|
| `{"Start":{…}}` | El primero, y solo el primero. `system` (como `windows-x86_64`), `size`, `cell_px`, `options`, `input`, `theme` y `hidden_queries` |
| `{"Size":[{"cols":40,"rows":5},{"width":8,"height":16}]}` | Se cambia de tamaño: celdas, y lo que mide una en píxeles |
| `{"Theme":{…}}` | Se cambia de tema: `scheme` y los colores |
| `{"Summary":[a,b,c,d,e,f,g]}` | Un resumen: siete cuentas |
| `"End"` | El último. Si no está, la grabación se cortó |

**La cuenta** es la misma para las sumas y para los resúmenes. Es un número de 64 bits que empieza en `9E3779B97F4A7C15`. Para añadirle una palabra de 64 bits se hace XOR con ella, se multiplica por `D6E8FEB86659FD93` quedándose con los 64 bits bajos, y se hace XOR con el resultado desplazado 32 bits a la derecha. Para añadirle unos bytes se añade primero cuántos son, como una palabra, y después los bytes, de ocho en ocho: cada ocho son una palabra, con el de menos peso delante, y los últimos se completan con ceros. Cambiar una sola palabra cambia siempre el resultado. No es un hash criptográfico: detecta errores, no a quien quiera engañar. No se usa el `Hash` de la biblioteca estándar porque no promete dar lo mismo en otra compilación, y no hacía falta otra dependencia: `serde_json` ya estaba en el workspace.

**La suma** de un registro añade el tipo y la hora, una palabra cada uno, y el contenido, como bytes. No vuelve a empezar en cada uno: así se nota también si falta uno o si están en otro orden.

**Las siete cuentas de un resumen**, cada una desde el principio de la suya:

1. **La pantalla**: los bytes del JSON del tamaño y, por cada fila, una palabra con su número por dos, más uno si sigue en la de debajo. Por cada celda, tres palabras. La primera lleva el carácter en los 21 bits bajos y, encima, los atributos (16 bits), el ancho (3), el subrayado (3), si tiene más de un carácter (1) y si tiene enlace (1); el ancho y el subrayado, con el puesto de su variante en `CellWidth` y en `Underline`, desde 0. La segunda, el color de la letra en los 32 bits bajos y el del fondo en los altos. La tercera, el del subrayado. Un color es 0 si es el de serie, `01000000` más el número si es de la paleta y `02RRGGBB` si va suelto. Detrás, si los tiene, los bytes de su texto entero y los de su enlace.
2. **El cursor**: los bytes de su JSON.
3. **Los modos**: los de una lista con los modos y si hay una retención.
4. **El título**.
5. **Las líneas**: los de una lista con el número de la de arriba y el de la primera y la última que hay.
6. **Los eventos**: los del JSON de cada uno, desde que se abrió.
7. **Las respuestas**, desde que se abrió: por cada registro de salida, los bytes de lo que contestó el núcleo a ese trozo. El que no tuvo respuesta también se añade: son cero bytes, así que es una palabra 0.

**Cambiar cualquiera de estas cosas pide subir la versión**, y con ellas entran los tipos de `tg-vt` que van en JSON: un modo nuevo cambia la tercera cuenta. Un test lleva escrita una grabación entera, letra a letra, con todos los tipos de registro y todos los eventos, y otro, las siete cuentas de una pantalla: fallan si cambia un nombre, un campo o un número, y lo dicen. No pasan por cada valor que puede tener un campo; los de los eventos y los de la regla de entrada los fija `tg-vt` en sus tests. Sus números salieron también de un guion de Perl escrito aparte siguiendo esta descripción. **Quien lee no lo nota solo**: si alguien cambia una opción sin subir la versión, una que falte sale como «la grabación está dañada» y una que sobre se ignora. No hay lectura de versiones viejas: una grabación es para depurar, y se vuelve a hacer.

### 3. Reproducir

`tg_term::recording::replay` recibe de dónde leer y cómo crear el núcleo, y le va dando todo sin mirar el reloj. Devuelve hasta dónde ha llegado (`Progress`), o un `ReplayError` que añade qué ha pasado: no es una grabación, es de otra versión, está cortada, está dañada, el núcleo falla, o **no coinciden** la pantalla, el cursor, los modos, el título, las líneas, los eventos o las respuestas, y entre qué dos momentos. Ninguno de esos textos sale de la sesión: del error del núcleo solo se dice qué se estaba haciendo.

- **Un archivo a medias se reproduce hasta donde llega**, comprobando sus resúmenes, y acaba en `Problem::Cut`. Es lo que queda si la app muere: lo escrito está en el archivo en cuanto el hilo se pone al día.
- **Un archivo dañado no da un pánico ni reserva la memoria que diga**: el contenido de un registro tiene su tope, y una pantalla de más de un millón de celdas se rechaza.
- **Vive en `tg-term`, junto a lo que graba**, y solo necesita un `TerminalBackend`. `vt-suite --sessions` (P12) la puede llamar con cada núcleo si `tg-testkit` pide `tg-term` como dependencia opcional, detrás de su feature `vt-suite`, igual que ya hace con `tg-vt-ghostty`; `tg-term` solo depende de `tg-testkit` para sus tests, y cargo lo admite. Se descartó ponerla en `tg-testkit`: el formato quedaría repartido entre dos crates, o el grabador dependería del de los tests.
- Con otro núcleo, o con otra versión de libghostty, que no coincida dice que los dos no ven lo mismo, no cuál tiene razón.

### 4. Esconder consultas

`OpenSpec::hidden_queries` quita del flujo una o varias de cuatro consultas, para saber qué hace un programa cuando nadie le contesta: el nombre y la versión (`CSI > q`), lo que mide una celda (`CSI 16 t`), `OSC 7501 ; ?` y la de las imágenes de kitty (`APC G` con `a=q`). Con las cuatro apagadas, que es lo normal, no se mira ni se copia nada.

- **Partida por cualquier sitio, se quita igual.** Lo que puede ser una consulta se retiene hasta saberlo, como mucho 512 bytes, y si resulta ser otra cosa pasa entero y en su sitio. Lo que quede retenido al acabarse la salida pasa también.
- **Un informe de estado con `OSC 7501` y una imagen de verdad pasan**: solo se quita lo que pregunta.
- **Si la consulta cortaba algo a medias**, en su lugar se deja `ESC \`, que no hace nada más que cortarlo. Sin eso, un `CSI` sin acabar se comería las letras de detrás.
- Qué formas entiende libghostty se probó en una copia, forma a forma, y el filtro quita las que escribe un programa: con ceros delante, con otros números en la de la versión, con varias `a=` (vale la última), acabadas en BEL o en `ESC \` y una imagen cancelada a medias.
- **Pasan, y el núcleo contesta a alguna**, las que llevan un control o un byte que no es ASCII en medio (en la de las imágenes, entre sus claves), las que empiezan por un control de 8 bits, `a=113` en vez de `a=q` y las que tardan más de 512 bytes en saberse. No se ha visto que ningún programa las escriba así. **Un control de 8 bits entre los datos de una imagen los acaba**, igual que en el núcleo: la consulta se quita y lo de detrás pasa, con `ESC _` delante, porque el núcleo solo entiende ese control dentro de una cadena.
- En Windows, con el par y estas opciones, las cuatro llegan al núcleo: medido con `fake-agent`.

### 5. Lo medido en Windows

En `--release`, con las tres cargas de caudal de `tg-bench` (128 MiB cada una, a 120×40 y con 10.000 líneas de historial), un pseudoterminal de mentira que las da tan deprisa como se leen y alguien pidiendo fotogramas sin parar. La mediana de siete pasadas, dos veces:

| | Mixta | Texto | Pantallas |
|---|---|---|---|
| Antes de este cambio | 187 y 189 MB/s | 353 y 363 | 287 y 292 |
| Sin grabar | 189 y 188 | 363 y 351 | 297 y 294 |
| Grabando | 183 y 179 | 349 y 328 | 274 y 273 |
| Con las cuatro consultas escondidas | 143 y 143 | 275 y 262 | 208 y 205 |

- **Apagado no cuesta nada que se pueda medir.** Grabar, en la tabla, del 3 al 5 % con la carga mixta y hasta un 8 % con las pantallas. Medido otras veces sale más (punto 8): hasta un 9 % con la mixta, un 14 % con el texto y un 16 % con las pantallas.
- **En el disco**, lo que escribe el programa más un 0,04 % con la mixta y un 0,06 % con las pantallas. El principio ocupa unos 7 KB, casi todo la paleta, y cada resumen, unos 200 bytes, así que una sesión quieta no crece. A plena velocidad, los 256 MiB se llenan en segundo y medio; con un agente, que escribe a ratos, dan para muchas horas *[deducido]*.
- Al cerrar, acabar de escribir tardó menos de 1 ms.
- **Esconder consultas cuesta entre una cuarta parte y un tercio del caudal**, porque mira byte a byte. Solo se paga al medir, y no se ha intentado hacerlo más rápido.

### 6. Los tests

Con estos son 118 en Windows (125 con los de la revisión, punto 8), en unos 3 segundos; ninguno de los nuevos llega a uno. Se graba y se reproduce con `fake-agent` en un ConPTY de verdad, con pantallas partidas en trozos, una retención que vence, cambios de tamaño y de tema y 8 MiB seguidos; con 24 sesiones al azar por el actor, y con otras 60 con un reloj que se adelanta, en las que vencen más de sesenta retenciones. Un archivo se corta por cada uno de sus bytes, y se cambian bytes al azar 3.000 veces. El filtro se compara, con entrada al azar, con una versión que lo mira todo de una vez.

- **Se escribieron después del código**, no antes, como en el primer cambio. Para compensarlo se probaron 73 errores puestos a propósito. A la primera se escaparon 10: siete llevaron a añadir o ampliar un test; dos enseñaron que sobraban unas líneas, que ya no están; y **uno sigue escapándose** (la revisión encontró otros, que ya no: punto 8): que se diga que la grabación se ha cortado cuando lo que falla es crear su hilo, que ningún test sabe provocar.
- Sin un fallo en 12 pasadas seguidas de todos los tests, y en otras 30 con seis copias a la vez.

### 7. Límites

- **No se ha ejecutado en Linux ni en macOS**: pasa clippy para los dos desde Windows, sin enlazar. Los permisos del archivo y de la carpeta los mira un test que solo existe allí. Una grabación hecha en un sistema no se ha reproducido todavía en otro: que dé lo mismo se deduce de que la cuenta solo usa enteros y de que el núcleo es el mismo.
- **Un resumen no mira el texto del historial**, solo la numeración de sus líneas. Una diferencia que se fue de la pantalla entre dos resúmenes sin mover nada no se nota.
- **Cuando algo no coincide se sabe entre qué dos resúmenes**, no el byte. Entre ellos pasa un segundo, o más con una retención.
- **Lo escrito no se fuerza al disco.** Que muera la app no pierde lo que ya estaba escrito; un corte de luz puede perder lo último.
- Un disco que no contesta nunca deja vivo el hilo que escribe después de cerrar el terminal, hasta que conteste, y con él lo que hubiera en la cola, que no pasa de 16 MiB. Se ha avisado y no se espera.
- Si a un archivo se le cambia justo la longitud del último registro, puede salir como cortado y no como dañado.
- Si el terminal se abre con más de un millón de celdas, la grabación se hace y no se puede reproducir.
- Si el núcleo entra en pánico al reproducir, se deja pasar: es lo que se está buscando.

### 8. Lo que encontró la revisión (2026-12-25)

Otro agente revisó este cambio y un tercero comprobó y arregló lo que encontró, por la misma delegación del usuario. No había nada grave. Lo de arriba ya está corregido; esto dice qué era.

- **La cola de 16 MiB ocupaba hasta 111.** Cada cosa contaba 128 bytes y ocupaba 864, porque la paleta de 256 colores iba dentro del tipo de todas. Ahora lo grande va aparte y también se cuenta, y no compila si vuelve a no caber en los 128. Con un disco que no contesta y la cola llena, la memoria del proceso sube, según lo que ocupe cada trozo *[medido en Windows, en `--release`]*:

  | Cada cosa | Antes | Ahora |
  |---|---|---|
  | 1 byte | 110,8 MiB | 12,9 |
  | 1.000 bytes | 27,3 | 15,9 |
  | 65.536 bytes | 16,7 | 15,6 |
  | Un cambio de tema | 108,8 | 16,0 |

- **Ningún test notaba un nombre nuevo en el JSON del archivo**, y el punto 2 decía que sí: quien lee y quien escribe cambian a la vez. Ahora hay una grabación entera escrita en un test, que además se reproduce. Se escribió en Windows, así que cuando el CI pase en los cuatro runners dirá también que se reproduce igual en Linux y en macOS.
- **Los cuatro límites del grabador no los fijaba ningún test**, ni que un error al leer se diga como tal, ni que el aviso de un corte se guarde si no hay nadie mirando. Ya los tienen.
- **El aviso del corte podía quedarse sin entregar** si lo que no cabía en la cola era un resumen, hasta que pasara otra cosa en ese terminal. Lo mismo con un fallo del núcleo al hacerlo, si además el disco no contestaba. Ahora se entrega detrás de cada resumen.
- **A esta nota le faltaban detalles para leer el archivo sin mirar el código**: cómo entran en la suma el tipo y la hora, que un trozo sin respuestas también cuenta, y los números del ancho y del subrayado. Comprobado con otro guion de Perl que sigue solo la nota: da las siete sumas y las siete cuentas de la grabación del test.
- **El filtro se llevaba lo que hubiera detrás de un control de 8 bits** entre los datos de una consulta de imagen, y podía tirar una imagen de verdad con un byte raro entre sus claves (punto 4). Comparado con el núcleo en 600.000 entradas al azar con hasta tres bytes raros metidos en cualquier sitio: la misma pantalla, los mismos eventos y las mismas respuestas, menos las de las consultas. Antes de arreglarlo, la revisión vio 42 diferencias en 60.000.
- **El programa con el que se midió el caudal no se guardó**, ni los que se escribieron después para repetirlo: un `PtySystem` que da una carga de `tg-bench` tan deprisa como se lee. Si hay que vigilar lo que cuesta grabar, su sitio es `tg-bench`. Repetido el 2026-12-25 dos veces con el código de antes de la revisión y dos con el de después, por turnos, con 128 MiB, la mediana de siete pasadas y **otro programa ocupando unos dos núcleos**, grabar cuesta:

  | | Mixta | Texto | Pantallas |
  |---|---|---|---|
  | Antes de la revisión | 5 y 9 % | 12 y 6 % | 16 y 15 % |
  | Después | 7 y 7 % | 2 y 4 % | 9 y 9 % |

  Entre pasadas de lo mismo hay hasta una cuarta parte de diferencia, así que de aquí no sale que ahora cueste menos, solo el orden de lo que cuesta. La revisión, en una sola tanda con 64 MiB, midió un 2, un 14 y un 2 %.

De los errores puestos a propósito en lo que se arregló, 25, los tests notan todos. Uno se escapaba al principio y llevó a corregir su test.

## Lo que tienen que saber los demás, después del segundo cambio

- **P18 (`tg-core`).** `OpenSpec` tiene dos campos más: `record_to: None` y `hidden_queries: HiddenQueries::default()` para un terminal normal. El aviso de que una grabación se ha cortado llega como cualquier otra notificación del programa; no se distingue por el tipo, solo por el título. Los ajustes que enciendan el grabador, y borrar las grabaciones viejas, son de quien ponga la carpeta.
- **P12 (`vt-suite --sessions`).** Añadir `tg-term` a `tg-testkit` como dependencia opcional, detrás de `vt-suite`, y llamar a `replay` con cada archivo que acabe en `recording::EXTENSION`. Probado en una copia: compila, enlaza y pasa la comprobación de capas. Las sesiones tienen texto de quien las grabó, así que no van a git.
- **Quien cambie las opciones, la regla de entrada, los modos, los eventos, el cursor o los colores de `tg-vt`** hace fallar uno de los dos tests del formato de `tg-term` (punto 2). No es para copiar lo nuevo sin más: hay que subir `VERSION` en `recording/format.rs`.

## En Linux y macOS (2026-12-25)

Los límites de arriba dicen que ahí no se ha ejecutado nada. Ya no es así: los tests de los dos cambios pasan en los cuatro runners del CI (`macos-15` arm64, `ubuntu-24.04`, `windows-2022` y `windows-2025`) *[ejecuciones 51672051051, commit `4997592`, y 51763921535, commit `503bb7b`]*.

En Linux falló antes un test del segundo cambio, y era del test: que el programa ha acabado y que ya no queda salida son dos avisos distintos, y el primero puede verse antes. Quien quiera mirar todo lo que escribió un programa tiene que esperar a los dos, `TermUpdate::exit` y `TermUpdate::output_ended`. En los tests lo hace `Session::until_end`; en la app, la vista no puede dar por completa la pantalla solo porque haya llegado el primero.

Las medidas de esta nota siguen siendo solo de Windows.

## Decisiones (2026-12-25), mover la pantalla por el historial

Lo que le toca a `tg-term` del cambio previo de P22. Lo de esta sección lo decidió un agente por delegación del usuario. Qué se ve en cada caso, y por qué la posición la guarda el núcleo, está en la nota 0004, «Decisiones (2026-12-25), paquete P22, cambio previo».

1. **`TerminalHost::scroll(id, to)`** mueve la pantalla y vuelve cuando está hecho; el fotograma llega como los demás. Es del terminal y no de quien mira, igual que el tamaño: si dos miran el mismo, se mueven los dos. No tiene implementación por defecto, para que otro anfitrión no se la deje. Moverse a donde ya se está no despierta a nadie.

2. **Escribir vuelve abajo, y lo hace el actor.** El núcleo recibe la entrada solo para codificarla y no sabe si el programa la recibió. Si lo hiciera la vista, cada una tendría que acordarse, y entre la tecla y el movimiento podría colarse un fotograma. Cuenta como escribir pulsar una tecla, tenerla pulsada y pegar, siempre que el programa reciba algo. **No cuentan** soltar la tecla, el ratón, el foco, una tecla que no manda nada ni lo que no cupo en la cola.
    - Se vuelve después de mandar los bytes. Si el núcleo falla al volver, la tecla se da por buena: ya está mandada, y un error diría que no.
    - Quien no ha subido no paga nada: el actor sabe si se ha movido desde la última vez que volvió, y si no, no llama al núcleo.
    - Las respuestas del núcleo a las consultas del programa no son escribir y no mueven nada.

3. **El grabador apunta los movimientos, y el formato pasa a la versión 2.** Los resúmenes llevan las cuentas de lo que se ve, así que sin el movimiento una sesión en la que se subió no coincidiría al reproducirla. Es una cosa más en el JSON de «El archivo», con las tres formas que tiene `Scroll`:

    | JSON | Qué |
    |---|---|
    | `{"Scroll":"Bottom"}` | Vuelve abajo |
    | `{"Scroll":{"To":0}}` | Esa línea pasa a ser la de arriba |
    | `{"Scroll":{"By":-1}}` | Tantas líneas, hacia arriba si es negativo |

    Se apunta antes de moverse, como los trozos de salida: si el núcleo falla, es lo último del archivo. La vuelta abajo al escribir también se apunta. Eso dice en el archivo que en ese momento se tecleó algo, pero no qué. Lo demás del formato no cambia, y las siete cuentas tampoco.

    **Las grabaciones de la versión 1 ya no se leen**, como dice «El archivo»: no hay lectura de versiones viejas. `vt-suite --sessions` falla con ellas diciendo qué versión es. No se sabe de ninguna guardada: la semana de uso no ha empezado. Un test de `tg-testkit` esperaba «de la versión 2, y aquí se lee la 1», con los dos números escritos; ahora los saca de la grabación que hace él mismo.

4. **Los tests** se escribieron a la vez que lo que prueban o antes, y lo que se vio entonces es que no compilaban. Las cuatro sumas nuevas de la grabación escrita letra a letra salieron de un guion de Perl aparte, que sigue esta nota y da también las siete que ya había. De los 15 errores puestos a propósito en este crate se escaparon 4: que tener una tecla pulsada no volviera abajo, que se apuntara un movimiento con el terminal cerrándose, que se apuntara después de hacerlo y que un fallo al volver se dijera como si la tecla no hubiera llegado. Los tres tests que los ven se añadieron o ampliaron entonces. Son 131 en Windows, en 3 a 6 segundos.

## Encoger la pantalla (2026-12-25)

**Al estrechar, las filas de la consola y las del núcleo sí coinciden.** Lo que el punto 10 daba por un límite de libghostty era un error de `tg-vt-ghostty`, ya corregido: sus referencias de numeración sujetaban filas en blanco (nota 0004, «Encoger la pantalla (2026-12-25)»). Con el arreglo, las diez filas son iguales al pasar de 40 columnas a 20, al volver a 60 y después de escribir, y también al quitar filas con la pantalla a medio llenar *[medido contra el par]*. Lo que ese punto decía de un programa que escribe en una fila contada desde arriba ya no pasa.

El test `al_cambiar_el_ancho_los_cursores_quedan_iguales`, que fijaba la diferencia, se llama ahora `al_cambiar_el_ancho_la_consola_y_el_nucleo_quedan_iguales`.

## El texto entre dos celdas (2026-12-25)

`TerminalHost` tiene un método más, `text(id, span)`, con el texto que hay de una celda a otra: lo que se copia al seleccionar con el ratón. Lo saca `TerminalBackend::text` (nota 0004, «El texto entre dos celdas (2026-12-25)»), en el hilo del terminal y en su turno, como `scrollback_text`. Un fallo del núcleo al sacarlo es un error, y uno que se ha cerrado contesta que está cerrado. No hace falta que nadie mire el terminal, y no hace ningún fotograma.

**Límite**: es el texto de cuando se atiende. Si el programa ha borrado o reescrito esas líneas desde que se eligieron, sale lo nuevo.

## Decisiones (2026-12-26), paquete P36

El primer paquete del hito 2 que toca este crate (`docs/plan-hito-2.md`, P36). Lo decidió un agente por delegación del usuario. Son dos cambios: lo que recibe quien lee tarde el estado de un programa, y una forma de enterarse de lo que pasa en un terminal sin ver su pantalla.

### 1. Quien lee tarde acaba sabiendo lo mismo

**El fallo** lo encontró P34 (nota 0015, punto 10). De cada registro de OSC 7501 se guardaba solo lo último, así que con «`a` trabaja», «borra todo» y «la raíz está en reposo» el borrado desaparecía, y `a` seguía trabajando para siempre. No era el único caso: con «trabajando», «terminado» y «en reposo» llegaba solo lo último, y la sesión salía inactiva en vez de lista para revisar.

**La regla** (`src/status.rs`): lo que lee quien llega tarde deja a `StatusTracker` contestando lo mismo que si lo hubiera leído todo en el momento, en las tres cosas que se le pueden preguntar: el estado, con si acabó con un error; si algo trabaja; y si el agente ha llegado a trabajar. Vale también para quien se engancha después de que otro lo haya leído.

- **Se guardan todos los cambios.** Lo que solo repite el estado de un registro, como un porcentaje que avanza, sustituye a lo de antes en su sitio.
- **El tope es de 512 informes** por cada uno que mira y para el siguiente que llegue, el doble de los registros que admite la especificación, y no lo comparte con los avisos: ni un aviso echa a un informe ni al revés. El núcleo rechaza los informes largos (un mensaje de 1.024 bytes pasa y uno de 2.048 no; un título de 96 sí y uno de 256 no) *[medido]*, así que no pasa de 1,3 MiB *[deducido]*.
- **Al llenarse se resume lo de los turnos anteriores**: de lo que hubo antes de que la raíz se parara y volviera a trabajar basta con cómo estaba cada registro, porque al empezar un turno deja de contar lo que quedara por ver. Con esto se sigue sabiendo todo.
- **Si aun así no cabe**, porque en un solo turno ha habido cientos de cambios sin leer, queda cómo está cada registro y, de la raíz, cuatro cosas más: que trabajó, cómo se paró, el último borrado de todo y algo que dijera antes que los hijos que siguen ahí. Sin eso, una raíz que se para, lo borra todo y no vuelve a trabajar parecía no haber trabajado nunca (lo encontró la revisión del paquete).
- **A quien ya había leído algo y no le cabe lo suyo** se le da un borrado de todo, que el programa no ha mandado, y detrás lo que recibiría uno nuevo: sus registros viejos no se le pueden ir quitando de uno en uno, porque puede haber más borrados que sitio. Le pasa también sin ningún turno largo, si cada turno usa nombres nuevos y no lee en cientos de turnos; entonces lo de uno nuevo le llega entero y no pierde nada.

**Lo que puede no coincidir, solo si un turno no cabe entero**:

- que acabó un hijo, y si fue con un error. Lo que diga la raíz de cómo acabó ella sí coincide;
- lo que hicieran los hijos mientras la raíz no contaba nada, porque no lo hace nunca o porque lo acababa de borrar todo. Ahí el turno lo llevan ellos, y puede faltar que han trabajado o que hay algo que revisar;
- que algo ya se había visto, y sale otra vez como «lista para revisar».

**Qué trabaja y qué espera coincide siempre**, menos con más de 255 hijos, que es el tope de la especificación. Cuentan también los que ya acabaron y el agente no ha borrado, y se pierde el que hace más que no cambia: uno que diga cada poco que sigue trabajando no cambia, así que se puede perder antes que otros ya acabados. Se deja así, porque moverlo de sitio cambiaría de turno lo que se repite.

- `lost_events` cuenta solo avisos y marcas de prompt.
- **Nadie más junta eventos**: el filtro solo quita consultas, las colas llevan bytes y órdenes, la grabación cuenta los eventos como salen del núcleo, y `tg-core` pasa las actualizaciones de una en una.
- **Se descartó** arreglar solo el `Clear`, que era lo que pedía el plan: la sesión habría seguido saliendo inactiva después de terminar. Y que `tg-term` llevara la cuenta con `StatusTracker`: el terminal no sabe de agentes. Solo lo usan sus tests.

### 2. Escuchar sin mirar

```rust
fn listen(&self, id: TerminalId) -> impl Future<Output = Result<Self::Updates>> + Send;
```

Da unas `Updates` como las de `attach`, con `frame` siempre en `None`. Lleva lo demás: eventos, `lost_events`, `lost_replies`, `exit`, `output_ended`, `failure` y `ended`. No tiene implementación por defecto: otro anfitrión no compila sin ella.

- **Cero fotogramas.** El núcleo solo se copia y se compara si espera alguien que mira. Lo cuenta un test en el núcleo, no en lo que llega: 100 MiB de salida con un oyente esperando, 0 fotogramas, y uno cuando después alguien se pone a mirar. Tampoco se parten los trozos del modo 2026, que solo sirve para enseñar una pantalla entera.
- **Las tres excepciones son las de siempre, y no son por escuchar**: cambiar el tamaño y cambiar el tema miran los modos en un fotograma, y una grabación hace uno por segundo. Las dice también la documentación de `listen`.
- **Al engancharse se recibe cómo está el terminal**, y no lo que pasó antes (avisos, campana, marcas). Eso sigue siendo del primero que mire: que alguien escuche no se lo quita.
- **El título no llega**, ni el de antes ni los cambios. Para el estado no hace falta; un programa que lo anima despertaría a quien escucha varias veces por segundo para nada; y lo que no llega no se puede guardar por descuido, que del título de un agente no se guarda nada. Quien lo enseña lo tiene en `Frame::title`. La carpeta sí llega: cambia poco.
- **A un terminal que nadie mira no le cambia nada**: contesta a las consultas, la retención del modo 2026 vence sola, y se sabe cuándo acaba el programa. Un oyente lento no frena a nadie, y tiene los topes de cualquiera.
- **A uno que se está cerrando no se le puede escuchar**, igual que no se puede mirar.
- **Se descartó** otro tipo de actualización sin el campo `frame`: habría dos traits casi iguales, y `tg-sessions` y los anfitriones de mentira tendrían que cumplir los dos.

### 3. Lo que tienen que saber los demás

- **P40.** Enganchar el oyente después de `open` no pierde nada del estado. `has_worked` se puede creer también cuando ha habido que resumir, si el agente cuenta la raíz, como hacen Codex y opencode *[leído]* y se supone de Claude Code; con uno que solo cuente de los hijos, un «no» puede ser falso si nadie ha leído cientos de cambios. **De cada actualización se leen primero los eventos y después la salida**, porque con el proceso acabado `StatusTracker` no hace caso de más informes. La salida puede llegar antes que lo último que escribió el programa: para quedarse con el `has_worked` definitivo, lo seguro es esperar también a `output_ended`, pero no sin plazo, porque si algo sigue usando el terminal no llega.
- **P41.** `tg-core` engancha a cada suscriptor a todos los terminales, también a los que no se ven (`crates/core/tg-core/src/engine.rs`, `subscribe` y `open`). Con la app abierta, una sesión tapada sigue haciendo fotogramas, al ritmo al que lee la interfaz, aunque el gestor solo escuche: lo que se ahorra aquí es el fotograma de más del gestor. Si se quiere quitar también ese, `tg-core` tiene que dejar de mirar los que no se ven. Entonces la pestaña se quedaría sin título, porque sale del fotograma, y habría que darlo aquí; la carpeta sí llegaría.
- **Hito 4.** `listen` es lo mismo que `attach` sin la pantalla, y se serializa igual.

### 4. Medido, y sin comprobar

En Windows, con otro agente compilando a la vez:

- **Los tests**: 154 en `tg-term`, 22 más, en 3 a 4 s. El de los 100 MiB tarda 1,6 s, y el de las secuencias al azar, 1,5: son 600, con las semillas fijas, leídas de golpe, a trozos y una a una, con el usuario mirando a ratos y con un tope de 64 para que haya que resumir a menudo. Con el código final pasaron en una copia otras 19.400, y 57 de las de un turno que no cabe. Las de un agente que siempre cuenta la raíz son 200, con un tope de 40 y sin repetir ningún identificador, y tardan poco más de 1 s; otras 19.600 pasaron en la copia.
- **El orden**: el test del `Clear` se escribió antes que el arreglo y se vio fallar, y los de escuchar, antes que el método. Los demás del punto 1, a la vez que el código.
- **49 cambios a propósito** en una copia, y con cada uno falla al menos un test. En la primera ronda se escaparon 13: uno enseñó que sobraba una comparación, varios llevaron a cortar por turnos de una forma más simple, y los demás tienen ahora su test. **La revisión del paquete** hizo otros, y con cuatro no fallaba nada: que al hacer sitio a los informes se perdieran los avisos, que lo perdido con alguien mirando se le contara al siguiente, y que a quien escucha le llegara lo que se perdió antes. Ya tienen test. De los 21 que se probaron al corregirla vivió uno, y tiene también el suyo.
- **El camino caliente**: por cada trozo cambia solo quién cuenta como que espera un fotograma; lo demás, solo si hay eventos. La latencia en medio de una inundación, que es sobre todo caudal, no cambia: 6,14 ms de mediana y 6,18 antes, en ocho pasadas por turnos (percentil 50 de `latency-echo-own-flood`). Las otras de latencia bailan más de lo que se quiere medir.
- **Un trozo de 64 KiB lleno de informes** de 2.299 registros distintos cuesta unos 6 ms juntarlo, y 1,3 lo que tarda el núcleo en leerlo. Con campanas por medio costaba más, porque cada informe se compara con todo lo que hay: 25 ms con un informe cada diez campanas y 37 con uno cada cuarenta. Ahora lo que no son informes se recorta también por el camino, y son 10 y 8,5 (medianas, en release, con uno que mira y otro que está por llegar, y con otro agente compilando a la vez). No lo escribe ningún programa que se conozca.
- **`cargo xtask bench --quick` no se ha pasado**: contar instrucciones pide Linux. Los benchmarks que se cuentan le dan los bytes al núcleo sin pasar por `tg-term`, así que no deberían cambiar *[deducido]*.
- **En Linux y macOS no se ha ejecutado nada.** Clippy pasa para los dos con la receta de la nota 0003 (paquete P15), sin bajar nada.
- **Ningún agente de verdad** ha pasado por aquí. Es de P38.

## Decisiones (2026-12-28), paquete P55

El primer paquete del hito 3 que toca este crate (`docs/plan-hito-3.md`, P55). Lo decidió un agente por delegación del usuario. `TerminalHost` gana cuatro métodos para escribirle a un agente algo que el usuario no está tecleando: pegar un texto solo si el programa sabe que es un pegado, y pulsar Intro solo si en ese instante se sigue viendo y nadie ha tecleado. **Ante la duda, no se escribe y no se pulsa.**

### 1. Los métodos

```rust
fn paste_framed(&self, id: TerminalId, parts: Vec<String>, sign: String) -> impl Future<Output = Result<Pasted>> + Send;
fn since(&self, id: TerminalId, paste: PasteId) -> impl Future<Output = Result<Since>> + Send;
fn submit(&self, id: TerminalId, paste: PasteId) -> impl Future<Output = Result<Submitted>> + Send;
fn mark_typed(&self, id: TerminalId) -> impl Future<Output = Result<()>> + Send;

enum Pasted { Done { paste: PasteId, typed_before: bool }, NoBrackets, Repainting, Ended }
struct Since { seen: bool, typed: TypedSince }
enum TypedSince { Nothing, Enter, More }
enum Submitted { Pressed, Typed, Busy, NotSeen }
```

Lo que cambia respecto a lo que proponía el plan:

| Cambia | Por qué |
|---|---|
| `since` y `submit` reciben un `PasteId`, y no el `Pasted` | Que no se haya pegado es una respuesta normal, con su motivo, y entonces no hay nada por lo que preguntar. El número no se repite en todo el anfitrión: ni el de otro terminal ni el de un pegado anterior valen, y dan un error que lo dice |
| No sale cuántas veces estaba la señal en la pantalla | No lo necesita nadie: la cuenta y la señal se quedan en el hilo del terminal, que es quien compara |
| `submit` tampoco pulsa si ya había algo tecleado antes de pegar | El plan se lo dejaba a quien llama. Si se le olvida, se mandaría la frase a medias del usuario |
| Ni si lo último que ha dicho la raíz es que trabaja o que espera algo (`Busy`) | **No decide por el estado de la sesión, que es de P59**, que lo mira antes y con todo delante. Pero entre que lo mira y que llega la orden puede cambiar, y el único que lo ve en su orden es este hilo |

- **Menos con `Done`, no le ha llegado ni un byte; menos con `Pressed`, no se ha pulsado nada.** Un error tampoco deja nada escrito: se mira todo antes, y se escribe de una sola vez en una cola que se lo queda entero o no se queda nada.
- **Un pegado no se manda dos veces.** El Intro de `submit` cuenta como tecleado, y otro `submit` contesta `Typed`.
- Son datos, y van y vuelven por JSON. Ninguno lleva el texto, la señal ni nada de la pantalla, así que tampoco sale en un `Debug`; los errores tampoco lo llevan. En la grabación no hay nada de esto, salvo lo que el programa repita.

### 2. Se decide con todo lo que haya llegado

Las órdenes van por delante de lo que el programa ha escrito y espera su turno (punto 1 de la primera sección). Para estas tres no vale: lo que falte por procesar puede ser un menú, o que acaba de quitar los corchetes. Antes de decidir, el actor procesa todo lo que haya en la cola, que es 1 MiB y poco más como mucho. Un test lo comprueba con el menú ya leído y sin procesar.

**Un Intro del usuario también espera a eso**, sin Mayús, Ctrl ni Alt: es la única tecla con la que lo tecleado puede darse después por mandado. Si el programa ya había dicho que trabaja y ese aviso se apuntaba detrás del Intro, parecía que trabajaba por él, y una frase que podía estar en cola se daba por mandada: el lote siguiente se habría mandado con ella. Lo encontró la revisión, y tiene su test. Las demás teclas, como Ctrl+C, siguen yendo por delante de los datos: con ellas, el orden solo puede hacer que salga que hay algo.

**Si el programa tiene pedidos los corchetes** se mira en los bytes que se van a escribir y no en los modos: cada trozo tiene que ser un pegado entero, con sus corchetes y sin ningún Escape dentro. Así no hay dos sitios que puedan decir cosas distintas.

**Todos los caracteres de control se cambian aquí por espacios**, menos el salto de línea y el tabulador. El plan daba por hecho que ya lo hacía el núcleo, y **no lo hace con todos** *[medido]*: libghostty cambia Escape, Supr y otros catorce, como Ctrl+C, y deja pasar el retorno de carro, la campana y otros trece, y los 32 de 8 bits, uno de los cuales (U+009B) también empieza una secuencia. ConPTY entrega tal cual los que se han probado, dentro de los corchetes *[medido con `fake-agent`]*. Un programa que hace caso de los corchetes no tendría que notarlo, pero un comentario puede citar una línea que escribió un agente, y no cuesta nada. Lo que pega el usuario por `input` sigue como estaba.

### 3. La señal

`Since::seen` es que está en la pantalla más veces que antes de pegar. Lo cuenta `TerminalBackend::text` sobre las filas de la pantalla del programa: da cada celda una vez y junta las que partió el ajuste automático, así que ahí se encuentra. Si la parte el propio programa, no.

| Qué pasa | Qué se hace |
|---|---|
| Se sube por el historial | No se ve hasta que se vuelve abajo: moverle la pantalla a quien está leyendo, para pulsar un Intro que no ve, es lo contrario de lo que se quiere. Al pegar sí se vuelve, como al teclear |
| Pasa a la otra pantalla, la principal o la alternativa | No vale la cuenta. Al volver a la suya, sí |
| Cambia el tamaño | No se ve nunca más, aunque se vuelva al de antes: al recolocarse las líneas puede asomar la señal de otro pegado que no se había contado. Cambiar solo lo que mide una celda no cuenta |
| Está a medias de pintar (modo 2026) | Al preguntar, no se ve. Al pegar no se pega (`Repainting`): la cuenta podría salir de menos, y una señal vieja pasaría por nueva. Dura 150 ms como mucho |
| La pantalla se pinta otra vez sin las de antes | No se ve si no hay más que al pegar. Se pierde el Intro, no la seguridad |
| La señal viene en blanco | Se pega, y no se ve nunca: es para un agente que no enseña nada que buscar |

### 4. Tecleado y sin mandar

Una máquina pequeña y aparte (`src/typing.rs`), con sus tablas de tests. Sigue la regla de «Los pasos» del plan, y donde el plan no lo dice:

- **Qué cuenta**: lo que recibe el programa. Una tecla que no manda nada, o que no cupo, no.
- **El ratón, si el programa lo pide**: pulsar, soltar y arrastrar cuentan. Pasar por encima, no: hay programas que lo piden siempre, y habría algo tecleado siempre. La rueda no deja nada en el cuadro, y leer lo que ha hecho el agente es lo que se hace antes de comentarlo; pero desde un pegado sí cuenta como «algo más», porque puede mover lo que un Intro acepta. Los programas que quieren flechas en lugar de la rueda las reciben como teclas, y cuentan.
- **«Detrás de una `\`»** es que pueda haber una justo delante del cursor. Escribir algo detrás la aparta; borrar, moverse o una mención pueden devolver el cursor a su lado, y entonces se da por que está.
- **«Se pone a trabajar»** es que la raíz pase de otra cosa a trabajando. Que lo repita, o que lo diga un hijo, no.
- **Contestar a un permiso también acaba en un Intro y en que trabaja**, y no es mandar un mensaje. Si al preguntar ya había una frase a medias, sigue ahí, y el Intro de la respuesta no la quita. Si no la había, contestar con un Intro, con flechas o cifras antes o sin ellas, no deja nada: si no, después de cada permiso el lote siguiente lo tendría que mandar el usuario. Con una letra o una cifra sola, sin Intro, sí queda que hay algo (punto 7).
- **Un Intro justo antes de que diga que pregunta algo** pudo ser para esa pregunta, que ya se veía. Se da por que la frase sigue ahí.

**`TypedSince` se para cuando el lote está mandado**: si solo se ha pulsado un Intro y el programa dice después que trabaja, lo que se teclee luego es otra cosa y ya no cuenta. Sin esto, P59 vería «algo más» si el usuario empieza la frase siguiente antes de que le dé tiempo a preguntar.

### 5. Lo que se corta a medias

| Qué pasa | Qué se hace |
|---|---|
| El programa quita los corchetes antes de pegar | No se escribe nada (`NoBrackets`) |
| Los quita después | El pegado ya va entero y con sus corchetes. No se pulsa Intro mientras no los tenga pedidos. Si los vuelve a pedir y la señal sigue a la vista, sí |
| No lee, y el pegado se queda en la cola | Se dará por pegado, y la señal no sale: no se pulsa |
| La cola está llena | Error, y no se ha escrito nada. El pegado de antes, si lo había, sigue valiendo |
| Acaba | `Ended` al pegar, y `NotSeen` al pulsar, aunque la señal siga en la pantalla |
| Falla el núcleo al leer la pantalla | Error, y no se ha escrito nada |

### 6. Lo que tienen que saber los demás

- **P56 y P57.** La señal tiene que salir cuando el programa ha recibido el pegado **entero**, y caber en una línea. Cada trozo que no esté vacío es un pegado aparte: con el primero, que es corto, no tiene que salir, o se daría por visto el lote sin haber llegado.
- **P59.** Con `Repainting` se puede volver a pedir enseguida. `since` puede contestar que no se ve en mitad de un repintado: el medio segundo seguido empieza de nuevo, y para eso están los 5 segundos. Después de que el agente diga que trabaja se le pregunta a `since`: `Enter` es que el lote está mandado, y `More`, que no se sabe. Los hijos que trabajan o esperan algo no los mira nadie aquí.
- **P60 y las vistas.** **Mandar un lote no puede cambiar el tamaño del terminal**, ni en el momento ni justo antes: si al pulsar «Mandar» se abre o se cierra un panel a su lado, no se pulsará Intro nunca.
- **P75.** `mark_typed` se llama antes de mandar la mención.
- **Hito 4.** Los números de los pegados los reparte el anfitrión y valen mientras viva.

### 7. Límites

- **Lo que el programa esté pintando y no haya llegado todavía no se puede ver.** Es lo que el plan llama la tecla que ya va de camino. Lo mismo con lo que diga de su estado: si ya trabaja y no ha llegado, un Intro pulsado justo entonces se dará por mandado.
- **Contestar a un permiso con una sola letra o cifra deja algo sin mandar** *[medido]*, y es una forma normal de contestar (en Codex, `a`, `d` o `c`). El lote siguiente se pega y lo manda el usuario, hasta que mande otro mensaje. Es la regla del plan, que solo se fía de un Intro, y es el lado seguro: esa letra puede ser también lo primero de un texto, o haber caído en el cuadro si la pregunta se cerró sola. Si en P61 molesta, se puede dar por respuesta una única letra pulsada mientras pregunta, sin nada antes ni después; eso cambia la regla, así que va con su decisión. Hay un test que dice cómo es hoy.
- **Una señal vieja que no estaba en la pantalla al pegar y aparece después cuenta como nueva**, si no ha cambiado el tamaño ni la pantalla: por ejemplo, si el programa repinta entera su conversación, o si se pega mientras se recoloca tras un cambio de tamaño.
- **Que un programa quite los corchetes y los vuelva a pedir entre dos miradas no se nota.** Vale lo de ese instante. Saberlo pediría un fotograma por cada trozo de salida, o buscar la secuencia en los bytes.
- **Después de interrumpir al agente**, o de teclear mientras trabaja, el lote siguiente se pega y lo manda el usuario, hasta que mande otro mensaje. Lo mismo con un agente que no cuente nada de la raíz.
- **Un menú que abra el usuario con un Intro, y un agente que se ponga a trabajar solo justo detrás**, dejan la cuenta en que no hay nada. Lo que lo para entonces es la señal, que con un menú delante no debería verse *[deducido; lo mira P61]*.
- Preguntar por un pegado pide un fotograma si ha cambiado algo, también si nadie mira el terminal. Lo dice la documentación de `listen`.

### 8. Medido, y sin comprobar

En Windows, con otras compilaciones a la vez:

- **16 y 64 KiB llegan byte a byte** a `fake-agent` a través de ConPTY, con tildes, letras de dos columnas, emojis compuestos, tabuladores y líneas de más de 120 columnas. Los dos, con el recorrido entero hasta el Intro, en 0,4 s. En los otros sistemas lo hará por primera vez el CI.
- **Los tests**: 197 en `tg-term` con el que lo usa desde fuera, 43 más, en unos 4 s; los nuevos tardan 0,4 entre todos. Se escribieron antes que el código, con los métodos dando un error, y se vieron fallar; no los de lo que se decidió después: los caracteres de control, la señal en blanco y lo que añadió el punto siguiente.
- **79 errores puestos a propósito** en una copia. En la primera ronda se escaparon 13. Dos enseñaron que sobraba una comparación, que ya no está. Los demás tienen ahora su test, y los que importaban eran que se cuente una línea del historial de más, que `since` no se ponga al día, que se procese solo el primer trozo de los que esperan, y que al sacarlo todo de la cola no se avise al lector, que se quedaría parado para siempre. En la segunda, con 78, se escapó otra vez el último, porque su test dependía de quién llegara antes; está corregido. En la última pasada, con cada uno falló al menos un test.
- **La revisión del paquete** puso otros 49 y se escaparon tres. Que al ponerse al día no se le dijera la hora al núcleo se notaba solo a veces, porque el actor podía despertarse antes a vencer la retención: ahora la retención vence con el actor parado, y con ese error el test falla las diez veces que se ha repetido. Y que un atajo con Ctrl, o con la tecla de Windows, contara como escribir su letra, que solo se probaba con Alt. Al corregirla se probaron 10 más, y vivió uno, que era una comparación repetida: se ha reordenado para que no lo esté.
- **Ponerse al día cuesta poco**: es 1 MiB y dos trozos como mucho, y a la velocidad medida en la primera parte de esta nota son de 3 a 6 ms *[deducido]*. Con el programa parado no hay nada que procesar. Es también lo que puede esperar un Intro. Un test cuenta que preguntar sin que haya cambiado nada no hace ningún fotograma.
- **En Linux y macOS no se ha ejecutado nada.** Clippy pasa para los dos con la receta de la nota 0003 (paquete P15), sin bajar nada.
- **Ningún agente de verdad** ha pasado por aquí: qué enseña cada uno, y qué hace con un Intro, es de P61.
