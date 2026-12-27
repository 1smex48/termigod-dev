# 0014 — `tg-app`: el programa

- **Fecha:** 2026-12-25
- **Estado:** decidida el 2026-12-25 por un agente, por delegación del usuario; ver «Decisiones (2026-12-25)» y, lo que cambió con la revisión, «Decisiones (2026-12-26)». Es el paquete P24 de `docs/plan-hito-1.md` (líneas 317 a 322). Lo que tiene que ver o contestar el usuario está en el punto 9.
- **Código citado:** `crates/bins/tg-app`, el que llega con esta nota, por archivo. GPUI es `gpui-pre` 0.3.15, leído en la caché de cargo. Los números de línea de los documentos son del commit `305224b`.
- **Medido con:** Windows 11 x64 (10.0.26100), pantalla de 2560×1600 a 240 Hz con escala 1,25, Rust 1.100.1, el 2026-12-25. En Linux y macOS falta su CI.

## Contexto

El plan pide un binario que solo una las piezas: el núcleo (`tg-core`), el tema (`tg-ui`) y el dock (`tg-shell`). Pide también la opción `--perf-log`, la pila de 8 MB, el par de ConPTY junto al ejecutable y ningún `.expect()` al cerrar.

## Resumen

- El programa se llama `termigod`. Abre una ventana con el tema de los ajustes y la superficie que se veía, y al cerrarla espera a que el núcleo acabe.
- Los terminales son de verdad: abre el shell de los ajustes, con pestañas y divisiones. Los agentes y el editor salen todavía como zonas vacías. Los paneles se enchufan en `Panels::new()`, en `src/app.rs`.
- Todo lo que falla se dice en una ventana, porque en Windows no hay consola.
- `--perf-log` apunta cada render. En reposo no hay ninguno.

## Decisiones (2026-12-25)

Lo de esta nota lo decidió un agente por delegación del usuario; si el usuario no está de acuerdo, se cambia.

### 1. El arranque

- **El orden** (`src/app.rs`): los argumentos, los archivos, el registro de fallos, el de `--perf-log`, GPUI, el tema, el núcleo y la ventana. Lo que no necesita GPUI va antes, porque si GPUI no encuentra con qué pintar acaba el programa con un pánico, y así al menos queda apuntado.
- **La ventana espera a dos respuestas del núcleo** (`src/session.rs`): los ajustes, que son siempre lo primero que manda, y la superficie que se veía. Así nace con su tema y su disposición, y no cambia a la vista. Son milisegundos. Si en un segundo no ha contestado, porque el disco no responde, se abre con «Terminal primero».
- **La primera vez va «Terminal primero»**, porque hasta el hito 2 no hay dónde elegir. Si lo guardado no se entiende, se vuelve a ella, se guarda encima y se dice en un aviso del dock, que se queda hasta que se cierra, también si el núcleo tarda en contestar (punto 12). Lo de antes queda en `surface.json.bak`.

### 2. El cierre

- **Cerrar la última ventana no acaba el programa.** Desaparece al momento, se manda `Command::Quit` y se espera a `Event::Stopped`, que llega cuando no queda ningún programa y está todo guardado. Por eso GPUI va con `QuitMode::Explicit`.
- **Si el núcleo no acaba en 40 segundos, se acaba sin él.** Es más de lo que tarda en rendirse él, que son 35 (punto 13; eran 35 y 30 hasta el 2026-12-27, sin las sesiones de agentes: última sección).
- **Si se cierra la sesión de Windows**, GPUI no cierra antes la ventana y da 200 ms para despedirse. En ese caso se manda `Quit` y se espera lo que haya; el sistema acaba con lo demás.
- **Si el núcleo se para solo, con la ventana abierta**, se dice en un mensaje y el programa acaba con 1. Sin esto quedaría una ventana muerta.

### 3. Los mensajes

- **Una ventana pequeña** (`show_message`, en `tg-ui`: punto 15), con el texto y un botón «Cerrar»; también valen Intro y Esc. Sale cuando no se puede arrancar y cuando el núcleo se para. No se usa el diálogo del sistema porque GPUI solo lo ofrece encima de una ventana ya abierta, y llamarlo directamente pide código inseguro, que este crate no puede llevar.
- **Lo mismo va a la salida de errores**, por si hay quien la lea.
- **`--version` y `--help`**: en Windows la versión de `release` no tiene consola, para que no salga una ventana negra detrás al abrir la app con doble clic. A cambio, lo que escribe solo se ve si va a un archivo o a otro programa (`termigod --version | more`). Cuando no hay quien lo lea, sale en una ventana (`src/console.rs`). Escribir en la consola de quien lo lanzó pide también código inseguro.
- **Los códigos de salida**: 0 si todo va bien, 1 si no se ha podido arrancar o el núcleo se ha parado, y 2 si un argumento no vale.

### 4. `--settings` y `--data`

El plan no las pide. Sirven para abrir la app sin tocar lo del usuario: `--settings ARCHIVO` cambia el archivo de configuración y `--data CARPETA`, dónde van las disposiciones, las grabaciones y el registro de fallos. Las medidas y las pruebas con la app de verdad las usan siempre. Una grabación con carpeta propia en los ajustes sigue yendo a ella.

### 5. `--perf-log`

- **Qué lleva** está en la cabecera de `src/perf.rs`: la versión, los pasos del arranque y del cierre, la ventana, cada render, la hora de cada tecla y el total. Nunca texto, títulos, rutas ni qué tecla era.
- **Un `render` es un fotograma de la ventana entera.** GPUI la pinta cuando cambia cualquiera de sus vistas, así que sin líneas `render` no se ha pintado nada, tampoco un terminal.
- **No es todo lo que pide `docs/plan.md:389`**, que son las marcas de la entrada, de la escritura al pseudoterminal, de la lectura y del fotograma presentado. Están la entrada y el fotograma hecho. GPUI no dice cuándo se presenta uno: su medidor pide `hdrhistogram`, que no está entre las dependencias. Las dos del pseudoterminal están dentro de `tg-term` y, si P28 las necesita, son un cambio allí. Los guiones de `spikes/s1-gpui-kit/tools/` leen el formato del prototipo S1, que es otro: se adaptan en P28. **Hasta entonces, `reposo.ps1` no vale con esta app**: busca líneas `tick`, que aquí no hay, y diría «0 renders» sin haber contado nada *[leído, no ejecutado]*. Los del punto 19 sí leen este registro, y fallan si no encuentran ninguna línea `app` o `render`.

### 6. El registro de fallos

Cada pánico, en cualquier hilo, añade una línea a `crash.log`, en la carpeta de los datos: cuándo, la versión, el sistema, el hilo y el sitio del código (`src/crash.rs`). No lleva el texto del pánico, que puede incluir trozos de lo que se estaba tratando, como una línea del terminal, ni la carpeta de quien compiló. Un fallo dentro de una biblioteca nativa no pasa por aquí.

### 7. El ejecutable y lo que va con él

- **La pila** de 8 MB la pone `build.rs`, solo para este binario y solo en Windows con MSVC (0002:323).
- **El par de ConPTY** lo copia `build.rs` de `target/native/` a `conpty/`, en la carpeta del ejecutable. El programa lo busca ahí por su ruta completa y nunca en la carpeta actual ni en el `PATH`. `ghostty-vt.dll` la copia el de `tg-vt-ghostty`, junto al ejecutable, y Windows no la busca en ningún sitio que no sea ese o la carpeta del sistema (punto 14). Si faltan, la compilación falla y dice que hay que lanzar `cargo xtask fetch-native`.
- **Las fuentes no iban**, y se usaban las del sistema. Van desde el 2026-12-27, en `fonts/` (punto 31).
- **`[profile.release]` no se toca**, porque cambiaría la base de `cargo xtask bench --quick`. El ejecutable mide 23 MB.
- **Tampoco el perfil de desarrollo.** La nota 0011 dejaba para aquí si compilar GPUI con `opt-level = 3`. Sin él, y con un terminal que recibe 20.000 líneas, cada fotograma cuesta 3,3 ms de mediana y 4,0 de percentil 99; con la compilación final, 0,4 y 1,0 *[medido, una pasada de cada una]*. Vale para trabajar.
- **CI compila la versión final** en los cuatro runners, después de `bench --quick`. Lo que cuesta está en el punto 16.

### 8. Lo que se probó

- **28 tests**, y 38 desde el 2026-12-26 (punto 17): los argumentos, las rutas, los dos registros, el arranque y el cierre con un núcleo de mentira y el reloj de los tests de GPUI, y cuatro que lanzan el programa de verdad con `--version`, `--help` y un argumento que no vale, y miran que las bibliotecas estén en su sitio.
- **La app de verdad, en una ventana**, con las dos compilaciones, sin teclado ni ratón, y antes de tener terminales. Con ellos, en el punto 11:

| | Desarrollo, 6 s quieta | Final, 6 s quieta | Final, 60 s quieta |
|---|---|---|---|
| De `main` a la ventana abierta | 508 ms | 215 ms | 231 ms |
| Renders al abrir | 4 | 4 | 3 |
| Renders después, en reposo | 0 | 0 | 0 |
| Último render, desde `main` | 578 ms | 249 ms | 246 ms |
| Memoria privada | 62 MB | 62 MB | 57 MB |
| De pedir el cierre a que acaba el proceso | 52 ms | 44 ms | 53 ms |

  Una pasada de cada una, con otras compilaciones en marcha, así que los tiempos son orientativos. Procesos hijos que quedan: ninguno.

- **Los mensajes**: la ayuda sin nadie que la lea sale en una ventana y acaba con 0; un `--perf-log` que no se puede crear sale en otra y acaba con 1.

### 9. Lo que tiene que ver o contestar el usuario

Ninguna de estas cosas está en `docs/identidad-visual.md`. Son propuestas:

1. **El icono**: no hay ninguno decidido, y sale el genérico de Windows.
2. **El tamaño de la ventana**: 1280×800 en el centro, y 640×480 como mínimo. No se recuerda el último.
3. **La barra de título** es la del sistema, con su color: en Windows oscuro sigue oscura aunque el tema elegido sea el claro.
4. **La ventana de los mensajes**: texto de ancho fijo y un botón, sin icono.
5. **El nombre del ejecutable**, `termigod`.

### 10. Lo que no se ha probado

- **Con un teclado y un ratón de verdad**: en el punto 11 los dos son inyectados. Falta un minuto de la persona que lo usa.
- **El cierre de la sesión de Windows** y un pánico de verdad en el núcleo con la ventana abierta: solo con el núcleo de mentira.
- **Sin tarjeta gráfica ni DirectX**: por lo que dice su código, GPUI acaba antes de poder enseñar nada, y solo quedaría `crash.log`.
- **Linux y macOS**, en una ventana. CI los compila y pasa los tests, que no abren ninguna.
- **Las licencias de terceros** que hay que repartir con el programa son de P26.

### 11. Con terminales de verdad, en una ventana

Todo con la compilación final, salvo donde se dice, con `--settings` y `--data` propios, `pwsh` 7.6 sin perfil, y teclado y ratón inyectados por un guion, que comprueba que la ventana que los recibe es la de la app. Pantalla con escala 1,25; con 1 y 1,5 no se ha probado. El portapapeles es el de la máquina: se guardó y se devolvió el texto, el HTML y el RTF, sin enseñarlos.

| Qué | Resultado |
|---|---|
| De `main` a la ventana abierta, en diez arranques | de 183 a 232 ms |
| Memoria privada, con un terminal | 61 MB; 69 tras 20.000 líneas |
| Renders en reposo, sin el foco | 0 en ocho ventanas de 10 s, tras 20 s quieta (punto 19) |
| Renders en reposo, con el foco | dos por segundo durante 5 s, los del cursor, y después 0 en otras ocho ventanas iguales |
| Cerrar con un `ping -t` en uno de dos terminales | 57 ms, y no queda ningún proceso hijo |
| Escribir con AltGr y con acentos | Bien |
| `vim` con el ratón, `less` con la rueda, el aviso de foco | Bien |
| Copiar y pegar, también varias líneas y emojis; Ctrl+C con y sin selección | Bien |
| Mover la pestaña de un terminal, o el borde, con el programa escribiendo | Bien |
| Cambiar el tema, la letra y los atajos con la app abierta | Bien |
| Abrir con los ajustes mal, un shell que no existe y la superficie guardada rota, todo a la vez | Se dicen las tres cosas; al corregir los ajustes, Intro abre el shell |

**Lo que se encontró así, y no los tests**, está corregido en su crate, con uno que lo reproduce:

- Cerrar un terminal recién dividido repartía mal el hueco, y el foco no volvía a su vecino (nota 0013, puntos 28 a 31).
- El borde entre dos paneles tapaba la barra de desplazamiento (nota 0012, punto 34).
- El cursor no parpadeaba nunca (nota 0004, «El cursor de serie parpadea»).

**La de desarrollo lleva una consola**, y cerrar esa consola mata la app sin que se despida, como a cualquier programa de consola. La final no la tiene.

## Decisiones (2026-12-26), lo que encontró la revisión

Una revisión del paquete encontró doce cosas, ninguna grave. Las corrigió un agente, por la misma delegación. Si el usuario no está de acuerdo, se cambia.

### 12. Un error que llega tarde también se dice

- **Lo que pasaba.** Si el núcleo tardaba más de un segundo en decir que `surface.json` no se entiende, la ventana ya estaba abierta: el archivo se apartaba y el error se perdía, y como se había guardado encima, tampoco salía la próxima vez *[medido con un test]*. Puede pasar: leer los ajustes y cargar el par van antes, y si otra app tiene el turno de esa carpeta, el núcleo la espera un segundo.
- **Ahora abrir y avisar van por separado** (`src/session.rs`). Primero se abre la ventana, si no lo está, después se enseña el error en ella y por último se guarda la superficie que se ve, que puede no ser ya la primera.
- **Si se está cerrando no se guarda nada.** No queda dónde decirlo, así que el archivo se deja como está y se dirá la próxima vez.
- **Si el núcleo se para antes de que haya ventana, ya no se abre.** Antes salía un segundo después, muerta, encima del mensaje de error *[medido con un test]*.

### 13. Cuánto se espera al núcleo

Los 15 segundos salían de una cuenta en la que faltaban los terminales. Lo que puede tardar en rendirse el núcleo, leído en su código:

| Qué | Dónde | Segundos |
|---|---|---|
| Que se guarden las disposiciones | `tg-core`, `engine.rs` | 5 |
| Que acabe quien esté leyendo el disco | `tg-core`, `engine.rs` | 5 |
| Que los programas se cierren solos, antes de matarlos | `tg-term`, `actor.rs` | 10 |
| Que mueran, antes de darlos por imposibles | `tg-term`, `actor.rs` | 10 |

Son 30, y todos los terminales a la vez. Con 15, si a un disco lento se le juntaba un programa que no se quiere cerrar, la app podía acabar antes de matarlo y dejarlo vivo. **Ahora son 35.** La ventana ya no está, así que esperar no molesta: lo que se ve es `termigod` en el administrador de tareas. Lo normal siguen siendo milisegundos.

**No se ha probado** con un programa que no hace caso: la revisión lanzó cuatro desde Git Bash y todos acabaron en 0,11 s o menos.

### 14. Dónde busca Windows `ghostty-vt.dll`

El par de ConPTY se carga por su ruta completa, pero `ghostty-vt.dll` va enlazada, y la busca Windows antes de que empiece el programa: primero junto al ejecutable y, si no está, también en la carpeta actual y en el `PATH`. Con una instalación incompleta se ejecutaría la de otro *[medido en la revisión]*. `build.rs` le pide ahora al enlazador `/DEPENDENTLOADFLAG:0xA00`, que deja solo la carpeta del ejecutable y la del sistema. Medido con una copia del programa y `--version`:

| `ghostty-vt.dll` | Antes | Ahora |
|---|---|---|
| Junto al ejecutable | Arranca | Arranca |
| Solo en la carpeta actual | Arranca con ella | No arranca |
| Solo en el `PATH` | Arranca con ella | No arranca |

- **`tg-app` es ahora una biblioteca y un ejecutable de tres líneas.** Cargo le pone las opciones del ejecutable también a los tests que lleva dentro, y esos no tienen la DLL al lado: no arrancaban *[medido]*. En la biblioteca no las llevan.
- **Si falta, lo dice Windows** con su propio diálogo, y no la ventana del punto 3: el programa no llega a empezar. Por eso el test no lo lanza sin ella, sino que lee la opción en el archivo.

### 15. La ventana de los mensajes, en `tg-ui`

Es una vista, y las vistas van en `crates/ui/`. Ahora es `tg_ui::show_message` (nota 0011, «Decisiones (2026-12-26), un mensaje en una ventana»), y aquí queda la llamada.

### 16. Lo que cuesta compilar la versión final

El comentario del CI decía que aprovechaba lo que acaba de compilar `bench --quick`. Casi nada: GPUI y GPUI Kit no están en `tg-bench`. Medido en la revisión, en esta máquina y con cuatro tareas de cargo, detrás de `tg-bench`: 392 crates, 2 min 52 s, y `target/release` pasa de 91 a 1794 MB.

**En el CI** *[medido el 2026-12-26, ejecuciones 51963347726 y 51970496838]*: la primera vez, 13 minutos en cada Windows, 12 en Linux y 2 en macOS; con la caché ya hecha, un minuto en Windows y 8 segundos en macOS. La caché de cada sistema crece de 0,9 a 1,3 GB, y en Linux de 1,1 a 1,6. GitHub da 10 GB por repositorio y borra las más viejas: ese día había once, 12 GB en total. Aquí ponía que al cambiar `Cargo.lock` se paga otra vez lo de la primera, y no es así: la acción de la caché recupera la anterior y se compila solo lo que cambia *[leído en su código, y visto en las ejecuciones 51815293209 y 51818510300]*. Lo caro es empezar sin ninguna.

### 17. Los tests

10 más en `tg-app`, y 3 en `tg-ui` con la ventana de los mensajes.

- **Uno arranca la app entera**, menos las ventanas de verdad: el núcleo, el par que deja `build.rs`, un terminal con `fake-agent` de shell y una superficie guardada que no se entiende. Cambia el tema en los ajustes y mira que llega al terminal; cierra la ventana, espera a que el núcleo se pare y comprueba que la carpeta se puede borrar, que en Windows es que no queda ningún programa en ella. Tarda 0,9 s. GPUI lo admite con `allow_parking`, que deja que a sus tests los despierte otro hilo.
- **Los demás**: los casos de los puntos 12 y 14, el registro de fallos, el mensaje de que no se puede seguir y lo que tarda cada render.
- **Cambiando a propósito 21 cosas del código**, una cada vez, los tests notan 18; antes notaban una de 14. Las tres que no: que GPUI acabe al cerrarse la última ventana, que solo se ve con su bucle de verdad; que el error no llegue a `Shell::tell`, porque desde aquí no se ve qué avisos hay (que se pinta lo prueba `tg-shell`); y que la versión final lleve consola, porque `check` solo prueba la de desarrollo. La última se ha mirado a mano: el ejecutable final va sin consola y con sus 8 MB de pila *[medido]*.

### 18. Límites que se quedan

- **En macOS, el código de salida será 0 siempre.** GPUI acaba allí con `NSApplication terminate:` (`gpui-pre-macos` 0.3.15, `src/platform.rs:581-598`), que no vuelve a `main` *[deducido: lo de GPUI está leído; lo del sistema no se ha probado]*. Los de los puntos 2 y 3 valen para Windows y Linux. Por lo mismo pueden faltar las últimas líneas de `--perf-log`. Se mira al probar la app en macOS.
- **La ventana de los mensajes ha cambiado de márgenes**, de 16 px a los 12 de un panel, y su ancho sale ahora de la letra. Vista otra vez en la pantalla, con la ayuda dentro: ninguna línea se parte, y se cierra con Esc y acaba con 2.

### 19. Las pruebas en ventana se pueden repetir

Las cifras del punto 11 salían de guiones que solo estaban en una carpeta temporal. Ahora están en [`0014-datos/`](0014-datos/LEEME.md), con lo que hace cada uno y lo que hay que saber antes de lanzarlo: abren la app con ajustes y carpetas propios, le inyectan teclado y ratón, y comprueban ellos mismos casi todo, sobre lo que los programas escriben en archivos y no sobre capturas. No van en `check` ni en el CI, porque piden una pantalla y que nadie toque el ordenador.

Pasados los cinco el 2026-12-26 con la compilación final, sin ningún fallo. El de reposo sigue la regla de `docs/identidad-visual.md:390`: 20 s quieta y ocho ventanas de 10 s, dos veces, con el foco en un terminal y sin él. Dieciséis ceros.

**Lo que no miden**: la CPU en reposo, de tecla a píxel, un teclado y un ratón físicos, y otras escalas. Las dos primeras son de P28.

## Decisiones (2026-12-26), el instalador

Es el paquete P26 de `docs/plan-hito-1.md` sin el cliente que actualiza, que espera a que el usuario conteste a una licencia. Lo decidió un agente, por la misma delegación. Si el usuario no está de acuerdo, se cambia; lo que tiene que contestar está en el punto 28.

Lo que se dice de Velopack está leído en su código, en la etiqueta `1.2.161`. Se ejecutó por primera vez el 2026-12-27, en el CI, que es el único sitio donde se hace y se prueba (punto 34). Lo medido en esta máquina está en el punto 26.

### 20. Quién es la app para Velopack

Todo está declarado una vez, en `xtask/src/installer.rs`:

| Qué | Valor | Dónde se ve |
|---|---|---|
| Identificador | `TermigodApp` | La carpeta: `%LOCALAPPDATA%\TermigodApp`, con el programa en `current\` |
| Nombre | `Termigod` | El menú Inicio y la lista de aplicaciones instaladas |
| Autores | `Termigod` | Esa misma lista |
| Accesos directos | Solo el del menú Inicio | De serie Velopack pone también uno en el escritorio |
| Windows | `win10.0.26100-x64` | Dentro del paquete (ver el punto 27) |

**El identificador no puede ser `Termigod`**, ni con otras mayúsculas: es la carpeta de las disposiciones, las grabaciones y `crash.log`, y Velopack borra la suya entera al instalar encima y al desinstalar. Un test lo compara con las carpetas de `tg-settings`, de donde salen las de `tg-core`. Tampoco lleva un punto, porque al apartar la carpeta le cambia lo que haya detrás.

### 21. Lo que el instalador le hace al programa

- **Los cuatro avisos** (`--veloapp-install`, `-updated`, `-obsolete` y `-uninstall`): el programa acaba con 0 al momento, sin ventana y sin escribir nada, lleve lo que lleve detrás (`src/args.rs`). Con otro código, el instalador le diría al usuario que algo ha ido mal. Solo valen como primer argumento, que es donde los pone Velopack. No salen en `--help`: no los escribe nadie a mano.
- **Las variables `VELOPACK_…`** no llegan a los programas del terminal (`src/files.rs`). Son para Termigod, y otra app hecha con Velopack y lanzada desde un terminal las creería suyas.

### 22. La versión

- **Se da al compilar**, en la variable `TERMIGOD_VERSION`; sin ella es la del paquete, 0.0.0. La enseñan `--version`, `--perf-log` y `crash.log`. Cargo vuelve a compilar si cambia, y si no es semver, o está vacía, falla la compilación (`src/version.rs`). No se cambia la del `Cargo.toml` en cada una porque está en git.
- **Las del workflow son `0.1.0-dev.N`**, con N el número de la ejecución: la siguiente que se va a publicar, sin llegar a ella. `vpk` no admite menos de 0.0.1. Para las nocturnas de P27 se propone `0.1.0-nightly.AAAAMMDD`: semver compara las palabras por orden alfabético, así que van `0.1.0-dev.9` < `0.1.0-dev.10` < `0.1.0-nightly.20270105` < `0.1.0`, y quien tenga una de prueba pasa a la nocturna. Al publicar la 0.1.0 hay que subir la del workflow: un test falla si no es mayor que la del `Cargo.toml`.

### 23. `cargo xtask dist`

Junta en `target/dist/app/` los archivos que se instalan, desde una compilación `--release` ya hecha: `termigod.exe`, `ghostty-vt.dll`, los dos de `conpty/`, `LICENSE` y `LICENCIAS-DE-TERCEROS.txt`, que hace él mismo cada vez. Desde el 2026-12-27, también los diez de `fonts/` (punto 32).

- **Comprueba** las tres bibliotecas con los hashes de `xtask/src/native.rs`, y que no falta ni sobra nada. `cargo xtask installer` lo comprueba otra vez.
- **Nada a medias**: quita `target/dist/` al empezar y, si algo falla, no queda ni lo nuevo ni lo de antes. Primero le cambia el nombre y después la borra, porque Windows no deja borrar un archivo que otro programa tiene abierto, y a medio borrar quedaría lo demás en su sitio. Tampoco deja cambiar el nombre: entonces falla sin tocar nada y sigue el paquete de antes, entero.
- **Las licencias salen de tres sitios** (`xtask/src/third_party.rs`): los paquetes de cargo, también las de sus subcarpetas, donde van las de lo que un paquete lleva de otros, como las tablas de Unicode de `regex-syntax`; la biblioteca estándar de Rust, que va dentro del programa y `cargo tree` no nombra, con el documento que trae el toolchain; y lo que no es de cargo. En Windows son 366 paquetes y cuatro cosas más, en 0,7 MB.
- **Se niega mientras falten licencias**: las de lo que llevan dentro libghostty-vt, `OpenConsole.exe` y también los programas de Velopack (`Update.exe` y el propio instalador), que hasta ahora no estaban en la lista. Con `--for-testing` lo hace igual y mete dentro `NO-REPARTIR.txt`, que lo dice.

### 24. `cargo xtask installer`

Baja `vpk` 1.2.161 de nuget.org (147 MB) con el `curl` de `fetch-native`, sin seguir redirecciones; comprueba el tamaño y el SHA-512; lo instala en `target/vpk/`, y no en el sistema, con un `nuget.config` que solo admite esa copia; y hace el instalador con él. La versión se la pregunta al programa, así que no puede ser otra, y con 0.0.0 se niega. Si no está el SDK de .NET, falla antes de bajar nada. Y las variables de entorno `VPK_…` no le llegan a `vpk`, que toma de ellas las opciones que no se le dan: con `VPK_EXCLUDE` faltarían archivos en el instalador sin que se viera.

Está en `xtask` y no en el workflow para que lo que se fija esté en un sitio con tests, y para que P27 lo use igual. **Ejecuta lo que baja**, como `build-ghostty`.

### 25. El workflow

`.github/workflows/installer.yml`, en `windows-2025`, solo a mano y solo con permiso de lectura. No publica nada.

- **No guarda el instalador en ningún sitio**, desde el 2026-12-27: el repositorio es público, y lo que se deja en una ejecución lo puede bajar cualquiera con cuenta en GitHub, que es repartirlo. Hasta entonces lo guardaba cinco días, y solo si el repositorio era privado.
- **Sin caché de compilación**: la suya le quitaría sitio a las del CI, que ya ocupan casi todo lo que da GitHub (nota 0001). La de `vpk` sí, 147 MB.
- **Lo que gasta** *[deducido]*: entre 18 y 25 minutos, casi todos de compilar la app sin caché. El prototipo S1 tardó 11 min 50 s en ese runner sin optimizar (nota 0002). En un repositorio público no gastan minutos.

### 26. Qué se prueba

- **En el runner**, `.github/scripts/probar-instalador.ps1` instala en silencio, instala encima y desinstala. Mira cada vez que está todo y es lo que se empaquetó, la versión, los avisos, el acceso directo y la entrada en las aplicaciones instaladas; que un archivo en `%LOCALAPPDATA%\Termigod` no cambia; y que al final no queda nada. Fuera de un runner se niega. No abre la app: ahí no se sabe si hay con qué pintar.
- **En esta máquina** *[medido]*: `dist` de verdad, con sus seis archivos, 28 MB; la app final con su versión puesta; y ese guion con carpetas de mentira y un instalador fingido, que pasa el caso bueno y nota doce malos. Así salió un fallo suyo: `Set-Content -NoNewline RUTA VALOR` los toma cambiados.
- **Los tests**: 9 más en `tg-app` y 36 en `xtask`. Del workflow y del guion solo miran el texto, porque aquí no se pueden ejecutar: que sigan las condiciones y las comprobaciones, línea a línea. Del `build.rs` de `tg-app`, lo mismo.
- **Cambiando a propósito 44 cosas** del código, del workflow, del guion y de `build.rs`, una cada vez y en una copia *[medido]*, en Windows notan 42, dos de ellas después de afinar un test. Las dos que no son que `dist` e `installer` dejen de mirar en qué sistema están, y eso lo tienen que notar los mismos tests en el CI de Linux y macOS *[deducido]*. **No se notan otras clases de cambio**: una comprobación del guion que siga escrita igual y mire otra cosa, porque cambie una función o una ruta de las que usa, y lo que solo se vería ejecutando el workflow o `vpk`.

### 27. Límites

- **El instalador no comprueba la build de Windows.** Lleva escrito que hace falta la 10.0.26100, pero Velopack 1.2.161 solo compara el 10.0: le pide a Windows que mire los números mayor y menor, y no la build (`is_os_version_or_greater_internal`, en `src/bins/src/windows/util.rs`). En un Windows 10 se instalaría, y ahí no se promete que funcione. De momento lo dicen el README y esta nota; que lo diga la app al arrancar es un cambio aparte.
- **Si la app no contesta bien a un aviso, en silencio no se nota**: el instalador acaba con 0. Por eso el guion lo busca en su registro.
- **Al desinstalar quedan** los datos del usuario, a propósito, y el registro de Velopack, en `%LOCALAPPDATA%\velopack\`.
- **No se ha probado en un Windows recién instalado.** `termigod.exe` importaba `VCRUNTIME140.dll` *[medido, leyendo el ejecutable]*, que es de Visual C++ y no viene con Windows: la ponen otros programas *[deducido]*. Ya no (punto 30), pero ni el runner ni esta máquina sirven para comprobarlo, porque los dos la tienen.
- **Una ruta relativa en `--data` o `--perf-log` puede acabar en la carpeta que Velopack borra.** El acceso directo pone como carpeta actual `%LOCALAPPDATA%\TermigodApp\current` *[leído en `shortcuts.rs`]*: quien añada `--data datos` al acceso directo perderá esos datos al instalar encima o al desinstalar. La carpeta de serie no tiene ese problema. Que la app no admita una carpeta de datos dentro de la suya es un cambio aparte.
- **Un aviso de licencia que solo esté dentro de un archivo de código**, o con otro nombre, no sale en la lista.
- **Sin firmar**: SmartScreen avisará al abrirlo.
- **La GPL pide dar también el código** a quien se le dé el programa. Con el repositorio público, que lo es desde el 2026-12-27, basta con decir dónde está. Lo que falta son las licencias.
- **`github.run_number` empieza de cero** si se borra el workflow o se le cambia el nombre.

### 28. Lo que queda

**Que conteste el usuario.** Son propuestas, y conviene saberlas antes de que lo instale alguien, porque el identificador ya no se puede cambiar sin que sea otra app:

1. El nombre de la carpeta, `TermigodApp`.
2. Los accesos directos: solo en el menú Inicio.
3. El icono: no hay, y saldrá el de Velopack en el instalador y el genérico en la app.
4. Los autores que se ven en Windows: `Termigod`, sin nombre de nadie.
5. La licencia que espera el cliente (`docs/plan-hito-1.md`, P26).

**Para el cliente**, cuando se admita: `velopack` con `=1.2.161`, la misma versión que `vpk`; sus llamadas del arranque en el sitio en el que hoy se contesta a los avisos; de dónde lee las versiones nuevas, que con un repositorio privado no se podía; y en qué canal, que hoy es el de serie, `win`.

**Los textos de licencia que faltan**, los del punto 23. Cuando estén en `xtask/src/third_party.rs`, se quita `--for-testing` del workflow.

**Probarlo en un Windows limpio** antes de dárselo a nadie (punto 27).

### 29. Lo que encontró la revisión

Diez cosas, cuatro medias y seis bajas. Una era de los restos de otra compilación en la carpeta de trabajo; las otras nueve eran ciertas, y se corrigieron el mismo día, por la misma delegación, y lo que dicen los puntos de arriba ya es lo corregido:

- **Faltaban dos licencias y nada lo decía**: la de la biblioteca estándar de Rust y la de las tablas de Unicode de `regex-syntax`, que está en una subcarpeta (punto 23). Sin esto, al añadir los avisos que se sabía que faltan, `dist` habría dado el paquete por bueno.
- **Protecciones que ningún test vigilaba** (punto 26): que `dist` se niegue si falta una licencia, que el instalador no se guarde donde lo pueda bajar cualquiera, las comprobaciones del guion y que cambiar la versión vuelva a compilar. Aquí ponía que los tests notaban los 41 cambios probados, y era verdad de esos 41 y no de los que probó la revisión: de 21, sobrevivían 17.
- **Con un archivo abierto, `dist` dejaba el paquete a medio borrar** (punto 23). Si fallaba la lista de licencias, dejaba además el de antes, entero y sin decirlo.
- **`installer` bajaba 147 MB antes de ver que no hay .NET**, y le pasaba a `vpk` las variables `VPK_…` (punto 24). Que lee sus opciones de ellas lo leyó la revisión, en `Program.cs` y `BaseCommand.cs`.
- **Una ruta relativa en `--data`** (punto 27): queda escrito, y no se cambia aquí.
- **Al corregirlo salió otra**, la de `VCRUNTIME140.dll` (punto 30).

**No se hizo** una opción aparte para que `installer` baje `vpk` fuera de un runner: sin .NET ya no baja nada, y con él vale lo que dice `AGENTS.md` de `fetch-native`, que en la máquina del usuario pide su permiso.

### 30. La biblioteca de Visual C++, dentro del programa

Rust enlaza en Windows con `VCRUNTIME140.dll`, que no viene con el sistema. Había tres salidas:

| Salida | En contra |
|---|---|
| Que el instalador la pida (`--framework` en `vpk pack`) | Baja otro instalador de Microsoft y pide permisos de administrador, y este no los pide |
| Poner la DLL junto al programa | Un archivo más que comprobar y que corregir a mano |
| **Enlazarla dentro** | Si Microsoft la corrige, hay que volver a compilar |

`build.rs` le pide al enlazador la versión estática de esa biblioteca, y deja fuera la de C (`ucrt`), que sí viene con Windows 10 y 11 y corrige Windows Update. Es lo mismo que hace Microsoft con `conpty.dll` y `OpenConsole.exe`: ninguno de los dos importa `VCRUNTIME140.dll` *[medido, leyendo los archivos]*, y tampoco `ghostty-vt.dll`. Solo cambia el ejecutable: los tests siguen con la de siempre. Un test lee lo que importa y falla si vuelve a pedir una de Visual C++; sin el cambio, falla.

## Decisiones (2026-12-27), las fuentes

Con el tercer cambio de P21 (nota 0011, «Decisiones (2026-12-27), las fuentes») IBM Plex Sans y Lilex van con el programa. Lo decidió un agente por delegación del usuario; si el usuario no está de acuerdo, se cambia.

### 31. Junto al ejecutable, y qué pasa si faltan

- **`build.rs` las copia a `fonts/`**, en la carpeta del ejecutable y en todos los sistemas, con su `OFL.txt`, como el par de ConPTY. Los nombres salen de `SHA256SUMS`, en `tg-ui`. Si falta una en el repositorio, la compilación falla.
- **El programa las busca ahí**, junto a su ejecutable, y nunca en la carpeta actual. También para la ventana de los mensajes.
- **Si falta alguna o está dañada, la app abre igual** con una del sistema, y añade a `crash.log` una línea por archivo: `font=lilex/Lilex-Bold.ttf problem=missing`, con la hora, la versión y el sistema delante, como las de los fallos. Lleva el nombre del archivo y no la ruta. Va ahí porque es el único registro que hay siempre y el que se le pide a quien cuenta un problema. Se repite en cada arranque mientras siga mal, y no sale ningún aviso en la ventana.
- **Los tests arrancan la app de las dos formas**: con un ejecutable sin letras al lado, y miran que se apunte cada archivo, y con las que deja `build.rs` junto al programa, y miran que salgan IBM Plex Sans y Lilex, también en la ventana de los mensajes. Lo que ningún test mira es que `run` y `show`, que abren ventanas de verdad, pasen la ruta de su propio ejecutable y no otra.

### 32. El paquete y las licencias

- **`cargo xtask dist` mete los diez archivos**, comprobados con `SHA256SUMS`: con uno distinto o de menos no hay paquete. Son 1,7 MB más. Lo que haya de más en `target/release/fonts/` no entra. `installer` lo comprueba otra vez, y el guion que prueba el instalador ya compara la carpeta entera.
- **`cargo xtask third-party` lleva las dos**, en los tres sistemas, con la licencia OFL-1.1 y el texto de su `OFL.txt`. Los dos textos salen enteros, porque no son iguales: cambian el dueño y una dirección. No cuentan entre lo que falta para poder repartir la app, que sigue siendo lo del punto 23.
- **La OFL pide tres cosas** y se cumplen: que la licencia vaya con cada copia, que no se vendan solas y que lo modificado no use un nombre reservado. No se modifica nada, y «Plex» y «Lilex» solo se usan para nombrar la letra.

### 33. Lo que se probó y lo que no

- `dist --for-testing` y `third-party`, de verdad, en Windows: 16 archivos y el aviso de que no se reparte, y 366 paquetes y seis cosas más *[medido]*.
- El instalador no se ha hecho ni se ha probado: eso es del workflow.
- La app se ha abierto en una ventana, en Windows y con la compilación final: encuentra sus letras y no apunta nada en `crash.log`. En Linux y en macOS solo se ha visto que `build.rs` copia los diez archivos, al pasar clippy para los dos desde Windows.
- **En macOS, si se abre por un enlace simbólico**, el sistema puede dar la carpeta del enlace, y las letras no se encontrarían: saldrían las del sistema *[deducido]*. Se decide cuando haya un paquete para macOS.

## Decisiones (2026-12-27), el instalador, ejecutado

### 34. La primera ejecución

El workflow del punto 25 salió bien a la primera, en `windows-2025` *[ejecución 52131372764, commit `1bef84f`]*: hizo el instalador, lo instaló, lo instaló otra vez encima y lo desinstaló, con todas las comprobaciones del punto 26. No se guardó nada.

| Qué | Cuánto |
|---|---|
| El instalador, sin firmar | 23.380.399 bytes |
| Instalar, e instalar encima | Cosa de un segundo cada vez |
| Lo que contesta la app a cada aviso de Velopack | De 16 a 25 ms |
| El trabajo entero | Unos 12 minutos y medio, 10 min 24 s de compilar la app |

**Sigue sin probarse** lo del punto 27: un Windows recién instalado, abrir la app desde el acceso directo y pasar de una versión a otra distinta, porque la segunda instalación es de la misma.

### 35. Lo que estaba propuesto en el punto 28

Lo decidió un agente por delegación del usuario; se puede cambiar hasta que alguien tenga la app, y el primero, solo hasta entonces. Se quedan la carpeta `TermigodApp`, el acceso directo solo en el menú Inicio y `Termigod` como autor, sin nombre de nadie. **El icono sigue sin hacer**: es de la identidad visual, y se propone aparte.

## Decisiones (2026-12-27), las sesiones de agentes

Lo que toca de esta app el paquete P41 del hito 2 (nota 0010, última sección). Lo decidió un agente por delegación del usuario. Las sesiones todavía no se ven: son de P44 a P48.

- **`--data CARPETA` lleva también las sesiones** (`sessions`) **y sus carpetas de trabajo** (`wt`). La raíz de los worktrees es siempre esa, digan lo que digan los ajustes, también con `--settings`: en la del usuario están las carpetas de sus sesiones, y esta app no sabría de quién son y ofrecería quitarlas.
- **Al cerrar se espera al núcleo 40 segundos**, y no 35. Ahora puede tardar 35: 10 en que salgan los agentes, 5 del disco y 20 de los terminales. Lo que puede tardar lo dice el núcleo (`tg_core::MAX_CLOSE`), y aquí se le suman cinco. Con todo en su sitio no se nota.
- **Si se cierra la sesión de Windows**, los agentes mueren con el proceso, porque van en un job que se cierra con él. Que no lo hagan antes, y se apunten como parados, lo mira P50.
