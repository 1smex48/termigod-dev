# 0018 — `tg-git`: preguntarle a git sin sorpresas

- **Fecha:** 2026-12-26
- **Estado:** decidida el 2026-12-26 por un agente, por delegación del usuario; ver «Decisiones (2026-12-26)». Es el paquete P32 de `docs/plan-hito-2.md` (líneas 219 a 228). El crate `crates/core/tg-git` está escrito; todavía no lo usa nadie: lo usarán `tg-worktree` (P33) y `tg-sessions` (P40).
- **Por qué la 0018:** el plan tiene ya guardadas la 0015 para P34, la 0016 para P40 y la 0017 para las vistas.
- **Medido con:** Windows 11 x64 (10.0.26100), 24 hilos de CPU, Rust 1.100.1 y git 2.55.0.windows.5, el 2026-12-26. En Linux y macOS, solo en el CI, desde el 2026-12-27: en verde en los cuatro runners *[ejecución 52136246653]*.

## Resumen

- `Git::find(entorno)` busca git en el `PATH`. `root`, `head`, `distance`, `changes`, `worktrees` y `branches` preguntan una cosa cada una. No hay ninguna que escriba.
- **Un repositorio ajeno no ejecuta nada suyo.** `git status` puede lanzar seis clases de programas que diga su configuración, y casi cualquier otra orden puede lanzar uno.
- **Si git no ha podido mirar algo, es un error**, y no que no haya cambios.
- **Un git que no contesta muere con todo lo que haya lanzado**, y ningún hilo se queda esperando su salida.

## Decisiones (2026-12-26)

Lo de esta nota lo decidió un agente por delegación del usuario; si el usuario no está de acuerdo, se cambia.

### 1. Lo que puede ejecutar un repositorio, y cómo se apaga

*[Medido]* con un repositorio que lo intenta todo, orden por orden:

| Qué | Con qué consulta salta | Cómo se apaga |
|---|---|---|
| `core.fsmonitor` | `git status`, y también `git ls-files` | `core.fsmonitor=false` |
| Los filtros `clean` y `process` de los archivos que diga su `.gitattributes` | `git status` | Se pregunta antes cuáles hay, con `git config`, y se dejan en blanco |
| `lfs.extension.*.clean`: no lo ejecuta git, sino Git LFS, que es un filtro del usuario y lee también la configuración del repositorio | `git status` | Se pregunta antes si hay alguna; si la hay, no se usa ningún filtro |
| Los ganchos `post-index-change`, de `core.hooksPath` o de `hook.*.command`, que son nuevos en git | `git status`, al guardar el índice | `GIT_OPTIONAL_LOCKS=0`: no lo guarda |
| Los filtros y el `core.fsmonitor` de un submódulo | `git status`, que lanza otro git dentro | `--ignore-submodules=dirty` |
| `core.sshCommand`, si es un clon parcial y le falta un objeto: git se lo pide al remoto | `status`, `rev-list`, `for-each-ref`, `rev-parse` | `GIT_NO_LAZY_FETCH=1`, y `GIT_ALLOW_PROTOCOL` con un protocolo que no existe, que lo entienden también los git de antes de 2024 |

- **El último no lo dice el plan.** Basta con borrar un objeto y poner cuatro líneas en `.git/config`.
- **El de Git LFS lo encontró la revisión.** Sus extensiones se pueden poner de dos formas, las dos medidas con git-lfs 3.7.1: con su clave, o **escondidas en el valor de cualquier otra**, detrás de un salto de línea, porque Git LFS lee por líneas lo que dice `git config -l`. Por eso se hacen dos preguntas: por las claves, junto a los filtros, y por los valores. De la segunda git da solo el nombre de la clave, porque en un valor puede haber una contraseña. Puestas en un `.lfsconfig`, que es lo que llega con un `git clone`, Git LFS no las ejecuta; `git status` puede fallar entonces, y `changes` da un error.
- **Se dejan en blanco todos los filtros**, y no solo el que se llame `lfs`: el usuario puede haberle puesto otro nombre. Un archivo con la fecha tocada puede salir entonces como cambiado sin estarlo, que es el error bueno de los dos.
- **Los programas de los filtros del usuario tampoco se buscan en el repositorio**: el `PATH` de cada git va sin las carpetas que estén dentro (punto 4).
- **`core.hooksPath` no se toca**: con `GIT_OPTIONAL_LOCKS=0` ninguna de estas consultas llega a un gancho, y además no apaga los de `hook.*.command`.
- **La configuración del usuario y la del sistema se usan, con sus filtros.** Sin el de Git LFS, todos sus archivos saldrían como cambiados. Si el repositorio define uno con el mismo nombre, no se usa ninguno de los dos, y un archivo suyo al que se le haya tocado la fecha puede salir como cambiado sin estarlo. Se prefiere ese error al contrario, que es borrar algo creyendo que no hay cambios.
- **Los ajustes van en variables (`GIT_CONFIG_COUNT`) y no con `-c`**, que se parte por el primer `=`: el nombre de un filtro puede llevarlo.
- **De las variables `GIT_…` heredadas pasan cinco**, las que dicen dónde está la configuración y hasta dónde se busca un repositorio. Las demás se quitan, conocidas o no: `GIT_DIR`, las que activan trazas, `GIT_CONFIG_PARAMETERS`…
- **Un repositorio sin archivos (`bare`) no se abre** si se pregunta desde dentro (`safe.bareRepository=explicit`): puede venir dentro de otro como una carpeta más, con su configuración, y así llega con un `git clone` corriente. Desde sus worktrees sí se puede.

**Quien añada una consulta** tiene que mirar qué puede ejecutar, y ponerla en `Trap::nothing_runs`, en `tests/git/hostile.rs`.

### 2. Matarlo con todo lo que haya lanzado, en `tg-pty`

En Windows, el `git.exe` que está en el `PATH` es un lanzador de 43 KB que arranca el de verdad, de 4,4 MB *[medido]*. Matar solo al primero deja vivo al segundo. Hace falta un job, que pide `unsafe`, y ese solo se permite en `tg-pty` y `tg-vt-ghostty` (`AGENTS.md:88`).

`tg-pty` ya tenía el job, y en Linux y macOS, la búsqueda del árbol de procesos. Ahora ofrece las dos cosas para un programa sin terminal, `tg_pty::Program`: lanzarlo, preguntar si ha acabado y matarlo. Los traits no cambian. Las alternativas:

| Alternativa | En contra |
|---|---|
| `taskkill /T` | No encuentra lo que se quedó sin padre, y es otro programa que puede no contestar |
| Un crate de fuera, como hace Paneflow con `win32job` | Una dependencia más para lo que ya está escrito |

- **En Windows** nace suspendido y dentro de su job, y entonces arranca. Hasta el 2026-12-27 entraba en él después de nacer, y si a la app la mataban entre medias se quedaba parado para siempre (nota 0003, «Decisiones (2026-12-27), un programa sin terminal también nace dentro del job»). Del job no se puede salir. **En Linux y macOS** tiene su propia sesión, así que tampoco puede preguntar nada en el terminal desde el que se abrió la app.
- **Cuando acaba bien** muere también lo que haya dejado en marcha: en Windows, todo; en Linux y macOS, lo de su grupo de procesos. Buscar lo demás es leer la lista de procesos entera, y pasaría en cada consulta.
- **Sirve para lo que lance P33**, la orden de preparación y la prueba de escritura.

### 3. La salida, a dos archivos sin nombre

No van por tuberías. Con ellas hacen falta dos hilos leyendo, y un hilo parado leyendo no se puede despertar: si otro programa se queda con la tubería abierta, espera mientras ese viva. En Windows puede ser cualquiera que se lance a la vez (nota 0003, trampa 8 del paquete P14).

Cada archivo se borra de la carpeta nada más crearlo y sigue abierto, así que no queda nada si la app muere de golpe. Está abierto dos veces, una para git y otra para leer: leer no le mueve el sitio a quien siga escribiendo, que en Linux y macOS puede ser un programa que git dejara en marcha. El tope se mira en lo que ocupa, cada 10 ms, y entre dos miradas el archivo puede pasarse; al leer hay otro, así que en memoria no entra más.

**Los límites de serie** son 30 s y 16 MiB por cada git, los mismos para todas. No están en los ajustes.

### 4. Qué git se usa

- **El primero del `PATH`, solo en carpetas con la ruta completa**, y nunca un `git.cmd`. El `PATH` que recibe git es también ese, sin las relativas, porque ahí busca él los filtros del usuario.
- **Se salta el que esté dentro del propio repositorio**, o del principal si es un worktree, también si se pregunta por un enlace o una unión que lleva a él. `npm run` añade al `PATH` la carpeta `node_modules/.bin` con la ruta completa. Esas carpetas se quitan también del `PATH` que recibe git. **El precio**: a quien tenga su carpeta de usuario entera en git, y ahí dentro el programa, se le dirá que ese git no se usa.
- **Hace falta el 2.38**, por `safe.bareRepository` *[leído en sus notas de versión]*; `git worktree list -z` pide el 2.36 *[de memoria, sin comprobar]*. Se mira una vez por programa. No se ha probado con ninguno más antiguo que el 2.55. Un git más antiguo que el 2.31 no haría caso de `GIT_CONFIG_COUNT`, y no lo diría. Ubuntu 22.04 trae el 2.34 *[de memoria, sin comprobar]*: ahí se dice que es antiguo.
- **La búsqueda es la misma que hace `tg-core` con los shells, y está escrita dos veces**, unas quince líneas. `tg-core` acabará dependiendo de `tg-git`, así que lo común tendría que bajar a otro crate, y `tg-core` y `tg-types` los está cambiando otro paquete a la vez. Conviene juntarlo en P35, que buscará los agentes y sería el tercero.

### 5. Qué contesta

- **`head`** da la rama y el commit. Sin rama es un commit suelto; sin commit, un repositorio recién creado.
- **`distance`** compara con la rama a la que sigue o con otra, por su nombre entero. `None` es que no hay con qué comparar, y no es un error.
- **`changes`** es la única que abre archivos de la carpeta. Lo que la configuración puede callar va dicho en la orden: con `status.showUntrackedFiles=no` no saldrían los archivos nuevos, y P33 borraría la carpeta con ellos. Un cambio de nombre sale como dos.
  - **Si git no puede abrir una carpeta, avisa, se la salta y acaba bien**, y con un archivo que sigue y no puede mirar hace lo mismo *[medido]*. Aquí es un error, `git no ha podido mirarlo todo`, con lo que haya dicho.
  - **Git no lo marca de otra forma que con un texto**, y por ahí hablan también los filtros. De una carpeta se reconoce el aviso, sea cual sea el motivo. De un archivo, solo si el motivo está en una lista de trece, en `src/error.rs`. Dar por malo cualquier aviso dejaría sin contestar a los repositorios que llevan uno siempre, como los de Git LFS con claves que él no admite en `.lfsconfig`.
  - **En Windows, el caso corriente era una ruta larga**: sin `core.longpaths` git no abre una carpeta de más de 259 caracteres. Se le pone siempre, en una variable y sin tocar la configuración del usuario.
- **`worktrees`** pone el principal el primero. Uno borrado a mano lleva el motivo que da git, en inglés. **En un submódulo, la ruta del principal es `.git/modules/nombre`** y no la de sus archivos, porque es lo que contesta git: la de sus archivos la da `root`.
- **`branches`** no da una rama estropeada, que no dice en qué commit está, ni avisa de ella: git tampoco deja de listar las demás.
- **Los errores** son una frase en español. Lo que diga git va detrás, en inglés: una línea, de 200 caracteres como mucho y sin caracteres de control, porque puede llevar textos del repositorio.

### 6. Sin `gix`, y sin nada portado

`docs/plan.md:181` ya no lo nombra. El motivo está en `docs/plan-hito-2.md:107`. De `command.rs` de Paneflow se ha tomado la idea de preguntar por los filtros para apagarlos, y está dicho en `src/command.rs`; el código es nuevo, así que no lleva cabecera.

## Lo medido

- **Lo que tarda cada consulta** en este repositorio, con la mediana de veinte y el lanzador de `C:\Program Files\Git\cmd`: `root`, `worktrees` y `branches`, 29 a 30 ms, que es un git; `head`, 59, que son dos; `distance`, 89, que son tres. `changes` son dos, o tres si el usuario tiene algún filtro, como el de Git LFS. Se midió otra vez después de la revisión, con otro `git.exe` delante en el `PATH`, y las cifras no se comparan con las de antes: `root`, 21 ms; `head`, 43; `distance`, 74; `changes`, 74 sin filtros y 95 con uno.
- **Los tests**: 58 en `tg-git` y 7 en `tg-pty` (`tests/program.rs`), en unos 4 s. Cuatro vueltas de cuatro copias a la vez de los de `tg-git`, 16 de 16.
- **Git LFS de verdad**, el 3.7.1, a mano: no ejecuta la extensión con ninguna de las dos formas, y antes sí. En los tests hace de él un guion que lee la configuración igual, porque puede no estar.
- **Cambios a propósito**, uno cada vez y en una copia, antes de la revisión: 55. Los tests notaron 45 a la primera. De los otros diez:
  - tres llevaron a un cambio: dos se notan ya con un test nuevo, y el otro era código que sobraba y se quitó;
  - dos son quitar solo una de las dos protecciones del remoto: basta con la otra, y quitar las dos sí se nota;
  - uno es no dejar en blanco `clean`: git no lo mira si `process` está puesto, y se queda por si otra versión lo hace;
  - uno es tomar por programa una carpeta que se llame `git.exe`, y otro, mirar solo adónde lleva un enlace: se notarían en Linux y macOS *[deducido]*;
  - y **dos no los nota nada**, los del punto siguiente.
- **La revisión** hizo otros 16, y cuatro no los notaba nada. Tres se notan ya: la entrada vacía, no pisar un archivo temporal que ya esté y `GIT_CEILING_DIRECTORIES`. El cuarto es quitar `--end-of-options`, que sobra: el nombre siempre empieza por `refs/` o es fijo.
- **Al corregirla**, 21 más, sobre lo nuevo: los notan todos, uno de ellos después de añadirle un test.

## Lo que no está comprobado

- **Que no se vea ninguna ventana** (`CREATE_NO_WINDOW`), desde un programa sin consola: hay que mirarlo con la app (P50). Desde el 2026-12-27, dos tests de `tg-pty` comprueban que lo que se lanza así no entra en la consola de quien lo lanza, y que nace ya en su job (nota 0003, «Decisiones (2026-12-27), un programa sin terminal también nace dentro del job»).
- **Linux y macOS**, como dice arriba. Allí hay tests que en Windows no están; entre ellos, el de un `.git` que es una tubería con nombre, que sin mirarlo antes dejaría el hilo esperando para siempre, y el de un archivo que git no puede mirar.
- **Que un repositorio de otro usuario dé el aviso de `safe.directory` por el camino entero**: el texto sale del git de verdad, que tiene una variable para hacer como que la carpeta es de otro, pero este crate la quita, como las demás `GIT_…`.

## Límites

- **Abrir un repositorio ajeno sigue leyendo lo que él diga**: su configuración puede incluir archivos de otro sitio, también de un servidor (`include.path`, `objects/info/alternates`), y en Windows entrar en uno puede mandarle las credenciales de la sesión *[deducido]*. Es así en cualquier programa que use git.
- **Un filtro del usuario puede leer la configuración del repositorio** y ejecutar algo que diga, como hacía Git LFS. No hay forma de saberlo de cada uno: de los corrientes solo se ha mirado ese.
- **Si un repositorio está dentro de otro**, con su propio `.git` y sin ser un submódulo, lo que se salta es lo del de dentro, y no lo del de fuera. Saltarse también lo del de fuera dejaría sin git a quien tenga su carpeta de usuario en git y el programa instalado en ella, y para que pase hace falta haber abierto la app desde el de fuera, con algo que ya ejecuta lo suyo, como `npm run`.
- **La raíz puede ser otra carpeta** si el repositorio lo pide con `core.worktree`.
- **De un submódulo solo se ve si está en otro commit**, y no lo que haya cambiado dentro. P33 tiene que saberlo antes de quitar una carpeta; `git worktree remove` se niega solo si hay uno iniciado *[medido]*.
- **Un archivo marcado con `assume-unchanged` o `skip-worktree` no sale** aunque haya cambiado, como en cualquier `git status`.
- **En Linux y macOS se escapa** lo que pida su propia sesión y se quede sin padre, y si git acaba bien, lo que esté en otro grupo de procesos.
- **Un programa parado dentro del sistema**, por ejemplo con un disco de red que no contesta, no se puede matar: se espera dos segundos y se sigue.
- **En Windows, el nombre de un archivo o de una rama que no sea UTF-8** se enseña con el carácter de sustitución, y con él no se encuentra. En Linux y macOS, solo el de una rama.

## Lo que queda para otros paquetes

- **P33** añade la ruta de `tg-git` a `[workspace.dependencies]`: hasta que alguien la use, cargo avisaría (nota 0008, M4). Las órdenes que escriben, `git worktree add` y `remove`, van en este crate, y **sí ejecutan cosas del repositorio**: el gancho `post-checkout` y los filtros `smudge`. Hay que decidir si se dejan.
- **P40** decide cuándo se pregunta. `changes` no se llama mientras algo trabaja en la carpeta.

## Decisiones (2026-12-26), paquete P35

Lo decidió un agente por delegación del usuario.

- **La búsqueda en el `PATH` ya no está repetida** (punto 4). Lo común, qué carpetas valen y qué cuenta como un programa, está en `tg-pty` (`src/find.rs`): `path_folders` e `is_program`. Lo usan `tg-core` con los shells, `tg-git` y `tg-agent-pty` con los agentes. Va ahí porque los tres dependen ya de ese crate, así que no hay ciclos ni un crate más, y porque es quien pide la ruta completa de lo que lanza. No cambia lo que hace ninguno.
- **Queda repetido el archivo sin nombre** al que va la salida (punto 3): `tg-agent-pty` hace el suyo, veinte líneas, en `src/machine.rs`. Lo suyo es que lanzar, esperar y leer con un plazo y un tope esté una vez, junto a `tg_pty::Program`. No se ha hecho ahora porque P33 está cambiando `tg-git` a la vez.
- **`agent-smoke` tiene todavía su propia búsqueda** (`crates/core/tg-testkit/src/bin/agent-smoke/program.rs`). La cambia P38, que toca ese archivo.

## Decisiones (2026-12-26), paquete P33

Lo de esta sección lo decidió también un agente por delegación del usuario. Son las órdenes que pedía `tg-worktree` (nota 0019), y van en un cambio aparte.

- **Ya hay cuatro que escriben**: `add_worktree`, `fill_worktree`, `unlock_worktree` y `remove_worktree`, en `src/worktree.rs`. **Tampoco ejecutan nada**: además de lo del punto 1, se apagan los ganchos, los filtros `smudge` y lo que baja Git LFS. Qué ejecuta cada una y qué se pierde está en la nota 0019, punto 1. `fill_worktree` dice qué se ha saltado.
- **`GIT_LFS_SKIP_SMUDGE=1` va siempre.** Con un archivo que falta, Git LFS lanzó trece veces el `core.sshCommand` del repositorio, y también su `lfs.customtransfer` *[medido]*. Las otras formas de dejarlo sin remoto no valen: `lfs.url` a un sitio que no existe se esquiva con un `url.*.insteadOf` del repositorio *[medido]*.
- **Los ganchos se apagan de tres formas**: `core.hooksPath` a un sitio en el que no puede haber nada, porque está «dentro» del propio programa de git; `hook.EVENTO.enabled=false`, y `hook.NOMBRE.enabled=false` con los que haya, para los git que no entienden lo segundo. El punto 1 decía que `core.hooksPath` no se toca: sigue siendo así en las consultas.
- **Las consultas nuevas**: `leftovers`, que son los cambios y además lo que git ignora; `specials`, los submódulos y los archivos que git tiene orden de no mirar; `private`, lo que git guarda de un worktree fuera de su carpeta: los submódulos, lo que aparta `--autostash` y si hay un `rebase` a medias; `is_in_a_ref`; `check_files`, que los archivos de una carpeta sean para git los que hay en ella; `ignored_matching`, para `.worktreeinclude`; y `files`. Están en `Trap::nothing_runs`, y las que escriben, en `adding_runs_nothing`.
- **`ignored_matching` no usa `git ls-files --exclude-from`**, que entra en todas las carpetas y en Windows da vueltas en las uniones (nota 0019, punto 5). Recorre lo ignorado sin pasar por ningún enlace y le pregunta a git con `check-ignore`, desde un repositorio vacío en la carpeta temporal: así no cuentan los demás patrones, ni los del usuario ni los del repositorio.
- **`ErrorKind::HalfMade`** es que otro git está creando un worktree en el mismo repositorio y se han leído sus datos a medias. `worktrees`, `unlock_worktree` y `remove_worktree` lo repiten durante un segundo; `add_worktree` no, porque puede haber creado ya la rama. **Le puede pasar a cualquier git**, también al de un agente, mientras Termigod crea uno.
- **`Limits` lleva un plazo más**, `writing`, de diez minutos, y una consulta que da una línea por archivo puede contestar dieciséis veces más.

## Decisiones (2026-12-27), git 2.56

Lo decidió un agente por delegación del usuario. **Git 2.56 cambió un texto que `tg-git` lee**: de un worktree cuyo repositorio ya no está donde dice su archivo `.git`, la 2.55 decía `not a git repository` y la 2.56.1 dice `gitfile does not point to a valid repository`. Con la nueva salía como un fallo cualquiera, y no como que ahí no hay repositorio. Se reconocen los dos. Lo encontró el CI: los runners de Windows llevan la 2.56.1, y hasta ese día solo se había probado con la 2.55.

## Decisiones (2026-12-27), lo que enseñó el CI en Linux y en macOS

Lo de esta sección lo decidió también un agente por delegación del usuario. Es de la primera ejecución entera del CI en los cuatro sistemas; los dos runners de Unix llevan git 2.56.1.

- **Un enlace del repositorio que lleva fuera también es del repositorio.** Se miraba la ruta de git como está escrita y a la que llevan los enlaces. Si en el repositorio hay un `bin/git` que es un enlace a otro sitio, y se llega a él por otro enlace de fuera, ni una ni otra están dentro, y se ejecutaba: qué programa hace de git lo elegía el repositorio. Con una carpeta en vez de un archivo pasa igual en Windows, con uniones *[medido]*. Ahora se mira cada sitio por el que se pasa: `tg_pty::stops`, junto a `path_folders` y por lo mismo (paquete P35). Va por donde va el sistema: si la ruta sube con `..` justo detrás de un enlace, Windows quita los dos antes de abrirla y al enlace ni lo mira *[medido]*, y Linux y macOS suben desde donde lleva. A una ruta sin enlaces y escrita como es, que es lo corriente, le basta con lo que ya se miraba.
- **`LocalMachine::outside`, de `tg-agent-pty`, tenía el mismo hueco** con las carpetas del `PATH`, y se arregla igual. Mira las carpetas y no cada programa: un enlace suelto que el usuario haya puesto en una suya, como los de `npm link`, sigue valiendo aunque lleve al repositorio. **Los shells no lo tienen** porque no descartan nada: `tg-core` los busca sin saber de ningún repositorio.
- **De un `.git` que es una tubería**, git dice desde la 2.54 `not a regular file: '….git'` y se para; hasta la 2.53 seguía buscando más arriba y decía que no hay repositorio *[leído en su `setup.c`]*. Se reconoce, y el resultado es el de antes. No se quedaba esperando con ninguna.
- **Que no se pide nada al remoto vale desde la 2.38**, que es la mínima. `GIT_NO_LAZY_FETCH` está en la 2.56.1 y en la 2.39.5, y no en la 2.38.0; `GIT_ALLOW_PROTOCOL` sí está en esa *[leído en su código]*, y con cualquiera de las dos, sola, la 2.55 no baja nada *[medido]*. La 2.38 no llega a decir que el clon es parcial, sino que no se deja usar el transporte: se da el mismo aviso con los dos textos.
- **En macOS, dos tests hacían un clon parcial y no le faltaba ningún archivo.** No es que git los bajara después: lleva la misma versión que en Linux, y `no_se_pide_nada_al_remoto` pasó en esa misma ejecución. Lo que queda es que `git clone --filter` los trajera ya *[deducido]*, y **no se sabe por qué**: Termigod no clona. Los tests montan ahora el clon a mano, sin esos archivos, y comprueban además que no se ha bajado nada. Si vuelven a fallar en macOS, el mensaje dice cuál de las dos cosas es.
- **`escribir_tiene_su_propio_plazo` contaba con que a git no le diera tiempo a acabar.** Ahora pasa por un filtro del usuario que tarda diez segundos: de sobra para que se corte, y mucho menos que el plazo de las consultas. Si se escribiera con ese, el worktree se crearía y el test lo notaría *[medido, cambiándolo a propósito]*.
- **Sin comprobar**: todo esto se ha ejecutado solo en Windows. Los dos tests que fallaban en Linux y en macOS, `ni_por_un_enlace` y el de la tubería, los confirmó el CI ese mismo día *[ejecución 52131328747]*.

## Decisiones (2026-12-28), paquete P52

Lo de esta sección lo decidió un agente por delegación del usuario. Es el paquete P52 de `docs/plan-hito-3.md`: sacar una foto de una carpeta sin tocar su repositorio, y saber qué hay entre dos. *[Medido]* es en Windows, con git 2.55.0.windows.5 y git-lfs 3.7.1, el 2026-12-28.

### 1. Lo que se puede pedir

| Qué | Para qué |
|---|---|
| `store(carpeta, almacén)` | Prepara el almacén, o abre el que haya. Da un `Store` |
| `snapshot(almacén, parar)` | La foto: el árbol, lo que se ha quedado fuera con su motivo, y los submódulos |
| `diff(árbol, árbol, opciones)` | El parche, con el contexto y de los archivos que se pidan |
| `differences(árbol, árbol)` | Qué archivos cambian, y cómo |
| `read(árbol, ruta)` | Un archivo como estaba |
| `head_tree` y `merge_base` | Con qué se compara: el último commit, o el punto del que salió una tarea |
| `own_filters(carpeta)` | Los filtros que pone el repositorio |

- **Un `Tree` sabe de qué almacén es**, y comparar dos de almacenes distintos es un error, no una respuesta rara. Se guarda por su identificador (`Tree::id`) y se vuelve a tener con `Store::tree`. Si ya no está, el error es `ErrorKind::NoTree`, que quien lo use tiene que distinguir: hay que sacar otra foto.
- **El almacén es de una carpeta de trabajo** y se abre con ella: a `snapshot` no se le dice de cuál es la foto, y no puede equivocarse. **Que cada una tenga el suyo es de quien llama.** Si se abre el de otra, solo se nota, y es un error, cuando los identificadores son de otra clase (SHA-1 o SHA-256): habría que cambiarle el formato, y las fotos que tuviera ya no se podrían leer. Si son de la misma, se juntan los objetos de las dos y no se estropea nada. No se apunta de qué repositorio es, porque mover el repositorio de sitio dejaría sin fotos a quien lo haga.
- **`differences` no lo pedía el plan.** Hace falta cuando el parche entero no cabe: hay que saber qué archivos pedir. También es lo que dirá qué falta por guardar en un commit (P53), y no necesita sacar el parche.
- **`merge_base` da `None` si no se sabe de dónde salió la tarea**: ni está la rama, ni se apuntó el commit, ni tienen nada en común. No se inventa otro punto, porque comparando solo con el último commit la revisión saldría vacía. Sin ningún commit, es el árbol de una carpeta vacía.

### 2. La receta del plan tocaba el repositorio

El plan la midió por lo que llevan los archivos, y no por sus fechas. Con `GIT_OBJECT_DIRECTORY` en el almacén y `GIT_ALTERNATE_OBJECT_DIRECTORIES` en el repositorio, el contenido queda igual, pero:

| Qué pasa *[medido]* | Qué se hace |
|---|---|
| **`git add` y `git write-tree` le cambian la fecha a cada objeto que ya esté en el repositorio**, y si está en un paquete, al paquete entero. Basta un archivo que vuelve a lo de antes, uno nuevo igual que otro o uno tocado sin cambiarlo | Las dos órdenes no ven los objetos del repositorio, solo los del almacén |
| Entonces, **un archivo con saltos de Windows sale cambiado entero**: con `core.autocrlf` o `text=auto`, git mira cómo era el que tenía, y si no lo encuentra no avisa | Antes se copia aparte lo que git tiene de cada archivo que ha cambiado, y los `.gitignore` que no estén en la carpeta |
| **Si no puede abrir un `.gitattributes`**, porque otro programa lo tiene en exclusiva, usa el del índice; y si tampoco lo encuentra, guarda sin atributos y no avisa. Con `attr.tree`, que los saca de un commit y no de la carpeta, lo mismo con los de ese commit | Se copian siempre todos los del índice, y con `attr.tree`, los de ese árbol |
| **`git add` guarda otra vez los archivos «dudosos»**, los que llevan la fecha del índice o una posterior, y git para Windows también cuenta por segundos | Un `git status` antes los resuelve. Dice además qué hay que mirar |
| **La copia del índice tiene que llevar su fecha.** Si no, un cambio que deje el archivo del mismo tamaño y en el mismo segundo no se ve | Se le pone |
| Con el índice partido (`core.splitIndex`), leerlo le cambia la fecha a la parte común, y guardarlo deja otra en el repositorio | La copia se junta fuera de él, y se le dice que no la parta |
| Con el índice disperso (`index.sparse`), si faltan los árboles **git se salta carpetas enteras y acaba bien** | Se despliega antes, con una copia de esos árboles |
| `git write-tree` hace otra vez los árboles que no encuentra. Escribir 22.000 objetos sueltos tardó 57 s | La primera foto copia los del último commit en un paquete |

- **Por eso son ocho o nueve órdenes de git y no tres**, y tarda más de lo que dice el plan (punto 7).
- **Se comprueba** comparando `.git` entero, con lo que lleva dentro y con la fecha de cada cosa, también la de las carpetas: en eso se nota hasta un `index.lock` que dure un instante.

### 3. Lo que se queda fuera

`LeftOut` lleva la ruta y uno de cinco motivos. **De un archivo que git ya tenía, en el árbol queda lo que había en el índice**, como si no hubiera cambiado: por eso hay que enseñar la lista.

- **`Repository`**: una carpeta con su propio repositorio. También si ocupa el sitio de un archivo que git tenía, que `git add` cambiaría por un enlace.
- **`TooBig`**: más de 20 MiB en la carpeta, con lo que ocupa. También los de Git LFS, aunque en el árbol solo irían tres líneas: Git LFS los copiaría enteros.
- **`Unreadable`**: los que git no puede leer. **Con algunos, `git add` no guarda nada de nada, ni con `--ignore-errors`** *[medido]*: uno que se llame `nul`, `aux` o acabe en punto, que en Windows deja cualquiera que escriba `> nul` en Git Bash; uno que no está escrito como dicen sus atributos (`working-tree-encoding`), o uno cuyo filtro falla. Git dice cuál es, y se aparta y se intenta otra vez, diez veces como mucho. Con más no hay foto, y se dice lo que ha dicho git: por ejemplo, si no está Git LFS y han cambiado muchos archivos suyos.
- **`Filtered`**: pasa por un filtro que pone el repositorio, que no se ejecuta. El plan decía que no se comparan: aquí tampoco entran, porque lo que se guardaría es el archivo sin cifrar.
- **`Unwatched`**: git tiene orden de no mirarlo. No se sabe si ha cambiado, y se dice siempre; si nadie lo ha sacado a la carpeta, no. También un submódulo, y ahí hay otra forma de darla, `ignore = all`, que suele estar en `.gitmodules`: `git status` dice que ha cambiado de commit, y `git add` se lo salta y acaba bien *[medido]*. Por eso, si algún submódulo ha cambiado, después de guardar se vuelve a mirar.

**No poder guardar no es no poder leer.** Git acaba igual con el disco lleno que con un archivo bloqueado, y la foto saldría sin nada. Se distinguen por lo que dice, y es un error. Si quien no puede es Git LFS, lo dice en el idioma del sistema *[medido]*: se le conoce porque nombra la carpeta temporal de la foto.

### 4. Si algo pasa a la vez

- **La carpeta cambia mientras se saca**: cada archivo va como estaba cuando git lo leyó. No es un instante único, y no se comprueba. Que no haya nada trabajando es de `tg-sessions` (P59). Un repositorio que aparezca justo entonces, si tiene commits, entra como un enlace, y el parche lo dice; P53 no lo deja pasar.
- **El índice está bloqueado**: da igual, se trabaja con una copia.
- **Se para** con un `AtomicBool`, como en `tg-worktree`: git muere con lo que haya lanzado y el error es `ErrorKind::Stopped`. Lo que ya se hubiera copiado se queda, y sirve para la siguiente. **Lo que git tuviera a medio escribir, no**: como se le mata, no lo quita, y puede ocupar tanto como el archivo que estuviera guardando. Copiar tiene el plazo de escribir, diez minutos, y al vencer pasa lo mismo; mirar, el de siempre.
- **La app muere a medias**: queda una carpeta `tmp-…` en el almacén. La borra la primera foto que se saque pasado un día, y también lo que deja git a medias, `tmp_…`, dentro de `objects`. Antes no, porque puede ser de otra foto que se esté sacando. Buscarlo cuesta unos 13 ms con las 256 carpetas de objetos hechas *[medido]*.
- **Dos a la vez en el mismo almacén**: valen. En Windows, guardar los dos el mismo objeto falla un momento *[medido]*, y se repite hasta diez veces.
- **Alguien borra el almacén**: la siguiente foto lo hace otra vez. Las de antes ya no están.

### 5. El parche

- **Son bytes.** Un archivo no tiene por qué ser UTF-8, y una ruta en Linux, tampoco. Se da como lo escribe git, con los identificadores enteros.
- **Se pregunta desde el almacén**, que por dentro es un repositorio sin archivos, y sin la configuración de nadie. No es solo por `diff.noprefix` y compañía: desde la carpeta, git abre sus `.gitattributes`, y entre dos fotos se tiene que poder preguntar con un agente trabajando. **El precio**: un `-diff` del repositorio no cuenta, y un archivo que él esconde del diff aquí se ve.
- **Los topes**: el parche entero, los 16 MiB de cualquier respuesta, y si no cabe es un error y se pide por archivos; y cada archivo, 20 MiB. Uno mayor puede estar ya en un commit: en el parche sale como si no fuera de texto, y `Patch::too_big` dice cuáles son.
- **`Debug` no enseña el parche**, porque es código de quien usa la app.
- **La ruta del repositorio va entre comillas** en `GIT_ALTERNATE_OBJECT_DIRECTORIES`, escrita como una cadena de C: con un `;` en Windows, o con `:` en los demás, git la partiría y diría que faltan objetos. Los que un repositorio toma a su vez de otro (`objects/info/alternates`) los sigue git solo.

### 6. Qué puede ejecutar

La foto es un `git status` y un `git add`, y ejecutaría lo que ya decía el punto 1 más el gancho `post-index-change`. Se apaga igual, y está en `Trap::nothing_runs`.

- **Uno nuevo**: `git add -A` lanza un `git status` **dentro de cada submódulo que siga en su commit**, con la configuración de ese repositorio, y ejecuta sus filtros *[medido]*. A esos no se le deja mirar: no hay nada que guardar.
- **Git LFS copia sus archivos a una carpeta que se borra al acabar la foto**, y no a una del almacén, como decía el plan. En el árbol va el texto que dice cuál es, y la copia no la lee nadie: se ahorra ese disco, y dos fotos a la vez no se estorban.
- **El almacén no puede estar dentro del repositorio**, ni en ninguna otra de sus carpetas de trabajo: desde un worktree, tampoco en la principal, donde saldría como algo nuevo. Y si los archivos del repositorio son de otra carpeta (`core.worktree`) no hay foto: llevaría lo que hubiera en ella.

### 7. Lo medido

- **Lo que tarda**, sin reservar la máquina, que estaba compilando otra cosa. Son medianas de quince fotos, tres veces: en un repositorio de dos archivos, de 330 a 520 ms; en una copia de este, con 729, de 640 a 650; con 20.000, de 540 a 780. La primera tarda de 80 a 490 más. En el mismo rato, `changes` tardaba de 180 a 230 en los tres, y un parche corto, de 40 a 65. Es más de lo que dice el plan (de 133 a 149 ms y 330): son más órdenes, y no se ha medido con la máquina quieta.
- **Lo que ocupa** el almacén después de diecisiete fotos con un archivo cambiado y uno nuevo: 1, 37 y 664 KB. Casi todo son los árboles del último commit.
- **Al azar contra un git corriente**: 2.000 repositorios con saltos de línea, atributos, índices partidos, cambios preparados y archivos movidos de todas las formas. El árbol es el mismo que da `git add -A`, y en `.git` no cambia nada. Está hecho a mano y no se queda en los tests. Encontró lo de `core.splitIndex`.
- **Los tests**: 59 más, y los de `hostile.rs` sacan también una foto, así que tardan más que antes: varios pasan de 5 s en Windows, y alguno llegó a 16 con la máquina ocupada. El de las cien fotos tarda unos 12 s él solo: son cien porque lo pide el criterio 4 del plan. **Necesita Git LFS instalado**, y si no está falla y lo dice.
- **Cambios a propósito**, en una copia: 50. Los tests notan todos menos uno, después de reforzar cinco. El que no se nota es no poner tope al contexto: git 2.55 lo admite en Windows. La revisión hizo otros 12, y dos no los notaba nada: quitar `core.attributesFile`, que ya se nota, y quitar `core.sharedRepository`, cuyo test es solo de Linux y macOS y no se ha visto fallar. Al corregirla, 22 más, sobre lo que cambió: cinco no los notaba nada, y se notan después de reforzar dos tests y añadir uno.

### 8. Límites

- **Linux y macOS**: compila y pasa clippy para los dos con la receta de la nota 0003 (paquete P15). No se ha ejecutado ahí, y hay tres tests que son solo de ellos: falta el CI.
- **Con un git más antiguo que el 2.55 no se ha probado.** Las opciones son de la 2.38 o anteriores *[de memoria]*.
- **De un submódulo con su repositorio estropeado** `git status` no dice nada, y en el árbol queda el commit que había *[medido]*.
- **El almacén solo crece.** Aquí no se quita ninguna foto: se borra la carpeta entera.
- **Lo que no ha cambiado sigue solo en el repositorio.** Si git lo borra allí (`git gc` tarda dos semanas con lo que ya no usa nadie), una foto vieja no se puede leer entera, y se dice.
- **Quien tenga su carpeta de usuario entera en git** no podrá sacar fotos de ella: el almacén estaría dentro.
- **Un filtro del usuario que no sea Git LFS** puede escribir donde quiera, también en el repositorio.
- **Lo que git ignora no sale**, ni se dice.
- **Si el sistema no deja a git cambiar la copia del índice** justo al mirar los cambios, él no lo dice, y un archivo dudoso con saltos de Windows podría salir cambiado entero *[deducido; no se ha visto]*.
- **`changes` y `leftovers` sí pueden dejar una copia en `.git/lfs`** *[medido]*: si un archivo de Git LFS cambia y ocupa lo mismo, `git status` se lo pasa a Git LFS para compararlo. No se ha tocado. P59 deja de usar `changes` para la cuenta de la barra.

### 9. Lo que queda para otros paquetes

- **P59**: que no se saque una foto con algo trabajando, y dónde va el almacén de cada sesión.
- **P53**: que lo que se ha quedado fuera no entre en el commit; `Snapshot::left_out` lleva las rutas como las da git.
- **P58**: entender el parche. Una ruta con comillas, barras invertidas o caracteres de control sale entre comillas, y las tildes, como son.
- **`AGENTS.md:97`** dice desde este paquete que con algo trabajando tampoco se saca una foto, igual que no se ejecuta `git status` ni `git diff`.
