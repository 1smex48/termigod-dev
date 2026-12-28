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
- **De fábrica la barra ocupa el 18 % de la ventana**, 230 px en una de 1.280, y no los 260 del documento. **Resuelto en P47**: ahí mide ya 260 (nota 0013, punto 62).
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

## Decisiones (2026-12-27), paquete P46

El cuadro de «nueva sesión», `tg_agents_view::NewSession`. Lo de esta sección lo decidió también un agente por delegación del usuario. Lo que se ve y no está en `docs/identidad-visual.md` es una propuesta: está en el punto 21.

### 12. Lo que tienen que saber P48 y P50

- **Hay que ponerlo en la ventana**, encima de `Shell` y como último hijo de algo que la ocupe entera: `div().relative().size_full().child(shell).child(new_session.cached(…))`, con un estilo `absolute` y `size_full`. El ejemplo está en la documentación del tipo. Abierto tapa la ventana; cerrado no ocupa nada. **Sin eso, `open` da el foco a algo que no se ve.** Es lo único que cambia de lo que se había acordado, `NewSession::new(core, go_to, window, cx)` y `open(window, cx)`.
- **La raíz tiene que ser `Root`**, de GPUI Kit, que es quien mueve el tabulador. Ya lo es.
- **`cached` no es un adorno**: con él, lo que escriba un agente debajo no repinta el cuadro.
- **`go_to` se llama con el cuadro cerrado y el foco ya devuelto**, y desde ahí se puede leer y llamar a las dos vistas. Que no guarde fuerte a quien guarde el cuadro.
- **Escucha al núcleo solo mientras está abierto o se está creando una.** Cerrado y quieto no es otro suscriptor.
- **Con la barra se entiende solo**: comparten lo que queda por contar por la ventana en la que están, sin que quien los monta haga nada.
- **`Untouchable` está ahora en `tg-ui`**, con `Passage` y `Fade`, y no solo en `tg-shell`, como decía el punto 1: P48 borra los tres de allí.

### 13. Un cuadro propio, y no el diálogo de GPUI Kit

El diseño previo usaba `open_dialog`, que no hay que montar. Se dejó por lo mismo que las preguntas de `tg-shell` (nota 0013, punto 52), y por algo más *[leído en `src/root.rs` y `src/dialog/dialog.rs` de `gpui-component` 0.12.0]*:

- **Al cerrarse devuelve el foco siempre**, también si ya lo tiene otro. Con la pregunta de cerrar la ventana encima, el Escape que iba para «Cancelar» interrumpiría al agente.
- **Se repinta con lo de debajo**: con un agente escribiendo, al mismo ritmo *[medido al diseñarlo: diez de debajo, diez suyos]*. Este, ninguna de diez *[medido]*.
- **Entra y sale en 180 ms**, y el documento de identidad pide 280 y 180.

Cuesta una línea al montarlo y pintar su salida. El cuadro hace lo que las preguntas: 280 ms y 8 px al entrar, 180 al irse, 480 px de ancho, sin velo.

### 14. Lo que se ve

| Grupo | Qué hace |
|---|---|
| Nombre de la tarea | Tiene el foco al abrir. En blanco se puede: dice cómo se llamará, que es como la carpeta |
| Agente | Los que se conocen, con su versión. El que no se puede usar está, con su motivo, y no se puede elegir. Mientras se buscan, el de la última vez, que ya vale |
| Carpeta del proyecto | Se escribe, o «Elegir…»: sin sesiones abre el cuadro del sistema; con ellas, un menú con las ocho últimas carpetas y «Otra carpeta…». Debajo, qué hay en ella y, si algo ha ido mal, «Volver a mirar» |
| Dónde trabaja | «En su propia carpeta y su rama», que es lo de serie, y «En la carpeta del proyecto», cada una con lo que supone para lo que se tenga a medias |
| Sale de la rama | Solo si va en su propia carpeta. Empieza por «main, la de ahora», y se puede buscar |
| Abajo, siempre a la vista | Lo que se va a ejecutar, el último error, dónde trabajará si no es donde se había dicho, qué falta y los botones |

- **Lo de la última vez sale de la foto**: el agente, la carpeta y si iba en la suya, de la sesión más nueva. Así vale también después de reiniciar, sin guardar nada ni pedir otra orden al núcleo. Con el cuadro usado, manda lo que se dejó puesto. **La rama no se recuerda** al cambiar de carpeta ni al reiniciar. **Que no fuera en la suya vale solo para esa carpeta**: la foto no dice si se eligió o es que allí no se podía, y en otra se vuelve a lo de serie, que es lo que no toca nada del usuario.
- **Que haya cambios sin guardar no se mira.** El encargo pedía decirlo, y `FolderInfo` no lo trae: habría que abrir los archivos, y el núcleo lo evita mientras algo trabaje ahí. Se dice siempre, en la propia opción, porque es verdad siempre: lo que está a medias no va a la carpeta nueva.
- **De una sesión que no iba en su propia carpeta se toma la suya**, y no la principal del repositorio, que puede ser otra: una subcarpeta, o un worktree hecho a mano.

### 15. Lo que no se decide solo

Con lo de siempre ya puesto, un Intro crea. Así que nada de lo que llegue mientras se escribe cambia lo que ese Intro va a hacer:

- **Si git no ha podido mirar la carpeta no se elige nada**, y hay que decir dónde trabaja. Pasar solo a la del proyecto lanzaría el agente sobre lo que hay a medias. Lo que se conteste vale para esa carpeta.
- **Si no es un repositorio, o no tiene commits**, sí vale la del proyecto, porque no hay otra; y lo dice abajo, con un aviso.
- **Si el agente elegido deja de valer**, se queda elegido, con su motivo, y no se puede crear hasta elegir otro. El primero que se pueda usar se elige solo la primera vez.
- **Se manda la rama que se enseña**, por su nombre, y no «la de ahora»: un agente puede cambiar de rama con el cuadro abierto.
- **Hasta que no se sabe qué hay en la carpeta no se crea.** De la misma no hay dos preguntas a la vez, porque contestan en cualquier orden; si hace falta otra, se hace cuando llega la primera, y mientras tanto lo de antes se ve pero no vale. Se vuelve a preguntar si cambian los ajustes, que es de donde sale la orden de preparación.

### 16. Crear, y cómo acaba

- **Se espera a que esté creada**, y entonces se cierra y se va a ella. Mientras, dice por dónde va, y siempre que cerrar no la para.
- **Que deje de estar en la foto no quiere decir nada.** Al fallar, el núcleo la quita de la foto y después lo cuenta. Se espera al error: si no, sería de nadie, y otro Intro repetiría el número.
- **Con un error no se pierde nada**: sale con las palabras del núcleo y el foco vuelve al nombre. La siguiente vez va **con el mismo número**, si no lo tiene ya una: así el aviso que da la ventana se quita solo cuando sale bien *[deducido de `crates/ui/tg-shell/src/shell/sessions.rs`]*. Si se han perdido respuestas (`Event::Lost`), con otro.
- **Lo que falla con el cuadro cerrado vuelve entero** la próxima vez que se abra sin ningún nombre puesto: el nombre, el agente, la carpeta y dónde trabaja, con el motivo. Con solo el nombre, un Intro la crearía en la carpeta que se hubiera puesto después para otra. Si fallan varias, de una en una.
- **Los avisos** (rutas largas, archivos sin copiar, cómo fue la orden) salen **en el mismo cuadro**, que es donde se está mirando, antes de ir. Si su agente no ha arrancado y la sesión se ha quedado, eso va lo primero. De lo que escribió la orden se enseñan las últimas doce líneas, sin secuencias de escape.
- **Un aviso ya contado de ese proyecto no vuelve a parar** mientras viva la app. Que falle la orden o que no arranque el agente, siempre.
- **Si se había cerrado el cuadro, salen en la barra**, en una tira con «Ver» y «Quitar». No se vuelve a abrir solo: taparía la ventana sin tener el teclado, y el Escape con el que se querría quitar se lo llevaría el agente de debajo. Si lo que pasa es que ha fallado, de eso avisa la ventana.
- **La que para el usuario mientras se crea no la contesta nadie.** Diez segundos después de que desaparezca se deja de escuchar. A la que ya está creada no se la espera, aunque se cierre antes de ir a ella.

### 17. El teclado y el foco

- **Nada se hace con la tecla apretada, sino al soltarla**, ni Intro ni Escape. Una tecla que ya venía apretada no cuenta: ni el Intro con el que se eligió en la paleta, ni la letra del atajo si se suelta antes Ctrl. En X11, donde GPUI no dice que una tecla se repite, no cuenta la primera hasta que se suelta alguna.
- **Si la sesión llega con una tecla apretada, se va al soltarla**, o cuando la ventana deja de estar delante. Un agente recién abierto puede preguntar si se fía de la carpeta, y las repeticiones le contestarían que sí. Cuenta la última que se ha apretado, que es la que se repite. En Windows una puede subir con otro nombre: con «?», si se suelta antes la de mayúsculas, sube «'» *[leído en `src/keyboard.rs` de `gpui-pre-windows` 0.3.15]*. Así que, si sube una que no se había apretado, se da por soltada la última, menos Intro, Escape y el espacio, que se llaman siempre igual.
- **Intro crea** desde los campos, las listas y los textos largos; en un botón, lo pulsa. Si falta algo, lleva a donde se arregla. **Las flechas** eligen y se saltan lo que no se puede. **Tab** da la vuelta, y lo que tiene el foco queda a la vista. **Escape** cierra, y lo escrito sigue ahí, seleccionado.
- **Si el foco se lo lleva otro, el cuadro se quita y se lo deja.** Lo que se quite con el foco puesto lo suelta antes, porque si no se lo quedaría un panel.
- **Pulsar fuera no cierra.** En la paleta y en las preguntas sí, pero aquí hay cosas escritas.
- **Lo que pasa sin que se mueva el foco se anuncia** a un lector de pantalla, con `LiveRegion` de GPUI Kit, como en la barra: el error, que interrumpe; por dónde va; que trabajará en la carpeta del usuario; que en la carpeta algo va mal; lo que falta, al faltar y cada vez que se intenta crear; y que está creada, con avisos o sin su agente, aquí y en la barra. Con los papeles `Alert` y `Status` solos, en Windows no se avisa de nada *[leído en `src/adapter.rs` de `accesskit_windows` 0.35.2]*.

### 18. Lo que se va a ejecutar

La orden de preparación y, si los ajustes los cambian, el programa del agente y los argumentos de más salen como texto y van en la parte que no se desplaza: en la ventana más pequeña no se verían de otra forma, y con el nombre y un Intro ya se habrían ejecutado. **Lo que no se ve se escribe con su código** (`\n`, `\u{202e}`), de otro color, porque una ruta de Windows puede llevar un `\n` escrito; y un argumento con espacios, entre comillas. Las ligaduras van apagadas, como en el terminal. En los textos del núcleo, las órdenes van entre «» y no entre comillas invertidas, que con IBM Plex Sans se montan en la letra de delante *[visto]*.

**Se ven cuatro líneas a la vez, y se puede llegar a las demás.** Con más de treinta letras la etiqueta va encima, y en cada línea caben unas sesenta. Si aun así no cabe, dice «Hay más abajo», el tabulador para ahí y las flechas, las de página, Inicio y Fin la mueven. Si cabe, no es una parada. Lo mismo hacen un error largo, con tres líneas, y lo que escribió la orden, con ocho.

### 19. Las piezas

| Archivo de `src/` | Qué hace |
|---|---|
| `new_session/form.rs` | Qué se puede hacer, qué falta y qué se va a ejecutar, en palabras. Sin ventana |
| `new_session/news.rs` | Lo que hay que contar de una recién creada. Sin ventana |
| `new_session.rs` | Lo que se guarda, los eventos, el foco y el teclado |
| `new_session/long.rs` | Un texto que puede no caber: si cabe, cómo se mueve y si queda algo |
| `new_session/choices.rs`, `render.rs` | La lista de la que se elige una cosa, y cómo se pinta lo demás |
| `untold.rs` | Lo que queda por contar, entre el cuadro y la barra de la misma ventana |
| `pieces.rs` | Lo que comparte con la barra |

Se repinta solo si cambia algo de lo que se dice (`Shown`), que se compara entero.

### 20. Lo que se probó y lo que no

- **Los tests**: de 119 a 200 en `tg-agents-view`, y uno más en `tg-ui`. Casi todos con un núcleo de mentira, en menos de un segundo entre todos. Uno va de extremo a extremo, con el núcleo, git, un pseudoterminal y `fake-agent` de verdad: el botón de la barra, elegir la carpeta, el nombre e Intro, y queda una sesión en su carpeta y en su rama, con la orden de preparación ejecutada ahí y no en la del usuario, y se va a ella. Tarda entre dos y cuatro segundos *[medido, seis veces, solo y con los demás a la vez]*.
- **Con el `Shell` de verdad debajo**, en una copia y sin guardar la prueba, que es de P48: se abre con su atajo y desde la paleta con el Intro sin soltar, sus atajos no hacen nada mientras está, y al cerrarse el foco vuelve a su panel *[medido]*. La pregunta de cerrar la ventana no se ha probado con él: lo que hay es un test en el que el foco se lo lleva la barra, y el cuadro se quita y se lo deja.
- **Los repintados, contados**: 0 con una foto, unos agentes y una carpeta que dicen lo mismo, 0 en diez repintados de lo de debajo, 0 en una hora quieto, sin el foco en un campo, y 0 cerrado. Con el foco en un campo parpadea el cursor de GPUI Kit, que se para a los cinco segundos.
- **Se ha visto pintado en archivos, no en una ventana**, como la barra (punto 8): catorce estados en los dos modos, a 1.280 × 800 y a 640 × 480, con las letras de la app. De ahí salieron tres arreglos: con orden y argumentos a la vez no se veía la rama entera a 800 px de alto; las comillas invertidas; y el pie, que iba apretado. Después de la revisión, otros siete en los dos modos, con órdenes, errores y salidas que no caben.
- **58 cambios a propósito**, de uno en uno y en una copia, según quien lo escribió; de la lista se guardaron 18, así que la cuenta no se puede repetir: 45 se notaron a la primera. De los otros 13, diez llevaron a un test nuevo o a afinar uno, y con él se notan; dos enseñaron código que sobraba, que se ha quitado; y el otro lo tapaba uno de esos dos, y ahora se nota.
- **La revisión hizo otros 18 en lo que se pinta, lo que se oye y lo que falla, y 16 no los notaba nadie.** De ellos se notan ahora 15. El otro, que la opción elegida se presente como la que tiene el foco, los tests de GPUI no lo enseñan, como en la barra. Con lo que se corrigió son 52: 41 se notaron a la primera y diez llevaron a un test o a afinar uno.
- **Lo que los tests no ven**: que lo que se anuncia esté puesto en el cuadro, y no solo bien hecho; que se anuncien la advertencia y lo que va mal en la carpeta; los nombres de los botones de GPUI Kit; y las ligaduras.
- **Clippy pasa para Linux y macOS**, en `tg-ui` y en `tg-agents-view`, con la misma receta que en el punto 8. Allí no se ha ejecutado nada.
- **Sin probar**: el cuadro del sistema de verdad, que en los tests es de mentira, y si en Windows los terminales se siguen pintando mientras está abierto; X11, del que solo se ha probado aquí la regla; y cómo suena con un lector. De lo que oye uno se ha mirado lo que se le da en las listas, en lo que se ejecuta y en lo que se anuncia, y no lo que hace con ello.


### 21. Lo que tiene que mirar el usuario

| Propuesta | La otra opción |
|---|---|
| 480 px de ancho, arriba y sin velo, como la paleta y las preguntas | Más ancho, u oscurecer lo demás |
| «Dónde trabaja», dos opciones explicadas | Una casilla |
| ✓ al final de la elegida, además del fondo y la barra | Solo la barra |
| Los agentes que no están, siempre a la vista | Plegados |
| Ir a la sesión cuando está creada | Ir en el acto, y el error en un aviso |
| Cerrar mientras se crea no la para | Pararla |
| Los avisos, en el cuadro; si se cerró, en la barra | En el panel de la sesión: pide tocar `tg-shell` |
| Un aviso ya visto de ese proyecto no para otra vez | Siempre |
| Pulsar fuera no cierra | Que cierre |
| Lo que ocupa la etiqueta de lo que se ejecuta, un 45 % del pie; y lo que se ve de un texto largo, cuatro líneas, tres de un error u ocho de lo que escribió la orden | Las que diga |
| La etiqueta encima si la orden pasa de treinta letras; «Hay más abajo»; y el código de lo que no se ve, del color de los avisos | Otra señal |
| Los textos | Los que diga |

### 22. Límites

- **Los argumentos se enseñan enteros**, y alguien podría haber puesto ahí una clave.
- **Lo que no se ve se oye igual que su código escrito**: a un lector de pantalla no le llega el color.
- **Si se eligió trabajar en la carpeta del proyecto y se reinicia la app**, vale para esa carpeta y no para las demás. Y si entonces no había git y ahora sí, en esa carpeta sigue puesta la del proyecto: se ve cuál está elegida, y no sale ningún aviso.
- **En macOS, de una tecla que se suelta con Cmd apretado no llega nada** *[de lo que se sabe de AppKit, sin probar]*. Al crear se olvidan las que hubiera; si se aprieta después, el cuadro espera a la siguiente, o a que la ventana deje de estar delante.
- **Los avisos de la barra que son de P44** (que las lleva otra ventana, que no se pueden guardar) llevan solo su papel, sin `LiveRegion`: por lo del punto 17, tampoco se anuncian al salir. No se ha tocado aquí.
- **Lo que falló y no se ha vuelto a pedir se pierde al cerrar la app.**
- **Entre pulsar «Crear» y que el núcleo lea los ajustes pasa un instante**: si cambian justo entonces, se ejecuta lo nuevo.
- **El nombre se corta a 200 caracteres** en el núcleo, sin decirlo.
- **`~/` no se entiende** al escribir una carpeta: el núcleo pide la ruta completa, y lo dice.
- **Escribir `\\equipo\…` hace que Windows se conecte a ese equipo**, porque se mira qué hay. Se espera medio segundo desde la última letra.
- **La ruta va en su campo sin limpiar**, porque es la que se usa. Una que no sea texto se ve con el carácter de sustitución, y vale si no se toca.
- **El error de crear sale también en el aviso de la ventana.**
- **Si la barra no está en la disposición**, los avisos de una que se creó con el cuadro cerrado no se ven hasta que se ponga.
- **De una carpeta en la que git sí contesta y no se fía**, se dice lo que dice el núcleo, que es cómo arreglarlo; el cuadro no lo arregla.
- **Los menús y el desplegable son de GPUI Kit**, y sus teclas actúan al apretarlas. No crean ni cierran nada.
- **En los textos del cuadro del sistema** manda el sistema.

### 23. Lo que no se siguió del diseño previo y de su crítica, y lo descartado

El diseño se escribió antes que el código y otro agente lo criticó. Se siguió casi todo de la crítica, también empezar de cero con un cuadro propio. Lo que se hizo de otra forma:

- **Lo que se ejecuta no va en dos sitios**, como pedía la crítica, sino solo abajo.
- **«Ver», en la barra, abre el cuadro con los avisos**, y no los despliega allí: a 230 px no se leen.
- **En X11 no se copia lo de la ventana** (`Shell::is_held_still`), que sabe qué tecla abrió la paleta: aquí no se sabe cuál lo ha abierto.
- **Dos ✓ no había**: el de «se puede usar» se cambia por el icono de todos los agentes, `square-terminal`, y el ✓ es solo de la elegida, como pedía.

Descartado: el grupo de botones de radio de GPUI Kit, que no deja poner el anillo del documento; plegar la rama, que sería un pliegue para un solo control; un botón de parar aquí dentro, que ya está en la barra y en el panel; y guardar en el disco lo último que se usó, que pediría una orden nueva.

**Iteraciones de interfaz**: 1, si ninguna comprobación lo devuelve.

## Decisiones (2026-12-27), los agentes ocupan siempre lo mismo en el cuadro

Lo decidió un agente por delegación del usuario. Es lo mismo que en «el botón que se movía», ahora en el cuadro de «nueva sesión»: mientras se buscaban los agentes había una línea, y al llegar la lista bajaban la carpeta, dónde trabaja y los botones. Lo enseñaron dos tests en un runner de Windows, que pulsaron «Elegir…» justo entonces y no abrió nada.

- **Cada agente ocupa siempre dos líneas**: su nombre y, debajo, su versión y lo que haya que saber de él («2.1.358 · sin probar todavía con Termigod»). Con eso sobra la frase de todos juntos, que solo queda en la barra.
- **Mientras se buscan se guarda el sitio de tres**, que son los que conoce Termigod. Un test con el núcleo de verdad mira que sean esos.
- **Puede moverse todavía** si a uno le pasa algo que no cabe en una línea, o si no se puede usar ninguno, que entonces se dice debajo. Y al saberse qué hay en la carpeta aparecen la rama y lo que se va a ejecutar, y los botones bajan: hasta entonces «Crear» está apagado.
- Es una propuesta: la otra opción es poner los agentes al final, donde no empujan nada.

## Decisiones (2026-12-28), paquete P50

Las sesiones, en una ventana de verdad (`docs/plan-hito-2.md`, P50). Lo hizo un agente por delegación del usuario. Todo es con `fake-agent`: con agentes de verdad falta.

- **Medido con:** Windows 11 x64 (10.0.26100), pantalla de 2560×1600 a 240 Hz con escala 1,25, `cargo build -p tg-app --release` y, a la vez, otros programas compilando.
- **Los guiones** están en `docs/decisions/0014-datos/pasos/`: `selector`, `sesiones`, `sesion-trabajando` y `avisos`. Lo que comparten, en `reparto.ps1`. Los cuatro acaban sin fallos.

### 24. Lo que se ha visto

| Qué | Resultado |
|---|---|
| Tres sesiones a la vez, creadas con el teclado | Tres carpetas y tres ramas, y la del proyecto intacta. La orden de preparación, una vez en cada una |
| Matar la app (`Stop-Process -Force`) con las tres trabajando | No queda ningún agente. Al abrirla vuelven las tres, y a cada una se le pide seguir su conversación |
| Las que esperan | El contador dice cuántas; Ctrl+Mayús+R va a una y, al contestar, a la siguiente |
| El anillo | Sale en el panel de la que espera si se ve y no tiene el foco, y se queda quieto. Se quita al ir a ella |
| El aviso de Windows | Con la ventana detrás llega uno, con el nombre de la sesión, el del agente y qué espera, y nada de lo que ha escrito. Con la ventana delante, ninguno. Al ir a la sesión se retira |
| Cerrar con una trabajando | La primera X pregunta. La segunda, pasado segundo y medio, cierra, y no queda ningún programa |
| El selector | Sale la primera vez, sin nada en marcha debajo. Cerrar sin elegir no apunta nada y vuelve a salir. Después de elegir, no |

El aviso se ha comprobado preguntándole a Windows los que tiene de la app (`ToastNotificationHistory`), que los apunta también cuando «No molestar» no deja que se vean. Con una compilación de desarrollo hay que preguntar por `TermigodApp.Development`.

### 25. Las medidas

| Qué | Medido |
|---|---|
| Renders con una sesión trabajando que no escribe nada, ventana delante | 20 en cada ventana de 10 s, doce de doce |
| Lo mismo, con la ventana detrás | 0, doce de doce |
| CPU de la app, ventana delante | Entre el 1,4 y el 2,3 % de un núcleo |
| CPU de la app, ventana detrás | Entre el 1,0 y el 1,7 % |
| De arrancar a la ventana abierta | De 196 a 234 ms, también con tres sesiones por reanudar |
| Memoria privada, con un terminal y tres sesiones | 76 y 77 MB. Con un terminal solo eran 61 (nota 0014) |
| Cada render | Mediana de 0,3 a 0,7 ms; percentil 99, de 1,5 a 2,5 |

- **El criterio 7 se cumple**: como mucho 2 renders por segundo con la ventana activa, y ninguno sin ella.
- **La CPU es con el contador de ciclos**, en ventanas de 10 s y con otros programas trabajando. El tope de reposo de `docs/identidad-visual.md`, un 2,5 % a 240 Hz, es para la app quieta; con una trabajando tampoco se ha pasado. Lo que añade el indicador no se ha separado de lo que ya gasta la app quieta.
- **Cuatro ventanas y no ocho cada vez**, porque `fake-agent` vive como mucho 120 s.

### 26. Lo que falta

- **Con agentes de verdad**, todo: los estados que cuentan, reanudarlos, y los dos casos con otra cosa trabajando. Pide el permiso del usuario y que tenga la sesión iniciada en ellos.
- **Ver el aviso en la pantalla y pulsarlo.** Que Windows lo tenga no dice cómo se ve, y que al pulsarlo la ventana pase delante solo está en un test con la plataforma de mentira.
- **El cuadro del sistema** con el que se elige la carpeta, un lector de pantalla, otras escalas y dos monitores.
- **Un detalle feo**: en el globo de una sesión, una ruta larga de Windows se partía detrás de «C:». Arreglado el mismo día: punto 27.

## Decisiones (2026-12-28), las rutas que no caben en una línea

Lo decidió un agente por delegación del usuario.

27. **Una ruta de Windows se corta detrás de una barra invertida.** En lo que sale al llegar a una sesión, `C:\…` dejaba `C:` solo al final de una línea, y el último nombre se partía por la mitad. Es la regla de Unicode, que GPUI sigue: no se corta al lado de una barra invertida, y sí detrás de unos dos puntos. Se le dice con dos caracteres que no se ven (`breakable`, en `src/pieces.rs`), solo en lo que se pinta: a un lector de pantalla le va el texto como está. Las rutas de Linux y de macOS ya se cortaban bien. Se ve con el guion `rotulo` de `0014-datos`.
