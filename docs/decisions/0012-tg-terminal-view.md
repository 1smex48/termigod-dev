# 0012 — `tg-terminal-view`: pintar la pantalla de un terminal

- **Fecha:** 2026-12-25
- **Estado:** decidida el 2026-12-25 por un agente, por delegación del usuario; ver «Decisiones (2026-12-25)». Es el primer cambio del paquete P22 de `docs/plan-hito-1.md` (líneas 294 a 307): pintar, sin teclado ni ratón. El crate `crates/ui/tg-terminal-view` está escrito; todavía no lo usa nadie: lo usará `tg-app` (P24). **Nadie lo ha visto en una ventana.**
- **Código citado:** `tg-terminal-view`, el que llega con esta nota, por archivo. GPUI, en `reference/zed/`, commit `a36d485`, que es `gpui-pre` 0.3.15. GPUI Kit, `gpui-component` y `gpui-base` 0.12.0. Los números de línea de los documentos son del commit `3b590cc`.
- **Medido con:** Windows 11 x64 (10.0.26100), Intel Core Ultra 9 275HX, 24 hilos, Rust 1.100.1, el 2026-12-25. En Linux y macOS no se ha ejecutado: lo dirá el CI.

## Contexto

El núcleo da la pantalla de cada terminal en un `Frame` (nota 0004) y los cambios en `Event::Updated`, uno por leer como mucho (nota 0010). `tg-ui` tiene el tema, el contraste mínimo y el puente que lleva los eventos a GPUI (nota 0011). Falta la vista: la que guarda ese `Frame`, lo pinta y le dice al núcleo cuántas columnas y filas caben.

## Resumen

- **Una vista por terminal, `TerminalView`.** Se le pasa cada `TermUpdate`; pinta solo si cambia algo de lo que se ve. En reposo, cero renders.
- **La celda mide píxeles enteros de la pantalla, y cada carácter se coloca por separado en la suya.** Nada de lo que hay en una celda mueve la de al lado.
- **Las cajas y los bloques se dibujan, no se escriben**, así que no dejan rendijas.
- **El cursor parpadea 5 segundos y se queda a la vista**, sin ningún reloj en marcha. Sin el foco es hueco y no parpadea.
- **El tamaño se manda en el acto y después, como mucho, cada 120 ms.** El último se manda siempre.
- **Preparar y pintar 250×50 celdas nuevas tarda menos de 8 ms en el p99** en las cuatro pantallas de prueba (punto 9). La primera vez puede pasarse.
- Faltan dos cosas en `tg-ui` y hay seis que preguntar al usuario (punto 11).

## Decisiones (2026-12-25)

Lo de esta nota lo decidió un agente por delegación del usuario; si el usuario no está de acuerdo, se cambia.

### 1. De un `Frame` a lo que se pinta

| Módulo | Qué hace | Sabe de |
|---|---|---|
| `spans` | Junta lo que es igual en una fila: fondos, líneas, formas y texto, con su color ya resuelto | Columnas y colores |
| `shapes` | Los caracteres U+2500 a U+259F, en rectángulos y esquinas | Píxeles |
| `metrics` | La letra, lo que mide la celda y cuántas caben | Píxeles y fuentes |
| `text` | Los glifos de cada celda distinta, que se recuerdan | Fuentes |
| `paint` | Coloca los tramos (`Row`) y los saca como una lista de órdenes (`Order`), que son las llamadas a GPUI | Píxeles |
| `blink` | El reloj del cursor | Tiempo |
| `element` | El elemento de GPUI | GPUI |
| `view` | Lo que guarda, cuándo se repinta y qué manda al núcleo | Todo |

- **Los tests miran la lista de órdenes**, no píxeles, como pide `docs/plan.md:361`.
- **Lo preparado de cada fila se guarda.** Con un parcial solo se rehacen las filas que trae, y con una pantalla entera, solo las que no son iguales a las de antes.
- **No hay código portado.** Todo es propio.

Qué se pinta de cada cosa:

| Del fotograma | Qué se pinta |
|---|---|
| `fg`, `bg` | Los de `theme.for_core()`: el de serie, el de la paleta o el suyo. Un fondo igual al del terminal no se pinta |
| Inverso | Cambia el texto por el fondo, también con los de serie |
| Oculto | Solo el fondo: ni texto ni líneas |
| Atenuado | `CellText` de `tg-ui` lo mezcla con el fondo, con su contraste mínimo |
| Negrita, cursiva | La letra con ese peso y esa inclinación. La negrita no cambia el color (`docs/identidad-visual.md:280`) |
| Subrayado: sencillo, doble, ondulado, de puntos y de rayas | Con su color, si lo tiene, o con el del texto, como el tachado |
| Tachado, línea encima | Con el color del texto, tal como se ve: atenuado y con su contraste |
| Parpadeo del texto (SGR 5) | Fijo: punto 11 |
| Ancho, su segunda mitad y el hueco del final de línea | El carácter, con su fondo y sus líneas, en sus dos columnas; la segunda mitad no se mira. El hueco, como un espacio: su fondo y sus líneas |
| `grapheme` | Todo junto en su celda |
| `cursor` | Punto 4 |
| `sync_held` | No se pinta lo nuevo hasta que se suelta: punto 6 |
| `title`, `top_line`, `lines`, `modes`, `wrapped`, `link` | Nada todavía. Se guardan, y `frame()` los da |

### 2. La rejilla

- **La celda son píxeles enteros**: el ancho de la «m» y 1,2 veces el tamaño de la letra, redondeados. A 14 px, Consolas y Cascadia Mono dan 8×17, y al 150 %, 12×25 *[medido]*. Todas miden igual y cada una empieza donde acaba la anterior, así que no hay rendijas que rellenar, tampoco al 125 o al 150 %.
- **Cada celda se manda al sistema por separado.** El núcleo ya junta en una celda lo que va unido, como un acento o un emoji de varias piezas. Una ligadura, un ideograma o una letra que sale de otra fuente no pueden cambiar ni mover la celda de al lado: hay un test con cada uno. Las ligaduras van además apagadas en la fuente, como dice el documento.
- **Lo que contesta el sistema se recuerda**, por texto, peso, inclinación y ancho, hasta 8192 celdas distintas; al llegar se tiran todas. La primera versión se lo pedía por tramos en cada fila cambiada, y era casi todo lo que se tardaba (punto 9).
- **Lo que es más estrecho que su sitio va en el centro.** Lo que es más ancho y sale de otra fuente, como los emoji, se encoge hasta que cabe: en las imágenes de prueba (punto 10) tapaban el texto de al lado. La letra propia no se encoge: solo se pasa por el redondeo. Cómo se sabe que es la propia, en el punto 13.
- **Lo que se pierde.** Los caracteres van en el orden en el que los escribe el programa, también en las lenguas que se leen de derecha a izquierda, y las letras árabes salen sueltas, sin enlazar.

### 3. Cajas y bloques

De U+2500 a U+259F, menos las tres diagonales (U+2571 a U+2573), que se quedan con la fuente. Los trazos llegan al borde de la celda y miden píxeles enteros; dos octavos que se tocan se redondean igual, y el que se quedaría en nada, con letra de 6 o 7 px, mide uno. Los sombreados (`░▒▓`) son el color al 25, 50 y 75 %. Las esquinas redondeadas son el borde de un rectángulo de GPUI recortado a su celda.

Powerline, los sextantes y braille van con la fuente, si los tiene.

### 4. El cursor y el reposo

- **De bloque, barra o raya**, con el color del tema. El de bloque vuelve a pintar encima el carácter de su celda, con el color de texto del cursor. Sobre un carácter ancho ocupa las dos columnas.
- **Hueco sin el foco**, tenga la forma que tenga: cuatro lados. Cuenta como sin foco tenerlo en otro sitio de la ventana y que la ventana no esté delante.
- **Parpadea si lo pide el programa, o si no dice nada** (nota 0004, «El cursor de serie parpadea»), y si lo dejan `cursor_blink` y el movimiento reducido. La fase y los 5 segundos salen de `gpui_component::Theme::cursor_blink`, que pone `tg-ui` con sus dos tokens. El texto que llega no cambia el ritmo; moverse, sí: vuelve a empezar, a la vista.
- **Hay un reloj o ninguno.** A los 5 segundos se queda a la vista y sin reloj, y lo mismo sin foco, fijo o escondido. Si la vista se quita de la ventana, por ejemplo al cambiar de pestaña, también se para. Al cerrarla no queda ninguno.
- **Lo que no cambia nada no pide un render**: la misma fila otra vez, el título, los modos, dónde cae la pantalla en el historial, un cursor escondido que se mueve, los mismos ajustes o un `TermUpdate` sin fotograma.
- **`renders()` dice cuántos lleva**, para `--perf-log` (P24). Cuenta todos los de la vista, también los que pide otro: cuando la ventana gana o pierde el foco, GPUI lo repinta todo. Si quien la contiene se repinta a menudo, puede ponerla con `AnyView::cached`.

### 5. El tamaño

- **Se manda cuando cambian las columnas, las filas o los píxeles de la celda**, y nunca si es el último que se mandó. El primero se manda siempre, aunque sea el que ya tiene el terminal, porque el tamaño de la celda solo lo sabe la vista. Si no cabe ni una celda no se manda nada y se queda el de antes.
- **El primero de una serie sale en el acto y los siguientes, cada 120 ms como mucho; el último, siempre.** Al arrastrar el borde cabe otra cosa en cada fotograma, y con cada tamaño el programa repinta su pantalla entera. Esperar a que se pare dejaría la pantalla vieja mientras se arrastra. El núcleo tiene además su propio freno, de 50 ms (`RESIZE_INTERVAL`, `tg-term/src/actor.rs:58`), que vale para cualquiera que mande.
- **Mientras llega el fotograma nuevo se pinta el que hay**, desde arriba a la izquierda y recortado a la vista. Nada se estira.

### 6. Lo retenido, los parciales y los errores

- **Con `sync_held` no se pinta nada nuevo**, tampoco si la ventana se repinta por otra cosa. Al soltarse sale todo de una vez. Dos excepciones: la primera vez y si cambia la letra o el tema, que se pinta lo que haya, porque lo de antes ya no vale. Un cambio de solo el contraste espera a que se suelte.
- **Un parcial con el que empieza una vista** se pone sobre una pantalla vacía: las filas que falten salen en blanco hasta que lleguen. El núcleo no lo hace, porque `Event::Opened` lleva la pantalla entera.
- **Un fotograma que no se puede aplicar** se devuelve como error, y la pantalla se queda como estaba. No debería pasar. **La vista no puede pedir otra pantalla entera**: `tg-core` no tiene esa orden, y la única forma es volver a suscribirse (`CoreHandle::subscribe`). Lo hace quien reparte los eventos (P24).

### 7. La letra

`font.family` y `font.size` de los ajustes. Si la familia no está instalada se usa la de ancho fijo del tema de GPUI Kit (`mono_font_family`), que el kit busca entre las instaladas de cada sistema. Con una que no existe, GPUI pondría la primera que encontrase, que no es de ancho fijo. **Lilex, la de serie, no venía todavía con la app**, así que entonces en Windows salía Consolas; viene desde el 2026-12-27 (nota 0011, «Decisiones (2026-12-27), las fuentes»). Desde el 2026-12-25, `tg-ui` pone ahí la primera que haya de Lilex, Cascadia Mono y Consolas (nota 0011, «las familias de letra»).

`docs/identidad-visual.md`, punto 3, dice otra cosa: detrás de Lilex, Cascadia Mono y después Consolas, y Segoe UI Symbol y Segoe UI Emoji para los caracteres que falten. Esa lista no está en `tg-ui`, y aquí no se escribe: punto 11. **Desde el 2026-12-25 sí está, y se usa** (`tg_ui::terminal_fallbacks`): lo que no tiene la letra de la rejilla sale en Windows de Segoe UI Symbol si la celda es de una columna, y de Segoe UI Emoji si es de dos. Un `✔` sale así del color del texto, y no de colores y encogido. Lo fija `un_simbolo_de_una_columna_no_es_un_emoji`, con las letras de Windows y sin ventana; en una pantalla no se ha visto. No cuesta tiempo que se note: con la medida del punto 9, dos pasadas con la lista y dos sin ella dan lo mismo dentro de lo que cambian entre sí (250×50 entera, mediana: código, 1,67 a 1,74 ms con ella y 1,65 a 1,67 sin ella; chino, 0,93 y 0,93 a 0,94; el primer fotograma en chino, 7,9 a 8,3 y 8,5 a 8,8), con la máquina ocupada *[medido]*.

### 8. El puente y la latencia

**`tg_ui::listen` no se ha tocado.** Lo que hace hoy: entrega de una vez hasta 64 eventos, en una sola actualización, y espera al fotograma siguiente de la ventana (o 100 ms, si no hay) antes de volver a mirar. La vista encaja: varios `apply` seguidos se pintan una vez.

- **Con el terminal quieto no se pierde nada**: el evento de un eco se entrega en cuanto llega y se pinta en el fotograma siguiente.
- **Con el terminal inundando, pintar cuenta hasta dos veces** (nota 0004, «Decisiones (2026-12-25), paquete P19, segundo cambio», punto 3). `tg-term` hace un fotograma cuando alguien se lleva el anterior, y el puente no vuelve a mirar hasta que se ha pintado: el eco espera al fotograma de antes y después al suyo. Con una vista de mentira, el p99 fue de 12,75 ms a 240 Hz, con un tope de 8,33, y de 37,29 a 60 Hz, con uno de 33,33 *[medido allí]*. Lo que tarda esta vista se suma *[deducido]*.
- **Qué habría que tocar**, si P24 lo confirma con la app: en `listen`, pedir el siguiente fotograma al núcleo justo después de entregar, sin esperar a que se pinte, y guardar lo que llegue hasta entonces: quita una de las dos esperas, y con eso cabría a 60 Hz, pero no a 240. O bajar `OUTPUT_LIMIT` (`tg-term/src/inbox.rs`), que es la cola que el eco tiene delante. Ninguna de las dos se ha probado *[deducido, en la misma nota]*.

### 9. Lo medido

Cuánto se tarda desde que llega el fotograma hasta que GPUI tiene la escena entera: aplicarlo, preparar las filas y pintar, con DirectWrite y Consolas a 14 px. **Queda fuera** la tarjeta gráfica, presentar y esperar a la pantalla; el tope de `docs/plan.md:381` (8,3 ms a 240 Hz) los cuenta, así que esto no dice que se cumpla.

`cargo test --release -p tg-terminal-view -- --ignored --nocapture mide`, 300 fotogramas por fila, en ms *[medido]*:

| Rejilla | Contenido | Qué cambia | p50 | p99 | Máximo |
|---|---|---|---|---|---|
| 80×24 | código | todo | 0,25 | **0,34** | 1,12 |
| | | una fila | 0,17 | 0,25 | 0,33 |
| | | el cursor | 0,16 | 0,19 | 0,22 |
| 80×24 | mosaico | todo | 0,62 | **0,98** | 1,88 |
| | | una fila | 0,36 | 0,59 | 0,62 |
| | | el cursor | 0,34 | 0,43 | 0,74 |
| 80×24 | degradado | todo | 0,96 | **1,05** | 2,16 |
| | | una fila | 0,32 | 0,40 | 0,65 |
| | | el cursor | 0,30 | 0,37 | 0,37 |
| 80×24 | chino | todo | 0,15 | **0,23** | 6,39 |
| | | una fila | 0,10 | 0,15 | 0,17 |
| | | el cursor | 0,09 | 0,11 | 0,15 |
| 250×50 | código | todo | 1,67 | **2,24** | 3,49 |
| | | una fila | 1,13 | 1,23 | 1,32 |
| | | el cursor | 1,11 | 1,32 | 1,46 |
| 250×50 | mosaico | todo | 4,09 | **4,75** | 11,11 |
| | | una fila | 2,56 | 3,00 | 3,12 |
| | | el cursor | 2,50 | 3,01 | 3,16 |
| 250×50 | degradado | todo | 6,24 | **7,14** | 13,27 |
| | | una fila | 2,32 | 2,66 | 2,75 |
| | | el cursor | 2,26 | 2,57 | 2,59 |
| 250×50 | chino | todo | 0,93 | **1,17** | 8,60 |
| | | una fila | 0,67 | 0,94 | 1,11 |
| | | el cursor | 0,64 | 0,71 | 0,72 |

Es una sola pasada, enchufada, con el código ya corregido (punto 13) y la máquina al 13 % de carga al empezar: trabajaba también otra copia. La siguiente, seguida, dio a 250×50 y con todo nuevo 1,76, 4,53, 6,81 y 1,02 de p99, y 13,1 de máximo. La revisión, con el código de antes, midió algo más: 3,29 con código, 5,99 con el mosaico y 1,29 en chino.

- **«Código»** son palabras de seis colores con huecos; **«mosaico»**, cada celda con su color, su fondo y una línea, pero con solo 256 parejas de colores; **«degradado»**, lo mismo sin repetir ninguna pareja, y todas sin contraste; **«chino»**, 500 ideogramas distintos. Son cuatro pantallas que se repiten, sin ninguna fila igual de una a la siguiente: desde la quinta, las letras ya se han visto, y los colores también, menos los del degradado.
- **El peor caso es el degradado**, y cabe con menos de 1 ms de margen. `CellText` recuerda 4096 parejas, y a 250×50 hay 12.500 nuevas por fotograma: a cada celda se le vuelve a buscar el color. Son unos 2 ms más que el mosaico *[medido; que sea por eso, deducido]*. Esa memoria es de `tg-ui`, y aquí no se toca. Un programa que pinte una imagen con medios bloques (`▀`) no llega a esto, porque las formas no llevan contraste mínimo *[deducido]*.
- **Con todo nuevo, el máximo es siempre el primer fotograma**, porque el sistema tiene que dar forma a todas las letras. A 250×50 se pasa de los 8 ms, una vez, menos con código.
- **Un parcial o mover el cursor no salen gratis**: GPUI vuelve a pedir la vista entera, y las letras de las demás filas se pintan otra vez aunque no se preparen.
- **La primera versión no cabía.** Pedía los glifos por tramos en cada fila cambiada: con todo nuevo a 250×50, el p99 era de 8,08 ms con código y de 22,0 en chino. Por eso se recuerdan por celda (punto 2).
- El test no va en `check`: depende de la máquina. `tg-bench` no puede medirlo, porque es de `crates/core/`.

### 10. Los tests

- **72 tests en `check`, y un doctest**, con `TestAppContext`, fuentes de mentira cuyas letras no miden lo que su celda y cambian de número como las de verdad, y un reloj que mueve el test. Uno pasa por la vista los casos del corpus de `tg-testkit` con el núcleo de verdad: cada celda escrita tiene su glifo en su sitio, y lo rehecho por filas es igual que lo hecho desde cero. Otro usa el `CoreHandle` de verdad.
- **Cambios a propósito, en una copia**: 112, de uno en uno: cada atributo de la celda, cada parte del cursor, el reloj, el freno del tamaño, lo retenido, las filas que se rehacen, los cruces de cajas y los glifos. Los 112 hacen fallar algún test *[medido]*, menos dos, que eran código de más y se ha quitado. No eran todos: la revisión encontró otros que no fallaban (punto 13). Nueve no fallaban a la primera, y cada uno tiene ahora su test. El más serio: si la vista no mirase que su ventana está delante, el cursor se quedaría lleno, y los tests no lo veían porque miraban lo que se pintaría y no lo pintado.
- **Imágenes.** En la misma copia se compuso la lista de órdenes en imágenes, con DirectWrite, Consolas y Cascadia Mono, en claro y en oscuro y a cuatro escalas, y se miraron: rejilla recta, cajas y bloques sin rendijas, líneas y cursor en su sitio. De ahí salió lo de encoger los emoji. **No es la ventana**: el recorte y las esquinas redondeadas los hace GPUI, y eso no se ha visto. Con el código que se entregó se rehicieron y se volvieron a mirar dos: Consolas en oscuro al 150 % y Cascadia Mono en claro al 100 %. Después de la revisión no se han rehecho.

### 11. Lo que falta

**En `tg-ui`** (es otro crate, y aquí no se toca):

- La lista de fuentes de `docs/identidad-visual.md`, punto 3, con las que van detrás. Mientras, la del kit (punto 7). Hecho el 2026-12-25.
- Cargar Lilex, que es el tercer cambio de P21. Hecho el 2026-12-27.

**No está en `docs/identidad-visual.md`, y hay que preguntárselo al usuario.** Mientras, se usa un token de `tg-ui` que ya existe, sin escribir nada a mano:

| Qué | Lo que se usa ahora |
|---|---|
| Grosor del cursor de barra y del de raya | `sizes::INDICATOR`, 2 px |
| Borde del cursor hueco | `sizes::SEPARATOR`, 1 px |
| Grosor de los subrayados, el tachado y las cajas | `sizes::SEPARATOR` a 14 px, y crece con la letra |
| Espera entre dos cambios de tamaño | `motion::DURATION_FAST`, 120 ms |
| Texto que parpadea (SGR 5) | Fijo. Parpadear sin fin rompería el reposo |
| Emoji más anchos que su sitio | Se encogen |

**En la vista:**

- El teclado, el ratón, la selección, la barra y los enlaces: los dos cambios que quedan de P22.
- Verla en una ventana, con el parpadeo real y el modo 2026, y medir el reposo y la latencia: P24.
- El color propio de un subrayado se pinta como lo pide el programa, sin contraste mínimo.
- La línea de encima va en el borde de arriba de la celda, y puede tocar una letra alta.
- Los ideogramas y los emoji salen de la fuente que elige Windows. Desde el 2026-12-25, solo los ideogramas (punto 7).

### 12. Iteraciones

**2**, contadas como dice el plan («Qué cuenta como iteración»): 1 al entregarlo y otra porque la revisión lo devolvió por algo que se ve, la letra propia que se encogía y los dos bloques que desaparecían (punto 13). Los emoji que tapaban lo de al lado y los 22 ms del chino se vieron y se arreglaron antes de entregar, así que no cuentan. En el mensaje del commit va `Iteraciones-interfaz: 2`, si ninguna otra comprobación lo devuelve.

### 13. Lo que corrigió la revisión

La hizo otro agente el mismo día. Encontró cuatro cosas, las cuatro ciertas:

- **La letra propia se encogía si otra parte de la app pedía su familia.** Se sabía que era la propia por su número (`FontId`), y ese número cambia. En Windows, GPUI apunta el último que ha dado a cada fuente (`gpui-pre-windows`, `direct_write.rs:205-246`): si un editor pide la misma familia con otras opciones, desde entonces las letras del terminal salen con el número nuevo, y las que se pasaban de la celda por el redondeo se encogían: con Consolas a 14 px y al 200 %, 13,64 en vez de 14, en la misma línea que otras de 14 *[medido en la revisión]*. El editor y el diff de GPUI Kit la piden así. En macOS cambian de golpe todas las variantes de la familia *[leído en `gpui-pre-apple`, `text_system.rs:367-388`; sin ejecutar]*.
  - Ahora es propia la que tiene uno de los cuatro números, o la que GPUI dice que es de la misma familia, sin mirar las mayúsculas.
  - Y no se encoge nada que, al píxel, no pase de lo que avanza la «m» de su mismo estilo. Eso cubre lo que lo anterior no ve: una variante de la que GPUI no sabe la familia, que es lo que pasaría en macOS, y una letra propia con un acento de otra fuente, que también se encogía (a Lucida Console le falta U+0301, y Windows lo saca de otra).
  - *[medido]* con DirectWrite, sin ventana: seis familias, cuatro estilos y cuatro parejas de tamaño y escala, antes y después de pedir la familia de otras formas. La letra propia sale siempre a su tamaño, y lo ajeno que no cabe se sigue encogiendo.
  - **Lo que queda**: una letra más ancha que su celda en la propia fuente, como `→` en MS Gothic, no se encoge y tapa la de al lado, igual que antes. Si además GPUI no supiera de qué familia es, se encogería.
- **Había atributos y topes que se podían quitar sin que fallara ningún test**: el recorte a la vista, el atenuado en las formas y con el inverso, el color de las líneas, el cursor que se para a la vista, la posición de las piezas de una celda encogida, los topes de las líneas y del cursor, y las líneas del hueco del final. Cada uno tiene ahora su test. *[medido]*: 29 cambios a propósito en una copia, de uno en uno, con los que nombraba la revisión y los de lo corregido aquí; los 29 hacen fallar alguno. De paso se corrigió la tabla del punto 1, que decía que del hueco del final se pinta solo el fondo: lleva también sus líneas, como un espacio.
- **Con letra de 6 o 7 px, `▕` y `▏` no se pintaban.** Un octavo de una celda de 3 o 4 px es menos de medio píxel. Ahora ocupa uno, en su lado.
- **El mosaico no era el peor caso.** Se añadió el degradado y se repitió toda la medida (punto 9).

## Decisiones (2026-12-25), segundo cambio: el teclado

Lo decidió un agente por la misma delegación del usuario. Si el usuario no está de acuerdo, se cambia. Es el segundo cambio de P22: las teclas y el método de entrada. El ratón, la rueda, la selección, copiar y pegar, el aviso de foco (`?1004`) y los enlaces van en el tercero.

**Nadie lo ha visto en una ventana, y ninguna tecla ha pasado por un teclado de verdad**: los tests le dan a la vista los eventos que da GPUI. Lo que hace cada sistema por debajo está leído en `reference/zed` (commit `a36d485`), y lo de Windows con el teclado español, medido con `ToUnicodeEx` sin pulsar nada. En Linux y macOS no se ha ejecutado.

### 14. Por dónde va cada tecla

GPUI cuenta dos veces la que escribe: en el evento de tecla, con lo que escribiría, y después, si nadie se queda el evento, como texto que da el sistema al `InputHandler`. Solo el sistema sabe si una tecla es muerta o es para un método de entrada. De ahí la regla:

| Clase de tecla | Cuándo se manda | Por qué no va dos veces |
|---|---|---|
| Con nombre (Intro, Tab, Escape, flechas, F1 a F24) | Al pulsarla | La vista se queda el evento, y el sistema no da texto |
| Con Ctrl, o con Alt donde Alt no escribe | Al pulsarla | Igual |
| Alt y una cifra del teclado numérico, en Windows | No se manda: Windows compone un carácter por su número (Alt+126 es `~`) y lo da al soltar Alt. Va como texto suelto | Las cifras se dejan pasar, y no dan ningún texto |
| La que escribe: letras, signos, AltGr, Option en macOS | Cuando el sistema da su texto. El evento se guarda y se deja pasar | Se manda la tecla guardada, con ese texto, y se olvida |
| Una muerta (en el teclado español de Windows, también AltGr+4, que es `~`) | No se manda: el sistema no da ningún texto. En macOS y en Linux el acento se ve como algo que se compone; en Windows no se ve | — |
| La letra detrás de una muerta (`á`) | En Windows, como cualquier letra, con `á` de texto. En macOS y en Linux, como texto suelto, sin decir la tecla | Igual |
| La que no combina con la muerta (`´` y `x`) | El sistema da `´` y después `x`: el acento va suelto y la `x`, en Windows y en Linux, es de su tecla | Se descuenta de lo que se esperaba |
| Intro, Retroceso, Tab o Escape detrás de una muerta, en Windows | Al pulsarla, y delante el acento | El evento se deja pasar para que Windows olvide la muerta, y el acento que vuelve a dar se descarta |
| Lo que da un método de entrada | Cuando lo da | No hay ninguna tecla guardada, o su texto es otro |
| Con Cmd, Windows o Super; Alt+F4 y Alt+Espacio en Windows; las que `tg-vt` no conoce | Nunca | Siguen su camino: son de la app o del sistema |

- **En Windows**, el evento sale de `WM_KEYDOWN` y, si nadie se lo queda, `TranslateMessage` hace el `WM_CHAR` que llega como texto (`gpui_windows/src/platform.rs:597-602`, `events.rs:428-479`). **En macOS**, primero la vista y después `handleEvent:`; mientras se compone, al revés (`gpui_macos/src/window.rs:2962-3063`). **En Linux**, la vista y después `key_char`, si no hay más modificador que Mayús (`gpui_linux/src/linux/x11/window.rs:1218-1244`, `wayland/window.rs:1610-1631`) *[leído]*.
- **AltGr llega de Windows como Ctrl y Alt.** Es AltGr si GPUI dice que esa tecla escribe algo que sin ellos no escribiría (`prefer_character_input`).
- **Una tecla que se queda pulsada** se manda como repetida cada vez que GPUI dice que lo es: en Windows y en Wayland, siempre; en macOS, no con las que no escriben, y en X11, nunca (punto 18). **Soltarla** se manda solo si se mandó al pulsarla, con la misma identidad aunque Mayús se haya soltado antes. Al perder el foco se sueltan todas las que lo estén: si no, un programa que las cuenta se quedaría con ellas pulsadas.
- **Los atajos de la app van antes.** GPUI los mira antes de darle la tecla a la vista, y la vista solo quita tres acciones de la raíz de GPUI Kit (`root::Tab`, `root::TabPrev` e `input::Copy`, en `tab`, `shift-tab` y `ctrl-c`), y solo dentro de la vista y con el programa en marcha (`Terminal && running`). Se quitan con `Unbind`, que nombra la acción: con `NoAction` se perdería también el atajo que la app pusiera en esas teclas, y hay un test que falla si se cambia. Fuera del terminal, las tres siguen siendo de GPUI Kit.
- **P23 tiene que saber tres cosas**: el contexto de la vista es `Terminal`, y está siempre, también con el programa acabado, para que en él se siga pudiendo copiar o cerrar el panel; el que solo está mientras el programa vive es `running`. `App::clear_key_bindings` borraría también esas tres, y no se vuelven a poner. Y un atajo de dos teclas retiene la primera hasta que llega la segunda o pasa un segundo, así que ninguno debería empezar por una tecla que use un programa.

### 15. Qué lleva cada `KeyEvent`

- **`key`** es la tecla sin Mayús (`2` para `"`, `ñ` para `Ñ`). GPUI llama a un signo por lo que escribe y le quita Mayús; aquí se deshace.
- **`mods`** son los que hay pulsados, más el bloqueo de mayúsculas. **`consumed_mods`**, Mayús si la tecla escribe algo. **AltGr no va en ninguno de los dos**: ver el primer punto de «Fallos y límites de `tg-vt-ghostty`».
- **`text`** es lo que escribe. Con Ctrl depende de a quién va: en win32-input-mode, lo que da Windows (un carácter de control o nada, y `^` y `_` el suyo); en los otros dos, la letra o el signo, que es lo que `tg-vt` necesita para codificarla.
- **`unshifted`** es el punto de código de la tecla en la distribución. En un teclado cirílico o griego, la letra de ese alfabeto. Lo que sale de AltGr o de Option no cuenta como letra de la tecla.
- **`physical`**, sin `unsafe`: las teclas con nombre, las letras y las cifras tienen una tecla virtual fija, y las primeras, también su código de exploración. **Las OEM dependen de la distribución**, y GPUI no la da, pero su traductor de atajos sí contesta qué hay donde un teclado de EE. UU. tiene cada signo, y sus 21 teclas virtuales son siempre las mismas. Con esas preguntas se hace la tabla al abrir la vista, y otra vez cuando GPUI avisa de que cambia la distribución. La tecla de más de los teclados europeos (`<`) se busca por lo que escribe con Mayús. Las letras, las cifras y los signos van con código de exploración 0, menos el espacio. *[medido]*: con el traductor de verdad de GPUI y la distribución española, las 22 teclas salen como las da `ToUnicodeEx`.
- **El texto suelto** (método de entrada, acento de una muerta) va como `Key::Unidentified`, con tecla virtual 0.

Los bytes de 36 teclas del teclado español, en los cuatro casos (clásico, kitty con 1 y con 31, y win32), están escritos a mano en `src/keys/bytes.rs` y se comparan con los que da el núcleo de verdad. Y las teclas de las tablas de `tg-testkit`, contadas como las contaría GPUI en Windows, dan aquí el mismo `KeyEvent` y los mismos bytes. Dos diferencias, y las dos son que aquí se sabe más: las tablas no dicen la tecla virtual, así que en win32 la `ñ` sale allí con 0 y aquí con 192; y con Ctrl y una letra, en win32, allí va la letra y aquí el carácter de control.

### 16. El método de entrada

- **Lo que se compone se pinta encima de la pantalla, en el cursor**, con el fondo del terminal, el subrayado y una barra en el punto de inserción, y el cursor no se pinta ni parpadea. No toca el `Frame` ni se manda. Si no cabe hasta el borde se corre a la izquierda, y si no cabe en la fila se ve lo que rodea al punto.
- **La ventana de candidatos** va a la primera celda de lo que se compone; sin nada a medias, a la del cursor. Si ese sitio cambia, se avisa. En Windows, GPUI la pone a media altura de la fila (`events.rs:647-658`), así que puede tapar algo: hay que verlo.
- **Si llega salida mientras se compone**, la pantalla cambia como siempre y la composición sigue al cursor.
- **Cancelar** la quita sin mandar nada. **Confirmar** manda el texto y la quita.
- **Si el foco se va a otra parte de la app**, o la vista se quita, se olvida sin mandar nada. **Si solo pasa delante otra ventana**, se conserva, sin el punto de inserción: el método de entrada sigue siendo de esta ventana, y cuando acabe lo dirá.
- **Lo que el sistema puede leer o cambiar es solo la composición**: lo que ya está en la pantalla es del programa.
- **Una tecla que se queda pulsada se repite en macOS**, en vez de abrir el menú de acentos.
- La anchura de cada carácter sale de `unicode-width` 0.2.3, que ya estaba en `Cargo.lock` por GPUI. Para lo que se compone, basta: el programa lo colocará con la suya cuando le llegue.

### 17. Lo demás que se decidió

- **Un programa que ha acabado no recibe nada**: ni teclas, ni texto, ni las que quedaban por soltar. La vista deja de quedárselas, y Tab y Ctrl+C vuelven a ser de GPUI Kit. Los atajos de la app en `Terminal` siguen valiendo. Basta con `exit` o con `ended`.
- **Ctrl+C va siempre al programa**, haya o no algo seleccionado en otra parte de la ventana. Copiar llega con la selección.
- **En macOS, Option escribe** y no cuenta como Alt (nota 0004:1029), en las teclas que escriben; con las que tienen nombre sí (Option+Flecha). No hay ajuste para cambiarlo y no se ha inventado: es un valor fijo. Quien use Emacs o Meta en un shell lo echará en falta: es lo segundo que hay que preguntar.
- **Escribir no pide ningún render**: solo el eco. Componer pide uno por cambio.

### Fallos y límites de `tg-vt-ghostty`

Es otro crate y no se toca. *[medido]* con el núcleo de verdad:

- **AltGr, contado como dice `KeyEvent`** (Ctrl y Alt en `mods` y en `consumed_mods`), sale mal: en el formato clásico, `@` da el byte 0, `€` da `0x05` y `|` da `ESC [ 124 ; 7 u`, y en kitty con 31, `ESC [ 50 ; 7 u`. Por eso la vista no los pone. Lo único que se pierde es que en win32 un programa no ve que AltGr está pulsada. Si se arregla allí, aquí sobra una línea.
- **Ctrl+I, Ctrl+M y Ctrl+[ en el formato clásico** salen como `ESC [ 105 ; 5 u`, `ESC [ 109 ; 5 u` y `ESC [ 91 ; 5 u`, y no como Tab, Intro y Escape, que es lo que espera un programa antiguo: en Vim, Ctrl+[ es Escape. Solo pasa con los que no piden ningún formato, y en Windows ConPTY pide el suyo.
- **En win32, con Ctrl y el texto `c`, el carácter que sale es `c` y no 3**, que es el que da Windows. La vista ya no le da la letra.

### 18. Límites de la vista

- **Windows, con otro alfabeto**: GPUI saca el nombre de la tecla de `MapVirtualKeyW`. Si con un teclado ruso diese la letra rusa y no la latina de la tecla, Ctrl y esa letra no sería un carácter de control, y Ctrl+C no pararía nada. No se ha medido, porque pedía cargar otra distribución en la sesión del usuario: hay que probarlo.
- **Los modificadores sueltos no se mandan**, en ningún formato: `Key` no los tiene. La nota 0004 (líneas 812 y 837) dejaba para aquí ver si hacen falta: PSReadLine no los ha necesitado en lo que se ha probado (Mayús+Intro, Ctrl+C, AltGr). Con Claude Code, se ve en P24.
- **Windows, Alt con el teclado numérico y el bloqueo numérico quitado**: las teclas llegan como Fin, Abajo o Derecha, y GPUI no dice que son las del numérico. Se mandan con Alt, y el carácter no sale *[medido]*: Windows sí lo daría si se dejaran pasar.
- **Windows, Ctrl+Pausa no interrumpe nada**: GPUI la llama por su carácter de control (`0x03`), y `Key` no tiene esa tecla. La vista la deja pasar, por si la app la usa. Pausa sola no llega: GPUI no la da. Para que interrumpiera como en una consola de Windows habría que mandarla con tecla virtual 3, y eso pide un nombre en `tg-vt`.
- **Windows, lo demás**: las cifras, el `*` y el `+` del teclado numérico se toman por la tecla del mismo signo. Con una muerta a medias, Ctrl+Mayús y un signo no se reconoce. Y lo que Windows da por capricho de la distribución (en la española, Ctrl+`` ` `` es Escape, y Ctrl+`+`, `0x1D`) no se imita.
- **Una tecla mantenida que no se dice repetida** *[leído]*: en macOS, las que no traen texto y van sin Ctrl, Fn ni Cmd (flechas, Retroceso, Escape, Inicio, F1, Mayús+Tab) pasan antes por el método de entrada y vuelven siempre con `is_held: false` (`gpui_macos/src/window.rs:2997-3024` y `3861-3865`); y en X11 vuelven así todas (`gpui_linux/src/linux/x11/client.rs:1209-1213`). El programa recibe varias pulsaciones sin soltar. Solo lo nota uno que haya pedido los eventos de kitty. Se podría deducir de que la tecla sigue apuntada como pulsada, pero si se pierde el aviso de soltarla, la siguiente pulsación de verdad saldría como repetida.
- **Linux y macOS**: los signos no llevan tecla virtual, que solo sirve en win32-input-mode. Linux no dice que hay Mayús en un signo: si se suelta antes que la tecla, esa tecla no se reconoce al soltarla, y solo lo ve un programa que haya pedido saberlo.
- **No se distingue la parte que se está convirtiendo** en una composición japonesa: GPUI no la da, solo el punto.
- **Sin probar por falta de con qué**: el aviso de que cambia la distribución y el de que se mueve la ventana de candidatos, que la plataforma de los tests de GPUI no da ni recibe.

### 19. Los tests

- **De 72 a 129 en `check`**, y el doctest: las tablas por sistema, los bytes, cada camino del punto 14, Tab, Mayús+Tab y Ctrl+C con la raíz de verdad de GPUI Kit, un atajo de la app en cuatro contextos, y la composición pintada, movida, cancelada, confirmada y dejada a medias.
- **De punta a punta, con el PSReadLine de PowerShell 7** (`src/psreadline.rs`, solo en Windows): del evento de GPUI, por la vista, el núcleo y ConPTY, hasta lo que se lee en la pantalla. Una sola sesión teclea `ñÑç "&%$ @#|[]{}\€ `, tres muertas con lo que les sigue (`´` y `a`; AltGr+4 y Espacio; AltGr+4 y `€`) y `日本` por el método de entrada, y PowerShell devuelve lo mismo; Mayús+Intro abre la línea de continuación; Tab completa `$PSVersionT`; Escape la borra; y Ctrl+C la deja. Va por win32-input-mode, que es lo que pide ConPTY.
- **No toca nada de quien lo ejecuta**: PowerShell arranca con `-NoProfile`, sin guardar historial, con todas las carpetas personales en una temporal que se borra al acabar y sin más entorno que el necesario. Es lo mismo que hacen los tests de `tg-term`.
- *[medido]*: 20 veces seguidas, 20 bien, la más lenta en 0,93 s; y 40 a la vez, 40 bien, la más lenta en 3,16 s. No quedó ninguna carpeta.
- **`AGENTS.md` lo dice** en «Comandos»: ese test carga el par de ConPTY que deja `fetch-native` y necesita PowerShell 7 en el `PATH`, como los de `tg-pty`.
- **Cambios a propósito, en una copia**: 115 distintos, de uno en uno. A la primera no hacían fallar nada 26. Seis eran código de más, y se ha quitado o simplificado; dos son los de la ventana de candidatos, que no se pueden ver; y los demás tienen ahora su test y se han repetido. Buscándolos salió un fallo de verdad: en macOS, Option+Z escribe `Ω`, y la tecla iba como si fuera la omega. Después de la primera tanda, de 85, el código cambió en lo que ella pedía, y no se repitió entera.

### 20. Iteraciones y preguntas

**2**: una al entregarlo y otra porque la revisión lo devolvió por algo que se nota al escribir, Alt con el teclado numérico (punto 21). En el mensaje del commit va `Iteraciones-interfaz: 2`, si ninguna otra comprobación lo devuelve.

Para el usuario, sin prisa; mientras, vale lo decidido:

1. **Ctrl+C con texto seleccionado en el terminal**: ¿copia, como en Windows Terminal, o va siempre al programa? Es del tercer cambio.
2. **Option en macOS**: ¿un ajuste para que cuente como Alt?
3. **Cómo se ve lo que se compone**: la barra del punto de inserción usa el color del cursor y `sizes::INDICATOR`, y el subrayado es el de un texto subrayado. `docs/identidad-visual.md` no lo dice.

### 21. Lo que corrigió la revisión

La hizo otro agente el mismo día. Encontró siete cosas, las siete ciertas:

- **Alt con el teclado numérico se perdía en Windows, y además mandaba otra cosa.** Con Alt pulsado, Windows dice que esas cifras no escriben, y GPUI las llama igual que a las de la fila: la vista mandaba Alt+1, Alt+2 y Alt+6 y se quedaba los eventos. *[medido]* con `ToUnicode` y `TranslateMessage`, sin pulsar nada: si `TranslateMessage` no ve las cifras, al soltar Alt no llega ningún carácter; si las ve, llega `~`. Ahora la vista deja pasar la tecla que con Alt, y sin Ctrl, no escribe nada. En la distribución española son solo las diez cifras del numérico: las de la fila y los signos del numérico sí escriben, y siguen yendo con Alt. Con Ctrl y Alt, Windows no compone nada.
- **Ctrl+Pausa se la quedaba la vista** y en win32 no mandaba nada. Ahora la deja pasar (punto 18).
- **AltGr+4 es una tecla muerta en el teclado español de Windows** *[medido]*, y los tests la trataban como si diera `~` en el acto. El código ya lo hacía bien. Ahora los tests la usan como muerta, también el de PSReadLine.
- **Una tecla mantenida no siempre se dice repetida** en macOS. Al comprobarlo salió que en X11 no se dice nunca (punto 18).
- **El contexto `Terminal` desaparecía al acabar el programa**, y con él los atajos que la app pusiera ahí. Ahora está siempre, y lo que va con el programa es `running` (punto 14).
- **Tres trozos de código no los vigilaba ningún test**, y los tres hacen falta. Soltar Alt antes que la tecla. Quitar la composición si la app esconde el terminal y se lleva el foco justo al irse la ventana. Y buscar por `|` la tecla de más: de las 217 tablas de teclado que trae este Windows, en 48 escribe `>` con Mayús, y en 12, `|` con un signo que no está en otra tecla, como en la de Brasil *[medido, leyendo las tablas sin activarlas]*.
- **Faltaba decir que los modificadores sueltos no se mandan** (punto 18).

Con lo corregido, en una copia y de uno en uno *[medido]*: 13 cambios a propósito, los tres de la revisión y diez sobre lo que se ha tocado, y los 13 hacen fallar algún test. El de PSReadLine, que ahora teclea más: 20 veces seguidas, 20 bien, la más lenta en 0,75 s; y 40 a la vez, 40 bien, la más lenta en 1,61 s. No quedó ninguna carpeta.

**Lo que hay que teclear en una ventana, en P24**, con el teclado español y en PowerShell, en Vim y en Claude Code:

1. `ñ`, `Ñ`, `ç`, `Ç`, los signos con Mayús, y con AltGr `@ # | [ ] { } \ €`: cada uno sale una vez.
2. Las muertas: `´` y `a`, `¨` y `u`, `` ` `` y `x`, `´` e Intro, y `~`, que es AltGr+4 y Espacio.
3. Alt+126 y Alt+0128 con el teclado numérico, con el bloqueo numérico puesto (`~` y `€`) y quitado (ahora no salen); y Alt+1 de la fila, que en PSReadLine es un argumento numérico.
4. Tab, Mayús+Tab, Ctrl+C, Mayús+Intro, Escape, Ctrl+[ en Vim, y una letra y una flecha mantenidas.
5. Un método de entrada japonés: componer, mover el punto, cancelar, confirmar, cambiar de foco y de ventana a medias, y ver dónde cae la ventana de candidatos.
6. Con un teclado de otro alfabeto, Ctrl+C.

## Decisiones (2026-12-25), tercer cambio: el ratón

Lo decidió un agente por la misma delegación del usuario. Si el usuario no está de acuerdo, se cambia. Es el tercer cambio de P22, y lo cierra: la rueda, la barra, la selección, copiar y pegar, el aviso de foco y los enlaces OSC 8.

**Nadie lo ha visto en una ventana, y ningún ratón de verdad ha pasado por él**: los tests le dan a la vista los eventos que da GPUI, y el portapapeles y las direcciones que se abren son los de mentira de su `TestAppContext`. Lo que hace cada sistema por debajo está leído en `reference/zed` (commit `a36d485`). En Linux y macOS no se ha ejecutado. Se leyeron también Zed y Paneflow; no se ha portado nada.

| Módulo | Qué hace | Sabe de |
|---|---|---|
| `mouse` | En qué celda cae un punto, cuántas líneas ha girado la rueda y qué avisos quiere cada programa | Píxeles |
| `selection` | Qué abarca lo seleccionado, por celdas, palabras o líneas | Líneas del núcleo |
| `scrollbar` | Dónde va el tirador y a dónde lleva | Píxeles y líneas |
| `links` | Qué ocupa un enlace, si se puede abrir y qué se enseña de él | Texto |
| `actions` | Las tres acciones de copiar y pegar, que son públicas | Nada |
| `view::mouse` | A quién le toca cada cosa, y qué se hace con ella | Todo |
| `view::clipboard` | Copiar y pegar, con sus teclas | Todo |

### 22. De quién es el ratón

- **Es del programa si lo pide**, y si además se está abajo del todo, sin Mayús y sin nada a medio componer. Con la vista subida, lo que hay debajo del puntero no es lo que el programa tiene en su pantalla.
- **Con algo a medio componer es de la vista**: un clic selecciona, y lo que se compone sigue donde estaba. Si le llegase al programa, movería su cursor y no se sabría dónde va a caer el texto al confirmarlo.
- **La barra es siempre de la vista**, también con Mayús o sin ella, porque el programa no sabe que existe.
- **Quien recibe el botón pulsado recibe todo hasta que se suelta**, aunque el programa cambie de modo, se pulse Mayús o se suba la vista. Si el programa deja de pedir el ratón a mitad, lo que queda no es de nadie. Si un botón se suelta donde la ventana no lo ve, se nota en el primer movimiento sin botón, y se da por soltado en el último sitio conocido.
- **Si quitan la vista de la ventana**, por ejemplo al cambiar de pestaña con un botón pulsado, se suelta todo en el acto, y el historial deja de moverse solo. Se sabe porque ningún fotograma la tiene ya, y no por el foco: puede perderlo y seguir a la vista, o haberlo perdido antes.
- **Sin mover el ratón no cambia nada**: ni la barra ni la selección siguen al puntero si está en el mismo punto, aunque el sistema repita el movimiento o se suelte ahí el botón. Con el programa escribiendo, en ese punto hay ya otra línea.
- **Al programa solo se le dice lo que pide su modo**, y un movimiento, solo si cambia de celda. Fuera de la rejilla se le dice la celda del borde más cercana. Los botones de atrás y adelante no se mandan.
- **Un programa que ha acabado no recibe nada**, y en su terminal se sigue pudiendo seleccionar, copiar, mover el historial y abrir enlaces.

### 23. La rueda

En este orden: si el ratón es del programa, se le manda; si está en la pantalla alternativa con `?1007`, son flechas; y si no, mueve el historial. Con Mayús, siempre el historial.

- **Una línea son tantos píxeles como mide la celda.** Los de un panel táctil se suman y lo que sobra se guarda, también al cambiar de sentido. Lo que sobraba para uno no pasa a otro: del historial al programa se empieza de cero.
- **Al programa, una muesca le llega como un aviso** y no como las tres líneas que da el sistema. Es lo que hacen Windows Terminal y xterm *[de memoria, sin comprobar]*, y cada programa multiplica por su cuenta. GPUI no dice cuántas líneas tiene puestas el usuario por muesca, así que se divide entre tres y nunca se manda menos de uno. Desde un panel táctil, un aviso por línea.
- **Una rueda fina da la muesca en trozos**, y se suman hasta tener una. Se conocen en que no son líneas enteras: una muesca entera siempre lo es, porque el ajuste de Windows es un número entero.
- **El ajuste de Windows de una página por muesca** llega de GPUI como 4.294.967.295 líneas. Se cuenta en páginas: el historial y las flechas se mueven una pantalla, y el programa recibe un aviso.
- **De lado** solo le sirve al programa. Con Mayús, Windows y X11 dan de lado la rueda de siempre, y se le da la vuelta.
- **Una flecha es pulsarla y soltarla**, con su tecla virtual.
- **Sin historial no se manda nada.** El giro nunca sigue hacia lo que haya alrededor de la vista.

### 24. La barra

**Es propia, y no la de GPUI Kit**, que se leyó antes (`reference/gpui-kit/crates/base/src/scrollbar.rs`). No encaja por tres motivos:

- Toma cualquier cambio de posición por un desplazamiento del usuario (`:1400-1403`). Con el programa escribiendo, aparecería y se iría con una transición, pidiendo fotogramas (`:1425-1427`) que repintan el terminal.
- Cuenta el tiempo con el reloj del sistema (`:1381`), que un test no puede mover: no se podría comprobar que en reposo no hay renders.
- Su carril mide 16 px (`:21`) y el margen de la rejilla, 8: taparía la última columna.

La de aquí mide 6 px (`sizes::SEPARATOR_GRIP`), acaba a 4 px del borde de la vista (punto 34) y el tirador no baja de `sizes::HIT_AREA`. Con el puntero encima usa `text.tertiary`, y sin él, `border.control`.

- **Se ve** con la vista subida, porque dice dónde se está, y con el puntero encima. También siempre, si GPUI Kit tiene las suyas puestas así, que es lo que hace con el ajuste de Windows de no esconderlas. Sin historial y en la pantalla alternativa no hay barra.
- **Aparece y se va de golpe.** No tiene relojes ni animaciones, así que no hay nada que repintar cuando no pasa nada: cero renders en 600 segundos simulados con ella a la vista, y otros cero después de esconderse *[medido, en un test]*.
- **Arrastrar manda `Scroll::To`**, y solo cuando cambia la línea. El tirador se coge por donde se pulsa, sin saltar. Al final del todo se manda `Scroll::Bottom`, para que la vista siga lo que escriba el programa. Pulsar fuera del tirador lo lleva ahí.

### 25. La selección

- **Va en las líneas del núcleo**, así que no se mueve con lo que escribe el programa ni al subir por el historial. Se pinta otra vez el texto encima de su fondo, con el color forzado del tema; ni el `Frame` ni lo preparado de cada fila cambian.
- **Arrastrar** selecciona de borde a borde de las celdas, y no empieza hasta alejarse media celda, para que un clic con la mano temblorosa no seleccione. **Dos clics**, una palabra; **tres**, la línea entera, aunque ocupe varias filas; con el botón pulsado se sigue de palabra en palabra o de línea en línea. **Mayús y un clic** la alarga, y sin nada seleccionado es un clic normal; **Mayús con dos o tres** es lo mismo que sin ella, porque con el ratón en el programa es la única forma de hacerlo.
- **Una palabra** acaba en un espacio, en una raya de marco o en uno de estos signos: `` , ; | " ' ` ( ) [ ] { } < > ``. Los dos puntos solo cuentan delante de `/` o de `\`, para que salgan enteros `https://…` y `C:\…` pero no el `:12:` de un error de compilación.
- **Por fuera de la vista** el historial se mueve solo, cada `motion::DURATION_FAST` (120 ms): tantas líneas como filas se haya alejado el puntero, hasta una pantalla. Para al volver, al soltar y donde se acaba.
- **Se quita**:

| Cuándo | Por qué |
|---|---|
| Al cambiar las columnas | Las líneas se parten por otro sitio y su número ya no vale |
| Al entrar o salir de la pantalla alternativa | Cada una cuenta las suyas |
| Si cambia el texto seleccionado en una línea que se ve antes y después | Se copiaría otra cosa. Que cambie solo el color no cuenta |
| Si sus líneas se van del historial, o el terminal se vacía | Ya no están |
| Con un clic que no arrastra, o que es para el programa | Es lo que hace todo el mundo |
| Al escribir o pegar | Se vuelve abajo, a otra cosa |
| Al copiarla | Punto 26 |

- **Se queda** al perder el foco, al acabar el programa, al cambiar las filas y al seguir llegando salida. **Mientras se arrastra** solo la quitan las columnas, la pantalla alternativa y quedarse sin líneas: que cambie el texto no se la quita de las manos a quien la está haciendo.

### 26. Copiar y pegar

| Sistema | Copiar | Pegar |
|---|---|---|
| Windows | Ctrl+C si hay algo seleccionado, y Ctrl+Mayús+C | Ctrl+V, Ctrl+Mayús+V y Mayús+Insertar |
| Linux | Lo mismo | Ctrl+Mayús+V y Mayús+Insertar. Ctrl+V es del programa |
| macOS | Cmd+C | Cmd+V |

- **Son acciones de GPUI**: `Copy`, `CopyIfSelected` y `Paste`, en `tg_terminal_view::actions`. Ctrl+C sin nada seleccionado llega al programa; Ctrl+Mayús+C no le llega nunca.
- **Los atajos de la app ganan siempre**, los ponga en `Terminal`, en su espacio de trabajo, en la raíz o sin contexto, y puede quitar los de aquí con `gpui::Unbind`. Para eso los de aquí están en el contexto de más afuera: `Root && !(!Terminal)`, que quiere decir «en la raíz de GPUI Kit, si más adentro hay un terminal». Sin esa raíz no funcionan, y toda ventana de la app la lleva.
- **Copiar quita la selección en el acto**, sin esperar al texto, para que el segundo Ctrl+C interrumpa. Lo mismo con las otras dos teclas. **El segundo es volver a pulsarla**: mientras se mantiene, sus repeticiones no son para nadie, tampoco si se suelta antes Mayús. En X11, GPUI no dice que una tecla se repite, así que allí cuenta hasta que se suelta; en los demás sistemas lo dice, y en macOS hace falta, porque no avisa de que se suelta una que iba con Cmd (leído en `reference/zed`).
- **El texto lo da el núcleo** (`Command::ReadText`), que junta las filas de una línea partida y no pone los espacios del final. Si no llega, llega vacío o llega un error, **el portapapeles se queda como estaba**. Si se copia dos veces seguidas vale la última, y un error de la primera no la estropea: el núcleo contesta en orden, así que un error es de la más antigua que falte. Si la vista se cierra antes, no pasa nada.
- **Se pega solo texto**: de unos archivos copiados, GPUI daría sus rutas pegadas una a otra. Sin texto no se hace nada, y la tecla tampoco le llega al programa: sería una cosa u otra según lo que se hubiera copiado antes.
- **Qué hace hoy el núcleo con lo pegado** *[medido con `fake-agent`, a través de ConPTY]*. Si el programa pide el pegado entre corchetes (`?2004`), le llega entre `ESC[200~` y `ESC[201~`, con sus saltos de línea. Si no, cada salto de línea le llega como Intro. En los dos casos cambia por espacios los caracteres de control que se han probado (Escape, Ctrl+C y Supr) y deja el tabulador, así que un texto no puede cerrar los corchetes por su cuenta ni mandar un Ctrl+C.
- **PSReadLine no pide los corchetes, y pegar varias líneas ejecuta todas menos la última** *[medido con PowerShell 7]*. No hay ningún aviso: es lo primero que hay que preguntar.
- **La vista cambia `\r\n` por `\n`** antes de mandarlo. GPUI ya lo hace en Windows y en Wayland (`gpui_windows/src/clipboard.rs:238`, `gpui_linux/src/linux/wayland/clipboard.rs:116`), pero no en X11 ni en macOS, y el núcleo, sin corchetes, convierte ese par en dos Intros *[medido]*. El arreglo de verdad es en `tg-vt-ghostty`, que es otro crate.

### 27. El foco, los enlaces y el puntero

- **El aviso de foco** (`?1004`) se manda cuando cambia si el terminal lo tiene, por la vista o por la ventana, y nunca dos iguales seguidos. **Cuando el programa lo pide se le dice cómo está**: si no, uno que arranca con el foco puesto no lo sabría hasta perderlo. ConPTY lo pide él desde el principio *[medido]*, así que en Windows cada terminal recibe estos avisos, y no significa que el programa los use.
- **Los enlaces OSC 8** se ven con Ctrl, o Cmd en macOS, y el puntero encima: subrayado entero, también en varias filas, la mano, y la dirección en una etiqueta abajo, o arriba si taparía el enlace. AltGr no cuenta como Ctrl. Si el programa tiene el ratón, hace falta también Mayús.
- **Se abre al soltar**, si es la misma dirección en la que se pulsó.
- **Solo `http`, `https` y `mailto`.** Otro esquema no se subraya ni se abre, y tampoco una dirección con espacios, caracteres de control o barras invertidas, ni una web sin servidor.
- **La etiqueta enseña lo que se abre, no lo que dice el programa.** Todo lo que no es ASCII va con `%`, para que una letra de otro alfabeto no se haga pasar por otra. Lo que va delante de una `@` en el servidor se cambia por `…`: `https://banco.es@otro.es` se ve como `https://…@otro.es`.
- **De un servidor se ve siempre el final**, que es lo que dice de quién es. La etiqueta tiene dos filas como mucho: en la primera va el sitio, hasta el puerto, y si no cabe se corta por el principio; lo demás va detrás, o debajo si no cabe, y se corta por el final. Un puerto de más de cinco cifras no se abre: con ceros delante taparía el servidor.
- **El puntero** es el de texto encima de la rejilla, la flecha si el ratón es del programa o está en la barra, y la mano en un enlace. No cambia al pulsar Mayús, aunque entonces el ratón sea de la vista: se repintaría con cada mayúscula que se escribe.

### 28. Lo que cuesta

*[Medido, en tests, contando renders]*:

- Mover el ratón por las 120 celdas de una rejilla, con el programa pidiendo cada movimiento: **ninguno**. Con la rueda o con un clic que no selecciona, ninguno.
- Arrastrar: **uno por fotograma** aunque lleguen 19 movimientos, y ninguno por dentro de la misma celda.
- Entrar en un enlace con Ctrl, uno, y salir, otro. La barra, igual.

### 29. Límites, y lo que queda fuera

**Fuera de este cambio**, y no lo hace nada todavía: soltar archivos encima del terminal, seleccionar un rectángulo, buscar, la selección primaria de Linux (y pegar con el botón central), el menú del botón derecho, las direcciones que no son OSC 8 y seleccionar con el teclado.

**Límites**:

- **Dos y tres clics** llegan hasta donde se ve: si una línea partida sigue por encima o por debajo de la vista, falta ese trozo. Se puede alargar con Mayús o arrastrando.
- **Dos trozos seguidos con la misma dirección se toman por un solo enlace** si entre ellos no hay más que blancos o rayas. El núcleo no da el identificador (`id=`) con el que un programa los distingue.
- **Ctrl pulsado sin el foco en el terminal** no se nota hasta que se mueve el ratón.
- **La rueda va de línea en línea**, también con un panel táctil: el núcleo no sabe de medias líneas.
- **Con otro ajuste de líneas por muesca**, un programa puede recibir más de un aviso por cada una (con diez líneas, tres), y con una rueda fina, menos (con una línea, uno cada tres muescas). GPUI no da ese ajuste.
- **Una rueda fina que dé tres trozos por muesca** da líneas justas, que no se distinguen de una muesca con el ajuste en una línea: un programa recibe tres avisos en vez de uno.
- **Con el mismo terminal en dos vistas a la vez**, cada una avisa del foco por su cuenta: al pasar de una a otra, el programa puede acabar creyendo que no lo tiene, según cuál lo diga la última. Y un error de lectura no dice de qué vista era, así que anula la copia más antigua de las dos. P23 no debe poner dos vistas del mismo terminal sin repartir antes esas dos cosas.
- **Si la vista se destruye con un botón pulsado**, en vez de esconderse, nadie lo suelta. P23 tiene que guardarla mientras su terminal siga vivo.
- **La etiqueta, en un terminal de menos de unas 20 columnas**, puede no tener sitio ni para el dominio. Se ve el final.
- **En macOS**, GPUI da el giro de una rueda como lo cuenta el sistema, con su aceleración (`gpui_macos/src/events.rs:276-285`). Una muesca lenta puede ser menos de una línea *[de memoria, sin comprobar]*, y entonces a un programa no le llega un aviso por cada una.
- **Lo que los tests de GPUI no dejan ver**: qué puntero se pone de verdad, que el ratón salga de la ventana, y el aviso de foco al minimizar, cuando la ventana deja de pintarse. El código está, y quitarlo no hace fallar nada.

### 30. Los tests

- **De 130 a 217 en `check`**, y el doctest. Las cuentas, en tablas, en cada módulo; lo que hace la vista, con el ratón simulado de GPUI.
- **De punta a punta, sin ventana** (`src/programa.rs`): del ratón de GPUI, por la vista, el núcleo y el terminal del sistema, hasta `fake-agent`, que dice lo que recibe. En uno se escriben 40 líneas en 10 filas, se sube con la rueda, se selecciona lo que ya no se veía, se copia, se compara y se pega; después acaba el programa y se vuelve a subir, a seleccionar y a copiar. En otro, tres flechas en la pantalla alternativa y, con el modo 1006, un clic, soltarlo en otra celda y una muesca, byte a byte. El tercero es el del pegado. El de PSReadLine pega ahora dos líneas.
- **Lo que comparten esos y el de PSReadLine** está en `src/live.rs`: la carpeta de un usuario que no existe, con todo dentro de una temporal que se borra, y una vista con un programa de verdad. En Windows cargan el par de ConPTY; `AGENTS.md` dice que lo hace un test de este crate, y ahora son cuatro.
- *[medido]*: los cuatro de punta a punta, 20 veces seguidas, bien siempre; y diez copias a la vez, 40 bien, el más lento en 1,27 s. Al principio dejaban en la carpeta temporal la del guion, vacía: se soltaba antes que el programa que estaba en ella. Corregido y repetido: 10 seguidas y diez a la vez, y no queda ninguna.
- **Cambios a propósito, en una copia**: unos 160 distintos, de uno en uno. A la primera no hacían fallar nada 48. Unos diez eran código de más, y se ha quitado: un estado para el arrastre que se corta, lo que hacía con los botones al acabar el programa, la mitad de las reglas de las celdas anchas en los enlaces y otros parecidos. Cinco son los que los tests de GPUI no dejan ver (punto 29), y alguno no cambia nada. Los demás tienen ahora su test y se han repetido. La lista entera no se repitió con el código final. Hacía falta: los tests de la vista se escribieron después que ella, y no antes.
- **En los tests, el sistema lo dice cada uno** y no la máquina: las teclas y Ctrl o Cmd cambian. Se comprobó en una copia en la que GPUI dice que es Linux y después macOS, y pasan todos *[medido, en Windows]*; no es lo mismo que ejecutarlos allí.
- **Dos fallos salieron de los de punta a punta**: un giro de rueda no pasaba de una pantalla, y perdía lo demás, y los dos Intros de `\r\n` (punto 26).

### 31. Iteraciones y preguntas

**2**: la de entregarlo y la de su revisión, que lo devolvió (punto 33). En el mensaje del commit va `Iteraciones-interfaz: 2`, si ninguna comprobación posterior lo devuelve otra vez.

Para el usuario, sin prisa; mientras, vale lo decidido:

1. **Pegar varias líneas en un shell que no pide los corchetes las ejecuta.** ¿Se avisa antes, como hace Paneflow, o se deja así?
2. **Ctrl+C con algo seleccionado copia** y quita la selección, como en Windows Terminal: contesta la primera pregunta del punto 20. ¿Está bien? ¿Y que Ctrl+V no le llegue nunca al programa en Windows?
3. **Cómo se ve lo nuevo**, que no está en `docs/identidad-visual.md`: el tirador de la barra (6 px, `border.control` y `text.tertiary`), que salga sin transición, y la etiqueta de la dirección (`surface.panel`, con borde). La selección en el modo oscuro se distingue poco por el fondo, como ya dice ese documento en su punto 4.
4. **Los signos que cortan una palabra**: ¿se quiere un ajuste?

**Lo que tiene que hacer P23**: pasarle a cada vista los `Event::TextRead` de su terminal (`text_read`) y los errores de `Request::ReadText` (`read_failed`), porque sin eso no se copia nada; y decidir si avisa cuando falla. Los nombres de las acciones, para la paleta y los atajos, son `terminal::Copy`, `terminal::CopyIfSelected` y `terminal::Paste`. `App::clear_key_bindings` quitaría también estos atajos.

### 32. Lo que hay que probar en una ventana, en P24

1. La rueda y un panel táctil en el historial, en `less`, en Vim con `mouse=a` y en Claude Code: que el paso sea el de siempre. Con Mayús y Ctrl también.
2. La barra: que aparece y se va, que se coge con facilidad con 6 px y que no estorba en la última columna, a 100 %, 125 % y 150 %.
3. Seleccionar, en los dos modos de color: arrastrando, por fuera de la ventana por arriba y por abajo, con dos y tres clics, y mientras el programa escribe.
4. Copiar y pegar con otra aplicación, en los dos sentidos, con varias líneas y con `ñ`, `€` y emoji. Pegar archivos copiados del Explorador: no tiene que hacer nada.
5. La forma del puntero, y que cambia al entrar en la barra, en un enlace y en un programa que pide el ratón.
6. Un enlace OSC 8 (`ls --hyperlink`, o Claude Code): el subrayado, la etiqueta, y que se abre el navegador.
7. Salir de la ventana con un botón pulsado, soltarlo fuera y volver. Cambiar de pestaña con un botón pulsado en Vim, soltarlo y volver. Mantener Ctrl+C con algo seleccionado y un programa en marcha: no lo interrumpe hasta soltar y volver a pulsar.
8. El aviso de foco en Vim (`:set autoread` y `FocusGained`) al cambiar de panel, de ventana y al minimizar.

### 33. Lo que corrigió la revisión

La hizo otro agente el mismo día, y lo devolvió con nueve hallazgos. Ocho eran ciertos y se han corregido, casi todos después de verlos fallar en un test; el de las dos vistas también es cierto, y queda como límite en el punto 29. Los puntos de arriba dicen ya cómo queda.

| Hallazgo | Qué pasaba | Ahora |
|---|---|---|
| Ctrl+C mantenida | La primera copiaba y sus repeticiones interrumpían el programa | Punto 26 |
| La vista escondida con un botón pulsado | El programa se quedaba con el botón pulsado, y el historial seguía moviéndose solo | Punto 22 |
| La etiqueta cortaba el servidor por el final | `https://www.banco.es.…` podía pasar por el banco | Punto 27 |
| Soltar la barra sin mover el ratón | Con el programa escribiendo, lo que se leía saltaba de sitio | Punto 22 |
| Mayús con dos y tres clics | Alargaba en vez de elegir la palabra o la línea | Punto 25 |
| Un error de lectura anulaba la copia siguiente | Se perdía el texto de la segunda | Punto 26 |
| Una rueda fina daba tres avisos por muesca | Cada trozo de una línea o más contaba como una muesca | Punto 23 |
| Dos vistas del mismo terminal | El aviso de foco depende de cuál lo diga la última | Punto 29 |
| Trozos sin test | El color y el borde de la etiqueta, los puntos suspensivos y pulsar dos veces el mismo botón | Tienen test |

Al corregirlos salieron tres parecidos, y se han corregido con ellos: soltar Mayús antes que la C repetía lo del primero; la selección se alargaba también sola al soltar sin mover; y un puerto con muchos ceros delante tapaba el servidor.

La etiqueta pasa de tres filas a dos. Con dos para lo que va detrás del servidor, si es muy largo y no tiene dónde partirse, ocupaba una sola *[medido, en un test]*, y en ella GPUI deja nada más que `…` (leído en `truncate_wrapped_line`, en su `line_wrapper.rs`).

**Cambios a propósito, en una copia** *[medido]*: 42, uno por cada trozo de lo corregido, y todos hacen fallar algún test. En la primera pasada sobrevivieron ocho: tres eran código de más, que se ha quitado; dos, partes del `truncate` de GPUI que se cubren una a otra; y las otras tres tienen ahora su caso en un test.

## Decisiones (2026-12-25), después de verlo en una ventana: la barra

Lo decidió un agente por la misma delegación del usuario. Si el usuario no está de acuerdo, se cambia.

### 34. La barra se aparta del borde del panel

Con la app de verdad y un panel a la derecha, la barra casi no se podía coger: al arrastrarla se movía el borde entre los dos paneles y el historial se quedaba donde estaba. GPUI Kit pone la zona por la que se arrastra ese borde encima de los dos, con 4 px dentro de cada uno (`HANDLE_PADDING`, en `gpui-base` 0.12.0, `src/resizable/resize_handle.rs:12`), y no deja cambiarla. El tirador, de 6 px, iba en medio del margen de 8, así que más de la mitad quedaba debajo.

Ahora el tirador acaba donde empieza esa zona, y para eso se mete 2 px en la última columna, que casi nunca llega al final de su celda; solo se pinta con la vista subida o con el puntero en la barra. Se coge por todo él y también por los 4 px de su derecha, que es donde queda el puntero al llevarlo al borde de la pantalla con la ventana a pantalla completa. Con otro panel al lado, esos 4 px son del borde.

El margen del terminal sigue siendo el de `docs/identidad-visual.md`, 8 px. Ensancharlo solo por la derecha también valía, y quitaba media columna de media a todos los terminales.

Lo prueban `por_donde_se_coge_la_barra`, en este crate, y `la_barra_se_coge_junto_al_borde`, en `tg-shell`, con los dos paneles y el borde de verdad: sin el cambio, falla.
