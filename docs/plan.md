# Plan: IDE + terminal agéntico (ADE) en Rust

> Plan aprobado el 2026-11-30. Siguiente paso: hito 0. Orden de lectura: resumen, investigación, enfoques, arquitectura, hitos, ingeniería, riesgos, verificación. Hallazgos completos con enlaces en `docs/research/hallazgos-y-fuentes.md`, que no está en esta copia.
>
> Para desarrollar hacen falta Rust con rustup, git y PowerShell 7, y conviene activar las rutas largas en Windows (`LongPathsEnabled`) y en git (`core.longpaths`).

## Contexto

Idea: una sola aplicación de escritorio en Rust que una un IDE convencional (editor, árbol de archivos, LSP, git) con un terminal agéntico / ADE capaz de manejar varios agentes de código (Claude Code, Codex, Gemini CLI, opencode y otros) con las cuentas del propio usuario. La carpeta del proyecto está vacía: se parte de cero.

Qué quiere el usuario:

- Juntar en un solo producto lo mejor de cada terminal y herramienta agéntica actual, con un IDE.
- Entender a fondo este mundo antes de construir; por eso la investigación es parte del entregable.
- Los cuatro diferenciales a la vez: ligereza y velocidad, agentes en paralelo, todos los agentes en una interfaz, terminal de primera clase.

Decisiones ya tomadas por el usuario:

| Tema | Decisión |
|---|---|
| Objetivo | Proyecto open source de comunidad |
| Quién construye | Quien lo mantiene, con agentes de IA que escriben casi todo el código |
| Plataformas | Windows, macOS y Linux desde la primera versión |
| Pantalla principal | La elige el usuario al abrir la app por primera vez (terminal, editor o gestor de agentes) |
| Agentes | Todos; prioridad Claude Code, luego Codex, Gemini CLI y opencode |
| Calendario | Sin fecha; calidad primero, avance por hitos |
| Base técnica | App nueva sobre GPUI + GPUI Kit (no un fork de Zed) |

## Resumen del plan

- **Qué se construye**: una app nueva (nombre de trabajo: Termigod, prefijo de crates `tg-`), con licencia GPL-3.0-or-later, sobre GPUI + GPUI Kit. Toda la lógica vive en un núcleo sin interfaz; las vistas son una capa fina encima.
- **Cómo se conectan las cuentas**: cada CLI oficial (Claude Code, Codex, opencode...) se ejecuta sin modificar dentro del terminal de la app y hace su propio login. La app nunca toca tokens ni archivos de credenciales. Los canales estructurados (ACP, Codex app-server) y las claves de API en el llavero del sistema llegan después.
- **Orden de construcción**: terminal, sesiones de agentes con worktrees, revisión de diffs con editor, sesiones persistentes y bloques de comandos, editor con LSP, agentes estructurados por ACP.
- **Primer paso al aprobar**: hito 0, cuatro semanas de prototipos desechables que confirman o tumban las apuestas (GPUI en Windows, partir o no de Paneflow, núcleo de terminal, ConPTY).
- **Horizonte**: algo usable a diario desde el hito 1 (unos 4 meses desde el inicio) y unos 18-22 meses hasta el hito 6. Son estimaciones, no compromisos.

Decisiones que tomó el agente que escribió este plan, y que el usuario puede cambiar:

- **Licencia GPL-3.0-or-later**: es la que permite reutilizar código de Zed.
- **Plataformas por niveles**: Windows es nivel 1 (es donde se desarrolla); desde el 2026-12-17 se soporta la build 10.0.26100 o posterior, en x64, y nada anterior (nota 0003, «Decisiones (2026-12-17)»). macOS y Linux son nivel 2: compilan y pasan los tests en CI, y el plan es que tengan builds nocturnas (todavía no se publica ninguna) y que las pruebe la comunidad; macOS va sin firmar por ahora.
- **Selector de pantalla principal por etapas**: las tres disposiciones existen desde el hito 1, el selector aparece cuando hay más de una superficie real (hito 2) y "editor primero" se marca como vista previa hasta el hito 5. Ofrecerlo antes sería prometer un editor que aún no lo es. El selector está desde el 2026-12-27 (nota 0013, puntos 61 a 67), y en él el editor sale apagado, sin poderse elegir, hasta que haya uno: lo decidió un agente por delegación del usuario.
- **ACP al final (hito 6)**: los TUIs en el terminal ya alcanzan a todos los agentes; ACP añade estructura, no alcance, y esperar deja que su versión 2 salga de Preview.
- **Código de Zed**: se porta copiando archivos con atribución a crates sin interfaz, no como dependencia (sus crates están atados a su propia versión de GPUI).

## Investigación

Estado a 2026-11-30: 9 frentes investigados con fuentes abiertas una a una; 3 de ellos (cuentas y términos, stack de interfaz, estrategia de construcción) pasaron además una verificación adversarial. Los otros 6 no están verificados de forma independiente: fechas y versiones pueden tener errores. Resultados completos con enlaces en `docs/research/hallazgos-y-fuentes.md`.

### Correcciones que dejó la verificación

- La suscripción de Claude solo es segura en el TUI oficial dentro del terminal. El uso por ACP o Agent SDK con suscripción debe tratarse como no permitido (JetBrains Air lo limita así desde 2026-11-17): con Claude por ACP, solo clave de API. Además, los límites de los planes asumen uso individual ordinario, lo que importa si se lanzan muchos agentes Claude en paralelo.
- Google ya documenta un servidor ACP oficial, `agy acp`, que usa el login propio de Antigravity CLI. No dice si cubre planes de consumo.
- Zed acepta contribuciones asistidas por IA si un humano las entiende y revisa; solo rechaza agentes autónomos.
- Zeron no usa GPUI (tiene interfaz propia), así que no demuestra esa pila. Sobre Paneflow las fuentes discrepan (núcleo de terminal y licencia): se comprueba en el hito 0.
- `egui_dock` sí está al día con egui; lo que falta en egui es terminal y texto de calidad de editor.

### Cuentas y términos de uso

- **Anthropic**: una app de terceros no puede ofrecer login de Claude.ai ni manejar tokens de suscripción (Pro, Max, Ultra). Sí puede lanzar el binario oficial de Claude Code sin modificar y dejar que el usuario inicie sesión con su suscripción. El uso interactivo (el TUI dentro de un PTY) es la vía más estable; el uso programático (`claude -p`, ACP, Agent SDK) hoy consume los límites del plan, pero Anthropic intentó medirlo aparte en junio de 2026 (pausado, en revisión). No se puede usar "Claude Code" ni logos de Anthropic en el nombre del producto.
- **OpenAI**: "Sign in with ChatGPT" (anunciado 2026-09-29) permite oficialmente que apps open source locales consuman el plan ChatGPT; apps comerciales necesitan aprobación como socio. El `app-server` de Codex (JSON-RPC) es la superficie documentada para embeber.
- **Google**: Gemini CLI dejó de servir cuentas gratuitas y Google AI Pro/Ultra el 2026-06-18; solo queda con claves de API de pago. Antigravity prohíbe acceso de terceros con su login. Vía permitida: claves de AI Studio o Vertex.
- **GitHub Copilot**: SDK oficial (incluye Rust) y `copilot --acp`.
- **Resto** (opencode Zen/Go, OpenRouter, Z.ai, Kimi, MiniMax, modelos locales): claves de API.
- **Regla de diseño**: delegar el login a cada CLI oficial y guardar solo claves de API del usuario en el llavero del sistema (crate `keyring` 4.x). Nunca reimplementar el OAuth de un proveedor ni leer sus archivos de credenciales: en otros proyectos ya ha acabado en cuentas bloqueadas y en problemas legales.

### Protocolos de integración de agentes

- **ACP (Agent Client Protocol)**: v1 estable, v2 en Preview desde 2026-11-20; gobernado por Zed y JetBrains, Apache-2.0. Crate Rust `agent-client-protocol` 5.6.1, usado en producción por Zed pero con cambios incompatibles muy frecuentes (de 1.0 a 5.x en cinco meses): hay que fijar versión exacta. Registro con unos 46 agentes: Claude y Codex mediante adaptadores; Gemini CLI, opencode, Copilot, Cursor, goose, Kiro de forma nativa. Amp, Pi, Crush y Aider sin soporte propio.
- ACP da diffs, permisos, planes y lista de sesiones en interfaz nativa, pero pierde funciones propias de cada agente (comandos, selectores, hooks, plugins). El TUI en PTY lo conserva todo pero es opaco para la interfaz.
- **Capas recomendadas**: (1) PTY embebido con los TUIs oficiales sin modificar, más el puente IDE de Claude Code (archivo lock + servidor MCP por WebSocket) para darles selección, diagnósticos y diffs; (2) cliente ACP como canal estructurado opcional por agente, desactivable si un proveedor cambia facturación o términos; (3) agente propio con claves de API (crates `genai` o `rig` tras un trait propio), más adelante.
- Contexto del editor hacia los agentes: un único servidor MCP propio (crate `rmcp` 3.x) que se pasa a todos.

### Núcleo de editor e IDE

- **Zed**: todo el stack del editor es GPL-3.0-or-later (`rope`, `text`, `multi_buffer`, `editor`, `language`, `lsp`, `dap`, `git`, `terminal`...). Solo `gpui`, `sum_tree`, `collections` y `util` son Apache-2.0. El crate `editor` no se puede embeber suelto: arrastra casi todo Zed. Como este proyecto es open source, un fork completo de Zed bajo GPL sería legal; se descartó (ver "Enfoques considerados").
- **GPUI Kit** (antes gpui-component, de Longbridge, Apache-2.0, 0.11.0): único editor de código embebible sobre GPUI. Tiene tree-sitter, multicursor y traits para LSP; no tiene cliente LSP, multibuffer ni revisión de diffs.
- **GPUI**: funciona fuera de Zed y en Windows, pero es pre-1.0 y sin publicaciones en crates.io desde 2025-10; hoy se usa por pin de git o por los snapshots semanales `gpui-pre` de Longbridge.
- No existe crate cliente de LSP ni de DAP mantenido: todos los editores serios hacen fork de `lsp-types` y escriben su cliente.
- Piezas sanas y permisivas: tree-sitter 0.27 (gramáticas WASM vía wasmtime), `ropey`, `imara-diff`, `ignore`, `grep-searcher`, `notify`. Git: binario `git` para escritura (como hace Zed), `gix` para lecturas rápidas.
- Zed necesitó cinco años y más de un millón de líneas para llegar a 1.0; solo el depurador, ocho meses. La primera versión debe ser un terminal agéntico con editor de calidad de revisión, LSP básico y git, no un IDE completo.

### ADE y experiencia de usuario

- Los tres modelos (terminal primero, editor primero, gestor primero) convergieron en una misma forma: barra lateral de sesiones en paralelo, worktree de git por tarea, revisión de diffs, terminal embebido y vista previa de navegador.
- Los usuarios castigan los productos que relegan el editor; el gestor de agentes se acepta como vista opcional. El límite real es la atención humana para revisar: lo habitual son de una a tres sesiones en paralelo.
- Quejas más citadas: fricción de worktrees (puertos, archivos ignorados, bases de datos), coste, y disposiciones "agente primero" impuestas.
- **Hueco sin cubrir**: herramienta abierta, neutral de proveedor y sólida en Windows. cmux y Conductor son solo Mac; Warp (cliente Rust, AGPL v3 desde 2026-04-28) da más funciones a su propio agente que a los de terceros.
- Dolor específico de Windows: rutas largas en worktrees (escrituras que fallan en silencio), ausencia de sandbox nativo salvo en Codex, diferencias entre PowerShell y Git Bash.
- **Reparto propuesto de funciones**:
  - Imprescindible: editor, árbol de archivos, LSP y git; barra de sesiones con estado (trabajando, necesita respuesta, listo para revisar) y notificaciones del sistema; worktree por tarea con un clic; vista de diffs con comentarios enviados al agente en lote; reanudar sesiones; Claude Code, Codex y opencode.
  - Pronto: hilos ACP con permisos nativos y coste visible; PR y estado de CI; vista previa de navegador; checkpoints basados en git; sincronización de reglas (AGENTS.md, CLAUDE.md, skills, MCP) desde una sola fuente.
  - Después: agentes en la nube, control desde móvil, tablero kanban, sandbox propio, voz.

### Panorama competitivo

- Sesiones de agentes en paralelo, cada una en su worktree, con barra lateral, ya son lo mínimo: Cursor 3 (2026-04-02), Claude Code de escritorio (2026-04-14, sin Linux), Codex app en Windows (2026-03-04), VS Code Agent HQ (exige Copilot Pro+), JetBrains Air (agentes ACP).
- La combinación exacta ya la intentan proyectos Rust abiertos y pequeños: **Paneflow** (GPUI, terminal, editor con árbol de archivos y marcas de git, worktree por tarea, instalador de Windows, unas 100 estrellas, sin LSP), **Sikemux** (MIT, GPUI, editor nativo, agentes ACP, un rol que reparte trabajo entre agentes, tres sistemas, 55 estrellas), **Zerus** (MIT, flota de agentes por SSH con aprobaciones desde el móvil, sin editor) y **Athas** (AGPL-3.0, IDE reescrito de Tauri a GPUI en 2026-11: 58 crates, unas 258.000 líneas). Son referencias y posibles puntos de partida.
- Hueco que nadie cubre entero: app nativa ligera, neutral de proveedor, igual de buena en Windows, macOS y Linux, con editor LSP real, terminal de primera y muchos agentes CLI sin modificar.

Lo mejor de cada herramienta, y lo que cuesta copiarlo:

| Herramienta | Qué tomar | Coste |
|---|---|---|
| cmux | Anillo de aviso en el panel que necesita atención; pestañas verticales con rama, PR, puertos y último aviso; restaurar sesión con historial; API por socket | Bajo |
| Warp | Bloques de comandos; comentarios de revisión; poder retomar a mano la sesión del agente | Medio |
| Zed | Revisión multiarchivo con aceptar o rechazar por fragmento; hilos con worktree; editor rápido | Alto |
| Claude Code escritorio | Comentarios en el diff enviados en lote; tarjeta de PR con estado de CI; checkpoints | Medio |
| Conductor | Flujo de worktree con hooks de preparación; varios repositorios | Bajo |
| Emdash | Detección automática de agentes instalados; entrada de tareas desde issues | Bajo |
| Sikemux | Alternar entre chat y TUI nativo por sesión; barras de cuota por cuenta | Medio |
| Ghostty, Kitty, WezTerm | Protocolos modernos de teclado y gráficos; rendimiento de render | Medio |
| Zerus | Aprobaciones desde el móvil; mensajes entre agentes | Alto, después |

### Stack de interfaz

- **GPUI + GPUI Kit** (crate `gpui-component` 0.11.0, Apache-2.0) es la única pila Rust que ya sostiene editor, terminal e interfaz de agentes en un producto de tres sistemas (Zed). GPUI Kit aporta docking serializable (paneles redimensionables, pestañas arrastrables, divisiones anidadas), un editor de código estable con 200.000 líneas, tree-sitter y enganches para LSP, listas virtuales, Markdown y accesibilidad con AccessKit. No trae widget de terminal.
- Riesgos: GPUI es pre-1.0; en crates.io está congelado en 0.2.2 y lo que se usa son los snapshots semanales `gpui-pre`, publicados por una sola persona (hay un segundo fork comunitario, `gpui-ce`). Windows es su backend menos probado por terceros. La documentación pública es escasa: a los agentes de IA hay que darles copias locales de los ejemplos y del código fijado.
- Descartados: Floem (con poca actividad), Iced (una versión en 15 meses, sin accesibilidad), egui (texto insuficiente para un editor), Slint, Xilem, Makepad, Dioxus Native y Freya (a esa fecha no cubren todo lo que pide un editor). Respaldo con nombre: Tauri 2, viable solo si toda la lógica vive en crates sin interfaz.
- No existe un benchmark independiente de GPUI frente a Tauri o Electron: hay que medirlo en el propio proyecto.

### Núcleo de terminal

- Primer núcleo: `alacritty_terminal` 0.26.0 (Apache-2.0), detrás de una interfaz propia para poder cambiarlo. Referencia de cómo pintarlo en GPUI: los crates `terminal` y `terminal_view` de Zed (GPL). Tras S3 cambió: el núcleo de la v1 es `libghostty-vt` (nota 0004, aceptada el 2026-12-01), también en Linux y macOS desde el 2026-12-17 si CI lo compila; alacritty queda de reserva.
- Antes de S3 era el candidato futuro: `libghostty-vt` 1.0 (2026-11-06, MIT, ABI de C estable, DLL para Windows), con enlaces para Rust pre-1.0 que exigían Zig y no declaraban soporte de Windows. Superado: ver la línea anterior y la nota 0004.
- PTY: `portable-pty` no publica versiones desde 2025-02; hace falta una capa propia fina. En Windows hay que empaquetar el par `conpty.dll` + `OpenConsole.exe` del paquete oficial de Microsoft: el ConPTY que trae el sistema causa la mayoría de fallos con los TUIs de agentes. Decidido el 2026-12-17: cargador propio en `tg-pty`, sobre `windows-sys`, y el par 1.25.261109001 (nota 0003, «Decisiones (2026-12-17)»).
- Protocolos por orden de prioridad: salida sincronizada (modo 2026), teclado kitty (Shift+Enter), pegado entre corchetes y eventos de foco, OSC 7501 (estado de Claude Code), avisos OSC 9/777/99, enlaces OSC 8, OSC 7 y OSC 133. Gráficos, más tarde.
- Los bloques de comandos al estilo Warp piden hooks en el shell y una lista de rejillas por comando; el código de Warp (AGPL) solo sirve para estudiarlo.
- Para que los agentes sobrevivan a un reinicio de la app hace falta un proceso anfitrión de PTYs aparte. Hay diseño para Unix; en Windows está por resolver.
- Esfuerzo estimado, con agentes: 3-4 meses hasta un panel de terminal sólido en los tres sistemas, más 2-3 meses para endurecer ConPTY, el proceso anfitrión y los bloques.

### Rendimiento, extensiones y distribución

- Los agentes son procesos aparte (Claude Code y opencode sobre Bun, Gemini CLI sobre Node, Codex nativo en Rust), igual que los servidores de lenguaje. El lenguaje de la app apenas influye en ellos; su trabajo es mover bytes del PTY, pintar rápido y no bloquear el hilo de interfaz.
- "Rust es lo más rápido" no se sostiene tal cual: Warp y Alacritty son ambos Rust y Alacritty es 6-7 veces más rápido en los datos del propio Warp. La velocidad sale de la arquitectura. La ventaja real de Rust es rendimiento de nivel C con seguridad de memoria, sin recolector de basura y con un único binario.
- Costes de Rust: compilación lenta y fricción del toolchain MSVC en Windows (librerías Spectre, CMake, rutas largas). Se mitiga con crates pequeños, caché de compilación y un enlazador rápido.
- El código escrito por agentes de IA funciona cuando el repositorio da retroalimentación verificable: tests que superan la mitad del código, CI en los tres sistemas, linter estricto y un archivo de reglas con los comandos exactos.
- Extensiones: patrón de Zed (componentes WASM sobre wasmtime), empezando solo por contribuciones declarativas (temas, lenguajes, definiciones de agentes).
- Distribución: en Windows, firma gratuita con SignPath Foundation; macOS va sin firmar por ahora; en Linux, AppImage y Flatpak. Instalación y actualizaciones con Velopack (MIT).
- Sostenibilidad: sin decidir. Ghostty, por ejemplo, recibe donaciones con patrocinio fiscal.

## Enfoques considerados

| Enfoque | A favor | En contra | Decisión |
|---|---|---|---|
| **App nueva sobre GPUI + GPUI Kit**, GPL-3.0-or-later | Arquitectura propia en crates pequeños, manejable para agentes de IA; terminal y gestor de agentes primero, que es donde está el hueco; puede reutilizar crates GPL de Zed (`lsp`, `terminal`, `git`) | Meses hasta el uso diario; editor completo en 1-2 años; GPUI cambia cada semana | **Elegido por el usuario** |
| Fork de Zed | Editor, LSP, git, terminal y agentes ya hechos en tres sistemas; uso diario en 2-6 semanas | 255 crates y más de un millón de líneas; upstream a 100-150 commits por semana para siempre; los forks centrados en agentes se abandonaron en semanas; el resultado es "Zed con otra disposición" | Descartado |
| Fork de Paneflow | Misma pila que el enfoque elegido, con meses adelantados | Proyecto de unas 100 estrellas, sin LSP, calidad sin comprobar | Se evalúa en el hito 0 como punto de partida o referencia |
| Tauri 2 con interfaz web | Lo más fácil de escribir para los agentes | Incumple el objetivo de ligereza; un editor comparable (Athas) lo acaba de abandonar por GPUI | Respaldo si GPUI falla |
| Fork de Warp, de Lapce, o desde cero | — | Warp: agentes y cuentas en servidor cerrado. Lapce: con poca actividad. Desde cero: años | Descartados |

## Arquitectura recomendada

### Capas

```
crates/ui/*   (dependen de GPUI)
  tg-app  tg-shell  tg-terminal-view  tg-editor-view  tg-agents-view  tg-ui
        │  solo hablan con el núcleo por CoreHandle { send(Command), subscribe() -> Event }
        ▼
crates/core/* (sin GPUI)
  tg-core (fachada: Command entra, Event sale)
   ├─ terminal: tg-pty → tg-vt (+ tg-vt-alacritty | tg-vt-ghostty) → tg-term → tg-ptyhost, tg-blocks
   ├─ agentes:  tg-agent → tg-agent-pty | tg-agent-acp | tg-agent-codex · tg-sessions · tg-ide-mcp
   ├─ código:   tg-doc · tg-project · tg-lsp · tg-review · tg-git · tg-worktree
   └─ base:     tg-types · tg-settings
```

Además: `crates/bins/*`, `xtask/` (comandos del proyecto), `spikes/` (prototipos, fuera del workspace) y `reference/` (copias ignoradas por git de gpui-pre, GPUI Kit, Zed y Paneflow fijadas a un commit, para que los agentes lean código real).

### Crates

| Crate | Responsabilidad única | Hito |
|---|---|---|
| `tg-types` | Identificadores, eventos, errores, modelos serializables, `LayoutSpec` | 1 |
| `tg-settings` | Cargar, fusionar y vigilar configuración y atajos; y guardar en el disco lo que escribe la app, como las disposiciones y las sesiones (nota 0008) | 1 |
| `tg-pty` | Traits de PTY; implementación Unix; implementación Windows que carga el ConPTY empaquetado (cargador propio y par 1.25.261109001; nota 0003) | 1 |
| `tg-vt` | Trait `TerminalBackend`, `Frame`, codificación de entrada, modelo de eventos OSC | 1 |
| `tg-vt-alacritty` | Backend sobre `alacritty_terminal` (único crate que lo nombra); de reserva: solo se escribe si libghostty no compila o no pasa el corpus en CI en Linux o macOS (nota 0004) | reserva |
| `tg-vt-ghostty` | Backend sobre `libghostty-vt`, el de la v1 en Windows, y en Linux y macOS si CI lo compila y pasa el corpus (si no, `tg-vt-alacritty` en el nivel 2) (libghostty-vt 1.0.2, y Zig 0.17 solo en CI para Linux y macOS; nota 0004: aceptada el 2026-12-01; Linux y macOS, el 2026-12-17) | 1 |
| `tg-term` | Actor de terminal (PTY + backend en un hilo); anfitrión en proceso | 1 |
| `tg-git` | El binario `git` del usuario, con plazo, tope de salida y sin ejecutar nada del repositorio; sin `gix` (nota 0018) | 2 |
| `tg-worktree` | Una carpeta y una rama por tarea: crearlas sin ejecutar nada del repositorio y quitarlas sin perder nada (nota 0019) | 2 |
| `tg-agent` | Trait `AgentAdapter`, descriptores, capacidades, máquina de estados | 2 |
| `tg-agent-pty` | Adaptadores de TUIs en PTY a partir de definiciones declarativas | 2 |
| `tg-sessions` | `SessionManager`, persistencia, cola de atención (nota 0016) | 2 |
| `tg-doc` | Un archivo de texto: abrirlo, guardarlo sin estropear nada, saber si otro lo ha cambiado y una copia de lo no guardado. El texto y deshacer son del editor del kit (nota 0022) | 3 |
| `tg-project` | Árbol de archivos, vigilancia, búsqueda, apertura difusa | 3 |
| `tg-review` | Qué ha cambiado entre dos fotos de una carpeta, los comentarios del usuario y el lote que se le manda al agente; sin git ni agentes (nota 0020) | 3 |
| `tg-ide-mcp` | Trait `EditorContext`, servidor MCP con `rmcp`, puente IDE de Claude Code como adaptador que se apaga con un ajuste (nota 0005) | 3 |
| `tg-ptyhost` | Proceso anfitrión de PTYs y su cliente (named pipes / sockets Unix) | 4 |
| `tg-blocks` | Hooks de shell y lista de rejillas por comando | 4 |
| `tg-lsp` | Cliente LSP sobre un fork de `lsp-types` | 5 |
| `tg-agent-acp` | Cliente ACP (único crate que nombra `agent-client-protocol`) | 6 |
| `tg-agent-codex` | Adaptador de Codex app-server | 6 |
| `tg-core` | Fachada del núcleo | 1 |
| `tg-ui` | Tema, widgets compartidos, puente de eventos del núcleo a GPUI | 1 |
| `tg-terminal-view` | Pinta un `Frame`; convierte teclas y ratón en `InputEvent` | 1 |
| `tg-shell` | Dock, registro de paneles, disposiciones, paleta de comandos | 1 |
| `tg-agents-view` | Barra de sesiones (nota 0017) y panel de revisión. El anillo de atención es de `tg-shell` | 2 |
| `tg-editor-view` | Editor de GPUI Kit enlazado a `tg-doc` y `tg-lsp` | 3 |
| `tg-app` | Binario; solo cableado | 1 |
| `tg-testkit`, `tg-bench` | Binario `fake-agent` y fixtures; arnés de latencia y throughput | 1 |

### Reglas de dependencia (las comprueba CI con un `xtask` sobre `cargo metadata`)

- `ui` depende de `core`, nunca al revés. Si GPUI aparece en el árbol de dependencias de un crate de `core`, el build falla.
- Cada dependencia externa volátil tiene un único crate dueño: alacritty, libghostty, ACP, `lsp-types`, ConPTY, `rmcp` y, con él, `tokio-tungstenite` y `tungstenite`.
- El núcleo corre sobre tokio; las vistas no tocan tokio y solo hablan por `CoreHandle`. Un frente en Tauri se engancharía a esa misma costura.
- Los tipos del motor de terminal no cruzan fronteras de crate: las vistas reciben un `Frame` propio y serializable.
- La frontera con el proceso anfitrión de PTYs existe desde el hito 1 (API por mensajes con anfitrión en proceso), aunque el demonio llegue en el hito 4. Hasta entonces el núcleo VT corre en el proceso de la interfaz; en el hito 4 el actor de terminal (PTY y núcleo) pasa a `tg-ptyhost`, y eso aísla el núcleo solo si `TermUpdate` lleva fotogramas y no bytes (nota 0004, «Decisiones (2026-12-17)»).

### Interfaces clave

```rust
// tg-vt — no es Send a propósito: un hilo es su dueño
trait TerminalBackend { // forma revisada el 2026-12-17; la que vale está en la nota 0004, «Decisiones (2026-12-17)», punto 8, con scroll desde el 2026-12-25 («paquete P22, cambio previo»)
    fn feed(&mut self, bytes: &[u8]);
    fn resize(&mut self, size: GridSize);
    fn snapshot(&mut self, since: Option<FrameId>) -> Frame;   // datos planos, con zonas cambiadas
    fn encode_input(&self, ev: InputEvent) -> Vec<u8>;         // teclado kitty, ratón, pegado
    fn drain_events(&mut self) -> Vec<TermEvent>;              // título, cwd, avisos, estado 7501, marcas 133
    fn scrollback_text(&self, range: LineRange) -> String;
}

// tg-pty
trait PtySystem { fn spawn(&self, spec: SpawnSpec) -> Result<Box<dyn Pty>>; }
trait Pty: Send { // forma revisada el 2026-12-17, también la de PtySystem y SpawnSpec; la que vale está en la nota 0003, «Decisiones (2026-12-17)», punto 5
    fn take_reader(&mut self) -> Box<dyn Read + Send>;
    fn take_writer(&mut self) -> Box<dyn Write + Send>;
    fn resize(&self, size: GridSize) -> Result<()>;
    fn try_wait(&mut self) -> Result<Option<ExitStatus>>;
    fn kill(&mut self) -> Result<()>;                   // mata el árbol entero; cerrar no bloquea y sigue la ClosePolicy de SpawnSpec
}

// tg-term — costura del demonio: InProcHost en el hito 1, PtyHostClient en el hito 4
trait TerminalHost: Send + Sync { // forma revisada el 2026-12-24: open recibe un OpenSpec, attach da unas Updates, de un tipo que pone cada anfitrión, resize lleva también el tamaño de celda, y hay set_theme, scrollback_text, desde el 2026-12-25, scroll y text, y desde el 2026-12-26, listen, que es escuchar sin ver la pantalla; la que vale está en la nota 0009, punto 2 y las secciones del final
    async fn open(&self, spec: SpawnSpec) -> Result<TerminalId>;
    async fn attach(&self, id: TerminalId) -> Result<(Frame, Receiver<TermUpdate>)>;
    async fn input(&self, id: TerminalId, ev: InputEvent) -> Result<()>;
    async fn resize(&self, id: TerminalId, size: GridSize) -> Result<()>;
    async fn close(&self, id: TerminalId) -> Result<()>;
}

// tg-agent — forma revisada el 2026-12-26: el adaptador dice qué lanzar y no lanza nada; la que vale está en la nota 0015
trait AgentAdapter: Send + Sync {
    fn descriptor(&self) -> &AgentDescriptor;  // nombre, AuthPolicy, versión mínima, si está probado y, desde el 2026-12-28, qué enseña al pegarle un texto largo
    fn capabilities(&self) -> AgentCaps;       // si cuenta su estado, qué sabe reanudar y, desde el 2026-12-28, cómo se le dan los comentarios de una revisión; diffs, permisos y puente IDE, cuando les toque
    fn detect(&self, machine: &dyn Machine, chosen: Option<&Path>) -> Result<Installation, DetectError>; // solo binario y versión; nunca archivos de credenciales
    fn plan(&self, request: &PlanRequest) -> LaunchPlan; // lo lanza tg-sessions
}
enum LaunchPlan {           // ACP será otra variante (hito 6), y no otro trait
    Terminal(TerminalPlan), // programa, argumentos, carpeta, entorno, política de cierre, qué conversación abre y la salida educada (Claude Code: Ctrl+C, 400 ms, Ctrl+C, hasta 3 s; Codex y opencode, la misma, provisional), tras la que se cierra y se mata el árbol (nota 0003)
}
impl StatusTracker { // en qué está una sesión: entran los informes de OSC 7501, el final del proceso y si el usuario la mira
    fn state(&self) -> SessionState; fn is_anything_working(&self) -> bool;
}

// tg-worktree
trait WorktreeProvider: Send + Sync { // bloquea, así que no es asíncrono; con `list`, `take` y `changes`, está en la nota 0019, punto 7
    fn create(&self, repo: &Path, task: &TaskSpec, stop: &AtomicBool) -> Result<Created>; // raíz corta, .worktreeinclude, orden de preparación
    fn status(&self, id: &WorktreeId, base: Base) -> Result<WorktreeStatus>;              // rama y adelanto; sin puertos ni PR en el hito 2
    fn remove(&self, id: &WorktreeId, mode: &RemoveMode) -> Result<()>;                   // se niega si se pierde algo que el usuario no haya visto
}

// tg-ide-mcp — lo implementa tg-core, lo consume el servidor MCP; un contexto por sesión de agente, con su puerto y su lock (hipótesis que se confirma en el hito 3)
trait EditorContext: Send + Sync { // forma revisada el 2026-12-17; la que vale está en la nota 0005, «Cambios que pediría a EditorContext» y «Decisiones (2026-12-17)», punto 2
    async fn open_editors(&self) -> Vec<EditorInfo>;
    async fn current_selection(&self) -> Option<Selection>;
    async fn diagnostics(&self, uri: Option<Uri>) -> Vec<Diagnostic>;
    async fn open_file(&self, req: OpenFile) -> Result<()>;
    async fn open_diff(&self, req: DiffRequest) -> DiffOutcome; // Accepted { final_contents } | Rejected | ClosedByAgent; se resuelve también si el agente cierra el diff o se corta la conexión
}

// disposiciones: LayoutSpec es nuestro (tg-types); tg-shell lo convierte al estado de dock de GPUI Kit
enum Surface { TerminalFirst, EditorFirst, AgentsFirst }
fn preset(surface: Surface) -> LayoutSpec;
```

- **Sesión** = worktree + sesión de agente + terminales + estado (Trabajando, Necesita respuesta, Lista para revisar, Inactiva, Terminada). `SessionManager` ofrece `create`, `restore_all`, `subscribe` y `archive`, y además `resume`, `stop`, `remove` y `shutdown`, entre otros (nota 0016).
- **`AuthPolicy`** en el descriptor de cada agente es lo que hace que la interfaz se niegue, por ejemplo, a usar una suscripción de Claude por ACP.
- **`LayoutSpec` propio** mantiene válidas las disposiciones guardadas aunque cambie GPUI Kit o se cambie la capa de vista.

## Hitos

Cada hito termina en algo que se puede usar a diario en Windows y en criterios de salida que se comprueban ejecutando algo.

### Hito 0 — Prototipos de decisión (4 semanas, código desechable, una nota de decisión por prototipo)

| Prototipo | Pasa si | Decide |
|---|---|---|
| S1 GPUI Kit en Windows: dock con tres disposiciones guardadas, editor con un archivo de 200.000 líneas, rejilla simple de alacritty ejecutando Claude Code | Compila con pasos escritos en local y en un runner de Windows; teclas muertas del español y un IME CJK funcionan en editor y terminal; monitores con distinto DPI correctos; dos horas sin caídas; CPU en reposo bajo 1 %; tecla-a-pantalla a un fotograma como mucho de Windows Terminal | GPUI o Tauri 2. Cerrado el 2026-12-17: GPUI, sin cumplir la CPU en reposo a 240 Hz y con los dos monitores pasados al hito 1 (nota 0002, «Decisiones (2026-12-17)»). Windows Terminal, medido por fuera el 2026-12-18: con el ConPTY de Windows no pasa; con el par 1.25 pasa en la mediana y en el percentil 90; se repite con `tg-pty` antes de cerrar el hito 1 (nota 0002, «Decisiones (2026-12-18)») |
| S1b Escribibilidad por agentes: tres tareas pequeñas de GPUI dadas a un agente con solo `reference/` | Al menos dos compilan y funcionan en cinco iteraciones o menos | Si es viable escribir GPUI con IA. Pasa el 2026-12-02 (4, 4 y 1 iteraciones) y no se repite (nota 0002, «Decisiones (2026-12-17)», punto 5) |
| S2 Paneflow y Sikemux compilados y usados un día en Windows | Se hace fork solo si: compila en menos de un día, su núcleo se separa de GPUI en menos de dos semanas, tiene tests reales, pasa la lista de S4 y tiene mantenedor activo | Fork, o estudiar y portar módulos concretos. Cerrado el 2026-12-18, por delegación del usuario: sin fork; se portan módulos concretos. Evaluado leyendo el código, sin compilar ni usar un día los dos proyectos (nota 0006) |
| S3 Los dos núcleos VT tras `TerminalBackend`, sin interfaz, reproduciendo sesiones grabadas de agentes | libghostty gana solo si compila con MSVC en CI sin intervención, pasa el mismo corpus e iguala el throughput de alacritty | Núcleo VT de la v1. Aceptado el 2026-12-01: libghostty; el 2026-12-17, también en Linux y macOS si CI lo compila (nota 0004) |
| S4 Cargador propio de ConPTY frente a `portable-pty` y al ConPTY del sistema, en pwsh 7, cmd y Git Bash | Shift+Enter, sin parpadeo con modo 2026, salida limpia, redimensionar, matar, y un `cat` de 100 MB sin bloqueo | `tg-pty` propio o fork. Cerrado el 2026-12-17: propio, sobre `windows-sys`, sin `portable-pty` ni fork, con el par 1.25.261109001 (nota 0003, «Decisiones (2026-12-17)») |
| S5 Puente IDE de Claude Code | Claude Code en nuestro PTY informa de IDE conectado y `openDiff` hace ida y vuelta en Windows | Si es cimiento o extra. Cerrado el 2026-12-17: extra; el puente es un adaptador dentro de `tg-ide-mcp` que se apaga con un ajuste (nota 0005, «Decisiones (2026-12-17)») |
| S6 Workspace vacío, CI en tres sistemas, archivo de reglas | `cargo check` de un crate hoja en menos de 30 s; CI con caché en menos de 20 min | Herramientas de build. Cerrado el 2026-12-17: cargo y `cargo xtask check`, sin añadidos (nota 0001, «Decisiones (2026-12-17)») |

### Hito 1 — App de terminal (unos 3 meses)

- **Entra**: `tg-pty`, `tg-vt`, `tg-term`, `tg-terminal-view`, `tg-shell` con dock y disposiciones, pestañas y divisiones, configuración, temas. Protocolos: modo 2026, teclado kitty, pegado entre corchetes, foco, OSC 8, OSC 7. Instalador Velopack sin firmar y builds nocturnas.
- **Fuera**: conciencia de agentes, editor, demonio, bloques, imágenes.
- **Sale cuando**: `cargo xtask vt-suite` y `cargo xtask bench --quick` pasan en los tres sistemas; la build nocturna se instala y se actualiza sola en Windows; se usa una semana como único terminal, con Claude Code dentro; y está hecho lo que S1 dejó para el hito 1: dos monitores con distinta escala, un minuto con el teclado físico y la comparación de tecla a píxel con Windows Terminal, con un método externo (nota 0002, «Decisiones (2026-12-17)»), que pasa si la mediana y el percentil 90 no superan a Windows Terminal en más de un refresco (nota 0002, «Decisiones (2026-12-18)», punto 3). La lista completa, con lo que dejaron las demás notas del hito 0 y cómo se comprueba cada criterio, está en `docs/plan-hito-1.md`, «Criterios de salida».

### Hito 2 — Sesiones de agentes (2-3 meses)

- **Entra**: `tg-agent`, adaptadores PTY para Claude Code, Codex y opencode; `tg-git`, `tg-worktree`; barra de sesiones con estado (el que cuenta el agente con OSC 7501, y si su proceso ha acabado; sin heurísticas ni leer la pantalla, y los avisos OSC 9 y 777 se enseñan sin cambiarlo; OSC 99 no llega: `docs/plan-hito-2.md`, «Lo que ya no cuadra con el plan general», 1 y 2, y nota 0015), anillos de atención, notificaciones del sistema, rama y metadatos; reanudar con la opción de reanudación de cada CLI. Aparece el selector de pantalla principal.
- **Fuera**: ACP, revisión de diffs, editor, demonio.
- **Sale cuando**: tres sesiones en paralelo en tres worktrees; matar y relanzar la app las restaura; un worktree con ruta de 300 caracteres en Windows funciona o falla con aviso claro; la batería de `fake-agent` pasa en los tres sistemas. El plan detallado, con sus paquetes y lo que cambia respecto a este, está en `docs/plan-hito-2.md`, escrito el 2026-12-26; lo que falta para cerrarlo, en su tabla de criterios.

### Hito 3 — Ciclo de revisión (unos 3 meses)

- **Entra**: `tg-doc`, `tg-project`, `tg-editor-view` (abrir, editar, guardar, detectar conflictos), `tg-review` con comentarios en línea enviados en lote, `tg-ide-mcp`. `tg-review` parte del parche entre dos fotos de la carpeta, que saca `tg-git` (notas 0018 y 0020); el `openDiff` de Claude Code es una fuente opcional. Antes de fijar el diseño de `tg-ide-mcp`: un test que reinicia su servidor hecho con `rmcp` y comprueba que acepta una conexión nueva, y la prueba del plan B, sin cuenta con el cliente de `rmcp` y, con permiso expreso, con Codex (nota 0005, «Decisiones (2026-12-17)»).
- **Fuera**: LSP, multibúfer, interfaz de staging, depurador.
- **Sale cuando**: un test de extremo a extremo ejecuta petición, edición del agente, revisión, tres comentarios enviados en un lote, aceptar y commit; un archivo de 200.000 líneas se desplaza dentro del presupuesto. El plan detallado, con sus paquetes y lo que cambia respecto a este, está en `docs/plan-hito-3.md`, escrito el 2026-12-28.

### Hito 4 — Sesiones duraderas (2-3 meses)

- **Entra**: `tg-ptyhost`, reconexión con snapshot, bloques de comandos para pwsh, bash, zsh y fish, endurecimiento de ConPTY, firma con SignPath.
- **Fuera**: máquinas remotas, móvil.
- **Sale cuando**: al matar la app a la fuerza en plena ejecución, el agente sigue vivo y la pantalla es correcta al relanzar; una actualización no mata las sesiones.

### Hito 5 — "Editor primero" de verdad (4-6 meses)

- **Entra**: `tg-lsp` (diagnósticos, completado, hover, ir a definición, referencias, renombrar, formatear), `getDiagnostics` para los agentes, marcas de git, blame, staging; "editor primero" deja de ser vista previa.
- **Fuera**: depurador (DAP), multibúfer, remoto.
- **Sale cuando**: la batería de LSP pasa contra un servidor falso y contra rust-analyzer real; este proyecto se desarrolla una semana sin otro editor.

### Hito 6 — Agentes estructurados (2-3 meses)

- **Entra**: `tg-agent-acp` (v1; v2 solo si ya es estable), registro de agentes, vista de hilo con permisos y diffs hacia el panel de revisión, `agy acp`, `copilot --acp`, Codex app-server, vista de consumo.
- **Fuera**: agente propio.
- **Sale cuando**: los tests de contrato pasan; la misma tarea corre por tres agentes ACP.

### Después (sin dimensionar)

Extensiones con componentes y gramáticas WASM, agente propio para claves de API y modelos locales, vista previa de navegador, depurador, sincronización de reglas entre agentes (AGENTS.md, CLAUDE.md, skills, MCP), agentes remotos y móvil.

## Sistema de ingeniería

Es lo que hace seguro que casi todo el Rust lo escriban agentes de IA.

**Archivo de reglas** (`AGENTS.md`, con `CLAUDE.md` que lo importa):

- Comandos exactos: `cargo xtask check`, `cargo test -p <crate>`, `cargo xtask vt-suite`, `cargo xtask bench --quick`.
- Las reglas de capas; un crate por cambio; cambiar un trait de `tg-vt`, `tg-pty` o `tg-agent` exige una nota de decisión.
- Tabla de versiones fijadas e instrucción de leer `reference/` en el commit fijado en lugar de fiarse de APIs de GPUI recordadas.
- Todo cambio añade tests; un arreglo empieza por un fixture que falla.
- `unsafe` solo en `tg-pty` y `tg-vt-ghostty`; sin `unwrap` ni, desde el 2026-12-17, `expect` fuera de tests.
- Nunca leer archivos de credenciales de un CLI ni implementar el OAuth de un proveedor.
- El código GPL portado lleva cabecera con origen y commit.
- Notas de Windows: rutas largas, librerías Spectre, CMake, diferencias de shell.

**Tests por tipo de crate**:

- VT: flujos de bytes grabados contra fotogramas de referencia (`insta`), ejecutados en cada backend para que un núcleo sirva de oráculo del otro; fuzzing de bytes arbitrarios sin pánicos; tablas para la codificación de teclas.
- PTY y terminal: guiones de `fake-agent` (ráfagas sincronizadas, pantalla alternativa, consultas DSR, salida brusca) en los tres sistemas y en cada shell de Windows, con límites de tiempo para cazar bloqueos al cerrar.
- CLIs reales: un trabajo nocturno, no bloqueante, lanza Claude Code, Codex y opencode fijados hasta su primera pantalla (CI no puede iniciar sesión). Los flujos con sesión iniciada los cubre `cargo xtask agent-smoke` en local, con las cuentas de quien lo lanza, antes de cada etiqueta. Ahí va el caso `claude` de la batería de S4, que no puede ir en CI, y el primero con el par 1.25 comprueba que Claude Code llega con él a su pantalla principal; desde el hito 3, y con el permiso expreso del usuario cada vez, también el servidor MCP normal con Codex (notas 0003 y 0005).
- Dominio: tests de integración con repositorios temporales, servidor de lenguaje falso con guion, tests de propiedades para ediciones y deshacer.
- ACP: transcripciones JSON-RPC grabadas contra el crate fijado.
- Vistas: finas; tests con `TestAppContext` de GPUI para ciclo de vida de paneles, despacho de teclas e ida y vuelta de disposiciones; la vista de terminal comprueba órdenes de pintado, no píxeles.
- Calidad de los tests: como el código lo escriben agentes de IA, `cargo-mutants` nocturno sobre el núcleo comprueba que los tests detectan cambios; se informa la proporción test/código por crate. Escrito el 2026-12-26: `cargo xtask mutants`, un trozo del núcleo por ejecución.

**CI**:

- Runners: windows-2025, windows-2022 (ConPTY más antiguo, que la máquina de desarrollo nunca ejercita; es la build 20348, anterior a la soportada, y los tests de `tg-pty` darán ahí el primer dato), macos-15 arm64, ubuntu-24.04. Los cuatro, en cada subida a un PR y en `main`, desde que el repositorio es público, el 2026-12-27 (nota 0001).
- Bloqueante: formato, clippy con avisos como errores, `cargo-deny` (licencias y avisos de seguridad), comprobación de capas, nextest, vt-suite, benchmarks deterministas por recuento de instrucciones (`cargo xtask bench --quick`: las cuenta solo en Linux, con cachegrind; en Windows y macOS comprueba que cada benchmark funciona).
- Nocturno: humo con agentes reales, mutantes y un canario que compila contra las versiones más nuevas de los cuatro crates de GPUI que se fijan y del crate de ACP y avisa si falla (en el resumen de la ejecución, porque las incidencias del repositorio están apagadas). Los mutantes y el canario de GPUI están escritos desde el 2026-12-26, y el humo con los agentes, sin cuenta, desde el 2026-12-28 (nota 0015), en `nightly.yml`, que todavía se lanza a mano; el del crate de ACP llega con él, en el hito 2.

**Versiones fijadas y actualizaciones**:

- Fijación exacta (`=`) para `gpui-component`, `gpui-kit-assets`, `gpui`, `gpui_platform`, `agent-client-protocol`, `alacritty_terminal` y `rmcp`; `Cargo.lock` y `rust-toolchain.toml` en el repositorio; sin actualizaciones automáticas para esos crates.
- GPUI se actualiza al cerrar cada hito, en un único cambio que solo toca `crates/ui/*` y lo que `AGENTS.md` («Versiones fijadas») permite: lo que fija versiones, `docs/reference-pins.md` y los textos que nombran la versión. Lo que la nueva versión de Rust obligue a cambiar fuera de ahí va antes, en un cambio aparte, y cualquier otro cambio en `crates/core/*` es una fuga de capas que se arregla primero (decisión del 2026-12-17 en la nota 0002).
- Copia espejo del código fijado de `gpui`, para que un snapshot retirado no bloquee los builds.
- ACP se actualiza solo cuando un agente necesario lo exige; v2, después de que salga de Preview.

**Presupuesto de rendimiento** (objetivos iniciales; S1 los sustituye por líneas base medidas; las filas de latencia del PTY y de reposo se cambiaron el 2026-12-17 con lo medido en S1, ver la nota 0002):

| Métrica | Objetivo |
|---|---|
| De bytes del PTY leídos a fotograma enviado | p99 ≤ 2 refrescos de la pantalla en que se mide (8,3 ms a 240 Hz, 33,3 ms a 60 Hz), contado hasta el fotograma pintado; se compara la mediana del p99 de al menos cinco medidas. Provisional hasta medir la presentación |
| De tecla a píxel | No peor que Windows Terminal más un refresco de la pantalla en que se mide, en la mediana y en el percentil 90, en la misma máquina y con el método externo de la nota 0002; el percentil 99 se apunta y, si queda a más de un refresco, se explica antes de cerrar el hito (nota 0002, «Decisiones (2026-12-18)», punto 3) |
| Throughput VT sin interfaz | ≥ 0,9× alacritty en nuestro arnés |
| Inundación de 100 MB | La interfaz se mantiene bajo 16 ms por fotograma |
| Arranque en frío hasta el prompt | ≤ 400 ms |
| Memoria | ≤ 150 MB con un terminal; unos 15 MB por cada uno adicional |
| En reposo | Sin repintados; y como mucho el 2,5 % de un núcleo a 240 Hz y el 1 % a 60 Hz, medido por ciclos de procesador en esta máquina, con la máquina quieta y enchufada y las condiciones de S1 (nota 0002); tras reinstalar el sistema de la máquina de desarrollo se vuelve a medir la base antes de usar el tope |

Medición: marcas de tiempo en entrada, escritura al PTY, lectura y fotograma presentado, exportadas con `--perf-log`. Los runners compartidos no tienen GPU y son ruidosos, así que CI bloquea con los indicadores deterministas; `cargo xtask bench --full` se ejecuta en la máquina de desarrollo antes de cada etiqueta y añade una línea a `bench/history.jsonl`.

## Riesgos

| Riesgo | Señal para cambiar de rumbo | Plan B |
|---|---|---|
| GPUI o `gpui-pre` nos fallan | S1 falla; dos actualizaciones seguidas cuestan más de una semana cada una; ocho semanas sin snapshot | Congelar en el commit espejado o pasar a `gpui-ce`; después, Tauri 2 sobre `tg-core` |
| Los agentes no escriben GPUI con fiabilidad | S1b falla; más del 30 % de los cambios de interfaz necesitan más de tres iteraciones | Empujar lógica al núcleo, usar widgets de GPUI Kit tal cual; después, Tauri |
| Fidelidad de ConPTY | Uno de los tres agentes principales falla el humo con el par empaquetado durante dos semanas | Tabla de rarezas por agente, sesiones alojadas en WSL, OpenConsole más nuevo |
| Cambio de política de un proveedor | La revisión mensual de términos cambia, o hay un bloqueo | Desactivar ese transporte por capacidad; quedan el CLI sin modificar en PTY y las claves de API |
| Se rompe el protocolo IDE de Claude Code | Una versión de Claude Code deja de conectar | Exponer el mismo `EditorContext` como servidor MCP normal; se pierden los diffs bloqueantes, la selección, las menciones y los diagnósticos que Claude Code pide tras cada edición (medido solo lo de la selección; lo demás, deducido), y el usuario tiene que registrar el servidor. Sin ejercitar con otro agente hasta el hito 3 (nota 0005, «Decisiones (2026-12-17)») |
| El editor se come el proyecto | El hito 5 pasa de seis meses | Quedarse en editor de revisión y añadir "abrir en editor externo" de primera clase |
| Firma en Windows | SignPath rechaza o se retrasa | winget/scoop sin firma, con hashes publicados |
| Máquina de desarrollo | Hay que reinstalar el sistema de la máquina de desarrollo durante el hito 1 | Reinstalarlo entre dos paquetes, con la build 10.0.26100 o posterior. Desde el 2026-12-18 no bloquea empezar el hito 1, sí sus medidas (`docs/plan-hito-1.md`, «Lo que es del usuario»; decidido por un agente, por delegación del usuario) |
| Demasiado alcance | Un hito dobla su estimación | Recortar alcance del hito, no calidad; los hitos 5 y 6 son los prescindibles |

## Al aprobar: primeros pasos (hito 0)

1. Preparar la máquina: toolchain de Rust con MSVC, librerías Spectre, CMake, rutas largas activadas en Git y Windows; `git init` en la carpeta del repositorio.
2. S6: workspace vacío con `Cargo.toml`, `rust-toolchain.toml`, `AGENTS.md`, `xtask/`, `.github/workflows/ci.yml` y la comprobación de capas.
3. Clonar en `reference/` gpui-pre, GPUI Kit, Zed, Paneflow y Sikemux fijados a un commit.
4. Antes de escribir código de producto: probar Zed 1.x con un agente dentro para anotar qué falta de verdad.
5. S1, S1b, S2, S3, S4 y S5 en `spikes/`, cada uno con su nota de decisión en `docs/decisions/`.
6. Revisar las seis decisiones y, con ellas, escribir el plan detallado del hito 1. Hecho el 2026-12-18 por un agente, por delegación del usuario y sin sesión conjunta: la revisión está en el apartado «Decisiones (2026-12-18)» de cada nota, y el plan, en `docs/plan-hito-1.md`.

Primeros archivos a crear: `Cargo.toml`, `AGENTS.md`, `rust-toolchain.toml`, `.github/workflows/ci.yml`, `xtask/src/main.rs`, `crates/core/tg-vt/src/lib.rs`, `crates/core/tg-agent/src/lib.rs`. Una copia de este plan va a `docs/` del repositorio.

## Verificación

- **Del hito 0**: cada prototipo tiene criterios de pasa/no pasa en su tabla; el resultado es una nota de decisión por prototipo y CI en verde en los tres sistemas para el workspace vacío.
- **De cada hito**: sus criterios "sale cuando" se comprueban ejecutando `cargo xtask check`, `cargo xtask vt-suite`, `cargo xtask bench --quick` y, en local con cuentas reales, `cargo xtask agent-smoke`; más una semana de uso en Windows.
- **De rendimiento**: `cargo xtask bench --full` antes de cada etiqueta, comparado con `bench/history.jsonl` y con Windows Terminal y Alacritty en la misma máquina.
- **De cumplimiento de términos**: revisión mensual de las páginas de política de Anthropic, OpenAI, Google y GitHub enlazadas en la investigación; cualquier cambio desactiva el transporte afectado mediante su capacidad.
- **De la investigación**: seis de los nueve frentes no pasaron verificación independiente; las versiones y fechas se vuelven a comprobar al fijar cada dependencia.
