# 0020 — `tg-review`: qué ha cambiado, los comentarios y el lote

- **Fecha:** 2026-12-28
- **Estado:** decidida el 2026-12-28 por un agente, por delegación del usuario; ver «Decisiones (2026-12-28), paquete P58». Es el paquete P58 de `docs/plan-hito-3.md` (líneas 417 a 441). El crate `crates/core/tg-review` está escrito; todavía no lo usa nadie: lo usarán `tg-core` (P60) y `tg-review-view` (P63 y P65).
- **Para qué más es esta nota:** lo que contesten los agentes de verdad al recibir un lote (P61) va aquí, en una sección al final.
- **Medido con:** Windows 11 x64 (10.0.26100), Rust 1.100.1, `similar` 2.7.0 y git 2.55.0.windows.5, el 2026-12-28. En Linux y macOS no se ha ejecutado nada.

## Resumen

- **Solo son datos**: ni git, ni procesos, ni hilos, ni agentes. De `tg-git` usa los tipos: el parche, la lista de lo que cambia y lo que no ha entrado en una foto.
- **Un parche se entiende entero o es un error.** Nunca sale con un archivo de menos.
- **Un comentario sigue a su línea solo si pone lo mismo, letra a letra**, y si ha ido a otro sitio del archivo lleva una marca que lo dice. Si no pone lo mismo se queda en su sitio, con otra marca, y se cita lo que ponía entonces.
- **El estado es del lote, y no de cada comentario**, y solo cabe uno sin resolver. De «no se sabe» no se sale solo, salvo que el agente se ponga a trabajar.
- **El lote no se puede cambiar una vez compuesto, y no lleva nada que no se vea**, salvo los cuatro caracteres que unen o separan dos letras o eligen cómo se dibuja un emoji (punto 5). Lo que se enseña es lo que se manda.

## Decisiones (2026-12-28), paquete P58

Lo de esta nota lo decidió un agente por delegación del usuario; si el usuario no está de acuerdo, se cambia.

### 1. Las piezas

| Archivo de `src/` | Qué hace |
|---|---|
| `patch.rs`, `parse.rs` | `ChangeSet`: qué archivos cambian y en qué, leído de un parche |
| `trace.rs` | A dónde han ido a parar unas líneas |
| `words.rs` | Qué palabras cambian entre dos líneas |
| `compare.rs` | Con qué se puede comparar una foto, y qué falta por guardar en un commit |
| `review.rs` | `Review`: los comentarios, los archivos vistos y los pasos de un lote |
| `batch.rs`, `text.rs` | `ReviewBatch`: el texto que se manda |
| `record.rs` | `review.json` |

Lo que cambia respecto a las formas del plan (`docs/plan-hito-3.md:422-428`):

- **Un `ChangeSet` sabe entre qué dos fotos es.** Así, al seguir los comentarios, un parche que no es de la foto en la que están no los mueve, en lugar de dejarlos en una línea cualquiera.
- **Un comentario lleva dos sitios**: dónde se escribió, que no cambia, y dónde está ahora. El primero dice de qué foto se lee lo que se comentó.
- **`CommentState` se calcula**, y no se guarda en cada comentario (punto 4).
- **`ReviewBatch` no tiene campos públicos.** Se lee, y no se puede tocar.
- **Depende de `tg-git`, por sus tipos.** La alternativa era repetir aquí `Patch`, `Difference` y `LeftOut` y pasar de unos a otros en `tg-core`: otro sitio donde perder un motivo. Que no llame a git no lo impide el compilador.

### 2. El parche

- **Las líneas de un trozo se cuentan con lo que dice su cabecera**, y no se reconocen por cómo empiezan: dentro de un archivo puede haber una línea que diga `diff --git a/x b/x`.
- **Lo que no escribe git con las opciones de `tg_git` es un error**, con el número de línea del parche y sin nada de lo que ponga: una copia, un parche binario, un trozo que no encaja con el anterior, un archivo que dice que ha cambiado y no trae en qué. Uno cortado se nota casi siempre: solo no se ve entre dos archivos, entre dos trozos o justo detrás de un cambio de nombre o de permisos, donde lo que queda es también un parche posible. `tg_git` no da nunca uno cortado: da un error.
- **Un archivo que pasa a ser un enlace, o un submódulo, es uno solo**, aunque en el parche sean dos. Se juntan si su ruta es la misma byte a byte: en Windows, dos nombres que no son UTF-8 se leen igual, y se perdería un archivo. Sus comentarios quedan marcados aunque ponga lo mismo: lo que era un texto es ahora adónde lleva el enlace.
- **Si el parche entero no cabe**, `ChangeSet::list` parte de la lista de `tg_git::Git::differences` y `fill` va poniendo lo de dentro. De un archivo sin leer se sabe que ha cambiado, y sus comentarios quedan marcados.
- **Qué está ya en un commit** sale de comparar con lo que cambia desde el último. `Unsaved::others` son los que faltan por guardar y no salen en lo que se enseña: el agente cambió algo, lo guardó y después lo deshizo. Sin decirlo, nadie sabría que falta un commit.

### 3. Cómo sigue un comentario a su línea

Con cada foto se sigue desde la anterior, como decía el plan: es una sola pregunta a git, y un archivo que cambia de nombre y además se reescribe poco a poco no se pierde. **Solo se dice que una línea es la misma si pone lo mismo.** Lo demás:

| Qué pasa | Qué se hace |
|---|---|
| La línea ha cambiado | Se queda con la que ocupa su puesto, marcado. Si no hay ninguna, con la de encima, o con la primera del archivo |
| **De varias desaparece una**, cambia o se mete otra en medio | Se queda con las que hay, de la primera a la última, y marcado. Lo que se comentó era el conjunto |
| Se escribe algo detrás de la última línea del archivo | Git la quita y la vuelve a poner, con su salto. Para el comentario es la misma |
| **El trozo se mueve entero dentro del archivo** | Se sigue **y se dice** (`Fate::Moved`), si lo que coincide con lo de alrededor tiene al menos 20 letras o números y **solo hay un sitio que se le parezca tanto**. Veinte son los que pide git para lo mismo, con `--color-moved` *[leído en la ayuda de `git diff`, 2.55.0]*: una `}` sola no dice nada, y con la función que tiene encima, sí |
| Se mueve a otro archivo | No se sigue: queda marcado. Una línea como un `use` se quita en un archivo y se pone en otro sin que tengan que ver, y el comentario acabaría donde no es |
| El archivo cambia de nombre | Va con él |
| El archivo se borra | Se dice que ya no está. Si vuelve, queda marcado: no se sabe si es el mismo |
| **El archivo no ha entrado en la foto** | Se queda en la foto de antes hasta que entre. En el árbol sale como estaba en el índice, o no sale, y sin esto un archivo abierto un momento por otro programa parecería borrado. Mientras, el lote dice que puede haber cambiado (punto 5) |
| La foto de antes ya no se puede leer | Queda marcado (`Review::lose`) |

- **Lo que se ha movido lleva su marca** porque una sentencia que se quita de una función y se escribe igual en otra da el mismo parche: sin decirlo, el comentario cambiaría de función y el agente arreglaría la que no es. Dejarlo en su sitio perdería la función entera que solo ha cambiado de orden, que es lo normal.
- **Uno marcado no deja de estarlo**, aunque la línea vuelva a poner lo de antes. Se equivoca hacia enseñar de más lo que se comentó. De varias marcas se queda la peor: lo que ha cambiado y después se mueve ya no es igual que lo que se comentó.
- **Solo se comprueba que una línea existe si el parche las trae todas**: en los archivos nuevos, los borrados y los que pasan a ser de otra clase. De los demás no se sabe cuántas tienen, y quien pinta las líneas no ofrece una que no está.
- **Un comentario en lo quitado no se mueve.** Es de un lado que ya no cambia. Si la línea de ese lado sigue estando en lo de ahora, se apunta ahí, que es donde el agente la encuentra.
- **«Visto»** se sigue igual, y se quita en cuanto el archivo sale entre los que cambian.

### 4. Los estados y los números

- **El estado es de la ronda.** Los comentarios de un lote llevan su número, y con eso no hay forma de escribir que de un mismo lote uno esté mandado y otro no, ni que haya dos sin resolver.
- **Con uno sin resolver no se compone otro**, también si es «no se sabe» y no solo si está pegado, como decía el plan: puede seguir en el cuadro del agente. Lo desbloquea el usuario con un clic. Mientras, puede escribir comentarios nuevos.
- **Los pasos están en una tabla**, en `Review::step`. Los que no se pueden dar son un error, y no cambian nada.
- **Los números salen de dos contadores que se guardan, y no se repiten nunca**, ni el de un comentario borrado ni el de una ronda que no llegó a escribirse. Un aviso que llega tarde, de un lote que el usuario ya borró, no puede dar por mandado el siguiente. El precio es que las rondas pueden saltarse un número.
- **Uno mandado no se cambia**: es lo que se mandó. Sí se puede quitar. De un lote sin resolver, ni lo uno ni lo otro.
- **La foto de la ronda es la de la vista previa**, como pedía el plan.

### 5. El lote

- **Las palabras son las del plan**, y un test compara el texto entero. Donde el plan no decía nada: «que ya no es como cuando la comenté», «igual que la que comenté en otro sitio», «de un archivo que ya no está» y «línea 12 de antes», sin más, si no se habían quitado todas.
- **Lo que se dice tiene que ser verdad al mandarlo, y no solo al escribirlo.** De lo quitado, el plan decía «que has quitado», y deja de serlo si el agente lo vuelve a poner antes. Dice «que habías quitado cuando la comenté», y el ejemplo del plan (`docs/plan-hito-3.md:122`) está cambiado.
- **Si un comentario no está en la foto del lote, se dice**: «puede haber cambiado desde que la miré». Pasa si su archivo se ha quedado fuera, y a uno de más de 20 MiB le pasa siempre, o si nadie lo ha llevado hasta ella. No es un error porque un solo archivo que no entra no dejaría mandar ninguno.
- **Se cita la primera línea que ponga algo**, sin los huecos de los lados, y siempre de la foto en la que se escribió: si no ha cambiado es también la de ahora. Si no se puede leer, el comentario va igual, sin cita.
- **Lo que no se ve se quita antes de componer**, y no al pintar. Si se quitara al pintar, el agente leería lo que el usuario no ha visto: en una línea de código que se cita cabe una frase entera escrita con las etiquetas de Unicode, que no se dibujan. Se van también los que cambian el sentido de lectura y los de control. Se quedan cuatro que tampoco se ven, U+200C, U+200D, U+FE0E y U+FE0F, porque sin ellos se rompen los emojis hechos de varios y algunas escrituras: de uno en uno y detrás de cualquier cosa que se vea, sin mirar si ahí hacen algo. En el disco queda lo que escribió el usuario.
- **Los dos trozos son la frase, en una sola línea, y todo lo demás**, que empieza por dos saltos. Si el salto fuera con la frase, ella sola pasaría de las líneas con las que algún agente la enseña como pegada.
- **Se comprueba dos veces que es el que se enseñó**: `fingerprint` es la marca que devuelve la interfaz, y `Review::start` no admite un lote si ha cambiado cualquiera de sus comentarios.
- **Un comentario de más de 16 KiB no cabría en ningún lote**, así que no se deja escribir.

### 6. Las palabras que cambian

- **Se compara cada línea con la del mismo puesto**, que es como las pone una al lado de la otra el visor de GPUI Kit *[leído en su `parser.rs`, 1.2.0]*. Los números son los que él pide: bytes de la línea leída como UTF-8.
- **Las palabras se parten aquí.** Con las reglas de Unicode, `uno.dos` es una sola, y en código son tres. Por eso `similar` va sin features.
- **Si no se parecen en un tercio, no se marca nada**: son dos líneas distintas.
- **Los topes**: líneas de 500 bytes y 32 KiB por trozo. Dos líneas sin nada en común cuestan el cuadrado de su largo, y con esos el peor trozo tarda de 25 a 40 ms *[medido]*. Con 1.000 bytes y 64 KiB eran 100.

### 7. El disco

`reviews/SESIÓN/review.json`, con `tg_settings::store`. Lleva los comentarios, dónde están, los archivos vistos y las rondas; de lo comentado, solo el sitio. Dónde está `reviews` lo dice quien llama.

- **Uno que no se entiende no se toca al leerlo**, se dice, y se aparta al guardar encima. Tampoco vale uno bien escrito que no puede ser: un número repetido, o dos rondas a la vez. De ese no se da línea ni columna, porque no está en ninguna.
- **Uno que no se puede leer ahora no da una revisión vacía**, sino un error: guardarla lo pisaría.
- **Al leerlo, un lote que se estuviera mandando o que estuviera pegado sale como «no se sabe».** Por eso se lee solo cuando no tiene la revisión nadie.
- **El problema que se enseña no repite lo que ponía el archivo.** El lector de JSON sí lo hace si un dato no es de la clase que toca, y ahí puede ir el texto de un comentario.
- **Una ruta que no es texto no se puede comentar ni marcar**, porque no se podría guardar, y con ella dejaría de guardarse todo lo demás. Solo las hay en Linux y en macOS.

## Lo medido

- **Contra git de verdad**: 8 historiales al azar de 1.500 fotos cada uno, con archivos que cambian de nombre, de permisos y de clase, líneas que parecen cabeceras, bytes que no son UTF-8 y finales sin salto, y con 0, 3 y todas las líneas alrededor. Son unos 36.000 parches y 90.000 archivos. Todos se entienden, y aplicando lo leído a lo de antes sale lo de ahora, byte a byte. De unas 480.000 preguntas por una línea, ninguna sin marca acabó en otra que no pusiera lo mismo; y en los cinco historiales en los que no había dos líneas iguales, ninguna que siguiera entera quedó como cambiada. Está hecho a mano y no se queda en los tests, y es de antes de que lo movido llevara su marca, que no cambia a dónde va cada línea.
- **Cuál es cada línea**, con un modelo que lo sabe: 4.000 archivos de 40 líneas, de 40 sentencias que se repiten, y hasta tres cambios en cada uno. De 160.000 preguntas, sin marca acabaron 302 en otra igual que no era la suya, y con la marca de movida, 222; sin esa marca eran 524. Las 302 son las que el propio parche da por no tocadas (ver «Límites»). Con los parches de `src/testing.rs`, y tampoco se queda en los tests.
- **Lo que tarda**: leer un parche de 15 MB, de 27 a 33 ms; seguir 100 comentarios en un archivo de 200.000 líneas cambiado entero, de 440 a 960. Compilado para repartir y sin reservar la máquina, que en la segunda medida estaba pasando tests.
- **Los tests**: 85, y el ejemplo de la documentación, en un segundo. Los parches de `src/patch/tests.rs` los escribió git. En los demás los escribe `src/testing.rs`, comparando con `similar`.
- **Cambios a propósito**, en copias: 150. A la primera no los notaba nada 21. El más serio era que la marca de un comentario se fuera con la foto siguiente: el código lo hacía bien, y ningún test lo miraba. Llevaron a reforzar tests y a quitar código que sobraba. De esos 150 quedan tres: dos solo cambian lo que se tarda, y el otro pide un parche que git no puede escribir. **No son todos los posibles**: la revisión encontró otros que tampoco se notaban, como quitar caracteres de la lista de los que no se ven, que se comparaba consigo misma. Ahora esa lista está escrita aparte en su test, y de 48 cambios más, en eso y en lo que corrigió la revisión, no queda ninguno sin notar.

## Lo que no está comprobado

- **Linux y macOS**: compila y pasa clippy para los dos con la receta de la nota 0003 (paquete P15). Lo tiene que ejecutar el CI, que pasa también `cargo xtask check` entero.
- **Que el texto le sirva a un agente de verdad** (P61).
- **Que el visor del kit entienda los mismos parches.** Su lector es otro, y un archivo que cambia de clase le sale dos veces *[leído, sin ejecutar]*. Lo mira P63.

## Límites

- **Entre dos líneas iguales, cuál es cuál lo dice git.** Si se quita una sentencia de una función y se escribe igual en la de debajo, y entre las dos hay poco más, git puede contarlo como que la sentencia no se ha tocado y que lo nuevo es lo de en medio *[comprobado con la 2.55.0]*. El comentario pasa entonces a la otra función sin ninguna marca. Es lo mismo que enseña el visor, y con el parche solo no se distingue de escribir algo encima.
- **En Windows, dos archivos cuyos nombres solo se distinguen en lo que no es UTF-8** salen los dos en la lista, con la misma ruta, y lo que se pregunta por la ruta da con el primero.
- **No se puede comentar un archivo entero**, ni uno que no sea de texto: un comentario es de unas líneas, como en el plan.
- **Un trozo que se mueve y además cambia de margen** queda marcado: ya no pone lo mismo, letra a letra.
- **Solo se guarda lo último que se apartó**, en `review.json.bak`: es así en todo lo de `store`. Y el archivo no puede pasar de 4 MiB, que son miles de comentarios; de ahí en adelante no se guarda, y se dice.
- **La lista de caracteres que no se ven está dos veces**, aquí y en `tg_ui::names`, porque un crate del núcleo no puede usar uno de la interfaz. Aquí se quitan algunos más. Conviene bajarla a un sitio común.

## Lo que queda para otros paquetes

- **P60**, con cada foto nueva: por cada una de `Review::behind`, sacar el parche hasta la nueva y dárselo a `follow`, con lo que se haya quedado fuera; y `lose` si esa foto ya no está (`ErrorKind::NoTree`). **Hay que hacerlo antes de componer**: si no, los números de línea serían los de antes, y el lote diría de todos que pueden haber cambiado desde que se miraron. Al mandar, en este orden: componer otra vez y comparar la marca, `start`, guardar y escribir. Si no se puede guardar, `Step::NotWritten`.
- **P60**: `Review::trees` dice qué fotos hacen falta todavía. Las demás se pueden tirar.
- **P59**: un lote corto que el agente enseñe tal cual acaba siempre en `ReviewBatch::END`, que es lo que hay que buscar. De lo que conteste: escrito sin mandar es `Step::Pasted`; que trabaja y solo se ha tecleado un Intro, `Working`; y cualquier duda, también que la sesión acabe con él pegado, `Unsure`.
- **P63 y P65**: un comentario puede no caber en lo que se enseña, porque es de otra comparación, su archivo ya no cambia o se ha quedado vacío. **Tiene que salir igual**, en la cabecera del archivo o en una lista. Uno en lo quitado se puede buscar en otra comparación con `ChangeSet::trace`. **Lo que el lote dice de cada línea se ve también en la revisión**: que ha cambiado, que está en otro sitio (`Fate::Moved`), que su archivo ya no está, y que no se ha podido volver a mirar, que es cuando su foto (`Spot::tree`) no es la última.
