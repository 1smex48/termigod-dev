# 0022 — El editor: abrir, guardar y no perder nada

- **Fecha:** 2026-12-28
- **Estado:** en marcha. Es la nota de los paquetes P67 a P73 de `docs/plan-hito-3.md`: cada uno añade su sección al final. Está hecho el P68, `tg-doc`, que todavía no usa nadie: lo usarán `tg-core` (P70) y `tg-editor-view` (P71).
- **Por qué la 0022:** la 0020 y la 0021 están guardadas para la revisión (P58 y P63).
- **Medido con:** Windows 11 x64 (10.0.26100) y Rust 1.100.1, el 2026-12-28. En Linux y macOS falta el CI.

## Resumen

- **`tg-doc` no tiene el texto en memoria**: lo tiene el editor, y se le pasa entero al guardar. Lo que recuerda de un archivo es cómo era lo que se leyó.
- **En el disco hay siempre lo de antes o lo nuevo, entero.** Si no se puede guardar así, no se guarda y se dice.
- **No se pisa lo de otro**: al guardar se compara el contenido, y no la fecha.
- **En Windows se pierden los permisos puestos a mano en un archivo, y su dueño** (punto 5). Es lo que más importa de lo que se pierde sin poder avisar, y hay que decidir qué se hace antes de que el editor se use (P71 y P73).

## Decisiones (2026-12-28), paquete P68

Lo de esta sección lo decidió un agente por delegación del usuario; si el usuario no está de acuerdo, se cambia.

### 1. Qué guarda quien abre un archivo

`open(ruta)` da un `TextFile`: el texto y un `Document`. El editor se queda el texto, y quien lo abre, el `Document`. Lleva la ruta, la huella de lo que se leyó, si tenía marca BOM, cómo acababan sus líneas y, en Linux y macOS, sus permisos.

| Qué se pide | Qué contesta |
|---|---|
| `save(texto)` | Lo que no se ha podido conservar del archivo (punto 5), que casi siempre es nada. O `Changed`, `Gone`, `ReadOnly` o `NotSaved` con el motivo del sistema, y entonces el disco no se ha tocado |
| `check()` | `Same`, `Changed` o `Gone` |
| `recreate(texto)` | Vuelve a crear uno que ya no está. Si ha vuelto a haber algo, `Changed` |

- **Para guardar encima de lo de otro se vuelve a abrir**, que es verlo, y se guarda con el `Document` nuevo. No hay un «guardar de todas formas»: sería escribir encima de algo que no se ha visto. Si lo que hay ahora no se puede editar, tampoco se puede guardar encima.
- **Si no hay cambios, no se escribe**, ni para ponerle otra fecha. Tampoco si en el disco está ya lo que se iba a guardar, aunque lo haya puesto otro: eso no es un conflicto.
- **Guardar no tiene tope.** Abrir sí, 50 MB (52.428.800 bytes). Lo que alguien ha escrito no se rechaza por largo, aunque después no se pueda abrir aquí.
- **`recreate` no crea la carpeta** si tampoco está: puede ser la de una tarea que se acaba de quitar.

### 2. Lo que no se puede editar

No es un error: `open` contesta `NotEditable` con el motivo, que es una frase para enseñar en lugar del texto. Son cinco: no está, no es un archivo, pasa de 50 MB, lleva algún byte a cero (binario) y no está en UTF-8. Un error, `Unreadable`, es que ahora no se puede saber: falta permiso, lo tiene otro programa o no se llega al disco.

UTF-16 con su marca sale como «no está en UTF-8»; sin ella no se distingue de un binario. No se convierte nada: guardar en otra codificación de la que se leyó es estropear el archivo.

### 3. Los saltos de línea

El editor del kit deja `\r\n` en el texto como esté y pone `\n` al pulsar Intro *[leído en `gpui-base` 1.2.0, `src/input/base/rope_ext.rs` y `state.rs`]*. Por eso:

- **El texto se da y se recibe con sus saltos**, sin cambiarlos. Así lo que no se toca vuelve igual también con los dos mezclados, sin tener que adivinar qué línea era cuál.
- **Si todas las líneas acababan igual al abrirlo, las nuevas también**, al guardar. Si había de las dos formas, algún `\r` suelto o ninguna línea que acabara, no se toca ninguna.
- **Si acaba o no en un salto no se apunta**: lo dice el propio texto.
- **La marca BOM no va en el texto**, porque sería un carácter que no se ve, y vuelve al guardar.

### 4. Cómo se guarda

1. Se mira que el disco tenga lo que se leyó.
2. Se abre el archivo para escribir, sin escribir: cambiarlo por otro solo pide permiso en la carpeta, y así se respeta el de solo lectura.
3. Se escribe lo nuevo en un archivo aparte, en la misma carpeta, con lo que tuviera el original (punto 5), y se espera a que llegue al disco.
4. Se vuelve a leer el de antes, se mira que en su ruta siga estando ese y se le cambia el nombre al nuevo.

**Escribir en el mismo sitio, nunca.** Conservaría todo lo del punto 5 sin hacer nada, pero si la app muere a la mitad queda medio archivo. Donde no se puede crear un archivo al lado, o cambiarle el nombre, no se guarda y se dice; lo escrito sigue en la copia de lo no guardado.

**Entre volver a leer y cambiar el nombre**, en Windows nadie puede escribir en el archivo: se deja abierto sin compartirlo para escritura. A quien lo intente en ese instante le sale que está ocupado, y si alguien ya lo tenía abierto para escribir, no se guarda. Sin eso se perdía de verdad lo que otro escribiera justo ahí *[medido: con cuatro tandas de tests a la vez, falló en una]*.

**Pero sí pueden poner otro archivo en su lugar**, que es como guardan muchos programas, y leerlo lleva 0,1 ms con 10 KB, 3,5 con 8 MB y 20 con 50 MB *[medido]*. Por eso, justo antes de cambiar el nombre, se mira que la ruta lleve todavía al que se ha leído: en Windows, por su disco y su número; en Linux y macOS, también por su tamaño y sus fechas, y así se nota además si alguien ha escrito en él. Si parece otro se vuelve a leer, hasta tres veces: si siempre tiene lo que se leyó al abrirlo, es que el disco no sabe decir cuál es cada uno, y se guarda. Medido con otro programa que pone un archivo nuevo en un momento al azar de los 3 ms siguientes a acabar de escribir el nuestro, las veces que se perdía lo suyo y `save` decía que todo había ido bien:

| Archivo | Sin mirarlo | Mirándolo |
|---|---|---|
| 10 KB | 12 de 200 | 4 de 200, que puede ser azar |
| 8 MB | 37 de 40 | 5 de 40 |

Lo que queda abierto:

- **Lo que tarda el propio cambio de nombre, unas décimas de milisegundo**: en Windows, si otro pone ahí un archivo nuevo; en Linux y macOS, también si escribe en el que hay. Es lo que queda en la tabla. Con cuatro hilos que abren el mismo archivo, le suman uno y lo guardan, `save` dijo que sí 313 veces y el número acabó en 279 *[medido]*. En Linux y macOS se podría cerrar cambiando los dos nombres a la vez y mirando después qué ha salido *[deducido]*; no se ha hecho.
- También en los discos de Windows que no cambian por otro un archivo abierto (FAT y algunos de red): ahí hay que cerrarlo antes. Se sabe cuáles son probando con dos archivos vacíos, y solo si el primer intento falla *[sin probar en ninguno]*. Hacerlo en todos era otra forma de perder lo de otro: el test que lo mira falló en 19 de 32 tandas *[medido]*.

**Si lo tiene otro programa**, en Windows se intenta durante algo más de un segundo, y cada vez se vuelve a mirar. Es lo mismo que hace `tg_settings::store` (nota 0008). No se comparte su código: ese guarda un valor en JSON de 4 MB como mucho, con turnos entre dos apps, y no conserva nada del archivo de antes. Si no lo suelta, se dice que es por eso (error 32): al cambiar el nombre Windows puede contestar que no hay permiso, y entonces se le pregunta de otra forma.

### 5. Lo que tenía el archivo, además de su texto

| Qué | En Windows | En Linux y macOS |
|---|---|---|
| Permisos | **Los de su carpeta.** Los puestos a mano se pierden *[medido con `icacls`]* | Se conservan |
| Dueño y grupo | El dueño es quien guarda | Se conservan si el sistema deja; si no, se dice. A un grupo que no lo tenía no se le da nada que no pudiera cualquiera |
| Atributos (oculto, de sistema) y fecha de creación | Se conservan. **La compresión de NTFS no**: pasa a ser la de su carpeta, sin decirlo *[medido con `compact`]*. El cifrado de NTFS, sin probar | La de creación, no |
| Flujos alternativos (`Zone.Identifier`, el de lo bajado de internet) | Se conservan | No hay |
| Atributos extendidos, con los permisos con nombre de Linux | No se miran | Se conservan; si alguno no se puede, se dice |
| Permisos con nombre de macOS (ACL) y sus marcas (`chflags`) | No hay | Se pierden, sin decirlo |
| Ser el mismo archivo que otro nombre suyo (enlace duro) | Se pierde, y se dice | Se pierde, y se dice |
| Ser un enlace | Se sigue, y el enlace se queda | Igual |

- **Los permisos de Windows.** Leerlos y ponerlos pide llamar a su API con código `unsafe`, que aquí no se permite (`AGENTS.md`, «Reglas de Rust»), y en `Cargo.lock` no hay ningún paquete que lo envuelva. Ni siquiera se puede saber si un archivo los tiene. **Importa con uno que se haya cerrado a los demás en una carpeta que ellos sí pueden leer: al guardarlo, lo podrán leer.** En la carpeta del usuario no suele pasar: lo normal es que lo que hereda sea solo suyo y del administrador. Para arreglarlo hay que ampliar la regla de `unsafe` a una función, y esa decisión no es de este paquete. **Queda pendiente, y va antes de P73**, que es cuando el editor se empieza a usar: o esa función, en un cambio aparte y con su nota, o que la ventana lo advierta. Está apuntado en P71 y en P73 del plan.
- **Un enlace duro se separa.** El otro nombre sigue con lo de antes, entero. Es también lo que conviene con un gestor de paquetes que comparta así los archivos entre proyectos: editar uno no cambia los demás.

### 6. La huella

El tamaño y el SHA-256 de los bytes. La fecha no entra: una herramienta la puede dejar igual con otra cosa dentro, y dos cambios seguidos pueden tener la misma. Cuesta leer el archivo entero cada vez que se pregunta: 0,2 ms con 10 KB, 3 con 8 MB y 20 con 50 MB *[medido]*. De uno que ha crecido no se lee más de lo que hace falta para saberlo.

«Ya no está» se da por cierto tras una décima de segundo: hay programas que guardan quitando el archivo y poniendo otro. No llegar a la unidad o al servidor no cuenta como que no esté.

### 7. La copia de lo no guardado

`Drafts::new(carpeta)`, con `keep`, `of`, `discard`, `list` y `recover`.

- **El nombre es el SHA-256 de la ruta del archivo**, sin enlaces, y acaba en `.unsaved`. Dos `main.rs` no se pisan, un archivo tiene una sola copia aunque se abra por dos caminos, y en el nombre no hay nada que pueda salir de la carpeta.
- **Dentro va una línea de JSON** con todo lo que recuerda el `Document`, y después el texto tal cual. Al recuperarla sale el mismo `Document`, con la huella de entonces: si el archivo ha cambiado mientras la app estaba cerrada, `check` y `save` lo dicen como siempre, sin nada especial. Para la lista basta con leer esa línea.
- **`of(documento)` dice si ese archivo tiene copia.** Comparar la ruta con las de la lista no vale: la copia lleva la ruta con la que se abrió la otra vez, y al mismo archivo se llega por un enlace o, en Windows, con otras mayúsculas *[probado]*. En un macOS que no las distinga, sin comprobar. Si la copia está y no se entiende es un error, y no «no hay»: `keep` la quitaría igual.
- **Si la app murió entre guardar y borrar la copia**, `recover` ve que el archivo ya tiene ese texto, la borra y no devuelve nada. Si no puede leer el archivo, la recupera y la deja.
- **Una que no se entiende** sale aparte en la lista y no se borra: puede ser de una versión posterior.
- En Linux y macOS, la carpeta y las copias son solo para su dueño. En Windows tienen los permisos de la carpeta en la que estén.

### 8. Lo que puede quedar en la carpeta

Si la app muere mientras guarda, queda un `.termigod-<proceso>-<número>.tmp` al lado del archivo. En un repositorio saldría como un archivo nuevo. El siguiente que guarde en esa carpeta lo quita si tiene más de una hora: antes no se sabe si quien lo escribe sigue vivo. En Windows cuenta la más nueva de sus dos fechas, la de creación y la de modificación, porque mientras se guarda una de las dos es la del original. Mirando solo la de modificación, uno que guardaba le quitaba el suyo a otro que estuviera guardando en la misma carpeta un archivo sin tocar desde hacía tiempo: con ocho a la vez fallaban de 21 a 27 de 320, y ahora ninguno *[medido]*.

### 9. Lo que tienen que saber los demás

- **P70 y P71: el plazo de la copia lo pone quien llama.** `tg-doc` no tiene hilos ni reloj: los dos segundos sin teclear los cuenta otro, y también qué hacer con quien no para de teclear.
- **P70: antes de dejar editar un archivo hay que mirar si tiene copia, con `Drafts::of`.** `keep` sustituye a la que hubiera, aunque fuera de otra vez y nadie la haya recuperado.
- **P70: el mismo archivo se guarda de uno en uno.** Dos a la vez pueden perder lo del primero (punto 4).
- **P70: con dos apps a la vez**, la segunda vería las copias de la primera como si hubiera muerto. Aquí no se distingue.
- **P70: borrar la copia va después de guardar**, y si falla no es grave (punto 7).
- **P71: decir algo de los permisos de Windows**, o que estén arreglados antes de P73 (punto 5).
- **P71: comparar lo escrito con lo del disco** pide hacerlo sin contar los `\r`: hasta guardar, las líneas nuevas llevan solo `\n`.
- **P71: `Changed` puede ser un archivo a medio escribir** por otro. Si se carga, la siguiente vez que se pregunte saldrá `Changed` otra vez.
- **P71: cambiar los saltos de línea de todo el archivo** no se puede: al guardar vuelven a ser los que eran.
- **Todas bloquean**: con 50 MB, abrir y guardar llevan unas décimas de segundo; y si otro programa tiene el archivo, más de un segundo.

### 10. Medido, y sin comprobar

- **Los tests**: `cargo test -p tg-doc`, 64 y uno de documentación, en unos 4 segundos. El que más tarda espera a que se agote el segundo largo del punto 4. Pasan también 48 tandas, de ocho en ocho a la vez.
- **Lo que tarda**, en milisegundos, compilado con `--release` y con tres vueltas de cada uno:

  | Archivo | Abrir | Preguntar | La copia | Guardar |
  |---|---|---|---|---|
  | 10 KB | 4 a 5 | 0,2 | 1,5 a 2 | 2 |
  | 10 KB, en una carpeta con 20.000 | 4 a 5 | 0,2 | 1,5 | 7 a 8 |
  | 8 MB, 200.000 líneas | 132 a 195 | 3 | 9 a 18 | 18 |
  | 50 MB | 226 a 257 | 20 | 42 a 51 | 108 a 120 |

  Con otros programas compilando a la vez, guardar llegó a tardar el triple. Abrir se midió siempre con el archivo recién escrito, que es cuando lo mira un antivirus *[que sea por eso, deducido: preguntar lee lo mismo y tarda mucho menos]*. El último vistazo del punto 4 se añadió después: comparando las medianas de 30 guardados de cada tamaño con él y sin él, lo que cambian es lo que varían de una tanda a otra. Lo de la carpeta grande es buscar lo del punto 8.
- **Con 62 cambios a propósito** en una copia, de uno en uno, los tests notan 59. De los otros tres, uno solo cambia lo que se tarda en decir que un archivo es de solo lectura, y dos no se pueden ver sin ejecutar los tests en Linux o macOS, o sin el permiso de los enlaces. Seis no se notaban la primera vez, y llevaron a añadir o afinar tests. La revisión hizo otros 12 y no se notaban 8. Con los tests que se añadieron después, de 26, entre ellos esos 8, se notan 22.
- **Lo que ningún test comprueba**: que se espere a que lo escrito llegue al disco (`sync_all`) antes de cambiar el nombre, en un archivo y en la copia, porque solo se vería con un corte de luz; que dos archivos con el mismo número en dos discos no se confundan; y que las fechas del punto 8 se pidan al archivo y no a la lista de la carpeta, que en Windows puede ir atrasada *[de memoria]*.
- **Que muera a la mitad** se prueba con un proceso que acaba de golpe en cada paso, sin soltar nada. Un corte de luz y un disco lleno de verdad no se han probado: lo segundo se imita con el error que daría.
- **El test con un enlace a un archivo** pide en Windows un permiso especial. Sin él no comprueba nada, y lo dice. Los que usan un enlace a una carpeta no lo necesitan.
- **Nada se ha ejecutado en Linux ni en macOS**: solo pasa clippy para `x86_64-unknown-linux-gnu` y `aarch64-apple-darwin`, con la receta de la nota 0003 (paquete P15). Allí hay diez tests que en Windows no están, uno de ellos solo de Linux. Ninguno cambia de dueño ni de grupo un archivo: lo que se hace si no se puede está probado solo como cuenta. Lo de macOS que se deja de copiar (`com.apple.provenance` y `com.apple.macl`) es *[de memoria]*.
