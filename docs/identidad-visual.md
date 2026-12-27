# Identidad visual

Dirección fijada por el usuario el 2026-12-02. Vale para todo lo que se escriba en `crates/ui/*`. Este documento existe para que las primeras vistas nazcan ya con esta identidad y no con el tema por defecto de GPUI Kit. La primera es la del terminal, del 2026-12-25 (`crates/ui/tg-terminal-view`, nota 0012), y todavía no se ha visto en una ventana.

Hay dos clases de contenido y conviene no mezclarlas: lo que el usuario ha decidido, que es firme, y lo que está por decidir, que nadie debe inventar por su cuenta.

## Lo decidido

Lo que fijó el usuario:

- **Colores:** negro, o blanco en el modo claro, beige y granate.
- **Carácter:** suave y minimalista, y a la vez estético y animado, con animaciones limpias que lleven la vista a lo que importa.
- **Tonos:** elegidos el 2026-12-02 sobre una vista previa de tres familias (A, B y C): la variante A, con el beige de la B y un granate más oscuro que el de la A. Después eligió el grado del granate, el paso 3, y descartó por brillo el modo claro que se le enseñó. De las tres bases menos brillantes que se le propusieron eligió la segunda, "Claro 2". También aceptó el segundo granate, más claro, que se le propuso para las líneas finas del modo oscuro. Los valores están en "Tonos".
- **Referencias:** el proyecto toma como ejemplo otro terminal hecho en Rust, visto en dos capturas: su ventana principal y su panel de consumo. Son ejemplos del tipo de producto, no un aspecto que copiar: Termigod lleva su propia identidad.

## Qué se toma de las referencias

Las dos capturas se vieron el 2026-12-02. De ninguna se toman los colores, la tipografía ni los iconos.

### La ventana principal

Se toma la estructura:

- Una barra lateral con las sesiones agrupadas por proyecto. Cada sesión muestra su agente, su estado en una línea y el tiempo.
- Filtros encima de la lista: todas, esperando, trabajando. **No están** desde el 2026-12-27: en su lugar hay un contador de las que esperan respuesta. Es una propuesta de un agente (nota 0017, punto 9).
- Una pestaña por sesión, con el icono de su agente, y paneles divididos.
- Una barra de estado mínima abajo, con el modo y el consumo.
- Un marco casi invisible: manda el contenido.

Es la misma forma en la que convergen las herramientas estudiadas en `docs/plan.md` (sección "ADE y experiencia de usuario").

### El panel de consumo

Una pantalla aparte, que se cierra con Esc, con el uso de los agentes en un periodo:

- Un selector de periodo: 7, 30 o 90 días, o todo.
- Cuatro cifras grandes, cada una con su tendencia y una gráfica mínima debajo: tokens de entrada, tokens de salida, tareas y horas de agente.
- Los tokens por día, en barras, con la entrada hacia arriba y la salida hacia abajo.
- Un mapa de calor de cuándo trabajan los agentes, por día de la semana y hora.
- El reparto por modelo y por agente, en dos listas con una barra por fila. Al pulsar un agente, todo el panel se filtra por él.

En el plan esto es la "vista de consumo" del hito 6. Con qué tipo le llegan los datos se decide en ese hito: el evento `Usage` de `AgentSession`, que era por donde le iban a llegar, ya no está en el plan desde el 2026-12-26 (nota 0015, punto 1). Dos cosas quedaban abiertas en "Por decidir": de dónde salen los datos con los agentes que corren como TUI en el terminal, y con qué colores se pintan las gráficas. Las decidió un agente el 2026-12-18, por delegación del usuario: ver "Decisiones (2026-12-18)", puntos 9 y 10.

## Cómo se reparten los tres colores

Propuesta de quien escribió este documento. La confirmó un agente el 2026-12-18, por delegación del usuario, con las reglas de "Decisiones (2026-12-18)", punto 1; el usuario puede cambiarla:

| Color | Papel |
|---|---|
| Negro | La base del modo oscuro: fondo de la ventana y de los paneles |
| Beige | En el modo oscuro, el texto y las superficies suaves: tarjetas, separadores, fila bajo el cursor. En el modo claro, la base y los paneles, con el texto casi negro |
| Granate | El único acento: selección, elemento activo y aviso de que una sesión necesita respuesta |

El blanco, que el usuario nombró al principio para el modo claro, quedó fuera cuando descartó por brillo el modo claro de base blanca y eligió una base beige; ver "Tonos".

Dos consecuencias de tener un solo acento:

- **Los estados de una sesión no se pueden distinguir solo por el color.** El plan define cinco: trabajando, necesita respuesta, lista para revisar, inactiva y terminada. Hay que separarlos también por forma, por texto o por movimiento. Además, así los distingue quien no ve bien los colores.
- **El contenido del terminal tiene su propia paleta.** Un terminal necesita los 16 colores ANSI, y un diff necesita verde y rojo. La identidad gobierna el marco de la app; la paleta ANSI y el resaltado de sintaxis se ajustan para que convivan con ella, y no se reducen a tres colores.

## Tonos

El contraste es la razón de WCAG entre dos colores, calculada el 2026-12-02. Para texto normal se pide 4,5 como mínimo; para elementos que no son texto (un anillo, un borde de foco, un icono), 3.

### Beige: decidido

En el modo oscuro, el beige es el de la variante B y es el color del texto. En el modo claro no sirve de texto, porque no contrasta con un fondo claro, y pasa a ser el color de la base y de los paneles.

| Papel | Modo oscuro | Modo claro |
|---|---|---|
| Base | `#0A0909` | `#E6DCC8` |
| Panel | `#121010` | `#DCD1BA` |
| Fila bajo el cursor | `#1C1918` | `#D1C5AC` |
| Borde | `#2C2725` | `#BFB299` |
| Texto | `#EFE7D8` | `#1B1716` |
| Texto secundario | `#ADA596` | `#4A433A` |
| Texto terciario | `#8D877B` | `#564E44` |

Contraste del texto sobre la base, el panel y la fila bajo el cursor, en ese orden:

| Texto | Modo oscuro | Modo claro |
|---|---|---|
| Principal | 16,19 · 15,44 · 14,22 | 13,07 · 11,75 · 10,41 |
| Secundario | 8,14 · 7,77 · 7,16 | 7,16 · 6,44 · 5,70 |
| Terciario | 5,57 · 5,31 · 4,90 | 6,01 · 5,40 · 4,79 |

De esta tabla, el usuario eligió el beige del modo oscuro y la base del modo claro. Los negros de base, los bordes, los paneles y los textos del modo claro venían en las vistas previas y no los ha objetado, pero no los eligió uno a uno. Un agente los dio por buenos el 2026-12-18, por delegación del usuario: ver "Decisiones (2026-12-18)", punto 2.

### Modo claro: cómo se llegó a esa base

El primer modo claro que vio el usuario tenía la base blanca, y lo descartó por brillo. Se le enseñaron tres bases beige en lugar de la blanca, cada una menos luminosa que la anterior, y eligió la segunda, "Claro 2". El brillo es la luminancia relativa de la base; el blanco es el 100 %.

| Candidato | Brillo | Base | Panel | Fila bajo el cursor | Borde | Texto secundario | Texto terciario |
|---|---|---|---|---|---|---|---|
| Blanco, descartado | 100 % | `#FFFFFF` | `#FAF6EE` | `#F1EADC` | `#E0D7C6` | `#5F574C` | `#665E52` |
| Claro 1, marfil | 83 % | `#F1EADC` | `#E9E0CF` | `#DFD5C1` | `#CFC3AC` | `#544C42` | `#5F574C` |
| **Claro 2, arena: el elegido** | 72 % | `#E6DCC8` | `#DCD1BA` | `#D1C5AC` | `#BFB299` | `#4A433A` | `#564E44` |
| Claro 3, tostado | 62 % | `#D9CDB6` | `#CEC1A8` | `#C2B499` | `#AFA085` | `#4A433A` | `#564E44` |

El texto principal es `#1B1716` en los tres. Contraste sobre la base, el panel y la fila bajo el cursor, en ese orden:

| Candidato | Principal | Secundario | Terciario | Granate `#43141B` |
|---|---|---|---|---|
| Claro 1 | 14,86 · 13,57 · 12,22 | 7,05 · 6,44 · 5,79 | 5,94 · 5,43 · 4,88 | 12,95 · 11,83 · 10,65 |
| Claro 2 | 13,07 · 11,75 · 10,41 | 7,16 · 6,44 · 5,70 | 6,01 · 5,40 · 4,79 | 11,40 · 10,24 · 9,08 |
| Claro 3 | 11,31 · 10,01 · 8,71 | 6,20 · 5,48 · 4,77 | 5,20 · 4,60 · 4,00 | 9,86 · 8,72 · 7,59 |

Cuanto más oscura es la base, menos sitio queda entre el texto principal y el terciario. En el claro 3 el terciario baja de 4,5 sobre la fila bajo el cursor.

Con esta elección, la base del modo claro es beige y el blanco no se usa.

### Granate: decidido

El usuario pidió el granate de la variante A (`#7B1E2E`), más oscuro. Se le enseñaron tres pasos que conservan el matiz de A y bajan la luminosidad, y eligió el más oscuro: **paso 3, `#43141B`**.

| Candidato | Tono | Contra la base negra | Contra el panel oscuro | Beige encima | Sobre blanco |
|---|---|---|---|---|---|
| A tal cual | `#7B1E2E` | 1,96 | 1,87 | 8,27 | 10,16 |
| Paso 1 | `#661A26` | 1,65 | 1,57 | 9,82 | 12,06 |
| Paso 2 | `#551621` | 1,44 | 1,38 | 11,22 | 13,79 |
| Paso 3 | `#43141B` | 1,28 | 1,22 | 12,62 | 15,50 |

Lo que se sigue de esas cifras:

- **En el modo oscuro, un relleno granate apenas se distingue del negro**, y menos cuanto más oscuro. Sirve de fondo para texto beige, que encima se lee de sobra, pero no basta para marcar por sí solo qué fila está seleccionada. La selección necesita además otra señal: en la vista previa, una barra fina a la izquierda.
- **Hace falta un segundo granate, más claro, para lo fino del modo oscuro**: anillos, bordes de foco, el subrayado de la pestaña activa, iconos. Es `#B8405A`, con contraste 3,71 sobre la base, 3,54 sobre el panel y 3,26 sobre la fila bajo el cursor. Llega a 3 y no a 4,5: vale para elementos que no son texto, no para texto. En el modo oscuro, el texto que acompaña a un aviso va en beige.
- **En el modo claro basta un granate**: el del relleno sirve también de línea y de texto.

Con el paso 3 esto pesa más que con los otros candidatos: el relleno da 1,28 contra la base negra, 1,22 contra el panel y 1,13 contra la fila bajo el cursor. En el modo oscuro el relleno es un matiz, no una señal. El granate de línea sobre ese relleno da 2,89, así que un anillo de aviso encima de una fila seleccionada casi no se ve: esa combinación necesita otra señal.

El granate de línea lo propuso quien escribió este documento. El usuario lo vio en las vistas previas y lo aceptó el 2026-12-02.

## Movimiento

Principios:

- Se anima lo que cambia: abrir o cerrar un panel, cambiar de sesión, mover la selección, la llegada de un aviso. Transiciones cortas y con curva, no lineales.
- El contenido del terminal no se anima. El texto aparece en cuanto llega: el plan mide el tiempo de tecla a píxel.
- Nada se mueve por adorno cuando no pasa nada.

Límites que ya existen:

- **Sin repintados en reposo.** Lo pide el presupuesto de rendimiento de `docs/plan.md`, y el prototipo S1 midió cero repintados en 60 s con la app quieta. Una animación que se repite sin fin, como un pulso en la sesión que espera respuesta, rompe ese límite. Si se quiere, hay que decidirlo sabiendo lo que cuesta. GPUI permite limitar los fotogramas por segundo de una animación (`Animation::with_max_fps`).
- **Movimiento reducido.** GPUI tiene un ajuste, `App::reduce_motion`, y las animaciones hechas con `with_animation` lo respetan solas: se pintan en su estado final, sin animar.

## Con qué se hace

Leído en `reference/` en GPUI Kit 0.11.0 y Zed `f126950`, los commits fijados hasta el 2026-12-04; antes de usarlo, vuelve a leerlo en los que fija hoy `docs/reference-pins.md`. Nada de esto se ha escrito ni probado todavía en el proyecto.

- **Animaciones de GPUI:** `reference/zed/crates/gpui/src/elements/animation.rs`. Una `Animation` tiene duración, curva y repetición, y se aplica a un elemento con `with_animation`. El mismo archivo trae curvas (`ease_in_out`, `ease_out_quint`, `bounce`) y animaciones de muelle.
- **Tema de GPUI Kit:** `reference/gpui-kit/crates/component/src/theme/`. Los colores son tokens con significado (fondo, borde, acento) y se definen en un archivo JSON por tema; hay 21 de ejemplo en `reference/gpui-kit/themes/`. El movimiento tiene sus propios tokens en `motion.rs`: tres duraciones (120, 180 y 280 ms por defecto), una curva para entrar, otra para salir y otra para mover.
- **Dónde va lo nuestro:** un tema propio, claro y oscuro, y unos tokens de movimiento propios, en el crate `tg-ui`.
- **Por leer antes de diseñar la primera vista:** las guías de diseño de GPUI Kit, `reference/gpui-kit/website/docs/design-guides.md`.

## Por decidir

Hasta el 2026-12-18 nada de esto estaba fijado. Ese día lo decidió todo un agente, por delegación del usuario: cada punto remite a su apartado de "Decisiones (2026-12-18)", al final. El usuario puede cambiar cualquiera; lo nuevo que no esté ahí se sigue proponiendo y preguntando.

- La tipografía de la interfaz y la fuente monoespaciada del terminal y del editor. Decidido el 2026-12-18: punto 3.
- La paleta ANSI del terminal y los colores del resaltado de sintaxis. Decidido el 2026-12-18: punto 4.
- Las duraciones y las curvas del movimiento. Decidido el 2026-12-18: punto 5.
- Si algo se mueve en reposo, y con qué límite. Decidido el 2026-12-18: punto 6.
- Cómo se distinguen los cinco estados de una sesión. Decidido el 2026-12-18: punto 7.
- Iconos, radios de las esquinas y densidad. Decidido el 2026-12-18: punto 8.
- Los colores de las gráficas del panel de consumo. Con un solo acento, lo natural es una escala de un solo tono, del beige al granate; no se ha probado. Decidido el 2026-12-18: punto 9.
- De dónde salen los datos de consumo de un agente que corre como TUI en el terminal. No se sabe cómo lo hace la referencia. Sea cual sea la fuente, vale la regla de `AGENTS.md`: nunca se leen los archivos de credenciales de un CLI. Decidido el 2026-12-18: punto 10.

## Reglas para quien escriba una vista

- Los colores, las duraciones y las curvas salen de los tokens del tema. En el código de una vista no hay colores ni tiempos escritos a mano.
- El tema por defecto de GPUI Kit vale para un prototipo en `spikes/`. No vale para `crates/ui/*`.
- Toda vista se comprueba en el modo claro y en el oscuro.
- Lo que este documento da como propuesta o como "por decidir" no es una decisión. Lo que decidió un agente por delegación del usuario, en "Decisiones (2026-12-18)", sí vale como decisión mientras el usuario no lo cambie.

## Decisiones (2026-12-18)

Por delegación del usuario, un agente decidió los diez puntos que siguen: la propuesta de "Cómo se reparten los tres colores", los tonos que el usuario no eligió uno a uno ("Beige: decidido") y los ocho de "Por decidir". Son decisiones de un agente, no del usuario: el usuario puede cambiar cualquiera, y quien escriba una vista las sigue mientras no lo haga. No tocan nada de lo que el usuario fijó: los tres colores, el granate `#43141B`, la base clara `#E6DCC8` sin blanco, el granate de línea `#B8405A`, el carácter y los principios de "Movimiento".

**Cómo se midió.** El contraste es la razón de WCAG 2.x, (L1 + 0,05) / (L2 + 0,05), con la luminancia relativa de sRGB, calculada el 2026-12-18 y redondeada a dos decimales. Ninguna cifra dada como aprobada queda por debajo de su mínimo antes de redondear. Mínimos: 4,5 para texto normal; 3 para texto grande y para lo que no es texto (iconos, anillos, barras, bordes de controles, marcas de gráficas). La separación para daltonismo es la distancia en OKLab, por 100, tras simular protanopía y deuteranopía con el modelo de Machado, Oliveira y Fernandes (2009) a severidad 1; en las gráficas se pidió 8 como objetivo entre colores vecinos y 15 con visión normal. Los scripts del cálculo no están en el repositorio: cualquier calculadora de contraste WCAG da lo mismo con los hex de las tablas. El mismo día, una revisión volvió a calcular todas las cifras de esta sección con un cálculo propio, independiente del primero, y coinciden; buscó además pares que la sección usa y no había calculado, y los que encontró están en su punto.

### 1. Reparto de los colores (`VI-reparto-colores`)

Se confirma la tabla de "Cómo se reparten los tres colores" tal como está: el negro es la base del modo oscuro; el beige, el texto del oscuro y la base del claro; el granate, el único acento. Se concreta así:

- **Selección con foco.** En el modo oscuro, relleno granate `#43141B` y una barra de 2 px en el borde de entrada (a la izquierda) con el granate de línea `#B8405A`: el relleno solo da 1,28 contra la base, y la señal es la barra. La barra va en el borde exterior de la fila, pegada al panel de la lista: contra el panel da 3,54, y contra el relleno que tiene al lado, 2,89. En el modo claro, relleno granate con el texto en beige `#E6DCC8`, sin barra: el relleno ya da 11,40 contra la base.
- **Selección sin foco** (la lista no tiene el foco del teclado): el fondo de la fila bajo el cursor y la barra de 2 px en texto terciario.
- **Fila bajo el cursor:** solo su fondo, sin barra.
- **Encima del relleno granate** van el texto principal y el secundario de la tabla de tokens, y los iconos en el color del texto principal. El terciario no: en el modo oscuro da 4,34.
- **Foco del teclado:** anillo de 2 px, separado 1 px del control, en el granate de línea en el oscuro y en el granate en el claro.
- **Borde de un control** (un campo de texto, una casilla): un gris propio, `border.control`. El borde de "Tonos" (`#2C2725` y `#BFB299`, 1,35 y 1,54 contra la base) se queda para los separadores, que no identifican ningún control y no necesitan contraste.
- **Colores de estado** (éxito, aviso, error e información): para avisos que no son de una sesión, como el resultado de una orden o un fallo al guardar. Son los colores normales de la paleta ANSI (punto 4). Van siempre con icono y texto, y no hacen de acento ni de serie en una gráfica.

Tokens nuevos. Los nombres son los que tendrán en el tema de `tg-ui`:

| Token | Papel | Oscuro | Claro |
|---|---|---|---|
| `accent.fill` | Relleno de la selección con foco | `#43141B` | `#43141B` |
| `accent.line` | Barra de la selección con foco, anillo de atención, icono de "necesita respuesta" | `#B8405A` | `#43141B` |
| `text.on_accent` | Texto principal e iconos sobre el relleno granate | `#EFE7D8` | `#E6DCC8` |
| `text.on_accent.secondary` | Texto secundario sobre el relleno granate | `#ADA596` | `#BFB09A` |
| `selection.bar.unfocused` | Barra de la selección sin foco | `#8D877B` | `#564E44` |
| `focus.ring` | Anillo de foco | `#B8405A` | `#43141B` |
| `border.control` | Borde de los controles | `#6E675C` | `#746A5B` |
| `status.success` | Éxito | `#93AA74` | `#3F5925` |
| `status.warning` | Aviso | `#CCA055` | `#6E4C0E` |
| `status.error` | Error | `#D0655B` | `#962C23` |
| `status.info` | Información | `#7B9BC0` | `#2A4E78` |

Contraste. Base, panel y fila son los de "Tonos":

| Par | Oscuro | Claro | Mínimo |
|---|---|---|---|
| Texto principal sobre el relleno granate | 12,62 | 11,40 | 4,5 |
| Texto secundario sobre el relleno granate | 6,35 | 7,30 | 4,5 |
| Texto terciario sobre el relleno granate (por eso no se usa) | 4,34 | — | 4,5 |
| Relleno granate contra la base · el panel | 1,28 · 1,22 | 11,40 · 10,24 | 3 en claro; en oscuro la señal es la barra |
| Barra de la selección con foco sobre la base · el panel | 3,71 · 3,54 | sin barra | 3 |
| Barra de la selección sin foco sobre la fila bajo el cursor | 4,90 | 4,79 | 3 |
| Anillo de foco sobre base · panel · fila | 3,71 · 3,54 · 3,26 | 11,40 · 10,24 · 9,08 | 3 |
| Borde de un control sobre base · panel · fila | 3,56 · 3,39 · 3,13 | 3,90 · 3,51 · 3,11 | 3 |
| Éxito, texto e icono, sobre base · panel · fila | 7,81 · 7,44 · 6,86 | 5,79 · 5,20 · 4,61 | 4,5 |
| Aviso, texto e icono, sobre base · panel · fila | 8,26 · 7,88 · 7,26 | 5,71 · 5,13 · 4,55 | 4,5 |
| Error, texto e icono, sobre base · panel · fila | 5,39 · 5,14 · 4,74 | 5,76 · 5,17 · 4,58 | 4,5 |
| Información, texto e icono, sobre base · panel · fila | 6,91 · 6,59 · 6,07 | 6,28 · 5,64 · 5,00 | 4,5 |

El borde de un control se calculó al principio solo sobre la base y el panel. Pero un control también queda sobre la fila bajo el cursor: un botón cuando se le pasa el ratón por encima, o una casilla dentro de una fila de una lista. Ahí el `#7D7262` de la primera versión daba 2,76 en el modo claro, y por eso el borde claro se oscureció a `#746A5B`.

### 2. Tonos que venían en las vistas previas (`VI-tonos-sin-elegir`)

Se dan por buenos, tal como están, los siete papeles de las dos columnas de "Beige: decidido": base, panel, fila bajo el cursor, borde y los tres textos. Todos los textos pasan de 4,5 sobre la base, el panel y la fila bajo el cursor. Lo más justo es el texto terciario sobre la fila bajo el cursor: 4,90 en el oscuro y 4,79 en el claro. Por eso el terciario no va nunca sobre el relleno granate (punto 1), ni se usa para nada que haya que leer para decidir.

### 3. Tipografía (`VI-tipografia`)

| Papel | Familia | Versión | Archivos | Licencia | Descarga oficial | Si no está |
|---|---|---|---|---|---|---|
| Interfaz | IBM Plex Sans | 3.006 | Regular, Italic, SemiBold y SemiBold Italic | OFL-1.1; "Plex" es nombre reservado | https://github.com/IBM/plex/releases | Segoe UI Variable y, detrás, Segoe UI |
| Terminal y editor | Lilex | 2.630 | Regular, Italic, Bold y Bold Italic | OFL-1.1, sin nombre reservado | https://github.com/mishamyrt/Lilex/releases | Cascadia Mono y, detrás, Consolas |

- **Por qué estas dos.** Son las que empaqueta Zed (`reference/zed/assets/fonts/`, cada una con su licencia al lado), así que ya se pintan con GPUI en Windows. Lilex deriva de IBM Plex Mono, y las dos familias casan. Son sobrias y legibles a 14 px: no compiten con el contenido. GPUI Kit no trae fuentes para la app: su tema usa la del sistema (`.SystemUIFont`) y, en Windows, Consolas, con Cascadia Mono y Courier New detrás (`reference/gpui-kit/crates/component/src/theme/mono_font.rs`). Las fuentes de `reference/gpui-kit/crates/story-web/fonts/` (Inter 4.000, JetBrains Mono 2.304, IBM Plex Sans y Noto Sans SC) son de su web de ejemplos.
- **La versión** es la que dice la tabla `name` de cada archivo, la última que publica cada proyecto. Se bajaron de su página oficial el 2026-12-27, y están en `crates/ui/tg-ui/assets/fonts/`, con el hash de cada archivo en `SHA256SUMS` y de dónde sale cada uno en `LEEME.md`. Un test compara esta tabla con ellos. Hasta ese día aquí ponía 3.005 y 2.601, las de los archivos de Zed en `reference/`, que son más antiguas. IBM numera la entrega y no la fuente: la 3.006 es la de `@ibm/plex-sans@1.3.6`.
- **Cómo se distribuyen.** Sin modificar, en archivos aparte junto al ejecutable, en la carpeta `fonts`, y con su `OFL.txt`, y se cargan al arrancar con `TextSystem::add_fonts` de GPUI. La OFL-1.1 permite empaquetarlas con cualquier programa, también uno GPL-3.0-or-later, siempre que no se vendan solas y sigan bajo la OFL. No se recortan: un recorte es una modificación, y una IBM Plex modificada no puede llamarse "Plex". Entran en la lista de terceros del instalador.
- **Si no cargan:** la alternativa del sistema de la tabla, en Windows; en los demás la elige GPUI Kit. Una familia se carga entera o no se carga, y lo que falle queda en `crash.log` (nota 0011, «Decisiones (2026-12-27), las fuentes»). Los caracteres que no tenga la fuente los busca GPUI en `FontFallbacks`, con Segoe UI Symbol y Segoe UI Emoji detrás; lo que falte lo resuelve Windows. **Corregido el 2026-12-25** (nota 0011, «Decisiones (2026-12-25), las familias de letra»): con ese orden ningún emoji sale de colores, porque Segoe UI Symbol también los tiene, sin color. Ese orden vale para lo que ocupa una columna en el terminal, como `✔`; para lo que ocupa dos, como `✅`, va delante Segoe UI Emoji. Y Segoe UI Variable son tres familias en Windows: la de estos tamaños se llama `Segoe UI Variable Text`. Los ideogramas japoneses sin las fuentes japonesas de Windows no se han probado (nota 0002, "IME japonés").
- **Ligaduras apagadas** en el terminal y en el editor (`FontFeatures::disable_ligatures`): Lilex las tiene, y en un terminal hacen que lo que se ve no sea lo que se escribe: con ellas, la «x» de `0x1F` sale con otro dibujo. Un ajuste las enciende en el editor.
- Los tamaños están en el punto 8.

### 4. Paleta ANSI y resaltado de sintaxis (`VI-ansi-sintaxis`)

El terminal pinta sobre la base. Los colores siguen el carácter de la identidad: cálidos y algo apagados (rojo ladrillo, verde salvia, ocre, azul polvo, malva y verde agua), sin colores puros.

| Papel | Oscuro | Claro | Contraste oscuro | Contraste claro |
|---|---|---|---|---|
| Fondo | `#0A0909` | `#E6DCC8` | — | — |
| Texto por defecto | `#EFE7D8` | `#1B1716` | 16,19 | 13,07 |
| Cursor de bloque, y carácter bajo él | `#EFE7D8`, con `#0A0909` | `#1B1716`, con `#E6DCC8` | 16,19 | 13,07 |
| Selección: fondo, y texto forzado | `#43141B`, con `#EFE7D8` | `#43141B`, con `#E6DCC8` | 12,62 | 11,40 |
| Texto atenuado (SGR 2): 66 % del color y 34 % del fondo | `#A19C92` | `#605A53` | 7,28 | 5,00 |

| Índice | Color | Oscuro | Contraste | Claro | Contraste |
|---|---|---|---|---|---|
| 0 | negro | `#36302D` | 1,53 | `#1B1716` | 13,07 |
| 1 | rojo | `#D0655B` | 5,39 | `#962C23` | 5,76 |
| 2 | verde | `#93AA74` | 7,81 | `#3F5925` | 5,79 |
| 3 | amarillo | `#CCA055` | 8,26 | `#6E4C0E` | 5,71 |
| 4 | azul | `#7B9BC0` | 6,91 | `#2A4E78` | 6,28 |
| 5 | magenta | `#C185A8` | 6,81 | `#7A3162` | 6,32 |
| 6 | cian | `#78ADA4` | 7,87 | `#1A5852` | 6,03 |
| 7 | blanco | `#CDC4B4` | 11,51 | `#4F483E` | 6,63 |
| 8 | negro brillante | `#8D877B` | 5,57 | `#645C50` | 4,84 |
| 9 | rojo brillante | `#EB8A7E` | 8,02 | `#A43426` | 4,98 |
| 10 | verde brillante | `#B4CA92` | 11,18 | `#4A6828` | 4,67 |
| 11 | amarillo brillante | `#EAC57E` | 12,11 | `#7C570F` | 4,78 |
| 12 | azul brillante | `#A3BEDD` | 10,39 | `#32609A` | 4,71 |
| 13 | magenta brillante | `#DDA6C6` | 9,80 | `#8C3E76` | 5,03 |
| 14 | cian brillante | `#9CCEC4` | 11,40 | `#1E6862` | 4,81 |
| 15 | blanco brillante | `#F6F0E4` | 17,52 | `#2E2824` | 10,68 |

- **Mínimo de 4,5 sobre el fondo** en los 16 colores de los dos modos, con una excepción: el negro (0) del modo oscuro, 1,53, que los programas usan casi siempre de fondo; el texto por defecto encima da 10,57.
- **El blanco en el modo claro.** El blanco (7) y el blanco brillante (15) del modo claro son grises oscuros, 6,63 y 10,68: los programas los usan sobre todo para texto, pensando en un fondo oscuro, y un blanco de verdad no se leería sobre el beige. El precio: un programa que pinte texto negro sobre fondo blanco se verá oscuro sobre oscuro. Lo corrige la regla siguiente.
- **Contraste mínimo al pintar.** La vista del terminal sube o baja la luminosidad del color del texto de una celda, sin cambiar su tono, hasta que da 4,5 contra el fondo de esa celda, y 3 en el texto atenuado. No toca las celdas con el texto y el fondo del mismo color (texto oculto a propósito), ni los caracteres de cajas y bloques (U+2500 a U+259F) ni los de powerline (U+E0A0 a U+E0D7), que dibujan formas. Vale también para los colores de 256 y de 24 bits que eligen los programas, como los del tema oscuro de Claude Code abierto en el modo claro de Termigod. El color corregido se calcula una vez por pareja de colores y se guarda. Un ajuste baja el mínimo o lo apaga (1).
- **Negrita** con el peso Bold de Lilex, sin pasar el color a su versión brillante.
- **Texto atenuado.** Con el texto por defecto da 7,28 y 5,00; con los colores de la paleta baja hasta 2,92 en el oscuro y 2,58 en el claro, y lo sube la regla del contraste mínimo.

Resaltado de sintaxis: un color para cada una de las 41 capturas de tree-sitter que reconoce GPUI Kit (`HIGHLIGHT_NAMES`, en `reference/gpui-kit/crates/component/src/highlighter/registry.rs`). El editor también pinta sobre la base. Pocos tonos, repetidos con intención: rosa, de la familia del granate, para las palabras clave; verde salvia para las cadenas; ocre para números y constantes; azul para los tipos; verde agua para las funciones; malva para atributos y etiquetas; terracota para etiquetas de marcado y expresiones regulares; y los grises del texto para comentarios, operadores y puntuación. "Peor" es el contraste más bajo sobre la línea activa, la selección y los cuatro fondos del diff.

| Captura | Oscuro | Claro | Estilo | Oscuro: base / peor | Claro: base / peor |
|---|---|---|---|---|---|
| `attribute` | `#C99BC0` | `#6E3566` | — | 8,46 / 5,98 | 6,53 / 5,20 |
| `boolean` | `#D4A75E` | `#6E4C0E` | — | 8,99 / 6,35 | 5,71 / 4,55 |
| `comment` | `#9A9488` | `#564E44` | cursiva | 6,60 / 4,66 | 6,01 / 4,79 |
| `comment.doc` | `#ADA596` | `#4A433A` | cursiva | 8,14 / 5,75 | 7,16 / 5,70 |
| `constant` | `#D4A75E` | `#6E4C0E` | — | 8,99 / 6,35 | 5,71 / 4,55 |
| `constructor` | `#8FAED2` | `#2A4E78` | — | 8,67 / 6,12 | 6,28 / 5,00 |
| `embedded` | `#EFE7D8` | `#1B1716` | — | 16,19 / 11,43 | 13,07 / 10,41 |
| `emphasis` | `#EFE7D8` | `#1B1716` | cursiva | 16,19 / 11,43 | 13,07 / 10,41 |
| `emphasis.strong` | `#EFE7D8` | `#1B1716` | negrita | 16,19 / 11,43 | 13,07 / 10,41 |
| `enum` | `#8FAED2` | `#2A4E78` | — | 8,67 / 6,12 | 6,28 / 5,00 |
| `function` | `#84BBB1` | `#1A5852` | — | 9,21 / 6,50 | 6,03 / 4,80 |
| `hint` | `#9A9488` | `#564E44` | — | 6,60 / 4,66 | 6,01 / 4,79 |
| `keyword` | `#D9899B` | `#8A2A44` | — | 7,58 / 5,35 | 6,19 / 4,93 |
| `label` | `#C99BC0` | `#6E3566` | — | 8,46 / 5,98 | 6,53 / 5,20 |
| `link_text` | `#8FAED2` | `#2A4E78` | subrayado | 8,67 / 6,12 | 6,28 / 5,00 |
| `link_uri` | `#84BBB1` | `#1A5852` | subrayado | 9,21 / 6,50 | 6,03 / 4,80 |
| `number` | `#D4A75E` | `#6E4C0E` | — | 8,99 / 6,35 | 5,71 / 4,55 |
| `operator` | `#ADA596` | `#4A433A` | — | 8,14 / 5,75 | 7,16 / 5,70 |
| `predictive` | `#9A9488` | `#564E44` | cursiva | 6,60 / 4,66 | 6,01 / 4,79 |
| `preproc` | `#C99BC0` | `#6E3566` | — | 8,46 / 5,98 | 6,53 / 5,20 |
| `primary` | `#EFE7D8` | `#1B1716` | — | 16,19 / 11,43 | 13,07 / 10,41 |
| `property` | `#D8CBB3` | `#3A332D` | — | 12,42 / 8,77 | 9,13 / 7,27 |
| `punctuation` | `#ADA596` | `#4A433A` | — | 8,14 / 5,75 | 7,16 / 5,70 |
| `punctuation.bracket` | `#ADA596` | `#4A433A` | — | 8,14 / 5,75 | 7,16 / 5,70 |
| `punctuation.delimiter` | `#ADA596` | `#4A433A` | — | 8,14 / 5,75 | 7,16 / 5,70 |
| `punctuation.list_marker` | `#D4A75E` | `#6E4C0E` | — | 8,99 / 6,35 | 5,71 / 4,55 |
| `punctuation.special` | `#D9899B` | `#8A2A44` | — | 7,58 / 5,35 | 6,19 / 4,93 |
| `string` | `#A3B77F` | `#3F5925` | — | 9,13 / 6,45 | 5,79 / 4,61 |
| `string.escape` | `#84BBB1` | `#1A5852` | — | 9,21 / 6,50 | 6,03 / 4,80 |
| `string.regex` | `#E0937F` | `#8A3221` | — | 8,19 / 5,79 | 6,03 / 4,80 |
| `string.special` | `#E0937F` | `#8A3221` | — | 8,19 / 5,79 | 6,03 / 4,80 |
| `string.special.symbol` | `#A3B77F` | `#3F5925` | — | 9,13 / 6,45 | 5,79 / 4,61 |
| `tag` | `#E0937F` | `#8A3221` | — | 8,19 / 5,79 | 6,03 / 4,80 |
| `tag.doctype` | `#C99BC0` | `#6E3566` | — | 8,46 / 5,98 | 6,53 / 5,20 |
| `text.code.span` | `#A3B77F` | `#3F5925` | — | 9,13 / 6,45 | 5,79 / 4,61 |
| `text.literal` | `#A3B77F` | `#3F5925` | — | 9,13 / 6,45 | 5,79 / 4,61 |
| `title` | `#EFE7D8` | `#1B1716` | negrita | 16,19 / 11,43 | 13,07 / 10,41 |
| `type` | `#8FAED2` | `#2A4E78` | — | 8,67 / 6,12 | 6,28 / 5,00 |
| `variable` | `#EFE7D8` | `#1B1716` | — | 16,19 / 11,43 | 13,07 / 10,41 |
| `variable.special` | `#D9899B` | `#8A2A44` | cursiva | 7,58 / 5,35 | 6,19 / 4,93 |
| `variant` | `#8FAED2` | `#2A4E78` | — | 8,67 / 6,12 | 6,28 / 5,00 |

Fondos y marcas del editor y del diff:

| Token | Oscuro | Claro | Contraste del texto principal encima, oscuro · claro |
|---|---|---|---|
| Línea activa | `#1C1918` | `#D1C5AC` | 14,22 · 10,41 |
| Selección | `#43141B` | `#D6C8B7` | 12,62 · 10,84 |
| Línea añadida | `#18251A` | `#D6D9B6` | 12,96 · 12,25 |
| Línea quitada | `#2B1517` | `#E8CBBB` | 13,98 · 11,60 |
| Palabra añadida | `#1F3019` | `#CDD3A9` | 11,43 · 11,42 |
| Palabra quitada | `#3A1B1A` | `#E4C0AF` | 12,65 · 10,55 |
| Marca de añadido en el margen | `#93AA74` | `#3F5925` | sobre la base: 7,81 · 5,79 |
| Marca de quitado en el margen | `#D0655B` | `#962C23` | sobre la base: 5,39 · 5,76 |
| Marca de cambiado en el margen | `#CCA055` | `#6E4C0E` | sobre la base: 8,26 · 5,71 |

En el diff, además del color, el margen lleva `+` en las líneas añadidas y `-` en las quitadas, para quien no distinga el verde del rojo. La selección del editor es más suave que la de las listas en el modo claro (`#D6C8B7`): con el relleno granate entero no se leerían los colores de la sintaxis.

**La selección se distingue poco por su fondo.** Ninguna selección del terminal ni del editor llega a 3 contra lo que la rodea, salvo la del terminal en el modo claro:

- En el modo oscuro, el relleno granate da 1,28 contra la base, en el terminal y en el editor, y 1,13 contra la línea activa del editor.
- En el modo claro, la selección del editor da 1,21 contra la base y 1,04 contra la línea activa.
- En el terminal del modo oscuro, el texto forzado es el mismo beige del texto por defecto. Un texto sin color, al seleccionarlo, solo cambia de fondo, y ese cambio da 1,28.

En el editor no hay arreglo con un fondo: ninguno llega a 3 contra la base y deja a la vez los colores de la sintaxis en 4,5. En el terminal oscuro sí cabe, porque el texto se fuerza: un granate medio de luminancia relativa entre 0,11 y 0,14, como `#A83B56`, da 3,24 contra la base y 4,99 con el texto beige encima. No se elige aquí, porque es mucho más llamativo que el relleno de las listas: lo decide el usuario (ver "Lo que conviene que mire el usuario"). Lo que sí se fija: mientras haya una selección, la línea activa no se resalta, para que la selección no se pierda contra ella.

### 5. Duraciones y curvas (`VI-movimiento-duraciones`)

Se usan las duraciones y las curvas de GPUI Kit (`reference/gpui-kit/crates/component/src/theme/motion.rs`), para que sus componentes y los nuestros vayan al mismo ritmo, y se añaden las que el kit no tiene. Se escriben una vez, en el tema de `tg-ui`: como `MotionTokens` de GPUI Kit y como constantes para las animaciones propias.

| Token | Valor | Uso |
|---|---|---|
| `duration.instant` | 0 ms | Lo que no se anima: el texto y el cursor del terminal y del editor, y el contenido al cambiar de sesión |
| `duration.fast` | 120 ms | Pasar el ratón, pulsar, aparecer un tooltip, cerrar menús |
| `duration.normal` | 180 ms | Mover la selección, el subrayado de la pestaña activa, abrir menús y desplegables, la llegada de una notificación |
| `duration.slow` | 280 ms | Abrir y cerrar paneles del dock, diálogos, el panel de consumo |
| `duration.attention` | 1.200 ms, dos pulsos de 600 ms | El anillo que aparece cuando una sesión pasa a "necesita respuesta" |
| `step.working` | 500 ms por paso, ciclos de tres pasos | El indicador de "trabajando" (punto 7) |
| `delay.tooltip` | 500 ms | Espera antes de mostrar un tooltip |
| `blink.interval` | 500 ms, el de GPUI Kit. El de Windows (`GetCaretBlinkTime`) no se lee: ver "Revisión del hito 0 (2026-12-18)" | Fase del parpadeo del cursor |
| `blink.idle_timeout` | 5.000 ms | El cursor deja de parpadear, visible, tras 5 s sin teclear ni moverlo |
| `distance.short` | 4 px | Desplazamiento de entrada de menús y tooltips |
| `distance.medium` | 8 px | Desplazamiento de entrada de notificaciones y paneles |

| Token | Curva | Uso |
|---|---|---|
| `easing.enter` | `cubic-bezier(0.16, 1, 0.3, 1)` | Lo que aparece: sale rápido y frena al llegar |
| `easing.exit` | `cubic-bezier(0.4, 0, 1, 1)` | Lo que se va: acelera al irse |
| `easing.move` | `cubic-bezier(0.2, 0, 0, 1)` | Lo que cambia de sitio, de tamaño o de color |
| `easing.attention` | `cubic-bezier(0.37, 0, 0.63, 1)` | El pulso del anillo de atención |

- **Las salidas duran un escalón menos** que su entrada: de 280 a 180 ms, de 180 a 120 ms, y 120 se queda en 120.
- **Sin rebotes** ni curvas que pasen del destino: nada de `bounce`. Los muelles que usen los componentes de GPUI Kit van con amortiguamiento 1 (el `spring_move` del kit trae 0,85, que se pasa un poco).
- **Ninguna animación cambia en cada fotograma el tamaño de un terminal.** Al abrir un panel se desliza su contenido, y el terminal se redimensiona una sola vez, al acabar; si no, ConPTY recibiría un cambio de tamaño por fotograma.
- **Cambiar de sesión no funde el terminal.** El contenido cambia al instante, porque el plan mide de tecla a píxel; se anima la selección de la barra lateral y el subrayado de la pestaña.
- **Movimiento reducido.** GPUI no lee el ajuste de Windows: `App::reduce_motion` solo cambia si alguien lo pone, y Zed lo pone con un ajuste propio (`reference/zed/crates/zed/src/zed.rs`). GPUI Kit 0.12.0 sí lo pone: `gpui_component::init` llama a `gpui_base::init`, que lee "Efectos de animación" de Windows (Configuración > Accesibilidad > Efectos visuales) con `SPI_GETCLIENTAREAANIMATION` una vez, al arrancar (`reference/gpui-kit/crates/base/src/reduce_motion.rs`). Termigod tendrá el ajuste `motion`, con tres valores: `system`, el de serie, `reduced` y `full`. Con `system` vale lo que leyó GPUI Kit al arrancar, sin código propio ni `unsafe`. Volver a leerlo cuando una ventana pasa a primer plano pide `gpui_base::apply_system_reduce_motion`, que `gpui-component` no reexporta: haría falta fijar `gpui-base` como quinto crate de GPUI, y al escribir el tema se decidió que no (nota 0011). Con `reduced` y `full` llama a `App::set_reduce_motion`; desde esa llamada el valor es de la app y GPUI Kit no lo pisa, salvo en Linux con `full`, si el sistema pide después movimiento reducido (nota 0011, "Decisiones (2026-12-25), el tema y el contraste", punto 2). Con el movimiento reducido nada se anima: lo que se anima con `with_animation` de GPUI se pinta quieto, en su estado final si es de una vez y en el inicial si se repite (`reference/zed/crates/gpui/src/elements/animation.rs`), y lo que se anime de otra forma mira `cx.reduce_motion()`. El anillo de atención aparece fijo, el indicador de "trabajando" queda quieto y el cursor no parpadea.

### 6. Movimiento en reposo (`VI-movimiento-en-reposo`)

Nada se mueve en reposo. La app está en reposo cuando lleva 5 s sin entrada del usuario, sin salida de ningún PTY, sin eventos del núcleo y sin ninguna sesión en "trabajando".

| Situación | Límite | Cómo se comprueba |
|---|---|---|
| En reposo | 0 renders de ventana. La CPU, con los topes de la nota 0002 ("Decisiones (2026-12-17)"): como mucho el 2,5 % de un núcleo a 240 Hz y el 1 % a 60 Hz | Como en S1: el registro de renders de la app y `spikes/s1-gpui-kit/tools/reposo.ps1`, al menos ocho ventanas de 10 s tras 20 s con la app quieta |
| Tras un evento | Toda animación que dispara un evento acaba en 1,2 s o menos (la más larga es el anillo de atención). El cursor deja de parpadear a los 5 s | En el registro de renders, el último llega como mucho 5 s después del último evento |
| Con una sesión trabajando, que no es reposo | Solo se repite el indicador de "trabajando": como mucho 2 renders por segundo (un paso cada 500 ms, con un reloj para toda la app: nota 0011), solo con la ventana activa y la fila a la vista. Con la ventana sin foco o minimizada, quieto | En el registro de renders, con una sesión en "trabajando" que no escribe nada, desde el hito 2 |

- **Sin bucles.** No hay pulsos, respiraciones, giros continuos ni cursores que parpadeen sin fin. "Necesita respuesta" se marca con forma y texto; su movimiento es una entrada de 1,2 s que no se repite (punto 7).
- **Un evento que no cambia nada a la vista no repinta.** Por ejemplo, las métricas que un CLI exporta cada 60 s (punto 10): si no traen una cifra nueva que se esté viendo, no piden render.
- **Horas en absoluto.** La hora de cada sesión se escribe como "desde 14:32", no como "hace 3 min": un tiempo relativo obligaría a repintar cada minuto. El relativo sale en el tooltip, que se calcula al abrirlo.
- **Lo que cuesta el indicador de "trabajando",** estimado: en S1, los 2 renders por segundo del cursor del editor subieron la CPU del 1,90 al 2,50 % de un núcleo a 240 Hz, en una sola medida (nota 0002, "CPU en reposo: medida por ciclos de procesador"). Serían unos 0,6 puntos de un núcleo mientras haya sesiones trabajando. Se mide de verdad cuando exista la barra de sesiones, en el hito 2.
- **El cursor** parpadea con `CursorBlink::blinking(..).with_idle_timeout(..)` de GPUI Kit (`reference/gpui-kit/crates/base/src/input/base/blink_cursor.rs`), con los dos tokens del punto 5. El de serie del kit parpadea cada 500 ms sin pararse nunca, y eso rompería el reposo: S1 midió 2 renders por segundo con el foco en el editor. El parpadeo apagado de Windows (`GetCaretBlinkTime` devuelve `INFINITE`) no se respeta todavía: leerlo pide `unsafe` (ver "Revisión del hito 0 (2026-12-18)"); hasta entonces, un ajuste propio de Termigod, `cursor_blink`, encendido de serie, deja el cursor fijo, y con el movimiento reducido tampoco parpadea. El cursor del terminal sigue la misma regla, y si un programa pide un cursor fijo, fijo.

### 7. Estados de una sesión (`VI-estados-sesion`)

Cada estado tiene un icono de forma distinta y su nombre escrito; el color solo refuerza. Así los distingue quien no ve bien los colores, y también quien los ve en gris. Lo que este punto marca como propuesta del 2026-12-27 lo escribió un agente al hacer la pieza que los pinta (nota 0011), por delegación del usuario, que todavía no lo ha visto.

| Estado | Icono | Texto | Color del icono, oscuro / claro | Contraste del icono sobre base · panel · fila, oscuro / claro | Movimiento |
|---|---|---|---|---|---|
| Trabajando | Tres puntos de 4 px, propios: no el icono `ellipsis`, que en GPUI Kit es "más acciones" | "trabajando" | Texto principal: `#EFE7D8` / `#1B1716`. Los otros dos puntos, en texto terciario (propuesta del 2026-12-27) | 16,19 · 15,44 · 14,22 / 13,07 · 11,75 · 10,41 | El punto resaltado avanza un paso cada 500 ms (punto 6) |
| Necesita respuesta | `message-circle-question-mark`, un bocadillo con interrogación | "necesita respuesta", en seminegrita. Al pasar el ratón, qué espera (propuesta del 2026-12-27) | Granate de línea: `#B8405A` / `#43141B` | 3,71 · 3,54 · 3,26 / 11,40 · 10,24 · 9,08 | Al entrar, anillo de 2 px alrededor del panel de la sesión: dos pulsos en 1,2 s, y queda fijo hasta que el usuario va a esa sesión |
| Lista para revisar | `circle-check` | "lista para revisar" y, si el agente acabó con un error, "acabó con un error" (propuesta del 2026-12-27) | Éxito: `#93AA74` / `#3F5925` | 7,81 · 7,44 · 6,86 / 5,79 · 5,20 · 4,61 | Ninguno, aparte de la transición normal |
| Inactiva | `circle-dashed` | "inactiva" | Texto terciario: `#8D877B` / `#564E44` | 5,57 · 5,31 · 4,90 / 6,01 · 5,40 · 4,79 | Ninguno |
| Terminada | `square` | "terminada" y, si salió con error, "terminada (código N)". Un código negativo va en hexadecimal: "terminada (código 0xC000013A)" (propuesta del 2026-12-27) | Texto terciario | Los de inactiva | Ninguno |
| Sin estado (propuesta del 2026-12-27) | `circle-question-mark` | "sin estado". Al pasar el ratón, por qué | Texto terciario | Los de inactiva | Ninguno |
- **"Necesita respuesta" lleva tres señales que no son de color:** el bocadillo, que es la única forma de bocadillo de la lista; el texto en seminegrita; y un punto de 6 px al final de la fila.
- **En una fila seleccionada,** sobre el relleno granate, el icono, el texto y el punto pasan a `text.on_accent` (12,62 en el oscuro y 11,40 en el claro); la hora y los dos puntos de "trabajando" que no van resaltados, a `text.on_accent.secondary` (propuesta del 2026-12-27). Así se resuelve lo que señalaba "Granate: decidido": un anillo granate encima del relleno granate da 2,89.
- **La línea de estado** de cada fila lleva el icono de 14 px, el nombre del estado y la hora en texto secundario ("desde 14:32"); en las inactivas y las terminadas, todo en terciario, y también en las que van sin estado (propuesta del 2026-12-27).
- **Daltonismo.** Con el color solo, las parejas más difíciles son, en el modo claro, "trabajando" frente a "necesita respuesta" (texto casi negro frente a granate casi negro), a 2,9 simulando protanopía, y "lista para revisar" frente a "inactiva", a 4,1 simulando deuteranopía; en el oscuro, "necesita respuesta" frente a "inactiva", a 7,4 con deuteranopía. Por eso el color no carga con nada: el icono y el texto separan los cinco en cualquier caso.

### 8. Iconos, radios y densidad (`VI-iconos-radios-densidad`)

**Iconos.** Lucide 1.43.0, el juego que trae GPUI Kit en `gpui-kit-assets` 0.12.0: 1.830 iconos, los 1.818 de Lucide y 12 propios del kit. Licencia ISC, y MIT para los que vienen de Feather (`reference/gpui-kit/crates/assets/LICENSE-LUCIDE`): las dos son compatibles con GPL-3.0-or-later y piden conservar el aviso de copyright, que va en la lista de terceros. Se usan los que el kit incrusta por defecto y, si falta alguno, se añade con `icon_assets!`, sin incrustar el catálogo entero (README de `reference/gpui-kit/crates/assets/`). De los que nombra esta sección, `circle-check`, `square` y `square-terminal` vienen entre los que el kit incrusta (`default-icons.txt`). `message-circle-question-mark`, `circle-dashed` y `circle-question-mark` no vienen, y van con `icon_assets!`. El trazo, el de Lucide, sin cambiar. Sin logotipos de marcas: cada agente se reconoce por su nombre y por el icono genérico `square-terminal`, porque los logotipos de los proveedores son marcas suyas. **El de la app** (propuesta del 2026-12-27, de un agente por delegación del usuario): sobre una rejilla de 64, un cuadrado de 60 con esquinas de 13, en `#43141B`, y encima una T en `#EFE7D8` hecha de dos piezas separadas, un travesaño y un cursor de terminal; no cambia con el modo, y lo dibuja `cargo xtask icon` (nota 0014, punto 41).

**Radios**, a escala 100 %:

| Token | Valor | Dónde |
|---|---|---|
| `radius.none` | 0 px | Paneles, dock, barras, terminal y editor: el marco casi invisible |
| `radius.control` | 4 px | Botones, campos, pestañas al pasar el ratón, filas resaltadas de las listas y tooltips |
| `radius.overlay` | 8 px | Menús, desplegables, diálogos, notificaciones y las tarjetas del panel de consumo |
| `radius.full` | Mitad del lado | Solo lo que es redondo a propósito: el punto de aviso y los puntos de "trabajando" |

En el tema de GPUI Kit, `radius` 4 y `radius_lg` 8 (el kit trae 6 y 8). Las esquinas de la ventana, las que ponga Windows 11: el tema no añade ninguna (`window_radius` 0, el valor del kit). Sin sombras, salvo en menús, diálogos y notificaciones, que en el modo oscuro llevan además el borde de "Tonos".

**Densidad media**, a escala 100 %:

| Elemento | Valor |
|---|---|
| Tamaño base (`rem`) | 16 px, el de GPUI Kit, para que sus controles midan 20, 24 y 32 px exactos. GPUI Kit saca el `rem` del `font_size` del tema (`window.set_rem_size`, en `reference/gpui-kit/crates/component/src/root.rs`), así que ese valor se queda en 16. Los 14 px del texto se ponen aparte: con un `font_size` de 14, los controles medirían 17,5, 21 y 28 px |
| Texto de la interfaz | 14 px, interlínea 20 |
| Texto pequeño: horas, etiquetas secundarias | 12 px, interlínea 16 |
| Títulos de sección | 16 px, interlínea 24, seminegrita |
| Cifras grandes del panel de consumo | 28 px, interlínea 32, seminegrita, con cifras de ancho fijo |
| Terminal y editor | 14 px. En el editor, interlínea 20; en el terminal, celdas de 1,2 veces el tamaño, redondeadas al píxel del dispositivo |
| Barra de título, pestañas y cabeceras de panel | 32 px de alto |
| Barra de estado | 24 px |
| Fila de una línea en listas y menús | 28 px: 4 px arriba y abajo, 8 a los lados |
| Fila de sesión en la barra lateral, de dos líneas | 48 px: 6 arriba y abajo, 20 de título y 16 de línea de estado |
| Controles | 32 px los normales, 24 los pequeños y 20 los muy pequeños, los tamaños de GPUI Kit |
| Espacios | 2, 4, 8, 12, 16, 24 y 32 px, la escala de GPUI Kit |
| Margen interior de un panel | 12 px |
| Margen interior del terminal | 8 px a los lados, 4 arriba y abajo |
| Barra lateral | 260 px de ancho de serie, entre 200 y 480 |
| Separadores | 1 px; la zona para arrastrarlos, 6 px |
| Anillo de foco y barras de selección | 2 px |
| Iconos | 16 px; 14 px en la barra de estado y en la línea de estado de las sesiones |
| Zona mínima para pulsar | 24 × 24 px |

### 9. Colores de las gráficas (`VI-colores-graficas`)

Dos escalas: una categórica, para distinguir series, y una secuencial de un solo tono granate, para cantidades. La escala de un tono del beige al granate que este documento veía natural se queda para las cantidades; para distinguir series no vale, porque dos pasos de la misma escala se confunden.

**Categórica**, seis colores en orden fijo; el primero es granate:

| Posición | Oscuro | Contraste sobre base · panel | Claro | Contraste sobre base · panel |
|---|---|---|---|---|
| 1 | `#B8405A` | 3,71 · 3,54 | `#8E2A3F` | 6,05 · 5,43 |
| 2 | `#2D94BD` | 5,76 · 5,49 | `#00739A` | 3,94 · 3,54 |
| 3 | `#C08C30` | 6,66 · 6,35 | `#956412` | 3,76 · 3,38 |
| 4 | `#7C7FDC` | 5,61 · 5,35 | `#5A5BB0` | 4,34 · 3,90 |
| 5 | `#7FA650` | 7,08 · 6,75 | `#4F7A2A` | 3,72 · 3,34 |
| 6 | `#B06CC0` | 5,45 · 5,19 | `#8A4598` | 4,56 · 4,10 |

Pasan las comprobaciones en los dos modos y sobre la base y el panel: luminosidad dentro de la banda de cada modo (OKLCH entre 0,48 y 0,70 en el oscuro, entre 0,43 y 0,78 en el claro), croma de 0,10 o más, y 3 o más de contraste (el peor, 3,34). Entre colores vecinos, la peor separación con protanopía o deuteranopía es 14,6 en el oscuro y 14,1 en el claro, para un objetivo de 8; con visión normal, 23,0 y 21,1, para un mínimo de 15. Entre todas las parejas de los tres primeros, que es lo que necesita un gráfico de puntos: 14,6 y 11,9 con daltonismo, 20,2 y 16,0 con visión normal. Entre colores que no son vecinos, con daltonismo, cuatro parejas quedan por debajo de 8. Con deuteranopía, el 2 y el 6 casi coinciden: 1,5 en el modo oscuro y 0,7 en el claro. El 3 y el 5 dan 3,2 y 3,0; el 4 y el 6, 4,7 y 4,6; y el 2 y el 4, 4,9 en los dos modos. Con cuatro series o más, el color no basta para casar cada serie con su leyenda: la leyenda sigue el orden de las series, y la tabla lo cubre.

**Secuencial**, cinco pasos de un solo tono; en el oscuro, más actividad es más claro, y en el claro, más oscuro. La celda sin actividad lleva el color de la fila bajo el cursor (`#1C1918` y `#D1C5AC`):

| Paso | Oscuro | Contraste sobre base | Claro | Contraste sobre base |
|---|---|---|---|---|
| 1 | `#7C2C40` | 2,17 | `#B8807F` | 2,40 |
| 2 | `#9C3650` | 2,90 | `#A0606A` | 3,53 |
| 3 | `#B8405A` | 3,71 | `#84404F` | 5,46 |
| 4 | `#D26B82` | 5,84 | `#66263A` | 8,11 |
| 5 | `#EA9DAE` | 9,41 | `#43141B` | 11,40 |

Las dos rampas son monótonas en luminosidad, con saltos de 0,06 o más entre pasos y el primer paso a 2 o más contra la base. Tres pasos no llegan al 3 que "Cómo se midió" pide a las marcas de gráficas. Son el paso 1 de los dos modos, con 2,17 y 2,40 contra la base, y el paso 2 del oscuro, con 2,90. Además, contra la celda sin actividad el paso 1 da 1,91 en los dos modos. Se acepta porque en el mapa de calor el color no es la única forma de leer la cifra: la gráfica se puede ver también como tabla.

**Dónde va cada una:**

- Tokens por día: la entrada, hacia arriba, en el color 1, y la salida, hacia abajo, en el 2.
- Reparto por modelo y por agente: una barra por fila, todas en el color 1, porque la longitud ya dice la cantidad.
- Gráfica mínima bajo cada cifra grande: una línea de 2 px en el color 1.
- Mapa de calor: la secuencial.
- Si se apilan series por agente, cada agente tiene siempre la misma posición, la de su orden en el registro de agentes, aunque un filtro quite otros. De la séptima en adelante, todas juntas como "otros", en texto terciario.
- Cifras, ejes, leyendas y etiquetas van en los colores del texto, no en el de la serie. Con dos series o más hay leyenda, y cada gráfica se puede ver también como tabla.
- Los colores de estado del punto 1 no se usan como series.
- Las gráficas van sobre la base o sobre el panel, que es donde están calculadas. Sobre el color de la fila bajo el cursor, los colores 3 y 5 del modo claro bajan a 2,99 y 2,96. Las barras del reparto, en el color 1, sí aguantan en una fila bajo el cursor: 3,26 en el modo oscuro y 4,82 en el claro.

### 10. Datos de consumo de un agente que corre como TUI (`VI-datos-consumo-tui`)

Por orden, y sin leer nunca un archivo del CLI:

1. **El canal estructurado del agente.** Si el agente corre por ACP o por el app-server de Codex, el uso llega en sus mensajes. El plan preveía que `AgentSession` lo emitiera como evento `Usage`; desde el 2026-12-26 ese tipo ya no está, y cómo se pasa dentro de Termigod lo decide el hito 6 (nota 0015, punto 1).
2. **La telemetría que el propio CLI envía a un receptor local.** Si un TUI que Termigod lanza en su terminal sabe exportar métricas por OpenTelemetry, Termigod abre un receptor OTLP por HTTP con JSON en 127.0.0.1, en un puerto libre y con una ruta al azar por sesión, y lanza el CLI con las variables de entorno que lo encienden, solo en el entorno de ese proceso. No escribe en la configuración del CLI. Recibe solo métricas, nunca registros ni eventos, que pueden llevar el texto de las peticiones. Si el usuario ya tiene puesta alguna variable `OTEL_*` o la que enciende la telemetría del CLI, Termigod no la pisa y ese agente queda sin datos. La primera vez, por agente, pide permiso al usuario y le explica qué enciende. En Claude Code son estas variables:

   - `CLAUDE_CODE_ENABLE_TELEMETRY=1`.
   - `OTEL_METRICS_EXPORTER=otlp`.
   - `OTEL_EXPORTER_OTLP_PROTOCOL=http/json`.
   - `OTEL_EXPORTER_OTLP_METRICS_ENDPOINT`, con la dirección del receptor. Se usa esta, la de métricas, y no `OTEL_EXPORTER_OTLP_ENDPOINT`, que valdría para todas las señales: así, aunque algo encienda los registros, no llegan al receptor.

   Su métrica `claude_code.token.usage` trae el tipo (`input`, `output`, `cacheRead` y `cacheCreation`) y el modelo (`model`). Lo comprobó una revisión el 2026-12-18 en la documentación oficial (https://code.claude.com/docs/en/monitoring-usage); se vuelve a mirar antes de escribir código, porque cambia.

   Cada métrica lleva también datos de la cuenta: `user.email`, `user.id` y `organization.id` siempre que los haya, y `user.account_uuid` salvo con `OTEL_METRICS_INCLUDE_ACCOUNT_UUID=false`, que Termigod pone. El receptor se queda solo con las cifras, el tipo, el modelo y la sesión, y descarta lo demás sin guardarlo.

   Claude Code exporta cada 60 s de serie (`OTEL_METRIC_EXPORT_INTERVAL`). Lo que llega solo repinta si cambia una cifra que está a la vista (punto 6).

   Las variables que el usuario haya puesto en la configuración de Claude Code (el `env` de su `settings.json`) Termigod no las ve, porque no la lee. Si desvían las métricas a otro sitio, ese agente se queda sin datos.

   Codex sí exporta una métrica de tokens (`turn.token_usage`, por tipo). Pero, según su documentación (https://developers.openai.com/codex/config-advanced), se enciende en la sección `[otel]` de su `config.toml` y no con variables de entorno, y Termigod no escribe en ella: Codex da su uso por la vía 1, el app-server, o se queda sin datos. La documentación de configuración de opencode no nombra OpenTelemetry.
3. **Lo que sabe Termigod.** Las horas de agente (el tiempo en "trabajando") y las tareas (las veces que una sesión pasa a "lista para revisar") salen de su propia máquina de estados, para cualquier agente.
4. **Sin datos.** Si un agente no da sus tokens por la vía 1 ni por la 2, el panel lo dice ("este agente no da su uso por un canal que Termigod lea") y deja vacías sus cifras de tokens.

Lo que no se hace: leer los archivos de credenciales, por la regla de `AGENTS.md`; pero tampoco las transcripciones, el historial ni la configuración que el CLI guarda en su carpeta (por ejemplo, `~/.claude/projects/`). Son datos privados del usuario, su formato no está documentado y cambia sin aviso, y están en la misma carpeta que las credenciales. Tampoco se lee la pantalla del TUI para sacar cifras. Detectar un agente sigue siendo comprobar su binario y su versión. Qué crate es dueño del receptor OTLP y de su dependencia se decide en el hito 6: una dependencia volátil, un dueño. Cómo lo hace esa referencia sigue sin saberse.

### Lo que conviene que mire el usuario

Un agente tomó estas decisiones sin enseñárselas antes al usuario. Lo que más depende del gusto, o tiene un precio:

1. Las dos fuentes, vistas pintadas en los dos modos.
2. La selección con foco del modo claro: un relleno granate entero, con el texto en beige. Es la señal más fuerte del tema.
3. Los grises que hacen de blanco en la paleta ANSI del modo claro, y el contraste mínimo al pintar el terminal, que cambia colores que eligen los programas.
4. El indicador de "trabajando", tres puntos que avanzan cada 500 ms: es lo único que se repite.
5. Que no haya logotipos de los agentes.
6. Encender la telemetría local de un CLI para el panel de consumo (punto 10). Se pedirá permiso a cada uno, pero la vía la propuso el agente.
7. Que el cursor parpadee y se pare a los 5 s.
8. La selección del terminal y del editor, que se distingue poco por su fondo (punto 4). En el terminal oscuro se podría usar un granate medio, como `#A83B56`, mucho más visible.
9. Que el marco lleve, además del granate, otros tonos: los cuatro colores de estado y los seis de las gráficas. No hacen de acento, pero no son de la identidad.

Ese día no se descargó ninguna fuente ni se escribió código: todo esto se aplica al escribir el tema de `tg-ui`, en el hito 1. Las fuentes vienen con la app desde el 2026-12-27.

### Revisión del hito 0 (2026-12-18)

Revisado el 2026-12-18 en la revisión del hito 0 (`CIERRE-revision-conjunta`), por la misma delegación del usuario, contra `docs/plan.md`, `AGENTS.md`, las notas 0002 y 0004 y `reference/` en los commits que fija `docs/reference-pins.md`. Aceptado, con un cambio en los puntos 5 y 6:

- **Lo que cambia.** El punto 5 hacía leer a `tg-ui` dos ajustes de Windows con `SystemParametersInfoW` y `GetCaretBlinkTime`. Son llamadas a la API de Windows que piden `unsafe`, y `AGENTS.md` ("Reglas de Rust") solo lo permite en `tg-pty` y `tg-vt-ghostty`: `cargo xtask check` lo rechazaría en `tg-ui`. El primero ya lo lee GPUI Kit 0.12.0 al iniciarse (`reference/gpui-kit/crates/base/src/reduce_motion.rs`), y se usa eso. El segundo no lo lee nadie: el intervalo queda en 500 ms, el de serie de GPUI Kit, y el parpadeo apagado de Windows no se respeta hasta que haya una vía sin `unsafe` en `tg-ui` o el usuario amplíe esa regla; mientras, lo cubre un ajuste propio. Una vía posible, sin comprobar: leer `CursorBlinkRate` de `HKEY_CURRENT_USER\Control Panel\Desktop` con una dependencia que envuelva el registro. Se cambiaron en su sitio la fila `blink.interval` y el apartado del movimiento reducido del punto 5, y el del cursor del punto 6.
- **Lo comprobado.** Se volvieron a calcular, con un cálculo propio, 31 pares de contraste de las tablas, elegidos entre los más justos: el borde de un control sobre la fila en el modo claro, el paso 1 de la escala secuencial contra la celda sin actividad, los colores 3 y 5 de las gráficas sobre la fila, el terciario sobre el relleno granate, la selección del editor claro y el granate medio de la selección del terminal, entre otros. Las cifras que dan las tablas para esos pares coinciden todas al redondear a dos decimales. La cifra del cursor del editor del punto 6, del 1,90 al 2,50 % de un núcleo, está en 0002:658; el tope de CPU en reposo es el de la nota 0002 ("Decisiones (2026-12-17)", punto 2) y el de `docs/plan.md:387`; y el parpadeo de serie de GPUI Kit, cada 500 ms sin pararse, está en `reference/gpui-kit/crates/base/src/input/base/blink_cursor.rs`.
- **Lo que queda abierto.** "Lo que conviene que mire el usuario" no se le ha enseñado todavía; lo mejor es hacerlo con la primera vista pintada en los dos modos, antes de cerrar el hito 1. Además, sin comprobar: libghostty 1.0.2 tiene opciones para los colores por defecto y la paleta, y el trait `TerminalBackend` aprobado no los pasa (nota 0004, "Decisiones (2026-12-18)", punto 5). Si el núcleo los usa para contestar a las consultas de color de los programas, la paleta del punto 4 tiene que llegarle también a él, y cambiar con el modo claro u oscuro.
- **Para el plan del hito 1.** El tema de `tg-ui`, claro y oscuro, con los tokens de los puntos 1, 4, 5, 8 y 9; las fuentes del punto 3, bajadas de su página oficial en la versión más nueva, con el hash de cada archivo y su `OFL.txt`; el contraste mínimo al pintar el terminal; el cursor que se para a los 5 s y el ajuste `cursor_blink`; ninguna animación que cambie el tamaño del terminal en cada fotograma, porque cada cambio le llega a ConPTY; si se fija `gpui-base` para volver a leer el movimiento reducido; y medir el reposo con la regla del punto 6 en cuanto exista la primera vista.
