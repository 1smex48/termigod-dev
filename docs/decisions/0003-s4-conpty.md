# 0003 — S4: ConPTY y la capa de pseudoterminal en Windows

- **Fecha:** 2026-11-30
- **Estado:** decidida el 2026-12-17, por delegación del usuario: cargador propio en `tg-pty`, par 1.25.261109001, `kill` que mata el árbol y un cierre distinto para el terminal de usuario y para la sesión de agente, soporte desde la build 10.0.26100 en x64 y forma aprobada del trait `Pty`; ver "Decisiones (2026-12-17)", al final. Hasta entonces era una propuesta, pendiente de revisar junto con las otras decisiones del hito 0. Verificada el 2026-12-01; ver "Verificación" al final. Revisada el 2026-12-18 en la revisión del hito 0, por delegación del usuario: aceptada, y cambiada en el motivo de los 3 s del cierre de una sesión de agente, con 19 salidas más de Claude Code, y en quién decide subir a CI los tests de `tg-pty`; el riesgo de claude con el par 1.25 sigue abierto; ver "Decisiones (2026-12-18)", punto 2.
- **Prototipo:** S4 de `docs/plan.md` ("Cargador propio de ConPTY frente a `portable-pty` y al ConPTY del sistema, en pwsh 7, cmd y Git Bash"). Código en `spikes/s4-conpty/`. En esta copia no están los prototipos que cita esta nota, salvo sus guiones de descarga, ni sus resultados.

## Resultado frente a los criterios

Se comparaban dos cosas distintas: **qué ConPTY** se usa (el que trae Windows o el par `conpty.dll` + `OpenConsole.exe` empaquetado) y **quién lo carga** (`portable-pty` o un cargador propio). El resultado depende casi por completo de lo primero.

| Criterio del plan | ConPTY de Windows | Par empaquetado 1.24 |
|---|---|---|
| Shift+Enter | **Pasa el transporte.** `ESC[13;2u` llega byte a byte a una sonda. Sin probar con un agente. | **Pasa el transporte.** Igual. |
| Sin parpadeo con modo 2026 | **Falla.** Las marcas llegan antes que el texto que debían envolver, y la consulta por el modo la contesta ConPTY con "no lo conozco". | **Pasa.** Marcas y texto en orden; la consulta llega al terminal y la respuesta vuelve. |
| Salida limpia | **Pasa.** | **Pasa.** |
| Redimensionar | **Pasa.** El hijo ve el tamaño nuevo en 50 ms o menos, que es cada cuánto mira la sonda. Qué repinta se midió después en `spikes/s3c-nucleo-conpty/` (sección E, cuatro redimensionados): la pantalla entera, línea a línea y casi siempre con `ESC[K` al final de cada una. Al encoger manda antes `ESC[8;filas;columnast`, y en 3 de los 4 acaba con una posición de cursor. Repintar no deja iguales las pantallas: tras encoger a 20 columnas, ninguna fila de los núcleos coincide con las del anfitrión. | **Pasa.** Igual en el tamaño. No repinta: tras `ResizePseudoConsole` el 1.24 no emitió nada, y el 1.25 solo `ESC[6n` y, tras la respuesta del terminal, una posición de cursor (`spikes/s3c-nucleo-conpty/`, sección E). |
| Matar | **Pasa.** | **Pasa.** |
| Volcado de 100 MB sin bloqueo | **Pasa** con un programa nativo, a unos 19 MB/s. Ningún shell se bloquea, pero `cat` de Git Bash pierde un byte cada 32.768 (ver más abajo). | **Pasa**, a 110–170 MB/s. Lo mismo con `cat` de Git Bash. |

"Sin parpadeo" no se midió con los ojos: el prototipo no pinta nada. Se midió su causa, que es el orden en que llegan las marcas de salida sincronizada y el texto.

Con cualquiera de los dos cargadores el resultado es el mismo, celda por celda. En `matar` y `salida-eof` eso se debe en parte a cómo se decide el PASA: la diferencia entre cargadores (nieto vivo tras `kill`, fin de flujo que no llega sin cerrar) está en el detalle de cada celda y en las trampas 5 y 10.

## Decisión propuesta

**Decidido el 2026-12-17: capa `tg-pty` propia sobre `windows-sys`, que carga siempre el par empaquetado por su ruta completa.** Ni fork de `portable-pty` ni `portable-pty` tal cual, tampoco como puente. Ver "Decisiones (2026-12-17)", punto 1, con lo que la revisión añadió a esta sección.

Por qué:

1. **Lo que arregla el terminal es el par empaquetado, no la librería de Rust.** Hay que empaquetarlo en cualquier caso. Con el ConPTY de Windows, Claude Code no llega a usar la salida sincronizada: pregunta si existe, ConPTY contesta por su cuenta que no, y Claude Code no la activa. Con el par empaquetado la pregunta llega al terminal y Claude Code la usa (medido, ver "Qué pide Claude Code al arrancar"). Que con el ConPTY de Windows no la active por culpa de esa respuesta es una deducción de dos medidas: ahí la pregunta no llega al terminal y no hay ninguna marca en las capturas.
2. **`portable-pty` decide cosas que `tg-pty` necesita decidir.** Las cuatro están medidas. Cargando siempre el par, solo la segunda y la tercera siguen teniendo efecto: la primera solo cuelga con el ConPTY de Windows y la cuarta se evita cargando antes el par por su ruta completa. Esa precarga es un ajuste global del proceso, no algo que `tg-pty` decida por sesión, y si la DLL no carga, `portable-pty` usa en silencio el ConPTY de Windows. Hay una quinta, encontrada en la verificación: pasa siempre los mismos flags y no deja elegir cómo mide el par la anchura de los glifos.
   - Crea el pseudoterminal siempre con `INHERIT_CURSOR`. Con el ConPTY de Windows eso significa que, si el terminal no contesta a `ESC[6n`, el hijo no arranca nunca.
   - No llama a `ReleasePseudoConsole`. Sin esa llamada el lector no recibe fin de flujo cuando el shell sale: hay que vigilar el proceso aparte y cerrar a mano.
   - `kill` mata solo al hijo directo. Los nietos (el agente lanzado desde el shell) siguen vivos hasta que se cierra el pseudoterminal.
   - Busca `conpty.dll` por su nombre a secas, una vez por proceso. Carga la que encuentre, incluida una que esté en el directorio de trabajo.
3. **La 0.9.0 es de febrero de 2025 y arrastra fallos ya corregidos sin publicar.** Uno, medido: `clone_killer().kill()` devuelve error cuando el kill ha funcionado. Leído en su código, `WinChild::kill` tiene el fallo contrario: no devuelve error nunca, porque se traga el resultado (`src/win/mod.rs:55`).
4. **El cargador propio es pequeño y pasa la batería entera en su camino feliz.** `spikes/s4-conpty/src/pty_own.rs` tiene unas 430 líneas, y usa unas 140 más de `win.rs`. Es código de prototipo, no la base de `tg-pty`: antes de portarlo le faltan un `Drop` que cierre el pseudoterminal, crear el job antes que el proceso, tratar como error el fallo al asignar el job y el de `ResumeThread`, y construir el entorno. La revisión del 2026-12-17 encontró más; la lista completa está en "Decisiones (2026-12-17)", punto 1. `AGENTS.md` ya reserva `unsafe` para `tg-pty`, y el plan ya define un trait `Pty` propio, así que `portable-pty` iría envuelto de todas formas.
5. **Un fork no compensa.** Habría que mantener el código de Unix y de puerto serie de `portable-pty` y su forma de API (maestro y esclavo) para cambiar las cuatro cosas del punto 2, que son justo las líneas que el cargador propio ya escribe.

Dicho sin rodeos: con el par cargado, `portable-pty` tal cual saca la misma tabla (camino c). Elegir cargador propio es cuestión de control y de quién mantiene unas 430 líneas con `unsafe` (unas 570 con lo que usa de `win.rs`), no de pasar la batería.

Qué cambiaría la decisión:

- Si hace falta arrancar el hito 1 antes de escribir `tg-pty`, **`portable-pty` tal cual con el par empaquetado pasa toda la batería** (camino c). Sirve de puente detrás del mismo trait, con dos condiciones: el terminal contesta siempre a `ESC[6n` y a `ESC[c`, y el par se despliega de forma que no se pueda cargar otra `conpty.dll`. El 2026-12-17 se descartó usarlo de puente; queda como forma de revertir (ver "Decisiones (2026-12-17)", punto 1).
- En macOS y Linux no se midió nada. Allí `portable-pty` tal cual es un candidato razonable detrás del mismo trait; se decide al llegar.

## La tabla

`cargo run` en `spikes/s4-conpty/`, ejecución completa del 2026-11-30 (108 casos, 643 s). El detalle de cada celda está en `spikes/s4-conpty/resultados/ultima-ejecucion.md`. Según la sesión, dos pasadas más con el volcado reducido a 2–5 MB dieron la misma tabla; solo queda rastro de una, a 2 MB y sin `claude`, y su informe no se guardó. El informe guardado es anterior a la versión final de `cases.rs`, `term.rs` y `flood.rs`; el 2026-12-01 se repitió en una copia con el código final y sin la prueba `claude` (96 casos, 482 s) y las 132 celdas comparables coinciden.

Entorno: Windows 11 10.0.26100.9974; par empaquetado 1.24.2610.1001 (paquete NuGet `Microsoft.Windows.Console.ConPTY` 1.24.261001001); `portable-pty` 0.9.0; `windows-sys` 0.61.2; PowerShell 7.6.10; Git para Windows 2.55.0; Claude Code 2.1.278. Rejilla de 120×30.

Caminos:

- **(a)** `portable-pty` 0.9.0 + ConPTY de Windows.
- **(b)** cargador propio + par empaquetado.
- **(c)** `portable-pty` 0.9.0 + par empaquetado.
- **(d)** cargador propio + ConPTY de Windows. No lo pedía la tarea; se añadió como control para poder atribuir cada diferencia al cargador o al ConPTY.

El arnés comprueba en cada caso que el proceso anfitrión de consola es el que toca: `conhost.exe` en (a) y (d), `OpenConsole.exe` en (b) y (c).

En cada celda: pwsh / cmd / Git Bash. N/E = no ejecutado.

| Prueba | (a) | (b) | (c) | (d) |
|---|---|---|---|---|
| `2026-orden` | FALLA / FALLA / FALLA | PASA / PASA / PASA | PASA / PASA / PASA | FALLA / FALLA / FALLA |
| `2026-consulta` | FALLA / FALLA / FALLA | PASA / PASA / PASA | PASA / PASA / PASA | FALLA / FALLA / FALLA |
| `kitty-salida` | PASA / PASA / PASA | PASA / PASA / PASA | PASA / PASA / PASA | PASA / PASA / PASA |
| `kitty-entrada` (incluye Shift+Enter) | PASA / PASA / PASA | PASA / PASA / PASA | PASA / PASA / PASA | PASA / PASA / PASA |
| `shift-enter-win32` (extra) | PASA / PASA / PASA | PASA / PASA / PASA | PASA / PASA / PASA | PASA / PASA / PASA |
| `salida-eof` | PASA / PASA / PASA | PASA / PASA / PASA | PASA / PASA / PASA | PASA / PASA / PASA |
| `redimensionar` | PASA / PASA / PASA | PASA / PASA / PASA | PASA / PASA / PASA | PASA / PASA / PASA |
| `matar` | PASA / PASA / PASA | PASA / PASA / PASA | PASA / PASA / PASA | PASA / PASA / PASA |
| `cierre-sin-lector` (trampa) | PASA / PASA / PASA | PASA / PASA / PASA | PASA / PASA / PASA | PASA / PASA / PASA |
| `volcado` 100 MB | PASA / PASA / PASA | PASA / PASA / PASA | PASA / PASA / PASA | PASA / PASA / PASA |
| `volcado-shell` 100 MB (extra) | N/E / PASA / FALLA | N/E / PASA / FALLA | N/E / PASA / FALLA | N/E / PASA / FALLA |
| `claude` | PASA / PASA / PASA | PASA / PASA / PASA | PASA / PASA / PASA | PASA / PASA / PASA |

Qué comprueba cada fila:

- `2026-orden`: el hijo escribe "activar salida sincronizada, texto, desactivar, texto" y se mira el orden en que llega al terminal.
- `2026-consulta`: la pregunta `ESC[?2026$p` llega al terminal y la respuesta `ESC[?2026;2$y` vuelve intacta al hijo.
- `kitty-salida`: activar (`ESC[>1u`), consultar (`ESC[?u`) y desactivar (`ESC[<u`) el teclado kitty llega intacto al terminal.
- `kitty-entrada`: cinco secuencias de teclado kitty, entre ellas Shift+Enter (`ESC[13;2u`), llegan byte a byte a un hijo que lee la entrada como secuencias de terminal.
- `shift-enter-win32`: Shift+Enter en formato win32-input-mode llega como tecla Enter con SHIFT a un hijo que lee registros de consola, que es como leen PSReadLine y los programas hechos con crossterm.
- `salida-eof`: se escribe `exit` en un shell interactivo; el shell sale y el lector recibe fin de flujo.
- `redimensionar`: dos cambios de tamaño; el hijo informa del tamaño que ve.
- `matar`: se mata un shell que tiene un programa hijo en marcha; se cierra y no quedan procesos.
- `cierre-sin-lector`: se cierra el pseudoterminal sin haber leído nunca su salida, con el hijo bloqueado escribiendo.
- `volcado`: un programa nativo lanzado desde el shell escribe 100 MB de líneas numeradas. El arnés reconstruye la pantalla y compara un SHA-256.
- `volcado-shell`: lo mismo con el medio propio del shell: `type` en cmd y `cat` en Git Bash. En PowerShell no se ejecutó; en la verificación, `cat` de pwsh (alias de `Get-Content`) pasó 100 MB por el camino (b) en 71,5 s, en una sola ejecución.
- `claude`: se lanza `claude` desde el shell hasta su primera pantalla, que es un diálogo previo, se guardan los bytes crudos y se cierra. Pasa con que pinte algo y no queden procesos: en las 12 celdas hubo que matarlo porque no salió con Ctrl+C (trampa 12).

El hash no se calcula sobre bytes crudos. ConPTY interpreta lo que escribe el hijo y lo vuelve a emitir, así que el arnés aplica la salida a una pantalla de texto y compara lo que un usuario vería.

Cada caso corre en un proceso aparte con un límite duro; si lo supera, el arnés lo mata y la prueba cuenta como fallo. Ninguno lo alcanzó.

### El fallo de Git Bash no es del pseudoterminal

`cat` de un archivo grande en Git Bash pierde **un byte cada 32.768**, siempre el último de cada bloque, en los cuatro caminos y con los dos pares. Medido:

- Con `dd bs=4096` no se pierde nada; con `dd bs=100000` y con `cat | cat`, sí.
- Un programa nativo que escribe con `WriteConsoleW` en trozos de 32.767, 32.768, 65.536 y 100.000 caracteres no pierde nada, con el mismo ConPTY.
- Un programa nativo lanzado desde Git Bash tampoco pierde nada (fila `volcado`).

La pérdida ocurre dentro de Git Bash cuando una escritura a consola pasa de 32 KiB. No se leyó el código del runtime MSYS para confirmarlo. No lo arregla ninguna elección de `tg-pty`, y es de esperar lo mismo en cualquier terminal de Windows que use ConPTY.

### Caudal del volcado

Una ejecución por celda, medida hasta la última línea recibida. Sirve para ver el orden de magnitud. El tiempo incluye arrancar el shell: con el par, descontándolo, el caudal ronda los 180 MB/s en los tres shells, y las diferencias entre columnas son de arranque, no del pseudoterminal.

| | pwsh | cmd | Git Bash |
|---|---|---|---|
| (a) `portable-pty` + Windows | 19,8 MB/s | 19,3 MB/s | 18,5 MB/s |
| (d) propio + Windows | 19,3 MB/s | 19,7 MB/s | 18,7 MB/s |
| (b) propio + par 1.24 | 138,7 MB/s | 168,8 MB/s | 110,1 MB/s |
| (c) `portable-pty` + par 1.24 | 138,4 MB/s | 155,4 MB/s | 113,0 MB/s |

`type` en cmd tarda entre 41 y 64 s en los cuatro caminos (unos 2 MB/s): el freno es `type`.

## Trampas encontradas

Medidas, salvo donde se dice otra cosa. Las marcadas con *(provocada)* se midieron desactivando a propósito una defensa con una variable de entorno, que el `README.md` del prototipo nombra; la 13 se provoca poniendo una `conpty.dll` en el directorio de trabajo o en el `PATH`.

### Al arrancar

1. **`INHERIT_CURSOR` con el ConPTY de Windows cuelga el arranque si nadie contesta** *(provocada)*. ConPTY manda `ESC[6n` y no hace nada más hasta recibir la posición del cursor: a los 20 s el hijo seguía sin escribir. `portable-pty` pone ese flag siempre. Con el par empaquetado no pasa: arranca igual. En la verificación se esperó hasta 240 s sin que arrancara, y en ese estado cerrar tampoco da fin de flujo y deja un `conhost.exe` vivo.
2. **El par empaquetado pregunta `ESC[c` al arrancar y espera 3 s si nadie contesta** *(provocada)*. Con respuesta, la primera salida del hijo llega a los 15–25 ms; sin ella, a los 3.015 ms. Cada terminal nuevo costaría tres segundos.
3. **Sin `STARTF_USESTDHANDLES`, el hijo no queda pegado al pseudoterminal cuando la salida del proceso padre está redirigida** *(provocada)*. El hijo arranca y su salida no llega nunca. Le pasaría a Termigod lanzado desde un script o con un registro en archivo. `portable-pty` ya se defiende de esto.
4. **Los dos ConPTY piden win32-input-mode (`ESC[?9001h`) y avisos de foco (`ESC[?1004h`) aunque se creen sin flags.** El terminal tiene que reconocer esas dos peticiones, aunque sea para ignorarlas.

### Al cerrar

5. **El fin de flujo no llega solo.** Sin `ReleasePseudoConsole`, el lector no se entera de que el shell ha salido hasta que alguien cierra el pseudoterminal: en (a) y (c), 0 de 6 veces llegó sin cerrar. Con `ReleasePseudoConsole`, llegó solo las 6 veces en (b) y (d). La función existe en `kernel32` de esta versión de Windows y en el par empaquetado.
6. **Si el cargador no suelta sus copias de los extremos de tubería que dio a ConPTY, el fin de flujo no llega nunca**, ni cerrando *(provocada)*.
7. **`ClosePseudoConsole` no se quedó colgado en esta máquina**, ni siquiera sin lector y con el hijo bloqueado escribiendo: vuelve en 0 ms en los cuatro caminos. La investigación dice que puede colgarse si nadie lee, sin decir en qué versiones; su «antes de 24H2» va con el fin de flujo sin `ReleasePseudoConsole` (`docs/research/hallazgos-y-fuentes.md:1138`). **No se pudo medir**: solo había esta versión de Windows. El arnés cierra desde un hilo aparte mientras otro sigue leyendo, y `tg-pty` debería hacer lo mismo.
8. **Que el cierre vuelva no significa que los procesos se hayan ido.** En ese mismo caso tardaron en desaparecer 4–5 ms con el ConPTY de Windows y el cargador propio (hasta unos 110 ms con `portable-pty`), unos 535 ms con el par 1.24 con cualquiera de los dos cargadores (533 ms en la verificación) y 10 s con el par 1.25 cargado por `portable-pty` (ver "Par 1.25"). Ninguna de estas cifras tiene datos guardados (ver "Sin respaldo guardado").
9. **Cerrar tarda en dar fin de flujo si dentro queda un programa vivo.** Con `claude` todavía en marcha, el fin de flujo llegó entre 511 y 596 ms después de cerrar; con un shell ya terminado, en 1–4 ms.

### Al matar

10. **`kill` de `portable-pty` deja huérfanos.** Mata al shell y el programa que el shell había lanzado sigue vivo, en (a) y (c), las 6 veces. Muere después, al cerrar el pseudoterminal. El cargador propio mete al hijo en un job de Windows antes de dejarlo correr y mata el árbol entero: 6 de 6. La otra cara, medida en la verificación sin guardar datos: al cerrar, el cargador propio suelta el job y mata en 2 ms todo lo que quede dentro, también un proceso lanzado suelto desde el terminal cuyo shell ya había salido. Que los programas no lleguen a recibir el aviso de cierre es una deducción: la sonda de S4 no instala manejador de cierre (no hay `SetConsoleCtrlHandler` en `spikes/s4-conpty/src`). Con `portable-pty` ese proceso sigue vivo, y lo esperable es que los programas reciban el aviso y tengan tiempo de limpiar. Qué se hace con esto está en "Decisiones (2026-12-17)", punto 3.
11. **`clone_killer().kill()` de `portable-pty` 0.9.0 devuelve error cuando funciona** *(provocada)*: "Controlador no válido (os error 6)" con el proceso ya muerto. La comprobación del resultado está invertida en su código.
12. **Claude Code no sale a tiempo con Ctrl+C.** Tras dos Ctrl+C restaura los modos del terminal y el proceso sigue vivo: más de 8 s en los cuatro caminos y los tres shells, y más de 15 s en una prueba aparte. No se investigó por qué. Cerrar una sesión de agente necesita un plazo y después matar el árbol.

### Con `portable-pty`

13. **Carga `conpty.dll` del directorio de trabajo o de cualquier carpeta del `PATH`** *(provocada)*. Con una `conpty.dll` en la carpeta desde la que se lanzó el arnés, el camino (a) la cargó sin pedirla. En una app cuyo directorio de trabajo puede ser un repositorio ajeno, eso es ejecutar código de ese repositorio. Se evita poniendo el par junto al `.exe` o cargándolo antes por su ruta completa.
14. **Elige ConPTY una vez por proceso.** Por eso el arnés usa un proceso por camino. El camino (c) funciona sin tocar `portable-pty`: basta cargar antes la DLL empaquetada por su ruta completa.
15. **Leído en su código, sin medir:** mezcla el entorno del proceso con el del registro de Windows (y gana el registro), no permite pasar una línea de comandos ya montada (cmd y PowerShell no siguen las reglas de comillas habituales), y da por vivo a un proceso que termina con el código 259.

### Del ConPTY de Windows

16. **Desordena la salida sincronizada.** Un fotograma escrito de una vez como "activar, texto, desactivar, texto" llega como "activar, desactivar, texto, texto": 6 de 6. Si las cuatro partes se escriben con 30 ms entre una y otra llegan en orden, pero ningún programa escribe así.
17. **Contesta por su cuenta a la consulta del modo 2026** con `ESC[?2026;0$y` ("no lo conozco"), y la pregunta no llega al terminal.
18. **Se traga consultas enteras.** Con el par empaquetado, Claude Code hace llegar al terminal `ESC[?2026$p`, `ESC[?1016$p`, `ESC[c` y una consulta del protocolo gráfico kitty. Con el ConPTY de Windows no llega ninguna de las cuatro.
19. **Una tecla en formato kitty no le llega a un programa que lee registros de consola**: `ESC[13;2u` desaparece. Con el par empaquetado llega como siete teclas sueltas, que tampoco sirve. Para esos programas hace falta el formato win32-input-mode, que funciona en los cuatro caminos.

### Del arnés, por si se reutiliza

20. `bash.exe` a secas puede ser el lanzador de WSL de `System32`. Git Bash es el `bin\bash.exe` de la instalación de Git.
21. Git Bash con `--login` cambia al directorio personal salvo que exista `CHERE_INVOKING=1`.
22. Lanzado desde una sesión de Claude Code, el arnés hereda decenas de variables `CLAUDE_*` y `ANTHROPIC_*`. Las quita antes de lanzar nada, para que el `claude` de la prueba se comporte como uno lanzado desde un terminal cualquiera.

## Qué pide Claude Code al arrancar

Claude Code 2.1.278, lanzado desde cada shell en una carpeta vacía dentro del prototipo. La primera pantalla fue un diálogo ("Allow external CLAUDE.md file imports?") y ahí se paró: aceptarlo era decidir por el usuario. **No se llegó a la pantalla principal.**

Lo que pide, igual en 11 de las 12 capturas (en el camino (a) con pwsh no activó el teclado kitty ni modifyOtherKeys):

| Qué | Secuencia |
|---|---|
| Pegado entre corchetes | `ESC[?2004h` |
| Avisos de foco | `ESC[?1004h` |
| Avisos de cambio de tema claro u oscuro | `ESC[?2031h` |
| Consulta del teclado kitty | `ESC[?u` |
| Activar teclado kitty, flags 5 | `ESC[>5u` |
| modifyOtherKeys nivel 2 | `ESC[>4;2m` |
| Nombre y versión del terminal | `ESC[>0q` |
| Tamaño de celda en píxeles | `ESC[16t` |
| Título de la ventana | OSC 0 |
| ¿Hay salida sincronizada? | `ESC[?2026$p` — solo llega con el par empaquetado |
| ¿Hay ratón en píxeles? | `ESC[?1016$p` — solo llega con el par empaquetado |
| ¿Hay protocolo gráfico kitty? | `ESC_Gi=31,…` — solo llega con el par empaquetado |
| Atributos del dispositivo | `ESC[c` — solo llega con el par empaquetado |

Al salir deshace lo anterior: `ESC[>4m`, `ESC[<u`, `ESC[?2031l`, `ESC[?2004l` y apaga cinco modos de ratón.

El arnés contestó como un terminal moderno: versión, teclado kitty disponible y modo 2026 disponible. No contestó a `ESC[16t` ni a la consulta gráfica.

**El dato que importa:** con el par empaquetado, tras contestarle que el modo 2026 existe, Claude Code lo usó: envolvió con `ESC[?2026h` … `ESC[?2026l` los dos fotogramas que pintó después, que son su respuesta a los Ctrl+C del arnés (uno de unos 100 bytes y otro con solo un cambio de cursor). La primera pantalla se pintó sin marcas porque la consulta sale después de pintar. Con el ConPTY de Windows no hay ni una marca 2026 en ninguna captura.

No apareció OSC 7501. La investigación lo sitúa a partir de la versión 2.1.295.

Las capturas están en `spikes/s4-conpty/capturas/`, fuera de git: pueden llevar datos de la cuenta en pantalla.

## Par 1.25

El usuario aprobó descargar también la versión 1.25.261109001, publicada el 2026-11-11 (la línea 1.25 es estable desde el 2026-10-02). Se repitió la batería completa de los caminos (b) y (c) con ese par (54 casos, 325 s; informe en `spikes/s4-conpty/resultados/par-1.25.md`).

- **Misma tabla que con 1.24**, celda por celda, incluido el fallo de `cat` en Git Bash.
- Caudal del volcado parecido: entre 113 y 197 MB/s.
- **Diferencias medidas.** Al cerrar sin lector con el hijo bloqueado escribiendo, con `portable-pty` (camino c) los procesos tardan 10,08 s en desaparecer (2 de 2 veces), frente a 0,5 s con 1.24. Con el cargador propio desaparecen en 4–5 ms, porque el job mata el árbol al cerrar.
- Al redimensionar, medido después en `spikes/s3c-nucleo-conpty/` (sección E): el 1.24 no emite nada y el 1.25 pregunta `ESC[6n` y pone el cursor del anfitrión donde conteste el terminal. En anchuras, deriva del cursor, `ESC[6n` y modo 2027 (secciones A a D) las dos dan lo mismo.

Las diferencias medidas no deciden por sí solas cuál fijar; ver "Decisiones que esto deja abiertas". **Decidido el 2026-12-17: se fija 1.25.261109001**; ver "Decisiones (2026-12-17)", punto 2. Se proponía fijar 1.24.261001001, que es la de la ejecución de referencia (la investigación nombraba una 1.24 anterior, la 1.24.260710001), y revisar 1.25 al cerrar el hito 1.

## Efecto sobre el plan

**Entrada de teclado.** De lo medido se deduce una regla para `tg-term`. Queda por probar con teclado de verdad y con un agente real; S1 terminó sin hacerlo, porque usó `portable-pty` con el ConPTY de Windows y no implementa win32-input-mode, así que pasa al primer `tg-terminal-view` del hito 1:

- Si el programa ha activado el teclado kitty, mandar las teclas en formato kitty. Llegan intactas.
- Si no, mandarlas en formato win32-input-mode, que es lo que ConPTY pide con `ESC[?9001h`. Es la única forma de que Shift+Enter llegue con su SHIFT a PSReadLine y a los programas hechos con crossterm. A un programa que lee secuencias de terminal, ese mismo formato le llega como un Enter normal.

No se sabe cómo lee la entrada Claude Code en Windows. Si lee registros de consola, una tecla en formato kitty le llega con el par como siete teclas sueltas (trampa 19) y la primera regla fallaría con él. Hay que probarlo antes de dar la regla por buena.

Medido en la verificación con PSReadLine real, en pwsh interactivo y por los caminos (b) y (d): Shift+Enter en win32-input-mode abrió la línea de continuación en los dos; `ESC[13;2u` se insertó como texto con el par y no llegó con el ConPTY de Windows. Las capturas con el par llevan además `ESC[?9001l` seguido de `ESC[?9001h` al arrancar Claude Code, sin explicar.

**El terminal tiene que contestar siempre** a `ESC[c` y a `ESC[6n`, desde el primer byte. No puede depender de que la vista esté ya montada. Medido con el par el 2026-12-02: toda pregunta `ESC[6n` de un programa llega al terminal y solo él la contesta. Si no contesta, el programa no recibe nada en 2,5 s; lo que conteste es lo que el programa lee, así que tiene que ser la posición del cursor del núcleo VT. Datos en `resultados/anchuras-contexto.json` y `resultados/verificacion/sonda-propia.json`. Se midió con un núcleo detrás el 2026-12-03 (`spikes/s3c-nucleo-conpty/`, sección C: cinco textos, tres núcleos y las seis variantes del par): el programa leyó la respuesta del núcleo en 90 de 90 casos. En 36 no era la columna que da `GetConsoleScreenBufferInfo`, y el cursor del anfitrión no se movió. Con el 1.25, el terminal también tiene que contestar la pregunta que el propio par manda tras cada redimensionado: el anfitrión pone su cursor donde diga la respuesta.

**Para que Claude Code use la salida sincronizada** hacen falta las dos cosas: el par empaquetado, y que el terminal conteste a `ESC[?2026$p` diciendo que el modo existe.

**Interfaz `Pty` de `docs/plan.md`.** El prototipo usó una copia y tuvo que añadirle cosas. Propuesta para cuando se escriba `tg-pty`; cambiar ese trait más adelante exige nota de decisión, así que conviene acertar a la primera. Se aprobó el 2026-12-17 con añadidos; la forma aprobada está en "Decisiones (2026-12-17)", punto 5. Lo propuesto:

- Qué mata `kill` y qué muere al cerrar estaba abierto; se decidió el 2026-12-17 ("Decisiones (2026-12-17)", punto 3). El prototipo usa un job: `kill` mata el árbol entero, incluido un proceso lanzado suelto desde el terminal (medido en la verificación), y cerrar lo mata todo al instante (trampa 10). Opciones: cierre en dos pasos (cerrar, plazo, matar), usar el job solo para `kill`, o una política distinta para un terminal de usuario y para una sesión de agente.
- Cerrar es una operación explícita que no bloquea al que la llama, y el lector sigue leyendo hasta el fin de flujo.
- El lector da fin de flujo como lectura de cero bytes, sea cual sea el error que devuelva Windows.
- `SpawnSpec` lleva el entorno completo, el directorio de trabajo, el tamaño y, como alternativa a la lista de argumentos, una línea de comandos ya montada.
- Hace falta saber cuándo terminó el hijo directo sin esperar al fin de flujo: son dos avisos distintos y pueden llegar separados.
- Leer y escribir van en hilos distintos, y el lector no depende nunca del que escribe: si nadie consume la salida, una escritura grande por la entrada se para (medido en la verificación con 1 MiB, en los cuatro caminos). Tampoco debe hacerse en un hilo de tokio: con el hijo en modo de línea la escritura va a unos 0,6 s por MiB.
- Al crear el pseudoterminal se elige cómo mide el par la anchura de los glifos, a juego con el núcleo VT que salga de S3. Decidido el 2026-12-17: por grafemas, con 0x08 explícito (nota 0004, "Decisiones (2026-12-17)", punto 1).

**Empaquetado.** El par ocupa 1,2 MB (x64) y tiene licencia MIT. Va en una subcarpeta propia junto al binario, y `tg-pty` lo carga por ruta completa y comprueba que la DLL y el ejecutable son de la misma versión. Además, al abrir cada pseudoterminal conviene comprobar que el proceso anfitrión es el `OpenConsole.exe` empaquetado, como hace el arnés: según el código de la rama principal de microsoft/terminal, si falta el ejecutable, `conpty.dll` usa el `conhost.exe` del sistema sin avisar. No se comprobó en la versión 1.24.

## Sin medir

- **Parpadeo real.** No hay pantalla en el prototipo, y S1 tampoco lo vio: usó el ConPTY de Windows y no gestiona el modo 2026. Queda para el primer `tg-terminal-view` del hito 1, con el par empaquetado.
- **Otras versiones de Windows.** Todo se midió en Windows 11 10.0.26100. No se sabe cómo se comportan el cierre y el fin de flujo en Windows 10 o en un Windows 11 anterior a 24H2, ni si `ReleasePseudoConsole` existe allí en `kernel32`; esto último no importa con el cargador propio, que usa el `ConptyReleasePseudoConsole` del par. Por eso se soporta solo desde la build 10.0.26100; ver "Decisiones (2026-12-17)", punto 4.
- **La pantalla principal de Claude Code**, y por tanto qué hace con el teclado kitty y la salida sincronizada en uso normal.
- **Codex y opencode.** No se lanzaron. Tampoco `claude` en una sesión larga.
- **Teclado físico.** Las teclas se inyectaron como bytes. Teclas muertas, AltGr e IME son de S1.
- **Sesiones largas, varios pseudoterminales a la vez y ráfagas de cambios de tamaño.**
- **ARM64, macOS y Linux.**
- **La causa del byte perdido en Git Bash.** Se acotó por descarte; no se leyó el código de MSYS.
- **Por qué Claude Code tarda en salir** y por qué el par 1.25 tarda 10 s en soltar a un hijo bloqueado.
- Los números de caudal salen de una sola ejecución por celda.
- **Shift+Enter y el resto del teclado contra un agente real.** Solo se probó el transporte hasta una sonda.
- **El contenido de la pantalla tras redimensionar, con programas reales.** Con una sonda y tres núcleos detrás se midió el 2026-12-03 en `spikes/s3c-nucleo-conpty/` (sección E, dos guiones). El ConPTY de Windows repinta, pero tras encoger a 20 columnas ninguna fila de los núcleos coincide con las del anfitrión. El par 1.24 no emite nada. El 1.25 manda `ESC[6n` y lleva el cursor del anfitrión a lo que conteste el terminal, cuadre o no con el contenido del anfitrión. Al crecer de 4 a 10 filas con historial, los núcleos bajan el contenido y el cursor 6 filas y el anfitrión del par no: con el 1.24 los cursores quedan distintos, y con el 1.25 coinciden, pero ninguna de las 10 filas. Al encoger de 40 a 20 columnas con el 1.24, alacritty y el anfitrión acaban en filas distintas, y con flags 0x18 también libghostty. libghostty se midió solo con `RESIZE_PULL_SCROLLBACK` encendida, su valor de serie.
- **El cursor en pantalla con texto no ASCII, con programas reales.** Con una sonda y tres núcleos detrás se midió el 2026-12-03 en `spikes/s3c-nucleo-conpty/` (sección B: un guion fijo de 40 por 14 con 36 escrituras, sin desplazamiento, regiones ni pantalla alternativa). Entre los pasos 1 y 34 ninguna variante emitió un movimiento de cursor, así que la diferencia de columna se fue sumando dentro de cada fila y desapareció en cada salto de línea. Cerca del margen derecho, un ajuste de línea distinto en los dos lados puso el cursor en otra fila, y esa diferencia duró hasta que el programa dio una posición absoluta. Al redimensionar, en cambio, el ConPTY de Windows y el par 1.25 sí emiten posiciones absolutas (sección E). Las cifras por pareja de anchuras están en la nota 0004, "Los núcleos detrás de un ConPTY real".

## Cómo repetirlo

```powershell
cd spikes\s4-conpty
```

```powershell
pwsh .\obtener-conpty.ps1
```

```powershell
cargo run
```

El prototipo no está en esta copia, así que `cargo run` no funciona aquí. `obtener-conpty.ps1` descarga el paquete NuGet (1,65 MiB, nuget.org), comprueba su SHA-512 contra el del catálogo de NuGet y la firma de Microsoft de los dos binarios, y los deja en `vendor\conpty\`, fuera de git. Sin el par, los caminos (b) y (c) salen como N/E. El `README.md` del prototipo explica los filtros y las variables para provocar cada trampa.

Durante el prototipo no se instaló nada ni se cambió ningún ajuste del sistema. Se descargaron, con permiso del usuario, los paquetes 1.24.261001001 y 1.25.261109001.

## Pendiente, fuera de S4

- Convertir la batería en los tests de `tg-pty` al empezar el hito 1. El plan pide para ese crate tests de integración con shells reales; la batería ya lo es. Salvo el caso `claude`, que va a `cargo xtask agent-smoke`, y `volcado-shell` en Git Bash, que se marca como fallo conocido (ver "Decisiones (2026-12-17)", punto 1).
- S2 exige que Paneflow y Sikemux pasen "la lista de S4": la lista es la tabla de esta nota.
- Repetir la batería en un Windows anterior a 24H2 antes de prometer soporte para él. Decidido el 2026-12-17: no se promete; el primer dato vendrá de los tests de `tg-pty` en el runner `windows-2022` (ver "Decisiones (2026-12-17)", punto 4).
- Volver a lanzar `claude` desde una carpeta ya aceptada por el usuario, para capturar la pantalla principal.
- Avisar a Git para Windows del byte perdido, si no está ya reportado.

## Verificación (2026-12-01)

Dos revisores independientes intentaron tumbar esta nota: uno repitió la batería en una copia del prototipo y otro contrastó el método, el código de `portable-pty` y las capturas. Otros cuatro agentes intentaron refutar los doce hallazgos de más peso; todos se mantuvieron, casi todos con menos gravedad de la que traían. No se relanzó ninguna sesión de Claude Code; el arnés ejecutó una vez `claude.exe --version` al imprimir su cabecera. Las correcciones están ya aplicadas en el texto de arriba.

**Se sostiene:**

- La tabla. Repetida con el código final y sin la prueba `claude`: 96 casos, 482 s, 132 celdas iguales y caudales del mismo orden.
- Las trampas 1, 2, 3, 5, 6, 8, 10, 11 y 13, los 10 s del par 1.25 y el byte perdido de Git Bash, reproducidos. La pérdida ocurre en cada escritura de Git Bash de 32.768 bytes o más.
- Los binarios empaquetados: firma válida de Microsoft, versión 1.24.2610.1001, idénticos byte a byte a los del paquete descargado.
- Las siete afirmaciones sobre `portable-pty` 0.9.0, leídas en su código.
- Los fallos del modo 2026 con el ConPTY de Windows son comportamiento de `conhost`, no del arnés.

**Empaquetar el par queda firme.** Cargador propio frente a `portable-pty` con el par es una decisión de control y de mantenimiento: los dos sacan la misma tabla.

**Datos nuevos, medidos durante la verificación:**

- Cerrar con el cargador propio mata en 2 ms todo lo que hay en el job. Que sea sin aviso de cierre es deducido: la sonda no instala manejador de cierre. Ver la trampa 10 y la propuesta para la interfaz `Pty`.
- Con el par 1.24, que es el que se proponía fijar (se fijó el 1.25; ver "Decisiones (2026-12-17)", punto 2), los procesos tardan unos 533 ms en desaparecer también con el cargador propio. Los 4–5 ms solo salen con el cargador propio, y con el ConPTY de Windows o con el par 1.25.
- Si nadie lee la salida, una escritura de 1 MiB por la entrada se para tras 8 a 12 KiB, en los cuatro caminos. Un hijo que no lee no bloquea al que escribe.
- La anchura que el anfitrión atribuye a un emoji compuesto depende de un flag de creación, pero solo con el par: el ConPTY de Windows da las mismas anchuras con los cuatro valores del flag. Con flags 0 el par mide por grafemas: una familia de cuatro con ZWJ ocupa 2 columnas y un emoji con tono de piel, 2. Con el modo `wcswidth`, 8 y 4. El ConPTY de Windows da 11 y 4. ASCII, CJK y emoji simple dan lo mismo en todos. Son las cifras de la repetición del 2026-12-02 con los 36 textos de S3, que tiene datos guardados en `resultados/anchuras-conpty.json`; el detalle está en la nota 0004. La familia de tres de la primera medida, con 2, 6 y 8 en el par y 8 en el ConPTY de Windows, está repetida con datos guardados en `resultados/anchuras-contexto.json` (24 de 24 medidas). `portable-pty` queda en el modo por grafemas sin poder cambiarlo; eso viene de la primera medida y ninguna de las dos repeticiones lo cubre, porque usan solo el cargador propio.
- Con el par 1.24 y 1.25, un par subrogado escrito con `WriteConsoleW` en dos llamadas llega al terminal como dos U+FFFD, y en el modo por grafemas una familia de cuatro escrita así ocupa 8 columnas en vez de 2. El ConPTY de Windows lo recompone, y con `WriteFile` byte a byte no pasa. Medido el 2026-12-02 con U+1F600 y la familia de cuatro; datos en `resultados/verificacion/sonda-propia.json`. Lo que hacen los núcleos con lo que llega en ese caso se midió el 2026-12-03 en `spikes/s3b-nucleos-contexto`, dándoles esos bytes directamente, sin ConPTY en medio: U+FFFD U+FFFD ocupa 2 columnas y la familia de cuatro hecha de U+FFFD ocupa 8, en alacritty y en libghostty con el modo 2027 apagado y encendido. El anfitrión del par les da 2 y 8 con grafemas y con `wcswidth`, y 2 y 11 en modo consola.
- Con el par, un programa que lee registros de consola sin `ENABLE_VIRTUAL_TERMINAL_INPUT` recibe la respuesta del terminal a `ESC[6n` como pulsaciones de F3 con modificadores, sin caracteres. Mismos datos.
- Soltar el pseudoterminal sin cerrarlo fuga 2 handles cada vez. Un fallo simulado al asignar el job deja el `kill` matando solo al hijo directo, y la fila `matar` sigue dando PASA.

**Sin respaldo guardado.** Las cifras de las trampas provocadas, de las pruebas con `dd` y de los tiempos de desaparición no están en `resultados/`: salen de pasadas que no se guardaron. Se repitieron en la verificación y coinciden.

**Sin segundo verificador**, de una sola fuente:

- Que `conpty.dll` use el `conhost.exe` del sistema sin avisar si falta `OpenConsole.exe`. Leído en la rama principal de microsoft/terminal, no en la versión 1.24.
- Una observación sin investigar: al soltar el escritor de la entrada tras escribir, el hijo dejó de recibir entrada. Si se confirma, afecta a `take_writer` del trait.

**Pendiente en el prototipo:** el arnés ejecuta `claude.exe --version` al imprimir su cabecera aunque no se pida el caso `claude`, y su leyenda dice que `claude` "se cierra limpio" cuando en las 12 celdas hubo que matarlo. Y los informes del subcomando `anchuras` dan las versiones de los archivos de Windows como 6.2.26100.x, cuando son 10.0.26100.x. La causa está identificada: el ejecutable del arnés no lleva manifiesto de compatibilidad con Windows 10, y a un proceso así `GetFileVersionInfoW` le presenta los archivos de Windows con ese número (comprobado con un mismo programa con y sin manifiesto). La orden `anchuras-contexto` ya da la versión leída del recurso junto a la de la API. `anchuras` y `resultados/anchuras-conpty.json` siguen dando 6.2.

**Decisiones que esto deja abiertas**, todas tomadas el 2026-12-17; ver "Decisiones (2026-12-17)", al final:

- Qué muere al cerrar un terminal de usuario y qué al matar una sesión de agente. Decidido: punto 3.
- Qué modo de anchura de glifos se pide al par, a juego con el núcleo VT de S3. Las cifras para decidirlo están en la nota 0004, "Repetición con los 36 textos y datos guardados", "Los núcleos fuera de la columna 0" y "Los núcleos detrás de un ConPTY real". Decidido: por grafemas, con 0x08 (nota 0004, "Decisiones (2026-12-17)", punto 1).
- Qué versión del par se fija. Decidido: la 1.25.261109001 (punto 2). Se proponía la 1.24, la de la ejecución de referencia, sin un motivo medido a su favor. Medido el 2026-12-03 en `spikes/s3c-nucleo-conpty/`: en anchuras, deriva del cursor, `ESC[6n` y modo 2027 (secciones A a D) las dos dan las mismas cifras; solo difieren al redimensionar (sección E), y la cabecera del 1.25 añade el flag `PSEUDOCONSOLE_AMBIGUOUS_IS_WIDE` (0x20), sin medir. El 1.24 no emite nada. El 1.25 pregunta `ESC[6n` y pone el cursor del anfitrión donde conteste el terminal, cuadre o no con lo que el anfitrión tiene escrito. Con el 1.25 el cursor del anfitrión y el de los núcleos coincidieron tras los 12 redimensionados (cuatro por flag). Tras crecer en filas, el anfitrión escribió en una fila vacía de su propio búfer; en los núcleos, que son lo que se pinta, el texto cae detrás del anterior, porque bajaron contenido y cursor a la vez. Solo lo verían los programas que leen el búfer de consola (deducido). Con el 1.24, en ese mismo caso, el anfitrión escribe a continuación de su texto, como los núcleos, pero su cursor y el de alacritty difieren en 6 de los 12 redimensionados, y el de libghostty en 4: tres al crecer en filas con historial, uno por flag, y uno al encoger a 20 columnas con 0x18 (`spikes/s3c-nucleo-conpty/resultados/informe.md:371`, `:379`, `:387` y `:382`). Ninguna de las dos repinta, y al crecer en filas con historial no coinciden las filas con ninguna. En esas sesiones contestó alacritty, y con el 1.25 su respuesta movió también el cursor de libghostty. No se midió con libghostty contestando ni con `RESIZE_PULL_SCROLLBACK` apagada, como pide su cabecera. La diferencia al cerrar está en "Par 1.25"; la de 4-5 ms frente a 533 ms sale con el job que mata el árbol al cerrar, que el terminal de usuario ya no lleva, así que no cuenta para elegir versión (punto 2).
- `windows-sys`: el prototipo usó la 0.61.2 y el 2026-11-30 ya existía la 0.101.0. Se decide al crear `tg-pty`. Decidido el 2026-12-17: se fija entonces con `=x.y.z` en `[workspace.dependencies]`, sin añadirla a la tabla de versiones de `AGENTS.md` (punto 1).
- Actualizar el trait `Pty` de `docs/plan.md` con la propuesta de esta nota. La forma aprobada el 2026-12-17 está en "Decisiones (2026-12-17)", punto 5; de ahí pasa a `docs/plan.md`.

## Decisiones (2026-12-17)

El 2026-12-17 el usuario dejó en manos del agente las decisiones que esta nota tenía abiertas. Un agente las propuso con lo medido en S4, S3c y S5, y otro las verificó buscando fallos en cada una. Lo que vale es la propuesta con las correcciones del verificador y, en el punto 3, la opción que propuso él. Si el usuario no está de acuerdo con alguna, se cambia. Entre paréntesis va el nombre de cada decisión en `docs/pendiente-hito-0.md`. El modo de anchura del par se decidió junto con el núcleo VT: está en la nota 0004, "Decisiones (2026-12-17)", punto 1.

1. **Cargador propio en `tg-pty`, sobre `windows-sys`, que carga siempre el par empaquetado por su ruta completa** (`PTY-cargador`). No se usa `portable-pty`, ni tal cual ni como puente, y no se hace fork.

   Con el par cargado, los dos cargadores sacan la misma tabla. Lo que decide es el control: `portable-pty` 0.9.0 decide cuatro cosas que `tg-pty` necesita decidir. Las rutas `src/…` son de su código en la caché de cargo.
   - `kill` solo mata al hijo directo. En la fila `matar`, el nieto de prueba sigue vivo tras `kill` en (a) y (c) y muere en (b) y (d) (`spikes/s4-conpty/resultados/ultima-ejecucion.md:140-142` y `:218-220`, frente a `:179-181` y `:257-259`). Con `claude` se ve lo mismo, de forma indirecta: tras el `kill` de `portable-pty`, el fin de flujo llega entre 511 y 596 ms después de cerrar, como cuando queda un programa vivo dentro (trampa 9); con el cargador propio llega sin cerrar (`ultima-ejecucion.md:152-154`, `:191-193` y `:230-232`).
   - No llama a `ReleasePseudoConsole` (`src/win/psuedocon.rs:33-43`), y sin esa llamada el fin de flujo no llega hasta cerrar (trampa 5).
   - Crea siempre con los flags 0x7, `INHERIT_CURSOR | RESIZE_QUIRK | WIN32_INPUT_MODE` (`psuedocon.rs:84-90`), y no deja elegir la anchura.
   - Busca `conpty.dll` por su nombre y, si no la encuentra, usa en silencio el ConPTY de `kernel32` (`psuedocon.rs:45-60`; trampa 13). Esto se puede evitar precargando el par, como hace Paneflow (nota 0006:106); lo otro no.

   Además, `WinChildKiller::kill` devuelve error cuando funciona y `WinChild::kill` no lo devuelve nunca (`src/win/mod.rs:41-80`). Por defecto mezcla el entorno con el del registro y gana el registro, aunque `env_clear()` deja pasar uno completo (`src/cmdbuilder.rs:74-197` y `:324`). Y la 0.9.0 es del 2025-02-11, con el arreglo de `kill` en Windows sin publicar (`docs/research/hallazgos-y-fuentes.md:1129`). El plan ya pedía «una capa propia fina» (`docs/plan.md:125`), y `AGENTS.md` ya reserva `unsafe` para `tg-pty`.

   El coste son unas 570 líneas con `unsafe` que escribirán y mantendrán agentes: las 426 de `pty_own.rs` y unas 140 de `win.rs` que usa (`Handle`, `Job`, `wide` y `file_version`). Antes de portarlas hay que hacer lo que ya pedía el punto 4 de "Decisión propuesta" (un `Drop` que cierre el pseudoterminal, crear el job antes que el proceso, tratar como error el fallo al asignar el job y el de `ResumeThread`, y construir el entorno) y, además:
   - Cargar el par una sola vez por proceso. Hoy `LoadLibraryExW` va en cada `spawn` y con `LOAD_WITH_ALTERED_SEARCH_PATH`, que deja las dependencias de la DLL a la búsqueda estándar (`spikes/s4-conpty/src/pty_own.rs:106-110`). Se carga con `LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32` y se falla si `GetModuleHandleW("conpty.dll")` no es el módulo cargado, como hace Paneflow (`reference/paneflow/crates/paneflow-host/src/pty/windows.rs:35-71`).
   - Comprobar que la DLL y el ejecutable son de la misma versión y que el anfitrión es el `OpenConsole.exe` empaquetado (ver "Empaquetado").
   - Pasar a `CreateProcessW` la ruta completa del programa. Hoy le llega `lpApplicationName` nulo (`pty_own.rs:306-308`), y entonces Windows busca el ejecutable también en el directorio actual del padre. Esto último sale de cómo documenta Windows esa función; no se comprobó aquí.
   - Comprobar el HRESULT de `ReleasePseudoConsole`, que hoy solo se escribe en el informe (`pty_own.rs:340`).
   - Validar el tamaño antes de convertirlo a `i16`.
   - Crear el job con la política del punto 3.

   Antes de escribir `tg-pty` se leen, como dato, dos piezas que la nota 0006 ya señaló: el instalador del par de Paneflow, que lo fija por hash, lo escribe de forma atómica y comprueba la DLL (0006:275), y el árbol de procesos con job de Sikemux (0006:299).

   Qué cambia. `tg-pty` se escribe en el hito 1 a partir de `pty_own.rs` y `win.rs`, con esos arreglos. `windows-sys` se fija con `=x.y.z` en `[workspace.dependencies]` al crear `tg-pty` (el prototipo usó la 0.61.2), sin añadirla a la tabla de versiones de `AGENTS.md`. La batería de S4 pasa a ser sus tests de integración, con dos excepciones. El caso `claude` lanza el Claude Code del usuario con su cuenta, así que no va en `cargo xtask check` ni en CI: va a `cargo xtask agent-smoke` (`docs/plan.md:358`). Y `volcado-shell` en Git Bash se marca como fallo conocido, porque el byte lo pierde Git Bash (ver "El fallo de Git Bash no es del pseudoterminal"). macOS y Linux se deciden al escribir esa parte de `tg-pty`.

   Para revertir se pone `portable-pty` 0.9.0 con la precarga del par (camino c) detrás del mismo trait, en un cambio de `tg-pty`; se pierden matar el árbol, el fin de flujo sin cerrar y el flag de anchura. Se revisa si los tests de integración de `tg-pty` muestran fugas de handles o fallos de memoria que no se arreglen en un hito, o si `portable-pty` publica una versión que deje elegir los flags, llame a `ReleasePseudoConsole`, mate el árbol y cargue la DLL por ruta.
2. **Par 1.25.261109001** (`PTY-version-par`), cuyo SHA-512 ya fija `spikes/s4-conpty/obtener-conpty.ps1:16-19`. No la 1.24.261001001 que se proponía.

   Las dos dan la misma tabla de S4, celda por celda, y las mismas cifras en anchuras, deriva, `ESC[6n` y modo 2027 (secciones A a D de S3c). La 1.24 se proponía sin un motivo medido. Lo medido que las separa es redimensionar (sección E de S3c), y favorece al 1.25. Al crecer de 4 a 10 filas con historial, el 1.24 no emite nada: el cursor del anfitrión se queda en la fila 3 y el de los núcleos baja a la 9 (`spikes/s3c-nucleo-conpty/resultados/informe.md:371`). El 1.25 pregunta `ESC[6n` y adopta lo que conteste el terminal (`informe.md:395`). Con el 1.25 los cursores coincidieron en los 12 redimensionados; con el 1.24, el de alacritty difiere en 6 y el de libghostty en 4 (ver "Decisiones que esto deja abiertas"). En el producto contesta un solo núcleo, así que con el 1.25 el anfitrión se alinea con lo que se pinta sin depender de que OpenConsole y libghostty reajusten igual. Eso importa a los programas que leen el cursor por la API de consola, como PSReadLine (deducido). Cuesta contestar a `ESC[6n` tras cada redimensionado, y el terminal ya tiene que contestar siempre (ver "Efecto sobre el plan"). La cabecera del 1.25 solo añade el flag `PSEUDOCONSOLE_AMBIGUOUS_IS_WIDE` (0x20), que podría servir con texto CJK y está sin medir. Las dos exportan las funciones que usa el cargador (`ultima-ejecucion.md:41` y `spikes/s4-conpty/resultados/par-1.25.md:20`).

   Corrección: se quita una razón que daba la propuesta. Que con el cargador propio los procesos desaparezcan en 4-5 ms con el 1.25 y en unos 533 ms con el 1.24 sale con el job que mata el árbol al cerrar («porque el job mata el árbol al cerrar», "Par 1.25"), y el terminal de usuario ya no lo lleva (punto 3). Sin ese job, el dato comparable es el del camino (c): cerrando sin lector, 10,08 s con el 1.25 frente a unos 0,5 s con el 1.24, que favorecería al 1.24. En el producto siempre hay lector, y con lector el 1.25 da por el camino (c) fin de flujo entre 592 y 605 ms después de cerrar (`par-1.25.md:149-151`).

   Riesgo: con el 1.25, `claude` solo se ha visto hasta su primer diálogo (`par-1.25.md:110-112`); las sesiones de S5 que llegaron a su pantalla principal fueron con el 1.24 (nota 0005:23). Lo comprueba el primer `cargo xtask agent-smoke` con el par 1.25, que ejecuta el usuario con su cuenta.

   Qué cambia. `tg-pty` y el empaquetado fijan 1.25.261109001, comprobado con su SHA-512 y con la firma de Microsoft. La versión se apunta en esta nota y en `docs/plan.md`; no lleva fila en la tabla de versiones de `AGENTS.md`. `tg-term` aplica el redimensionado al núcleo antes de `ResizePseudoConsole`, para que la respuesta a `ESC[6n` sea la del núcleo ya reajustado (deducido), y agrupa los redimensionados en ráfaga, por ejemplo al arrastrar un separador del dock. Un test de integración de `tg-pty` redimensiona en ráfaga con libghostty contestando; si falla por culpa del 1.25, se vuelve al 1.24. Volver cuesta cambiar la versión y el hash en el script de obtención: el código no cambia, y los dos paquetes ya se descargaron con permiso del usuario.

   Se revisa si ese test deja el cursor del anfitrión distinto del núcleo o para la salida esperando la respuesta; si con `RESIZE_PULL_SCROLLBACK` apagada el 1.24 da 0 divergencias y el 1.25 alguna; si el primer `agent-smoke` con el 1.25 no llega a la pantalla principal de Claude Code; y al cerrar el hito 1, si hay una 1.25 más nueva o una 1.26.
3. **`kill` mata siempre el árbol entero, y cerrar depende de quién abrió el terminal** (`PTY-cerrar-matar`). Es la opción del verificador: mantiene la separación de la propuesta y le cambia tres cosas, el breakaway, el plazo y la salida educada por adaptador.
   - **Terminal de usuario.** Su job lleva `JOB_OBJECT_LIMIT_BREAKAWAY_OK` y no lleva `KILL_ON_JOB_CLOSE`. Lo que pida salir del job con `CREATE_BREAKAWAY_FROM_JOB` sale. Cerrar llama a `ClosePseudoConsole` sin bloquear y se lee hasta el fin de flujo. Si en 10 s no llega, se mata el árbol; si llega, lo lanzado suelto sigue vivo.
   - **Sesión de agente.** Su job lleva `KILL_ON_JOB_CLOSE` y no lleva `BREAKAWAY_OK`. Primero se intenta la salida educada que diga el descriptor del adaptador; después se cierra y se mata el árbol. Para Claude Code: Ctrl+C, 400 ms, Ctrl+C, y hasta 3 s contados desde el primero. Para Codex y opencode, la misma secuencia, provisional hasta medirlos.

   Por qué:
   - Con job, `kill` mata al nieto 6 de 6 veces; con `portable-pty` sobrevive hasta cerrar (trampa 10).
   - Sin job, cerrar el pseudoterminal acaba con los programas de consola pegados a él, `claude` incluido: fin de flujo entre 511 y 596 ms después de cerrar, y ningún proceso vivo (`ultima-ejecucion.md:152-154` y `:230-232`).
   - Claude Code sale con esa secuencia en entre 680 y 1.080 ms, contados desde el primer Ctrl+C, en las 50 salidas guardadas de S5 (`spikes/s5-ide-bridge/registros/*/resumen.md`; la secuencia, en `spikes/s5-ide-bridge/src/main.rs:1049-1073`). Con un diálogo en pantalla no sale en 8 s: las 12 celdas de S4 y una sesión de S5. 3 s son unas 2,8 veces el máximo medido; si a los 3 s no ha salido es que hay un diálogo, y esperar más no sirve.
   - Un job sin `BREAKAWAY_OK` hace fallar con `ERROR_ACCESS_DENIED` a todo programa que pida `CREATE_BREAKAWAY_FROM_JOB`. Paneflow lanza así su anfitrión y tiene un test para ese error (`reference/paneflow/crates/paneflow-host/src/bootstrap.rs:844`, `:866-868` y `:1192-1193`). En un terminal de usuario eso rompería programas que funcionan en Windows Terminal, y también el anfitrión del hito 4 de un Termigod lanzado desde el terminal de Termigod. En una sesión de agente interesa lo contrario: que no quede ningún proceso que retenga el worktree, que en Windows no se puede borrar con un proceso dentro (deducido; `docs/plan.md:262`).
   - 10 s y no los 5 que se proponían. Windows da unos 5 s a los programas de consola tras el aviso de cierre (conocimiento general, no medido aquí), y el anfitrión tarda en irse unos 533 ms con el 1.24 (sin datos guardados). Al vencer el plazo se mata el árbol, y con él las ventanas gráficas lanzadas desde el shell, que son justo lo que se quiere conservar. Un plazo más largo reduce ese riesgo y, como cerrar no bloquea, no cuesta nada.
   - Que una ventana gráfica lanzada desde el shell sobreviva al cerrar la pestaña, como en Windows Terminal, es una deducción sin medir.

   Corrección: la trampa 10 y "Datos nuevos, medidos durante la verificación" decían que cerrar mata en 2 ms lo que hay en el job, «sin aviso de cierre». No hay datos guardados de esos 2 ms, y el aviso no se midió: la sonda de S4 no instala manejador de cierre. Está corregido arriba.

   Qué cambia. `SpawnSpec` lleva una `ClosePolicy` (punto 5), y `kill` se documenta como «árbol entero». El plazo de 10 s es una constante de `tg-term`, y la salida educada va en el descriptor de cada adaptador de agente (`docs/plan.md:243-256`). Ninguno de los dos está en el trait, así que cambiarlos no exige nota. Tests de `tg-pty`: cerrar un terminal de usuario deja vivo un proceso lanzado suelto y da fin de flujo; `kill` mata al nieto; con la política de agente no queda ningún proceso; `CREATE_BREAKAWAY_FROM_JOB` funciona en el job de usuario y en el de agente falla con `ERROR_ACCESS_DENIED`; cerrar no bloquea al que llama. Hasta el hito 4, cerrar Termigod mata las sesiones de agente; después las tendrá el proceso anfitrión, que será el dueño del job. Para revertir a «cerrar, plazo y matar siempre» basta usar la política de agente para todo.

   Se revisa cuando se midan Codex y opencode; si en el hito 2 los 3 s cortan a un agente que estaba guardando estado; si cerrar un terminal de usuario deja programas de consola vivos pasados los 10 s; si un test muestra que una ventana gráfica lanzada desde el shell no sobrevive, o al revés; si un programa real sale con breakaway de un terminal de usuario y deja un worktree bloqueado, o si ningún programa real lo pide; y al diseñar `tg-ptyhost` en el hito 4.
4. **Lo soportado es Windows build 10.0.26100 o posterior, x64** (`PTY-windows-antiguo`). No se promete nada anterior y no se instala ninguna máquina virtual.

   Todo S4 y S3c se midió en 10.0.26100. No prometer no cuesta nada y se puede revertir. Se escribe la build, y no «Windows 11 24H2», para que entre también Windows Server 2025, que es lo que corre el runner `windows-2025`. El riesgo es menor de lo que parecía:
   - `tg-pty` no usa el ConPTY de `kernel32`: usa `ConptyReleasePseudoConsole` y `ConptyClosePseudoConsole` del par (`ultima-ejecucion.md:41`). Da igual si `kernel32` exporta `ReleasePseudoConsole` en versiones antiguas. Sigue sin medir si la función del par da fin de flujo con un Windows más antiguo.
   - El paquete de Microsoft dice que el par funciona desde Windows 10.0.17763 (su `.nuspec`, en `spikes/s4-conpty/vendor/`, fuera de git). Es una promesa del fabricante, no una medida.
   - Cerrar va en un hilo aparte mientras otro sigue leyendo (punto 5), así que un `ClosePseudoConsole` colgado no bloquea la app.

   Corrección: la trampa 7 atribuía a la investigación que `ClosePseudoConsole` se cuelga «antes de 24H2». La investigación da el cuelgue sin versión, y su «antes de 24H2» va con el fin de flujo sin `ReleasePseudoConsole` (`docs/research/hallazgos-y-fuentes.md:1138`). Está corregido arriba.

   Qué cambia. La documentación y el instalador del hito 1 dicen «Windows build 10.0.26100 o posterior, x64». El primer dato de un Windows anterior lo darán los tests de integración de `tg-pty` en el runner `windows-2022`, que `ci.yml` ya tiene por su ConPTY más antiguo (`.github/workflows/ci.yml`; `docs/plan.md:366`). Es Windows Server 2022, build 20348. Para eso el par tiene que llegar al runner con una descarga verificada, y la batería va sin el caso `claude` y con `volcado-shell` en Git Bash como fallo conocido (punto 1). Subir ese cambio de CI y gastar minutos de Actions lo decide el usuario. Si los tests fallan solo allí, se documenta como no soportado y no se quita el runner.

   Se revisa cuando esos tests lleven varias semanas en verde en `windows-2022`: entonces se puede valorar «build 20348 o posterior». Eso no dice nada de Windows 10, cuyas builds son todas anteriores (de la 17763 a la 19045); cubrirlo pide una máquina virtual con Windows 10, que instalaría el usuario. Se revisa también si un usuario lo pide o si la máquina de desarrollo cambia de versión de Windows.
5. **Forma aprobada del trait `Pty`** (`VT-PTY-traits`, parte de `tg-pty`). Es el cambio de trait que `AGENTS.md:63` pide apuntar en una nota de decisión. Se aprueban los siete puntos de "Interfaz `Pty` de `docs/plan.md`", con lo que les faltaba. La parte de `TerminalBackend` está en la nota 0004, "Decisiones (2026-12-17)", punto 8.

   ```rust
   // tg-pty
   pub trait PtySystem {
       fn spawn(&self, spec: SpawnSpec) -> Result<Box<dyn Pty>>;
   }

   // Soltar un Pty cierra, como `close`.
   pub trait Pty: Send {
       /// Fin de flujo = lectura de 0 bytes, sea cual sea el error de Windows.
       fn take_reader(&mut self) -> Result<Box<dyn Read + Send>>;
       /// Soltar el escritor es el fin de la entrada.
       fn take_writer(&mut self) -> Result<Box<dyn Write + Send>>;
       fn resize(&self, size: GridSize) -> Result<()>;
       /// Si salió el hijo directo, sin esperar al fin de flujo.
       fn try_wait(&mut self) -> Result<Option<ExitStatus>>;
       /// Para esperar la salida del hijo directo desde otro hilo.
       fn exit_waiter(&mut self) -> Result<Box<dyn ExitWaiter>>;
       fn pid(&self) -> u32;
       /// Mata el árbol entero: el hijo directo y todo lo que lanzó.
       fn kill(&mut self) -> Result<()>;
       /// No bloquea y sigue `on_close`. El lector sigue hasta el fin de flujo.
       fn close(&mut self) -> Result<()>;
   }

   pub trait ExitWaiter: Send {
       /// Bloquea hasta que sale el hijo directo.
       fn wait(self: Box<Self>) -> Result<ExitStatus>;
   }

   pub struct SpawnSpec {
       pub command: CommandSpec,
       pub cwd: PathBuf,
       /// Entorno completo. No se mezcla con el del registro de Windows.
       pub env: Vec<(OsString, OsString)>,
       pub size: GridSize,
       pub glyph_width: GlyphWidth,
       pub on_close: ClosePolicy,
   }

   pub enum CommandSpec {
       /// Programa y argumentos; `tg-pty` monta la línea.
       Args { program: PathBuf, args: Vec<OsString> },
       /// Línea ya montada, para cmd y PowerShell, que no siguen las comillas habituales.
       Line { program: PathBuf, line: OsString },
   }

   /// Cómo mide el par la anchura de los glifos. Se ignora en Unix.
   pub enum GlyphWidth {
       Grapheme, // 0x08
       Wcswidth, // 0x10
       Console,  // 0x18
   }

   pub enum ClosePolicy {
       /// Terminal de usuario: job con BREAKAWAY_OK y sin KILL_ON_JOB_CLOSE.
       /// Cerrar no mata lo lanzado suelto.
       LeaveDetached,
       /// Sesión de agente: job con KILL_ON_JOB_CLOSE y sin BREAKAWAY_OK.
       /// Cerrar mata el árbol.
       KillTree,
   }
   ```

   Los siete puntos de la propuesta, aprobados:
   1. `kill` mata el árbol, y `close` sigue la `ClosePolicy` de `SpawnSpec` (punto 3).
   2. `close` no bloquea: `ClosePseudoConsole` va en otro hilo, y el lector sigue hasta el fin de flujo. No consume el `Pty`, porque en un terminal de usuario puede hacer falta `kill` cuando vence el plazo.
   3. El fin de flujo es una lectura de 0 bytes, sea cual sea el error que devuelva Windows.
   4. `SpawnSpec` lleva el programa con sus argumentos o una línea ya montada, el directorio de trabajo, el entorno completo sin mezclarlo con el del registro (al revés que `portable-pty`, `src/cmdbuilder.rs:74-197`), el tamaño, `glyph_width` y `on_close`.
   5. Además de `try_wait`, `exit_waiter` da algo que se puede mandar a otro hilo y bloquea hasta que sale el hijo directo: la salida del hijo y el fin de flujo son dos avisos que pueden llegar separados.
   6. Lector y escritor van en hilos del sistema propios, nunca en tokio, y el lector no depende nunca del que escribe: la escritura va por una cola. Si nadie lee, una escritura de 1 MiB se para tras 8 a 12 KiB, y en un hilo de tokio, con el hijo en modo de línea, la escritura va a unos 0,6 s por MiB (ver "Interfaz `Pty` de `docs/plan.md`").
   7. `glyph_width` es `Grapheme`, `Wcswidth` o `Console`, que son los flags 0x08, 0x10 y 0x18 de la cabecera del par (`conpty.h:32-34`, fuera de git), y se ignora en Unix. La pareja B usa `Grapheme`.

   Lo que faltaba:
   - `pid()`, que el prototipo necesitó (`spikes/s4-conpty/src/pty.rs:31`).
   - Soltar un `Pty` lo cierra, porque soltarlo sin cerrar fuga 2 handles (ver "Datos nuevos, medidos durante la verificación").
   - Que soltar el escritor sea el fin de la entrada necesita un test antes de apoyarse en ello: es una observación sin investigar (ver "Sin segundo verificador").
   - `take_reader` y `take_writer` devuelven `Result`, como en el prototipo (`pty.rs:24-25`): pedirlos dos veces es un error.
   - Invariantes de la parte de Windows, que no se ven en el trait: nunca `INHERIT_CURSOR`; `STARTF_USESTDHANDLES` (trampa 3); `ReleasePseudoConsole` justo después de crear, comprobando su HRESULT; el par cargado una vez por proceso, por ruta completa y comprobado con `GetModuleHandleW`, con su versión y su anfitrión comprobados (punto 1); el job creado antes que el proceso, que arranca suspendido, y un fallo al asignarlo o en `ResumeThread` tratado como error; la política de breakaway de cada `ClosePolicy` (punto 3); la ruta completa del programa en `CreateProcessW`; y el tamaño validado antes de convertirlo a `i16`. Se valora además restaurar Ctrl+C con `SetConsoleCtrlHandler(NULL, FALSE)` antes de lanzar, como hace Paneflow (`reference/paneflow/crates/paneflow-host/src/pty/windows.rs:25-33`), para que los hijos no hereden Ctrl+C ignorado.
   - En `tg-term`, al redimensionar va primero el núcleo y después ConPTY (punto 2).

   De las decisiones de esta tanda, solo la del punto 3 cambia la forma de `Pty`: añade `ClosePolicy`. Las de anchura solo eligen el valor de `glyph_width`.

   Qué cambia. El trait `Pty` de `docs/plan.md` (`:225-233`) pasa a esta forma antes de crear `tg-pty`, y desde entonces cambiarla exige otra nota. Cuesta más tipos: `CommandSpec`, `GlyphWidth`, `ClosePolicy` y `ExitWaiter`. Antes de escribir código, revertir es editar el plan y esta nota; después hace falta una nota nueva. Se revisa al escribir la parte Unix de `tg-pty` y al diseñar `tg-ptyhost` en el hito 4.

Avisar a Git para Windows del byte que pierde `cat` (`PTY-aviso-git-bash`, en "Pendiente, fuera de S4") lo decide el usuario y no se toca aquí.

## Decisiones (2026-12-18)

Lo de esta sección lo decidió un agente por delegación del usuario; si el usuario no está de acuerdo, se cambia.

1. **Aviso a Git para Windows (`PTY-aviso-git-bash`): no hizo falta, ya estaba avisado.** Buscado el 2026-12-18 con `gh search issues` en `git-for-windows/git` y en `msys2/msys2-runtime`. Existe [git-for-windows/git#6388](https://github.com/git-for-windows/git/issues/6388), «[msys2-runtime] fhandler_console drops one character at each 32 KiB conversion boundary», abierta el 2026-08-28. Describe el síntoma de "El fallo de Git Bash no es del pseudoterminal": un carácter perdido en cada límite de 32 KiB al escribir en la consola, dentro del runtime de MSYS. No se publicó nada. Que sea la misma causa se deduce del síntoma; el código del runtime sigue sin leerse.
2. **Revisión del hito 0 (`CIERRE-revision-conjunta`): aceptada; cambian el motivo de los 3 s del punto 3 de "Decisiones (2026-12-17)" y quién decide la subida a CI de su punto 4.** Revisada el 2026-12-18, por la misma delegación, contra `docs/plan.md`, `AGENTS.md`, las notas 0002, 0004, 0005 y 0006 y los registros de S5 de ese día.
   - **Cierre de una sesión de agente (punto 3).** La matriz de S5 del 2026-12-18 (nota 0005, "Decisiones (2026-12-18)", punto 1) dejó 19 salidas más de Claude Code, la 2.1.346, con la misma secuencia y contadas igual: entre 794 y 1.493 ms desde el primer Ctrl+C, todas con código 0 (`spikes/s5-ide-bridge/registros/20261218-*/resumen.md`). Con las 50 de antes son 69, entre 680 y 1.493 ms; solo una pasa de 1.080 ms, la del caso solo-lock, y la siguiente se queda en 1.064 ms. Los 3 s son unas 2 veces el máximo medido, no 2,8. Se mantienen: el margen sigue pasando del doble, y `docs/plan.md:255` no cambia. Si en `cargo xtask agent-smoke` una versión de Claude Code tarda más de 2 s en salir, se revisa.
   - **Claude Code con el par 1.25 (riesgo del punto 2).** Sigue abierto. Las 19 sesiones de la matriz llegaron a la pantalla principal, pero con el par 1.24: la línea «claude lanzado» de cada `puente.jsonl` nombra `conpty.dll (1.24.2610.1001)`. Lo único nuevo con el 1.25 es la medida de latencia del 2026-12-18 (nota 0002), con pwsh 7.6 a través de `portable-pty`, sin el cargador propio y sin claude. Lo cierra, como decía el punto 2, el primer `cargo xtask agent-smoke` con el par 1.25.
   - **Tests de `tg-pty` en CI (punto 4).** El punto 4 dejaba al usuario subir ese cambio de CI y gastar minutos de Actions. Por delegación suya lo decide un agente: los tests de integración de `tg-pty` corren en `windows-2022` y `windows-2025` desde el primer commit de `tg-pty`, con el par descargado y comprobado por su SHA-256, sin el caso `claude` y con `volcado-shell` en Git Bash como fallo conocido. El repositorio pasa a público al empezar el hito 1 (`REPO-publico-y-nocturnas`, `docs/pendiente-hito-0.md:140`), y en un repositorio público los minutos de Actions no gastan cupo; eso es conocimiento general de GitHub, no comprobado aquí. Es público desde el 2026-12-27.
   - **Para el plan del hito 1**, de "Efecto sobre el plan" (0003:208-233), de "Pendiente, fuera de S4" (0003:269-275) y de este punto: el cargador propio con los arreglos del punto 1 de "Decisiones (2026-12-17)" antes de portar `pty_own.rs` y `win.rs`; el par 1.25 en su subcarpeta, comprobando que la DLL y `OpenConsole.exe` son de la misma versión y que el anfitrión es `OpenConsole.exe`; contestar siempre `ESC[c` y `ESC[6n` desde el primer byte, también tras cada redimensionado con el 1.25, y contestar a `ESC[?2026$p`; probar con teclado de verdad, con PSReadLine y con Claude Code la regla de teclado (kitty si está activo; si no, win32-input-mode), porque no se sabe cómo lee la entrada Claude Code en Windows; las dos políticas de cierre; el trait `Pty` del punto 5; la batería de S4 como tests de `tg-pty`; y las observaciones de S2 (nota 0006:331-342): `SetConsoleCtrlHandler(None, 0)` antes de abrir cada PTY, o un test que pruebe que los hijos reciben Ctrl+C sin ello, y un test con flags 0.

## Decisiones (2026-12-24), paquete P14

Lo de esta sección lo decidió un agente al escribir la parte de Windows de `crates/core/tg-pty`, por delegación del usuario. El trait y sus tipos son los del punto 5 de "Decisiones (2026-12-17)", sin cambios. Lo medido, con el par 1.25.261109001 en Windows 10.0.26100, sale de los tests del crate, que lo repiten en cada ejecución salvo donde se dice.

1. **Lo que el trait no decía.**
   - `ExitStatus` es el de la biblioteca estándar. El error es uno propio, con la operación, el detalle y, si lo hay, el número de error de Windows.
   - El par se carga con `ConptySystem::load(carpeta)`, con la ruta completa. Los dos archivos tienen que llevar exactamente la versión 1.25.2611.9001, la del paquete fijado. No se mira su SHA-256: eso lo hacen `cargo xtask fetch-native` y, cuando exista, el instalador. Pedir una segunda carpeta en el mismo proceso es un error.
   - El anfitrión se comprueba en cada `spawn`, antes de lanzar nada, con el handle del proceso que hay detrás del `HPCON`. Ninguna función del par lo da, así que se lee de su estructura interna; vale porque la versión de la DLL es exacta, y un test lo contrasta con la lista de procesos de Windows. **Al cambiar de par hay que volver a mirarlo.**
   - La ruta del programa y la de la carpeta son completas; no se busca en el `PATH`. Un `.bat` o un `.cmd` con `CommandSpec::Args` es un error, porque los lee `cmd.exe` y un argumento podría colar una orden: van con `CommandSpec::Line`. De una variable de entorno repetida vale la última, y el `Debug` de `SpawnSpec` no enseña los valores.
   - La cola del escritor admite escrituras mientras lo pendiente no llegue a 16 MiB; después da `WouldBlock` sin quedarse con nada. `flush` no espera.
2. **Soltar el escritor es el fin de la entrada, pero el programa no lee un fin de archivo.** Cierra la observación de "Sin segundo verificador". El par lo trata como si se hubiera cerrado la ventana: el programa y su hijo acaban los dos con el código 0xC000013A, en modo crudo y en modo normal, y `read` no llega a ver ningún fin. Quien solo ha terminado de escribir no puede soltarlo; está escrito en `take_writer`, para `tg-term`.
3. **Cerrar.**
   - **Después de cerrar un terminal de usuario hay que seguir leyendo o soltar el lector.** Con un programa parado escribiendo (`flood 100`), lo que tarda en acabar depende de eso: con alguien leyendo, de 2 a 3 ms; si se suelta el lector, o el `Pty` entero sin haberlo pedido, 5,0 s; con el lector guardado sin leer, o el `Pty` cerrado y vivo sin haberlo pedido, seguía vivo a los 25 s, y solo lo acaba `kill`. Los 10 s del punto 3 de "Decisiones (2026-12-17)" cubren los dos primeros casos y no el tercero. Uno que no escribe acaba en 1 o 2 ms, lea alguien o no. Medido dos veces cada caso, en una copia, sin guardar los datos; los tests no esperan esos 5 s.
   - Soltar solo el lector, sin cerrar, es como cerrar para un programa que siga escribiendo: también acaba a los 5,0 s, con el código 0xC000013A. A uno que no escribe no le pasa nada.
   - El anfitrión sigue vivo mientras alguien tenga el lector sin leer y le quede algo por escribir, aunque se cierre y se mate todo.
   - Soltar una sesión de agente la mata igual que cerrarla: el código de salida es 1. Hace falta matar el job antes de soltarlo, porque si lo mata Windows al cerrarse el último handle el código es 0, que parece un final bueno. Es lo que queda si muere la app entera, y ahí no tiene remedio.
   - Un programa que no usa el terminal, lanzado desde él sin pedir soltarse, sobrevive a cerrar y a soltar un terminal de usuario, y muere con `kill` o con la política de agente. Medido con uno de consola con la suya, sin ventana; con una ventana gráfica sigue siendo una deducción.
   - Con este par, `ClosePseudoConsole` no espera a nadie: poniéndolo en el hilo que llama, los tests de cierre pasan igual (probado en una copia). Va en otro hilo de todas formas, por la trampa 7, y eso lo prueba un test con un par de mentira.
4. **Sin `OpenConsole.exe` al lado, `conpty.dll` arranca el `conhost.exe` de Windows y no avisa.** Ya no es solo lo leído en la rama principal ("Sin segundo verificador"): está medido con el 1.25. Además se acuerda: aunque el archivo vuelva a su sitio, sigue usando `conhost.exe` hasta que acaba el proceso. Por eso cada `spawn` mira que el archivo esté antes de llamar a la DLL, y si falta da un error que no estropea los siguientes. Si aun así el anfitrión es otro, el error lo nombra y dice que hay que reiniciar la aplicación.
5. **Al arrancar, el 1.25 no espera a que nadie conteste.** Manda `ESC[1t`, `ESC[c`, `ESC[?1004h` y `ESC[?9001h`, y sin ninguna respuesta el programa arranca, escribe y acaba en 17 a 20 ms, con flags 0 y con 0x08 (3 de 3 veces cada uno, en una copia). Los 3 s de la trampa 2 no se dan con este par y estos flags. Con `INHERIT_CURSOR`, que `tg-pty` no usa nunca, pregunta además `ESC[6n` y espera un segundo (3 de 3 con 0x01 y 3 de 3 con 0x07). Con esto queda hecho el test con flags 0 que pedía la nota 0006. La regla de "Efecto sobre el plan" no cambia: el terminal contesta siempre, porque los programas también preguntan.
6. **`ReleasePseudoConsole` va antes de poner en marcha el programa**, que nace suspendido: el programa ya tiene su referencia al terminal. Con un segundo de espera a propósito entre las dos cosas, en una copia, pasan los mismos tests.
7. **Ctrl+C.** Se llama a `SetConsoleCtrlHandler(NULL, FALSE)` en cada `spawn`, y un fallo es un error. Sin la llamada, un programa lanzado desde un proceso que ignora Ctrl+C no lo recibe.
8. **El fin de flujo no puede depender solo de la tubería: el lector y el escritor miran también si ha acabado el anfitrión.** Si otro hilo del mismo proceso lanza un programa con `std::process::Command` justo mientras se abre un terminal, ese programa se queda con copias de los extremos de las tuberías, y mientras viva el lector no recibe el fin de flujo ni el escritor un error, aunque el anfitrión ya no esté. Medido: con el código de antes, el test que lanza programas desde dos hilos mientras abre diez terminales se quedó esperando las 2 veces que se probó. En la app pasaría a menudo, porque los servidores de lenguaje, git y los agentes por tubería se lanzan así. *[Deducido]*: `ConptyCreatePseudoConsole` tiene copias heredables mientras lanza su anfitrión, y la biblioteca estándar lanza con todo lo heredable.
   - Los extremos de este proceso son ahora de tuberías con nombre, únicas y de un solo uso, porque las de `CreatePipe` no dejan esperar a dos cosas a la vez. Cada lectura y cada escritura espera a la tubería y al proceso del anfitrión, sin otro hilo. Lo que el anfitrión dejó escrito se lee antes del fin.
   - El programa ajeno sigue teniendo esas copias mientras viva; no se ha visto que molesten a nada más.
   - Los programas del terminal no heredan ningún handle de este proceso, y ahora lo prueba un test.
9. **`resize` no bloquea.** Con el programa parado escribiendo y nadie leyendo, el anfitrión tampoco atiende los cambios de tamaño: llamando al par desde el mismo hilo, la llamada 683 no volvía nunca *(medido en la revisión)*, y con el `Pty` prestado no se podía ni cerrar ni matar. Van a un hilo que solo existe mientras hay alguno por hacer, y de varios seguidos se aplica el último; cerrar saca de la llamada al que esté parado. El error de uno sale en el siguiente. Redimensionar cuando el programa ya acabó no hace nada; antes daba el error 232.

Límites de esta parte: ningún test ejecuta un shell, que es el segundo cambio de P14, con la batería de S4 en pwsh 7, cmd y Git Bash. Que la DLL busque sus dependencias solo en su carpeta y en `System32` no lo prueba ningún test. Tampoco que una sesión de agente se mate antes de cerrar su terminal, y no después: se hace así para que el código de salida no dependa de si llega antes el aviso de cierre, y al revés los tests también pasan. Y en los dos runners de Windows no se ha ejecutado todavía.

## Decisiones (2026-12-24), paquete P15

Lo de esta sección lo decidió un agente al escribir la parte de Linux y macOS de `crates/core/tg-pty` (`src/unix/` y `tests/unix/`), por delegación del usuario. El trait no cambia.

**Nada de esta parte se ha podido ejecutar en Linux ni en macOS desde aquí**: lo hizo por primera vez el CI, y lo que enseñó está al final de esta sección. Se escribió en Windows. Lo comprobado antes de eso es que el crate y sus tests compilan, y pasan clippy con los avisos como errores, para `x86_64-unknown-linux-gnu` y `aarch64-apple-darwin` (con la biblioteca estándar compilada desde su código, sin enlazar), y que los tests de lo que no toca el sistema pasan en Windows. Lo que hacen los sistemas está leído en su código (Linux 6.8 y XNU, en su espejo público). Lo marcado *[deducido]* no lo dice el código directamente.

Para repetir ese clippy desde Windows, en una copia del repositorio y sin red: una carpeta con lo que deja `cargo vendor` y, además, las de `library/vendor` del componente `rust-src`, porque sin esas falta `wasip1`; un `.cargo/config.toml` que cambie crates.io por ella (con `--config` no vale, porque `cargo clippy` no se lo pasa al cargo que lanza); y `cargo clippy --offline --locked -p tg-pty --target DESTINO -Zbuild-std --all-targets --all-features -- -D warnings`, con `RUSTC_BOOTSTRAP=1`.

1. **Propia, sobre `rustix`, `libc` y `std::process`**, como proponía el plan, y no `portable-pty`. `libc` entra por dos cosas que `rustix` no tiene: las señales con las que nace un programa y, en macOS, la lista de procesos.
2. **El árbol es la sesión del programa, no su grupo.** El plan decía que `kill` fuera `killpg`, pero un shell interactivo pone cada trabajo en su grupo y quedarían vivos. `kill` busca en la lista de procesos los de la sesión, los detiene, repite hasta que no aparece ninguno nuevo y entonces los mata; con `KillTree`, también a los descendientes que pidieron otra sesión con `setsid`. Se detienen antes porque, al morir uno, sus hijos pasan a serlo de otro y ya no se les reconoce. El programa no se recoge hasta que se suelta el `Pty`: mientras tanto su número, que es el de su grupo y el de su sesión, no puede ser de otro.
3. **Cerrar un terminal de usuario tiene dos partes.** Primero el aviso, SIGHUP y SIGCONT al programa y al grupo en primer plano, con el terminal todavía abierto para poder leer el final. Cuando sale el programa, o al matarlo, se cuelga de verdad, y el lector acaba aunque quede alguien con el terminal abierto; después de colgar lee como mucho 256 KiB. Hay dos casos en los que las dos partes van juntas: si ya se había soltado el lector, porque nadie va a leer el final y un programa que no hiciera caso del aviso se quedaría ahí para siempre; y si el programa es de otro usuario, como `sudo`, que no admite señales de la app pero sí las que manda el sistema al colgar. A los trabajos en segundo plano no se les avisa: en cualquier terminal lo decide el shell.
4. **Soltar el escritor es el aviso de cierre**, igual que en Windows (punto 2 de P14), y no un Ctrl+D, que solo es un fin de archivo en modo normal y al principio de una línea.
5. **El programa lo lanza y lo espera un hilo propio.** La petición de Linux de que un proceso muera con quien lo lanzó va por hilo, no por proceso, y el que llama a `spawn` puede acabar antes.
6. **Cómo nace el programa:** con ninguna señal ignorada ni bloqueada, sin más descriptores que los tres suyos, con el modo de siempre del sistema y con `IUTF8`, para que borrar una letra borre todos sus bytes. `CommandSpec::Line` es un error, y las rutas van completas.

**Lo que no se cumple en Unix**, dicho también en `ClosePolicy`, en `Pty` y en `PtySystem`:

- **Si muere la app, una sesión de agente no muere entera.** En Linux, el sistema mata al hijo directo, salvo que sea un programa `setuid`; en macOS solo le llega SIGHUP. Lo que esté en primer plano recibe SIGHUP, y lo demás sigue vivo. Para el hito 4 queda una idea sin probar: que `tg-ptyhost` recoja a los huérfanos con `PR_SET_CHILD_SUBREAPER`, que solo existe en Linux.
- Un programa con sesión propia cuyo padre **ya había acabado** no se encuentra, tampoco con `KillTree`.
- Los de otro usuario, como los de `sudo`, no se dejan matar: `kill` mata a los demás y da un error.
- Si otra parte de la app recoge a los hijos de todos, o ignora SIGCHLD, no se sabe cómo acabó el programa, y `kill` da un error en vez de arriesgarse a matar a otro.
- **En macOS, `spawn` puede no volver mientras viva otro programa** que la app lance desde otro hilo en ese mismo instante. La biblioteca estándar sabe que un programa arrancó cuando se cierra una tubería, y allí la crea en dos pasos, primero la tubería y después que nadie la herede *[leído: `sys/process/unix/unix.rs` y `sys/pipe/unix.rs` de la 1.100.1]*; el que nace entre los dos se queda con ella. Mientras tanto el programa ya está en marcha y no hay `Pty` con el que matarlo. Son microsegundos *[deducido, sin medir]*, y en Linux no pasa. Quitarlo pide lanzar sin la biblioteca estándar, o un cerrojo común a todo lo que lance programas en la app; no se ha hecho.
- **En macOS, al salir el hijo directo el sistema les quita el terminal a los demás**, así que el fin de flujo llega entonces y no cuando acaba el último. Además, si nadie lee durante unos 0,6 s mientras el último programa cierra el terminal, el sistema tira lo que quedaba *[deducido: son 60 pulsos de reloj; que lo tira, medido en el CI el 2026-12-27: leyendo a los 1,5 s no llega nada, cinco veces de cinco]*; y con salida sin leer y otros programas dentro, el hijo directo puede no acabar de salir hasta que alguien lea *[deducido]*.

**Lo que tiene que saber `tg-term` (P16):**

- Hay que estar leyendo siempre, también mientras se cierra. En Windows lo pedía el aviso de cierre; en macOS, no perder el final.
- El plazo y el `kill` de después hacen falta igual: un programa puede no hacer caso de SIGHUP. Lo que siga vivo en segundo plano no impide que llegue el fin de flujo, así que **un cierre sin `kill` puede dejar programas**, como en cualquier terminal.
- Los códigos de salida no son los de Windows: lo matado acaba con la señal 9 y lo cerrado, con la 1, y entonces `ExitStatus::code()` es `None`. Un shell puede atender el aviso y salir con un código.
- `TERM`, `COLORTERM`, `LANG` y las demás variables las pone quien llama.
- `spawn` no se llama desde un hilo que no pueda pararse, por lo de macOS. Y en Unix `close` y `kill` no van en otro hilo: no esperan a nadie, pero miran la lista de procesos del sistema, unas cinco veces cuando matan.

Límites de los tests: ninguno lanza `sudo`; lo que se prueba es que, si el programa no admite señales de este proceso, se cuelga en el momento. Y el del programa ajeno lanzado a la vez se repite, hasta tres veces, cuando en macOS `spawn` se queda parado por lo de arriba.

Pendiente: `src/unix/queue.rs` repite casi entero `src/windows/queue.rs`, porque otro cambio estaba tocando esa carpeta; cuando los dos estén dentro se pueden juntar. Si el CI enseña que algo de lo leído no es así, se corrige aquí.

**Lo que enseñó el CI**, el mismo 2026-12-24 *[medido; ejecuciones 51651625966 y 51651913523]*. En `macos-15` pasó todo a la primera, las dos veces. En `ubuntu-24.04` pasaron 1191 tests de 1192, y el que falló encontró un fallo de verdad: **en Linux, escribir en el maestro no es un error aunque ya no quede ningún programa dentro.** El sistema cuenta al propio maestro entre los que tienen abierto el otro extremo, así que acepta lo escrito y lo guarda *[leído: `pty_common_install` y `pty_write` en `drivers/tty/pty.c`, y `n_tty_write` en `drivers/tty/n_tty.c`, de la 6.8]*. Tenía dos efectos en una pestaña con el programa ya acabado y sin cerrar: quien escribía no se enteraba nunca; y, con más de lo que le cabe al terminal, el hilo que vacía la cola daba vueltas sin parar, porque `poll` contesta a la vez que no se puede escribir y que está colgado *[deducido del código, y el test nuevo lo mira]*. Ahora, antes de cada escritura se mira si el terminal está colgado, y entonces es un error, como en macOS y en Windows. Si alguien volviera a abrir después ese terminal, este crate no lo vería: el lector también acabó ya.

## Decisiones (2026-12-24), paquete P14, segundo cambio

La batería de S4 con los tres shells dentro. Lo decidió un agente, por la misma delegación que el primer cambio. Los puntos siguen la numeración de "Decisiones (2026-12-24), paquete P14" y, donde dicen otra cosa, valen estos: lo de arriba no se ha tocado. Medido en Windows 10.0.26100, con 24 hilos, PowerShell 7.6.11 y Git para Windows 2.55.0.5; donde dice "en una copia", con un programa desechable cuyos datos no se han guardado.

10. **Qué se prueba.** Quince casos en cada shell, en `crates/core/tg-pty/tests/conpty/battery.rs`: `2026-orden`, `2026-consulta`, `kitty-salida`, `kitty-entrada`, `shift-enter-win32`, `salida-eof`, `redimensionar`, `matar`, `cierre-sin-lector`, `volcado`, `volcado-shell`, Ctrl+C, la carpeta, un guion por lotes con espacios, tildes, `&` y paréntesis en la ruta, y cerrar con el shell parado en su prompt. Y dos sueltos: en PowerShell, con Shift+Enter, PSReadLine abre otra línea; en Git Bash, matar sin cerrar. El que mira o escribe dentro es `fake-agent`, y `claude` no va.
    - **Nada del usuario.** `pwsh -NoLogo -NoProfile`, `cmd /d` y `bash --noprofile --norc`, con el entorno montado entero en el test y todas las carpetas de usuario en una temporal. PowerShell y bash escriben ahí su historial, y un test lo mira. El historial de PSReadLine del usuario tiene el mismo tamaño y la misma fecha antes y después.
    - **Dónde está cada shell.** `cmd`, en la carpeta de sistema. `pwsh`, en el `PATH` y, si no, en `Archivos de programa`. Git Bash, a partir del `git.exe` del `PATH` o donde lo deja su instalador, y solo si está su `msys-2.0.dll`: el `bash.exe` de `System32` es el de WSL. Si falta uno, sus tests fallan y dicen cuál y cómo se instala.
    - **Tamaños.** `volcado`, 8 MiB: la tubería es de 4 KiB, así que se llena unas dos mil veces, y los 100 MiB con un solo programa ya están en `stream.rs`. `volcado-shell`, 520 líneas en Git Bash, unos 34 KB, porque pierde un byte por cada 32 KiB y basta con pasar de ahí; y 130 en los otros dos, unos 8 KB: `type` y el `cat` de PowerShell escriben línea a línea, cada una por el mismo camino, y así llenan dos veces la tubería. Con cuatro núcleos ocupados van a unas diez líneas por segundo, y con 520 el de PowerShell no acababa en un minuto.
    - **Lo que se teclea es corto a propósito**, de menos de 20 caracteres. El editor de línea de PowerShell y el de Git Bash van letra a letra, y con cuatro núcleos ocupados cada una puede tardar más de medio segundo: una orden de 95 no acababa de entrar en un minuto (ver el punto 13).
    - **`volcado-shell` en Git Bash es un fallo conocido**, y su test falla si deja de perder.
11. **Lo que encontró en `tg-pty`, arreglado con su test.**
    - **La carpeta con el prefijo `\\?\`**, el que pone `Path::canonicalize`. `cmd` avisa de que no admite rutas UNC y se va a la carpeta de Windows; en PowerShell falla `cd ..`; Git Bash funciona. Ahora `spawn` quita el prefijo si la ruta es de un disco y sin él es la misma. No hace falta mirar lo larga que es: Windows rechaza una carpeta actual de más de 258 caracteres con el prefijo y sin él.
    - **`kill` no mataba lo que lanza Git Bash.** MSYS crea todos sus programas con `CREATE_BREAKAWAY_FROM_JOB` si el job lo permite, y el de un terminal de usuario lo permite: quedaban vivos, fuera del job, y el fin de flujo no llegaba en 60 s. Ahora `kill` mata además a los que siguen en la consola del terminal. Se sabe con `NtQueryInformationProcess` y la clase 49, `ProcessConsoleHostProcess`, que **no está documentada**; si un Windows dejara de entenderla, `kill` haría lo de antes y lo dirían los tests. Un número sin el bit de abajo no es el del anfitrión, sino el de quien creó el proceso, y puede estar reutilizado: sin mirarlo, `kill` podría matar un programa ajeno.
    - **Tampoco se escapa lo que está arrancando.** Un programa no está en la consola hasta que arranca. Con los 24 núcleos ocupados, 8 de 90 veces `kill` llegó antes, y el programa siguió vivo. Y MSYS los crea suspendidos: si muere antes de soltar uno, ese queda parado para siempre (aparecieron siete después de que nextest matara unos tests). Ahora `kill` mata lo que esté suspendido y haya creado uno de los que mata, y sigue mirando en otro hilo hasta que acaba el anfitrión, unos diez segundos como mucho. No espera a ese hilo.
    - **Con `kill` y `close`, en cualquier orden, `tg-pty` acaba también con el anfitrión**, y con eso el fin de flujo llega siempre. Sustituye lo que dice el punto 3 de que el anfitrión sigue vivo "aunque se cierre y se mate todo". Con `close` después de `kill` no bastaba con cerrar: lo que se mata puede tardar en morir, el anfitrión se encuentra el cierre con programas dentro, y entonces no se va mientras alguien tenga handles suyos *[la causa es una deducción; un test la reproduce quedándose con copias de los handles del programa]*. Medido en Git Bash, con un programa de los que sobreviven y los cuatro núcleos ocupados: 16 de 36 veces no había llegado a los 5 s, y con el arreglo, 0 de 36 *(en una copia)*. A cambio puede perderse lo último que se escribió: quien lo quiera espera un poco entre `kill` y `close`.
    - **Qué lo prueba.** Cada parte que este cambio añade a `kill` y a `close` tiene un test que falla si se quita, probado con mutaciones en una copia: matar lo del terminal, la marca de la consola, lo suspendido, que quien lo creó sea el hijo directo u otro de los que mata, que ese otro sea más viejo que lo creado, mirar otra vez por si ha aparecido alguno, seguir mirando en otro hilo y acabar con el anfitrión. De los diez segundos solo se prueba que a los 400 ms sigue mirando, y de las 16 veces seguidas, que son más de una.
    - Un programa que no usa el terminal y no colgaba del job, como uno con ventana lanzado desde Git Bash, sigue vivo aunque se llame a `kill`. En `cmd` y en PowerShell muere, porque está en el job.
12. **Lo que hace cada shell, que no es de `tg-pty`.**
    - **En Git Bash, el fin de flujo no llega mientras viva un programa de los que sobreviven**, ni al cerrar, ni con `exit`, ni con `kill` si no se cierra, porque MSYS se lo lanza con los handles de la consola heredados. Medido: el shell acaba y a los 3 s no había llegado, ni a los 2 s de `kill`; en `cmd` y en PowerShell llega en menos de 7 ms. Con el plan del punto 3 de "Decisiones (2026-12-17)", cerrar, esperar 10 s y llamar a `kill`, `tg-term` no nota más que la espera. Con `exit`, y con `kill` si no cierra, tiene que mirar además si el hijo directo ha salido, con `try_wait` o `exit_waiter`: el fin de flujo solo no basta. El límite está escrito en `ClosePolicy` y en `Pty::kill`.
    - **Git Bash puede perder lo que se escribe justo después de redimensionar en el prompt**: la primera letra, o deja de leer. 2 de 528 veces sin carga y 13 de 31 con ella; `cmd` y PowerShell, 0 de 24 cada uno. La entrada estaba completa en el búfer de la consola, y era bash quien no la leía *(en una copia)*. Si se recupera solo no se sabe: uno seguía parado a los 60 s. Redimensionar con un programa en marcha no falló nunca, y es lo que hace el test.
    - **PowerShell 7.6.11 se cae a veces con Ctrl+C**: 13 de 1.450, con el código 0xE0434352 y una `ObjectDisposedException` en `PipelineProcessor.Stop`. El test repite, como mucho cinco veces, solo si sale ese código. Que pase igual en otro terminal se deduce de la pila; no se ha probado.
    - **`cmd /c` y `/k` sin `/s`** quitan unas comillas u otras según lo que lleve la ruta: con `&` y paréntesis, la forma `"ruta"` falla. Con `/s` y un par de comillas más por fuera funciona siempre, y es lo que dice ahora `CommandSpec::Line`. No se lanza un `.cmd` poniéndolo de programa: Windows ejecutaría `cmd` sin `/d`, que lee el `AutoRun` del usuario.
    - Un programa que no hace caso del aviso de cierre lo acaba Windows a los 5,0 s, igual en los tres.
13. **Cuánto tarda y cuánto aguanta.** Los tests de `tg-pty` pasan de 68 a 124 y de 1,9 a unos 2,6 s, y `cargo xtask check` se queda entre 16 y 21 s. Pasan veinte veces seguidas con la máquina libre y otras veinte con 24 procesos ocupando los 24 hilos (de 33 a 43 s cada una), sin dejar programas ni carpetas; en una de esas veinte, cargo-nextest avisó de que algún proceso había tardado más que su test en irse, sin que quedara ninguno.
    - **Con cuatro núcleos y cuatro procesos ocupándolos**, y cuatro tests a la vez, más parecido a un runner cargado, la primera versión de la batería fallaba en una de dos vueltas: lo que se tecleaba, o las 520 líneas del `cat` de PowerShell, no acababa en el minuto que espera cada paso, y el test más lento rozaba los 120 s a los que nextest lo mata (118 s). Con las órdenes cortas y las 130 líneas pasan las dos vueltas, y con ocho procesos, una de una; el más lento, 68 s. Es `llegan_enteros_100_mib`, del primer cambio, que ahora espera 90 s en vez de 60. Sin esa carga ajena, con cuatro núcleos, la batería entera son unos 8 s *(medido en la revisión, antes de acortar)*.
    - Queda **un fallo sin confirmar**: con los 24 hilos ocupados, y antes del último arreglo de `kill`, una vez `git_bash::ctrl_c` no vio ni lo primero que manda siempre el anfitrión (`ESC[1t`, `ESC[c`…) ni el eco de la orden, solo el prompt. No se ha repetido en esas veinte ni al abrir a propósito 1.897 pestañas de `cmd` y 319 de Git Bash con la misma carga. Lo más probable es que fuera del test *[deducido, no reproducido]*: el mensaje solo enseña la salida desde la última orden, así que lo del anfitrión no falta, y basta con que bash escribiera dos prompts tras Ctrl+C, porque el segundo pasaría por el de la orden siguiente. El test espera ahora al texto de esa orden, no solo al prompt.
    - De paso se arregla un test del primer cambio, `escribir_no_espera_y_soltar_entrega_lo_que_queda`, que fallaba una de cada muchas veces: daba permisos de escritura a un hilo que podía haber acabado ya.

Límites de esta parte: en los dos runners de Windows no se ha ejecutado, así que falta saber que la clase 49 responde igual en el build 20348 y que los tests aguantan con 4 núcleos y otras versiones de cada shell. Si Git Bash muere por el aviso de cierre justo entre crear un programa y soltarlo, el `kill` de después no encuentra ese programa, que se queda suspendido: solo conoce al hijo directo, que en Git Bash es un lanzador, y a los que mata él. Con `kill` queda una ventana parecida y mucho más corta: un programa que se acabe de crear justo después de mirar por última vez *[deducido]*. Un programa elevado, que Windows no deja abrir, no lo mata nadie. Y si nextest mata un test por tiempo, sus programas de Git Bash pueden quedar vivos: unos acaban solos a los 120 s, y los que estaban suspendidos no.

**La cola del escritor, una sola.** Con los dos cambios dentro, lo que la sección de P15 dejaba pendiente está hecho: `src/queue.rs` sirve a Windows y a Unix, y ya no están `src/windows/queue.rs` ni `src/unix/queue.rs`. Lo único que cambia fuera es que, si el terminal ya no acepta nada, en Windows el error es siempre `BrokenPipe`, como en Unix, y no el que diera la tubería.

**Lo que enseñó el CI**, el mismo 2026-12-24 *[medido; ejecución 51658577717, commit `a5e6b1d`]*. En `windows-2022` (build 20348) y en `windows-2025` (26100) pasan los 47 tests de la batería a la primera, y ninguno de `tg-pty` llega a 4 segundos. La clase 49 responde igual en los dos: sin ella fallarían los de `kill` con Git Bash. Los shells de esos runners son de otra versión y están en inglés.

## Decisiones (2026-12-25), cerrar un terminal recién abierto

Lo de esta sección lo decidió un agente por delegación del usuario; si el usuario no está de acuerdo, se cambia.

1. **El fallo.** Un terminal de usuario que se cerraba en sus primeros milisegundos seguía vivo, con su programa dentro, hasta que `tg-term` lo mataba a los 10 segundos. Lo encontró el agente que escribía `tg-core`. Se repite solo con `tg-pty`.
2. **La causa.** Un programa tarda unos 10 a 13 ms en llegar a su consola desde que se lanza, y hasta 19 con la máquina trabajando, y el anfitrión avisa del cierre **una sola vez, a los que ya están**. El que llega después no se entera y sigue como si nada. *[Medido, con `cmd /d` y `ping`, cerrando a los 0, 3, 6 y 9 ms y justo después de que la clase 49 diga que el programa está en la consola, 12 veces cada uno:]*

   | Al cerrar | Siguen vivos |
   |---|---|
   | El programa aún no estaba en la consola | 82 de 96 |
   | Ya estaba | 0 de 96 |

   Los otros 14 murieron, pero con `0xC0000142`: el anfitrión se había ido y no pudieron arrancar.
3. **El arreglo.** El hilo que cierra (`tg-pty-cierre`) espera antes a que el programa lanzado esté en la consola, a que acabe o a que pasen **5 segundos**. `close` sigue sin esperar a nada. Cabe en los 10 segundos de `tg-term` y solo lo agota un programa con ventana, que no llega nunca a la consola y al que el aviso tampoco le habría llegado. Si Windows dejara de contestar a la clase 49, no se espera, y queda como antes. Con el arreglo, 0 de 192 siguen vivos, y todos acaban con `0xC000013A`. Un test cierra nada más abrir, con las dos políticas; sin el arreglo falla.
4. **Lo que queda.** Solo se espera al programa lanzado, no a los que él esté lanzando en ese instante. En Git Bash, el programa lanzado es un lanzador: cerrando en los primeros 20 ms, 4 de 84 veces el bash de verdad llegó tarde y el terminal no acabó solo *[medido]*; a partir de los 25 ms, 0 de 72. Ahí sigue valiendo el plazo de `tg-term`. No se mata a los que llegan tarde porque un programa puede lanzar otro para guardar algo al recibir el aviso, y no se distinguen.

## Decisiones (2026-12-25), paquete P25

Lo de esta sección lo decidió un agente por delegación del usuario; si el usuario no está de acuerdo, se cambia.

Los puntos 1 a 8 son del primero de los dos cambios de P25: el binario `agent-smoke`, de `tg-testkit`. El segundo, `cargo xtask agent-smoke`, que es como se lanza, está al final de la sección. `--help` dice qué hace y con qué códigos acaba. Abre un terminal con `tg-term`, el par 1.25 y la política `KillTree`, lanza `claude --permission-mode default` desde la raíz del repositorio, espera su pantalla principal, y sale con Ctrl+C, 400 ms, Ctrl+C.

1. **Claude Code llega a su pantalla principal con el par 1.25.** Se cierra el riesgo del punto 2 de «Decisiones (2026-12-17)», y no hace falta volver al 1.24. *[Medido en Windows 11, build 26100, con Claude Code 2.1.346, el binario en modo de depuración y la máquina con otras cosas en marcha: 17 arranques, todos sin mandar ningún mensaje. Los 17 llegaron, salieron con código 0 y no dejaron ningún proceso.]*

   | | Arranques | Milisegundos |
   |---|---|---|
   | Hasta la pantalla principal, el primero | 1 | 975 |
   | Hasta la pantalla principal, los demás | 16 | de 339 a 365 |
   | Hasta salir, desde el primer Ctrl+C | 17 | de 1.413 a 1.642 |

   El primer tiempo va desde que se pide abrir el terminal hasta que se ve la pantalla que después se da por buena. Otro agente lo repitió dos veces al revisar el cambio, con `DISABLE_AUTOUPDATER=1` en el entorno: 353 y 346 ms hasta la pantalla, y 1.544 y 1.553 ms hasta salir.

   Desde una copia del repositorio en otra carpeta sale el diálogo de confianza: `agent-smoke` dice cuál es, no le contesta nada y lo cierra.
2. **El plazo de 3 s para salir se mantiene.** Las 69 salidas de antes iban de 680 a 1.493 ms, y solo una pasaba de 1.080; estas pasan todas de 1.400. No se sabe por qué: cambian a la vez el par (allí era el 1.24), cómo llega el Ctrl+C (aquí lo codifica el núcleo según los modos que pide Claude Code, como en la app; allí era el byte 0x03) y la configuración con la que arranca. El margen baja de 2 veces el máximo a 1,8. No llega a los 2 s en los que habría que revisarlo (punto 2 de «Decisiones (2026-12-18)»), y `agent-smoke` avisa si algún día los pasa.
3. **Qué cambia en Claude Code si el terminal no contesta** (0004:734, criterio 12 del hito 1). *[Medido con 15 de los 17 arranques: dos pasadas de seis, con las cuatro consultas escondidas de una en una entre dos arranques tal cual, y una de tres para las imágenes, esta con una copia del binario recortada a ese arranque. Los siete seguidos que hace ahora `--replies` solo se han ejecutado con `fake-agent`.]* Hace las cuatro consultas. En su pantalla principal:

   | Consulta | En la app | Qué cambia |
   |---|---|---|
   | Nombre y versión (`CSI > q`) | Se contesta | Sin respuesta, nada |
   | Tamaño de celda (`CSI 16 t`) | Se contesta | Sin respuesta, nada |
   | Estado del programa (OSC 7501) | Se contesta | Sin respuesta, el título, y deja de contar su estado |
   | Imágenes de kitty (`APC G`, `a=q`) | No se contesta: están apagadas | Contestando que las hay, nada |

   «Nada» es ni el texto, ni los colores, ni el cursor, ni los modos que pide, incluido el teclado kitty. Esconder la de las imágenes no prueba nada, porque con el límite a 0 el núcleo ya no la contesta; por eso `--replies` hace siete arranques y no seis: el que sobra le dice que las hay. No hay motivo para revisar el punto de las imágenes de kitty de la nota 0004. Solo vale para esa pantalla: qué haría durante una conversación no se ha mirado, porque no se le manda ningún mensaje.
4. **Qué se resta en `--replies`.** Dos arranques iguales pueden diferir: en la primera pasada cambiaban 68 celdas de la fila en la que se escribe y 19 de la 37, y en la segunda, nada. Pero en esa segunda la 37 cambió en los cuatro arranques de en medio, así que **dos de referencia no bastan** para saber qué cambia solo, y con más haría falta lanzarlo muchas más veces. Por eso lo que cambia entre los dos de referencia no cuenta, y lo que cambia en más de uno de los de en medio se dice aparte, sin achacárselo a ninguna respuesta. Queda un caso: algo que cambie al azar en uno solo sale como si fuera de esa respuesta. Se ve repitiendo la pasada.
5. **Qué es la pantalla principal.** El cuadro donde se escribe (una raya, una sola fila que empieza por `>` o `❯`, y otra raya), sin nada que espere una respuesta y con la sesión iniciada, durante un segundo entero sin que cambie nada, o cinco si no para de cambiar. Todo lo demás no vale: una pantalla en blanco, un error, un prompt de un shell, una lista de opciones. La frase de un diálogo conocido manda sobre el cuadro aunque se vean a la vez, menos la de las novedades, que la pantalla principal lleva arriba. Es a propósito que falle de más: si unas novedades llevan la frase de otro diálogo, `agent-smoke` dirá ese diálogo sin que esté, y habrá que cambiar la frase; al revés, le mandaría dos Ctrl+C a un diálogo. Un diálogo se dice por su clase (la confianza en la carpeta, el inicio de sesión, los términos, los archivos de fuera que pide un `CLAUDE.md`, una clave de API, los servidores MCP, unos ajustes con errores, la primera configuración, las novedades, u otro). *[Comprobado también con lo que se grabó en S4 y S5, sin enseñar nada de ello: dice bien la clase de cada pantalla, y en ninguna grabación que pase por la principal hay un momento en el que el cuadro esté a la vista con una de esas frases.]*
6. **Lo que no hace nunca.** Lo único que escribe en el terminal es Ctrl+C, en una función que no recibe argumentos: dos como mucho, el primero solo desde la pantalla principal y el segundo no si entre tanto se ha abierto un diálogo. A un diálogo no se le manda ni eso, porque podría valer como un «no» del usuario: se cierra el terminal, que mata el árbol. De la pantalla solo salen clases, cuentas y números de fila; ni el texto, ni el título, ni lo que diga el terminal de un fallo suyo. De Claude Code solo se miran el ejecutable y su versión, de la que se enseñan las cifras. No se graba nada.
7. **Su entorno.** Si `agent-smoke` corre dentro de otro agente (está `CLAUDECODE` o `AI_AGENT`), se le quitan esas dos, `CLAUDE_PID`, `CLAUDE_EFFORT` y las que empiezan por `CLAUDE_CODE_`, `CLAUDE_AGENT_` y `CLAUDE_PREVIEW_`. Si no, se quedan, porque muchas `CLAUDE_CODE_…` son ajustes que puede poner el usuario. Las demás, como `CLAUDE_CONFIG_DIR` o las `ANTHROPIC_…`, no se tocan, y las del terminal son las que pone `tg-core`.
8. **Los tests no lanzan nunca Claude Code.** El `PATH` que recibe `agent-smoke` en ellos tiene una sola carpeta, la del test, y en ella `claude` es `fake-agent`, que para eso admite ahora el guion por una variable de entorno. Todo lo que pinta lleva una palabra que no puede aparecer en lo que dice `agent-smoke`, y al acabar se mira que no quede ningún proceso, tampoco si lo matan o lo paran con Ctrl+C.

Límites:

- En Linux y macOS no se ha ejecutado, ni con `fake-agent`: solo se ha comprobado que compila y pasa clippy, como en P15. Los tests se ejecutarán ahí por primera vez en el CI.
- Las frases de los diálogos son las de la 2.1.346. Las de la confianza, los archivos de fuera y el inicio de sesión se han comprobado con su pantalla; las demás, también la de la sesión caducada y la de una clave de API que no vale, solo se han buscado en el ejecutable. Si una versión cambia el cuadro donde se escribe, `agent-smoke` falla diciendo que no reconoce la pantalla y cuántas filas, rayas y marcas ha visto; nunca da por buena otra cosa por no conocer un diálogo, salvo que ese diálogo deje el cuadro a la vista y no lleve ni pie ni opciones con número.
- Que la frase de un diálogo mande sobre el cuadro se decidió después de los 20 arranques, que eran los que había para el primer cambio. Está comprobado con pantallas de prueba, con las capturas y, en el segundo cambio, con dos arranques de Claude Code que llegaron a su pantalla principal (punto 12): la regla no la confunde con un diálogo. Con un diálogo de verdad en marcha sigue sin probarse.
- Un diálogo que se abra más de un segundo después de que la principal deje de cambiar no se ve antes del primer Ctrl+C.
- Lanzarlo cuenta como cualquier arranque para Claude Code: escribe lo suyo en su configuración y puede actualizarse solo. No se le cambia, para no tocar nada de ella.
- El de npm en Windows, `claude.cmd`, no se admite: `tg-pty` no lanza guiones de `cmd`, y se dice.
- El segundo Ctrl+C a `agent-smoke`, que lo acaba en el acto, no tiene test propio. Lo que tiene que pasar entonces, que muera el agente, es lo mismo que cuando lo matan, y eso sí.
- Que no quede ningún programa del agente solo es seguro en Windows, donde el árbol está en un job. En Linux y en macOS, por lo que dice `ClosePolicy::KillTree` en `tg-pty`: si `agent-smoke` acaba de golpe, mueren el agente y lo que esté en primer plano, y lo demás puede seguir vivo; y al cerrar bien se escapa, sin que se avise, el que haya pedido su propia sesión si ya había acabado quien lo lanzó.
- Al preguntarle la versión a `claude` se espera solo su primera línea. Si deja otro programa en marcha, a ese no se le mata.
- Varios tests dependen de que el agente de mentira haga algo dentro de un plazo de `agent-smoke` (400 ms, 1 s o 3 s). Con la CPU ocupada puede no caber, así que se repiten hasta diez veces y vale la primera en la que cabe.

### Segundo cambio: `cargo xtask agent-smoke`

Es del mismo día y con la misma delegación. Toca `xtask/`, `AGENTS.md`, `docs/plan-hito-1.md`, esta nota y una línea de la 0004 y otra de la 0005.

9. **El comando compila el binario con su feature y lo ejecuta.** Le da los argumentos tal como llegan, también los que no son Unicode, y acaba con su mismo código: no tiene copia de lo que admite. Lo común con `vt-suite` está en `xtask/src/testkit.rs`, que sustituye a `vt_suite.rs`. Los tests de `xtask` ejecutan un `tg-testkit` de mentira; ninguno compila ni lanza el `agent-smoke` de verdad.
10. **En un CI se niega.** Si la variable de entorno `CI` lleva algo, sea lo que sea, dice por qué y acaba con 1 antes de compilar, también con `--help`, porque `xtask` no mira los argumentos. Se niega `xtask` y no el binario porque los tests del binario, que ponen `fake-agent` en el lugar de Claude Code, sí van en el CI. Un test mira además que ni `check` ni ningún workflow lo nombran.
11. **Lo que dice al compilar no lleva la carpeta del usuario.** Cargo escribe la ruta entera de cada crate que compila, y el `build.rs` de `tg-vt-ghostty`, dónde ha buscado la biblioteca. Como lo que dice este comando se copia en las notas, sale con `~` en su lugar, según llega, y a cambio sin colores ni barra de progreso. `vt-suite` y `bench` siguen como estaban. *[Comprobado en una copia del repositorio y con `fake-agent`: sin libghostty-vt, sin el par de ConPTY y con un error de compilación dice qué falta, acaba con 1 y no aparece la carpeta.]* Con libghostty-vt dañada sí aparecía, y lo encontró la revisión: si falla el enlazado, rustc escribe la orden entera del enlazador, en Windows con las barras de las rutas dobles, y así no se reconocía. *[Medido con `--help` en otra copia, con la `ghostty-vt.lib` cambiada por un texto: 23 veces antes de corregirlo y ninguna después.]*
12. **Claude Code llega también con el comando y con la regla de los diálogos.** *[Medido en la misma máquina, con Claude Code 2.1.346, el binario en modo de depuración y `DISABLE_AUTOUPDATER=1`: dos arranques, los únicos que hizo quien escribió este cambio.]* Con esto se cumple el criterio 10 del hito 1.

    | Arranque | Hasta la pantalla principal | Hasta salir | Código |
    |---|---|---|---|
    | 1 | 725 ms | 1.534 ms | 0 |
    | 2 | 376 ms | 1.664 ms | 0 |

    Los dos salieron con dos Ctrl+C y sin dejar procesos. El segundo tardó en salir 22 ms más que el que más de los 17 de la tabla del punto 1: sigue por debajo de los 2 s, y el margen de los 3 s sigue en 1,8 veces. Otro agente lo repitió una vez al revisar el cambio, con la misma variable: 366 ms hasta la pantalla y 1.580 hasta salir.

Límites del comando:

- **Con Ctrl+C no da el código de `agent-smoke`.** Les llega a los dos, y `xtask` acaba en el acto. `agent-smoke` cierra lo que tenía abierto y lo dice, igual que si se lanza solo, pero puede decirlo cuando el shell ya ha vuelto a enseñar su prompt. *[Medido en Windows con `fake-agent`, lanzado por `xtask` y por `cargo xtask`: `xtask` acaba con 0xC000013A, y antes de 200 ms no queda ningún proceso.]* Que `xtask` lo espere pediría una dependencia más en él. En Linux y en macOS no se ha mirado.
- Las líneas de cargo de antes, al compilar y lanzar el propio `xtask`, no pasan por él: la de compilarlo lleva la ruta entera.
- La carpeta del usuario se tapa esté escrita con las mayúsculas que sea y con las barras que sea, también repetidas, pero no con su nombre corto de Windows (`NOMBRE~1`). Lo que dice `agent-smoke` una vez en marcha lo tapa él, con otra función: tampoco conoce el nombre corto, ni una carpeta de usuario que esté en la red (`\\servidor\nombre`), salvo que salga con las barras dobles *[comprobado con esa función sola]*. Hay que corregirlo en el próximo cambio que toque `tg-testkit`.
- El comando entero solo se ha ejecutado en Windows. El CI pasa los tests de `xtask` y los del binario en los cuatro runners, y no el comando, que ahí se niega.

## Decisiones (2026-12-26), paquete P32: un programa sin terminal

Lo decidió un agente al escribir `tg-git`, por delegación del usuario. Los traits no cambian.

`tg-pty` da ahora también `Program`: un programa sin terminal ni ventana, como git, que muere con todo lo que haya lanzado. Usa lo que ya había: en Windows, el job con la política de agente; en Linux y macOS, `kill_tree`, sobre una sesión propia. Está aquí porque el job pide `unsafe`. Por qué hace falta, las alternativas y lo que no está comprobado, en la nota 0018, punto 2.

## Decisiones (2026-12-27), nacer dentro del job

Lo decidió un agente por delegación del usuario. Salió al matar la app en un test del paquete P42 (nota 0010). Los traits no cambian.

- **El fallo.** En Windows, un programa nacía suspendido, entraba en su job y entonces arrancaba. Si a este proceso lo matan antes de que entre, se queda suspendido para siempre: no hay job que lo mate, y sin arrancar no acaba. *[Medido con la máquina ocupada: un `git.exe` con su único hilo suspendido y ningún módulo cargado, ocho minutos después de morir quien lo lanzó.]*
- **Lo que se lanza en un terminal nace ya dentro**, con `PROC_THREAD_ATTRIBUTE_JOB_LIST` al lado del atributo del pseudoterminal. Un agente muere con la app aunque la maten mientras nace, que es lo que promete `KillTree`. Lo comprueba `nace_dentro_de_su_job`, que falla con lo de antes *[medido]*.
- **Un shell podía quedarse todavía así**, y se arregló en otro cambio del mismo día (sección siguiente): su job no mata al cerrarse, a propósito, para que siga vivo lo que se suelta.
- **Lo que se lanza con `Program` también**, y se arregló a la vez que lo de los shells. Son git, la orden de preparación y `--version`. Iban por `std::process::Command`, y la biblioteca estándar no deja crear un proceso con un atributo en estable (`CommandExt::spawn_with_attributes`, Rust 1.100.1). Le pasaba al que lo lanzaba si lo mataban, y también si acababa él en ese instante. **La app podía dejar uno aunque se cerrara bien**: espera cinco segundos a lo que esté a medias (nota 0010, «paquete P41», punto 7), y con la máquina a tope pueden no bastar. Un test que falla no espera nada, y uno que pasa podía dejarlo igual que la app *[medido: seis restos en unas cincuenta ejecuciones de los tests de sesiones, cuatro con la máquina a tope y dos con un fallo puesto a propósito; y dos de una sola vez en `tres_a_la_vez_cada_una_en_su_carpeta_y_con_lo_suyo`, que pasa, con una espera puesta a propósito entre crear el git y meterlo en su job]*. Lo que quedaba no gastaba CPU, no había hecho nada y ocupaba unos 4 MB, pero tenía cogido lo que heredó: si la salida de la app iba a una tubería, quien la leía no veía el final.
- **Por qué fue en otro cambio**: `Program` tenía que recibir aparte la entrada y las salidas, porque un `Command` no las enseña, y con él cambiaban `tg-git`, `tg-agent-pty`, `tg-worktree` y dos tests, uno de `tg-testkit` y otro de `tg-core`.
- **En Linux y macOS** no hay nada parecido: el programa no nace parado.

## Decisiones (2026-12-27), un programa sin terminal también nace dentro del job

Lo decidió un agente por delegación del usuario. Es lo que dejó pendiente la sección anterior. Los traits no cambian.

1. **En Windows, nada de lo que lanza `tg-pty` se queda parado si matan a la app mientras lo lanza.** Lo que va con `Program` (git, la orden de preparación y `--version`) nace ya dentro de su job, como lo de un terminal: lo crea el mismo código, con `CreateProcessW`. Y el job de un shell mata al cerrarse hasta que el shell está en marcha; entonces se le quita, y vuelve a valer `LeaveDetached`. Entre las dos cosas, si matan a la app, muere un shell que acababa de arrancar.
2. **Lo que se comparó.**

   | Salida | En contra |
   |---|---|
   | **`CreateProcessW`, y que `Program` reciba algo propio.** Es la elegida | Las comillas, el entorno y la carpeta los pone este crate, y no la biblioteca estándar. Ya lo hacía para los terminales, y ahora se compara con ella en un test. Cambian los tres crates que lo usan |
   | La app entera en un job que mata al cerrarse | Lo que tiene que sobrevivirle nacería dentro: habría que sacar de él, uno a uno, los shells con lo que dejen suelto y cualquier programa que la app abra *[deducido]*. Y solo sirve para `tg-app`, no para los demás binarios ni para los tests |
   | No crearlo parado | Lo que lance antes de entrar en su job se escapa, y el `git.exe` del `PATH` no hace otra cosa: es un lanzador (nota 0018, punto 2). Y si matan a la app entre medias, una orden de preparación seguiría sin dueño hasta el final |
   | Esperar a que la biblioteca estándar deje dar atributos | No se sabe cuándo, y P50 mata a la app de verdad |
3. **`ProgramSpec` sustituye al `Command`**: el programa y sus argumentos, o su línea, con el mismo `CommandSpec` que un terminal; la carpeta, el entorno entero, la entrada y las dos salidas. **Lo que no se dice es nada**: ni la entrada ni las salidas de la app, que con un `Command` se heredan si se olvida ponerlas. Como en un terminal, el programa va con su ruta completa y no se busca en ningún sitio, y un `.cmd` pide `CommandSpec::Line`. Los errores del sistema llegan con su número, que `tg-git` mira.
4. **De los handles de la app solo hereda esos tres.** Antes, todos los que se pudieran heredar. Con eso, un git lanzado mientras se abre un terminal ya no se queda con copias de sus tuberías («Decisiones (2026-12-24), paquete P14», punto 8).
5. **La carpeta pierde también el prefijo `\\?\UNC\`**, que `Path::canonicalize` le pone a una de la red. La biblioteca estándar lo quitaba, y `tg-pty` solo el de un disco. Vale también para los terminales.
6. **Si la app vive ya en un job que no es suyo, da igual**: Windows mete uno dentro del otro. *[Medido con seis: uno sin reglas, uno que mata al cerrarse, los dos que dejan soltarse, uno que prohíbe leer el portapapeles y uno con un tope de procesos. Lanza en todos, igual que lo de antes; si el tope no deja ni uno más, falla igual.]* De hecho los tests no corren nunca fuera de uno: cargo pone el suyo, cargo-nextest otro, y el shell del agente que escribió esto, otro.
7. **El test que lo provoca**, `crates/core/tg-pty/tests/conpty/killed.rs`, no depende de la suerte. Quien lanza es otro proceso y el test es su depurador: con dos puntos de parada de la CPU, lo para cuando va a meter en un job el programa que acaba de crear, o a ponerlo en marcha, y lo mata ahí. Son tres casos, un programa sin terminal, un agente y un shell, y comprueba también que no queda el anfitrión del terminal. *[Medido: con el código de antes, el primero y el tercero se quedaban parados las tres veces que se probó, y el segundo ninguna; cada caso son unos 50 ms.]*
8. **Que nada más cambia para el programa.** `crates/core/tg-pty/tests/program.rs` lanza lo mismo con `Program` y con la biblioteca estándar, y compara lo que recibe: trece argumentos raros, el entorno entero, con una variable repetida y otra que empieza por `=`, una carpeta con espacios, tildes y `&`, la ruta con la que se ve a sí mismo, las dos rutas con el prefijo `\\?\` y sin él, y una línea ya montada como la de `cmd`. Para que sea igual cambian tres cosas, que valen también para los terminales:

   - **De una variable repetida con otras mayúsculas queda el primer nombre**, con el último valor. Quedaba el último, y con la app abierta con `Path` git habría visto `PATH`. Quedarse con el primero es lo que hacen también `cmd` y PowerShell *[medido]*.
   - **La ruta del programa pierde el prefijo `\\?\`**, como la de la carpeta. Con él, el `git.exe` de `mingw64` dice que sus programas están en `//?/C:/…` *[medido]*. Con una ruta de 260 caracteres o más se le deja, porque así se lanza, con `Program` y con la biblioteca estándar; sin él falla con las dos *[medido]*.
   - **En Linux y macOS vale un nombre que empieza por `=`**. Sin eso, con uno en el entorno de la app no se podría lanzar nada *[deducido; los tests de lo que se admite se han pasado en Windows]*.

   La línea de los argumentos sí cambia, porque aquí llevan comillas también los que tienen dentro una comilla o un salto de línea.
9. **Cambios a propósito** en una copia: nueve, y los notan todos. Sin job, heredándolo todo, sin `CREATE_NO_WINDOW`, un shell cuyo job no mata mientras nace, uno que no deja nunca de matar (de dos formas), un error sin su número, la carpeta de la red tal cual y una lista de handles que no vale. Y otros siete con lo del punto 8, que también se notan: el prefijo sin quitar, quitado con 260 caracteres o dejado con 259, el último nombre, el primer valor, ningún `=` en un nombre y uno en cualquier sitio.

Límites:

- **Mientras se crea uno, lo que lance otro hilo con la biblioteca estándar se queda con copias de su entrada y sus salidas**: son heredables un momento, y el cerrojo de la biblioteca estándar, que lo evitaba, no cuenta para este código. Hoy la app no lanza nada así *[mirado en el código]*, y las salidas de git, de la orden y de `--version` son archivos, que no hacen esperar a nadie.
- **Lo que un programa cree parado por su cuenta**, como hace Git Bash, sigue pudiendo quedarse así en un terminal de usuario si a él lo matan entre medias («Decisiones (2026-12-24)», los límites de la batería). En una sesión de agente y con `Program`, no: está en el job.
- **Con un alias de la tienda de Windows** elegido por el usuario no se ha probado.
- **En Linux y macOS** solo cambian de dónde salen los argumentos y lo del `=` (punto 8). Pasa clippy para los dos con la receta de «paquete P15», sin bajar nada, en los seis crates que cambian; no se ha ejecutado allí: falta el CI.
