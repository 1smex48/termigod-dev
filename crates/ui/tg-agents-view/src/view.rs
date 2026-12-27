//! La vista: lo que guarda, lo que hace con cada evento, el teclado y el foco.
//!
//! Hay dos sitios que no son el mismo: la sesión cuyo panel tiene el foco
//! ([`AgentsView::set_current`]), que la dice la ventana, y dónde está el teclado dentro de la
//! barra. Manda el segundo mientras el foco está aquí, y el primero en cuanto se va.

use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    App, ClickEvent, Context, Entity, FocusHandle, Focusable, KeyDownEvent, KeyUpEvent, Pixels,
    Point, ScrollStrategy, Subscription, Task, Window, point,
};
use gpui_component::VirtualListScrollHandle;
use gpui_component::menu::ShowContextMenu;
use tg_core::session::{Access, Can, FoundAgent, GitInfo, Sessions};
use tg_core::{Command, CoreHandle, Error, Event, Request, SessionCommand};
use tg_types::SessionId;
use tg_ui::{Fade, motion, sizes};

use crate::ask::{Act, Answer, Ask, Words};
use crate::menu::Menu;
use crate::rows::{Announcement, Fold, Folds, Keeper, Row, RowId, Rows, Screen};
use crate::untold::Untold;
use crate::when::Moment;

mod empty;
mod hint;
mod list;
mod render;
mod strips;
#[cfg(test)]
mod tests;

/// El margen de la lista, alrededor de las filas.
const LIST_PADDING: Pixels = sizes::SPACES[1];

type GoTo = Rc<dyn Fn(SessionId, &mut Window, &mut App)>;
type NewSession = Rc<dyn Fn(&mut Window, &mut App)>;

/// Lo que la barra pide a quien la monta. Se llama cuando ella ya no se está cambiando, así que
/// desde ahí se la puede leer y llamar.
#[derive(Clone)]
pub struct Outside {
    /// El usuario quiere ir a esa sesión. Puede ser la que ya se ve.
    pub go_to: GoTo,
    /// El usuario quiere crear una.
    pub new_session: NewSession,
}

/// La barra de sesiones de agentes.
///
/// Escucha al núcleo por su cuenta. Se hace una por ventana, y se guarda aunque no se vea.
pub struct AgentsView {
    send: Box<dyn Fn(Command)>,
    outside: Outside,
    moment: Box<dyn Fn() -> Moment>,
    /// Si hay un lector de pantalla escuchando.
    is_heard: fn(&Window) -> bool,
    photo: Arc<Sessions>,
    /// Se ha caído quien las lleva: no hay más fotos, y no se puede pedir nada.
    is_down: bool,
    rows: Rows,
    folds: Folds,
    /// La sesión cuyo panel tiene el foco.
    current: Option<SessionId>,
    /// La última que lo tuvo. Desde ella se cuenta cuál es la siguiente que espera: al venir
    /// aquí el foco, `current` se queda sin nada.
    last_current: Option<SessionId>,
    /// Dónde está el teclado.
    cursor: Option<RowId>,
    /// Una sesión que hay que dejar a la vista en cuanto esté en la foto.
    awaited: Option<SessionId>,
    /// La fila en la que se ha apretado Intro, mientras no se suelte.
    pressed: Option<RowId>,
    scroll: VirtualListScrollHandle,
    /// Las filas que se han hecho en el último fotograma.
    seen: Range<usize>,
    lights: Lights,
    hint: hint::Hint,
    announcement: Announcement,
    menu: Option<Menu>,
    ask: Ask,
    /// La pregunta que se ve: su número y el foco de cada respuesta.
    asked: Option<Asked>,
    /// De dónde vino el foco, si lo trajo el ratón: ahí vuelve.
    back: Option<FocusHandle>,
    agents: Option<Vec<FoundAgent>>,
    is_finding: bool,
    /// Lo que hay que contar de las que se han acabado de crear con el cuadro ya cerrado.
    untold: Entity<Untold>,
    focus: FocusHandle,
    buttons: Buttons,
    events: Option<Task<()>>,
    _subscriptions: [Subscription; 3],
    /// Cuántas veces se ha pintado, y cuántas filas se han hecho.
    #[cfg(test)]
    painted: [usize; 2],
}

/// El foco de cada botón que está siempre en el mismo sitio.
struct Buttons {
    waiting: FocusHandle,
    new: FocusHandle,
    /// El de la primera pantalla.
    start: FocusHandle,
    more: FocusHandle,
    find: FocusHandle,
    /// Los de lo que hay que contar.
    show: FocusHandle,
    hush: FocusHandle,
}

/// La pregunta que se ve.
struct Asked {
    number: u64,
    words: Words,
    focuses: Vec<FocusHandle>,
    /// Si ha cogido el foco al salir. Si no, solo avisa.
    took_focus: bool,
}

/// Lo que se enciende y se apaga en las filas.
#[derive(Default)]
struct Lights {
    /// La fila marcada en el último fotograma.
    marked: Option<RowId>,
    marks: HashMap<RowId, Fade>,
    hovers: HashMap<RowId, Fade>,
    /// La fila bajo el ratón.
    hovered: Option<RowId>,
    /// Si la barra tiene el foco.
    active: Fade,
}

impl AgentsView {
    /// Lo que pone su pestaña.
    pub const TITLE: &'static str = "Agentes";

    /// Escucha al núcleo, y le pide que empiece a llevar las sesiones.
    pub fn new(
        core: Arc<CoreHandle>,
        outside: Outside,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        // Se escucha antes de pedir nada.
        let events = core.subscribe();
        let mut view = Self::with_sender(move |command| core.send(command), outside, window, cx);
        let (this, window) = (cx.weak_entity(), window.window_handle());
        view.events = Some(tg_ui::listen(events, cx, move |event, cx| {
            // Los fotogramas de los terminales llegan aquí también, y no son nuestros.
            if concerns_us(&event) {
                // Con la ventana cerrada ya no hay nada que poner al día.
                _ = window.update(cx, |_, window, cx| {
                    this.update(cx, |view, cx| view.on_event(event, window, cx))
                });
            }
        }));
        view
    }

    /// Como [`new`](Self::new), sin núcleo: las órdenes van a `send` y los eventos se le dan a
    /// [`on_event`](Self::on_event).
    pub(crate) fn with_sender(
        send: impl Fn(Command) + 'static,
        outside: Outside,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        let untold = Untold::of(window, cx);
        let subscriptions = [
            cx.observe(&untold, |_, _, cx| cx.notify()),
            // No lo ha traído el ratón al abrir algo: no hay a dónde devolverlo.
            cx.on_focus(&focus, window, |view, _, _| view.back = None),
            // Un Intro que se suelta en otro sitio no es para aquí.
            cx.on_blur(&focus, window, |view, _, _| view.pressed = None),
        ];
        send(Command::Session(SessionCommand::Load));
        Self {
            send: Box::new(send),
            outside,
            moment: Box::new(Moment::now),
            is_heard: Window::is_a11y_active,
            photo: Arc::default(),
            is_down: false,
            rows: Rows::default(),
            folds: Folds::default(),
            current: None,
            last_current: None,
            cursor: None,
            awaited: None,
            pressed: None,
            scroll: VirtualListScrollHandle::new(),
            seen: 0..0,
            lights: Lights::default(),
            hint: hint::Hint::default(),
            announcement: Announcement::default(),
            menu: None,
            ask: Ask::default(),
            asked: None,
            back: None,
            agents: None,
            is_finding: false,
            untold,
            focus,
            buttons: Buttons {
                waiting: cx.focus_handle(),
                new: cx.focus_handle(),
                start: cx.focus_handle(),
                more: cx.focus_handle(),
                find: cx.focus_handle(),
                show: cx.focus_handle(),
                hush: cx.focus_handle(),
            },
            events: None,
            _subscriptions: subscriptions,
            #[cfg(test)]
            painted: [0; 2],
        }
    }

    /// La sesión cuyo panel tiene el foco: es la fila elegida, y se deja a la vista. `None` si no
    /// lo tiene ninguna, también cuando lo tiene la barra.
    pub fn set_current(&mut self, current: Option<SessionId>, cx: &mut Context<Self>) {
        if self.current == current {
            return;
        }
        self.current = current;
        if let Some(session) = current {
            self.last_current = current;
            self.cursor = Some(RowId::Session(session));
            self.awaited = current;
            self.show_awaited();
        }
        cx.notify();
    }

    /// Un evento del núcleo. Los que no son de las sesiones no cuentan.
    fn on_event(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            Event::Sessions(photo) => {
                self.is_down = false;
                self.on_photo(photo, window, cx);
            }
            Event::Agents(agents) => {
                self.is_finding = false;
                self.agents = Some(agents);
                if self.rows.screen == Screen::Empty {
                    cx.notify();
                }
            }
            Event::WouldLose { what, losses } => {
                self.ask.would_lose(what, losses, &self.photo);
                self.show_question(false, window, cx);
            }
            Event::Error(error) => self.on_error(&error, window, cx),
            Event::Lost(_) => {
                self.ask.lost();
                if self.is_finding {
                    self.send(SessionCommand::FindAgents);
                }
            }
            _ => {}
        }
    }

    fn on_error(&mut self, error: &Error, window: &mut Window, cx: &mut Context<Self>) {
        self.ask.failed(error, &self.photo);
        self.show_question(false, window, cx);
        if error.request == Request::LoadSessions {
            self.on_down(window, cx);
        }
    }

    /// Se ha caído quien las lleva. Las sesiones se siguen viendo, para poder ir a sus paneles
    /// antes de cerrar la app; lo que se sabía de ellas ya no vale, y no se ofrece nada.
    fn on_down(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.is_down = true;
        // No va a haber respuesta.
        self.is_finding = false;
        let mut photo = Sessions::clone(&self.photo);
        photo.access = Access::Loading;
        photo.waiting.clear();
        photo.leftovers.clear();
        for session in &mut photo.list {
            session.can = Can::default();
            // La rama no cambia sola; lo demás de git, sí.
            let branch = session.git.branch.take();
            session.git = GitInfo {
                branch,
                ..GitInfo::default()
            };
        }
        self.on_photo(Arc::new(photo), window, cx);
    }

    fn on_photo(&mut self, photo: Arc<Sessions>, window: &mut Window, cx: &mut Context<Self>) {
        let before = std::mem::replace(&mut self.photo, photo);
        self.ask.follow(&self.photo);
        self.show_question(false, window, cx);
        // Lo que ofrece el menú ha cambiado: se cierra, en vez de cambiar debajo del dedo.
        let offers = |photo: &Sessions, row: &RowId| match row {
            RowId::Session(id) => photo.get(*id).map(|session| session.can),
            RowId::Folder(path) => {
                let is_there = photo.leftovers.iter().any(|one| one.id.path == *path);
                is_there.then(Can::default)
            }
            RowId::Project(_) | RowId::Fold(_) => None,
        };
        if let Some(menu) = &self.menu
            && offers(&before, &menu.row) != offers(&self.photo, &menu.row)
        {
            self.close_menu(window, cx);
        }
        if self.photo.access != Access::Loading {
            let photo = Arc::clone(&self.photo);
            let is_there = move |session| photo.get(session).is_some();
            (self.untold).update(cx, |untold, cx| untold.retain(is_there, cx));
        }
        let is_announced = self.announcement.follow(&before, &self.photo);
        // Lo que no se ve en las filas también cuenta si alguien las oye, o si lo tiene abierto al lado.
        let is_heard = (self.is_heard)(window);
        if is_heard || self.hint.is_open() {
            let seen = self.rows.list.get(self.seen.clone()).unwrap_or_default();
            let is_changed = seen.iter().any(|row| match row {
                Row::Session(row) => before.get(row.id) != self.photo.get(row.id),
                _ => false,
            });
            if is_changed || is_heard && is_announced {
                cx.notify();
            }
        }
        self.arrange(window, cx);
    }

    fn keeper(&self) -> Keeper {
        if self.is_down {
            Keeper::Nobody
        } else {
            self.photo.access.into()
        }
    }

    /// Vuelve a hacer las filas, y repinta si se ve algo distinto.
    fn arrange(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let moment = (self.moment)();
        let rows = Rows::of(&self.photo, self.keeper(), self.folds, &moment);
        let is_same = rows.looks_like(&self.rows, &self.seen);
        let before = std::mem::replace(&mut self.rows, rows);
        if self.rows.sizes == before.sizes {
            // La lista no vuelve a sumar lo que miden.
            self.rows.sizes = Rc::clone(&before.sizes);
        } else {
            let down = -self.scroll.base_handle().offset().y;
            let down = self.rows.keep_still(&before, down);
            let offset = point(Pixels::ZERO, -down);
            self.scroll.base_handle().set_offset(offset);
            self.lights.forget(|id| self.rows.position(id).is_none());
        }
        // La del panel en el que se está, si la archivan, sigue siendo ella: la guarda lo plegado.
        let current = self.current.filter(|id| self.place_of(*id).is_some());
        if let Some(cursor) = &self.cursor
            && self.rows.position(cursor).is_none()
            && current.map(RowId::Session).as_ref() != Some(cursor)
            // Si nunca ha estado, es una sesión que todavía no ha llegado.
            && let Some(heir) = self.rows.heir(&before, cursor)
        {
            self.cursor = Some(heir);
        }
        self.show_awaited();
        if self.rows.screen == Screen::Empty && self.agents.is_none() && !self.is_finding {
            self.find_agents(cx);
        }
        self.settle_focus(window, cx);
        if !is_same {
            cx.notify();
        }
    }

    /// Deja a la vista la sesión que se espera, si ya está. Si está en algo plegado, eso.
    fn show_awaited(&mut self) {
        let Some(session) = self.awaited else { return };
        if let Some(index) = self
            .place_of(session)
            .and_then(|id| self.rows.position(&id))
        {
            self.awaited = None;
            self.scroll.scroll_to_item(index, ScrollStrategy::Top);
        }
    }

    /// La fila en la que está una sesión: la suya o, si está plegada, la que la guarda.
    fn place_of(&self, session: SessionId) -> Option<RowId> {
        let row = RowId::Session(session);
        if self.rows.position(&row).is_some() {
            return Some(row);
        }
        let info = self.photo.get(session)?;
        info.archived.then_some(RowId::Fold(Fold::Archived))
    }

    fn send(&self, command: SessionCommand) {
        (self.send)(Command::Session(command));
    }

    fn find_agents(&mut self, cx: &mut Context<Self>) {
        self.is_finding = true;
        self.send(SessionCommand::FindAgents);
        cx.notify();
    }

    fn go_to(&self, session: SessionId, window: &mut Window, cx: &mut Context<Self>) {
        let go_to = Rc::clone(&self.outside.go_to);
        window.defer(cx, move |window, cx| go_to(session, window, cx));
    }

    fn new_session(&self, click: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        // Con uno doble se pediría dos veces.
        if click.click_count() <= 1 {
            let new_session = Rc::clone(&self.outside.new_session);
            window.defer(cx, move |window, cx| new_session(window, cx));
        }
    }

    /// Va a la siguiente que espera respuesta, contando desde la última en la que se ha estado.
    fn go_to_waiting(&self, window: &mut Window, cx: &mut Context<Self>) {
        let next = self.photo.next_waiting(self.last_current);
        // Si solo espera la última, a esa.
        if let Some(session) = next.or(self.photo.waiting.first().copied()) {
            self.go_to(session, window, cx);
        }
    }
}

/// Las filas: cuál está elegida, y qué hace cada una.
impl AgentsView {
    /// Dónde está el teclado. Si no ha estado en ninguna, en la primera.
    fn cursor(&self) -> Option<RowId> {
        let cursor = self.cursor.as_ref().and_then(|id| match id {
            // Puede estar archivada, y lo archivado, plegado.
            RowId::Session(session) => self.place_of(*session),
            _ => self.rows.position(id).map(|_| id.clone()),
        });
        cursor.or_else(|| {
            let mut rows = self.rows.list.iter();
            rows.find(|row| row.can_be_chosen()).map(Row::id)
        })
    }

    /// La fila que se marca, y si va con el color de lo que tiene el foco.
    fn marked(&self, window: &Window, cx: &App) -> (Option<RowId>, bool) {
        if !self.has_focus(window, cx) {
            let current = self.current.and_then(|session| self.place_of(session));
            return (current, false);
        }
        // Desde el contador o el «+» no se hace nada con la fila: se ve cuál es, y ya está.
        let mut own = [&self.focus, &self.buttons.more].into_iter();
        let is_active = self.menu.is_some()
            || own.any(|focus| focus.is_focused(window))
            || self.is_answering(window);
        (self.cursor(), is_active)
    }

    fn choose(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(row) = self.rows.list.get(index) {
            self.cursor = Some(row.id());
            // La primera lleva encima el nombre de su proyecto.
            let shown = if index == 1 { 0 } else { index };
            self.scroll.scroll_to_item(shown, ScrollStrategy::Top);
            cx.notify();
        }
    }

    /// Lo que hacen un clic y un Intro: ir a la sesión, desplegar, o enseñar lo que se le puede
    /// hacer a una carpeta.
    fn activate(
        &mut self,
        id: &RowId,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match id {
            RowId::Session(session) => self.go_to(*session, window, cx),
            RowId::Fold(fold) => {
                self.folds.toggle(*fold);
                self.cursor = Some(id.clone());
                self.arrange(window, cx);
                cx.notify();
            }
            RowId::Folder(_) => self.open_menu(id, at, window, cx),
            RowId::Project(_) => {}
        }
    }

    fn hover(&mut self, id: &RowId, is_over: bool, cx: &mut Context<Self>) {
        if is_over {
            self.lights.hovered = Some(id.clone());
        } else if self.lights.hovered.as_ref() == Some(id) {
            self.lights.hovered = None;
        }
        let light = self.lights.hovers.entry(id.clone()).or_default();
        light.turn(is_over, motion::DURATION_FAST, cx);
        cx.notify();
    }

    /// Dónde sale el menú de una fila si no lo pide el ratón: a su pie, sin salirse de la lista.
    fn foot_of(&self, id: &RowId) -> Point<Pixels> {
        let list = self.scroll.base_handle().bounds();
        let index = self.rows.position(id).unwrap_or_default();
        let height = self.rows.list.get(index).map(Row::height);
        let bottom = self.rows.top(index) + height.unwrap_or_default();
        let first = list.top() + LIST_PADDING + self.scroll.base_handle().offset().y;
        let bottom = first + bottom;
        let bottom = bottom.max(list.top()).min(list.bottom());
        point(list.left() + LIST_PADDING, bottom)
    }
}

/// Los menús y las preguntas.
impl AgentsView {
    pub(crate) fn open_menu(
        &mut self,
        id: &RowId,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let position = self.rows.position(id);
        let row = position.and_then(|index| self.rows.list.get(index));
        let Some(row) = row.filter(|row| row.has_menu()).cloned() else {
            return;
        };
        self.remember_focus(window, cx);
        self.pressed = None;
        self.cursor = Some(id.clone());
        self.menu = Some(Menu::open(&row, &self.photo, at, window, cx));
        cx.notify();
    }

    /// El menú se ha cerrado solo: porque se ha elegido algo, con Esc o con un clic fuera.
    pub(crate) fn on_menu_closed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = &self.menu else { return };
        // Lo elegido puede haber llevado el foco a otro sitio, y un clic fuera también.
        if menu.has_focus(window, cx) || window.focused(cx).is_none() {
            self.close_menu(window, cx);
        } else {
            self.menu = None;
            cx.notify();
        }
    }

    /// Cierra el menú y deja el foco donde toca.
    fn close_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let menu = self.menu.take();
        if menu.is_some_and(|menu| menu.has_focus(window, cx)) || window.focused(cx).is_none() {
            self.give_back_focus(window, cx);
        }
        cx.notify();
    }

    /// Se ha elegido algo en el menú de una sesión.
    pub(crate) fn act(
        &mut self,
        act: Act,
        session: SessionId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.ask.choose(act, session, &self.photo) {
            Some(command) => self.send(command),
            None => self.show_question(true, window, cx),
        }
    }

    /// Se ha elegido quitar una carpeta sin sesión.
    pub(crate) fn remove_folder(
        &mut self,
        row: &RowId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut leftovers = self.photo.leftovers.iter();
        let folder = leftovers.find(|one| RowId::Folder(one.id.path.clone()) == *row);
        if let Some(folder) = folder {
            self.ask.choose_folder(folder.id.clone(), &self.photo);
            self.show_question(true, window, cx);
        }
    }

    /// Una respuesta, con el ratón o con el teclado.
    fn on_answer(
        &mut self,
        number: u64,
        answer: Answer,
        click: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // El segundo clic de uno doble es para lo que hubiera ahí antes.
        if click.click_count() <= 1 {
            self.answer(number, answer, window, cx);
        }
    }

    fn answer(&mut self, number: u64, answer: Answer, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(command) = self.ask.answer(number, answer) {
            self.send(command);
        }
        if self.is_answering(window) {
            self.give_back_focus(window, cx);
        }
        self.show_question(false, window, cx);
    }

    /// Pone la pregunta que toca, si ha cambiado.
    ///
    /// Una que acaba de pedir el usuario (`is_wanted`) coge el foco, y empieza en «Cancelar».
    /// Una que llega sola, solo si la barra ya lo tenía: si no, se llevaría lo que se esté
    /// tecleando en un terminal.
    fn show_question(&mut self, is_wanted: bool, window: &mut Window, cx: &mut Context<Self>) {
        let words = self.ask.words(&self.photo);
        let open = self.ask.open().map(|open| open.number).zip(words);
        let is_same = match (&self.asked, &open) {
            (Some(asked), Some((number, _))) => asked.number == *number,
            (None, None) => true,
            _ => false,
        };
        let was_answering = self.is_answering(window);
        if is_same {
            if let Some((asked, (_, words))) = self.asked.as_mut().zip(open)
                && asked.words != words
            {
                asked.words = words;
                cx.notify();
            }
        } else {
            let takes_focus =
                is_wanted || was_answering || self.menu.is_none() && self.has_focus(window, cx);
            self.asked = open.map(|(number, words)| Asked {
                number,
                focuses: words.answers.iter().map(|_| cx.focus_handle()).collect(),
                words,
                took_focus: takes_focus,
            });
            cx.notify();
        }
        match &self.asked {
            Some(asked) if is_wanted || !is_same && asked.took_focus => {
                self.remember_focus(window, cx);
                if let Some(cancel) = self.asked.as_ref().and_then(|asked| asked.focuses.last()) {
                    cancel.focus(window, cx);
                }
                // La lista se queda más baja, y la fila de la que se habla puede dejar de verse.
                if let Some(index) = self.cursor().and_then(|id| self.rows.position(&id)) {
                    self.scroll.scroll_to_item(index, ScrollStrategy::Top);
                }
            }
            // La que tenía el foco se ha quitado sola. Aquí, y no donde estuviera antes: un Intro
            // que iba para «Cancelar» no puede acabar en un agente.
            None if was_answering => self.focus.focus(window, cx),
            _ => {}
        }
    }

    fn is_answering(&self, window: &Window) -> bool {
        let focuses = self.asked.iter().flat_map(|asked| &asked.focuses);
        let mut focuses = focuses.into_iter();
        focuses.any(|focus| focus.is_focused(window))
    }
}

/// El foco y el teclado.
impl AgentsView {
    /// Por dónde pasa el tabulador, en orden.
    fn stops(&self, cx: &App) -> Vec<&FocusHandle> {
        let Buttons {
            waiting,
            new,
            start,
            more,
            find,
            show,
            hush,
        } = &self.buttons;
        let mut stops = Vec::new();
        match self.rows.screen {
            Screen::Empty => {
                // Aquí el foco de la barra es el de su botón, si se puede pulsar.
                stops.push(if self.can_start() { start } else { &self.focus });
                if !self.is_finding {
                    stops.push(find);
                }
            }
            Screen::Loading => stops.push(&self.focus),
            Screen::List => {
                stops.push(&self.focus);
                if self.rows.waiting > 0 {
                    stops.push(waiting);
                }
                if self.rows.can_create {
                    stops.push(new);
                }
                let cursor = self.cursor().and_then(|id| self.rows.position(&id));
                let row = cursor.and_then(|index| self.rows.list.get(index));
                if row.is_some_and(Row::has_menu) {
                    stops.push(more);
                }
            }
        }
        match &self.asked {
            Some(asked) => stops.extend(&asked.focuses),
            // Con una pregunta abierta no se ve.
            None if self.untold.read(cx).first().is_some() => stops.extend([show, hush]),
            None => {}
        }
        stops
    }

    /// Si desde la primera pantalla se puede crear una: hay con qué, o todavía no se sabe.
    fn can_start(&self) -> bool {
        let agents = self.agents.as_ref();
        let has_agents = agents.is_none_or(|agents| agents.iter().any(|one| one.found.is_ok()));
        self.rows.can_create && has_agents
    }

    /// Si el foco está en la barra o en algo suyo. Se mira uno a uno, y no por dónde cuelga cada
    /// cosa: lo que se acaba de abrir todavía no se ha pintado, y GPUI no sabe que está dentro.
    fn has_focus(&self, window: &Window, cx: &App) -> bool {
        let is_in_menu = (self.menu.as_ref()).is_some_and(|menu| menu.has_focus(window, cx));
        is_in_menu || self.focus.contains_focused(window, cx) || {
            let mut stops = self.stops(cx).into_iter();
            stops.any(|stop| stop.is_focused(window))
        }
    }

    /// Si el foco se ha quedado en algo de aquí que no está, lo lleva al principio. Se mira con
    /// cada foto y cada vez que se pinta: quien lo ponga en la barra no tiene por qué saber que en
    /// la primera pantalla le toca a su botón.
    fn settle_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Buttons {
            waiting,
            new,
            start,
            more,
            find,
            show,
            hush,
        } = &self.buttons;
        let own = [&self.focus, waiting, new, start, more, find, show, hush];
        let mut own = own.into_iter();
        let stops = self.stops(cx);
        if let Some(focused) = own.find(|focus| focus.is_focused(window))
            && !stops.contains(&focused)
            && let Some(first) = stops.first()
        {
            first.focus(window, cx);
        }
    }

    /// Apunta quién tiene el foco, si no es la barra, para devolvérselo.
    fn remember_focus(&mut self, window: &Window, cx: &App) {
        if !self.has_focus(window, cx) {
            self.back = window.focused(cx);
        }
    }

    /// Devuelve el foco a donde estaba, si es que lo ha traído el ratón. Con el teclado se queda
    /// en la barra: la tecla puede seguir apretada, y sus repeticiones irían a un terminal.
    fn give_back_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let back = self.back.take();
        let back =
            back.filter(|back| !window.last_input_was_keyboard() && back.is_rendered(window));
        back.as_ref().unwrap_or(&self.focus).focus(window, cx);
    }

    /// Pasa al siguiente sitio del tabulador, o al anterior, dando la vuelta.
    fn turn_stop(&self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let stops = self.stops(cx);
        let last = stops.len() - 1;
        let next = match stops.iter().position(|stop| stop.is_focused(window)) {
            None => 0,
            Some(at) if forward => (at + 1) % stops.len(),
            Some(0) => last,
            Some(at) => at - 1,
        };
        stops[next].focus(window, cx);
    }

    /// Antes que nadie: las repeticiones de Intro y del espacio no pulsan nada. Pueden ser las
    /// de la tecla con la que se ha elegido algo del menú.
    fn capture_key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if event.is_held && matches!(event.keystroke.key.as_str(), "enter" | "space") {
            cx.stop_propagation();
        }
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // Con otra tecla por medio ya no se sabe qué quería.
        self.pressed = None;
        let modifiers = event.keystroke.modifiers;
        let key = event.keystroke.key.as_str();
        let is_plain = !modifiers.modified();
        let is_shifted = modifiers.shift && modifiers.number_of_modifiers() == 1;
        match (key, &self.asked) {
            ("tab", _) if is_plain || is_shifted => self.turn_stop(is_plain, window, cx),
            ("escape", Some(asked)) if is_plain => {
                self.answer(asked.number, Answer::No, window, cx);
            }
            ("escape", None) if is_plain && self.hint.is_open() => self.close_hint(cx),
            // Lo demás es de las filas. Un botón deja pasar hasta aquí sus teclas.
            _ if is_plain && self.focus.is_focused(window) => {
                if !self.on_list_key(key, window, cx) {
                    return;
                }
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    /// Da si la tecla hace algo.
    fn on_list_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let cursor = self.cursor();
        let at = cursor.as_ref().and_then(|id| self.rows.position(id));
        let can = |index: &usize| self.rows.list[*index].can_be_chosen();
        let count = self.rows.list.len();
        let next = match key {
            "up" => at.and_then(|at| (0..at).rfind(can)),
            "down" => at.and_then(|at| (at + 1..count).find(can)),
            "home" => (0..count).find(can),
            "end" => (0..count).rfind(can),
            // Se hace al soltarla. Al apretarla, las repeticiones llegarían al panel al que se va,
            // y un agente que pide permiso las podría tomar por un sí.
            "enter" => {
                self.pressed = cursor;
                return true;
            }
            "menu" => {
                self.open_menu_here(window, cx);
                return true;
            }
            _ => return false,
        };
        if let Some(next) = next {
            self.choose(next, cx);
        }
        true
    }

    fn on_key_up(&mut self, event: &KeyUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key != "enter" {
            return;
        }
        let pressed = self.pressed.take();
        // Mientras estaba apretada puede haber llegado una foto en la que ya no está.
        if let Some(id) = pressed.filter(|id| self.cursor().as_ref() == Some(id))
            && self.focus.is_focused(window)
        {
            self.activate(&id, self.foot_of(&id), window, cx);
        }
    }

    /// El menú de la fila elegida, pedido con el teclado.
    fn open_menu_here(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.cursor() {
            self.open_menu(&id, self.foot_of(&id), window, cx);
        }
    }

    fn on_show_menu(&mut self, _: &ShowContextMenu, window: &mut Window, cx: &mut Context<Self>) {
        let own = [&self.focus, &self.buttons.more];
        if own.iter().any(|focus| focus.is_focused(window)) {
            self.open_menu_here(window, cx);
        }
    }
}

impl Lights {
    /// Pone al día la fila marcada, y olvida lo que ya se ha apagado.
    fn follow(&mut self, marked: Option<&RowId>, is_active: bool, cx: &App) {
        self.active.turn(is_active, motion::DURATION_FAST, cx);
        if self.marked.as_ref() != marked {
            for (id, is_on) in [(self.marked.as_ref(), false), (marked, true)] {
                if let Some(id) = id {
                    let mark = self.marks.entry(id.clone()).or_default();
                    mark.turn(is_on, motion::DURATION_NORMAL, cx);
                }
            }
            self.marked = marked.cloned();
        }
        self.marks.retain(|_, light| !light.is_over(cx));
        self.hovers.retain(|_, light| !light.is_over(cx));
    }

    /// Lo encendido que está todo en una fila, de 0 a 1: la marca, el ratón y el foco.
    fn of(&self, id: &RowId, window: &Window, cx: &App) -> [f32; 3] {
        let step = |light: Option<&Fade>| light.map_or(0., |light| light.step(window, cx));
        [
            step(self.marks.get(id)),
            step(self.hovers.get(id)),
            self.active.step(window, cx),
        ]
    }

    /// De las filas que ya no están no va a llegar nada: ni que el ratón se ha ido.
    fn forget(&mut self, is_gone: impl Fn(&RowId) -> bool) {
        for lights in [&mut self.marks, &mut self.hovers] {
            lights.retain(|id, _| !is_gone(id));
        }
        self.hovered.take_if(|id| is_gone(id));
        self.marked.take_if(|id| is_gone(id));
    }

    fn is_marked(&self, id: &RowId) -> bool {
        self.marked.as_ref() == Some(id)
    }

    fn is_active(&self) -> bool {
        self.active.is_on()
    }
}

/// Si es de los que cambian algo aquí.
fn concerns_us(event: &Event) -> bool {
    matches!(
        event,
        Event::Sessions(_)
            | Event::Agents(_)
            | Event::WouldLose { .. }
            | Event::Error(_)
            | Event::Lost(_)
    )
}

impl Focusable for AgentsView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}
