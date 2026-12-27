//! El panel de una sesión: lo que dice de ella además de su pantalla, y lo que se le puede
//! pedir.
//!
//! Es un [`TerminalPanel`] que no abre ni cierra nada: enseña el terminal que diga la foto del
//! núcleo, que es otro cada vez que se vuelve a lanzar el agente. Todo lo que sabe de la sesión
//! sale de esa foto, por un solo sitio: [`known`].

use std::path::PathBuf;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, ClickEvent, Context, Div, EventEmitter, InteractiveElement as _,
    IntoElement as _, ParentElement as _, Role, SharedString, Styled as _, Window, div,
};
use gpui_component::button::Button;
use gpui_component::{IconName, Sizable as _};
use tg_core::TermUpdate;
use tg_core::session::{Access, Phase, SessionInfo, Sessions, Stopped};
use tg_types::{SessionId, SessionState, TerminalId};
use tg_ui::{SessionStatus, Theme, motion, sizes};
use tg_vt::Frame;

use super::{SessionTab, TerminalPanel};
use crate::actions::OpenPalette;
use crate::movement::Passage;
use crate::notice::{self, capitalized};
use crate::{keys, palette};

#[cfg(test)]
mod tests;

/// Lo que se puede pedir de la sesión de un panel, desde un botón o desde la paleta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Wish {
    /// Lanzar otra vez su agente, con la conversación que tenía.
    Resume,
    /// Lanzarlo con otra.
    StartOver,
    /// Parar el agente.
    Stop,
    /// Apartar la sesión.
    Archive,
    /// Quitar el panel. La sesión, si la hay, sigue como esté.
    ClosePanel,
}

impl Wish {
    /// Si la foto deja hacerlo ahora.
    pub(crate) fn is_allowed(self, info: &SessionInfo) -> bool {
        match self {
            Self::Resume | Self::StartOver => info.can.resume,
            Self::Stop => info.can.stop,
            Self::Archive => info.can.archive,
            Self::ClosePanel => true,
        }
    }

    /// Lo que pone su botón.
    fn label(self) -> &'static str {
        match self {
            Self::Resume => "Reanudar",
            Self::StartOver => "Empezar otra",
            Self::Stop => "Parar",
            Self::Archive => "Archivar",
            Self::ClosePanel => "Cerrar el panel",
        }
    }

    /// Lo que hay que saber antes de pulsarlo. Sale al pasar el ratón, y lo lee un lector de
    /// pantalla.
    fn warning(self) -> Option<&'static str> {
        (self == Self::StartOver).then_some(
            "Empieza de cero. La conversación de ahora ya no se podrá reanudar desde aquí",
        )
    }

    /// Cómo lo encuentra un test.
    fn name(self) -> &'static str {
        match self {
            Self::Resume => "wish-resume",
            Self::StartOver => "wish-start-over",
            Self::Stop => "wish-stop",
            Self::Archive => "wish-archive",
            Self::ClosePanel => "wish-close-panel",
        }
    }
}

impl EventEmitter<Wish> for TerminalPanel {}

/// Lo que el panel dice de su sesión además de su pantalla.
#[derive(Debug, Clone, PartialEq)]
struct Note {
    says: Says,
    offers: Vec<Wish>,
}

#[derive(Debug, Clone, PartialEq)]
enum Says {
    /// Un estado, con su icono.
    State(SessionState),
    Text(SharedString),
    /// Algo que ha ido mal.
    Problem(SharedString),
}

/// Lo que se sabe de una sesión, y lo que su panel dice de ella.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Known {
    /// Cómo la llamó el usuario.
    name: Option<SharedString>,
    /// Cómo se llama su agente.
    agent: Option<SharedString>,
    /// Si necesita respuesta.
    waits: bool,
    /// Dónde trabaja su agente.
    pub(super) folder: Option<PathBuf>,
    /// Su terminal, también con el agente ya acabado.
    pub(super) terminal: Option<TerminalId>,
    /// Si hay a quién escribir.
    pub(super) is_alive: bool,
    note: Option<Note>,
}

/// Lo que dice la foto de la sesión `id`. Con `is_asked`, se acaba de pedir y todavía no ha
/// salido en ninguna.
fn known(photo: Option<&Sessions>, id: SessionId, is_asked: bool) -> Known {
    let text = |text: &'static str, offers: &[Wish]| Note {
        says: Says::Text(text.into()),
        offers: offers.to_vec(),
    };
    let Some(photo) = photo else {
        return Known::default();
    };
    let Some(info) = photo.get(id) else {
        let note = match (photo.access, &photo.problem) {
            _ if is_asked => None,
            (Access::Loading, None) => Some(text("Leyendo las sesiones guardadas", &[])),
            (Access::Loading, Some(problem)) => Some(Note {
                says: Says::Problem(capitalized(&problem.to_string()).into()),
                offers: Vec::new(),
            }),
            (Access::Own | Access::OtherApp, _) => {
                Some(text("Esta sesión ya no existe", &[Wish::ClosePanel]))
            }
        };
        return Known {
            note,
            ..Known::default()
        };
    };
    let ended = |says| Note {
        says,
        // Empezar otra va la última: deja atrás la conversación, y no puede quedar pegada a
        // reanudar.
        offers: vec![Wish::Resume, Wish::Archive, Wish::StartOver],
    };
    let mut note = match &info.phase {
        _ if photo.access == Access::OtherApp => Some(text(
            "La tiene otra ventana de Termigod, y aquí no se puede usar",
            &[],
        )),
        Phase::Creating => Some(text("Preparando su carpeta", &[Wish::Stop])),
        Phase::Starting => Some(Note {
            says: Says::Text(format!("Lanzando {}", info.agent_name).into()),
            offers: vec![Wish::Stop],
        }),
        Phase::Stopped(Stopped::Interrupted) => Some(text(
            "Termigod murió mientras hacía su carpeta. Se quita desde la barra de sesiones",
            &[Wish::ClosePanel],
        )),
        Phase::Stopped(Stopped::Failed(why)) => {
            Some(ended(Says::Problem(capitalized(&why.to_string()).into())))
        }
        phase @ (Phase::Stopped(Stopped::Closed) | Phase::Agent(SessionState::Ended { .. })) => {
            Some(ended(Says::State(phase.state())))
        }
        Phase::Agent(_) => None,
    };
    if let Some(note) = &mut note {
        note.offers.retain(|wish| wish.is_allowed(info));
    }
    let is_ended = matches!(info.phase, Phase::Agent(SessionState::Ended { .. }));
    let is_alive = matches!(info.phase, Phase::Agent(_)) && !is_ended && info.terminal.is_some();
    Known {
        name: Some(clean(&info.name)),
        agent: Some(info.agent_name.clone().into()),
        waits: photo.waiting.contains(&id),
        folder: info.folder.clone(),
        terminal: info.terminal,
        is_alive,
        note,
    }
}

/// El nombre de una sesión, sin lo que cambia el sentido de la escritura o de línea: lo de
/// detrás, en una pestaña o en una pregunta, se leería al revés. Los caracteres de control ya
/// los quita el núcleo.
pub(crate) fn clean(name: &str) -> SharedString {
    let is_mark = |c: char| {
        matches!(
            c,
            '\u{61C}' | '\u{200E}' | '\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
        )
    };
    let name: String = name.chars().filter(|c| !is_mark(*c)).collect();
    match name.trim() {
        "" => "Sesión".into(),
        name => name.to_owned().into(),
    }
}

/// La sesión de un panel, y por dónde va lo que se ve de ella.
pub(super) struct Seat {
    id: SessionId,
    /// Se acaba de pedir y no ha salido todavía en ninguna foto.
    is_asked: bool,
    pub(super) known: Known,
    /// Si se ve, según lo que se le ha dicho al núcleo.
    is_shown: bool,
    /// Si la vista enseña lo de ahora: desde la última vez que se tapó ha llegado su pantalla
    /// entera. De una tapada el núcleo no cuenta nada.
    is_current: bool,
    /// Cuántas veces ha cambiado lo que dice: cada una entra con su animación.
    notes: usize,
    ring: Option<Passage>,
}

impl Seat {
    pub(super) fn new(id: SessionId) -> Self {
        Self {
            id,
            is_asked: false,
            known: Known::default(),
            is_shown: false,
            is_current: false,
            notes: 0,
            ring: None,
        }
    }

    pub(super) fn tab(&self) -> SessionTab {
        SessionTab {
            agent: self.known.agent.clone(),
            waits: self.known.waits,
            ring: self.ring,
        }
    }

    pub(super) fn title(&self) -> SharedString {
        let name = self.known.name.clone();
        name.unwrap_or_else(|| "Sesión".into())
    }
}

impl TerminalPanel {
    /// Qué sesión enseña, si es de una.
    pub(crate) fn session(&self) -> Option<SessionId> {
        self.seat.as_ref().map(|seat| seat.id)
    }

    /// Su sesión se acaba de pedir: que no salga en la foto no es que ya no exista. Con
    /// `false`, ha pasado el rato en el que tenía que salir.
    pub(crate) fn set_asked(
        &mut self,
        is_asked: bool,
        photo: Option<&Sessions>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(seat) = &mut self.seat {
            seat.is_asked = is_asked;
            self.follow(photo, window, cx);
        }
    }

    /// La sesión, si se acaba de pedir y no ha salido en ninguna foto.
    pub(crate) fn asked(&self) -> Option<SessionId> {
        let seat = self.seat.as_ref().filter(|seat| seat.is_asked);
        seat.map(|seat| seat.id)
    }

    /// Si se ve ahora, según lo que se le ha dicho al núcleo. Al volver a verse llega su
    /// pantalla entera, y hasta entonces la que hay es de antes de taparse. La de un terminal
    /// que ya está cerrado es la última que hubo, se tape o no.
    pub(crate) fn set_shown(&mut self, is_shown: bool) {
        if let Some(seat) = &mut self.seat {
            seat.is_shown = is_shown;
            seat.is_current &= is_shown || seat.known.terminal.is_none();
        }
    }

    /// El anillo que tiene que llevar, si lleva alguno. No repinta el terminal.
    pub(crate) fn set_ring(&mut self, ring: Option<Passage>, cx: &mut Context<Self>) {
        if let Some(seat) = self.seat.as_mut().filter(|seat| seat.ring != ring) {
            seat.ring = ring;
            self.set_title(cx);
        }
    }

    /// Pone al día lo de su sesión. Solo se repinta si cambia algo de lo que enseña.
    pub(crate) fn follow(
        &mut self,
        photo: Option<&Sessions>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(seat) = &mut self.seat else {
            return;
        };
        let now = known(photo, seat.id, seat.is_asked);
        seat.is_asked &= now.name.is_none();
        let before = std::mem::replace(&mut seat.known, now);
        if before.note != seat.known.note {
            seat.notes += 1;
            cx.notify();
        }
        let (now, is_current) = (seat.known.terminal, seat.is_current);
        let old = self.program.as_ref().map(|program| program.terminal);
        match (old, now) {
            // Se ha vuelto a lanzar. La vista nueva no espera a su pantalla: lo que se teclee
            // desde ahora es para el agente nuevo.
            (Some(old), Some(new)) if old != new => {
                seat.is_current = false;
                let size = self.program.as_ref();
                let size = size.map(|program| program.view.read(cx).frame().size);
                if let Some(size) = size {
                    self.put_view(new, Frame::blank(size), window, cx);
                }
            }
            // Se ha parado mientras estaba tapada, y lo que se ve es de antes: su última
            // pantalla ya no la tiene nadie. Si la vista tenía el foco, [`Shell`](crate::Shell)
            // ve que se ha perdido y se lo devuelve al panel.
            (Some(_), None) if !is_current => {
                self.program = None;
                cx.notify();
            }
            _ => {}
        }
        self.stop_if_ended(cx);
        self.set_title(cx);
    }

    /// Su pantalla entera, que es la de ahora.
    pub(super) fn opened_session(
        &mut self,
        terminal: TerminalId,
        screen: Frame,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(seat) = &mut self.seat {
            // Una que se ha cruzado con taparla es de antes.
            seat.is_current = seat.is_shown;
        }
        match self.program.as_ref().filter(|one| one.terminal == terminal) {
            // Viene entera, así que siempre se puede poner.
            Some(program) => {
                _ = (program.view).update(cx, |view, cx| view.set_screen(screen, cx));
            }
            None => self.put_view(terminal, screen, window, cx),
        }
        self.stop_if_ended(cx);
    }

    /// Sin agente, la vista no se queda con las teclas ni con el cursor parpadeando. Lo dice la
    /// foto, que puede llegar antes que lo último que ha escrito: eso se pinta igual.
    fn stop_if_ended(&self, cx: &mut Context<Self>) {
        let is_alive = self.seat.as_ref().is_none_or(|seat| seat.known.is_alive);
        if let Some(program) = self.program.as_ref().filter(|_| !is_alive) {
            let ended = TermUpdate {
                ended: true,
                ..TermUpdate::default()
            };
            // No lleva fotograma, que es lo único que puede fallar.
            _ = (program.view).update(cx, |view, cx| view.apply(ended, cx));
        }
    }

    /// Lo que dice de su sesión, en una tira debajo de su pantalla.
    pub(super) fn session_strip(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let seat = self.seat.as_ref()?;
        let note = seat.known.note.as_ref()?;
        let strip = notice::strip(cx)
            .debug_selector(|| "session-strip".to_owned())
            .flex_wrap()
            .min_h(sizes::BAR_HEIGHT)
            .px(sizes::ROW_PADDING_X)
            .py_0p5()
            // Un texto largo se queda la línea entera, y los botones pasan a la de debajo.
            .child(Self::said(note, cx).flex_auto().max_w_full())
            .children(Self::hint(note, cx))
            .children(Self::buttons(note, cx));
        Some(notice::arrive(strip, ("session-note", seat.notes)).into_any_element())
    }

    /// Lo mismo, en medio del panel, cuando no hay pantalla que enseñar.
    pub(super) fn session_center(&self, cx: &Context<Self>) -> Option<Div> {
        let seat = self.seat.as_ref()?;
        let note = seat.known.note.as_ref()?;
        let theme = Theme::of(cx);
        let buttons = Self::buttons(note, cx);
        let inside = div()
            .debug_selector(|| "session-center".to_owned())
            .flex()
            .flex_col()
            .items_center()
            .gap_3()
            .max_w(palette::WIDTH)
            .text_size(sizes::TEXT.size)
            .line_height(sizes::TEXT.line_height)
            .text_color(theme.text.secondary)
            .child(Self::said(note, cx))
            .when(!buttons.is_empty(), |inside| {
                inside.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .justify_center()
                        .gap_2()
                        .children(buttons),
                )
            })
            .children(Self::hint(note, cx));
        Some(
            div()
                .flex()
                .flex_1()
                .min_h_0()
                .items_center()
                .justify_center()
                .p(sizes::PANEL_PADDING)
                .overflow_hidden()
                .child(inside),
        )
    }

    fn said(note: &Note, cx: &App) -> Div {
        let line = div().flex().items_center().gap_2().min_w_0();
        let text = |text: &SharedString| {
            notice::spoken("session-says", Role::Status, text.clone()).min_w_0()
        };
        match &note.says {
            Says::State(state) => line.child(SessionStatus::new("session-says", *state)),
            Says::Text(said) => line.child(text(said)),
            Says::Problem(said) => line
                .child(notice::mark(IconName::CircleX, Theme::of(cx).status.error))
                .child(text(said)),
        }
    }

    /// Los botones no van en el orden del tabulador, a propósito: con el agente muerto a mitad
    /// de una frase, Mayús+Tab e Intro archivarían la sesión. Con el teclado se llega por la
    /// paleta, y [`hint`](Self::hint) lo dice.
    fn buttons(note: &Note, cx: &Context<Self>) -> Vec<Button> {
        let buttons = note.offers.iter().map(|wish| {
            let wish = *wish;
            let button = Button::new(wish.name())
                .debug_selector(move || wish.name().to_owned())
                .label(wish.label())
                .small()
                .tab_stop(false)
                .on_click(cx.listener(move |_, event: &ClickEvent, _, cx| {
                    // Un doble clic en «Reanudar» acabaría en «Parar», que sale en su sitio.
                    if event.click_count() <= 1 {
                        cx.emit(wish);
                    }
                }));
            match wish.warning() {
                Some(warning) => button
                    .tooltip(warning)
                    .tooltip_show_delay(motion::DELAY_TOOLTIP),
                None => button,
            }
        });
        buttons.collect()
    }

    /// Cómo se hace todo eso sin ratón.
    fn hint(note: &Note, cx: &App) -> Option<Div> {
        let keys = keys::in_window(&OpenPalette, cx).filter(|_| !note.offers.is_empty())?;
        let text = format!("Con el teclado, {keys}");
        Some(
            div()
                .debug_selector(|| "session-hint".to_owned())
                .flex_none()
                .text_size(sizes::TEXT_SMALL.size)
                .line_height(sizes::TEXT_SMALL.line_height)
                .text_color(Theme::of(cx).text.secondary)
                .child(notice::spoken("session-hint", Role::Label, text)),
        )
    }
}
