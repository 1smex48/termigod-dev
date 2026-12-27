//! El arranque y el cierre: qué se hace en cada momento, sin la ventana ni el núcleo, que se
//! los dan.
//!
//! **Al arrancar** se le pregunta al núcleo qué superficie se veía, y con lo que conteste se
//! abre la ventana. Como lo primero que manda son los ajustes, la ventana sale ya con su
//! tema.
//!
//! **Al cerrar** la última ventana, que desaparece al momento, se le dice al núcleo que
//! acabe y se espera a que lo haga: es cuando ya no queda ningún programa y está todo
//! guardado.

use std::rc::Rc;
use std::time::Duration;

use gpui::{App, AppContext as _, Context, Entity, Subscription, WeakEntity};
use tg_core::{Command, Error, Event, Request};
use tg_types::Surface;

use crate::perf::PerfLog;

/// La superficie de la primera vez. Hasta el hito 2 no hay dónde elegirla.
const FIRST: Surface = Surface::TerminalFirst;

/// Cuánto se espera a saber qué superficie se veía. Son milisegundos; es por si el disco no
/// contesta, para no quedarse sin ventana.
const SURFACE_PATIENCE: Duration = Duration::from_secs(1);

/// Cuánto se espera al núcleo al cerrar: cinco segundos más de lo que tarda en rendirse él.
/// Son dos plazos de cinco para el disco (`tg-core`, `engine.rs`) y dos de diez para los
/// terminales, que acaban a la vez: uno hasta que los mata y otro hasta que los da por
/// imposibles (`tg-term`, `actor.rs`). Con menos, el programa podría acabar antes de matar a
/// uno que no hace caso. La ventana ya no está, así que no molesta.
const CLOSE_PATIENCE: Duration = Duration::from_secs(5 + 5 + 10 + 10 + 5);

/// Enseña un error en la ventana abierta y dice qué superficie se ve en ella, o `None` si ya
/// no está.
pub(crate) type Tell = Box<dyn Fn(&Error, &mut App) -> Option<Surface>>;
type Open = Box<dyn FnOnce(Surface, &mut App) -> Option<Tell>>;
type End = Box<dyn Fn(Ending, &mut App)>;

/// Cómo acaba el programa.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ending {
    /// Se ha cerrado la ventana.
    Closed,
    /// El núcleo ha fallado con la ventana abierta: ya no hay terminales.
    CoreLost,
}

/// Una ejecución de la app.
pub(crate) struct Session {
    send: Box<dyn Fn(Command)>,
    /// Quién abre la ventana. `None` cuando ya se ha abierto, o ya no hay que abrirla.
    open: Option<Open>,
    /// Quién habla en ella. `None` si no se ha abierto.
    tell: Option<Tell>,
    end: End,
    log: Option<Rc<PerfLog>>,
    closing: bool,
    _windows: Subscription,
}

impl Session {
    /// Empieza a arrancar. Las órdenes para el núcleo van a `send`, y sus eventos se le dan a
    /// [`on_event`](Self::on_event). `open` abre la ventana, una sola vez, y da con qué decir
    /// algo en ella; `end` acaba el programa.
    pub(crate) fn start(
        send: impl Fn(Command) + 'static,
        open: impl FnOnce(Surface, &mut App) -> Option<Tell> + 'static,
        end: impl Fn(Ending, &mut App) + 'static,
        log: Option<Rc<PerfLog>>,
        cx: &mut App,
    ) -> Entity<Self> {
        send(Command::LoadSurface);
        cx.new(|cx| {
            cx.spawn(async move |session: WeakEntity<Self>, cx| {
                cx.background_executor().timer(SURFACE_PATIENCE).await;
                _ = session.update(cx, |session, cx| session.open(FIRST, cx));
            })
            .detach();
            let session = cx.weak_entity();
            let windows = cx.on_window_closed(move |cx, _| {
                if cx.windows().is_empty() {
                    _ = session.update(cx, Self::close);
                }
            });
            Self {
                send: Box::new(send),
                open: Some(Box::new(open)),
                tell: None,
                end: Box::new(end),
                log,
                closing: false,
                _windows: windows,
            }
        })
    }

    pub(crate) fn on_event(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::Settings(loaded) => tg_ui::set_appearance(loaded.settings.appearance, cx),
            Event::SurfaceLoaded { surface } => self.open(surface.unwrap_or(FIRST), cx),
            Event::Error(error) if error.request == Request::LoadSurface => {
                self.open(FIRST, cx);
                self.start_over(&error, cx);
            }
            Event::Stopped => {
                self.mark("stopped");
                // Sin núcleo, la ventana nacería muerta.
                self.open = None;
                let ending = if self.closing {
                    Ending::Closed
                } else {
                    Ending::CoreLost
                };
                (self.end)(ending, cx);
            }
            // Lo demás es de los paneles, que escuchan por su cuenta.
            _ => {}
        }
    }

    /// Lo que había apuntado no se entiende: se dice y se guarda la superficie que se ve. Al
    /// guardar, el núcleo aparta el archivo, y la próxima vez no se dice.
    ///
    /// La ventana puede llevar un rato abierta, si el núcleo ha contestado pasado el plazo:
    /// por eso no se guarda la primera, que puede no ser ya la que se ve. Y si se está
    /// cerrando, no queda dónde decirlo: el archivo se deja como está, y se dirá la próxima
    /// vez.
    fn start_over(&self, error: &Error, cx: &mut Context<Self>) {
        if !self.closing
            && let Some(surface) = self.tell.as_ref().and_then(|tell| tell(error, cx))
        {
            (self.send)(Command::SaveSurface { surface });
        }
    }

    fn open(&mut self, surface: Surface, cx: &mut Context<Self>) {
        if self.closing {
            return;
        }
        if let Some(open) = self.open.take() {
            self.mark("opening");
            self.tell = open(surface, cx);
            self.mark("open");
        }
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.closing, true) {
            return;
        }
        self.mark("closing");
        (self.send)(Command::Quit);
        cx.spawn(async move |session: WeakEntity<Self>, cx| {
            cx.background_executor().timer(CLOSE_PATIENCE).await;
            _ = session.update(cx, |session, cx| (session.end)(Ending::Closed, cx));
        })
        .detach();
    }

    fn mark(&self, name: &'static str) {
        if let Some(log) = &self.log {
            log.mark(name);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::sync::Arc;

    use gpui::{AnyWindowHandle, Empty, TestAppContext};
    use tg_core::Error;
    use tg_settings::{LoadedSettings, Theme as ThemeSetting};
    use tg_ui::Theme;
    use tg_vt::ColorScheme;

    use super::*;

    /// Una sesión con un núcleo de mentira, y una ventana vacía en lugar de la nuestra.
    struct Fixture {
        session: Entity<Session>,
        sent: Rc<RefCell<Vec<Command>>>,
        opened: Rc<RefCell<Vec<(Surface, ColorScheme)>>>,
        /// De qué eran los errores que se han enseñado en ella.
        told: Rc<RefCell<Vec<Request>>>,
        /// Lo que se ve en ella.
        shown: Rc<Cell<Option<Surface>>>,
        window: Rc<Cell<Option<AnyWindowHandle>>>,
        endings: Rc<RefCell<Vec<Ending>>>,
    }

    impl Fixture {
        fn new(cx: &mut TestAppContext) -> Self {
            cx.update(tg_ui::init);
            let sent: Rc<RefCell<Vec<_>>> = Rc::default();
            let opened: Rc<RefCell<Vec<_>>> = Rc::default();
            let told: Rc<RefCell<Vec<_>>> = Rc::default();
            let endings: Rc<RefCell<Vec<_>>> = Rc::default();
            let window = Rc::new(Cell::new(None));
            let shown = Rc::new(Cell::new(None));
            let session = cx.update(|cx| {
                let send = {
                    let sent = Rc::clone(&sent);
                    move |command| sent.borrow_mut().push(command)
                };
                let open = {
                    let (opened, window) = (Rc::clone(&opened), Rc::clone(&window));
                    let (told, shown) = (Rc::clone(&told), Rc::clone(&shown));
                    move |surface, cx: &mut App| {
                        opened.borrow_mut().push((surface, Theme::of(cx).scheme));
                        window.set(Some(open_empty(cx)));
                        shown.set(Some(surface));
                        let tell = move |error: &Error, _: &mut App| {
                            told.borrow_mut().push(error.request);
                            shown.get()
                        };
                        Some(Box::new(tell) as Tell)
                    }
                };
                let end = {
                    let endings = Rc::clone(&endings);
                    move |ending, _: &mut App| endings.borrow_mut().push(ending)
                };
                Session::start(send, open, end, None, cx)
            });
            Self {
                session,
                sent,
                opened,
                told,
                shown,
                window,
                endings,
            }
        }

        fn event(&self, event: Event, cx: &mut TestAppContext) {
            self.session
                .update(cx, |session, cx| session.on_event(event, cx));
            cx.run_until_parked();
        }

        fn opened(&self) -> Vec<Surface> {
            self.opened
                .borrow()
                .iter()
                .map(|(surface, _)| *surface)
                .collect()
        }

        fn close_window(&self, cx: &mut TestAppContext) {
            close(self.window.get().unwrap(), cx);
        }
    }

    fn open_empty(cx: &mut App) -> AnyWindowHandle {
        let window = cx.open_window(Default::default(), |_, cx| cx.new(|_| Empty));
        window.unwrap().into()
    }

    fn close(window: AnyWindowHandle, cx: &mut TestAppContext) {
        window
            .update(cx, |_, window, _| window.remove_window())
            .unwrap();
        cx.run_until_parked();
    }

    fn failed(request: Request) -> Event {
        Event::Error(Error {
            request,
            detail: "roto".to_owned(),
            gone: false,
        })
    }

    fn save(surface: Surface) -> Command {
        Command::SaveSurface { surface }
    }

    fn wait(time: Duration, cx: &mut TestAppContext) {
        cx.executor().advance_clock(time);
        cx.run_until_parked();
    }

    fn loaded(surface: Option<Surface>) -> Event {
        Event::SurfaceLoaded { surface }
    }

    #[gpui::test]
    fn se_abre_con_la_superficie_que_se_veia(cx: &mut TestAppContext) {
        let app = Fixture::new(cx);
        assert_eq!(*app.sent.borrow(), [Command::LoadSurface]);
        cx.run_until_parked();
        assert_eq!(app.opened(), []);
        app.event(loaded(Some(Surface::AgentsFirst)), cx);
        assert_eq!(app.opened(), [Surface::AgentsFirst]);
        // Ni el plazo ni otra respuesta abren una segunda.
        wait(SURFACE_PATIENCE, cx);
        app.event(loaded(None), cx);
        assert_eq!(app.opened(), [Surface::AgentsFirst]);
        assert_eq!(*app.sent.borrow(), [Command::LoadSurface]);
        assert_eq!(*app.told.borrow(), []);
    }

    #[gpui::test]
    fn la_primera_vez_va_el_terminal_delante(cx: &mut TestAppContext) {
        let app = Fixture::new(cx);
        app.event(loaded(None), cx);
        assert_eq!(app.opened(), [Surface::TerminalFirst]);
    }

    #[gpui::test]
    fn si_no_se_entiende_se_empieza_de_nuevo(cx: &mut TestAppContext) {
        let app = Fixture::new(cx);
        // El de otra cosa no es asunto suyo.
        app.event(failed(Request::WatchSettings), cx);
        assert_eq!(app.opened(), []);
        app.event(failed(Request::LoadSurface), cx);
        assert_eq!(app.opened(), [Surface::TerminalFirst]);
        // Se dice en la ventana que se abre.
        assert_eq!(*app.told.borrow(), [Request::LoadSurface]);
        let saved = save(Surface::TerminalFirst);
        assert_eq!(*app.sent.borrow(), [Command::LoadSurface, saved]);
    }

    #[gpui::test]
    fn si_se_sabe_tarde_que_no_se_entiende_se_dice_igual(cx: &mut TestAppContext) {
        let app = Fixture::new(cx);
        wait(SURFACE_PATIENCE, cx);
        // Mientras tanto se ha elegido otra, y no se pierde.
        app.shown.set(Some(Surface::AgentsFirst));
        app.event(failed(Request::LoadSurface), cx);
        assert_eq!(app.opened(), [Surface::TerminalFirst]);
        assert_eq!(*app.told.borrow(), [Request::LoadSurface]);
        let saved = save(Surface::AgentsFirst);
        assert_eq!(*app.sent.borrow(), [Command::LoadSurface, saved]);
    }

    #[gpui::test]
    fn cerrando_no_se_aparta_lo_que_no_se_entiende(cx: &mut TestAppContext) {
        let app = Fixture::new(cx);
        wait(SURFACE_PATIENCE, cx);
        app.close_window(cx);
        app.event(failed(Request::LoadSurface), cx);
        assert_eq!(*app.told.borrow(), []);
        assert_eq!(*app.sent.borrow(), [Command::LoadSurface, Command::Quit]);
    }

    #[gpui::test]
    fn si_el_disco_no_contesta_se_abre_igual(cx: &mut TestAppContext) {
        let app = Fixture::new(cx);
        wait(SURFACE_PATIENCE - Duration::from_millis(1), cx);
        assert_eq!(app.opened(), []);
        wait(Duration::from_millis(1), cx);
        assert_eq!(app.opened(), [Surface::TerminalFirst]);
    }

    #[gpui::test]
    fn la_ventana_nace_con_el_tema_de_los_ajustes(cx: &mut TestAppContext) {
        let app = Fixture::new(cx);
        let system = cx.update(|cx| Theme::of(cx).scheme);
        let (setting, scheme) = match system {
            ColorScheme::Light => (ThemeSetting::Dark, ColorScheme::Dark),
            ColorScheme::Dark => (ThemeSetting::Light, ColorScheme::Light),
        };
        let mut settings = LoadedSettings::default();
        settings.settings.appearance.theme = setting;
        app.event(Event::Settings(Arc::new(settings)), cx);
        app.event(loaded(None), cx);
        assert_eq!(*app.opened.borrow(), [(Surface::TerminalFirst, scheme)]);
    }

    #[gpui::test]
    fn al_cerrar_la_ventana_se_espera_al_nucleo(cx: &mut TestAppContext) {
        let app = Fixture::new(cx);
        app.event(loaded(None), cx);
        app.close_window(cx);
        assert_eq!(*app.sent.borrow(), [Command::LoadSurface, Command::Quit]);
        assert_eq!(*app.endings.borrow(), []);
        app.event(Event::Stopped, cx);
        assert_eq!(*app.endings.borrow(), [Ending::Closed]);
    }

    #[gpui::test]
    fn si_el_nucleo_se_para_solo_se_dice(cx: &mut TestAppContext) {
        let app = Fixture::new(cx);
        app.event(loaded(None), cx);
        app.event(Event::Stopped, cx);
        assert_eq!(*app.endings.borrow(), [Ending::CoreLost]);
    }

    #[gpui::test]
    fn si_el_nucleo_se_para_antes_de_abrir_no_se_abre(cx: &mut TestAppContext) {
        let app = Fixture::new(cx);
        app.event(Event::Stopped, cx);
        assert_eq!(*app.endings.borrow(), [Ending::CoreLost]);
        wait(SURFACE_PATIENCE, cx);
        assert_eq!(app.opened(), []);
    }

    #[gpui::test]
    fn no_se_acaba_mientras_quede_una_ventana(cx: &mut TestAppContext) {
        let app = Fixture::new(cx);
        app.event(loaded(None), cx);
        let other = cx.update(open_empty);
        app.close_window(cx);
        assert_eq!(*app.sent.borrow(), [Command::LoadSurface]);
        close(other, cx);
        assert_eq!(*app.sent.borrow(), [Command::LoadSurface, Command::Quit]);
    }

    #[gpui::test]
    fn cerrando_ya_no_se_abre(cx: &mut TestAppContext) {
        let app = Fixture::new(cx);
        // Una que no es la nuestra, y que se cierra antes de que el núcleo conteste.
        let other = cx.update(open_empty);
        close(other, cx);
        app.event(loaded(None), cx);
        wait(SURFACE_PATIENCE, cx);
        assert_eq!(app.opened(), []);
        assert_eq!(*app.sent.borrow(), [Command::LoadSurface, Command::Quit]);
    }

    #[gpui::test]
    fn si_el_nucleo_no_acaba_se_acaba_sin_el(cx: &mut TestAppContext) {
        let app = Fixture::new(cx);
        app.event(loaded(None), cx);
        app.close_window(cx);
        wait(CLOSE_PATIENCE - Duration::from_millis(1), cx);
        assert_eq!(*app.endings.borrow(), []);
        wait(Duration::from_millis(1), cx);
        assert_eq!(*app.endings.borrow(), [Ending::Closed]);
        // Ni una segunda ventana ni una segunda despedida.
        assert_eq!(app.opened().len(), 1);
        assert_eq!(app.sent.borrow().len(), 2);
    }
}
