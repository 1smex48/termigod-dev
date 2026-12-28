# 0002 — S1 y S1b: GPUI en Windows

- **Fecha:** 2026-11-30
- **Estado:** decidida el 2026-12-17, por delegación del usuario: seguir con GPUI y GPUI Kit, y lo que falta de S1 pasa al hito 1; ver "Decisiones (2026-12-17)", al final. Hasta entonces era una propuesta, y lo que sigue cuenta cómo se llegó. Lo medido apuntaba a seguir con GPUI; la decisión no se cerraba hasta pasar la lista de comprobación manual. Verificada el 2026-12-01: S1 todavía no ha pasado sus criterios; ver "Verificación (2026-12-01)". S1b se repitió con registro el 2026-12-02 y pasa; ver "S1b: repetición con registro". El job del runner de Windows corrió ese mismo día y pasa; ver "Runner de Windows". El 2026-12-04 se pasó a GPUI Kit 0.12.0 y Rust 1.100.1, sin diferencias claras en lo medido salvo dos pequeñas que se repiten; ver "Repetición con GPUI Kit 0.12.0 y Rust 1.100.1". El 2026-12-11 y el 2026-12-12 un agente hizo la lista de comprobación manual con teclado y ratón inyectados: pasan el dock, el teclado español, el IME japonés, el cambio de escala, Claude Code y dos horas con la app abierta, sin uso a mano; la CPU en reposo, medida por primera vez por ciclos de procesador, es estable con la máquina quieta y sin repintar nada: el 1,9 % de un núcleo a 240 Hz y el 0,8 % a 60 Hz; a 240 Hz baja a cerca de la mitad o menos mientras otro proceso gira sin parar, porque la cifra mide tiempo ocupando un núcleo y no trabajo; el contador de tiempos de Windows que usaban las medidas anteriores no vale para esta carga; quedan sin probar los dos monitores con distinta escala y la comparación con Windows Terminal; ver "Pruebas con entrada inyectada". Revisada el 2026-12-18 en la revisión del hito 0, por delegación del usuario: aceptada, y cambiada en qué estadístico decide la comparación con Windows Terminal, que se midió ese día (con el ConPTY de Windows no pasa; con el par 1.25 pasa en la mediana y en el percentil 90); ver "Decisiones (2026-12-18)", puntos 3 y 4.
- **Prototipos:** S1 ("GPUI Kit en Windows") y S1b ("Escribibilidad por agentes") de `docs/plan.md`.
- **Código:** `spikes/s1-gpui-kit/` (desechable, fuera del workspace, con su propio `Cargo.lock`). En esta copia no están los prototipos que cita esta nota, salvo los guiones de `tools/` de este, ni los datos en bruto de `0002-datos/`.

## Resumen

La app compila sin las librerías Spectre y sin activar rutas largas, y arranca con los tres paneles funcionando: dock con tres disposiciones que se guardan y se restauran, editor con un archivo de 200.000 líneas resaltado y un terminal donde corre PowerShell y arranca Claude Code hasta su primer diálogo.

En lo que se pudo medir sin manos no apareció ningún bloqueo, aunque no todo pasa con margen: la CPU en reposo depende de cómo se cuente y la latencia, de la cota que se mire. Cuatro de los seis criterios del plan pedían manos: teclas muertas e IME, monitores con distinto DPI, dos horas de uso y la comparación con Windows Terminal. El 2026-12-11 y el 2026-12-12 un agente los probó con teclado y ratón inyectados. Pasan las teclas muertas, AltGr y el IME japonés. La app aguantó dos horas abierta con Claude Code dentro sin caerse, manejada por el agente y no a mano. De los monitores con distinto DPI solo se pudo probar el cambio de escala, que pasa: no había segundo monitor. La comparación con Windows Terminal está sin hacer todavía. Las medidas enseñaron además que el contador de tiempos de Windows usado hasta entonces no vale para esta carga. Medida por ciclos de procesador y con la máquina quieta, la CPU en reposo es estable: el 1,9 % de un núcleo a 240 Hz y el 0,8 % a 60 Hz, sin repintar nada. Esa cifra es tiempo ocupando un núcleo, no trabajo: a 240 Hz baja a cerca de la mitad o menos mientras otro proceso gira sin parar, y lo más probable es que sea porque con la máquina quieta el núcleo va más despacio (en una prueba sin la app, el mismo cálculo tarda entonces en torno al doble). Ver "Pruebas con entrada inyectada".

**Decidido el 2026-12-17: seguir con GPUI y GPUI Kit.** Lo que falta de S1 pasa al hito 1; ver "Decisiones (2026-12-17)", al final. **Recomendación: seguir con GPUI y GPUI Kit.** Ni en lo medido ni en las pruebas con entrada inyectada aparece un fallo que obligue a pasar a Tauri 2. Había un dato en contra, que se valoró al decidir (punto 2 de "Decisiones (2026-12-17)"): en reposo, a 240 Hz y con la máquina quieta, la app ocupa un núcleo el 1,9 % del tiempo sin repintar nada, que es el 0,08 % de la máquina, y según el código ese coste está en GPUI, no en el prototipo. Mientras otro proceso gira sin parar baja a cerca de la mitad o menos: la cifra mide tiempo ocupando un núcleo, no trabajo, y lo más probable es que con la máquina quieta el núcleo vaya más despacio (en una prueba sin la app, el mismo cálculo tarda entonces en torno al doble). Quedan sin probar dos criterios del plan, los dos monitores con distinta escala y la comparación con Windows Terminal, y por confirmar a mano el teclado físico; la lista entera está en "Lo que sigue sin probar". El detalle y lo que la haría cambiar están en "Recomendación".

## S1: resultado criterio por criterio

| Criterio del plan | Resultado | En qué se basa |
|---|---|---|
| Compila con pasos escritos, en local | **Pasa** | 65 s en limpio (debug), 84 s (release). Pasos más abajo. |
| Compila en un runner de Windows | **Pasa** | `cargo build --locked`, en debug, en `windows-2025` y `windows-2022`: ejecución 46994784302 del 2026-12-02, sobre el commit `b9c0fc1`. Sin caché, 11 min 50 s y 10 min 24 s. Solo compila: no lanza la app. Detalle en "Runner de Windows". Con GPUI Kit 0.12.0 y Rust 1.100.1 salió también en verde, en la ejecución 47350409289 del 2026-12-04, sobre el commit `7f182ca`. |
| Teclas muertas del español en editor y terminal | **Pasa, con teclas inyectadas** | El 2026-12-11, los acentos, las tres teclas muertas y los diez símbolos de AltGr llegaron exactos al terminal y al editor, comparados carácter a carácter. Las teclas se enviaron por código de exploración, no desde el teclado físico. Ver "Pruebas con entrada inyectada". |
| IME CJK en editor y terminal | **Pasa, con el IME japonés de Microsoft** | El 2026-12-12, en los dos paneles la composición se ve subrayada en el cursor, los candidatos salen junto al cursor y el texto confirmado llega entero (`日本`, comprobado por sus códigos). Teclas inyectadas. Chino y coreano, sin probar. |
| Monitores con distinto DPI | **A medias** | El cambio de escala con la app abierta, de 125 % a 150 % y vuelta, pasa (2026-12-12). Arrastrar la ventana entre dos monitores con distinta escala sigue sin probar: solo había una pantalla. |
| Dos horas sin caídas | **Pasa, sin uso a mano** | El 2026-12-12 la app estuvo abierta 120 minutos con Claude Code dentro: no se cayó ni dejó de responder en ninguna de las 121 muestras, una por minuto, y se cerró sin error, según vio el agente. La memoria privada pasó de 430 a 483 MB, en escalones y sin crecer entre ellos. La manejó un agente con teclas inyectadas, con ratos largos en reposo; no fue una persona trabajando. Ver "Pruebas con entrada inyectada". Antes de esa sesión solo había, según la propia sesión del prototipo, unos 20 arranques, casi todos de menos de tres minutos y uno de varios minutos en reposo, sin ninguna caída, con registros de seis; y un intento del 2026-12-11, con la app 64 minutos abierta y vigilada solo los últimos 15 (16 muestras), que se cortó sin que quedara apuntado por qué. |
| CPU en reposo bajo 1 % | **Sobre la máquina, pasa. Sobre un núcleo y con la máquina quieta, a 240 Hz no pasa y a 60 Hz sí (medido solo enchufado)** | Sobre la máquina, que tiene 24 núcleos lógicos (lo que muestra el Administrador de tareas), pasa con margen: 0,07 % el 2026-11-30 y, el 2026-12-04, como mucho 0,125 % en ocho medidas de 60 s con 0.12.0 y 0,169 % en otras ocho con 0.11.0. Sobre un solo núcleo, depende de la medida. El 2026-11-30 dio 1,77 % en una medida de 60 s, por encima del umbral, y 0,9 % en una repetición de 10 s, por debajo. El 2026-12-04, con 0.12.0, dio de 0,26 a 2,99 % en ocho medidas de 60 s, con una mediana de 0,47 %; tres de las ocho pasan del 1 %. Con 0.11.0 dio de 0,13 a 4,06 %, y dos de ocho pasan del 1 %. El ruido es mayor que el umbral: con la mediana pasa y con cada medida suelta, no siempre. El plan no decía sobre qué base se mide. Cero repintados en 60 s con el foco en el terminal, en todas las medidas; ver "Repetición con GPUI Kit 0.12.0 y Rust 1.100.1". Todas esas cifras son del contador de tiempos de Windows, que con esta carga no vale: el 2026-12-12, con la ventana delante y el portátil enchufado, dos medidas iguales de 60 s a 240 Hz dieron 0,00 y 6,28 % de un núcleo. Medido ese día por ciclos de procesador, enchufado (en 22 de las 72 ventanas a 240 Hz y en la medida del editor la corriente no quedó apuntada), en ventanas de 10 s, sin repintar nada y con la máquina quieta: a 240 Hz, el 1,9 % de un núcleo, con 72 ventanas entre el 1,40 y el 2,05 %; a 60 Hz, el 0,8 %, con 24 ventanas entre el 0,65 y el 0,82 %; con el foco en el editor, el 2,5 % a 240 Hz en una sola medida. A 240 Hz baja a cerca de la mitad o menos mientras otros procesos o hilos giran sin parar. Ese día: entre el 0,84 y el 1,05 % en 9 ventanas con cuatro procesos girando, y entre el 0,68 y el 0,82 % en 12 ventanas mientras corría otra prueba; 20 de esas 21 quedan por debajo del 1 %. El 2026-12-13, enchufado: entre el 0,66 y el 0,70 % en 20 ventanas, en dos series, con uno o con cuatro hilos girando, frente a entre el 1,7 y el 1,8 % con la máquina quieta. Con batería, ese mismo día: con la máquina quieta, entre el 1,9 y el 2,2 % de mediana según la serie, con ventanas de hasta el 3,0 %; y con un solo hilo girando baja menos, a entre el 0,87 y el 1,43 % en 8 ventanas, 6 de ellas por encima del 1 %. La cifra es tiempo ocupando un núcleo, no trabajo: lo más probable es que salga más alta con la máquina quieta porque entonces el núcleo va más despacio (en una prueba sin la app, el mismo cálculo tarda en torno al doble). Con trabajo corriente en la máquina no se midió. Sobre la máquina, el 0,08 % a 240 Hz y el 0,03 % a 60 Hz. Ver "CPU en reposo: medida por ciclos de procesador", en "Pruebas con entrada inyectada". La base se decidió el 2026-12-17: un núcleo, con la máquina quieta y enchufado. Con esa base S1 no cumple el 1 % a 240 Hz, y el presupuesto del plan toma como tope contra regresiones el 2,5 % a 240 Hz y el 1 % a 60 Hz; ver "Decisiones (2026-12-17)". |
| Tecla a pantalla a un fotograma como mucho de Windows Terminal | **Pendiente; pasa al hito 1** | Sin hacer todavía. Nuestra parte, a 240 Hz: 3,3 ms de mediana y 5,9 ms en el percentil 99 de tecla a terminal pintado, antes de presentar el fotograma; 9,7 ms en el percentil 99 con la cota superior. Un fotograma de esta pantalla dura 4,2 ms. Repetido dos veces el 2026-12-12: a 240 Hz, 3,05 y 2,05 ms de mediana y 5,67 y 5,88 ms en el percentil 99; a 60 Hz, 9,02 y 2,45 ms de mediana y 17,99 y 18,84 ms en el percentil 99, con fotogramas de 16,7 ms. |

## S1b: resultado

| Criterio del plan | Resultado |
|---|---|
| Al menos dos de tres tareas compilan y funcionan en cinco iteraciones o menos | **Pasa**, en la repetición del 2026-12-02, con registro de cada compilación: tres de tres, en 4, 4 y 1 iteraciones. Ver "S1b: repetición con registro". La primera pasada, que es la tabla de abajo, pasaba según la propia sesión y sin registro que lo respaldara. |

| Pieza | Compilaciones hasta que compiló | Errores | Funcionó al ejecutarla |
|---|---|---|---|
| Dock, tres disposiciones, guardar y restaurar | 1 | 0 | Sí, a la primera |
| Editor con 200.000 líneas y resaltado | 1 | 0 | Sí, a la primera |
| Terminal (alacritty + PTY + teclado) | 1 | 0 (3 avisos: dos nombres obsoletos y un `use` de sobra) | Sí, a la primera |

Cinco matices para leer bien este resultado:

- Antes de escribir se leyeron unos 25 archivos de `reference/`. Es el método que pide `AGENTS.md` y es lo que hizo que compilara a la primera. Los dos nombres obsoletos (`on_scroll_wheel`, `ScrollWheelEvent`) son justo los dos que se escribieron de memoria.
- El agente fue el modelo más capaz disponible. Con uno menor el número de iteraciones puede subir.
- "Funcionó" es lo que se pudo ver con capturas de la ventana y volcados de texto. Arrastrar pestañas y divisores con el ratón no se probó.
- No se guardó la salida de las compilaciones de cada pieza. Solo queda el registro de la primera compilación del esqueleto (`0002-datos/build1.log`), y el código en disco ya no es el de la primera compilación: hoy usa `on_scroll` y `ScrollEvent` y compila sin avisos de código; queda un aviso del enlazador al crear el `.lib` y el `.exp`.
- No fue "un agente con solo `reference/`", como pide el plan: lo escribió la misma sesión que diseñó el prototipo, y `alacritty_terminal` y `portable-pty` se leyeron en la caché de cargo.

## S1b: repetición con registro

La primera pasada no cumplía el enunciado del plan ni dejó registro. El 2026-12-02 se repitió con tres tareas nuevas y pequeñas, cada una dada a un agente nuevo que solo podía leer `reference/` y los fuentes del registro de cargo. Todo se guardó en `spikes/s1b-escribibilidad/`, y el método, en su `README.md`.

- **Qué cuenta como iteración:** una llamada a `iterar.ps1`. Guarda una copia de los fuentes con su hash, compila con `cargo build --offline`, ejecuta el programa con una autoprueba y compara el volcado que escribe con uno esperado. El agente no puede compilar ni ejecutar de otra forma. El máximo son ocho; el criterio, cinco.
- **Qué cuenta como "funciona":** la app abre su ventana, se inyecta a sí misma una secuencia fija de teclas con `Window::dispatch_keystroke`, escribe su estado en un JSON, y ese JSON es igual al esperado.
- **Modelo:** `claude-sonnet-5-5`, menor que el de la primera pasada. Estaba previsto repetir con el modelo mayor la tarea que no pasara. No hizo falta.

| Tarea | Iteraciones | Primera que compila | Primera que funciona | Líneas |
|---|---|---|---|---|
| `t1-lista`: lista virtual de 100.000 filas, con teclado y marcas | 4 | 1 | 4 | 319 |
| `t2-rejilla`: rejilla de 80 por 24 pintada a mano, con el texto por el camino del IME | 4 | 2 | 4 | 534 |
| `t3-paleta`: paleta de comandos con el campo de texto de GPUI Kit | 1 | 1 | 1 | 281 |

**Las tres pasan en cinco iteraciones o menos. El criterio pedía dos.**

Un verificador independiente intentó tumbarlo y no pudo. Los registros, los hashes de cada copia, las fechas de `target/` y las transcripciones de los agentes cuentan lo mismo. Ejecutó cada programa dos veces más y los seis volcados son iguales al esperado. Según las transcripciones, ningún agente compiló ni ejecutó fuera del guion ni leyó carpetas prohibidas. Los registros de cada iteración, y que ningún intento usa `unsafe`, `unwrap()` ni `.expect()`, los comprobó además la sesión que aplicó estas correcciones.

Lo que este resultado no demuestra:

- **Una ejecución por tarea y un solo modelo.** No hay medida de variabilidad.
- **Las tareas son pequeñas:** un archivo de 281 a 534 líneas, en un crate suelto con las dependencias ya compiladas. Nada de capas, `CoreHandle` ni tokio.
- **Las iteraciones miden sobre todo la autoprueba, no la interfaz.** En `t1` la interfaz compiló y arrancó a la primera, y los tres fallos fueron de la autoprueba. En `t2` hubo un error real de compilación (E0119, por implementar `IntoElement` a mano) y dos fallos de la autoprueba.
- **"Funciona" es un volcado que escribe una autoprueba hecha por el mismo agente.** Las teclas se inyectan dentro de la app, con el IME simulado: no pasan por el teclado, AltGr, las teclas muertas ni un IME real. Eso sigue en la lista manual.
- **Lo visual solo se vio en el estado inicial**, en una captura por tarea. En `t3`, la línea de comandos ejecutados sale cortada por abajo: el contenido no cabe en la ventana de 640 por 480.
- **No se puede separar lo que el modelo ya sabía de GPUI de lo que leyó en `reference/`.**
- Que no hubo ejecuciones fuera del guion se apoya en las transcripciones y en `target/`. El sistema operativo no permitió un recuento independiente.

Defectos menores que encontró el verificador, por si algo de esto se reutiliza:

- `t2` no pinta fondos por celda y coloca el texto por fila, no por celda. Las columnas solo cuadran mientras todos los glifos tengan el avance de la fuente fijada. Una vista de terminal real no puede hacerlo así.
- La autoprueba de `t3` espera el fotograma posterior a la última tecla de una forma que solo funciona porque el cursor del campo parpadea. No puede dar un aprobado falso: sin ese repintado fallaría por tiempo.
- En `t1`, los campos del volcado son identificadores en español.

**Una trampa de GPUI sin documentar**, en la que cayeron `t1` y `t2`: `WindowHandle<V>::update` presta la vista raíz, y llamar a `dispatch_keystroke` dentro provoca un pánico por doble préstamo (`entity_map.rs:192`). Se evita con `AnyWindowHandle`.

## Cómo compilar desde cero

Las órdenes de abajo son del prototipo y en esta copia no funcionan, porque no está. Requisitos:

- rustup con el toolchain 1.100.1 (lo fija `rust-toolchain.toml` de la raíz, que también vale dentro de `spikes/` salvo en S1b, S3, S3b y S3c, que fijan el suyo). Hasta el 2026-12-04 era la 1.98.0, con la que se midieron los tiempos de compilación de abajo.
- Visual Studio Build Tools 2022 con las herramientas de C++ x64 (MSVC 14.44) y el SDK de Windows 10.0.26100. El SDK hace falta por `rc.exe`: GPUI incrusta un manifiesto en el ejecutable.
- Conexión a internet la primera vez, para descargar las dependencias.

No hacen falta: las librerías Spectre de MSVC, CMake (ningún crate del árbol de Windows lo usa), activar rutas largas (la ruta más larga mide 184 caracteres en `target/` y 220 en el registro de cargo, con 40 de margen para esta carpeta de usuario) ni MSVC 14.50. La nota 0001 pedía confirmar estos puntos.

```powershell
cd spikes\s1-gpui-kit
```

```powershell
cargo build --release
```

```powershell
.\target\release\s1-gpui-kit.exe
```

Alt+1, Alt+2 y Alt+3 cambian de disposición; también hay tres botones arriba. Lo que la app escribe va a `spikes/s1-gpui-kit/state/` (ignorado por git): `layouts.json` con las disposiciones y `big_200k.rs`, el archivo generado.

## Tiempos de compilación

Máquina: Intel Core Ultra 9 275HX (24 núcleos lógicos), 63 GB de RAM, Windows 11 (10.0.26100), Rust 1.98.0. Una medida por línea.

| Qué | Tiempo |
|---|---|
| Resolver dependencias (`cargo generate-lockfile`) | 4,2 s |
| Descargarlas (`cargo fetch`), con 170 de los 809 crates ya en caché | 24,9 s |
| Compilación limpia, debug (424 crates) | 64,9 s |
| Compilación limpia, release | 83,7 s |
| Incremental tras tocar un archivo del prototipo, debug | 3,0 a 3,2 s |
| Incremental tras tocar un archivo del prototipo, release | 3,7 s |
| Sin cambios | 0,5 s |
| Tamaño de `target/` tras compilar debug y release una vez | 4,6 GB |
| Ejecutable | 51 MiB en debug, 28 MiB en release |

El incremental es lo que importa para el trabajo diario con agentes: de 3 a 4 segundos por vuelta. En el proyecto real las vistas vivirán en crates propios, así que esta cifra es el suelo, no el techo.

## Medidas de ejecución

Todas en release, con la pantalla interna del portátil (2560 × 1600, 240 Hz, escala 125 %). La ventana podía estar tapada por otras durante las medidas. El script no registra si era la ventana activa ni el estado de energía; por la cadencia de 4,17 ms de los registros lo era, pero es una deducción. En las medidas del 2026-12-12 el script sí apunta si la ventana seguía delante; el estado de energía lo apuntó el agente a mano. Ver "Pruebas con entrada inyectada". El script que las repite es `spikes/s1-gpui-kit/tools/measure.ps1`. Los datos crudos se guardaron en `0002-datos/`; el recorrido del editor no dejó registro, y de la fila del archivo pequeño solo queda el de repintados.

Las medidas principales se tomaron con un binario anterior a los últimos cambios de `terminal_panel.rs` y `layouts.rs`. Con el binario final solo se hizo una comprobación corta, de 20 teclas y 10 s de reposo, con valores coherentes. Antes de fijar líneas base hay que repetirlas con el binario definitivo.

Las cifras de fotogramas valen para 240 Hz, con la ventana activa y sin ahorro de batería: GPUI pinta alineado con el refresco y limita a unos 30 fotogramas por segundo las ventanas inactivas (ver "Hallazgos que afectan al diseño").

### CPU en reposo

Los tres paneles abiertos, sin tocar nada tras 20 segundos de asentamiento. La primera fila se midió durante 60 segundos, la segunda durante 30 y la tercera durante 10; de la tercera solo queda el registro de repintados, no el de CPU ni el de memoria. Solo se mide el proceso de la app, no PowerShell ni los `conhost`.

| Situación | CPU del proceso | Repintados |
|---|---|---|
| Foco en el terminal | 1,06 s de CPU en 60 s: 1,8 % de un núcleo, 0,07 % de la máquina | 0 del terminal, 0 de la ventana |
| Foco en el editor (cursor parpadeando) | 1,9 % de un núcleo, 0,08 % de la máquina | 2 por segundo, los del parpadeo |
| Foco en el terminal, editor con un archivo pequeño | 1,0 % de un núcleo, 0,04 % de la máquina | 0 |

Una repetición corta de la primera fila (10 s) dio 0,9 % de un núcleo, así que ese día la cifra bailó entre el 0,9 % y el 1,8 %. La repetición del 2026-12-04, con ocho medidas de 60 s por versión, dio de 0,13 a 4,06 %; ver "Repetición con GPUI Kit 0.12.0 y Rust 1.100.1".

El consumo que queda sin repintar nada viene de cómo trabaja GPUI en Windows: un hilo despierta a la ventana en cada refresco de pantalla (240 veces por segundo aquí) para preguntar si hay algo que pintar. En un monitor de 60 Hz debería ser menor. Se midió el 2026-12-12 por ciclos de procesador, con este panel puesto a 60 Hz: el 0,8 % de un núcleo, frente al 1,9 % a 240 Hz, los dos con la máquina quieta; a 240 Hz baja a cerca de la mitad o menos mientras otro proceso gira sin parar. Las cifras de CPU de este apartado son del contador de tiempos de Windows y, una a una, no valen. Ver "Pruebas con entrada inyectada".

### Memoria

| Situación | Conjunto de trabajo | Memoria privada |
|---|---|---|
| Tres paneles, editor con 200 líneas | 90 MB | 66 MB |
| Tres paneles, editor con las 200.000 líneas (8,6 MB de texto) | 466 MB | 434 MB |

Aparte, y fuera de nuestro control: el proceso de PowerShell ocupa 84 MB y los dos `conhost` que crea ConPTY, 24 MB entre ambos.

**El archivo grande cuesta unos 376 MB, cerca de 44 veces su tamaño.** Es el dato más incómodo del prototipo. Probablemente por el resaltado de tree-sitter, el editor de GPUI Kit guarda mucho más que el texto; no se midió con el resaltado apagado. No impide nada del hito 1, que no lleva editor, pero hay que tenerlo presente para el hito 3.

### Arranque

Desde que empieza `main` hasta cada hito, en dos arranques seguidos:

| Hito | Primer arranque | Segundo |
|---|---|---|
| Primer render de la ventana | 246 ms | 128 ms |
| Primer pintado del terminal tras los primeros bytes del pseudoterminal | 279 ms | 160 ms |

Esos primeros bytes llegan a los 230 y 111 ms, antes del primer render, y probablemente son de ConPTY y no de PowerShell; no se miraron. Crear el estado del editor con las 200.000 líneas tarda 7 ms; el análisis de sintaxis ocurre después, sin bloquear la ventana, y gasta unos 2,4 s de CPU. El tiempo hasta ver el prompt depende de lo que tarde PowerShell en arrancar y no se midió, ni tampoco un arranque en frío tras reiniciar.

### De tecla a fotograma

**Método.** Un script envía 120 pulsaciones (60 veces `x` y 60 veces Retroceso, una cada 120 ms) a la ventana con `PostMessage(WM_KEYDOWN)`. Entran por el bucle de mensajes de GPUI igual que las de un teclado. Con `S1_PERF_LOG`, la app apunta cuatro instantes por pulsación, contados desde que GPUI se la entrega: cuándo quedó escrita en el PTY, cuándo se leyó y aplicó el eco de PowerShell, cuándo terminó de pintarse el terminal en un fotograma posterior a esa lectura, todavía antes de presentarlo, y cuándo empezó el fotograma siguiente. Da por eco la primera lectura del pseudoterminal tras la escritura, sin mirar su contenido.

| Tramo | Mediana | p95 | p99 | Máximo |
|---|---|---|---|---|
| Tecla → escrita en el PTY | 0,03 ms | 0,14 ms | 0,21 ms | 0,37 ms |
| Tecla → eco leído y aplicado a la rejilla | 0,43 ms | 0,78 ms | 1,68 ms | 7,32 ms |
| Tecla → fotograma pintado | 3,33 ms | 5,32 ms | 5,89 ms | 11,68 ms |
| Tecla → inicio del fotograma siguiente | 7,07 ms | 8,93 ms | 9,72 ms | 15,58 ms |
| Eco leído → fotograma pintado | 2,94 ms | 4,53 ms | 5,06 ms | 5,49 ms |

**Qué no mide.** El recorrido del teclado físico hasta la cola de mensajes, ni desde que GPUI entrega el fotograma hasta que la pantalla lo muestra. Tampoco lo que va después del instante "pintado": el resto del pintado de la ventana, el dibujado y la presentación. Ni lo que va antes del instante cero, según se lee en el código: la espera de la tecla en la cola de mensajes y el dibujado que GPUI puede hacer antes de entregarla. GPUI presenta nada más pintar, sin esperar; se supone que después el compositor de Windows lo enseña en el siguiente refresco, hasta 4,2 ms más en esta pantalla, pero no se midió. "Inicio del fotograma siguiente" es una cota superior de cuándo se presentó.

**Cómo leerlo.** Casi todo el tiempo es espera al siguiente refresco: GPUI pinta alineado con la pantalla y, a 240 Hz, eso son 2 ms de media. La primera respuesta del pseudoterminal llega en 0,43 ms de mediana y 1,68 ms en el percentil 99. En un monitor de 60 Hz la espera media sería de unos 8 ms, igual que en cualquier terminal que pinte con el refresco. Para comparar de verdad con Windows Terminal hace falta un método externo que valga para los dos; está en la lista manual.

Por lo mismo, a 60 Hz el percentil 99 de pseudoterminal leído a fotograma rondaría los 17 ms, el doble del objetivo de 8 ms del plan. Era una deducción del código; medido dos veces el 2026-12-12, dio 16,90 y 18,36 ms. Ese presupuesto hay que expresarlo en refrescos de pantalla, no en milisegundos.

### Editor con 200.000 líneas

Un recorrido automático mueve el cursor 53 líneas en cada fotograma, de modo que cada fotograma pinta líneas nuevas, durante 1.200 fotogramas. Recorre así 63.600 líneas, el primer tercio del archivo, sin ajuste de línea y sin editar; el archivo es sintético, con un mismo bloque de código repetido. De este recorrido no quedó registro.

| Compilación | Mediana entre fotogramas | p95 | p99 | Máximo |
|---|---|---|---|---|
| Release | 4,17 ms | 4,26 ms | 4,48 ms | 7,03 ms |
| Debug | 4,52 ms | 4,81 ms | 5,10 ms | 6,63 ms |

La mediana en release, 4,17 ms, es exactamente un refresco a 240 Hz. El máximo, 7,03 ms, son casi dos refrescos, así que algún fotograma se perdió; en debug la mediana ya pasa de un refresco. Saltar a la línea 150.000 o a la 199.990 es inmediato y el resaltado es correcto. El desplazamiento con la rueda del ratón no se probó.

### Salida masiva en el terminal

40.000 líneas (unos 4 MB) generadas por PowerShell en 2,0 s. Durante la ráfaga el terminal pintó entre 219 y 240 fotogramas por segundo: unas 39.700 lecturas del PTY se agruparon en unos 480 fotogramas. La prueba de 100 MB del presupuesto no se hizo; le toca a S4.

## Líneas base frente al presupuesto del plan

| Métrica del plan | Objetivo | Medido en S1 |
|---|---|---|
| De bytes del PTY leídos a fotograma | p99 ≤ 8 ms; desde el 2026-12-17, ≤ 2 refrescos (ver "Decisiones (2026-12-17)") | Entre 5,06 ms (terminal pintado, antes de presentar) y 8,71 ms (cota superior), a 240 Hz. El objetivo no queda demostrado. El 2026-12-04, en la repetición con 0.11.0 y 0.12.0, la cota inferior pasó de 8 ms en 3 de 16 medidas, todas en las rondas 1 a 3; ver "Repetición con GPUI Kit 0.12.0 y Rust 1.100.1". El 2026-12-12, dos medidas por frecuencia: 4,81 y 5,11 ms pintado y 8,55 y 8,65 ms con la cota superior, a 240 Hz; 16,90 y 18,36 ms, y 33,47 y 34,20 ms, a 60 Hz. |
| De tecla a píxel | No peor que Windows Terminal más un fotograma | 3,3 ms de mediana y 5,9 ms p99 hasta terminal pintado; 9,7 ms p99 con la cota superior. A 240 Hz. Sin comparar. El 2026-12-12, dos medidas por frecuencia: 3,05 y 2,05 ms de mediana y 5,67 y 5,88 ms p99 a 240 Hz; 9,02 y 2,45 ms, y 17,99 y 18,84 ms, a 60 Hz. |
| Throughput VT sin interfaz | ≥ 0,9× alacritty | Sin medir (es de S3) |
| Inundación de 100 MB | Bajo 16 ms por fotograma | Solo 4 MB: entre 219 y 240 fotogramas por segundo, una media de 4,2 a 4,6 ms según el segundo. Duración máxima de un fotograma, sin medir. |
| Arranque en frío hasta el prompt | ≤ 400 ms | 137 a 279 ms en los registros guardados (160 y 279 en los dos arranques de la medida principal) hasta el primer pintado del terminal con bytes del pseudoterminal; el prompt y el frío de verdad, sin medir |
| Memoria | ≤ 150 MB con un terminal | 90 MB con los tres paneles y un archivo pequeño; 466 MB con el archivo de 200.000 líneas |
| En reposo | Sin repintados; desde el 2026-12-17, también un tope de CPU (ver "Decisiones (2026-12-17)") | 0 repintados en 60 s con el foco en el terminal; 2 por segundo con el foco en el editor, por el parpadeo del cursor. El 2026-12-12, igual en tres de cuatro medidas; en la otra, a 60 Hz, 1 repintado en 60 s con el foco en el terminal, y su fase del editor no vale |

## Repetición con GPUI Kit 0.12.0 y Rust 1.100.1 (2026-12-04)

GPUI Kit 0.12.0 y `gpui-pre` 0.3.15 salieron el 2026-11-30. El 2026-12-04 se pasó el prototipo a esa pareja en la rama `migrar-gpui-0.12` y se midió contra 0.11.0 en la misma sesión, alternando las dos versiones.

**Qué cambió.**

- `gpui-component` y `gpui-kit-assets` pasan a `=0.12.0`, y `gpui-pre` y `gpui-pre-platform`, a `=0.3.15`. El código del prototipo no cambia: ninguna línea de `src/`.
- `gpui-pre` 0.3.15 necesita un Rust más nuevo. Con 1.98.0, `gpui-pre-macros` 0.3.15 no compila: `error[E0658]: use of unstable library feature trim_prefix_suffix`. El proyecto pasa a Rust 1.100.1, salvo S1b, S3, S3b y S3c (ver abajo): `rust-toolchain.toml`, `rust-version` del workspace y la tabla de `AGENTS.md`. Se fija la 1.100.1 y no la 1.100.0 porque esta trae una regresión de inferencia de tipos que la 1.100.1 arregla, según las notas de versión de Rust. La 1.99 no se probó.
- En el `Cargo.lock` del prototipo entran 43 paquetes y salen 59: de 810 a 794. De los que entran, 40 sustituyen a versiones viejas del mismo paquete, que son 43 porque `resvg`, `usvg` e `imagesize` pasan de dos versiones a una; los otros 3 (`fontdb` 0.24, `harfrust` 0.12 y `xxhash-rust`) entran sin que salga ninguna versión con su nombre. Salen 16 sin sustituto. En Windows se compilan 407 crates en lugar de 424: salen 23 y entran 6. La mayor parte viene de `usvg` 0.49, que cambia `rustybuzz` por `harfrust` 0.12 y `skrifa` 0.44 y junta en una las dos versiones de `resvg` y `usvg`. Salen `rustybuzz` y cuatro dependencias suyas (`core_maths`, `unicode-bidi-mirroring`, `unicode-ccc` y `unicode-properties`), el duplicado de `resvg`, `usvg` e `imagesize`, la familia `windows` 0.58 y las versiones viejas que estaban duplicadas de `png` (0.17), `gif` (0.13), `zune-jpeg` y `zune-core` (0.4), `kurbo` (0.11), `svgtypes` (0.15), `roxmltree` (0.20), `hashbrown` (0.16) e `itertools` (0.13). Entran a compilarse `harfrust` 0.12, `skrifa`, `read-fonts`, `font-types`, `bytemuck_derive` y `xxhash-rust`; de ellos, solo `harfrust` 0.12 y `xxhash-rust` son nuevos en el `Cargo.lock`.
- `rustybuzz` sale también del perfil `dev`, porque ya no está en el árbol y cargo avisaba de que no correspondía a ningún paquete.
- Con Rust 1.100.1 ya no sale el aviso del enlazador al crear el `.lib` y el `.exp`. La compilación termina sin ningún aviso.

**Rust 1.100 y el resto del repositorio.**

- `cargo xtask check` pasa con 1.100.1: formato, capas, lints, clippy y 77 tests (74 de `xtask` y 3 de `tg-types`).
- Desde cargo 1.100, `OUT_DIR` es `target/<perfil>/build/<paquete>/<hash>/out`, un nivel más hondo que antes; así quedan las carpetas tras compilar con 1.100.1. El `build.rs` de S3, S3b y S3c sube tres niveles desde `OUT_DIR` para dejar `ghostty-vt.dll` junto al ejecutable. Con 1.100 la dejaría en `target/<perfil>/build/`. Esto se deduce del código y no se ha ejecutado. Por eso cada uno de los tres lleva su propio `rust-toolchain.toml`, fijado a 1.98.0, con la que se midieron. Ese archivo no entra en el hash de fuentes de ninguno. El job de CI de S3 lo lee al instalar el toolchain y lo fija con `RUSTUP_TOOLCHAIN` para todos sus pasos, también los que no corren en la carpeta del prototipo.
- S4 y S5 compilan con 1.100.1 sin avisos. Solo se compilaron; no se ejecutó nada.
- S1b se queda en 0.11.0 y 0.3.14, en la plantilla y en las tres tareas, y en Rust 1.98.0, con su propio `rust-toolchain.toml`: esa pareja no se ha compilado con 1.100.1. Si se repite, `reference/` ya no estará en esa pareja: habrá que pasar la plantilla a 0.12.0 y borrar ese `rust-toolchain.toml`, o volver a clonar las copias antiguas (ver `docs/reference-pins.md`).

**Cómo se midió.** Con las mismas herramientas que las medidas de arriba:

- `tools\measure.ps1`, ocho veces con cada versión, en dos tandas separadas por una hora y alternando el orden. Rondas 1 a 4: 0.11.0 primero en la 1 y la 2, y 0.12.0 primero en la 3 y la 4. Rondas 5 a 8: 0.11.0 primero en la 5 y la 7, y 0.12.0 primero en la 6 y la 8. Los resúmenes guardados no llevan hora; el orden sale de la hora de modificación de los registros originales, que quedan fuera de git, y está anotado en el README de los datos.
- El recorrido del editor (`scrollbench:1200` del guion, tras 8 s de espera), doce veces con cada versión, también alternando: cuatro tras las rondas 1 a 4 y ocho tras las rondas 5 a 8.

Todo en release, en la pantalla interna; el refresco era de 240 Hz, como confirma la cadencia de 4,17 ms del recorrido. Según quien midió, el cargador estaba enchufado y no había ningún lector de pantalla abierto. Ni el script ni los datos guardados registran el estado de energía, el lector de pantalla ni si la ventana era la activa. Mientras corrían las rondas 5 a 8 y la segunda tanda del recorrido, la sesión que las lanzó seguía trabajando en la máquina: editaba textos y ejecutaba scripts cortos. No se registró qué más corría en las rondas 1 a 4. El ejecutable de 0.11.0 es el de `main`, compilado con Rust 1.98.0 desde los fuentes actuales (cargo lo dio por al día); el de 0.12.0 se compiló con 1.100.1. Por eso cada diferencia mezcla dos cambios: la versión de GPUI y la de Rust. Los datos crudos se guardaron en `0002-datos/repeticion-0.12/`.

Rango de las ocho rondas de cada versión, con la mediana donde ayuda. La columna p es la de una prueba de rangos exacta de dos colas (Mann-Whitney) entre las dos versiones. Se comparan unas veinte medidas, así que una p suelta por debajo de 0,05 puede salir por azar.

| Medida | 0.11.0 | 0.12.0 | p |
|---|---|---|---|
| Memoria privada tras 20 s | 431,2 a 431,6 MB | 431,1 a 431,7 MB | 0,62 |
| Memoria privada tras el reposo con el foco en el editor | 431,5 a 432,0 MB; mediana 431,85 | 432,0 a 432,7 MB; mediana 432,3 | 0,0005 |
| CPU gastada en los 20 s de arranque | 2,02 a 2,48 s; mediana 2,23 | 2,02 a 3,41 s; mediana 2,29 | 0,52 |
| Reposo con el foco en el terminal (60 s), % de un núcleo | 0,13 a 4,06; mediana 0,49 | 0,26 a 2,99; mediana 0,47 | 0,74 |
| Repintados en esos 60 s | 0 | 0 | |
| Reposo con el foco en el editor (30 s), % de un núcleo | 0,62 a 5,52; mediana 1,07 | 0,47 a 4,16; mediana 1,41 | 0,46 |
| Repintados de la ventana con el foco en el editor (27 s) | 52 a 53 | 52 a 53 | |
| Primer render de la ventana, primer arranque de las rondas 1 y 5 | 321 y 322 ms | 267 y 291 ms | |
| Lo mismo, primer arranque de las otras seis rondas | 129 a 136 ms; mediana 132,5 | 125 a 130 ms; mediana 126 | 0,004 |
| Primer pintado del terminal con bytes del pseudoterminal, primer arranque de las rondas 1 y 5 | 366 y 357 ms | 302 y 322 ms | |
| Lo mismo, primer arranque de las otras seis rondas | 162 a 168 ms; mediana 166,5 | 157 a 162 ms; mediana 160 | 0,004 |
| Lo mismo, segundo arranque de cada ronda | 161 a 173 ms; mediana 167,5 | 163 a 169 ms; mediana 164,5 | 0,39 |
| Tecla → eco leído y aplicado, p50 y p99 | 0,28 a 0,43 ms; 1,61 a 1,86 ms | 0,29 a 0,43 ms; 1,66 a 1,75 ms | 0,82 y 0,26 |
| Tecla → fotograma pintado, p50 y p99 | 2,76 a 3,64 ms; 5,87 a 8,83 ms | 2,87 a 3,44 ms; 5,29 a 9,06 ms | 0,33 y 0,19 |
| Eco leído → fotograma pintado, p50 y p99 (el p99 es la cota inferior de la línea base de 8 ms del plan) | 2,48 a 3,19 ms; 5,25 a 8,32 ms | 2,36 a 2,98 ms; 4,81 a 8,16 ms | 0,14 y 0,13 |
| Tecla → inicio del fotograma siguiente, p99 | 9,27 a 13,00 ms | 9,06 a 12,95 ms | 0,33 |
| Recorrido del editor entre fotogramas, 12 pasadas: p50, p99 y máximo | 4,17 ms; 4,39 a 4,58 ms; 4,76 a 6,48 ms | 4,16 a 4,17 ms; 4,40 a 4,55 ms; 4,59 a 7,73 ms | 0,38, 0,72 y 0,74 |
| Crear el estado del editor con 200.000 líneas: 16 arranques de `measure.ps1` y 12 del recorrido por versión | 7 a 8 ms | 7 a 8 ms | |

Las rondas 1 y 5 son las primeras de cada tanda. En las dos, el primer arranque fue lento con las dos versiones, también con la que se lanzó en segundo lugar; por eso se dan aparte.

Compilación, con cada versión en su propia carpeta `target/` vacía, una detrás de otra y con las dependencias ya descargadas. Son los tiempos que imprime cargo; una medida por fila en limpio y dos en incremental:

| Qué | 0.11.0 con Rust 1.98.0 | 0.12.0 con Rust 1.100.1 |
|---|---|---|
| Limpia, debug | 71 s, 424 crates | 65 s, 407 crates |
| Limpia, release | 87 s | 83 s |
| Incremental tras tocar `main.rs`, debug | 3,07 y 3,06 s | 3,10 y 3,11 s |
| Incremental tras tocar `main.rs`, release | 3,73 y 3,72 s | 3,77 y 3,52 s |
| Ejecutable, release y debug | 28,1 y 51,1 MiB | 28,5 y 51,2 MiB |
| `target/` tras compilar debug y release y los incrementales | 4,28 GB | 4,22 GB |

Los tamaños en bytes están en `tamanos.txt`, y los tiempos de crear el estado del editor, en `estado-editor.txt`, los dos en la carpeta de datos.

**Cómo leerlo.**

- **Sin diferencias claras en casi todo lo medido.** Con ocho rondas por versión, la memoria tras el arranque, la CPU en reposo, la latencia de tecla y el recorrido del editor caen dentro de lo que varía cada versión de una ronda a otra. Fuera de las dos diferencias de más abajo, ninguna prueba de la tabla baja de 0,13. Ocho rondas descartan un cambio grande, no uno de pocos por ciento. Para la CPU en reposo, ni eso: sus cifras son del contador de tiempos de Windows, que con esta carga no vale, y ocho rondas de 60 s con él no descartan ni un cambio grande entre versiones; ver "CPU en reposo: medida por ciclos de procesador".
- **Los picos sueltos salen con las dos versiones.** Con cuatro rondas parecía que solo 0.12.0 tenía picos: un 4,16 % de CPU con el foco en el editor, un 1,17 % con el foco en el terminal y un intervalo de 6,48 ms en el recorrido. En las rondas nuevas, 0.11.0 dio picos parecidos o mayores: 5,52 % y 4,06 % en su ronda 8, y 6,34 y 6,48 ms en el recorrido. 0.12.0 llegó a 3,33 %, 2,99 % y 7,73 ms. No se agrupan en una versión, así que no se pueden atribuir a ninguna. Que en las rondas 5 a 8 la sesión que medía siguiera trabajando puede explicar parte. No se buscó la causa.
- **El momento pesa más que la versión.** Con las dos versiones, el p99 de tecla a inicio del fotograma siguiente fue de 12,58 a 13,00 ms en las rondas 1 a 3 y de 9,06 a 9,95 ms de la 4 a la 8, y el p99 de tecla a fotograma pintado pasó de 7,86 a 9,06 ms a 5,29 a 6,31 ms. El salto cae entre las rondas 3 y 4, que son de la misma tanda, y no se sabe qué cambió. Por eso las dos versiones solo se comparan bien dentro de cada ronda, donde se lanzaron una detrás de otra. La columna p no empareja por ronda, y en estas latencias el salto se suma al ruido. Emparejando por ronda (prueba de rangos con signo de Wilcoxon, exacta y de dos colas), el p99 de tecla a fotograma pintado fue menor con 0.12.0 en seis de ocho rondas (p = 0,15), y el de tecla a inicio del fotograma siguiente, también en seis de ocho (p = 0,24): tampoco así se separan del ruido.
- **El tramo de pintado, algo menor con 0.12.0, sin llegar a afirmarse.** El p99 de eco leído a fotograma pintado, la cota inferior de la línea base de 8 ms del plan, fue menor con 0.12.0 en siete de las ocho rondas, entre 0,33 y 0,53 ms. Sin emparejar da p = 0,13; emparejando por ronda, p = 0,016. Emparejando, también bajan de 0,05 el p95 de ese tramo y el de tecla a fotograma pintado (0,039 los dos). Son medidas que se miraron después de ver los datos, entre unas veinte, y mezclan la versión de GPUI con la de Rust, así que no bastan para afirmar una mejora. En las rondas 1 a 3, la cota inferior pasó de 8 ms en tres de las seis medidas (8,32 y 8,09 ms con 0.11.0, 8,16 ms con 0.12.0); en las rondas 4 a 8 quedó entre 4,81 y 5,48 ms.
- **Dos diferencias pequeñas que se repiten.**
  - Con el foco en el editor, 0.12.0 usa unos 0,45 MB más de memoria privada (un 0,1 %): mediana de 432,3 MB frente a 431,85. Se vio en las rondas 1 a 4 y se repitió en las 5 a 8. Tras los 20 s de arranque no aparece; aparece después del reposo con el foco en el editor. No se buscó la causa.
  - En el primer arranque, 0.12.0 pinta antes: el primer render, 6,5 ms (mediana de 126 ms frente a 132,5), y el primer pintado del terminal, otros tantos (160 frente a 166,5). Se vio en las rondas 2 a 4 y se repitió en la 6 y la 8. En la 7, el pintado del terminal empató (162 ms) y el primer render fue 1 ms más lento con 0.12.0 (130 frente a 129). En el segundo arranque de cada ronda no aparece. No se sabe a qué se debe.
- Las notas de versión de GPUI y GPUI Kit anuncian mejoras de rendimiento en el diseño y el texto de GPUI. Aquí no se notan con claridad, y es lo esperable: la latencia y el recorrido del editor van atados al refresco de 240 Hz con las dos versiones, así que un fotograma más barato apenas cambia lo que se mide. Como mucho, el tramo de pintado de arriba. Esto es una deducción; no se midió el trabajo por fotograma.
- Las cifras de hoy no son comparables con las del 2026-11-30. Hoy, la mediana de CPU en reposo con el foco en el terminal fue del 0,49 % de un núcleo con 0.11.0 y del 0,47 % con 0.12.0, frente al 0,9 a 1,8 % de entonces; las tres cifras son del contador de tiempos de Windows, que con esta carga no vale, y con ellas no se puede decir si hay diferencia entre días ni entre versiones. El p99 de tecla a fotograma pintado fue de 5,87 a 8,83 ms con 0.11.0 y de 5,29 a 9,06 ms con 0.12.0, frente a 5,9 ms. Cambian el día y las condiciones, así que solo vale comparar dentro de la misma sesión. Las medidas de 0.12.0 de hoy son las que pedía "Medidas de ejecución": repetidas con el binario con que se cierra S1.
- La memoria privada tras los 20 s de arranque es algo menor que el 2026-11-30 en las 16 medidas: de 431,1 a 431,7 MB, frente a 433,7 MB en la única medida de entonces. Cambian el día, las condiciones y el binario, así que esa diferencia no se puede atribuir a nada. Que no hubiera lector de pantalla abierto lo dice quien midió; los datos no lo registran.
- Rutas largas: con la nueva estructura de cargo desaparecen `deps/` y `.fingerprint/`. Su contenido pasa a `build/<paquete>/<hash>/out/` y `build/<paquete>/<hash>/fingerprint/`, y la carpeta de cada paquete sigue midiendo lo mismo (`<paquete>-<hash>` pasa a `<paquete>/<hash>`). Por eso la ruta más larga de `build/`, contada desde `target`, pasa de 102 a 117 caracteres en release: ahora es un `.rmeta` que antes estaba en `deps/`. La más larga de todo `target/` sigue midiendo 132, en `incremental/`.

**Lo que esto no cubre.**

- La lista de comprobación manual se hace ahora sobre 0.12.0. Nada de lo medido aquí toca el teclado, el IME, el DPI ni las dos horas de uso.
- Los jobs de CI de S1 y S3 todavía no han corrido con estos cambios. Corren al abrir el pull request de la rama o al fusionarla en `main`; también se pueden lanzar a mano (`workflow_dispatch`). Después, el de S1 corrió y salió en verde: ejecución 47350409289 del 2026-12-04, sobre el commit `7f182ca`.
- Una sola máquina y un solo día.

## Qué se construyó

- **Dependencias fijadas:** `gpui-component =0.12.0`, `gpui-pre =0.3.15`, `gpui-pre-platform =0.3.15`, `gpui-kit-assets =0.12.0`, `alacritty_terminal =0.26.0`; `portable-pty` 0.9. Hasta el 2026-12-04 eran `gpui-component` y `gpui-kit-assets` 0.11.0 y `gpui-pre` y `gpui-pre-platform` 0.3.14; con ellas se hicieron todas las medidas anteriores a ese día.
- **Dock y disposiciones** (`src/layouts.rs`). Cada disposición guarda su propio `DockAreaState`, el formato de GPUI Kit, dentro de un JSON nuestro: `{ "version": 1, "active": "...", "layouts": { ... } }`. Los tres paneles se crean una vez; al restaurar, el registro de paneles devuelve la misma entidad, así que el terminal conserva su proceso y el editor su texto al cambiar de disposición. Se comprobó cambiando entre las tres, variando el tamaño de un dock, cerrando la app y reabriéndola.
- **Editor** (`src/editor_panel.rs`). El widget `Editor` de GPUI Kit con tree-sitter para Rust.
- **Terminal** (`src/terminal_panel.rs`, `src/keys.rs`). Un hilo lee del PTY y aplica los bytes a la rejilla de alacritty; la interfaz pinta la rejilla con texto agrupado por estilo. Las teclas especiales se traducen con una tabla portada de Zed, con su cabecera de origen. El texto, las teclas muertas y el IME entran por un `InputHandler`, el mecanismo de GPUI para eso.
- **Claude Code.** `claude` arranca dentro del terminal y se ve bien su primera pantalla, el diálogo que pregunta si se permiten los imports externos de `CLAUDE.md`. No se contestó, porque esa respuesta es del usuario, así que no se llegó a su pantalla principal. El 2026-12-12 se probó entero desde una carpeta donde no sale ese diálogo; ver "Pruebas con entrada inyectada".
- **Guion y medidas** (`src/automation.rs`, `src/perf.rs`, `tools/`). Las variables `S1_SCRIPT` y `S1_PERF_LOG` permiten manejar la app y medirla sin manos.

### Hallazgos que afectan al diseño

- **GPUI Kit se queda con Tab, Mayús+Tab y Ctrl+C.** Su vista raíz los asigna a navegación y a copiar. Tab se consume siempre; Ctrl+C, solo cuando hay texto seleccionado. Un terminal tiene que cazar las teclas antes, con `App::intercept_keystrokes`. `tg-terminal-view` tendrá que hacer lo mismo o definir su propio contexto de teclas.
- **Cada actualización del terminal vuelve a renderizar la vista raíz.** No impidió llegar a 240 fotogramas por segundo. Con varios terminales convendrá mirarlo.
- **`DockAreaState` sirve como base del `LayoutSpec` propio.** Es un árbol sencillo y serializable (nombre de panel, hijos, tamaños), fácil de convertir desde y hacia un formato nuestro.
- **Al cerrar la app no quedaron procesos huérfanos.** El shell y Claude Code terminaron solos. Se observó una vez.
- **Los ejemplos de GPUI Kit usan el crate paraguas `gpui-kit`,** que fija él solo la versión de GPUI. La tabla de versiones de `AGENTS.md` nombra `gpui-component` y `gpui-pre`, pero una app necesita también `gpui-pre-platform` y `gpui-kit-assets`. Conviene decidir si se fija el paraguas o los cuatro. Decidido el 2026-12-17: los cuatro; ver "Decisiones (2026-12-17)", punto 6.
- **Hay versiones nuevas.** El 2026-11-30 crates.io ya tenía `gpui-component` 0.12.0 y `gpui-pre` 0.3.15. Las fijadas siguen disponibles y compilan. El 2026-12-04 el prototipo pasó a 0.12.0 y 0.3.15; ver "Repetición con GPUI Kit 0.12.0 y Rust 1.100.1".

Añadidos en la verificación del 2026-12-01:

- **GPUI pinta solo con el refresco de pantalla.** En Windows dibuja cuando llega el aviso de sincronía vertical, una vez por refresco, así que la latencia depende de la frecuencia del monitor. El presupuesto de rendimiento del plan está en milisegundos y hay que expresarlo en refrescos.
- **GPUI limita a unos 30 fotogramas por segundo las ventanas inactivas** y las que corren con el ahorro de batería de Windows. Son dos valores por defecto de las opciones de ventana (`inactive_frame_interval` y `low_power_frame_interval`). Un terminal con un agente trabajando en una ventana sin foco pintaría a ese ritmo; `tg-terminal-view` tiene que decidir si lo cambia.
- **El editor de GPUI Kit se declara para edición sencilla y textos de hasta unas 50.000 líneas** (comentario del constructor en `reference/gpui-kit/crates/base/src/input/base/state.rs`). El prototipo cargó cuatro veces eso. Pesa en el hito 3 y en el riesgo "el editor se come el proyecto" del plan.
- **El ajuste de pila solo cubre los binarios.** El prototipo pone `/STACK:8000000` desde `build.rs` para sus binarios; GPUI Kit lo pone para todo lo que enlaza. En el workspace real hay que decidir dónde va: los tests de `crates/ui/*` se enlazarían con la pila por defecto.

### Dónde faltó documentación

Nada de esto está en la documentación de GPUI Kit ni en la de Zed; salió de leer código en `reference/`:

- Que la vista raíz captura Tab y Ctrl+C, y cómo adelantarse (`crates/base/src/root.rs` de GPUI Kit y un comentario en `crates/gpui/src/app.rs` de Zed).
- Cómo recibe texto un elemento propio: `Window::handle_input` e `InputHandler`. Se aprendió de `terminal_element.rs` de Zed.
- Qué hace Windows con cada tecla: los caracteres de control se descartan y el texto llega aparte (`crates/gpui_windows/src/events.rs`).
- El dock entero. No tiene página en la documentación; hay un ejemplo y el código. Guardar varias disposiciones y reutilizar paneles al restaurar se dedujo de `DockArea::load`.
- Que GPUI Kit enlaza con `/STACK:8000000` en Windows. Solo aparece en su `.cargo/config.toml`. El prototipo lo copia; no se probó a quitarlo.
- `alacritty_terminal` y `portable-pty` no están en `reference/`. Se leyeron en la caché de cargo (`~/.cargo/registry/src`). Convendría decirlo en `AGENTS.md` o añadir copias.

## Límites del prototipo

Para que nadie tome estas cifras por las de un terminal terminado:

- Sin selección, copiar ni pegar, ni ratón dentro del terminal. Solo la rueda.
- Escribe en el PTY desde el hilo de la interfaz y no gestiona el tiempo de espera de las actualizaciones sincronizadas (modo 2026).
- Un solo terminal, con `portable-pty`. La fidelidad de ConPTY es asunto de S4.
- Las teclas se inyectaron sin modificadores, así que Ctrl+C, Mayús+Intro y AltGr no se ejercitaron de verdad. Se ejercitaron el 2026-12-11 y el 2026-12-12, con teclas enviadas por código de exploración; ver "Pruebas con entrada inyectada".
- Sin tests. Es código desechable.

## Lista de comprobación manual

Lo que solo puede comprobar una persona. Mientras no esté hecho, los criterios correspondientes siguen pendientes. El 2026-12-11 y el 2026-12-12 la recorrió un agente con teclado y ratón inyectados, con permiso del usuario. Cada casilla marcada dice cómo se hizo, y el detalle está en "Pruebas con entrada inyectada".

**Teclado español**, en el terminal y en el editor:

- [x] `á é í ó ú ñ ü ç ¿ ¡` salen bien. Con teclas inyectadas, 2026-12-11.
- [x] La tilde sola (`´` y espacio), `^` seguido de `a` y `¨` seguido de `u` dan `´`, `â` y `ü`, sin caracteres duplicados ni perdidos. Con teclas inyectadas, 2026-12-11.
- [x] AltGr: `@ # [ ] { } \ | ~ €`. Con teclas inyectadas, 2026-12-11.
- [x] En el terminal: Tab completa, Ctrl+C interrumpe, las flechas recorren el historial, Retroceso borra. Con teclas inyectadas, 2026-12-11. Flecha abajo se envió y no se miró.

**IME CJK** (hay que añadir un idioma como japonés o chino en la configuración de Windows):

- [x] En el editor, la composición se ve y se confirma bien. Con el IME japonés de Microsoft y teclas inyectadas, 2026-12-12.
- [x] En el terminal, el texto en composición aparece subrayado junto al cursor, la ventana de candidatos sale junto al cursor y al confirmar llega al shell. Con el IME japonés de Microsoft y teclas inyectadas, 2026-12-12.

**DPI:**

- [ ] Arrastrar la ventana entre dos monitores con distinta escala: el texto sigue nítido, la rejilla del terminal no muestra rendijas y los tamaños son coherentes. Sin hacer: el 2026-12-11 y el 2026-12-12 solo había una pantalla.
- [x] Cambiar la escala del monitor con la app abierta. De 125 % a 150 % y vuelta, 2026-12-12.

**Dock con el ratón:**

- [x] Arrastrar divisores y pestañas, cerrar y reabrir la app, y comprobar que vuelve igual. Con el ratón inyectado, el 2026-12-11 en «Agentes primero» y el 2026-12-12 en las tres disposiciones. En las de fábrica solo se dejan arrastrar las pestañas que comparten región. Tras soltar una pestaña, Alt+1, Alt+2 y Alt+3 no responden hasta hacer clic en un panel.

**Claude Code:**

- [x] Contestar su primer diálogo y trabajar con él unos minutos: escribir, Mayús+Intro, Esc, Ctrl+C, redimensionar la ventana. Con teclas inyectadas, 2026-12-12. El diálogo de confianza se contestó con «No, exit»: aceptarlo es cosa del usuario.

**Estabilidad:**

- [x] Dos horas de uso con Claude Code dentro. Apuntar cualquier caída y mirar si la memoria crece en el Administrador de tareas. Hecho el 2026-12-12 por un agente, no a mano: 120 minutos sin caídas; la memoria privada pasó de 430 a 483 MB, en escalones.

**Comparación con Windows Terminal** (hacen falta los dos en la misma máquina):

- [ ] Medir los dos con el mismo método externo: una cámara a 240 fotogramas por segundo o una herramienta como Typometer. Pasa si la diferencia no supera un fotograma.
- [x] Repetir `tools\measure.ps1` a 60 Hz, con la ventana activa y sin ahorro de batería. Vale bajar la frecuencia de este panel en Configuración de pantalla. Hecho el 2026-12-12, a 60 Hz y a 240 Hz.

**Runner de Windows:**

- [x] Hecho el 2026-12-02. `.github/workflows/s1-gpui.yml` ejecuta `cargo build --locked`, en debug y no en release, en `spikes/s1-gpui-kit` sobre `windows-2025` y `windows-2022`. Corrió por primera vez al subir el commit `b9c0fc1` y salió en verde en los dos (ejecución 46994784302, comprobado con `gh`). Tardó 13 min 52 s en total.

| Runner | Imagen | Visual Studio | MSVC instalado | `cargo build`, sin caché | Ejecutable |
|---|---|---|---|---|---|
| `windows-2025` | win25-vs2026 20261123.321.1 | 18.12.1 | 14.29, 14.44 y 14.52 | 11 min 50 s | 51,1 MB |
| `windows-2022` | win22 20261123.376.1 | 17.14.45 | 14.29 y 14.44 | 10 min 24 s | 51,1 MB |

Lo que prueba: el prototipo compila con los pasos escritos, con el toolchain fijado entonces (cargo 1.98.0, con GPUI Kit 0.11.0) y el `Cargo.lock` del repositorio, en dos generaciones de Visual Studio, y la compilación no deja archivos nuevos ni modificados.

Lo que no prueba:

- **Que no hagan falta las librerías Spectre ni CMake.** Los dos runners las traen: Spectre en MSVC 14.52 y 14.44, y CMake en el `PATH`. Eso se midió en local, sin ellas.
- **Que la app funcione en el runner.** El job compila y comprueba que sale el ejecutable; no lo lanza. Los runners no tienen pantalla útil ni GPU.
- **El perfil release**, y qué versión de MSVC usó cada compilación: el registro lista las instaladas, no la elegida.
- **El tiempo con caché.** Fue la primera ejecución y no había ninguna.

## Recomendación

**Seguir con GPUI y GPUI Kit.**

Lo medido:

- Compila en esta máquina sin instalar nada más, en poco más de un minuto en limpio y en 3 o 4 segundos por cambio.
- Las tres piezas que el plan consideraba arriesgadas (dock, editor, terminal) salieron cada una a la primera según la propia sesión, leyendo `reference/` y la caché de cargo. El riesgo "los agentes no escriben GPUI con fiabilidad" no se confirma en esta prueba, que es una sola sesión con el modelo más capaz y sin registro guardado. La repetición con registro del 2026-12-02 apunta en la misma dirección con un modelo menor, en tareas pequeñas.
- En reposo no repinta con el foco en el terminal, y de tecla a fotograma tarda entre 1,4 y 2,3 fotogramas de esta pantalla en el percentil 99, según se mire el pintado o la cota superior. Sin repintar nada, en reposo y con la máquina quieta ocupa un núcleo el 1,9 % del tiempo a 240 Hz y el 0,8 % a 60 Hz, medido por ciclos de procesador (2026-12-12); a 240 Hz, cerca de la mitad o menos mientras otro proceso gira sin parar.
- El editor de GPUI Kit recorre el primer tercio de un archivo de 200.000 líneas con una mediana de un refresco por fotograma y algún fotograma perdido (máximo 7 ms), sin ajuste de línea, sin editar y sin registro guardado.

Lo pendiente, que puede cambiar la recomendación:

- **Teclas muertas, AltGr e IME.** Es el fallo clásico de los toolkits propios en Windows y lo único que por sí solo justificaría Tauri. Si fallan en el editor de GPUI Kit, primero hay que ver si tiene arreglo en GPUI; si no lo tiene, se reabre la decisión. Probados el 2026-12-11 y el 2026-12-12 con teclas inyectadas: pasan en el editor y en el terminal. Queda confirmarlo un minuto con el teclado físico.
- **DPI mixto y dos horas sin caídas.** Si fallan, misma regla. El cambio de escala pasa (2026-12-12); los dos monitores siguen sin probar. Las dos horas pasan, con la app manejada por un agente y no a mano (2026-12-12).
- **La comparación con Windows Terminal.** Está sin medir y no hay ningún dato de Windows Terminal con el que comparar.

Tres cosas a vigilar aunque todo lo anterior pase:

- **La memoria del editor con archivos grandes** (unos 376 MB para 8,6 MB de texto). No bloquea el hito 1. Antes del hito 3 hay que medir de dónde sale esa memoria y decidir si se limita el resaltado en archivos grandes.
- **La documentación de GPUI es código.** Funciona porque `reference/` está fijado al mismo commit que las dependencias. Mantener esa regla es lo que sostiene el resultado de S1b.
- **La CPU en reposo a 240 Hz.** Sin repintar nada y con la máquina quieta, la app ocupa un núcleo el 1,9 % del tiempo, que es el 0,08 % de la máquina, y el 2,5 % con el foco en el editor; mientras otro proceso gira sin parar, cerca de la mitad o menos, porque la cifra mide tiempo ocupando un núcleo y no trabajo. Según el código, el coste está en la capa de plataforma de GPUI (2026-12-12 y 2026-12-13; ver "Pruebas con entrada inyectada"). La base se decidió el 2026-12-17 y esta cifra no bloquea el hito 1; ver "Decisiones (2026-12-17)".
## Verificación (2026-12-01)

Dos revisores independientes intentaron tumbar esta nota: uno recompiló el prototipo desde cero y otro contrastó el método, el código y los datos crudos. Un tercer agente intentó refutar los tres hallazgos más graves: los tres son reales, pero rebajó dos de gravedad alta a media, y del tercero, el límite de fotogramas de las ventanas inactivas, dijo que no afecta a la elección entre GPUI y Tauri. Nadie lanzó la app. Las correcciones están ya aplicadas en el texto de arriba.

**Se sostiene:**

- Compila sin librerías Spectre, sin CMake, sin rutas largas y con MSVC 14.44. Repetido dos veces por perfil: 70 s en debug y 89 s en release, con 424 crates; un 7 % más lento que aquí, con la máquina cargada. Incremental de 3,2 s en debug y 3,9 s en release.
- Las cifras de latencia, las de CPU y memoria de la fila con el archivo grande y las de la inundación coinciden con los datos crudos, recalculadas desde los registros. No tienen registro: la fila del archivo pequeño (1,0 %, 90 MB, 66 MB), la repetición de 10 s (0,9 %), los 2,4 s del análisis de sintaxis, los 7 ms de crear el editor, el recorrido del editor y los 4,2 y 24,9 s de resolver y descargar dependencias.
- Las afirmaciones sobre GPUI y GPUI Kit de "Hallazgos que afectan al diseño" y "Dónde faltó documentación", el dock y la cabecera de `keys.rs`, leídas en el código.

**S1 todavía no ha pasado.** De los seis criterios del plan hay uno medido, la CPU en reposo, que pasa o no según cómo se cuente el 1 %, y medio: compila en local y falta el runner. Los cuatro que deciden entre GPUI y Tauri siguen sin probar y están en la lista manual. Lo que la evidencia permite decir es que no se ha encontrado ningún bloqueo en lo que un agente puede automatizar.

**Después de esta verificación, el 2026-12-02,** corrió el job del runner y pasa en `windows-2025` y `windows-2022` (ver "Runner de Windows"). El criterio de compilación queda completo. Los cuatro de la lista manual siguen sin probar, así que S1 sigue sin cerrarse.

**Qué decía de más la versión original:**

- "Fotograma pintado" es el fin del pintado del terminal, antes de presentar. Con la cota superior, el percentil 99 de pseudoterminal leído a fotograma es 8,71 ms, no 5,06, y 14 de las 120 muestras pasan de 8 ms.
- Todo se midió a 240 Hz. A 60 Hz ese percentil rondaría los 17 ms por cómo pinta GPUI. Es una deducción del código, no una medida.
- Con 120 muestras, el percentil 99 es la segunda peor. El máximo de 11,68 ms es la primera tecla.
- La CPU en reposo se dio por pasada dividiendo entre 24 núcleos.
- S1b no tiene registro que lo respalde. Se repitió con registro el 2026-12-02; ver "S1b: repetición con registro".
- El editor se probó en condiciones favorables y por encima del tamaño para el que GPUI Kit lo declara.

Por las fechas de los archivos, durante las medidas otra sesión estaba creando y probablemente compilando `spikes/s4-conpty` en la misma máquina. Ese ruido tiende a empeorar las cifras, no a mejorarlas.

**Datos.** Los registros crudos vivían en la carpeta temporal de la sesión que hizo el prototipo. Se copiaron en `0002-datos/`, y las capturas de pantalla en `spikes/s1-gpui-kit/state/medidas/sesion/`, fuera de git. `tools\measure.ps1` solo escribe su resumen por pantalla: si se reutiliza, que guarde la salida en un archivo.

**Visto por dos agentes, sin ejecutar la app:** la medida de latencia da por eco la primera lectura del pseudoterminal y puede sellar un pintado que todavía no incluye el carácter. Es el mejor caso.

**Sin segundo verificador**, de una sola fuente:

- Los primeros bytes al arrancar probablemente son de ConPTY y no del shell.

**Pendiente en el código, si algo se porta:** `keys.rs` no dice que quitó F13 a F20 del original, y `terminal_panel.rs` sigue de cerca `terminal_element.rs` de Zed con una cabecera incompleta: commit abreviado, sin URL ni licencia.

**Decisiones que esto deja abiertas:**

- Sobre qué base se mide el 1 % de CPU en reposo. A 2026-12-12 hay un dato más: medido por ciclos de procesador y con la máquina quieta, es el 1,9 % de un núcleo a 240 Hz y el 0,8 % a 60 Hz, y el 0,08 y el 0,03 % de la máquina; a 240 Hz baja a cerca de la mitad o menos mientras otro proceso gira sin parar, así que la base tiene que decir también en qué condiciones se mide; ver "Pruebas con entrada inyectada". Decidido el 2026-12-17; ver "Decisiones (2026-12-17)".
- Expresar el presupuesto de latencia del plan en refrescos de pantalla, y medir a 60 Hz antes de adoptar líneas base. Medido a 60 Hz el 2026-12-12, dos veces. Decidido el 2026-12-17: en refrescos; ver "Decisiones (2026-12-17)".
- Si `tg-terminal-view` quita el límite de fotogramas de las ventanas inactivas. Decidido el 2026-12-17: no lo quita; ver "Decisiones (2026-12-17)".
- Fijar `gpui-component` 0.11.0 con `gpui-pre` 0.3.14, que es lo probado, o repetir S1 con 0.12.0 y 0.3.15, publicadas el mismo 2026-11-30. Hecho el 2026-12-04: se repitió con 0.12.0 y 0.3.15, sin diferencias claras en lo medido salvo dos pequeñas que se repiten (unos 0,45 MB más de memoria privada con el foco en el editor y un primer arranque unos 6 ms más rápido), y el prototipo queda en esa pareja. Ver "Repetición con GPUI Kit 0.12.0 y Rust 1.100.1".
- Si S1b tiene que sostener "es viable escribir GPUI con IA", repetir una de las tres tareas con un agente nuevo que guarde la salida de cada compilación. Hecho el 2026-12-02 con tres tareas nuevas; ver "S1b: repetición con registro". Queda abierto si hace falta repetirlo para medir cuánto varía. Decidido el 2026-12-17: no se repite; ver "Decisiones (2026-12-17)".

## Pruebas con entrada inyectada (del 2026-12-11 al 2026-12-13)

El 2026-12-11 y el 2026-12-12 un agente recorrió la lista de comprobación manual manejando la app él mismo, con permiso del usuario. El 2026-12-13 se tomaron más medidas de CPU, en tres tandas: una con batería y dos enchufado. No son pruebas hechas a mano, y eso limita lo que demuestran:

- **Teclado.** Las pulsaciones que se comprueban se enviaron con `SendInput` por código de exploración (`tools/teclado.ps1`). Windows las traduce con la distribución activa, igual que las de un teclado físico, así que pasan por las teclas muertas, por AltGr y por el IME. Prueban el camino de Windows a la app. No prueban el teclado físico.
- **Ratón.** El 2026-12-11 los clics y los arrastres los hizo la herramienta de control de escritorio de la sesión del agente, que también envió algunas teclas de apoyo de la prueba del teclado (Alt+2, Esc, Inicio, Mayús+Fin y el Ctrl+C de copiar). `tools/ventana.ps1` se escribió el 2026-12-12, y desde entonces los clics y los arrastres van por él, con `SendInput`. La prueba del dock se repitió entera con el script ese día.
- **Lo que se vio.** En capturas de la ventana que leyó el agente: el 2026-12-11, de la herramienta de control de escritorio, que no se guardaron, y de `tools/shot.ps1`; el 2026-12-12, de `tools/captura.ps1`. Donde había texto que comparar, se comparó carácter a carácter leyéndolo de un archivo o del portapapeles, no de la captura.
- **Método de entrada.** El IME japonés se eligió y se encendió por API de Windows o con Win+Espacio inyectado (`tools/ime.ps1`), no pulsando el indicador de la barra de tareas.

Condiciones: el ejecutable de release compilado el 2026-12-04 (el código de `src/` no ha cambiado desde el commit `7f182ca`), con GPUI Kit 0.12.0; Windows 11 (10.0.26100); pantalla interna de 2560 × 1600 a 240 Hz y escala 125 %; distribución española. Las medidas son con el portátil enchufado, menos las de la tanda con batería del 2026-12-13. Windows veía una sola pantalla. Durante todas las pruebas estaba abierta la aplicación de escritorio desde la que trabaja el agente.

| Prueba | Día | Resultado |
|---|---|---|
| Dock con el ratón | 2026-12-11 y 2026-12-12 | **Pasa**, con un paso de la guía corregido y una observación: tras soltar una pestaña, Alt+1, Alt+2 y Alt+3 no responden hasta hacer clic en la app |
| Teclado español en el terminal y en el editor | 2026-12-11 | **Pasa** |
| Medida automática a 240 Hz y a 60 Hz | 2026-12-12, dos tandas | Hechas. La latencia repite en los percentiles altos. Sus cifras de CPU en reposo no valen: el contador de tiempos de Windows con el que se tomaron no sirve para esta carga |
| CPU en reposo por ciclos de procesador | 2026-12-12 y 2026-12-13 | Con la máquina quieta, el 1,9 % de un núcleo a 240 Hz y el 0,8 % a 60 Hz, estable y sin repintar nada. A 240 Hz baja a cerca de la mitad o menos mientras otro proceso gira sin parar: la cifra es tiempo ocupando un núcleo, no trabajo |
| Claude Code dentro del terminal | 2026-12-12 | **Pasa**, con dos observaciones |
| Cambio de escala con la app abierta | 2026-12-12 | **Pasa** |
| Dos monitores con distinta escala | | **Sin hacer**: solo había una pantalla |
| IME japonés en el editor y en el terminal | 2026-12-12 | **Pasa** |
| Dos horas sin caídas | 2026-12-12 | **Pasa**: 120 minutos abierta sin caerse ni dejar de responder. No fue uso a mano |
| Latencia frente a Windows Terminal | | **Sin hacer todavía** |

### Dock con el ratón

GPUI Kit 0.12.0 no deja arrastrar la pestaña de un grupo que está solo en su árbol y tiene un único panel visible, para que la región no se quede vacía (`is_last_panel` y `draggable`, en `reference/gpui-kit/crates/base/src/dock/tab_group.rs:447-456`; la barra de pestañas lo respeta en `crates/component/src/dock/tab_panel.rs:164-169`). El prototipo pone un panel por región (`src/layouts.rs:229-261`). En «Terminal primero» y en «Editor primero» no se puede arrastrar ninguna de las tres pestañas. En «Agentes primero» se pueden arrastrar la del terminal y la del editor, que comparten el dock derecho, y la de Agentes no. El paso de la guía que pedía arrastrar `Agentes` en «Terminal primero» no se podía hacer. Se intentó a mano y no se dejó agarrar; los tamaños cambiados a mano sí se conservaron al reabrir.

**El 2026-12-11, con la herramienta de control de escritorio y solo en «Agentes primero»:**

- Se arrastró el título del editor a la fila de pestañas de `Agentes`: quedaron las dos pestañas en el centro.
- Con dos pestañas en el centro, la de `Agentes` ya se deja agarrar. Se arrastró a la cabecera del terminal.
- Se arrastró un divisor.
- Se cerró la app con la X y se reabrió. La disposición «Agentes primero» guardada es idéntica antes y después (`dock1-layouts-tras-dock.json` y `dock1-layouts-tras-dock-final.json`). Las otras dos no cambiaron, salvo el ancho del panel central de «Editor primero», que sigue al ancho de la ventana. Alt+1, Alt+2 y Alt+3 cambiaron de disposición. La consola no escribió ninguna línea de `disposición`.

**El 2026-12-12, con `tools/ventana.ps1` y `tools/teclado.ps1`, en las tres disposiciones.** La app arrancó sin `state/layouts.json`, con las disposiciones de fábrica. Cada paso, con sus coordenadas y su resultado, está en `dock3-pasos.txt`.

- **Divisores.** Se arrastraron los dos de «Terminal primero», los dos de «Editor primero», uno de ellos el borde superior del terminal, y los dos de «Agentes primero». Los seis movieron su borde. En los cinco que se pueden comprobar con las disposiciones guardadas, entre 0 y 4 píxeles menos de lo pedido; el sexto no se puede comprobar con lo guardado. Un primer intento con el divisor vertical de «Agentes primero» no lo movió: el punto de agarre quedó 6 píxeles a la izquierda del tirador. Con el punto corregido, se movió.
- **Pestañas en «Terminal primero» y en «Editor primero».** Se intentó arrastrar las tres en cada una. Ninguna se movió, como dice el código.
- **Pestañas en «Agentes primero».** Cuatro traslados, y los cuatro se hicieron: el editor a la fila de `Agentes`, `Agentes` a la cabecera del terminal, `Agentes` de vuelta a la fila del editor y el editor a la cabecera del terminal. Quedó `Agentes` solo en el centro y, a la derecha, el terminal y el editor en pestañas.
- **El terminal conserva su texto.** Una línea escrita al empezar (`echo marca-dock-1`) seguía en el terminal después de cambiar de disposición, de estrecharlo y ensancharlo y de mover pestañas a su grupo.
- **Cambiar de disposición.** Con Alt+1, Alt+2 y Alt+3 cada disposición volvió como se había dejado. Comparando las capturas de antes y de después a media escala (946 × 618), solo cambian los píxeles del cursor de texto: 57, 22 y 56 de 584.628.
- **Cerrar y reabrir.** `state/layouts.json` es idéntico antes y después de cerrar. Al reabrir, «Agentes primero» sale igual en esa misma comparación a media escala. En las otras dos solo cambian las líneas de texto del terminal, que es un proceso nuevo. La consola no escribió ninguna línea de `disposición` ni de `panicked`.

Una observación nueva, de esa repetición:

- **Tras soltar una pestaña arrastrada, Alt+1, Alt+2 y Alt+3 no responden** hasta que se hace clic en la app. Pasó las tres veces que se probó. Se recuperó las dos veces que se intentó: una con un clic en una pestaña y otra con un clic dentro de un panel. Los atajos son globales (`src/layouts.rs:46-48`). No se investigó la causa; lo más probable es que al soltar la pestaña ningún panel se quede con el foco del teclado, pero es una suposición. `tg-shell` tendrá que devolver el foco a un panel cuando acaba el arrastre.

Sin probar: soltar una pestaña sobre el cuerpo de otro panel para partirlo en dos, y cerrar un panel. Según el código, `Close` solo sale en el menú `...` de los grupos que se pueden arrastrar (`crates/component/src/dock/tab_panel.rs:305` y `:365-368`; `crates/base/src/dock/tab_group.rs:223-229`), así que las regiones con un solo panel no lo tienen. Las pestañas pueden llevar además una X de cerrar, con una condición parecida (`tab_panel.rs:548-551`). Que cerrar quite el panel de la disposición es una deducción del código, no algo visto.

Las dos veces se devolvieron las disposiciones que había al terminar, desde una copia hecha antes de empezar.

### Teclado español

La secuencia es la de la guía: `á é í ó ú ñ ü ç ¿ ¡`, las tres teclas muertas (`´` y Espacio, `^` y `a`, `¨` y `u`) y los diez símbolos de AltGr.

- **Terminal.** El texto que recibió PowerShell se guardó en un archivo desde el propio terminal. Es exactamente `áéíóúñüç¿¡ ´âü @#[]{}\|~€`, comparado carácter a carácter: nada duplicado ni perdido.
- **Teclas del terminal.** Retroceso borró. Tab completó `get-chil` a `Get-ChildItem`. Ctrl+C paró un `ping -t`. Flecha arriba recuperó la orden anterior del historial. Flecha abajo se envió y no se miró el resultado.
- **Editor.** La misma secuencia en una línea nueva. El texto de la línea, leído por el portapapeles, es idéntico al esperado.

### Claude Code dentro del terminal

Claude Code 2.1.346. Su inicio de sesión no se probó.

- **Primer diálogo.** En una carpeta vacía fuera del repositorio salió el diálogo de confianza de la carpeta. Flecha abajo y Flecha arriba movieron la selección entre sus dos opciones. Intro confirmó «No, exit» y Claude Code salió con su mensaje. No se eligió «Yes»: esa respuesta es del usuario y un agente no la da por él.
- **Dónde se hizo el resto.** Lanzando `claude` desde la carpeta del prototipo, donde no sale ningún diálogo. La guía pedía hacerlo fuera del repositorio, para que no pudiera tocar ningún archivo suyo. Fuera del repositorio hacía falta aceptar el diálogo, así que se hizo dentro y solo con peticiones que no usan herramientas ni tocan archivos.
- **Mayús+Intro** abrió una línea nueva en la caja sin enviar, e Intro envió las dos líneas.
- **Esc** interrumpió una respuesta larga a medias.
- **Ctrl+C** una vez vació la caja y avisó de que otra pulsación sale. Dos veces seguidas salió al prompt de PowerShell.
- **Redimensionar.** Por API a 1400 × 900, maximizar, restaurar y arrastrar una esquina con el ratón hasta 1154 × 744. En los tres primeros la pantalla de Claude Code se redibujó al tamaño nuevo, sin restos de texto viejo. A 1154 × 744 su caja de texto quedó fuera de la ventana y no se pudo ver; es la primera observación de abajo.
- **Uso normal.** Una pregunta con acentos y signos de apertura, mover el cursor con las flechas hasta la mitad de la línea, borrar una letra y escribir otra. La pregunta corregida llegó bien y hubo respuesta.

Dos observaciones, ninguna del teclado:

- **En «Editor primero», el dock de abajo no encoge con la ventana.** Conserva su altura en píxeles. Con la ventana a 1400 × 900 el terminal tapó el editor entero, y a 1154 × 744 la parte baja del terminal, donde Claude Code tiene su caja de texto, quedó fuera de la ventana. `tg-shell` tendrá que limitar el tamaño de los docks al de la ventana.
- **PowerShell redibujó cortada una línea larga del prompt** después de pasar de «Terminal primero» a «Editor primero», que ensancha el panel del terminal sin cambiar el tamaño de la ventana. No se investigó si viene del redibujado de PSReadLine a través de ConPTY, que es asunto de S4, o del redimensionado del propio prototipo.

### Cambio de escala con la app abierta

De 125 % a 150 % y vuelta, con `tools/pantalla.ps1`, sin cerrar la app.

- La app siguió abierta y respondiendo en los dos cambios.
- A 150 % la ventana pasó de 1893 × 1235 a 2272 × 1482 píxeles. El texto del editor y el del terminal se ven nítidos en las capturas. Se escribió con acentos en los dos paneles y respondieron.
- El bloque azul de 15 líneas que pide la guía no tiene rendijas: dentro de su caja no hay ni un píxel de otro color, contado sobre la captura. Mide 674 × 345 píxeles a 125 % y 808 × 405 a 150 %: el ancho crece 1,2 veces y el alto 1,17, porque cada línea pasa de 23 a 27 píxeles enteros.
- De vuelta a 125 %, la ventana volvió a 1893 × 1235 en la misma posición, el bloque volvió a 674 × 345 sin rendijas y la disposición quedó intacta.

La parte de arrastrar la ventana entre dos monitores con distinta escala no se pudo hacer: no había segundo monitor. El criterio del plan, "monitores con distinto DPI", sigue sin probarse entero.

### IME japonés

Con el IME de Microsoft para japonés. Antes hubo que conseguir que compusiera. Compuso después de estos pasos, en este orden. No se comprobó cuáles hacen falta y cuáles sobran:

1. Añadir el japonés a la lista de idiomas por PowerShell (`Set-WinUserLanguageList`). Así el IME no componía: las letras salían tal cual.
2. Pedir a Windows que instalara los componentes de idioma (la tarea programada `LanguageComponentsInstaller\Installation`) y añadir el coreano para comparar. Tampoco compuso. El coreano se quitó de la lista.
3. Instalar la "Escritura básica" del japonés (Configuración > Hora e idioma > Idioma y región > Japonés > Opciones de idioma). Se descarga de Windows Update, y tarda unos tres minutos. Con ella vienen las fuentes japonesas y los diccionarios del IME. Seguía sin componer.
4. Reiniciar `ctfmon.exe`, el proceso de entrada de texto de Windows, y quitar y volver a añadir el japonés. Seguía sin componer.
5. En las opciones de idioma del japonés, "Agregar un teclado" > "Microsoft IME". Después de este paso compuso.

Todo eso se hizo con la app de la sesión de dos horas abierta, y la app siguió respondiendo. De estos pasos no quedó registro: los apuntó el agente.

Como control se escribió `nihon` en el Bloc de notas con el mismo método. De ese control queda una captura, `ime-control-bloc-de-notas.png`: enseña el resultado confirmado, `二本`, debajo de cuatro intentos anteriores en los que salió `nihon` tal cual. El agente miró una captura intermedia y apuntó que componía; esa captura se borró después, al limpiar las que no se podían guardar. El control servía para saber si el fallo era del método o de la app mientras nada componía. El resultado de abajo no se apoya en él.

- **Editor.** Al escribir `nihon` apareció `にほn` subrayado en el cursor. Espacio lo convirtió. Un segundo Espacio abrió la ventana de candidatos justo debajo del texto, no en una esquina de la pantalla. Al confirmar quedó `日本` en la línea, sin duplicados: el texto de la línea, leído por el portapapeles, son exactamente esos dos caracteres (U+65E5 y U+672C).
- **Terminal.** Tras escribir `echo ` con el teclado español, la composición `にほn` apareció subrayada en el cursor del terminal y la ventana de candidatos se abrió junto al cursor. Al confirmar quedó `日本` en la línea del prompt. Al ejecutar, PowerShell imprimió `日本`, y el archivo al que se mandó la salida contiene exactamente esos dos caracteres.
- **Los caracteres se ven**, en los dos paneles: no salen cuadrados vacíos. La guía temía que Consolas, que no los tiene, dejara el terminal sin ellos. Pero se vieron con las fuentes japonesas de Windows ya instaladas. En un Windows sin esas fuentes no se probó.
- **Un detalle de pintado en el terminal.** La composición se dibuja encima del texto gris de predicción de PSReadLine, y el final de ese texto sigue viéndose a la derecha mientras se compone.
- Después de la prueba, la app volvió a escribir bien en español.

Solo se probó el japonés. El chino y el coreano, no.

Al terminar se quitó el japonés de la lista de idiomas.

### Medidas a 240 Hz y a 60 Hz

Con `tools/measure.ps1`, que ahora pone la ventana delante al arrancar y apunta en cada fase si sigue delante. Lo estuvo en las cinco comprobaciones de cada medida. Dos tandas el 2026-12-12, con el portátil enchufado y cambiando solo la frecuencia de la pantalla: la primera, a 240 Hz y después a 60; la segunda, a 60 Hz y después a 240. La carga de la máquina justo antes de medir era del 9, el 27, el 8 y el 16 %, en ese orden. Las teclas de la medida de latencia siguen enviándose con `PostMessage`, como en las medidas anteriores: 120 por medida.

Latencia, en milisegundos: mediana / percentil 95 / percentil 99 / máximo.

| Tramo | 240 Hz, primera tanda | 240 Hz, segunda | 60 Hz, primera tanda | 60 Hz, segunda |
|---|---|---|---|---|
| Tecla → escrita en el PTY | 0,03 / 0,07 / 0,11 / 0,12 | 0,04 / 0,13 / 0,21 / 0,80 | 0,03 / 0,12 / 0,16 / 0,22 | 0,04 / 0,18 / 0,44 / 0,55 |
| Tecla → eco leído y aplicado | 0,29 / 0,55 / 1,68 / 7,43 | 0,44 / 0,74 / 1,72 / 7,00 | 0,46 / 0,75 / 6,63 / 11,66 | 0,58 / 0,92 / 1,71 / 7,68 |
| Tecla → fotograma pintado | 3,05 / 4,84 / 5,67 / 10,62 | 2,05 / 4,93 / 5,88 / 10,70 | 9,02 / 17,01 / 17,99 / 19,05 | 2,45 / 18,50 / 18,84 / 18,97 |
| Tecla → inicio del fotograma siguiente | 6,89 / 8,69 / 9,03 / 14,69 | 5,75 / 8,87 / 9,94 / 14,92 | 25,69 / 33,50 / 34,03 / 34,32 | 18,74 / 34,08 / 35,14 / 35,61 |
| Eco leído → fotograma pintado | 2,76 / 4,54 / 4,81 / 5,31 | 1,61 / 4,54 / 5,11 / 5,14 | 8,13 / 16,43 / 16,90 / 17,53 | 1,75 / 17,89 / 18,36 / 18,44 |

| Reposo y arranque | 240 Hz, primera tanda | 240 Hz, segunda | 60 Hz, primera tanda | 60 Hz, segunda |
|---|---|---|---|---|
| CPU con el foco en el terminal, 60 s, por el contador de tiempos | 0,000 s: 0,00 % de un núcleo | 3,766 s: 6,28 % | 0,016 s: 0,03 % | 0,359 s: 0,60 % |
| Repintados del terminal en esos 60 s | 0 | 0 | 1 | 0 |
| CPU con el foco en el editor, 30 s, por el contador de tiempos | 0,83 % de un núcleo | 4,74 % | 1,46 % | 1,46 % |
| Renders de la ventana con el foco en el editor, 27 s | 53 | 53 | 62, en una ráfaga: no vale | 53 |
| Memoria privada en reposo | 431,4 MB | 431,4 MB | 431,4 MB | 431,6 MB |
| Arranque: primer render de la ventana | 133 y 145 ms | 137 y 139 ms | 138 y 132 ms | 137 y 138 ms |
| Arranque: primer pintado del terminal con bytes del pseudoterminal | 166 y 179 ms | 171 y 171 ms | 170 y 163 ms | 167 y 171 ms |

Cómo leerlo:

- **La deducción sobre 60 Hz se cumple.** La nota calculaba, sin medirlo, unos 17 ms en el percentil 99 de eco leído a fotograma. Midió 16,90 y 18,36 ms, un refresco de 60 Hz, y el doble del objetivo de 8 ms del plan. Con la cota superior, contada desde el eco leído, son 33,47 y 34,20 ms, dos refrescos; contada desde la tecla, 34,03 y 35,14 ms. El presupuesto del plan hay que expresarlo en refrescos, no en milisegundos.
- **A 240 Hz repite lo de antes.** En el percentil 99 de eco leído a fotograma, 4,81 y 5,11 ms, frente a los 5,06 del 2026-11-30.
- **Los percentiles altos repiten entre tandas; las medianas, no.** A 60 Hz, de tecla a fotograma pintado dio 9,02 ms en la primera y 2,45 en la segunda. Lo más probable: la medida envía una tecla cada 120 ms, a intervalo fijo, y las teclas no caen repartidas por igual dentro del refresco. El percentil 99, que mide el peor caso, depende menos de eso. No se comprobó.
- **La fase del editor de la primera medida a 60 Hz no vale.** Con el foco en el editor, el cursor parpadea y la ventana se repinta 2 veces por segundo; así salió en las otras tres. En esa, los renders salieron en una ráfaga de doce segundos, hasta 36 en un segundo, y después no hubo parpadeo (`m60-perf.log`). Su 1,46 % no mide el parpadeo. La de la segunda tanda sí lo mide, y da también 1,46 %.
- **La CPU en reposo con el foco en el terminal no repite: 0,00, 0,03, 0,60 y 6,28 % de un núcleo**, las cuatro con 0 o 1 repintados. La diferencia es, sobre todo, del contador de tiempos de Windows con el que se midieron: da valores por debajo y por encima de todo lo que la app gasta medido por ciclos. Las cifras de CPU de esta tabla, una a una, no valen. Es el apartado siguiente.

### CPU en reposo: medida por ciclos de procesador

Una medida de 60 s da una sola cifra, y las cuatro de arriba no se parecen entre sí. Para ver por qué, se midió después en ventanas de 10 s, separadas por algo más de un segundo sin medir, con la app recién arrancada en «Terminal primero», delante y sin tocar nada. Se hizo con dos contadores de Windows, uno detrás de otro. El primero llevó a una conclusión equivocada, que llegó a estar escrita en esta nota.

**La conclusión equivocada: «va por rachas».** Las cuatro primeras series, de la A a la D, usaron el contador de tiempos de Windows (`TotalProcessorTime`), que es el de `measure.ps1`. Dieron ventanas a cero junto a tramos de minutos con ventanas de entre el 2 y el 9 % de un núcleo. De ahí salió que la CPU en reposo a 240 Hz «va por rachas de hasta el 9 %». Las dos revisiones que se hicieron después señalaron, cada una por su lado, que ese contador no da para decirlo:

- No mide: cada 15,6 ms carga ese paso entero al hilo que encuentra ejecutándose. Todas las cifras de esas series son múltiplos exactos de 15,6 ms.
- Los dos hilos de GPUI que trabajan en reposo se despiertan en cada refresco de pantalla y trabajan unas decenas de microsegundos. Según caigan los pasos del reloj respecto a los refrescos, el contador puede no encontrarlos nunca o encontrarlos muchas veces seguidas.

**La comprobación, sin la app.** `tools/comprobar-ciclos.ps1` pone un hilo a hacer lo mismo con un gasto mínimo que se sabe de antemano: espera cada refresco con `DwmFlush` y gira 40 microsegundos de reloj, 240 veces por segundo. Si nadie lo interrumpe, ocupa un núcleo 96 ms cada 10 s como mínimo; lo de más es lo que cuesta la espera. En seis ventanas de 10 s (`ciclos-comprobacion.txt`):

| Contador | Lo que dio en cada una de las seis ventanas |
|---|---|
| De ciclos de procesador | 127,2, 127,9, 127,4, 128,2, 128,9 y 128,5 ms |
| De tiempos | 109,4, 0,0, 15,6, 46,9, 15,6 y 15,6 ms |

Con un proceso que gira sin parar, los dos contadores coinciden: 100,5 y 100,0 % de un núcleo. Repetida el 2026-12-13 con el guion corregido (`ciclos-comprobacion-2.txt`), sale lo mismo: por ciclos, entre 145,5 y 151,4 ms en las seis ventanas; por el contador de tiempos, 0,0, 375,0, 0,0, 359,4, 0,0 y 46,9 ms; y con el proceso que gira, 99,6 y 99,2 %. La cifra por ciclos es más alta que la primera vez con el mismo mínimo de 96 ms: lo que cuesta la espera cambia con el estado de la máquina, y de eso trata buena parte de este apartado. Las dos siguientes, con el portátil enchufado, volvieron a dar lo de la primera: entre 127,6 y 129,3 ms (`ciclos-comprobacion-3.txt`) y entre 126,9 y 127,7 ms, ya con el guion final (`ciclos-comprobacion-4.txt`). Lo más probable es que la diferencia de la segunda sea la batería. Los dos primeros registros no apuntan la corriente; consta en las series de reposo de al lado: enchufado en la serie 4 y «sin enchufar» en la primera de la tanda con batería. Los dos últimos ya la apuntan.

**Qué mide el contador de ciclos.** `QueryProcessCycleTime` y `QueryThreadCycleTime` cuentan, sin muestrear, el tiempo que cada hilo ocupa un núcleo, también dentro de Windows. Leerlos no pide permisos de administrador. Tres cosas hacen falta para leer bien sus cifras:

- **Cuenta tiempo, no trabajo.** Lo que avanza no son ciclos reales del núcleo, sino un reloj del procesador (el TSC) que en este equipo va a ritmo fijo, 3.072 MHz según el propio procesador y según el registro de Windows, vaya el núcleo rápido o lento. `tools/ciclos.ps1` comprueba que el procesador declara ese ritmo fijo y se niega a medir si no. El mismo trabajo cuesta más «ciclos» en un núcleo que va despacio.
- **Pasarlo a tiempo es dividir por esa frecuencia.** Las medidas del 2026-12-12 y la primera comprobación dividieron por una frecuencia medida con un bucle al arrancar cada guion, entre 3.050 y 3.069 millones de ciclos por segundo. Esa medida sale algo corta, así que sus porcentajes están inflados entre un 0,1 y un 0,7 % de su valor: una o dos centésimas. Desde el 2026-12-13 los guiones dividen por los 3.072 millones que da el procesador y apuntan al lado la medida del bucle.
- **«% de un núcleo» es tiempo ocupando algún núcleo entre tiempo de reloj.** No es el tanto por ciento de lo que un núcleo puede dar. Este procesador, un Intel Core Ultra 9 275HX, es híbrido: tiene 8 núcleos de rendimiento y 16 de eficiencia, sin hilos dobles, y sus núcleos no van siempre igual de rápido.

**Las series por ciclos.** Son cuatro, del 2026-12-12, con `tools/reposo.ps1`, que apunta los dos contadores en las mismas ventanas. Los porcentajes son de un núcleo: mínimo / mediana / máximo.

| Serie | Tramo | Ventanas | Por ciclos | Contador de tiempos |
|---|---|---|---|---|
| 1, a 240 Hz | Con otra prueba en marcha en la máquina | 12 | 0,68 / 0,72 / 0,82 % | 0,00 % en las doce |
| 1, a 240 Hz | Máquina quieta | 22 | 1,40 / 1,84 / 2,01 % | 0,16 / 2,18 / 6,09 % |
| 2, a 240 Hz | Máquina quieta | 34 | 1,61 / 1,87 / 2,03 % | 0,16 / 0,47 / 4,52 % |
| 4, a 240 Hz | Máquina quieta | 11 | 1,82 / 1,95 / 2,04 % | 1,09 / 1,87 / 3,43 % |
| 4, a 240 Hz | Con cuatro procesos girando | 9 | 0,84 / 0,89 / 1,05 % | 0,00 % en las nueve |
| 4, a 240 Hz | Máquina quieta otra vez | 5 | 1,80 / 1,98 / 2,05 % | 0,31 / 0,78 / 1,72 % |
| 3, a 60 Hz | Máquina quieta | 24 | 0,65 / 0,80 / 0,82 % | 0,47 / 1,33 / 2,50 % |

En las series 2, 3 y 4 consta el portátil enchufado y la ventana delante en cada una de las ventanas de la tabla. En la 1 solo consta la ventana delante al empezar y al acabar, y la corriente no quedó apuntada.

Fuera de la tabla quedan nueve ventanas. Cuatro caen a caballo entre dos tramos: 1,11 y 1,71 % en la serie 1, y 1,37 y 1,26 % en la 4. Las otras cinco son las dos últimas de la serie 2 y las tres últimas de la 4; de ellas se habla más abajo.

Lo que se ve:

- **Medido por ciclos, el consumo no va por rachas: con la máquina quieta es estable.** A 240 Hz, las 72 ventanas de los cuatro tramos con la máquina quieta quedan entre el 1,40 y el 2,05 % de un núcleo, con medianas de 1,84, 1,87, 1,95 y 1,98 %.
- **El contador de tiempos, en esas mismas ventanas, da cualquier cosa.** En la serie 2 leyó entre el 0,16 y el 0,94 % en las 26 primeras ventanas y entre el 1,72 y el 4,52 % en las seis siguientes, mientras el consumo por ciclos seguía entre el 1,80 y el 1,96 %. Leyó 0,00 % en las 21 ventanas de los dos tramos con otra cosa girando en la máquina, con un consumo por ciclos de entre el 0,68 y el 1,05 %. A 60 Hz lee de más: una mediana del 1,33 % con un consumo por ciclos del 0,80 %.
- **A 60 Hz, el 0,8 % de un núcleo.** 23 de las 24 ventanas quedan entre el 0,77 y el 0,82 %. Con la cuarta parte de despertares gasta algo menos de la mitad: cada refresco le cuesta a la app unos 0,13 ms de núcleo a 60 Hz y unos 0,08 ms a 240 Hz, entre los dos hilos. Es tiempo de núcleo, no trabajo: a la sonda del guion, que solo espera, cada espera le costó también más a 60 Hz (entre 60 y 73 mil ciclos) que a 240 Hz (unos 36 mil).
- **Con otros procesos girando sin parar, a la app le cuesta la mitad.** En la serie 4 se arrancaron a propósito cuatro procesos que giran sin parar, durante 1 min 50 s. Mientras giraban, la app pasó del 1,95 al 0,89 % de un núcleo; al parar, volvió al 1,98 %. A la sonda del guion, que hace la misma espera que la app, cada espera le costó también la mitad en ese tramo: 17,6 mil ciclos de mediana, frente a 36,6 mil antes y 35,0 mil después. La app hacía lo mismo en los tres tramos: 240 despertares por segundo y ningún render. Lo que cambia es lo que cuesta cada despertar, para la app y para la sonda a la vez. El registro de esa carga (`reposo-240-carga-procesos.txt`) apunta el arranque de los cuatro procesos y la parada de tres; la del cuarto no quedó apuntada, y que paró se deduce de que el consumo volvió.
- **Lo más probable es que eso explique también el primer tramo de la serie 1**, que no se buscó: sus doce primeras ventanas dieron el 0,7 % y, desde la decimoquinta, entre el 1,40 y el 2,01 %. En esos minutos el segundo revisor ejecutaba una prueba propia: un hilo que gira sin parar, un núcleo entero, y que va soltando otros cuatro hilos que despiertan 240 veces por segundo y giran 40 microsegundos (`emulacion-revisor.ps1` y su salida, `emulacion-revisor.txt`). Empezó antes que la serie, y su última ventana acaba 4 s antes que la primera ventana de la serie que sube. Si fue eso, bastó un solo hilo girando en una máquina de 24 núcleos. La serie enchufada del 2026-12-13 dice que basta: enchufado, con un solo hilo girando la app bajó del 1,78 al 0,69 %.
- **Con el foco en el editor, el 2,5 %.** Ahí el cursor parpadea y la ventana se renderiza dos veces por segundo. Una medida con `measure.ps1`, hecha después de las cuatro series, dio por ciclos el 1,90 % de un núcleo en 60 s con el foco en el terminal y el 2,50 % en los 30 s siguientes con el foco en el editor (`m240c-resumen.txt`). El contador de tiempos dijo 2,84 y 2,60 %. Es una sola medida.
- **En reposo la app no vuelve a renderizar ninguna vista.** En los tramos de la tabla, su registro no apunta ningún render de la ventana, ningún pintado del terminal ni ninguna lectura del pseudoterminal pasados los 20 s de arranque. El registro no ve las presentaciones de fotogramas; lo que dice es que no se volvió a renderizar nada.
- **El tiempo está en dos hilos.** Por ciclos, a 240 Hz el 58 % es del hilo `main` y el 41 % de `VSyncProvider`; a 60 Hz, el 55 y el 42 %. No se midió cuánto de ese tiempo pasa dentro de Windows y cuánto en código de la app: el contador de ciclos no lo separa.

**Por qué cuesta la mitad con otra cosa girando: las pruebas del 2026-12-13.** Las hizo el agente en tres tandas. La primera, tras la cuarta revisión, no tuvo las condiciones de las cuatro series: fue con batería, menos su última medida, a 60 Hz; son pocas ventanas por tramo; y en varias, otra ventana se puso delante. La segunda, tras la quinta revisión, repitió enchufado la prueba sin la app y la serie con carga. La tercera, también enchufado, tras la sexta revisión y con los guiones corregidos por ella, las repitió otra vez, la serie con doce ventanas y un solo tramo de carga. Antes de cada una se comprobó que la máquina estaba en reposo; eso no consta en los registros.

Primero, sin la app (`tools/comprobar-despertar.ps1`). Un hilo espera cada refresco, como los de GPUI, y hace siempre el mismo cálculo, que no toca memoria ni entra en Windows: lo que tarda solo depende de lo rápido que vaya el núcleo. Se apunta en qué clase de núcleo despierta y cuánto tarda el cálculo por el reloj. Con batería (`despertar-comprobacion.txt`):

| Condición | Dónde despertó | Lo que tardó el cálculo |
|---|---|---|
| Girando sin esperas, como referencia | Fijado a un núcleo de cada clase | 10,0 µs en el de rendimiento y 10,5 en el de eficiencia |
| Máquina quieta | El 93 % de las veces en núcleos de eficiencia | 25,8 µs en eficiencia; 10,7 las 84 veces que cayó en rendimiento |
| Un proceso girando | El 62 % en núcleos de rendimiento | 10,6 µs en rendimiento y 22,3 en eficiencia |
| Cuatro procesos girando | El 100 % en núcleos de rendimiento | 12,6 µs |
| Máquina quieta, otra vez | El 100 % en núcleos de eficiencia | 27,3 µs |
| Máquina quieta, fijado a un núcleo de rendimiento | | 21,9 µs |
| Máquina quieta, fijado a un núcleo de eficiencia | | 26,8 µs |
| Cuatro procesos girando, fijado a un núcleo de rendimiento | | 11,5 µs |
| Cuatro procesos girando, fijado a un núcleo de eficiencia | | 21,9 µs |

El hilo entero ocupó un núcleo el 1,09 y el 1,21 % del tiempo en las dos pasadas con la máquina quieta, el 0,67 % con un proceso girando y el 0,58 % con cuatro. En las cuatro últimas filas el hilo hace el cálculo seis veces seguidas en cada despertar. La primera tarda como mucho un 4 % más que las otras cinco, que tardan lo mismo entre sí: no es un arranque lento que se pase enseguida. En una pasada más, sin fijar y con la máquina quieta, en los núcleos de eficiencia pasó igual (25,9 µs la primera y 25,4 las demás); las 213 veces que despertó en uno de rendimiento, la primera tardó 42,2 µs y las cinco siguientes, entre 21,9 y 22,2.

Enchufado, en la segunda tanda (`despertar-comprobacion-2.txt`):

| Condición | Dónde despertó | Lo que tardó el cálculo |
|---|---|---|
| Girando sin esperas, como referencia | Fijado a un núcleo de cada clase | 9,0 µs en el de rendimiento y 11,0 en el de eficiencia |
| Máquina quieta | El 100 % de las veces en núcleos de rendimiento | 17,9 µs |
| Un proceso girando | El 100 % en núcleos de rendimiento | 10,0 µs |
| Cuatro procesos girando | 1.196 de 1.200 veces en núcleos de rendimiento | 9,9 µs |
| Máquina quieta, otra vez | 1.196 de 1.200 veces en núcleos de rendimiento | 16,6 µs |
| Máquina quieta, fijado a un núcleo de rendimiento | | 16,6 µs |
| Máquina quieta, fijado a un núcleo de eficiencia | | 23,0 µs |
| Cuatro procesos girando, fijado a un núcleo de rendimiento | | 9,3 µs |
| Cuatro procesos girando, fijado a un núcleo de eficiencia | | 21,9 µs |

El hilo entero ocupó un núcleo el 0,70 y el 0,92 % del tiempo en las dos pasadas con la máquina quieta, el 0,43 % con un proceso girando y el 0,46 % con cuatro. En las cuatro últimas filas, la primera de las seis veces tarda como mucho un 5,4 % más que las demás (17,5 frente a 16,6 µs). En la pasada sin fijar con el cálculo seis veces seguidas despertó siempre en núcleos de rendimiento y tardó 19,9 µs la primera vez y entre 18,9 y 19,3 las demás. El guion de esta tanda mira el procesador nada más despertar y cuenta las veces que el cálculo acaba en otro: 2 de 1.200 en esa pasada y ninguna en las demás. Repetida en la tercera tanda, con el guion final (`despertar-comprobacion-3.txt`), dio lo mismo: despertó siempre o casi en núcleos de rendimiento; el cálculo tardó 16,9 y 18,2 µs con la máquina quieta y 9,9 con uno y con cuatro procesos girando; fijado, 17,9 y 23,0 µs con la máquina quieta y 9,3 y 21,9 con cuatro procesos; y girando sin esperas, 9,2 y 10,5 µs.

Después, con la app y carga puesta a propósito, a 240 Hz. La carga son hilos del propio guion que giran sin parar. Con batería (`reposo-240-carga-2.txt`):

| Tramo | Ventanas | Por ciclos | La sonda despertó en núcleos de rendimiento |
|---|---|---|---|
| Máquina quieta | 8 | 1,86 / 2,16 / 2,53 % | Entre el 2 y el 43 % de las veces |
| Un hilo girando | 8 | 0,87 / 1,22 / 1,43 % | Entre el 43 y el 97 % |
| Cuatro hilos girando | 1 | 0,92 % | El 99 % |

Las otras trece ventanas de esa serie acabaron sin la app delante y no entran en la tabla: siete con los cuatro hilos girando, entre el 0,98 y el 1,38 %, y las seis del final con la máquina quieta, entre el 1,56 y el 2,07 %. El registro de la app apunta un repintado dentro de la ventana en la que perdió el primer plano; el guion de ese momento no apuntaba quién se lo quedó.

Enchufado, en la segunda tanda y con la misma carga (`reposo-240-enchufado.txt`). Las 30 ventanas acabaron con la app delante, y el registro de la app no apunta ningún render, pintado ni lectura pasados los 20 s de arranque:

| Tramo | Ventanas | Por ciclos | La sonda despertó en núcleos de rendimiento | A la sonda, cada espera le costó |
|---|---|---|---|---|
| Máquina quieta | 14 | 1,59 / 1,78 / 1,84 % | El 100 % de las veces | Entre 30,1 y 38,0 mil ciclos |
| Un hilo girando | 8 | 0,68 / 0,69 / 0,70 % | El 100 % | Entre 12,0 y 14,9 mil |
| Cuatro hilos girando | 8 | 0,66 / 0,67 / 0,68 % | El 100 % | Entre 13,7 y 15,1 mil |

De las 14 ventanas con la máquina quieta, ocho son de antes de la carga, entre el 1,72 y el 1,79 %, y seis de después, entre el 1,59 y el 1,84 %. Repetida en la tercera tanda, con el guion corregido tras la sexta revisión, en doce ventanas, todas con la app delante (`reposo-240-enchufado-2.txt`): con la máquina quieta, ocho ventanas, 1,58 / 1,72 / 1,79 %; con un hilo girando, cuatro ventanas, 0,68 / 0,69 / 0,70 %; la sonda despertó siempre en núcleos de rendimiento.

Por último, con la app limitada a una clase de núcleos, sin carga, ocho ventanas cada vez y con batería (`reposo-240-rendimiento.txt` y `reposo-240-eficiencia.txt`):

| La app solo puede usar | Por ciclos | |
|---|---|---|
| Los 8 núcleos de rendimiento | 1,06 / 1,94 / 2,20 % | Cinco ventanas entre el 1,82 y el 2,20 % y tres entre el 1,06 y el 1,13 % |
| Los 16 núcleos de eficiencia | 1,76 / 2,33 / 2,98 % | |

Lo que dicen esas pruebas:

- **El trabajo es el mismo; lo que cambia es lo rápido que va el núcleo que lo hace.** Con la máquina quieta, el mismo cálculo tarda en torno al doble que con el hilo girando sin esperas, sea cual sea la clase de núcleo y la corriente. Con batería, entre 2,2 y 2,6 veces: 21,9 µs fijado a un núcleo de rendimiento y de 25,8 a 27,3 µs en los de eficiencia, frente a 10,0 y 10,5 µs. Enchufado, entre 1,8 y 2,2 veces: de 16,2 a 19,9 µs en los de rendimiento y 23,0 µs fijado a uno de eficiencia, frente a 9,0-9,2 y 10,5-11,0 µs.
- **Con otra cosa girando, el cálculo vuelve a tardar casi lo mismo que girando en los núcleos de rendimiento:** de 10,6 a 12,6 µs con batería y de 9,3 a 10,0 µs enchufado. Fijado a uno de eficiencia tardó 21,9 µs con cuatro procesos girando, con batería y enchufado (26,8 y 23,0 con la máquina quieta): algo menos, pero sigue al doble de la referencia. No se apuntó en qué núcleos giraba la carga ni se probó con la carga en núcleos de eficiencia, así que no se sabe si la diferencia es de la clase de núcleo o de dónde giraba la carga.
- **En qué clase de núcleo despiertan depende de la corriente, y no es lo principal de lo que encarece la máquina quieta.** Con batería y la máquina quieta, Windows despertó el hilo de prueba casi siempre en núcleos de eficiencia (el 93, el 100 y el 82 % de las veces en tres pasadas) y la sonda del guion, con la app abierta, entre el 57 y el 98 % en las tres series sin limitar núcleos (entre el 49 y el 100 % contando las dos con la app limitada); con un proceso girando, el hilo de prueba despertó el 62 % de las veces en los de rendimiento, y con cuatro, el 100 %. Enchufado despertaron en núcleos de rendimiento siempre o casi, con la máquina quieta y con carga: el hilo de prueba en todas sus pasadas, y la sonda en todas las ventanas de las dos series con carga y en las ocho de la serie de 60 Hz de ese día. Enchufado, con el hilo de prueba y la sonda siempre o casi en núcleos de rendimiento (en cuáles corre la app no se midió), la app con la máquina quieta cuesta poco menos (el 1,72 y el 1,78 % frente al 1,88 a 2,16 % con batería) y sigue costando entre 2,5 y 2,6 veces lo que con carga. La clase sí suma: fijado a un núcleo de eficiencia, al hilo de prueba el cálculo le tarda un 22 % más con batería y entre un 28 y un 39 % más enchufado que fijado a uno de rendimiento, y con la máquina quieta ese hilo ocupó el 1,09 y el 1,21 % de un núcleo con batería, casi siempre en los de eficiencia, frente al 0,70 y el 0,92 % enchufado. El plan de energía, «Equilibrado», trata distinto al procesador según la corriente: cambian doce de sus ajustes de procesador (`plan-energia.txt`). Entre ellos, la preferencia entre energía y rendimiento, donde 0 es todo rendimiento, está en 25 enchufado y en 50 con batería; el mínimo de núcleos sin aparcar, en el 50 y en el 10 %; y el umbral de carga a partir del cual sube el rendimiento, en el 30 y en el 90 %, o en el 60 y en el 90 % en el ajuste propio de los núcleos de clase 1, que aquí son los de rendimiento. No se sabe cuáles pesan en lo medido. Del 1,9 % del 2026-12-12 no hay dato de la clase de núcleo; se midió enchufado, como esas dos series.
- **Limitar la app a los núcleos de rendimiento no la abarata por sí solo.** Cinco de sus ocho ventanas siguen en torno al 2 %. Encaja con las tablas de la prueba sin la app: un núcleo de rendimiento con la máquina quieta también va despacio.
- **Lo que la abarata es que haya otra cosa girando.** Enchufado, con un solo hilo girando baja algo más de un 60 %, del 1,78 al 0,69 % de mediana, y con cuatro queda en el 0,67 %: las 16 ventanas con carga están entre el 0,66 y el 0,70 %. Con batería bajó menos y con más dispersión: con un hilo, algo más de un 40 %, del 2,16 al 1,22 % de mediana; con cuatro, el 0,92 % en la única ventana con la app delante (las otras siete, sin la app delante, dieron entre el 0,98 y el 1,38 %). El 2026-12-12, enchufado y con cuatro procesos aparte, el 0,89 %.
- **Las tres ventanas baratas de la serie de rendimiento no se explican con lo apuntado.** El guion no puso carga. La máquina estuvo algo más ocupada en dos de ellas (el 4,7 y el 5,1 %) y no en la tercera (el 2,7 %).
- **Un dato de la primera tabla que no encaja del todo.** En la primera pasada con la máquina quieta, las 84 veces que el hilo despertó en un núcleo de rendimiento el cálculo tardó 10,7 µs, como girando; fijado a uno de rendimiento, menos de un minuto después, tardó 21,9. Esa pasada iba justo detrás de la medida de referencia, que tuvo dos núcleos girando, y el guion de esa tanda no esperaba entre una y otra: lo más probable es que fuera eso. El de las otras dos espera 3 s antes; enchufado, donde el hilo despierta siempre en núcleos de rendimiento, esa pasada dio 17,9 µs. Con batería no se repitió.
- **Con batería salió algo más cara que enchufada, y menos estable.** Tres series con batería sin limitar núcleos suman 22 ventanas con la máquina quieta: medianas del 1,88 % (diez ventanas, `reposo-240-una-carga.txt`), el 2,16 % (ocho) y el 2,06 % (cuatro, `prueba-foco.txt`), entre el 1,69 y el 3,04 %, con tres ventanas en torno al 3 %. Enchufado, el 1,78 % en la segunda tanda (14 ventanas, entre el 1,59 y el 1,84 %), el 1,72 % en la tercera (8 ventanas, entre el 1,58 y el 1,79 %) y, el 2026-12-12, medianas del 1,84 al 1,98 % en cuatro tramos (72 ventanas, entre el 1,40 y el 2,05 %; la corriente consta en tres de ellos). Con carga la diferencia es mayor: con un hilo girando, el 1,22 % con batería y el 0,69 % enchufado. Es un solo día, y con batería son pocas ventanas.

Así que el 1,9 % es lo que la app ocupa un núcleo cuando en la máquina no gira nada más. Las pruebas sin la app apuntan a que es porque el núcleo va entonces más despacio: al mismo cálculo le cuesta en torno al doble, con batería y enchufado. No lo explica todo: enchufado, de la máquina quieta a la máquina con carga el cálculo pasa de 16,6-18,2 a 9,9-10,0 µs, entre 1,7 y 1,8 veces menos, y la app y lo que le cuesta cada espera a la sonda bajan más: 2,6 y 2,5 veces en la segunda tanda, y 2,5 y 2,3 en la tercera. Lo que falta no lo puede medir ese cálculo, que ni espera ni entra en Windows. Y nada de esto se comprobó con los hilos de la app, que además de calcular tocan memoria y entran en Windows. Con otros hilos o procesos girando sin parar, el mismo trabajo ocupa menos: enchufado, en torno al 40 % de lo que ocupa con la máquina quieta el 2026-12-13 y el 46 % el 2026-12-12; con batería, algo más de la mitad con un hilo y algo menos de la mitad con cuatro.

El mecanismo, según el código de GPUI para Windows, leído en la caché de cargo en la versión fijada (`gpui-pre` 0.3.15):

- Un hilo llamado `VSyncProvider` espera cada refresco de pantalla y, en cada uno, pide a Windows que invalide todas las ventanas de la app (`begin_vsync_thread`, en `gpui-pre-windows-0.3.15/src/platform.rs:432`; la llamada a `RedrawWindow` con `RDW_INVALIDATE` está en la línea 492). En cada refresco comprueba además si se ha perdido el dispositivo gráfico (línea 454) y, por cada ventana, si se puede presentar (línea 470).
- La espera es `DwmFlush` (`gpui-pre-windows-0.3.15/src/vsync.rs:41-59`; la llamada, en la línea 37).
- Cada invalidación llega al hilo `main` como un mensaje de pintado (`draw_window`, en `gpui-pre-windows-0.3.15/src/events.rs:1374-1425`). El hilo actualiza la manipulación directa, llama a la petición de fotograma que la ventana registra en `gpui-pre-0.3.15/src/window.rs:1907`, revisa el estado del IME y valida el rectángulo. Si no hay nada que pintar, vuelve a dormirse.

A 240 Hz son 240 despertares por segundo en cada uno de los dos hilos, haya o no algo que pintar. Es lo que la sección "Medidas de ejecución" ya decía.

Dos episodios sin explicar, que son las cinco ventanas apartadas del 2026-12-12:

- **En la serie 2**, al final y durante unos 18 s, el registro de la app apunta renders de la ventana (hasta 103 en un segundo), pintados del terminal y 22 lecturas del pseudoterminal. En las dos últimas comprobaciones la ventana ya no estaba delante. Esas dos ventanas dieron el 1,14 y el 6,69 %.
- **En la serie 4**, durante unos 10 s del final, el registro apunta 202 renders, 74 y 122 de ellos en dos segundos sueltos, y 7 pintados del terminal, sin lecturas del pseudoterminal y con la ventana delante. La ventana de 10 s que contiene el primero dio el 5,06 %; las dos siguientes, el 1,88 y el 1,94 %. En la del 5,06 % el hilo `VSyncProvider` costó 47,4 ms, cuando en las ventanas quietas de esa serie cuesta entre 73 y 84: cada despertar le salió más barato, como cuando hay otra cosa girando en la máquina.
- El guion no envía nada a la app en ese tiempo. No se sabe qué fue.
- **Una pista, del 2026-12-13.** Ese día la app perdió el primer plano en varias series, porque otra ventana se puso delante (`reposo-60-b.txt`; en `prueba-foco.txt` la pérdida la provocó el agente para probar ese camino). Eso encaja con el primer episodio. Del 2026-12-12 no hay ese dato.

Qué se comprobó aparte:

- **El ritmo de los refrescos no cambia.** Entre ventana y ventana, la sonda contó durante un segundo cuántas veces volvía `DwmFlush`: entre 239,8 y 241,0 por segundo en todas las muestras a 240 Hz de las series 2 y 4, y 60,0 en todas las de 60 Hz.
- **La pantalla no se apagó.**
- **A 60 Hz sale algo menos que el 2026-12-12.** El 2026-12-13, enchufado, cuatro ventanas con la app delante dieron entre el 0,69 y el 0,73 % (`reposo-60-b.txt`), frente al 0,77 a 0,82 % de 23 de las 24 del 2026-12-12. Las otras cuatro acabaron sin la app delante. Esa serie se hizo para comprobar el cambio de frecuencia y su vuelta con el guion corregido; en un primer intento la app no estaba delante al empezar, y el guion cortó y devolvió la pantalla a 240 Hz (`reposo-60-b-sin-foco.txt`).

Qué no se sabe:

- **Por qué el núcleo va despacio con la máquina quieta.** Lo más probable es que baje de velocidad cuando hay poco que hacer y no le dé tiempo a subirla en las decenas de microsegundos que dura cada despertar. Es una suposición: lo medido es cuánto tarda un cálculo, no la frecuencia del núcleo ni su estado de reposo. Para verlo, y para saber en qué núcleo corre cada hilo de la app y si le pasa lo mismo que al hilo de prueba, hace falta un perfilador de Windows (ETW, con Windows Performance Recorder), que pide permisos de administrador. No se hizo.
- **Cuánto cuesta con trabajo corriente en la máquina**, como una compilación o un agente escribiendo. Solo se probó con hilos y procesos que giran sin parar.
- **Si las series con la app limitada a una clase de núcleos dan lo mismo enchufado.** Solo se hicieron con batería. La prueba sin la app y la serie con carga sí se hicieron enchufado, dos veces cada una, el mismo día.
- **Por qué con batería la carga la abarata menos.** Con un hilo girando quedó en el 1,22 % con batería y en el 0,69 % enchufado. Con batería la sonda seguía despertando parte de las veces en núcleos de eficiencia, donde en la prueba sin la app el cálculo sigue tardando el doble que girando aunque haya carga (de 21,9 a 22,3 µs). Solo encaja en parte: en las cuatro ventanas en que la sonda despertó el 88 % o más de las veces en núcleos de rendimiento la app dio entre el 0,87 y el 1,43 %, y con cuatro hilos y la sonda al 99 %, el 0,92 %; enchufado, entre el 0,66 y el 0,70 %. En la prueba sin la app, con carga y en núcleos de rendimiento, el cálculo también tardó más con batería (de 10,6 a 12,6 µs) que enchufado (de 9,3 a 10,0). Y con la corriente cambian doce ajustes de procesador del plan de energía. No se comprobó.
- **Cuánto es en un monitor de 60 Hz de verdad**, en otra máquina o con versiones más nuevas de GPUI. El 60 Hz de aquí es este mismo panel puesto a 60 Hz, y solo se midió enchufado.
- **Si depende de lo que haya en pantalla.** Durante todas las medidas estaba abierta la aplicación de escritorio del agente. No se midió con el escritorio vacío. Un indicio de que algo influye: cuando el primer plano lo tiene otra aplicación, a la sonda cada espera le cuesta más, unos 60 mil ciclos en vez de 35 a 42 mil (`prueba-foco.txt`). Depende de cuál sea: con una ventana de prueba pequeña y vacía delante apenas cambió, 34,9 mil ciclos frente a 34,4 a 36,5 mil en una serie y 21,1 y 22,5 mil frente a 19,4 mil en otra (`prueba-primer-plano.txt`).

Qué queda de las medidas anteriores:

- **Todas las cifras de CPU en reposo de esta nota que no están en este apartado son del contador de tiempos**: las del 2026-11-30, las del 2026-12-04 y, del 2026-12-12, las cuatro medidas de 60 s y las series de la A a la E. Una a una no valen. El «ruido mayor que el umbral» de esas medidas era, sobre todo, del contador: da valores por debajo y por encima de todo lo medido por ciclos. No se puede comprobar medida a medida, y el consumo por ciclos también cambia, a cerca de la mitad o menos, cuando hay otra cosa girando en la máquina.
- **Las medias de mucho rato se acercan más, sin que se haya comprobado cuánto.** No hay ninguna medida larga con los dos contadores a la vez. En la sesión de dos horas, dos tramos casi en reposo, de 31 y 62 minutos, dan por el contador de tiempos el 1,92 y el 1,75 % de un núcleo (`estabilidad-memoria.txt`: de 17,3 a 53,1 s de CPU en el primero, y de 89,1 a 154,3 s en el segundo). En las tres series por ciclos de 240 Hz juntas, 102 ventanas y 17 minutos, el contador de tiempos dio de media el 1,43 % y el de ciclos, el 1,70 %.
- **Las de pocos minutos, ni en media.** A 60 Hz, la serie C dio una media del 0,45 % y la 3, del 1,44 %, con un consumo por ciclos del 0,80 %. Las series A, B y D, las tres a 240 Hz, dieron juntas una media del 1,47 % en 90 ventanas, con ventanas de entre el 0,00 y el 9,38 %.
- Esas series siguen en la carpeta de datos, como registro del error: `reposo-240-estable` (A), `reposo-240-sonda` (B), `reposo-60-sonda` (C), `reposo-240-sonda2` (D) y `reposo-240-guion` (E).

Qué significa para el criterio "CPU en reposo bajo 1 %":

- **Sobre un núcleo, a 240 Hz y con la máquina quieta, no se cumple.** Con el foco en el terminal y el portátil enchufado es el 1,9 %, estable, el 2026-12-12, y entre el 1,7 y el 1,8 % en las dos series enchufadas del 2026-12-13; con batería, entre el 1,9 y el 2,2 % de mediana según la serie, con ventanas sueltas de hasta el 3,0 %. Con el foco en el editor, el 2,5 %.
- **Sobre un núcleo, a 240 Hz y con otra cosa girando en la máquina, depende de la corriente.** Enchufado queda por debajo: entre el 0,66 y el 0,70 % con uno o con cuatro hilos girando (20 ventanas en dos series) y entre el 0,84 y el 1,05 % con cuatro procesos aparte (8 de 9 ventanas por debajo del 1 %). Con batería y un hilo girando, no: entre el 0,87 y el 1,43 %, con una mediana del 1,22 % y 6 de 8 ventanas por encima.
- **Sobre un núcleo, a 60 Hz se cumple por poco:** el 0,8 % el 2026-12-12 y el 0,7 % en cuatro ventanas del 2026-12-13. Solo se midió con la máquina quieta y enchufado: con batería, que a 240 Hz dio medianas del 1,9 al 2,2 % frente al 1,7 a 2,0 % enchufado y ventanas de hasta el 3,0 %, no hay ninguna ventana a 60 Hz.
- **Sobre la máquina, de 24 núcleos, 8 de rendimiento y 16 de eficiencia, se cumple con margen:** el 0,08 % a 240 Hz y el 0,03 % a 60 Hz.
- **La cifra es tiempo ocupando un núcleo, no trabajo.** La más alta sale justo cuando la máquina no hace nada más; lo más probable es que sea porque sus núcleos van entonces más despacio. Un umbral «sobre un núcleo» tiene que decir también en qué condiciones se mide.
- El plan no dice sobre qué base se mide. Es una de las decisiones que quedaban. Se decidió el 2026-12-17; ver "Decisiones (2026-12-17)".
- Según el código, el coste está en la capa de plataforma de GPUI, no en el prototipo. Reducirlo es cambiar GPUI o esperar a que lo cambien.

### Dos horas sin caídas

**Pasa.** El 2026-12-12 la app estuvo abierta 120 minutos seguidos, y después se cerró.

- **No se cayó ni dejó de responder.** `tools/vigilar.ps1` apuntó una muestra por minuto: 121 muestras, todas con la ventana respondiendo (`estabilidad-memoria.txt`).
- **La consola** tiene una sola línea, la del arranque del editor, y ninguna con `panicked` (`estabilidad-consola.txt`).
- **Cerró bien.** Se cerró como con la X, con `tools/ventana.ps1 -Action close`, y el proceso terminó con código 0. Ese código lo vio el agente; no quedó en ningún registro, porque el vigilante ya había acabado.
- **La memoria privada pasó de 430 a 483 MB**, en escalones y sin crecimiento entre ellos:

  | Minuto | Memoria privada | Qué pasaba |
  |---|---|---|
  | 0 | 430 MB | Arranque |
  | 3 a 6 | de 432 a 462 MB, con un pico de 455 por medio | Redimensionar, maximizar y el cambio de escala a 150 % |
  | 10 a 41 | 463 MB, sin moverse | Nada, y la instalación del japonés en Windows |
  | 42 a 55 | de 469 a 479 MB | Los intentos con el IME y su prueba en el editor y en el terminal |
  | 55 a 117 | 479 MB, sin moverse | Una petición a Claude Code cada pocos minutos |
  | 118 a 120 | 483 MB | Últimas peticiones |

  No se investigó si esos escalones son memoria que la app ya no suelta o cachés que crecen una vez, como los glifos a otra escala o las fuentes japonesas. Entre escalones no creció: 62 minutos seguidos en 479 MB.
- **CPU:** 158,4 s en las dos horas, el 2,2 % de un núcleo de media, con todas las pruebas dentro. Es del contador de tiempos de Windows. En un rato tan largo su media se acerca más a la real, pero no se comprobó cuánto: no hay ninguna medida larga con los dos contadores a la vez.

Qué fue el "uso" de esas dos horas. No fue una persona trabajando:

- Los siete primeros minutos, las pruebas de Claude Code y el cambio de escala. Después, hasta el minuto 50, la instalación del IME y su prueba, con la app en reposo casi todo el rato.
- Desde el minuto 51, Claude Code abierto dentro del terminal, con una petición cada 4 a 14 minutos. De la primera queda la captura de la respuesta. Entre petición y petición la app estaba en reposo.
- El equipo no se suspendió: el vigilante le pide a Windows que no lo haga. Suspender y reanudar con la app abierta no se probó.

Lo que pasó dentro de la sesión y no era parte de la prueba:

- Se reinició `ctfmon.exe`, y se añadieron y quitaron idiomas de entrada varias veces. La app siguió respondiendo.
- La pantalla estuvo unos 20 s a 77 Hz, por un error del agente al probar `tools/pantalla.ps1`. Volvió a 240 Hz. La app siguió respondiendo. De esto no quedó registro: lo apunta el agente.
- **La última petición a Claude Code se quedó sin respuesta**, y no por el terminal.
- **No se pudo salir de Claude Code al final.** Mientras reintentaba esa petición, las dos pulsaciones de Ctrl+C cancelaron el reintento en vez de salir. La app se cerró con Claude Code dentro. Unos segundos después quedaba vivo un proceso `claude` hijo; al volver a mirar ya no había ninguno. Lo vio el agente; no quedó registro. No se midió cuánto tardó en irse, ni se sabe si acabó solo. Que al cerrar un terminal no queden procesos hijos es algo que `tg-pty` tendrá que comprobar.
- La app de la sesión fue el segundo arranque. El primero se cerró a propósito antes de cuatro minutos; en él se hizo la prueba del primer diálogo de Claude Code.
- **Hubo un intento el día anterior, que no cuenta.** El 2026-12-11 la app llevaba abierta unos 49 minutos cuando se arrancó el vigilante. Apuntó 16 muestras, una por minuto y todas con la ventana respondiendo, y el registro no tiene línea de cierre (`estabilidad-memoria-2026-12-11.txt`). No quedó apuntado por qué se cortó.

### Lo que sigue sin probar

- **Dos monitores con distinta escala.** Hace falta un segundo monitor.
- **La comparación con Windows Terminal.** Está sin hacer todavía, y el método que propone la lista pide una cámara.
- **El teclado físico.** Nada de lo anterior lo toca. Un minuto escribiendo acentos a mano en los dos paneles lo cubre.
- **Otros IME.** Solo se probó el japonés de Microsoft.
- **Dos horas de uso a mano**, y suspender y reanudar el equipo con la app abierta.
- **Por qué en reposo la app cuesta el doble con la máquina quieta** (lo más probable es que el núcleo vaya entonces más despacio, y falta saber por qué), cuánto ocupa la app con trabajo corriente en la máquina, y cuánto gasta en un monitor de 60 Hz de verdad y en otra máquina.
- **Las series con la app limitada a una clase de núcleos, con el portátil enchufado, y la serie de 60 Hz, con batería.** Las primeras solo se hicieron con batería y la segunda solo enchufado. Y repetir otro día las pruebas enchufadas del 2026-12-13: son dos series cada una, del mismo día.
- **En el dock:** `Close` en el menú `...` de un panel y soltar una pestaña sobre el cuerpo de otro panel.

### Herramientas y datos

En `spikes/s1-gpui-kit/tools/`, nuevos:

| Script | Qué hace |
|---|---|
| `teclado.ps1` | Envía teclas por código de exploración |
| `ventana.ps1` | Trae la ventana delante, le cambia el tamaño, la cierra, hace clic y arrastra |
| `captura.ps1` | Guarda una captura de la ventana |
| `pantalla.ps1` | Lee y cambia la frecuencia y la escala de la pantalla principal |
| `ime.ps1` | Lee, elige y enciende el método de entrada de la app |
| `vigilar.ps1` | Apunta cada minuto la memoria, la CPU y si la app responde |
| `reposo.ps1` | Mide la CPU en reposo en ventanas de 10 s, con los dos contadores a la vez y con sus dos hilos. Apunta en cada ventana si la app sigue delante, lo ocupada que está la máquina y en qué clase de núcleo despierta su sonda. Las ventanas que empiezan o acaban sin la app delante no entran en los resúmenes. Al arrancar le quita el primer plano a quien lo tenga, hasta dos veces. Después, si la app lo pierde, solo lo recupera de los procesos que se le digan con `-ReclaimFrom`, que son los únicos cuyo nombre apunta, de otra ventana de la propia app o cuando no lo tiene ninguna ventana, y antes vuelve a mirar quién lo tiene. Da por perdida ante otra aplicación la ventana que acaba con ella delante y también la ventana tras la que esa aplicación toma el primer plano antes de que el guion lo recupere; a la segunda seguida, corta la serie. Con `-Load` pone hilos a girar en las ventanas que se le digan, con `-Cores` limita la app a una clase de núcleos y con `-Hz` cambia la frecuencia de la pantalla y la devuelve al acabar |
| `ciclos.ps1` | El contador de ciclos de procesador que usan `reposo.ps1`, `measure.ps1` y los dos guiones de comprobación. Lee del procesador la frecuencia de su reloj y la clase de cada núcleo, y se niega a medir si ese reloj no va a ritmo fijo |
| `comprobar-ciclos.ps1` | Compara los dos contadores, sin la app, con una carga de gasto mínimo conocido. Apunta la corriente y el plan de energía |
| `comprobar-despertar.ps1` | Sin la app: un hilo espera cada refresco y hace siempre el mismo cálculo. Apunta en qué clase de núcleo despierta, cuánto tarda y cuántas veces acaba el cálculo en otro procesador, con la máquina quieta y con procesos girando. Apunta la corriente y el plan de energía |

`measure.ps1` cambió: pone la ventana delante, apunta si lo está, exige PowerShell 7, da la CPU en reposo también por ciclos y apunta con cuántos ciclos por segundo hizo la cuenta.

Los scripts se corrigieron el 2026-12-12, tras dos revisiones (ver "Verificación de estas pruebas"). Las pruebas del teclado, de Claude Code, de la escala y del IME se hicieron con las versiones de antes. Con las versiones corregidas se repitió cada acción sobre la app abierta: las ocho de `ventana.ps1`, 138 teclas con acentos y símbolos de AltGr con `teclado.ps1`, una captura, leer y apagar el IME, cambiar la frecuencia y la escala, y dos medidas completas con `measure.ps1`. La repetición de la prueba del dock ya usa las versiones corregidas. La de `vigilar.ps1` se probó con tres procesos de prueba: uno que cumple el plazo, uno que sale con código 3 y uno ya cerrado.

`reposo.ps1`, `ciclos.ps1`, `comprobar-ciclos.ps1` y la cifra por ciclos de `measure.ps1` son posteriores a esas dos revisiones. Con sus primeras versiones se tomaron las series 2, 3 y 4, la medida con `measure.ps1` que las siguió y la primera comprobación de los contadores. La serie 1 y las cinco anteriores, de la A a la E, se tomaron con versiones de sesión del guion de reposo, que se fue ampliando entre una y otra.

El 2026-12-13 hubo tres rondas de cambios. En la primera, tras la cuarta revisión, se corrigieron `reposo.ps1`, `ciclos.ps1`, `comprobar-ciclos.ps1` y `measure.ps1`, y se escribió `comprobar-despertar.ps1`. En las otras dos, tras la quinta revisión y tras la sexta, se corrigieron `reposo.ps1`, `comprobar-ciclos.ps1` y `comprobar-despertar.ps1`; `ciclos.ps1` y `measure.ps1` no cambiaron desde la primera. Lo guardado es la última versión. La de después de la quinta revisión, con la que se tomaron las medidas de la segunda tanda, quedó en el historial de git de antes, que no está en esta copia, en el commit anterior al de las correcciones de la sexta; las de antes no se conservan. Lo que cambia al leer los registros:

- **Ciclos por segundo.** En los del 2026-12-12 y en la primera comprobación, los ciclos se pasaron a tiempo con la frecuencia medida con un bucle, que es la que apunta su línea «ciclos por segundo de este procesador» («ciclos por segundo medidos» en `ciclos-comprobacion.txt`; `m240c-resumen.txt` no la apunta). Desde el 2026-12-13, con la que da el procesador; la del bucle va apuntada al lado.
- **`núcleo=`.** En esos mismos registros, en la parte de pasos, es el tiempo pasado dentro de Windows. Desde el 2026-12-13 se llama `modo_núcleo=`.
- **Resúmenes.** En esos mismos registros, los resúmenes del final de cada serie cuentan todas las ventanas, también las que acabaron sin la app delante. Las tablas de esta nota se calcularon aparte, sin ellas. Desde el 2026-12-13 el guion las aparta él mismo y dice cuántas.
- **Un rótulo.** `ciclos-comprobacion.txt` llama «frecuencia nominal del procesador» a los 3.072 MHz, que son la frecuencia del reloj de ciclos.
- **Corriente y plan de energía.** Los dos guiones de comprobación sin la app solo los apuntan desde la segunda tanda del 2026-12-13 (`ciclos-comprobacion-3.txt` y `despertar-comprobacion-2.txt`). `reposo.ps1` apuntaba ya la corriente desde el 2026-12-12 y en esa segunda tanda añadió el plan.
- **Clase de núcleo en la prueba sin la app.** En `despertar-comprobacion.txt` el procesador se leyó al acabar el cálculo; en los otros dos, nada más despertar, y se cuentan las veces que el cálculo acaba en otro.
- **Quién tiene el primer plano.** Los registros de la tanda con batería que lo apuntan dan el nombre del proceso, fuera el que fuera. Desde la segunda tanda solo sale el de los procesos de `-ReclaimFrom`; cualquier otro es «otra aplicación». Desde la sexta revisión, otra ventana de la propia app sale como «la propia app»; el registro apunta al principio la lista de `-ReclaimFrom`; y las ventanas que acaban con la app delante sin haber empezado así llevan la marca «empezó sin ella delante» y tampoco entran en los resúmenes. Así están tomados `reposo-240-enchufado-2.txt` y las tres series de `prueba-primer-plano.txt`.

Los registros de la tanda con batería del 2026-12-13 se tomaron con las versiones corregidas tras la cuarta revisión, que durante ella aún cambiaron tres veces: la carga pasó de un proceso aparte a hilos del guion, el guion empezó a apuntar quién tiene el primer plano y a recuperarlo, y por último a reintentarlo al empezar. `reposo-240-una-carga.txt` y `reposo-240-carga-2.txt` son anteriores a que el guion apuntara quién tiene el primer plano y a que volviera a poner la app delante tras una ventana perdida; por eso la segunda perdió seguidas sus trece últimas ventanas. Solo `reposo-60-b.txt` es posterior a que reintentara poner la app delante al empezar. De `reposo-240-una-carga.txt`, que usaba un proceso de carga aparte, solo valen las diez primeras ventanas, con la máquina quieta: las otras 18, desde que arrancó ese proceso, acabaron sin la app delante. Por eso la carga pasó a ser hilos del propio guion.

Los de la segunda tanda (`despertar-comprobacion-2.txt`, `ciclos-comprobacion-3.txt` y `reposo-240-enchufado.txt`) se tomaron con las versiones corregidas tras la quinta revisión. Los de la tercera (`reposo-240-enchufado-2.txt`, `despertar-comprobacion-3.txt` y `ciclos-comprobacion-4.txt`), con las corregidas tras la sexta. Los dos guiones de comprobación no han cambiado desde entonces. `reposo.ps1` sí, tras la séptima, en lo que hace con el primer plano y no en cómo mide: vuelve a mirar quién está delante cuando la carga ya ha arrancado, y cuenta de otra forma las ventanas perdidas.

En ninguna de las dos series enchufadas perdió la app el primer plano. Lo que hace el guion guardado cuando lo pierde se probó aparte, de dos maneras:

- **Simulado.** `prueba-foco-logica.ps1` saca del guion sus líneas reales, desde las funciones auxiliares hasta el error de una serie cortada, y las ejecuta con la app, el primer plano, `ventana.ps1`, `pantalla.ps1` y los contadores simulados, en veinte casos (`prueba-foco-logica.txt`). Contra el guion de después de la quinta revisión fallan trece (`prueba-foco-logica-antes.txt`) y contra el de después de la sexta, tres (`prueba-foco-logica-antes-2.txt`). No cubre el arranque del guion ni lo que hace `ventana.ps1` por dentro, y un primer plano simulado no es el de Windows.
- **Con la app.** `prueba-primer-plano.ps1` abre una ventana propia y la pone delante en un momento elegido de tres series cortas (`prueba-primer-plano.txt`, enchufado). Con el proceso de esa ventana en `-ReclaimFrom`, el guion apunta su nombre, vuelve a poner la app delante y sigue. Sin él, apunta «otra aplicación», la deja delante y corta la serie a la segunda ventana perdida, con error y con la app cerrada. Y si la ventana de prueba se pone delante mientras arranca la carga, la ventana de medida que empieza así sale marcada y apartada. En un primer intento, del que no se guarda copia, la tercera serie se cortó: al minimizar la ventana de prueba, Windows puso delante otra ventana y no la app. El guion hizo lo que debía; se cambió la prueba. Quedan sin ver con la app los demás caminos: que ninguna ventana esté delante, que lo esté otra ventana de la propia app y que otra aplicación se adelante justo antes de recuperar el primer plano.

Las cifras de CPU de `prueba-primer-plano.txt` no valen como medida: son ventanas de 6 s, pocas, y con otra ventana delante a propósito. Las cinco que cuentan con la máquina quieta dan entre el 1,27 y el 1,69 %: por encima del 1 %, como las series largas, y más bajas que ellas. La sonda baja a la vez (de 34 a 37 mil ciclos por espera en la primera serie y de 19 a 23 mil en las otras dos, sin contar las ventanas con carga), así que lo más probable es que cambiara la velocidad del núcleo y no la app; no se miró por qué.

`measure.ps1` se ejecutó entero una vez tras su último cambio (`m240d-resumen.txt`). Acabó sin error y su primera línea apunta los ciclos por segundo. Sus cifras no valen: la ventana de la app quedó minimizada a mitad de la medida, así que no hay muestras de latencia, y las de CPU no son de reposo con la ventana delante.

Una corrección cambia cómo leer una prueba anterior. La primera versión de `pantalla.ps1` leía mal la escala si el proceso de PowerShell ya había fijado antes su modo de DPI: decía la escala vieja y daba el cambio por fallado cuando sí se había hecho. Se reprodujo con la versión vieja y se comprobó que la nueva lee bien. El cambio de escala de la sesión de dos horas no depende de esa lectura: se comprobó por el tamaño de la ventana y por las capturas.

Los registros de texto que cita esta sección se guardaron en `0002-datos/pruebas-inyectadas/`, que no está en esta copia:

| Archivos | Qué son |
|---|---|
| `teclado-terminal.txt`, `teclado-editor.txt` | El texto que recibió cada panel en la prueba del teclado |
| `ime-terminal.txt`, `ime-editor.txt` | El texto confirmado con el IME en cada panel |
| `dock1-*` | Prueba del dock del 2026-12-11: disposiciones guardadas y consola |
| `dock3-*` | Prueba del dock del 2026-12-12: pasos uno a uno, disposiciones y consola |
| `m240-*`, `m60-*`, `m240b-*`, `m60b-*` | Las cuatro medidas con `measure.ps1` del 2026-12-12: condiciones, resumen y registros de la app |
| `m240c-*` | La medida con `measure.ps1` que siguió a las cuatro series, con la cifra por ciclos |
| `m240d-resumen.txt` | La última ejecución de `measure.ps1`, del 2026-12-13. Solo prueba que el guion cambiado funciona: sus cifras no valen |
| `ciclos-comprobacion.txt`, `ciclos-comprobacion-2.txt`, `ciclos-comprobacion-3.txt`, `ciclos-comprobacion-4.txt` | La comprobación de los dos contadores sin la app: la primera; la de la tanda con batería, con el guion corregido; la de la segunda tanda, enchufado, que ya apunta la corriente; y la de la tercera, con el guion guardado |
| `despertar-comprobacion.txt`, `despertar-comprobacion-2.txt`, `despertar-comprobacion-3.txt` | La prueba sin la app del 2026-12-13, en qué clase de núcleo despierta un hilo y cuánto tarda el mismo cálculo: la de la tanda con batería; la de la segunda, enchufado; y su repetición de la tercera, con el guion guardado |
| `reposo-240-ciclos-1*`, `reposo-240-ciclos-2*`, `reposo-60-ciclos*` | Las series 1, 2 y 3 por ciclos, con el registro de la app en cada una |
| `reposo-240-carga.txt`, `reposo-240-carga-perf.log`, `reposo-240-carga-procesos.txt` | La serie 4; el último dice cuándo giraron los cuatro procesos |
| `emulacion-revisor.ps1`, `emulacion-revisor.txt` | La prueba que el segundo revisor tenía en marcha en el primer tramo de la serie 1, y su salida. La cabecera de la salida no nombra el hilo que gira sin parar; el guion, sí |
| `reposo-240-una-carga*` | La primera serie del 2026-12-13, con batería y un proceso de carga aparte. Solo valen sus diez primeras ventanas, con la máquina quieta |
| `reposo-240-carga-2*` | La serie con carga del 2026-12-13, con batería, con uno y con cuatro hilos girando |
| `reposo-240-enchufado.txt`, `reposo-240-enchufado-perf.log` | La misma serie repetida en la segunda tanda, enchufado |
| `reposo-240-enchufado-2*` | Otra repetición, de doce ventanas y con un solo tramo de carga, en la tercera tanda, enchufado y con el guion de después de la sexta revisión |
| `plan-energia.txt` | El plan de energía y sus doce ajustes de procesador que cambian con la corriente, leídos con `powercfg` el 2026-12-13 |
| `prueba-foco-logica.ps1`, `prueba-foco-logica.txt`, `prueba-foco-logica-antes.txt`, `prueba-foco-logica-antes-2.txt` | La prueba, sin la app, de lo que hace `reposo.ps1` cuando una ventana empieza o acaba sin la app delante y de cómo acaba una serie cortada; su salida con el guion guardado; con el de después de la quinta revisión, trece de veinte casos mal; y con el de después de la sexta, tres |
| `prueba-primer-plano.ps1`, `prueba-primer-plano.txt` | La prueba, con la app, de lo que hace el `reposo.ps1` guardado cuando otra ventana se pone delante, y su salida con el registro de las tres series |
| `reposo-240-rendimiento*`, `reposo-240-eficiencia*` | Las dos series del 2026-12-13 con la app limitada a una clase de núcleos |
| `reposo-60-b*` | La serie de 60 Hz del 2026-12-13; `reposo-60-b-sin-foco.txt` es el primer intento, que el guion cortó |
| `prueba-foco.txt` | Prueba, en la tanda con batería del 2026-12-13, de lo que hacía entonces el guion cuando otra ventana se pone delante |
| `reposo-240-estable*`, `reposo-240-sonda*`, `reposo-240-sonda2*`, `reposo-60-sonda*`, `reposo-240-guion*` | Las series de la A a la E, solo con el contador de tiempos |
| `estabilidad-memoria.txt`, `estabilidad-consola.txt` | La sesión de dos horas |
| `estabilidad-memoria-2026-12-11.txt` | El intento del día anterior, que se cortó |

Las copias son iguales a los originales salvo en tres cosas: los finales de línea; la ruta del ejecutable de la primera línea de los `-resumen.txt`, que se dejó relativa; y, en `reposo-60-b.txt`, el nombre de un proceso, que se quitó. Los originales están en `spikes/s1-gpui-kit/state/medidas/`, que git no guarda, algunos con otro nombre. No tienen original ahí `plan-energia.txt`, los cuatro `prueba-foco-logica` y los dos `prueba-primer-plano`, que se escribieron aquí, ni `ciclos-comprobacion.txt`, `emulacion-revisor.ps1`, `emulacion-revisor.txt`, `dock3-pasos.txt` y `dock3-consola.txt`.

Las capturas se quedan en `spikes/s1-gpui-kit/state/medidas/`, fuera de git, porque enseñan rutas de la máquina.

### Verificación de estas pruebas

Las pruebas y este texto los revisaron agentes distintos del que hizo las pruebas, con el encargo de refutar.

1. **Primera revisión del texto (2026-12-12).** 17 hallazgos: 5 graves, 6 medios y 6 menores. Se corrigieron en el texto antes de seguir.
2. **Dos revisiones de los scripts (2026-12-12).** La primera no encontró errores de sintaxis ni en las llamadas a Windows, y sí 17 hallazgos en los caminos de error y en las comprobaciones de foco. El más serio: `pantalla.ps1` podía cambiar la escala y decir que no había cambiado. La segunda comprobó los 17 arreglos y propuso siete retoques menores, que se aplicaron.
3. **Segunda revisión del texto y revisión de `reposo.ps1`, cada una por su lado (2026-12-12).** Las dos encontraron lo mismo: la frase "la CPU en reposo va por rachas" se apoyaba en un contador que muestrea. Una lo dedujo de los datos y la otra lo reprodujo sin la app. Entonces se midió por ciclos, se reescribió el apartado de la CPU y se corrigieron las líneas de la nota y de la guía que repetían la frase. La revisión del texto dejó además cinco hallazgos medios y una lista de menores, corregidos: un intento de estabilidad del 2026-12-11 que no se mencionaba, una referencia a este apartado cuando aún no existía, párrafos de la guía que contradecían las líneas que citaban, cifras de latencia de una sola de las dos tandas y afirmaciones sin registro que no iban marcadas.
4. **Cuarta revisión (2026-12-13).** Un revisor para el texto y otro para los guiones de medida, y un verificador para cada uno, que repitió sus cuentas y sus pruebas. Ninguno lanzó la app. 27 hallazgos, todos confirmados: 9 medios y 18 menores, ninguno grave. La conclusión central aguantó: las «rachas» eran del contador de tiempos. Lo que cambió:
   - **Cómo se lee la cifra.** El procesador es híbrido y el contador de ciclos mide tiempo ocupando un núcleo, no trabajo. El revisor de los guiones lo reprodujo sin la app y su verificador lo repitió. La suposición que traía la nota, que el procesador dormía más hondo y tardaba más en despertar, no se sostenía. De ahí salen `comprobar-despertar.ps1`, las series del 2026-12-13 y la condición «con la máquina quieta» en todos los resúmenes de esta nota y de la guía.
   - **El texto.** Decía más de lo medido en cuatro sitios: «eso explica», «con la máquina ocupada», «en un rato tan largo sí da una media que vale» y «el ruido era del contador, no de la app». Tenía dos detalles mal en las citas al código de GPUI. Y faltaba el aviso del contador de tiempos junto a las cifras de CPU del 2026-12-04.
   - **Los guiones.** `reposo.ps1` metía en sus resúmenes las ventanas que acababan sin la app delante y no cortaba si no lo estaba al empezar. El proceso de carga de `comprobar-ciclos.ps1` no tenía final propio y seguía girando si mataban al guion. La cuenta de ciclos a tiempo usaba una frecuencia medida que sale algo corta. Varios rótulos y comentarios decían más de lo que hace el código.
   - **Un arreglo propuesto estaba mal.** El revisor del texto dio por ligera la prueba que corría durante la serie 1, que ocupaba un núcleo entero. Lo vio su verificador, y se aplicó su versión.
5. **Quinta revisión (2026-12-13).** Dos revisores, uno para el texto y otro para los guiones, comprobaron las correcciones de la cuarta y lo medido en la tanda con batería. No lanzaron la app. 14 hallazgos: 6 medios y 8 menores, ninguno grave; uno de los medios lo encontraron los dos por separado. Dieron por buenas las cuentas de las tablas, las citas al código, la numeración y 26 de las 27 correcciones anteriores: a una le faltaba su parte en la nota, y había vuelto una generalización que la cuarta revisión había mandado quitar. Lo que cambió:
   - **Lo que la tanda con batería no daba para decir.** El texto daba por regla que con la máquina quieta los hilos despiertan en núcleos de eficiencia, y por hecho que el núcleo va despacio. Todo lo que lo apoyaba se había medido con batería, y la única serie enchufada decía otra cosa sobre la clase de núcleo. Comparaba batería y corriente con la serie de mediana más alta y dejaba sin copiar otra con tres ventanas en torno al 3 %. Y la fila del criterio callaba que con batería y un hilo girando la app pasa del 1 %. Por eso se repitieron enchufado la prueba sin la app y la serie con carga, y se reescribió lo que este apartado saca de ellas.
   - **Los guiones.** `reposo.ps1` le volvía a quitar el primer plano a cualquier aplicación tras cada ventana perdida, sin límite, y escribía su nombre en el registro; en una serie se lo quitó a una que no debía. Se cambió para que, tras una ventana perdida, solo se lo quitara a los procesos que se le digan y cortara la serie si otra aplicación lo tiene dos ventanas seguidas (la sexta revisión encontró dos caminos en que aún podía quitárselo a otra); al arrancar se lo sigue quitando a quien lo tenga, hasta dos veces. `comprobar-despertar.ps1` miraba el procesador al acabar el cálculo y no al despertar, no esperaba tras la medida de referencia y no comprobaba que la carga siguiera viva; ni él ni `comprobar-ciclos.ps1` apuntaban la corriente.
   - **Revisado después.** Las correcciones de esta quinta revisión, las tres medidas de la segunda tanda y lo que este apartado dice de ellas los comprobó la sexta.
6. **Sexta revisión (2026-12-13).** Otros dos revisores, uno para el texto y otro para los guiones, comprobaron las correcciones de la quinta y las medidas de la segunda tanda. No lanzaron la app; el de los guiones ejecutó las líneas reales de `reposo.ps1` con todo lo demás simulado. 24 hallazgos: 6 medios y 18 menores, ninguno grave; dos de ellos, uno medio y uno menor, los encontraron los dos por separado. Rehicieron desde los registros las tablas nuevas, sus proporciones, los recuentos y la numeración: las tablas y la numeración cuadraron, y fallaban una proporción (un 5,4 % donde decía como mucho un 5 %) y dos recuentos (los cambios de los guiones en la primera tanda y los ajustes del plan de energía). Lo que cambió:
   - **Lo que el texto decía de más.** Que la clase de núcleo «no es lo que encarece la máquina quieta», cuando sus propias tablas dicen que despertar en un núcleo de eficiencia suma entre un 20 y un 50 % según la prueba. Que los despertares en núcleos de eficiencia explican que con batería la carga abarate menos, cuando solo lo explican en parte: en las ventanas con la sonda casi siempre en núcleos de rendimiento la app siguió costando más que enchufado (entre el 0,87 y el 1,43 % frente al 0,66 a 0,70 %). Que el plan de energía cambia dos ajustes de procesador con la corriente, y son doce. Y que a 60 Hz el criterio se cumple, sin decir que solo se midió enchufado. Faltaba además un dato que rebaja la explicación del núcleo lento: con carga, el cálculo de la prueba sin la app cambia menos (1,7 a 1,8 veces) que la app (2,5 a 2,6).
   - **Los guiones.** `reposo.ps1` decidía recuperar el primer plano con lo que había leído entre uno y unos cuatro segundos antes, y podía quitárselo a una aplicación que no estaba en la lista; daba por buena una ventana que empezaba sin la app delante; tomaba por otra aplicación a una segunda ventana de la propia app, y cortaba; no entendía una lista de procesos pasada como lista ni con «.exe»; y un fallo al leer el plan de energía, que es un dato de contexto, podía cortar la medida. `comprobar-despertar.ps1` dejaba en la salida, sin marca, una pasada cuya carga había muerto. `prueba-foco-logica.ps1` no ejecutaba nada de fuera del bloque de decisión: se reescribió para ejecutar el bucle entero y el final de una serie cortada.
   - **Medidas repetidas.** Con los guiones ya corregidos se repitieron, enchufado y en la tercera tanda, la serie con la app (doce ventanas), la prueba sin la app y la comprobación de los contadores. Dieron lo mismo que las de la segunda.
   - **Revisado después.** Las correcciones de esta sexta revisión, las tres medidas de la tercera tanda y lo que esta nota dice de ellas los comprobó la séptima.
7. **Séptima revisión (2026-12-13).** Otros dos revisores, con el mismo reparto, comprobaron solo lo que había cambiado la sexta. No lanzaron la app. 15 hallazgos: 2 medios y 13 menores, ninguno grave; uno de los menores lo encontraron los dos por separado. Las medidas nuevas salían de sus registros; la hora a la que acabó la última, no. Lo que cambió:
   - **El texto.** Daba por hecho que enchufada la app corre en núcleos de rendimiento, cuando eso solo se midió en el hilo de prueba y en la sonda. Decía, en el punto anterior, que con batería las ventanas con la sonda en núcleos de rendimiento salen igual de caras que las demás, y no: salen algo más baratas, pero más caras que enchufado. Daba varias proporciones con la segunda tanda y sin la tercera. Daba un solo umbral de subida del rendimiento, y el plan tiene otro para los núcleos de rendimiento. Y callaba que de 22 ventanas del 2026-12-12 y de la medida del editor no consta la corriente.
   - **Los guiones.** `reposo.ps1` no volvía a mirar quién estaba delante tras los 3 s en que arranca la carga: podía dar por buena una ventana que empezaba sin la app delante, o apartar una que empezaba con ella. Su cabecera no contaba que la serie se puede cortar con una sola ventana acabada ante otra aplicación, ni que entre mirar y recuperar el primer plano puede pasar un cuarto de segundo. La prueba simulada dejaba pasar dos cambios malos del guion; se le añadieron seis casos, y los nueve cambios malos con que se probó después los caza todos. Uno de esos casos destapó otro fallo: la cuenta de ventanas perdidas volvía a empezar cuando otra aplicación se adelantaba al guion.
   - **Probado con la app.** Lo que hace `reposo.ps1` al perder el primer plano. Desde que la quinta revisión cambió esa parte, solo se había simulado.
   - **Sin revisar.** Las correcciones de esta séptima revisión y la prueba con la app no los ha revisado nadie más.

## Decisiones (2026-12-17)

Las decisiones que esta nota tenía abiertas las tomó el agente, por delegación del usuario, con lo medido hasta el 2026-12-13, y las revisaron dos agentes más antes de darlas por escritas. Ese mismo día otro revisor repasó este apartado y encontró siete errores menores, ya corregidos en los puntos 1, 2 y 7, en la fila de la CPU en reposo de "S1: resultado criterio por criterio" y en `docs/plan.md`, `docs/pendiente-hito-0.md` y `AGENTS.md`. Si el usuario no está de acuerdo con alguna decisión, se cambia.

1. **Seguir con GPUI y GPUI Kit.** S1 se cierra con esta elección. De los criterios del plan pasan compilar en local y en el runner (también con GPUI Kit 0.12.0 y Rust 1.100.1: la ejecución 47350409289 del 2026-12-04, sobre el commit `7f182ca`, salió en verde), las teclas muertas y AltGr, el IME japonés y las dos horas sin caídas; las tres últimas, con entrada inyectada por un agente y no a mano. Del DPI mixto pasa el cambio de escala y faltan los dos monitores. La latencia frente a Windows Terminal no se midió. La CPU en reposo, con la base del punto 2, no cumple el 1 % a 240 Hz.

   Un criterio sin cumplir es, en la tabla de riesgos del plan, la señal «S1 falla» del riesgo «GPUI o `gpui-pre` nos fallan», que lleva al plan B. No se activa: la CPU en reposo es un coste de la capa de plataforma de GPUI, es el 0,08 % de la máquina y se acepta en el punto 2. Solo se midió con una ventana: con varias podría crecer, porque GPUI despierta a cada una en cada refresco (ver "CPU en reposo: medida por ciclos de procesador"). Según "Recomendación", lo que justificaría pasar a Tauri 2 es un fallo de teclado o de IME, o uno de DPI o de estabilidad que no tenga arreglo en GPUI, y nada de eso ha fallado. Los dos monitores y la comparación con Windows Terminal están sin probar, no fallidos. Pasan al hito 1, cuyo "Sale cuando" en `docs/plan.md` los pide ya:
   - Los dos monitores con distinta escala, cuando haya un segundo monitor.
   - La comparación de tecla a pantalla con Windows Terminal. Instalarlo pide una descarga que el agente no hace sin un permiso que nombre el archivo, y medir con cámara pide manos, así que se hace aparte de `cargo xtask bench --full`, antes de cerrar el hito 1.
   - Un minuto con el teclado físico, para confirmar lo probado con teclas inyectadas.

   Si los dos monitores fallan, o si la latencia de tecla a pantalla queda más de un fotograma por detrás de la de Windows Terminal, se aplica la regla de "Recomendación": primero se mira si tiene arreglo en GPUI o en el terminal y, si no lo tiene, se reabre esta decisión. Siguen además las tres cosas a vigilar de "Recomendación": la memoria del editor con archivos grandes, `reference/` fijado al mismo commit que las dependencias y la CPU en reposo.
2. **La CPU en reposo se mide sobre un núcleo.** La cifra es el porcentaje de un núcleo según el contador de ciclos de procesador (`tools\reposo.ps1`). Se toma la mediana de al menos ocho ventanas de 10 s, con la app delante, sin repintar, con la máquina quieta y el portátil enchufado, y se dice a qué frecuencia va la pantalla. Sobre la máquina entera la app pasa siempre (el 0,08 % a 240 Hz en una máquina de 24 núcleos lógicos): esa base no avisaría de nada, y la verificación del 2026-12-01 ya dijo que dar el criterio por pasado así era decir de más.

   Con la base elegida, S1 no cumple el 1 % a 240 Hz y sí a 60 Hz. A 240 Hz, las series del 2026-12-12 y las enchufadas del 2026-12-13 dan medianas del 1,72 al 1,98 %; el 1,98 % es un tramo de cinco ventanas, y la serie 4 entera, con 16, da el 1,96 %. A 60 Hz, el 0,8 % en 24 ventanas; el 0,7 % del 2026-12-13 son solo cuatro. Se acepta: según el código, lo cuestan dos hilos de GPUI, el que despierta a la ventana en cada refresco y el principal, que atiende cada despertar (en torno al 40 y al 58 % del coste), no código del proyecto; y en la máquina es el 0,08 %.

   El "en reposo" del presupuesto del plan pasa a ser también una línea base contra regresiones: como mucho el 2,5 % de un núcleo a 240 Hz y el 1 % a 60 Hz. Queda en torno a un 25-30 % por encima de la serie más cara que cumple la base: un 28 % sobre el 1,96 % de la serie 4, a 240 Hz, y un 25 % sobre el 0,8 % a 60 Hz. Así el ruido entre series no da falsas alarmas; el 2 % no dejaba ese margen. Vale para esta máquina y en las condiciones de S1: plan de energía «Equilibrado», la app delante, la máquina quieta y enchufada, y abierta la aplicación de escritorio del agente, como en todas las medidas. El plan prevé reinstalar el sistema de la máquina de desarrollo; después, se vuelve a medir la base antes de usar el tope. Las tres series con batería sin limitar núcleos también quedan por debajo (1,88, 2,16 y 2,06 %), pero con ventanas sueltas de hasta el 3,04 %; por eso se mide enchufado. El "sin repintados" sigue igual. En el hito 1 se mira si GPUI puede dejar de despertar a la ventana cuando no hay nada que pintar sin parchearlo; si puede, se baja el objetivo.
3. **La latencia se expresa en refrescos de pantalla.** "De bytes del PTY leídos a fotograma, p99 ≤ 8 ms" pasa a "p99 ≤ 2 refrescos de la pantalla en que se mide": 8,3 ms a 240 Hz, casi lo que pedía el plan, y 33,3 ms a 60 Hz. Se compara la mediana del p99 de al menos cinco medidas, y una medida suelta por encima no cuenta como regresión hasta repetirla: a 240 Hz el tope deja poco margen en las peores rondas, y el 2026-12-04 tres de las 16 medidas dieron entre 8,09 y 8,32 ms sin que se sepa por qué. Mientras no se mida la presentación, se cuenta hasta el fotograma pintado. Medido así el 2026-12-12: 1,2 refrescos a 240 Hz en las dos medidas (4,81 y 5,11 ms), y 1,0 y 1,1 a 60 Hz (16,90 y 18,36 ms). Con la cota superior, que llega hasta el inicio del fotograma siguiente, las cuatro quedan justo por encima: entre 2,0 y 2,1 refrescos (8,55 y 8,65 ms a 240 Hz, 33,47 y 34,20 ms a 60 Hz). Contar hasta el pintado es el mejor caso, y ese instante puede no llevar todavía el carácter (ver "Verificación (2026-12-01)"). Por eso el objetivo es provisional: se revisa cuando se mida la presentación. "De tecla a píxel" se queda como estaba: no peor que Windows Terminal más un fotograma.
4. **Las ventanas sin foco se quedan con el valor de GPUI**, unos 30 fotogramas por segundo, igual que con el ahorro de batería de Windows. Bastan para seguir la salida de un agente en una ventana que no se está usando, y gastan menos. Son dos opciones de cada ventana (`inactive_frame_interval` y `low_power_frame_interval`, `reference/zed/crates/gpui/src/platform.rs`), así que cambiarlas después cuesta poco. Se revisa si en el hito 1 se nota.
5. **S1b no se repite.** Pasa: las tres tareas funcionaron en cinco iteraciones o menos (4, 4 y 1), cuando el criterio pedía dos. Repetirlo pide lanzar agentes de verdad. Lo que mediría, cuánto varía, se verá en el trabajo real del hito 1 con la señal del plan: cambiar de rumbo si más del 30 % de los cambios de interfaz necesitan más de tres iteraciones. Contadas como en S1b, dos de las tres tareas pasaron de tres iteraciones, que es el umbral de esa señal; casi todos sus fallos fueron de la autoprueba y no de la interfaz, y una iteración de S1b incluía compilar, ejecutar y comparar un volcado, así que no son la misma medida. Por eso la señal todavía no se puede aplicar: falta fijar qué cuenta como iteración de un cambio de interfaz y dónde se apunta. Se fija en el plan detallado del hito 1, antes de escribir la primera vista.
6. **En el workspace se fijan los cuatro crates de GPUI que usa el código, no el paraguas `gpui-kit`.** Son `gpui-component`, `gpui-kit-assets`, `gpui-pre` y `gpui-pre-platform`, cada uno con `=x.y.z` en `[workspace.dependencies]` y en versiones que encajen entre sí (`docs/reference-pins.md`). Es la combinación que compiló y se probó en S1, y S1 y las tres tareas de S1b escriben GPUI como `gpui::`, igual que Zed y que los componentes de GPUI Kit. Los ejemplos de GPUI Kit usan el paraguas (`gpui_kit::`), que reexporta GPUI y trae su propia macro `actions!` porque la de GPUI no funciona cuando GPUI solo llega a través de él (`reference/gpui-kit/crates/kit/src/lib.rs`). Ninguna de las dos formas fija con `=` todo GPUI Kit: según su `Cargo.toml` en `reference/`, el paraguas pide `gpui-component` y `gpui-kit-assets` como `0.12.0`, sin `=`, y con los cuatro pasa lo mismo con `gpui-base` y `gpui-component-macros`, que `gpui-component` pide sin `=`. Esos crates los fija solo `Cargo.lock`. Se cambió la tabla de versiones de `AGENTS.md` y las listas de `docs/plan.md`.
7. **Qué puede tocar una subida de GPUI.** Al cerrar cada hito, GPUI se sube en un único cambio. Ese cambio puede tocar `crates/ui/*`; lo que fija versiones (`[workspace.dependencies]` y `rust-version` del `Cargo.toml` raíz, `Cargo.lock`, `rust-toolchain.toml` y, en la tabla de versiones de `AGENTS.md`, la fila de Rust y la de las dependencias, donde están los crates de GPUI); `docs/reference-pins.md`, para mover `reference/` al mismo commit; y los textos que nombran la versión. Si la versión nueva de Rust obliga a cambiar `crates/core/*`, `xtask`, algún prototipo o algún workflow de CI, esos cambios van antes, en un cambio aparte. Cualquier otro cambio que la subida necesite en `crates/core/*` es una fuga de capas y se arregla primero. Tal como estaba ("solo puede tocar `crates/ui/*`"), la regla no se podía cumplir: las versiones se declaran en el `Cargo.toml` raíz, y `reference/` tiene que seguir a las dependencias. La subida del 2026-12-04 a `gpui-pre` 0.3.15 (commit `7f182ca`) tocó, además de eso, el workflow de S3, los `rust-toolchain.toml` de los cuatro prototipos que se quedaban en Rust 1.98.0 (S1b, S3, S3b y S3c), dos README y una plantilla de esos prototipos; con esta regla, eso habría ido en un cambio previo. El comentario de `xtask/src/layers.rs` y el párrafo de `docs/identidad-visual.md` solo nombraban la versión, y la regla los admite en la misma subida. Se cambió en `AGENTS.md`, y `docs/plan.md` remite a él.

El presupuesto de rendimiento de `docs/plan.md` recoge los puntos 2 y 3, y el "Sale cuando" del hito 1, lo que el punto 1 pasa al hito 1.

## Latencia frente a Windows Terminal (2026-12-18)

Por delegación del usuario, un agente descargó Windows Terminal y midió de tecla a pantalla el prototipo y Windows Terminal con el mismo método externo. Lo que aquí se elige (la versión portable, el tamaño de fuente, el método y el veredicto) lo decidió el agente; el usuario puede cambiarlo. El archivo descargado es el de "Instalación".

**Resultado.** Con el prototipo tal como está, el criterio no pasa: de tecla a pantalla, la mediana es de 22,25 ms frente a 7,27 ms en Windows Terminal, 14,98 ms más; el umbral es un fotograma, 4,17 ms a 240 Hz. La diferencia viene del pseudoterminal, según se deduce de la prueba con el par: el prototipo usa el ConPTY de Windows, porque `portable-pty` solo carga otro si encuentra una `conpty.dll`, y no había ninguna ni junto al ejecutable ni en las demás carpetas donde la busca Windows (comprobado en la revisión, después de medir); Windows Terminal trae su `OpenConsole.exe` en su carpeta. Con el par `conpty.dll` + `OpenConsole.exe` 1.25.261109001, el que la nota 0003 fija para `tg-pty`, el mismo binario del prototipo queda a 1,51 ms de Windows Terminal en la mediana y pasa. En el p99 queda a 5,32 ms, más de un fotograma, por tres pulsaciones lentas (ver "Prueba con el par empaquetado 1.25").

### Instalación

Medido y comprobado el 2026-12-18:

- **Versión:** Windows Terminal 1.25.3131.0, la última estable de `microsoft/terminal` ese día (publicada el 2026-11-11; los binarios llevan la versión 1.25.261109001). La Preview 1.26.3133.0 se descartó.
- **Archivo:** `Microsoft.WindowsTerminal_1.25.3131.0_x64.zip`, la versión portable x64, descargada con `gh release download` desde esa release. Ocupa 12.126.938 bytes. SHA-256: `273d6f1502eca1b5bd95c43f5d4d7ec72cc503df340102f8659717e5bead3437`. GitHub publica el SHA-256 de cada archivo de la release, y coincide. Las notas de la versión no traen hashes.
- **Dónde:** extraído fuera del repositorio, con el archivo `.portable` que activa el modo portable. En ese modo la configuración vive en `settings\`, dentro de esa misma carpeta.
- **Firma:** `WindowsTerminal.exe`, `OpenConsole.exe` y `wt.exe` tienen firma Authenticode válida de Microsoft Corporation, emitida por Microsoft Code Signing PCA 2024.
- **Sistema:** no se registró como terminal predeterminado ni se cambió ningún ajuste del sistema.
- **Configuración:** el perfil por defecto es uno propio, "PowerShell 7", que arranca `pwsh.exe`, igual que el prototipo, en la carpeta del prototipo y con Consolas a 10,5 puntos. El prototipo usa Consolas a 14 px lógicos de GPUI (`spikes/s1-gpui-kit/src/terminal_panel.rs:44-45`), y Windows Terminal mide la fuente en puntos: 14 px son 10,5 puntos. En la pantalla son 17,5 px reales en los dos. Lo demás se dejó por defecto: esquema Campbell, cursor de barra que parpadea y motor de dibujo por defecto. Al arrancar, Windows Terminal reescribió el archivo y añadió sus perfiles generados; el predeterminado sigue siendo el nuestro.

### Método

La herramienta nueva es `spikes/s1-gpui-kit/tools/latencia-externa.ps1`, y su cabecera lo explica entero. En resumen:

- Pone delante la ventana que se mide e inyecta la tecla x con `SendInput`, por código de exploración, pulsada y soltada en la misma llamada. La marca de `QueryPerformanceCounter` se toma justo antes.
- Sondea sin pausa una zona pequeña con `BitBlt` desde el DC de la pantalla, hasta que la zona está como en la imagen de referencia con la x escrita. Después borra con Retroceso y espera a que la zona vuelva a estar como antes.
- Entre pulsaciones espera al azar entre 250 y 450 ms, para no sincronizarse con el refresco. Que así la tecla caiga al azar respecto al refresco es una suposición: la espera es un `Start-Sleep`, cuya resolución no se midió, y no se apuntó en qué punto del refresco cayó cada tecla.
- La zona se calibra sola en cada ventana y en cada ronda. Mira la ventana 1,5 s y descarta los píxeles que cambian solos, como el cursor que parpadea. Luego escribe una x y la borra. La zona es una franja de 6 px desde el borde izquierdo de lo que cambió, dentro de la celda de la x, con la altura de lo que cambió en esas columnas. En Windows Terminal mide 6x9 px y solo tiene la x: su cursor de barra parpadea y se descarta. En el prototipo mide 6x23 px, la celda entera: su cursor de bloque no parpadea y cambia con la x. Se vigilan los píxeles de la zona que cambiaron con la x y volvieron al borrarla: 33 en Windows Terminal y 138 en el prototipo.
- La x cuenta como visible cuando al menos el 97 % de esos píxeles están como en la referencia, con 24 niveles de tolerancia por canal: 134 de 138 en el prototipo y, por el redondeo hacia arriba, los 33 en Windows Terminal. Así no cuenta un fotograma intermedio, por ejemplo con el cursor oculto y la x todavía sin pintar: en las trazas del prototipo, ese fotograma tenía 109 de los 138 píxeles como con la x.
- Para cada pulsación apunta también el sondeo anterior, que es una cota inferior, y el primer sondeo en que la zona ya no estaba como antes. En Windows Terminal ese primer cambio solo puede ser la x, porque los píxeles de su cursor no se vigilan.

Mide desde la inyección hasta que vuelve el primer `BitBlt` que ve la x, que es justo después de que DWM componga un fotograma con ella (deducido; ver el párrafo siguiente). No incluye el teclado físico ni el barrido del panel: desde la composición hasta que el panel enseña el fotograma pasa hasta un refresco más, y luego la respuesta del panel. Sirve para comparar porque la tecla entra por la cola de entrada de Windows, la misma que usa un teclado, y el resultado se lee de la misma imagen compuesta, sin preguntar nada a la app. Lo que queda fuera es igual para dos ventanas en la misma pantalla (deducido).

En esta máquina, un `BitBlt` de la pantalla tarda un refresco. Medido el 2026-12-18 antes de escribir la herramienta: 4,166 ms de mediana por copia en una zona de 8x24 px; de esa prueba no quedó registro, y en la revisión, con el mismo guion, dio 4,161 ms. En reposo, durante las medidas: entre 4,15 y 4,17 ms por sondeo. Con la ventana pintando no es tan regular: en las trazas, entre un sondeo y el siguiente pasaron de 2,9 a 5,2 ms, y el primero tras la tecla llegó a durar 11,1 ms; en Windows Terminal, cuando ese primer sondeo ya veía la x, duró entre 4,8 y 10,0 ms (sin contar el calentamiento). Deducido: el `BitBlt` espera a la composición siguiente de DWM, a veces a la que trae el fotograma nuevo de la ventana, así que cada sondeo ve un fotograma compuesto nuevo y la resolución es de un refresco, más o menos, igual para las dos ventanas. Que el sondeo no retrase la composición de una ventana más que la de la otra es una suposición.

Antes de lanzar nada, la herramienta y los guiones de la sesión comprobaban que el equipo llevaba 300 s quieto. Antes de cada pulsación comprueban que la ventana medida sigue delante y en su sitio, que el ratón no se ha movido y que no ha habido más entrada que la suya. Ninguna comprobación falló.

### Condiciones

Medido:

- **Medida principal:** 2026-12-18, unos cinco minutos. La validación y las trazas se hicieron justo antes, y la prueba con el par 1.25, justo después.
- **Corriente y energía:** portátil enchufado y plan de energía «Equilibrado». El plan no queda en los registros; es el activo en la revisión.
- **Pantalla:** solo la del portátil, sin monitor externo: 2560x1600 a 240 Hz y escala del 125 %.
- **Ventanas:** las dos en el mismo rectángulo, 1893x1235 px en (334, 153). La que no se medía quedaba detrás, tapada por completo.
- **Shell:** PowerShell 7.6.11 con PSReadLine 2.4.5 en las dos, sin ningún archivo de perfil y en la misma carpeta.
- **Fuente:** Consolas en las dos. En las capturas la celda mide unos 10 px de ancho en las dos, y la línea, 20 px en Windows Terminal. La del prototipo es de 18 px lógicos (`spikes/s1-gpui-kit/src/terminal_panel.rs:46`), que a 125 % son 22,5 px; su cursor ocupa 23 filas en la zona.
- **Prototipo:** el binario de release del 2026-12-04, sin cambios en el código del prototipo desde entonces. Se lanzó como lo lanza `tools\measure.ps1` para las teclas: `S1_SCRIPT=wait:500;layout:terminal-first` y con `S1_PERF_LOG`. Tenía los tres paneles, el foco en el terminal y el editor con `big_200k.rs`.
- **Windows Terminal:** con una pestaña.
- **Otros procesos:** abierta la aplicación de escritorio del agente, como en todas las medidas de S1. Al empezar cada ejecución no corría ningún `cargo`, `rustc` ni otro `claude`; durante las medidas no se miró.
- **Reposo:** la espera de reposo se cumplió. Desde entonces hasta el final de la última medida, toda la entrada fue la de la herramienta. Cada ejecución comprobaba al empezar que la última entrada era la de la anterior.

### Cifras

Medido. De tecla inyectada a fotograma compuesto con la x, en ms. Tres rondas alternas de 60 pulsaciones por ventana, en el orden Windows Terminal, prototipo, y así tres veces. Antes de cada ronda hubo tres pulsaciones de calentamiento, que no cuentan. Los percentiles se toman como en `tools\measure.ps1`: el valor de la posición redondeada.

| Ventana | Ronda | n | Mediana | p90 | p99 |
|---|---|---|---|---|---|
| Windows Terminal | 1 | 60 | 7,24 | 8,63 | 9,99 |
| Prototipo | 1 | 60 | 22,19 | 23,76 | 28,35 |
| Windows Terminal | 2 | 60 | 7,22 | 8,60 | 9,24 |
| Prototipo | 2 | 60 | 22,42 | 26,98 | 28,28 |
| Windows Terminal | 3 | 60 | 7,59 | 8,94 | 9,55 |
| Prototipo | 3 | 60 | 22,25 | 24,22 | 27,26 |
| Windows Terminal | todas | 180 | 7,27 | 8,82 | 9,82 |
| Prototipo | todas | 180 | 22,25 | 24,32 | 28,35 |

Diferencia de medianas, prototipo menos Windows Terminal: 14,96, 15,20 y 14,67 ms por ronda, y 14,98 ms con las tres juntas, es decir, 3,6 fotogramas de 4,17 ms. Calculadas con los valores de cada pulsación, que llevan tres decimales; la de la tercera ronda es 14,665. Aun tomando la cota inferior del prototipo frente a la superior de Windows Terminal, la diferencia supera el fotograma. La mediana del sondeo anterior del prototipo, el último que todavía no veía la x, es de 17,21 ms; la de Windows Terminal, contando ya el sondeo que la vio, de 7,27 ms. El Retroceso da lo mismo: medianas de 7,37, 7,46 y 7,23 ms en Windows Terminal, y de 22,56, 22,09 y 22,37 ms en el prototipo.

**Criterio** (0002:381, "a un fotograma como mucho de Windows Terminal", con el fotograma de la pantalla en que se mide): **no pasa con el prototipo tal cual.** El criterio no dice qué estadístico se compara; el agente comparó medianas. Con el p90 o el p99 tampoco pasa: 15,49 y 18,54 ms de diferencia.

### Qué pasa en el prototipo

Medido, en la medida principal y con la opción `-Trace` de la herramienta, que apunta cada sondeo y guarda la imagen de los de la primera pulsación:

- En el prototipo, la zona cambia antes de que aparezca la x en las 180 pulsaciones de la medida principal, a los 8,74 ms de mediana. Cómo es ese fotograma intermedio se vio en las 13 pulsaciones de las trazas: el cursor desaparece y la celda queda vacía, con 109 de los 138 píxeles ya como con la x. En la imagen de la primera pulsación de la tercera traza, el cursor tampoco está en la celda siguiente. La x aparece de mediana 12,5 ms después del primer cambio, ya con el cursor en la celda siguiente: entre 10 y 18 ms después, 3 o 4 composiciones, en 167 de las 180; entre 4,2 y 8,3 ms en 3, y unos 20 ms en 10.
- En Windows Terminal la x aparece de una vez, en 1 o 2 sondeos, sin fotogramas intermedios en ninguna de las 180. Su zona no tiene píxeles del cursor, así que un fotograma que solo cambiara el cursor no se vería.
- El registro interno del mismo proceso del prototipo (`S1_PERF_LOG`), con 432 teclas entre x y Retroceso (las de la validación, las trazas y la medida principal, con las de calibrar y calentar), da 0,37 ms de mediana hasta la primera respuesta del pseudoterminal y 1,59 ms hasta pintarla. Con el par 1.25 (384 teclas), 0,34 y 1,99 ms. Las medianas se toman como en las tablas; la del pintado con el ConPTY de Windows, como punto medio de los dos valores centrales, sería 1,52 ms.

Deducido de lo anterior:

- La primera respuesta del ConPTY de Windows oculta el cursor sin traer el carácter, que llega en una entrega posterior, unos 12,5 ms después. El registro interno no guarda los bytes. Lo apoyan las medianas: con el ConPTY de Windows, el primer pintado del registro llega a 1,59 ms y el primer cambio en pantalla a 8,74 ms; con el par 1.25, donde no hay fotograma intermedio, el pintado llega a 1,99 ms y la x a 8,80 ms. Entre pintado y pantalla hay en los dos casos unos 7 ms, así que el pintado que sella el registro es el del primer cambio. Las cifras internas cuentan desde que GPUI entrega la tecla, y las externas desde que se inyecta. Según el código (`spikes/s1-gpui-kit/src/perf.rs`), el registro da por eco la primera lectura del pseudoterminal sin mirar su contenido y sella el primer pintado posterior. Por eso las cifras internas de "tecla → fotograma pintado" de esta nota (3,3 ms de mediana y las repeticiones) miden hasta esa primera respuesta, no hasta el carácter. Que en aquellas tandas, del 2026-11-30 al 2026-12-12, el ConPTY de Windows se portara igual es una suposición: no se comprobó. De tecla a pantalla vale esta medida externa.
- Por qué el ConPTY de Windows entrega el carácter tan tarde no se midió: aquí solo se ve el efecto en la pantalla.

### Prueba con el par empaquetado 1.25

`portable-pty` 0.9.0 pide `conpty.dll` por su nombre y, si Windows la encuentra, la usa en lugar del ConPTY de Windows (`portable-pty-0.9.0/src/win/psuedocon.rs:52-58`, en la caché de cargo). La carga con `LoadLibraryW` (`shared_library-0.1.9/src/dynamic_library.rs:340`), que busca primero en la carpeta del ejecutable y después en las del sistema, la de trabajo y las del `PATH`. Se copió el mismo binario del prototipo a una carpeta temporal, junto al par 1.25.261109001 de `spikes/s4-conpty/vendor/conpty-1.25/`, que es el que fija la nota 0003; el de `vendor/conpty/`, sin sufijo, es el 1.24.261001001. En la revisión se comprobó con SHA-256 que el binario copiado es el de `target/release/` y que los dos archivos del par son los de `vendor/conpty-1.25/`, con la versión 1.25.261109001. Su `OpenConsole.exe` es idéntico, con el mismo SHA-256, al que trae Windows Terminal 1.25.3131.0 en su carpeta. Los dos archivos tienen firma válida de Microsoft. Se lanzó igual que el otro, en el mismo rectángulo, y se midió con el mismo protocolo frente a la misma ventana de Windows Terminal. Sus hijos eran `OpenConsole.exe`, de esa carpeta, `pwsh.exe` y un `conhost.exe`; la lista solo quedó en la salida de la sesión, no en `state/medidas/`. Ese `conhost.exe` es, por lo deducido, la consola del propio prototipo, que es un ejecutable de consola (subsistema 3 en su cabecera PE). No se tocó nada de `target/` ni del repositorio.

Medido:

| Ventana | Ronda | n | Mediana | p90 | p99 |
|---|---|---|---|---|---|
| Windows Terminal | 1 | 60 | 7,41 | 8,71 | 8,96 |
| Prototipo con el par 1.25 | 1 | 60 | 8,81 | 10,60 | 11,87 |
| Windows Terminal | 2 | 60 | 7,42 | 8,81 | 9,36 |
| Prototipo con el par 1.25 | 2 | 60 | 8,67 | 10,31 | 15,19 |
| Windows Terminal | 3 | 60 | 7,25 | 8,92 | 10,00 |
| Prototipo con el par 1.25 | 3 | 60 | 9,09 | 10,63 | 11,11 |
| Windows Terminal | todas | 180 | 7,29 | 8,81 | 9,87 |
| Prototipo con el par 1.25 | todas | 180 | 8,80 | 10,63 | 15,19 |

Diferencia de medianas: 1,40, 1,25 y 1,84 ms por ronda, y 1,51 ms con las tres juntas, es decir, 0,36 fotogramas. **Pasa comparando medianas**, como en la medida principal, y también con el p90 (1,82 ms). **Con el p99 no pasaría:** 15,19 frente a 9,87 ms, 5,32 ms de diferencia, más de un fotograma. Lo marcan tres pulsaciones que pasaron de 12 ms: 15,19, 16,93 y 17,59 ms, dos en la segunda ronda y una en la primera. Su causa no se investigó. No hubo fotogramas intermedios en ninguna de las 180 pulsaciones: la x llegó en 1 o 2 sondeos en 173 y en 3 o 4 en las otras 7.

Deducido: lo que separa al prototipo de Windows Terminal es el ConPTY, no GPUI. Con el mismo ConPTY queda una diferencia de un tercio de fotograma, cuyo origen no se investigó; puede estar en el ritmo al que GPUI pinta, alineado con el refresco.

### Decisión (2026-12-18)

Tomada por un agente, por delegación del usuario:

1. El criterio "tecla a pantalla a un fotograma como mucho de Windows Terminal" no pasa con el prototipo tal como está, con el ConPTY de Windows.
2. No se reabre la decisión de seguir con GPUI y GPUI Kit. La regla del punto 1 de "Decisiones (2026-12-17)" pide mirar primero si hay arreglo en GPUI o en el terminal, y lo hay en el terminal. Además es el que ya está decidido: la nota 0003 fija para `tg-pty` el par 1.25.261109001, y con ese par la diferencia de medianas es de 1,51 ms (en el p99, 5,32 ms; ver "Prueba con el par empaquetado 1.25").
3. La comparación se repite con esta herramienta en el hito 1, con el terminal de verdad (`tg-pty` y el par 1.25), antes de cerrarlo, como ya pide su "Sale cuando". Para comparar con una sesión de S1, se usa el mismo protocolo: tres rondas alternas de 60 pulsaciones, las dos ventanas en el mismo rectángulo, a 240 Hz y enchufado.

### Lo que no cubre

- No es una cámara: no incluye el teclado físico ni el barrido del panel, que son iguales para las dos ventanas. Que la composición de DWM leída con `BitBlt` sea la que acaba en el panel, también cuando DWM usa planos superpuestos, es una suposición.
- Una sola tecla y un solo caso: la x en la línea vacía de PSReadLine. No se midió con salida abundante ni con otro shell.
- Windows Terminal y el prototipo se midieron por separado, cada uno con la ventana delante y el otro tapado detrás, y en cada ronda siempre primero Windows Terminal.
- El veredicto compara medianas, porque el criterio no dice qué estadístico. Con el par 1.25 el p99 queda a más de un fotograma.
- No se apuntaron los procesos hijos de Windows Terminal, ni los del prototipo en la medida principal. Que Windows Terminal usara su `OpenConsole.exe` y el prototipo el ConPTY de Windows sale de cómo están hechos y de las carpetas comprobadas en la revisión, no de haberlo visto.
- La herramienta no apunta la ruta del ejecutable medido ni si tuvo que pulsar Alt para traer la ventana delante. Se editó después de las medidas, y no queda copia de la versión que se ejecutó; lo que escribieron los registros cuadra con el código de ahora.
- El prototipo medía con `S1_PERF_LOG` activo, que escribe una línea por tecla en un archivo. Que eso no cambie la cifra es una suposición; Windows Terminal no tenía nada parecido.
- Una sola sesión, en una sola máquina y un solo día.

### Registros

En `spikes/s1-gpui-kit/state/medidas/`, fuera de git:

- `latwt-20261218-principal.txt`: la medida principal, con una línea por pulsación.
- `latwt-20261218-par125.txt`: la prueba con el par 1.25.
- `latwt-20261218-validacion.txt` y `latwt-20261218-traza*.txt`: la validación y las trazas, hechas mientras se ajustaba la herramienta. La validación aún no apuntaba el primer cambio.
- Imágenes de la zona antes y con la x, por ventana y ronda. Para cada caso, una captura de la ventana entera con la zona marcada, en `latwt-20261218-validacion-*-ventana.png` y `latwt-20261218-par125-*-ventana.png`. Los sondeos uno a uno de la primera pulsación de la tercera traza, en `latwt-20261218-traza3-*-x-sondeo*.png`.
- `latwt-20261218-s1-perf.log` y `latwt-20261218-s1par-perf.log`: el registro interno del prototipo.

La salida de los guiones que lanzaron las medidas (las esperas, los procesos hijos de la copia con el par y sus firmas) quedó en una carpeta temporal de la sesión, no aquí.

### Lo que esta medida cambia de lo anterior de esta nota

Revisado el mismo 2026-12-18 contra los registros y el código. Las líneas antiguas no se tocan; lo que dicen y esta medida contradice o matiza:

- 0002:4, 0002:14, 0002:27, 0002:379, 0002:417, 0002:489, 0002:822, 0002:943 y 0002:945: la comparación con Windows Terminal ya no está sin probar. Con el ConPTY de Windows no pasa; con el par 1.25 pasa en la mediana.
- 0002:27 y 0002:209: los 3,3 ms y sus repeticiones no son "nuestra parte" de tecla a pantalla. Llegan hasta el pintado de la primera respuesta del pseudoterminal, que con el ConPTY de Windows no trae el carácter. De tecla a pantalla, medido por fuera, son 22,25 ms de mediana y 28,35 ms en el p99.
- 0002:185: "casi todo el tiempo es espera al siguiente refresco" vale para lo que medía el registro interno. De tecla a pantalla, con el ConPTY de Windows, lo que más pesa es la espera al carácter, unos 12,5 ms.
- 0002:410: los "entre 1,4 y 2,3 fotogramas en el percentil 99" de tecla a fotograma no son de tecla a pantalla, por lo mismo.
- 0002:381 y 0002:947: no hizo falta cámara ni Typometer, ni manos; la casilla de 0002:381 sigue sin marcar.
- 0002:173, 0002:451 y 0002:956 ya avisaban de que el pintado interno podía no llevar el carácter. Esta medida lo confirma con el ConPTY de Windows.

## Decisiones (2026-12-18)

Lo de esta sección lo decidió un agente por delegación del usuario; si el usuario no está de acuerdo, se cambia.

1. **Memoria del editor con archivos grandes (`EDITOR-memoria-hito3`, 0002:421): manda el presupuesto de memoria.** Antes del hito 3 se mide de dónde salen los unos 376 MB, con el resaltado encendido y apagado. Si el resaltado pesa, se limita en archivos grandes, con el umbral que salga de esa medida. Si no pesa, se busca la causa en otra parte y esta decisión no cambia nada. Motivo: el hito 3 termina cuando un archivo de 200.000 líneas se desplaza dentro del presupuesto (`docs/plan.md:315`), y GPUI Kit declara su editor para textos de hasta unas 50.000 líneas (0002:322).
2. **El criterio de latencia frente a Windows Terminal no reabre GPUI.** Con el ConPTY de Windows el prototipo no pasa ("Latencia frente a Windows Terminal (2026-12-18)"), pero la diferencia sigue al pseudoterminal y no a GPUI: con el par 1.25 de la nota 0003, el mismo binario pasa en la mediana. La comparación se repite con `tg-pty` y el mismo método antes de cerrar el hito 1, y se mira también el percentil 99.
3. **Qué estadístico decide "De tecla a píxel" (`docs/plan.md:382`).** El plan dice "no peor que Windows Terminal más un fotograma" sin decir qué estadístico, y la medida de este día comparó medianas. Desde hoy pasa si la mediana y el percentil 90 de tecla a pantalla de Termigod no superan los de Windows Terminal en más de un refresco de la pantalla en que se mide, con el método de "Latencia frente a Windows Terminal (2026-12-18)": tres rondas alternas de 60 pulsaciones, las dos ventanas en el mismo rectángulo, la misma fuente, la misma máquina y la herramienta en una versión guardada en git. El percentil 99 se apunta siempre; si queda a más de un refresco, antes de cerrar el hito 1 se buscan las pulsaciones lentas y su causa, pero por sí solo no hace fallar el criterio. Motivo: en 180 pulsaciones el percentil 99 lo deciden dos o tres (con el par 1.25 lo subieron tres), y con esta herramienta cada muestra se toma con la resolución de un sondeo, que dura un refresco. Con esta regla, la medida con el par 1.25 pasa (mediana 1,51 ms y percentil 90 1,82 ms por encima de Windows Terminal, para un umbral de 4,17 ms a 240 Hz) y la del ConPTY de Windows no. La regla se escribió después de ver los datos; el percentil 90 se añade para que no baste con la mediana.
4. **Revisión del hito 0 (`CIERRE-revision-conjunta`): aceptada; cambia el criterio de latencia con el punto 3.** Revisada el mismo 2026-12-18, por la misma delegación, contra `docs/plan.md`, `AGENTS.md`, las notas 0001 y 0003 a 0006 y los registros. Las medianas, los percentiles 90 y 99 y la diferencia de medianas de la tabla de "Latencia frente a Windows Terminal (2026-12-18)" se volvieron a calcular desde `latwt-20261218-principal.txt` y `latwt-20261218-par125.txt`, línea a línea, y coinciden con los resúmenes de la herramienta salvo por cómo se toma un percentil entre dos pulsaciones: unas centésimas en la mediana y el percentil 90, y en el percentil 99 con el par 1.25, 15,56 ms interpolando frente a los 15,19 de la herramienta, que toma la pulsación de abajo. Ningún veredicto cambia. En "Lo que esta medida cambia de lo anterior de esta nota" se corrigió la primera línea: citaba 0002:942, que está en blanco, en lugar de 0002:943, y le faltaban 0002:4, 0002:27, 0002:379, 0002:417, 0002:489 y 0002:822, que también dan la comparación por no hecha. Lo que esta revisión no cambia: GPUI y GPUI Kit, la CPU en reposo sobre un núcleo con los topes del 2,5 % y el 1 %, la latencia de bytes a fotograma en refrescos, las ventanas sin foco a unos 30 fotogramas por segundo, S1b sin repetir, los cuatro crates fijados y la regla de subida de GPUI. Dos avisos sobre las pruebas: los registros de la latencia y las imágenes están en `spikes/s1-gpui-kit/state/medidas/`, que git ignora, y la herramienta `spikes/s1-gpui-kit/tools/latencia-externa.ps1` aún no está en git; los dos `.txt` no llevan rutas ni nombres y pueden copiarse a `docs/decisions/0002-datos/`, como las medidas anteriores. Para el plan del hito 1: los dos monitores con distinta escala y el minuto con el teclado físico, que siguen siendo del usuario; la comparación con Windows Terminal repetida con `tg-pty` y la regla del punto 3; la definición de "iteración" que pide el punto 5 de "Decisiones (2026-12-17)" antes de la primera vista; volver a medir la base de la CPU en reposo tras reinstalar el sistema de la máquina de desarrollo (`docs/plan.md:387` y `:402`); que `tg-terminal-view` cace Tab y Ctrl+C antes que GPUI Kit (0002:311); y medir la memoria del editor antes del hito 3 (punto 1 de esta sección).
5. **Copia de los registros de la medida de latencia.** `spikes/s1-gpui-kit/state/medidas/` queda fuera de git; los dos registros que sostienen "Latencia frente a Windows Terminal (2026-12-18)", `latwt-20261218-principal.txt` y `latwt-20261218-par125.txt`, se copiaron sin cambios, salvo los finales de línea, a `docs/decisions/0002-datos/latencia-wt/`, como las medidas anteriores de S1.

## Decisiones (2026-12-19), paquete P6

Por delegación del usuario, un agente hizo el paquete P6 del hito 1 (`docs/plan-hito-1.md:150`): los tipos de `tg-types`, entre ellos `LayoutSpec`, el formato propio de las disposiciones que esta nota dejó apuntado en 0002:313. Lo de esta sección lo decidió ese agente; si el usuario no está de acuerdo, se cambia. Va en esta nota porque es la que probó `DockAreaState`. Lo que se cita de GPUI Kit se leyó en `reference/gpui-kit`, en el commit fijado (`7fa360ad951364126c9d76b4842e2765b054c19f`, etiqueta `v0.12.0`); las rutas que empiezan por `dock/` o por `resizable/` cuelgan de `reference/gpui-kit/crates/base/src/`. Estado: `cargo nextest run -p tg-types` y `cargo xtask check` pasan en local. La conversión entre `LayoutSpec` y el estado de dock no existe todavía, porque es de P23: todo lo que aquí se dice de cómo casan los dos formatos sale de leer el código de GPUI Kit, no de ejecutarlo. El mismo día, y por la misma delegación, otro agente revisó el paquete y un tercero corrigió lo que encontró: un fallo de gravedad media (punto 8) y cuatro de baja (puntos 9, 12 y 13). Esta sección describe el paquete ya corregido.

1. **`GridSize` no existe con un cero, y sus campos no son públicos.** Son columnas y filas, en `u16`. `GridSize::new(cols, rows)` devuelve un `GridSizeError` si alguna de las dos es cero, deserializar un cero falla con ese mismo error, y las medidas se leen con `cols()` y `rows()`. Motivo: es el tamaño que reciben `Pty::resize` y `SpawnSpec::size` (0003:399, 0003:421) y `TerminalBackend::resize` (0004:646), y ninguno de los dos lados tiene nada que hacer con una rejilla vacía; con el cero fuera del tipo, ni `tg-pty` ni cada núcleo de terminal tienen que comprobarlo ni inventar un error para él. Con campos públicos la regla no se sostiene, y por eso no lo son; el prototipo S3 los tenía públicos (`spikes/s3-vt/src/backend.rs:12`). El máximo es el de `u16`: quien tenga un límite más bajo lo comprueba él y da su propio error. No tiene valor por omisión: 80 por 24 lo decide quien abre el terminal, no el tipo. En JSON es `{"cols":80,"rows":24}`, y un campo que falta o que sobra se rechaza. Los traits no cambian de forma: lo siguen recibiendo por valor, y `tg-vt` y `tg-pty` lo reexportarán (P7 y P14).

2. **`LayoutSpec` es un solo árbol, sin docks.** Una disposición es `{"version":1,"root":<nodo>}`. Un nodo es una de dos cosas: una división, `{"split":{"axis":"horizontal","children":[{"weight":1,"node":<nodo>}, ...]}}`, con eje `horizontal` (los hijos, uno al lado del otro) o `vertical` (uno encima del otro); o un grupo de pestañas, `{"tabs":{"active":0,"panels":[{"id":1,"kind":"terminal"}, ...]}}`. En Rust: `LayoutSpec` guarda un `LayoutNode` ya validado, y `LayoutNode` es `Split { axis, children: Vec<SplitChild { weight, node }> }` o `TabGroup { active, panels: Vec<PanelSpec { id, kind }> }`. `LayoutSpec` no se puede cambiar: se saca el árbol con `into_root()`, se cambia y se vuelve a validar con `LayoutSpec::new`. El texto exacto del formato 1 está fijado en un test (`el_formato_1_es_exactamente_este_texto`, en `crates/core/tg-types/src/layout/tests.rs`).

   `DockAreaState` tiene, además del centro, tres docks opcionales, cada uno con su tamaño en píxeles y su estado de abierto o cerrado (`dock/state.rs:10-22` y `dock/state.rs:27-31`). El formato propio no los tiene: P23 pondrá el árbol entero en el centro y dejará los tres docks sin usar. Motivos: los docks son un concepto de GPUI Kit, y copiarlos sería meter su modelo en un formato que existe para no depender de él; las tres disposiciones se expresan con divisiones; y añadirlos más adelante es subir la versión del formato, no romperlo. Lo que se pierde frente al prototipo S1, que sí usaba docks (`spikes/s1-gpui-kit/src/layouts.rs:230-277`), es plegar un lateral con el mecanismo del dock. Si se quiere, se decide entonces.

3. **Las zonas vacías son paneles, no huecos.** Cada panel dice qué es con `PanelKind`: `terminal`, `editor` o `agents`. En el hito 1 solo el terminal tiene algo dentro; la zona del editor y la de los agentes son un panel de tipo `editor` y otro de tipo `agents`, que la vista pinta vacíos. No son grupos de pestañas sin paneles porque GPUI Kit quita de su árbol un grupo o una división vacíos al normalizarlo (`dock/layout/normalize.rs:24`), y solo guarda datos de la aplicación por panel (`PanelInfo::Panel`, `dock/state.rs:83`), no por grupo: una zona escrita como grupo vacío no volvería de la conversión. Como panel vuelve, y tiene identificador. Qué más llevará un panel de editor cuando el editor exista (qué archivo, por ejemplo) será un cambio de formato, con su versión.

4. **Una disposición válida tiene la forma que GPUI Kit conserva, y lo demás se rechaza.** `LayoutSpec::new` y la deserialización rechazan lo mismo, con un `LayoutError` que dice qué está mal y en qué nodo:

   - Una división con menos de dos hijos. GPUI Kit quita la que no tiene ninguno y cambia por su hijo la que tiene uno (`dock/layout/normalize.rs:24-26`).
   - Una división que es hija directa de otra con el mismo eje. GPUI Kit mete sus hijos en la de arriba (`dock/layout/normalize.rs:27-28`).
   - Un grupo de pestañas sin paneles. GPUI Kit lo quita (`dock/layout/normalize.rs:24`).
   - Una pestaña activa que no es ninguno de los paneles del grupo. GPUI Kit la recorta al rango (`dock/layout/normalize.rs:29`).
   - Un peso 0. GPUI Kit lee un tamaño de cero o menos como «sin tamaño» (`dock/state_convert.rs:140-141`).
   - Dos paneles con el mismo identificador, estén donde estén: un identificador que no dice de qué panel se habla no sirve.
   - Una versión que no es la 1, más de 16 niveles de nodos unos dentro de otros o más de 1.024 paneles (puntos 7 y 8).

   Motivo de las cinco primeras: GPUI Kit las cambiaría por su cuenta al cargar, sin decir nada, y la disposición que volviera no sería la que se guardó. Si el formato propio solo admite lo que GPUI Kit deja como está, cada reparto tiene una sola escritura y la ida y vuelta puede ser exacta. De ahí sale que una disposición tiene siempre al menos un panel: una ventana sin ninguno no es una disposición, y qué se hace al cerrar el último es de P23.

5. **Los tamaños son pesos enteros, y cada uno va con su hijo.** Cada hijo de una división lleva un `weight`, un `u16` mayor que cero, y se queda con su peso partido por la suma de los de sus hermanos: con `[1, 3]`, la cuarta parte y el resto. Son relativos, y no píxeles, para que una disposición guardada valga en una ventana de otro tamaño. Son enteros para que un tamaño negativo, infinito o que no sea un número no se pueda ni escribir, y van emparejados con su hijo para que tampoco se pueda escribir una lista de tamaños que no cuadre con la de hijos; `DockAreaState` las lleva separadas, `sizes` en `PanelInfo::Stack` y `children` en `PanelState` (`dock/state.rs:67-79`). Así, de los tamaños no válidos que pedía el plan, solo el cero queda como comprobación. Un `u16` cabe exacto en los `f32` de los píxeles de GPUI. Los pesos no tienen forma canónica: `[1, 3]` y `[250, 750]` reparten igual y no son iguales al comparar dos disposiciones.

6. **Los paneles tienen su propio identificador, `PanelId`.** Es un `u64`, único dentro de la disposición, y en JSON es un número. No es `TerminalId` por dos motivos: una disposición guardada dura más que los terminales que tuvo abiertos, y la zona del editor y la de los agentes no son terminales. Quién reparte los identificadores nuevos y cómo se une un panel con su terminal es de quien aplica la disposición (P18 y P23). Las tres de fábrica llevan los mismos tres (1, el terminal; 2, la zona del editor; 3, la de los agentes), para que al cambiar de superficie el panel sea el mismo y el terminal conserve su proceso, como en el prototipo (0002:303).

7. **La versión se comprueba lo primero, y un campo desconocido se rechaza.** `LayoutSpec::FORMAT_VERSION` vale 1 y sube con cualquier cambio del formato. Al leer, otra versión se rechaza diciendo cuál es, y un texto sin versión también: no se supone ninguna. Se escribe delante de la raíz y se comprueba en cuanto se lee, así que un texto de un formato posterior se rechaza por su versión y no por lo primero de su forma que no se entienda. Un campo que no existe se rechaza en todos los niveles, y no se ignora: en un archivo editado a mano es casi siempre una errata, y si viniera de una versión posterior, saltárselo sería leer la disposición a medias. La consecuencia es que añadir un campo, aunque sea opcional, obliga a subir la versión, y que un Termigod anterior rechaza entero un archivo de uno posterior. No hay migraciones porque no hay más que una versión. `DockAreaState` tiene su propio `version` (`dock/state.rs:15`), que es otra cosa: la que la aplicación le ponga al estado de GPUI Kit.

8. **Dos topes, y lo que pasa con una entrada hecha para hacer daño.** `LayoutSpec::MAX_DEPTH` son 16 niveles de nodos, contando la raíz. Se aplica dos veces. Al leer, un contador por hilo dentro del `Deserialize` de `LayoutNode` corta en el nivel 17, sea cual sea el formato que se lea y tenga o no su lector un límite propio. Al validar, el nivel se mira al entrar en cada nodo, para los árboles montados en memoria. `LayoutSpec::MAX_PANELS` son 1.024 paneles; el plan no lo pedía, y está porque quien aplica una disposición crea algo por cada panel, y un archivo con cien mil tiene que rechazarse al leerlo y no al abrirlos. Medido: un texto con cien mil divisiones unas dentro de otras se rechaza con el mensaje propio; quitando el contador a propósito, `serde_json` 1.0.157 lo corta por su cuenta («recursion limit exceeded», con su límite de 128 niveles de JSON, y cada nivel de este árbol son cuatro), así que con JSON la pila no corría peligro ni antes; un árbol en memoria de mil niveles se rechaza en el 17, y uno de cien mil también, sin agotar la pila (párrafo siguiente); cien mil corchetes donde va un nodo, un número o la versión se rechazan; un grupo con cien mil paneles se rechaza por el tope; y de los 7.820 textos que salen de cortar, quitar, repetir o cambiar un carácter del JSON de muestra, ninguno da un pánico ni una disposición que no vuelva a pasar la validación. Un número que no cabe en su tipo lo rechaza `serde`; los más grandes que caben (un identificador de 2^64 − 1, un peso de 65.535) valen, y la suma de pesos se hace en `u64`.

   Dos cosas no tienen tope. El tamaño del texto: se lee entero en memoria antes de contar paneles, y el límite del archivo es de quien lo abre (P18). Y un `LayoutNode` suelto montado en memoria: compararlo, copiarlo, escribirlo o soltarlo baja por todo el árbol sin límite, como en cualquier árbol de Rust; uno leído de un texto o sacado de un `LayoutSpec` no pasa de 16 niveles. `LayoutSpec::new` sí vale con un árbol de cualquier hondura: lo recibe por valor y, si lo rechaza, lo desmonta nodo a nodo, sacando los hijos de cada división a una lista de pendientes, en vez de soltarlo sin más. Antes de la corrección era el propio constructor el que mataba el proceso al rechazar: la validación dejaba de bajar en el nivel 17, pero soltar el árbol rechazado bajaba por todos. La revisión lo midió con una cadena de divisiones alternas, en un hilo de test de 2 MiB y compilación de desarrollo: 4.000 niveles se rechazaban y con 5.000 el proceso moría por desbordamiento de pila (`0xc00000fd`), que no es un pánico que se pueda atrapar. Medido aquí: el test nuevo, con cien mil niveles por el constructor, abortaba con ese código antes del arreglo y pasa después, también si el rechazo salta arriba sin llegar a la rama honda; y con un millón de niveles, cambiando la constante a mano, pasan todos. A un archivo no le afectaba, porque el tope de lectura corta antes; sí a quien monte el árbol en memoria, como la conversión de P23. Para un árbol así, lo seguro es dárselo a `LayoutSpec::new` sin compararlo ni copiarlo antes.

9. **Errores propios del crate, en español y escritos a mano.** Son dos: `GridSizeError` y `LayoutError`, que tiene nueve casos (`UnsupportedVersion`, `TooDeep`, `TooManyPanels`, `SplitTooFewChildren`, `ZeroWeight`, `SameAxisNesting`, `EmptyTabs`, `ActiveOutOfRange` y `DuplicatePanelId`). El sitio va en un `LayoutPath`, la lista de índices de hijo desde la raíz, que se muestra como se llega al nodo en el JSON: «en `root.split.children[1].node.tabs.active`: el índice de la pestaña activa es 2 y tiene que ser menor que el número de paneles del grupo, que es 2». Implementan `Display` y `std::error::Error` a mano, sin `thiserror`: para dos tipos no compensa una dependencia nueva. Se informa de un solo fallo, el primero de arriba abajo, y de cada nodo antes que de sus hijos. Al deserializar llega el mismo texto dentro del error del lector; `serde_json` le pone detrás la línea y la columna si todavía está leyendo cuando salta: siempre con la versión y con el tope de niveles, y con las demás reglas solo si la disposición va dentro de otro valor, como un mapa (medido). No hay un error general del núcleo: cada crate tiene los suyos.

   En español están los mensajes de esos dos tipos, y nada más. Los rechazos por la forma (un campo que no existe, uno que falta, un valor de otro tipo) los escriben `serde` y `serde_json`, en inglés: «unknown field `extra`, expected `version` or `root` at line 1 column 20», «missing field `version`», «unknown variant `browser`, expected one of `terminal`, `editor`, `agents`». La posición que `serde_json` pone detrás de un mensaje propio también va en inglés: «en `version`: la versión 2 del formato de disposición es desconocida; esta versión de Termigod solo entiende la 1 at line 1 column 12». Aquí solo se cambia una cosa: donde `serde` nombraría uno de los tipos privados con los que se lee antes de validar (`SpecIn`, `NodeWire` y `GridSizeWire`), se le da con `expecting` un texto que dice qué se esperaba: «invalid type: integer `7`, expected una disposición (un objeto con `version` y `root`) at line 1 column 1». Lo demás se deja como está. Un nodo con `split` y `tabs` a la vez da solo «expected value at line 1 column 381», que es de `serde_json` y no dice qué está mal; cambiarlo pediría leer cada nodo a mano, y no compensa para un mensaje. Presentar estos errores a una persona es de quien los enseña (punto 12). `GridSizeError` concuerda en número: «1 columna por 0 filas». Todo lo entrecomillado de este párrafo está medido.

10. **Las tres de fábrica son una propuesta de reparto, no de aspecto.** `Surface` se escribe `terminal-first`, `editor-first` o `agents-first`, las claves del prototipo (`spikes/s1-gpui-kit/src/layouts.rs:66-72`), y sirve de clave de un mapa con las tres guardadas. `preset(surface)` da, con los pesos entre paréntesis: para el terminal, agentes (18), terminal (52) y editor (30), uno al lado del otro; para el editor, agentes (18) y, a su derecha (82), el editor (68) encima del terminal (32); para los agentes, agentes (55) y, a su derecha (45), el terminal (50) encima del editor (50). «Delante» quiere decir que el panel de la superficie ocupa más de la mitad de la ventana (52 %, 55,76 % y 55 %) y los otros dos menos; un test lo calcula. Desde P47 los pesos son otros, y las del terminal y los agentes ya no llevan la zona del editor (nota 0013, punto 62). Los números son del agente y el usuario no los ha visto: el prototipo usaba docks en píxeles (260, 560, 320 y 760), que no se pueden copiar a un formato sin docks ni píxeles. Son datos, y cambiarlos no cambia el formato. Cómo se ve una zona vacía sigue sin decidir y es de P23, que lo propone y lo pregunta (`docs/plan-hito-1.md:312`).

11. **Cómo casa con `DockAreaState`.** Leído en el código de GPUI Kit, no ejecutado:

    | En `LayoutSpec` | En el estado de GPUI Kit | Dónde |
    |---|---|---|
    | `root` | `DockAreaState.center`; `left_dock`, `right_dock` y `bottom_dock`, sin usar | `dock/state.rs:16-22` |
    | `Split` | Un `PanelState` de nombre `"StackPanel"`, con `PanelInfo::Stack` y los hijos en `children` | `dock/state_convert.rs:8`, `dock/state_convert.rs:29-54`, `dock/state.rs:76-79` |
    | `Axis::Horizontal` y `Axis::Vertical` | `axis: 0` y `axis: 1`. Horizontal es el eje x, de izquierda a derecha, como aquí | `dock/state.rs:78`, `reference/zed/crates/gpui/src/geometry.rs:26-31` |
    | `SplitChild.weight` | Una entrada de `sizes`, en píxeles. Cero o menos se lee como «sin tamaño» | `dock/state.rs:77`, `dock/state_convert.rs:39-49`, `dock/state_convert.rs:140-141` |
    | `TabGroup` y su `active` | Un `PanelState` de nombre `"TabPanel"`, con `PanelInfo::Tabs { active_index }` y los paneles en `children` | `dock/state_convert.rs:9`, `dock/state_convert.rs:55-61`, `dock/state.rs:81` |
    | `PanelSpec` | Una hoja: un `PanelState` con el `panel_name` del panel y un JSON libre en `PanelInfo::Panel` | `dock/state.rs:67-70`, `dock/state.rs:83`, `dock/panel.rs:23`, `dock/panel.rs:90` |

    De lo nuestro, todo tiene sitio: el eje, los pesos y la pestaña activa van en campos que GPUI Kit ya tiene, y el identificador y el tipo de cada panel, que es lo único que se guarda por panel, caben en el nombre del panel y en su JSON. GPUI Kit reconstruye cada panel por su `panel_name` con el registro (`dock/registry.rs:91`, `dock/registry.rs:111`), que es por donde el prototipo devolvía la misma entidad al cambiar de disposición.

    Hay dos sitios donde las formas no coinciden. El primero es la raíz. El centro de GPUI Kit tiene que ser una división (`dock/layout/tree.rs:9-15`, `dock/dock_area.rs:846`): si lo que se le da no lo es, lo envuelve en una división horizontal de un solo hijo (`dock/state_convert.rs:104-117`), y su normalización respeta esa raíz aunque tenga un hijo o ninguno (`dock/layout/normalize.rs:30`, `dock/layout/normalize.rs:105`). Aquí la raíz puede ser un grupo de pestañas y una división de un hijo no vale, así que al volver hay que quitar ese envoltorio. El segundo son los tamaños. Al volcar, GPUI Kit escribe los píxeles medidos en pantalla, nunca cero, y 100 px donde no tiene medida (`dock/dock_area.rs:928-949`, `resizable/mod.rs:14`); al cambiar el tamaño de la ventana mantiene los porcentajes (`resizable/mod.rs:404-407`). Un peso se puede pasar como tamaño y el reparto se conserva, pero lo que vuelve de una ventana son píxeles medidos: `[18, 52, 30]` puede volver como `[230, 666, 384]`, que reparte igual salvo el redondeo y no son los mismos números. Convertir datos sin pasar por una ventana sí puede ser exacto. Lo que se conserva es el reparto, no los números (punto 5).

    Lo que GPUI Kit tiene y el formato propio no: los docks, con su posición, su tamaño en píxeles y su estado de abierto; su `version`; y lo que un panel quiera guardar además de su identificador. En `dock/drag.rs` y `dock/tab_group.rs` no se nombra ninguna de las tres posiciones de dock, así que arrastrar una pestaña no parece poder crear uno; no se ha probado.

12. **Qué queda para P23, y para P18, que guarda y carga.**

    - Las dos conversiones y su test de ida y vuelta con `TestAppContext` (`docs/plan-hito-1.md:313`): de `LayoutSpec` al estado de dock y de vuelta tiene que salir lo mismo. Hoy es una deducción.
    - Un `panel_name` por cada `PanelKind`, y el `PanelId` dentro del JSON del panel.
    - Pesos y píxeles: no escribir nunca un cero, contar con el mínimo de 100 px, cómo se redondea al volver, y qué se guarda si el usuario no ha movido nada, para que una disposición de fábrica sin tocar vuelva igual.
    - Quitar y poner el envoltorio de la raíz.
    - Qué pasa al cerrar el último panel, porque no hay disposición sin paneles, y qué se hace con un volcado que traiga docks.
    - Qué panel recibe el foco al aplicar una disposición. `Surface::front()` dice de qué tipo es.
    - Cómo se ve una zona vacía: se propone y se pregunta. GPUI Kit deja ocultar un panel sin quitarlo del árbol (`dock/panel.rs:25-30`), por si sirve.
    - Quién reparte los `PanelId` nuevos y cómo se une cada panel de terminal con su `TerminalId`.
    - El archivo que guarda las tres disposiciones y la superficie activa (el prototipo usaba `{ "version": 1, "active": "...", "layouts": { ... } }`, 0002:303): su versión, su límite de tamaño y qué se hace si una disposición no se puede leer. Volver a la de fábrica y decirlo es lo natural; no está decidido.
    - Enseñar los errores de lectura (punto 9). Quien se los enseñe al usuario, P18 al cargar o P23 si es la vista la que avisa, los envuelve en un mensaje en español que diga de qué archivo se habla, y saca la línea y la columna del propio `serde_json::Error`, con `line()` y `column()`, no de su texto. `tg-types` no depende de `serde_json` más que en sus tests, así que no puede hacerlo él.
    - Un árbol de GPUI Kit que no quepa en el formato. Leyendo `dock/` no se ha encontrado ningún tope de niveles ni de paneles; lo único que frena al usuario al partir paneles arrastrando es el sitio, con un mínimo de 100 px por panel (`resizable/mod.rs:14`). Un árbol vivo con más de 16 niveles o más de 1.024 paneles lo rechaza `LayoutSpec::new`, y esa disposición no se podría guardar. Las dos salidas razonables son impedir la división que pasaría del tope, o conservar la última disposición válida y decirlo; no está decidido. Deducido de la lectura, no ejecutado.

13. **Qué se midió y qué no.** Medido en local, en Windows x64: `cargo nextest run -p tg-types` pasa con 65 tests (eran 3), y `cargo xtask check`, con sus trece pasos, 462 tests (eran 400) y 3 doctests. Entre los tests están la tabla de 16 disposiciones mal formadas, cada una con su error por las dos vías, el constructor y la deserialización; 47 textos que `serde` rechaza por su forma, cada uno con su motivo; la ida y vuelta por JSON de los dos identificadores, de `GridSize`, de `Surface` y de `LayoutSpec`, con las tres de fábrica; el texto exacto de cada una de las tres de fábrica; y lo del punto 8. Para probar los tests se hicieron treinta cambios a propósito en el código, uno cada vez y restaurando el archivo después: quitar el tope de lectura, no descontar el nivel al salir, admitir campos de más en cada tipo, aceptar otras versiones, relajar cada regla, deserializar sin validar y cambiar cada disposición de fábrica, entre otros. Con cada uno falló al menos un test. Eso vale para esos treinta, no para cualquier cambio. La revisión del paquete hizo sesenta, según su informe, y seis no hicieron fallar nada: cinco repartos distintos en las disposiciones de fábrica (otros pesos, o dos paneles cambiados de sitio), porque los tests comprobaban que eran válidas, distintas, con los mismos paneles y con el suyo delante, pero no su forma; y un `#[serde(default)]` en los hijos de una división. La corrección repitió esos seis, que pasaban, fijó en un test el texto exacto de las tres de fábrica (`cada_disposicion_de_fabrica_es_exactamente_este_texto`) y añadió a la tabla la división sin lista de hijos. Después se hicieron quince cambios, uno cada vez: esos seis y nueve sobre lo que tocó la corrección (soltar el árbol rechazado sin desmontarlo, desmontarlo sin sacar los hijos, quitar cada `expecting`, no concordar el número y admitir campos de más en los dos tipos de lectura). Con cada uno de los quince falla al menos un test. `cargo doc -p tg-types --no-deps --document-private-items` sale sin avisos; antes daba uno, por un enlace a `preset` que podía ser el módulo o la función. `Cargo.lock` solo ganó las dos dependencias de `tg-types`, `serde` y `serde_json`, que ya estaban en el workspace. No medido: nada de la conversión con GPUI Kit; ningún formato que no sea JSON; y el CI y los otros sistemas, donde esto no se ha ejecutado.

## Decisiones (2026-12-26), paquete P31

Un agente hizo el paquete P31 del hito 2 (`docs/plan-hito-2.md:208`) por delegación del usuario. Lo de esta sección lo decidió ese agente y, en los puntos 7 y 8, el que corrigió lo que encontró su revisión; si el usuario no está de acuerdo, se cambia. Son los tipos de una sesión de agente y la versión 2 del formato de las disposiciones, que sigue leyendo la 1. Continúa «Decisiones (2026-12-19), paquete P6», que cuenta el formato 1.

1. **`SessionId` es un `u64`, como los otros dos identificadores.** Tiene que ser `Copy` y servir de clave, porque va dentro de `PanelKind`. No es el `TerminalId` del terminal de la sesión, que es otro cada vez que se reanuda, ni el identificador con el que el agente guarda su conversación. Quien lo reparta (P40) **no puede reutilizar ninguno**, tampoco si `sessions.json` se estropea y se empieza de cero: una disposición guardada puede nombrar una sesión que ya no existe, y si su número lo lleva otra, sale en su panel. En un `u64` cabe para eso un número al azar o la hora en milisegundos.

2. **`SessionState` lleva lo que hace falta para decirlo**, y no solo el nombre del estado:

   | En el código | En `docs/identidad-visual.md`, punto 7 |
   |---|---|
   | `Unknown` | «sin estado», que no está en ese documento y sigue siendo una propuesta |
   | `Working` | «trabajando» |
   | `NeedsAnswer { reason }` | «necesita respuesta»; el motivo es permiso, pregunta o inicio de sesión, o ninguno si el agente no lo dijo |
   | `ReadyForReview { failed }` | «lista para revisar» o, con `failed`, la propuesta «acabó con un error» |
   | `Idle` | «inactiva» |
   | `Ended { exit_code }` | «terminada» o «terminada (código N)» |

   Los datos van dentro porque P43 los tiene que escribir y solo depende de P31, y para que no se pueda montar un motivo sin espera ni un código sin final. `WaitReason` repite `StatusKind` de `tg-vt` (`crates/core/tg-vt/src/event.rs:87`) porque `tg-types` no puede depender de él: es al revés. El código de salida es un número y no el `ProgramExit` de `tg-term`, por lo mismo; al que mata una señal en Linux o en macOS le toca 128 más su número, como en los shells, y esa cuenta es de quien lo convierta (P34). Que algo de la sesión siga trabajando mientras espera no está aquí: es el dato aparte de P34. Al leerlo, si falta `reason` o `exit_code` es como si dijera `null`, que es no saberlo; `failed` no puede faltar.

3. **El panel de una sesión se escribe `{"id":5,"kind":{"session":7}}`.** Con la sesión dentro del tipo, y no en un campo al lado, no se puede escribir un terminal con sesión ni una sesión sin decir cuál.

4. **La versión 2 es la 1 y ese panel.** Se escribe siempre la 2 y se leen las dos (`LayoutSpec::OLDEST_VERSION`). Cambia los puntos 4 y 7 del paquete P6, que decían que solo valía la 1. La 1 se lee con las mismas reglas. Si alguien le ha puesto a mano un panel de sesión, vale: se entiende entera, y rechazarla sería perderla. Una versión 0 o 3 se rechaza como antes, diciendo cuál es y cuáles se entienden.

5. **Un panel cuya sesión ya no existe se lee**, y dos paneles con la misma sesión, también. Lo primero no lo puede saber `tg-types`. Lo segundo se podría rechazar, pero se perdería la disposición entera por un panel que sobra. Qué se hace en los dos casos es de P45.

6. **Qué pasa con los archivos al cambiar de versión de la app** *[medido el 2026-12-26 en Windows, con el `tg-core` de antes y el nuevo leyendo y guardando en la misma carpeta]*:

   - **La nueva encuentra uno de la 1**: lo lee, y leer no lo toca. Al guardar encima solo cambia el número de la versión, y no deja ningún `.bak`. Probado con tres archivos escritos por la de antes.
   - **La de antes encuentra uno de la 2**: dice «línea 2, columna 14: «en `version`: la versión 2 del formato de disposición es desconocida; esta versión de Termigod solo entiende la 1»», y no lo toca. La ventana enseña ese aviso y pone la de fábrica (`crates/ui/tg-shell/src/shell.rs:692-697`) *[leído]*. La primera vez que guarda encima, el de la 2 queda al lado, entero, acabado en `.json.bak`; si ya había otro `.bak`, lo sustituye *[leído, `crates/core/tg-core/src/layouts.rs:178-184`]*. Volver a la app nueva no lo recupera solo: hay que cambiarle el nombre a mano.

7. **Lo que se ha tocado de otros crates**, por la excepción que entra hoy en `AGENTS.md:62`, tal como la decidió el plan. En `tg-shell`, los dos `match` que no compilaban (`panel_name` y `empty_texts`) y lo del punto 8. En `tg-core`, el test que fabricaba una versión posterior, que ahora pone la siguiente a la última. **En un cambio aparte, solo de `tg-core`, hecho el mismo día**, va algo que seguía pasando `check` pero había dejado de ser verdad: la disposición más grande que cabe ocupa ahora 2,2 MB, algo más de la mitad del tope de 4 MiB, y no menos *[medido: 2.207.495 bytes de texto, y 1.915.287 con terminales; en el disco, uno más, el del salto final]*. Son el comentario de `MAX_BYTES` y el test `la_mas_grande_que_se_guarda_se_puede_leer`, que la hace de terminales y la tiene que hacer de sesiones (`crates/core/tg-core/src/layouts.rs`). Se sigue pudiendo leer: el tope no cambia.

8. **Un panel de sesión sale como una zona vacía**, como pedía el plan, hasta que P45 ponga su terminal. Para eso el estado del dock lleva dos números, el del panel y el de la sesión (`panel_state` y `panel_spec`, en `crates/ui/tg-shell/src/convert.rs`), que el plan dejaba para P45. La primera versión de este paquete no lo hacía, y lo encontró su revisión: con el archivo ya aceptado al leer, la ventana guardaba encima la disposición sin esos paneles nada más abrirse, sin aviso y sin dejar un `.bak`, porque el de antes se entiende; y si solo había sesiones, volvía a poner una y otra vez una disposición que el dock no podía devolver, y se quedaba en un bucle *[medido con la ventana de los tests de `tg-shell`: el bucle se paró a mano a los 20 segundos, con 19,9 de CPU; lo del `.bak`, leído en `tg-core`]*. Ningún código pone todavía un panel así, pero bastaba un archivo escrito a mano o guardado por una app posterior, que también escribirá la versión 2. Hay un límite que se queda: **volver a la disposición de fábrica quita los paneles de sesión sin decirlo**, porque solo conserva los de los tipos que hay en ella *[medido]*; dónde van entonces es de P45, y está en el plan.

9. **Qué se midió y qué no.** Los textos del formato 1 de los tests están escritos a mano: las tres de fábrica del hito 1 y una movida por el usuario, tal como la deja la app en el disco. Se comparan con árboles montados en el test y no con `preset`, para que P47 pueda cambiar las de fábrica sin tocarlos. Antes de leer la 1, esos tests fallaban. Trece cambios a propósito en `tg-types`, de uno en uno y en una copia: con cada uno falla al menos un test. Al corregir lo que encontró la revisión, cinco más: cuatro en la conversión del dock y uno en `SessionState`, también con algún test que falla con cada uno. `tg-types` pasa clippy, con sus tests, para `x86_64-unknown-linux-gnu` y `aarch64-apple-darwin`, con la receta de la nota 0003 (paquete P15); `tg-core` y `tg-shell` no se han pasado, y lo que cambia en ellos no depende del sistema. `cargo xtask check` pasa en local, con 2.273 tests. En Linux y en macOS no se ha ejecutado nada.

## Decisiones (2026-12-28), paquete P54

Un agente hizo el paquete P54 del hito 3 (`docs/plan-hito-3.md:367`) por delegación del usuario. Lo de esta sección lo decidió ese agente; si el usuario no está de acuerdo, se cambia. Son el panel de la revisión de una sesión y la versión 3 del formato de las disposiciones, que sigue leyendo la 1 y la 2. Continúa «Decisiones (2026-12-26), paquete P31», que cuenta la versión 2. Todavía ningún código pone un panel así: lo hará P64.

1. **El panel se escribe `{"id":6,"kind":{"review":7}}`** (`PanelKind::Review`), con la sesión dentro del tipo, como el de la sesión (P31, punto 3). Es otro panel: puede estar uno sin el otro, o los dos.

2. **La versión 3 es la 2 y ese panel.** Se escribe siempre la 3 y se leen las tres, con las mismas reglas; una 4 se rechaza diciendo cuál es y cuáles se entienden. Un panel de revisión puesto a mano en un texto de la 1 o de la 2 vale, por lo mismo que en P31, punto 4. Se descartó seguir escribiendo la 2 mientras no haya ninguna revisión, para que una app anterior pudiera leer el archivo: el número dejaría de decir con qué formato se ha escrito, y a cambio de poco, porque quien vuelve a una app anterior tiene el archivo entero al lado (punto 3).

3. **Qué pasa con los archivos al cambiar de versión de la app** *[medido el 2026-12-28 en Windows, con el `tg-types` y el `tg-settings` de antes y los de ahora leyendo y guardando en la misma carpeta las tres de fábrica y una con una sesión]*:

   - **La nueva encuentra uno de la 2**: lo lee, y leer no lo toca. Al guardar encima solo cambia el número de la versión, y no deja ningún `.bak`.
   - **La de antes encuentra uno de la 3**: dice «línea 2, columna 14: «en `version`: la versión 3 del formato de disposición es desconocida; esta versión de Termigod solo entiende de la 1 a la 2»», y no lo toca. Cuando guarda encima, el de la 3 queda al lado, entero, acabado en `.json.bak`. Sigue el límite de P31, punto 6: en el `.bak` solo cabe el último, y recuperarlo es cambiarle el nombre a mano.

4. **El dock lleva dos números también para una revisión**, el del panel y el de la sesión, y los lee de vuelta (`panel_state` y `panel_spec`, en `crates/ui/tg-shell/src/convert.rs`). Es lo que faltó en la primera versión de P31 (punto 8), y **el compilador no lo pide**: arreglando solo lo que deja de compilar, la ventana guarda la disposición sin la revisión nada más abrirse, sin aviso, y si no hay ningún panel de otra cosa no acaba nunca *[medido con la ventana de los tests, en una copia sin ese cambio; parada a los 20 segundos]*. Con él, abrir y cerrar dos veces la app de los tests, con el núcleo de verdad, deja el archivo igual byte a byte: con dos revisiones en pestañas al lado de otros paneles, con una sola en toda la ventana, y con uno de la versión 2 que lleva una sesión; en los tres, de sesiones que no existen *[medido con un test que no se ha dejado: lo mismo lo vigila, sin disco, `los_paneles_de_revision_no_se_pierden`]*.

5. **Todas las revisiones son de una clase** (`class`, en `crates/ui/tg-shell/src/panel.rs`), que no es la de los terminales ni depende de la sesión. Se nombra con la sesión 0, que ahí no quiere decir nada. Así P64 pone con `Panels::with` quién las hace, una sola vez, y entre ellas se dejan el sitio y el foco al cerrar una. Mientras no las haga nadie salen como una zona vacía, con «Revisión» en la pestaña y «Aquí irá una revisión» dentro. Esos dos textos son una propuesta, como los de las otras zonas vacías, y se van con P64.

6. **Tener delante una revisión no es ver su sesión.** No se le dice al núcleo que se ve, y su anillo no se apaga. Si contara, el anillo de una que espera respuesta se apagaría sin que nadie haya ido a su terminal, que es donde está la pregunta; lo que acabara con la revisión delante se daría por visto, y la sesión saldría «inactiva» en vez de «lista para revisar» (`crates/core/tg-agent/src/status.rs:174-184`); y el núcleo mandaría las pantallas de un terminal que no se enseña *[leído]*. Para la barra, con el foco en una revisión el usuario no está con ninguna sesión, como con el foco en el editor. P64 decide si eso cambia, y si mirar la revisión da por visto lo que haya acabado, que se le puede decir al núcleo aparte (`mark_seen`).

7. **Ni una sesión que ya no existe ni dos revisiones de la misma quitan ningún panel.** De los paneles de una sesión se queda uno, porque su terminal no se puede enseñar en dos vistas; en una revisión no hay terminal.

8. **Límites que se quedan para P64**, que ya los tiene en su apartado del plan: volver a la disposición de fábrica quita las revisiones sin decirlo, como pasaba con las sesiones en P31, y quitar o archivar una sesión no cierra su revisión.

9. **Lo que se ha tocado de otros crates**, por la excepción de `AGENTS.md:62`: en `tg-shell`, lo que no compilaba, `panel_spec` y los tests. En `tg-core`, nada: su test que fabrica una versión posterior ya pone la siguiente a la última, y la disposición que más ocupa sigue siendo la que solo tiene sesiones, porque `session` es más largo que `review`.

10. **Qué se probó y qué no.** Los textos del formato 2 de los tests están escritos a mano, como los del 1: las tres de fábrica del hito 2 y una con sesiones, tal como la deja la app en el disco. No se cambian. Dieciséis cambios a propósito en `tg-types` y en `tg-shell`, de uno en uno y en una copia: con cada uno falla al menos un test. Las disposiciones al azar de los tests de `tg-shell` llevaban solo terminales, editores y barras de sesiones, también desde P31; al corregir lo que encontró la revisión llevan además sesiones y revisiones, y un test vigila que salgan todos los tipos. Con `panel_spec` sin las revisiones, antes pasaban todos los tests al azar y ahora fallan los tres que van por el dock *[medido]*. `cargo clippy` pasa para `x86_64-unknown-linux-gnu` y `aarch64-apple-darwin` en `tg-types`, `tg-core` y `tg-shell`, con la receta de la nota 0003 (paquete P15) y lo que añade la 0011, sin bajar nada. En Linux y en macOS no se ha ejecutado nada, y nadie ha visto la zona vacía en una pantalla.
