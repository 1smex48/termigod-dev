//! El cuadro para crear una sesión: qué guarda, qué hace con cada evento, el foco y el teclado.
//!
//! Es un cuadro propio, como las preguntas de `tg-shell`, y no el diálogo de GPUI Kit: ese
//! devuelve el foco también cuando ya se lo ha llevado otro, se repinta con lo que haya debajo y
//! no deja saber si una tecla sigue apretada.
//!
//! **Nada se hace con una tecla apretada, sino al soltarla.** Un agente recién abierto puede
//! preguntar si se fía de la carpeta, y las repeticiones de un Intro contestarían que sí.

use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    App, AppContext as _, Context, Entity, FocusHandle, Focusable as _, KeyDownEvent, KeyUpEvent,
    OperatingSystem, PathPromptOptions, Pixels, ScrollHandle, SharedString, Subscription, Task,
    Window, point,
};
use gpui_component::IndexPath;
use gpui_component::input::{InputEvent, InputState};
use gpui_component::searchable_list::{SearchableListItem, SearchableVec};
use gpui_component::select::{SelectEvent, SelectState};
use tg_core::session::{Access, Created, FolderInfo, NewSession as Order, Phase, Sessions};
use tg_core::{Command, CoreHandle, Error, Event, Request, SessionCommand};
use tg_types::SessionId;
use tg_ui::names::one_line;
use tg_ui::{Passage, motion};

use crate::untold::{Show, Untold};

mod choices;
mod form;
mod long;
mod news;
mod render;
#[cfg(test)]
mod tests;

use choices::{Choices, Which};
use form::{Branches, Choice, Known, Shown, Spot};
use long::LongText;
pub(crate) use news::News;

/// Lo que se espera a que diga cómo ha ido una que ya no está en la foto. Si la ha parado el
/// usuario no lo dice nadie, y seguir escuchando para nada cuesta otro juego de fotogramas de
/// cada terminal. Lo normal es que el error llegue en milisegundos: antes se guarda en el disco.
const FORGET: Duration = Duration::from_secs(10);

type GoTo = Rc<dyn Fn(SessionId, &mut Window, &mut App)>;
type BranchState = SelectState<SearchableVec<form::BranchItem>>;

/// El cuadro para crear una sesión de agente. Se hace uno por ventana, y se guarda cerrado.
///
/// **Hay que ponerlo en la ventana**, encima de lo demás y como último hijo de algo que la ocupe
/// entera: abierto, la tapa toda; cerrado, no ocupa nada. Se puede guardar pintado
/// (`Entity::cached`), y así no se repinta con lo que haya debajo. La raíz de la ventana tiene que
/// ser [`gpui_component::Root`], que es quien mueve el tabulador.
///
/// ```no_run
/// use gpui::{Entity, IntoElement, ParentElement, StyleRefinement, Styled, div};
/// use tg_agents_view::NewSession;
///
/// fn front(below: impl IntoElement, new_session: &Entity<NewSession>) -> impl IntoElement {
///     let whole = StyleRefinement::default().absolute().top_0().left_0();
///     let new_session = new_session.clone().cached(whole.size_full());
///     div().relative().size_full().child(below).child(new_session)
/// }
/// ```
///
/// Escucha al núcleo solo mientras está abierto o se está creando una.
pub struct NewSession {
    core: Core,
    go_to: GoTo,
    stage: Stage,
    screen: Screen,
    choice: Choice,
    known: Known,
    /// Lo que se ve, ya en palabras. Mientras se va no cambia.
    shown: Shown,
    /// Por qué no se ha podido la última vez, con las palabras del núcleo.
    error: Option<String>,
    /// Cuántas veces ha ido algo mal, y cuántas se ha querido crear sin poder: con otro número, lo
    /// que ya se había dicho se vuelve a oír.
    failures: usize,
    refusals: usize,
    /// El número de la que no se pudo crear. Con él se vuelve a pedir, y así el aviso de la
    /// ventana se quita solo cuando sale bien.
    retry: Option<SessionId>,
    pending: Option<Pending>,
    /// Las que se siguen creando con el cuadro ya cerrado.
    behind: Vec<Behind>,
    /// Las que han fallado con él cerrado, y por qué.
    failed: Vec<(Asked, String)>,
    /// Los avisos ya contados de cada proyecto.
    told: HashSet<(PathBuf, String)>,
    untold: Entity<Untold>,
    looking: Looking,
    keys: Keys,
    /// En X11 GPUI no dice nunca que una tecla se repite.
    is_unsure: fn(&App) -> bool,
    name: Entity<InputState>,
    /// Lo que pone el campo del nombre es de una que ya se ha pedido: al abrir otra vez se vacía.
    is_spent: bool,
    folder: Entity<InputState>,
    branch: Entity<BranchState>,
    agents: Choices,
    places: Choices,
    /// Lo que se va a ejecutar, el error y lo que ha escrito la orden de preparación.
    runs: [LongText; 2],
    mishap: LongText,
    output: LongText,
    /// El del cuadro entero.
    focus: FocusHandle,
    buttons: Buttons,
    scroll: ScrollHandle,
    /// El grupo que tenía el foco en el último fotograma.
    group: Option<usize>,
    /// Lo que se espera a que se deje de escribir la carpeta.
    typing: Option<Task<()>>,
    /// El cuadro del sistema, si está abierto.
    prompt: Option<Task<()>>,
    /// La escucha, y si le falta por llegar lo primero, que son los ajustes de ahora.
    events: Option<Task<()>>,
    is_new_here: bool,
    /// Falta por poner lo de la última vez, que lo dice la foto.
    is_filling: bool,
    _subscriptions: [Subscription; 5],
    #[cfg(test)]
    painted: usize,
}

/// Lo que se usa del núcleo.
struct Core {
    send: Box<dyn Fn(Command)>,
    new_id: Box<dyn Fn() -> SessionId>,
    listen: Box<Listen>,
}

type Listen = dyn Fn(&mut Window, &mut Context<NewSession>) -> Task<()>;

enum Stage {
    Closed,
    Open {
        arrival: Passage,
        /// Lo que tenía el foco al abrirlo.
        back: Option<FocusHandle>,
    },
    /// Ya no está, y se ve cómo se va.
    Leaving(Passage),
}

/// Lo que enseña.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Screen {
    Form,
    /// Lo que hay que contar de una ya creada.
    News(News),
}

/// Lo que había en el formulario al pedir una, y su número.
struct Asked {
    id: SessionId,
    name: SharedString,
    choice: Choice,
}

/// La que se está creando con el cuadro abierto.
struct Pending {
    asked: Asked,
    /// Ya está, y se irá a ella al soltar la tecla que esté apretada.
    is_created: bool,
}

/// Una que se sigue creando con él cerrado.
struct Behind {
    asked: Asked,
    was_seen: bool,
    /// Ya no está en la foto: se la olvida si no dice nada en un rato.
    forget: Option<Task<()>>,
}

/// Las preguntas por una carpeta. De la misma hay una a la vez: dos contestan en cualquier orden,
/// y podría quedarse a la vista una orden de preparación que ya no es la que se ejecuta.
#[derive(Default)]
struct Looking {
    asked: Vec<PathBuf>,
    /// Hay que volver a preguntar por la que está puesta cuando conteste.
    again: bool,
}

/// Lo que se sabe del teclado.
#[derive(Default)]
struct Keys {
    /// Se ha abierto con el teclado, y puede que la tecla siga apretada.
    is_opening: bool,
    /// Las que se han apretado aquí y no se han soltado. La última es la que se repite.
    down: Vec<String>,
    /// Lo que se hará al soltar la última.
    act: Option<Act>,
}

impl Keys {
    /// Se ha apretado esa. Con otra por medio ya no se sabe qué se quería.
    fn press(&mut self, key: &str) {
        let mut down = std::mem::take(&mut self.down);
        down.retain(|one| one != key);
        down.push(key.to_owned());
        *self = Self {
            down,
            ..Self::default()
        };
    }

    /// Se ha soltado esa. Da si con ella se ha soltado la última.
    ///
    /// Una que no se había apretado puede ser la última con otro nombre: en Windows, si se suelta
    /// antes la de mayúsculas, baja «?» y sube «'». Las que hacen algo se llaman siempre igual.
    fn release(&mut self, key: &str) -> bool {
        self.is_opening = false;
        match self.down.iter().position(|one| one == key) {
            Some(at) if at + 1 < self.down.len() => {
                self.down.remove(at);
                false
            }
            Some(_) => true,
            None => self.down.last().is_some_and(|last| !does_something(last)),
        }
    }
}

/// Si es de las que crean, cierran o pulsan un botón.
fn does_something(key: &str) -> bool {
    matches!(key, "enter" | "space" | "escape")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Act {
    Create,
    Close,
}

/// El foco de cada botón.
struct Buttons {
    choose: FocusHandle,
    look_again: FocusHandle,
    /// «Cancelar», o «Cerrar».
    close: FocusHandle,
    create: FocusHandle,
    go: FocusHandle,
}

impl SearchableListItem for form::BranchItem {
    type Value = Option<String>;

    fn title(&self) -> SharedString {
        self.title.clone()
    }

    fn value(&self) -> &Self::Value {
        &self.value
    }
}

impl NewSession {
    /// Cerrado, y sin pedir nada todavía. `go_to` lleva a una sesión recién creada: se la llama
    /// con el cuadro ya cerrado, el foco devuelto y sin que nada de aquí se esté cambiando.
    pub fn new(
        core: Arc<CoreHandle>,
        go_to: GoTo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (sender, ids) = (Arc::clone(&core), Arc::clone(&core));
        let listen = move |window: &mut Window, cx: &mut Context<Self>| {
            let (this, window) = (cx.weak_entity(), window.window_handle());
            tg_ui::listen(core.subscribe(), cx, move |event, cx| {
                // Los fotogramas de los terminales llegan aquí también, y no son nuestros.
                if concerns_us(&event) {
                    // Con la ventana cerrada ya no hay nada que poner al día.
                    _ = window.update(cx, |_, window, cx| {
                        this.update(cx, |view, cx| view.on_event(event, window, cx))
                    });
                }
            })
        };
        let core = Core {
            send: Box::new(move |command| sender.send(command)),
            new_id: Box::new(move || ids.new_session_id()),
            listen: Box::new(listen),
        };
        Self::with_core(core, go_to, window, cx)
    }

    fn with_core(core: Core, go_to: GoTo, window: &mut Window, cx: &mut Context<Self>) -> Self {
        // El menú de los campos, del kit, no está en español.
        let name = cx.new(|cx| InputState::new(window, cx).context_menu(false));
        let folder = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Elígela, o escribe su ruta")
                .context_menu(false)
        });
        let branch = cx
            .new(|cx| SelectState::new(SearchableVec::new([]), None, window, cx).searchable(true));
        let untold = Untold::of(window, cx);
        let focus = cx.focus_handle();
        let subscriptions = [
            cx.subscribe_in(&folder, window, |view, folder, event, window, cx| {
                if let InputEvent::Change = event {
                    let typed = typed_folder(&folder.read(cx).value());
                    view.on_folder_typed(typed, window, cx);
                }
            }),
            cx.subscribe_in(&branch, window, |view, _, event, window, cx| {
                let SelectEvent::Confirm(value) = event;
                view.choice.from = value.clone().flatten();
                view.on_changed(window, cx);
            }),
            cx.subscribe_in(&untold, window, |view, _, Show(news), window, cx| {
                view.begin(Screen::News(news.clone()), window, cx);
                view.buttons.go.clone().focus(window, cx);
            }),
            cx.on_focus_out(&focus, window, |_, _, window, cx| {
                // Aquí todavía no se puede cambiar lo que se está pintando.
                cx.defer_in(window, Self::on_focus_out);
            }),
            cx.observe_window_activation(window, |view, window, cx| {
                if !window.is_window_active() {
                    // La tecla se soltará en otra ventana.
                    view.keys = Keys::default();
                    view.leave_if_free(window, cx);
                }
            }),
        ];
        Self {
            core,
            go_to,
            stage: Stage::Closed,
            screen: Screen::Form,
            choice: Choice::default(),
            known: Known::default(),
            shown: Shown::default(),
            error: None,
            failures: 0,
            refusals: 0,
            retry: None,
            pending: None,
            behind: Vec::new(),
            failed: Vec::new(),
            told: HashSet::new(),
            untold,
            looking: Looking::default(),
            keys: Keys::default(),
            is_unsure: |cx| {
                let os = cx.platform_info().os;
                matches!(os, OperatingSystem::Linux | OperatingSystem::FreeBsd)
            },
            name,
            is_spent: false,
            folder,
            branch,
            agents: Choices::new(cx),
            places: Choices::new(cx),
            runs: [LongText::new(cx), LongText::new(cx)],
            mishap: LongText::new(cx),
            output: LongText::new(cx),
            focus,
            buttons: Buttons {
                choose: cx.focus_handle(),
                look_again: cx.focus_handle(),
                close: cx.focus_handle(),
                create: cx.focus_handle(),
                go: cx.focus_handle(),
            },
            scroll: ScrollHandle::new(),
            group: None,
            typing: None,
            prompt: None,
            events: None,
            is_new_here: false,
            is_filling: false,
            _subscriptions: subscriptions,
            #[cfg(test)]
            painted: 0,
        }
    }

    /// Lo abre, con lo de la última vez ya puesto y el foco en el nombre: escribirlo e Intro es
    /// crear otra igual. Si ya está abierto, sigue como está. No se puede llamar mientras se pinta.
    pub fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_open() && self.screen == Screen::Form {
            return;
        }
        if std::mem::take(&mut self.is_spent) {
            self.name
                .update(cx, |name, cx| name.set_value("", window, cx));
        }
        self.error = None;
        self.recover(window, cx);
        self.begin(Screen::Form, window, cx);
        if self.events.is_none() {
            // Antes de pedir nada, para no perderse la respuesta.
            self.events = Some((self.core.listen)(window, cx));
            self.is_new_here = true;
            self.looking = Looking::default();
        }
        self.send(SessionCommand::Load);
        self.send(SessionCommand::FindAgents);
        self.is_filling = true;
        self.fill(window, cx);
        self.look();
        self.name.update(cx, |name, cx| {
            name.select_all(window, cx);
            name.focus(window, cx);
        });
        self.refresh(window, cx);
    }

    /// Lo pone en la ventana, sin decidir quién tiene el foco.
    fn begin(&mut self, screen: Screen, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_open() {
            // Lo que se estuviera arrastrando se queda debajo, donde no se puede soltar.
            cx.stop_active_drag(window);
            self.stage = Stage::Open {
                arrival: Passage::start(motion::DURATION_SLOW, cx),
                back: window.focused(cx),
            };
        }
        self.keys = Keys {
            is_opening: window.last_input_was_keyboard(),
            ..Keys::default()
        };
        self.screen = screen;
        self.scroll.set_offset(point(Pixels::ZERO, Pixels::ZERO));
        self.group = None;
        self.output.rewind();
        cx.notify();
    }

    fn is_open(&self) -> bool {
        matches!(self.stage, Stage::Open { .. })
    }

    /// Lo cierra. Con `gives_back` devuelve el foco a quien lo tenía; sin él, es que ya se lo ha
    /// llevado otro, como la pregunta de cerrar la ventana, y es suyo.
    ///
    /// Si se estaba creando una, sigue.
    fn close(&mut self, gives_back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Stage::Open { back, .. } = &self.stage else {
            return;
        };
        if gives_back {
            match back {
                // Si ya no está, la ventana elige a otro.
                Some(back) => back.focus(window, cx),
                None => window.blur(cx),
            }
        }
        let lasts = motion::exit_duration(motion::DURATION_SLOW);
        self.stage = Stage::Leaving(Passage::start(lasts, cx));
        if let Some(Pending { asked, is_created }) = self.pending.take() {
            self.is_spent = true;
            // De una ya creada no queda nada por llegar, y se la esperaría para siempre.
            if !is_created {
                self.behind.push(Behind {
                    was_seen: self.known.photo.get(asked.id).is_some(),
                    asked,
                    forget: None,
                });
            }
        }
        self.keys = Keys::default();
        self.typing = None;
        self.rest();
        cx.notify();
    }

    /// Deja de escuchar si no espera nada.
    fn rest(&mut self) {
        if !self.is_open() && self.behind.is_empty() {
            self.events = None;
        }
    }

    fn send(&self, command: SessionCommand) {
        (self.core.send)(Command::Session(command));
    }

    /// Vuelve a poner en palabras lo que hay, y repinta si se ve algo distinto.
    fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_open() {
            return;
        }
        let pending = self.pending.as_ref().map(|pending| pending.asked.id);
        let error = self.error.as_deref();
        let shown = Shown::of(&self.choice, &self.known, pending, error);
        if shown == self.shown {
            return;
        }
        let before = std::mem::replace(&mut self.shown, shown);
        if self.shown.name_hint != before.name_hint {
            let hint = self.shown.name_hint.clone();
            self.name
                .update(cx, |name, cx| name.set_placeholder(hint, window, cx));
        }
        let had_focus = [
            before.can_look_again && self.buttons.look_again.is_focused(window),
            before.branches.is_some() && self.branch_has_focus(window, cx),
            (self.runs.iter()).any(|run| run.focus.is_focused(window)),
            self.mishap.focus.is_focused(window),
        ];
        if self.shown.branches != before.branches {
            self.put_branches(window, cx);
        }
        let are_runs_same = self.shown.runs == before.runs;
        if !are_runs_same {
            self.runs.iter().for_each(LongText::rewind);
        }
        let is_error_same = self.shown.error == before.error;
        if !is_error_same {
            self.mishap.rewind();
        }
        // Lo que se quita con el foco puesto lo suelta antes: si no, se lo quedaría un panel.
        let is_there = [
            self.shown.can_look_again,
            self.shown.branches.is_some(),
            are_runs_same,
            is_error_same,
        ];
        if std::iter::zip(had_focus, is_there).any(|(had, is_there)| had && !is_there) {
            self.focus.focus(window, cx);
        }
        cx.notify();
    }

    fn put_branches(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Branches { items, chosen }) = self.shown.branches.clone() else {
            return;
        };
        self.branch.update(cx, |branch, cx| {
            branch.set_items(SearchableVec::new(items), window, cx);
            let chosen = IndexPath::default().row(chosen);
            branch.set_selected_index(Some(chosen), window, cx);
        });
    }

    /// Algo ha ido mal, dicho por el núcleo o por el sistema.
    fn fail(&mut self, why: String, cx: &mut Context<Self>) {
        self.error = Some(why);
        self.failures += 1;
        cx.notify();
    }

    fn branch_has_focus(&self, window: &Window, cx: &App) -> bool {
        // Con la lista desplegada es el de la lista, y dentro tiene un campo.
        let focus = self.branch.focus_handle(cx);
        focus.contains_focused(window, cx)
    }
}

/// Lo que llega del núcleo.
impl NewSession {
    fn on_event(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            Event::Settings(loaded) => {
                // Los primeros son los de ahora, y con ellos contesta ya lo que se ha pedido.
                let is_first = std::mem::take(&mut self.is_new_here);
                if self.known.settings != loaded {
                    self.known.settings = loaded;
                    if !is_first {
                        // La orden de preparación sale de ellos.
                        self.look();
                    }
                }
            }
            Event::Sessions(photo) => self.on_photo(photo, window, cx),
            Event::Agents(agents) => self.known.agents = Some(agents),
            Event::FolderLooked { folder, found } => self.on_looked(folder, found),
            Event::SessionCreated { session, created } => {
                self.on_created(session, &created, window, cx);
            }
            Event::Error(error) => self.on_error(&error, window, cx),
            Event::Lost(_) => self.on_lost(window, cx),
            Event::Stopped => {
                self.behind.clear();
                self.pending = None;
                self.close(true, window, cx);
                self.rest();
            }
            _ => return,
        }
        // Solo si no hay ninguno, y cuando ya se sabe si hay uno de la última vez.
        if self.choice.agent.is_none() && !self.is_filling {
            self.choice.agent = self.known.first_agent();
        }
        self.refresh(window, cx);
    }

    /// **Que la que se está creando deje de estar no quiere decir nada por sí solo.** Al fallar, el
    /// núcleo la quita de la foto y después lo cuenta: si aquí se diera ya por acabada, su error no
    /// sería de nadie.
    fn on_photo(&mut self, photo: Arc<Sessions>, window: &mut Window, cx: &mut Context<Self>) {
        self.known.photo = photo;
        // Si llega otra es que hay quien las lleve.
        self.known.is_down = false;
        if self.fill(window, cx) {
            self.look();
        }
        for one in &mut self.behind {
            let is_there = self.known.photo.get(one.asked.id).is_some();
            if is_there {
                one.forget = None;
            } else if one.was_seen && one.forget.is_none() {
                let id = one.asked.id;
                one.forget = Some(cx.spawn(async move |view, cx| {
                    cx.background_executor().timer(FORGET).await;
                    _ = view.update(cx, |view, _| {
                        view.behind.retain(|one| one.asked.id != id);
                        view.rest();
                    });
                }));
            }
            one.was_seen |= is_there;
        }
    }

    /// Pone lo de la última sesión en lo que esté vacío, una vez cada vez que se abre: si el
    /// usuario borra la carpeta, no se la vuelve a escribir. Da si ha puesto la carpeta.
    fn fill(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.is_filling || self.known.photo.access == Access::Loading {
            return false;
        }
        self.is_filling = false;
        let Some(last) = self.known.last_choice() else {
            return false;
        };
        let was_empty = self.choice.folder.as_os_str().is_empty();
        self.choice.fill(last);
        if was_empty {
            self.write_folder(window, cx);
        }
        was_empty
    }

    fn on_created(
        &mut self,
        session: SessionId,
        created: &Created,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_asked = |asked: &Asked| asked.id == session;
        let pending = self.pending.as_mut().filter(|one| is_asked(&one.asked));
        let behind = self.behind.iter().position(|one| is_asked(&one.asked));
        if pending.is_none() && behind.is_none() {
            return;
        }
        let news = News::of(session, created, &self.known.photo, &mut self.told);
        if let Some(at) = behind {
            self.behind.remove(at);
            if let Some(news) = news {
                self.untold.update(cx, |untold, cx| untold.add(news, cx));
            }
            self.rest();
        } else if let Some(news) = news {
            self.pending = None;
            self.is_spent = true;
            self.screen = Screen::News(news);
            self.buttons.go.focus(window, cx);
            cx.notify();
        } else if let Some(pending) = pending {
            pending.is_created = true;
            self.leave_if_free(window, cx);
        }
    }

    /// La que ya está creada y todavía no se ha ido a ella.
    fn arrived(&self) -> Option<SessionId> {
        let pending = self.pending.as_ref().filter(|one| one.is_created);
        pending.map(|one| one.asked.id)
    }

    /// Cierra y va a la sesión ya creada, si no hay ninguna tecla apretada: la seguiría recibiendo
    /// su agente.
    fn leave_if_free(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.keys.down.is_empty()
            && let Some(session) = self.arrived()
        {
            self.go(session, window, cx);
        }
    }

    fn go(&mut self, session: SessionId, window: &mut Window, cx: &mut Context<Self>) {
        // Primero se cierra: al revés, el foco volvería a quien lo tenía antes.
        self.close(true, window, cx);
        let go_to = Rc::clone(&self.go_to);
        window.defer(cx, move |window, cx| go_to(session, window, cx));
    }

    fn on_error(&mut self, error: &Error, window: &mut Window, cx: &mut Context<Self>) {
        match error.request {
            Request::CreateSession(id) => {
                if self.pending.as_ref().is_some_and(|one| one.asked.id == id) {
                    self.pending = None;
                    self.retry = Some(id);
                    self.fail(error.detail.clone(), cx);
                    self.name.update(cx, |name, cx| name.focus(window, cx));
                } else if let Some(at) = self.behind.iter().position(|one| one.asked.id == id) {
                    // Que ha fallado ya lo dice la ventana.
                    let Behind { asked, .. } = self.behind.remove(at);
                    self.failed.push((asked, error.detail.clone()));
                    self.rest();
                }
            }
            // Vale por la respuesta de todo lo que se hubiera pedido.
            Request::LoadSessions => {
                self.known.is_down = true;
                self.pending = None;
                self.behind.clear();
                self.looking = Looking::default();
                self.rest();
            }
            _ => {}
        }
    }

    /// Si no hay ningún nombre puesto, pone la primera de las que fallaron con el cuadro cerrado:
    /// entera, porque el formulario puede tener ya otra carpeta, y con su motivo.
    fn recover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.failed.is_empty() || !self.name.read(cx).value().is_empty() {
            return;
        }
        let (Asked { id, name, choice }, why) = self.failed.remove(0);
        self.retry = Some(id);
        self.choice = choice;
        self.write_folder(window, cx);
        self.name
            .update(cx, |field, cx| field.set_value(name, window, cx));
        self.fail(why, cx);
    }

    /// Se han perdido respuestas. Lo que se puede volver a preguntar se pregunta; de lo que se
    /// estaba creando solo queda lo que diga la foto.
    fn on_lost(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let photo = Arc::clone(&self.known.photo);
        let is_going = |id: SessionId| {
            let session = photo.get(id);
            session.is_some_and(|one| matches!(one.phase, Phase::Creating | Phase::Starting))
        };
        self.behind.retain(|one| is_going(one.asked.id));
        self.rest();
        if !self.is_open() {
            return;
        }
        self.looking = Looking::default();
        self.look();
        self.send(SessionCommand::FindAgents);
        let is_lost = |one: &Pending| !one.is_created && !is_going(one.asked.id);
        if self.pending.as_ref().is_some_and(is_lost) {
            // Puede que esté, así que ni se repite su número ni se deja su nombre.
            self.pending = None;
            self.is_spent = true;
            let text = "no se sabe cómo ha acabado; mira si está en la barra de sesiones";
            self.fail(text.to_owned(), cx);
            self.name.update(cx, |name, cx| name.focus(window, cx));
        }
    }

    /// Pregunta qué hay en la carpeta que está puesta.
    fn look(&mut self) {
        let folder = &self.choice.folder;
        if folder.as_os_str().is_empty() || self.events.is_none() {
            return;
        }
        self.known.is_looking = true;
        self.looking.again = self.looking.asked.contains(folder);
        if !self.looking.again {
            let folder = folder.clone();
            self.looking.asked.push(folder.clone());
            self.send(SessionCommand::LookAt { folder });
        }
    }

    fn on_looked(&mut self, folder: PathBuf, found: Result<FolderInfo, String>) {
        self.looking.asked.retain(|one| *one != folder);
        // Solo cuenta la que sigue puesta.
        if folder != self.choice.folder {
            return;
        }
        if self.looking.again {
            self.look();
            return;
        }
        self.known.looked = Some((folder, found));
        self.known.is_looking = false;
    }
}

/// Lo que hace el usuario.
impl NewSession {
    /// Ha elegido otra cosa: lo que se dijera de la última vez ya no viene a cuento.
    fn on_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.error = None;
        self.refresh(window, cx);
    }

    fn choose(&mut self, which: Which, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        match which {
            Which::Agents => {
                if let Some(agent) = self.shown.agents.get(index) {
                    self.choice.agent = Some(agent.id.clone());
                }
            }
            Which::Places => {
                if let Some(option) = self.shown.places.get(index) {
                    self.choice.set_place(option.place, &self.known);
                }
            }
        }
        self.on_changed(window, cx);
    }

    /// Se está escribiendo la carpeta. No se pregunta por cada letra.
    fn on_folder_typed(&mut self, folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.choice.set_folder(folder);
        self.typing = Some(cx.spawn_in(window, async move |view, cx| {
            cx.background_executor().timer(motion::DELAY_TOOLTIP).await;
            _ = view.update_in(cx, |view, window, cx| {
                view.look();
                view.refresh(window, cx);
            });
        }));
        self.on_changed(window, cx);
    }

    /// Ha elegido una carpeta sin escribirla.
    fn pick_folder(&mut self, folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.choice.set_folder(folder);
        self.typing = None;
        self.write_folder(window, cx);
        self.look();
        self.on_changed(window, cx);
    }

    /// Pone en su campo la carpeta elegida. Tal cual, sin limpiarla: es la que se usa.
    fn write_folder(&self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.choice.folder.display().to_string();
        self.folder
            .update(cx, |field, cx| field.set_value(text, window, cx));
    }

    fn look_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.look();
        self.refresh(window, cx);
    }

    /// Abre el cuadro del sistema para elegir una carpeta.
    fn ask_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.prompt.is_some() {
            return;
        }
        let answer = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Elegir".into()),
        });
        self.prompt = Some(cx.spawn_in(window, async move |view, cx| {
            // Si no contesta es que se ha ido, y es como cancelarlo.
            let answer = answer.await.unwrap_or(Ok(None)).ok();
            _ = view.update_in(cx, |view, window, cx| view.on_picked(answer, window, cx));
        }));
    }

    /// Lo que ha contestado el cuadro del sistema. `None` si no se ha podido abrir.
    fn on_picked(
        &mut self,
        answer: Option<Option<Vec<PathBuf>>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.prompt = None;
        let Some(folders) = answer else {
            let text = "no se ha podido abrir el cuadro del sistema; escribe la ruta";
            self.fail(text.to_owned(), cx);
            self.refresh(window, cx);
            if self.is_open() {
                self.folder
                    .update(cx, |folder, cx| folder.focus(window, cx));
            }
            return;
        };
        // Si no hay ninguna, lo ha cancelado.
        if let Some(folder) = folders.into_iter().flatten().next() {
            self.pick_folder(folder, window, cx);
        }
    }

    /// Crea la sesión o, si falta algo, lleva a donde se arregla.
    fn create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.screen != Screen::Form || self.pending.is_some() {
            return;
        }
        if let Some(blocker) = &self.shown.blocker {
            // Que se vuelva a oír: el foco puede quedarse donde estaba.
            self.refusals += 1;
            cx.notify();
            match blocker.spot {
                Some(Spot::Agents) => self.agents.focus.focus(window, cx),
                Some(Spot::Places) => self.places.focus.focus(window, cx),
                Some(Spot::Choose) => self.buttons.choose.focus(window, cx),
                Some(Spot::Folder) => {
                    self.folder
                        .update(cx, |folder, cx| folder.focus(window, cx));
                }
                None => {}
            }
            return;
        }
        let Some(agent) = self.choice.agent.clone() else {
            return;
        };
        let name = self.name.read(cx).value();
        // Si falló y se repite, con el mismo número, si es que no lo tiene ya una.
        let retry = self.retry.take();
        let retry = retry.filter(|id| self.known.photo.get(*id).is_none());
        let id = retry.unwrap_or_else(|| (self.core.new_id)());
        let branches = self.shown.branches.as_ref();
        self.send(SessionCommand::Create(Order {
            id,
            agent,
            // Uno hecho de caracteres que no se ven es como no poner ninguno.
            name: one_line(&name),
            folder: self.choice.folder.clone(),
            worktree: self.known.place(&self.choice) == Some(form::Place::Own),
            from: branches.and_then(Branches::from),
        }));
        self.pending = Some(Pending {
            asked: Asked {
                id,
                name,
                choice: self.choice.clone(),
            },
            is_created: false,
        });
        self.error = None;
        // Con el ratón puede quedar una por apretada sin estarlo: de la que se suelta con Cmd
        // apretado, macOS no dice nada.
        self.keys = Keys::default();
        // Lo demás se apaga, y el foco no se puede quedar en algo apagado.
        self.focus.focus(window, cx);
        self.refresh(window, cx);
    }
}

/// El foco y el teclado.
impl NewSession {
    /// El foco ya no está en el cuadro. Si lo tiene otro, como la pregunta de cerrar la ventana, el
    /// cuadro se quita de encima y se lo deja. También se llama con otra ventana delante, y
    /// entonces no se ha ido a ningún sitio.
    fn on_focus_out(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_open() || self.focus.contains_focused(window, cx) {
            return;
        }
        if window.focused(cx).is_some() {
            self.close(false, window, cx);
        } else {
            self.focus.focus(window, cx);
        }
    }

    /// Antes que nadie. Una tecla que ya venía apretada no es para aquí: el Intro con el que se ha
    /// elegido en la paleta crearía una sesión sin nombre, y la letra del atajo se escribiría en
    /// él.
    fn capture_key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke.key;
        let is_same = self.keys.down.last() == Some(key);
        let is_unsure = (self.is_unsure)(cx);
        let is_repeated = event.is_held || is_unsure && is_same;
        let is_foreign = event.is_held && !is_same || is_unsure && self.keys.is_opening;
        if does_something(key) && (is_repeated || is_foreign) || event.is_held && !is_same {
            cx.stop_propagation();
        } else if !is_repeated {
            self.keys.press(key);
        }
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.modifiers.modified() {
            return;
        }
        let act = match event.keystroke.key.as_str() {
            "enter" if self.enter_creates(window, cx) => Act::Create,
            "escape" => Act::Close,
            _ => return,
        };
        self.keys.act = Some(act);
        cx.stop_propagation();
    }

    /// En un botón, Intro lo pulsa, y en las ramas las despliega. En lo demás, crea.
    fn enter_creates(&self, window: &Window, cx: &App) -> bool {
        let fields = [&self.name, &self.folder].map(|field| field.focus_handle(cx));
        let lists = [&self.agents.focus, &self.places.focus, &self.focus];
        let texts = self.runs.iter().chain([&self.mishap]);
        let texts = texts.map(|text| &text.focus);
        let mut own = fields.iter().chain(lists).chain(texts);
        own.any(|focus| focus.is_focused(window))
    }

    fn capture_key_up(&mut self, event: &KeyUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.keys.release(&event.keystroke.key) {
            return;
        }
        let act = std::mem::take(&mut self.keys).act;
        if self.arrived().is_some() {
            self.leave_if_free(window, cx);
            return;
        }
        match act {
            Some(Act::Create) => self.create(window, cx),
            Some(Act::Close) => self.close(true, window, cx),
            None => {}
        }
    }

    /// Lo que lleva cada grupo del formulario, en su orden, y cuál tiene el foco.
    fn focused_group(&self, window: &Window, cx: &App) -> Option<usize> {
        let is_on = |focus: &FocusHandle| focus.is_focused(window);
        let groups = [
            is_on(&self.name.focus_handle(cx)),
            is_on(&self.agents.focus),
            is_on(&self.folder.focus_handle(cx))
                || is_on(&self.buttons.choose)
                || is_on(&self.buttons.look_again),
            is_on(&self.places.focus),
            self.branch_has_focus(window, cx),
        ];
        groups.iter().position(|is_on| *is_on)
    }
}

/// La carpeta que se ha escrito: sin espacios alrededor, ni las comillas que le pone Windows al
/// copiarla como ruta.
fn typed_folder(text: &str) -> PathBuf {
    let text = text.trim();
    let inside = text
        .strip_prefix('"')
        .and_then(|text| text.strip_suffix('"'));
    inside.unwrap_or(text).into()
}

/// Si es de los que cambian algo aquí.
fn concerns_us(event: &Event) -> bool {
    matches!(
        event,
        Event::Settings(_)
            | Event::Sessions(_)
            | Event::Agents(_)
            | Event::FolderLooked { .. }
            | Event::SessionCreated { .. }
            | Event::Error(_)
            | Event::Lost(_)
            | Event::Stopped
    )
}
