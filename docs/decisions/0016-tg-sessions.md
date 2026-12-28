# 0016 — `tg-sessions`: el gestor de las sesiones de agentes

- **Fecha:** 2026-12-27
- **Estado:** decidida el 2026-12-27 por un agente, por delegación del usuario; ver «Decisiones (2026-12-27), paquete P40». Es el paquete P40 de `docs/plan-hito-2.md` (líneas 336 a 350). El crate `crates/core/tg-sessions` está escrito, y lo usa `tg-core` desde P41 (nota 0010, última sección).
- **Medido con:** Windows 11 x64 (10.0.26100), Rust 1.100.1 y git 2.55.0.windows.5, el 2026-12-27. **En Linux y macOS no se ha ejecutado nada**, y ningún agente de verdad ha pasado por aquí.

## Resumen

- **Une lo que ya había**: los worktrees (nota 0019), git (0018), los agentes (0015), los terminales (0009) y guardar en el disco (0008).
- **Lo que pasa se publica entero**, como una foto. No hay eventos sueltos: quien lee tarde ve lo último.
- **Una sesión se apunta antes de hacer nada**, y si la app muere a medias, lo que quede sin dueño se dice y no se borra.
- **Nada se relanza solo** con la app abierta. Al abrirla se reanuda lo que estaba en marcha, de una en una, y si la app muere dos veces seguidas nada más hacerlo, a la tercera no.
- **Nunca hay dos agentes en la misma conversación**, ni con dos apps abiertas.
- **Nunca se abren los archivos de una carpeta mientras algo trabaje en ella.**

## Decisiones (2026-12-27), paquete P40

Lo de esta nota lo decidió un agente por delegación del usuario; si no está de acuerdo, se cambia.

### 1. Las piezas

| Archivo de `src/` | Qué hace |
|---|---|
| `api.rs`, `error.rs` | Lo que se pide, la foto y los errores |
| `outside.rs` | Los dos traits, `Terminals` y `Outside`, y el `Outside` de verdad |
| `record.rs` | Lo que se guarda, y quién puede guardarlo |
| `registry.rs` | Lo que se sabe de cada sesión y qué cambia con cada cosa que pasa. Sin tareas, sin disco y sin reloj |
| `manager.rs` | Lo que se le puede pedir, guardar, las dos apps, reanudar todas y cerrar |
| `create.rs`, `launch.rs`, `looks.rs` | Crear y quitar; lanzar, seguir y parar; mirar git |
| `cut.rs` | Dejar algo a medias, y por qué |

- **Dos traits nuevos, y ninguno cambia uno que hubiera.** `Terminals` (abrir, pulsar una tecla y cerrar) lo cumple `tg-core`, que es quien sabe el tamaño, el tema y el número que ve la interfaz. `Outside` es todo lo que bloquea o no se repite: git, los worktrees, buscar un agente, la hora y el azar. Con los dos de mentira se prueba lo que de verdad no se puede provocar.
- **Lo que hay que guardar, lo que se enseña y lo que toca mirar con git se deduce del estado** después de cada cambio. Nadie llama a «guardar», así que no se puede olvidar.
- **Lo que se pide cuenta desde que se llama**, y no desde que se espera su futuro: crear una sesión y ponerse a mirarla justo después van en ese orden. Dejar de esperarlo no deshace nada.
- **La foto se lee con un tipo propio, `Watch`**, y no con el `watch::Receiver` de tokio: quien tuviera cogido lo que da `borrow()` y llamara al gestor se quedaría parado para siempre.

### 2. Qué se guarda

`sessions.json`, con `tg_settings::store`, en la carpeta `sessions`, junto a la de las grabaciones (en Windows, `%LOCALAPPDATA%\Termigod\sessions`):

| Campo | Qué dice |
|---|---|
| `version` | `Version<1, 1>`, el primero |
| `restore_attempts` | Cuántas veces seguidas se han reanudado al abrir sin que la app durase después (punto 5) |
| `worktrees` | Cada repositorio y cada raíz en la que se ha hecho un worktree suyo: ahí se buscan los que se queden sin sesión, y así se sabe en cuál está cada uno si se cambia en los ajustes. Si la de los ajustes lleva por un enlace van las dos, ella y la de verdad |
| `id`, `agent`, `name`, `archived` | De cada sesión |
| `folder` | Dónde trabaja, sin enlaces, nombres cortos ni otras mayúsculas. `null`: se estaba haciendo su worktree |
| `repository` | La carpeta principal de su repositorio, o `null` sin git |
| `worktree` | `null` en una carpeta del usuario. Si no, su última rama y la rama de la que salió |
| `launch` | La conversación, si trabajó en ella (`true`, `false` o `null`, que es que no se sabe) y si está en marcha |

- **Nada de lo que escribe el agente**: ni su título, ni sus mensajes, ni en qué está. Un test lanza un programa que mete una palabra en el título, la carpeta, los avisos, la pantalla y los cuatro textos de sus informes, y la busca en el disco y en la foto.
- **`launch` se cambia entero y vuelve entero.** Si al reanudar no se abre el terminal, o el usuario para al agente mientras nace, queda lo de la vez anterior: con el identificador nuevo guardado, la conversación de antes se habría perdido. La excepción es que al que se para le haya dado tiempo a trabajar: entonces vale su conversación.
- **La carpeta se guarda escrita siempre igual**, y con ella se lanza el agente. Así se nota que dos sesiones trabajan en la misma aunque el usuario la escriba de otra forma: si no, la primera se reanudaría con la última conversación de la carpeta, que puede ser la de la otra. Una de red se queda como la escribió, porque `cmd` no trabaja en `\\servidor\carpeta`.
- **Con el agente vivo no se escribe que no ha trabajado**, sino que no se sabe: si la app muere antes de apuntar que sí, se perdería la conversación sin decirlo.
- **Los campos de más se rechazan.** Uno nuevo pide la versión 2, y así una app más antigua no lo pierde al guardar encima.
- **Una ruta que no es texto se rechaza al crear**: `serde` no la sabe escribir, y con una así no se podría guardar ninguna sesión.
- **El número de una sesión son los milisegundos desde 1970**, y no un contador guardado: si se perdiera el archivo volvería a empezar, y el panel de una disposición antigua enseñaría la sesión de otro.
- **`worktrees` no se vacía nunca solo.** Es una línea por repositorio, y quitarla porque la lista salga vacía se equivoca si el disco está sin conectar o si se cambió la raíz.

### 3. Crear, y qué pasa si la app muere

1. Se mira la carpeta y se busca el agente. Todavía no hay nada que deshacer.
2. **Se apunta.** Si no se puede guardar, no se crea.
3. Se hace el worktree, con la orden de preparación.
4. Se apuntan la carpeta y la conversación.
5. Se abre el terminal.

| Muere en | Al volver |
|---|---|
| 1 | Nada |
| 2 o 3 | La sesión, como «se quedó a medias», y solo se puede quitar. Si la carpeta llegó a hacerse sale en `leftovers`. **No se borra nada** |
| 4 en adelante | La sesión, con su carpeta. Se reanuda, y si no trabajó empieza de cero |

- **Si un paso falla, se deshace quitando el worktree por el camino de siempre**, que mira qué se perdería y se niega. Entonces la sesión se queda, parada, con su error, y la quita el usuario. Vale también si ha llegado a escribir la orden de preparación: no hace falta otra regla.
- **Que el usuario la pare no es lo mismo que cerrar la app.** Lo primero se deshace; lo segundo no: si ya hay carpeta, se queda y se lanza la próxima vez. *Límite*: la orden de preparación que se cortó no se repite.
- **Mientras se abre el terminal no se corta**: sin la respuesta no se sabe si el agente ha nacido. Se espera, se cierra y se deshace.
- **No se busca un agente** en la carpeta de la sesión, en su repositorio, en el principal ni en las raíces de los worktrees, la de ahora y las de antes. Si git no dice de qué repositorio es, porque no está o porque no se fía, tampoco en ninguna carpeta de más arriba que tenga un `.git`. Sin git se puede trabajar en una carpeta; lo que no se puede es pedir un worktree.

### 4. Seguir a un agente y volver a lanzarlo

- **El estado, uno a uno.** Después de cada informe se calculan la fase, la hora y la cola: si en la misma lectura vienen una espera, un «trabajando» y otra espera, la segunda es nueva, y P48 tiene que avisar.
- **«Desde cuándo» no cambia porque el usuario la vea**: la que acabó a las 14:32 está inactiva desde las 14:32.
- **Cuando acaba, su terminal se queda abierto** hasta que se reanude, se archive, se quite o se cierre la app: ahí está lo último que dijo. Al reanudar se cierra justo antes de abrir el otro, y se espera a que no quede nada.
- **Si se reanuda mientras el de antes todavía se cierra**, que puede pasar cuando falla el terminal, lo que cuente ese es de su conversación y no de la nueva, y que acabe no quiere decir que acabe el nuevo.
- **A lo último que escribió se le espera un segundo**, porque con un hijo suyo en el terminal el final de la salida no llega.
- **Si no encuentra la última conversación de la carpeta** (acaba él solo, mal y sin haber trabajado), la vez siguiente se prueba por el identificador. No se guarda: al volver a abrir la app se empieza por la última.
- **El que muere en menos de 5 segundos deja de constar en marcha en el acto**: no se reanuda sin fin. **El que duró más, 5 segundos después**, si la app sigue: al apagar el equipo, Windows puede matar a los agentes un momento antes que a la app, y todas las sesiones volverían paradas *[deducido; lo mira P50]*. El precio: si el usuario sale del agente y cierra la app en ese rato, al volver se reanuda.

### 5. Reanudarlas al abrir

- **De una en una**, y si una no arranca en 10 segundos se pasa a la siguiente sin cortarla. Las que esperan salen «lanzándose», y pararlas las saca de la cola en el acto.
- **Si falta la carpeta, el disco o el agente se dice**, no se hace otra carpeta, y sigue constando en marcha: la próxima vez se vuelve a intentar.
- **Si la app muere dos veces seguidas nada más reanudarlas, a la tercera no reanuda ninguna** y lo dice (`restore_skipped`). La que la tumbe puede ser una de ellas, y sin esto la app no se podría abrir. La cuenta se guarda antes de lanzar la primera, y vuelve a cero a los 30 segundos o al cerrar bien. Esa tercera vez dejan de constar en marcha: las reanuda el usuario.
- **Quien decide si se reanudan es quien llama**: `restore_all` no mira el ajuste `sessions.resume_on_start`.

### 6. Dos apps a la vez

- **La primera se queda con las sesiones**, con un archivo bloqueado, `owner`, que suelta el sistema si muere. La segunda las enseña, las vuelve a leer cada 5 segundos y no puede hacer nada con ellas.
- **Si la primera se cierra, la segunda se las queda y no las reanuda sola**: quien cierra una ventana no espera que en otra arranquen cinco agentes. La excepción son los primeros 15 segundos, que es cerrar y volver a abrir deprisa.
- **Solo se suelta al acabar de cerrarlas todas.** Si `tg-core` se cansa de esperar, puede quedar algún agente vivo, y otra app lo lanzaría por segunda vez en la misma conversación: el archivo sigue bloqueado hasta que muere el proceso.
- **Donde no se pueda bloquear un archivo**, como en alguna carpeta de red, cada app se cree la dueña. Si no, ahí no habría sesiones.

### 7. Parar, archivar, quitar y cerrar

- **Parar** da los pasos de la definición, los deja en cuanto el agente sale, y cierra el terminal siempre, que es lo que mata a todo lo que lanzó. Que no hay que reanudarla se apunta antes.
- **Quitar pregunta sin cerrar el terminal**: que se perdería algo es lo normal, porque `node_modules` cuenta, y si el usuario dice que no, ahí sigue la última respuesta. Se cierra antes si ha dicho que sí o si queda algo vivo en él; y si otro programa tiene abierta la carpeta, se cierra y se prueba otra vez, porque puede ser algo que lanzó el agente y se soltó.
- **Si el terminal no se deja cerrar**, depende del error. Si es que ya no existe, se da por acabado. Con otro sigue cerrándose, porque algo no se ha dejado matar, y hasta que lo diga no se suelta la carpeta ni se lanza otro agente: `tg-term` tarda como mucho unos 20 segundos.
- **Se puede quitar solo la sesión** (`Removal::KeepFolder`), y su carpeta pasa a `leftovers`. Sin eso, una con el repositorio movido no se podría quitar nunca.
- **Si se cambia la raíz de los worktrees en los ajustes**, los que había se siguen protegiendo y quitando en la suya, que es una de las que hay guardadas.
- **No se quita una carpeta en la que quede algo vivo de otra sesión**, tampoco si trabaja en una de dentro. Casi siempre lo dice también su `InUse`; no lo hay si git no contestaba cuando se lanzó.
- **Quitar espera a que acabe el `git status` de la propia app**: Windows no dejaría borrar la carpeta, y se le diría al usuario que cierre un programa que es el nuestro.
- **Al cerrar la app** se cierran todas a la vez y siguen constando en marcha.

### 8. Cuándo se le pregunta a git

- **Por copia de trabajo y no por sesión.** Si dos están en la misma, «algo trabaja» se mira en las dos, y lo que se ve vale para las dos.
- **«Algo trabaja» se mira también en las que tienen la carpeta dentro de esa copia, o la copia dentro de su carpeta**, se sepa o no en cuál están. Un agente puede crear el repositorio después de lanzarse, git puede no contestar justo al preguntarle, y Claude Code hace worktrees dentro del suyo. *El precio*: mientras trabaje un agente lanzado en una carpeta de encima, como la del usuario, los cambios de lo que hay debajo no se ponen al día solos ni a mano.
- **Si git falla al preguntar de qué copia es una carpeta no se supone ninguna.** Se dice en la sesión, y se vuelve a preguntar cada vez que cambia de fase y a mano. Sin git instalado, eso se ve en todas.
- **La rama y el adelanto**, al abrir, con cada cambio de fase y a mano. **Los cambios sin guardar**, al abrir, cuando deja de haber algo trabajando y a mano.
- **Una carpeta está libre** si cada agente vivo ha contado algo y nada suyo trabaja, y si de cada uno que ha acabado no queda nada en su terminal. Una que se está lanzando está ocupada. Se comprueba otra vez justo antes de lanzar git, con el cupo ya cogido.
- **A mano, además, con un agente que no cuenta en qué está**: no se sabe si trabaja, y el usuario lo está viendo. Con algo trabajando, ni a mano: se queda para cuando acabe.
- *Límite*: entre lanzar `git status` y que acabe, unos 30 ms (nota 0018), el agente puede ponerse a trabajar.

### 9. Los hilos

Los pone el runtime de quien lo use, y el gestor pone los cupos: cuatro para buscar agentes, mirar carpetas y quitar worktrees, cuatro para hacerlos, dos para mirar git de fondo y uno para el disco. **Once a la vez como mucho**, con cincuenta sesiones o con quinientas *[medido el de git con cincuenta, y que cuatro creaciones no pasan de cuatro; lo demás, deducido]*. Hacerlos va aparte para que cuatro `npm install` no impidan reanudar una sesión ni quitar otra.

- **Lo que va a otro hilo no se lleva el gestor**: un git que no contesta tendría cogidos los terminales, y al cerrar la app nadie los cerraría.
- **Se puede parar** la copia de archivos, la orden de preparación y todo lo que espera turno. A un `--version` o a un git en marcha no se le espera: acaban por su plazo y se tira lo que digan.

### 10. En qué se aparta del diseño, y de su crítica

Un agente escribió el diseño y otro lo criticó antes de escribir el código. **De la crítica se han seguido los doce puntos y lo que decía que sobraba**, con estas diferencias:

- **El terminal no se cierra siempre después de quitar la carpeta**: con la lista ya confirmada se cierra antes. El usuario ha dicho que sí, y lo que quede vivo podría seguir escribiendo en lo que se borra.
- **La hora del adelanto no va en la foto**, como pedía la crítica, aunque el encargo la nombraba: se mira con cada cambio de fase, así que es la de la fase, y con ella la fila cambiaría sin que cambiara nada que se vea.

Del diseño se ha cambiado además: deshacer va siempre por el camino de quitar, también con orden de preparación; `launch` es un objeto aparte en el archivo; la foto se lee con `Watch`; el entorno está en un solo sitio, `Outside::env`, y a `Terminals::open` le llega ya con los cambios del agente; y va en un solo cambio y no en dos, porque el primero habría llevado un gestor sin terminales que el segundo tiraba.

### 11. Lo que queda para otros paquetes

- **P41**:
  - `Terminals::open` vuelve cuando ese número **ya se atiende**, no graba aunque los ajustes lo pidan, convierte `on_close` con un `match` y pone `TERM` y lo demás en el entorno que recibe.
  - `LocalOutside::new` recibe el entorno ya sin las variables de otros terminales y de otros agentes: nota 0015, paquete P35, punto 7.
  - `restore_all` solo si `sessions.resume_on_start`. `set_settings` con cada cambio. `shutdown`, con un plazo, antes de parar el runtime; el gestor tiene dentro a quien abre los terminales, y se suelta antes que él.
  - `Terminals::close` da un error `is_closed` solo si ese terminal no existe. Con cualquier otro, las actualizaciones tienen que acabar diciendo `ended`: se espera a eso sin plazo. `InProcHost` lo cumple.
  - Una app con otra carpeta de datos tiene que tener también otra raíz de worktrees, o vería las del usuario como sobrantes.
  - El error de quitar lleva la lista entera (`WouldLose`), así que el evento no puede ser solo texto.
- **P42**: matar el proceso de verdad. Aquí se suelta el runtime sin avisar y se abre otra app sobre una copia del disco.
- **P43 a P46**: `Phase::state()` es lo que se dibuja. Hay que decir `Opening::NotResumed`, `restore_skipped`, `problem` y las `leftovers`. Mientras se crea una, `is_working` es falso aunque corra la orden de preparación: eso lo dice la fase. Al confirmar se devuelve la misma `Losses` que se enseñó.
- **P46**: que git no conteste no es un error de `look_at`: da la carpeta sin repositorio, y en `problem` el motivo. Se ofrece la sesión sin worktree y se dice. Crearla así funciona.
- **P48**: se avisa comparando dos fotos. Una espera nueva es otra fase o la misma con otro `since`.
- **P50**: qué pasa al apagar el equipo (punto 4), y qué hace `claude --continue` cuando no encuentra ninguna conversación.

## Límites

- **Un agente que siga vivo en Linux o macOS** después de matar a la app se puede encontrar con otro en su conversación. Apuntar su número de proceso, que es lo que propone el plan, pide la versión 2 del archivo. Lo mira P42.
- **Si se pierde `sessions.json`** se pierde también `worktrees`: las carpetas sin sesión de un repositorio vuelven a salir al crear algo en él.
- **De un repositorio que no se puede mirar** no se dicen las carpetas sin sesión, ni que no se ha podido.
- **Un worktree de una subcarpeta** lanza al agente en la raíz del worktree, no en la misma subcarpeta.
- **Quitar una sesión borra su worktree aunque otra sesión parada trabaje también en él**: la otra dirá que no existe su carpeta. Si está en marcha, se niega.
- **Un agente que se para a petición del usuario y no sale solo** acaba con el código con el que se le mata, 1 en Windows, y la fase lo dice.
- **Cuatro carpetas en discos que no contestan** ocupan el cupo de buscar agentes, y las demás esperan a que el sistema se rinda.
- **En una sesión de una carpeta sin git que después pasa a tenerlo**, no se mira git hasta que se pide a mano o se vuelve a lanzar. Lo que haga su agente sí cuenta para no abrir los archivos por otra sesión de ahí.
- **En una unidad de red de Windows** la carpeta de una sesión no se compara bien con lo que dice git, que daría la ruta del servidor *[deducido]*. Si dos sesiones la escriben distinta no se nota que es la misma, y si git no contesta al lanzar una, su trabajo no cuenta para la otra.

## Lo medido, y lo que no

- **Los tests**: `cargo nextest run -p tg-sessions`, 120, en unos 5 s. De ellos, 113 llevan todo lo de fuera de mentira y el reloj de tokio parado, y siete usan git de verdad, seis con un terminal y `fake-agent` haciendo de Claude Code (nota 0015, paquete P37). Con 24 bucles de CPU y tres copias de carpetas a la vez pasan los 120, las dos veces que se probó, en unos 30 s.
- **Uno de esos tests fallaba con carga**, 7 de 80 veces, y no por el gestor: la espera de los tests adelantaba el reloj parado veinte veces más deprisa que el de verdad, y se pasaba un plazo. Ahora van a la vez, y ese mismo test, con la misma carga, pasa 160 de 160.
- **La revisión encontró nueve fallos y todos eran ciertos.** El peor: se ejecutaba `git status` en una carpeta mientras trabajaba en ella una sesión de la que no se sabía la copia de trabajo (punto 8). Los demás eran la raíz de los worktrees cambiada (punto 7), lo que cuenta un agente que se está cerrando (punto 4), la conversación que se perdía al parar una nueva al nacer y la carpeta escrita de otra forma (punto 2), el error al cerrar un terminal (punto 7), `look_at` sin git (punto 11), diez cambios que no notaba ningún test y una frase mal escrita. Cada arreglo del código empezó por un test que fallaba. Al hacerlos salió otro: al agente que se paraba al nacer se le apuntaba que no había encontrado su conversación, y la vez siguiente se seguía por el identificador.
- **El camino entero, en Windows**: crear en un worktree, trabajar, soltar la app sin avisar, volver a abrir y que el agente encuentre su conversación con `--continue`; con otra sesión en la misma carpeta, con `--resume`; parar y quitar.
- **El terminal acabado no impide borrar la carpeta** en Windows: se quita con él todavía abierto.
- **Con 122 cambios a propósito** en una copia, de uno en uno, los tests notaron 98 a la primera. De los otros 24, veinte llevaron a añadir o afinar un test, y con él se notan; cuatro enseñaron que sobraba algo, y se quitó. Los que se probaron antes de los últimos arreglos no se han repetido todos después. La revisión probó otros 43, y 20 no los notaba nadie: ahora son seis de esos, que o sobran o no cambian nada que se vea, y uno más que solo se nota según el momento (quedarse con las sesiones cuando la app ya se está cerrando). De otros 33, propios de los arreglos, se notan todos.
- **Clippy** pasa para `x86_64-unknown-linux-gnu` y `aarch64-apple-darwin` con la receta de la nota 0003 (paquete P15), sin bajar nada. Allí no se ha ejecutado nada.
- **`cargo xtask check`** pasa entero, en Windows.
- **Sin comprobar**: nada con un agente de verdad; que los agentes mueran antes que la app al apagar el equipo; matar el proceso de la app, que es de P42; y cuánto tarda en mirar git al abrir con muchas sesiones. Con las cifras de la nota 0018, cincuenta serían unos 5 s de fondo *[deducido]*.

## Decisiones (2026-12-27), una carpeta ya quitada no se mira

Lo decidió un agente por delegación del usuario. Un test falló una vez en Linux, y tenía razón: `quitar_espera_a_que_se_acabe_de_mirar_y_no_se_vuelve_a_mirar`. Al quitar una sesión con su carpeta, el turno de esa carpeta se soltaba antes de apuntar que ya no estaba, y la sesión sigue ahí mientras se cierra su terminal. En ese rato cabía lanzar git en una carpeta borrada, si el usuario había pedido mirarla. No se perdía nada: era trabajo de más y un error que nadie llegaba a ver.

Ahora se apunta en la copia de trabajo que ya no está (`is_gone`), y el turno se suelta después. El test `una_carpeta_que_ya_no_esta_no_se_mira` lo repite siempre, parando el cierre del terminal.

## Decisiones (2026-12-28), una lista de antes no vale

Lo decidió un agente por delegación del usuario. Otro test que falló una vez en Linux, y también tenía razón: `las_carpetas_sin_sesion`. Los worktrees que hay se listan de fondo. Si se quitaba una carpeta con una lista a medias, esa lista llegaba después y la traía de vuelta: salía otra vez entre las que sobran, hasta que llegaba la siguiente. No se perdía nada, pero lo que se veía no era verdad.

Ahora cada lista se acuerda de cuántas carpetas se habían quitado al pedirla (`removals`), y si después se ha quitado otra no se usa: quitarla ha pedido una lista nueva. El test `una_lista_de_antes_no_devuelve_la_carpeta_que_se_ha_quitado` lo repite siempre.
