# Plan detallado del hito 2: sesiones de agentes

Escrito el 2026-12-26 por un agente, por delegación del usuario. Detalla «Hito 2» de `docs/plan.md` (`:305-309`). Lo que decide este plan lo decidió un agente: el usuario puede cambiar cualquier punto, y quien trabaje en el hito 2 lo sigue mientras no lo haga.

Parte de `docs/plan.md`, de `docs/plan-hito-1.md`, de `AGENTS.md`, de las notas de `docs/decisions/`, de `docs/identidad-visual.md`, de `docs/research/hallazgos-y-fuentes.md` y del código en el commit `6d90882`. Una cita `0003:322` es la línea 322 de la nota `docs/decisions/0003-*.md`; las demás llevan el nombre del archivo. Las citas de código valen para ese commit.

Marcas que lleva lo que no es una regla:

- *[medido]*: hay un dato, y se dice de dónde sale.
- *[leído]*: lo dice un documento o un código, y se cita. Lo de internet lleva su dirección; se leyó el 2026-12-26 y puede cambiar.
- *[deducido]*: razonado a partir de lo anterior, o conocimiento general. Nadie lo ha comprobado aquí.
- *[decidido aquí]*: lo decide este plan, con el motivo al lado.

Al escribirlo no se ha lanzado ningún agente ni se ha leído ningún archivo suyo. Todo lo que se dice de Claude Code, Codex y opencode sale de su documentación, de su código público o de lo que ya midieron las notas.

## Resumen

- **Qué se podrá hacer al acabar**: abrir una sesión de Claude Code, Codex u opencode en su propia copia de trabajo del repositorio (un *worktree* de git), tener varias a la vez, ver en una barra cuál trabaja, cuál espera una respuesta y cuál ha terminado, recibir un aviso del sistema, y cerrar la app y encontrarlas al volver.
- **21 paquetes en cuatro fases**, numerados a continuación de los del hito 1: del P31 al P51. Uno es condicional (P49).
- **Una buena noticia que simplifica el hito**: los tres agentes cuentan ya su estado con el mismo protocolo, OSC 7501, y el núcleo de Termigod ya lo entiende. No hace falta adivinar nada leyendo la pantalla.
- **Tres cosas que el plan general daba por hechas y no lo son**: git no crea un worktree cuya carpeta pase de 215 caracteres en Windows; Codex y opencode comparten un servidor entre sesiones, que choca con cerrar cada una entera; y mirar el estado de git mientras un agente escribe puede hacer que le falle la escritura.
- **Licencias nuevas: ninguna.** Los avisos del sistema ya los trae GPUI, y `gix` se queda fuera.
- **Lo que frena no es escribir el código**: eran los minutos del CI, porque los incluidos de un repositorio privado no bastaban, hasta que el repositorio se hizo público el 2026-12-27; y es el permiso para probar con los agentes de verdad. Nada de eso impide empezar.
- **Estimación**: de 33 a 55 días con la medida del hito 1, que al ritmo real de aquel son de una a dos semanas de trabajo de agentes, más la semana de uso y las esperas *[deducido]*.

## Criterios de salida

Los cuatro primeros son los de `docs/plan.md:309`. Los demás salen de `docs/identidad-visual.md`, de `AGENTS.md` y de `docs/plan.md:419`.

| # | Criterio | Cómo se comprueba | Qué falta para poder comprobarlo |
|---|---|---|---|
| 1 | Tres sesiones en paralelo en tres worktrees | (a) Un test de `tg-core` abre tres con `fake-agent`, en un repositorio temporal: tres carpetas y tres ramas distintas, cada una con su estado, y lo que escribe una no aparece en las otras. En los cuatro runners. (b) En esta máquina, con la app y al menos dos agentes de verdad (P50) | (a) pasa en los cuatro runners *[ejecución 52177549947, commit `5987e13`]*. (b), hecho con `fake-agent` el 2026-12-28 (nota 0017, punto 24); con agentes de verdad, el permiso del punto 2 de «Lo que es del usuario» |
| 2 | Matar y relanzar la app las restaura | (a) Un test lanza el núcleo en otro proceso, lo mata sin avisar con tres sesiones en marcha, arranca otro sobre los mismos datos y comprueba que están las tres, en su carpeta y su rama, y que cada `fake-agent` ha recibido los argumentos de reanudar. (b) Con la app: `Stop-Process -Force` y volver a abrir (P50) | Nada: (a) pasa en los cuatro runners *[ejecución 52177549947, commit `5987e13`]*, y (b) se hizo el 2026-12-28 (nota 0017, punto 24) |
| 3 | Un worktree con una ruta de 300 caracteres en Windows funciona o falla con un aviso claro | Son dos casos, porque git los trata distinto (ver «Rutas largas»). Si los 300 son los de la **carpeta** del worktree, Termigod lo dice antes de tocar el disco, con el máximo y qué cambiar. Si son los de un **archivo** de dentro, el worktree se crea, el archivo está en el disco y se avisa. Tests de `tg-worktree` en los dos runners de Windows | Nada: P32 y P33, y los dos runners de Windows en verde *[ejecución 52136246653]* |
| 4 | La batería de `fake-agent` pasa en los tres sistemas | Los guiones de P42, en `cargo nextest run -p tg-core`, en los cuatro runners | Nada: pasa en los cuatro runners *[ejecución 52177549947, commit `5987e13`]* |
| 5 | El estado que se ve es el que dice el agente | Una tabla de P38 con lo que contó cada agente de verdad en cada momento, al lado de lo que enseñó la barra | El permiso del punto 2 |
| 6 | Un aviso del sistema llega cuando una sesión necesita respuesta con la app sin foco, y al pulsarlo se va a esa sesión | Un test con la plataforma de mentira de GPUI, y una vez a mano en Windows (P50) | El test pasa. El 2026-12-28 Windows recibió el aviso, con sus textos, y lo quitó al ir a la sesión (nota 0017, punto 24). Falta verlo en la pantalla y pulsarlo |
| 7 | La barra no gasta en reposo | Con una sesión en «trabajando» que no escribe nada: como mucho 2 renders por segundo con la ventana activa, y 0 sin foco (`docs/identidad-visual.md:392`). Y se apunta lo que sube la CPU, que hasta ahora es una estimación (`:397`) | Nada: 2 renders por segundo delante y 0 detrás, y la CPU, en la nota 0017, punto 25 (2026-12-28) |
| 8 | Termigod no lee ni escribe nada de los agentes | Un test ejecuta la batería con una carpeta de usuario de mentira, con archivos trampa donde guardan lo suyo los tres agentes, y comprueba que no ha cambiado ninguno ni ha aparecido otro. Que no se **leen** no lo ve un test: lo mira la revisión de cada paquete, buscando esas rutas en el código | Nada: pasa en los cuatro runners, en todas las pruebas de sesiones de `tg-core` *[ejecución 52177549947, commit `5987e13`]* |
| 9 | `cargo xtask check`, `vt-suite` y `bench --quick`, en verde | CI en los cuatro runners. Ninguna cuenta de instrucciones sube más de un 2 % sin decirlo | Nada: en verde en los cuatro, ya con GPUI 0.3.0 *[ejecución 52348339672, commit `98b9ebf`]* |
| 10 | El usuario ha visto lo nuevo pintado | La app, en los dos modos: los puntos 4 y 5 de `docs/identidad-visual.md:524-534`, y las propuestas de este hito, que están en el punto 5 de «Lo que es del usuario» | Que la mire: está todo pintado |
| 11 | Una semana de uso propio en Windows, con sesiones | Lo hace el usuario (`docs/plan.md:419`). Los fallos se arreglan o se apuntan con su causa antes de cerrar | Todo lo anterior |

## Lo que se sabe de cada agente

### Qué señal de estado da cada uno

Los tres usan OSC 7501, el «Program Status Protocol»: una secuencia de escape con la que un programa le dice al terminal si está en reposo, trabajando, parado a la espera del usuario, terminado o con un error. La especificación, versión 0.4 del 2026-10-10, está en https://www.superlogical.com/rex/docs/build/program-status *[leído]*.

| | Claude Code | Codex | opencode |
|---|---|---|---|
| Versión publicada el 2026-12-26 | 2.1.358 | 0.180.0 | 2.6.7 |
| **OSC 7501, desde** | 2.1.295 | 0.163.0, del 2026-10-15; la 0.162.0 no lo tiene | 2.1.0; la 2.0.32 no lo tiene (corregido en P35) |
| Qué estados da | Trabajando, esperando y terminado. Pregunta antes si el terminal lo entiende | Los cinco, con el motivo de la espera: permiso, pregunta o inicio de sesión. No pregunta: lo manda | Esperando y trabajando. **«Terminado» y «error», solo con su opción experimental `terminal-results`**, que viene apagada |
| Registros hijos | Órdenes en segundo plano, monitores y tareas MCP | Los diálogos del arranque, como `startup/trust` | Uno por cada conversación visitada en ese terminal |
| Avisos (OSC 9, 777, campana) | En un terminal que no conoce, **nada** | OSC 9 si conoce el terminal; si no, la campana | Avisa cuando el terminal no tiene el foco |
| Título | Le quita la marca de estado si el terminal entiende OSC 7501 | Pone un indicador mientras trabaja, según Sikemux | Sin mirar |
| Fuente | https://code.claude.com/docs/en/terminal-config.md y el `CHANGELOG.md` de `anthropics/claude-code` | `codex-rs/tui/src/terminal_program_status.rs`, `terminal_capabilities.rs:582-610` y `notifications/mod.rs` de `openai/codex`, etiqueta `rust-v0.180.0` | `packages/tui/src/context/program-status.ts`, `packages/tui/src/context/session-tabs.tsx:202-224` y `services/site/src/docs/content/cli/config.mdx:196-202` de `anomalyco/opencode`, etiqueta `v2.6.7`. Es el de TypeScript, que es el que se publica: el de Rust (`packages/cli-rs`) dice en su `README.md` que todavía no |

Lo que ya está comprobado en Termigod: Claude Code 2.1.346 pregunta por OSC 7501, el núcleo se lo contesta, y sin esa respuesta deja de contar su estado *[medido, 0003:626]*. Y los estados llegan enteros a través del par de ConPTY empaquetado, igual que OSC 9 y el título *[medido con `fake-agent`, `crates/core/tg-term/src/tests/real/programs.rs:249-285`]*.

Lo que **no** se sabe, porque pide lanzarlos y mandarles un mensaje: cuándo pasa cada uno de «terminado» a «en reposo»; qué cuenta mientras enseña el diálogo de confianza (el `CHANGELOG.md` de Claude Code dice que una versión reciente ya lo da como espera); qué dice al interrumpirlo; y si Codex y opencode funcionan bien en nuestro terminal, donde no se han lanzado nunca. Todo eso es de P38.

### Cómo se reanuda cada uno

| | Claude Code | Codex | opencode |
|---|---|---|---|
| La última de esta carpeta | `claude --continue` | `codex resume --last`, que filtra por la carpeta actual | `opencode --continue`, que filtra por la carpeta actual (corregido en P35: `packages/tui/src/app.tsx:731-770`) |
| Una concreta | `claude --resume ID`, desde cualquier carpeta | `codex resume ID` | `opencode --session ID` |
| ¿Puede Termigod elegir el identificador al empezar? | Sí: `claude --session-id UUID` | No se ha visto cómo | Sí, según su ayuda: «Session ID to continue, or to create if it does not exist». Tiene que empezar por `ses` (`packages/schema/src/session-id.ts:5`) |
| Si no la encuentra | «No conversation found with session ID», y acaba | «No saved session found with ID», según Paneflow. Con `--last`, empieza otra (`codex-rs/tui/src/lib.rs:1859-1862`) | Empieza otra, con los dos argumentos |
| Ojo | `/clear` empieza otra conversación con otro identificador: la que Termigod eligió al principio puede no ser la última | | |
| Fuente | https://code.claude.com/docs/en/cli-reference.md y https://code.claude.com/docs/en/sessions.md | `codex-rs/cli/src/main.rs:360-383` y `codex-rs/tui/src/lib.rs:1830-1835`, misma etiqueta; `reference/paneflow/runtimes/codex/runtime.toml` | `packages/cli/src/commands/commands.ts:15-20` y `:82-91`, misma etiqueta |

Todo lo de esta tabla es *[leído]*. **Reanudar no manda ningún mensaje**, así que no debería gastar nada *[deducido]*. Los permisos con los que estaba sí los recupera Claude Code *[leído, `sessions.md`]*.

### Cómo se detecta cada uno

Solo su binario y su versión (`AGENTS.md:97`). Se busca el archivo en el `PATH`, sin la carpeta actual, como ya hace `tg-core` con los shells (`crates/core/tg-core/src/env.rs:34-38`), y se le pregunta `--version`, con un plazo. La versión escrita dentro del archivo no sirve aquí: `tg-core` no lee programas de más de 16 MiB (`crates/core/tg-core/src/shells.rs:127-137`), y estos pueden pasar de ahí *[deducido]*.

En Windows, `claude` y `codex` pueden ser archivos `.exe`; opencode no se ha probado. Un agente instalado con npm en Windows puede ser un `.cmd`, que `tg-pty` rechaza a propósito (`crates/core/tg-pty/src/spec.rs:61-64`, 0003:643).

### Codex y opencode tienen un servidor compartido

Es lo que más cambia el diseño. Los dos, de serie, dejan un proceso en segundo plano que comparten todas sus ventanas:

- **opencode**: «By default, OpenCode discovers or starts one shared background server for your user account» *[leído, `services/site/src/docs/content/cli/index.mdx`]*. En Windows lo lanza suelto de la consola *[leído, `packages/client/src/service-contender.ts:29-34`]*, y no se ve que pida salir del *job* *[deducido]*.
- **Codex**: lo mismo, salvo con `--no-daemon`. En Windows necesita que el terminal le deje soltar procesos; si no, sigue sin él *[leído, `codex-rs/tui/src/daemon_startup.rs` y `codex-rs/app-server-daemon/README.md`]*. Un servidor ya en marcha conserva el entorno con el que se lanzó, no el de la ventana nueva.

Una sesión de agente se cierra con la política `KillTree`, que mata todo el árbol y no deja que nada se suelte (`crates/core/tg-pty/src/spec.rs:133-139`). Con el servidor compartido, cerrar la sesión que lo lanzó mataría el de las demás *[deducido]*. Por eso Termigod los lanza con `--no-daemon` y con `--standalone` *[decidido aquí]*: cada sesión tiene lo suyo, y cerrarla no toca a otra. El precio, sin medir: más memoria por sesión.

### Condiciones de uso

- Los tres se lanzan sin modificar y cada uno hace su propio inicio de sesión. Es lo que permite Anthropic a otras aplicaciones *[leído, https://code.claude.com/docs/en/legal-and-compliance.md]*. Termigod puede decir en texto que ejecuta Claude Code; no puede usar su nombre ni su logotipo en un nombre propio.
- Los límites de los planes de Claude cuentan con un uso «ordinary, individual» *[leído, misma página]*. Tres sesiones de una persona lo parecen; lanzar muchas de forma automática, no. Este hito no lanza ninguna sin que el usuario la pida.

## Lo que ya no cuadra con el plan general

1. **«Heurísticas» para el estado (`docs/plan.md:307`): no hacen falta para estos tres.** Todos usan OSC 7501. Leer la pantalla, como hace Sikemux con unas 700 líneas de reglas (`reference/sikemux/crates/sikemux-pty/src/agent_detection/`), hay que ponerlo al día con cada versión del agente. Paneflow lo quitó: «reads no screen text, no keystroke and no terminal bell to guess a state» (`reference/paneflow/runtimes/README.md`, «Turn status»). Y el título tampoco sirve: a un terminal que entiende el protocolo, Claude Code le quita la marca. *[decidido aquí]*: el estado sale solo de OSC 7501 y de si el proceso ha acabado. **Corregido en P34.**
2. **OSC 99 (`docs/plan.md:307`) no llega**: libghostty se lo queda (0004:930). Ninguno de los tres lo necesita para el estado, así que se queda fuera. OSC 9 y 777 sí los entrega el núcleo; a través de ConPTY solo está comprobado OSC 9.
3. **Hay un sexto caso: que el agente no diga nada.** Una versión antigua, o con `CLAUDE_CODE_DISABLE_TERMINAL_TITLE`, no cuenta su estado. Los cinco estados de `docs/identidad-visual.md:404-410` no lo cubren, y enseñar «inactiva» sería mentir. Se propone «sin estado» (punto 5 de «Lo que es del usuario»).
4. **`AgentAdapter::start` no puede ser como está en `docs/plan.md:245-256`.** Pide abrir un terminal desde el adaptador, y `TerminalHost` no se puede usar como `dyn` (`crates/core/tg-term/src/host.rs:37-38`). Se propone algo más simple: el adaptador dice **qué hay que lanzar**, sin lanzarlo, y lo lanza el gestor de sesiones (P34). **Hecho en P34** (nota 0015).
5. **Vigilar una sesión que no se ve gasta fotogramas.** El gestor tiene que enterarse del estado aunque nadie mire ese terminal, y hoy solo se puede con `attach`, que saca un fotograma en cada vuelta (`crates/core/tg-term/src/host.rs:139-150`, `crates/core/tg-term/src/actor.rs:606-612`). Hace falta poder escuchar solo los eventos (P36). **Hecho en P36**: `TerminalHost::listen`.
6. **`tg-core` solo sabe abrir shells.** `OpenTerminal` lleva un `Shell` y nada más (`crates/core/tg-core/src/api.rs:110-124`), y todos los terminales se cierran como los de usuario (`crates/core/tg-core/src/terminal.rs:161-162`). El agente necesita su programa, su entorno y `KillTree` (P41). **Hecho en P41** (nota 0010, última sección).
7. **En Windows no se sabe en qué carpeta está un programa si no lo dice él** (0013, punto 22). Para una sesión no importa: su carpeta la elige Termigod al lanzarla, y es la que se enseña y la que se guarda. Si el agente se mueve por su cuenta, la barra sigue diciendo la de la sesión.
8. **La ruta de 300 caracteres no puede ser la de la carpeta.** Ver «Rutas largas».
9. **`gix` para lecturas (`docs/plan.md:181`) se queda fuera** *[decidido aquí]*. Paneflow lo puso y lo retiró en noviembre de 2026, sin llegar a publicarlo: necesitaba cuatro crates de gitoxide modificados, y no sabía leer algunos repositorios. **Descartarlo tiene un precio, que es el punto 10**: con `gix`, sus consultas de fondo no abrían los archivos como lo hace git, y sus 11 tests de ese fallo pasaban; al retirarlo, el fallo volvió y quedó como un límite conocido. Lo quitaron por lo que costaba mantenerlo, no porque fallara *[leído, https://github.com/arthjean/paneflow/issues/124]*. Aun así no se usa: Termigod tendría que mantener lo mismo, y el fallo se evita casi siempre no mirando los archivos mientras algo trabaja (P40). El binario basta para lo de este hito: `git status` tarda unos 32 ms y `git worktree list`, 25, con proceso y todo *[medido el 2026-12-26 en este repositorio, 1.089 archivos, diez veces cada uno]*.
10. **Preguntar a git mientras un agente escribe puede romperle la escritura en Windows.** Para comparar archivos, git los abre a veces de una forma que impide truncarlos: `git diff --shortstat`, todos los cambiados; `git status`, los de 32 KiB o más que han cambiado sin cambiar de tamaño. Quien intenta truncar uno en ese momento recibe el error 1224. A Codex 0.166.0 y a opencode 1.18.25 les fallaba la edición; a Claude Code 2.1.318 no, porque escribe en otro archivo y lo renombra *[leído, en la misma incidencia de Paneflow; las medidas son suyas, con git 2.53.0 y con bucles que escriben y preguntan sin parar, y ningún usuario se les había quejado]*. **Con las versiones de hoy no está comprobado.** Las consultas que no abren los archivos, `rev-parse` y `ls-files -s`, les dieron 0 errores. *[decidido aquí]*: Termigod no ejecuta `git status` ni `git diff` en un worktree mientras algo de su sesión esté trabajando, aunque la sesión salga como «necesita respuesta» (P34); la rama y el adelanto, que no abren los archivos, sí los mira (P40).
11. **Puertos y PR en `WorktreeStatus` (`docs/plan.md:261`) no entran** *[decidido aquí]*. El PR pide usar la cuenta de GitHub del usuario, y los puertos, mirar los procesos del sistema. Rama, cambios sin guardar y adelanto o retraso, sí.
12. **«Editor primero» no se puede ofrecer todavía.** `docs/plan.md:41` lo quiere en el selector como vista previa, pero el editor no llega hasta el hito 3: hoy es una zona vacía (`crates/ui/tg-shell/src/panel.rs:253-258`). Decide el usuario (punto 4).
13. **Un panel cuyo programa acaba bien se cierra solo** (0013:207). Con un agente se perdería de vista la sesión: esos paneles se quedan (P45).
14. **Las disposiciones guardadas solo se leen en su versión** (`crates/core/tg-types/src/layout/spec.rs:54-58`). Añadir un tipo de panel sube la versión, y hay que seguir leyendo la 1 para no perder las del usuario (P31). **Hecho en P31**: la versión es la 2, y se leen las dos.
15. **Las rutas largas conviene activarlas, como dice `docs/plan.md:5`**: `LongPathsEnabled` en Windows y `core.longpaths` en git. Quien use la app puede tenerlas apagadas, y las pruebas no pueden darlas por puestas.

### Rutas largas

*[Medido en Windows, con `git` 2.55.0.windows.5, las rutas largas activadas y PowerShell 7 como programa que lanza a los demás, en una carpeta temporal ya borrada.]*

| Qué | Resultado |
|---|---|
| `git worktree add` con una carpeta de 215 caracteres | Bien |
| Con 216 o más, con `core.longpaths` encendido o apagado | Código 128, «fatal: '$GIT_DIR' too big» |
| Con 300 y `--no-checkout` | Git la crea, pero `git -C` ya no entra: «Filename too long» |
| Arrancar un programa con una carpeta de trabajo de 258 caracteres | Arranca |
| Con 259 o más | No arranca: error 267 de Windows |
| Un archivo de 307 caracteres dentro de un worktree de carpeta corta | En el disco, con `core.longpaths` encendido y también apagado |

El límite de git es suyo, no de Windows: compara la ruta de `carpeta/.git` con 260 menos 40 (`setup.c:1118` de git 2.55.0) *[leído; que 215 salga de ahí, deducido]*. Lo que pasaría con `LongPathsEnabled = 0` no se ha medido.

Hay además una trampa para la «prueba de escritura» de `docs/plan.md:260`: la biblioteca estándar de Rust pone sola el prefijo que se salta el límite (`library/std/src/sys/path/windows.rs:94-150`, Rust 1.100.1) *[leído]*. Termigod podría escribir un archivo donde el agente no puede, y la prueba diría que todo va bien. Tiene que hacerla otro programa.

## Lo que ha decidido este plan

Vale mientras el usuario no diga otra cosa. El motivo está en el sitio que se cita.

| Decisión | Dónde |
|---|---|
| El estado sale solo de OSC 7501 y de si el proceso ha acabado; no se lee la pantalla ni el título | «Lo que ya no cuadra», 1 |
| El adaptador dice qué lanzar y no lanza nada | «Lo que ya no cuadra», 4, y P34 |
| Codex, con `--no-daemon`, y opencode, con `--standalone` | «Codex y opencode tienen un servidor compartido» |
| En su worktree, se reanuda «la última conversación de aquí» | P35 |
| Sin `gix`: solo el binario de git, y sin mirar los archivos de un worktree mientras algo trabaja en él | «Lo que ya no cuadra», 9 y 10, y P40 |
| Una versión del agente por debajo de la mínima se lanza igual, y se avisa | P35 |
| El código de guardar en disco pasa de `tg-core` a `tg-settings` | P39 |
| Los worktrees, en una carpeta corta fuera del repositorio, de 200 caracteres como mucho en Windows, y con una rama nueva que no se borra nunca | P33 |
| La orden de preparación sale de los ajustes del usuario, nunca del repositorio | P33 |
| Ni puertos ni PR en este hito | «Lo que ya no cuadra», 11 |
| Un cambio toca lo mínimo de otro crate si sin eso no compila | «Reglas para todos los paquetes» |
| El CI, por entregas y no por paquetes: ya no hace falta, porque el repositorio es público | «El gasto del CI» |

## Lo que es del usuario

En orden de lo que más frena. **Mientras no conteste, se sigue con lo recomendado**, salvo donde dice «Se espera», que es el punto 2. Lo que se vea en la app sin que haya contestado queda apuntado como propuesta, y se cambia cuando diga otra cosa.

1. **Hacer público el repositorio. Hecho el 2026-12-27**, en uno nuevo que empieza sin historial (nota 0001, «Decisiones (2026-12-27), el repositorio público»; `docs/plan-hito-1.md:116`). Es lo que pedía el hito 1 (P2) y lo que recomendaba este plan: los minutos incluidos de un repositorio privado no bastaban (0001:498), y en uno público los runners normales no gastan minutos.
2. **Permiso para lanzar los agentes de verdad** (P38 y P50). **Solo se lanzan con permiso expreso de quien tiene la cuenta, y con dos mensajes fijos por agente**, «di hola» y «crea un archivo vacío»: sin mandar nada no se ve ni «trabajando», ni «necesita respuesta», ni si se reanuda. Si el segundo acaba en una petición de permiso, P38 no la contesta. En P50, a mano, sí hay que contestar a alguna y dejar una orden en segundo plano. **Se espera**: no se lanza ninguno sin ese permiso, y el adaptador del que no se pruebe sale marcado como «sin probar».
3. **La confianza en la carpeta.** Claude Code pregunta si se fía de una carpeta la primera vez, y Termigod no puede contestar por el usuario ni escribir en su configuración. **Debería bastar con aceptarla una vez por repositorio**: según su documentación, dentro de un repositorio la confianza se guarda por la raíz, y en un worktree se usa la del repositorio principal *[leído, https://code.claude.com/docs/en/permissions.md, «Project allow rules and workspace trust»]*. Falta comprobarlo en Windows con un worktree de fuera del repositorio, porque ahí las reglas de permisos guardadas no siguen esa norma *[leído, https://code.claude.com/docs/en/settings.md]*, y de la confianza no se dice nada: es de P38. Lo que se midió en el hito 1 es otra cosa: una **copia** del repositorio en otra carpeta sí preguntó (0003:618). Codex también pregunta, y no se ha mirado cómo lo guarda. No hay nada que decidir, pero conviene saberlo.
4. **El selector de pantalla principal.** **Recomiendo** ofrecer «Terminal» y «Agentes», y enseñar «Editor» apagado, con «llega con el editor»; y quitar de las otras dos disposiciones de fábrica la zona vacía del editor, que se lleva un 30 % de la ventana en una y un 22,5 % en la otra (`crates/core/tg-types/src/layout/preset.rs:54-63`), hasta que haya editor. Mientras no conteste, se hace así, en P47; a quien ya tenga guardada su disposición no se le cambia. **Hecho en P47**: lo que conviene que mire está en la nota 0013, punto 65.
5. **Cómo se ve lo nuevo**, que no está en `docs/identidad-visual.md` y según `AGENTS.md:125` se propone y se pregunta: el caso «sin estado» (propongo el icono `circle-question-mark`, texto terciario y «sin estado», con la causa en el tooltip); un error del agente como «lista para revisar» con el texto «acabó con un error»; el cuadro de sesión nueva; el selector; y qué dice un aviso del sistema. Mientras no conteste, se pinta así, y P43 lo apunta en ese documento como propuesta. **Apuntado en P43**, con tres pegas que conviene mirar: a 14 px ese icono se parece mucho al de «necesita respuesta»; un error lleva la misma marca verde que lo que acabó bien; y en la fila seleccionada, sobre todo en el modo claro, el punto que se mueve en «trabajando» se distingue poco de los otros dos (nota 0011, «Decisiones (2026-12-27), el estado de una sesión», punto 5).
6. **Los avisos del sistema.** **Recomiendo** que vengan encendidos solo para «necesita respuesta» y «lista para revisar», solo con la ventana sin foco, y sin el texto del agente, que puede llevar cosas privadas a la pantalla de bloqueo. Para enseñarlos, GPUI escribe el nombre de la app en el registro de Windows, en la rama del usuario, la primera vez *[leído, `gpui-pre-windows` 0.3.15, `src/system_notifications.rs:190-198`]*.
7. **Reanudar al abrir la app.** **Recomiendo** que las sesiones que estaban en marcha se reanuden solas, de una en una, con un ajuste para apagarlo. Es lo que pide el criterio 2. La otra opción es enseñarlas paradas, con un botón.
8. **Licencias: nada que autorizar.** Se han mirado en crates.io el 2026-12-26 las que podían hacer falta:

   | Dependencia | Licencia | Qué se hace |
   |---|---|---|
   | `uuid` 1.30.0 | Apache-2.0 o MIT | Se usa (P35), en la 1.29.3, que ya estaba en `Cargo.lock` por GPUI |
   | `jiff` 1.0.3 | La admite ya `deny.toml` | Se usa para la hora local (P44). Ya está en `Cargo.lock`, por GPUI Kit |
   | `toml`, `serde`, `serde_json` | Ya en el workspace | Se usan |
   | `gix` 0.91.0 | MIT o Apache-2.0 | No se usa. Las licencias de lo que trae detrás no se han mirado; el propio proyecto admite `MIT-0` y `CDLA-Permissive-2.0` en su `deny.toml`, y Termigod no |
   | `notify-rust` 4.19.1 | MIT o Apache-2.0 | No hace falta: GPUI ya da los avisos |

9. **Ver la app** (criterio 10) y **la semana de uso** (criterio 11).

## Lo que arrastra del hito 1

**No bloquea empezar.** El hito 2 empieza por crates nuevos del núcleo, que no tocan nada de lo pendiente:

- La semana de uso, los dos monitores, el minuto de teclado, las medidas de P28 y reinstalar el sistema de la máquina de desarrollo (`docs/plan-hito-1.md:59`). Si cae a mitad del hito 2, se sigue al día siguiente: todo está en git.
- Las licencias de terceros que faltan y el cliente de actualizaciones, que esperan respuesta o permiso (P26). Las fuentes (P21) vienen con la app desde el 2026-12-27.
- Las nocturnas que se publican (P27).

**Bloquea cerrar cosas, no escribirlas:**

- **`main` está 53 commits por detrás** de esta rama *[medido con `git rev-list --count origin/main..HEAD`]*. Las fases C y D del hito 1 esperan un CI en verde en los cuatro runners. El hito 2 se apoya en ellas, así que entran antes. **Resuelto el 2026-12-27**: el repositorio público empieza con todo dentro.
- **Lo que solo se ve en Linux y macOS** no se puede comprobar aquí. La receta de la nota 0003 (paquete P15) pasa clippy para los dos desde Windows, y eso caza buena parte de los errores de compilación, no los de comportamiento.

**Se mejora de paso**, porque las sesiones lo van a pedir: cerrar un panel con algo en marcha no pregunta (0013, punto 26). Con un agente trabajando, sí tiene que preguntar (P45).

## Reglas para todos los paquetes

Valen las de `docs/plan-hito-1.md:75-94`, también la cuenta de iteraciones de interfaz. Además:

- **Hecho en local y hecho.** «Hecho en local» es que pasa `cargo xtask check` aquí. «Hecho», que ha pasado además en los cuatro runners. Hasta el 2026-12-27, un paquete se daba por acabado en local, se decía así en su línea y se seguía con el siguiente.
- **El CI va en cada subida a un PR**, en los cuatro runners, desde que el repositorio es público. Está en «El gasto del CI».
- **Un crate por cambio** (`AGENTS.md:62`). Los crates nuevos del núcleo van en `crates/core/`, y `tg-agents-view`, en `crates/ui/`. **Una excepción** *[decidido aquí]*: si una variante, un evento o un método nuevo deja sin compilar a otro crate, o hace fallar un test suyo, ese mismo cambio toca en él lo mínimo para que `check` pase, y nada más. Partirlo dejaría un commit que no compila. En el hito 1 ya hubo cambios así (`6374a3b` y `7b94adb`). Pasa en P31, P36 y P41, y cada uno dice qué toca. No se pone `#[non_exhaustive]` para evitarlo: el compilador dejaría de decir dónde falta tratar lo nuevo.
- **Ningún test lanza un agente de verdad**, ni mira si está instalado. El `PATH` de los tests lleva una sola carpeta, con `fake-agent` haciendo de agente, como ya hacen los de `agent-smoke` (0003, paquete P25, punto 8).
- **Ningún test usa la configuración de git de quien lo lanza.** Ponen `GIT_CONFIG_GLOBAL` y `GIT_CONFIG_SYSTEM` en un archivo vacío, y su propio autor.
- **De un agente no se guarda ni se registra nada de lo que escribe**: ni su pantalla, ni su título, ni sus mensajes. En disco quedan el agente, la carpeta, la rama, el nombre que puso el usuario y el identificador de la conversación.
- **Código portado**: antes de portar de Paneflow o de Sikemux se vuelve a leer el original en el commit de `docs/reference-pins.md`, y lleva su cabecera (`AGENTS.md:99-109`).
- **La nota siguiente es la 0015.** La forma de los traits de `tg-agent` la fija esa nota (P34), y desde ahí cambiarlos pide otra (`AGENTS.md:63`). La 0018 es la de `tg-git` (P32) y la 0019, la de `tg-worktree` (P33), porque la 0016 y la 0017 están guardadas para P40 y para las vistas.

## Paquetes

El tamaño está en días, con la misma medida que en el hito 1, para poder comparar *[deducido]*. Cuánto fue de verdad entonces está en «Estimación».

### Fase A. Piezas sueltas

#### P31. `tg-types`: sesiones y paneles de sesión

- **Depende de**: nada. **Tamaño**: 1.
- **Qué**: `SessionId`; `SessionState`, con los cinco estados de `docs/identidad-visual.md:404-410` y «sin estado»; y un `PanelKind` nuevo para el panel de una sesión, que lleva su `SessionId`. `PanelSpec` y `PanelKind` siguen siendo `Copy`, porque `tg-shell` los usa de clave (`crates/ui/tg-shell/src/panel.rs:63` y `:67`). `LayoutSpec::FORMAT_VERSION` sube a 2 y **se sigue leyendo la 1**.
- **Lo que toca de otros crates**, por la excepción de «Reglas para todos los paquetes» *[deducido del código, y confirmado al hacerlo]*:
  - En `tg-shell`, los dos sitios que tratan todos los tipos de panel uno a uno, que sin el nuevo no compilan: `panel_name` (`crates/ui/tg-shell/src/convert.rs:68-75`) y `empty_texts` (`crates/ui/tg-shell/src/panel.rs:253-260`). Una sesión sale de momento como una zona vacía; el resto es de P45. Para que salga, el estado del dock lleva ya qué sesión es, que estaba en P45: sin eso el panel se cae, y la ventana guarda la disposición sin él nada más abrirse, o se queda en un bucle si solo tiene sesiones *[medido]*.
  - En `tg-core`, el test `lo_que_no_vale_se_dice_y_no_se_pierde` (`crates/core/tg-core/src/layouts.rs:271-301`), que fabrica una disposición «posterior» cambiando la versión 1 por la 2. Pasa a poner la siguiente a `FORMAT_VERSION`, para que no se rompa otra vez.
- **Qué no**: no toca las disposiciones de fábrica: es de P47.
- **Tests**: ida y vuelta; las tres disposiciones de fábrica escritas en la versión 1 se leen y dan lo mismo; una versión 3 se rechaza diciendo cuál es.
- **Hecho cuando**: `cargo nextest run -p tg-types -p tg-core -p tg-shell`, y fuera de `tg-types` el único código que ha cambiado está en esos tres archivos. **Hecho en local el 2026-12-26**, por delegación del usuario (nota 0002, «Decisiones (2026-12-26), paquete P31»); en `tg-shell` cambian además dos archivos que son solo de tests, `testing.rs` y `shell/tests.rs`. Lo que deja para los siguientes: `SessionState` lleva el motivo de la espera, si acabó con un error y el código de salida (P34, P43); un `SessionId` no se reutiliza nunca (P40); y qué se hace con un panel cuya sesión ya no existe, o con dos de la misma (P45). Aparte, en un cambio solo de `tg-core`, va el tope de lo que se lee de una disposición (nota 0002, el mismo apartado, punto 7). CI en verde en los cuatro runners el 2026-12-27 *[ejecución 52136246653, commit `259535c`]*.

#### P32. `tg-git`: ejecutar git sin sorpresas

- **Depende de**: nada. **Tamaño**: 1 a 2.
- **Qué**: un crate que busca `git` en el `PATH`, nunca en la carpeta actual, y lo ejecuta con un plazo y un tope de salida. Da con tipos: la raíz del repositorio, la rama, si hay cambios, cuánto adelanta o atrasa, la lista de worktrees y las ramas. Se estudia, y se porta si conviene, `reference/paneflow/crates/paneflow-git/src/command.rs`.
  - En las consultas: `GIT_OPTIONAL_LOCKS=0`, para no quitarle el bloqueo del índice al agente; `core.fsmonitor=false`, porque un repositorio ajeno podría hacer que se ejecute un programa suyo; `GIT_TERMINAL_PROMPT=0`, y sin las `GIT_DIR` y parecidas que se hereden.
  - En Windows, sin ventana de consola (`CREATE_NO_WINDOW`, que en la biblioteca estándar no pide `unsafe`).
  - La rama y el adelanto van en consultas aparte de la de los cambios sin guardar, que es la única que abre archivos del worktree: P40 las pide en momentos distintos.
- **Qué no**: no usa `gix`; no hace commit, ni push, ni toca un remoto; no cambia la configuración de git del usuario.
- **Tests**: con repositorios temporales: sin commits, con la rama suelta, con nombres con espacios y tildes, un worktree borrado a mano; `git` que falta; uno que no contesta, con `fake-agent` en su lugar.
- **Hecho cuando**: `cargo nextest run -p tg-git`, y un test comprueba que una consulta no deja `index.lock` ni cambia el índice. **Hecho en local** el 2026-12-26; CI en verde en los cuatro runners el 2026-12-27 *[ejecución 52136246653, commit `259535c`]*. Lo decidido está en la nota 0018. Matar git con lo que haya lanzado pide el job de Windows, así que es un cambio aparte en `tg-pty`, que va antes: `tg_pty::Program`. Queda para P33 añadir `tg-git` a `[workspace.dependencies]` y las órdenes que escriben.

#### P33. `tg-worktree`: una carpeta por tarea

- **Depende de**: P32. **Tamaño**: 2 a 3.
- **Qué**: crear, mirar y quitar worktrees, con el trait `WorktreeProvider` de `docs/plan.md:259-263`, sin puertos ni PR. Se estudia `worktree.rs` de Paneflow (0006:282).
  - **Dónde**: en Windows, `%LOCALAPPDATA%\Termigod\wt\<repositorio>\<tarea>`, con nombres recortados y un trozo de hash para que no choquen; en Linux y macOS, junto a los datos de la app. Se puede cambiar en los ajustes. No va dentro del repositorio, como hace Claude Code en `.claude/worktrees/`, porque ahí la ruta es más larga y es de un solo agente *[decidido aquí]*. En macOS la carpeta de datos lleva un espacio en el nombre, y hay herramientas que lo llevan mal *[deducido]*: se decide en este paquete.
  - **Rama nueva** `termigod/<tarea>`, desde la que elija el usuario.
  - **Antes de crear**: si la carpeta pasa de 200 caracteres en Windows, no se intenta, y se dice el máximo y dónde se cambia la raíz. 200 deja sitio frente a los 215 de git. Si algún archivo del repositorio pasaría de 259 contando la carpeta, se crea con `-c core.longpaths=true` y se avisa de que algún programa puede no verlo.
  - **Prueba de escritura** con otro programa y no con Rust, por lo que dice «Rutas largas».
  - **`.worktreeinclude`**: copia lo que nombra, solo si git lo ignora, sin seguir enlaces, sin salir del repositorio y sin pisar nada.
  - **Orden de preparación**, como `npm install`: la escribe el usuario en sus ajustes para cada repositorio. **Nunca se lee del repositorio**, porque sería ejecutar lo que diga uno ajeno *[decidido aquí]*.
  - **Quitar**: se niega si hay cambios sin guardar, archivos sin seguir o una sesión viva, o si la carpeta está en un commit suelto que no es de ninguna rama. Con «forzado», que pide confirmación arriba, sí, menos con una sesión viva. La rama no se borra nunca, así que sus commits siguen ahí.
- **Qué no**: no instala nada, no toca el registro de Windows ni la configuración de git.
- **Tests**: los dos casos del criterio 3, con `LongPathsEnabled` como esté en cada máquina; dos tareas con el mismo nombre; un repositorio sin commits; un archivo abierto por otro programa al quitar; `.worktreeinclude` con `..`, con una ruta absoluta y con un enlace.
- **Hecho cuando**: `cargo nextest run -p tg-worktree` en local y, para cerrar el criterio 3, en `windows-2025` y `windows-2022`. **Hecho en local** el 2026-12-26; CI en verde en los cuatro runners el 2026-12-27 *[ejecución 52136246653, commit `259535c`]*. Lo decidido está en la nota 0019. Cambia dos cosas de lo de arriba: «forzado» es devolver la lista de lo que se pierde, que ya no vale si algo de ella ha cambiado, ni si no se ha podido mirar todo; y las tareas se numeran en vez de llevar un trozo de hash. En macOS la raíz no va con los demás datos, por el espacio. Las órdenes nuevas de git están en `tg-git`, en un cambio aparte que va antes. Queda para P40 ofrecer quitar las que quedaron a medio crear o a medio quitar y añadir `tg-worktree` a `[workspace.dependencies]`.

#### P34. `tg-agent`: qué es un agente y en qué estado está

- **Depende de**: P31. **Tamaño**: 2 a 3, en dos cambios: la nota 0015 con el trait y el descriptor; la máquina de estados.
- **Qué**: el crate sin nada de ningún agente concreto.
  - **El trait**, que se propone así y fija la nota 0015: `descriptor`, `capabilities`, `detect`, que da el binario y la versión o por qué no, y `plan`, que recibe la carpeta, si es nueva o se reanuda y el entorno, y **devuelve qué lanzar** sin lanzarlo: programa, argumentos, variables que se ponen y se quitan, política de cierre y cómo se le pide que salga. Todo puro, para probarlo sin procesos. ACP entrará en el hito 6 como otra respuesta de `plan`, no como otro trait.
  - **`AuthPolicy`** en el descriptor: con un TUI, el inicio de sesión es siempre del CLI.
  - **La máquina de estados**, sin reloj ni hilos: entran los `ProgramStatus` de `tg-vt` (`crates/core/tg-vt/src/event.rs:45-65`), el final del proceso y «el usuario la ha visto», y sale un `SessionState`. Reglas *[decidido aquí]*, sobre la especificación:

    | Lo que hay | Estado |
    |---|---|
    | Ningún informe desde que arrancó, o los ha borrado todos (nota 0015, punto 7) | Sin estado |
    | Algún registro bloqueado, sea la raíz o un hijo | Necesita respuesta, con el motivo |
    | Si no, la raíz trabajando; o, si la raíz no ha contado nada, algún hijo trabajando | Trabajando |
    | Si no, uno terminado o con error que el usuario no ha visto | Lista para revisar |
    | Si no, y antes trabajaba sin que el usuario la mirase | Lista para revisar. Es lo que hace falta con opencode, que de serie no dice «terminado», y con un informe intermedio que se haya juntado con el siguiente |
    | Si no | Inactiva |
    | El proceso ha acabado | Terminada, con su código. Se olvidan los registros de trabajo y de espera |

    Un informe sustituye entero al anterior con el mismo identificador, y `Clear` borra también los hijos. Al escribir este plan no lo hacía nadie: `tg-term` solo juntaba los del mismo identificador. Lo hacen `StatusTracker` desde P34 y, al juntar lo que no se ha leído, `tg-term` desde P36 (`crates/core/tg-term/src/status.rs`).

    La raíz es la que habla del turno del agente: si dice que ha terminado o que está en reposo, un hijo que sigue trabajando no lo tapa.
  - **Un dato aparte del estado: si algún registro está trabajando**, sea la raíz o un hijo. Hace falta porque el estado enseña una sola cosa y pueden pasar dos a la vez. La especificación pone un ejemplo con un hijo bloqueado y la raíz trabajando; y opencode 2.6.7 pone la raíz en «bloqueada» en cuanto una de sus conversaciones pide algo, aunque otra siga *[leído, `packages/tui/src/context/program-status.ts:54-63`]*. De este dato, y no del estado, dependen cuándo se pregunta a git (P40) y si se pide confirmación al cerrar (P45).
  - **Lo que esto no arregla**: desde la 2.1.326, Claude Code dice «trabajando», y no «terminado», mientras espera a una orden que dejó en segundo plano *[leído, su `CHANGELOG.md`]*. Con un servidor de desarrollo en marcha, la sesión puede no salir nunca como «lista para revisar» *[deducido]*. Se enseña lo que dice el agente; se mira en P50, y está en «Riesgos».
- **Qué no**: no decide nada por la campana, por el título ni por la pantalla. Un aviso OSC 9 o 777 se enseña con su texto, sin cambiar el estado.
- **Tests**: tabla de secuencias, con las de la especificación y las del código de cada agente; en ella, los dos casos en que el estado no basta: la raíz bloqueada con un hijo trabajando («necesita respuesta», y algo trabaja) y la raíz terminada con un hijo trabajando («lista para revisar», y algo trabaja); y secuencias al azar que comprueban que «trabajando» no sobrevive nunca al final del proceso.
- **Hecho cuando**: `cargo nextest run -p tg-agent`, y la nota 0015 está escrita. **Hecho en local el 2026-12-26**, por delegación del usuario (nota 0015). Lo que deja para los siguientes: quien lance procesos implementa `Machine`, que es lo que `detect` puede preguntar, y le da a `plan` 128 bits al azar (P35, P40); «el usuario la ha visto» entra como que se pone a mirarla y que deja de hacerlo, y también como una marca suelta (P41, P45); hay un tercer dato, si la sesión llegó a trabajar o si no se sabe, para saber si hay algo que reanudar (P35, P40); y un fallo que hay que arreglar antes de P40, que está en P36. CI en verde en los cuatro runners el 2026-12-27 *[ejecución 52136246653, commit `259535c`]*.

#### P35. `tg-agent-pty`: Claude Code, Codex y opencode

- **Depende de**: P34. **Tamaño**: 2 a 3.
- **Qué**: un solo adaptador que lee **definiciones declarativas**, un archivo TOML por agente dentro del crate, comprobadas por un test. Sirve de modelo `reference/paneflow/runtimes/`. Cada una dice: nombre, archivos que se buscan, versión mínima, argumentos para empezar, para reanudar la última de la carpeta y para reanudar una concreta, variables que se quitan, y cómo se sale. Lo que se pone al principio:

  | | Claude Code | Codex | opencode |
  |---|---|---|---|
  | Empezar | `--session-id UUID` | `--no-daemon` | `--standalone` |
  | Reanudar en su worktree | `--continue` | `resume --no-daemon --last` | `--standalone --continue` |
  | Reanudar en una carpeta compartida | `--resume UUID` | No se reanuda: empieza otra, y se dice | Igual que Codex, hasta que P38 pruebe `--session` |
  | Variables que se quitan | Las que deja un Claude Code a lo que lanza: las cuatro de `crates/core/tg-testkit/src/bin/agent-smoke/program.rs:29` y las de `reference/paneflow/runtimes/claude-code/runtime.toml`, y cuatro más que pone él (corregido en P35). Las demás `CLAUDE_CODE_…` son del usuario y se quedan | Las de `reference/paneflow/runtimes/codex/runtime.toml`, y cinco más que pone él (corregido en P35) | `AI_AGENT`, `OPENCODE`, `OPENCODE_SESSION_ID` y `OPENCODE_TERMINAL`, que pone él (corregido en P35) |
  | Salir | Ctrl+C, 400 ms, Ctrl+C, hasta 3 s (0003:479) | Lo mismo, provisional | Lo mismo, provisional |

  - **En su propio worktree se reanuda «la última de aquí»** y no la del identificador: así vale también después de un `/clear`, y sirve igual para los tres *[decidido aquí]*.
  - **Si la sesión nunca llegó a trabajar**, no hay nada que reanudar: empieza de cero. Si no se sabe, porque ese agente no cuenta su estado, se hace como si hubiera trabajado: se reanuda o se dice que no (nota 0015, punto 3).
  - **Ningún argumento toca los permisos** del agente: los que tenga puestos el usuario.
  - Un `.cmd` de npm se detecta y se dice que hace falta el ejecutable, sin lanzarlo, ni para preguntarle la versión. También si lo puso el usuario en sus ajustes (P39).
  - **La versión** no la dicen igual los tres, y cada definición lleva su forma: `2.1.346 (Claude Code)` *[leído, `crates/core/tg-testkit/src/bin/agent-smoke/program.rs:371`]*; `codex-cli 0.180.0` *[deducido de `codex-rs/cli/Cargo.toml` y `codex-rs/cli/src/main.rs:110-122`]*; y en opencode, `opencode v2.6.7` *[deducido de `packages/cli/src/index.ts:147` y de su copia en Rust, `packages/cli-rs/crates/cli/src/help.rs:71-74`]*.
  - **La versión mínima** es la primera que cuenta su estado: 2.1.295 en Claude Code y 0.163.0 en Codex. La de opencode es la 2.1.0 (corregido en P35). **Por debajo se lanza igual, y se avisa** de que esa versión puede no decir su estado o no entender los argumentos *[decidido aquí]*: el terminal sirve aunque la sesión salga «sin estado», y si el agente rechaza un argumento, su error se ve en el panel. Lo mismo si no se entiende lo que contesta a `--version`.
- **Qué no**: no instala ni actualiza ningún agente, no escribe hooks en su configuración, como sí hace Paneflow, y no lee sus carpetas.
- **Tests**: qué se lanza en cada caso, con el `PATH` de mentira; las tres formas de `--version`; una versión por debajo de la mínima, que se lanza y lleva su aviso; `--version` que no contesta o que dice algo raro; una definición con un campo que sobra se rechaza.
- **Hecho cuando**: `cargo nextest run -p tg-agent-pty`. Los argumentos de Codex y de opencode quedan como «sin probar» hasta P38. **Hecho en local el 2026-12-26**, por delegación del usuario (nota 0015, «Decisiones (2026-12-26), paquete P35»). **Los tres salen «sin probar»**, también Claude Code: con estos argumentos no lo ha lanzado nadie. Lo que deja para los siguientes: en un ajuste, el programa es una ruta completa o un nombre del `PATH` (P39); antes de abrir una sesión en un repositorio, se busca el agente con `LocalMachine::outside` (P40); a una sesión no se le impide que el agente se actualice, y a las pruebas sí (P38); y qué hay que mirar en cada definición, que está en esa nota (P38). La búsqueda en el `PATH`, que estaba en `tg-core` y en `tg-git`, pasa a `tg-pty`, en un cambio aparte que va antes (nota 0018). CI en verde en los cuatro runners el 2026-12-27 *[ejecución 52136246653, commit `259535c`]*.

#### P36. `tg-term`: escuchar sin fotogramas

- **Depende de**: nada. **Tamaño**: 1.
- **Qué**: una forma de mirar un terminal que da solo los eventos y el final del programa, y no saca ningún fotograma. Cambia el trait `TerminalHost`; no lo exige `AGENTS.md:63`, pero se apunta en la nota 0009, que es donde está su forma. La alternativa, que `tg-core` se aproveche de quien ya mira, no vale: las sesiones que nadie mira son justo las que hay que vigilar. **Y de paso, un fallo que encontró P34**: al juntar lo que no se ha leído, un `Clear` se pierde si el mismo registro vuelve a contar algo, y los hijos que borraba se quedan; con «trabajando a», «borra todo» y «en reposo» llegan solo el primero y el último, y la sesión tiene algo trabajando hasta que acaba *[medido con un test en una copia; `add_events` y `subject`, `crates/core/tg-term/src/update.rs`]*. Un `Clear` tiene que llevarse lo que cuelga de él, y no perderse.
- **Lo que toca de otro crate**: el método va sin implementación por defecto, para que nadie se quede sin él sin saberlo, así que el mismo cambio lo añade a los dos anfitriones de mentira: el de `tg-core` (`crates/core/tg-core/src/tests.rs:134`) y el de los tests de `tg-term` (`crates/core/tg-term/tests/otro_anfitrion.rs:40`).
- **Tests**: con 100 MiB de salida y solo un oyente, cero fotogramas; el oyente y una vista a la vez reciben cada uno lo suyo; el estado de antes de engancharse llega.
- **Hecho cuando**: `cargo nextest run -p tg-term -p tg-core`, y en el CI, `cargo xtask bench --quick` no cambia más de un 2 %. **Hecho en local el 2026-12-26**, por delegación del usuario (nota 0009, «Decisiones (2026-12-26), paquete P36»): el método es `TerminalHost::listen`, y quien lee tarde el estado de un agente acaba sabiendo lo mismo que quien lo leyó todo. Lo que deja para los siguientes: al que escucha no le llega el título (P41 y P45, si lo quieren de una sesión que no se ve); de cada actualización se leen primero los eventos y después la salida (P40); y `tg-core` engancha a cada suscriptor a **todos** los terminales, así que con la app abierta los que no se ven siguen haciendo fotogramas aunque el gestor solo escuche (P41). CI en verde en los cuatro runners el 2026-12-27 *[ejecución 52136246653, commit `259535c`]*.

#### P37. `tg-testkit`: `fake-agent` haciendo de agente

- **Depende de**: nada. **Tamaño**: 1.
- **Qué**: casi todo está. `fake-agent` ya manda OSC 7501, dice sus argumentos, contesta a `--version` y admite el guion por una variable de entorno (`crates/core/tg-testkit/src/fake_agent/guion.md:44`, `:81`, `:186`). Falta: poder ponerlo en una carpeta con el nombre de cada agente; una variable de entorno con lo que contesta a `--version`, porque decía siempre `0.0.0 (fake-agent)` y los tres saldrían por debajo de la mínima de P35 (la puso P38); recordar entre dos arranques si «había una conversación» en esa carpeta, para que reanudar falle o no como en los de verdad; y los guiones de la batería, montados con tipos.
- **Tests**: los del propio arnés, y uno por guion.
- **Hecho cuando**: `cargo nextest run -p tg-testkit --all-features`: sin sus features no van los que usan las definiciones y el terminal. **Hecho en local el 2026-12-27**, por delegación del usuario (nota 0015, «Decisiones (2026-12-27), paquete P37»). Un test monta un reparto (`fake_agent::Cast`) con los agentes que quiera y le da su entorno a lo que prueba; los guiones están en `fake_agent::battery` y avanzan con cada Intro, sin plazos. Hay uno por cada fila de P42 que necesita el suyo. Lo que deja para los siguientes: qué se ha elegido donde no se sabe qué hace el agente de verdad, que se corrige cuando P38 lo mire (punto 3 de esa sección); y que quien necesite git en el `PATH` lo ponga detrás de `Cast::programs` (P40 y P42). CI en verde en los cuatro runners el 2026-12-27 *[ejecución 52136246653, commit `259535c`]*.

#### P38. Los agentes de verdad, por primera vez

- **Depende de**: P35 y de un **permiso expreso** (punto 2). Se hace en cuanto lo haya, aunque haya otros paquetes en marcha: si algo del estado o de reanudar no es como dicen sus documentos, conviene saberlo antes de P40. **Tamaño**: 1 a 2.
- **Qué**: `agent-smoke` aprende a lanzar cualquiera de los tres (`--agent codex`), con las mismas reglas que hoy: no enseña ni guarda nada de su pantalla (0003, paquete P25, punto 6). Y una opción aparte, `--status`, que solo se usa con permiso expreso ese día, manda dos mensajes fijos y apunta los estados.
  - **Cambia una regla de `AGENTS.md`**, que hoy dice de `agent-smoke` «No manda ningún mensaje ni contesta a ningún diálogo». Con `--status` manda esos dos; a los diálogos sigue sin contestar. Si el segundo mensaje acaba en una petición de permiso, apunta el estado y cierra el terminal, que mata el árbol, como hace ya con cualquier diálogo: un Ctrl+C ahí podría valer como un «no» del usuario (0003, paquete P25, punto 6).
  - **Que ninguno se actualice al lanzarlo.** Claude Code, con `DISABLE_AUTOUPDATER=1`, como hoy. Codex, con `-c check_for_update_on_startup=false`, que vale solo para ese arranque y le quita también su diálogo de actualización *[leído, `codex-rs/tui/src/updates.rs:27-28` y `reference/paneflow/runtimes/codex/runtime.toml`]*. opencode, con `OPENCODE_DISABLE_AUTOUPDATE=1` *[leído, `packages/cli/src/services/updater.ts:608`]*. La versión se mira antes y después.
  - `agent-smoke` solo entendía una versión que empezara por una cifra (`crates/core/tg-testkit/src/bin/agent-smoke/program.rs:295-304`), y las de Codex y opencode no empiezan así (P35). Ahora la lee con las definiciones de `tg-agent-pty`.

  Tiene que contestar a:
  1. ¿Llega cada uno a su primera pantalla con el par 1.25, y cuánto tarda en salir?
  2. ¿Qué cuenta por OSC 7501 al arrancar, con el diálogo de confianza, al trabajar, al pedir permiso, al acabar, al interrumpirlo y al salir? ¿Cuándo pasa de «terminado» a «en reposo»? Los dos casos con otra cosa trabajando a la vez (P34) no salen con esos dos mensajes, porque alguien tendría que contestar a un permiso: se miran en P50.
  3. ¿Reanudan los argumentos de P35, también tras matarlo? ¿Y si no había conversación?
  4. En Windows, con la confianza ya dada al repositorio, ¿vuelve a preguntar Claude Code en un worktree que está fuera de él? ¿Y Codex?
  5. ¿Cuánta memoria gastan tres sesiones con `--no-daemon` y con `--standalone`?
- **Tests**: con `fake-agent`, como los de ahora.
- **Hecho cuando**: la tabla con las respuestas está en la nota 0015, con la versión de cada agente, y las definiciones de P35 están corregidas. **Si no hay permiso**: se hace la parte de código, y los tres adaptadores salen marcados «sin probar» en la app y en el README. **La parte de código, hecha en local el 2026-12-26**, por delegación del usuario (nota 0015, «Decisiones (2026-12-26), paquete P38»), ensayada con `fake-agent`. **Faltan casi todas las respuestas** (nota 0015, «paquete P38», puntos 8 y 10). Ya se sabe que a una versión vieja no se le pueden dar los argumentos que no entiende, y no se le dan. Queda para P50 qué cuenta al interrumpirlo. Falta también el CI.

### Fase B. El núcleo de las sesiones

#### P39. `tg-settings`: los ajustes nuevos, y guardar en disco

- **Depende de**: nada; el tercer cambio, de P31, que toca el mismo archivo. **Tamaño**: 1 a 2, en tres cambios: los ajustes; el código de guardar, en `tg-settings`; y `tg-core`, que pasa a usarlo y borra el suyo.
- **Qué**: la raíz de los worktrees; la orden de preparación de cada repositorio; reanudar al abrir; avisos del sistema (los dos estados, solo el que espera, ninguno); y, por agente, una ruta propia y argumentos de más. Mismas reglas que los de ahora: un valor que no vale se avisa y cuenta como si no estuviera (nota 0008).
- **Guardar en disco.** P40 tiene que guardar las sesiones como `tg-core` guarda las disposiciones: escribe un archivo aparte, le cambia el nombre, aparta en `.bak` lo que no se entiende y, si hay dos apps, van por turnos (`crates/core/tg-core/src/layouts.rs:77-146` y `:161-203`). Ese código es privado de `tg-core`, y `tg-sessions` no se lo puede pedir, porque `tg-core` va a depender de `tg-sessions` (P41) y cargo no admite un ciclo. *[decidido aquí]*: se muda a `tg-settings`, que no depende de ningún otro crate del workspace, del que ya depende `tg-core`, y que ya dice en qué carpeta va cada cosa (`recordings_dir`). Copiarlo dejaría dos sitios donde arreglar el mismo fallo, y un crate más para poco más de cien líneas no compensa. `tg-settings` pide entonces `serde` y `serde_json`, que ya están en el workspace.
- **Hecho cuando**: `cargo nextest run -p tg-settings -p tg-core`, y los tests de disposiciones de `tg-core` siguen comprobando lo mismo. **Hecho en local el 2026-12-26**, por delegación del usuario (nota 0008, «Decisiones (2026-12-26), paquete P39»). Los valores de serie son los que recomienda este plan, y están ahí para que los mire el usuario. Al mudar el código de guardar salieron siete fallos, arreglados en un cambio aparte. Lo que deja para los siguientes: pedir la orden de preparación con la carpeta principal del repositorio, volver a leer antes de guardar si al arrancar no se pudo leer, y no llamar `lock` al archivo de «Dos apps a la vez» (P40); y enseñar la orden y los argumentos de más antes de crear (P46). CI en verde en los cuatro runners el 2026-12-27 *[ejecución 52136246653, commit `259535c`]*.

#### P40. `tg-sessions`: el gestor

- **Depende de**: P33, P35, P36 y P39. **Tamaño**: 3 a 5, en dos cambios: el registro y el disco; la vida de una sesión.
- **Qué**: lo que une todo. `SessionManager` con `create`, `restore_all`, `subscribe` y `archive` (`docs/plan.md:279`).
  - **Crear**: worktree, si se pide, `plan` del adaptador, terminal y escuchar sus eventos. Si algo falla a mitad, deshace lo que hizo y lo dice. Una sesión puede ir sin worktree, en una carpeta que elige el usuario: no todo está en git.
  - **Cola de atención**: las que esperan, en orden de llegada. «Ir a la siguiente» sale de aquí.
  - **Disco**: `sessions.json` en la carpeta de datos, con el código de guardar que P39 deja en `tg-settings`. Se escribe cuando cambia qué sesiones hay, no con cada cambio de estado. Lleva versión, y lo que no se entienda se aparta en `.bak`.
  - **Dos apps a la vez**: la primera se queda las sesiones, con un archivo bloqueado mientras vive; la segunda las enseña y no las reanuda. Dos agentes sobre la misma conversación la estropearían *[deducido]*.
  - **Restaurar**: las que estaban en marcha se reanudan de una en una. Si su carpeta ya no está, se dice y no se crea otra.
  - **Cerrar**: primero la salida educada del descriptor y después el árbol entero.
  - **Cuándo se pregunta a git**, por el punto 10 de «Lo que ya no cuadra». La rama y el adelanto, con órdenes que no abren los archivos (`rev-parse` y `rev-list`; con la segunda, *[deducido]*): al abrir, cada vez que cambia el estado y cuando lo pide el usuario. Los cambios sin guardar, que son `git status`: al abrir, cuando deja de haber algo trabajando y cuando lo pide el usuario, **y nunca mientras algún registro trabaje**, tampoco a mano. Lo dice el dato aparte de P34, y no el estado: una sesión que «necesita respuesta» puede tener otra conversación escribiendo. Mientras tanto se enseña lo último que se supo, con su hora.
  - **El precio**: con una orden en segundo plano que no acaba, los cambios no se ponen al día. Si P50 confirma que pasa con Claude Code, se puede permitir a mano solo en él, que no trunca los archivos que edita; los programas que lanza sí pueden hacerlo.
- **Qué no**: que el agente siga vivo con la app cerrada es del hito 4. Aquí muere y se reanuda.
- **Tests**: con un anfitrión y un git de mentira, y con `fake-agent`: fallo en cada paso de crear; matar entre escribir y renombrar; un `sessions.json` roto, de otra versión y vacío; dos gestores a la vez; cincuenta sesiones; con la raíz bloqueada y un hijo trabajando, el git de mentira no recibe ningún `status`, y al acabar el hijo, uno.
- **Hecho cuando**: `cargo nextest run -p tg-sessions`, y la nota 0016 cuenta lo decidido. **Hecho en local el 2026-12-27**, por delegación del usuario, en un solo cambio y no en dos (nota 0016, punto 10). Lo que se aparta de lo de arriba: si la app muere dos veces seguidas nada más reanudarlas, a la tercera no reanuda ninguna y lo dice; deshacer una creación se niega si se perdería algo, y entonces la sesión se queda, parada y con su error; con un agente que no cuenta en qué está, los cambios sin guardar solo se miran a mano; y una sesión se puede quitar dejando su carpeta. Lo que deja para P41, P42, P43 a P46, P48 y P50 está en el punto 11 de la nota. Pasa en el CI *[ejecución 52177549947, commit `5987e13`]*.

#### P41. `tg-core`: órdenes y eventos

- **Depende de**: P40. **Tamaño**: 3 a 5, en dos cambios: las sesiones; y las consultas que piden P46 y P47.
- **Qué**: buscar agentes, crear, reanudar, parar, archivar, marcar como vista y quitar un worktree; y los eventos con la lista de agentes, la de sesiones y cada cambio.
  - **Las consultas**, porque una vista solo puede hablar con el núcleo por `CoreHandle`: qué hay en una carpeta (si es un repositorio, su raíz, sus ramas y la actual), para P46; volver a mirar git en una sesión; y apuntar que ya se ha elegido pantalla principal, y preguntarlo, para P47. Lo último va en un archivo aparte, con su orden y su evento: `SaveSurface` apunta la que se ve, y la app la manda sin que nadie haya elegido (`crates/core/tg-core/src/api.rs:91-99` y `:190-194`).
  - **Lo que toca de otro crate**: `tg-shell` trata uno a uno todos los eventos del núcleo (`crates/ui/tg-shell/src/shell.rs:562-607`), y con uno nuevo no compila. El mismo cambio los añade ahí sin hacer nada con ellos; lo que hagan es de P45.
  - El terminal de una sesión es uno más, con su `Opened` y sus `Updated`: la vista del terminal no cambia. Abrir con otro programa y con `KillTree` es interno: **la interfaz nunca manda un programa que ejecutar**, solo el agente y la carpeta. Aquí se quitan también las variables de otros agentes, junto a las de otros terminales (`crates/core/tg-core/src/env.rs:12-18`).
- **Tests**: de integración por `CoreHandle`, como los que hay; que dejar de leer eventos no acumula memoria con diez sesiones.
- **Hecho cuando**: `cargo nextest run -p tg-core -p tg-shell`. **Hecho en local el 2026-12-27**, por delegación del usuario (nota 0010, última sección). Lo que se aparta de lo de arriba: va en un solo cambio y no en dos; hasta que alguien pide algo de las sesiones el núcleo no toca nada suyo, y reanudarlas al abrir lo pide la interfaz, que es quien sabe cuándo hay ventana y lo que mide; el terminal de una sesión tiene su `Opened` y sus `Updated` solo mientras se enseña, y así una tapada no hace fotogramas; `Command::Close` no cierra el de una sesión; y toca también `tg-app` (`--data` y lo que se espera al cerrar) y los tests de `tg-ui` y `tg-terminal-view`, que montan la configuración del núcleo. Lo que tienen que saber P42, P44 a P48 y P50 está en el punto 11 de esa sección. CI en verde en los cuatro runners el 2026-12-27 *[ejecución 52136246653, commit `259535c`]*.

#### P42. La batería de `fake-agent`

- **Depende de**: P37 y P41. **Tamaño**: 1 a 2.
- **Qué**: tests de extremo a extremo de `tg-core`, sin interfaz. Es la prueba de los criterios 1, 2, 4 y 8.

  | Guion | Qué comprueba |
  |---|---|
  | Tres a la vez, en tres worktrees | Criterio 1 |
  | Matar el núcleo desde fuera y arrancar otro | Criterio 2. En Windows, además, que no queda ningún agente vivo |
  | Trabaja, pide permiso, sigue, termina, sale | Los estados, en orden |
  | Sale de golpe trabajando | «Terminada», con su código |
  | No cuenta nada | «Sin estado», y todo lo demás funciona |
  | No hace caso de Ctrl+C | Se cierra igual, dentro del plazo |
  | Lanza hijos y nietos | No queda ninguno. En Linux y macOS, menos los que `KillTree` dice que se escapan (`crates/core/tg-pty/src/spec.rs:141-150`) |
  | Reanudar sin conversación | Empieza otra, y se dice |
  | 100 MiB de salida en una mientras otra pide permiso | El aviso de la segunda no espera |
  | Archivos trampa donde guardan lo suyo los agentes | Criterio 8 |
- **Hecho cuando**: `cargo nextest run -p tg-core` en local; los criterios, en los cuatro runners. Ningún guion tarda más de 5 segundos sin decir por qué. **Hecho en local el 2026-12-27**, por delegación del usuario (nota 0010, «Decisiones (2026-12-27), paquete P42», con la prueba de cada fila). Lo que se aparta de lo de arriba: a Claude Code, si la app muere antes de que se le escriba nada, hay que pedirle una conversación nueva; no empieza otra él solo, y P44 tiene que ofrecerlo. El número de proceso de un agente no se apunta en `sessions.json`. Salió un fallo de `tg-pty`, arreglado ese mismo día, primero para los agentes y después, en otro cambio, para git y los shells (nota 0003, «Decisiones (2026-12-27)», «nacer dentro del job» y «un programa sin terminal también nace dentro del job»). Pasa en el CI *[ejecución 52177549947, commit `5987e13`]*.

### Fase C. La interfaz

Antes de cada uno se lee `docs/identidad-visual.md`. Las medidas y los tiempos de la barra ya están en `tg-ui` (`SESSION_ROW_HEIGHT`, `SIDEBAR_WIDTH`, `DURATION_ATTENTION` y los demás): no se escribe ninguno a mano.

#### P43. `tg-ui`: el dibujo de un estado

- **Depende de**: P31. **Tamaño**: 1.
- **Qué**: el icono, el texto y el color de cada estado, en una sola pieza que usan la barra y los paneles; los tres puntos de «trabajando», con un paso cada 500 ms, quietos sin foco y con el movimiento reducido; y los iconos que el kit no incrusta de serie, con `icon_assets!` (`docs/identidad-visual.md:419`). «Sin estado» y «acabó con un error» entran también en la tabla de ese documento, marcados como propuesta mientras no conteste el usuario (punto 5). La fila nueva va en la línea en blanco que sigue a la tabla (`:411`), para no mover las que citan otros documentos.
- **Hecho cuando**: `cargo nextest run -p tg-ui`, con un test que compara la tabla del documento con el código, como los que hay, y otro que cuenta los renders de los puntos. **Hecho en local el 2026-12-27**, por delegación del usuario (nota 0011, «Decisiones (2026-12-27), el estado de una sesión»). La pieza es `SessionStatus`. Lo que deja para los siguientes: el punto de 6 px del final de la fila y la hora (P44), el anillo (P45), y `session_label` para el texto de un aviso (P48). CI en verde en los cuatro runners el 2026-12-27 *[ejecución 52136246653, commit `259535c`]*; falta verlo en una pantalla.

#### P44. `tg-agents-view`: la barra de sesiones

- **Depende de**: P41 y P43. **Tamaño**: 2 a 4.
- **Qué**: crate nuevo, para el panel de tipo `Agents` que hoy sale vacío. Sesiones agrupadas por proyecto, con dos líneas por fila: nombre y agente; estado y «desde 14:32». La rama, los cambios y el adelanto, donde quepan. Las que esperan llevan el texto en seminegrita y el punto. Ratón, teclado y lector de pantalla. Sin sesiones, dice cómo crear una y qué agentes ha encontrado.
- **Qué no**: ni consumo, que es del hito 6, ni diffs, que son del 3.
- **Tests**: con `TestAppContext`; que un evento que no cambia nada a la vista no repinta (`docs/identidad-visual.md:395`).
- **Hecho cuando**: `cargo nextest run -p tg-agents-view`, y la nota 0017. **Hecho en local el 2026-12-27**, por delegación del usuario (nota 0017). Lo que deja para los siguientes: montarla en la ventana y quitar de `tg-shell` lo que ahora está en `tg-ui` (P48, punto 1 de la nota); el ancho de fábrica, que hoy da 230 px y no 260 (P47); y verla en una ventana y medir lo que cuesta (P50). No lleva los filtros del documento de identidad, y en su lugar cuenta las que esperan: es una propuesta. Pasa en el CI *[ejecución 52177549947, commit `5987e13`]*.

#### P45. `tg-shell`: los paneles de sesión y el anillo

- **Depende de**: P31, P41 y P43. Puede ir a la vez que P44: se encuentran en `tg-app`. **Tamaño**: 3 a 5, en dos cambios: los paneles; el anillo, las acciones y las preguntas al cerrar.
- **Qué**:
  - Un panel de sesión es un `TerminalPanel` que no abre un shell: enseña el terminal de la sesión. Tiene que ser de ese tipo porque el reparto de eventos lo busca así (`crates/ui/tg-shell/src/panel.rs:109`). Al acabar el agente **se queda**, con su código y qué se puede hacer: reanudar, empezar otra o archivar.
  - **Quién hace la vista de un panel** se busca hoy con el `PanelKind` entero (`crates/ui/tg-shell/src/panel.rs:63` y `:105`), y a quien la hace solo le llega el `PanelId` (`:55`). Con el `SessionId` dentro (P31), cada sesión sería una clave distinta y saldría como una zona vacía. Se busca por la clase de panel, sin el identificador, y a quien la hace le llega el `PanelSpec` entero *[decidido aquí]*.
  - **El estado del dock** guarda de cada panel su clase y su número (`crates/ui/tg-shell/src/convert.rs:77-105`). Tiene que llevar también el `SessionId`, o al mover un panel de sesión no se podría volver a leer la disposición: **hecho en P31**. Falta lo que pasa al volver a la disposición de fábrica: solo conserva los paneles de los tipos que hay en ella (`crates/ui/tg-shell/src/tree.rs:359-367`), así que los de sesión se quitan sin decirlo *[medido en P31]*.
  - El anillo de 2 px con sus dos pulsos, que se queda fijo hasta que el usuario va a la sesión (`docs/identidad-visual.md:407`). No cambia el tamaño del terminal.
  - Acciones para la paleta y los atajos: sesión nueva, ir a la siguiente que espera, reanudar, parar y archivar.
  - Cerrar un panel de sesión no la para sin preguntar si algo suyo está trabajando, que es el dato aparte de P34; cerrar la ventana con alguna así pregunta una vez.
  - Un ancho mínimo para la zona de los agentes: 200 px (`docs/identidad-visual.md:450`), y no el 18 % que toque.
- **Qué no**: el mismo terminal en dos vistas a la vez. La nota 0012 (punto 29) dice qué se rompe.
- **Tests**: como los que hay, con `fake-agent` de verdad en los de programas; dos sesiones, cada una en su panel y con su vista; una disposición con un panel de sesión, de ida y vuelta por el dock.
- **Hecho cuando**: `cargo nextest run -p tg-shell`. **Hecho en local el 2026-12-27**, por delegación del usuario (nota 0013, «Decisiones (2026-12-27), paquete P45»). Lo que se aparta de lo de arriba: hay una acción más, empezar otra conversación; quitar o archivar una sesión cierra su panel; y al cerrar la ventana cuentan también las sesiones a las que se les está haciendo la carpeta. Lo que tienen que saber P44, P46, P47, P48 y P50 está en el punto 56 de la nota. Pasa en el CI *[ejecución 52177549947, commit `5987e13`]*, y se ha visto en una ventana (P50).

#### P46. `tg-agents-view`: sesión nueva

- **Depende de**: P44. **Tamaño**: 1 a 2.
- **Qué**: el cuadro que pide el agente, entre los instalados, la carpeta o el repositorio, el nombre de la tarea, la rama de la que sale y si va en su propio worktree, que es lo de serie. Los errores de P33 salen aquí, con sus palabras. Con tres campos ya puestos, crear otra igual es un Intro. **No pide el primer mensaje**: eso se le escribe al agente en su terminal.
- **Hecho cuando**: `cargo nextest run -p tg-agents-view`. **Hecho en local el 2026-12-27**, por delegación del usuario (nota 0017, «Decisiones (2026-12-27), paquete P46»), en dos cambios: lo que pide de `tg-ui`, y el cuadro. No es el diálogo de GPUI Kit, así que **quien monta la ventana tiene que ponerlo encima** (P48, punto 12 de la nota). Dos cosas de aquí no salieron como dice el «Qué»: que haya cambios sin guardar no se mira, porque el núcleo no lo dice, y se avisa siempre; y los avisos de una que se acaba de crear con el cuadro ya cerrado salen en la barra. Pasa en el CI *[ejecución 52177549947, commit `5987e13`]*, y se ha visto en una ventana (P50).

#### P47. El selector de pantalla principal

- **Depende de**: P41 y P44. Sin respuesta del usuario al punto 4, se hace lo recomendado. **Tamaño**: 2 a 4, en cuatro cambios:
  1. `tg-shell`: sus tests dejan de usar las disposiciones de fábrica como ejemplo de tres paneles y llevan las suyas. Solo en `crates/ui/tg-shell/src/shell/tests.rs` las nombran 50 líneas, y muchas cuentan con la zona del editor.
  2. `tg-types`: las de fábrica de terminal y de agentes, sin la zona vacía del editor.
  3. `tg-shell`: la vista.
  4. `tg-app`: cuándo sale.
- **Qué**: la primera vez, antes de la ventana normal, dos opciones con un dibujo de cada disposición, y la del editor apagada. Se puede cambiar después, desde la paleta. Hoy la app arranca siempre con el terminal delante (`crates/bins/tg-app/src/session.rs:21-22`) y apunta la que se ve, así que «no hay nada apuntado» no distingue a quien ya usaba la app: hace falta apuntar que se ha elegido, con la orden de P41.
- **Hecho cuando**: `cargo nextest run -p tg-types -p tg-core -p tg-shell -p tg-app`, con un test de que sale una sola vez, y otro de que a quien viene del hito 1 le sale también una. **Hecho en local el 2026-12-27**, por delegación del usuario (nota 0013, «Decisiones (2026-12-27), paquete P47», y nota 0014, la suya). Lo que se aparta de lo de arriba: los dibujos son los de las disposiciones que tenga guardadas el usuario; cerrar el único terminal ya no deja sola la barra de sesiones, y «Nuevo terminal» no la tapa; y «Poner el editor delante» no sale en la paleta mientras no haya editor. Con los agentes delante, lo primero que se ve es «Nueva sesión», que abre el cuadro de P46. Se ha visto en una ventana (P50).

#### P48. `tg-app`: avisos del sistema y cableado

- **Depende de**: P44 a P47. **Tamaño**: 1 a 2.
- **Qué**: montar lo anterior y los avisos, con los de GPUI: `show_system_notification`, `dismiss_system_notification` y `on_system_notification_response` (`gpui-pre` 0.3.15, `src/app.rs:2119-2160`), que están en los tres sistemas. Uno por sesión: el nuevo sustituye al anterior, y se retira cuando la sesión deja de esperar o el usuario va a ella. Al pulsarlo, la ventana pasa delante y se va a esa sesión. Pide poner antes la identidad de la app (`set_app_identity`); hay que comprobar que es la misma que pone Velopack en su acceso directo, o en la barra de tareas saldrían dos iconos *[deducido]*. En una compilación de desarrollo, otra identidad.
- **Tests**: la plataforma de mentira de GPUI apunta los avisos y simula que se pulsan (`src/app/test_context.rs:459-476`).
- **Hecho cuando**: `cargo nextest run -p tg-app`, y `cargo build -p tg-app --release`. **Hecho en local el 2026-12-27**, por delegación del usuario (nota 0014, «Decisiones (2026-12-27), paquete P48», y nota 0013, punto 59). Lleva además el icono, dibujado por `cargo xtask icon`, y una sola pregunta de antes de parar, la de la barra, en los paneles y al cerrar la ventana. Lo que se aparta de lo de arriba: en Linux un aviso no se puede retirar ni sustituir, porque GPUI no lo hace, y en macOS no sale ninguno hasta que haya un paquete. El cuadro de P46 se conectó después (nota 0014, puntos 45 y 46). Pasa en el CI, y el instalador con el icono, en su workflow. Falta ver los avisos de verdad (P50).

### Fase D. Comprobarlo y cerrar

#### P49. El humo nocturno con los agentes de verdad (condicional)

- **Solo si** el repositorio es público, y lo es desde el 2026-12-27. **Depende de**: P38. **Tamaño**: 1 a 2.
- **Qué**: lo que pide `docs/plan.md:358` y dejó para aquí el hito 1 (`docs/plan-hito-1.md:340`): en `nightly.yml`, los tres agentes en una versión fijada, sin sesión iniciada, hasta su primera pantalla. No bloquea nada.
- **Hecho cuando**: dos noches seguidas en verde. **Escrito el 2026-12-28**, por delegación del usuario (nota 0015, «Decisiones (2026-12-28), paquete P49»): el trabajo `agentes` de `nightly.yml`, en Windows, Linux y macOS, con `cargo xtask first-screens` y el modo `--first-screen` de `agent-smoke`, que solo va en un CI y no usa ninguna cuenta. El 2026-12-28 corrió dos veces seguidas, lanzado a mano, y las dos en verde en los tres sistemas (nota 0015, «las primeras vueltas»). Falta que vaya solo cada noche.

#### P50. En una ventana, y las medidas

- **Depende de**: P48; con agentes de verdad, del permiso. El cambio aparte de `tg-pty` que pedía, que al matar la app no quede un git parado para siempre, está hecho desde el 2026-12-27 (nota 0003, «Decisiones (2026-12-27), un programa sin terminal también nace dentro del job»). **Tamaño**: 1 a 2.
- **Qué**: guiones nuevos en `docs/decisions/0014-datos/`, como los del hito 1, con `fake-agent`: tres sesiones, matar la app y volver, el anillo, un aviso, el selector. Los renders y la CPU con una sesión trabajando (criterio 7), la memoria con tres sesiones, y el arranque con tres por reanudar. Y a mano, con permiso, lo mismo con al menos dos agentes de verdad, y los dos casos con otra cosa trabajando (P34): una orden en segundo plano cuando el agente ya ha acabado, y una petición de permiso mientras algo sigue.
- **Hecho cuando**: las cifras están en la nota 0017, separando lo medido de lo deducido. **Hecho con `fake-agent` el 2026-12-28**, por delegación del usuario (nota 0017, «Decisiones (2026-12-28), paquete P50»). Falta todo lo de los agentes de verdad, que pide el permiso, y ver y pulsar un aviso en la pantalla.

#### P51. Uso y cierre

- **Depende de**: todo. **Tamaño**: 2 a 3, más la semana del usuario.
- **Qué**: la semana de uso; los criterios, uno a uno; `AGENTS.md`, `README.md` y `docs/plan.md` al día; y subir GPUI, como en cada hito (`AGENTS.md:76`), con lo que pida Rust antes y aparte.
- **Hecho cuando**: cada criterio tiene su prueba citada. **Al día el 2026-12-28**, por delegación del usuario: la tabla de «Criterios de salida» dice de cada uno dónde está su prueba, y GPUI está subida (nota 0011). El hito **no está cerrado**: faltan los agentes de verdad (criterios 1, en su parte (b), y 5), ver y pulsar un aviso en la pantalla (6), y que el usuario mire lo nuevo y lo use una semana (10 y 11).

## Orden, y qué va a la vez

```
P31 ─┬─ P34 ── P35 ─┬─ P38 (con permiso)
     │              │
     └─ P43         ├─ P40 ── P41 ─┬─ P42
P32 ── P33 ─────────┤              ├─ P44 ── P46 ─┐
P36 ────────────────┤              └─ P45 ────────┼─ P47 ── P48 ── P50 ── P51
P39 ────────────────┘                             │
P37 ───────────────── (para P42)                  │
```

- **A la vez desde el primer día**: P31, P32, P36, P37 y P39 no dependen de nada y tocan crates distintos, salvo `tg-core`: P31 y P36 cambian en él un test, y el último cambio de P39 mueve código del mismo archivo que toca P31, así que va después. Con dos agentes, uno lleva P31, P34 y P35, y otro, P32, P33 y P36.
- **P40 y P41 son el cuello de botella**: los hace uno solo, y conviene que sea el mismo.
- **P44 y P45** van a la vez en cuanto P41 tenga sus tipos, aunque no esté acabado.
- **Lo que choca al juntar**: `Cargo.lock` y `[workspace.dependencies]`, con cada crate nuevo.

## El gasto del CI

**Resuelto el 2026-12-27.** Los minutos incluidos de un repositorio privado no bastaban, y en uno público los runners normales no gastan minutos: los cuatro sistemas pasan ya en cada subida a un PR. Lo de abajo se queda por lo que dice de las cachés. Lo que tardó el CI en cada sistema, con GPUI (0001:462):

| | Con la caché hecha | Sin ella |
|---|---|---|
| Linux y macOS | unos 6 minutos, y 2 | unos 19 minutos, y 6 |
| `windows-2022` y `windows-2025` | unos 9 minutos, y 10 | unos 15 minutos, y 16 |

**Cuándo no hay caché.** No es al cambiar `Cargo.lock`, aunque lo dijera un comentario de `.github/workflows/ci.yml`. Si no hay una caché con la clave exacta, la acción recupera la anterior y se compila solo lo que ha cambiado *[leído, `Swatinem/rust-cache`, commit `d1527c8`, `src/config.ts:133` y `src/restore.ts`]*:

| Ejecución | `Cargo.lock` | Caché, en los cuatro sistemas | `xtask check` en `windows-2025` |
|---|---|---|---|
| 51815293209 | Una línea más | La anterior | 395 s |
| 51818510300 | Una línea más | La anterior | 385 s |
| 51821449970 | Igual | La exacta | 486 s |

*[Medido en los registros del CI.]* Un crate nuevo del workspace se compila siempre, con caché o sin ella; y las dependencias de fuera que pide este hito ya están en `Cargo.lock`.

**Lo caro es no tener ninguna que valga**, y pasa en tres casos *[leído, https://docs.github.com/en/actions/reference/workflows-and-actions/dependency-caching y `src/config.ts:98-133`]*:

- En la primera ejecución de cada PR y en la primera a mano de cada rama, si `main` no tiene una: solo pueden usar las suyas y las de `main`. Un repositorio nuevo empieza sin ninguna. Desde el 2026-12-27, la de compilación solo la guarda `main`.
- Al cambiar la versión de Rust o una variable del workflow que empiece por `CARGO` o por `RUST`.
- Cuando GitHub las borra: a los 7 días sin usarse, o al pasar de 10 GB entre todas.

**Los cuatro sistemas van dos veces**: en el PR, y otra vez al llegar a `main`, porque `ci.yml` los lanza con cada push a esa rama *[leído]*. La segunda es la que deja una caché que pueden usar todos los PR.

Lo que se decidió cuando era privado, y lo que queda de ello *[decidido aquí]*:

1. **Se subía por entregas**, no por paquete ni por commit. Ya no hace falta, pero el orden vale igual. Cada paquete es un commit, como hasta ahora, y se comprueba en local.

   | Entrega | Qué lleva | Por qué ahí |
   |---|---|---|
   | 0 | Las fases C y D del hito 1 | Van delante, y ya están escritas |
   | 1 | P31 a P37, y P39 | Las piezas sueltas: lo que falle en Linux o en macOS sale antes de que se apoye nada en ellas |
   | 2 | P40 a P42 | Aquí se cumplen los criterios 1, 2 y 4 en los tres sistemas |
   | 3 | P43 a P48 | La interfaz, entera |
   | 4 | P38, P50 y el cierre | P38, si hay permiso antes, va con la entrega que toque |

2. **Antes de subir**: `cargo xtask check` en local y clippy para Linux y macOS con la receta de la nota 0003.
3. **Los cuatro sistemas, en cada subida al PR**. Ya no hay que lanzarlos a mano antes de `main`.
4. **Lo que se espera**, de principio a fin y no sumando los sistemas *[deducido de lo medido en la nota 0001]*:

   | | Con caché | Sin ella |
   |---|---|---|
   | Una subida a un PR | unos 10 minutos | unos 35 |
   | Lo mismo en `main`, que compila además la app | algo más | hasta 50 |
   | El tope del trabajo | 60 | 60 |
   | **Lo que gasta** | **nada** | **nada** |

   Vale mientras el repositorio sea público y los runners sean los normales de GitHub: los más grandes se cobran siempre.

**Lo que más conviene ver pronto en Linux y macOS** son P33, P40 y P42, por rutas, bloqueos de archivos y procesos.

## Riesgos

| Riesgo | Señal | Plan B |
|---|---|---|
| Un agente cambia cómo cuenta su estado, o deja de hacerlo | P38 o el humo nocturno no ven un estado que antes sí | La sesión sale «sin estado» y sigue funcionando. Solo si pasa en dos agentes a la vez se estudian las reglas de pantalla de Sikemux |
| opencode dice «en reposo» y no «terminado» | «Lista para revisar» no sale, o sale al interrumpirlo | Ajustar la regla en su definición. No se enciende su opción por él: es su configuración |
| `--no-daemon` o `--standalone` no van bien, o gastan demasiado | P38: no arranca, no reanuda, o tres sesiones pasan de lo razonable | Dejar el servidor compartido, y lanzarlo Termigod aparte, fuera de cualquier sesión. Pide otra nota |
| Reanudar abre la conversación que no es | P38, o el usuario lo ve | Reanudar por identificador donde lo haya, y preguntar donde no |
| Una sesión con algo en segundo plano no sale nunca de «trabajando» | P50, o la semana de uso | Es lo que dice el agente, y se enseña así. Si molesta, y P50 ve cómo distinguir que la raíz solo espera a sus hijos, se añade esa regla a la definición de ese agente |
| La confianza se pide en cada worktree nuevo, y no una vez por repositorio | P38, pregunta 4; o el usuario se queja en la semana de uso | Reutilizar worktrees de tareas acabadas. No se escribe en la configuración del agente para saltársela |
| Un agente se queda vivo en Linux o macOS al matar la app, y se reanuda otro encima | El guion de matar, en esos runners (P42), y P50 con los de verdad: en macOS se quedaría uno que no haga caso de SIGHUP | Apuntar su número de proceso en `sessions.json` y no reanudar mientras viva |
| Git le rompe una escritura al agente | Un error 1224, o «Failed to write file», en Codex | No ejecutar `git status` mientras algo trabaja ya lo evita casi siempre. Si no, quitar la consulta automática y dejar solo la manual |
| El repositorio sigue privado y el CI no llega (ya no aplica: es público desde el 2026-12-27) | — | — |
| Los agentes no escriben la interfaz con fiabilidad | Más del 30 % de los cambios de interfaz con más de tres iteraciones. En el hito 1 van 14 cambios, ninguno con más de dos *[medido con `git log`]* | `docs/plan.md:396` |
| Un proveedor cambia sus condiciones | La revisión mensual (`docs/plan.md:421`) | Apagar ese agente en su definición |
| El alcance | El hito dobla su estimación | Se recorta en este orden: P49, el selector (P47), `.worktreeinclude`, el adelanto y el retraso de la rama. No se recorta reanudar, ni los estados, ni tests |

## Estimación

**Todo es deducido.** En días del mismo tipo que los del plan del hito 1:

| Fase | Paquetes | Días |
|---|---|---|
| A. Piezas sueltas | P31 a P38 | 11 a 16 |
| B. El núcleo de las sesiones | P39 a P42 | 8 a 14 |
| C. La interfaz | P43 a P48 | 10 a 18 |
| D. Comprobarlo y cerrar | P49 a P51 | 4 a 7, y la semana de uso |
| Total | | 33 a 55 |

**Esos días no son días de calendario.** El hito 1 se estimó igual, y cada día de trabajo de los agentes cundió como unos 8 a 15 de los estimados:

| Paquete | Estimado, en días |
|---|---|
| P3 a P6 | 3,5 a 7 |
| P7 y P8 | 4 a 7 |
| P9 | 4 a 7 |
| P10 | 1 a 2 |
| P12 y P13 | 2 a 4 |
| P14 y P15 | 5 a 8 |
| P16 y P18 | 6 a 11 |
| P17 | 1 a 2 |
| P19 y P20 | 3 a 5 |
| P21 | 3 a 5 |
| P22 | 5 a 10 |
| P23 y P24 | 6 a 10 |
| P25 a P27 | 7 a 11 |
| **Total** | **50,5 a 89** |

*[Las estimaciones, de `docs/plan-hito-1.md`.]* Varios paquetes se hicieron a la vez.

Con ese mismo ritmo, 33 a 55 días serían de dos a siete de calendario. **No hay que contar con ello**: aquí P38, P50 y la semana de uso esperan a una persona. Lo prudente es de una a dos semanas hasta tener la app con sesiones, y de tres a cinco hasta cerrar. Los 2 o 3 meses de `docs/plan.md:305` quedan como techo: si se llega, algo va mal y se recorta.

## Fuera del hito 2

- Que los agentes sigan vivos con la app cerrada, y los bloques de comandos (hito 4).
- Ver y comentar diffs, el editor, y darle contexto del editor al agente (hito 3).
- ACP, el app-server de Codex, el consumo de tokens y Gemini o Antigravity (hito 6).
- El PR y el estado del CI de cada sesión, los puertos, y que un agente lance a otros.
- Copias de seguridad de un worktree antes de quitarlo, como hace Paneflow. Aquí, si hay algo sin guardar, no se quita.
- Agentes instalados como `.cmd`, y en WSL.
- OSC 7577, un protocolo nuevo con el que un programa dice cómo se le reanuda (`reference/paneflow/ARCHITECTURE.md:1549-1564`). Si Claude Code o Codex lo adoptan, sustituye a parte de P35. **Codex 0.180.0 ya lo tiene, menos en Windows** (`codex-rs/tui/src/app/terminal_resume.rs:37`), y opencode 2.6.7 lo tiene a medias (`packages/cli-rs/parity/deviations/N04-program-resume.md`): lo encontró P35.

## Cambios que este plan pide en otros documentos

Cada uno, en su sitio y en el paquete que lo provoca:

- `docs/plan.md:181` (`gix`), en P32; `:245-256` (los traits), en P34; `:261` (puertos y PR), en P33; `:307` (heurísticas y OSC 99), en P34; `:175` (guardar en disco, en `tg-settings`), en P39; `:41` (el selector), en P47.
- `docs/identidad-visual.md:404-410`, «sin estado» y el error, en P43, como propuesta mientras no conteste el usuario.
- `AGENTS.md:62`, la excepción de «Un crate por cambio», en P31.
- `AGENTS.md:17`, en P38: `agent-smoke --agent`, y la frase «No manda ningún mensaje ni contesta a ningún diálogo», que con `--status` y el permiso expreso de ese día pasa a ser que manda dos mensajes fijos y sigue sin contestar a ningún diálogo.
- `AGENTS.md`, en P40: no leer ni escribir nada de un agente, y no ejecutar `git status` ni `git diff` en un worktree mientras algo trabaja en él.
- `README.md`, la línea del estado, en P51.
