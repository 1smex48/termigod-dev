//! La vista: el dock, y lo que pasa cuando cambia algo.

use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use gpui::{
    App, AppContext as _, Context, Div, Entity, FocusHandle, Hsla, InteractiveElement as _,
    IntoElement, KeyDownEvent, MouseButton, ParentElement as _, Pixels, Render, Role, SharedString,
    Size, StatefulInteractiveElement as _, StyleRefinement, Styled, Subscription, Task, Window,
    div,
};
use gpui_component::dock::{BasePanelView as _, DockArea, DockEvent};
use gpui_component::{Icon, IconName, Sizable as _};
use tg_core::{Command, CoreHandle, Error, Event, Events, Request};
use tg_settings::LoadedSettings;
use tg_types::{LayoutError, LayoutSpec, PanelKind, PanelSpec, Surface, TerminalId};
use tg_ui::{Fade, Passage, Theme, motion, sizes};

use crate::actions::{ACTIONS, Entry, PALETTE};
use crate::layouts::Layouts;
use crate::notice::capitalized;
use crate::panel::Panels;
use crate::skin::{Dragged, Entering, Skin};
use crate::terminal::{Finished, TerminalPanel, Wish};
use crate::tree::{self, Place, Side};
use crate::{convert, keys, notice};

mod leaving;
mod overlay;
mod palette;
mod questions;
mod sessions;
#[cfg(test)]
mod tests;

use leaving::{Gone, Leaving};
use overlay::Open;
use sessions::Followed;
pub use sessions::SessionFocused;

/// Los paneles de una ventana, en la disposición de una de las tres superficies.
///
/// Lee las tres del núcleo al crearse y, hasta que las tiene, es un fondo liso. Después
/// guarda por su cuenta la que se ve cada vez que cambia: al soltar un borde, al mover o
/// elegir una pestaña y al abrir o cerrar un panel. También apunta qué superficie se ve.
///
/// Es la única suscripción al núcleo de su ventana: aplica los ajustes, pone los atajos y
/// reparte a cada [`TerminalPanel`] lo suyo. El tema no se lo pasa al núcleo, que es de
/// toda la app: eso lo hace quien la arranca, con [`tg_ui::observe_theme`].
///
/// De las sesiones de agentes le dice al núcleo cuáles se ven y con qué tamaño nacen, y le pide
/// que reanude las que estaban en marcha en cuanto sabe lo que mide. Con cuál está el usuario lo
/// cuenta con [`SessionFocused`].
pub struct Shell {
    area: Entity<DockArea>,
    layouts: Layouts,
    panels: Panels,
    dragged: Dragged,
    /// Los paneles que se acaban de abrir, mientras entran.
    entering: Entering,
    /// Lo que se acaba de quitar, mientras se va.
    leaving: Vec<Leaving>,
    /// La paleta de acciones o una pregunta, si hay algo abierto.
    overlay: Option<Open>,
    /// Lo que medía el dock en el último fotograma.
    measured: Size<Pixels>,
    /// En cuántos fotogramas más hay que mirar si el dock ha cambiado el reparto.
    settling: usize,
    notices: Vec<Notice>,
    /// Cuántos avisos han llegado: cada uno entra con su animación.
    arrivals: usize,
    settings: Arc<LoadedSettings>,
    /// Lo que hay que decirle al usuario de los atajos que ha puesto.
    key_problems: Vec<String>,
    /// La acción que ha pedido la tecla que se está repartiendo, si no se repite.
    asked: Option<&'static Entry>,
    /// La tecla que ha abierto o cerrado lo de encima, mientras puede seguir apretada.
    held_key: Option<String>,
    /// La última vez que se ha pedido cerrar la ventana.
    close_asked: Option<Instant>,
    sessions: Followed,
    /// Cómo se llama el shell que se abre si los ajustes no dicen otro.
    first_shell: Option<SharedString>,
    /// Ya se ha preguntado qué shells hay.
    asked_shells: bool,
    core: Option<Arc<CoreHandle>>,
    send: Box<dyn Fn(Command)>,
    events: Option<Task<()>>,
    _subscriptions: [Subscription; 5],
}

/// Algo que ha ido mal y sigue así.
struct Notice {
    about: About,
    text: SharedString,
    /// El número de su llegada.
    arrival: usize,
    /// Si el ratón está encima de su cruz.
    cross: Fade,
}

/// De qué va un aviso. No hay dos de lo mismo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum About {
    /// Una disposición que no se pudo leer o guardar.
    Stored(Surface),
    /// El último cambio, que no cabía.
    Undone,
    /// Los ajustes que no valen.
    Settings,
    /// Otra cosa que se pidió y no se pudo hacer.
    Failed(Request),
}

impl Shell {
    /// Los paneles de `window`, en la disposición de `surface`. Las vistas las hace
    /// `panels`.
    pub fn new(
        core: Arc<CoreHandle>,
        surface: Surface,
        panels: Panels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        // Se escucha antes de pedir nada.
        let events = core.subscribe();
        let sender = Arc::clone(&core);
        let send = move |command| sender.send(command);
        let mut shell = Self::with_sender(send, surface, panels, window, cx);
        shell.core = Some(core);
        shell.listen(events, window, cx);
        shell
    }

    /// Como [`new`](Self::new), sin núcleo: las órdenes van a `send` y los eventos se le
    /// dan a [`on_event`](Self::on_event).
    pub(crate) fn with_sender(
        send: impl Fn(Command) + 'static,
        surface: Surface,
        panels: Panels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let dragged: Dragged = Rc::new(Cell::new(None));
        let entering = Entering::default();
        let skin = Rc::new(Skin {
            shell: cx.weak_entity(),
            dragged: Rc::clone(&dragged),
            entering: Rc::clone(&entering),
        });
        let area = cx.new(|cx| DockArea::new("shell", None, window, cx).with_renderer(skin));
        let changed = cx.subscribe_in(&area, window, |shell, _, event, window, cx| {
            if let DockEvent::LayoutChanged = event {
                shell.on_dock_changed(window, cx);
            }
        });
        let lost = cx.on_focus_lost(window, Self::on_focus_lost);
        // Qué tecla escribe cada signo depende del teclado.
        let this = cx.weak_entity();
        let layout = cx.on_keyboard_layout_change(move |cx| {
            // Si la ventana ya no está, los atajos dan igual.
            _ = this.update(cx, |shell, cx| shell.bind_keys(cx));
        });
        // Una sesión que se ve con la ventana delante está vista; con la ventana escondida, no
        // se ve ninguna.
        let front = cx.observe_window_activation(window, Self::follow);
        let visible = cx.observe_window_visibility(window, |shell, _, window, cx| {
            shell.follow(window, cx);
        });
        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            // Sin esta vista no hay nada por lo que preguntar.
            let may = this.update(cx, |shell, cx| shell.may_close(window, cx));
            may.unwrap_or(true)
        });
        let mut shell = Self {
            area,
            layouts: Layouts::new(surface),
            panels,
            dragged,
            entering,
            leaving: Vec::new(),
            overlay: None,
            measured: Size::default(),
            settling: 0,
            notices: Vec::new(),
            arrivals: 0,
            settings: Arc::default(),
            key_problems: Vec::new(),
            asked: None,
            held_key: None,
            close_asked: None,
            sessions: Followed::default(),
            first_shell: None,
            asked_shells: false,
            core: None,
            send: Box::new(send),
            events: None,
            _subscriptions: [changed, lost, layout, front, visible],
        };
        // Los de serie, hasta que se sepan los del usuario.
        shell.bind_keys(cx);
        shell.send(shell.layouts.load());
        shell
    }

    /// Atiende a `events`, y deja lo que estuviera atendiendo.
    fn listen(&mut self, events: Events, window: &Window, cx: &mut Context<Self>) {
        let (this, window) = (cx.weak_entity(), window.window_handle());
        self.events = Some(tg_ui::listen(events, cx, move |event, cx| {
            // Con la ventana cerrada ya no hay nada que poner al día.
            _ = window.update(cx, |_, window, cx| {
                this.update(cx, |shell, cx| shell.on_event(event, window, cx))
            });
        }));
    }

    /// Vuelve a suscribirse: el núcleo manda otra vez cómo está todo, con la pantalla de
    /// cada terminal entera. Lo que hubiera por leer se tira, y puede llevar lo que se
    /// pidió de las disposiciones.
    fn listen_again(&mut self, window: &Window, cx: &mut Context<Self>) {
        if let Some(core) = &self.core {
            let events = core.subscribe();
            self.listen(events, window, cx);
        }
        let commands = self.layouts.lost();
        self.send(commands);
    }

    /// La superficie que se ve.
    pub fn surface(&self) -> Surface {
        self.layouts.active()
    }

    /// Pone la disposición de `surface` tal como se dejó, y le da el foco al panel que esa
    /// superficie pone delante. Si es la que ya se ve, solo le da el foco.
    pub fn show(&mut self, surface: Surface, window: &mut Window, cx: &mut Context<Self>) {
        if surface != self.surface() {
            let commands = self.layouts.show(surface);
            self.send(commands);
            self.dismiss(About::Failed(Request::SaveSurface), cx);
            (self.send)(Command::SaveSurface { surface });
            // Es otra ventana entera: ni entra ni se va nada.
            self.entering.borrow_mut().clear();
            self.leaving.clear();
            self.apply(window, cx);
        }
        self.focus_front(window, cx);
    }

    /// Cierra un panel: se quita de las tres disposiciones y se suelta su vista. Si es un
    /// terminal, se cierra, con lo que tenga en marcha. Si es de una sesión, ella sigue como
    /// esté. En los dos casos, sin preguntar.
    ///
    /// Si era el único de una, o en ella solo quedaría la barra de sesiones, en su sitio va uno
    /// nuevo, del tipo que su superficie pone delante ([`Layouts::rest`]). El foco se queda donde
    /// estaba, o pasa a otro cercano si lo tenía el que se cierra: a uno de su clase, si lo hay.
    pub fn close(&mut self, panel: PanelSpec, window: &mut Window, cx: &mut Context<Self>) {
        let Some(before) = self.layouts.current().cloned() else {
            return;
        };
        let focused = self.focused(window, cx) == Some(panel);
        let commands = self.layouts.close(panel);
        self.send(commands);
        let terminal = self.panels.get(panel).and_then(|handle| handle.terminal());
        let shown = tree::shown(&before).any(|one| one == panel);
        let last_seen = terminal.filter(|_| shown);
        let last_seen = last_seen.and_then(|terminal| terminal.read(cx).last_seen());
        if let Some(terminal) = terminal.and_then(|terminal| terminal.read(cx).terminal()) {
            let gone = |about| match about {
                About::Failed(request) => request.terminal() == Some(terminal),
                _ => false,
            };
            self.dismiss_if(gone, cx);
        }
        self.panels.remove(panel);
        let Some(after) = self.layouts.current().filter(|after| **after != before) else {
            return;
        };
        let heir = tree::heir(&before, after, panel);
        // Si era el único, hay uno nuevo.
        let new = after
            .panels()
            .find(|one| !before.panels().any(|old| old == *one));
        if let Some(new) = new.copied() {
            self.arrive(new, cx);
        }
        if let Some((view, place)) = last_seen {
            self.leave(Gone::Terminal(view, place), cx);
        }
        self.apply(window, cx);
        if focused {
            self.focus(heir, window, cx);
        }
    }

    /// Un terminal ha acabado bien: su panel se cierra.
    ///
    /// Menos si con eso se abriría otro, que con un shell que se muere solo haría lo mismo.
    /// Entonces se queda parado, y lo vuelve a abrir el usuario. Pasa con el único terminal de
    /// la superficie, que al cerrarse deja uno nuevo, y con el que tapa una pestaña que
    /// nadie ha elegido todavía. En ese segundo caso, si el usuario ha tecleado algo en el
    /// que acaba (`typed`), como `exit`, sí se cierra: el siguiente espera a que teclee en
    /// él, así que no se abren en cadena.
    fn on_finished(
        &mut self,
        panel: PanelSpec,
        typed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = self.layouts.current();
        // Si acaba mientras se ve otra superficie, lo que se ve no cambia.
        let shown = current.filter(|spec| spec.panels().any(|one| *one == panel));
        let stays = shown.is_some_and(|spec| match Layouts::rest(self.surface(), spec, panel) {
            Some(after) => !typed && tree::shown(&after).any(|one| self.is_unopened(one, cx)),
            None => true,
        });
        if !stays {
            self.close(panel, window, cx);
        }
    }

    /// Si es un terminal que se abrirá en cuanto se pinte con sitio.
    fn is_unopened(&self, panel: PanelSpec, cx: &App) -> bool {
        let terminal = self.panels.get(panel).and_then(|handle| handle.terminal());
        terminal.is_some_and(|terminal| terminal.read(cx).is_unopened())
    }

    /// Hace una acción de la lista.
    ///
    /// Si no se repite con la tecla apretada, hay que saber si esta pulsación lo es, y a la
    /// acción GPUI no se lo dice: sí al evento de la tecla, que le llega a
    /// [`on_key_down`](Self::on_key_down) si la acción lo deja pasar. Por eso se apunta, se
    /// deja pasar y se hace al acabar el reparto. Sin tecla, como desde un menú, no hay
    /// evento, y se hace igual.
    ///
    /// Con la paleta abierta, su atajo la cierra y se hace lo mismo que sin ella. Con una
    /// pregunta, igual: se queda sin contestar.
    fn act(&mut self, entry: &'static Entry, window: &mut Window, cx: &mut Context<Self>) {
        if self.asked.is_some() || entry.by_view {
            // Es de otro atajo con la misma tecla, uno que pierde: GPUI los prueba todos
            // mientras se deje pasar. O la tenía que atender la vista de un panel, y ahora
            // no hay ninguna.
            cx.propagate();
        } else if entry.repeats {
            self.close_overlay(None, window, cx);
            (entry.run)(self, window, cx);
        } else {
            self.asked = Some(entry);
            cx.propagate();
            cx.defer_in(window, |shell, window, cx| {
                if let Some(entry) = shell.asked.take() {
                    if entry.name != PALETTE {
                        shell.close_overlay(None, window, cx);
                    }
                    (entry.run)(shell, window, cx);
                }
            });
        }
    }

    /// La tecla de la acción que se acaba de pedir. No sigue hacia el terminal, y si es una
    /// repetición, la acción no se hace. Tampoco sigue la que ha abierto o cerrado la paleta
    /// mientras no se suelte: ni el Intro que elige va al terminal, ni la letra de su atajo,
    /// si se suelta antes Ctrl, al campo.
    fn on_key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(entry) = self.asked {
            cx.stop_propagation();
            if event.is_held || self.is_held_still(event, cx) {
                self.asked = None;
            } else if entry.name == PALETTE {
                self.held_key = Some(event.keystroke.key.clone());
            }
        } else if self.is_held_still(event, cx) {
            cx.stop_propagation();
        }
    }

    /// El panel desde el que se hacen las cosas: el que tiene el foco, y si no lo tiene
    /// ninguno, el de delante.
    fn here(&self, window: &Window, cx: &App) -> Option<PanelSpec> {
        let front = || tree::front(self.layouts.current()?, self.surface());
        self.focused(window, cx).or_else(front)
    }

    /// Abre un terminal donde diga `place`, visto desde el panel que tiene el foco, y se
    /// lo da ([`beside`](Self::beside)). Empieza en la carpeta de ese panel, si es un terminal
    /// que ha dicho cuál es.
    pub(crate) fn open_terminal(
        &mut self,
        place: Place,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(here) = self.here(window, cx) else {
            return;
        };
        let Some((beside, place)) = self.beside(here, place) else {
            return;
        };
        let new = PanelSpec::new(self.layouts.new_id(), PanelKind::Terminal);
        let folder = self.panels.get(here).and_then(|handle| handle.terminal());
        let folder = folder.and_then(|terminal| terminal.read(cx).folder());
        if !self.put(new, beside, place, window, cx) {
            return;
        }
        if let Some(terminal) = self.panels.get(new).and_then(|handle| handle.terminal()) {
            let (settings, shell) = (&self.settings.settings, self.shell_name());
            terminal.update(cx, |terminal, cx| {
                terminal.start_in(settings, shell, folder, cx);
            });
        }
        self.focus(Some(new), window, cx);
    }

    /// Junto a qué va un terminal que se abre desde `here`, y dónde. Al dividir, junto a él. En una
    /// pestaña, con los suyos ([`tree::home`]): desde la barra de sesiones la taparía.
    pub(crate) fn beside(&self, here: PanelSpec, place: Place) -> Option<(PanelSpec, Place)> {
        match place {
            Place::Tab => tree::home(self.layouts.current()?, Some(here)),
            Place::Right | Place::Below => Some((here, place)),
        }
    }

    /// Pone `new` en la disposición que se ve, donde diga `place` visto desde `beside`. Dice si
    /// se ha puesto: si no cabe, avisa.
    fn put(
        &mut self,
        new: PanelSpec,
        beside: PanelSpec,
        place: Place,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(spec) = self.layouts.current() else {
            return false;
        };
        let spec = match tree::with(spec, new, beside, place) {
            Ok(spec) => spec,
            Err(error) => {
                self.does_not_fit(&error, cx);
                return false;
            }
        };
        let commands = self.layouts.change(spec);
        self.send(commands);
        self.dismiss(About::Undone, cx);
        self.arrive(new, cx);
        self.apply(window, cx);
        true
    }

    /// `panel` se acaba de abrir: lo de dentro entra deslizándose.
    fn arrive(&self, panel: PanelSpec, cx: &App) {
        let passage = Passage::start(motion::DURATION_SLOW, cx);
        self.entering.borrow_mut().insert(panel, passage);
    }

    fn does_not_fit(&mut self, error: &LayoutError, cx: &mut Context<Self>) {
        let text = format!("No se puede, porque no cabe: {error}");
        self.notify(About::Undone, text, cx);
    }

    pub(crate) fn close_focused(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(panel) = self.focused(window, cx) {
            self.request_close(panel, window, cx);
        }
    }

    /// Pasa a la pestaña siguiente del grupo que tiene el foco, o a la anterior.
    pub(crate) fn turn_tab(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(here), Some(spec)) = (self.here(window, cx), self.layouts.current()) else {
            return;
        };
        if let Some(next) = tree::turn(spec, here, forward) {
            self.bring(next, window, cx);
        }
    }

    /// Enseña un panel de la disposición que se ve, aunque lo tape otra pestaña, y le da el
    /// foco.
    fn bring(&mut self, panel: PanelSpec, window: &mut Window, cx: &mut Context<Self>) {
        let Some(handle) = self.panels.get(panel) else {
            return;
        };
        let id = handle.panel_id(cx);
        // La elige el dock, como al pulsarla: el subrayado se desliza, y avisa para que se
        // guarde. Si ya es la que se ve, no hace nada.
        (self.area).update(cx, |area, cx| area.select_panel(id, window, cx));
        self.focus(Some(panel), window, cx);
    }

    /// Lleva el foco al panel que hay a ese lado del que lo tiene.
    pub(crate) fn focus_side(&mut self, side: Side, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.layouts.current().zip(self.here(window, cx));
        let panel = current.and_then(|(spec, here)| tree::neighbor(spec, here, side));
        self.focus(panel, window, cx);
    }

    /// Devuelve la superficie que se ve a la disposición de fábrica, con todos sus terminales y
    /// sus sesiones ([`Layouts::reset`]). El panel que tiene el foco se sigue viendo, y con él. Si
    /// es el de una zona que la de fábrica no lleva, y que por eso se quita, pasa al de delante.
    pub(crate) fn reset_layout(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let here = self.here(window, cx);
        match self.layouts.reset(here) {
            Ok(commands) => {
                self.send(commands);
                self.dismiss(About::Undone, cx);
                self.apply(window, cx);
            }
            Err(error) => self.does_not_fit(&error, cx),
        }
    }

    fn send(&self, commands: Vec<Command>) {
        for command in commands {
            (self.send)(command);
        }
    }

    /// Lleva al dock la disposición que toca. Los paneles que ya estaban son los mismos.
    fn apply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(spec) = self.layouts.current() else {
            return;
        };
        // Los grupos de pestañas son otros: una pestaña a medio arrastrar ya no tiene de
        // dónde salir ni dónde caer.
        cx.stop_active_drag(window);
        let made = self.panels.ensure(spec.panels().copied(), window, cx);
        for (panel, terminal) in made {
            self.adopt(panel, &terminal, window, cx);
        }
        let measured = self.area.read(cx).bounds().size;
        let state = convert::to_dock(spec, self.surface(), measured);
        let layout = convert::layout(&state.center, self.panels.live(), cx);
        self.area
            .update(cx, |area, cx| area.set_center(layout, window, cx));
        cx.notify();
        self.follow(window, cx);
    }

    /// Un terminal nuevo, que todavía no se ha pintado.
    fn adopt(
        &self,
        panel: PanelSpec,
        terminal: &Entity<TerminalPanel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (settings, shell) = (&self.settings.settings, self.shell_name());
        terminal.update(cx, |terminal, cx| {
            terminal.start_in(settings, shell, None, cx);
            terminal.follow(self.sessions.photo(), window, cx);
            terminal.set_ring(self.ring_of(panel), cx);
        });
        cx.subscribe_in(
            terminal,
            window,
            move |shell, _, wish: &Wish, window, cx| {
                shell.grant(panel, *wish, window, cx);
            },
        )
        .detach();
        cx.subscribe_in(
            terminal,
            window,
            move |shell, _, finished: &Finished, window, cx| {
                shell.on_finished(panel, finished.typed, window, cx);
            },
        )
        .detach();
        // En uno que ha acabado ya no se puede pegar.
        cx.observe(terminal, |shell, _, cx| {
            if shell.overlay.is_some() {
                cx.notify();
            }
        })
        .detach();
    }

    /// El dock se ha pintado. Si ha cambiado de tamaño, mira que siga repartido como dice
    /// la disposición, y si no, la vuelve a poner.
    ///
    /// GPUI Kit marca con 100 px justos lo que no ha medido todavía, y es también lo menos
    /// que puede medir un panel. Si uno mide eso de verdad cuando la ventana crece, el kit
    /// le apunta lo que mide en ese fotograma, que puede ser todo lo que ha crecido, y no
    /// avisa.
    fn on_dock_painted(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let measured = self.area.read(cx).bounds().size;
        let is_resized = std::mem::replace(&mut self.measured, measured) != measured;
        // Que cambie el foco no lo dice nadie, pero GPUI repinta la ventana entera.
        let focused = self.focused(window, cx);
        let is_moved = std::mem::replace(&mut self.sessions.focused, focused) != focused;
        if is_resized || is_moved {
            // Se está pintando, y ahora no se puede avisar de nada.
            cx.defer_in(window, Self::follow);
        }
        if is_resized {
            // Una división que está dentro de otra se puede enterar un fotograma más tarde,
            // y no hay más, una dentro de otra, que niveles.
            self.settling = LayoutSpec::MAX_DEPTH;
        }
        // Con un borde a medio arrastrar, el reparto todavía no es el de la disposición.
        if self.settling == 0 || cx.has_active_drag() {
            return;
        }
        self.settling -= 1;
        let Some(spec) = self.layouts.current() else {
            return;
        };
        let state = self.area.read(cx).dump(cx);
        if !convert::is_as_told(&state, self.surface(), spec) {
            cx.defer_in(window, Self::apply);
        }
    }

    /// El dock ha cambiado: lo ha hecho el usuario, o [`apply`](Self::apply), y entonces
    /// no hay nada que guardar.
    fn on_dock_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(before) = self.layouts.current().cloned() else {
            return;
        };
        let state = self.area.read(cx).dump(cx);
        match convert::to_spec(&state, self.surface(), Some(&before)) {
            Ok(after) => {
                let moved = !tree::same_shape(&before, &after);
                // La zona de los agentes no se queda más estrecha que su mínimo ni, si es una
                // barra, más ancha que su máximo.
                let is_as_told = convert::is_as_told(&state, self.surface(), &after);
                let commands = self.layouts.change(after);
                self.send(commands);
                if moved {
                    self.dismiss(About::Undone, cx);
                    // El dock reparte el sitio al mover un panel, pero sus medidas no
                    // siempre son las que pinta, y al cambiar después la ventana de
                    // tamaño saltaría a otras. Se le vuelven a dar.
                    self.apply(window, cx);
                    self.focus(self.dragged.take(), window, cx);
                } else if is_as_told {
                    self.follow(window, cx);
                } else {
                    self.apply(window, cx);
                }
            }
            // Lo que no cabe no se podría guardar, y al reabrir faltaría: se deshace.
            Err(error) => {
                let text = format!("Se ha deshecho el último cambio: {error}");
                self.notify(About::Undone, text, cx);
                self.apply(window, cx);
            }
        }
    }

    /// Un evento del núcleo. Los de los terminales que no son de esta ventana no cuentan.
    pub(crate) fn on_event(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            Event::LayoutLoaded { surface, layout } => {
                self.on_loaded(surface, layout, window, cx);
            }
            Event::LayoutSaved { surface } => {
                self.layouts.answered(surface, true);
                self.dismiss(About::Stored(surface), cx);
            }
            Event::Settings(loaded) => {
                self.on_settings(loaded, cx);
                // Con otra letra, una sesión nueva mide otra cosa.
                self.follow(window, cx);
            }
            Event::Shells(shells) => {
                self.first_shell = shells.into_iter().next().map(|shell| shell.name.into());
                self.tell_terminals(cx);
            }
            Event::Opened { terminal, screen } => {
                if let Some(panel) = self.terminal(terminal, cx) {
                    panel.update(cx, |panel, cx| panel.opened(terminal, screen, window, cx));
                }
            }
            Event::Updated { terminal, update } => {
                let applied = self.terminal(terminal, cx).map_or(Ok(()), |panel| {
                    panel.update(cx, |panel, cx| panel.updated(update, cx))
                });
                if applied.is_err() {
                    self.listen_again(window, cx);
                }
            }
            Event::TextRead {
                terminal,
                span,
                text,
            } => {
                if let Some(panel) = self.terminal(terminal, cx) {
                    panel.update(cx, |panel, cx| panel.text_read(span, text, cx));
                    self.dismiss(About::Failed(Request::ReadText(terminal)), cx);
                }
            }
            Event::Error(error) => self.on_error(&error, window, cx),
            Event::Lost(_) => {
                let commands = self.layouts.lost();
                self.send(commands);
                self.stop_waiting(window, cx);
            }
            Event::Sessions(photo) => self.on_sessions(photo, window, cx),
            // Al pararse el núcleo se cierra la ventana.
            Event::Stopped => self.forget_sessions(window, cx),
            // Son respuestas a lo que pregunta quien abre la ventana, y a lo que pide la barra
            // de sesiones.
            Event::SurfaceLoaded { .. }
            | Event::MainSurfaceLoaded { .. }
            | Event::SessionCreated { .. }
            | Event::WouldLose { .. }
            | Event::Agents(_)
            | Event::FolderLooked { .. } => {}
        }
    }

    /// El panel de ese terminal, si es de esta ventana.
    fn terminal(&self, terminal: TerminalId, cx: &App) -> Option<Entity<TerminalPanel>> {
        let mut panels = self.panels.terminals();
        panels.find(|panel| panel.read(cx).owns(terminal)).cloned()
    }

    fn on_settings(&mut self, loaded: Arc<LoadedSettings>, cx: &mut Context<Self>) {
        let before = std::mem::replace(&mut self.settings, loaded);
        let settings = &self.settings.settings;
        tg_ui::set_appearance(settings.appearance, cx);
        // Solo hace falta para el título, y mirarlo es recorrer el `PATH`.
        if settings.shell.is_none() && !self.asked_shells {
            self.asked_shells = true;
            (self.send)(Command::DetectShells);
        }
        if settings.keybindings != before.settings.keybindings {
            self.bind_keys(cx);
        }
        self.tell_terminals(cx);
        self.tell_problems(cx);
    }

    /// Pone los atajos de los ajustes. Son los de toda la app: con dos ventanas, las dos
    /// ponen los mismos.
    fn bind_keys(&mut self, cx: &mut Context<Self>) {
        self.key_problems = keys::bind(&self.settings.settings.keybindings, cx);
    }

    /// Cómo se llama el shell que abren los ajustes.
    fn shell_name(&self) -> Option<SharedString> {
        let Some(shell) = &self.settings.settings.shell else {
            return self.first_shell.clone();
        };
        let name = Path::new(shell.program()).file_stem()?;
        Some(name.to_string_lossy().into_owned().into())
    }

    /// Les dice a todos los terminales los ajustes que hay.
    fn tell_terminals(&self, cx: &mut Context<Self>) {
        let shell = self.shell_name();
        for terminal in self.panels.terminals() {
            terminal.update(cx, |terminal, cx| {
                terminal.set_settings(&self.settings.settings, shell.clone(), cx);
            });
        }
    }

    /// Avisa de lo que no vale de los ajustes, y quita el aviso cuando ya vale todo.
    fn tell_problems(&mut self, cx: &mut Context<Self>) {
        let mut problems: Vec<_> = self
            .settings
            .problems
            .iter()
            .map(ToString::to_string)
            .collect();
        problems.extend_from_slice(&self.key_problems);
        let text = match problems.as_slice() {
            [] => return self.dismiss(About::Settings, cx),
            [one] => format!("Hay un error en los ajustes. {}", capitalized(one)),
            [first, ..] => format!(
                "Hay {} errores en los ajustes. El primero: {first}",
                problems.len()
            ),
        };
        self.notify(About::Settings, text, cx);
    }

    fn on_loaded(
        &mut self,
        surface: Surface,
        layout: Option<LayoutSpec>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.layouts.loaded(surface, layout) {
            let commands = self.layouts.drop_repeated_sessions();
            self.send(commands);
            self.apply(window, cx);
            self.focus_front(window, cx);
        }
    }

    fn on_error(&mut self, error: &Error, window: &mut Window, cx: &mut Context<Self>) {
        match error.request {
            Request::LoadLayout(surface) if !self.layouts.is_loaded(surface) => {
                let text = capitalized(&format!("{error}. Se usa la de fábrica"));
                self.notify(About::Stored(surface), text, cx);
                self.on_loaded(surface, None, window, cx);
            }
            Request::SaveLayout(surface) => {
                self.layouts.answered(surface, false);
                self.notify(About::Stored(surface), capitalized(&error.to_string()), cx);
            }
            // Una ya estaba leída, y las otras las pide quien abre la ventana.
            Request::LoadLayout(_) | Request::LoadSurface | Request::LoadMainSurface => {}
            request if request.session().is_some() || request == Request::LoadSessions => {
                if self.on_session_error(error, window, cx) {
                    self.tell(error, cx);
                }
            }
            request => {
                if let Some(terminal) = request.terminal() {
                    // Uno que ya no está es una orden que se ha cruzado con su cierre.
                    let Some(panel) = self.terminal(terminal, cx) else {
                        return;
                    };
                    let is_told = panel.update(cx, |panel, cx| panel.failed(error, cx));
                    // Copiar es lo único que se echa de menos de uno cerrado: el de una sesión
                    // que se ha parado se sigue viendo.
                    if is_told || (error.gone && !matches!(request, Request::ReadText(_))) {
                        return;
                    }
                }
                self.tell(error, cx);
            }
        }
    }

    /// Avisa de algo que no se ha podido hacer y que no ha pedido esta vista, sino quien
    /// abre la ventana: leer qué superficie se veía o cuál se eligió, o probar a guardarla. Los
    /// demás errores le llegan solos.
    pub fn tell(&mut self, error: &Error, cx: &mut Context<Self>) {
        let text = capitalized(&error.to_string());
        self.notify(About::Failed(error.request), text, cx);
    }

    /// Pone un aviso, en lugar del que hubiera de lo mismo. Uno idéntico se queda como
    /// está: no vuelve a entrar.
    fn notify(&mut self, about: About, text: String, cx: &mut Context<Self>) {
        let same = |notice: &Notice| notice.about == about && notice.text == text;
        if self.notices.iter().any(same) {
            return;
        }
        self.notices.retain(|notice| notice.about != about);
        self.arrivals += 1;
        self.notices.push(Notice {
            about,
            text: text.into(),
            arrival: self.arrivals,
            cross: Fade::default(),
        });
        cx.notify();
    }

    fn dismiss(&mut self, about: About, cx: &mut Context<Self>) {
        self.dismiss_if(|one| one == about, cx);
    }

    fn dismiss_if(&mut self, gone: impl Fn(About) -> bool, cx: &mut Context<Self>) {
        let last = self.notices.len().saturating_sub(1);
        let notices = std::mem::take(&mut self.notices);
        for (index, notice) in notices.into_iter().enumerate() {
            if gone(notice.about) {
                self.leave(Gone::Notice(notice.text, last - index), cx);
                cx.notify();
            } else {
                self.notices.push(notice);
            }
        }
    }

    /// El panel a la vista que tiene el foco, él o algo de dentro. Con algo abierto encima, el
    /// que lo tenía.
    fn focused(&self, window: &Window, cx: &App) -> Option<PanelSpec> {
        let mut shown = tree::shown(self.layouts.current()?);
        if let Some(open) = &self.overlay {
            return shown.find(|panel| *panel == open.from);
        }
        shown.find(|panel| {
            (self.panels.get(*panel)).is_some_and(|handle| handle.has_focus(window, cx))
        })
    }

    /// Le da el foco a `panel`, que está a la vista, si es que hay alguno. Si ya lo tiene,
    /// puede tenerlo en algo de dentro, y ahí se queda. Con algo abierto encima, lo tendrá
    /// cuando se cierre.
    fn focus(&mut self, panel: Option<PanelSpec>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = panel.filter(|_| panel != self.focused(window, cx)) else {
            return;
        };
        if let Some(open) = &mut self.overlay {
            open.now_from(panel);
            cx.notify();
        } else if let Some(handle) = self.panels.get(panel) {
            handle.target(cx).focus(window, cx);
        }
    }

    fn focus_front(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.layouts.current();
        let front = current.and_then(|spec| tree::front(spec, self.surface()));
        self.focus(front, window, cx);
    }

    /// Lo que tenía el foco ya no está en la ventana. Sin foco las teclas no llegan a
    /// ningún panel, así que vuelve al panel en el que estaba, y si tampoco se ve, al de
    /// delante.
    fn on_focus_lost(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(spec) = self.layouts.current() else {
            return;
        };
        let around: Option<FocusHandle> = window.focus_lost_restore_target(cx);
        let panel = around.and_then(|around| {
            tree::shown(spec).find(|panel| {
                (self.panels.get(*panel)).is_some_and(|handle| *handle.outer() == around)
            })
        });
        let panel = panel.or_else(|| tree::front(spec, self.surface()));
        if let Some(handle) = panel.and_then(|panel| self.panels.get(panel)) {
            handle.target(cx).focus(window, cx);
        }
    }

    /// Un aviso, en una tira debajo del dock.
    ///
    /// Va fuera del dock y no encima: encima taparía la última línea de un terminal.
    fn strip(
        &self,
        index: usize,
        notice: &Notice,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let about = notice.about;
        let over = cx.listener(move |shell, is_over, _, cx| {
            let mut notices = shell.notices.iter_mut();
            if let Some(notice) = notices.find(|notice| notice.about == about) {
                notice.cross.turn(*is_over, motion::DURATION_FAST, cx);
                cx.notify();
            }
        });
        let cross = Self::notice_cross(notice.cross.step(window, cx), cx)
            .id(("dismiss", index))
            .debug_selector(move || format!("dismiss-{index}"))
            .role(Role::Button)
            .aria_label("Quitar el aviso")
            .on_hover(over)
            // El foco se queda en su panel.
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .on_click(cx.listener(move |shell, _, _, cx| shell.dismiss(about, cx)));
        let text = notice::spoken("text", Role::Alert, notice.text.clone());
        let strip = Self::notice(text, cross, cx).debug_selector(move || format!("notice-{index}"));
        notice::arrive(strip, ("notice", notice.arrival))
    }

    /// La tira de un aviso, con ese texto y esa cruz.
    fn notice(text: impl Styled + IntoElement, cross: impl IntoElement, cx: &App) -> Div {
        let theme = Theme::of(cx);
        notice::strip(cx)
            .h(sizes::STATUS_BAR_HEIGHT)
            .pl(sizes::ROW_PADDING_X)
            .child(notice::mark(IconName::CircleX, theme.status.error))
            .child(text.flex_1().min_w_0().truncate())
            .child(cross)
    }

    /// Lo que se ve de su cruz, con lo que se nota el ratón encima.
    fn notice_cross(hover: f32, cx: &App) -> Div {
        let text = Theme::of(cx).text;
        let (quiet, lit) = (Hsla::from(text.secondary), Hsla::from(text.primary));
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(sizes::HIT_AREA)
            .text_color(quiet.blend(lit.opacity(hover)))
            .child(Icon::new(IconName::Close).with_size(sizes::ICON_SMALL))
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.forget_moved(window, cx);
        let theme = Theme::of(cx);
        let shell = cx.entity();
        let notices = self.notices.iter().enumerate();
        let root = ACTIONS.iter().fold(div(), |root, entry| {
            let act = cx.listener(|shell, _, window, cx| shell.act(entry, window, cx));
            root.on_boxed_action(&*(entry.action)(), act)
        });
        // Lo que ocupa la ventana entera se guarda pintado: con un terminal escribiendo debajo,
        // la paleta no se vuelve a pintar.
        let overlay = self.overlay.as_ref().map(|open| {
            let whole = StyleRefinement::default().absolute().top_0().left_0();
            open.view.view().cached(whole.size_full())
        });
        root.key_context(keys::CONTEXT)
            .capture_key_down(cx.listener(Self::on_key_down))
            .capture_key_up(cx.listener(Self::on_key_up))
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .bg(theme.surface.base)
            .text_color(theme.text.primary)
            .text_size(sizes::TEXT.size)
            .line_height(sizes::TEXT.line_height)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(self.area.clone())
                    .children(self.leaving_terminals(cx))
                    .on_children_prepainted(move |_, window, cx| {
                        shell.update(cx, |shell, cx| shell.on_dock_painted(window, cx));
                    }),
            )
            .children(notices.map(|(index, notice)| self.strip(index, notice, window, cx)))
            .children(self.leaving_others(cx))
            .children(overlay)
    }
}
