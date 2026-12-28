# 0019 — `tg-worktree`: una carpeta por tarea, y quitarla sin perder nada

- **Fecha:** 2026-12-26
- **Estado:** decidida el 2026-12-26 por un agente, por delegación del usuario; ver «Decisiones (2026-12-26), paquete P33». Es el paquete P33 de `docs/plan-hito-2.md` (líneas 230 a 243). El crate `crates/core/tg-worktree` está escrito; todavía no lo usa nadie: lo usará `tg-sessions` (P40).
- **Por qué la 0019:** la 0015, la 0016 y la 0017 están guardadas (P34, P40 y las vistas), y la 0018 es la de `tg-git`.
- **Medido con:** Windows 11 x64 (10.0.26100), Rust 1.100.1, git 2.55.0.windows.5 y git-lfs 3.7.1, el 2026-12-26. En Linux y macOS, solo en el CI, desde el 2026-12-27: en verde en los cuatro runners *[ejecución 52136246653]*.

## Resumen

- **Quitar se niega ante la duda**, y dice qué se perdería, uno por uno. Para quitarla igual hay que devolverle esa lista.
- **Crear no ejecuta nada del repositorio**: ni ganchos, ni sus filtros, ni Git LFS bajando archivos. Se dice qué se ha saltado, y quien lo quiera lo pone en la orden de preparación.
- **Si la app muere a medias**, creando o quitando, la carpeta se ve como tal, no estorba y no se borra sola.
- **Dos apps a la vez** van por turnos, porque git falla si crea dos worktrees a la vez.

## Decisiones (2026-12-26), paquete P33

Lo de esta nota lo decidió un agente por delegación del usuario; si el usuario no está de acuerdo, se cambia.

### 1. Crear no ejecuta nada del repositorio

*[Medido]* con un repositorio que lo intenta todo, esto es lo que ejecuta un git corriente:

| Qué | Al crear | Al quitar |
|---|---|---|
| El gancho `post-checkout` | Sí | No |
| El gancho `reference-transaction` | Sí, veinte veces | No |
| El gancho `post-index-change` | Sí | Sí |
| Los mismos, puestos en la configuración (`hook.*.command`) | Sí | Sí |
| `core.fsmonitor` | Sí | Sí |
| Los filtros `smudge` y `process` | Sí | No |
| Los filtros `clean` | No | Sí, si algún archivo tiene la fecha tocada |
| `core.sshCommand` y `lfs.customtransfer.*`, que lanza Git LFS para bajar un archivo que falta | Sí | No |

**Se apaga todo**, y se dice en un aviso si había un gancho `post-checkout` o archivos que tenían que pasar por un filtro. El usuario ha abierto ese repositorio y va a lanzar en él un agente que ejecuta órdenes, pero crear la carpeta no debe ser lo que lo dispare sin avisar. Las dos opciones:

| | Qué se pierde |
|---|---|
| **Apagarlo** (lo elegido) | **Git LFS**: en lugar de sus archivos queda el texto que dice cuáles son, también si ya estaban bajados *[medido]*. Hace falta `git lfs pull`. **`git-crypt` y otros filtros puestos en el repositorio**: sus archivos quedan como los guarda git, y **git los ve cambiados** *[medido con un filtro de prueba]*: guardarlos así en un commit los estropearía *[deducido]*. **`husky`**: casi nada, porque su carpeta de ganchos no está en git y en una carpeta nueva no existe hasta `npm install` *[de memoria]*. **Un `post-checkout` propio** que prepare la carpeta no se ejecuta, ni siquiera uno del usuario: el de su configuración suele llamar al del repositorio |
| Dejarlo | Que el repositorio no pueda ejecutar nada antes de que el usuario lance algo en él, y que crear no use la red |

- **Quien lo quiera lo pone en la orden de preparación**, que es suya: `git lfs pull`, `git hook run post-checkout`. Para un filtro como el de `git-crypt` hay que volver a sacar los archivos, con `git rm -r -q --cached . && git reset -q --hard`: el aviso lo dice, y un test ejecuta lo que dice el aviso. Así hay un solo sitio donde se dice que sí, y no dos.
- **El `post-checkout` que instala Git LFS no se avisa**: está en todos sus repositorios, y solo marca archivos como de solo lectura.
- **Los filtros del usuario sí se usan**, como en la nota 0018.
- **La configuración puede cambiar según la carpeta y la rama** (`includeIf`): un filtro puede contar solo dentro de la carpeta nueva, y desde el repositorio no se ve. Por eso se crea sin archivos, se pregunta desde dentro y después se sacan.
- **Un repositorio puede decir que los archivos están en otra carpeta** (`core.worktree`), y sacarlos escribiría encima. Se mira antes.
- **A un clon parcial le pueden faltar archivos**, y no se le piden al remoto: se dice.
- **Los submódulos quedan sin iniciar**, con su carpeta vacía, porque bajarlos usa la red. Se dice, con la orden que los trae: `git submodule update --init`.

### 2. Qué se mira antes de quitar

`git worktree remove` se niega si hay cambios o archivos nuevos, y **no dice nada de lo demás que borra** *[medido]*. Aquí se mira todo, y cada cosa sale en la lista:

| Qué | Por qué no basta con git |
|---|---|
| Cambios sin guardar y archivos nuevos | Git los ve, salvo que la configuración los esconda (`status.showUntrackedFiles=no`) |
| Lo que git ignora | Lo borra sin decirlo. Si está igual en el repositorio, como un `.env` copiado al crearla, no cuenta: se compara byte a byte, hasta 64 MiB, y lo que pase de ahí cuenta como distinto |
| Los archivos con `assume-unchanged` o `skip-worktree` | Sus cambios no salen en ninguna parte |
| Un submódulo con algo en su carpeta, esté o no iniciado | Con la carpeta se borran sus commits. Y si no está iniciado, que es como los deja Termigod, git no dice nada de lo que alguien escriba ahí, ni con `--ignored` *[medido]* |
| Los commits de un submódulo que ya no está | Después de un `git submodule deinit` o de un `git rm` siguen en los datos del worktree, que se borran con él *[medido]* |
| Otro repositorio dentro de una carpeta de git | Git no nombra nunca lo que se llame `.git`, y si los archivos de alrededor son los suyos dice que no hay nada *[medido]* |
| Lo que ha apartado `--autostash`, y un `rebase` o un `git am` a medias | Está en los datos del worktree. Ese commit no es de ninguna rama, y lo que se ve es solo el conflicto *[medido, con `rebase` y con `merge`]* |
| Un commit suelto que no es de ninguna rama, de ningún remoto ni de ninguna etiqueta | Git acaba borrándolo |
| En Windows, una unión (`mklink /J`) | Para git es una carpeta: si alguien cambia una suya por una unión a otra igual, dice que no hay cambios |

- **Confirmar es devolver la lista.** `RemoveMode::Discard` lleva lo que el usuario ha visto, y **cómo estaba**: de cada archivo, el tamaño y la fecha, y de una carpeta, los de todo lo que lleva dentro. Si entre enseñársela y quitarla aparece o cambia algo, se niega otra vez con la lista nueva, que puede leerse igual. Por eso la lista es un tipo propio, `Losses`, y solo vale la que da `remove`. Con una carpeta ignorada de 20 000 archivos, mirarlo todo tardó 274 ms *[medido]*.
- **Se niega siempre, también confirmando**, si hay una sesión en marcha, si no se ha podido mirar todo, si alguien la cerró con `git worktree lock`, si no está dentro de la raíz o si, para git, sus archivos son los de otra carpeta: con `core.worktree` contesta de esa, y borraría esta *[medido]*. El plan decía que con «forzado» sí, menos con una sesión viva: lo que no se puede mirar no se puede enseñar, así que tampoco confirmar.
- **`node_modules` cuenta como algo que se pierde**, así que un proyecto con dependencias pedirá siempre confirmación. No hay forma de saber qué se vuelve a hacer solo; la lista dice que git lo ignora, y la vista puede enseñarlo aparte (P45).
- **De fuera de la raíz no se borra nada.** Tiene que ser `RAÍZ/REPOSITORIO/TAREA`, sin un enlace ni una unión por el camino, y estar entre los worktrees que git conoce.
- **En Windows, una unión de dentro se quita antes, solo el enlace.** Git 2.55 no pasa por ella, pero tampoco la quita: contesta que ha ido bien y deja la carpeta *[medido]*. Con versiones más antiguas no se sabe. También la que alguien haya puesto donde la rama trae un enlace, que es lo normal en quien no tiene permiso para crearlos.
- **En Windows, con un archivo abierto o con un programa que esté en la carpeta, git borra lo demás, deja eso y se olvida de ella** *[medido]*. Antes de empezar se le cambia el nombre por el mismo: Windows lo impide si hay algo abierto, y si no, no hace nada *[medido, con las dos cosas]*.
- **Lo que git no pueda borrar se queda**, y se dice que hay que borrarlo a mano.
- **Si la carpeta ya no está, no se borra nada.** Git la olvida solo a los tres meses *[leído en su documentación, `gc.worktreePruneExpire`]*. **No olvida nunca una cerrada**, y así está la que quedó a medias de crear: esa se abre *[medido]*. Hasta que git la olvide sigue en la lista, como `Missing`. Si falta la raíz entera es un error, porque puede ser un disco sin conectar.
- **La rama no se borra nunca.**

### 3. Dónde van y cómo se llaman

- **La raíz**: `%LOCALAPPDATA%\Termigod\wt` en Windows y `~/.local/state/termigod/wt`, o en `XDG_STATE_HOME`, en Linux. **En macOS también `~/.local/state/termigod/wt`**, y no con los demás datos, porque esa carpeta se llama `Application Support` y hay herramientas que no entienden un espacio.
- **De una tarea sale un nombre con letras sin tilde, cifras y guiones, en minúsculas**, de 30 caracteres como mucho, que vale para la rama y para la carpeta. «Arreglar el menú 🚀» es `termigod/arreglar-el-menu`. Así no hay que pensar en `CON`, en `..`, en puntos al final, en mayúsculas ni en un guion delante. Si no queda nada es `tarea`: el nombre que escribió el usuario lo guarda la sesión, y es el que se ve.
- **Dos tareas iguales se numeran**, `menu-2`, y no llevan un trozo de hash: el número se lee mejor, y si está libre se mira. El hash va en la carpeta del repositorio, por dónde está el principal, para que dos que se llamen igual no la compartan.
- **La rama sale de un commit y no sigue a ninguna otra**, para que un `git push` del agente no vaya a la rama de la que salió.
- **Más de 200 caracteres en Windows se dice antes de tocar el disco.** La raíz se mide sin enlaces ni nombres cortos, que es como la ve git.
- **La prueba de escritura la hace git**, que crea ahí el archivo `.git` y saca los demás, y después se ejecuta otra vez con esa carpeta como la suya. No hace falta otra.

### 4. A medias, y dos apps a la vez

- **Mientras se prepara, git la tiene cerrada**, con el motivo «Termigod lo está preparando», que se ve en `git worktree list`. Si la app muere, ese motivo sigue ahí y sale como `Unfinished`. **No se borra sola**: el usuario puede haber entrado. La siguiente tarea con el mismo nombre va en otra carpeta.
- **Quitar también se puede quedar a medias**: si la app muere, o si git tarda más de diez minutos, queda parte de los archivos. En Windows lo primero que borra es el `.git` de la carpeta, y sin él ya no sabe quitarla *[medido]*. Así que antes de empezar se guarda lo que llevaba en `RAÍZ/.uso`, en un archivo que acaba en `.quitando`. Con él sale como `Broken`, no deja empezar una sesión, y **quitarla otra vez acaba lo que faltaba**: se le devuelve su `.git` y se mira todo de nuevo, menos lo que ya se borró. *[Medido]* en una de 4000 archivos, cortando a git a los 250 y a los 400 ms: quedaban 3584 y 354 entradas, sin el `.git`, y a la segunda se quitaron enteras.
- **También sale como `Broken` la que ha perdido su `.git` de otra forma.** Esa no se quita, porque no se sabe qué había: el error dice que `git worktree repair` se lo devuelve.
- **Si git falla al sacar los archivos, se deshace**: todo lo que hay lo acaba de poner él. La rama queda, en el commit del que salía, y la siguiente vez se usa esa.
- **Si falla la copia o la orden de preparación, no se deshace nada**: se puede trabajar en ella, y se dice.
- **Quién usa cada carpeta** se sabe por un archivo bloqueado en `RAÍZ/.uso`. El bloqueo lo suelta el sistema si la app muere, y vale entre dos apps. Quedan ahí, vacíos: borrarlos dejaría un instante en que dos apps tendrían cada una el suyo.
- **Crear y quitar van por turnos en cada repositorio.** Con cinco a la vez, git falló en 5 de 80 veces, `failed to read .git/worktrees/x/commondir`, porque lee los datos de los demás mientras otro los escribe *[medido]*. Con el turno, 120 veces sin fallar. Los archivos se sacan fuera del turno, que es lo que tarda. Lo que solo pregunta, y lo que falla por eso antes de hacer nada, se repite durante un segundo.

### 5. `.worktreeinclude`

- **Tiene la forma de un `.gitignore`**, y lo lee git. Es el nombre que usa Claude Code *[de memoria]*. Se copia lo que nombra y además ignora git. Con `..` o con una ruta absoluta no nombra nada, porque git solo mira dentro.
- **En Windows, git entra en una unión como si fuera una carpeta.** Con dos que llevaban a la raíz del repositorio dio vueltas hasta acabar el plazo, medio minuto, y no se copió nada *[medido]*. Así que no se le pregunta qué archivos cumplen los patrones: dice qué ignora, que no le hace entrar; lo de dentro se recorre aquí, sin pasar por ningún enlace; y se le da la lista para que diga cuáles los cumplen. Además, cada ruta se comprueba, trozo a trozo, antes de leer y antes de escribir.
- **Otro repositorio que haya dentro no se copia**: si es otro worktree, dos carpetas compartirían sus datos.
- Lo que no se copia se dice, con el motivo. **`node_modules` de `pnpm` no sirve copiado**, porque son enlaces: es mejor la orden de preparación.

### 6. La orden de preparación

- **La ejecutan `cmd` en Windows y `sh` en los demás**, porque `npm` es un `.cmd`. Es el de `%SystemRoot%\System32`, por su ruta entera: por el nombre, la biblioteca estándar de Rust coge antes uno que haya en el `PATH` *[medido]*. Media hora y 256 MiB de salida como mucho; se puede parar, y muere con todo lo que haya lanzado. **También al acabar bien**: un servidor que deje en marcha no sobrevive.
- Se devuelven los últimos 64 KiB de lo que escribe. No queda en el disco.
- **Un programa del repositorio no gana a uno del `PATH`**: `cmd` busca primero en la carpeta en la que está, y se le quita con `NoDefaultCurrentDirectoryInExePath`.
- **Sin las variables de git que hablen de otro repositorio**, por si la app se abrió desde un gancho.

### 7. El trait

`WorktreeProvider` es el de `docs/plan.md:259-263`, cambiado: no es asíncrono, porque git bloquea y quien lo use ya tiene dónde hacerlo; `status` da la rama y el adelanto, y `changes`, aparte, los cambios, porque abre archivos y P40 los pide en otro momento; y se añaden `list` y `take`. Sin puertos ni PR.

### 8. Sin nada portado

De `worktree.rs` de Paneflow se ha leído cómo pone los nombres, cómo copia y cómo quita. El código es nuevo, así que no lleva cabecera. Dos decisiones son propias: no se fuerza nunca un borrado que el usuario no haya visto, y no se copia un `.env` si no se pide.

### 9. Lo que cambió la revisión

Otro agente revisó el paquete el 2026-12-26 y **quitó tres veces trabajo sin que saliera en la lista**: lo escrito en un submódulo sin iniciar, un repositorio dentro de una carpeta de git, y todo, con `core.worktree` en otra carpeta. De ahí salen también los demás de la tabla del punto 2 que dicen «submódulo», «repositorio» o `--autostash`; que la lista lleve cómo estaba cada cosa; `Broken`; que `.worktreeinclude` no pase por las uniones; la unión puesta donde había un enlace; abrir la que se borró a mano a medias de crear, y la ruta entera de `cmd`. Cada uno tiene un test que fallaba antes de arreglarlo.

## Lo medido

- **Lo que tarda** en un repositorio de dos archivos, con la mediana de diez: crear, 464 ms; quitar, 242; la rama y el adelanto, 116. Con 20 000 archivos ignorados en el repositorio y un `.worktreeinclude`, crear tarda 1,2 s; quitar una carpeta con otros tantos, medido una vez, 2,5 s. Sin optimizar el código, y sin reservar la máquina.
- **Los tests**: 80 en `tg-worktree` y 23 más en `tg-git`. De dos en dos, ninguno pasa de 4 s. Con todo `check` a la vez, varios pasan de 5.
- **Cambios a propósito**, uno cada vez y en una copia, en los dos crates: 62 antes de la revisión y 52 después, en lo que cambió. De los segundos, los tests notan 50, seis de ellos después de añadirles un caso. Los otros dos son no mirar el tamaño en la huella, que ya lleva la fecha, y quitar también los enlaces que ha puesto git: crear un enlace en Windows pide un privilegio, y no se ha probado.
- La revisión hizo otros 16, y los tests no notaban 11. Ahora notan los que podían perder algo. Siguen sin test: borrar el archivo a medio copiar si la copia falla y decir que no se han podido medir las rutas.
- **De los 62 primeros**, los tests notaron 43 a la primera, y once más después de añadirles un test. De los otros ocho:
  - tres quitan una de dos protecciones que hacen lo mismo: los ganchos por su evento o por su nombre, y `smudge` en blanco, que git ya no mira si `process` lo está. Quitar las dos de los ganchos sí se nota;
  - uno es comparar el tamaño antes que el contenido, que da lo mismo;
  - y **cuatro son para un instante que un test no puede provocar, o por si acaso**: no forzar a git si no hace falta, para que vuelva a mirar él; mirar otra vez la carpeta al empezar a usarla; no lanzar la orden si ya se había parado; y comprobar que la ruta de verdad es la misma, además de que no haya enlaces.

## Lo que no está comprobado

- **Linux y macOS**, como dice arriba. Hay un test que solo está ahí, el de una rama que trae un enlace, y cuatro que solo están en Windows: el de un archivo abierto, el de un programa del repositorio que se llama como uno del `PATH`, el de otro `cmd.exe` en el `PATH` y el de una unión donde la rama trae un enlace.
- **`LongPathsEnabled = 0`**, que no se ha probado. Los tests no lo dan por puesto, y dicen lo que pase en cada máquina.
- **Los git entre el 2.38 y el 2.54**. En los que admiten ganchos en la configuración y no `hook.EVENTO.enabled`, uno que solo cuente dentro de la carpeta nueva podría saltar al crearla *[deducido]*.

## Límites

- **Los commits que solo están en el historial de una carpeta** (`git reflog`), como los de antes de un `commit --amend`, no salen en la lista. En una carpeta corriente también se acaban borrando, pero tardan meses. Tampoco los que solo nombran las referencias propias de la carpeta, `refs/worktree` y `refs/bisect`.
- **Un cambio que deje un archivo con el mismo tamaño y la misma fecha** no se nota entre enseñar la lista y confirmarla.
- **En Windows, con dos uniones que lleven a la raíz de su repositorio y que git no ignore**, git no acaba de mirar: `git status --ignored` tardó 23 s y se dejó carpetas *[medido]*. Un worktree así no se quita hasta que alguien borre una, y si están en el repositorio no se copia lo que pida `.worktreeinclude`. Las dos cosas se dicen.
- **Parar no corta la copia de un archivo ya empezado**, y no hay un tope de tamaño para lo que nombre `.worktreeinclude` *[leído en el código]*.
- **Entre mirar y borrar pasa un instante.** Git vuelve a mirar los cambios si no hay nada que confirmar; lo ignorado, no.
- **Fuera de Windows, un programa que esté en la carpeta y no sea una sesión de Termigod no impide quitarla.**
- **Si el usuario cambia la raíz en los ajustes, las carpetas de antes no se pueden quitar desde la app**, y el error lo dice.
- **Dos apps con raíces distintas** sobre el mismo repositorio no comparten turno, y un agente que cree worktrees por su cuenta tampoco lo sigue: crear puede fallar, y a la segunda sale.
- **Una rama `termigod`** impide crear las demás, y se dice.

## Lo que queda para otros paquetes

- **P39**: los ajustes de la raíz y de la orden de preparación. Si no hay raíz, `tg_worktree::default_root`.
- **P40**: tener un `InUse` por sesión en marcha; ofrecer quitar las que salgan como `Unfinished` y como `Broken`; y añadir la ruta de `tg-worktree` a `[workspace.dependencies]`.
- **P45 y P46**: enseñar la lista de lo que se pierde y los avisos al crear, que ya son frases. **Al confirmar se devuelve la misma `Losses` que se enseñó**; si vuelve otra, aunque se lea igual, es que algo ha cambiado, y hay que decirlo.

## Decisiones (2026-12-27), lo que enseñó el CI en Linux y en macOS

Lo de esta sección lo decidió también un agente por delegación del usuario. Fallaban cuatro tests, y ninguno por un fallo del crate.

- **Los tres de quitar uno a medias** (`broken.rs`, en Linux) le daban a git un plazo de cero y contaban con que no le diera tiempo a borrar nada. En Linux a veces lo borraba todo antes de que se mirase cómo iba. En Linux y en macOS lanzan ahora un git que cumple todos los encargos menos abrir y quitar un worktree, que lo dejan parado: el corte llega siempre. Lo que comprueban no cambia. **En Windows siguen con el plazo de cero**: ahí no se puede poner un guion en el lugar de `git.exe`, y solo arrancar le cuesta decenas de milisegundos.
- **Uno a medio crear se corta en dos sitios, y hay un test para cada uno.** Está cerrado, así que antes de quitarlo hay que abrirlo, y con el plazo de cero es ahí donde se corta `uno_que_no_se_acabo_de_crear_ni_de_quitar`, en los tres sistemas y sin llegar a `git worktree remove`: comprueba que se apunta que se quita antes de abrirlo. Lo de después lo mira uno nuevo, `uno_que_no_se_acabo_de_crear_y_se_corta_al_quitarlo`, sin plazos e igual en los tres: con un filtro del usuario que cumple mientras el worktree está cerrado y que, cuando `git worktree remove` mira si hay cambios, escribe más de lo que se le deja. Apuntarlo después de abrirlo solo lo nota el primero, y borrar el apunte cuando se corta el borrado, solo el segundo *[medido en Windows, cambiándolo a propósito]*.
- **El del clon parcial** (`si_git_falla_a_medias_solo_queda_la_rama`, en macOS): la promesa del punto 1, que los archivos que faltan no se piden al remoto, se cumple con cualquier git desde el 2.38. Lo que no se cumplía era que al clon del test le faltaran. Está en la nota 0018, en la sección de este mismo día.
- **Sin comprobar**: el guion que se queda parado se ha probado en Git Bash, y los tests que lo usan solo se compilan aquí para Linux y macOS. Lo confirmó el CI ese mismo día *[ejecución 52131328747]*.
- **Otro que fallaba solo a veces en macOS**, `lo_que_cambia_despues_de_verlo_vuelve_a_pararlo`: no se perdía nada. Tras cada commit, git deja en marcha su mantenimiento (`git maintenance run --auto --detach`), que crea y borra `objects/maintenance.lock`; el test compara la carpeta entera antes y después, y lo pilló a medias *[visto en el registro]*. El git con el que los tests preparan sus repositorios lo lleva ahora apagado, aquí, en `tg-git` y en `tg-sessions`. Termigod no hace commits.

## Decisiones (2026-12-28), acabar de crear también va por turnos

Lo decidió un agente por delegación del usuario. Un test de `tg-core` falló una vez en Windows, y tenía razón: `matar_la_app_sin_haberles_escrito_nada_y_abrir_otra`, que crea tres sesiones a la vez. Una no se creó: `failed to read '.git/worktrees/mi-tarea/locked': No such file or directory`.

Crear y quitar van por turnos en cada repositorio, pero lo último que se hace al crear, quitarle el bloqueo, quedaba fuera. Borra un archivo que `git worktree add` lee de todos los demás, y si falta justo entonces, git no crea el suyo. Ahora también espera su turno. El test `al_acabar_se_espera_a_la_otra_app` lo repite siempre.

Un git que lance el usuario o un agente en ese instante no pide turno, y puede encontrarse con lo mismo. El suyo falla sin haber hecho nada, y basta con repetirlo.
