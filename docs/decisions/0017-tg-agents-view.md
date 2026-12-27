# 0017 — `tg-agents-view`: la barra de sesiones

- **Fecha:** 2026-12-27
- **Estado:** decidida el 2026-12-27 por un agente, por delegación del usuario; ver «Decisiones (2026-12-27), paquete P44». Es el paquete P44 de `docs/plan-hito-2.md` (líneas 391 a 397). El crate `crates/ui/tg-agents-view` está escrito, y lo monta `tg-app` desde P48 (nota 0014, punto 36).
- **Medido con:** Windows 11 x64 y Rust 1.100.1. **En Linux y macOS no se ha ejecutado nada**, y ningún agente de verdad ha pasado por aquí.

## Resumen

- **Una fila por sesión, de dos líneas**, agrupadas por proyecto. Nada cambia de sitio por su estado: solo se mueve algo cuando se crea o se quita una.
- **Las que esperan respuesta se cuentan en la cabecera**, que está siempre a la vista; pulsar ahí va pasando por ellas.
- **Lo que no cabe en una línea desaparece entero**, empezando por lo menos importante. A 200 px se leen el nombre, el agente y el estado.
- **Nada se pierde ni se corta sin preguntar**, y una pregunta no cambia debajo del dedo.
- **Intro actúa al soltarlo**: apretado, sus repeticiones llegarían al agente al que se va, y podrían contestar que sí a un permiso.
- **Nada está solo al pasar el ratón**: quedarse quieto con el teclado lo enseña igual, y un lector de pantalla lo oye.
- **En reposo no se pinta**, y con quinientas sesiones se hacen las mismas filas que con cincuenta.

## Decisiones (2026-12-27), paquete P44

Lo de esta nota lo decidió un agente por delegación del usuario; si no está de acuerdo, se cambia. Lo que se ve y no está en `docs/identidad-visual.md` es una propuesta: está en el punto 9.

### 1. Lo que tienen que saber P45 y P48

El contrato con quien monta la barra son dos funciones, `Outside { go_to, new_session }`, y `AgentsView::set_current`. Se ha cumplido tal cual. Lo que no se ve en esos nombres:

- **`AgentsView` no es un panel de `tg-shell`**, porque el trait `Panel` es suyo y ninguno de los dos crates depende del otro. Quien la monta la envuelve en unas veinte líneas: un tipo propio con la `Entity<AgentsView>` dentro, cuyo `Focusable` da el foco de la barra, cuyo título es `AgentsView::TITLE` y que se pinta con ella. Se hace una por ventana y antes que el `Shell`; `go_to` guarda uno débil, que se rellena después. Montado así con el `Shell` de verdad, en una copia y en una ventana de los tests, se ve, coge el foco y crea *[medido]*.
- **Cuando la barra coge el foco, la ventana manda `set_current(None)`**, y está bien: dónde está el teclado dentro de la barra es otro dato, y da igual cuál llegue antes.
- **`go_to` y `new_session` se llaman con la barra ya suelta** (`Window::defer`): desde ahí se la puede leer y llamar.
- **`new_session` se llama una vez aunque se pulse dos seguidas**: el segundo clic de uno doble no cuenta. Quien haga el cuadro (P46) no tiene que mirarlo.
- **Los errores de las sesiones los enseña la ventana**, como todos. La barra reacciona a dos: al de quitar una, porque ahí hay algo que hacer, y al de que se ha caído quien las lleva (punto 4).
- **La pregunta de antes de parar está en `tg-ui`** (`stop_question`), para que sea la misma en los dos sitios. P45 se escribe a la vez y puede traer la suya: al juntarlos, se queda una. Desde P48 es esta (nota 0013, punto 59).
- **`Passage` y `Fade` están en `tg-ui`** y, repetidos, en `crates/ui/tg-shell/src/movement.rs`: aquí no se ha tocado `tg-shell`. P48 ha borrado los de allí; `Untouchable` se queda.
- **El panel de una sesión que no ha podido arrancar tiene que decir por qué.** Al reanudar al abrir la app ese error no llega como evento: está en su fase. La barra lo dice al pasar el ratón y a un lector de pantalla, y en la fila solo cabe «ha fallado».

### 2. Las piezas

| Archivo de `src/` | Qué hace |
|---|---|
| `rows.rs` | De la foto a las filas, y si hay algo que repintar. Sin ventana ni reloj |
| `ask.rs` | Cuándo se pregunta, con qué palabras y qué se manda. Una máquina de estados, sin GPUI |
| `when.rs` | La hora, en palabras |
| `view.rs` | Lo que se guarda, los eventos, el foco y el teclado |
| `view/render.rs`, `list.rs`, `strips.rs`, `empty.rs` | Cómo se pinta: la cabecera, las filas, los avisos y la pregunta, y la primera pantalla |
| `view/hint.rs` | Lo que sale al quedarse quieto con el teclado |
| `menu.rs` | El menú de una fila |

`jiff` 1.0.3 se pide con las features de serie, que son las de GPUI Kit: `Cargo.lock` solo gana este crate. Sus nombres no son los de la 0.2: es `ZonedDateTime`, y `Timestamp::to_zoned_datetime`.

### 3. El orden

- **Los proyectos, por nombre; dentro, de la más vieja a la más nueva.** Si dos proyectos se llaman igual, con la carpeta de encima: «trabajo/termigod».
- **Al final, plegadas, las archivadas y las carpetas de trabajo sin sesión.** Sin ellas, lo archivado no se podría recuperar ni lo suelto quitar.
- **Si llega o se va una por encima de lo que se ve, lo que se ve no se mueve**: se corrige el desplazamiento.
- **Las que esperan no suben arriba**, porque la lista saltaría justo cuando se va a pulsar. Se cuentan en la cabecera. La siguiente se cuenta desde la última sesión en la que se ha estado, y no desde la que tiene el foco: con el foco en la barra no lo tiene ninguna, y con el teclado se iría siempre a la misma.

### 4. Lo que se lee en una fila

| Pasa | La línea de abajo |
|---|---|
| El agente está | Su estado y «desde 14:32»; si fue otro día, «desde el 26 dic» |
| Se está creando o lanzando | «creando», «arrancando» |
| Se está parando o quitando | Su estado y «cerrándose» o «quitándose» |
| No arrancó, o la app murió haciéndola | «terminada · ha fallado», «terminada · a medias» |
| El agente empezó otra conversación | Su estado y «otra conversación» |
| Las lleva otra ventana | «en otra ventana», y no «terminada», que es lo que da el núcleo |
| Se ha caído quien las lleva | «sin noticias», y la rama |

Detrás, si caben, los archivos sin guardar, los commits por delante y por detrás, y la rama. «ha fallado» y los demás avisos van en texto secundario: el terciario no se usa para lo que hay que leer para decidir. Con las letras de verdad *[medido, punto 8]*, a 200 px sale el agente entero al lado del nombre, y «necesita respuesta» sin la hora; a 260, con ella.

**Los nombres se limpian** (`tg_ui::names`): en una línea, sin controles, sin los caracteres que cambian el sentido de lectura ni los que no se ven, y hasta 200 caracteres. Dentro de una pregunta, hasta 60, y aislados: uno que se lee de derecha a izquierda no desordena la frase. El corte no parte un emoji ni una letra con su tilde, y uno sin nada que se vea es «sin nombre».

**Si se cae quien las lleva** (`Request::LoadSessions`) no hay más fotos, y lo que decía la última puede ser mentira. Lo dice un aviso fijo, «Las sesiones han dejado de funcionar. Cierra Termigod y vuelve a abrirlo.»; cada fila queda «sin noticias», de git solo se enseña la rama, se quitan el contador, los menús y las preguntas, y se paran los tres puntos. Las filas siguen, porque se puede ir a sus paneles antes de cerrar. Si a pesar de todo llega otra foto, vale ella.

### 5. Las preguntas

- **Parar y archivar preguntan si está trabajando, si espera respuesta o si no se sabe.** `is_working` es falso en un agente que no cuenta su estado, y pararlo sin más podría cortar una hora de trabajo.
- **Quitar pregunta siempre**, y dice si se borra su carpeta. Si con ella se perdería algo, el núcleo lo dice, se enseña, y se confirma con la misma lista.
- **Si la carpeta no se deja borrar**, sale el motivo, con «Volver a probar» y «Quitar solo la sesión».
- **La pregunta abierta no se sustituye**: la que llega espera su turno. Los botones salen en el mismo sitio, así que cada una lleva su número, apretar en una y soltar en otra no contesta, y el segundo clic de uno doble tampoco.
- **Se cierra sola si ya no se puede hacer**, porque la sesión se ha reanudado, se ha quitado o la lleva otra ventana.
- **Mientras hay una, los avisos no se ven**: en la ventana más pequeña no caben los dos, y los botones se quedaban fuera. Al contestarla vuelven. Sin pregunta, los avisos ocupan como mucho seis décimas partes de la barra, y con más se desplazan.
- **La que se acaba de pedir coge el foco y empieza en «Cancelar».** La que llega después, solo si el foco ya estaba en la barra: si no, se llevaría lo que se teclea en un terminal.

### 6. El foco y el teclado

- **Un clic en una fila no trae el foco**: lo coge la sesión a la que se va. Si el menú o la pregunta los abrió el ratón, al acabar el foco vuelve a donde estaba. Con el teclado se queda en la barra, porque la tecla puede seguir apretada.
- **Flechas, Inicio y Fin** mueven la elección; **Intro** va; la tecla **Menú** y **Mayús+F10** abren el menú; **Tab** pasa por el contador, «+», «⋯» y la pregunta, y da la vuelta; **Esc** cancela. Para salir de la barra están los atajos de la ventana, como desde un terminal.
- **Un clic o un Intro en una carpeta suelta abre su menú**: en una sesión el mismo gesto es «ir», y no puede acabar preguntando si se borra algo.
- **El menú es el de GPUI Kit, abierto a mano**: el suyo, con el teclado, sale al pie de la lista entera. Se cierra si pierde el foco, o si cambia lo que ofrece.
- **Lo que sale al pasar el ratón sale también al quedarse quieto en una fila con el teclado**, o en el «+», tras la misma espera de 500 ms: el nombre entero, por qué ha fallado, la rama. Va al lado de la barra, para no tapar las otras filas; se quita al moverse, al tocar el ratón y con Esc. La ruta de un proyecto, que no se puede elegir, va en lo de cada una de sus sesiones.
- **Si la sesión del panel está archivada y plegada, la elegida es «Archivadas»**, con el foco en la barra y sin él. También si se archiva mientras se está en ella.

### 7. Lo que oye un lector de pantalla

La barra es un grupo con una lista; cada fila, una opción con su nombre, su sitio y si es la elegida, y su descripción dice lo mismo que sale al pasar el ratón. El nombre de un proyecto es una etiqueta entre las opciones, con su ruta, y cada fila dice además el suyo.

**La que se pone a esperar se anuncia por su nombre**, «Arreglar el menú» espera respuesta, aunque el foco esté en otro sitio, con la región viva de GPUI Kit. Se comparan cuáles esperan y no cuántas: si una acaba y otra empieza a la vez, se dice; si solo queda una menos, no. Si son varias a la vez, se dice cuántas esperan en total. Cada anuncio es un elemento distinto, porque el mismo texto dos veces en el mismo no se oye.

### 8. Lo que se probó y lo que no

- **Los tests**: 119 en `tg-agents-view`, uno de ellos con el núcleo de verdad, y 13 más en `tg-ui`. Tardan cosa de un segundo.
- **Los repintados, contados** con las ventanas de los tests de GPUI: 0 en una hora con ninguna, una, diez y cincuenta sesiones paradas; 0 con la misma foto, con un cambio fuera de la vista y con uno que solo sale al pasar el ratón, que cuenta si hay un lector escuchando o si está abierto; 20 en 10 segundos con una trabajando a la vista, y 0 si queda fuera. Con cincuenta y con quinientas, las mismas filas por pintado. Quedarse quieto con el teclado cuesta uno.
- **La barra se ha visto pintada en un archivo, no en una ventana**, en los dos modos, a 200, 230, 260 y 480 px y con las letras de la app: con el pintor sin ventana de `gpui-pre-wgpu`, que es el de Linux, en una copia y en Windows. De ahí salieron tres arreglos: «⋯» no estaba centrado con el nombre, su anillo de foco tapaba el final del agente, y una respuesta larga se salía por el lado. Lo que cambió con la revisión se ha visto igual, a 200 y a 230 px y en los dos modos: lo que sale con el teclado, los avisos con pregunta y sin ella, y la barra cuando se cae quien lleva las sesiones.
- **77 cambios a propósito**, de uno en uno y en una copia, sobre todo en lo que se hace: el foco, el teclado, las preguntas, el orden y los repintados. 56 se notaron a la primera. De los otros 21, doce llevaron a un test nuevo o a afinar uno, y con él se notan; seis enseñaron que sobraba código, que se ha quitado; y tres no se notan: dos dan lo mismo, y del tercero, que la fila elegida se presente como la que tiene el foco, los tests de GPUI no enseñan nada.
- **La revisión probó otros 23 en lo que se pinta y lo que se oye, y 22 no los notaba nadie**: los colores sobre el granate, los avisos, los agentes encontrados, la opacidad de una pregunta y casi todos los nombres para un lector. Ahora se notan todos menos uno, el nombre del «+», que lo lleva un botón de GPUI Kit y no se puede mirar desde un test. Con lo que se ha escrito después son 70: 66 se notaron a la primera, dos llevaron a un test y uno enseñó que sobraba una línea.
- **Lo que los tests no ven**: los iconos y su color, el peso de la letra, lo que se nota el ratón sobre «⋯» y los nombres de los botones de GPUI Kit. El color de un texto se mira por la raya que lo subraya en los tests.
- **Clippy pasa para Linux y macOS**, en `tg-ui` y en `tg-agents-view`, con la receta de la nota 0003 (paquete P15) y lo que añade el punto 6 de «Decisiones (2026-12-27), el estado de una sesión» de la 0011. Allí no se ha ejecutado nada.
- **Nada se ha visto en una ventana**, ni se ha oído con un lector.

### 9. Lo que tiene que mirar el usuario

| Propuesta | La otra opción |
|---|---|
| **Sin los filtros «todas, esperando, trabajando»** que tomaba `docs/identidad-visual.md:25`. El contador cubre el más útil, y con pocas sesiones los otros dos solo ocupan sitio | Ponerlos cuando haya muchas |
| Las que esperan, contadas en la cabecera | Un grupo fijo arriba con esas filas |
| Lo del ratón, con el teclado: sale solo a los 500 ms, al lado de la barra | Con una tecla, que habría que saberse |
| Cuatro medidas que el documento no da: 72 px que se le dejan a un nombre antes de quitar el agente; 64 px, a una rama antes de quitarla; un 60 % del alto de la barra, a una pregunta o a los avisos; y un 15 % del color del texto, como fondo de «⋯» bajo el ratón, sobre el granate | Las que diga, y entonces van a los tokens de `tg-ui` |
| «sin noticias», y el aviso, si se cae quien lleva las sesiones | Otras palabras |
| Proyectos por nombre; dentro, por antigüedad | Por uso reciente, que hace saltar la lista |
| «⋯» solo en la fila elegida y en la que está bajo el ratón | En todas |
| El nombre se corta antes de quitar el agente | Quitar el agente, y dejar el nombre |
| «desde el 26 dic» para otro día | «desde ayer», que caduca a medianoche |
| Las preguntas, en una tira de la barra | Un diálogo en el centro |
| Quitar pregunta siempre | Solo si se pierde algo |
| Los textos de la primera pantalla, y una sola frase con los agentes sin probar | Los que diga |
| Las archivadas y las carpetas sueltas, plegadas al final | Una pantalla aparte |

### 10. Límites

- **La barra es otro suscriptor del núcleo**, y cada uno cuesta otro juego de fotogramas por terminal (nota 0010, punto 12). Sin medir: es de P50.
- **De fábrica la barra ocupa el 18 % de la ventana**, 230 px en una de 1.280, y no los 260 del documento. Es de P47, que toca esas disposiciones.
- **Pasada la medianoche**, «desde 14:32» sigue así hasta que algo repinte.
- **Un aviso larguísimo**, que pase de seis décimas partes de la barra, solo se desplaza con el ratón. Un lector lo oye entero.
- **Si se cae quien las lleva, no se sabe si sus agentes siguen**, y la barra no lo dice más que con «sin noticias». El aviso de la ventana sale además del de la barra.
- **No hay barra de desplazamiento**: que la lista sigue por debajo se nota en la fila cortada, si cae así.
- **Al fallar quitar una carpeta sin sesión, el núcleo no dice cuál era.** Con dos a la vez, una se queda apuntada sin que se note en nada.
- **El motivo de no poder quitar una sale dos veces**: en la barra, con lo que se puede hacer, y en el aviso de la ventana.

### 11. Lo que se descartó, y lo que se hizo de otra forma

- **`uniform_list`**, que solo admite un alto, y `list()`, que mide lo que aquí ya se sabe.
- **Un árbol** para los proyectos: obligaría a poder elegirlos. Y **plegarlos**, que escondería una que espera.
- **«Volver a mirar los cambios» en el menú**: a 260 px los cambios casi nunca caben en la fila, así que pulsarlo no enseñaría nada.
- **Buscar entre las sesiones, y cambiarles el nombre**: lo segundo no tiene orden en el núcleo.
- **Dejar el nombre de una pregunta en dos líneas**: se cortaría la pregunta, que va detrás. Se corta el nombre, a 60 letras.
- **Que el contador fuera él mismo un aviso** para el lector de pantalla: dejaría de ser un botón. Lo anuncia algo aparte, que no se ve.
- **Darle a `SessionStatus` otro detalle para la fila**: se le quita el suyo, porque la fila dice más.

## Decisiones (2026-12-27), el botón que se movía

Lo decidió un agente por delegación del usuario. La primera pantalla iba centrada en vertical, y al llegar la lista de agentes, que puede tardar segundos, todo subía: «Nueva sesión» saltaba 52 px en una ventana de los tests, justo cuando se podía ir a pulsarlo. Lo enseñó un test de `tg-app`, que en un runner midió dónde estaba el botón y pulsó cuando ya no estaba ahí. Ahora empieza siempre a un quinto del alto de la barra, tenga lo que tenga debajo, y solo sube si no cabe. Es una propuesta: la otra opción es seguir centrándola y guardar de antemano el sitio de la lista.
