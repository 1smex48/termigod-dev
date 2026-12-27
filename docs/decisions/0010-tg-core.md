# 0010 — La fachada del núcleo: `CoreHandle`, órdenes y eventos

- **Fecha:** 2026-12-24, corregida el 2026-12-25 con lo que encontró su revisión
- **Estado:** decidida el 2026-12-24 por un agente, por delegación del usuario; ver «Decisiones (2026-12-24)» y, lo que cambió con la revisión, «Decisiones (2026-12-25)». Es el paquete P18 de `docs/plan-hito-1.md` (líneas 256 a 261). El crate `crates/core/tg-core` está escrito; todavía no lo usa nadie: lo usará `tg-app` con las vistas (P21 a P24).
- **Código citado:** `tg-core`, el que llega con esta nota, por archivo; los números de línea de los documentos son del commit `4997592`.
- **Medido con:** Windows 11 x64 (10.0.26100), 24 hilos de CPU, Rust 1.100.1, tokio 1.55.0, libghostty-vt 1.0.2 y el par de ConPTY 1.25.261109001, el 2026-12-24. En Linux y macOS, solo en el CI: ahí pasan sus tests, y no se ha medido nada.

## Contexto

Las vistas solo hablan con el núcleo por `CoreHandle { send(Command), subscribe() -> Event }` (`AGENTS.md:23`) y no usan tokio (`AGENTS.md:55`). Las notas 0007, 0008 y 0009 le dejaron deberes a este paquete: la orden de tema con sus colores, repartir los ajustes, no perder el freno de los fotogramas y no soltar el `InProcHost` en el hilo de la interfaz. Faltaba decidir cómo se entera la interfaz de que hay algo, qué pasa con quien no lee, qué orden se garantiza, dónde se guardan las disposiciones, cómo se detecta un shell sin ejecutarlo y cómo se cierra.

## Resumen

- **Nada bloquea a la interfaz**: `send`, leer un evento y soltar el `CoreHandle` son microsegundos. Ningún tipo de tokio ni de un motor de terminal asoma en la API.
- **Los eventos se esperan con un futuro de la biblioteca estándar**, `Events::next()`, que vale con el ejecutor de GPUI o con cualquier otro.
- **De cada terminal hay como mucho una actualización sin leer.** Sin nadie leyendo, 256 MiB de salida dejan el proceso en 11 MiB, igual que 64.
- **El número de un terminal lo da `CoreHandle`**, así que se le pueden mandar órdenes sin esperar a que abra. Se cumplen en su orden.
- **Soltar el `CoreHandle` no espera.** Quien vaya a acabar el proceso espera antes a `Event::Stopped`.
- **El ajuste `recording` enciende el grabador** de `tg-term` en los terminales que se abran desde entonces («Decisiones (2026-12-25)», punto 7).
- En Windows, un terminal que se cerraba en los primeros 5 ms tardaba 10 segundos en irse. No era de `tg-core`, y está arreglado en `tg-pty` (punto 9).

## Decisiones (2026-12-24)

Lo de esta nota lo decidió un agente por delegación del usuario; si el usuario no está de acuerdo, se cambia.

### 1. Las piezas

| Archivo de `src/` | Qué hace |
|---|---|
| `api.rs` | Las órdenes, los eventos y los errores |
| `handle.rs` | `CoreConfig` y `CoreHandle` |
| `mailbox.rs` | El buzón de cada suscriptor, con su tope y su aviso |
| `engine.rs` | El hilo del núcleo: arrancar, repartir, cerrar |
| `terminal.rs` | La tarea de cada terminal, y la que lleva lo que pasa en él a cada suscriptor |
| `packaged.rs` | Lo que se empaqueta: ConPTY o Unix con `GhosttyBackend`, en un `InProcHost`. Es el único sitio que nombra los dos |
| `env.rs`, `shells.rs`, `layouts.rs` | El entorno, los shells y las disposiciones en el disco |

El núcleo es **un hilo con un runtime de tokio de un solo hilo**: el trabajo de verdad lo hacen los tres hilos que tiene cada terminal en `tg-term`. Lo que toca el disco va a los hilos de bloqueo del runtime. De tokio se piden `rt`, `time` y `sync`.

Todo es genérico sobre `TerminalHost`, como pedía la nota 0009; hacia fuera no se ve. Los tests de `src/tests.rs` usan un anfitrión de mentira.

`CoreConfig` lleva la carpeta del par de ConPTY, el archivo de ajustes, la carpeta de las disposiciones, el entorno y el tema con el que se empieza. No hay ninguna ruta fija: la del par la dice `tg-app`. `CoreConfig::for_user` pone las del usuario a partir del entorno.

### 2. Cómo se lee

`subscribe` devuelve unos `Events` propios, con dos formas de leer: `try_next()`, que da lo que haya, y `next()`, un futuro que se despierta con el `Waker` de quien espera. Con GPUI es un `cx.spawn` con un bucle; un frente en Tauri haría lo mismo con su ejecutor; y quien no sepa de futuros se entera con un `Wake` propio, como hacen los tests.

- Se descartó **una función que avise**: habría que decir en qué hilo corre y qué puede hacer dentro. El `Waker` es ya eso mismo, y lo entiende cualquier ejecutor.
- **Un aviso no se pierde**: mirar si hay algo y apuntar a quién despertar van bajo el mismo cerrojo. Lo prueba un test que hace competir las dos cosas 20.000 veces, y que falla si el `Waker` se apunta fuera del cerrojo.
- El cerrojo solo lo tienen un momento el lector y quien deja el evento. Nadie espera con él cogido.

Medido con un programa que escribe 200 MiB y un hilo que hace de interfaz, en `--release`:

| Qué | Veces | Mediana | p99 | Máximo |
|---|---|---|---|---|
| `send` | 1.131 | 5,0 µs | 14,0 µs | 57,4 µs |
| `try_next` | 2.261 | 0,1 µs | 0,9 µs | 22,3 µs |
| Soltar el `CoreHandle` | 1 | 2,2 µs | | |

### 3. Lo que no se lee

**El freno es de quien pinta.** `tg-term` hace un fotograma cuando se le pide, y `tg-core` no pide el siguiente hasta que alguien se lleva el anterior. Así que de cada terminal hay en el buzón un `Opened` o un `Updated` como mucho, y lo demás lo junta `tg-term` con sus topes. **Un consumidor que no lee no acumula nada**, y no frena ni al programa ni a otro suscriptor.

| Un terminal, sin leer ningún evento | Memoria privada del proceso |
|---|---|
| Recién abierto | 3,8 MiB |
| Tras 64 MiB de salida | 11,0 MiB |
| Tras 256 MiB | 10,9 MiB |

Al volver a leer llegaron 2 fotogramas. *(Una medida.)*

El precio: el que espera en el buzón se hizo cuando se leyó el anterior, así que con un programa que escribe sin parar lo que se pinta puede ir **un fotograma por detrás**. Cuando el programa para, llega siempre el último.

Los demás eventos (errores, respuestas) no se pueden juntar. Se guardan los 256 últimos y, si se tira alguno, `Event::Lost` dice cuántos, justo delante de los que quedan. Nunca se tiran `Opened`, `Updated`, `Settings` ni `Stopped`. De los `Settings` sin leer queda solo el más nuevo, en el sitio del primero: así **lo primero que lee quien se suscribe son siempre los ajustes**, y son los de ese momento.

**La cola de órdenes no tiene tope**: `send` no puede bloquear ni fallar, y la llena una persona. Los cambios de tamaño, que son los que llegan deprisa, se juntan: de varios seguidos se hace el último.

### 4. Los números de terminal y el orden

`new_terminal_id()` da el número y `Command::Open` lo lleva. El que da `InProcHost` no sale de `tg-core`. Con el del anfitrión, la vista tendría que esperar a `Opened` para poder escribir o cerrar, y un fallo al abrir no sabría decir de qué terminal es.

- Las órdenes de un terminal se cumplen **en el orden en que se mandan**, también las que llegan mientras se abre: abrir, escribir y cerrar seguidos hace las tres cosas.
- Entre dos terminales, y entre un terminal y lo demás, no hay orden. Uno atascado no para a los otros.
- `Opened` va antes que cualquier otra cosa de ese terminal, también para quien se suscribe tarde. Delante, o en su lugar, solo pueden llegar los errores que dicen por qué no está: el de no poder abrirlo o mirarlo, y los que llevan `gone: true`.
- Repetir un número es un error, aunque ese terminal esté cerrado.
- **Una orden a un terminal que ya no está** da un `Error` con `gone: true`. Cerrar uno ya cerrado no es un error.

`Error` lleva qué se pedía (`Request`, con su terminal), qué pasó, en español y para enseñárselo a una persona, y `gone`. Les llega a todos los suscriptores, con dos excepciones: el de una orden a un terminal que sigue abierto, solo a quienes ya tienen su `Opened`; y el de no poder mirar un terminal, solo a quien no puede.

Puede haber varios suscriptores, y cada uno recibe todo a su ritmo. Quien llega tarde recibe primero los ajustes y un `Opened` con la pantalla entera por cada terminal abierto.

### 5. Abrir

Se decide en un solo sitio, `open_spec` en `src/terminal.rs`: el shell, la carpeta, el historial, la regla de entrada, los colores y lo que mide un glifo. **Lo que falta es `settings.recording`**: el campo nuevo de `OpenSpec` que traiga el grabador se rellena ahí.

- **De uno en uno.** En macOS, dos programas que nacen en el mismo instante pueden dejar parado a quien los lanza (nota 0003, «paquete P15»), y en Windows, con muchos a la vez, alguno nace sordo (nota 0009, punto 11). Abrir uno en Windows son de 5 a 7 ms, y 29 el primero. Si uno no abre en 5 segundos, se atiende al siguiente sin dejar de esperarlo.
- **El tema no se pierde**: si cambia mientras se abre uno, se le aplica en cuanto abre.
- **El shell**: el que se pida, el de los ajustes o el primero instalado. Si no está, el error dice cuál y dónde se buscó; y si lleva espacios, que los argumentos van en `shell.args`.
- **La carpeta**: la que se pida o la del usuario. Si no existe, se dice antes de lanzar nada.
- **Al cerrar, `LeaveDetached`**: es un terminal de usuario, y lo que se haya lanzado suelto sigue vivo.

**El entorno** es el de la app con `TERM=xterm-256color` y `COLORTERM=truecolor`, y sin las cinco variables que deja puestas otro terminal (`TERM_PROGRAM`, `TERM_PROGRAM_VERSION`, `VTE_VERSION`, `WT_SESSION` y `WT_PROFILE_ID`): si la app se abre desde Windows Terminal, un programa creería que está en él. Desde el 2026-12-27 se quitan más, también las que dejan los agentes (última sección, punto 5). No se pone un `TERM_PROGRAM` propio, porque ningún programa lo conoce. Si no hay idioma, `LC_CTYPE=UTF-8` en macOS y `LANG=C.UTF-8` en Linux *[deducido, sin comprobar en ninguno de los dos]*.

### 6. Los ajustes y el tema

Se leen y se vigilan en el hilo del núcleo, no en el de la interfaz. Cada cambio llega como `Event::Settings`, con sus problemas.

- El núcleo aplica el shell, el historial y los formatos de teclado **a los terminales que se abran desde entonces**: `tg-term` no los puede cambiar en uno abierto.
- La fuente, el cursor, el movimiento, el contraste y los atajos son de la interfaz.
- **El tema lo manda la interfaz**, con `Command::SetTheme`. Es quien sabe si el sistema está en claro o en oscuro y qué colores tiene (nota 0007). Lleva el `ColorScheme` y los `TerminalColors`, y vale para los terminales abiertos y los que se abran después.
- Un test comprueba que los valores de serie de `InputSettings` y de `InputConfig` son los mismos (nota 0008, punto 2).

### 7. Los shells

`Command::DetectShells` da los que hay, y el primero es el que se usa si nadie dice otro. **No se ejecuta nada ni se lee ninguna configuración**, así que ni corre el perfil del usuario ni se cuelga con un programa que no responde.

| Shell | Dónde se busca |
|---|---|
| PowerShell 7 | `pwsh.exe` en el `PATH`, y `%ProgramFiles%\PowerShell\7` |
| Windows PowerShell y `cmd` | Su sitio bajo `%SystemRoot%` |
| Git Bash | Por encima de cada `git.exe` del `PATH`, `%ProgramFiles%\Git` y `%LOCALAPPDATA%\Programs\Git`, solo si está su `msys-2.0.dll`. Se abre con `--login -i` |
| En Linux y macOS | `$SHELL` y `/bin/sh`. En macOS, con `-l` |

- **La versión se lee de dentro del archivo**: el recurso `VS_VERSIONINFO` de Windows. En esta máquina: `pwsh` 7.6.11.500 y Git Bash 2.55.0.5. La de Windows PowerShell y la de `cmd` son la de Windows. Buscar los cuatro y leer su versión son 2,7 ms, y 5,2 la primera vez. En Linux y macOS ningún shell la lleva escrita, y no se dice.
- **El `bash.exe` de `System32` es el de WSL** y no se mira nunca un `bash.exe` del `PATH`.
- **Los alias de la tienda (`WindowsApps`) están vacíos y no cuentan**: un `pwsh` instalado solo desde la tienda no se detecta. Escrito en los ajustes, sí se lanza.
- Las carpetas del `PATH` que no son una ruta completa no se miran: la actual puede ser la de un repositorio ajeno.

### 8. Las disposiciones

Un archivo JSON por superficie (`terminal-first.json`, `editor-first.json`, `agents-first.json`), en la carpeta `layouts`, junto a la de las grabaciones: `%LOCALAPPDATA%\Termigod\layouts`, `$XDG_STATE_HOME/termigod/layouts` o `~/Library/Application Support/Termigod/layouts`. No van con los ajustes porque las escribe la app y dependen de la pantalla de cada equipo.

- **Nunca queda una a medias**: se escribe en otro archivo, se manda al disco y se le cambia el nombre. **Dos apps van por turnos**, con el cerrojo del sistema sobre un archivo vacío de esa carpeta, `lock`: lo tiene quien lee, y quien guarda, solo mientras cambia los nombres. Gana la última que guarda, y siempre se lee una entera. Sin el turno no era así: ver «Decisiones (2026-12-25)», punto 1.
- **Una que no se entiende** (cortada, sin ser JSON, de otra versión, de más de 4 MiB) o que no se puede leer da un error que dice por qué, y no se toca. Al guardar encima se queda al lado, acabada en `.bak`: una versión más nueva de la app la podría leer.
- Si no hay ninguna, `LayoutLoaded` lleva `None`. La de fábrica la da `tg_types::preset`.
- Se guarda y se lee de una en una, en el orden pedido.
- **En Windows se insiste hasta 0,2 segundos si no dan permiso.** Mientras uno le cambia el nombre al archivo, a otro que lo abre le sale «acceso denegado». Lo enseñó repetir los tests con la máquina cargada.

### 9. Cerrar

`Command::Quit` y soltar el `CoreHandle` hacen lo mismo, y **no esperan**. En su hilo, el núcleo:

1. Guarda las disposiciones pedidas, con 5 segundos como mucho.
2. Suelta las tareas. Lo que se estuviera abriendo se cierra.
3. Suelta el `InProcHost`, que cierra todos los terminales a la vez y espera a sus programas, 20 segundos como mucho (nota 0009, punto 8).
4. Deja `Event::Stopped`, que es el último evento.

Con dos terminales abiertos y sus programas parados, todo son 2,6 ms. En el peor caso, con el disco sin contestar y un programa que no se deja matar, 30 segundos *[deducido: 5 + 5 + 20]*; 35 desde el 2026-12-27, con las sesiones de agentes (última sección, punto 7). **Quien acabe el proceso sin esperar a `Stopped` puede dejar una sesión viva o una disposición sin guardar.** `Stopped` llega también si el hilo del núcleo entra en pánico.

**No quedan hilos ni programas**: tras 30 vidas del núcleo con dos terminales cada una, el proceso tiene los mismos 5 hilos que antes de la primera, y ningún programa sigue vivo. `tests/hilos.rs` lo comprueba con seis vidas.

**Un terminal recién nacido tarda 10 segundos en cerrarse en Windows.** Si se cierra en los primeros milisegundos, al programa no le llega el aviso, y `tg-term` espera su plazo entero antes de matarlo. Se repite sin `tg-core`, solo con `tg-term` y `cmd.exe /d`:

| Se cierra tras | Tarda |
|---|---|
| 0 y 5 ms | 10,01 s |
| De 10 a 320 ms | De 2,5 a 5,8 ms |

Después no queda ningún programa. La interfaz no se para, pero cerrar la app justo tras abrir un terminal retrasaba `Stopped` esos 10 segundos. **Arreglado el 2026-12-25 en `tg-pty`** (nota 0003, «Decisiones (2026-12-25), cerrar un terminal recién abierto»): el test que suelta el núcleo a mitad de abrir pasa de 10 segundos a menos de medio. Con Git Bash cerrado en sus primeros 20 ms todavía puede pasar alguna vez; lo cuenta esa nota.

### 10. Los tests

62 en Windows y 2 doctests. Los de `tests/programas/` y `tests/hilos.rs` van por `CoreHandle`, con el par de ConPTY y `fake-agent` de verdad, y sin tokio: la espera es un `Wake` que despierta un hilo. Todas las carpetas son temporales y las da el test, también las del entorno. En Windows, `tests/hilos.rs` necesita PowerShell 7 para contar los hilos.

- Todos duran menos de 3 segundos. `se_puede_soltar_a_mitad_de_abrir` tardaba 10 hasta que se arregló lo del punto 9.
- Los de `tests/programas/` se escribieron antes que el código, salvo el de lo que se suelta; los demás, a la vez o después. Para compensarlo se probaron 44 errores puestos a propósito en el código. En la primera vuelta se escaparon 4, y dos llevaron a escribir un test: que al cerrar no se mate lo que el usuario soltó, y que se insista si no dan permiso. Los otros dos siguen sin test, porque piden un disco que no conteste y un corte de luz: esperar a los hilos del disco antes de `Stopped`, y mandar el archivo al disco antes de cambiarle el nombre. La revisión probó otros 18, y 13 se escaparon: «Decisiones (2026-12-25)», punto 5.
- **Con la máquina cargada** (de 6 a 8 copias a la vez) salieron dos fallos: el de los permisos del punto 8, que era del código, y uno de un test que cambiaba el tema antes de que el programa hubiera pedido que le avisaran. Arreglados los dos quedaba otro, que esas 40 pasadas no enseñaron y la revisión sí: el del punto 1 de «Decisiones (2026-12-25)». Con todos arreglados, 40 pasadas de 40, de 8 en 8.

## Límites

- **Ni Linux ni macOS**: el crate y sus tests pasan clippy para los dos desde Windows, con la receta de la nota 0003 («paquete P15») y un archivo vacío en lugar de la biblioteca de Ghostty, porque no se enlaza. Lo ejecuta por primera vez el CI.
- **No se ha medido de tecla a fotograma** a través de `tg-core`. Lo que mida P19 a través de `tg-term` no cuenta el paso por aquí.
- **Lo primero que hace el núcleo es leer los ajustes y cargar el par.** Con la carpeta del usuario en una unidad de red que no contesta, nada abre hasta que el sistema se rinda. La interfaz no se para.
- Con una carpeta del `PATH` así, `DetectShells` puede no contestar. Al cerrar no se le espera más de 5 segundos.
- Copiar y buscar texto no se puede todavía: falta una orden para `scrollback_text`. La añade quien la use.
- `Command` y `Event` no se serializan, porque `LoadedSettings` no lo hace. Un frente en otro proceso tendría que convertirlos.
- Un suscriptor que se suelta con un terminal en reposo deja su enganche en `tg-term` hasta que ese terminal cambie: son unos bytes.
- Si la app muere mientras guarda, puede quedar un `.tmp` en la carpeta de las disposiciones. Nadie los borra.
- En los ajustes no vale un shell que sea un `.cmd` o un `.bat`: `tg-pty` los rechaza.

## Lo que tienen que saber los demás

- **Quien toque la grabación.** Se enciende en `open_spec`, en `src/terminal.rs`, y nadie borra las grabaciones viejas («Decisiones (2026-12-25)», punto 7).
- **P21 (`tg-ui` y `tg-app`).**
  - La ruta de `tg-core` en `[workspace.dependencies]` la añade P21 con su primer uso: cargo avisa de una que no usa nadie (nota 0008, M4). Las de `tg-settings` y `tg-term` ya están.
  - Se arranca con un `Theme`, así que hay que saber el modo del sistema antes de `start`.
  - **Los eventos se leen una vez por fotograma, y todos los que haya**: se espera con `next()`, se vacía con `try_next()` hasta `None`, con un tope por vuelta, se pinta, y no se vuelve a leer hasta el fotograma siguiente. Leerlos según llegan quita el freno, y leer uno por fotograma reparte los fotogramas entre los terminales. Las cifras están en «Decisiones (2026-12-25)», punto 4, y el bucle para GPUI, en la documentación de `Events`.
  - Al salir: `Quit`, seguir leyendo hasta `Stopped` y entonces acabar el proceso. La ventana se puede quitar antes.
- **P22 (la vista del terminal).** Con `Opened` se guarda la pantalla entera, y a cada `Updated` se le aplica con `Frame::apply`. **Los errores de `Input` con `gone: true` no se enseñan**: son lo normal al cruzarse una tecla y un cierre. Y **con el programa ya acabado no se mandan teclas**: el terminal sigue abierto para leerlo, así que cada una da un error con `gone: false` («el pseudoterminal está cerrado»). Que ha acabado lo dice `TermUpdate::exit`. Si el programa no lee su entrada y ya no cabe más, también llega un error por tecla.
- **P23 y P24 (ventana y paneles).** Al arrancar se pide `LoadLayout` y se abren los terminales que diga. Guardar en cada arrastre de un borde escribe en el disco cada vez: mejor al soltarlo.

## Decisiones (2026-12-25)

Otro agente revisó este paquete y encontró nueve cosas, cinco de gravedad media y cuatro baja. Las nueve eran ciertas. Lo que sigue lo decidió el agente que las corrigió, con la misma delegación del usuario. El texto de arriba ya está corregido; aquí van los motivos y las medidas, hechas en la misma máquina el 2026-12-25.

### 1. Dos apps con las mismas disposiciones van por turnos

Había dos fallos, y los dos piden dos apps abiertas a la vez:

- **En Windows, poner un archivo encima de otro no es instantáneo para quien lo abre.** Durante unos milisegundos puede decirle que no existe, y no solo «acceso denegado». `LoadLayout` contestaba entonces que no se había guardado nunca, y la interfaz habría puesto la de fábrica.
- **Apartar en `.bak` la que no se entiende eran dos pasos sin proteger.** Si la otra app se adelantaba, guardar fallaba, o se apartaba la disposición buena de la otra y se perdía la copia que se quería conservar.

Ahora quien lee o cambia los nombres tiene antes el cerrojo del sistema (`File::try_lock`) sobre el archivo `lock` de esa carpeta. Lo que se tarda en escribir y mandar al disco queda fuera del turno.

| Prueba | Sin turno | Con turno |
|---|---|---|
| Un programa que solo usa `std`: uno o dos hilos cambian el archivo y otro lo abre | «No existe» 6 veces en 68.442 cambios, hasta 25 ms seguidos | Ninguna en 101.096 cambios |
| `dos_a_la_vez_no_se_estropean`, 1.600 veces, de 8 en 8 | Falla 15 | No falla |
| Dos que guardan a la vez sobre una dañada, 1.600 vueltas | Fallan 75 guardados de 3.200, y 2 copias perdidas | Ninguno, y ninguna |

- **Se descartó insistir cuando el archivo «no existe»**, que era lo propuesto: hay que adivinar cuánto dura el hueco, hace esperar siempre que de verdad no hay archivo, y no arregla lo de la copia.
- **El turno se espera 1 segundo como mucho**, y después se sigue sin él: una app atascada no puede dejar a la otra sin sus disposiciones. En una carpeta de red que no sabe de cerrojos tampoco lo hay. En esos dos casos vuelven a ser posibles los dos fallos.
- El archivo `lock` no se borra nunca: borrarlo mientras otra app lo espera rompería el turno. Leer no lo crea.
- **Lo que no se puede leer** (sin permiso, por ejemplo) también se aparta al guardar encima. Antes se sustituía sin copia.

### 2. Los errores de un terminal, a quien ya lo tiene

Quien se suscribía con una orden en cola podía recibir su error antes que el `Opened`, y la vista no habría encontrado ese terminal. La tarea de cada terminal lleva ahora la cuenta de quién tiene ya su pantalla, y solo a esos les manda los errores de las órdenes. Los que llevan `gone: true` siguen yendo a todos: el terminal ya no está, y no hay `Opened` que esperar.

### 3. Los ajustes, siempre lo primero

Si cambiaban antes de leerse, los nuevos iban al final de la cola, detrás de los `Opened`; y `Lost` iba delante de todo. Ahora ocupan el sitio de los que no se han leído, y `Lost` va delante de la primera respuesta que queda. Una interfaz puede coger la fuente y el tema del primer evento.

### 4. A qué ritmo se leen los eventos

El ejemplo de `Events` se llevaba cada evento en cuanto llegaba, y eso quita el freno; y el consejo de esta nota, uno por fotograma, deja a varios terminales sin ritmo, porque la cola es una. Medido en `--release` con `fake-agent` escribiendo sin parar, 4 segundos cada vez, con 16 ms por fotograma *(una medida de cada)*:

| Cómo se lee | Terminales | Fotogramas por segundo de cada uno |
|---|---|---|
| Según llegan | 1 | 3.982 |
| Según llegan | 4 | Unos 2.560 |
| Uno por fotograma | 1 | 61 |
| Uno por fotograma | 4 | 15 |
| Uno por fotograma | 8 | De 7 a 8 |
| **Todos los que haya, una vez por fotograma** | 1 | 60 |
| **Todos los que haya, una vez por fotograma** | 4 | 60 |
| **Todos los que haya, una vez por fotograma** | 12 | De 61 a 62 |

Con doce terminales, vaciar la cola fueron 17 eventos y 0,53 ms como mucho, con cada fotograma ya aplicado a su pantalla. El tope por vuelta es por si llegan tan deprisa como se aplican; con 64, y doce terminales, no se nota.

El ejemplo espera con un temporizador del ejecutor de GPUI. `on_next_frame` parece lo natural, pero puede que no avise con la ventana minimizada, y entonces tampoco se leería que un programa ha acabado *[deducido: lo tiene que mirar P21]*.

### 5. Lo que no comprobaba ningún test

De 18 errores a propósito que probó la revisión, 13 pasaban los tests. Ahora hay tests de todo lo que se le da a un terminal al abrirlo, de las carpetas de `CoreConfig::for_user`, de lo que mide una celda al juntar cambios de tamaño, de los errores que se callaban (el tema, cerrar y vigilar los ajustes) y de cada sitio en el que se busca un shell. Se repitieron esos y otros sobre el código nuevo: de 29 se detectan 27. Los dos que quedan:

- **Mirar un alias de la tienda siguiendo el enlace o sin seguirlo** da lo mismo: la biblioteca estándar, si el enlace no se puede seguir, da los datos del propio alias *[leído en `std`, Rust 1.100.1; no se ha probado con uno de verdad]*.
- **Los 5 segundos de paciencia**: un test solo repetiría el número. Lo que pasa al cumplirse sí se prueba, con otro plazo.

Un test de `src/tests.rs` que fallaba podía quedarse esperando para siempre, porque el terminal de mentira tiene siempre algo nuevo. Ahora el plazo es para toda la espera.

### 6. Lo demás

- **La disposición más grande se guardaba y no se podía leer.** Una con los 1.024 paneles que admite `LayoutSpec`, casi todos en el último nivel, ocupa 1,9 MB, y el tope de lectura era 1 MiB. Ahora es de 4 MiB, y un test guarda y lee esa.
- **Un terminal cerrado se quedaba con su canal**, unos 2 KiB *[deducido del tamaño de una orden y de los 32 huecos de un bloque del canal de tokio]*. Al abrir otro se suelta, y queda solo el número.
- **Dos citas de `AGENTS.md` llevaban otra línea**, aquí y en `docs/plan-hito-1.md`.
- Clippy vuelve a pasar para Linux y macOS con la receta de la nota 0003. **Sigue sin haberse ejecutado nada en ninguno de los dos.**
- Los programas de estas medidas no están guardados: son de usar y tirar, y lo que hacen está descrito aquí.

### 7. La grabación, unida al ajuste

El grabador de P16 llegó al repositorio mientras se revisaba este paquete, así que se une aquí y no en un cambio aparte. Con `recording.enabled = true`, cada terminal que se abre se graba en `recording.directory` o, si no dice ninguna, en `CoreConfig::recordings_dir`, que `for_user` saca de `tg_settings::recordings_dir`. Como los demás ajustes de un terminal, vale para los que se abran desde entonces: encenderla no graba lo que ya está abierto, y apagarla no corta una grabación en marcha.

- **El nombre del archivo lo pone `tg-term`** (hora, proceso y número: nota 0009), así que dos arranques de la app no se pisan.
- **Que una grabación se corte llega a la vista** como una notificación del terminal, igual que las de un programa. `tg-core` no añade nada.
- **Nadie borra las grabaciones viejas.** Cada una ocupa 256 MiB como mucho, pero no hay tope para todas juntas. Es para depurar, está apagada de serie y las borra quien la enciende: borrar sola algo que se ha pedido guardar sería peor. Si la semana de uso (P28) enseña que estorba, se pone un tope entonces.
- `se_graba_si_lo_dicen_los_ajustes` abre dos terminales con la grabación encendida y uno después de apagarla, y comprueba que quedan dos archivos y que los dos se reproducen con `tg_term::recording::replay`. `lo_que_se_le_da_a_un_terminal_al_abrirlo` comprueba que la carpeta de los ajustes manda sobre la de serie, y que decir una carpeta no enciende nada.

## Lo que contestó P21 (2026-12-25)

- **`on_next_frame` no avisa con la ventana minimizada** *[leído en GPUI, `gpui-pre` 0.3.15]*: lo que el punto 4 de la revisión daba por deducido. `tg_ui::listen` espera al fotograma siguiente y, si en 100 ms no llega, sigue sin él (nota 0011, punto 4). El ejemplo de `Events` sigue valiendo para quien no tenga una ventana.
- **El CI pasó en los cuatro runners** *[ejecución 51764728420, commit `64dbee3`]*: los tests de `tg-core` se han ejecutado en Linux y en macOS, que es lo que la cabecera de esta nota decía que faltaba.

## Un test que dependía de la velocidad (2026-12-25)

`a_quien_tarda_en_leer_le_llega_lo_ultimo` falló en el CI, en `ubuntu-24.04`, con 13 fotogramas y un tope de 10 *[ejecución 51783990674, commit `4fcdc4c`]*. El núcleo hacía lo que tenía que hacer; el test, no. Cuando el programa acaba, `tg-term` todavía puede tener en cola 1 MiB sin procesar, que son 16 trozos (`OUTPUT_LIMIT`, en `crates/core/tg-term/src/inbox.rs`), y a quien empieza a leer entonces le llega un fotograma por trozo. Cuántos eran dependía de lo que tardase en verse que el programa había acabado: en Windows `tasklist` tarda más que `ps`, y por eso aquí no se había visto.

Se reprodujo en Windows frenando el núcleo a propósito, 200 ms por trozo: 11 fotogramas *[medido; el cambio no se ha guardado]*. Ahora, antes de leer, el test espera a que otro que mira vea el final de la salida, y el tope baja de 10 a 2, que ya no depende de la velocidad: el que estaba sin leer y uno con todo lo demás. Pasa con el núcleo normal y con el frenado, y sin el freno de los fotogramas (`carry`, en `src/terminal.rs`) falla con 133 *[medido; igual]*.

Lo que esto dice de la app: quien lee los eventos según llegan, justo cuando un programa acaba de escribir mucho, puede recibir hasta unos 18 fotogramas seguidos *[deducido]*, y no 2. La vista no lee así: se lleva lo que haya una vez por refresco, y entre un refresco y el siguiente `tg-term` lo junta.

## Mover la pantalla por el historial (2026-12-25)

- **Hay una orden nueva, `Command::Scroll { terminal, to }`**, que mueve por el historial lo que se ve, con su `Request::Scroll` para los errores (cambio previo de P22, decidido el 2026-12-25 por un agente con la misma delegación del usuario; nota 0004, «Decisiones (2026-12-25), paquete P22, cambio previo»). Va en su orden con las demás del terminal. Varias seguidas no se juntan, a diferencia de los cambios de tamaño: cada vuelta de la rueda cuenta, y al núcleo le cuesta menos de un microsegundo. Dónde ha quedado no lo dice ningún evento nuevo, sino el fotograma: `top_line`, `lines` y `lines_below()`, que es 0 abajo. Teclear o pegar vuelve abajo sin que la vista mande nada (nota 0009, última sección).

## Otro test que dependía de la velocidad (2026-12-25)

`se_abre_se_escribe_se_redimensiona_y_se_cierra` falló en el CI, en `ubuntu-24.04`, sin ver el último de cuatro cambios de tamaño *[ejecución 51806868511, commit `1014514`]*. El programa de mentira miraba su tamaño durante 100 ms y después salía; en una máquina cargada salía antes de que le llegase el último. Se reprodujo en Windows con 60 ms de pausa entre un cambio y el siguiente *[medido; la pausa no se ha guardado]*.

Ahora mira su tamaño hasta que el test, que ya ha visto el último, le manda Ctrl+C, y sale entonces con el código 7. Comprueba lo mismo que antes, y pasa también con 400 ms de pausa *[medido; igual]*.

Lo que enseñaba la pantalla de ese fallo era, además, un error de verdad: faltaban las líneas de arriba. Está en la nota 0004, «Encoger la pantalla (2026-12-25)».

## Recordar qué disposición se veía (2026-12-25)

Lo pedía la nota 0013, en «Lo que tienen que saber los demás»: `Shell::new` recibe la superficie que se enseña, y al arrancar nadie la podía saber. Lo decidió un agente por delegación del usuario.

- **Dos órdenes**: `Command::SaveSurface { surface }` la apunta y `Command::LoadSurface` la pregunta. La segunda contesta `Event::SurfaceLoaded`, con `None` si no se ha apuntado nunca. **La primera solo contesta si falla**: nadie tiene que esperar a que se guarde. Sus errores llevan `Request::SaveSurface` y `Request::LoadSurface`.
- **Va a `surface.json`, en la carpeta de las disposiciones**, por la misma cola y con el mismo código que ellas: en orden, sin quedar a medias, por turnos entre dos apps y con lo que no se entienda apartado en `.bak`. No va en los ajustes porque la escribe la app, y no el usuario.
- **No es una elección de pantalla principal.** Esa es del hito 2, con su selector (`docs/plan.md:41`). Esto solo devuelve la ventana a como estaba.

Queda para P23, que la apunta al cambiar de disposición, y para P24, que la pregunta al arrancar. Para P24, un error con `Request::LoadSurface` es como un `None`: se arranca con la disposición de fábrica, se enseña el aviso y se manda `SaveSurface`, que aparta el archivo dañado en `.bak`; así el aviso sale una vez y no en cada arranque. **Límite**: con dos apps abiertas vale la última que cambió, igual que con las disposiciones.

## Leer el texto entre dos celdas (2026-12-25)

`Command::ReadText { terminal, span }` pide el texto que hay de una celda a otra de un terminal, también en el historial, y contesta `Event::TextRead`, con lo mismo que se pidió y el texto, o un error con `Request::ReadText`. Es lo que necesita la vista para copiar una selección (nota 0004, «El texto entre dos celdas (2026-12-25)»).

- **Va en orden con las demás órdenes de ese terminal**, y no se junta con ninguna.
- **La respuesta llega a todos los que miran el terminal**, como todo lo suyo. Quien lo pidió la reconoce por el terminal y las dos celdas; los demás no hacen nada con ella.
- **No se copia desde el núcleo**: el portapapeles es de la interfaz.

El de extremo a extremo, en `tests/programas`, sube por el historial de `fake-agent`, pide desde la mitad de una línea hasta la mitad de la siguiente, del revés, y comprueba el texto y que la pantalla no se ha movido.

## Los avisos llevan la ruta entera (2026-12-25)

Un aviso de que no se puede leer o guardar una disposición dice el archivo con su ruta completa, y en ella va el nombre de la carpeta del usuario. Lo señaló una revisión, porque los comandos de `xtask` escriben `~` en su lugar. Aquí se deja entera a propósito: quien lo lee es el dueño del equipo, en su propia app, y le hace falta para encontrar el archivo; en Windows `~` no se puede pegar en el Explorador. Lo decidió un agente por delegación del usuario. **Lo que hay que tener en cuenta**: si un aviso acaba en un registro o en un informe de error que se mande a alguien, ahí sí hay que quitar la carpeta del usuario. Hoy no hay ninguno de los dos; el registro llega con P24, que tiene que quitarla.

## Decisiones (2026-12-26): guardar en el disco pasa a `tg-settings`

Lo del punto 8 y lo del punto 1 de la revisión, menos dónde va cada archivo, es ahora `tg_settings::store`, para que lo use también quien guarde las sesiones; `tg-core` lo llama y ya no pide `serde`. Las órdenes, los eventos, los archivos y los textos de los errores no cambian. Sí dos cosas: se insiste un segundo y no 0,2; y **una disposición que no se deja leer ya no se aparta al guardar encima**, como decía el punto 8, sino que guardar falla y no se toca nada, porque puede ser una buena que tiene otro programa (una carpeta en su sitio se sigue apartando). Los fallos que se arreglaron al mudarlo están en la nota 0008, «Decisiones (2026-12-26), paquete P39», punto 5. Lo decidió un agente por la delegación del usuario que se dice ahí.

## Decisiones (2026-12-27), paquete P41

Las órdenes y los eventos de las sesiones de agentes (`docs/plan-hito-2.md`, P41): lo único que van a ver de ellas P44 a P48. Lo decidió un agente por delegación del usuario; si el usuario no está de acuerdo, se cambia. Quien las lleva es `tg-sessions` (nota 0016); aquí está cómo se le habla y qué se garantiza.

### 1. Lo que hay

Las órdenes van juntas, en `Command::Session(SessionCommand)`:

| Orden | Contesta |
|---|---|
| `Load` | `Event::Sessions`, ahora y con cada cambio |
| `Restore` | La foto. Reanuda las que estaban en marcha, si lo dicen los ajustes |
| `SetSize` | Nada. Es con qué tamaño nacen |
| `Show { sessions, in_front }` | `Opened` y `Updated` del terminal de esas, y de ninguna más |
| `Create` | `SessionCreated`, con los avisos de su carpeta |
| `Resume`, `Stop`, `Archive`, `MarkSeen` | La foto |
| `Remove`, `RemoveLeftover` | La foto, o `WouldLose` con la lista entera |
| `FindAgents` | `Agents` |
| `LookAt { folder }` | `FolderLooked`, con esa misma carpeta |
| `Refresh` | La foto. Vuelve a mirar git |

Lo que no se puede llega como los demás errores, con un `Request` que lleva el número de la sesión. Los tipos que van dentro están en `tg_core::session`, para que una vista no tenga que nombrar los crates de los que salen, ni sus tests: el ejemplo de ese módulo monta una foto con una sesión que no arranca y una lista de agentes, y `check` lo compila.

- **Va en un solo cambio y no en dos**, como pedía el plan: las consultas (`LookAt`, `Refresh` y la pantalla principal) pasan por el mismo sitio que lo demás, y los tests de las sesiones usan una de ellas para saber que todo lo anterior está hecho.
- **La API se escribió antes que el código y se pasó por cada paquete que la usa**, llamada a llamada. De ahí salieron `Show`, que la foto vaya siempre delante, y que `Restore` lo pida la interfaz.
- **En estas órdenes no va nunca un programa que ejecutar**, ni una ruta de la que salga uno: el agente, la carpeta y el nombre. El programa, sus argumentos de más y la orden de preparación salen de los ajustes del usuario. Vale para las sesiones y no para los shells (punto 12).
- **Que el usuario pare una mientras nace no es un error**: la foto deja de llevarla, o la deja como estaba. Con `gone` se dice que la sesión ya no existe, que es lo normal cuando se cruzan dos órdenes.
- **Si se cae la tarea que las lleva**, por un pánico, llega un error de `Request::LoadSessions`, que vale por la respuesta de lo que se estuviera haciendo. Desde entonces lo que espera una respuesta la tiene, y es un error, y lo demás de la app sigue. No se vuelve a empezar sola: hay que cerrar la app, y al cerrarla el anfitrión mata a los agentes.
- **De las sesiones no se toca nada hasta la primera orden que hable de ellas.** La app de hoy no las enseña: no le aparece ninguna carpeta ni bloquea ningún archivo.

### 2. La foto va delante

`Event::Sessions` lleva la lista entera, y la nueva ocupa el sitio de la que no se ha leído, como los ajustes. **Cuando llega una respuesta, o la pantalla de un terminal, la foto que lo explica ya ha llegado.** Una vista busca de qué panel es una pantalla por la sesión que tiene ese terminal: si llegara antes, no encontraría ninguno, la tiraría y no habría otra.

Sale todo por un solo sitio (`src/agents.rs`, `Keeper::run`): primero lo que ha cambiado, después lo que contesta y lo último, lo que se pide.

### 3. Solo se mira lo que se enseña

La nota 0009 («paquete P36», punto 3) dejaba para aquí si una sesión tapada tiene que seguir haciendo fotogramas para la interfaz. **No los hace**: los suscriptores solo miran los terminales de las sesiones de `Show`. Aunque no se ahorrase nada haría falta la orden, porque el único `Opened` de una sesión salió cuando nació, y al abrir su panel horas después no habría pantalla que pintar.

| Diez agentes que repintan cinco filas 30 veces por segundo, seis segundos, cuatro veces por turnos | A la vista | Tapadas |
|---|---|---|
| Fotogramas por segundo, entre todos | De 276 a 302 | 0 |
| CPU del proceso, en % de un núcleo | De 1,0 a 4,4 | De 0,5 a 1,6 |

*[Medido en `--release`, leyendo cada 16 ms y aplicando cada fotograma a su pantalla, sin pintarla y con otro agente compilando a la vez.]* Lo de los fotogramas es seguro; la CPU baila casi tanto como la diferencia. Lo que cuesta pintarlos no está medido. De la tecla al fotograma de un shell no se ha visto ninguna diferencia, con diez sesiones escribiendo sin parar, a la vista o tapadas: entre 0,8 y 1,6 ms de mediana en los dos casos, en tres pasadas.

- **Al dejar de enseñarla se quita lo que hubiera sin leer** de su terminal. Si no, enseñar y tapar muchas veces sin leer acumularía pantallas.
- **Al cambiar de terminal**, porque se para o se relanza, se quita la pantalla del de antes si no se ha leído, y no llega nada más de él. Quien sí la había leído ve cómo acaba.
- **La pestaña no se queda sin título**: el nombre de una sesión está en la foto.
- **`in_front` dice si la ventana está delante**, y entonces lo que acabe ya está visto. Va en la misma orden porque son las mismas sesiones.
- Los terminales de los shells siguen como estaban: de todos se hacen fotogramas.

### 4. El terminal de una sesión

Es uno más: su número sale del mismo contador (si la interfaz ha usado ese sin pedirlo, vale el siguiente), y se le escribe, se mueve, se lee y se redimensiona con las órdenes de siempre. Se abre por el mismo sitio que un shell, con el mismo turno, los mismos ajustes y el mismo tema. Cambian tres cosas: lo que se lanza, que **al cerrarlo muere con todo lo que haya lanzado**, y que **no se graba nunca**, aunque los ajustes lo pidan.

**`Command::Close` se niega con él.** Cerrarlo mata al agente en el acto, y antes hay que pedirle que salga: para eso está `Stop`. Como el panel de una sesión es un panel de terminal, al cerrarse mandaría esa orden.

### 5. El entorno

El que recibe el núcleo se limpia una vez, al arrancar (`src/env.rs`), y vale para todo: los shells, los agentes, git y la orden de preparación.

| Qué se quita | Cuándo |
|---|---|
| Las de otro terminal, con `OSC7577_TOKEN` y `PROGRAM_RESUME_TOKEN` | Siempre |
| Las que las definiciones de Claude Code, Codex y opencode dicen que ponen, las de los tres juntas. Un test falla si una definición cambia y esta lista no | Siempre |
| `NO_COLOR=1`, los tres `…PAGER=cat`, `GIT_EDITOR` a `true` o `false`, `GIT_SEQUENCE_EDITOR=false`, `GIT_TERMINAL_PROMPT=0` y otras cuatro (nota 0015, «paquete P35», punto 7) | Solo si la app se abrió desde un agente, y solo con ese valor: con otro las ha puesto el usuario |
| Las que empiezan por `CLAUDE_CODE_`, `CLAUDE_AGENT_` y `CLAUDE_PREVIEW_`, como hace `agent-smoke`, menos `CLAUDE_CODE_USE_…` | Solo si la app se abrió desde Claude Code |
| `NoDefaultCurrentDirectoryInExePath=1`, `USE_LOCAL_OAUTH`, `USE_STAGING_OAUTH`, `MCP_CONNECTION_NONBLOCKING` y `MCP_SERVER_CONNECTION_BATCH_SIZE` | Lo mismo |

- **Que se abrió desde un agente** lo dicen `CLAUDECODE`, `CODEX_CI` u `OPENCODE`.
- **De las otras cuatro** (`DEBIAN_FRONTEND`, `CARGO_TERM_PROGRESS_WHEN`, `PIP_NO_INPUT` y `PIP_PROGRESS_BAR`) no se ha leído qué valor les ponen, y se quitan con cualquiera.
- **Las cinco de la última fila** están en el shell de una sesión de la app de escritorio de Claude *[mirados los nombres]*. Con la primera, `cmd` no encuentra los programas de la carpeta en la que está; las de OAuth, por su nombre, cambian de dónde se inicia sesión *[deducido]*; las otras dos son de cómo arranca aquella sesión.
- **`CLAUDE_CODE_USE_…` se queda** porque dice con qué proveedor entra el usuario: sin ella, el agente le pediría iniciar sesión.
- **Se quedan también** `CLAUDE_CONFIG_DIR`, las `ANTHROPIC_…`, `AGENT`, `CODEX_SANDBOX…` y el idioma que pone Codex, que entiende las tildes.

### 6. Reanudar al abrir

Lo manda la interfaz, con `Restore`, y el núcleo mira el ajuste. No lo hace solo al arrancar por dos motivos: todavía no sabe qué tamaño dar a los terminales, y con el selector de pantalla principal delante (P47) no tiene que arrancar nadie. **Solo cuenta la primera vez**, o abrir otra ventana relanzaría lo que no arrancó.

El tamaño con el que nacen es uno para todas (`SetSize`), porque `tg-sessions` no le dice a quien abre el terminal de qué sesión es. El de cada una lo corrige su vista con `Resize`.

### 7. Al cerrar

| Orden | Qué | Cuánto como mucho |
|---|---|---|
| 1 | Deja de salir la foto | |
| 2 | A la vez: se les pide a los agentes que salgan y se cierran sus terminales, y se guardan las disposiciones | 10 s; el disco, 5 |
| 3 | Se sueltan las tareas | 5 s |
| 4 | Se suelta el anfitrión, que cierra los shells y lo que quede | 20 s |

**Son 35 segundos en el peor caso** *[deducido: 10 + 5 + 20]*, y `tg-app` espera 40. Con tres agentes en reposo son 0,43 s, y con diez, lo mismo *[medido]*: los 400 ms que hay entre los dos Ctrl+C.

- **La foto se para antes que nada** porque a un agente que trabaja se le corta el trabajo, puede contar entonces que ha terminado, y P48 avisaría de ello.
- **La cifra la da `tg_core::MAX_CLOSE`**, que es la suma de los plazos, y `tg-app` le añade cinco segundos: si uno cambia, no acaba antes que el núcleo. Lo que tarda el anfitrión está repetido a mano, porque `tg-term` no lo publica. Un test falla si el total deja de ser 35.
- **Los 10 segundos** son los 3 que dan las definiciones para salir y de sobra para matar al que no hace caso. Un test falla si una definición pide más de la mitad.
- **Si se agotan, ningún agente se queda sin cerrar**: su terminal sigue en el anfitrión, que lo cierra en el paso 4. Lo que se pierde es que otra app se pueda quedar las sesiones antes de que acabe este proceso, y es a propósito: lanzaría un segundo agente en la misma conversación.
- **Si `tg-app` se cansa de esperar**, o el proceso muere, en Windows los agentes mueren con él. En Linux y macOS puede escaparse lo que hayan lanzado (`crates/core/tg-pty/src/spec.rs`, `KillTree`).
- **Los shells se cierran después y no a la vez**, como hasta ahora: el que se cierra le dice a su panel que ha acabado, y no conviene que lo haga con la ventana todavía ahí.

### 8. Una app con sus propias carpetas

`CoreConfig` lleva dónde van las sesiones y dónde las carpetas de trabajo. Lo segundo es un `WorktreesRoot`: `UnlessSet`, si los ajustes no dicen otra, o `Always`, digan lo que digan. Con `--data`, `tg-app` pone el segundo: con la raíz del usuario vería las carpetas de sus sesiones, no sabría de quién son y ofrecería quitarlas. A la interfaz le llegan los ajustes del archivo, sin tocar.

### 9. La pantalla principal

`SaveMainSurface` apunta la que elige el usuario y `LoadMainSurface` la pregunta; contesta `MainSurfaceLoaded`, con `None` si no ha elegido ninguna. Va a `main-surface.json`, junto a `surface.json` y con el mismo código. Se guarda cuál, y no solo que ha elegido: ocupa lo mismo y P47 puede necesitarlo.

### 10. Lo que no se lee

De cada sesión que se enseña hay un `Opened` o un `Updated` como mucho, por muchas veces que se relance; si se dejó de leer con una pantalla ya leída, queda además lo último que contó ese terminal. De todas, una foto; y las respuestas siguen con su tope de 256. Un test deja sin leer a un suscriptor con diez sesiones y con cincuenta, que cambian de estado cuarenta veces cada una y se enseñan y se tapan veinte, y una se relanza otras quince: quedan los ajustes, una foto, una pantalla por sesión y una respuesta por cada cosa que se pidió.

### 11. Lo que tienen que saber los demás

- **P42.** `CoreConfig::env` con `Cast::env` y git detrás; `tests/sesiones/studio.rs` lo monta. Se le escribe a un agente por su terminal, que está en la foto, aunque no se enseñe.
- **P44.** Al nacer manda `Load`. Los botones salen de `SessionInfo::can`, y para quitar, `Safe`, enseñar `losses.iter()` y devolver la misma lista en `Discard`. Hay que decir `restore_skipped`, `problem`, `Opening::NotResumed` y `Access::OtherApp`. Una carpeta que se está quitando sale un momento de `leftovers`, y vuelve si no se pudo.
- **P45.**
  - Al medir la zona, `SetSize`; después, `Restore`. Con cada cambio de qué paneles se ven, o de la ventana delante, `Show` con **todas**.
  - El panel de una sesión no manda `Open` ni, al soltarse, `Close`. Puede recibir varios `Opened`: uno cada vez que se vuelve a enseñar.
  - Al reanudar cambia su terminal: llega la foto con el nuevo y después su `Opened`, sin pedir nada.
  - Si `Lost` llega, puede faltar una respuesta, nunca la foto.
- **P46.** `LookAt` con cada carpeta que se elija, y solo cuenta la respuesta de la que siga puesta. Si entre enseñar la orden de preparación y crear cambian los ajustes, se ejecuta la nueva. Los argumentos de más están en `Event::Settings`. `Prepared::output` va tal cual, con sus secuencias de escape. Con un error de `Request::LoadSessions` se deja de esperar lo que se hubiera pedido (punto 1). Que git no se fía de la carpeta se distingue con `FolderInfo::problem` y `GitErrorKind`.
- **P47.** A quien viene del hito 1 `LoadMainSurface` le contesta `None`: el selector le sale una vez. Lo elegido se apunta, y para que se vea hace falta además lo de siempre (`SaveSurface`).
- **P48.** Se compara cada foto con la anterior: una espera nueva es otra fase, o la misma con otro `since`. Al pulsar un aviso, `Show` con esa sesión y `in_front`. Los terminales de los agentes traen también avisos (OSC 9 y 777) en su `Updated`: los escribe el agente, así que ni se guardan ni se registran.
- **P50.** Lo que cuesta pintar una sesión, y si al apagar el equipo los agentes mueren antes que la app.

### 12. Límites

- **`Show` y `SetSize` son de toda la app.** Con dos ventanas, la última que hable tapa lo que enseña la otra. Hoy hay una.
- **`Command::Open` sí lleva un programa y sus argumentos**, en `OpenTerminal::shell`, y no se comprueba que sea uno de los de `Event::Shells`: se ejecuta el que se dé. Es del hito 1, y aquí no se ha tocado.
- **De las que pone un agente quedan algunas** aunque la app se abra desde él: `API_TIMEOUT_MS`, `DISABLE_AUTOUPDATER`, `NODE_USE_SYSTEM_CA` y `ANTHROPIC_BASE_URL`. Pueden ser ajustes del usuario, y heredarlas no estropea la sesión; con la segunda, el agente no se actualiza. Las que se añadan en otra versión no se conocen.
- **Quien abra Termigod desde Claude Code pierde sus propios ajustes `CLAUDE_CODE_…`**, menos los del proveedor: por el nombre no se distinguen de los que le pone la app de escritorio a sus sesiones. Y quien lo abra desde cualquier agente, un `NO_COLOR=1` o un `PAGER=cat` suyos.
- **De una sesión tapada se pierden los avisos que no se hubieran leído** al taparla. En qué está no se pierde: lo dice la foto.
- **Entre que se tapa y se vuelve a enseñar** hay un ir y venir al terminal, que son milisegundos: quien no quiera un parpadeo deja puesta la pantalla que tenía hasta que llegue la nueva.
- **Una lista de lo que se perdería muy larga** se copia para cada suscriptor.
- **Dos suscriptores son dos fotogramas** de cada terminal, como con los shells: `tg-app` tiene dos, y uno no los usa.

### 13. Medido, y sin comprobar

En Windows, con otro agente compilando a la vez:

- **Los tests**: `cargo nextest run -p tg-core`, 101, en unos 5 s. Son nuevos 39: 22 con un anfitrión y un mundo de mentira (`src/tests/agents.rs`), seis con git, un terminal y `fake-agent` de verdad (`tests/sesiones/`) y once de cada pieza. El que más tarda, unos 4,4 s, espera los tres segundos que tiene un agente para salir. Pasan ocho veces seguidas de 64 en 64, y tres con 24 bucles de CPU.
- **Casi todos se escribieron después que el código que miran**, o a la vez. Para compensarlo, 58 cambios a propósito en una copia, de uno en uno: 49 se notaron la primera vez que se probaron. De los otros nueve, seis llevaron a un test nuevo o a afinar uno, y con él se notan. Los tres que quedan: el error de que una definición de las que trae Termigod esté mal, que no puede pasar; mandar la foto y enganchar las pantallas al revés, que da lo mismo porque engancharlas va en otra tarea; y mirar las respuestas antes que la foto, que el runtime de un hilo no llega a cruzar en ningún test.
- **Otro agente lo revisó** y encontró cuatro más que no notaba ningún test: que archivar una sesión solo la pare, que al reanudar se empiece siempre otra conversación, que se siga siempre la anterior, y esperar un minuto a los agentes al cerrar. Ahora se notan. De lo que se arregló con esa revisión se probaron doce: once se notaron a la primera, y el otro al afinar un test.
- **Un test fallaba solo**, seis veces de cerca de 400: lo que cuenta un agente podía adelantar a la orden de enseñarlo. Corregido, pasa 1.500 seguidas.
- **Volver a abrir la app**: la lista llega en 1 ms con tres sesiones y en 5 con diez, y todas están en marcha en 0,38 y 0,60 s, con `fake-agent`. Con los de verdad, lo que tarden ellos.
- **Clippy** pasa para `x86_64-unknown-linux-gnu` y `aarch64-apple-darwin` con la receta de la nota 0003 (paquete P15), sin bajar nada, en `tg-core`. Los crates con interfaz no se han podido mirar así. **Allí no se ha ejecutado nada**: falta el CI.
- **Ningún agente de verdad** ha pasado por aquí, y no se ha abierto ninguna ventana.
- Los programas de estas medidas eran de usar y tirar.

## Decisiones (2026-12-27), paquete P42

La batería de las sesiones, en `crates/core/tg-core/tests/sesiones/` (`docs/plan-hito-2.md`, P42): los criterios 1, 2, 4 y 8 del hito, sin interfaz y con `fake-agent` haciendo de los agentes. Lo decidió un agente por delegación del usuario.

### 1. Qué prueba cada guion

| Guion del plan | Prueba |
|---|---|
| Tres a la vez, en tres worktrees | `tres_a_la_vez_cada_una_en_su_carpeta_y_con_lo_suyo`. Se piden seguidas y con el mismo nombre, a cada una se le escribe otra cosa, y al parar una las otras siguen |
| Matar el núcleo desde fuera y arrancar otro | `matar_la_app_y_abrir_otra_las_restaura_donde_estaban` |
| Trabaja, pide permiso, sigue, termina, sale | `los_estados_de_un_turno_llegan_en_orden_hasta_que_sale`, con los tres agentes y todas las fotos que llegan. Con la ventana delante estaba ya en `una_tarea_entera` (P41) |
| Sale de golpe trabajando | `una_que_se_cae_trabajando_da_su_codigo_y_se_puede_seguir` |
| No cuenta nada | `una_que_no_cuenta_nada_sale_sin_estado_y_funciona` |
| No hace caso de Ctrl+C | Al pararla, `a_una_que_no_hace_caso_de_ctrl_c_se_la_para_igual`. Al cerrar la app, `al_cerrar_la_app_no_queda_ningun_agente` (P41), que ahora mira también que no se pase de `MAX_CLOSE` |
| Lanza hijos y nietos | `no_queda_nada_de_lo_que_lanzo_un_agente`: parándolo, y cuando sale él solo y los deja. Al cerrar la app, la misma de P41 |
| Reanudar sin conversación | `si_no_hay_conversacion_que_seguir_empieza_otra_y_se_dice` y `matar_la_app_sin_haberles_escrito_nada_y_abrir_otra` (punto 3) |
| 100 MiB de salida en una mientras otra pide permiso | `el_aviso_de_una_no_espera_a_otra_que_escribe_sin_parar`. Escribe 1.000, y no se espera a que pasen (punto 5) |
| Archivos trampa | Todas las de `tests/sesiones/` (punto 4) |

### 2. Matar la app de verdad

La app es otro proceso: el mismo binario de tests, al que se le pide una sola prueba (`tests/sesiones/app.rs`). Crea tres sesiones en tres worktrees, las deja trabajando, pidiendo permiso y con el turno acabado, espera a que eso esté en `sessions.json`, y se la mata. Un estado se ve antes de guardarse, y al lanzar un agente se guarda que no ha trabajado: si la mataran en ese hueco, la siguiente empezaría otra conversación. En la app de verdad el hueco también está. Dura lo que se tarda en escribir el archivo, y para perder algo el agente tendría que haber trabajado en ese rato. Otra, con las mismas carpetas, las encuentra a las tres paradas, en su carpeta y en su rama. No relanza ninguna hasta que se le pide, y entonces cada agente recibe los argumentos de seguir y abre la conversación que tenía.

| Qué queda vivo | Windows | Linux | macOS |
|---|---|---|---|
| El agente | Nada | Nada, haga caso o no de SIGHUP | Nada, si hace caso de SIGHUP |
| Lo que lanzó sin soltarlo | Nada | Nada, si hace caso de SIGHUP | Lo mismo |
| Lo que lanzó en segundo plano | Nada: no puede soltarse | Sigue vivo | Sigue vivo |

Es lo que dice `KillTree` (`crates/core/tg-pty/src/spec.rs`). Lo de Windows está *[medido]*; lo de Linux y macOS lo comprueban las pruebas, y **falta el CI**. A un agente que no haga caso de SIGHUP lo miran los tests de `tg-pty`.

- **No se apunta el número de proceso de los agentes**, que era lo que quedaba por decidir (nota 0016, «Límites», y el plan, «Riesgos»). En Linux el sistema mata siempre al agente, y en macOS solo se quedaría uno que no haga caso de SIGHUP, que de los de verdad no se sabe. Lo que sí queda, lo que lanzó en segundo plano, no lo diría ese número. Si P50 ve que alguno se queda, se hace, con la versión 2 del archivo.
- **Lo que queda no impide abrir otra app**: no tiene cogidas ni las sesiones ni las carpetas. Pero sigue en la suya, y Termigod no lo sabe.
- **En Windows salió un fallo**: a la app se la puede matar mientras nace un programa, y se quedaba parado para siempre. Está arreglado en `tg-pty`, primero para los agentes y, en otro cambio del mismo día, para git y los shells (nota 0003, «Decisiones (2026-12-27)», «nacer dentro del job» y «un programa sin terminal también nace dentro del job»). El proceso que hace de app va en un `tg_pty::Program` para que lo que deje en marcha muera al acabar la prueba.

### 3. Sin conversación que seguir

| Caso | Qué hace | Qué se dice |
|---|---|---|
| No llegó a trabajar, y se paró o se cerró bien | Empieza otra | `Opening::New`: no se ha perdido nada |
| Trabajó en una carpeta que eligió el usuario, y el agente solo sabe seguir la última (Codex y opencode) | Empieza otra | `Opening::NotResumed` |
| Mataron la app antes de escribirle nada, Codex u opencode | Se le pide seguir, y empieza otra él solo | Lo dice el agente. Termigod no lo sabe: `Opening::Resumed` |
| Lo mismo, Claude Code | Dice que no la hay y acaba con el código 1. Al reanudarla, la busca por su identificador, y tampoco. Hay que pedir una nueva | La fase, y su terminal |

**La última fila no cumple lo que pide el plan**, «empieza otra, y se dice». No se ha cambiado: que `claude --continue` acabe si no hay ninguna es lo que se ha supuesto, porque su documentación no lo dice (nota 0015, «paquete P37», punto 3), y empezar otra cuando algo falla puede dejar atrás una que sí existe. Lo contesta P50. **P44 tiene que ofrecer las dos cosas**, seguir y empezar una nueva, en una sesión que ha acabado mal.

### 4. Los archivos trampa

La carpeta de usuario de mentira tiene lo que guardan ahí los tres agentes, y el repositorio y la carpeta sin worktree en la que trabajan las demás sesiones, lo que un proyecto puede traer para ellos (`tests/sesiones/traps.rs`). Al acabar cada prueba de `tests/sesiones/`, también las de P41 y las de matar la app, se mira la carpeta entera: que nada haya cambiado, ni de contenido ni de fecha, que no falte nada y que no haya aparecido nada. No hay una prueba aparte que lo ejecute todo otra vez. Los worktrees no se miran así, porque en ellos trabajan los agentes y las propias pruebas: un archivo de más lo notan las tres que cuentan los cambios de git, `una_tarea_entera`, `una_carpeta_sin_sesion_tambien_se_quita_preguntando` y `una_que_no_cuenta_nada_sale_sin_estado_y_funciona` *[medido]*. Que no se **leen** no lo ve ninguna.

### 5. Cómo están escritas

- **Ninguna compara un tiempo con un número pequeño.** La única que mira el reloj comprueba que cerrar no pasa de los 35 segundos de `MAX_CLOSE`, y tarda cuatro. Donde un agente puede no salir a tiempo con la máquina a tope no se comprueba su código.
- **De la salida grande no se espera a que pasen los 100 MiB**: con 24 bucles de CPU tardaron más de un minuto. Se escriben 1.000 para que no acaben antes que el aviso, y se mira que después sigue escribiendo. **Lo que prueba es eso**, que el aviso llega mientras la otra escribe, con un minuto de tope, y no cuánto tarda: con el hilo del núcleo parado tres segundos por cada cosa que le llega de un terminal, también pasa *[medido]*.
- **Cada prueba repasa todas las fotos que ha recibido**, y no solo la última: así se ve el orden de los estados.
- **Cada prueba estrena su carpeta.** Se llamaba como su número de proceso, y si ya estaba valía. Windows los repite, y a la que matan deja la suya: una de sesiones falló así una vez, al empezar *[medido]*, y otra que lo parecía, sin el mensaje guardado. Vale para todas las de `tg-core` que usan `tests/programas/support.rs`, también con `cargo test`, que las ejecuta todas en un proceso.

### 6. Medido, y sin comprobar

En Windows, con otros agentes compilando a la vez:

- **Son 12 pruebas nuevas**, 113 en `tg-core`. `cargo nextest run -p tg-core` tarda unos 6 s. Sola, la que más, 3,5 s: los tres segundos que tiene un agente para salir.
- **Las de `tests/sesiones/` pasan 73 veces seguidas** sin más carga que la de los demás, y doce más tras la revisión, con `cargo test`. Con 24 bucles de CPU pasan de tardar 5 s a entre 40 y 120. Así fallan algunas veces por el plazo de un minuto o por los dos de cargo-nextest, también las que ya estaban en P41: lo que tarda es lanzar git.
- **Con 22 cambios a propósito** en una copia, de uno en uno, se notan los 22: 20 con las pruebas de la batería; otro, relanzar las sesiones sin que nadie lo pida, después de afinar una; y que el job no mate al cerrarse solo lo nota la de `tg-pty`, porque a `fake-agent` lo mata también el cierre de su consola. Tras la revisión, dos más: que Termigod escriba en la carpeta sin worktree de una sesión lo notan siete; y con un segundo de espera delante de cada guardado, las dos de matar la app pasan, que antes fallaban.
- **Clippy** pasa para `x86_64-unknown-linux-gnu` y `aarch64-apple-darwin` con la receta de la nota 0003 (paquete P15), sin bajar nada, en `tg-core` y en `tg-pty`.
- **Sin comprobar**: nada se ha ejecutado en Linux ni en macOS, y ningún agente de verdad ha pasado por aquí.
