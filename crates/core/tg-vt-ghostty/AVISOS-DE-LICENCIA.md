# Avisos de licencia de lo que lleva dentro libghostty-vt

Este crate enlaza libghostty-vt 1.0.2 de dos formas, y las dos llevan
dentro código de otros proyectos (nota 0004, línea 397):

- **Windows x64**: la DLL oficial (`ghostty-vt-1.0.2-x86_64-windows-gnu.zip`,
  que `cargo xtask fetch-native` deja en `target/native/ghostty-vt-1.0.2/`).
  El zip solo trae la licencia de Ghostty, MIT
  (`target/native/ghostty-vt-1.0.2/LICENSE`). Al repartir la DLL con la app
  hay que acompañarla de sus avisos.
- **Linux x86_64 y macOS arm64**: la biblioteca estática
  `lib/libghostty-vt.a`, que `cargo xtask build-ghostty` compila con Zig
  0.17.0 desde la etiqueta `vt-1.0.2` y deja en la misma carpeta, con la
  misma `LICENSE`. Esta no se reparte aparte: el enlazador la mete dentro de
  nuestro ejecutable, así que los avisos de lo que lleva tienen que ir con
  la app en esos dos sistemas.

Esta lista es el punto de partida para el paquete P26 del hito 1, que
prepara el empaquetado; no es todavía el archivo de avisos que se reparte.

Hecho el 2026-12-20: la parte de la DLL en el paquete P9 (primera parte),
sin descargar nada; la de la biblioteca estática en el P9 (segunda parte,
B), leyendo el `build.zig` de la etiqueta con `gh api`, sin bajar ni
compilar nada.

## Lo que se ha comprobado y lo que no

### En la DLL

Se buscaron cadenas de texto dentro de `target/native/ghostty-vt-1.0.2/bin/ghostty-vt.dll`,
sin ejecutarla:

- **simdutf**: está. Lleva la variable `SIMDUTF_FORCE_IMPLEMENTATION` y el
  mensaje «Unsupported CPU (no detected SIMD instructions)», que son de
  simdutf.
- **wuffs**: está. Lleva ocho nombres suyos, como `wuffs_base__image_decoder`
  y `wuffs_zlib`.
- **Highway** y **libc++**: no se encontró ningún nombre suyo (se buscaron
  `hwy`, `highway`, `std::__1`, `__cxa` y `libc++`). La DLL no trae sus
  símbolos: apunta a un `ghostty-vt.pdb` que no va en el zip. Que estén
  sale de la nota 0004, que lo da sin segunda comprobación, y de la lista
  de Paneflow de abajo, hecha para otra compilación. Sin comprobar en esta
  DLL.

### En la biblioteca estática

No se ha mirado la biblioteca compilada: solo existe en los runners de
Linux y macOS. Lo que lleva sale del `build.zig` del commit
`573c4a21e02311ae87844af26b6a7a179f82858e` (etiqueta `vt-1.0.2`), leído con
`gh api`; es una deducción del código, sin medir:

- **El código de libghostty-vt** (MIT) y **el runtime de Zig**: la
  biblioteca estática lleva dentro `compiler_rt` y el runtime de ubsan de
  Zig (`bundle_compiler_rt` y `bundle_ubsan_rt`, en
  `src/build/GhosttyLibVt.zig`, líneas 275 a 288). Zig es MIT.
- **simdutf** y **Highway**: se compilan como bibliotecas estáticas aparte y
  se juntan con la de libghostty-vt en un solo archivo
  (`CombineArchivesStep`, mismo archivo, líneas 357 a 368), porque SIMD
  viene encendido (`src/build/Config.zig`, opción `simd`) y no se usan las
  del sistema.
- **wuffs**: su código en C se compila dentro del módulo de libghostty-vt
  cuando las imágenes de kitty están en la compilación, que es lo de serie
  fuera de `freestanding` (`src/build/GhosttyZig.zig`, líneas 185 a 197, y
  `src/terminal/build_options.zig`, `kittyGraphics`).
- **libc++**: sus cabeceras sí se usan al compilar simdutf
  (`pkg/simdutf/build.zig`, líneas 14 a 23), pero las partes en C++ se
  compilan sin su biblioteca (`SIMDUTF_NO_LIBCXX` y `HWY_NO_LIBCXX`), y el
  `build.zig` dice que quien enlaza no necesita libc++
  (`src/build/GhosttyLibVt.zig`, líneas 630 a 637). Lo que entra es, como
  mucho, código de sus cabeceras compilado dentro de los objetos; la
  excepción de LLVM de su licencia permite repartirlo así sin sus avisos,
  pero se apunta igual, como hace Paneflow.
- **uucode y los datos de Unicode**: el módulo de libghostty-vt importa
  siempre, sin ninguna condición, las tablas de Unicode y uucode, que usa
  para los cortes de grafemas (`src/build/GhosttyZig.zig`, líneas 179 a
  183). uucode es MIT y sus tablas salen de la base de datos de caracteres
  de Unicode, con licencia `Unicode-3.0`, que exige repartir su aviso;
  Ghostty le da `MIT AND Unicode-3.0` (`build.zig.zon`, línea 195). uucode
  trae también la licencia del decodificador UTF-8 de Bjoern Hoehrmann
  (`licenses/LICENSE_Bjoern_Hoehrmann`, en su commit
  `1fb73433bba5d93366c57f23ff2e9d7939746500`, leído con `gh api`); no se ha
  mirado si ese decodificador entra en la biblioteca.
- **translate_c** (MIT): Ghostty lo da como enlazado en su propia lista
  (abajo).
- **Los datos de colores de X.Org** (MIT): `src/terminal/x11_color.zig` mete
  dentro, con `@embedFile`, el `rgb.txt` de X11 (línea 79), y
  `src/terminal/color.zig` lo usa al leer un nombre de color (línea 799).
- **El mapa de teclas de kitty de foot** (MIT): la tabla de
  `src/input/kitty.zig` está portada de foot (líneas 34 a 37), y el
  codificador de teclas la usa (`src/input/key_encode.zig`, líneas 9 y 10).
- **La biblioteca estándar de Zig**: lo que de ella se compila dentro del
  módulo, MIT como el runtime.

La lista del propio Ghostty: el commit trae
`deps/libghostty-vt-third-party.json`, que su paso `lib-vt-packages`
genera para cada destino soportado (`src/build/LibVtPackages.zig`, líneas 1
a 11). Da como enlazado (`"use": "linked"`) Highway 1.2.0, simdutf 9.0.0,
translate_c 2.0.0, uucode 0.2.0 y wuffs 0.4.0-alpha.10; aro solo se usa al
compilar. No lista lo que no llega como paquete: el runtime y la biblioteca
estándar de Zig, las cabeceras de libc++ y los datos de X.Org y de foot,
que están dentro del código de Ghostty. Para simdutf da `Apache-2.0 OR MIT`;
Paneflow añade `BSD-3-Clause` por su detección de CPU, y aquí se deja la de
Paneflow, que pide más.

Es decir, los cuatro de la nota 0004 que en la DLL, más el runtime y la
biblioteca estándar de Zig, uucode con los datos de Unicode
(`Unicode-3.0`), translate_c, los datos de colores de X.Org y el mapa de
teclas de foot. Todo esto sale del código; la biblioteca compilada está sin
mirar.

## Los cuatro de la nota 0004

| Componente | SPDX | Versión en la 1.0.2 | Dónde está el texto de la licencia |
|---|---|---|---|
| simdutf | `(Apache-2.0 OR MIT) AND BSD-3-Clause` | 9.0.0, según la lista de Ghostty de arriba, sin comprobar en lo compilado. En la compilación de Paneflow de libghostty-vt 1.0.1, también 9.0.0 | `reference/paneflow/native/libghostty/THIRD_PARTY_NOTICES.md`, sección «simdutf» (línea 339) |
| Highway | `Apache-2.0 OR BSD-3-Clause` | 1.2.0, commit `66486a10623fa0d72fe91260f96c892e41aceb06`, según la misma lista. En la de Paneflow, el mismo | El mismo archivo, sección «Highway» (línea 416); trae el texto de Apache-2.0 que sirve también para los demás |
| wuffs | `Apache-2.0 OR MIT` | 0.4.0-alpha.10, commit `7411f488fe2e2c205c3d3b3d28638b7356522930`, según la misma lista. En la de Paneflow, el mismo | El mismo archivo, sección «wuffs» (línea 665) |
| libc++ de LLVM, la que trae Zig | `Apache-2.0 WITH LLVM-exception` | Sin saber: la del Zig con el que se compiló la DLL; en la estática, la de Zig 0.17.0. En la de Paneflow, la de Zig 0.17.0 | El mismo archivo, sección «LLVM libc++ headers» (línea 705) |

Las SPDX salen de esa lista de Paneflow (copia de `reference/` en el commit
`c21ca1a098e8d384d561bc27dbb3af8e886642bf`, ver `docs/reference-pins.md`),
tablas «Artifact member inventory» y «Component license inventory», líneas
19 a 64. Es la lista de otro proyecto para libghostty-vt 1.0.1, compilada
por ellos de forma estática para `x86_64-pc-windows-msvc`; la DLL de aquí
es la 1.0.2 oficial, compilada para `windows-gnu`, y la estática de aquí es
la 1.0.2 compilada con la misma receta que Paneflow usa en Linux y macOS
(`native/libghostty/manifest.toml`, que da una sola lista de componentes,
`[[licenses]]`, para todos sus destinos). Las licencias de cada proyecto no suelen cambiar entre
versiones cercanas; las versiones sí.

## Otros que Paneflow lista y la nota 0004 no

La misma lista de Paneflow nombra más cosas dentro de la biblioteca: el runtime del
compilador de Zig (MIT), translate_c (MIT), uucode (MIT), la base de datos
de caracteres de Unicode (`Unicode-3.0`), el decodificador UTF-8 de Bjoern
Hoehrmann (MIT), los datos de colores de X.Org (MIT) y el mapa de teclas de
kitty de foot (MIT). Según el código de la 1.0.2 entran todos (arriba, «En
la biblioteca estática»), salvo el decodificador de Hoehrmann, que queda sin
buscar: uucode trae su licencia, pero no se ha mirado si su código entra.
Salvo el runtime de Zig, son del módulo de libghostty-vt, que es el mismo
en la DLL y en la estática (las dos salen de `initLib`, con `zig.vt_c`;
`src/build/GhosttyLibVt.zig`, líneas 113, 138 y 248), así que por el código
la DLL también los lleva. El runtime lo mete en la estática
`bundle_compiler_rt` (mismo archivo, líneas 275 a 281); en una biblioteca
compartida Zig lo enlaza sin que se le pida, así que se supone que la DLL
también lo lleva, sin comprobar. En la DLL no se ha buscado ninguno.

## Lo que falta para repartir la biblioteca (P26)

1. Las versiones exactas de cada componente en la 1.0.2. Las de Highway,
   simdutf, translate_c, uucode y wuffs las da la lista de Ghostty
   (`deps/libghostty-vt-third-party.json`, arriba); faltan las de libc++
   y del runtime de Zig, la de la base de datos de Unicode que llevan las
   tablas de uucode, y las de los datos de X.Org y del mapa de foot. Se
   leen con `gh api` sin bajar nada, como se hizo con el `build.zig`.
2. Comprobar Highway y libc++ en la DLL, con sus símbolos (el `.pdb` no
   viene en el zip) o con el código de su compilación; y comprobar en la
   estática, con `nm` o `ar t` en un runner, que lleva lo que dice el
   `build.zig`.
3. Reunir los textos completos en un archivo de avisos que vaya con la app
   en los tres sistemas, con la opción elegida en cada licencia doble
   (Paneflow usa MIT para wuffs y simdutf, y conserva la BSD-3-Clause que
   simdutf exige para su detección de CPU).
4. Los «Otros» entran en ese archivo, porque según el código van dentro;
   queda por ver el decodificador de Hoehrmann.
