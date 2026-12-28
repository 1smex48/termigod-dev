# 0008 — Configuración y atajos

- **Fecha:** 2026-12-22
- **Estado:** decidida el 2026-12-22 por un agente, por delegación del usuario; ver «Decisiones (2026-12-22)». Es el paquete P17 de `docs/plan-hito-1.md` (líneas 248-254). El crate `crates/core/tg-settings` está escrito; todavía no lo usa nadie: lo usará `tg-core` (P18). Los ajustes de los agentes y guardar en el disco, del paquete P39, están al final.
- **Código citado:** `tg-settings`, el que llega con esta nota, por archivo; los números de línea de los documentos son del commit `10e3822`.
- **Medido con:** Windows 11 x64 (10.0.26100), Rust 1.100.1 y `toml` 1.2.3, el 2026-12-22.

## Contexto

El plan pide un crate que cargue, fusione y vigile la configuración y los atajos (`docs/plan.md:175`): un archivo TOML del usuario sobre los valores de serie, con una lista cerrada de ajustes para el hito 1 y con una condición, que un archivo mal escrito no tire la configuración anterior (`docs/plan-hito-1.md:251`). Lo que faltaba por decidir era la forma de los ajustes, qué pasa con lo que está mal, cómo se escriben los atajos y qué garantiza la vigilancia.

## Resumen

- Un archivo, `settings.toml`, que la app lee y nunca escribe. Todo en él es opcional.
- **Lo que no vale se dice y no estropea lo demás.** Una clave desconocida o un valor fuera de rango cuentan como si no estuvieran escritos. Solo un archivo que no es TOML, o que no se puede leer, se deja entero sin usar, y entonces sigue la configuración de antes.
- Los avisos van en español, con línea y columna, dicen qué vale y nunca repiten un valor del archivo.
- Se vigila sondeando cada medio segundo, sin `notify`. Un cambio se aplica cuando lleva 100 ms quieto, o un segundo si parece un guardado a medias.
- Los atajos son `"ctrl+shift+t" = "grupo.accion"`, y `false` quita uno de serie. Aquí no hay lista de acciones ni atajos de serie: los pone la interfaz.

## Decisiones (2026-12-22)

Lo de esta nota lo decidió un agente por delegación del usuario; si el usuario no está de acuerdo, se cambia.

### 1. El archivo

Con todas las claves y sus valores de serie. Es `crates/core/tg-settings/ejemplo.toml`, y un test comprueba que cargarlo da lo mismo que no tener archivo y que nombra todas las claves:

```toml
# Configuración de Termigod.
#
# Todo es opcional: lo que falte vale lo que se ve aquí. La app lee los cambios
# al guardar, sin reiniciarla. Un valor que no vale se dice y se cambia por el
# de serie; si el archivo entero no se entiende, sigue la configuración de antes.

[appearance]
# "system" (lo que diga el sistema), "light" o "dark".
theme = "system"
# "system", "reduced" (nada se anima) o "full".
motion = "system"
# Con false, el cursor se queda fijo.
cursor_blink = true

[font]
# La fuente del terminal, que tiene que ser de ancho fijo.
family = "Lilex"
# En píxeles, de 6 a 72; admite decimales, como 13.5.
size = 14

[terminal]
# Contraste mínimo del texto con su fondo, de 1 (apagado) a 21.
min_contrast = 4.5
# Líneas de historial de cada terminal, de 0 a 100000.
scrollback_lines = 10000

# El shell de un terminal nuevo. Sin esta sección lo elige Termigod. El programa
# es un nombre o una ruta absoluta; en Windows, la ruta va entre comillas simples.
[shell]
# program = "pwsh"
# args = ["-NoLogo"]

# Qué formatos de teclado se usan si el programa los pide. Solo hace falta
# tocarlos si las teclas llegan mal a un programa.
[input]
kitty_keyboard = true
win32_input = true

# Grabar lo que sale de cada terminal, para depurar. Puede llevar datos privados.
[recording]
enabled = false
# Una ruta absoluta. Sin ella, la carpeta de datos de Termigod.
# directory = 'D:\sesiones'

# Atajos, por encima de los de serie: "combinación" = "grupo.accion", o false
# para quitar uno. Modificadores: ctrl, alt, shift y super (win, cmd).
[keybindings]
# "ctrl+alt+n" = "grupo.accion"
# "ctrl+alt+m" = false
```

Todas las claves van dentro de una sección, también `theme` y `motion`. En TOML, una clave suelta escrita detrás de `[terminal]` pasa a ser de `[terminal]`, y quien añade una línea al final del archivo no lo espera. Así las secciones van en cualquier orden, y si una clave conocida está en la que no es, el aviso dice cuál es la suya.

| Clave | Vale | De serie | De dónde sale el de serie | La aplica |
|---|---|---|---|---|
| `appearance.theme` | `"system"`, `"light"`, `"dark"` | `"system"` | **Provisional**: ningún documento lo dice; es lo que hace `motion` | P18, P21 |
| `appearance.motion` | `"system"`, `"reduced"`, `"full"` | `"system"` | `docs/identidad-visual.md:382` | P21 |
| `appearance.cursor_blink` | `true`, `false` | `true` | `docs/identidad-visual.md:398` | P22 |
| `font.family` | Un nombre | `"Lilex"` | `docs/identidad-visual.md:237` | P21, P22 |
| `font.size` | De 6 a 72, en píxeles sin escalar, con decimales | 14 | `docs/identidad-visual.md:441`; los límites, **provisionales** | P22 |
| `terminal.min_contrast` | De 1 (apagado) a 21 | 4,5 | `docs/identidad-visual.md:279`; los límites son los de WCAG | P21, P22 |
| `terminal.scrollback_lines` | De 0 a 100.000 | 10.000 | **Provisional**: es con lo que se midió en la nota 0004 | P16, P18 |
| `shell.program` y `shell.args` | Un nombre o una ruta absoluta, y una lista de textos | Sin poner: lo elige la app | P18 detecta los shells instalados | P18 |
| `input.kitty_keyboard`, `input.win32_input` | `true`, `false` | `true` los dos | `InputConfig::ALL` (0004:817) | P16, P18 |
| `recording.enabled` | `true`, `false` | `false` | `docs/plan-hito-1.md:241` | P16 |
| `recording.directory` | Una ruta absoluta | Sin poner: la del punto 5 | **Provisional** | P16 |

- **El tope del historial** es lo más que se ha medido: 100.000 líneas ocupan unos 100 MiB por terminal de 120 columnas (0004:350). Con diez terminales es 1 GiB. Subirlo después no rompe ningún archivo; bajarlo, sí.
- **La fuente es la del terminal.** La de la interfaz no se elige. Si la familia no está instalada lo sabe quien carga las fuentes, que usa las de reserva de `docs/identidad-visual.md:237`.
- **El contraste del texto atenuado**, 3 de serie, no tiene ajuste: lo deduce quien pinta. Propuesta para P21: el menor entre 3 y `min_contrast`, para que apagar uno apague los dos.
- **Una ruta relativa no vale** ni en el shell ni en la carpeta: dependería de desde dónde se abre la app. No se cambian `~` ni las variables de entorno.
- **El historial y los formatos de teclado no cambian en un terminal abierto**: el núcleo los recibe al construirse (0004:714 y 0004:817).

### 2. Los tipos

`Settings` lleva una estructura por sección y tipos cerrados: enumerados para `theme` y `motion`, y `FontFamily`, `FontSize`, `MinContrast`, `ScrollbackLines`, `ShellCommand` y `AbsolutePath`, que solo se construyen pasando por sus reglas. Quien recibe unos `Settings` no vuelve a comprobar nada.

`InputSettings` son los mismos dos interruptores que `tg_vt::InputConfig`, con los mismos nombres, pero es otro tipo. `tg-settings` está en la base (`docs/plan.md:165`) y `tg-vt` por encima; usar su tipo haría que la configuración compilara el fotograma, los eventos y los codificadores para dos `bool`. `tg-core` los convierte en una línea, y P18 lleva un test de que los dos valores de serie coinciden. Por lo mismo, `ComboKey` no es `tg_vt::Key`, aunque sus teclas se llaman igual. El crate no depende de ningún otro del workspace.

### 3. Qué pasa con lo que está mal

| Lo que hay | Qué se hace |
|---|---|
| Una clave o una sección desconocida; un valor de otro tipo o fuera de rango; un atajo mal escrito o repetido | Cuenta como si no estuviera: vale el de serie. Se avisa y se usa todo lo demás |
| El archivo no es TOML, no es UTF-8, no se puede leer, no es un archivo o pasa de 1 MiB; o no responde la unidad o la carpeta de red en la que está | No se usa nada de él. Sigue la configuración de antes o, al arrancar, la de serie. Se avisa |
| No hay archivo, o se borra con la app abierta | La de serie, sin aviso |

- **Por qué no se rechaza entero por un valor.** Una versión anterior de la app que lea el archivo de una posterior encontrará claves y valores que no conoce: rechazarlo la dejaría sin ninguno de los ajustes que sí entiende. Y quien edita a mano con la app abierta ve aplicado lo que está bien y leído lo que está mal.
- **Por qué vale el de serie y no el que había.** Así, el mismo archivo da siempre lo mismo, también tras reiniciar. Con el valor anterior, lo que se ve dependería de lo que se escribió antes. El precio: borrar una cifra del tamaño y guardar devuelve la fuente a 14 hasta corregirla.
- **Fuera de rango no se recorta** al límite más cercano: `size = 140` es casi seguro un error al teclear, y 72 no es lo que se quería. La misma regla vale para `0`, `-1`, `nan`, `inf` y un entero que no cabe.
- **Dentro de `[shell]`**, unos argumentos sin un programa que valga no se usan: son de otro programa. Unos argumentos mal escritos dejan el programa sin ninguno. A `program` se le quitan los espacios de los lados, y no vale si acaba en una carpeta (`'C:\'`) o, en Windows, si lleva un carácter que ningún archivo admite (`<>"|?*:`). `program = "pwsh -NoLogo"` sí pasa, porque un archivo se puede llamar así: no lo encontrará P18, que tiene que decirlo y nombrar `shell.args`.
- **No llegar hasta el archivo no es que no esté.** Rust llama igual (`NotFound`) a un archivo que falta que a una unidad desconectada o a un servidor que no contesta (L5). En Windows solo cuentan como «no hay archivo» los códigos 2 y 3, y solo si la raíz de la ruta sí está; si no, una carpeta de usuario en la red que se cae devolvería todo a los valores de serie sin decir nada. En Linux y en macOS una carpeta desmontada no se distingue de una borrada: ahí sí vuelven.

### 4. Los avisos

Un `Problem` lleva su clase (el archivo entero o una entrada), su sitio y su mensaje, y se muestra así:

```text
línea 16, columna 8: `font.size` tiene que ser un número de 6 a 72; se usa 14
línea 3, columna 1: no se conoce `terminal.cursor_blink`; esa clave va en [appearance]
línea 9, columna 16: entre comillas dobles, una `\` empieza un carácter especial: usa comillas simples, como en 'C:\ruta'; el archivo no se usa hasta que se corrija
```

- La columna cuenta caracteres, como un editor. Los avisos van por orden de aparición, y de un archivo con miles se guardan 50 y se dice cuántos faltan.
- **Ninguno repite un valor**, que puede ser privado (un argumento del shell, una ruta). De una clave se citan 40 caracteres como mucho, sin los de control. Tampoco llevan la ruta del archivo.
- `toml` da el motivo de un error solo en inglés. `parse.rs` reconoce los veinte más habituales por cómo empieza su texto y los dice en español; de los demás dice «esto no es TOML válido» y el sitio. Un test tiene un ejemplo de cada uno: si una versión nueva de `toml` cambia sus textos, falla.
- La `\` merece mensaje propio porque en Windows es el error más fácil: `"C:\Users"` no es TOML. Y `"D:\temp"` sí lo es, con un tabulador en medio: por eso una ruta con caracteres de control no vale.

### 5. Dónde está

| Sistema | Configuración | Grabaciones, si no se dice otra carpeta |
|---|---|---|
| Windows | `%APPDATA%\Termigod\settings.toml` | `%LOCALAPPDATA%\Termigod\recordings` |
| Linux | `$XDG_CONFIG_HOME/termigod/settings.toml` o `$HOME/.config/termigod/settings.toml` | `$XDG_STATE_HOME/termigod/recordings` o `$HOME/.local/state/termigod/recordings` |
| macOS | `$HOME/.config/termigod/settings.toml` | `$HOME/Library/Application Support/Termigod/recordings` |

- **macOS, en `.config`.** Es un archivo que se edita a mano, y `Library` está oculta en el Finder y lleva un espacio en la ruta. Las grabaciones, que no se editan, sí van en `Library`. No se mira `XDG_CONFIG_HOME`: una app abierta desde el Finder no recibe las variables del shell, y el archivo sería uno u otro según cómo se abriera.
- `settings_file` y `recordings_dir` son funciones puras: reciben el sistema y cómo leer una variable, y los tests prueban los tres en cualquiera. Si falta la variable, o no lleva una ruta absoluta, dan un error que dice cuál; nunca la carpeta actual. Quien llama sigue entonces con `Settings::default()`, sin archivo.
- **Sin `dirs`**: arrastra `option-ext`, que es MPL-2.0 (L2), y `deny.toml` no la admite.
- La ruta también se puede dar a mano a `SettingsFile::open`. Una relativa se fija al abrir.

### 6. Los atajos

- **La combinación** son modificadores y una tecla con `+` en medio: `ctrl`, `alt`, `shift` y `super` (también `win` y `cmd`), en cualquier orden, sin distinguir mayúsculas y con espacios si se quiere. La tecla es un carácter o un nombre: `space`, `plus`, `enter`, `tab`, `backspace`, `escape`, `insert`, `delete`, `home`, `end`, `pageup`, `pagedown`, `up`, `down`, `left`, `right` y de `f1` a `f24`, más `esc`, `ins` y `del`. Se guarda en su forma única, `ctrl+alt+shift+super+tecla`.
- **`Ctrl+T` es `ctrl+t`**, no `ctrl+shift+t`: es como lo escribe casi todo el mundo. Mayús se dice con `shift`.
- **Un carácter necesita `ctrl`, `alt` o `super`**, porque sin ellos no se podría escribir en el terminal; las demás teclas, algún modificador, porque solas las usan los programas. Las de función pueden ir solas. Es una regla prudente: quitarla después no rompe ningún archivo.
- **La acción** es un nombre con dos o más partes separadas por puntos, en minúsculas (`grupo.accion`). Aquí se mira solo esa forma. **No hay lista de acciones ni atajos de serie en este crate**: los pone la interfaz, en P22 a P24, que da los suyos a `Keybindings::over_defaults` y recibe los que están en vigor. Quien conoce la lista avisa de una acción que no existe.
- **`false` quita un atajo de serie**, y la combinación llega al terminal. TOML no tiene nulo, y una palabra reservada, como `"none"`, se confundiría con una acción.
- **Dos formas de la misma combinación**: vale la primera del archivo y se avisa de la otra. La misma clave escrita igual dos veces no es TOML, y el archivo se rechaza.
- Darle a una acción otra combinación no quita la de serie: hay que quitarla con `false`.
- **Un carácter que no se ve no es una tecla**, como el espacio de ancho cero que llega al pegar desde una web, ni un acento suelto: el atajo no funcionaría nunca y en el archivo no se notaría. El aviso dice su código, `U+200B`. La lista de los que no se ven está escrita a mano en `problem.rs` y no pretende tenerlos todos.
- No hay secuencias de dos combinaciones, como `ctrl+k ctrl+s`.

### 7. La vigilancia

**Sondeando y sin `notify`.** El plan la nombraba (`docs/plan-hito-1.md:252`), pero su licencia es CC0-1.0 (L1), `deny.toml` solo admite tres licencias y ampliar esa lista se pregunta (`AGENTS.md:17`). Para un solo archivo, mirarlo cada medio segundo cuesta 13 µs (M1), funciona igual en los tres sistemas y en una carpeta de red, y no le importa que el editor guarde escribiendo otro archivo y renombrándolo.

Cada sondeo mira el tamaño y la fecha. Si cambiaron, lee y compara el contenido con el último que aplicó. Dos plazos más:

- **Confirmar, 100 ms o un segundo.** Lo nuevo se aplica cuando dos lecturas separadas por 100 ms dan lo mismo. No basta con que un archivo a medio escribir sea un error de TOML: uno vacío, o cortado al final de una línea, es TOML válido y devolvería los ajustes a los de serie durante un momento. Tampoco se ve el hueco de un editor que borra y vuelve a escribir.
  Si lo nuevo parece un guardado a medias tiene que llevar quieto **un segundo**, y mientras tanto se mira cada 100 ms. Lo parece si le falta alguna clave que estaba escrita, si la última línea no acaba y antes sí, o si es un error o ya no está. Un trozo que tiene todas las claves de antes y acaba en una línea entera no quita nada. El precio: borrar una clave, borrar el archivo o ver el aviso de un error tarda hasta 1,6 s, y no 0,6. Cambiar un valor o añadir una línea no espera.

  **El límite: si el guardado se para más de un segundo, se aplica el trozo**, y lo que falte vale lo de serie hasta que llegue el resto. Un trozo que es TOML no se distingue de haber borrado lo demás, y alargar el plazo solo mueve el límite. Le puede pasar a un programa que muere a mitad de guardar o a una copia lenta por la red que escriba encima del archivo.
- **Releer, 2 s.** Aunque el tamaño y la fecha no cambien, se lee otra vez. Es lo que encuentra dos cambios del mismo largo dentro de la resolución de la fecha (en FAT, dos segundos) y un archivo al que le devolvieron la fecha. No compara la fecha con el reloj, que en una carpeta de red puede ser el de otra máquina.

`SettingsFile::open` carga y no falla nunca; `watch` sigue desde lo que cargó, en un hilo del sistema, y llama a una función con cada cambio. Es una función y no un canal porque así `tg-core` lo pasa a su canal de tokio sin otro hilo en medio, y quien quiera uno de la biblioteca estándar manda por él desde la función. Garantiza:

- cada aviso es el estado entero, ajustes y problemas, y no la diferencia;
- los avisos van en orden, de uno en uno y desde el mismo hilo;
- el último estado llega siempre: varios cambios seguidos pueden juntarse, pero cuando el archivo se queda quieto se avisa de cómo quedó, casi siempre en menos de 0,6 s, o de 1,6 s si parece un guardado a medias, y como mucho en 3,6 s (deducido de los plazos);
- un cambio que deja todo igual no avisa; que aparezca o desaparezca un problema, sí, aunque los ajustes sean los mismos;
- un cambio hecho entre `open` y `watch` no se pierde.

**Soltar el vigilante para el hilo en el acto y no espera a que acabe.** Esperarlo podría colgar a quien lo suelta: el hilo puede estar leyendo de una carpeta de red que no contesta, o dentro de la función. A cambio, un aviso que ya estuviera en marcha puede acabar un poco después.

### 8. Dependencias

`toml` 1.2.3, con versión normal y solo las features `std` y `parse`. Se lee la tabla y se convierte cada clave a mano, sin `serde`: con `serde`, el primer valor que no vale tira el archivo entero, y sus mensajes van en inglés. Compila cinco paquetes, todos MIT o a elegir entre MIT y Apache-2.0 (L3); `deny.toml` no cambia.

La ruta de `tg-settings` no está en `[workspace.dependencies]`. Cargo avisa en cada orden de una que nadie usa (M4), así que la añade P18 con su primer uso.

### 9. El filtro de consultas de P16 no va aquí

El filtro que quita una de las cuatro consultas para medir (0004:734) no es un ajuste del usuario: puesto por error, los programas arrancarían sin sus respuestas. Va como una opción de `tg-term` al abrir un terminal, apagada de serie, que solo enciende `agent-smoke --replies` (P25). No tiene clave en el archivo.

## Lo leído

- **L1.** `notify` 8.2.2 y 9.0.0 en la caché de cargo: `license = "CC0-1.0"`. De la 9.0.1 lo comprobó el coordinador en crates.io el mismo día.
- **L2.** `option-ext` 0.2.0, que pide `dirs-sys`: `license = "MPL-2.0"`.
- **L3.** `toml` 1.2.3, `toml_parser` 1.1.7, `toml_datetime` 1.1.3 y `serde_spanned` 1.1.3: `MIT OR Apache-2.0`; `winnow` 1.0.5: `MIT`. `Cargo.lock` gana además `indexmap`, `hashbrown`, `equivalent` y `toml_writer`, de features que no se usan: `cargo tree -p tg-settings` no los enseña.
- **L4.** `toml::de::Error` da un texto en inglés y el sitio, y su `Display` copia la línea del archivo: por eso no se usa.
- **L5.** La biblioteca estándar de Rust 1.100.1, `sys/io/error/windows.rs`: da `NotFound` a los códigos 2, 3, 15 (unidad que no vale), 53 (no se encuentra el servidor) y 67 (no se encuentra el recurso compartido). Una unidad que no está da el 3, medido.

## Lo medido

- **M1. Lo que cuesta un sondeo**, en una copia del crate fuera del repositorio, en `release`, con el archivo de ejemplo en la carpeta temporal del sistema y 20.000 repeticiones: mirar el tamaño y la fecha, 13 µs; mirar, leer y comparar, 48 µs. Sin archivo, 7 y 28 µs, porque se mira también la raíz. Convertir el ejemplo, 3,7 µs. Son unos 86 µs cada 2 s, el 0,004 % de un núcleo (deducido). Antes de la revisión, un proceso que solo vigila gastó 15,6 ms de CPU en 40 s con su arranque, que es la resolución del contador.
- **M2. Los tests.** `cargo nextest run -p tg-settings` pasa con 91 tests en Windows, en menos de 1 s; hay 3 doctests. Con la máquina cargada pasan veinte de veinte vueltas seguidas de dos maneras: con un solo procesador lógico, compartido con otros dos procesos ocupados (la más lenta, 16 s con el arranque de cargo), y con 48 procesos ocupados en 24 procesadores lógicos (7 s). Los de `tests/watch.rs` pasan además, tres de tres, en una copia en la que cada escritura se para 30 ms entre vaciar el archivo y escribirlo.
- **M3. Cambios a propósito.** Una revisión del mismo día, de otro agente, encontró que 11 de sus 25 cambios en el código no hacían fallar ningún test, y ocho de ellos sí rompían algo de lo que dice esta nota o encarecían la vigilancia. Con los tests añadidos después, de 49 cambios hechos uno a uno en una copia fuera del repositorio, 48 hacen fallar algún test en Windows. Van sobre lo que tocó la revisión, no sobre todo el crate:
  - `file.rs`, 30: qué códigos de error son «no hay archivo», mirar la raíz, los códigos 32 y 33, el tope de 1 MiB, fijar una ruta relativa, apuntar la fecha y la hora de la última lectura, releer, confirmar, los dos plazos y cuándo se avisa;
  - `watch.rs`, 3: hacer caso de la espera que pide cada sondeo, no avisar después de soltar y no avisar sin cambio;
  - `parse.rs`, 5: qué parece un guardado a medias, la marca BOM y el aviso en singular;
  - `value.rs`, `keys.rs`, `problem.rs` y `paths.rs`, 11: las reglas del programa del shell, los caracteres que no se ven y qué ruta es absoluta en Windows.

  El que no hace fallar nada es tratar un archivo sin permiso como si no estuviera: en Windows da el mismo resultado, porque manda el código. En Linux y macOS lo tiene que parar `sin_permiso_no_tira_lo_anterior`.
- **M4.** Con la ruta de `tg-settings` en `[workspace.dependencies]` y sin nadie que la use, cargo avisa con `unused workspace dependency`.

## Lo que no está comprobado

- **Linux y macOS**: lo dirá el CI. Los tests de fechas ponen la fecha a mano y no dependen de la resolución de cada sistema. Los dos tests que solo existen allí, el del archivo sin permiso y el del dispositivo, no se han ejecutado nunca.
- **Una carpeta de red y un disco FAT**: que la relectura lo cubre está deducido. Que se caiga un servidor se prueba con sus códigos de error y con una unidad que no está, no con una red de verdad.
- **Editores de verdad**: se han probado las tres formas de guardar (escribir encima, renombrar encima, y borrar y escribir), no cada editor.

## Lo que queda abierto

1. **Que lo mire el usuario:** los tres valores provisionales del punto 1 (`theme`, el historial y los límites de la fuente) y que un valor mal escrito vuelva al de serie y no al que había.
2. **P18** abre el archivo de `settings_file` o el que se le diga, reparte los ajustes, pasa cada aviso a su evento «ajustes cambiados» con los problemas, y lleva el test de `InputConfig` (punto 2). Si no encuentra el programa del shell lo dice, y si lleva espacios nombra `shell.args` (punto 3). Y cuenta con que `SettingsFile::open` lee en el hilo que lo llama: con la carpeta en un servidor caído tarda lo que tarde el sistema en darlo por perdido (deducido).
3. **P22 y P23** convierten las teclas de GPUI en un `KeyCombo`. Dos cosas que este crate no sabe: que `ctrl+shift+1` y `ctrl+!` pueden ser la misma tecla según la distribución, y que AltGr llega como Ctrl y Alt, así que un atajo `ctrl+alt+` con un carácter puede chocar con escribir `@` o `#` en un teclado español. P23 avisa además de las acciones que no conoce, sin la línea, porque `Keybindings` no la guarda.
4. **Cambiar ajustes desde la app** pediría escribir el archivo sin perder los comentarios del usuario. No está en el hito 1.
5. **Se revisa** si `deny.toml` llega a admitir CC0-1.0, aunque el sondeo no da ningún motivo para cambiar; o si la app llega a vigilar carpetas enteras, que esto no sirve para eso.

## Decisiones (2026-12-26), paquete P39

Los ajustes de las sesiones de agentes, y el código de guardar en el disco, que era de `tg-core` y pasa a este crate (`docs/plan-hito-2.md:329-334`). Lo decidió un agente por delegación del usuario.

### 1. Los ajustes nuevos

Están escritos, con su explicación, en `crates/core/tg-settings/ejemplo.toml`. **Todavía no los usa nadie**: lo harán P40, P41, P46 y P48.

| Clave | Vale | De serie | Desde cuándo cuenta un cambio |
|---|---|---|---|
| `sessions.resume_on_start` | `true`, `false` | `true`, lo que recomienda el plan (punto 7 de «Lo que es del usuario») | La próxima vez que se abra la app |
| `sessions.notifications` | `"all"` (necesita respuesta, o lista para revisar), `"waiting"` (solo la primera), `"off"` | `"all"`, lo que recomienda el plan (punto 6) | El aviso siguiente |
| `worktrees.root` | Una ruta absoluta, sin `..` | Sin poner: `tg_worktree::default_root` | La tarea siguiente que se cree. Las carpetas de antes se quedan donde están, y no se pueden quitar desde la app (nota 0019, «Límites») |
| `[worktrees.prepare]`, una línea por repositorio: `'D:\proyectos\web' = "npm install"` | Una ruta absoluta, sin `..`, y una orden de una línea | Ninguna | La tarea siguiente que se cree |
| `[agents.codex]`, y lo mismo `claude-code` y `opencode`: `program` | Un nombre, que se busca en el `PATH`, o una ruta absoluta | Sin poner: el que se encuentre | La próxima vez que se lance ese agente, también al reanudar |
| Ahí mismo, `args` | Una lista de textos | Ninguno | Igual |

- **El cambio llega como los demás**: en el mismo evento, con los ajustes enteros. Lo que dice la última columna es cuándo lo mira quien lo usa.
- **Las reglas son las del punto 3**: lo que no vale se dice con su línea y es como si no estuviera, y lo que no se conoce se dice. Dentro de un agente cada clave va por su lado: con un `program` que no vale se siguen usando sus `args`, al revés que en `[shell]`, porque el programa que se encuentre es el mismo agente.
- **Una lista de argumentos con uno que no vale no se usa entera**, tampoco si servía para quitarle permisos al agente. El aviso lo dice. La alternativa, no dejar lanzarlo, sería la única clave del archivo que para algo.
- **La vigilancia mira también dentro de una sección que está en otra.** Solo miraba el primer nivel, y un guardado a medias que perdiera la orden de un repositorio o los argumentos de un agente se habría aplicado a los 100 ms, y no al segundo (punto 7).
- **Las rutas de `[worktrees]` no pueden subir con `..`**: detrás de un enlace no lleva a la carpeta de arriba, y `tg-worktree` ya rechaza una raíz así al crear. `recording.directory` sí puede, como hasta ahora: si dejara de valer, las grabaciones, que pueden llevar datos privados, irían a una carpeta que el usuario no eligió.

### 2. De qué repositorio es una orden

**Sale solo de este archivo, que es del usuario; un repositorio no puede traer la suya**, porque se ejecuta sin preguntar. `PrepareCommands::for_repository` da la de una carpeta, y **dos rutas son la misma si lo dice el disco**: se le pregunta por la ruta de verdad de las dos y se comparan enteras.

| Qué | Qué pasa |
|---|---|
| Las barras, una al final, `.` | Da igual |
| Las mayúsculas | Lo que haga ese disco: en Windows es la misma, y en Linux, otra. No se comparan a ciegas: en Windows puede haber carpetas que las distingan |
| Un enlace, o una unión en Windows | Vale la carpeta a la que lleva. Si después lleva a otra, la orden es de esa otra |
| Una que ya no está, o de la que el disco no dice la ruta de verdad | Se compara lo escrito: vale solo para esa misma ruta, escrita igual, y nunca para otra. No se avisa: puede ser un disco sin conectar |
| Otra que se le parece (`web2`, `otra/web`), una de dentro, la que la contiene, una copia, un worktree suyo | No vale |
| La misma escrita dos veces | Vale la primera del archivo. Se avisa si son la misma ruta; si solo lo sabe el disco, no, porque leer los ajustes no lo mira |

- **Lo que se nombra es la carpeta**: si en ella se pone otro repositorio, la orden vale para él. Por eso P46 tiene que enseñarla antes de crear la tarea.
- **No hay una orden para todos los repositorios.** `prepare = "npm install"` se rechaza y se dice cómo se escribe.
- **Una sola línea**, porque `cmd` no lee más allá de un salto y ejecutaría media orden. Tampoco otros caracteres de control, que es lo que queda de `"C:\tools"` entre comillas dobles.
- **Los avisos de una orden no repiten la carpeta**, aunque sea una clave: lleva el nombre de la cuenta. Dan su línea. Tampoco si está fuera de su sección, que es un error fácil (en `[worktrees]`, o al final del archivo, que es `[keybindings]`): una clave que sea una ruta absoluta no se cita en ningún sitio, y se dice que va en `[worktrees.prepare]`.

### 3. Los agentes

- **Quien comprueba si un agente se conoce es este crate**, con su propia lista (`AGENT_IDS`, en `settings.rs`), y no quien los lanza: así el aviso sale al leer el archivo, con su línea y con los que hay, y nadie más tiene que hacer nada. `tg-settings` sigue sin depender de `tg-agent-pty`; un test lee los archivos de aquel, `agents/*.toml`, y falla si las dos listas no son la misma.
- **Los argumentos pueden cambiar los permisos del agente.** Es cosa del usuario: no se miran, no se quita ninguno y se dice en el ejemplo. Pero salen solo de su archivo.
- **Aquí solo se mira la forma del programa.** Que no esté, o que sea un `.cmd`, lo dice `detect` (nota 0015, paquete P35, punto 4).

### 4. Guardar en el disco

`tg_settings::store` es el código de `tg-core/src/layouts.rs` para cualquier tipo que `serde` sepa leer y escribir: `load`, `save` y `StoreError`. Los archivos de hoy se siguen leyendo, porque su formato no cambia. El crate pide ahora `serde` y `serde_json`, que ya estaban en el workspace; `settings.toml` se sigue leyendo sin ellos (punto 8).

- **`Version<1, 2>` es nuevo**: el número de versión de un formato, que escribe siempre la última y solo deja leer las que se entienden. Las disposiciones siguen con el suyo, en `tg-types`.
- **`StoreError` distingue lo que no se puede leer ahora de lo que no se entiende.** Quien arranca sin sus datos por lo primero y después guarda encima los pierde: para entonces ya se leen, se entienden y se sustituyen sin copia.
- **Un archivo que no se deja leer no se aparta**: guardar falla, y no se toca ni él ni la copia. Hasta ahora se intentaba apartar, pero puede ser uno bueno que tiene otro programa, y en `.bak`, donde solo cabe uno, puede estar lo de una versión más nueva. Lo que no es un archivo, como una carpeta, se sigue apartando, porque no se va a poder leer nunca.
- **Los permisos**: en Linux y macOS los archivos nacen con 600 y las carpetas que haya que crear, con 700. Una disposición de antes, que podía leer cualquiera, deja de poderse la próxima vez que se guarda. Las carpetas que ya están no se tocan.

**Qué queda si la app muere:**

| Cuándo | Qué hay al volver |
|---|---|
| Escribiendo el archivo aparte, o antes de cambiarle el nombre | El de antes, y un `.tmp` que nadie borra |
| Apartando uno que no se entiende | Ese mismo, en su sitio, y se vuelve a decir. Puede estar ya también en `.bak` |
| Después de cambiarle el nombre | El nuevo |

### 5. Los fallos que tenía ese código

Se arreglaron en un cambio aparte. Cada uno tiene un test que fallaba antes, salvo dos: el plazo, que un test solo repetiría, y los permisos, cuyo test solo está en Linux y macOS y no se ha ejecutado.

| Qué pasaba | Qué se hace |
|---|---|
| **En Windows, si otro programa tenía abierto el archivo sin compartirlo**, como puede hacer un antivirus o una copia de seguridad, no se insistía: son los códigos 32 y 33, y no el de los permisos. Leer daba un error, y guardar fallaba | Se insiste también con esos |
| **Se insistía 0,2 segundos.** Pasados, uno bueno que no se dejaba leer contaba como uno que no se entiende, y si el otro programa lo soltaba justo entonces ocupaba el sitio de la copia. Retenido todo el rato, no: apartarlo también fallaba | Un segundo, igual que el turno, y si sigue sin dejarse leer no se aparta (punto 4). Guardar son cuatro como mucho, y `tg-core` espera cinco al cerrarse |
| **Entre apartar en `.bak` el que no se entiende y poner el nuevo no había ninguno.** Si la app moría ahí, al volver parecía que no se había guardado nunca | Se le da el segundo nombre sin quitarle el primero (un enlace duro) |
| **Un `.tmp` de una app que murió impedía guardar** a otra con el mismo número de proceso, y se borraba sin mirar de quién era | Se usa otro nombre |
| **Una unidad o una carpeta de red que no responde era «no hay nada guardado»** | Es `Unreadable`, con lo mismo que ya hacía `settings.toml` (punto 3) |
| **Se podía guardar algo que después no se podía leer**, por pasar de 4 MiB por ejemplo, en el sitio de uno bueno | Se comprueba antes de escribir, y si no se puede leer no se guarda |
| **En Linux y macOS lo podían leer los demás usuarios** | Los permisos de arriba |

### 6. Lo que queda abierto

- **Que lo mire el usuario:** los valores de serie del punto 1, sobre todo reanudar solo al abrir y avisar de los dos estados; y los nombres de las claves, que cambiarlos después rompe los archivos.
- **P40.** La raíz, de `worktrees.root` o `default_root`. La orden, de `for_repository` con la carpeta principal del repositorio, que es la primera de `Git::worktrees`, desde un hilo que pueda esperar. `sessions.json`, con `store` y un `Version<1, 1>` como primer campo. **Con `Unreadable`, volver a leer antes de guardar.** Con `NotSaved` sigue el de antes, y puede ser que lo tenga otro programa: se vuelve a intentar más tarde. Y el archivo que esté bloqueado mientras la app viva no se puede llamar `lock` si va en la misma carpeta: es el del turno, y cada lectura esperaría un segundo.
- **P41.** `settings.agents.get(id)` da siempre algo: `program` es lo que pide `detect`, y `args`, los `extra_args` de `plan`.
- **P46.** Enseñar la orden de preparación y los argumentos de más antes de crear.
- **Un agente nuevo** se añade también a `AGENT_IDS` y a `ejemplo.toml`; los tests lo recuerdan.

### 7. Medido, y no comprobado

- **Los tests**: `cargo nextest run -p tg-settings`, 126 en Windows, en unos 3 s; ninguno pasa de 3, tampoco dentro de `check`. Los que tardan un segundo o dos son los de insistir hasta rendirse. Los de guardar y los de la preparación, 40 veces de 40, de diez en diez.
- **Matar de verdad a un programa que guarda sin parar**, 400 veces, entre 15 y 55 ms después de lanzarlo y con dos formatos que no se entienden entre sí: con el código nuevo hay siempre uno entero, y con el de antes no quedaba ninguno en las vueltas 10, 28 y 1 de tres intentos. Guardar un archivo pequeño tarda lo mismo con los dos, 2,5 ms de mediana. El programa era de usar y tirar.
- **La revisión**, de otro agente, encontró cuatro cosas, y las cuatro eran ciertas. La grave: la primera versión de estos arreglos perdía la copia siempre que otro programa retenía el archivo bueno más de un segundo, porque en Windows a un archivo retenido sin compartir sí se le puede hacer un enlace duro. Con su misma prueba, ahora guardar falla en 1,05 s y la copia sigue. Las otras: `recording.directory` había dejado de admitir `..`, un aviso repetía la carpeta del usuario, y esta nota decía que la orden de una carpeta que no está no vale para nada. De diez cambios a propósito sobre lo corregido, los diez hacen fallar algún test.
- **Cambios a propósito, antes de la revisión**, 57 en una copia, de uno en uno: 51 hacen fallar algún test. Otros dos llevaron a escribir uno: soltar el turno antes de tiempo, y no esperar a quien solo está leyendo. De los cuatro que quedan, tres tienen que fallar en Linux *[deducido]*: comparar las carpetas sin mirar las mayúsculas, insistir en todos los sistemas y dejar el enlace que se usa al apartar. El cuarto es no mandar el archivo al disco antes de cambiarle el nombre, que pide un corte de luz.
- **Clippy** pasa para `x86_64-unknown-linux-gnu` y `aarch64-apple-darwin` con la receta de la nota 0003 (paquete P15), sin bajar nada, en `tg-settings`, `tg-worktree` y `tg-core`. Allí se ejecuta en el CI desde el 2026-12-27, y pasa *[ejecución 52136246653]*.
- **Con el disco lleno** falla al escribir el archivo aparte, que se borra, y sigue el de antes *[deducido del código]*.
- **En macOS**, que la ruta de verdad lleve las mayúsculas del disco está de memoria. Si no fuera así, una orden escrita con otras no se encontraría; nunca valdría para otro repositorio.

**Límites**: un archivo que no se deja leer nunca, por sus permisos por ejemplo, no deja guardar hasta que el usuario lo arregle o lo quite; el error dice cuál es. Los `.tmp` de una app que murió guardando se quedan, porque no se sabe si quien los escribe sigue vivo; en `sessions.json` llevarán carpetas y nombres de tareas, y solo los lee su dueño. En un disco sin enlaces duros, como FAT, sigue habiendo un instante sin ninguno al apartar. Y si se va la luz justo después de guardar puede quedar el de antes, entero.

## Decisiones (2026-12-28), paquete P56

Un ajuste más por agente: cómo se le dan los comentarios de una revisión, que se escriben en su terminal. Lo decidió un agente por delegación del usuario. **Todavía no lo usa nadie**: lo harán P59 y P60.

| Clave | Vale | De serie | Desde cuándo cuenta un cambio |
|---|---|---|---|
| `[agents.codex]`, y lo mismo `claude-code` y `opencode`: `review_comments` | `"send"`: se pegan y, cuando se ve que el agente los tiene en su cuadro, se pulsa Intro. `"paste"`: se pegan, y el Intro lo pulsa el usuario. `"off"`: no se escribe nada | Sin poner: lo que diga la definición del agente, que hoy es `"paste"` en los tres (nota 0015, paquete P56) | Los comentarios siguientes que se manden, sin volver a lanzar el agente |

- **Manda más que la definición del agente**, para pedir de más o de menos. Es también como un test recorre el camino entero con `fake-agent`, con el Intro, sin tocar ninguna definición.
- **Se llama por lo que recibe el agente**, y va junto a su programa y sus argumentos. Los valores son los mismos que los de las definiciones, con las mismas palabras: las fijan los tests de cada crate, cada uno las suyas. Un test de aquí lee los tres archivos y comprueba que lo que piden hoy es lo que dice `ejemplo.toml` que pasa sin esta línea, y que los tres dan señal.
- **Sin poner es `None`, y no `"paste"`**: este crate no conoce las definiciones, y si dijera un valor taparía el de P61 el día que uno pase a `"send"`. Por eso `ReviewComments` no tiene `Default`.
- **Un valor que no vale** sigue las reglas del punto 3: se dice con su línea y es como si no estuviera. Lo demás de ese agente se usa.

  ```text
  línea 2, columna 19: `agents.codex.review_comments` tiene que ser "send", "paste" o "off"; se usa lo de serie de ese agente
  ```

  El precio es el de siempre: quien escriba mal `"off"` tiene lo de serie, que puede ser que se pulse Intro. No se manda nada solo, porque hace falta el botón, y la vista previa tiene que decir si se va a mandar o a pegar (P65).
- **`"send"` en un agente del que no se sabe cómo ver que los ha recibido** no se cumple: se pega sin Intro, y se dice. Lo decide `tg-agent`, y no este crate, que no sabe de quién hay señal. Hoy no pasa con ninguno de los tres, y el mismo test falla si llega uno sin ella: entonces hay que avisar también al leer el archivo.
- **`ReviewComments` es otro tipo que `tg_agent::CommentMode`**, con los mismos tres casos, por lo mismo que `InputSettings` (punto 2 del 2026-12-22): este crate está en la base y no depende de ninguno del workspace. Los junta quien usa los dos.

**Medido**, en Windows: los tests de `tg-settings`, 119 y los ocho de la vigilancia. Es nuevo uno, y otros seis ganan casos. Con cinco de los 28 cambios a propósito que cuenta la nota 0015 en el código y el ejemplo de este crate, y dos más en una definición, falla al menos un test con cada uno.
