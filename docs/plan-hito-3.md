# Plan detallado del hito 3: ciclo de revisión

Escrito el 2026-12-28 por un agente, por delegación del usuario. Detalla «Hito 3» de `docs/plan.md` (`:311-315`). Lo que decide este plan lo decidió un agente: el usuario puede cambiar cualquier punto, y quien trabaje en el hito 3 lo sigue mientras no lo haga.

Parte de `docs/plan.md`, de `docs/plan-hito-2.md`, de `AGENTS.md`, de las notas de `docs/decisions/`, de `docs/identidad-visual.md` y del código en el commit `d4e249e`. Una cita `0005:432` es la línea 432 de la nota `docs/decisions/0005-*.md`; las demás llevan el nombre del archivo. Las citas de código valen para ese commit.

**Lo que se dice de GPUI Kit es de la versión 1.2.0**, publicada el 2026-12-28, que va con `gpui` 0.3.0. El proyecto pasa a ellas justo antes de este hito (P51 del hito 2), y el código de ahora todavía compila con la 0.12.0. Sus archivos se citan como `kit:RUTA:LÍNEA`: es https://github.com/longbridge/gpui-kit en la etiqueta `v1.2.0`, dentro de `crates/`.

Marcas que lleva lo que no es una regla:

- *[medido]*: hay un dato, y se dice de dónde sale.
- *[leído]*: lo dice un documento o un código, y se cita. Lo de internet lleva su dirección; se leyó el 2026-12-28 y puede cambiar.
- *[deducido]*: razonado a partir de lo anterior, o conocimiento general. Nadie lo ha comprobado aquí.
- *[decidido aquí]*: lo decide este plan, con el motivo al lado.

Al escribirlo no se ha lanzado ningún agente, no se ha leído ningún archivo suyo y no se ha compilado nada con GPUI Kit 1.2.0.

## Resumen

- **Qué se podrá hacer al acabar**: cuando un agente termina, ver en Termigod todo lo que ha cambiado, escribir comentarios en las líneas, mandárselos juntos con un botón, volver a mirar solo lo que cambió después y, cuando está bien, aceptarlo y guardarlo en un commit. Y abrir un archivo cualquiera, retocarlo y guardarlo, con el árbol del proyecto al lado.
- **27 paquetes en seis fases**, numerados a continuación de los del hito 2: del P52 al P78.
- **Lo primero que se puede usar llega con P64**: ver los cambios de una sesión sin salir de la app. Con P65 se comenta y con P66 se acepta. El editor va detrás, y el puente con Claude Code, aparte: no frena nada.
- **Dos buenas noticias que simplifican el hito**: GPUI Kit trae ya un visor de cambios con comentarios entre las líneas, que el plan general daba por no hecho; y se puede sacar una «foto» de la carpeta con git sin tocar el repositorio *[medido]*, así que después nada vuelve a abrir los archivos con los que trabaja el agente.
- **Lo que más puede salir mal es mandar los comentarios**: acaban siendo texto pegado en el terminal de un agente. Tiene su apartado, con lo que se comprueba antes de cada paso. Ante la duda, no se manda.
- **Licencias que admitir en `deny.toml`: ninguna**, con lo que se ha mirado.
- **Estimación**: de 47 a 74 días con la medida de los hitos 1 y 2, algo más que el hito 2 (33 a 55) *[deducido]*. Si no cabe, el orden en que se recorta está escrito.

## Criterios de salida

Los dos primeros son los de `docs/plan.md:315`. Los demás salen de las notas, de `docs/identidad-visual.md` y de `docs/plan.md:419`.

| # | Criterio | Cómo se comprueba | Qué falta para poder comprobarlo |
|---|---|---|---|
| 1 | El ciclo entero: petición, edición del agente, revisión, tres comentarios enviados en un lote, aceptar y commit | (a) Un test de `tg-core`, en los cuatro runners: `fake-agent` recibe una petición, cambia dos archivos y crea otro; se pide la revisión; se ponen tres comentarios; se mandan; el agente los recibe **enteros y una sola vez**, y vuelve a cambiar un archivo; se acepta, y el commit lleva exactamente lo que se vio. (b) Con la app, en una ventana (P77). (c) Con al menos un agente de verdad (P61) | (a) P52, P53 y P55 a P60. (b) P62 a P66. (c) El permiso del punto 1 de «Lo que es del usuario» |
| 2 | Un archivo de 200.000 líneas se desplaza dentro del presupuesto | El editor de P71 con el archivo sintético de S1 (0002:191): de principio a fin con la rueda y con Av Pág, percentil 99 entre fotogramas de 2 refrescos como mucho, el mismo tope de `docs/plan.md:381`; y la app entera, con un terminal y ese archivo, en 150 MB como mucho (`docs/plan.md:386`) *[los dos topes, decididos aquí: el plan no dice cuáles son]* | P67 dice si cabe y con qué resaltado; P71 lo construye; P77 lo mide en la app |
| 3 | Nada se manda a un agente sin que el usuario lo haya pedido, ni a medias | Los tests de P55, P59 y P60: sin el pegado entre corchetes no se escribe ni un byte; con el agente trabajando o esperando respuesta, tampoco; si el usuario teclea entre medias, o si el lote no se ve en el cuadro del agente, porque hay un menú o un diálogo delante, no se pulsa Intro; y si la app muere entre pegar y pulsar, al volver no se manda otra vez | Esos paquetes |
| 4 | Mirar los cambios no le rompe una escritura al agente ni toca su repositorio | Un test compara el repositorio entero, byte a byte, antes y después de cien fotos, también con Git LFS; otro comprueba que con algo trabajando no se lanza ninguna | P52 y P59 |
| 5 | Lo que se guarda en el commit es lo que se vio | Un test cambia un archivo entre mirarlo y aceptarlo, y el commit no se hace; otro pone un gancho que cambia un archivo, y se dice cuál | P53 y P60 |
| 6 | Un archivo abierto no se pierde ni pisa lo del agente | Abrir y guardar sin tocar nada deja el archivo idéntico, byte a byte; si cambió por fuera, no se guarda encima sin preguntar; al cerrar la ventana con algo sin guardar, se pregunta; y si la app muere así, al volver está | P68, P71 y P73 |
| 7 | La revisión no gasta en reposo | 0 renders con el panel abierto y nada pasando (`docs/identidad-visual.md:390`), salvo el parpadeo del cursor mientras se escribe un comentario, que se para a los 5 s | P77 |
| 8 | Las dos pruebas que pide la nota 0005 antes de fijar el diseño de `tg-ide-mcp` | Un test reinicia su servidor hecho con `rmcp` y comprueba que acepta una conexión nueva (0005:408); y el plan B se prueba sin cuenta, con el cliente de `rmcp`, por HTTP y por WebSocket (0005:416), y con Codex, con permiso (0005:417) | P74 y P76 |
| 9 | `cargo xtask check`, `vt-suite` y `bench --quick`, en verde | CI en los cuatro runners. Ninguna cuenta de instrucciones sube más de un 2 % sin decirlo | Todo lo anterior |
| 10 | El usuario ha visto lo nuevo pintado | La app, en los dos modos, con las propuestas del punto 6 de «Lo que es del usuario» | P62 a P66, y P71 a P73 |
| 11 | Una semana de uso propio en Windows, revisando con Termigod | Lo hace el usuario (`docs/plan.md:419`). Los fallos se arreglan o se apuntan con su causa antes de cerrar | Todo lo anterior |

Si la fase E se recorta («Qué se recorta»), el criterio 8 se queda en su primera mitad o pasa al hito siguiente, y se dice.

## Cómo se mira lo que ha cambiado

Es la base de todo lo demás, y no sirve un `git diff` a secas:

- **Con algo trabajando no se puede preguntar.** `git status` y `git diff` abren los archivos de la carpeta, y en Windows eso puede romperle una escritura al agente (`docs/plan-hito-2.md:108`; es regla en `AGENTS.md:97`).
- **`git diff` no enseña los archivos nuevos**, que son lo que más conviene mirar.
- **Un agente puede haber hecho ya sus commits.** Entonces, lo que no está guardado es poco o nada, y la revisión saldría vacía. Hay que comparar con el punto del que salió la rama de la tarea. Termigod guarda hoy el nombre de la rama de la que salió (`crates/core/tg-sessions/src/record.rs:76`), y no el commit: si esa rama se borra o cambia de nombre, git ya no sabe decir cuál era el punto *[medido]*. P59 apunta también el commit.
- **Lo que se acepta tiene que ser lo que se vio**, aunque un programa toque la carpeta mientras se lee.

**La solución: una foto** *[decidido aquí]*. Git sabe guardar el estado entero de una carpeta como un «árbol», que se nombra con un identificador. Se hace con un índice aparte, copia del de verdad, y mandando los objetos nuevos a una carpeta de Termigod, con dos variables de git (`GIT_INDEX_FILE` y `GIT_OBJECT_DIRECTORY`, más `GIT_ALTERNATE_OBJECT_DIRECTORIES` para leer los del repositorio). Desde ahí todo se pregunta entre dos árboles, **sin volver a abrir ningún archivo de la carpeta**.

*[Medido el 2026-12-28 en Windows, con git 2.55.0.windows.5 y git-lfs 3.7.1, en carpetas temporales ya borradas; los tiempos incluyen un `sh` por medio.]*

| Qué | Resultado |
|---|---|
| El índice, el número de objetos y el `git status` del repositorio, antes y después | Iguales |
| Archivos cambiados, nuevos, borrados, cambiados de nombre, binarios y con espacios y tildes | Salen todos en el diff; los ignorados, no |
| Lo que ha cambiado entre dos fotos | Sale solo eso: es «lo de después de mis comentarios» |
| El árbol de la foto y el que iría al commit | El mismo identificador. Con un gancho que cambia un archivo, distinto: se nota |
| Un repositorio sin ningún commit, y uno con una fusión a medias | La foto sale, y la fusión sigue como estaba |
| Una carpeta nueva con su propio `git init` dentro | Sin commits, `git add` falla entero, con el código 128, y después git da el árbol de antes: sin mirar ese código, la revisión saldría vacía. Con commits, entra solo un enlace al suyo (`160000`), y nada de lo que hay dentro. Apartándola, la foto sale con todo lo demás |
| Un archivo que otro programa tiene abierto en exclusiva | `git add` falla entero, igual. Con `--ignore-errors` entra lo demás, acaba con el código 1 y dice cuál no ha podido leer |
| Un archivo de Git LFS cambiado | La foto lo copia en `.git/lfs/objects`, que es del repositorio. Con `lfs.storage` en la carpeta de Termigod, el repositorio queda igual, byte a byte, y el árbol es el mismo que saldría en el commit |
| En una copia de este repositorio, 728 archivos | La foto, de 133 a 149 ms; el diff, unos 42 |
| Con 20.001 archivos y uno de 200.000 líneas (9,8 MB) cambiado en tres sitios | La foto, 411 ms la primera vez y unos 330 después; el diff, unos 85, y ocupa menos de 3 KB. Con todo el contexto, unos 115 ms y 10 MB |

Zed usa también un índice aparte para sus copias (`reference/zed/crates/git/src/repository.rs:3744-3777`) *[leído]*. De ahí no se porta nada.

Lo que hay que cuidar, y va en P52 y P59:

- **Sacar la foto sí abre los archivos.** Se saca en los mismos momentos en que ya se miran los cambios sin guardar, y con la misma comprobación justo antes (`crates/core/tg-sessions/src/looks.rs:39-46`): al abrir la revisión, cuando deja de haber algo trabajando y cuando se pide. Con algo trabajando se enseña la última, con su hora.
- **No ejecuta nada del repositorio**: ni ganchos, ni sus filtros, ni `core.fsmonitor`, como las demás órdenes de `tg-git` (`crates/core/tg-git/src/command.rs:3-40`). El precio es el que ya cuenta la nota 0019 (`:38`): en un repositorio con filtros propios, como `git-crypt`, esos archivos saldrían cambiados sin estarlo. Se dice, y no se comparan.
- **Git LFS sí se usa**, porque es del usuario, pero con su almacén (`lfs.storage`) en la carpeta de Termigod. Apagarlo daría otro árbol, y no se podría comparar con el del commit.
- **Un archivo enorme**, nuevo o cambiado, se copiaría entero. Se mira antes su tamaño, y los de más de 20 MiB no entran: salen en la lista como «demasiado grande para compararlo».
- **Lo que no puede entrar se aparta, se dice, y la foto sigue con lo demás** *[decidido aquí]*: los enormes, los que no se pueden leer y las carpetas con su propio repositorio que no sean un submódulo. Salen en la lista, cada uno con su motivo, y **no van al commit**: nadie los ha visto.
- **De un submódulo solo se ve si está en otro commit**, y no lo que haya cambiado dentro, como en lo demás de `tg-git` (0018:116). Se dice.
- **La carpeta de Termigod lleva trozos del código del usuario**, en `reviews`, junto a la de las sesiones, solo para su dueño y sin salir de la máquina. Se borra al quitar la sesión, y de las fotos viejas se quedan solo las que haga falta para situar un comentario.

## Cómo le llegan los comentarios a cada agente

Es lo que más puede salir mal. No hay ningún canal común por el que mandarle un mensaje a un agente que corre en un terminal: hay que **escribirlo en su terminal**, como lo haría una persona. Cada uno tiene algo suyo, un servidor Codex y opencode, y mensajes entre sesiones Claude Code *[leído que existen; no se ha mirado si sirven para esto]*: serían tres caminos distintos, y el terminal es el mismo para todos. ACP, que es la forma común, es del hito 6.

### Lo que se sabe

| | Claude Code | Codex | opencode |
|---|---|---|---|
| Qué enseña al pegarle un texto largo | Con más de 800 caracteres o más de tres líneas, `[Pasted text #1 +120 lines]`; manda el texto entero | Con más de 1.000 caracteres, `[Pasted Content N chars]` | Con tres líneas o más, o más de 150 caracteres, `[Pasted ~N lines]`. Si se pega dos veces seguidas lo mismo, la segunda lo despliega |
| Cómo lo recibe el modelo | **Marcado como un texto pegado de otro sitio, y no escrito por el usuario** | Sin mirar | Sin mirar |
| Si se pulsa Intro mientras trabaja | Lo pone en cola, y se lo pasa en cuanto acaban las herramientas que tenga en marcha, dentro del mismo turno | Sin mirar | Tiene una orden para ponerlo en cola. Lo demás, sin mirar |
| Con un permiso delante | Sin mirar | Una letra suelta contesta: `a` lo da para toda la sesión, `d` lo niega y `c` lo cancela (0015:287) | Sin mirar |
| Fuente | https://code.claude.com/docs/en/terminal-config.md, «Paste large content», y `interactive-mode.md`, «Queue messages while Claude works» | `codex-rs/tui/src/bottom_pane/chat_composer.rs:516-518` de `openai/codex`, etiqueta `rust-v0.180.0` | `packages/tui/src/component/prompt/index.tsx:1654-1665` de `anomalyco/opencode`, etiqueta `v2.6.7` |

Todo lo de la tabla es *[leído]*. Y lo que ya se sabe de nuestro lado:

- **Si el programa pide el pegado entre corchetes, le llega entero y con sus saltos de línea; si no, cada salto de línea le llega como un Intro** *[medido con `fake-agent`, a través de ConPTY, 0012:407]*. Con un agente que no lo haya pedido, un lote de comentarios serían muchos mensajes sueltos, uno por línea, o respuestas a lo que tenga delante. En los dos casos, el carácter con el que empieza una secuencia se cambia por un espacio, así que un texto no puede cerrar los corchetes por su cuenta; en un lote se cambian además todos los de control, porque al pegar a mano pasan algunos, como el retorno de carro *[medido, 0009, paquete P55]*.
- **«En reposo» no quiere decir que se le pueda hablar**: Claude Code lo cuenta también con el inicio de sesión delante (0015:362). Con un menú abierto puede pasar lo mismo *[deducido]*, y ahí un Intro elige la opción que esté marcada. Por eso `agent-smoke` no pulsa Intro si no ve antes el texto medio segundo seguido (0015:288), y aquí se hace igual.
- **Un Intro no siempre manda, y no todo lo que hay en el cuadro se ha tecleado.** En Claude Code, `\` e Intro, Mayús+Intro y Ctrl+J meten un salto de línea; la flecha arriba trae un mensaje anterior, o los que estén en cola; y Escape dos veces con el cuadro vacío abre un menú que puede devolver el código a como estaba *[leído, `terminal-config.md` e `interactive-mode.md`]*.
- **Dos proyectos parecidos dejan el texto escrito y sin mandar.** Paneflow lo pega y, si el programa no pide los corchetes y hay saltos de línea, pregunta antes (`reference/paneflow/src-app/src/terminal/input.rs:1355-1377`). Sikemux, en ese caso, lo junta en una sola línea (`reference/sikemux/crates/sikemux-serve/src/server/session.rs:591-610`) *[leído]*.

### Qué se escribe

El texto lo compone el núcleo, y **la vista previa enseña exactamente lo que se va a mandar** *[decidido aquí]*:

```
He revisado tus cambios. Aplica estos 3 comentarios y dime al final qué has hecho con cada uno.

1. src/menu.rs, líneas 42 a 45
> let ancho = 260;
Que salga del tema, como los demás.

2. src/menu.rs, línea 80
> // TODO
Esto se ha quedado a medias.

3. src/viejo.rs, línea 12 de antes, que habías quitado cuando la comenté
> cerrar(panel);
¿Seguro que ya no hace falta?

Fin de los comentarios.
```

- **En dos trozos**: la primera frase, sola, y los comentarios. Claude Code marca lo pegado largo como traído de otro sitio, y la frase corta se queda como escrita: así lo que se le pide no parece una cita *[deducido de su documentación; se mira en P61]*.
- **La frase se puede cambiar en la vista previa**, en una sola línea, y **tiene que empezar por una letra, un número, «¿» o «¡»**. Si no, no se manda, y la vista previa dice por qué: pegar en el cuadro vacío de Claude Code un texto que empieza por `!` lo pone en el modo de órdenes *[leído, `interactive-mode.md`, «Shell mode»]*, y los comentarios irían detrás de una orden. Si se deja vacía, vuelve la de serie.
- **Las rutas, desde la raíz de la carpeta, y las líneas, las de ahora.** De una línea quitada se dice la de antes. Se cita como mucho una línea del código, cortada a 200 caracteres: el agente tiene el archivo.
- **Empieza con esa frase y acaba con texto de Termigod**, nunca con un comentario. Al principio de un mensaje, `/`, `!`, `#` y `@` significan cosas para un agente; y una `@` al final puede abrir una lista en la que Intro elige en vez de mandar *[deducido]*.
- **Topes**: 100 comentarios y 16 KiB. Si se pasa, se dice, y no se parte solo.

### Cuándo se puede

| Cómo está la sesión | Qué se puede hacer |
|---|---|
| Inactiva, o lista para revisar, y sin nada suyo trabajando | Mandar, si con ese agente está puesto que se pulse Intro (P56); si no, pegar |
| Trabajando, o con algo suyo en segundo plano | Escribir comentarios, no mandarlos: «Se podrán mandar cuando acabe». **No se ponen en cola**: se mandarían solos, sobre un código que ya es otro |
| Necesita respuesta | No se manda. «Claude Code espera una respuesta: contéstale antes» |
| Sin estado: el agente no cuenta en qué está | Solo pegar, sin Intro. Lo manda el usuario, que lo está viendo |
| No ha llegado a trabajar desde que se lanzó, también si se acaba de reanudar | Solo pegar: puede tener delante el inicio de sesión |
| Con un lote pegado y sin mandar | No se manda ni se pega otro: iría encima. «Ya lo he mandado» o «Lo he borrado» |
| Parada o terminada | «Reanuda la sesión para mandárselos». Los comentarios se conservan |
| La tiene otra ventana de Termigod | Nada |

### Los pasos

1. El usuario pulsa **Mandar 3 comentarios** y ve el texto. Lo manda con otro botón o con Intro.
2. La interfaz pide mandar **ese** texto, con una marca del que enseñó. Si entre tanto cambió un comentario o la foto, no se manda y se enseña el nuevo.
3. **Se apunta en el disco que se va a mandar**, antes de tocar nada. Si no se puede apuntar, no se manda.
4. `tg-sessions` comprueba la tabla de arriba, y que el terminal sea el mismo. Si no se puede, contesta que no ha escrito nada y por qué, y el apunte se deshace.
5. `tg-term` pega los dos trozos, y **solo si en ese instante el programa tiene pedidos los corchetes**. Lo mira el hilo que lleva el terminal, que es quien sabe los modos (`crates/core/tg-term/src/actor.rs:674`): entre preguntarlo y escribir no cabe nada. Si no los tiene, no escribe ni un byte, y el apunte se deshace también.
6. Se espera a **ver el lote en el cuadro del agente, medio segundo seguido**, y se vuelve a mirar todo. Se ve por la señal que enseña cada uno al pegarle un texto largo, como `[Pasted text`, que tiene que estar en la pantalla **más veces que antes de pegar**: la de otra ronda puede seguir a la vista. **No se pulsa Intro** si no se ve en 5 segundos, si ha cambiado el estado, si algo se ha puesto a esperar respuesta, si el usuario ha tecleado en ese terminal, o si **ya había algo tecleado y sin mandar antes de empezar**: se mandaría su frase a medias junto con el lote.
7. Se pulsa Intro, **solo si en ese instante se sigue viendo y no se ha tecleado nada**. Lo mira el hilo del terminal, como en el paso 5.
8. **Está mandado cuando el agente dice que trabaja.** Si en 10 segundos no lo dice, pone «No se sabe si le han llegado», con un botón para ir a su terminal. **No se repite nunca solo.** Es lo mismo que decidió P38 con sus dos mensajes (0015:281).

Si algo se corta entre el 5 y el 7, los comentarios quedan como «pegados, sin mandar», y lo dice. Si la app muere entre el 3 y el 8, o con un lote pegado, al volver dicen «no se sabe», y los manda otra vez el usuario si quiere: el agente ha muerto con la app, y con él lo que tuviera a medio escribir.

**Qué cuenta como «tecleado y sin mandar»** *[decidido aquí]*: cualquier tecla o pegado en ese terminal, también una flecha o Escape, y una mención del editor (P75), que escribe en el cuadro sin pasar por el terminal. **No lo borra un Intro**, que puede haber metido un salto de línea o abierto un menú. Lo borra que el agente diga que se pone a trabajar, y solo si lo último tecleado fue un Intro, sin Mayús ni Ctrl y que no vaya detrás de una `\`: lo que venga después ya es otra frase, y un agente puede ponerse a trabajar también solo, al acabar algo que tenía de fondo. Se equivoca a favor de la duda: después de interrumpir al agente con Escape, por ejemplo, el lote se pega y el Intro lo pulsa el usuario.

**Qué pasa con un lote pegado y sin mandar**, que hasta P61 es lo que hacen los tres agentes *[decidido aquí]*:

- **Se sigue escuchando la sesión.** Si el agente se pone a trabajar y desde el pegado solo se ha tecleado un Intro, el lote pasa a mandado. Si se ha tecleado algo más, puede ser el lote con unas palabras de más u otro mensaje: queda en «no se sabe», y se pregunta «¿Les has mandado los comentarios?».
- **La ronda se fija con la foto de la vista previa**, y no con la del momento del Intro: es lo que el usuario había visto. Desde ahí cuenta «desde la última vez que mandé comentarios».
- **Mandar está apagado en esa sesión** mientras tanto. A mano se puede decir siempre «Ya lo he mandado», o «Lo he borrado», que devuelve los comentarios a borrador. Con un agente sin estado es la única forma.

**Lo que no se puede evitar**: que un permiso o un diálogo se abra justo entre mirar y pulsar, y el Intro lo acepte. Es la tecla que ya va de camino, y pide que algo que estaba quieto se ponga a pedir en esos milisegundos. Por eso no se manda si hay cualquier cosa suya en marcha. **Y Codex tiene un hueco más**: un lote de menos de 1.000 caracteres lo enseña entero, sin señal, y lo que se busca entonces es «Fin de los comentarios.», que se vería también en un menú que él abra solo y que tenga donde escribir *[deducido]*. En uno que abra el usuario no, porque ha tecleado.

**La salida de siempre**: un botón para copiar el texto, que sirve con cualquier agente y en cualquier estado.

### Qué cambia con el puente de Claude Code

Poco, para esto: **el lote se sigue mandando por el terminal**. El protocolo IDE no tiene ningún mensaje que le mande un texto. Lo que añade (P75) es otra cosa:

- **Las propuestas antes de escribirse** (`openDiff`), si el usuario tiene puesto que se le pregunte. Salen en el mismo panel, con «Aceptar» y «Rechazar». En el modo automático no llega ninguna (0005:135).
- **La selección del editor**, que Claude Code acompaña a cada mensaje, y **mencionar unas líneas**, que las escribe en su cuadro sin mandarlas (0005:109-111). Desde entonces hay algo tecleado y sin mandar, y cuenta como tal.

**El plan B, si pegar no sale bien con algún agente** (P61): en su definición se apunta que solo se pega y no se pulsa Intro. Y si ni pegar, se escribe el lote en un archivo de la carpeta de la sesión y se le teclea una sola línea que lo nombre; tiene la pega de que el archivo sale en la propia revisión, y por eso no es lo primero.

## Lo que ya trae GPUI Kit

*[Leído en su código, en la etiqueta `v1.2.0`, y en https://docs.rs/gpui-component/1.2.0/. Nada de esto se ha compilado ni visto en una ventana.]*

### El visor de cambios

`gpui_component::diff` pinta un parche de git de varios archivos en una sola lista, y solo lo que se ve: en una columna o en dos, con cabecera por archivo que se pliega, contexto que se despliega, resaltado de sintaxis y selección de texto y de líneas, también con el teclado (`kit:component/src/diff/mod.rs`). Y lo que hace falta para comentar:

- `DiffAnnotation` mete **contenido nuestro debajo de una línea** (`:162-218`), y `on_add_annotation` da el botón de añadir junto a la línea o al final de las seleccionadas (`:549-558`).
- Una posición es el archivo, el lado y el número de línea (`document.rs:31-56`), que es justo lo que hay que guardar de un comentario.
- **No calcula diferencias ni lee archivos**: se le da el parche. Encaja con las capas.

Lo que no encaja tal cual:

- **Los colores.** Pone detrás de una línea cambiada el color de éxito o de error al 12 %, y detrás de las palabras cambiadas, al 30 % (`:1976` y `:2313`). El segundo no vale: con nuestro resaltado, el peor contraste baja a 3,08 en el modo claro y a 3,24 en el oscuro, y `docs/identidad-visual.md` pide 4,5 *[calculado con la fórmula de WCAG y los colores de ese documento]*. El primero da 4,76 o más. Se apagan los dos y se ponen los nuestros, que ya están en el tema (`crates/ui/tg-ui/src/theme.rs:188-203`), con `DiffDecoration` y `DiffSpanHighlight` *[que baste con eso, deducido]*. Qué palabras cambian lo calcula entonces el núcleo (P58).
- **Sus textos salen en inglés** si nadie le dice otra cosa (`kit:component/src/lib.rs:143`), y hoy no se lo dice nadie en `crates/`. Tiene los del diff en español. Es una línea, `set_locale("es")`, y cambia también los de otros componentes.

### El editor

- **¿Abre un archivo de 200.000 líneas?** Con la 0.12.0, sí *[medido en S1]*: crearlo tardó 7 u 8 ms, el salto a cualquier línea era inmediato y el percentil 99 entre fotogramas estaba entre 4,4 y 4,6 ms a 240 Hz (0002:262-263). **El coste fue la memoria: unos 376 MB para 8,6 MB de texto** (0002:158), con el resaltado de tree-sitter encendido, y 2,4 s de CPU para analizarlo. **Con la 1.2.0 no se ha medido.** Su `README.md` habla de rendimiento estable con 200.000 líneas, y el comentario de su constructor, de «up to about 50K lines» (`kit:base/src/input/base/state.rs:19114`). Sus notas de versión dicen que ya no guarda datos por línea con el ajuste de línea apagado, que es como se midió: puede haber bajado *[deducido]*. Lo mide P67.
- **El editor es el dueño del texto y de deshacer.** Da el texto sin copiarlo (`text()`), y avisa de cada cambio.
- **No sabe de archivos**: ni codificación, ni guardar, ni si cambió por fuera.
- Tiene marcas en el margen por línea (`LineDecoration`), buscar y sustituir, y huecos para un servidor de lenguaje, que son del hito 5.

### El resaltado: dos formas

| | `syntect` | `tree-sitter` |
|---|---|---|
| Lenguajes | Unos 200, en un solo paquete | Los que se pidan, uno por paquete |
| Paquetes nuevos | `syntect` 5.3.0, `two-face` 0.4.5, `fancy-regex` y `bincode` | `tree-sitter` 0.27.2, `tree-sitter-language`, `streaming-iterator`, el de JSON, que va siempre, y uno por lenguaje |
| Lo que se baja, comprimido | Unos 4,4 MB | Unos 5,4 MB con 16 lenguajes |
| Licencias | MIT, y MIT o Apache-2.0. **Dentro lleva las definiciones de otros**, con sus avisos | Todas MIT, en las que se han mirado |
| Mantenimiento | **`bincode` ya no lo tiene**: aviso RUSTSEC-2025-0141, del 2025-12-16, sin arreglo. `check` no falla por él, porque llega de forma indirecta y `deny.toml` solo lo mira en lo que se pide directamente | Sin avisos en RustSec a 2026-12-28, en `tree-sitter`, `tree-sitter-language` y `streaming-iterator` |
| Compila C | No | Sí |
| Qué sabe | Colores, línea a línea | Además, la estructura: plegar por bloques |

**Se empieza con `syntect`** *[decidido aquí]*: en una revisión sale cualquier lenguaje, y el visor analiza trozos sueltos, no archivos enteros. Cambiar es una feature en `Cargo.toml`, y los nombres de color son los mismos. **Lo confirma o lo tumba P67**, con el archivo de 200.000 líneas, y pesando también lo de `bincode`: hoy no es un fallo, pero si sale uno nadie lo va a arreglar. Si con ninguna de las dos cabe, el resaltado se apaga a partir del tamaño que salga, como manda la nota 0002 (`:1112`). tree-sitter vuelve a mirarse en el hito 5.

### El árbol y las listas

`Tree` pinta solo las filas que se ven y pliega carpetas (`kit:base/src/tree.rs`). Vale para el árbol de archivos dándole las carpetas según se abren. En el dock no cambia nada de lo que hace falta para un panel más.

## Lo que ya no cuadra con el plan general

1. **«GPUI Kit no tiene revisión de diffs» (`docs/plan.md:76`)**: ya la tiene, desde antes de la 0.12.0 (`reference/gpui-kit/crates/component/src/diff/`). Lo que era la pieza de interfaz más cara del hito pasa a ser darle datos, colores y comentarios.
2. **`tg-doc` se queda en la mitad (`docs/plan.md:186`).** De «búfer de texto, deshacer, tree-sitter, diff», el texto, deshacer y el resaltado son del editor del kit, y el diff lo hace git. Tener otro búfer al lado sería mantener dos copias iguales en cada tecla. *[decidido aquí]*: `tg-doc` lleva lo que el kit no sabe: abrir y guardar un archivo sin estropearlo, saber si ha cambiado por fuera y guardar una copia de lo no guardado. En el hito 5, cuando haya que hablar con un servidor de lenguaje, se vuelve a mirar.
3. **`imara-diff` y `ropey` (`docs/plan.md:79`) no hacen falta.** Las diferencias, y a qué línea ha ido a parar un comentario, salen de git, entre dos fotos. Para las palabras que cambian dentro de una línea basta con `similar`, que ya está en `Cargo.lock` por GPUI Kit.
4. **«`tg-review` parte de los diffs del worktree» (`docs/plan.md:313`)**: sí, pero no con `git diff` sobre la carpeta, por los cuatro motivos de «Cómo se mira lo que ha cambiado».
5. **tree-sitter (`docs/plan.md:186`)**: se empieza con `syntect`. Los 41 nombres de color de `docs/identidad-visual.md:283` siguen valiendo; con `syntect` hay algunos que no saldrán nunca *[deducido]*.
6. **El panel de revisión estaba en `tg-agents-view` (`docs/plan.md:199`).** Ese crate ya tiene 14.111 líneas, con sus tests *[medido]*. Va en uno nuevo, `tg-review-view` *[decidido aquí]*: se compila aparte y lo puede hacer otro agente a la vez.
7. **Una pestaña de la ventana no puede llevar un archivo.** `PanelSpec` tiene que poder copiarse (`crates/core/tg-types/src/layout/node.rs:65-72`), y una ruta no se puede. *[decidido aquí]*: la zona del editor es **un solo panel**, con sus propias pestañas de archivos y el árbol dentro. Qué archivos había abiertos se guarda aparte. El panel de revisión sí es uno por sesión, porque una sesión es un número.
8. **Vigilar la carpeta (`docs/plan.md:187`) estorba.** En Windows, tener abierta una carpeta para vigilarla puede impedir quitar el worktree: antes de borrar se le cambia el nombre para saber si hay algo abierto (0019:70) *[que un vigilante lo impida, deducido]*. Y un `npm install` son miles de avisos. *[decidido aquí]*: el árbol se pone al día al abrir una carpeta, cuando un agente acaba, al volver a la ventana y a mano. Sin vigilante.
9. **«Selección, diagnósticos y diffs» para los agentes (`docs/plan.md:70`)**: diagnósticos no habrá hasta el hito 5, porque salen de un servidor de lenguaje. Hasta entonces el puente contesta que no hay ninguno, que es verdad.
10. **El trait `EditorContext` (`docs/plan.md:265-272`)** es el de la nota 0005 (`:227-245`), y la revisión no pasa por él: `DiffRequest` es solo del puente. `ReviewBatch` y lo que pide revisar, que la nota 0015 (`:48`) dejó para este hito, son tipos de `tg-review`.
11. **El presupuesto de `docs/plan.md:377-387` no tiene ninguna fila para el editor.** Los topes que faltan están en el criterio 2.
12. **El editor comparte proceso con el núcleo del terminal.** La nota 0004 (`:623-627`) pide volver a mirarlo ahora: un fallo de memoria de libghostty se llevaría también lo que no esté guardado. *[decidido aquí]*: no se adelanta `tg-ptyhost`, que es del hito 4. `tg-doc` guarda una copia de lo no guardado cada pocos segundos, y así se pierde como mucho eso.
13. **El estado de un agente no dice si va a hacer caso.** Que un lote esté mandado se sabe porque el agente se pone a trabajar, y nada más. Si ha entendido los comentarios se ve en los cambios que hace.
14. **La nota 0005 (`:202`) no sabía si `"type": "ws"` estaba admitido** en un servidor MCP normal de Claude Code. Ahora está documentado, con HTTP, que es lo que recomienda *[leído, https://code.claude.com/docs/en/mcp.md]*. Codex admite HTTP y procesos, y no WebSocket *[leído, https://learn.chatgpt.com/docs/extend/mcp]*.

## Lo que ha decidido este plan

Vale mientras el usuario no diga otra cosa. El motivo está en el sitio que se cita.

| Decisión | Dónde |
|---|---|
| Lo que se revisa es una foto de git guardada aparte, y no la carpeta | «Cómo se mira lo que ha cambiado» |
| En una sesión con su worktree se enseña todo lo de la tarea, también lo que el agente ya haya guardado; en una carpeta compartida, solo lo que no está guardado | P58 |
| Mandar es pegar en el terminal y pulsar Intro, y no se pulsa ante la menor duda | «Cómo le llegan los comentarios a cada agente» |
| Nada se pone en cola: con el agente trabajando no se manda, ni entonces ni después solo | El mismo sitio |
| Hasta que se pruebe con el de verdad, a un agente se le pega sin pulsar Intro | P56 y P61 |
| No se pulsa Intro si no se ve el lote en el cuadro del agente, y uno pegado sin Intro se sigue hasta saber qué ha sido de él | «Los pasos» |
| Aceptar es hacer el commit de los archivos elegidos, enteros. Ni por trozos ni deshacer cambios. Si el agente ya lo ha guardado todo, es dar la revisión por buena, sin commit | P53 y P66 |
| Lo que no puede entrar en la foto se aparta y se dice, y no va al commit | P52 y P53 |
| El commit se hace como en un terminal, con sus ganchos, y se dice antes cuáles hay | P53 |
| El visor y el editor son los de GPUI Kit; `tg-doc` no tiene otro búfer | «Lo que ya no cuadra», 1 y 2 |
| `syntect`, si P67 no dice otra cosa | «El resaltado: dos formas» |
| Un crate nuevo para la vista de la revisión | «Lo que ya no cuadra», 6 |
| Una sola zona del editor, con sus pestañas y su árbol, y sin vigilar la carpeta | «Lo que ya no cuadra», 7 y 8 |
| El puente con Claude Code, apagado de serie | P75 |
| La revisión va antes que el editor, y el puente, aparte | «Orden, y qué va a la vez» |

## Lo que es del usuario

En orden de lo que más frena. **Mientras no conteste, se sigue con lo recomendado**, salvo en el punto 1, que se espera.

1. **Permiso para probar con agentes de verdad** (P61 y P76). Solo se lanzan con permiso expreso de quien tiene la cuenta, y para un número de mensajes. **Recomiendo**, por agente, los tres de P61, en un repositorio de juguete: «cambia esta línea de este archivo» y un lote con tres comentarios, en el modo en el que edita sin preguntar; y el primero otra vez en el modo de serie, para ver qué hace con un permiso delante, que no se contesta. P76 pide además unos nueve a Claude Code, los del ciclo de `openDiff` de la nota 0005 (`:325-329`) y dos a la vez, y dos a Codex. **Se espera**: sin él, a los agentes se les pega el lote y el Intro lo pulsa quien los usa, y el puente sale marcado como sin probar.
2. **Que Termigod escriba un archivo en la carpeta de Claude Code** (P75). El puente no se puede encontrar de otra forma: hace falta `ide/PUERTO.lock` dentro de su carpeta de configuración, que es donde lo ponen los demás editores *[leído, https://code.claude.com/docs/en/jetbrains.md]*. Hasta ahora la regla era no tocar nada de los agentes, y hay un test que lo vigila (criterio 8 del hito 2). **Qué lleva dentro**: el número de proceso de Termigod, la ruta de la carpeta de la sesión, el nombre «Termigod» y una clave al azar (0005:65-69). Cualquier programa del usuario puede leerla y llamar al servidor (0005:275): por eso cambia cada vez, solo vale en `127.0.0.1`, y aceptar una propuesta pide siempre un gesto. Si no existe la carpeta `ide`, se crea. Si la app muere, el archivo se queda, con una clave que ya no abre nada, hasta que Claude Code lo ve y lo quita *[que lo quita él, deducido en 0005:80]*. **Recomiendo** permitir solo ese archivo, creado y borrado por Termigod y sin leer nada más, con el puente **apagado hasta que lo encienda el usuario** en los ajustes.
3. **El commit ejecuta los ganchos del repositorio** (P53). Todo lo demás que hace Termigod con git los apaga. **Recomiendo** dejarlos aquí: es lo que haría `git commit` en un terminal, hay proyectos que comprueban con ellos lo que entra, y lo pide el usuario con un botón. Antes se dice cuáles se van a ejecutar, y hay una casilla para no ejecutar ninguno.
4. **Qué pasa después del commit.** Queda en la rama de la tarea, y llevarlo a la principal no está en este hito ni en ninguno. **Recomiendo** dejarlo así ahora, con un botón que copia la orden (`git merge termigod/arreglar-el-menu`), y decidirlo con la semana de uso.
5. **Licencias: ninguna que admitir**, con lo que se ha mirado en crates.io el 2026-12-28. Falta el árbol entero de `rmcp`, que solo se sabe al añadirlo (P74):

   | Dependencia | Licencia | Para qué |
   |---|---|---|
   | `syntect` 5.3.0 | MIT | El resaltado |
   | `two-face` 0.4.5 | MIT o Apache-2.0 | Las definiciones de los lenguajes. **Dentro van las de otros autores, unos 90 avisos, y `cargo-deny` no los ve**: casi todos son MIT o Apache-2.0, y hay cuatro BSD, tres WTFPL y dos Unlicense, contados por sus frases *[medido en su lista, `generated/acknowledgements_full.md`]*. WTFPL y Unlicense no están en `deny.toml`. No impiden usarlas con la GPL *[deducido]*, y sus avisos tienen que ir con la app: es de P62 |
   | `tree-sitter` 0.27.2 y 16 lenguajes | MIT, todas | La otra opción para el resaltado, si lo pide P67 |
   | `similar` 2.7.0 | Apache-2.0 | Las palabras que cambian en una línea (P58). Ya está en `Cargo.lock`, por GPUI Kit |
   | `ignore` 0.4.35 | Unlicense o MIT | El árbol y la búsqueda (P69). Ya está en `Cargo.lock`, por GPUI Kit |
   | `grep-searcher` 0.1.18 y `grep-regex` 0.1.15 | Unlicense o MIT | Buscar en los archivos (P69) |
   | `nucleo-matcher` 0.3.1 | MPL-2.0, que ya se admite | Encontrar un archivo por su nombre (P69) |
   | `rmcp` 3.17.0 | Apache-2.0 | El servidor MCP (P74). Sus cuatro avisos de RustSec están arreglados desde la 3.9.0 |
   | `hyper` 1.13 y `hyper-util` 0.1 | MIT | Abrir el puerto HTTP, que `rmcp` no lo hace (P74). Ya están en `Cargo.lock`, por GPUI Kit |
   | `reqwest` 0.13, sin TLS | MIT o Apache-2.0 | El cliente HTTP de `rmcp`, solo para los tests (P74). No está en `Cargo.lock` |
   | `tokio-tungstenite` y `tungstenite` 0.30.0 | MIT, y MIT o Apache-2.0 | Su WebSocket (P74) |

   **Lo que se baja al compilar**, comprimido: unos 4,4 MB por `syntect` (o 5,4 por tree-sitter), y entre 1 y 2 por lo demás *[lo primero, sumado de crates.io; lo segundo, deducido]*. Bajarlo en una máquina pide permiso de quien la usa. Lo de GPUI 0.3.0 es del hito 2.
6. **Cómo se ve lo nuevo**, que no está en `docs/identidad-visual.md`. Mientras no conteste, se pinta así, y cada paquete lo apunta en ese documento como propuesta:

   | Lo que se propone | La alternativa |
   |---|---|
   | La revisión, en una pestaña junto a su sesión | Dividida, con el terminal al lado |
   | Una columna, y dos si el usuario lo elige | Dos de serie en una ventana ancha |
   | Los archivos en una lista a la izquierda, con su `+12 −3`, que se pliega si el panel es estrecho | Solo las cabeceras |
   | Un comentario, en una tarjeta debajo de su línea, con el borde de un control y sin granate | En una columna aparte |
   | «Mandar 3 comentarios» y «Aceptar», arriba a la derecha; solo el que toca lleva el relleno granate | Los dos iguales |
   | El árbol de archivos, a la izquierda, dentro de la zona del editor | En la barra de sesiones |
   | Un archivo sin guardar, con un punto en su pestaña | Un asterisco |

7. **Ver la app** (criterio 10) y **la semana de uso** (criterio 11).

## Lo que arrastra del hito 2

**Bloquea parte del hito**:

- **Subir a GPUI 0.3.0 y GPUI Kit 1.2.0**, que es el cierre del hito 2 (P51). Sin eso no empiezan P62, P67 ni nada de las fases C y D con interfaz. Las fases A y B, y P74, no lo necesitan.

**No bloquea, y conviene saberlo**:

- **Nadie ha visto todavía a un agente de verdad trabajar en Termigod**: falta casi toda la tabla de P38 (0015:314-333). P61 se apoya en ella: si «trabajando» no llega como se espera, tampoco se sabrá si un lote ha llegado. Conviene hacer P38 antes, o a la vez, con el mismo permiso.
- La semana de uso, ver lo pintado, y ver y pulsar un aviso en la pantalla.
- Lo que falta para repartir la app: licencias de terceros, actualizaciones y firma. Este hito añade avisos a esa lista (punto 5).
- Las nocturnas, que todavía se lanzan a mano.

**Se arregla de paso**: hoy, al acabar una sesión, la barra dice cuántos archivos tienen cambios y no hay forma de verlos. P64 pone ahí el camino.

## Reglas para todos los paquetes

Valen las de `docs/plan-hito-1.md:75-94` y las de `docs/plan-hito-2.md:189-200`. Además:

- **Hecho** es que `cargo xtask check` pasa en los cuatro runners y que la orden de «Hecho cuando» da lo que dice.
- **Nadie llama a git sobre la carpeta de una sesión por su cuenta.** Se pide a `tg-sessions`, que sabe si algo trabaja en ella. Entre dos fotos ya guardadas sí se puede preguntar cuando se quiera.
- **Toda orden nueva de `tg-git` dice qué puede ejecutar**, y va en `Trap::nothing_runs` o en `adding_runs_nothing` (`crates/core/tg-git/tests/git/hostile.rs:67`). La única que sí ejecuta cosas del repositorio es el commit, y también se prueba que ejecuta esas y no otras.
- **El texto de un comentario es del usuario**: no se registra en ningún sitio, ni sale en un `Debug`.
- **Un comentario, una ruta y un trozo de código pueden llevar cualquier carácter.** Al pintarlos se quitan los que cambian el sentido de la escritura, como ya hacen los nombres (`tg_ui::names`).
- **Lo de GPUI y GPUI Kit se lee en `reference/` o en la caché de cargo**, que trae el mismo código sin los ejemplos (`AGENTS.md:78`), y siempre en la versión fijada: una copia de antes del 2026-12-28 es de otra.
- **Ningún test usa la configuración de git de quien lo lanza, ni lanza un agente de verdad, ni usa la red.**
- **La nota siguiente es la 0020.** Se reservan: 0020, `tg-review` y cómo se manda un lote (P58); 0021, `tg-review-view` (P63); 0022, el editor: `tg-doc`, `tg-project` y `tg-editor-view` (P67); y 0023, `tg-ide-mcp` (P74). Lo de un crate que ya tiene nota va al final de la suya.

## Paquetes

El tamaño está en días, con la misma medida que en los hitos 1 y 2, para poder comparar *[deducido]*.

### Fase A. Piezas sueltas del núcleo

#### P52. `tg-git`: la foto, y lo que hay entre dos

- **Depende de**: nada. **Tamaño**: 2 a 3.
- **Qué**: lo de «Cómo se mira lo que ha cambiado».
  - `snapshot(carpeta, almacén)`: saca la foto y da el identificador del árbol, y qué se ha dejado fuera y por qué. El almacén es una carpeta que da quien llama, y ahí va también el de Git LFS (`lfs.storage`).
  - **Lo que se deja fuera, sin que falle lo demás**: las carpetas con su propio repositorio, que se apartan antes (`git ls-files --others --exclude-standard` las da acabadas en `/`, sin entrar en ellas *[medido]*); los enormes; y lo que git no pueda leer, con `--ignore-errors`. De `git add` valen solo los códigos 0 y 1; con otro no hay foto, y se dice. Uno que no se puede leer se queda en el árbol como estaba: hay que decirlo, o parecería que no ha cambiado.
  - `diff(árbol, árbol)`: el parche, con los cambios de nombre (`-M`), sin programas de fuera (`--no-ext-diff`, `--no-textconv`) y con el contexto que se pida; para un archivo o para todos. **Con `git diff-tree -p` y no con `git diff`**, que hace caso a la configuración del usuario: con `diff.noprefix` y `color.ui = always` sale sin `a/` ni `b/` y con códigos de color, y `diff-tree` lo da como siempre *[medido]*. `core.quotePath`, que cambia cómo se escriben las tildes de una ruta, se fija aparte: ese sí le afecta *[medido]*.
  - `merge_base` con la rama de la que salió; con el commit de salida, si esa rama ya no está; y el árbol vacío si no hay ningún commit.
  - `read(árbol, ruta)`: un archivo tal como estaba.
  - Qué filtros propios tiene el repositorio, para decir qué no se puede comparar.
- **Qué no**: no guarda nada en el repositorio, ni decide cuándo se llama, ni entiende el parche.
- **Tests**: cada fila de la tabla medida, con las tres de lo que se aparta y la de Git LFS; un submódulo; un enlace; una ruta de más de 259 caracteres; un archivo de 21 MiB, nuevo y cambiado; con `core.autocrlf`, `diff.noprefix`, `diff.mnemonicPrefix`, `color.ui = always` y `core.quotePath` del usuario, el mismo parche; sin la rama de la que salió; un repositorio que a su vez toma los objetos de otro; dos fotos a la vez; un almacén borrado a mano; y las trampas de `hostile.rs`.
- **Hecho cuando**: `cargo nextest run -p tg-git`, y un test compara el repositorio entero, byte a byte, antes y después de cien fotos. Lleva un archivo de Git LFS que cambia entre una y otra. **Hecho en local el 2026-12-28**, por delegación del usuario (nota 0018, «Decisiones (2026-12-28), paquete P52»). Cambia cuatro cosas de lo de arriba: la receta de «Cómo se mira lo que ha cambiado» le cambiaba la fecha a objetos del repositorio, así que se hace en más pasos y tarda más; Git LFS copia a una carpeta que se borra al acabar cada foto, y no al almacén; lo que pasa por un filtro del repositorio se aparta como lo demás; y hay una consulta más, `differences`, la lista de lo que cambia, para cuando el parche entero no cabe y para P53.

#### P53. `tg-git`: el commit

- **Depende de**: P52. **Tamaño**: 1 a 2.
- **Qué**: guardar los archivos elegidos **si son los que se vieron**.
  - Antes: se niega con una fusión o un `rebase` a medias, sin rama, o si el repositorio tiene filtros propios, y dice que se haga en el terminal.
  - **Qué falta por guardar** sale de comparar el último commit con la foto, sin abrir la carpeta. Si no falta nada, porque el agente ya hizo sus commits o porque ya se aceptó, contesta «no hay nada que guardar» y no llama a `git commit`, que fallaría *[medido]*.
  - **No entra nada que no estuviera en la foto**: ni lo que ella dejó fuera, ni un enlace nuevo a otro repositorio que no sea un submódulo de `.gitmodules`. Parecería guardado, y no lo estaría.
  - Prepara los archivos, comprueba que el árbol que saldría es el que se vio, y si no, deja el índice como estaba y lo dice.
  - El mensaje va por la entrada, nunca en los argumentos. Con el autor, la firma y los ganchos del usuario; `hooks()` dice antes cuáles se van a ejecutar.
  - **Sin ganchos, si se pide**, y entonces **ninguno**. No vale la opción de `git commit` para eso: solo quita `pre-commit` y `commit-msg` *[leído, https://git-scm.com/docs/git-commit y https://git-scm.com/docs/githooks]*. Se apagan como ya hace `tg-git` al crear un worktree (`crates/core/tg-git/src/command.rs:185-203`), y a su lista de sucesos (`:141-146`) se le añaden los de un commit. *[Que con eso no salte ninguno, deducido: lo prueba este paquete.]*
  - Sin ventana y sin poder preguntar nada: si hace falta una contraseña que se pide en el terminal, falla y se dice.
  - Después: dice qué commit es y, si un gancho ha cambiado algo, qué archivos. Si falla, el índice vuelve a como estaba, con lo último que haya dicho git o el gancho.
  - Se puede parar, y tiene un plazo de diez minutos: hay ganchos que pasan los tests.
- **Qué no**: no hace `push`, ni corrige un commit, ni fusiona. No pone ninguna línea de autoría.
- **Tests**: todos los archivos y solo algunos; uno que cambia entre mirar y guardar; lo que el agente tuviera ya preparado y no se elige, que se queda preparado; un gancho que falla, uno que cambia un archivo y uno que no acaba; sin nombre ni correo; el índice bloqueado por otro; un mensaje con comillas, tildes y varias líneas; con todo ya guardado; con una carpeta que lleva su propio repositorio, un archivo enorme y uno que no se puede leer; que se ejecutan los ganchos y nada más; y que sin ganchos no se ejecuta ninguno, ni los de la carpeta ni los de `hook.*.command`, con uno puesto en cada suceso de un commit.
- **Hecho cuando**: `cargo nextest run -p tg-git`.

#### P54. `tg-types`: el panel de una revisión

- **Depende de**: nada. **Tamaño**: 0,5 a 1.
- **Qué**: `PanelKind::Review(SessionId)`, y `LayoutSpec::FORMAT_VERSION` pasa a 3; se siguen leyendo la 1 y la 2 (`crates/core/tg-types/src/layout/spec.rs:59`).
- **Lo que toca de otros crates**, por la excepción de `AGENTS.md:62`: en `tg-shell`, los sitios que tratan los tipos uno a uno: `class`, `empty_texts`, `panel_name`, `panel_state` y los de `picker.rs`, `terminal.rs` y `shell/sessions.rs`; y `panel_spec`, que compila sin tocarlo y sin él la ventana pierde el panel al abrirse *[medido]*. `class` es la clave con la que se busca quién hace un panel (`crates/ui/tg-shell/src/panel.rs:60-66`), así que para este tiene que dar una que no dependa de la sesión. Sale de momento como una zona vacía.
- **Tests**: ida y vuelta; las tres de fábrica escritas en la 1 y en la 2 dan lo mismo; una 4 se rechaza diciendo cuál es; y por el dock, sin perder de qué sesión es.
- **Hecho cuando**: `cargo nextest run -p tg-types -p tg-core -p tg-shell`. **Hecho en local el 2026-12-28**, por delegación del usuario (nota 0002, «Decisiones (2026-12-28), paquete P54»); falta el CI. `tg-core` no ha hecho falta tocarlo: su test ya pone la siguiente a la última. Lo que deja para P64: volver a la disposición de fábrica quita las revisiones, y quitar o archivar una sesión no cierra la suya; y tener delante una revisión no cuenta como tener delante la sesión: P64 decide qué dice de ella la barra y si da por visto lo que haya acabado, pero sin decirle al núcleo que se ve su terminal.

#### P55. `tg-term`: pegar solo si se puede

- **Depende de**: nada. **Tamaño**: 1 a 2.
- **Qué**: cuatro métodos nuevos en `TerminalHost`, que se apuntan en la nota 0009:

  ```rust
  /// Pega esos trozos, uno detrás de otro, solo si el programa tiene pedido el pegado entre
  /// corchetes. Si no, no escribe nada. Dice si ya había algo tecleado sin mandar, y cuántas
  /// veces estaba `sign` en la pantalla.
  fn paste_framed(&self, id: TerminalId, parts: Vec<String>, sign: String) -> impl Future<Output = Result<Pasted>> + Send;
  /// Qué ha pasado desde ese pegado: si `sign` está en la pantalla más veces que entonces, y si
  /// no se ha tecleado nada, solo un Intro, o algo más.
  fn since(&self, id: TerminalId, paste: &Pasted) -> impl Future<Output = Result<Since>> + Send;
  /// Pulsa Intro, solo si en ese instante se ve la señal y no se ha tecleado nada desde el pegado.
  fn submit(&self, id: TerminalId, paste: &Pasted) -> impl Future<Output = Result<Submitted>> + Send;
  /// Ha entrado algo en el cuadro del programa sin pasar por el terminal: una mención (P75).
  fn mark_typed(&self, id: TerminalId) -> impl Future<Output = Result<()>> + Send;
  ```

  Lo decide el hilo del terminal, que ve en su orden lo que se teclea (`crates/core/tg-term/src/actor.rs:930`), lo que se pinta y lo que el programa cuenta de su estado. **Lleva la cuenta de «tecleado y sin mandar»** con la regla de «Los pasos». De la pantalla solo sale un sí o un no: ni se guarda ni se registra (`AGENTS.md:97`). Son mensajes con datos: en el hito 4 valen igual con el proceso aparte.
- **Si la señal queda partida entre dos filas, o el usuario ha subido por el historial**, no se ve, y no se pulsa Intro.
- **Lo que toca de otro crate**: los anfitriones de mentira de los tests de `tg-core`, como en P36.
- **Qué no**: no sabe de agentes, ni espera medio segundo, ni mira el estado.
- **Tests**: sin corchetes no llega ni un byte; con ellos, llega entero; 16 y 64 KiB a través del pseudoterminal de verdad, comparados byte a byte en los cuatro runners; caracteres de control, tildes y emojis; teclear entre pegar y pulsar; un programa que quita los corchetes entre medias; la señal que no sale, la que ya estaba de otra vez y la que se tapa justo antes del Intro; y uno que acaba. **De lo tecleado y sin mandar**: `\` e Intro, Mayús+Intro, Ctrl+J, la flecha arriba, Escape dos veces, una orden que abre un menú, una mención, una frase empezada entre el Intro y que diga que trabaja, una escrita con él trabajando, y `\` e Intro cuando se pone a trabajar él solo: en todos hay algo sin mandar. Y con un mensaje normal, ya no.
- **Hecho cuando**: `cargo nextest run -p tg-term -p tg-core`. **Hecho en local el 2026-12-28**, por delegación del usuario (nota 0009, «Decisiones (2026-12-28), paquete P55»); falta el CI. Lo que se aparta de lo de arriba: `since` y `submit` reciben el número del pegado (`PasteId`), y no `Pasted`, que dice también por qué no se ha pegado; no sale cuántas veces estaba la señal; la que parte el ajuste automático entre dos filas sí se encuentra; `submit` tampoco pulsa si ya había algo tecleado antes de pegar ni si lo último que ha dicho la raíz es que trabaja o que espera algo; y contestar a un permiso con un Intro no deja nada sin mandar, si no lo había antes, pero con una letra sola sí. Lo que deja para los siguientes: **mandar un lote no puede cambiar el tamaño del terminal**, ni en el momento ni justo antes, o no se pulsa Intro (P60); la señal tiene que salir cuando el pegado ha llegado entero (P56 y P57); sin señal se pega y no se pulsa nunca; con el programa a medias de pintar no se pega, y se puede volver a pedir (P59); y después de contestar a un permiso con una letra sola, el lote se pega y no se pulsa (P59 y P61).

#### P56. `tg-agent`, `tg-agent-pty` y `tg-settings`: cómo recibe un texto cada agente

- **Depende de**: nada. **Tamaño**: 0,5 a 1, en tres cambios pequeños.
- **Qué**: un campo más en `AgentCaps` (`crates/core/tg-agent/src/adapter.rs:82-92`) y en las tres definiciones: si se le puede pegar un lote, y si después se pulsa Intro. Los tres salen con **pegar sí e Intro no**, hasta P61. Y **la señal** de que lo tiene en el cuadro, que es un texto y va en `AgentDescriptor`, porque `AgentCaps` se copia: `[Pasted text`, `[Pasted Content` y `[Pasted ~` *[leído, en «Lo que se sabe»]*. En Claude Code y en opencode un lote pasa siempre de las líneas con las que la enseñan; a Codex, que mira solo los caracteres, se le busca el final del lote si es corto. Sin señal no se pulsa Intro nunca. No cambia ningún método del trait; se apunta en la nota 0015, como ella pide (`:46`). Y un ajuste por agente, junto a su programa y sus argumentos, con el que el usuario manda más que la definición: mandar con Intro, solo pegar o ni eso. Es también lo que usan los tests para recorrer el camino entero con `fake-agent`.
- **Tests**: las tres definiciones; una sin el campo, o que pide Intro sin dar la señal, se rechaza; y el ajuste, con las reglas de la nota 0008.
- **Hecho cuando**: `cargo nextest run -p tg-agent -p tg-agent-pty -p tg-settings`. **Hecho en local el 2026-12-28**, por delegación del usuario (nota 0015, «Decisiones (2026-12-28), paquete P56», y nota 0008, la suya). Lo que se aparta de lo de arriba: la definición de Codex lleva además con cuántos caracteres enseña su señal, para que quien pega no tenga que saber qué agente es. Lo que deja para los siguientes: qué se hace se pregunta siempre a `CommentDelivery::of`, que cuenta con el ajuste y con que haya señal, y qué hay que buscar, a `PasteSign::shown_for` (P59); juntar el ajuste `review_comments` con `CommentMode` es de quien use los dos crates (P59 o P60); `deliver = "send"`, en los que lo aguanten (P61); y decir antes de mandar si se manda o solo se pega (P65).

#### P57. `tg-testkit`: un agente de mentira que hace caso

- **Depende de**: nada. **Tamaño**: 1.
- **Qué**: a `fake-agent` le falta cambiar un archivo que ya existe, borrarlo y hacer un commit, y recibir un pegado como los de verdad: pedir los corchetes, distinguir lo pegado de lo tecleado, no tomar por Intro un salto de línea pegado y enseñar la señal. Y tres guiones en `battery`: `review`, que recibe una petición, edita, acaba, recibe un lote, vuelve a editar y acaba; `review_blocked`, que pide un permiso justo al recibir el pegado; y `review_menu`, que tiene un menú delante y sigue contando que está en reposo, y apunta qué opción le eligen.
- **Tests**: los del arnés, y uno por guion, en un terminal de verdad.
- **Hecho cuando**: `cargo nextest run -p tg-testkit --all-features`. **Hecho en local el 2026-12-28**, en Windows y por delegación del usuario (nota 0015, «Decisiones (2026-12-28), paquete P57»). Los cambios que hace el agente los da el test, y lo que le llega se lee con `fake_agent::arrivals`. Lo que deja para los siguientes está en el punto 5 de esa sección: lo que más importa es que la señal puede quedar partida entre dos filas, y eso solo se ve con los de verdad (P61). Falta el CI.

### Fase B. El núcleo de la revisión

#### P58. `tg-review`: qué ha cambiado, los comentarios y el lote

- **Depende de**: P52. **Tamaño**: 3 a 5, en dos cambios: lo que ha cambiado; los comentarios, el lote y el disco.
- **Qué**: un crate nuevo del núcleo, sin procesos ni hilos: recibe parches y devuelve datos. Con las formas que siguen, que fija la nota 0020:

  ```rust
  struct ChangeSet { files: Vec<FileChange> }        // de un parche: ruta, la de antes, qué le pasó, líneas y trozos
  enum Side { Before, After }
  struct Comment { id: CommentId, path: PathBuf, side: Side, lines: RangeInclusive<u32>, text: String, state: CommentState }
  enum CommentState { Draft, Sending { round: u32 }, Pasted { round: u32 }, Sent { round: u32 }, Unsure { round: u32 } }
  struct ReviewBatch { round: u32, intro: String, body: String, fingerprint: u64 } // lo que se enseña es lo que se manda
  ```

  - **Qué se enseña**: en una sesión con su worktree, todo desde que salió su rama, y se puede ver solo lo no guardado; en una carpeta compartida, solo lo no guardado, porque lo demás puede ser de cualquiera. Si no se sabe de dónde salió la rama, también, **y se dice**: con el trabajo ya en commits saldría vacía. Y siempre, «desde la última vez que mandé comentarios», que es desde la foto de la última ronda mandada.
  - **Qué está ya en un commit**, archivo a archivo, para que se vea qué falta por aceptar.
  - **Qué se ha dejado fuera de la foto**, con su motivo.
  - **Qué estado sigue a cuál**: un borrador se está mandando; de ahí, vuelve a borrador si no se ha escrito nada, o queda pegado, mandado o en «no se sabe»; y lo pegado y lo que no se sabe se resuelven solos o a mano. Con un lote pegado no se puede componer otro.
  - **Qué palabras cambian** entre una línea quitada y la que la sustituye, con un tope de largo.
  - **Un comentario sigue a su línea.** Con cada foto nueva, el diff entre la de antes y la de ahora dice a qué línea ha ido. Si justo esa línea ha cambiado, el comentario se queda donde estaba, con una marca de que lo que comentaba es otra cosa y con el texto de entonces, que se saca de la foto en la que se escribió.
  - **«Visto», por archivo**: una marca que pone el usuario y que se quita sola si el archivo cambia.
  - **El lote**, con las reglas de «Qué se escribe».
  - **El disco**: `reviews/SESIÓN/review.json`, con `tg_settings::store`, versión, y sin campos de más, como `sessions.json`. Lleva los comentarios y las marcas, y ningún trozo de código.
- **Qué no**: no llama a git ni manda nada. No sabe de agentes.
- **Tests**: tablas de parches con cada caso de P52; un comentario que se mueve, cuya línea cambia, cuyo archivo cambia de nombre o se borra; el texto del lote, entero, comparado con uno escrito; topes; comentarios con `/`, `@`, comillas invertidas y caracteres de control; la frase del principio vacía, solo con espacios, de dos líneas, y empezando por `/`, `!`, `#`, `@` y `>`, también con espacios delante; cada paso de un estado a otro, y los que no se pueden; un archivo roto, de otra versión y vacío; y al azar, con ediciones sobre un texto y un modelo aparte, que un comentario acaba siempre en la línea que tiene que ser o marcado.
- **Hecho cuando**: `cargo nextest run -p tg-review`, y la nota 0020. **Hecho en local el 2026-12-28**, por delegación del usuario (nota 0020, «Decisiones (2026-12-28), paquete P58»); falta el CI. Lo que se aparta de lo de arriba: el estado es de la ronda y no de cada comentario; tampoco se compone otro lote con uno en «no se sabe»; un comentario lleva dónde se escribió y dónde está, no se sigue a otro archivo, y si se ha movido dentro del suyo lleva una marca; y el lote no lleva ningún carácter que no se vea, salvo los que unen dos letras o eligen cómo se dibuja un emoji, y dice de qué líneas no se sabe si han cambiado. Lo que deja para los siguientes: con cada foto hay que llevar los comentarios hasta ella antes de componer (P60); y un comentario que no quepa en lo que se enseña tiene que salir igual (P63 y P65).

#### P59. `tg-sessions`: mirar cuando se puede, y mandar un lote

- **Depende de**: P52, P53, P55 y P56. **Tamaño**: 3 a 4.
- **Qué**:
  - `look_inside(sesión)`: saca la foto con el turno de esa copia de trabajo y la misma comprobación que los cambios sin guardar (`crates/core/tg-sessions/src/registry.rs:1284`); si algo trabaja, contesta que ahora no, y la saca al acabar si se sigue pidiendo. De paso, el número de cambios que enseña la barra sale de ahí y no se pregunta dos veces.
  - `deliver(sesión, trozos)`: los pasos 4 a 8 de «Los pasos», y contesta una de cuatro cosas: mandado, pegado sin mandar, no se sabe, o no se ha escrito nada y por qué. El 3, apuntarlo en el disco, lo hace antes quien llama.
  - **Qué ha sido de un lote pegado**: mientras no se resuelva, sigue escuchando la sesión y avisa cuando el agente se pone a trabajar, diciendo si desde el pegado solo se ha tecleado un Intro o algo más. Mientras tanto, otro `deliver` contesta que no.
  - `commit(sesión, …)`: con el turno cogido y nada trabajando, con ganchos o sin ninguno.
  - **El commit del que sale la rama**, apuntado al crear la sesión, que es cuando se sabe. `sessions.json` pasa a la versión 2 y se sigue leyendo la 1 (`crates/core/tg-sessions/src/record.rs:31`), que no lo lleva: de esas, si falta la rama, se dice que no se sabe.
  - `Outside` y `Terminals` (`crates/core/tg-sessions/src/outside.rs:18` y `:74`) ganan lo que haga falta para lo anterior.
- **Qué no**: no compone el texto ni guarda comentarios.
- **Tests**: con el mundo de mentira y el reloj parado, cada fila de la tabla «Cuándo se puede» y cada sitio en el que se puede cortar: el estado que cambia en el medio segundo, la señal que no llega a verse o que deja de verse, el menú que no se cuenta (`review_menu`: no se elige nada), el usuario que teclea, el agente que se muere, el que no dice nada, y pararla o cerrar la app a la vez. Con un lote pegado: el usuario pulsa Intro, escribe algo más y pulsa, lo borra, no hace nada, o la sesión acaba. Que con dos sesiones en la misma carpeta cuenta lo que hagan las dos. Que no se lanza ni una foto con algo trabajando, también si empieza mientras se espera turno.
- **Hecho cuando**: `cargo nextest run -p tg-sessions`.

#### P60. `tg-core`: órdenes, eventos y el ciclo entero

- **Depende de**: P57, P58 y P59. **Tamaño**: 3 a 4, en dos cambios: las órdenes; la prueba de extremo a extremo.
- **Qué**: `Command::Review(ReviewCommand)`: abrir y cerrar una revisión, volver a mirar, qué se compara, el parche de unos archivos, poner, cambiar y quitar un comentario, marcar un archivo como visto, la vista previa, mandar, decir qué ha sido de un lote pegado («Ya lo he mandado», «Lo he borrado»), y aceptar, con ganchos o sin ninguno. Y un evento con cómo está cada revisión abierta, entero cada vez, como el de las sesiones. **La interfaz no manda nunca texto que escribir en un terminal**: manda «el lote de esta vista previa», y lo compone el núcleo. La frase del principio y los comentarios sí son suyos.
  - El parche va aparte del evento, solo de los archivos que se piden, y no pasa de 10 MB: de ahí en adelante, por archivo.
  - **Mandar un lote**: apunta en el disco que se va a mandar (el paso 3), espera a que esté escrito, llama a `deliver` y apunta lo que conteste. Si es que no se ha escrito nada en el terminal, los comentarios vuelven a borrador.
  - Lo que se manda a disco va en el mismo orden que lo de las sesiones, y no se borra la carpeta de una revisión mientras se use.
- **Lo que toca de otros crates**: `tg-shell` y los que tratan los eventos uno a uno, sin hacer nada con ellos, como en P41.
- **Tests**: los de `CoreHandle`, y **el criterio 1**, con git, un pseudoterminal y `fake-agent` de verdad. El criterio 1 va de las dos formas: con el Intro de la app, y con el lote pegado y el Intro del usuario, que es como se usará primero. Aparte, los criterios 3, 4 y 5; un disco en el que no se puede apuntar, con el que no se manda; un `deliver` que no escribe nada, con el que vuelven a borrador; matar el núcleo entre apuntar y pegar, entre pegar y pulsar y con un lote pegado, y abrir otro; aceptar con todo ya en commits; y cincuenta archivos y cien comentarios.
- **Hecho cuando**: `cargo nextest run -p tg-core`, en los cuatro runners. Ningún test tarda más de 5 segundos sin decir por qué.

#### P61. Los agentes de verdad reciben un lote

- **Depende de**: P58, que compone el lote y crea la nota 0020, P59 y del **permiso** (punto 1). **Tamaño**: 1 a 2. Se hace en cuanto lo haya: si pegar no sirve con alguno, conviene saberlo antes de pintar los botones.
- **Qué**: `agent-smoke` aprende `--review`, con las reglas de `--status` (0015:263-290): **tres mensajes por agente**, escritos en el código, en un repositorio de juguete en el que quien tiene la cuenta haya aceptado antes la confianza. Son tres arranques:
  - **El primero no manda nada**: es para las preguntas 4 y 5. Se teclea o se pega en su cuadro, se mira, y se cierra sin Intro.
  - **En el modo en el que edita sin preguntar, dos mensajes.** Pide un cambio, saca la foto, manda un lote fijo de tres comentarios por el camino de la app y mira **los archivos**, no la pantalla.
  - **En el modo de serie, uno**: el mismo cambio, para que pida permiso. Con él delante mira los modos del terminal, y nada más: no pega, no contesta y lo cierra.

  Contesta a:
  1. ¿Tiene pedidos los corchetes en reposo? ¿Y con un permiso delante? Con el inicio de sesión y con la confianza se mira aparte, **sin cuenta y sin mensajes**, en el CI: `agent-smoke --first-screen` (0015:440-526) dice además si los tiene pedidos. A cuál de las dos pantallas llega cada uno no se elige; la que no salga queda sin saber, y se apunta.
  2. ¿Llega el lote entero, y como un solo mensaje? ¿Sale su señal al pegarlo, y cuánto tarda? ¿Y en decir que trabaja?
  3. ¿Hace los tres cambios? Con Claude Code, ¿los toma como un encargo, aunque el texto le llegue marcado como pegado?
  4. ¿Qué pasa si había algo escrito en su cuadro? Se teclea una palabra, se pega el lote y se mira si sale la señal.
  5. Con un menú suyo abierto, ¿sigue contando que está en reposo, y sale la señal al pegar? El menú se abre con una orden suya, que no es un mensaje, y no se elige ninguna opción: se cierra el terminal con él delante.
- **Tests**: con `fake-agent`, como los de ahora; y que ningún camino manda más de los tres, ni pega con el permiso delante.
- **Hecho cuando**: las respuestas están en la nota 0020, con la versión de cada uno, y en las definiciones de P56 se pone el Intro solo a los que lo aguantan. **Si no hay permiso**: se hace el código, y a los agentes se les pega sin Intro.

### Fase C. La revisión a la vista

Antes de cada uno se lee `docs/identidad-visual.md`, y lo que se proponga se apunta allí.

#### P62. `tg-ui`: los colores del diff, y el kit en español

- **Depende de**: P51 del hito 2 y, para la feature del resaltado, P67. **Tamaño**: 1.
- **Qué**: una función que da a un `Diff` del kit nuestros fondos, nuestras marcas y nuestra letra, apagando los suyos; `set_locale("es")` al arrancar, y mirar qué textos cambian en lo que ya hay; la feature del resaltado; y sus avisos de licencia en `cargo xtask third-party`, que va en un cambio aparte de `xtask`.
- **Tests**: el que ya compara el tema con el documento, también para el diff del kit; y uno que calcula el contraste de los 41 colores sobre los cuatro fondos **que se pintan de verdad**, en los dos modos, con 4,5 como mínimo.
- **Hecho cuando**: `cargo nextest run -p tg-ui`, y `cargo xtask bench --quick` sin cambios.

#### P63. `tg-review-view`: ver los cambios

- **Depende de**: P60 y P62. **Tamaño**: 3 a 4.
- **Qué**: el crate nuevo en `crates/ui/`. Arriba, de qué sesión es, qué se compara y a qué hora se miró. A la izquierda, los archivos, con lo que le pasó a cada uno, sus líneas y la marca de «visto». En el resto, el visor del kit. Ir al cambio siguiente y al anterior, y al archivo siguiente, con el teclado. Pasar a dos columnas.
  - **Con algo trabajando** se ve lo último, y lo dice: «Claude Code está trabajando. Esto es de las 14:32».
  - **Al llegar una foto nueva no salta nada**: se conserva el archivo, la línea y lo plegado; si lo que se miraba ya no está, se va a lo más cercano.
  - Sin cambios, sin git, un archivo binario, uno demasiado grande y un parche que no se entiende: cada uno con su frase.
- **Qué no**: ni comentarios ni commit. No enseña imágenes.
- **Tests**: con `TestAppContext`: cada caso de arriba; que un evento que no cambia nada a la vista no repinta; lo que oye un lector de pantalla; y mil archivos.
- **Hecho cuando**: `cargo nextest run -p tg-review-view`, y la nota 0021.

#### P64. La revisión, en la ventana

- **Depende de**: P54 y P63. **Tamaño**: 2 a 3, en tres cambios.
- **Qué**:
  1. `tg-shell`: el panel de revisión, que se abre junto a su sesión, sigue a la foto como los de sesión (se cierra al quitarla o archivarla) y se conserva al volver a la disposición de fábrica. La acción `session.review`, «Revisar los cambios», en la paleta; el atajo se propone comparado con los que usan los agentes, como los de la nota 0013. Y lo mismo desde el panel de la sesión, cuando está lista para revisar. Decide también qué dice la barra con una revisión delante, y si mirarla da por visto lo que haya acabado, sin decirle al núcleo que se ve su terminal (nota 0002, «Decisiones (2026-12-28), paquete P54», punto 6).
  2. `tg-agents-view`: «Revisar» en el menú de la fila (`crates/ui/tg-agents-view/src/ask.rs:31-36` y `src/menu.rs`), y al pulsar el número de cambios.
  3. `tg-app`: el cableado.
- **Tests**: ida y vuelta por el dock; abrirla dos veces lleva a la misma; quitar la sesión con la revisión abierta; y que dos ventanas de la app no la usan a la vez.
- **Hecho cuando**: `cargo nextest run -p tg-shell -p tg-agents-view -p tg-app`. **Aquí ya sirve para algo**: ver lo que ha hecho un agente sin salir de la app.

#### P65. `tg-review-view`: comentar y mandar

- **Depende de**: P63; para verlo en la ventana, P64. **Tamaño**: 2 a 4.
- **Qué**: añadir un comentario con el botón de la línea, o con el teclado sobre las líneas seleccionadas; escribirlo en su sitio, con Ctrl+Intro para guardarlo y Escape para dejarlo sin perder lo escrito; cambiarlo y quitarlo. Ir de uno a otro. La vista previa del lote, mandar, copiar, y qué ha pasado: mandado, pegado sin mandar o no se sabe, con el camino al terminal. **Con un lote pegado**, que es lo normal hasta P61, una franja: «Están pegados en Claude Code. Pulsa Intro allí para mandarlos», con «Ir al terminal», «Ya lo he mandado» y «Lo he borrado», y mandar apagado. Se quita sola cuando el agente se pone a trabajar. Por qué no se puede mandar ahora, al lado del botón. Y «desde la última vez».
- **Qué no**: ni responder a un comentario ni hilos. Lo que conteste el agente se lee en su terminal.
- **Tests**: cada estado de `CommentState` y cada fila de «Cuándo se puede»; que una foto nueva no borra lo que se está escribiendo; que un doble clic o un Intro apretado no mandan dos veces; una frase del principio que no vale, con su motivo; y que el texto de la vista previa es, letra a letra, el que recibe `fake-agent`.
- **Hecho cuando**: `cargo nextest run -p tg-review-view`.

#### P66. `tg-review-view`: aceptar

- **Depende de**: P53 y P64. **Tamaño**: 1 a 2.
- **Qué**: un cuadro con los archivos **que faltan por guardar**, todos marcados, y no todos los de la revisión: los que ya están en un commit llevan su marca en ella. Debajo, los que no pueden entrar, con su motivo. El mensaje, con el nombre de la tarea ya puesto; la rama a la que va; los ganchos que se van a ejecutar, y la casilla para no ejecutar ninguno.
  - **Si no falta nada por guardar**, el botón dice «Dar por buena»: no hace ningún commit, y lo cuenta: «El agente ya lo ha guardado en 3 commits».
  - Mientras corre, un botón de parar; al acabar, qué commit es, qué cambió un gancho, y copiar la orden para llevarlo a la rama principal. Si quedan comentarios sin mandar, lo dice y deja seguir. Si algo cambió mientras se miraba, no se hace y se vuelve a enseñar.
- **Tests**: cada respuesta de P53; con todo en commits, con una parte y aceptando dos veces seguidas; con un archivo que no entra; que cerrar el cuadro no para el commit sin preguntar; y que con el agente trabajando el botón está apagado y dice por qué.
- **Hecho cuando**: `cargo nextest run -p tg-review-view`. **Con esto acaba la primera entrega**: el ciclo del criterio 1, en la app.

### Fase D. El editor

#### P67. Medir el editor del kit

- **Depende de**: P51 del hito 2. **Tamaño**: 1 a 2. Conviene hacerlo pronto: decide el resaltado, que es de P62.
- **Qué**: lo que la nota 0002 (`:1112`) pide antes del editor. Un ejemplo de `tg-ui`, sin repartir, que abre el archivo de 200.000 líneas de S1 en el editor de la 1.2.0: **sin resaltado, con `syntect` y con `tree-sitter`**. De cada uno, la memoria privada, el tiempo hasta verlo y hasta verlo en colores, el desplazamiento de principio a fin con la rueda y con Av Pág, teclear en medio, y lo que crece `termigod.exe`. Las tres se prueban en una copia: al repositorio entra solo la elegida, en P62. Y del visor de cambios, un parche de 500 archivos y 50.000 líneas. Los guiones y las cifras, en `docs/decisions/0014-datos/` y en la nota 0022.
- **Hecho cuando**: la nota 0022 dice con qué resaltado se queda, y si hace falta apagarlo a partir de un tamaño, cuál. Si ni sin resaltado cabe en 150 MB, se dice hasta cuántas líneas cabe, y el criterio 2 se cambia a la vista de eso.

#### P68. `tg-doc`: un archivo de texto

- **Depende de**: nada. **Tamaño**: 2.
- **Qué**: un crate nuevo del núcleo.
  - **Abrir**: UTF-8, con marca BOM o sin ella, y se recuerdan la marca, los finales de línea y si acaba con uno. Lo que no sea UTF-8, un binario o más de 50 MB, se dice; no se abre para editar.
  - **Guardar**: igual que estaba salvo lo cambiado, primero en un archivo aparte y después con otro nombre, y con los permisos del original. Un enlace se sigue, y no se cambia por un archivo.
  - **Cambió por fuera**: se guarda la huella de lo que se leyó. Al guardar, si el disco tiene otra cosa, es un conflicto y no se escribe. Al preguntar, dice si ha cambiado, si ya no está, o si sigue igual aunque tenga otra fecha.
  - **La copia de lo no guardado**, en la carpeta de datos, solo para su dueño, a los dos segundos de dejar de teclear. Se borra al guardar o al descartar.
- **Qué no**: ni texto en memoria, ni deshacer, ni colores.
- **Tests**: abrir y guardar sin tocar nada, con CRLF, con los dos mezclados, con BOM y vacío; matar entre escribir y cambiar el nombre; un archivo de solo lectura, uno abierto por otro programa y una carpeta que ya no está; y al azar, que lo guardado es siempre lo de antes o lo nuevo, entero.
- **Hecho cuando**: `cargo nextest run -p tg-doc`. **Hecho en local el 2026-12-28**, en Windows y por delegación del usuario (nota 0022, «Decisiones (2026-12-28), paquete P68»); falta el CI. Lo que se aparta de lo de arriba: si acaba o no en un salto de línea no se apunta, porque lo dice el texto; y los dos segundos de la copia los cuenta quien la pide (P70 y P71), porque aquí no hay hilos. Lo que queda abierto: en Windows se pierden los permisos puestos a mano en un archivo, y copiarlos pide `unsafe` (punto 5 de esa sección; está apuntado en P71 y P73).

#### P69. `tg-project`: los archivos de una carpeta

- **Depende de**: nada. **Tamaño**: 2 a 3.
- **Qué**: un crate nuevo del núcleo. Lo que hay en una carpeta, de una en una y sin entrar en enlaces; todos los archivos que git no ignora, con `ignore`; encontrar uno por un trozo de su nombre, con `nucleo-matcher`; y buscar un texto en todos, con `grep-searcher`, dando resultados según salen y pudiendo parar. Con topes: 200.000 archivos y 10.000 resultados, y se dice si se llega.
  - **Buscar abre los archivos.** Se leen sin mapearlos en memoria, que es lo que impide a otro programa cortarlos en Windows (`docs/plan-hito-2.md:108`) *[que leerlos así no lo impida, deducido: se prueba aquí]*.
- **Qué no**: no vigila, no crea, no borra ni cambia nombres.
- **Tests**: enlaces en círculo, uniones de Windows, rutas largas, permisos que faltan, un repositorio dentro de otro, `.gitignore` por carpetas; y que mientras se busca, otro programa puede cortar y escribir los archivos.
- **Hecho cuando**: `cargo nextest run -p tg-project`.

#### P70. `tg-core`: órdenes de archivos

- **Depende de**: P60, porque es el mismo crate, P68 y P69. **Tamaño**: 1 a 2.
- **Qué**: abrir, guardar, preguntar si ha cambiado, la copia de lo no guardado (al abrir se mira si el archivo tiene una, con `Drafts::of`: guardar otra la quita) y un evento con qué archivos la tienen, lo que hay en una carpeta, encontrar y buscar. La carpeta del proyecto es la de la sesión con la que está el usuario o, si no hay, la que él abra. Qué archivos había abiertos, en un archivo aparte. **Nada de esto ejecuta un programa.**
- **Tests**: por `CoreHandle`; que buscar no frena a los terminales; y que solo se puede guardar en un archivo que se haya abierto antes.
- **Hecho cuando**: `cargo nextest run -p tg-core`.

#### P71. `tg-editor-view`: abrir, editar y guardar

- **Depende de**: P67 y P70. **Tamaño**: 3 a 4.
- **Qué**: el crate nuevo, y solo él: lo que hace falta en la ventana y en la revisión es de P73. Una pestaña por archivo, el editor del kit con nuestro tema, guardar, buscar y sustituir, ir a una línea, y el punto de lo no guardado. **Pendiente, y va antes de P73**: en Windows, guardar quita los permisos puestos a mano en un archivo y nadie lo dice (nota 0022, punto 5 de P68); o se copian, con una función `unsafe` en un cambio aparte y con su nota, o se advierte aquí.
  - **Si el archivo cambia por fuera y aquí no se ha tocado**, se pone al día solo, sin mover la vista y como un paso que se puede deshacer. **Si se ha tocado**, no se pisa nada: una franja con «Ver la diferencia», «Quedarme con lo mío» y «Cargar el del disco».
  - Cerrar una pestaña con algo sin guardar pregunta.
  - Al volver a abrir la app, lo que quedó sin guardar está, y lo dice.
  - **Lo que ofrece hacia fuera**, para P73: abrir un archivo en una línea, y qué archivos tienen algo sin guardar.
- **Qué no**: ni completar, ni errores, ni ir a la definición (hito 5). Ni marcas de git en el margen.
- **Tests**: los dos casos de arriba en todos los órdenes; mil ediciones y guardar; un archivo de 200.000 líneas sin repintar de más; teclas muertas y composición, como en el terminal; y que el cursor se para a los 5 s.
- **Hecho cuando**: `cargo nextest run -p tg-editor-view`.

#### P72. `tg-editor-view`: el árbol, encontrar y buscar

- **Depende de**: P71. **Tamaño**: 2 a 3.
- **Qué**: el árbol a la izquierda, que se pliega; abrir un archivo por un trozo de su nombre, con el mismo aspecto que la paleta; y buscar en todos, con los resultados por archivo. Se pone al día como dice «Lo que ya no cuadra», 8.
- **Tests**: con el teclado y con un lector de pantalla; una carpeta de 20.000 archivos; y que una respuesta que llega tarde no cambia lo que ya se mira.
- **Hecho cuando**: `cargo nextest run -p tg-editor-view`.

#### P73. El editor, en la ventana y en la revisión

- **Depende de**: P64 y P71, y de que esté decidido lo de los permisos de Windows, que P71 deja pendiente. **Tamaño**: 1 a 3, en tres cambios. Va antes que P72: hasta que esté, el editor no se usa.
- **Qué**:
  1. `tg-shell`: «El editor delante» deja de estar apagado (`crates/ui/tg-shell/src/actions.rs:305`) y en el selector la tarjeta del editor se puede elegir, con «vista previa», que es lo que dice `docs/plan.md:41` hasta el hito 5. A quien ya eligió no se le vuelve a preguntar. En las otras dos disposiciones de fábrica sigue sin haber zona del editor: se abre al abrir un archivo. **Y cerrar la ventana con algo sin guardar pregunta**, en la misma pregunta que ya hace por las sesiones (`crates/ui/tg-shell/src/shell/questions.rs:284`).
  2. `tg-review-view`: abrir el archivo en la línea que se mira; y si tiene en el editor un cambio sin guardar, la revisión lo dice. Lo segundo lo sabe por el núcleo (P70), sin depender de `tg-editor-view`.
  3. `tg-app`: el cableado de los dos.
- **Tests**: los del selector y de la paleta que comprobaban que estaba apagada; quien tenga guardada una disposición con la zona vacía la encuentra con el editor dentro; cerrar con un archivo sin guardar, con una sesión trabajando y con las dos cosas, que se pregunta una sola vez; y abrir desde la revisión un archivo que ya no está.
- **Hecho cuando**: `cargo nextest run -p tg-shell -p tg-review-view -p tg-app`. **Con esto y P72 acaba la segunda entrega.**

### Fase E. El servidor MCP y el puente

Va aparte y no frena nada: ningún paquete de las otras fases depende de esta.

#### P74. `tg-ide-mcp`: el servidor

- **Depende de**: nada. **Tamaño**: 2 a 3.
- **Qué**: el crate nuevo del núcleo, dueño de `rmcp`, `tokio-tungstenite` y `tungstenite` (`AGENTS.md:53`), con `rmcp` en versión exacta. El trait `EditorContext` de la nota 0005 (`:227-245`) y un servidor que lo ofrece por HTTP y por WebSocket, solo en `127.0.0.1`, en un puerto libre, y con un token distinto cada vez. **Primero, las dos pruebas sin cuenta**: reiniciar el servidor y volver a conectar, y el plan B con el cliente de `rmcp`. Si una falla, se para y se decide antes de seguir.
  - **Con qué se sirve el HTTP**: `rmcp` da un servicio de `tower`, `StreamableHttpService`, y no abre ningún puerto *[leído en la 3.17.0, `src/transport/streamable_http_server/tower.rs`]*. Se sirve con `hyper` y `hyper-util`, que ya están en `Cargo.lock`; `axum`, con el que lo prueban ellos, sería otra dependencia para una sola ruta *[decidido aquí; que baste con esas dos, deducido]*. No son de la tabla de dueños de `AGENTS.md`.
  - **Con qué se prueba**: el cliente de `rmcp`, con su feature `transport-streamable-http-client-reqwest` y solo en `[dev-dependencies]`. No se activa la feature `reqwest`, que es la que trae TLS *[leído en su `Cargo.toml`]*: todo va por `127.0.0.1`.
  - Comprueba `Host` y `Origin`: `rmcp` trae puesto el primero, y el segundo no.
- **Qué no**: no escribe el archivo de Claude Code ni lo usa la app.
- **Tests**: esas dos; sin token, con otro y desde una página web (con `Origin`), que se rechazan; dos clientes a la vez; un cliente que se va con algo pendiente; mensajes enormes y a medias; y que al parar no queda ni puerto ni hilo.
- **Hecho cuando**: `cargo nextest run -p tg-ide-mcp`, la nota 0023, y `cargo xtask check` con sus licencias.

#### P75. El puente con Claude Code

- **Depende de**: P66, P73 y P74. **Tamaño**: 4 a 6, en cuatro cambios.
- **Qué**:
  1. `tg-ide-mcp`: el adaptador: el archivo `ide/PUERTO.lock`, respetando `CLAUDE_CONFIG_DIR`, con lo que dice el punto 2 de «Lo que es del usuario» y nada más, solo para su dueño, y que se borra al acabar; y las respuestas con la forma que espera (0005:139). Uno por sesión, con su puerto: es la hipótesis de la nota 0005 (`:399`).
  2. `tg-settings`: el ajuste que lo enciende, **apagado de serie** (punto 2 de «Lo que es del usuario»). Vale para las sesiones que se lancen después.
  3. `tg-core`: implementa `EditorContext`, pone `CLAUDE_CODE_SSE_PORT` en el entorno de cada sesión de Claude Code, y cierra lo pendiente si se contesta en el terminal, si lo cierra el agente o si se corta la conexión (0005:141 y `:399`).
  4. `tg-review-view` y `tg-editor-view`: una propuesta, con «Aceptar» y «Rechazar», encima de lo ya cambiado; y «Mencionar estas líneas a Claude Code», que avisa al terminal con `mark_typed` (P55) antes de mandar la mención.
- **Aceptar una propuesta exige siempre un gesto del usuario**, y no hay forma de aceptar todas las que vengan (0005:275).
- **Qué no**: no manda el lote de comentarios, no lee nada de Claude Code, y sin él todo lo demás funciona igual.
- **Tests**: con un cliente falso que hace las secuencias medidas en la nota 0005 (`:117-145`), incluidas las repetidas y las cruzadas; que con el ajuste apagado no se toca la carpeta de ningún agente, que es el test del criterio 8 del hito 2; sin la carpeta `ide`, que se crea; que tras una mención no se pulsa Intro con un lote; y que al morir la app el archivo que quede no molesta.
- **Hecho cuando**: `cargo nextest run -p tg-ide-mcp -p tg-settings -p tg-core -p tg-review-view -p tg-editor-view`.

#### P76. El puente, con agentes de verdad

- **Depende de**: P75 y del **permiso** (punto 1). **Tamaño**: 1 a 2.
- **Qué**: con Claude Code, los casos del ciclo de `openDiff` de la nota 0005 (`:125-135`), dos sesiones a la vez y el archivo borrado al salir. Con Codex, el servidor MCP normal por HTTP: si se le puede dar en los argumentos con `-c`, sin tocar su configuración, que está sin comprobar. Si no se puede, no se prueba sin otro permiso.
- **Hecho cuando**: las respuestas están en la nota 0023, y la hipótesis de un contexto por sesión, confirmada o cambiada. **Sin permiso**, el puente se queda apagado y marcado como sin probar.

### Fase F. Comprobarlo y cerrar

#### P77. En una ventana, y las medidas

- **Depende de**: P66 y P73; lo del puente, de P75. **Tamaño**: 1 a 2.
- **Qué**: guiones nuevos en `docs/decisions/0014-datos/pasos/`, con `fake-agent`: el ciclo entero con el ratón y con el teclado; una propuesta; un conflicto en el editor; y matar la app con comentarios y con un archivo sin guardar. Y las medidas: los criterios 2 y 7; de pulsar «Revisar» a ver los cambios, con 20.000 archivos, que no debería pasar de un segundo *[decidido aquí]*; la memoria con una revisión y tres archivos abiertos; y que el arranque sigue como estaba.
- **Hecho cuando**: las cifras están en las notas 0021 y 0022, separando lo medido de lo deducido.

#### P78. Uso y cierre

- **Depende de**: todo. **Tamaño**: 2 a 3, más la semana del usuario.
- **Qué**: la semana de uso; los criterios, uno a uno; `AGENTS.md`, `README.md` y `docs/plan.md` al día; y subir GPUI, como en cada hito.
- **Hecho cuando**: cada criterio tiene su prueba citada.

## Orden, y qué va a la vez

```
P52 ─┬─ P58 ───────────────┐
     └─ P53 ─┐             │
P55 ─────────┼─ P59 ───────┼─ P60 ─┬─ P63 ─┬─ P64 ── P66 ────┐
P56 ─────────┘             │       │       └─ P65 ───────────┤
P57 ───────────────────────┘       │                         ├─ P77 ── P78
                                   └─ P70 ── P71 ─┬─ P73 ────┤
P67 ── P62 ── (para P63)                │         └─ P72 ────┘
P54 ── (para P64)          P68 y P69 ───┘
P58 y P59 ── P61
P66, P73 y P74 ── P75 ── P76 ── (para P77)
```

P61 y P76 piden además el permiso; P62 y P67, que GPUI esté subida; P71, lo que diga P67; y P73, que esté P64.

- **A la vez desde el primer día**: P52, P54, P55, P56, P57, P68, P69 y P74 no dependen de nada, tocan crates distintos y no necesitan la subida de GPUI. Con tres agentes: uno lleva la foto y la revisión (P52, P53, P58); otro, los terminales y los agentes (P55, P56, P57, P59); y el tercero, lo del editor y el servidor (P68, P69, P74).
- **P59 y P60 son el cuello de botella**, y ahí está lo delicado: los hace uno solo, y conviene que sea el mismo.
- **En cuanto P60 tenga sus tipos**, aunque no esté acabado, puede empezar P63.
- **P70 espera a P60** porque es el mismo crate, y P75 toca también `tg-core`: esos tres van en fila.
- **Lo que choca al juntar**: `Cargo.lock` y `[workspace.dependencies]`, con los seis crates nuevos.

Lo que se puede usar, y cuándo:

| Entrega | Paquetes | Qué puede hacer el usuario |
|---|---|---|
| 1a | P52 a P60, P62 a P64, y P67 | Ver todo lo que ha hecho un agente, en la app |
| 1b | P65 y P66, y P61 con permiso | Comentar, mandar, volver a mirar y guardarlo en un commit |
| 2 | P68 a P73 | Abrir, retocar y buscar archivos; el editor delante |
| 3 | P74 a P76 | Aceptar o rechazar lo que propone Claude Code antes de que lo escriba |

**Cada entrega va a `main` en cuanto está en verde en los cuatro runners**, sin esperar a la siguiente. Los crates de la primera que más conviene ver pronto en Linux y en macOS son `tg-git`, por las fotos, y `tg-term`, por los pegados grandes.

## Riesgos

| Riesgo | Señal | Plan B |
|---|---|---|
| Un lote llega a medias, repetido o donde no era | Un test de P55 o de P59; P61; o el usuario lo ve | Pegar sin pulsar Intro, en la definición de ese agente. Si ni pegar, un archivo y una línea que lo nombre |
| El Intro contesta a un permiso, un menú o un diálogo | Los guiones `review_blocked` y `review_menu`; P61, preguntas 1 y 5; o el usuario lo ve | No pulsar Intro nunca: el lote queda pegado, y lo manda el usuario |
| Un agente cambia la señal con la que enseña lo pegado | Los lotes se quedan siempre «pegados, sin mandar» | No se manda nada de más: se cambia el texto en su definición. Mientras, el Intro lo pulsa el usuario |
| Claude Code toma el lote por una cita, y no por un encargo | P61, pregunta 3 | Cambiar la frase del principio; si no basta, partir el lote en trozos por debajo de lo que marca como pegado |
| Un agente cambia cómo trata lo pegado | `agent-smoke --review`, antes de cada etiqueta | Volver a pegar sin Intro, y mirar qué ha cambiado |
| Sacar la foto le rompe una escritura a un agente que no cuenta en qué está | Un error al escribir en un agente que sale «sin estado» | Con esos solo se saca a mano, como ya pasa con los cambios sin guardar |
| Las fotos ocupan demasiado | P77: más de 100 MB en una sesión | Quedarse solo con la última y la de la última ronda |
| El editor del kit no cabe con archivos grandes | P67 | Sin resaltado a partir de un tamaño; si ni así, se abren para leer y se dice |
| El editor se come el hito (`docs/plan.md:400`) | P71 pasa del doble de lo estimado | Quedarse con ver y comentar, y abrir el archivo en el editor que ponga el usuario en los ajustes |
| Al subir el kit cambia el visor de cambios | No compila, o fallan los tests de P62 y P63 | Todo lo suyo se nombra en `tg-review-view` y en `tg-ui`. Su API sigue el versionado semántico desde la 1.0.0 *[leído, notas de su versión 1.0.0]*, y la de GPUI no |
| El protocolo IDE cambia o no conecta | P76, o una versión nueva de Claude Code | El ajuste apagado; y el servidor MCP normal, si P76 lo da por bueno |
| Los agentes no escriben la interfaz con fiabilidad | Más del 30 % de los cambios de interfaz con más de tres iteraciones. En este historial va uno de catorce *[medido con `git log`]* | `docs/plan.md:396` |
| El alcance | El hito dobla su estimación | «Qué se recorta» |

## Estimación

**Todo es deducido.** En días del mismo tipo que los de los hitos 1 y 2:

| Fase | Paquetes | Días |
|---|---|---|
| A. Piezas sueltas | P52 a P57 | 6 a 10 |
| B. El núcleo de la revisión | P58 a P61 | 10 a 15 |
| C. La revisión a la vista | P62 a P66 | 9 a 14 |
| D. El editor | P67 a P73 | 12 a 19 |
| E. El puente | P74 a P76 | 7 a 11 |
| F. Comprobarlo y cerrar | P77 y P78 | 3 a 5, y la semana de uso |
| Total | | 47 a 74 |

**Hasta la entrega 1b, que es el criterio 1, son de 26 a 41.**

**Contra lo que ha costado el hito 2.** De los paquetes que están en este historial, esto es lo que se estimó y lo que se escribió, con tests y notas *[medido con `git log --shortstat`]*:

| Paquete | Estimado, en días | Líneas añadidas |
|---|---|---|
| P40, `tg-sessions` | 3 a 5 | 8.901 |
| P41, `tg-core` | 3 a 5 | 3.993 |
| P42, la batería | 1 a 2 | 1.097 |
| P44, la barra de sesiones | 2 a 4 | 8.558 |
| P45, los paneles y las preguntas | 3 a 5 | 5.943 |
| P46, el cuadro de sesión nueva | 1 a 2 | 6.671 |
| P47, el selector | 2 a 4 | 2.990 |
| P48, los avisos y el cableado | 1 a 2 | 1.866 |
| P49 y P50, el humo y la ventana | 2 a 4 | 2.490 |
| **Total** | **18 a 33** | **42.509** |

- **Son unas 1.700 líneas por día estimado**, en el punto medio. Con esa vara, este hito añadiría entre 80.000 y 125.000, a un núcleo y una interfaz que hoy tienen 184.204 *[lo último, medido con `wc`]*. Es mucho, y es la mejor razón para entregar por partes y mirar entre una y otra si hace falta la siguiente.
- **Lo que más se quedó corto fue la interfaz con muchos casos**: P46 se estimó en uno o dos días y es el tercero más grande. Aquí se parecen a él P65 y P71.
- **Detrás de cada paquete vienen arreglos**: de los 61 commits de este historial, 39 no llevan un paquete en el título, y muchos son arreglos de tests que fallaban en algún runner.
- **El ritmo de calendario no sale de aquí**: varios paquetes se hicieron a la vez. En el hito 1, un día de trabajo de los agentes cundió como unos 8 a 15 de los estimados (`docs/plan-hito-2.md:557`). P61, P76 y la semana de uso esperan a una persona.
- Los «unos 3 meses» de `docs/plan.md:311` quedan como techo: si se llega, algo va mal y se recorta.

## Qué se recorta

Si el hito dobla su estimación, o si después de una entrega el usuario prefiere otra cosa, en este orden:

1. **El puente entero** (P75 y P76). Era un extra (0005:392), y sin él no se pierde nada del ciclo.
2. **El servidor MCP** (P74), que pasa al hito en el que haga falta, con sus dos pruebas.
3. **Buscar en todos los archivos y el árbol** (P72, y parte de P69). Queda abrir un archivo desde la revisión.
4. **«El editor delante»**, que es solo una parte de P73. La pregunta al cerrar la ventana y abrir un archivo desde la revisión se quedan.
5. **Dos columnas, «visto» y elegir archivos al aceptar.**
6. **Editar** (P71): los archivos se abren solo para leer. Es el último, y entonces el criterio 2 se comprueba leyendo.

**No se recorta**: nada de «Los pasos», que un commit lleve lo que se vio, no perder un archivo sin guardar, ni tests.

## Fuera del hito 3

- Aceptar o rechazar por trozos, preparar partes de un archivo y deshacer los cambios de uno: es la interfaz de *staging*, del hito 5. Mientras, se le pide al agente.
- Llevar la rama de la tarea a la principal, `push`, y abrir un PR.
- Errores, completar, ir a la definición, y marcas de git y de autoría en el margen (hito 5).
- Mandar comentarios por ACP o por el app-server de Codex, que es la forma buena de hacerlo, y ver los permisos en la interfaz (hito 6). `tg-review` no cambia: cambia quién entrega el lote.
- Que un agente siga vivo con la app cerrada, y el proceso aparte para los terminales (hito 4).
- Crear, borrar, mover y cambiar de nombre archivos desde el árbol; imágenes; y archivos que no sean UTF-8.
- Que un agente revise lo de otro, y comentarios de varias personas.
- Vigilar la carpeta en tiempo real.

## Cambios que este plan pide en otros documentos

Cada uno, en su sitio y en el paquete que lo provoca:

- `docs/plan.md:76` y `:79` (el visor de cambios del kit, y lo que ya no hace falta), en P62; `:186` y `:187` (`tg-doc` y `tg-project`), en P68 y P69; `:188`, `:199` y `:200` (`tg-review`, y un crate más para su vista), en P58, P63 y P71; `:265-272` (`EditorContext`), en P74; `:313`, en P58; `:379-387` (una fila para el editor), en P67; y `:41` (el selector), en P73.
- `docs/identidad-visual.md`: los fondos del diff que se pintan, si cambia alguno, en P62; y las propuestas del punto 6 de «Lo que es del usuario», en P63 a P66, P71 y P72.
- `AGENTS.md:97`: lo de `git status` y `git diff` vale también para la foto, en P52; que el commit es lo único que ejecuta cosas del repositorio, en P53; y el archivo del puente, la única excepción a no tocar nada de un agente, en P75.
- `AGENTS.md:17`: `agent-smoke --review`, en P61.
- `AGENTS.md`, en la tabla de versiones fijadas, la de `rmcp`, en P74. Su dueño ya está en la de dependencias (`:53`).
- Las notas 0008 (P56 y P75), 0009 (P55), 0010 (P60 y P70), 0013 (P64 y P73), 0014 (P64 y P73), 0015 (P56 y P61), 0016 (P59), 0017 (P64) y 0018 (P52 y P53), cada una en una sección al final.
- `README.md`, la línea del estado, en P78.
