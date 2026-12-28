# 0014 — `tg-app`: el programa

- **Fecha:** 2026-12-25
- **Estado:** decidida el 2026-12-25 por un agente, por delegación del usuario; ver «Decisiones (2026-12-25)» y, lo que cambió con la revisión, «Decisiones (2026-12-26)». Es el paquete P24 de `docs/plan-hito-1.md` (líneas 317 a 322). Lo que tiene que ver o contestar el usuario está en el punto 9.
- **Código citado:** `crates/bins/tg-app`, el que llega con esta nota, por archivo. GPUI es `gpui-pre` 0.3.15, leído en la caché de cargo. Los números de línea de los documentos son del commit `305224b`.
- **Medido con:** Windows 11 x64 (10.0.26100), pantalla de 2560×1600 a 240 Hz con escala 1,25, Rust 1.100.1, el 2026-12-25. En Linux y macOS falta su CI.

## Contexto

El plan pide un binario que solo una las piezas: el núcleo (`tg-core`), el tema (`tg-ui`) y el dock (`tg-shell`). Pide también la opción `--perf-log`, la pila de 8 MB, el par de ConPTY junto al ejecutable y ningún `.expect()` al cerrar.

## Resumen

- El programa se llama `termigod`. Abre una ventana con el tema de los ajustes y la superficie que se veía, y al cerrarla espera a que el núcleo acabe.
- Los terminales son de verdad: abre el shell de los ajustes, con pestañas y divisiones. El editor sale todavía como una zona vacía; los agentes, desde el 2026-12-27, con su barra de sesiones (punto 36). Los paneles se enchufan en `Panels::new()`, en `src/window.rs`.
- Todo lo que falla se dice en una ventana, porque en Windows no hay consola.
- `--perf-log` apunta cada render. En reposo no hay ninguno.

## Decisiones (2026-12-25)

Lo de esta nota lo decidió un agente por delegación del usuario; si el usuario no está de acuerdo, se cambia.

### 1. El arranque

- **El orden** (`src/app.rs`): los argumentos, los archivos, el registro de fallos, el de `--perf-log`, GPUI, el tema, el núcleo y la ventana. Lo que no necesita GPUI va antes, porque si GPUI no encuentra con qué pintar acaba el programa con un pánico, y así al menos queda apuntado.
- **La ventana espera a dos respuestas del núcleo** (`src/session.rs`): los ajustes, que son siempre lo primero que manda, y la superficie que se veía. Así nace con su tema y su disposición, y no cambia a la vista. Son milisegundos. Si en un segundo no ha contestado, porque el disco no responde, se abre con «Terminal primero». Desde P47 son más respuestas, y pasado el segundo se abre vacía (punto 47).
- **La primera vez va «Terminal primero»**, porque hasta el hito 2 no hay dónde elegir. Desde P47 sale el selector de pantalla principal (punto 47). Si lo guardado no se entiende, se vuelve a ella, se guarda encima y se dice en un aviso del dock, que se queda hasta que se cierra, también si el núcleo tarda en contestar (punto 12). Lo de antes queda en `surface.json.bak`.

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

1. **El icono**: no hay ninguno decidido, y sale el genérico de Windows. Lo hay desde el 2026-12-27 (punto 41).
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
3. El icono: no hay, y saldrá el de Velopack en el instalador y el genérico en la app. Lo hay desde el 2026-12-27 (punto 41).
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

Lo decidió un agente por delegación del usuario; se puede cambiar hasta que alguien tenga la app, y el primero, solo hasta entonces. Se quedan la carpeta `TermigodApp`, el acceso directo solo en el menú Inicio y `Termigod` como autor, sin nombre de nadie. **El icono sigue sin hacer**: es de la identidad visual, y se propone aparte. Hecho ese mismo día (punto 41).

## Decisiones (2026-12-27), las sesiones de agentes

Lo que toca de esta app el paquete P41 del hito 2 (nota 0010, última sección). Lo decidió un agente por delegación del usuario. Las sesiones todavía no se ven: son de P44 a P48.

- **`--data CARPETA` lleva también las sesiones** (`sessions`) **y sus carpetas de trabajo** (`wt`). La raíz de los worktrees es siempre esa, digan lo que digan los ajustes, también con `--settings`: en la del usuario están las carpetas de sus sesiones, y esta app no sabría de quién son y ofrecería quitarlas.
- **Al cerrar se espera al núcleo 40 segundos**, y no 35. Ahora puede tardar 35: 10 en que salgan los agentes, 5 del disco y 20 de los terminales. Lo que puede tardar lo dice el núcleo (`tg_core::MAX_CLOSE`), y aquí se le suman cinco. Con todo en su sitio no se nota.
- **Si se cierra la sesión de Windows**, los agentes mueren con el proceso, porque van en un job que se cierra con él. Que no lo hagan antes, y se apunten como parados, lo mira P50.

## Decisiones (2026-12-27), paquete P48

La barra y los paneles de las sesiones, montados en la ventana; los avisos del sistema; y el icono (`docs/plan-hito-2.md`, P48). Lo decidió un agente por delegación del usuario; si el usuario no está de acuerdo, se cambia. Lo que tiene que mirar está en el punto 44.

- **Código citado**: el de `crates/bins/tg-app` y `xtask` que llega con esta sección. GPUI, el que compila cargo: `gpui-pre`, `gpui-pre-windows`, `gpui-pre-linux` y `gpui-pre-macos` 0.3.15. Velopack, su código en la etiqueta `1.2.161`.
- **Nadie lo ha visto en una pantalla**, no ha salido ningún aviso de verdad y el instalador no se ha ejecutado con esto.

### 36. Cómo está montada la ventana

Está en `src/window.rs`: la barra es de `tg-agents-view` y los paneles, de `tg-shell`, y lo que uno necesita del otro pasa por ahí.

- **Hay una barra por ventana**, dentro de un panel de tipo `Agents` que es solo un envoltorio: si se cierra ese panel y se vuelve a poner, el envoltorio es otro y la barra, la misma.
- **Ir a una sesión es una sola función** para la barra, los avisos y el cuadro de «sesión nueva». Si hay un diálogo de GPUI Kit abierto, lo cierra antes, porque al cerrarse le devolvería el foco a quien lo tenía.
- **El cuadro de «sesión nueva»**, que es de P46, se conecta en un solo sitio, la constante `NEW_SESSION`:

  ```rust
  pub(crate) const NEW_SESSION: Option<MakeNewSession> = Some(|core, go_to, window, cx| {
      let new = cx.new(|cx| NewSession::new(core, go_to, window, cx));
      Rc::new(move |window, cx| new.update(cx, |new, cx| new.open(window, cx)))
  });
  ```

  Mientras vale `None`, la paleta no ofrece la acción y su atajo no hace nada. **El «+» de la barra y el botón de su primera pantalla sí se ven, y no hacen nada**: esconderlos es de su crate, que se estaba cambiando a la vez.
- **Hay tres suscriptores del núcleo**, y no más por los avisos: usan el que la app ya tenía. Los otros dos son la ventana y la barra, que escuchan cada una por su cuenta. Cada uno cuesta un juego de fotogramas de cada terminal a la vista (nota 0010, punto 12), y el de la app no los mira. Quitárselos pide que `tg-core` ofrezca una suscripción sin pantallas; lo que cuestan es de P50.

### 37. Cuándo avisa el sistema

Está en `src/alerts.rs`. Con cada foto se mira, de cada sesión, si necesita respuesta o está lista para revisar, y desde cuándo.

| Qué | Cómo |
|---|---|
| Sale | Si eso es nuevo, la ventana no está delante y lo piden los ajustes (`sessions.notifications`). Con otra hora es otra vez, aunque sea lo mismo |
| Se sustituye | Uno por sesión: el nuevo ocupa el sitio del suyo |
| Se retira | Cuando la sesión ya no está en eso; cuando el usuario va a ella, que es su panel con el foco y la ventana delante; al cerrar la ventana; al acabar la app sin cerrarla antes, como cuando se apaga el equipo; y si se cae quien lleva las sesiones, porque lo que decía puede no ser ya verdad |
| Al pulsarlo | La ventana pasa delante y se va a la sesión. Si ya no está, solo pasa delante |

- **Lo que empezó con la ventana delante no avisa después**, al irse a otra app: ya se vio.
- **Que el programa del agente acabe no avisa.** El ajuste dice «necesita respuesta» y «lista para revisar», y no más. Uno que termina y sale en el acto puede no avisar tampoco de que ha terminado, porque la foto lleva solo lo último *[visto en un test]*.
- **Un cambio en el ajuste vale desde el aviso siguiente**: no quita los que haya.

### 38. Lo que dice, y lo que no

El título es el nombre de la sesión, y debajo va el agente y qué pasa: «Claude Code · necesita respuesta. Espera permiso para hacer algo». Lo que espera es uno de tres casos fijos, con nuestras palabras.

- **No lleva nada de lo que escribe un agente**: ni su título, ni los avisos que manda por su terminal, ni el mensaje de su estado. Un aviso sale encima de cualquier cosa, también con la pantalla compartida. Un test da a un agente un mensaje suyo y mira que no esté.
- **El nombre, limpio** (`tg_ui::names`) y en el título: en Linux el texto de debajo admite formato, y el título no. La limpieza quita también lo que no es un carácter: con U+FFFE o U+FFFF dentro, Windows no admite el texto *[medido, con su `XmlDocument`]* y GPUI solo lo apunta en su registro, así que el aviso no saldría y nadie lo sabría.

### 39. Quién es la app para el sistema

**`velopack.TermigodApp`**, el mismo que pone Velopack en el acceso directo. Está leído en su código: `vpk` lo hace con `velopack.` y el identificador del paquete (`GetAppUserModelId`, en `src/lib-csharp/Util/CoreUtil.cs`) y lo escribe en el paquete, y el instalador lo copia al acceso directo (`src/bins/src/windows/shortcuts.rs`). Con otro saldrían dos iconos en la barra de tareas, y los avisos no serían de la app. Un test de `xtask` lo compara con `PACK_ID`, y `.github/scripts/probar-instalador.ps1` lo mira en el acceso directo de verdad.

**Una compilación que no se puede instalar es otra**: `TermigodApp.Development`, «Termigod (desarrollo)». Lo dice la versión y no si está optimizada: la 0.0.0 es la de quien compila sin decir ninguna, y con ella `cargo xtask installer` se niega. Así tampoco la final hecha a mano se mezcla con la instalada.

**Qué pide Windows para que avise una app sin instalar** *[leído, en `gpui-pre-windows`, `src/system_notifications.rs`]*: que su identificador esté apuntado, en un acceso directo del menú Inicio o en el registro del usuario, en `Software\Classes\AppUserModelId\`. GPUI hace lo segundo él solo la primera vez que enseña uno, con el nombre de la app. No hace falta instalar nada ni permisos. Dos cosas que se siguen de ahí: ese apunte no lleva icono, así que el aviso de una compilación de desarrollo saldrá sin el nuestro *[deducido]*; y pulsar uno solo le llega a la app mientras sigue abierta.

### 40. En cada sistema

| | Windows | Linux | macOS |
|---|---|---|---|
| Sale | Sí | Sí, por D-Bus, si el escritorio los enseña | Solo desde un paquete `.app`, que todavía no hay |
| El nuevo sustituye al anterior | Sí | **No**: se quedan los dos | Sí |
| Se retira | Sí | **No**: caduca solo | Sí |
| Al pulsarlo | Va a la sesión | Igual | Igual |

*[Todo leído en GPUI; no se ha ejecutado en ninguno.]* En Linux, pulsar uno viejo lleva igual a su sesión, si sigue ahí.

### 41. El icono

Sobre una rejilla de 64: un cuadrado de 60 con esquinas de 13, en `#43141B`, y encima una T en `#EFE7D8` de dos piezas separadas, el travesaño, de (13,15) y 38 por 10, y la pata, de (26,29) y 12 por 20, que es un cursor de terminal; las dos con esquinas de 1,5.

- **Lo dibuja `cargo xtask icon`** (`xtask/src/icon.rs`), con cuentas de enteros para que salga lo mismo en todos los sistemas, y lo guarda en `crates/bins/tg-app/assets/termigod.ico`. Un test falla si el guardado no es ese.
- **Diez tamaños**: 16, 20, 24, 30, 32, 36, 40, 48 y 64, que son los de 16, 24 y 32 con la pantalla al 100, 125, 150 y 200 %, y el de 256, del que Windows saca los demás. Hasta 48 lleva cada uno sus medidas en píxeles enteros, a mano, y la T centrada: solo se suavizan las esquinas. Un test mira que no haya otro color y que ninguna medida se aparte más de un píxel de la rejilla.
- **Va sin comprimir**, 315 KB, casi todos del de 256. En PNG ocuparía unos pocos, pero pide un compresor, y no compensa una dependencia ni escribir uno en un programa de 34 MB.
- **En el ejecutable** lo mete `build.rs`, que hace con él un `.res` (`src/icon.rs`) y se lo da al enlazador. Su número es el 1, el que pide GPUI para la ventana (`load_icon`, en `src/platform.rs`). Un test lo lee del ejecutable, y Windows lo saca bien en cinco tamaños *[medido, con `ExtractIcon`]*.
- **En el instalador**, con `--icon` de `vpk`, que se lo pone a `Setup.exe` y a `Update.exe`. El acceso directo usa el del ejecutable, y los avisos de la app instalada, el del acceso directo *[leído lo primero; lo segundo, deducido]*.

**Lo que falta en los otros dos, que es de quien haga su paquete.** En Linux, un `termigod.desktop`, que se tiene que llamar así porque es el `app_id` de la ventana, y el icono en PNG o SVG en la carpeta del tema; en X11 se le puede dar además a la ventana (`WindowOptions::icon`), con un tipo de `image`, que aquí no se pide. En macOS, un `.icns` y el identificador dentro del `.app`. El dibujo sirve para cualquier tamaño: se añade uno a `LAYOUTS`.

### 42. Lo que se probó y lo que no

- **18 tests más en `tg-app`** y 7 en `xtask`. Los de los avisos usan la plataforma de mentira de GPUI, que apunta los que salen y los que se retiran y simula que se pulsan.
- **De extremo a extremo**, con el núcleo, los terminales y `fake-agent` de verdad, y sin ventana: se abre la app con dos sesiones que se quedaron en marcha, que se reanudan y piden permiso; salen sus dos avisos; al pulsar uno se va a su sesión y se retira; desde la barra se va a la otra; y lo que se teclea le llega a su agente, que acaba y avisa otra vez. Tarda unos 2 s *[medido]*.
- **La ventana** se prueba montada entera: dónde está la barra, que el foco de su panel es el suyo, y que «sesión nueva» se abre desde la barra, con el ratón y con el teclado, y con su atajo, con un cuadro de mentira.
- **57 cambios a propósito**, en una copia y de uno en uno, contando los de `tg-shell` (nota 0013): 53 se notaron a la primera. De los otros cuatro, uno enseñó que sobraban tres líneas, que se han quitado; otro llevó a un test; y dos no los nota ninguno: que la pregunta admita tres líneas y no dos, y que `build.rs` se vuelva a ejecutar si solo cambia el icono. Al revisarlo se vio otro, que ningún test miraba si la ventana ya estaba delante al empezar, y ahora lo mira uno.
- **`cargo xtask dist --for-testing`**, con la compilación final, de verdad: los 17 archivos de antes *[medido]*. El icono no es uno más: va dentro del ejecutable.
- **Clippy pasa para Linux y macOS** (`x86_64-unknown-linux-gnu` y `aarch64-apple-darwin`) con la receta de la nota 0003 (paquete P15) y lo que añade la 0011, sin bajar nada, en `tg-ui`, `tg-shell`, `tg-app` y `xtask`. Allí no se ha ejecutado nada: falta el CI.
- **`cargo xtask check` pasa entero** en Windows, con cargo-nextest: 3084 tests *[medido]*.

**Sin probar**: ningún aviso de verdad, en ningún sistema; el icono en la barra de tareas, en la ventana y en un aviso; que Windows deje pasar la ventana delante al pulsar uno; y el instalador con el icono, que lo dirá su workflow, donde se mira también el identificador del acceso directo. Lo de la ventana es de P50.

### 43. Límites

- **Si la app muere de golpe, sus avisos se quedan** en el centro de avisos de Windows, y al volver no los puede quitar. Pulsar uno no lleva a su sesión *[deducido]*. Al apagar el equipo o cerrar la sesión de Windows sí los retira, antes de esperar al núcleo *[en un test, con la plataforma de mentira; en Windows no se ha visto]*. En macOS los retira otro hilo, y ahí nadie lo espera *[leído]*: es de quien haga su paquete.
- **Al desinstalar queda el apunte del registro** del punto 39, con el nombre de la app y nada más. Quitarlo pide tocar el registro al recibir el aviso de Velopack.
- **Un agente que cambie de estado sin parar** hace salir un aviso cada vez. En Windows se sustituyen; en Linux se amontonan.
- **Lo que se teclee nada más pulsar un aviso, antes de que llegue la pantalla de la sesión, se pierde**: son milisegundos *[visto en un test]*. Pasa igual al ir a ella desde la barra.
- **El nombre de la sesión se lee en el aviso** aunque la pantalla esté bloqueada, si Windows está puesto para enseñarlos ahí.

### 44. Lo que tiene que mirar el usuario

Ninguna de estas cosas está en `docs/identidad-visual.md`, salvo el icono, que se ha añadido como propuesta:

| Lo que hay | La alternativa |
|---|---|
| El icono | Otro |
| El aviso dice qué espera la sesión: permiso, una respuesta o que te identifiques | Solo que necesita respuesta |
| Van sin sonido, que es como los hace GPUI | Con el del sistema, y hay que pedirlo a GPUI |
| Que el programa del agente acabe solo no avisa | Avisar también, con otro valor en el ajuste |
| El nombre de la sesión, en el aviso | Solo el del agente |

**Iteraciones**: 1 de la ventana y 2 del icono; la segunda, por sus medidas a 36 píxeles.

## Decisiones (2026-12-27), el cuadro de «nueva sesión», en la ventana

Lo decidió un agente por delegación del usuario. Es lo que el punto 36 dejó por conectar.

### 45. Cómo está conectado

- **Lo que ocupa la ventana es `Front`**, en `src/window.rs`: los paneles y, encima, el cuadro, que es de `tg-agents-view` y cerrado no ocupa nada (nota 0017, punto 12). Va guardado pintado: lo que escriba un agente debajo no lo repinta.
- **La constante `NEW_SESSION` del punto 36 ya no está**, ni la ventana sin cuadro: la barra, la paleta y su atajo abren siempre el mismo.
- **Ir a una sesión ya no cierra diálogos de GPUI Kit**, porque en la app no hay ninguno. Si el cuadro está abierto y el foco se va a otro sitio, como al pulsar un aviso, se quita él solo.
- **Lo que mide `--perf-log` incluye el cuadro**: mide todo lo que hay en la ventana.

### 46. Lo que se probó y lo que no

- **Se abre desde los tres sitios**: el botón de la primera pantalla con el ratón y con el teclado, y el atajo. Mientras está, los atajos de la ventana no hacen nada, y al cerrarlo vuelven a llegar.
- **De principio a fin en la app**: el botón, la carpeta, el nombre e Intro; se crea la sesión con el `fake-agent`, se va a su panel, el cuadro ya no está y el Intro siguiente es para el agente. En ese test no hay git, así que la sesión va en la carpeta del proyecto; con git y en su propia carpeta lo prueba `tg-agents-view`.
- **No se ha visto todavía en una ventana de verdad**, ni el cuadro del sistema con el que se elige la carpeta. Es de P50.
- **Con el botón de la barra apagado**, que es cuando no hay ningún agente que se pueda usar, el atajo y la paleta sí abren el cuadro, que dice por qué no se puede.

## Decisiones (2026-12-27), paquete P47

El selector de pantalla principal, en el arranque (`docs/plan-hito-2.md`, P47). Lo decidió un agente por delegación del usuario; si el usuario no está de acuerdo, se cambia. Cómo es el selector, las disposiciones de fábrica y lo que tiene que mirar están en la nota 0013, puntos 61 a 67.

### 47. Qué va en la ventana

`src/session.rs` le hace al núcleo dos preguntas, qué superficie se veía y cuál se eligió como pantalla principal, y con las respuestas decide. `surface.json` sigue diciendo con cuál se abre; `main-surface.json`, que ya se ha elegido.

| Qué se sabe | Qué va |
|---|---|
| Ya se eligió | Los paneles, con la que se veía; si falta ese archivo, con la elegida |
| No se ha elegido nunca, y se puede guardar | El selector |
| No se puede leer uno de los dos | Los paneles, y se dice. Se guarda encima lo que se ve, y lo que había queda en `.bak`. Si el que no se entendía era el de la elegida, no se vuelve a preguntar: solo existe si ya se eligió |
| No se ha elegido, y no se puede guardar | Los paneles, y se dice |

- **Antes de enseñar el selector se prueba a guardar**, con `SaveSurface` y la superficie que ya había: es la misma carpeta y el mismo código que lo que se va a elegir. Si no se puede, preguntar sería hacerlo en cada arranque. Solo pasa mientras no se ha elegido.
- **Con esa prueba se piden las disposiciones guardadas**, para que los dibujos sean los de quien elige.
- **La ventana nace con todo dentro**: no hay un fotograma con los paneles antes del selector, ni al revés. **Si en un segundo no se sabe qué va, se abre vacía**, con el mismo fondo que tienen los paneles hasta que leen las disposiciones, y lo de dentro se pone al saberlo. Antes, al segundo se abría con el terminal delante y la respuesta que llegaba tarde se tiraba: quien tuviera los agentes delante veía otra cosa, y el selector habría salido otro día.
- **Si se pierden eventos** mientras tanto (`Event::Lost`), se vuelve a preguntar.
- **No hay ninguna opción para elegir la superficie al arrancar**, y no se ha añadido.

### 48. Mientras está el selector, no arranca nada

No existen ni los paneles, ni la barra, ni el cuadro de «nueva sesión»: se hacen al elegir (`Stage`, en `src/window.rs`). Así no hay ningún shell, ni se piden las sesiones, ni se reanuda ninguna, ni hay de qué avisar. **Cerrar la ventana ahí cierra la app sin elegir**, y la próxima vez vuelve a salir.

Al elegir se ponen los paneles y después se guarda, con `SaveSurface` y `SaveMainSurface`: en ese orden, si algo falla, lo dicen ellos.

**A quien viene del hito 1 le sale una vez**, con la que veía señalada, y conserva sus disposiciones (nota 0013, punto 62).

### 49. Límites

- **Con el disco parado del todo la ventana se queda vacía.** Antes pasaba lo mismo de otra forma: los paneles tampoco se ven hasta leer las disposiciones.
- **La prueba de guardar no lo prueba todo**: si algo ocupa solo el sitio de `main-surface.json`, el selector no llega a salir o, si pasa después, se dice que no se ha guardado y vuelve a salir la próxima vez.
- **`--perf-log` no dice qué hay en la ventana**: `mark name=open` es cuando se abre, también vacía.
- **Los guiones de `0014-datos/`** dejan elegida la pantalla principal antes de abrir, y los dos que llevan coordenadas, además, la disposición de antes. No se han vuelto a pasar: piden una ventana. Falta uno del selector, que es de P50.

### 50. Lo que se probó y lo que no

- **13 tests más.** Con un núcleo de mentira, cada fila de la tabla del punto 47, lo que tarda y lo que se pierde. Con el de verdad y sin ventana, de punta a punta:
  - quien viene del hito 1, con dos sesiones a medias y su disposición en el formato 1: le sale una vez, con el selector delante no se ha lanzado ningún agente ni ningún shell, y al elegir se reanudan las dos y conserva sus tres paneles;
  - quien la abre por primera vez y la cierra sin elegir: le vuelve a salir, y no hay ni sesiones ni carpetas de trabajo;
  - donde no se puede guardar, y si lo que falla es guardar lo elegido;
  - que la ventana nace con el selector en su primer fotograma, y que abierta vacía se llena después.
- **En una ventana de serie la barra de sesiones mide 260 px**, y en una de 2.560, 480: hay un test que lo mira.
- **Los cambios a propósito y clippy para los otros sistemas**, en la nota 0013, punto 67.
- **Los guiones** solo se han comprobado sueltos: que se dejan leer, y que lo que escriben antes de abrir es lo que se espera.

**Sin probar**: nada de esto se ha visto en una ventana de verdad, ni cuánto tarda el núcleo la primera vez que se abre la app recién instalada, que es cuando podría verse vacía un momento. Es de P50.

## Decisiones (2026-12-28), la ventana puede tardar en estar

Lo decidió un agente por delegación del usuario. Es preparar la subida de GPUI: desde la 0.3.0, `App::open_window` devuelve una tarea, y la ventana puede no estar todavía al volver. Con la versión fijada no cambia nada de lo que se ve.

- **Las ventanas se abren con `tg_ui::open_window`**, que ya se porta como la nueva. Al subir solo cambia ella.
- **Lo que se pone en la ventana mientras se abre espera a que esté**, y sale en su primer fotograma: si llega el selector, por ejemplo, antes de que se haya abierto vacía, no se ve vacía. Si llegan dos cosas, vale la última (`Stage`, en `src/window.rs`).
- **Si no se puede abrir se sabe después**, y se dice igual: con un mensaje si se puede, por la consola, y acaba con 1. Lo que cambia es que, si además había una superficie apuntada que no se entendía, se sustituye aunque no se haya podido decir; la de antes queda en su `.bak`.
- **`mark name=open` de `--perf-log` se apunta cuando la ventana está**, y no al volver de pedirla.
- Los tests de las vistas abren sus ventanas con `TestAppContext::add_window`, que da la ventana ya abierta en las dos versiones.
