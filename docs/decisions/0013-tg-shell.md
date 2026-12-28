# 0013 — `tg-shell`: el dock y las tres disposiciones

- **Fecha:** 2026-12-25
- **Estado:** decidida el 2026-12-25 por un agente, por delegación del usuario; ver «Decisiones (2026-12-25)». Es el primer cambio del paquete P23 de `docs/plan-hito-1.md` (líneas 309 a 314). El crate `crates/ui/tg-shell` está escrito; todavía no lo usa nadie: lo abrirá `tg-app` (P24). Lo que tiene que ver o contestar el usuario está en el punto 10.
- **Código citado:** `tg-shell`, el que llega con esta nota, por archivo. GPUI Kit, en `reference/gpui-kit/`, etiqueta `v0.12.0`, que es `gpui-component` 0.12.0; GPUI, en `reference/zed/`, commit `a36d485`, que es `gpui-pre` 0.3.15. Los números de línea de los documentos son del commit `6374a3b`.
- **Medido con:** Windows 11 x64 (10.0.26100), Rust 1.100.1, el 2026-12-25, con las ventanas de mentira de los tests de GPUI. **Nada de esto se ha visto en una pantalla**, y en Linux y macOS falta su CI.

## Contexto

El plan pide un crate con el dock, el registro de paneles, las disposiciones y la paleta de comandos. La nota 0002 dejó una lista de preguntas para él («Decisiones (2026-12-19), paquete P6», punto 12) y dos fallos vistos en el prototipo S1: tras soltar una pestaña arrastrada los atajos no respondían hasta hacer clic (0002:513), y en «Editor primero» el panel de abajo no encogía con la ventana (0002:541).

P23 depende de P22, la vista del terminal. Este cambio se hizo antes de que esa vista acabase, porque no la necesita: el dock no sabe qué hay dentro de un panel, y los tests usan paneles de mentira. Los atajos, la paleta y abrir terminales de verdad van en el segundo cambio, que sí la necesita.

## Resumen

- `tg-shell` tiene una vista, `Shell`; un registro, `Panels`, al que se le dice quién hace los paneles de cada tipo; y un trait, `Panel`, que es dar un título y el foco.
- Un panel es la misma entidad mientras esté en alguna de las tres disposiciones. Cerrarlo lo quita de las tres y lo suelta.
- Se guarda al soltar un borde, al mover o elegir una pestaña y al cerrar un panel, y solo si algo ha cambiado. No hay temporizador.
- El fallo del foco viene de las pestañas de GPUI Kit, que tienen foco propio y lo pierden al cambiar de grupo. Las nuestras no lo tienen.
- Todo va en el centro del dock, en divisiones que se reparten la ventana. Ningún panel tiene una medida fija, así que todos encogen con ella.

## Decisiones (2026-12-25)

Lo de esta nota lo decidió un agente por delegación del usuario; si el usuario no está de acuerdo, se cambia.

### 1. Los paneles

- **`Panels::new().with(tipo, fábrica)`.** La fábrica recibe el `PanelId` y devuelve la vista. La da quien abre la ventana, así que `tg-shell` no nombra `tg-terminal-view`. No se usa el registro de GPUI Kit (`PanelRegistry`) porque es uno para toda la app: dos ventanas compartirían las vistas.
- **Se hacen la primera vez que se pone una disposición que los lleva**, no al arrancar: un terminal que solo está en otra superficie no lanza su programa hasta que se va a ella. Los que están detrás de otra pestaña se hacen a la vez que los que se ven, pero no se pintan. **Para el segundo cambio**: la fábrica de los terminales tiene que contar con que uno tapado no sabe lo que mide hasta que se elige; o abre su programa entonces, o lo abre con una medida supuesta.
- **Un tipo sin fábrica sale como una zona vacía.** Hoy, el editor y los agentes.
- **El foco se le pide a cada panel una vez**, al hacerlo. Así, `Shell::close` se puede llamar desde el propio panel, que es lo que hará un terminal cuando acabe su programa. Lo comprueba `un_panel_se_cierra_desde_dentro`.

### 2. De `LayoutSpec` al dock y de vuelta

- **El envoltorio de la raíz**: con la raíz en pestañas se pone una división de un solo hijo, y al volver se quita. Al volver, también se aplanan las divisiones que sobren.
- **Los pesos pasan a píxeles** con lo que mida el dock en ese momento, para que cada panel se pinte una sola vez y ya con su tamaño: un terminal se redimensiona cada vez que cambia el suyo.
- **Al volver, una división que no se ha movido conserva sus pesos tal cual.** «No se ha movido» es que cada hijo mide lo que decían sus pesos, con medio píxel de margen por lo que redondea el dock. Las que sí se han movido pasan a pesos sobre 10.000, y ninguno es cero.
- **El mínimo de 100 px del kit no cambia lo guardado.** En una ventana de 240 × 160, donde las disposiciones no caben, los pesos siguen siendo los mismos y al agrandarla todo vuelve a su sitio. Para eso hay que corregir al kit (punto 7).
- **Un volcado con docks en los lados es un error**, no algo que se tire sin decirlo. `Shell` no los usa nunca, y ningún arrastre de los tests al azar ha creado uno.

### 3. Leer y guardar

- **Al crearse, `Shell` pide las tres y no enseña ninguna hasta que las tiene.** Así un panel nuevo no puede llevar el número de uno que todavía no se conoce. Hasta entonces es un fondo liso.
- **Sin nada guardado, o si no se puede leer, la de fábrica.** Si no se pudo leer se dice, y no se guarda nada encima hasta que el usuario cambie algo; entonces el núcleo aparta el archivo que no entendió (nota 0010).
- **Cuándo se guarda**: cada vez que el dock avisa de un cambio, si la disposición es distinta de la última que se mandó guardar. **No hace falta freno**: el dock no avisa mientras se arrastra un borde, solo al soltarlo (`crates/base/src/dock/dock_area.rs:1160-1186`), así que un arrastre es una escritura. Un temporizador solo añadiría un rato en el que cerrar la app pierde el cambio.
- **Cambiar de superficie antes de que se guarde la anterior** no la pierde: la orden ya está en la cola del núcleo, que las atiende en orden.
- **Si guardar falla**, se dice, y esa disposición se vuelve a mandar con el siguiente cambio o al cambiar de superficie. Si había otra más nueva detrás, el fallo de la vieja no cuenta. No se reintenta sola: con el disco lleno sería insistir para nada. **Límite**: si falla y se cierra la app sin tocar nada más, ese cambio se pierde.
- **Una lectura que llega tarde**, o que ha pedido otro, no pisa lo que hay. Si se pierden eventos (`Event::Lost`), se vuelven a pedir las que falten. Las que se estaban guardando cuentan como si hubiesen fallado, porque entre lo perdido puede estar el error: se vuelven a mandar con el siguiente cambio o al cambiar de superficie, sin aviso, y como mucho se guarda una vez de más.
- **Con dos ventanas** no se ha pensado: las dos leerían y guardarían las mismas tres disposiciones, y se quedaría la de la última que guardase. El hito 1 solo abre una.

### 4. Un árbol que no cabe

`LayoutSpec` admite 16 niveles y 1.024 paneles, y el dock, los que sean. **Se deshace el cambio y se dice**: vuelve la última disposición válida, con los mismos paneles. La otra salida, dejarlo como está sin guardarlo, haría que lo que se ve al cerrar no fuese lo que se ve al abrir. Impedirlo antes de soltar no se puede: el dock no pregunta si se puede soltar ahí *[leído en `crates/base/src/dock/tab_group.rs`]*.

### 5. Cerrar

- **Se quita de las tres disposiciones y se suelta su vista.** El sitio es para el de al lado si es de su tipo, y si no, se lo reparten los de su división, en la proporción que tenían (punto 28).
- **Cerrar el último deja uno nuevo**, del tipo que esa superficie pone delante (`Surface::front()`): en «Terminal primero», un terminal recién abierto. Una ventana vacía pediría inventar una pantalla que el documento de identidad no tiene. Desde P47 pasa también si solo quedaría la barra de sesiones, y el nuevo va en el sitio del que se cierra (punto 63).
- **Los números nuevos los reparte `Shell`**, por encima del más alto de los tres archivos, y el de un panel cerrado no se vuelve a dar mientras la app esté abierta.
- **El cierre no pasa por el dock**, que se niega a cerrar el último panel de un grupo que está solo.
- **Para el segundo cambio**: hoy no hay forma de volver a abrir un panel cerrado ni de volver a la disposición de fábrica. Y si algo cierra solo el panel de un terminal cuyo programa muere nada más empezar, el nuevo haría lo mismo sin fin: quien lo conecte tiene que dejar a la vista el que ha fallado.

### 6. El foco

**La causa del fallo del prototipo.** La pestaña de GPUI Kit tiene un foco suyo (`crates/base/src/tabs.rs:160-167`) y se lo queda al pulsarla. Al soltarla en otro grupo, el elemento de esa pestaña desaparece y su foco con él; GPUI ve que el que tenía la ventana ya no existe y la deja sin ninguno (`crates/gpui/src/app.rs:2387-2417`). Sin foco, las teclas solo llegan a la raíz de la ventana, y los atajos del prototipo colgaban de un elemento de dentro. Pasa al sacar una pestaña de un grupo de varias, y no al arrastrar el título de un panel solo, que en el kit no es una pestaña. Repitiendo los cuatro traslados del prototipo con `DockSkin` y una ventana de los tests, el primero, que es de un título, conserva el foco, y los tres siguientes lo pierden *[medido el 2026-12-25; el test que queda hace uno de esos tres]*.

**El arreglo está en tres sitios:**

1. Nuestras pestañas no tienen foco propio. Al pulsar una, va al panel que se ve en su grupo.
2. Al soltar una pestaña, el foco va a ese panel, lo que hace también que se pueda escribir en él sin otro clic.
3. Si lo que tiene el foco desaparece por cualquier otra razón, vuelve al panel en el que estaba o, si ya no se ve, al de delante.

**A quién va:**

| Cuándo | A quién |
|---|---|
| Al poner una disposición | Al primer panel a la vista del tipo de esa superficie; si no hay, al primero a la vista. Uno tapado por otra pestaña no se saca |
| Al cerrar el que lo tiene | Al que queda a la vista en su grupo; sin grupo, al siguiente, y si era el último, al anterior |
| Al cerrar otro, o si lo tiene algo de fuera del dock, como un diálogo | Se queda donde está |
| Al soltar una pestaña, también en su sitio | Al panel de esa pestaña |
| Al soltarla fuera de la ventana | Al panel que se ve en el grupo del que salió, que lo tiene desde que se pulsó |

Cambiar de superficie o cerrar un panel de la que se ve corta el arrastre que esté a medias.

### 7. «Editor primero» y la ventana

En el prototipo, el terminal de abajo era un dock lateral del kit, con el alto en píxeles. Aquí es un hijo de una división, y al cambiar la ventana el kit reparte otra vez las divisiones en proporción (`crates/base/src/resizable/mod.rs:404-407`). De 1.080 a 400 px de alto, el terminal conserva su 32 % y su borde de abajo es el de la ventana.

**Hay una excepción, y se corrige.** El kit marca lo que no ha medido con 100 px justos, que es también lo menos que puede medir un panel. Si uno mide eso de verdad cuando la ventana crece, el kit le apunta lo que ocupa en ese fotograma (`crates/base/src/resizable/mod.rs:268-288`), y si es el último de su división, que es el que se estira (`crates/base/src/dock/dock_area.rs:1399-1422`), se queda con todo lo que ha crecido. No avisa. Se llega a 100 px justos llevando un borde hasta el tope, y también sin tocar nada, si la ventana pasa por una medida en la que a un panel le tocan: un 10 % con 1.000 px de ancho. En «Terminal primero», con el editor al mínimo en una ventana de 1.280, al pasar a 1.920 medía 740 px en lugar de 150 *[medido el 2026-12-25]*, y ese reparto se guardaba con el siguiente cambio.

Por eso, cuando el dock cambia de tamaño, `Shell` mira en los fotogramas siguientes si sigue repartido como dice la disposición, y si no, la vuelve a poner. No basta con evitar los 100 px al poner la disposición y al soltar un borde, porque el kit llega a ellos también al repartir. Si el reparto está bien, que es lo normal, no se toca nada. Lo comprueban `un_panel_al_minimo_crece_en_proporcion`, `pasar_por_el_minimo_no_cambia_el_reparto` y el test al azar, que cambia también el tamaño de la ventana.

**Límites**, los dos sin corregir:

- **Al arrastrar un borde de fuera pasa lo mismo dentro**, con tres divisiones una dentro de otra y un panel de dentro en 100 px justos: ese panel se lleva entero lo que se mueva el ratón en el primer fotograma. Moviéndolo de 5 en 5 px, tras 300 px medía 136 en lugar de 130 *[medido]*. Lo que se guarda es lo que se ve.
- **Si la ventana cambia de tamaño con una pestaña a medio arrastrar**, lo que se mira espera a que se suelte, y si al soltarla cambia de sitio, se guarda el reparto que haya *[deducido del código; no se ha probado]*.

### 8. El aspecto

Los colores, las medidas y las duraciones salen de `tg-ui`, y los espacios sueltos (4 y 8 px), de la escala de GPUI Kit, que es la del documento de identidad. **No se usa `DockSkin`**, el aspecto que trae el kit, sino uno propio sobre la misma base: su cabecera de un panel solo mide 30 px y no 32 (`crates/component/src/dock/tab_panel.rs:395`), lleva un menú que no está en español, no subraya la pestaña activa, y sus pestañas son las del fallo del foco.

- La barra mide 32 px. La pestaña activa va en el texto principal, con el subrayado granate, que se desliza en 180 ms; las demás, en el secundario. Todas llevan su cruz.
- Con más pestañas de las que caben, la barra se desplaza hasta la activa. Un título más ancho que la barra se corta, y la cruz se sigue viendo.
- En reposo no se pinta nada, y deslizar el subrayado no vuelve a pintar los paneles.

**Lo que se mueve**, siempre con los tokens de `motion`: el subrayado, y un aviso al llegar, que entra desde 8 px más abajo en 180 ms. Su sitio lo tiene desde el primer fotograma, así que los paneles cambian de tamaño una sola vez.

**Lo que no se anima, y `docs/identidad-visual.md` sí pide** (punto 5, y «Movimiento»). Queda para el segundo cambio, menos lo que se dice:

- **Abrir y cerrar un panel** (280 ms). Hoy, al cerrar uno, los que quedan se pintan una vez y ya con su tamaño final. Lo que nunca se podrá animar es el tamaño: un terminal recibiría un cambio por fotograma. Lo que se desliza es el contenido del panel que entra, y en este cambio todavía no hay forma de abrir uno. Animar la salida pide seguir pintando un panel que ya se ha soltado.
- **La salida de un aviso** (120 ms), por lo mismo: el aviso ya no está.
- **Pasar el ratón** por una pestaña o una cruz (120 ms). El cambio de estilo de GPUI (`hover`) es de golpe, y lo que trae el kit para animarlo está en `gpui-base`, que no se fija. Tampoco lo hacen los botones del kit *[leído en `crates/component/src/button/`]*. No se ha decidido cuándo.
- **La marca de dónde caerá una pestaña**, que salta de un sitio a otro. El documento no la nombra.

**Lo que del kit no se puede cambiar:** la zona desde la que se arrastra un borde mide 9 px y no los 6 de `SEPARATOR_GRIP` (`crates/base/src/resizable/resize_handle.rs:12-13`), y para pintar esa línea hace falta un tipo, `ResizeHandleContext`, que `gpui-component` no reexporta en su dock. La línea es la del kit, de 1 px y con nuestros colores. Cambiarla pediría fijar `gpui-base`, un quinto crate de GPUI.

**Lo que se pierde:** con las pestañas del kit, las flechas pasan de una a otra cuando el foco está en la barra. En las nuestras el foco no entra, así que elegir y cerrar pestañas con el teclado depende de los atajos del segundo cambio.

### 9. La lista de la nota 0002, punto 12

Los tests sin módulo son de `src/shell/tests.rs`.

| Lo que quedó para P23 | Respuesta | Qué test lo ve |
|---|---|---|
| Las dos conversiones y su ida y vuelta | Punto 2 | `ida_y_vuelta_por_el_dock`, `al_azar_no_se_pierde_ningun_panel_ni_el_foco`, y en `convert`, `ida_y_vuelta_al_azar` y otros tres |
| Un `panel_name` por tipo y el `PanelId` en el JSON | `terminal`, `editor` y `agents`; el número tal cual, hasta el `u64` más alto | `convert`: `ida_y_vuelta_de_las_raras`, `lo_que_no_es_una_disposicion_se_rechaza` |
| Pesos y píxeles | Punto 2 | `convert`: `solo_cambia_la_division_que_se_mueve`, `medio_pixel_no_es_mover_un_borde_y_uno_si`, `un_panel_aplastado_no_desaparece`, `sin_medida_no_salen_ceros` |
| El envoltorio de la raíz | Punto 2 | `convert`: `la_raiz_en_pestanas_va_dentro_de_una_division` |
| Cerrar el último | Punto 5 | `no_hay_disposicion_sin_paneles`, y en `layouts`, `cerrar_el_ultimo_deja_uno_nuevo` |
| Un volcado con docks | Es un error | `convert`: `lo_que_no_es_una_disposicion_se_rechaza` |
| A quién va el foco | Punto 6 | `un_panel_es_la_misma_entidad_al_ir_y_volver`, `el_foco_va_con_la_pestana_que_se_suelta` y otros |
| Cómo se ve una zona vacía | Propuesta: el fondo del panel y un texto en el tono terciario | `las_zonas_vacias_tambien_son_paneles`; el aspecto lo tiene que ver el usuario |
| Quién reparte los `PanelId` | `Shell` | `layouts`: `cerrar_el_ultimo_deja_uno_nuevo`, `los_numeros_nuevos_dan_la_vuelta` |
| Cómo se une un panel con su `TerminalId` | Lo hace la fábrica: recibe el `PanelId`, y la vista pide su terminal y se queda con su `TerminalId`. Ni el dock ni el archivo lo saben: al reabrir la app, el terminal es otro | Ninguno todavía; es del segundo cambio |
| El archivo | Lo decidió P18: uno por superficie (nota 0010). **La superficie que se veía no se guarda en ningún sitio** | — |
| Enseñar los errores de lectura | Un aviso debajo del dock, con el texto del núcleo, que ya dice el archivo, la línea y la columna | `si_no_se_puede_leer_se_dice_y_se_usa_la_de_fabrica` |
| Un árbol que no cabe | Punto 4 | `un_cambio_que_no_cabe_se_deshace` |

### 10. Lo que tiene que ver o contestar el usuario

Ninguna de estas cosas está en `docs/identidad-visual.md`. Son propuestas, con lo mínimo que había:

1. **La zona vacía**: el fondo del panel y, en el centro, «Aquí irá el editor» o «Aquí irán los agentes», en el tono terciario.
2. **Los avisos**: una tira de 24 px debajo de los paneles, con el icono de error, el texto y una cruz para quitarla, que entra deslizándose. Va fuera de los paneles para no tapar la última línea de un terminal.
3. **La cruz de las pestañas**, que se ve siempre, en el tono secundario.
4. **Dónde caerá una pestaña al soltarla**: una mancha granate translúcida, la que `tg-ui` puso en `drop_target`.
5. **Qué panel tiene el foco no se marca de ninguna forma**, aparte del cursor del terminal. Con varios terminales a la vista puede no bastar.
6. **Cerrar el último terminal abre otro**, en lugar de cerrar la ventana.

### 11. Lo que falta fuera de este crate

- **`tg-core`: recordar la superficie que se veía.** `Shell::new` la recibe, y hoy nadie la puede saber al arrancar. Lo necesita `tg-app` (P24).
- **`tg-core`: nada más.** Las órdenes y los eventos que hay bastan.

### 12. Lo que se probó

- **77 tests**, en unos 3 s; el más largo tarda 2,5. 33 son de funciones puras; 43, de la vista con paneles de mentira y el ratón y el teclado de los tests de GPUI; y uno, con un `CoreHandle` de verdad y archivos en una carpeta temporal.
- **El fallo del prototipo, reproducido**: `las_pestanas_del_kit_pierden_el_foco` monta el dock con `DockSkin`, saca una pestaña de su grupo y comprueba que la ventana se queda sin foco. Si una versión nueva del kit lo arregla, el test falla y lo dice.
- **Órdenes al azar**: ocho semillas de 25 pasos cada una, con arrastres, cierres, bordes, cambios de superficie y del tamaño de la ventana. Después de cada paso, el dock y lo que `Shell` cree que hay dicen lo mismo, lo mandado guardar es lo último, no falta ni sobra ningún panel y se puede escribir en uno que se ve. Una vez, aparte, y antes de añadir los cambios de tamaño de la ventana, se pasaron 60 semillas de 40 pasos, 200 disposiciones por el dock y 20.000 por las conversiones, sin fallos. Con esos cambios de tamaño se pasaron después otras 60 de 40, también sin fallos.
- **Un fallo que encontraron**: tras mover un panel dos veces, el volcado del kit decía 94,8 y 100 px donde se veían dos mitades de 960, y al pintar pasaba a otro reparto sin avisar. Lo guardado no era lo que se veía. Por eso `Shell` vuelve a darle las medidas al dock después de cada traslado, y `lo_guardado_tras_mover_es_lo_que_se_ve` lo comprueba con los píxeles. Queda un resto: en ese caso el reparto acaba en 48,7 y 51,3 %, y no en dos mitades.
- **72 cambios a propósito** en una copia, uno cada vez, y con cada uno falla al menos un test: quitar cada orden al núcleo, cada paso del foco y cada comprobación de la lista anterior, entre otros. En las rondas anteriores sobrevivieron veinte; once eran código que no hacía falta, y se quitó, y para los otros nueve se escribieron los tests que faltaban. Aparte, dando un foco propio a nuestras pestañas, como el que tienen las del kit, y quitando los otros dos arreglos del foco, fallan diez tests, y en los del arrastre las teclas no llegan a ningún panel: es el fallo del prototipo.
- **El aspecto**: los fondos y las líneas de las barras y de los avisos, el subrayado y la marca de dónde caerá una pestaña se miran en lo que pinta GPUI, los dos primeros y el subrayado en el modo claro y en el oscuro. El color del título de una pestaña y lo que dicen ella y su cruz a un lector de pantalla se miran en el elemento. El subrayado y los avisos, fotograma a fotograma contra su curva.
- **La revisión** encontró el fallo de los 100 px, que ningún test veía, y ocho cambios de aspecto y uno del foco que no hacían fallar nada. Tras corregirlo se hicieron otros 28 cambios a propósito, los suyos menos el del color del icono de error y los de lo nuevo, y con cada uno falla al menos un test.

### 13. Lo que no se ha probado

- **Con una ventana de verdad**: ni cómo se ve, ni el arrastre con un ratón, ni el foco al cambiar de aplicación a mitad de un arrastre.
- **Con terminales de verdad.** Que un terminal conserve su contenido al cambiar de superficie se deduce de que su vista es la misma entidad.
- **Con un lector de pantalla.** Las pestañas y las cruces dicen qué son, pero nadie lo ha comprobado. El texto de los avisos y el de las zonas vacías no les llega: GPUI solo cuenta lo que lleva identificador y papel, y esos dos textos no los llevan.
- **El color de los iconos y el del texto que no es de una pestaña**, como el icono de error de un aviso o el tono terciario de una zona vacía. Los tests de GPUI dejan mirar los rectángulos que se pintan, y no las letras ni los iconos: cambiarlos no haría fallar nada.

## Decisiones (2026-12-25), segundo cambio: terminales y atajos

Lo de esta sección lo decidió un agente por delegación del usuario; si el usuario no está de acuerdo, se cambia.

Que el paquete se parta en tres lo decidió el coordinador, por la misma delegación: la paleta de comandos y la animación de los paneles van en un tercer cambio, para que la app se pueda usar antes. Donde los puntos 5 y 8 dejan algo «para el segundo cambio» y no está aquí, es del tercero.

- **Código citado**: el de `crates/ui/tg-shell` que llega con esta sección, por archivo. GPUI, GPUI Kit y las líneas, como arriba.
- **Medido con**: lo mismo que la primera parte, más ConPTY 1.25.261109001. **Sigue sin haberse visto en una pantalla.**

### 14. El panel de terminal

- **Es una fábrica más**: `Panels::new().with(PanelKind::Terminal, TerminalPanel::factory(core))`. El registro no cambia. `Shell` reconoce los paneles que son terminales y les da lo suyo; los demás no se enteran.
- **Una suscripción por ventana.** La lleva `Shell`, con `tg_ui::listen`, y reparte por `TerminalId`. Lo de un terminal que no es de esta ventana, o que ya se ha cerrado, no cuenta.
- **La vista está desde que se pide el terminal**, en blanco, y con el foco, sin esperar a `Opened`. Si no, lo tecleado en ese rato no iría a ningún sitio: el núcleo sí lo guarda hasta que el programa está en marcha. Lo comprueba `lo_tecleado_al_abrir_no_se_pierde`, con un programa de verdad.
- **Si un fotograma no encaja** con lo que se ve, `Shell` se vuelve a suscribir y el núcleo manda todas las pantallas enteras: no hay otra forma de pedírselas (nota 0012). Lo que hubiera por leer se tira, y puede llevar la respuesta a una disposición guardada, así que esas cuentan como las que se pierden (punto 3). No debería pasar nunca.

### 15. El tamaño con el que nace, y el que está tapado

- **La rejilla se calcula con lo que mide el panel y la letra de los ajustes**, con la misma cuenta que hace la vista al pintarse, y el programa nace ya con ella: `abrir_y_escribir` se lo pregunta al empezar y al acabar, y es la que se ve. La cuenta está dos veces, en `src/grid.rs` y en la vista, porque `tg-terminal-view` no la da (punto 23). `nace_con_su_tamano_con_cualquier_letra` las compara en Windows con letras de verdad: una de ancho fijo, una que no lo es y una que no está instalada. Si un día no dieran lo mismo, manda la de la vista, y el programa se redimensionaría una vez al nacer.
- **El que está detrás de otra pestaña no abre hasta que se elige.** No sabe lo que mide. Con una medida supuesta habría que redimensionarlo al enseñarlo, y un programa que ya ha escrito tendría que recolocar lo suyo; y al arrancar la app se lanzarían a la vez programas que nadie está mirando. Lo que se pierde es que ese shell no está listo hasta que se va a él.
- **Uno en el que no cabe ni una letra** espera a que quepa.

### 16. El título

Es el que pone el programa; si no, la última parte de su carpeta; si no, el nombre del shell, y mientras no se sabe, «Terminal».

- **Cambia como mucho una vez cada 280 ms** (`motion::DURATION_SLOW`), y el que queda es siempre el último. Uno que va y vuelve en ese rato no se ve. Repinta la barra de pestañas y no el terminal.
- **La ruta del ejecutable no cuenta como título.** Cada vez que acaba un programa de consola, Windows vuelve a poner de título la ruta del shell, como `C:\Program Files\PowerShell\7\pwsh.exe`, y `cmd` le añade detrás la orden que ejecuta *[medido con `cmd` y con PowerShell 7]*. Sin esto, después de la primera orden todas las pestañas dirían esa ruta. Con `cmd` se enseña la orden. Con permisos de administrador, Windows pone delante de esa ruta «Administrador: », en su idioma, y tampoco cuenta (desde el 2026-12-25; antes salía tal cual): lo que se pierde es que la pestaña diga que la app tiene esos permisos. Si detrás de esa palabra no va una ruta, el título sale entero.
- **La carpeta es la de OSC 7 o la de OSC 9;9** (`src/folder.rs`). Una que no es de este sistema, como la de WSL, la de un equipo al que se ha entrado por SSH o la que escribe Git Bash (`/c/…`), sirve de título y no para abrir otro terminal en ella.
- **En Windows solo se abre en una carpeta con letra de unidad** (`C:\…`). Las de red (`\\equipo\cosas`, también escrita `file:////equipo/cosas` o `\\?\UNC\…`) y las de dispositivo (`\\.\…`) se quedan en título. La carpeta la dice cualquier cosa que se escriba en el terminal, como un archivo que se enseña con `type` o un equipo al que se ha entrado por SSH, y el núcleo mira si existe antes de abrir: con una de red, eso es conectarse al equipo que diga ese texto, y Windows puede mandarle las credenciales de la sesión *[deducido, no probado: pide red]*.

### 17. Cuando acaba el programa

| Cómo acaba | Qué pasa |
|---|---|
| Con código 0, dos segundos o más después de abrirse | El panel se cierra solo y el foco pasa a otro terminal, si lo hay (punto 28) |
| Con código 0, y es el único panel de la superficie que se ve o, desde P47, al lado solo tiene la barra de sesiones (punto 63) | Se queda parado |
| Con código 0, tapa una pestaña que nadie ha elegido todavía, y no se ha tecleado nada en él | Se queda parado |
| Con código 0 antes de dos segundos | Se queda parado |
| Con otro código, por una señal o sin que se sepa cómo | Se queda parado |
| Falla el terminal, no se puede abrir o no se puede ver | Se queda parado, con el motivo |

- **Parado** es que se sigue viendo lo último que había y, debajo, una tira que dice cómo ha acabado y «Intro lo vuelve a abrir», en la misma carpeta. Va debajo y no encima para no tapar la última línea. El texto va entero, aunque ocupe varias: es lo que hay que leer para arreglarlo.
- **Que un terminal acabe no abre otro si nadie ha tecleado en él.** Es lo que impide el bucle. El único que se ve no se cierra nunca solo: cerrar el último pone uno nuevo (punto 5), que con un shell mal puesto se moriría también. Lo comprueban `uno_que_nace_muerto_no_abre_mas` y, con un programa de verdad, `nacer_muerto`, que mira que no se ha pedido ninguno más.
- **Con pestañas guardadas pasaba lo mismo de otra forma**: al arrancar solo se abre la que se ve (punto 15), y si al cerrarse sale una sin abrir, se abre. Un shell que saliera con 0 pasados dos segundos las abría todas, una detrás de otra, y las borraba de la disposición guardada. Por eso ahí también se queda parado (`las_pestanas_guardadas_no_se_abren_en_cadena`), menos si el usuario ha tecleado algo en él, como `exit`: entonces se cierra y se abre la siguiente, que es una sola, porque en ella todavía no se ha tecleado (`el_que_cierra_el_usuario_abre_el_de_detras`). Un atajo no cuenta como teclear.
- **Los dos segundos** son para que un shell que sale con 0 nada más empezar se pueda leer. Si se cerrara solo se vería un parpadeo.
- **Intro, sin modificadores y sin que sea una tecla mantenida**, para que dejarla apretada no los abra en cadena.
- **Si no se abre y tenía carpeta, se prueba una vez sin ella**: puede que ya no exista. Si tampoco, se dice.

### 18. Abrir, cerrar y volver a la de fábrica

- **Abrir** en una pestaña, a la derecha o debajo, siempre desde el panel que tiene el foco y en su carpeta, si ha dicho cuál es. La pestaña nueva va detrás de la suya, y al dividir, cada uno se queda la mitad. Desde P47, si ese panel no es un terminal ni una sesión, la pestaña va con los que lo son (punto 63). Si no cabe en `LayoutSpec` no se hace, y se dice.
- **Cerrar un panel cierra su terminal, y cerrar la ventana, todos, con lo que tengan en marcha y sin preguntar.** Lo comprueba `cerrar_mata_el_programa`, mirando si el proceso sigue vivo. Preguntar pide saber si hay algo en marcha además del shell, y eso el núcleo no lo dice.
- **La disposición de fábrica** es la de la superficie que se ve. Todos los terminales que había en ella siguen, como pestañas del grupo de los terminales, y sigue delante el que tenía el foco. De los otros tipos se usan los paneles que ya hay en las otras superficies, si su número está libre en esta: un archivo de disposición borrado vuelve con los números de fábrica, que ya pueden ser de un terminal. Eso último lo encontró el test con programas de verdad. Desde P47 quita además la zona vacía del editor, que las de fábrica ya no llevan (punto 62).
- **Ir al panel de al lado** mira los pesos: el que comparte más borde por ese lado, y en el borde de la ventana no se da la vuelta.

### 19. Las acciones y sus atajos

Están en una sola lista, `ACTIONS` (`src/actions.rs`): el nombre de los ajustes, la acción de GPUI, lo que hace y un atajo por sistema. Añadir una es añadir una entrada, y un test mira que los nombres y los atajos valgan y no se repitan.

| Acción | Windows y Linux | macOS |
|---|---|---|
| `terminal.new`: otra pestaña | Ctrl+Mayús+T | Cmd+T |
| `panel.close`: cerrar el panel | Ctrl+Mayús+W | Cmd+W |
| `panel.split_right`: dividir a la derecha | Ctrl+Mayús+D | Cmd+D |
| `panel.split_down`: dividir abajo | Ctrl+Mayús+A | Cmd+Mayús+D |
| `tab.next`, `tab.previous`: pestaña siguiente y anterior | Ctrl+Mayús+AvPág y RePág | Cmd+Mayús+derecha e izquierda |
| `panel.focus_left`, `_right`, `_up`, `_down`: ir al panel de al lado | Alt+Mayús+flecha | Cmd+Opción+flecha |
| `layout.terminal_first`, `editor_first`, `agents_first` | Ctrl+Mayús+F1, F2 y F3 | Cmd+1, 2 y 3 |
| `layout.reset`: la de fábrica | Ctrl+Mayús+F5 | Cmd+Opción+0 |

**Ninguno le quita una tecla a un programa de los que se han mirado.** Con un programa que no pide ningún formato especial, Ctrl+Mayús y una letra llega igual que Ctrl y la letra, así que nadie la puede usar para otra cosa; los que sí la distinguen, de los mirados, están en esta tabla, que es la de lo descartado:

| Descartado | Quién lo usa | De dónde sale |
|---|---|---|
| Ctrl+Tab | vim (`<C-Tab>`) | Su ayuda, 9.2 |
| Ctrl+RePág y Ctrl+AvPág | PSReadLine y vim | `Get-PSReadLineKeyHandler` y su ayuda |
| Ctrl+Mayús+izquierda y derecha, Ctrl+Mayús+Intro | PSReadLine | Lo mismo |
| Alt y una cifra o una letra | PSReadLine, en sus dos modos; bash | Lo mismo; lo de bash, de memoria |
| Alt+arriba y abajo, Ctrl+arriba y abajo, Ctrl+Mayús+B, C, `-` y `_`, Mayús+flechas | Claude Code | Su lista de atajos |
| Alt+izquierda y derecha | bash y zsh | De memoria, sin comprobar |
| Ctrl+Mayús+V y Q | vim | Su ayuda |
| Ctrl+Alt y una cifra o una letra | Quien escribe con AltGr en Windows | Punto 20 |
| Ctrl+Alt+flechas, Ctrl+Mayús+E y U | GNOME e IBus, en Linux | De memoria, sin comprobar |
| Mayús+F10; Ctrl+Mayús+I | GPUI Kit, el segundo solo en depuración | Su código |

*[medido con PSReadLine 2.4.5 en los modos Windows y Emacs, sin perfil ni historial; leído en la ayuda de vim y en la lista de Claude Code]*. Con Codex, opencode, tmux y emacs no se ha comparado.

- **Copiar y pegar** (`terminal.copy` y `terminal.paste`) llegaron después, con Ctrl+Mayús+C y Ctrl+Mayús+V, y Cmd+C y Cmd+V en macOS (punto 29). Las hace la vista y no `Shell`: su `run` es `|_, _, cx| cx.propagate()`, con `repeats: true`.
- **Las que abren o cierran un panel se hacen una vez por pulsación** (`repeats: false`): `terminal.new`, `panel.close` y las dos de dividir. Con la tecla apretada, cerrar mataba un programa detrás de otro y, al llegar al último panel, abría uno nuevo en cada repetición. Las demás sí se repiten. A una acción GPUI no le dice si la tecla está mantenida, y al evento de la tecla sí, así que la acción se apunta, deja pasar el evento y se hace al acabar el reparto, si no era una repetición (`Shell::act`). No se mira cuándo se suelta la tecla: macOS no lo cuenta mientras se sujeta Cmd *[de memoria, sin comprobar]*, y pulsar W dos veces sin soltar Cmd cerraría solo uno.
- **Con las flechas no se entra en la barra de pestañas** (punto 8): para eso están `tab.next` y `tab.previous`.

### 20. De un atajo de los ajustes a una tecla

- **Los de serie se ponen primero y los del usuario detrás**, todos en el contexto `Shell`, el de la raíz de la ventana. De dos iguales gana el último. No se mezclan antes con `Keybindings::over_defaults`: Ctrl+Mayús+1 y Ctrl+! son combinaciones distintas para `tg-settings` y la misma tecla en un teclado español, y eso solo lo sabe GPUI. Lo comprueba, en Windows, un test con la distribución de teclado de la máquina.
- **`false` deja pasar la tecla al programa** (`un_atajo_quitado_le_llega_al_programa`).
- **Se cambian sin reiniciar.** Se rehace el mapa de teclas entero, porque GPUI no sabe quitar un atajo suelto, y se vuelven a poner los de los demás tal como estaban, también lo que quita la vista del terminal (nota 0012, punto 15). Y otra vez al cambiar la distribución del teclado, porque cada signo está en otra tecla.
- **Una acción que no existe se dice en un aviso**, y el atajo de serie de esa tecla sigue valiendo.
- **AltGr**: en Windows es Ctrl+Alt. GPUI marca la tecla que escribe un carácter, y si quien tiene el foco acepta texto, que es la vista del terminal con el programa en marcha, no mira los atajos. Así `@` y `#` se escriben aunque el usuario tenga un atajo con Ctrl+Alt y esa cifra. Con el programa acabado no hay dónde escribirlos, y el atajo sí salta. De serie no hay ninguno con Ctrl+Alt.
- **Límite, en Linux y en macOS**: una tecla con Mayús que escribe un signo llega como ese signo, sin Mayús. `ctrl+shift+1` no se dispara nunca ahí; hay que escribir `ctrl+!`. En Windows valen las dos.

### 21. Los ajustes y los avisos

- **`Shell` aplica los ajustes que llegan**: la apariencia (`tg_ui::set_appearance`), los atajos, y la letra y lo demás en los terminales, también en los que ya están en marcha. El shell nuevo es para el siguiente que se abra.
- **Pregunta qué shells hay una vez**, y solo si los ajustes no dicen ninguno: hace falta para el título, y mirarlo es recorrer el `PATH`.
- **Lo que está mal en el archivo va en un solo aviso**: el error, o cuántos hay y el primero. Se va al arreglarlo.
- **Un aviso idéntico al que ya está** no vuelve a entrar.
- **La superficie que se ve se apunta** con `Command::SaveSurface` cada vez que cambia. Un error con `Request::LoadSurface` no lo enseña `Shell`: esa orden la manda quien abre la ventana.

### 22. Límites

- **En X11 una tecla mantenida no se dice repetida** (nota 0012, punto 18). Ahí, mientras dure, Ctrl+Mayús+W apretada cierra un panel detrás de otro y con el último abre uno en cada repetición, Ctrl+Mayús+T los abre, e Intro con un shell que se muere al nacer también. En Windows, en macOS y en Wayland, no *[leído en el código de GPUI; probado con eventos de mentira]*.
- **Un terminal que está en una carpeta de red** no se la pasa al que se abre desde él, que empieza en la del usuario (punto 16). Con una unidad asignada (`Z:\`) sí.
- **PowerShell y Git Bash no dicen en qué carpeta están** sin una integración que se lo pida: uno nuevo se abre en la carpeta donde empezó el panel, y al principio es la del usuario.
- **Si no se abre por otra cosa y tenía carpeta** (falta el shell, por ejemplo), el segundo intento la pierde, y al arreglarlo e ir con Intro se abre en la del usuario.
- **Si se pierden eventos (`Event::Lost`) y entre ellos iba el error de abrir un terminal**, ese panel se queda en blanco. Cerrarlo funciona.
- **Los atajos son de toda la app**: con dos ventanas, las dos ponen los mismos. El hito 1 solo abre una.

### 23. Lo que falta fuera de este crate

- **`tg-terminal-view`: dar la cuenta de la rejilla** a partir de un área y los ajustes. Quitaría la copia de `src/grid.rs`.
- **`tg-terminal-view`: aceptar una función para mandar órdenes** fuera de sus propios tests, como `Shell`. Los de aquí no ven lo que manda la vista más que en lo que le llega a un programa.
- **`Event::TextRead`**, que es la respuesta a copiar, ya le llega a su vista (punto 29).
- **Un aviso desde fuera** se pone ya con `Shell::tell`. La nota 0010 pide a `tg-app` que enseñe el error de `LoadSurface`.

### 24. Los tests

- **De 77 a 168 en `check`**, y un doctest. 48 son del panel, las acciones y los atajos con un núcleo de mentira; cinco, de las teclas; y quince, de extremo a extremo. Eran 158 al entregarlo; los otros diez son de la revisión (punto 27).
- **De extremo a extremo** (`src/programs.rs`): sin ventana, con un `CoreHandle` de verdad, un pseudoterminal y `fake-agent` de shell. Abrir y escribir, dividir en la misma carpeta, cambiar de superficie y volver con lo mismo en la pantalla, acabar con 0, con 3 y nada más nacer, un shell que no está, cerrar y ver que el proceso se ha ido, un atajo quitado que le llega al programa, una tecla apretada que no le llega, la letra que cambia con el terminal en marcha y volver a la de fábrica sin que muera ninguno. En Windows, además, uno con `cmd` de verdad.
- **No tocan nada de quien los ejecuta**: el usuario es una carpeta temporal que se borra al acabar, sin más entorno que el necesario, y `cmd` arranca con `/d`, sin lo que haya en el registro para él.
- **El reloj y el puente no son los de verdad.** El planificador de los tests de GPUI no admite que lo despierte otro hilo, así que los eventos del núcleo se le dan a `Shell` a mano. Que `tg_ui::listen` se los lleve al ritmo de la pantalla lo prueba `tg-ui`; que `Shell::new` escucha, `tests/nucleo.rs`; y que se vuelve a suscribir si un fotograma no encaja, `si_un_fotograma_no_encaja_se_pide_otra_vez`.
- *[medido]*: al entregarlo, los catorce que había, 21 veces seguidas, 21 bien, en 0,9 s como mucho; y todos los del crate en seis procesos a la vez, los seis bien, en 4,5 s como mucho. Después de la revisión, los quince, diez veces seguidas, diez bien, en 1,6 s como mucho; y todos en seis procesos a la vez, los seis bien, en 4,8 s como mucho. No quedó ninguna carpeta ni ningún programa.
- **90 cambios a propósito**, en una copia y de uno en uno. 28 no hacían fallar nada a la primera: cinco eran código de más, y se quitó; uno miraba algo donde no servía, y se movió; y los otros 22 tienen ahora su test y se han repetido. Uno de los últimos era que la pestaña no se repintase con el título nuevo.
- **Fallos que encontraron los tests al escribirlos**: el de los números repetidos en la de fábrica (punto 18), y que cambiar de título repintaba el terminal entero.

### 25. Lo que no se ha probado

- **Nada se ha visto en una ventana**: ni cómo queda la tira, ni si el foco se nota, ni los atajos con un teclado de verdad.
- **En Linux y en macOS** no se ha ejecutado: lo dirá su CI. Los atajos de macOS solo se han comprobado como texto y contra la lista del punto 19.
- **Que GPUI avise al cambiar la distribución del teclado**: la plataforma de los tests no lo hace nunca. Lo que se hace al recibirlo sí está probado.
- **Con Claude Code, Codex, opencode, vim o tmux dentro.** Los choques de teclas se han mirado en sus listas y no tecleando.

Lo que hay que mirar en una ventana, en P24:

1. Que al arrancar se puede escribir sin hacer clic, y que lo tecleado antes de que salga el prompt no se pierde.
2. Cada atajo del punto 19, en PowerShell, en Vim y en Claude Code; que Ctrl+Mayús+W y Ctrl+Mayús+T, apretados un rato, cierran y abren uno solo; y que `@ # | [ ] { } \ €` se escriben.
3. Dividir varias veces y arrastrar bordes y pestañas, con un programa que escriba sin parar.
4. `exit`, `exit 3`, un shell que no existe en los ajustes, y volver a abrir con Intro.
5. Cambiar `settings.toml` con la app abierta: la letra, el tema, un atajo a `false` y uno con una acción que no existe.
6. Cerrar la ventana con programas en marcha y ver en el administrador de tareas que no queda ninguno.
7. Cambiar la distribución del teclado con la app abierta.

### 26. Iteraciones y preguntas

**2**: una al entregarlo y otra porque la revisión lo devolvió por cosas que se notan al usarlo, las pestañas que se abrían en cadena y la tecla apretada (punto 27). En el mensaje del commit va `Iteraciones-interfaz: 2`, si ninguna otra comprobación lo devuelve.

Para el usuario, sin prisa; mientras, vale lo decidido:

1. **Cerrar un panel o la ventana con algo en marcha no pregunta.** ¿Tiene que preguntar? ¿Siempre, o solo si hay algo más que el shell?
2. **Los atajos del punto 19**: ¿valen? Ctrl+Tab para cambiar de pestaña es lo habitual, y no está porque lo usa vim.
3. **Cómo se ve un terminal que ha acabado**: una tira debajo, con un icono, el texto e «Intro lo vuelve a abrir». ¿Vale así, y vale Intro?
4. **`exit` en el único terminal lo deja parado** en vez de abrir otro o cerrar la ventana. Y uno que acaba solo, sin que se haya tecleado nada en él, tampoco se cierra si detrás hay una pestaña sin abrir.
5. **Los dos segundos** por debajo de los que un programa que acaba bien no cierra su panel.
6. **Volver a la de fábrica conserva todos los terminales**, en pestañas. La alternativa es cerrar los que sobran.

### 27. Lo que corrigió la revisión

La hizo otro agente el mismo día, con cambios a propósito y tests suyos en una copia. Los puntos de arriba ya dicen cómo ha quedado; aquí va qué estaba mal. Los siete hallazgos eran ciertos.

- **Las pestañas guardadas se abrían en cadena** (punto 17). Con cinco, y un shell que sale con 0 a los tres segundos, se abrían cinco terminales sin tocar nada y se perdían cuatro pestañas de la disposición guardada. La nota decía que eso no podía pasar. Se podía haber dejado siempre parado el que tapa una pestaña sin abrir, sin mirar si se ha tecleado: es más simple, pero después de arrancar con varias pestañas `exit` no cerraría la primera.
- **La carpeta heredada podía ser de red** (punto 16): bastaba con enseñar en el terminal un texto que la dijese y abrir otro al lado.
- **Ctrl+Mayús+W apretada** cerraba todo y, con el último panel, pedía un terminal nuevo en cada repetición: 20 repeticiones, 20 programas (punto 19).
- **Los dos segundos no los vigilaba ningún test**: con uno o con 2.900 milisegundos pasaban todos. Ahora lo hace `dos_segundos_para_cerrarse_solo`, con las cifras escritas en el test.
- **El aviso de un terminal que acababa en otra superficie** se quitaba de la lista y seguía pintado hasta que otra cosa repintase la ventana.
- **Dos huecos en los tests**: uno que acaba mientras se ve otra superficie no lo miraba ninguno, y una comprobación al cerrar un panel comparaba siempre dos con dos.

*[medido]*: antes de corregir nada, los tests nuevos de los cuatro fallos del código fallaban; ahora pasan. 24 cambios a propósito sobre lo corregido, en una copia y de uno en uno: 22 hacían fallar algún test a la primera, y para los otros dos (que la tecla siga hasta el programa, y que se hagan a la vez dos acciones con la misma tecla) se afinaron los tests y se repitieron. Entre ellos van dos de los que la revisión vio que no hacían fallar nada: que Intro siga hasta otro después de volver a abrir, y el título al volver a suscribirse. El aviso de que cambia la distribución del teclado sigue sin probarse (punto 25).

## Decisiones (2026-12-25), después de verlo en una ventana: cerrar y copiar

Lo de esta sección lo decidió un agente por delegación del usuario; si el usuario no está de acuerdo, se cambia.

El 2026-12-25 se abrió por primera vez la app con terminales de verdad (nota 0014) y se manejó con teclas inyectadas. Dos cosas de este crate no estaban bien, las dos al cerrar un panel. Van aquí con lo que faltaba para copiar, antes de la paleta de comandos.

### 28. Quién se queda con el foco y con el sitio al cerrar un panel

Con la disposición de fábrica, se dividió el terminal a la derecha y se escribió `exit` en el nuevo:

- **El foco se iba a la zona vacía del editor**, que era el panel siguiente, y lo que se tecleaba después se perdía. Ahora va al panel más cercano **de su tipo**, de izquierda a derecha y de arriba abajo, y entre dos igual de cerca, al de antes, que es desde el que se abren los nuevos. Si no hay otro de su tipo, al más cercano. Si en su grupo quedan pestañas, a la que salga, como hasta ahora.
- **El terminal de antes no recuperaba su sitio**: se repartía en proporción entre todos, y pasaba de ocupar del 18 al 70 % del ancho a ocupar del 24 al 60 %. Ahora, si al lado hay uno de su tipo a la vista, el sitio entero es para él, primero el de antes, y los demás no se mueven. Si no lo hay, se sigue repartiendo en proporción. Era el caso del único terminal de la de fábrica, que desde P47 deja uno nuevo en su sitio (punto 63).

Con las dos cosas, dividir y cerrar lo que se ha abierto deja todo como estaba, en las tres disposiciones de fábrica (`cerrar_lo_que_se_acaba_de_dividir`, y en las cuentas `cerrar_lo_que_se_acaba_de_dividir_lo_deja_como_estaba` y `el_foco_busca_otro_del_mismo_tipo`).

**No se guarda de dónde salió cada panel ni cuál tuvo antes el foco.** Con tres terminales seguidos, al cerrar el de en medio el foco y el sitio son para el de la izquierda, aunque se viniera del de la derecha. Apuntar el orden en que se han usado lo afinaría, y es más estado que mantener; si molesta al usarlo, se añade.

### 29. Copiar y pegar

- **`Shell` le da a cada vista el texto que ha pedido** (`Event::TextRead`) y le dice si no se ha podido leer (`Request::ReadText`). Lo segundo se enseña además en un aviso, que se quita en cuanto se copia algo de ese terminal.
- **Son dos acciones más de la lista**: `terminal.copy` y `terminal.paste`, para los ajustes y para la paleta. Sus atajos de serie sí son teclas que usan vim y Claude Code (punto 19), y es a propósito: son las de copiar y pegar en cualquier terminal.
- **La vista pone además las suyas** en cada sistema (nota 0012, punto 26), como Ctrl+C, que copia solo si hay algo seleccionado. Esa no tiene nombre en los ajustes, pero se quita igual, con `"ctrl+c" = false`, y entonces interrumpe siempre: `false` tapa cualquier atajo de fuera del panel, también los de la vista.

Lo prueban `copiar_y_pegar`, `una_copia_que_falla` y `ctrl_c_copia_o_interrumpe`, con un programa y un núcleo de verdad, dentro de la raíz de GPUI Kit, como en la app. El portapapeles es el de los tests de GPUI, no el de la máquina.

### 30. Un aviso desde fuera

`Shell::tell` enseña un error de algo que no ha pedido esta vista. Hoy solo hay uno: si no se puede leer qué superficie se veía, lo sabe quien abre la ventana, porque lo pregunta antes de que exista `Shell`.

### 31. Lo que se tomó por un fallo y no lo es

En la misma prueba, un valor mal escrito en `settings.toml` no enseñó su aviso en 1,2 s. Es lo que tiene que pasar: `tg-settings` mira el archivo cada 500 ms, y algo que parece un guardado a medias, como una clave que falta o un valor que no vale, tiene que llevar un segundo quieto (`WatchIntervals::settle_cut`). El guion lo cambió otra vez antes.

## Decisiones (2026-12-26), tercer cambio: la paleta y el movimiento

Lo de esta sección lo decidió un agente por delegación del usuario; si el usuario no está de acuerdo, se cambia. Con este cambio está escrito el paquete P23 entero.

- **Código citado**: el de `crates/ui/tg-shell` que llega con esta sección, por archivo. GPUI y GPUI Kit, como arriba, y los que compila cargo: `gpui-pre` 0.3.15, `gpui-component` 0.12.0 y `gpui-base` 0.12.0.
- **Medido en** Windows 11 x64 con las ventanas de mentira de los tests. **Nadie lo ha visto en una pantalla**, y en Linux y en macOS no se ha ejecutado.

### 32. La paleta de acciones

- **Se abre con Ctrl+Mayús+P, y con Cmd+Mayús+P en macOS** (`palette.open`, la acción 17 de `ACTIONS`). No la usan PSReadLine 2.4.5, en sus dos modos *[medido con `Get-PSReadLineKeyHandler`]*, ni vim 9.2 *[leído en su índice de teclas]*, ni está en la lista de Claude Code del punto 19. Su propia fila no sale en la paleta.
- **Sale lo que se puede hacer ahora** desde el panel que tenía el foco, con su nombre en español y el atajo que vale de verdad: si el usuario lo ha cambiado, el suyo, y si lo ha quitado, ninguno. Cada acción de la lista dice si se puede (`Entry::can`).
- **Lo que no se puede no sale**, en vez de salir apagado. Cada fila que se ve hace algo, y con las flechas no se pasa por ninguna muerta. Lo que se pierde es que quien busque «pegar» con el programa acabado no la encuentra; por eso, cuando no queda ninguna, la paleta dice «Ninguna de las que se pueden hacer ahora se llama así».
- **Se busca por el principio de las palabras**, en cualquier orden y sin acentos ni mayúsculas (`src/search.rs`): «derecha div» encuentra «Dividir a la derecha». Por cualquier trozo saldrían más filas, y costaría entender por qué. `division` encuentra «División», pero ninguna acción se llama así hoy: las de dividir se encuentran con `div`.
- **El campo es el de GPUI Kit y la lista, nuestra.** El kit trae una paleta (`Command`, en `crates/component/src/command/`), y no se usa: pasar el ratón por una fila la elige, la elegida lleva el color de la que tiene el ratón encima y no el granate, Escape borra antes de cerrar y las teclas salen en inglés. El campo sí sirve tal cual: teclas muertas y métodos de entrada son cosa suya. Se le quita el menú del botón derecho, que no está en español.
- **Flechas** (de la última se va a la primera), **Intro, clic, y Escape**, que la cierra a la primera aunque haya algo escrito. Un clic fuera la cierra y no hace nada más.
- **Los atajos siguen valiendo con ella abierta**: la cierran y hacen lo suyo, también los que el campo usa para otra cosa, como Alt+Mayús+← o, en macOS, Cmd+Mayús+← (punto 42). Copiar y pegar, no: con el teclado en el campo, son del campo.
- **El aspecto** sale de `docs/identidad-visual.md`: fila de 28 px, radio de 8, borde y sombra de una superposición, y en la elegida el relleno granate con su barra de 2 px. **Lo que ese documento no dice, y es una propuesta**: 480 px de ancho, diez filas a la vez, 64 px por debajo del borde de arriba y sin velo encima de lo demás.

### 33. El foco y las teclas mientras está abierta

- **El panel que tenía el foco lo sigue teniendo a todos los efectos** (`Shell::focused`): desde él se divide o se cierra lo que se elija. Al cerrarla vuelve a lo que lo tenía, aunque fuese algo de dentro del panel. Si ese panel se cierra solo mientras tanto, lo hereda el de siempre (punto 28).
- **Ninguna tecla suya llega a un programa.** El Intro que elige, el Escape que cierra y la letra del atajo no son para nadie mientras no se suelten, tampoco si se suelta antes Ctrl. Donde GPUI dice que una tecla se repite, basta con eso; en X11 no lo dice, y cuenta hasta que se suelta, como en la nota 0012, punto 26.
- **Ocupa la ventana entera y se queda con el ratón**: ni la rueda ni un clic llegan al terminal, a una pestaña o a un borde.
- **Abierta y quieta no pinta nada**, cuando acaba el parpadeo del cursor de su campo. Con un terminal escribiendo debajo, tampoco: se guarda pintada (`Entity::cached`), y solo se rehace si cambia ella o si `Shell` avisa. GPUI no lo mira solo: una vista guardada no se entera de que ha cambiado otra que leyó, así que la paleta se apunta a `Shell`.

### 34. Copiar desde la paleta: lo que no puede saber

**Corregido el mismo día, en un cambio aparte** (punto 43): ahora «Copiar» sale solo si hay algo seleccionado, y el aviso ya no existe. Lo que sigue es como quedó en este cambio, que era de un solo crate. El encargo pedía que la paleta supiese si hay algo seleccionado, y `TerminalView` no lo decía en su API. Lo que hacía:

- «Copiar» sale siempre que haya un terminal, y copia lo que estuviera seleccionado; abrir la paleta no lo quita, ni cerrarla sin elegir nada.
- Si no hay nada seleccionado, la acción vuelve sin que la vista la atienda (`CopyIfSelected`), y sale un aviso: «No se ha copiado nada, porque no hay nada seleccionado». El portapapeles se queda como estaba. Con Ctrl+Mayús+C sigue sin decirse nada.

**El arreglo son dos líneas, una en cada crate**: `pub fn has_selection(&self) -> bool { self.selected().is_some() }` en `TerminalView`, y mirarlo en `Shell::can_copy` (`src/shell/palette.rs`). Entonces «Copiar» no saldría, y el aviso sobraría.

«Pegar» sale con el programa en marcha, haya o no algo en el portapapeles: mirarlo en cada fotograma es pedírselo al sistema. Si está vacío, no pasa nada.

### 35. Entrar y salir de un panel

- **El que se abre entra** subiendo desde 8 px más abajo y apareciendo, en 280 ms y con `easing.enter`. Lo que se mueve es lo de dentro: el panel mide desde el primer fotograma lo que va a medir. Entran los que abre una acción y el que queda al cerrar el último. No entra nada al arrancar, al cambiar de pestaña ni al cambiar de superficie.
- **El que se cierra se va** bajando 8 px y fundiéndose, en 180 ms y con `easing.exit`, encima de los demás, que están ya en su sitio. **No deja vivo el terminal**: su panel se suelta y `Command::Close` sale en el acto, como antes, y lo que se pinta es solo la vista, con su última pantalla. `entrar_y_salir_es_un_cambio_de_tamano` espera a que el proceso muera cuando el panel todavía se está yendo.
- **El cambio de tamaño va al empezar, no al acabar.** `docs/identidad-visual.md`, punto 5, pide lo segundo: deslizar el contenido y redimensionar el terminal una sola vez, al acabar. Se cumple lo que busca, que es un solo cambio por gesto, pero en el otro extremo: un terminal nuevo necesita su tamaño para abrir su programa, y esperar serían 280 ms con el prompt por llegar; y el de al lado, si no encogiese hasta el final, quedaría debajo del que entra. Es una de las preguntas del punto 41.
- **Un cambio de tamaño por gesto** *[medido con un programa de verdad]*: al que se divide le llegan dos tamaños en total, el entero y el de la mitad, y tres al cerrar el otro; el nuevo solo sabe el suyo.
- **Lo que se va no recibe el ratón**: un clic encima es para el de debajo. GPUI no tiene cómo pedirlo; se le dice, al colocarlo, que está recortado entero, y al pintarlo, que no (`Untouchable`, en `src/movement.rs`).
- **No se usa `with_animation` para la entrada.** Le pone un identificador al elemento, y al quitarlo cuando acaba, GPUI toma lo de dentro por otra cosa y pierde lo que sabía de ello.
- **Solo se ven irse los terminales.** Una zona vacía, y la tira de uno que ya había acabado, se van de golpe.

### 36. Avisos, pestañas y cruces

- **Un aviso que se quita se va** en 120 ms, encima de los paneles, que crecen una sola vez y en el acto. No hace falta reservarle el sitio. Uno que cambia de texto no se va: el nuevo está ya ahí.
- **La paleta** entra bajando 4 px en 180 ms y se va en 120.
- **Pasar el ratón** por una pestaña, por su cruz, por la de un aviso o por una fila de la paleta cambia el color en 120 ms, sin fijar `gpui-base`: `on_hover` dice cuándo entra y sale, y el color se calcula en cada fotograma (`Fade`). Se repinta la barra, y no los terminales. El punto 8 lo dejaba sin decidir por eso.
- **La elegida de la paleta** se enciende en 180 ms, y la de antes se apaga a la vez.
- **Con el movimiento reducido** nada se mueve ni se funde.
- **Sigue de golpe** la marca de dónde caerá una pestaña al arrastrarla (punto 8).

### 37. Para un lector de pantalla

Ya le llegan el texto de los avisos, el de las zonas vacías y el de un terminal que ha acabado, que en el punto 13 no: bastaba con ponerles identificador y papel (`notice::spoken`). El título de una pestaña ya lo decía la propia pestaña. La paleta dice que es un diálogo con una lista, y cada fila, su nombre, su atajo y si es la elegida. **Lo que no hace** es anunciar la elegida al moverse con las flechas: GPUI solo lo admite si la lista está dentro de lo que tiene el foco, y lo tiene el campo. Nadie lo ha probado con un lector.

### 38. Límites

- **«Copiar» salía sin nada seleccionado** (punto 34). Ya no (punto 43).
- **Cerrar un panel que todavía está entrando** lo ve irse desde el principio, sin transparencia: da un salto. Son 280 ms.
- **Con la ventana escondida mientras algo se va**, su vista se suelta cuando se vuelva a pintar. El programa, no: ya está cerrado.
- **La tecla de las demás acciones que abren o cierran** (Ctrl+Mayús+T, por ejemplo) se sigue escribiendo en el terminal nuevo si se suelta antes Ctrl que la letra. Pasaba antes de este cambio, y aquí solo se ha arreglado la de la paleta.
- **Si lo de debajo cambia por su cuenta con la paleta abierta**, las filas salen un fotograma sin su atajo: GPUI no lo sabe hasta que ha pintado el panel nuevo (punto 42).
- **La paleta tapa lo que ocupa `Shell`**. Si `tg-app` pone algo encima, como una barra de título, eso sigue recibiendo el ratón.

### 39. Los tests

- **De 178 a 238 en `check`**, y el doctest. 30 son de la paleta con un núcleo de mentira (`src/palette/tests.rs`); diecisiete, de la ventana, casi todos del movimiento; tres, de extremo a extremo; y diez, de las cuentas: el buscador, el reloj, los atajos, cómo se lee una tecla y el texto para un lector.
- **De extremo a extremo** (`src/programs.rs`), con un `CoreHandle` de verdad y `fake-agent`: abrir la paleta con el programa escribiendo debajo, buscar, elegir «Dividir a la derecha» con el Intro apretado, y ver que el terminal nuevo tiene el foco, que a los dos programas solo les llega lo que se teclea después y que la paleta no se ha vuelto a pintar por lo que escribía el otro; copiar y pegar desde ella, y que la rueda no mueve el historial mientras está abierta; y los tamaños que ve cada programa al abrir y cerrar.
- **El movimiento, fotograma a fotograma contra su curva**: la entrada y la salida de un panel, de la paleta y de un aviso, y el color de una pestaña y de la fila elegida, con lo que se desliza y con lo que se transparenta.
- **Lo que no se puede mirar en un test**: el color del texto y de los iconos (se cuentan los fotogramas que pide una cruz), la sombra, y el menú del botón derecho del campo, que ya no debería salir.
- *[medido]*: los 22 con programas, doce veces seguidas, doce bien, en 0,93 s como mucho; y todos los del crate en seis procesos a la vez, los seis bien, en 10,9 s como mucho, con otro agente compilando en la máquina. No quedó ninguna carpeta.
- **93 cambios a propósito**, en una copia y de uno en uno. 25 no hacían fallar nada a la primera. Cinco eran código de más, y se quitó; los otros 20 tienen ahora su test y se han repetido. Los que ya hacían fallar algo no se repitieron después de esos arreglos.
- **Fallos que encontraron los tests al escribirlos**: al cerrarse solo el terminal que tenía el foco, la paleta lo devolvía a su vista, que se estaba yendo; la paleta que se va perdía sus filas y encogía; con su atajo, la letra que se quedaba apretada se escribía en el terminal; y guardada pintada, no se enteraba de que había cambiado lo que se puede hacer.

### 40. Lo que hay que mirar en una ventana, en P24

Además de lo del punto 25:

1. Ctrl+Mayús+P en PowerShell, en Vim y en Claude Code; que se escribe con acentos, con AltGr y con un método de entrada japonés, y que la ventana de candidatos sale junto al campo.
2. Elegir con Intro, manteniéndolo apretado, y ver que en el terminal no cae nada.
3. Abrirla con un programa escribiendo sin parar, y moverse por ella.
4. Dividir, abrir pestañas y cerrar varias veces seguidas, también con un programa a pantalla completa: si la entrada y la salida se ven limpias o marean, y si el terminal que se va tapa algo que molesta.
5. Quitar un aviso, y pasar el ratón despacio y deprisa por las pestañas y sus cruces.
6. En los dos modos, si la fila elegida y la que tiene el ratón encima se distinguen.
7. Con «Efectos de animación» de Windows apagado: que todo está en su sitio desde el principio.
8. En reposo, con la paleta abierta, que los renders se paran a los 5 segundos.

### 41. Iteraciones y preguntas

**2**: una al entregarlo y otra porque la revisión lo devolvió por algo que se nota al usarlo, los dos atajos que no valían con la paleta abierta (punto 42). En el mensaje del commit va `Iteraciones-interfaz: 2`, si ninguna otra comprobación lo devuelve.

**`tg-app` no tiene que hacer nada nuevo**: la paleta y el movimiento van dentro de `Shell`, y no piden más que la raíz de GPUI Kit, que ya hacía falta para copiar (nota 0012, punto 26).

Para el usuario, sin prisa; mientras, vale lo decidido:

1. **Cómo se ve la paleta** (punto 32): el ancho, las diez filas, dónde sale y que no lleve velo.
2. **Ctrl+Mayús+P**: ¿vale? Es la de VS Code y la de Windows Terminal *[de memoria]*.
3. **Lo que no se puede hacer no sale.** ¿O mejor apagado, para saber que existe?
4. **El panel que se abre sube desde abajo**, también cuando sale a la derecha. ¿O que venga del lado en el que se abre?
5. **Escape la cierra a la primera**, aunque haya algo escrito.
6. **El terminal cambia de tamaño al empezar a entrar o a irse un panel**, y no al acabar, como dice el documento de identidad (punto 35). ¿Vale, y se corrige allí?

### 42. Lo que corrigió la revisión

La hizo otro agente el mismo día, con tests suyos y cambios a propósito en una copia. Los puntos de arriba ya dicen cómo ha quedado; aquí va qué estaba mal. Los cinco hallazgos eran ciertos.

- **Dos atajos no valían con la paleta abierta** (punto 32), y esta nota decía que sí. El campo de GPUI Kit está más adentro que la ventana, y a igual tecla gana él: con Alt+Mayús+← y → seleccionaba una letra en vez de ir al panel de al lado. En Linux pasa con las mismas teclas, y en macOS, con Cmd+Mayús+← y →, que son las de cambiar de pestaña *[leído en `gpui-base` 0.12.0, `src/input/base/state.rs`]*. Ahora los atajos que valen en la ventana se ponen otra vez para el campo de la paleta (`in_palette`, en `src/keys.rs`), cada uno con otro delante que tapa lo del campo. Uno que quita el usuario vuelve a ser del campo, y **uno que pone donde el campo tiene algo, como Ctrl+A, gana al campo**, igual que al terminal.
- **Las filas se quedaban sin atajo** si lo de debajo cambiaba con la paleta quieta: el panel se cerraba solo con el movimiento reducido, se volvía a abrir su terminal o se cambiaba de superficie desde fuera. GPUI dice los atajos por el último fotograma, y ahí el panel nuevo todavía no estaba. Ahora se pinta una vez más, y solo una.
- **Algo que se iba se podía quedar guardado**, sin verse, si su tiempo acababa entre las dos veces que se miraba el reloj en un mismo fotograma. Se mira una vez.
- **Lo que no vigilaba ningún test**: que lo que entra y lo que se va no se salga de su sitio, que la rueda y los bordes no reciban el ratón con la paleta abierta, y que lo de debajo no se pinte mientras ella entra o se va. Las tres cosas eran ciertas.
- **El cambio de tamaño al empezar** se apartaba del documento de identidad sin decirlo (punto 35).

*[medido]*: los tests de los tres fallos del código, los cuatro que los reproducen, fallaban antes de corregirlo y ahora pasan. Trece cambios a propósito sobre lo corregido, en una copia y de uno en uno: once hacían fallar algún test a la primera. Los otros dos eran los del recorte. El de lo que se va no se veía porque en el test el panel llegaba al borde de la ventana, que ya recorta; ahora tiene otro debajo, y falla. El de lo que entra sobraba, porque el dock ya recorta sus paneles, y se ha quitado. Los 22 tests con programas, doce veces seguidas, doce bien, en 1,2 s como mucho, con otra compilación en marcha. En Linux y en macOS no se ha ejecutado.

### 43. «Copiar» sale solo si hay algo seleccionado

`TerminalView` lo dice ahora (`has_selection`), y la paleta lo mira. Sobran, y se han quitado, el aviso de que no se había copiado nada y lo que hacía falta para saber cuándo darlo. También sale con el programa acabado, si se selecciona algo de lo que dejó. Lo prueban `copiar_sale_si_hay_algo_seleccionado` y, con un programa de verdad, `copiar_y_pegar_desde_la_paleta`.

### 44. Visto en una ventana

Con `docs/decisions/0014-datos/pasos/paleta.ps1`, el 2026-12-26, con la compilación final y teclado y ratón inyectados. Sin ningún fallo, y sin nada que corregir en lo que se ve:

- Buscar «derecha div» y elegir con el Intro apretado divide, y al terminal nuevo no le cae ningún Intro. Escribir «pestaña», con su eñe, vale.
- Escape y un clic fuera la cierran, y el foco vuelve a donde estaba. Elegir «Ir al panel de la izquierda» lleva allí.
- Con un programa que no para de escribir debajo, responde igual, y desde ella se cierra ese panel.
- Copiar sale solo con algo seleccionado; copiar y pegar llegan al terminal que tenía el foco.
- La fila elegida y la que tiene el ratón encima se distinguen en los dos modos.
- Abierta y quieta, cero renders en 5 segundos, cuando ha acabado el parpadeo del cursor de su campo.

**Lo que no se ha mirado** de la lista del punto 40: un método de entrada, Vim y Claude Code debajo, los «Efectos de animación» de Windows apagados, y si la entrada y la salida de un panel se ven limpias o marean, que en una captura no se aprecia. Los demás guiones de esa carpeta se han pasado otra vez con esta compilación, y también salen bien.

## Decisiones (2026-12-27), el Intro antes del modo crudo

Lo decidió un agente por delegación del usuario. **En Linux y en macOS, un Intro que llega antes de que el programa ponga el modo crudo le llega como un salto de línea** (`\n`, y no `\r`): lo cambia el terminal del sistema al recibirlo, y pasa igual en cualquier emulador. `lo_tecleado_al_abrir_no_se_pierde` teclea justo entonces y esperaba un `\r`, así que se agotó en macOS y pasó en Linux por suerte. Ahora su programa no pone el modo crudo, como un shell que está arrancando, y se comprueba que llega entero.

Otros seis tests de `programs.rs` esperaban una señal que el programa daba antes de poner el modo crudo, o ninguna, y tecleaban después: pasaban por lo mismo. Ahora la da después. En `tg-pty` había otro, `soltar_el_lector_solo_cierra_al_que_sigue_escribiendo`, que ya no usa el Intro.

## Decisiones (2026-12-27), paquete P45

Los paneles de las sesiones de agentes, el anillo que pide atención, las acciones y las preguntas al cerrar (`docs/plan-hito-2.md`, P45). Lo decidió un agente por delegación del usuario; si el usuario no está de acuerdo, se cambia. Lo que tiene que ver o contestar está en el punto 57.

- **Código citado**: el de `crates/ui/tg-shell` que llega con esta sección, por archivo. GPUI y GPUI Kit, los que compila cargo: `gpui-pre` 0.3.15, `gpui-component` 0.12.0 y `gpui-base` 0.12.0.
- **Medido en** Windows 11 x64 con las ventanas de mentira de los tests. **Nadie lo ha visto en una pantalla**, no se ha lanzado ningún agente de verdad, y en Linux y en macOS falta su CI.

### 45. Lo que se dicen esta ventana, la barra y la app

La barra de sesiones (P44) y esta ventana no se conocen: las une `tg-app` (P48).

| Qué | Cómo |
|---|---|
| Ir a una sesión | `Shell::go_to_session(sesión)` |
| Con cuál está el usuario | El evento `SessionFocused(Option<SessionId>)` |
| La acción «Nueva sesión» | `Shell::set_new_session(función)`, después de crear `Shell`. Sin ella, la paleta no la ofrece |
| Reanudar, parar y archivar | Cada uno manda su orden y hace su pregunta, con las mismas palabras (punto 52) |
| `Restore`, `SetSize` y `Show` | Solo esta ventana. `Load` y `FindAgents`, la barra |

- **`SessionFocused` no pasa a ninguna cuando el foco va a la zona de los agentes**, a la paleta o a una pregunta: sigue siendo la última mientras se vea. Si no, la fila seleccionada se apagaría al pulsar la barra. En un terminal o en el editor, sí.
- **Quitar o archivar una sesión cierra su panel**, se pida donde se pida: lo dice la foto del núcleo. La barra no tiene que avisar.
- **Quien hace los paneles recibe el `PanelSpec` entero** y se busca por clase de panel: el de una sesión lo hace quien hace los terminales. La llamada de `tg-app` no cambia y ya vale para los dos.
- **Desde este cambio la app empieza siempre a llevar las sesiones**: al saber lo que mide manda `SetSize` y `Restore`.

### 46. El panel de una sesión

Es un `TerminalPanel` que no abre ni cierra nada (`src/terminal/session.rs`). Todo lo que sabe sale de la foto por una sola función, `known`: el nombre, el agente, la carpeta, el terminal, si hay a quién escribir y lo que hay que decir.

| Caso | Lo que dice | Botones |
|---|---|---|
| Sin foto, o recién pedida | Nada | |
| Leyéndose las guardadas | «Leyendo las sesiones guardadas» o, si no se puede, por qué | |
| No está en la foto | «Esta sesión ya no existe» | Cerrar el panel |
| Las tiene otra ventana de Termigod | «La tiene otra ventana de Termigod, y aquí no se puede usar» | |
| Haciéndose su carpeta | «Preparando su carpeta» | Parar |
| Lanzándose | «Lanzando Claude Code», con el nombre de su agente | Parar |
| Acabada o parada | «terminada», «terminada (código 3)» | Reanudar · Archivar · Empezar otra |
| No se ha podido lanzar | El motivo, con el icono de error | Los mismos |
| La app murió haciendo su carpeta | «Termigod murió mientras hacía su carpeta. Se quita desde la barra de sesiones» | Cerrar el panel |
| En marcha | Nada: solo su terminal | |

- **Va en una tira debajo de la pantalla**, como la de un shell que ha acabado, o en medio del panel si no hay pantalla. Los botones son los que deja la foto (`SessionInfo::can`).
- **Con el agente acabado, teclear no hace nada**, tampoco Intro: relanzar un agente se pide a propósito. Tab y Mayús+Tab tampoco se van a otra parte de la ventana. Los botones no están en el orden del tabulador, porque con un agente muerto a mitad de una frase Mayús+Tab e Intro archivarían la sesión; con el teclado se llega por la paleta, y la tira acaba diciendo con qué teclas.
- **«Empezar otra» va la última y avisa**: «Empieza de cero. La conversación de ahora ya no se podrá reanudar desde aquí». En la paleta, donde ese aviso no sale, se llama «Dejar esta conversación y empezar otra».
- **Un segundo clic seguido no cuenta** en los botones: el de un doble clic en «Reanudar» caería en «Parar», que sale en su sitio.
- **Al volver a lanzarla, la vista es otra desde que lo dice la foto**, con el foco si lo tenía la de antes: lo que se teclea ya es para el agente nuevo.
- **La última pantalla solo se enseña si es la última.** De una sesión tapada el núcleo no cuenta nada, así que si se para mientras tanto lo que hay es de cuando se tapó: se quita y queda el texto en medio.
- **La pestaña pone el nombre de la sesión**, y nunca el título que ponga el agente, con el icono `square-terminal`. El nombre de su agente sale al pasar el ratón y como descripción para un lector de pantalla: en marcha, el panel no lo dice en ningún otro sitio. Al nombre se le quitan las marcas que cambian el sentido de la escritura y los saltos de línea de Unicode, que darían la vuelta a lo que lleva detrás.
- **La carpeta que diga el agente no se usa**: un terminal que se abre desde el panel empieza en la carpeta de la sesión.
- **Hay un panel por sesión en las tres disposiciones.** Un archivo tocado a mano con dos se queda con uno al leerlo: el mismo terminal no se puede ver en dos vistas (nota 0012, punto 29).
- **Para lo demás cuenta como un terminal** (`class`, en `src/panel.rs`): hereda el foco y el sitio al cerrar otro, y se lleva el foco al arrancar con «Terminal primero». Volver a la disposición de fábrica conserva las sesiones junto a los terminales.

### 47. Lo que se le dice al núcleo

Todo lo que puede cambiarlo acaba en una función, `Shell::follow` (`src/shell/sessions.rs`), que manda solo lo que cambia: poner una disposición, un cambio del dock, el foco, el tamaño, los ajustes y que la ventana pase delante, detrás o se esconda.

| Orden | Cuándo |
|---|---|
| `Show` | Con todas las que se ven, y si la ventana está delante. Con la ventana minimizada o escondida, ninguna. Tapada entera por otras, tampoco si el sistema lo dice, y Windows no lo dice (punto 55) |
| `SetSize` | Con lo que mediría un panel nuevo donde se abriría. No depende del foco |
| `Restore` | Una vez, detrás del primer `SetSize`; si no cabe ni una letra, sin él |

- **El de una sesión no manda nunca `Open` ni `Close`.**
- **Un error de una que ya no existe se calla**, que es lo normal cuando se cruzan dos órdenes. El de reanudar, solo si su panel se ve y ya lo dice. Copiar de una parada sí avisa, porque su pantalla se sigue viendo y su terminal está cerrado.

### 48. Ir a una sesión, y la que no llega a existir

`go_to_session` le da el foco a su panel. Si está tapado, lo destapa; si está en otra disposición, pone el mismo en esta; y si no está en ninguna, lo abre: en una pestaña junto al que tiene el foco si es de una sesión o un terminal, si no junto a la primera sesión a la vista, después junto al primer terminal, y si no hay ninguno, a la derecha.

**Vale para una que se acaba de pedir**, que puede fallar antes de salir en ninguna foto. Mientras, su panel no dice nada. Con el error de crearla se cierra y sale un aviso; si se cae quien lleva las sesiones, también; y si se pierden respuestas (`Event::Lost`), dice que no existe hasta que una foto lo desmienta. Lo de estar pedida lo lleva cada panel, así que dos seguidas no se estorban.

### 49. La zona de los agentes no baja de 200 px

Al repartir una división de lado a lado, si a la zona de los agentes le tocan menos de `SIDEBAR_MIN_WIDTH`, mide eso y los demás se reparten el resto en su proporción (`extents`, en `src/convert.rs`). Si a alguno no le quedaran 100 px, que es lo menos que deja el dock, solo cuentan los pesos. Desde P47 tiene también un máximo, de 480 px, menos con los agentes delante (punto 62).

- **No cambia lo guardado**: en una ventana de 800 px mide 200, y al ensancharla vuelve a su 18 %. Mover otro borde mientras tanto tampoco: su parte se conserva y se reparten los demás.
- **Al arrastrar su borde por debajo del mínimo se ve estrecha hasta que se suelta**: GPUI Kit no admite un mínimo por panel. Al soltar vuelve a 200.

### 50. El anillo

Rodea el panel con 2 px en `accent.line`, late dos veces en 1,2 s y se queda fijo. Con el movimiento reducido, fijo desde el principio.

- **Va encima del panel y no dentro** (`src/skin.rs`): cae en el margen del terminal, no le quita una celda, no recibe el ratón y no lo repinta. Son 75 fotogramas del grupo de pestañas y ninguno del terminal *[medido]*.
- **Se enciende** cuando una sesión se pone a esperar respuesta, o vuelve a hacerlo, si no es la que se tiene delante. **Se apaga** al ir a ella, con la ventana delante, o cuando ya no hay agente.
- **Que la sesión siga sola no lo apaga**, como pide el documento de identidad. Entonces la pestaña no dice «necesita respuesta», que ya no es verdad, sino «sin ver desde que pidió respuesta», y «Ir a la siguiente que espera» pasa también por ella.
- **La pestaña lleva además un punto** de 6 px mientras haya anillo: si la tapa otra, es lo único que se ve.

### 51. Las acciones

| Acción | En la paleta | Windows y Linux | macOS |
|---|---|---|---|
| `session.new` | Nueva sesión | Ctrl+Mayús+N | Cmd+N |
| `session.next_waiting` | Ir a la siguiente que espera | Ctrl+Mayús+R | Cmd+Mayús+R |
| `session.resume` | Reanudar la sesión | | |
| `session.stop` | Parar la sesión | | |
| `session.archive` | Archivar la sesión | | |
| `session.start_over` | Dejar esta conversación y empezar otra | | |

- **Las cuatro últimas no llevan atajo de serie**, y se les puede poner. Valen desde el panel de la sesión: en la barra puede haber señalada otra.
- **`session.start_over` no estaba en el plan**: sin ella, ese botón no se podría usar con el teclado.
- **PSReadLine no usa ninguna de las dos combinaciones** *[medido con `Get-PSReadLineKeyHandler` al diseñarlo]*. Con los agentes dentro no se ha mirado.

### 52. Las preguntas

Se pregunta solo si algo de la sesión está trabajando (`SessionInfo::is_working`), que no es lo mismo que su estado. **Desde P48 eso vale solo para cerrar un panel**: antes de parar, de archivar y de cerrar la ventana se pregunta también si espera respuesta o si no se sabe, y las palabras de las dos del medio son las de la barra (punto 59).

| Cuándo | Lo que dice | Botones; en negrita, el que se pulsa con Intro |
|---|---|---|
| Cerrar su panel | «Si cierras el panel, la sesión sigue en marcha. La encuentras en la barra de sesiones.» | Cancelar · Pararla y cerrar · **Cerrar el panel** |
| Pararla | «Si la paras, se corta lo que esté haciendo. Se puede reanudar después.» | **Cancelar** · Parar |
| Archivarla | «Si la archivas, se para y se corta lo que esté haciendo. Su carpeta se queda.» | **Cancelar** · Archivar |
| Cerrar la ventana | «Hay 3 sesiones trabajando», y que se corta lo que estén haciendo | **Cancelar** · Cerrar Termigod |

- **Cerrar un panel no para la sesión**, y si no trabaja se cierra sin preguntar.
- **La pregunta sigue a la foto**: de ella se guarda solo de qué va. Si cambia cuántas trabajan, lo dice; si ya no hay de qué preguntar, se quita sin hacer nada.
- **Una sesión a la que se le está haciendo la carpeta** cuenta al cerrar la ventana, y con otras palabras: «Si cierras Termigod, no se crea». De esa no queda nada que reanudar.
- **Un doble clic no contesta**: ni el segundo clic que cae en un botón, ni el que cae fuera, que es cancelar. Tampoco el Intro con el que se eligió en la paleta, si sigue apretado, y el Escape que cancela no le llega al agente.
- **Los botones son los de GPUI Kit; el cuadro, nuestro** (`src/question.rs`). El diálogo del kit va fuera de `Shell` y al cerrarse deja la ventana un rato sin foco *[leído en `src/root.rs`]*. Comparte con la paleta el foco, las teclas apretadas y la salida (`src/shell/overlay.rs`).

### 53. Que la ventana se pueda cerrar siempre

- **Pedirlo otra vez cierra**, si ha pasado segundo y medio desde la última vez que se pidió. Es la salida por si la pregunta no se pudiera contestar.
- **Se cuenta desde la última petición, y son 1,5 s**, para que Alt+F4 apretado no cierre nunca: el sistema repite una tecla entre 250 ms y un segundo después de pulsarla, según tenga puesto el teclado el usuario, y desde ahí sin parar. Con medio segundo, la primera repetición podía bastar.
- **Al apagar Windows no se pregunta**: GPUI contesta que sí al sistema y acaba sin pasar por el permiso de cierre *[leído, `gpui-pre-windows`, `src/platform.rs:1237-1238`]*. En macOS la pregunta tampoco frena el apagado: el permiso de cierre solo se consulta al cerrar una ventana, y GPUI no atiende la llamada en la que el sistema deja decir que no (`applicationShouldTerminate:`) *[leído, `gpui-pre-macos`, `src/window.rs:3518` y `src/platform.rs:84-96`; sin ejecutarlo]*. En Linux, un escritorio que cierre las ventanas al salir vería la pregunta *[deducido]*.
- **Con la ventana minimizada o detrás, pasa delante** para que se vea.
- **Con el núcleo parado no se pregunta**: ya no queda ningún agente.

### 54. Lo que se apartó del diseño previo y de su crítica

El diseño se escribió antes que el código, y otro agente lo criticó. Casi todo lo de la crítica está arriba. Lo que no se siguió tal cual:

- **El plazo para cerrar a la segunda** iba a ser de 500 ms desde la última petición; el punto 53 dice por qué son 1.500.
- **Las que siguen con su anillo entran en «Ir a la siguiente» solo si tienen un panel.** Sin él no hay ningún anillo que ver, y llevaría a una que ya no pide nada.
- **Un número de panel repetido en un archivo tocado a mano** no se arregla al ir a una sesión: sale el aviso de que no cabe.
- **El anillo no va en un mapa que comparten la ventana y las pestañas**, sino con el título, en lo que ya repinta solo la barra.

### 55. Límites

- **Un agente que no cuenta en qué está no cuenta como trabajando**: cerrar o parar le corta lo que haga sin preguntar. Desde P48 sí se pregunta (punto 59).
- **De una sesión que se para tapada se pierde su última pantalla.** Y de una parada a la vista queda lo que se veía, sin historial y sin poder copiarlo.
- **Entre pulsar «Parar» y que salga el agente pasan hasta unos tres segundos** sin otra señal que su propia pantalla. Decirlo en la tira encogería el terminal justo cuando se despide.
- **Que no se pudiera seguir la conversación** (`Opening::NotResumed`), que esta vez no se ha reanudado ninguna y lo que pase con el archivo de las sesiones lo dice la barra.
- **En X11, Ctrl+Mayús+W apretado** abre y cierra la pregunta sin parar mientras dure (punto 22).
- **Al destapar una sesión** se ve un instante lo de antes, hasta que llega su pantalla.
- **En Windows, una ventana tapada entera por otras cuenta como visible**: el sistema no avisa de eso, y sus sesiones siguen mandando pantallas. En Linux depende del escritorio, y en macOS sí se sabe *[leído, `gpui-pre`, `src/platform.rs:95-105`]*.
- **En macOS, «Salir» desde el Dock corta a los agentes sin preguntar**, por lo que dice el punto 53 *[deducido]*. GPUI no da dónde ponerlo.
- **Pedir otra vez que se cierre la ventana la cierra aunque se esté leyendo la pregunta**, pasado segundo y medio (punto 53). La pregunta no lo dice.

### 56. Para los demás paquetes

- **P44**: `set_current` con cada `SessionFocused`. Las preguntas, con las palabras del punto 52. Si 200 px no bastan para una fila, se dice.
- **P46**: se manda `Create`, **se cierra el cuadro y después se llama a `go_to_session`** con ese número. Al revés, el foco vuelve a quien lo tenía antes de abrir el cuadro. El diálogo de GPUI Kit, si es él, lo devuelve en el acto con `close_dialog`; cerrado con sus botones o con Escape deja la ventana sin foco mientras se va, y después lo devuelve solo si no lo ha cogido nadie *[leído, `src/root.rs`, `close_dialog` y `defer_close_dialog`]*. Si no se puede crear, esta ventana ya lo avisa.
- **P47**: que no exista `Shell` hasta que se haya elegido, o las sesiones se reanudarían debajo del selector.
- **P48**: la barra es un `Panel` de tipo `Agents`, y como su crate no conoce este, el envoltorio va en `tg-app`. Al pulsar un aviso, `activate_window` y `go_to_session`, si la sesión sigue en la foto; `Show` lo manda ya esta ventana.
- **P50**: lo del punto 58.

### 57. Lo que tiene que ver o contestar el usuario

Ninguna de estas cosas está en `docs/identidad-visual.md`. Mientras, vale lo decidido:

| Lo que hay | La alternativa |
|---|---|
| El anillo rodea el contenido del panel | Rodear también sus pestañas |
| Cada pulso se apaga del todo | Solo hasta la mitad |
| El anillo sigue aunque la sesión deje de esperar sola | Apagarlo entonces, como la barra |
| Un punto de 6 px en la pestaña de la que pide atención | Nada en la pestaña |
| Lo que se dice de una sesión, en una tira debajo, o en medio si no hay pantalla | Siempre en la tira |
| Quitar o archivar una sesión cierra su panel | Dejarlo, diciendo que ya no existe |
| Al cerrar la ventana, Intro es «Cancelar» | Que sea «Cerrar Termigod» |
| Con esa pregunta puesta, pulsar otra vez la cruz pasado segundo y medio cierra, y corta a todas las que trabajan | Decirlo en la pregunta, o que la cruz no conteste nunca y solo valgan sus botones |
| La pregunta va sin velo detrás, como la paleta | Oscurecer lo demás |
| Ctrl+Mayús+N y Ctrl+Mayús+R | Otras |
| Una sesión nueva se abre en una pestaña | Dividiendo |

**Iteraciones**: 1 en cada uno de los dos cambios, si ninguna comprobación los devuelve.

### 58. Lo que se probó y lo que no

- **De 241 tests a 312 en `check`.** Cinco son de extremo a extremo (`src/programs/sessions.rs`), con el núcleo y un pseudoterminal de verdad y `fake-agent` haciendo de agente, en carpetas sueltas y sin git: dos sesiones a la vez, cada una con lo suyo; una que acaba con 3, no se relanza al teclear y sí al pulsar «Reanudar»; una tapada que vuelve con lo de ahora; cerrar el panel, que no mata al agente; y una que pide permiso, enciende su anillo y se para desde la pregunta. Los demás, con un núcleo de mentira.
- **Al azar**: dos semillas de 30 pasos cada una con cierres, idas a una sesión, divisiones, cambios de disposición y fotos con más o menos sesiones. Tras cada paso, lo último que se le ha dicho al núcleo es lo que se ve, y cada sesión está en un solo panel.
- **82 cambios a propósito**, en una copia y de uno en uno: 76 hacían fallar algún test a la primera. De los otros seis, uno quitaba código que sobraba, y se ha quitado; los otros cinco tienen ahora su test y se han repetido. No se ha cambiado a propósito cada línea: lo que no está en la lista puede no vigilarlo nadie.
- **La revisión encontró otros siete que no notaba nadie**, y ya los nota un test: lo que oye un lector de pantalla en una pregunta (qué es, su título y su texto) y en la pestaña de una sesión (que espera y qué agente es), el aviso de «Empezar otra», y que la paleta abierta se entere de que otra sesión se ha puesto a esperar.
- *[medido]*: los cinco con programas, doce veces seguidas, doce bien, en unos 3,3 s cada vez, porque esperan los tres segundos que tiene un agente para salir; y todos los del crate en seis procesos a la vez, los seis bien, en 13,1 s como mucho.
- **Clippy pasa para Linux y macOS** (`x86_64-unknown-linux-gnu` y `aarch64-apple-darwin`) con la receta de la nota 0003 (paquete P15) y lo que añade la 0011, sin bajar nada, en `tg-shell` y en `tg-app`, y repetido con el código final. No se ha ejecutado nada en ninguno de los dos.
- **De paso**: el texto de una zona vacía ya le llega a un lector de pantalla, que lo saca del valor de la etiqueta y no de su nombre (nota 0011, «el estado de una sesión», punto 4).
- **Lo que no se puede mirar en un test**: el color de los iconos, el peso de la letra, la sombra, y que Windows deje pasar la ventana delante.

Lo que hay que mirar en una ventana, en P50:

1. La tira y el texto en medio, en los dos modos, y con un panel estrecho.
2. El anillo y su punto en los dos modos: si los dos pulsos se notan sin molestar, y si 2 px bastan.
3. Que al arrancar con sesiones guardadas se puede escribir en la de delante sin hacer clic.
4. Cerrar con Alt+F4, un toque y apretado; con la cruz; y desde la barra de tareas con la ventana minimizada.
5. Apagar y reiniciar con una sesión trabajando. En macOS, también «Salir» desde el Dock.
6. Ctrl+Mayús+N y Ctrl+Mayús+R con cada agente dentro.
7. La zona de los agentes en una ventana de 640 px, arrastrando su borde.
8. Un lector de pantalla en una pestaña de sesión y en una pregunta.

## Decisiones (2026-12-27), paquete P48

Lo que cambia en este crate al montar la barra de sesiones en la ventana (nota 0014, puntos 36 a 44). Lo decidió un agente por delegación del usuario; si el usuario no está de acuerdo, se cambia.

### 59. Una sola pregunta antes de cortar algo

La barra y los paneles preguntaban cosas distintas en momentos distintos. **Vale la de la barra** (`tg_ui::stop_question`), en los dos sitios y al cerrar la ventana:

| La sesión | Parar, archivar y cerrar la ventana | Cerrar su panel |
|---|---|---|
| Algo suyo está trabajando | Pregunta | Pregunta |
| Se está creando | Pregunta | No |
| Espera respuesta | Pregunta. Antes, solo la barra | No |
| No cuenta en qué está | Pregunta. Antes, solo la barra | No |
| Lo demás | No | No |

- **Por qué esta y no la otra.** `SessionInfo::is_working` es falso también cuando no se sabe. Una pregunta de más cuesta una tecla; una de menos puede costar una hora de trabajo del agente. Y uno que espera respuesta está a mitad de un encargo.
- **Al cerrar la ventana, igual**, porque se corta lo mismo, y a todas a la vez: no puede pedir menos que parar una.
- **Cerrar un panel no corta nada**, la sesión sigue: ahí se queda como estaba.
- **El precio**: con un agente que no cuenta nunca en qué está, cerrar la ventana pregunta siempre. Pedirlo otra vez pasado segundo y medio cierra, como antes (punto 53).
- **Las palabras**: el título es la pregunta de la barra, «Arreglar el menú» está trabajando. ¿La paro?, y debajo sigue lo que pasa si se dice que sí. El botón de archivar pone «Parar y archivar», como allí. De una que se está creando dice «Si la paras, no se crea».
- **Al cerrar la ventana se dice lo que se sabe**: «Hay 2 sesiones trabajando», «Hay una sesión que espera tu respuesta», «Hay 3 sesiones que no dicen si están trabajando» y, si no es lo mismo de todas, «Hay 3 sesiones que pueden estar a medias».
- **Una diferencia se queda.** Si la sesión acaba con la pregunta puesta, la de un panel se quita sola sin hacer nada y la de la barra sigue, con «¿Paro «Arreglar el menú»?». La de un panel tapa la ventana y tiene el teclado; la de la barra no estorba. En los dos casos no se corta nada sin que se conteste.

### 60. Lo que estaba dos veces

- **`Passage` y `Fade`** son ya los de `tg-ui`. En `src/movement.rs` queda solo `Untouchable`.
- **El nombre de una sesión** se limpia con `tg_ui::names`, como en la barra y en los avisos: este crate tenía su propia función, que quitaba menos cosas. Cambia que un nombre en blanco sale en la pestaña como «sin nombre» y no como «Sesión», que un salto de línea deja un espacio, y que uno larguísimo se corta.
- **La pregunta admite tres líneas de título** y no dos: con un nombre de 60 letras, la más larga no cabía, y lo que se corta es el final, que es lo que se pregunta *[deducido de las medidas; no se ha visto pintada]*.

**Iteraciones**: 1.

## Decisiones (2026-12-27), paquete P47

El selector de pantalla principal y las disposiciones de fábrica (`docs/plan-hito-2.md`, P47). Lo decidió un agente por delegación del usuario; si el usuario no está de acuerdo, se cambia. Cuándo sale el selector y qué se guarda es de `tg-app` (nota 0014, puntos 47 a 50). Lo que tiene que mirar el usuario está en el punto 65.

- **Código citado**: el de `crates/ui/tg-shell` y `crates/core/tg-types` que llega con esta sección. GPUI y GPUI Kit, los que compila cargo: `gpui-pre` 0.3.15 y `gpui-component` 0.12.0.
- **Medido en** Windows 11 x64 con las ventanas de mentira de los tests, y visto pintado en archivos. **Nadie lo ha visto en una ventana**, ni lo ha oído con un lector.

### 61. El selector

`SurfacePicker` (`src/picker.rs`) ocupa la ventana antes de que haya un `Shell`. Pregunta «¿Qué quieres tener delante?» y ofrece «El terminal delante» y «Los agentes delante», cada una en una tarjeta con su dibujo y una frase. «El editor delante» está al lado, apagada, y dice que llegará.

- **El dibujo es la disposición que se va a ver**, recorriendo su árbol: la que tenga guardada el usuario o, si no hay, la de fábrica. Está hecho con las piezas de la interfaz. La zona del editor de una guardada sale vacía, que es como está.
- **La señalada es la que tiene el foco**, y su anillo se ve siempre, también sin haber tocado el teclado: dice qué elige Intro. Sale señalada la que se veía o, si era el editor, la primera.
- **Un clic elige y entra.** Con el teclado, las flechas van a la de al lado sin dar la vuelta, Tab y Mayús+Tab la dan, e Intro o Espacio eligen **al soltar la tecla**: así no le llega a un agente que esté esperando un permiso. Si la tecla ya estaba apretada al abrirse la ventana, no elige.
- **Pulsar la del editor o el fondo no hace nada**, ni se lleva el foco. Con las flechas y con Tab no se pasa por ella, porque sería una parada en la que Intro no hace nada.
- **Al pie dice cómo se cambia después**, con el atajo de la paleta que vale de verdad: el de serie, el del usuario o, si lo ha quitado, sin atajo. Manda buscar «delante», que encuentra las dos acciones.
- **Para un lector de pantalla** es un grupo con el título y el pie, dos botones, «1 de 2» y «2 de 2», con su frase, y el editor, que es solo un texto.
- **Sin animación de entrada.** Se mueven el anillo, en 180 ms, y el fondo de la que tiene el ratón, en 120. Quieto no se pinta nada.
- **Las tres tarjetas miden lo mismo**, 280 px como mucho, y en la ventana más pequeña, de 640 × 480, cabe todo. Con menos alto se desplaza.

### 62. Las disposiciones de fábrica

| Superficie | Antes | Ahora |
|---|---|---|
| Terminal | Agentes 18, terminal 52, editor 30 | Agentes 260, terminal 1020 |
| Agentes | Agentes 55; a la derecha, terminal y editor a medias | Agentes 55, terminal 45 |
| Editor | Agentes 18; a la derecha, editor 68 y terminal 32 | Agentes 260; a la derecha, lo mismo |

**260 y 1020 son los píxeles de una ventana de serie**, así que ahí la barra de sesiones mide lo que dice el documento de identidad, y no 230. Siguen siendo pesos: a 1920 mide 390. **De 480 px no pasa**, que es el máximo de ese documento: con estos pesos llega a él en una ventana de 2.363. La del editor también cambia, para que la barra no salte al ir de una a otra.

El máximo va como el mínimo (punto 49): no cambia lo guardado, mover otro borde no le quita su parte, y si se suelta su borde más allá, vuelve a 480 (`limits`, en `src/convert.rs`). **No lo hay con los agentes delante**, donde no es una barra, **ni si en su sitio hay algo más**, como un terminal en otra pestaña o debajo: se lo quitaría a él.

**Quien tenga una guardada la conserva**, con su zona vacía y su reparto, y también si es del formato 1. Los demás, la nueva:

| Lo que hay guardado de una superficie | Qué se ve |
|---|---|
| Nada, porque no se ha movido ni cerrado nada en ella | La nueva de fábrica |
| Una, porque se movió un borde o una pestaña, o se cerró un panel que estaba en ella | La suya. Si en ella la barra pasa de 480 px, se queda en 480, sin cambiar lo guardado |
| Un archivo que no se entiende | El aviso de siempre y la nueva de fábrica |

La zona vacía se quita con su cruz o con «Volver a la disposición de fábrica», que no pierde ningún terminal ni ninguna sesión. Si el foco estaba en ella, pasa al terminal.

### 63. La barra de sesiones ni se queda sola ni se tapa

Sin la zona del editor, dos cosas que antes casi no pasaban pasan el primer día.

- **Cerrar el único terminal dejaba la barra ocupando la ventana entera.** Ahora, si solo quedaría ella, en el sitio del que se cierra va uno nuevo, con lo que medía, como cuando era el último panel (punto 5). Con un `exit` se queda parado y dice «Intro lo vuelve a abrir» (punto 17). **Con los agentes delante sí se queda sola**: es lo que se ha pedido ver (`Layouts::rest`).
- **«Nuevo terminal» desde la barra lo abría en una pestaña encima de ella.** Con los agentes delante el foco empieza ahí, así que era lo primero que pasaba. Ahora va donde se abre el panel de una sesión (punto 48): con los terminales y las sesiones que se ven y, si no hay ninguno, a la derecha. Desde la zona del editor, igual. **Dividir no cambia**: parte el sitio de lo que tenga el foco, que es lo que dice.

### 64. «Poner el editor delante» no sale en la paleta

El selector dice que el editor no se puede elegir todavía y manda a la paleta, donde esa acción salía y dejaba una zona vacía en más de la mitad de la ventana, también la próxima vez que se abriera la app. No se ofrece mientras no haya editor. **Su atajo sigue**, y quien esté ahí puede ir a las otras dos.

### 65. Lo que tiene que mirar el usuario

Ninguna de estas cosas está en `docs/identidad-visual.md`. Mientras, vale lo hecho:

| Lo que hay | La alternativa |
|---|---|
| Tres tarjetas iguales, la del editor apagada | Dos grandes, y el editor en una línea debajo |
| Tarjetas de 280 px, con el dibujo a una quinta parte de la ventana | Más grandes, y entonces en la ventana más pequeña hay que desplazar |
| La señalada, con el anillo del foco siempre a la vista | El relleno granate, como una fila elegida |
| La apagada: sin fondo, el texto en secundario y el dibujo al 50 % | El dibujo en un solo tono, sin granate |
| Un clic elige y entra | Elegir, y confirmar con un botón |
| Los textos | Los que diga |
| La barra, 260 px de serie, y crece con la ventana hasta 480 | Un ancho fijo, que el dock no sabe hacer |
| Con los agentes delante, la lista ocupa el 55 % | Un 40 %, y más terminal |
| Cerrar el único terminal pone otro en su sitio | Que la barra ocupe toda la ventana |

### 66. Lo que se apartó del diseño previo y de su crítica, y los límites

El diseño se escribió antes que el código, y otro agente lo criticó. Casi todo lo de los dos está arriba.

- **El máximo de la barra**, 480 px, lo pedía la crítica y se puso en la revisión del código. Con los agentes delante la barra se ensancha a propósito, así que el reparto sabe ahora de qué superficie es. Lo que queda:
  - al arrastrar su borde se ve más ancha hasta que se suelta, y al cambiar el tamaño de una ventana ancha puede verse así un fotograma, como con el mínimo;
  - si a su lado hay dos zonas o más, soltarla más allá del máximo cambia lo que se reparten entre ellas. En las de fábrica solo hay una.
- **Los dibujos del selector reparten por los pesos**, sin el mínimo ni el máximo de la barra: en una guardada con la barra más ancha de 480 px se ve más ancha de lo que saldrá.
- **La frase de debajo del título se quitó**, como pedía la crítica: decía que las dos tienen lo mismo, y con una disposición guardada puede no ser verdad.
- **Si se cambia el atajo de la paleta con el selector abierto**, el pie sigue diciendo el de antes.
- **En X11 GPUI no dice que una tecla se repite**: un Intro apretado desde antes de abrir podría elegir.
- **Con los agentes delante y sin ninguna sesión**, lo primero que se ve es «Nueva sesión», que abre el cuadro de P46 (nota 0014, punto 45).

### 67. Lo que se probó y lo que no

- **Los tests ya no usan las de fábrica como ejemplo.** Llevan las suyas, con un panel de cada tipo (`three`, en `src/testing.rs`), y los que sí van de las de fábrica sacan lo esperado de `tg_types::preset`. Pasan igual con las de antes y con las de ahora: así cambiarlas en `tg-types` no toca este crate.
- **26 tests más**, 12 de ellos del selector: el teclado, el ratón, la señalada, los dibujos comparados con la disposición, lo que oye un lector, los colores en los dos modos, también los de los textos, el movimiento y su falta, lo que mide en tres ventanas, que donde no cabe se desplaza, y que quieto no pinta nada.
- **78 cambios a propósito** en `tg-types`, `tg-shell` y `tg-app`, en una copia y de uno en uno: 70 se notaron. De los otros ocho, dos enseñaron que sobraba una línea, que se ha quitado; cuatro llevaron a un test o a afinar uno, y ya se notan; y dos no los nota ninguno, porque dan lo mismo: dónde se mira si cabe un terminal nuevo, y avisar de que ha cambiado lo de dentro de la ventana, que GPUI repinta ya al cambiar el foco *[deducido]*.
- **Otros 19 después de la revisión**, en el máximo de la barra y en lo que ningún test notaba: 18 se notan. En dos de ellos los tests no acaban, porque la disposición se vuelve a poner sin parar *[deducido del código y de que el proceso no deja de crecer]*. El que no se nota es quitar el fondo de la ventana vacía, y da lo mismo: debajo está el de la raíz de GPUI Kit, del mismo color.
- **Con el código como está, eso no pasa**: lo que se le da al dock es lo que después se espera de él en 400 disposiciones, las de fábrica y al azar, con las tres superficies, cinco escalas y 480 anchos de ventana *[medido con un test que no se ha dejado, porque tarda 18 segundos]*.
- **Se ha visto pintado en un archivo**, en los dos modos, a 1280 × 800 y a 640 × 480, con las disposiciones de fábrica y con las de antes guardadas: con el pintor sin ventana de `gpui-pre-wgpu`, que es el de Linux, en una copia y en Windows.
- **Clippy pasa para Linux y macOS** (`x86_64-unknown-linux-gnu` y `aarch64-apple-darwin`) con la receta de la nota 0003 (paquete P15) y lo que añade la 0011, sin bajar nada, en `tg-types`, `tg-shell` y `tg-app`. Allí no se ha ejecutado nada: falta el CI.

Lo que hay que mirar en una ventana, en P50:

1. El selector en los dos modos, y si se entiende que la señalada es la que elige Intro.
2. Que al elegir no parpadea nada, con el ratón y con el teclado, y que se puede escribir en el terminal sin hacer clic.
3. Abrir la app con Intro desde el explorador, y dejarlo apretado.
4. Un lector de pantalla: si dice el pie, que va en el grupo, y si se entiende la del editor.
5. Con los agentes delante, «Nuevo terminal» y `exit`.

**Iteraciones**: 3. Dos al diseñarlo, por el reparto de los dibujos y por el texto del pie, y una al escribirlo, por la crítica: los dibujos de lo que hay guardado, y la frase que sobraba.
