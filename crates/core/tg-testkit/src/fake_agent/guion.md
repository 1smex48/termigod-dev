# Guiones de `fake-agent`

`fake-agent` es un programa de terminal de mentira: ejecuta un guion y dice por
la salida lo que ve. Sirve para probar un terminal en Windows, Linux y macOS
sin depender de ningún programa instalado.

```text
fake-agent GUION     ejecuta el archivo GUION
fake-agent --hang    escribe «listo» por la salida de error y se queda vivo
fake-agent --help    escribe esta ayuda
```

En la línea de órdenes solo va la ruta del guion, para no depender de las
comillas de cada shell: con la carpeta del guion como carpeta actual,
`fake-agent guion.txt` se escribe igual en pwsh, cmd, Git Bash, bash y zsh.

## Formato

Texto en UTF-8 sin BOM, con una orden por línea. El nombre de la orden va
separado de lo demás por un espacio. No cuentan las líneas en blanco, las que
empiezan por `#`, ni los espacios del principio de una línea.

BYTES, TEXTO, CUERPO y MARCA llegan hasta el final de la línea y admiten estos
escapes: `\e` (ESC), `\r`, `\n`, `\t`, `\\` y `\xNN`, con dos cifras
hexadecimales. Ningún salto de línea se añade solo. Una línea no puede acabar
en un espacio, porque no se vería: se escribe `\x20`.

Todos los plazos van en milisegundos, de 0 a 120000.

### Salida

| Orden | Qué hace |
|---|---|
| `write BYTES` | Los escribe tal cual, en una sola escritura |
| `sync-begin`, `sync-end` | Abre y cierra una ráfaga sincronizada: `ESC[?2026h` y `ESC[?2026l` |
| `alt-enter`, `alt-leave` | Entra en la pantalla alternativa y sale: `ESC[?1049h` y `ESC[?1049l` |
| `win32-input on`, `win32-input off` | Pide y deja la entrada de teclas de Windows: `ESC[?9001h` y `ESC[?9001l` |
| `kitty-push N`, `kitty-pop` | Teclado kitty: activa las opciones N, de 0 a 31 (`ESC[>Nu`), y vuelve a las de antes (`ESC[<u`) |
| `title TEXTO` | Título: `ESC]2;TEXTO ST` |
| `osc7 URL` | Carpeta actual: `ESC]7;URL ST` |
| `osc8 URL TEXTO` | TEXTO con un enlace a URL, que se abre y se cierra |
| `osc133 CUERPO` | Marca de prompt: `ESC]133;CUERPO ST` |
| `osc7501 CUERPO` | Estado del agente: `ESC]7501;CUERPO ST` |
| `flood N` | N MiB de líneas numeradas, de 1 a 1024, para comprobar que no falta ni se repite nada |

### Esperas

| Orden | Qué hace |
|---|---|
| `sleep MS` | No hace nada durante ese tiempo |
| `hang` | Se queda vivo hasta que lo maten |

### Entrada

| Orden | Qué hace |
|---|---|
| `raw`, `cooked` | Pone el terminal en modo crudo (sin líneas, sin eco y con Ctrl+C como el byte 0x03) y lo deja como estaba |
| `query MS BYTES` | Escribe la consulta en una sola escritura, espera la primera secuencia de escape completa y dice qué llegó y cuánto tardó, o que venció el plazo. Sin BYTES, solo espera |
| `if-reply MS BYTES` | Si nadie contesta la consulta en ese plazo, se salta la orden siguiente. No dice nada. Detrás de la consulta escribe `ESC[c`, que contestan todos los terminales: si llega antes su respuesta, no espera más |
| `read MARCA` | Dice lo que recibe hasta que llega MARCA. Sin MARCA, hasta el fin de la entrada |
| `prompt` | Espera a que le escriban, como un agente: con Intro pasa a la orden siguiente, y con el segundo Ctrl+C acaba con el código 0, igual que si se acaba la entrada. Después dice todo lo que recibió. En un terminal necesita antes `raw`, salvo si hace de un agente, que ya lo tiene |
| `prompt deaf` | Lo mismo, pero ni con Intro sigue: solo sale |
| `keys` | Solo en una consola de Windows: dice cada tecla como la ve un programa que lee registros de consola, hasta Ctrl+D |

`query` pone el modo crudo mientras espera, si la entrada es un terminal. Lo
que llegue detrás de la respuesta o de la marca queda para la orden siguiente. Con
`if-reply`, también el texto que llegue delante, como una tecla.

### Preguntas sobre el proceso

| Orden | Qué hace |
|---|---|
| `pid` | Dice su identificador de proceso |
| `size` | Dice el tamaño del terminal |
| `watch-size MS` | Lo dice, y otra vez cada vez que cambia, durante ese tiempo |
| `env NOMBRE` | Dice el valor de una variable de entorno, o que no existe |
| `cwd` | Dice la carpeta actual |
| `args` | Dice sus argumentos, con un espacio entre uno y otro |

### Archivos

| Orden | Qué hace |
|---|---|
| `create-file NOMBRE BYTES` | Crea ese archivo en la carpeta actual, con esos bytes. Sin BYTES, vacío. NOMBRE va sin carpetas. Si ya hay algo que se llama así, es un error y no lo toca |

### Conversaciones

| Orden | Qué hace |
|---|---|
| `remember` | Apunta que en la carpeta actual ya hay una conversación, la que tiene abierta, y que otro arranque puede seguirla. Solo cuando hace de un agente |

### Ctrl+C, procesos y final

| Orden | Qué hace |
|---|---|
| `ctrl-c ignore` | Desde aquí, Ctrl+C no lo mata: dice que llegó y sigue |
| `ctrl-c exit N` | Desde aquí, Ctrl+C lo hace acabar con el código N |
| `child` | Lanza un hijo pegado al mismo terminal (un `fake-agent --hang`), que se queda vivo, y dice su identificador cuando ya está en marcha |
| `child detached` | Lo mismo con un hijo suelto, que no usa el terminal: en Windows, fuera del job (`CREATE_BREAKAWAY_FROM_JOB`) y con consola propia sin ventana; en los demás sistemas, en otro grupo de procesos |
| `family` | Lanza un hijo que lanza otro, los dos pegados al mismo terminal y vivos, y dice los dos identificadores, primero el del hijo |
| `exit N` | Deja el terminal en el modo en que estaba y acaba con el código N |
| `die N` | Acaba de golpe con el código N, sin dejar nada como estaba |

Un guion que se termina sin `exit` ni `die` acaba como con `exit 0`. Detrás de
`exit`, `die` y `hang` no puede ir nada. Lo que el guion abrió, como una ráfaga
o la pantalla alternativa, no lo cierra nadie: ni `exit` escribe nada.

Sin `ctrl-c`, Ctrl+C hace lo que diga el sistema: matarlo, salvo que el proceso
que lo lanzó lo ignorase.

## Avisos

Lo que `fake-agent` dice va en avisos, uno por línea y en ASCII: `<<`, el
número del aviso desde 0, la clase, el valor y `>>`. En los valores, todo lo
que no sea ASCII visible va como `\xNN`, y también `<`, `>` y `\`.

| Aviso | Qué dice |
|---|---|
| `<<0:rx:a\x1b[A>>` | Bytes recibidos: hasta 16 por aviso |
| `<<1:rx-end:marker>>`, `<<1:rx-end:eof>>` | `read` acabó: con la marca o con el fin de la entrada |
| `<<2:reply:12:\x1b[1;1R>>` | Llegó una respuesta, a los 12 ms de preguntar |
| `<<3:no-reply:500:>>` | Venció el plazo, o se acabó la entrada; detrás va lo que llegó, si llegó algo |
| `<<4:key:0d:000d:0010:1>>` | Tecla virtual, carácter UTF-16 y modificadores, en hexadecimal; 1 al pulsar y 0 al soltar |
| `<<5:size:80x24>>`, `<<5:size:none>>` | Columnas y filas, o que la salida no es un terminal |
| `<<6:ctrl-c:1>>` | Llegó Ctrl+C, con cuántas van. Dos muy seguidos pueden contar como uno |
| `<<7:pid:1234>>` | Su identificador de proceso |
| `<<8:child:1235>>` | El identificador del hijo, que ya está en marcha |
| `<<8:child-failed:5>>` | El hijo no arrancó, con el número de error del sistema, o 0 si acabó antes de decir nada |
| `<<9:env:NOMBRE=valor>>`, `<<9:env:NOMBRE>>` | El valor, o que la variable no existe |
| `<<10:cwd:C:\x5cruta>>` | La carpeta actual |
| `<<11:args:--a\x20b>>` | Sus argumentos |
| `<<12:opened:new:ID>>`, `<<12:opened:resumed:ID>>` | Haciendo de un agente, abre una conversación nueva, o sigue la que se le pide. Sin ID si nadie lo eligió |
| `<<12:opened:another:>>`, `<<12:opened:missing:>>` | Se le pide seguir una y no la hay: empieza otra, o acaba |
| `<<12:refused:TEXTO>>` | Haciendo de un agente, no entiende sus argumentos, y por qué |

## Cómo acaba

El código de salida es el del guion, de 0 a 255 menos los tres reservados:

| Código | Qué pasó |
|---|---|
| 120 | Llevaba 120 segundos vivo. Es el límite de todos, también de los hijos, para que un test que falla no deje procesos |
| 121 | El guion no se puede leer o está mal escrito, o no sale en el reparto que se le da: lo dice por la salida de error, con la línea |
| 122 | No pudo cumplir una orden, como `raw` sin un terminal o escribir en una salida cerrada: lo dice por la salida de error |

La variable de entorno `TG_FAKE_AGENT_LIFETIME_MS` acorta los 120 segundos, para
él y para sus hijos, que la heredan.

## Hacerse pasar por otro programa

Para probar algo que lanza un programa con unos argumentos fijos, y que no enseña
lo que sale por su terminal, hay tres variables de entorno más:

| Variable | Qué hace |
|---|---|
| `TG_FAKE_AGENT_SCRIPT` | La ruta del guion. Con ella no mira sus argumentos, salvo que el único sea `--version`: entonces dice la suya y acaba. Si es una carpeta, cada arranque hace el suyo: el primero `0.txt`, el segundo `1.txt` y así, y los que vengan detrás del último lo repiten. Apunta ahí cuáles van |
| `TG_FAKE_AGENT_VERSION` | Lo que contesta a `--version`, en lugar de lo suyo. Cada programa lo dice de una forma |
| `TG_FAKE_AGENT_REPORTS` | La ruta de un archivo, que se crea si no está. Los avisos se repiten al final de él, además de salir por el terminal |

## Hacer de un agente

Con el nombre del programa de un agente (`claude`, `codex` u `opencode`, con su
`.exe` en Windows) y la carpeta de un reparto en `TG_FAKE_AGENT_CAST`, hace de
ese agente. La carpeta la monta el test con `Cast`, en una temporal, y ahí se
queda todo: su guion, lo que contesta a `--version`, lo que dice en cada
arranque y de qué conversaciones se acuerda. Con `TG_FAKE_AGENT_SCRIPT` no hace
de nadie. `TG_FAKE_AGENT_REPORTS` no la mira, y ese archivo no se crea: lo que
dice se lee con `Cast::launches`.

Al arrancar dice por la salida que no es el de verdad, su identificador, sus
argumentos, su carpeta y qué conversación abre. Después hace lo de su guion, con
el modo crudo ya puesto si la entrada es un terminal, como los de verdad.

| | `claude` | `codex` | `opencode` |
|---|---|---|---|
| Entiende | `--session-id UUID`, `--continue`, `--resume ID` | `--no-daemon` desde la 0.156.0, `resume --last`, `-c CLAVE=VALOR` | `--standalone` desde la 2.0.0, `--continue` |
| Si no hay ninguna conversación que seguir | Acaba con el código 1 | Empieza otra | Empieza otra |

- **Los tres entienden también `--model NOMBRE`**, para probar los argumentos que
  ponga el usuario. **Cualquier otro es un error**, y también uno repetido (menos
  `-c`), uno sin lo que lleva detrás o dos conversaciones a la vez: lo dice y
  acaba con el código 2.
- **La versión** sale de lo que contesta a `--version`: los tres primeros números
  que haya. Si no hay ninguno, entiende todos los argumentos.
- **Una conversación** es de un agente y de una carpeta, escrita igual. Existe
  desde `remember`, aunque después lo maten, y la última que se apunta es la que
  se sigue. `--resume` la encuentra desde cualquier carpeta. Empezar una con el
  identificador de otra que ya existe es un error.
- **La misma carpeta escrita de otra forma es otra** en Windows, como con otras
  mayúsculas. En Linux y macOS la carpeta actual la da el sistema, ya sin enlaces:
  por uno se llega a la misma, y no se nota que se lance de dos formas.
- **Sin `TG_FAKE_AGENT_CAST` no hace de nadie**: toma su argumento por un guion,
  falla con el código 121 y dice que no es el agente. Así, uno que se quede por
  error donde se busca el de verdad se nota.

Lo que no se sabe de los de verdad está elegido: que `claude --continue` acabe si
no hay ninguna, que es lo peor que le puede pasar a quien lo lanza; los códigos 1
y 2, menos el 2 de `codex` con un argumento que no entiende, que se ha visto; y
que no se repita el identificador de una conversación. `--model` está de memoria.

No hace, y los de verdad sí: saltarse una conversación archivada, una que empezó
con `/loop` o una que sigue en segundo plano (`claude`); preguntar por OSC 7501
antes de contar su estado, que este cuenta siempre; ni dejar de contarlo con una
versión en la que todavía no lo contaba, que es cosa del guion.

## Límites

- En una consola de Windows solo puede escribir UTF-8: con otros bytes, `write`
  acaba con el código 122. Por una tubería, y en los demás sistemas, pasa todo.
- En Windows, un hijo hereda la tubería por la que escribe `fake-agent`, y ese
  flujo no da fin hasta que el hijo muere, aunque sea `child detached`. En una
  consola no pasa.
- `child detached` falla en Windows con el error 5 si el job del proceso no deja
  salir. Si está dentro de varios, decide el más interior: el que le ponga quien
  lo lance. Sin uno propio manda el de fuera, y el de `cargo test` no deja salir;
  con `cargo nextest run` sí se puede.
- En una consola de Windows en modo crudo, el byte 0x00 no llega con el par
  empaquetado 1.25, que no deja ningún registro: `read` no lo dice. Con el
  ConPTY del sistema, sí.
- En Linux y macOS, el hijo de `child` muere cuando acaba `fake-agent` si este
  es el líder de sesión del terminal: el sistema manda entonces SIGHUP al grupo
  de procesos en primer plano, que es el de los dos. El de `child detached` está
  en otro grupo y sigue vivo. Lo mira un test de `tg-pty`, y así es en los dos
  sistemas, en el CI (P15).
- En Windows, un proceso hereda del que lo lanzó que se ignore Ctrl+C, y
  entonces no llega: ni lo mata ni lo ve `ctrl-c`. Pasa por debajo de uno creado
  con `CREATE_NEW_PROCESS_GROUP`, como los que lanzan algunos agentes de IA. Lo
  quita quien lo lance, con `SetConsoleCtrlHandler(NULL, FALSE)`. En modo crudo
  no afecta.
- El ConPTY de Windows estropea un aviso más largo que la línea cuando la parte
  al final de la pantalla: repite un carácter. El par empaquetado, no. Para
  `env` y `cwd` hace falta un terminal ancho.
- En Linux y macOS, fuera del modo crudo, el terminal pone un `\r` delante de
  cada `\n`, como con cualquier programa. Para que `write` llegue tal cual, antes
  va `raw`.
