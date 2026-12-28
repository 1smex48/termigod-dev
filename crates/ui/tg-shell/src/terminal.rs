//! El panel de un terminal: abre el suyo, lo enseña y dice cómo ha acabado. El de una sesión
//! de agente es el mismo, sin abrir ni cerrar nada: ver `src/terminal/session.rs`.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AppContext as _, Bounds, Context, Entity, EventEmitter, FocusHandle,
    Focusable, InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Pixels,
    Render, Role, SharedString, Size, Styled as _, Task, Window, canvas, div,
};
use gpui_component::IconName;
use tg_core::{Command, CoreHandle, Error, OpenTerminal, ProgramExit, Request, TermUpdate};
use tg_settings::Settings;
use tg_terminal_view::TerminalView;
use tg_types::{PanelKind, PanelSpec, TerminalId};
use tg_ui::{Passage, Theme, motion, sizes};
use tg_vt::{Frame, FrameError, TermEvent, TextSpan};

use crate::folder::Folder;
use crate::{Panel, grid, keys, notice};

mod session;
#[cfg(test)]
pub(crate) mod tests;

use session::Seat;
pub(crate) use session::Wish;

/// Lo que tiene que durar un programa para que su panel se cierre solo al acabar bien. Con
/// menos, casi seguro que no ha llegado a servir para nada: un shell mal puesto. Si el
/// panel se cerrara, solo se vería un parpadeo.
const SETTLED: Duration = Duration::from_secs(2);

/// Un panel con un terminal de verdad.
///
/// Se pone con [`Panels::with`](crate::Panels::with):
///
/// ```no_run
/// # use std::sync::Arc;
/// # use tg_core::CoreHandle;
/// # use tg_shell::{Panels, TerminalPanel};
/// # use tg_types::PanelKind;
/// # fn example(core: Arc<CoreHandle>) -> Panels {
/// Panels::new().with(PanelKind::Terminal, TerminalPanel::factory(core))
/// # }
/// ```
///
/// Abre su terminal la primera vez que se pinta, que es cuando sabe lo que mide, y lo
/// cierra cuando deja de existir. No escucha al núcleo: los eventos, los ajustes y en qué
/// carpeta empieza se los da [`Shell`](crate::Shell).
///
/// El de una sesión no abre ni cierra nada: enseña el terminal que diga la foto del núcleo, y
/// lo que se puede hacer cuando no hay agente.
pub struct TerminalPanel {
    core: Arc<CoreHandle>,
    send: Rc<dyn Fn(Command)>,
    settings: Settings,
    /// El foco del panel mientras no hay vista a la que dárselo.
    focus: FocusHandle,
    /// La sesión que enseña, si es de una.
    seat: Option<Seat>,
    /// `None` hasta que el panel sabe lo que mide. En el de una sesión, mientras no haya
    /// ninguna pantalla suya que enseñar.
    program: Option<Program>,
    /// Dónde está el programa, o dónde empezará.
    folder: Option<Folder>,
    /// Cómo se llama el shell que abren los ajustes.
    shell: Option<SharedString>,
    /// Lo que enseñan de él la pestaña y su marco. Va aparte para que cambiarlo repinte la
    /// barra y no el terminal.
    tab: Entity<Tab>,
    /// La espera entre un cambio de título y el siguiente.
    title_pause: Option<Task<()>>,
    /// Dónde se pintó la vista la última vez, en la ventana.
    place: Rc<Cell<Bounds<Pixels>>>,
}

/// Lo que se enseña de un panel fuera de él.
#[derive(Debug, Clone, PartialEq)]
struct Tab {
    title: SharedString,
    /// Si es de una sesión, lo que se dice de ella.
    session: Option<SessionTab>,
}

/// Lo que dicen de una sesión su pestaña y su marco.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct SessionTab {
    /// Cómo se llama su agente.
    pub(crate) agent: Option<SharedString>,
    /// Si necesita respuesta ahora.
    pub(crate) waits: bool,
    /// El anillo, desde que la pidió: el usuario no ha ido todavía.
    pub(crate) ring: Option<Passage>,
}

/// El terminal de un panel: abriéndose, en marcha o acabado.
struct Program {
    terminal: TerminalId,
    view: Entity<TerminalView>,
    /// La carpeta en la que se pidió.
    cwd: Option<PathBuf>,
    /// Cuándo se supo que estaba abierto.
    opened: Option<Instant>,
    /// Si el usuario ha tecleado algo en él.
    typed: bool,
    /// Por qué ha dejado de funcionar el terminal, si ha fallado.
    failure: Option<String>,
    end: Option<End>,
}

/// Por qué ya no hay un programa en marcha.
#[derive(Debug, Clone, PartialEq, Eq)]
enum End {
    /// Ha acabado.
    Exited(ProgramExit),
    /// Ha fallado el terminal.
    Broken(String),
    /// No se ha podido abrir.
    Refused(String),
    /// Está abierto, pero no se puede ver.
    Unseen(String),
}

impl End {
    /// Si es lo que tenía que pasar.
    fn is_fine(&self) -> bool {
        *self == Self::Exited(ProgramExit::Code(0))
    }

    /// Lo que se le dice al usuario, y qué puede hacer.
    fn text(&self) -> String {
        let what = match self {
            Self::Exited(ProgramExit::Code(0)) => "El programa ha acabado".to_owned(),
            Self::Exited(ProgramExit::Code(code @ 1..)) => {
                format!("El programa ha acabado con el código {code}")
            }
            // Los de Windows que dicen que algo ha ido muy mal se conocen así.
            Self::Exited(ProgramExit::Code(code)) => {
                format!("El programa ha acabado con el código {code:#010X}")
            }
            Self::Exited(ProgramExit::Signal(signal)) => {
                format!("Al programa lo ha parado la señal {signal}")
            }
            Self::Exited(ProgramExit::Unknown) => {
                "El programa ha acabado y no se sabe cómo".to_owned()
            }
            Self::Broken(reason) => format!("El terminal ha dejado de funcionar: {reason}"),
            Self::Refused(reason) => format!("No se ha podido abrir el terminal: {reason}"),
            Self::Unseen(reason) => format!("No se puede ver el terminal: {reason}"),
        };
        format!("{}. Intro lo vuelve a abrir", what.trim_end_matches('.'))
    }
}

/// El programa ha acabado bien después de servir para algo: el panel sobra.
pub(crate) struct Finished {
    /// Si el usuario había tecleado algo en él, como `exit`.
    pub(crate) typed: bool,
}

impl EventEmitter<Finished> for TerminalPanel {}

impl TerminalPanel {
    /// Quién hace los paneles de terminal y los de sesión, para
    /// [`Panels::with`](crate::Panels::with).
    pub fn factory(
        core: Arc<CoreHandle>,
    ) -> impl Fn(PanelSpec, &mut Window, &mut App) -> Entity<Self> + 'static {
        move |spec, _, cx| {
            let sender = Arc::clone(&core);
            let send = move |command| sender.send(command);
            cx.new(|cx| Self::with_sender(spec, Arc::clone(&core), send, cx))
        }
    }

    /// Las órdenes del panel van a `send`. Las de la vista, siempre a `core`.
    pub(crate) fn with_sender(
        spec: PanelSpec,
        core: Arc<CoreHandle>,
        send: impl Fn(Command) + 'static,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.on_release(|panel, _| panel.close_program()).detach();
        let seat = match spec.kind {
            PanelKind::Session(session) => Some(Seat::new(session)),
            PanelKind::Terminal | PanelKind::Editor | PanelKind::Agents | PanelKind::Review(_) => {
                None
            }
        };
        let tab = Tab {
            title: seat.as_ref().map_or_else(|| "Terminal".into(), Seat::title),
            session: seat.as_ref().map(Seat::tab),
        };
        Self {
            core,
            send: Rc::new(send),
            settings: Settings::default(),
            focus: cx.focus_handle(),
            seat,
            program: None,
            folder: None,
            shell: None,
            tab: cx.new(|_| tab),
            title_pause: None,
            place: Rc::default(),
        }
    }

    /// Lo que hay que saber antes de abrir: los ajustes, cómo se llama el shell que ponen y
    /// la carpeta. Aquí el título no espera, porque todavía no lo ha visto nadie.
    pub(crate) fn start_in(
        &mut self,
        settings: &Settings,
        shell: Option<SharedString>,
        folder: Option<Folder>,
        cx: &mut Context<Self>,
    ) {
        self.settings = settings.clone();
        self.shell = shell;
        self.folder = folder;
        self.set_title(cx);
    }

    /// Los ajustes nuevos. El shell que pongan es para el siguiente.
    pub(crate) fn set_settings(
        &mut self,
        settings: &Settings,
        shell: Option<SharedString>,
        cx: &mut Context<Self>,
    ) {
        // El de la paleta sale debajo de una sesión sin agente.
        if self.seat.is_some() && self.settings.keybindings != settings.keybindings {
            cx.notify();
        }
        self.settings = settings.clone();
        self.shell = shell;
        if let Some(program) = &self.program {
            (program.view).update(cx, |view, cx| view.set_settings(settings, cx));
        }
        self.follow_title(cx);
    }

    /// Qué terminal es, si ya lo ha pedido.
    pub(crate) fn terminal(&self) -> Option<TerminalId> {
        self.program.as_ref().map(|program| program.terminal)
    }

    /// Si ese terminal es suyo: el que se ve o, en una sesión, el que dice la foto.
    pub(crate) fn owns(&self, terminal: TerminalId) -> bool {
        let named = self.seat.as_ref().and_then(|seat| seat.known.terminal);
        self.terminal() == Some(terminal) || named == Some(terminal)
    }

    /// Si es un terminal que se abrirá en cuanto se pinte con sitio.
    pub(crate) fn is_unopened(&self) -> bool {
        self.seat.is_none() && self.program.is_none()
    }

    /// Si hay algo seleccionado en su pantalla, y se puede leer. El texto lo da el núcleo, y el
    /// terminal de una sesión que se ha parado está cerrado.
    pub(crate) fn can_copy(&self, cx: &App) -> bool {
        let is_open = self
            .seat
            .as_ref()
            .is_none_or(|seat| seat.known.terminal.is_some());
        let program = self.program.as_ref().filter(|_| is_open);
        program.is_some_and(|program| program.view.read(cx).has_selection())
    }

    /// Si hay un programa en marcha, o abriéndose.
    pub(crate) fn is_running(&self) -> bool {
        if let Some(seat) = &self.seat {
            return seat.known.is_alive;
        }
        let program = self.program.as_ref();
        program.is_some_and(|program| program.end.is_none())
    }

    /// La vista y dónde se pintó, para verla irse cuando se cierre el panel. No retiene nada
    /// más: su terminal se cierra igual, y a la vista no le llega ya nada de él.
    pub(crate) fn last_seen(&self) -> Option<(Entity<TerminalView>, Bounds<Pixels>)> {
        let program = self.program.as_ref()?;
        Some((program.view.clone(), self.place.get()))
    }

    /// Dónde está el programa, si es una carpeta en la que se puede abrir otro. La de una
    /// sesión es la suya, y no la que diga su agente.
    pub(crate) fn folder(&self) -> Option<Folder> {
        if let Some(seat) = &self.seat {
            return seat.known.folder.clone().map(Folder::chosen);
        }
        self.folder.clone().filter(|folder| folder.path.is_some())
    }

    /// A quién hay que darle el foco: a la vista, que es la que lleva las teclas al
    /// programa y, cuando ha acabado, la que sabe copiar lo que queda. Si todavía no hay,
    /// al panel, que se lo pasa en cuanto la hay.
    pub(crate) fn target(&self, cx: &App) -> FocusHandle {
        let view = self.program.as_ref().map(|program| &program.view);
        view.map_or_else(|| self.focus.clone(), |view| view.focus_handle(cx))
    }

    /// Ya sabe lo que mide: abre el terminal con ese tamaño.
    ///
    /// La vista se pone sin esperar a que esté abierto, en blanco. Lo que se teclee
    /// mientras tanto no se pierde: el núcleo lo guarda para cuando lo esté.
    fn measured(&mut self, area: Size<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let font = &self.settings.font;
        if let Some((size, cell_px)) = grid::measure(area, font, window, cx) {
            // Se está pintando: ni la vista ni el foco se pueden cambiar ahora.
            cx.defer_in(window, move |panel, window, cx| {
                // Si se ha pintado dos veces antes de llegar aquí, ya está.
                if panel.program.is_some() {
                    return;
                }
                let terminal = panel.core.new_terminal_id();
                let cwd = panel.folder().and_then(|folder| folder.path);
                (panel.send)(Command::Open(OpenTerminal {
                    terminal,
                    size,
                    cell_px,
                    cwd: cwd.clone(),
                    shell: None,
                }));
                panel.put_view(terminal, Frame::blank(size), window, cx);
                if let Some(program) = &mut panel.program {
                    program.cwd = cwd;
                }
            });
        }
    }

    /// Pone la vista de `terminal`, en lugar de la que hubiera. Si el foco lo tenía ella, o el
    /// panel, se lo queda la nueva.
    fn put_view(
        &mut self,
        terminal: TerminalId,
        screen: Frame,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let had_focus = self.target(cx).is_focused(window) || self.focus.is_focused(window);
        let (core, settings) = (Arc::clone(&self.core), &self.settings);
        let view = cx.new(|cx| TerminalView::new(terminal, screen, core, settings, window, cx));
        if had_focus {
            view.focus_handle(cx).focus(window, cx);
        }
        self.program = Some(Program {
            terminal,
            view,
            cwd: None,
            opened: None,
            typed: false,
            failure: None,
            end: None,
        });
        cx.notify();
    }

    /// Está abierto, y se ve así. Llega otra vez si [`Shell`](crate::Shell) se vuelve a
    /// suscribir y, en una sesión, cada vez que se vuelve a ver.
    pub(crate) fn opened(
        &mut self,
        terminal: TerminalId,
        screen: Frame,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.seat.is_some() {
            return self.opened_session(terminal, screen, window, cx);
        }
        let now = cx.background_executor().now();
        let Some(program) = &mut self.program else {
            return;
        };
        program.opened.get_or_insert(now);
        // Viene entera, así que siempre se puede poner.
        _ = (program.view).update(cx, |view, cx| view.set_screen(screen, cx));
        self.follow_title(cx);
    }

    /// Lo que ha pasado en el terminal. Con un error, la pantalla ya no es la que tiene el
    /// núcleo y hay que volver a pedírsela.
    pub(crate) fn updated(
        &mut self,
        update: TermUpdate,
        cx: &mut Context<Self>,
    ) -> Result<(), FrameError> {
        let Some(program) = &mut self.program else {
            return Ok(());
        };
        if self.seat.is_some() {
            // Ni la carpeta que diga el agente, ni cómo ha acabado: eso lo dice la foto.
            return (program.view).update(cx, |view, cx| view.apply(update, cx));
        }
        for event in &update.events {
            if let TermEvent::Cwd(text) = event
                && let Some(folder) = Folder::parse(text)
            {
                self.folder = Some(folder);
            }
        }
        if update.failure.is_some() {
            program.failure.clone_from(&update.failure);
        }
        let ended = (update.exit)
            .or_else(|| update.ended.then_some(ProgramExit::Unknown))
            .map(|exit| match program.failure.take() {
                Some(reason) => End::Broken(reason),
                None => End::Exited(exit),
            });
        let applied = (program.view).update(cx, |view, cx| view.apply(update, cx));
        if let Some(end) = ended {
            self.finish(end, cx);
        }
        self.follow_title(cx);
        applied
    }

    /// El texto que pidió la vista para copiarlo.
    pub(crate) fn text_read(&mut self, span: TextSpan, text: String, cx: &mut Context<Self>) {
        if let Some(program) = &self.program {
            (program.view).update(cx, |view, cx| view.text_read(span, text, cx));
        }
    }

    /// Algo que se pidió de este terminal y no se ha podido hacer. Devuelve si se
    /// encarga el panel de decirlo.
    pub(crate) fn failed(&mut self, error: &Error, cx: &mut Context<Self>) -> bool {
        let Some(program) = &self.program else {
            return false;
        };
        if self.seat.is_some() {
            // Lo demás de una sesión lo dice la foto, o un aviso.
            if let Request::ReadText(_) = error.request {
                program.view.update(cx, |view, _| view.read_failed());
            }
            return false;
        }
        let end = match error.request {
            // Puede ser por la carpeta, que es de otro equipo o ya no está. Sin ella se
            // abre en la del usuario, y si tampoco, es por otra cosa.
            Request::Open(_) if program.cwd.is_some() => {
                self.folder = None;
                self.restart(cx);
                return true;
            }
            Request::Open(_) => End::Refused(error.detail.clone()),
            Request::Watch(_) => End::Unseen(error.detail.clone()),
            Request::ReadText(_) => {
                program.view.update(cx, |view, _| view.read_failed());
                return false;
            }
            _ => return false,
        };
        // Que la vista no se quede con las teclas, que no van a ningún sitio.
        let ended = TermUpdate {
            ended: true,
            ..TermUpdate::default()
        };
        // No lleva fotograma, que es lo único que puede fallar.
        _ = (program.view).update(cx, |view, cx| view.apply(ended, cx));
        self.finish(end, cx);
        true
    }

    /// Apunta cómo ha acabado. Vale la primera vez que se dice.
    fn finish(&mut self, end: End, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let Some(program) = self
            .program
            .as_mut()
            .filter(|program| program.end.is_none())
        else {
            return;
        };
        let lasted = program.opened.map(|opened| now.duration_since(opened));
        if end.is_fine() && lasted.is_some_and(|lasted| lasted >= SETTLED) {
            let typed = program.typed;
            cx.emit(Finished { typed });
        }
        program.end = Some(end);
        cx.notify();
    }

    /// Suelta el terminal que hay y abre otro en su sitio, en la misma carpeta. Si su vista
    /// tenía el foco, [`Shell`](crate::Shell) ve que se ha perdido y se lo devuelve al panel.
    pub(crate) fn restart(&mut self, cx: &mut Context<Self>) {
        self.close_program();
        self.program = None;
        self.follow_title(cx);
        // Abre el nuevo cuando se pinte, que sin el aviso debajo mide otra cosa.
        cx.notify();
    }

    /// El de una sesión no se cierra con su panel: ella sigue.
    fn close_program(&self) {
        if let Some(terminal) = self.terminal().filter(|_| self.seat.is_none()) {
            (self.send)(Command::Close { terminal });
        }
    }

    /// Con el programa acabado, Intro abre otro. Uno por pulsación: si también se muere
    /// nada más nacer, dejar la tecla apretada no los abre en bucle.
    ///
    /// En una sesión acabada no hace nada: relanzar un agente se pide a propósito.
    fn on_key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let ended = (self.program.as_ref()).is_some_and(|program| program.end.is_some());
        let key = &event.keystroke;
        if ended && !event.is_held && key.key == "enter" && !key.modifiers.modified() {
            cx.stop_propagation();
            self.restart(cx);
        }
    }

    /// El título que toca: el que pone el programa; si no, la carpeta; y si no, el shell. El de
    /// una sesión es su nombre, y nunca el que ponga el agente.
    fn wanted_title(&self, cx: &App) -> SharedString {
        if let Some(seat) = &self.seat {
            return seat.title();
        }
        let program = self.program.as_ref();
        let program = program.map(|program| given(&program.view.read(cx).frame().title));
        let folder = self.folder.as_ref().map(|folder| folder.name.as_str());
        let named = program.filter(|title| !title.is_empty()).or(folder);
        named
            .map(|title| title.to_owned().into())
            .or_else(|| self.shell.clone())
            .unwrap_or_else(|| "Terminal".into())
    }

    /// Pone al día el título, y no más de una vez cada poco: un programa puede cambiarlo
    /// muchas veces por segundo, y la barra de pestañas daría saltos. El que se enseña es
    /// siempre el último, y uno que va y vuelve no se ve.
    fn follow_title(&mut self, cx: &mut Context<Self>) {
        if self.title_pause.is_some() || self.wanted_title(cx) == self.tab.read(cx).title {
            return;
        }
        let pause = cx.background_executor().timer(motion::DURATION_SLOW);
        self.title_pause = Some(cx.spawn(async move |this, cx| {
            pause.await;
            // Si el panel ya no está, no hay título que cambiar.
            _ = this.update(cx, |panel, cx| {
                panel.title_pause = None;
                panel.set_title(cx);
            });
        }));
    }

    fn set_title(&mut self, cx: &mut Context<Self>) {
        let tab = Tab {
            title: self.wanted_title(cx),
            session: self.seat.as_ref().map(Seat::tab),
        };
        self.tab.update(cx, |shown, cx| {
            if *shown != tab {
                *shown = tab;
                cx.notify();
            }
        });
    }

    /// Lo que se dice de su sesión en la pestaña y en el marco, si es de una.
    pub(crate) fn session_tab(&self, cx: &App) -> Option<SessionTab> {
        self.tab.read(cx).session.clone()
    }

    /// Cómo ha acabado, en una tira debajo de lo último que se veía.
    ///
    /// Es una propuesta que falta que vea el usuario (nota 0013). El texto va entero,
    /// aunque ocupe varias líneas: es lo que hay que leer para arreglarlo.
    fn strip(program: &Program, end: &End, cx: &App) -> AnyElement {
        let theme = Theme::of(cx);
        let (icon, color) = if end.is_fine() {
            (IconName::Info, theme.text.secondary)
        } else {
            (IconName::CircleX, theme.status.error)
        };
        let strip = notice::strip(cx)
            .debug_selector(|| "ended".to_owned())
            .min_h(sizes::STATUS_BAR_HEIGHT)
            .px(sizes::ROW_PADDING_X)
            .child(notice::mark(icon, color))
            .child(
                notice::spoken("end", Role::Status, end.text())
                    .flex_1()
                    .min_w_0(),
            );
        notice::arrive(strip, ("ended", program.terminal.get())).into_any_element()
    }
}

/// Lo que un programa ha puesto de verdad en el título, sin lo que añade Windows: cada vez
/// que acaba uno de consola, el título vuelve a ser la ruta entera del shell, y `cmd` le
/// pone detrás la orden que ejecuta. Con permisos de administrador, esa ruta lleva delante
/// «Administrador: », en el idioma de Windows.
fn given(title: &str) -> &str {
    let title = title.trim();
    let is_path = |text: &str| {
        matches!(
            text.as_bytes(),
            [b'a'..=b'z' | b'A'..=b'Z', b':', b'\\', ..]
        )
    };
    let after_word = title.split_once(": ").map(|(_, rest)| rest.trim_start());
    let mut candidates = [Some(title), after_word].into_iter().flatten();
    let Some(path) = candidates.find(|text| is_path(text)) else {
        return title;
    };
    let end = path.to_ascii_lowercase().find(".exe");
    match end.map(|end| &path[end + ".exe".len()..]) {
        Some("") => "",
        Some(rest) => rest.strip_prefix(" - ").map_or(title, str::trim),
        None => title,
    }
}

impl Panel for TerminalPanel {
    fn title(&self, cx: &App) -> SharedString {
        self.tab.read(cx).title.clone()
    }
}

impl Focusable for TerminalPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for TerminalPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let panel = div()
            .flex()
            .flex_col()
            .size_full()
            .track_focus(&self.focus)
            .bg(Theme::of(cx).terminal.background)
            // La vista se las queda, así que hay que mirarlas antes. Una repetición puede ser
            // del Intro que lo ha vuelto a abrir.
            .capture_key_down(cx.listener(|panel, event: &KeyDownEvent, _, _| {
                if let Some(program) = panel.program.as_mut().filter(|_| !event.is_held) {
                    program.typed = true;
                }
            }))
            .on_key_down(cx.listener(Self::on_key_down));
        let is_over = self.seat.as_ref().is_some_and(|seat| !seat.known.is_alive);
        let panel = panel.when(is_over, |panel| {
            panel.key_context(keys::ENDED_SESSION_CONTEXT)
        });
        let Some(program) = &self.program else {
            if self.seat.is_some() {
                return panel.children(self.session_center(cx));
            }
            let this = cx.entity();
            let measure = canvas(
                move |bounds, window, cx| {
                    this.update(cx, |panel, cx| panel.measured(bounds.size, window, cx));
                },
                |_, _, _, _| {},
            );
            return panel.child(measure.size_full());
        };
        let end = program.end.as_ref();
        let place = Rc::clone(&self.place);
        let view = div()
            .flex_1()
            .min_h_0()
            .child(program.view.clone())
            .on_children_prepainted(move |bounds, _, _| {
                place.set(bounds.first().copied().unwrap_or_default());
            });
        panel
            .child(view)
            .children(end.map(|end| Self::strip(program, end, cx)))
            .children(self.session_strip(cx))
    }
}
