# 0010 — La fachada del núcleo: `CoreHandle`, órdenes y eventos

- **Fecha:** 2026-12-24, corregida el 2026-12-25 con lo que encontró su revisión
- **Estado:** decidida el 2026-12-24 por un agente, por delegación del usuario; ver «Decisiones (2026-12-24)» y, lo que cambió con la revisión, «Decisiones (2026-12-25)». Es el paquete P18 de `docs/plan-hito-1.md` (líneas 256 a 261). El crate `crates/core/tg-core` está escrito; todavía no lo usa nadie: lo usará `tg-app` con las vistas (P21 a P24).
- **Código citado:** `tg-core`, el que llega con esta nota, por archivo; los números de línea de los documentos son del commit `4997592`.
- **Medido con:** Windows 11 x64 (10.0.26100), 24 hilos de CPU, Rust 1.100.1, tokio 1.55.0, libghostty-vt 1.0.2 y el par de ConPTY 1.25.261109001, el 2026-12-24. **En Linux y macOS no se ha ejecutado nada**: solo se sabe que compila y pasa clippy.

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

**El entorno** es el de la app con `TERM=xterm-256color` y `COLORTERM=truecolor`, y sin las cinco variables que deja puestas otro terminal (`TERM_PROGRAM`, `TERM_PROGRAM_VERSION`, `VTE_VERSION`, `WT_SESSION` y `WT_PROFILE_ID`): si la app se abre desde Windows Terminal, un programa creería que está en él. No se pone un `TERM_PROGRAM` propio, porque ningún programa lo conoce. Si no hay idioma, `LC_CTYPE=UTF-8` en macOS y `LANG=C.UTF-8` en Linux *[deducido, sin comprobar en ninguno de los dos]*.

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

Con dos terminales abiertos y sus programas parados, todo son 2,6 ms. En el peor caso, con el disco sin contestar y un programa que no se deja matar, 30 segundos *[deducido: 5 + 5 + 20]*. **Quien acabe el proceso sin esperar a `Stopped` puede dejar una sesión viva o una disposición sin guardar.** `Stopped` llega también si el hilo del núcleo entra en pánico.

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
