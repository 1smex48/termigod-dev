//! El arranque y el cierre: qué se hace en cada momento, sin la ventana ni el núcleo, que se
//! los dan.
//!
//! **Al arrancar** se le pregunta al núcleo qué superficie se veía y cuál eligió el usuario como
//! pantalla principal, y con lo que conteste se sabe qué va en la ventana ([`Scene`]): los
//! paneles o, si todavía no ha elegido, el selector. Hasta entonces no se abre, y así nace con
//! todo dentro. Como lo primero que manda son los ajustes, sale ya con su tema.
//!
//! **El selector sale una vez.** Antes de enseñarlo se prueba a guardar donde se guardará lo que
//! se elija: si no se puede, van los paneles, y se dice. Si no, preguntaría en cada arranque.
//!
//! **Al cerrar** la última ventana, que desaparece al momento, se le dice al núcleo que
//! acabe y se espera a que lo haga: es cuando ya no queda ningún programa y está todo
//! guardado.

use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use gpui::{App, AppContext as _, Context, Entity, Subscription, WeakEntity};
use tg_core::{Command, Error, Event, Request};
use tg_settings::Keybindings;
use tg_types::{LayoutSpec, Surface};

use crate::perf::PerfLog;

/// La superficie de quien no tiene ninguna apuntada.
const FIRST: Surface = Surface::TerminalFirst;

/// Cuánto se espera a saber qué va en la ventana antes de abrirla vacía. Son milisegundos; es por
/// si el disco no contesta, o el núcleo tarda la primera vez.
const PATIENCE: Duration = Duration::from_secs(1);

/// Cuánto se espera al núcleo al cerrar: cinco segundos más de lo que tarda en rendirse él.
/// Con menos, el programa podría acabar antes de matar a uno que no hace caso. La ventana ya no
/// está, así que no molesta.
const CLOSE_PATIENCE: Duration = tg_core::MAX_CLOSE.saturating_add(Duration::from_secs(5));

/// Lo que va en la ventana.
#[derive(Debug, PartialEq)]
pub(crate) enum Scene {
    /// Los paneles.
    Panels {
        /// En la disposición de esta.
        surface: Surface,
        /// Lo que ha ido mal al arrancar, para decirlo en ellos.
        problems: Vec<Error>,
    },
    /// El selector de pantalla principal.
    Picker {
        /// La que se veía, que sale señalada.
        current: Surface,
        /// Las disposiciones que tiene guardadas el usuario, para dibujarlas.
        saved: HashMap<Surface, LayoutSpec>,
        /// Sus atajos.
        keybindings: Keybindings,
    },
}

/// Pone algo en la ventana, que se ha abierto vacía o se está abriendo. No hace nada si ya no está.
pub(crate) type Put = Box<dyn Fn(Scene, &mut App)>;
type Open = Box<dyn FnOnce(Option<Scene>, &mut App) -> Put>;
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
    /// Quién pone algo en ella. `None` si no se ha abierto.
    put: Option<Put>,
    end: End,
    /// Lo que se va sabiendo, hasta que se sabe qué va en la ventana.
    asked: Option<Asked>,
    keybindings: Keybindings,
    log: Option<Rc<PerfLog>>,
    closing: bool,
    _windows: Subscription,
}

/// Lo que ha contestado el núcleo.
#[derive(Default)]
struct Asked {
    /// La superficie que se veía.
    seen: Option<Surface>,
    /// Ya se ha probado a guardar donde se va a guardar la que se elija.
    has_tried: bool,
    saved: HashMap<Surface, LayoutSpec>,
    problems: Vec<Error>,
}

impl Session {
    /// Empieza a arrancar. Las órdenes para el núcleo van a `send`, y sus eventos se le dan a
    /// [`on_event`](Self::on_event). `open` abre la ventana, una sola vez, con lo que va en ella
    /// o, si no se sabe todavía, vacía, y da con qué ponerlo después; `end` acaba el programa. Si
    /// no se puede abrir, lo dice y acaba quien da `open`.
    pub(crate) fn start(
        send: impl Fn(Command) + 'static,
        open: impl FnOnce(Option<Scene>, &mut App) -> Put + 'static,
        end: impl Fn(Ending, &mut App) + 'static,
        log: Option<Rc<PerfLog>>,
        cx: &mut App,
    ) -> Entity<Self> {
        cx.new(|cx| {
            cx.spawn(async move |session: WeakEntity<Self>, cx| {
                cx.background_executor().timer(PATIENCE).await;
                _ = session.update(cx, |session, cx| session.open(None, cx));
            })
            .detach();
            let session = cx.weak_entity();
            let windows = cx.on_window_closed(move |cx, _| {
                if cx.windows().is_empty() {
                    _ = session.update(cx, Self::close);
                }
            });
            let mut session = Self {
                send: Box::new(send),
                open: Some(Box::new(open)),
                put: None,
                end: Box::new(end),
                asked: None,
                keybindings: Keybindings::default(),
                log,
                closing: false,
                _windows: windows,
            };
            session.ask();
            session
        })
    }

    pub(crate) fn on_event(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::Settings(loaded) => {
                tg_ui::set_appearance(loaded.settings.appearance, cx);
                self.keybindings = loaded.settings.keybindings.clone();
            }
            Event::SurfaceLoaded { surface } => {
                if let Some(asked) = &mut self.asked {
                    asked.seen = surface;
                }
            }
            Event::LayoutLoaded { surface, layout } => {
                if let Some(asked) = &mut self.asked {
                    asked.saved.extend(layout.map(|layout| (surface, layout)));
                }
            }
            Event::MainSurfaceLoaded { surface } => self.on_main_surface(surface, cx),
            Event::Error(error) => self.on_error(error, cx),
            // Entre lo perdido puede estar la respuesta que falta.
            Event::Lost(_) if self.asked.is_some() => self.ask(),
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
            // Lo demás es de los paneles y de la barra de sesiones, que escuchan por su cuenta, y de
            // los avisos, a los que les llega antes.
            _ => {}
        }
    }

    /// Le pregunta al núcleo lo que hace falta saber, desde el principio. Contesta en orden, así
    /// que con lo de [`LoadMainSurface`](Command::LoadMainSurface) está ya todo.
    fn ask(&mut self) {
        self.asked = Some(Asked::default());
        (self.send)(Command::LoadSurface);
        (self.send)(Command::LoadMainSurface);
    }

    /// Se sabe si el usuario ha elegido su pantalla principal, y cuál.
    fn on_main_surface(&mut self, chosen: Option<Surface>, cx: &mut Context<Self>) {
        let Some(mut asked) = self.asked.take() else {
            return;
        };
        if chosen.is_some() || !asked.problems.is_empty() {
            asked.seen = asked.seen.or(chosen);
            return self.show_panels(asked, cx);
        }
        let current = asked.seen.unwrap_or(FIRST);
        if asked.has_tried {
            let picker = Scene::Picker {
                current,
                saved: asked.saved,
                keybindings: self.keybindings.clone(),
            };
            self.show(picker, cx);
            return;
        }
        asked.has_tried = true;
        self.asked = Some(asked);
        // Es lo que ya hay, o lo que habría sin apuntar nada.
        (self.send)(Command::SaveSurface { surface: current });
        for surface in Surface::ALL {
            (self.send)(Command::LoadLayout { surface });
        }
        (self.send)(Command::LoadMainSurface);
    }

    fn on_error(&mut self, error: Error, cx: &mut Context<Self>) {
        let Some(asked) = &mut self.asked else {
            return;
        };
        match error.request {
            // Con la respuesta que viene detrás se decide.
            Request::LoadSurface | Request::SaveSurface => asked.problems.push(error),
            Request::LoadMainSurface => {
                asked.problems.push(error);
                if let Some(asked) = self.asked.take() {
                    self.show_panels(asked, cx);
                }
            }
            // De una disposición que no se entiende va el dibujo de la de fábrica, que es la que se
            // va a usar: los paneles la vuelven a leer, y lo dicen.
            _ => {}
        }
    }

    /// Los paneles, con lo que haya ido mal.
    ///
    /// Lo que había apuntado y no se entiende se sustituye por lo que se ve: el núcleo aparta el
    /// archivo, y la próxima vez no se dice. De la pantalla principal solo hay algo si el usuario
    /// ya la eligió, así que tampoco se le vuelve a preguntar. Si se está cerrando no queda dónde
    /// decirlo, y los archivos se dejan como están.
    fn show_panels(&mut self, asked: Asked, cx: &mut Context<Self>) {
        let surface = asked.seen.unwrap_or(FIRST);
        let problems = asked.problems;
        let mends = problems.iter().filter_map(|error| match error.request {
            Request::LoadSurface => Some(Command::SaveSurface { surface }),
            Request::LoadMainSurface => Some(Command::SaveMainSurface { surface }),
            _ => None,
        });
        let mends: Vec<_> = mends.collect();
        if self.show(Scene::Panels { surface, problems }, cx) {
            for mend in mends {
                (self.send)(mend);
            }
        }
    }

    /// Lo pone en la ventana, y la abre si no lo está. Dice si se ha puesto.
    fn show(&mut self, scene: Scene, cx: &mut Context<Self>) -> bool {
        if let Some(put) = &self.put {
            put(scene, cx);
        } else {
            self.open(Some(scene), cx);
        }
        self.put.is_some()
    }

    fn open(&mut self, scene: Option<Scene>, cx: &mut Context<Self>) {
        if self.closing {
            return;
        }
        if let Some(open) = self.open.take() {
            self.mark("opening");
            self.put = Some(open(scene, cx));
        }
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.closing, true) {
            return;
        }
        self.mark("closing");
        // Ya no hay dónde poner nada, y lo que se conteste no cuenta.
        self.asked = None;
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

    use gpui::{AnyWindowHandle, Empty, TestAppContext, Window};
    use tg_core::Error;
    use tg_settings::{Binding, LoadedSettings, Theme as ThemeSetting};
    use tg_types::preset;
    use tg_ui::Theme;
    use tg_vt::ColorScheme;

    use super::*;

    /// Una sesión con un núcleo de mentira, y una ventana vacía en lugar de la nuestra.
    struct Fixture {
        session: Entity<Session>,
        sent: Rc<RefCell<Vec<Command>>>,
        /// Las ventanas que se han abierto, con el tema que había.
        opened: Rc<RefCell<Vec<ColorScheme>>>,
        /// Lo que se ha puesto en ellas.
        shown: Rc<RefCell<Vec<Scene>>>,
        window: Rc<Cell<Option<AnyWindowHandle>>>,
        endings: Rc<RefCell<Vec<Ending>>>,
    }

    impl Fixture {
        fn new(cx: &mut TestAppContext) -> Self {
            cx.update(tg_ui::init);
            let sent: Rc<RefCell<Vec<_>>> = Rc::default();
            let opened: Rc<RefCell<Vec<_>>> = Rc::default();
            let shown: Rc<RefCell<Vec<_>>> = Rc::default();
            let endings: Rc<RefCell<Vec<_>>> = Rc::default();
            let window = Rc::new(Cell::new(None));
            let session = cx.update(|cx| {
                let send = {
                    let sent = Rc::clone(&sent);
                    move |command| sent.borrow_mut().push(command)
                };
                let open = {
                    let (opened, window) = (Rc::clone(&opened), Rc::clone(&window));
                    let shown = Rc::clone(&shown);
                    move |scene: Option<Scene>, cx: &mut App| {
                        opened.borrow_mut().push(Theme::of(cx).scheme);
                        open_empty(&window, cx);
                        shown.borrow_mut().extend(scene);
                        let put = move |scene, _: &mut App| shown.borrow_mut().push(scene);
                        Box::new(put) as Put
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

        /// Contesta a qué se veía y a cuál se eligió.
        fn answer(&self, seen: Option<Surface>, chosen: Option<Surface>, cx: &mut TestAppContext) {
            self.event(Event::SurfaceLoaded { surface: seen }, cx);
            self.event(Event::MainSurfaceLoaded { surface: chosen }, cx);
        }

        /// Se abre con los paneles, porque ya se ha elegido.
        fn usual(&self, cx: &mut TestAppContext) {
            self.answer(Some(FIRST), Some(FIRST), cx);
            assert_eq!(self.shown(), [panels(FIRST, [])]);
        }

        /// Lo que se ha mandado desde la última vez.
        fn sent(&self) -> Vec<Command> {
            std::mem::take(&mut *self.sent.borrow_mut())
        }

        /// Lo que se ha puesto en la ventana desde la última vez.
        fn shown(&self) -> Vec<Scene> {
            std::mem::take(&mut *self.shown.borrow_mut())
        }

        fn windows(&self) -> usize {
            self.opened.borrow().len()
        }

        fn close_window(&self, cx: &mut TestAppContext) {
            close(self.window.get().unwrap(), cx);
        }
    }

    /// Abre una ventana vacía, y la deja en `slot` cuando está.
    fn open_empty(slot: &Rc<Cell<Option<AnyWindowHandle>>>, cx: &mut App) {
        let slot = Rc::clone(slot);
        let build = move |window: &mut Window, cx: &mut App| {
            slot.set(Some(window.window_handle()));
            cx.new(|_| Empty)
        };
        tg_ui::open_window(Default::default(), build, cx).detach();
    }

    /// Otra ventana de la app, que no es la suya.
    fn open_other(cx: &mut TestAppContext) -> AnyWindowHandle {
        let slot = Rc::default();
        cx.update(|cx| open_empty(&slot, cx));
        cx.run_until_parked();
        slot.get().unwrap()
    }

    fn close(window: AnyWindowHandle, cx: &mut TestAppContext) {
        window
            .update(cx, |_, window, _| window.remove_window())
            .unwrap();
        cx.run_until_parked();
    }

    fn error(request: Request) -> Error {
        Error {
            request,
            detail: "roto".to_owned(),
            gone: false,
        }
    }

    fn failed(request: Request) -> Event {
        Event::Error(error(request))
    }

    fn panels<const N: usize>(surface: Surface, problems: [Request; N]) -> Scene {
        Scene::Panels {
            surface,
            problems: problems.map(error).into(),
        }
    }

    /// El selector de quien no tiene ninguna disposición guardada ni atajos.
    fn picker(current: Surface) -> Scene {
        Scene::Picker {
            current,
            saved: HashMap::new(),
            keybindings: Keybindings::default(),
        }
    }

    fn save(surface: Surface) -> Command {
        Command::SaveSurface { surface }
    }

    fn wait(time: Duration, cx: &mut TestAppContext) {
        cx.executor().advance_clock(time);
        cx.run_until_parked();
    }

    /// Lo que se le pregunta al núcleo al arrancar.
    const ASKED: [Command; 2] = [Command::LoadSurface, Command::LoadMainSurface];

    /// La prueba de guardar, y lo que hace falta para los dibujos.
    fn tries(surface: Surface) -> Vec<Command> {
        let layouts = Surface::ALL.map(|surface| Command::LoadLayout { surface });
        let ends = [
            vec![save(surface)],
            layouts.into(),
            vec![Command::LoadMainSurface],
        ];
        ends.concat()
    }

    #[gpui::test]
    fn se_abre_con_la_superficie_que_se_veia(cx: &mut TestAppContext) {
        let app = Fixture::new(cx);
        assert_eq!(app.sent(), ASKED);
        let surface = Some(Surface::AgentsFirst);
        app.event(Event::SurfaceLoaded { surface }, cx);
        // Todavía no se sabe si ya eligió.
        assert_eq!(app.windows(), 0);
        app.event(
            Event::MainSurfaceLoaded {
                surface: Some(FIRST),
            },
            cx,
        );
        assert_eq!(app.shown(), [panels(Surface::AgentsFirst, [])]);
        // Ni el plazo ni otra respuesta abren una segunda, ni cambian lo que hay.
        wait(PATIENCE, cx);
        app.answer(None, None, cx);
        app.event(failed(Request::LoadMainSurface), cx);
        app.event(Event::Lost(1), cx);
        assert_eq!(
            (app.windows(), app.shown(), app.sent()),
            (1, vec![], vec![])
        );
    }

    /// Si falta el archivo de la que se veía, vale la que se eligió.
    #[gpui::test]
    fn sin_la_que_se_veia_va_la_que_se_eligio(cx: &mut TestAppContext) {
        let app = Fixture::new(cx);
        app.answer(None, Some(Surface::AgentsFirst), cx);
        assert_eq!(app.shown(), [panels(Surface::AgentsFirst, [])]);
    }

    /// El selector sale si no se ha elegido nunca, también a quien ya usaba la app, y después de
    /// probar a guardar. Hasta entonces no hay ninguna ventana.
    #[gpui::test]
    fn si_no_se_ha_elegido_sale_el_selector(cx: &mut TestAppContext) {
        for seen in [None, Some(Surface::AgentsFirst), Some(Surface::EditorFirst)] {
            let cx = &mut TestAppContext::build(cx.dispatcher.clone(), None);
            let app = Fixture::new(cx);
            assert_eq!(app.sent(), ASKED);
            app.answer(seen, None, cx);
            let current = seen.unwrap_or(FIRST);
            assert_eq!((app.windows(), app.sent()), (0, tries(current)));
            app.event(Event::MainSurfaceLoaded { surface: None }, cx);
            assert_eq!(app.shown(), [picker(current)]);
            // Una vez, y sin guardar nada: eso, cuando se elija.
            wait(PATIENCE, cx);
            app.event(Event::MainSurfaceLoaded { surface: None }, cx);
            assert_eq!(
                (app.windows(), app.shown(), app.sent()),
                (1, vec![], vec![])
            );
        }
    }

    /// Con las disposiciones y los atajos del usuario. De una que no se entiende, no hay ninguna:
    /// ya lo dirán los paneles.
    #[gpui::test]
    fn el_selector_lleva_lo_del_usuario(cx: &mut TestAppContext) {
        let app = Fixture::new(cx);
        let mut loaded = LoadedSettings::default();
        let keys = [("ctrl+alt+k".parse().unwrap(), Binding::Unbound)];
        loaded.settings.keybindings = keys.into_iter().collect();
        let keybindings = loaded.settings.keybindings.clone();
        app.event(Event::Settings(Arc::new(loaded)), cx);
        app.answer(None, None, cx);
        let mine = preset(Surface::EditorFirst);
        for (surface, layout) in [(FIRST, Some(mine.clone())), (Surface::EditorFirst, None)] {
            app.event(Event::LayoutLoaded { surface, layout }, cx);
        }
        app.event(failed(Request::LoadLayout(Surface::AgentsFirst)), cx);
        app.event(Event::MainSurfaceLoaded { surface: None }, cx);
        let expected = Scene::Picker {
            current: FIRST,
            saved: [(FIRST, mine)].into(),
            keybindings,
        };
        assert_eq!(app.shown(), [expected]);
    }

    /// Donde no se puede guardar, preguntar sería hacerlo en cada arranque: van los paneles, y se
    /// dice.
    #[gpui::test]
    fn si_no_se_puede_guardar_no_sale_el_selector(cx: &mut TestAppContext) {
        let app = Fixture::new(cx);
        app.answer(Some(Surface::AgentsFirst), None, cx);
        app.sent();
        app.event(failed(Request::SaveSurface), cx);
        assert_eq!(app.windows(), 0);
        app.event(Event::MainSurfaceLoaded { surface: None }, cx);
        let expected = panels(Surface::AgentsFirst, [Request::SaveSurface]);
        assert_eq!(app.shown(), [expected]);
        // Volver a intentarlo no serviría de nada.
        assert_eq!(app.sent(), []);
    }

    #[gpui::test]
    fn si_no_se_entiende_se_empieza_de_nuevo(cx: &mut TestAppContext) {
        let app = Fixture::new(cx);
        app.sent();
        // El de otra cosa no es asunto suyo.
        app.event(failed(Request::WatchSettings), cx);
        app.event(failed(Request::LoadSurface), cx);
        assert_eq!(app.windows(), 0);
        // Sin haber elegido, tampoco sale el selector: la próxima vez.
        app.event(Event::MainSurfaceLoaded { surface: None }, cx);
        // Se dice en la ventana que se abre.
        assert_eq!(app.shown(), [panels(FIRST, [Request::LoadSurface])]);
        assert_eq!(app.sent(), [save(FIRST)]);
    }

    /// Si no se sabe cuál se eligió, se queda la que se veía, y no se vuelve a preguntar.
    #[gpui::test]
    fn si_no_se_entiende_la_elegida_vale_la_que_se_ve(cx: &mut TestAppContext) {
        let app = Fixture::new(cx);
        app.sent();
        let surface = Surface::AgentsFirst;
        app.event(
            Event::SurfaceLoaded {
                surface: Some(surface),
            },
            cx,
        );
        app.event(failed(Request::LoadMainSurface), cx);
        assert_eq!(app.shown(), [panels(surface, [Request::LoadMainSurface])]);
        assert_eq!(app.sent(), [Command::SaveMainSurface { surface }]);

        // Las dos a la vez.
        let cx = &mut TestAppContext::build(cx.dispatcher.clone(), None);
        let app = Fixture::new(cx);
        app.sent();
        let both = [Request::LoadSurface, Request::LoadMainSurface];
        for request in both {
            app.event(failed(request), cx);
        }
        assert_eq!(app.shown(), [panels(FIRST, both)]);
        let mends = [save(FIRST), Command::SaveMainSurface { surface: FIRST }];
        assert_eq!(app.sent(), mends);
    }

    #[gpui::test]
    fn si_se_sabe_tarde_que_no_se_entiende_se_dice_igual(cx: &mut TestAppContext) {
        let app = Fixture::new(cx);
        app.sent();
        wait(PATIENCE, cx);
        app.event(failed(Request::LoadSurface), cx);
        app.event(
            Event::MainSurfaceLoaded {
                surface: Some(Surface::AgentsFirst),
            },
            cx,
        );
        let expected = panels(Surface::AgentsFirst, [Request::LoadSurface]);
        assert_eq!((app.windows(), app.shown()), (1, vec![expected]));
        assert_eq!(app.sent(), [save(Surface::AgentsFirst)]);
    }

    #[gpui::test]
    fn cerrando_no_se_aparta_lo_que_no_se_entiende(cx: &mut TestAppContext) {
        let app = Fixture::new(cx);
        app.sent();
        wait(PATIENCE, cx);
        app.close_window(cx);
        app.event(failed(Request::LoadSurface), cx);
        app.event(failed(Request::LoadMainSurface), cx);
        assert_eq!((app.shown(), app.sent()), (vec![], vec![Command::Quit]));
    }

    /// Pasado el plazo se abre vacía, y lo que va en ella se pone cuando se sabe, tarde lo que
    /// tarde: el selector también.
    #[gpui::test]
    fn si_el_disco_no_contesta_se_abre_vacia(cx: &mut TestAppContext) {
        for chosen in [Some(FIRST), None] {
            let cx = &mut TestAppContext::build(cx.dispatcher.clone(), None);
            let app = Fixture::new(cx);
            app.event(
                Event::SurfaceLoaded {
                    surface: Some(Surface::AgentsFirst),
                },
                cx,
            );
            wait(PATIENCE - Duration::from_millis(1), cx);
            assert_eq!(app.windows(), 0);
            wait(Duration::from_millis(1), cx);
            assert_eq!((app.windows(), app.shown()), (1, vec![]));
            wait(PATIENCE * 60, cx);
            app.event(Event::MainSurfaceLoaded { surface: chosen }, cx);
            if chosen.is_none() {
                assert_eq!(app.shown(), []);
                app.event(Event::MainSurfaceLoaded { surface: None }, cx);
            }
            let expected = match chosen {
                Some(_) => panels(Surface::AgentsFirst, []),
                None => picker(Surface::AgentsFirst),
            };
            assert_eq!((app.windows(), app.shown()), (1, vec![expected]));
        }
    }

    /// Si se pierden eventos, entre ellos puede estar la respuesta: se pregunta otra vez, o la
    /// ventana se quedaría vacía.
    #[gpui::test]
    fn si_se_pierden_respuestas_se_vuelve_a_preguntar(cx: &mut TestAppContext) {
        let app = Fixture::new(cx);
        app.sent();
        app.event(Event::Lost(3), cx);
        assert_eq!(app.sent(), ASKED);
        app.answer(None, None, cx);
        assert_eq!(app.sent(), tries(FIRST));
        app.event(Event::Lost(3), cx);
        assert_eq!(app.sent(), ASKED);
        app.answer(None, None, cx);
        assert_eq!((app.sent(), app.windows()), (tries(FIRST), 0));
        app.event(Event::MainSurfaceLoaded { surface: None }, cx);
        assert_eq!(app.shown(), [picker(FIRST)]);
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
        app.usual(cx);
        assert_eq!(*app.opened.borrow(), [scheme]);
    }

    #[gpui::test]
    fn al_cerrar_la_ventana_se_espera_al_nucleo(cx: &mut TestAppContext) {
        let app = Fixture::new(cx);
        app.sent();
        app.usual(cx);
        app.close_window(cx);
        assert_eq!(app.sent(), [Command::Quit]);
        assert_eq!(*app.endings.borrow(), []);
        app.event(Event::Stopped, cx);
        assert_eq!(*app.endings.borrow(), [Ending::Closed]);
    }

    /// Con el selector delante también: se cierra sin elegir, y no se apunta nada.
    #[gpui::test]
    fn cerrar_el_selector_no_elige_nada(cx: &mut TestAppContext) {
        let app = Fixture::new(cx);
        app.answer(None, None, cx);
        app.event(Event::MainSurfaceLoaded { surface: None }, cx);
        assert_eq!(app.shown(), [picker(FIRST)]);
        app.sent();
        app.close_window(cx);
        assert_eq!(app.sent(), [Command::Quit]);
    }

    #[gpui::test]
    fn si_el_nucleo_se_para_solo_se_dice(cx: &mut TestAppContext) {
        let app = Fixture::new(cx);
        app.usual(cx);
        app.event(Event::Stopped, cx);
        assert_eq!(*app.endings.borrow(), [Ending::CoreLost]);
    }

    #[gpui::test]
    fn si_el_nucleo_se_para_antes_de_abrir_no_se_abre(cx: &mut TestAppContext) {
        let app = Fixture::new(cx);
        app.event(Event::Stopped, cx);
        assert_eq!(*app.endings.borrow(), [Ending::CoreLost]);
        wait(PATIENCE, cx);
        assert_eq!(app.windows(), 0);
    }

    #[gpui::test]
    fn no_se_acaba_mientras_quede_una_ventana(cx: &mut TestAppContext) {
        let app = Fixture::new(cx);
        app.sent();
        app.usual(cx);
        let other = open_other(cx);
        app.close_window(cx);
        assert_eq!(app.sent(), []);
        close(other, cx);
        assert_eq!(app.sent(), [Command::Quit]);
    }

    #[gpui::test]
    fn cerrando_ya_no_se_abre(cx: &mut TestAppContext) {
        let app = Fixture::new(cx);
        app.sent();
        // Una que no es la nuestra, y que se cierra antes de que el núcleo conteste.
        let other = open_other(cx);
        close(other, cx);
        app.answer(None, Some(FIRST), cx);
        wait(PATIENCE, cx);
        assert_eq!((app.windows(), app.sent()), (0, vec![Command::Quit]));
    }

    #[gpui::test]
    fn si_el_nucleo_no_acaba_se_acaba_sin_el(cx: &mut TestAppContext) {
        let app = Fixture::new(cx);
        app.sent();
        app.usual(cx);
        app.close_window(cx);
        wait(CLOSE_PATIENCE - Duration::from_millis(1), cx);
        assert_eq!(*app.endings.borrow(), []);
        wait(Duration::from_millis(1), cx);
        assert_eq!(*app.endings.borrow(), [Ending::Closed]);
        // Ni una segunda ventana ni una segunda despedida.
        assert_eq!(app.windows(), 1);
        assert_eq!(app.sent(), [Command::Quit]);
    }
}
