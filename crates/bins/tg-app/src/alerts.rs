//! Los avisos del sistema: una sesión se ha puesto a esperar al usuario, o ha acabado lo que se le
//! pidió, y Termigod no está delante.
//!
//! - **Uno por sesión.** El nuevo ocupa el sitio del anterior, y se retira cuando deja de ser
//!   verdad: la sesión ya no está en eso, el usuario ha ido a ella, se cierra la ventana o acaba la
//!   app.
//! - **Con la ventana delante no sale ninguno**: lo que pasa ya se ve en ella.
//! - **No lleva nada de lo que escribe un agente**: ni su título, ni sus avisos, ni el mensaje de
//!   su estado. Van el nombre que le puso el usuario a la sesión, el del agente y qué pasa, con
//!   nuestras palabras. Un aviso se ve encima de cualquier cosa, también al compartir la pantalla.
//! - **Al pulsarlo**, la ventana pasa delante y se va a esa sesión, si sigue ahí.
//!
//! Aquí no se escucha al núcleo: los eventos los da quien ya lo hace, porque cada suscriptor
//! cuesta otro juego de pantallas de todos los terminales.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::SystemTime;

use gpui::{
    AnyWindowHandle, App, AppContext as _, Context, Entity, SharedString, Subscription,
    SystemNotification, Window,
};
use tg_core::session::{Phase, SessionInfo, Sessions};
use tg_core::{Event, Request};
use tg_settings::Notifications;
use tg_types::{SessionId, SessionState};
use tg_ui::{names, session_detail, session_label};

use crate::window::GoTo;

/// Quién es la app para el sistema, y cómo se llama. En Windows, el identificador junta en la barra
/// de tareas las ventanas con el acceso directo, y dice de quién es un aviso: tiene que ser el que
/// pone Velopack en el suyo, que es `velopack.` y el `PACK_ID` de `xtask/src/installer.rs`.
const INSTALLED: (&str, &str) = ("velopack.TermigodApp", "Termigod");
/// La de una compilación que no se puede instalar: así no se mezcla con la instalada.
const DEVELOPMENT: (&str, &str) = ("TermigodApp.Development", "Termigod (desarrollo)");

/// Le dice al sistema quién es la app. Antes de abrir ninguna ventana.
pub(crate) fn identify(cx: &App) {
    let (id, name) = identity(crate::VERSION);
    cx.set_app_identity(id, name);
}

/// La que le toca a esa versión. La 0.0.0 es la de quien compila sin decir ninguna, y con ella
/// `cargo xtask installer` se niega.
fn identity(version: &str) -> (&'static str, &'static str) {
    if version == "0.0.0" {
        DEVELOPMENT
    } else {
        INSTALLED
    }
}

/// De qué se avisa: el estado, y desde cuándo. Con otra hora es otra vez.
type Cause = (SessionState, Option<SystemTime>);

/// De qué habría que avisar de esa sesión, si es que hay de qué.
fn cause(session: &SessionInfo) -> Option<Cause> {
    match session.phase {
        Phase::Agent(
            state @ (SessionState::NeedsAnswer { .. } | SessionState::ReadyForReview { .. }),
        ) => Some((state, session.since)),
        _ => None,
    }
}

/// Si los ajustes piden avisar de ese estado.
fn is_wanted(state: SessionState, wanted: Notifications) -> bool {
    match wanted {
        Notifications::All => true,
        Notifications::Waiting => matches!(state, SessionState::NeedsAnswer { .. }),
        Notifications::Off => false,
    }
}

/// Lo que dice el aviso. El nombre de la sesión, que es lo único que ha escrito alguien, va en el
/// título: en Linux el texto de debajo puede llevar formato, y el título no.
fn notification(session: &SessionInfo, state: SessionState) -> SystemNotification {
    let agent = names::name(&session.agent_name);
    let label = session_label(state);
    let body = match session_detail(state) {
        Some(detail) => format!("{agent} · {label}. {detail}"),
        None => format!("{agent} · {label}"),
    };
    SystemNotification {
        tag: tag(session.id),
        title: names::name(&session.name).into(),
        body: body.into(),
        actions: Vec::new(),
    }
}

/// Con qué se reconoce el aviso de una sesión.
fn tag(session: SessionId) -> SharedString {
    session.get().to_string().into()
}

/// Los avisos de la app.
pub(crate) struct Alerts {
    wanted: Notifications,
    photo: Arc<Sessions>,
    /// Las sesiones que tienen uno puesto, y de qué es.
    shown: HashMap<SessionId, Cause>,
    /// La sesión con la que está el usuario, si está la ventana delante.
    current: Option<SessionId>,
    /// La ventana. Sin ella no se avisa de nada: no habría a dónde ir.
    place: Option<Place>,
    _closed: Subscription,
    _quitting: Subscription,
}

struct Place {
    window: AnyWindowHandle,
    is_in_front: bool,
    go_to: GoTo,
    _activation: Subscription,
}

/// A dónde lleva un aviso que se ha pulsado.
struct Pressed {
    window: AnyWindowHandle,
    go_to: GoTo,
    /// Su sesión, si sigue ahí.
    session: Option<SessionId>,
}

impl Alerts {
    /// Empieza a atender a lo que se pulsa. Avisa cuando sepa de qué ventana.
    pub(crate) fn start(cx: &mut App) -> Entity<Self> {
        let alerts = cx.new(|cx: &mut Context<Self>| {
            let this = cx.weak_entity();
            let closed = cx.on_window_closed(move |cx, id| {
                // Si ya no está, la app está acabando.
                _ = this.update(cx, |alerts, cx| {
                    let is_ours = |place: &mut Place| place.window.window_id() == id;
                    if alerts.place.take_if(is_ours).is_some() {
                        alerts.retire_all(cx);
                    }
                });
            });
            // Al apagar el equipo, la app acaba sin que se cierre antes la ventana.
            let quitting = cx.on_app_quit(|alerts, cx| {
                alerts.retire_all(cx);
                async {}
            });
            Self {
                wanted: Notifications::default(),
                photo: Arc::default(),
                shown: HashMap::new(),
                current: None,
                place: None,
                _closed: closed,
                _quitting: quitting,
            }
        });
        let this = alerts.downgrade();
        cx.on_system_notification_response(move |response, cx| {
            let pressed = this.read_with(cx, |alerts, _| alerts.pressed(&response.tag));
            // Con esto ya suelto: al ir a la sesión se le dice cuál es, y retira el aviso.
            if let Ok(Some(Pressed {
                window,
                go_to,
                session,
            })) = pressed
            {
                // Puede haberse cerrado mientras tanto.
                _ = window.update(cx, |_, window, cx| {
                    window.activate_window();
                    if let Some(session) = session {
                        go_to(session, window, cx);
                    }
                });
            }
        });
        alerts
    }

    /// La ventana en la que está todo, y con qué se va a una sesión en ella.
    pub(crate) fn watch(&mut self, window: &mut Window, go_to: GoTo, cx: &mut Context<Self>) {
        let activation = cx.observe_window_activation(window, |alerts, window, cx| {
            if let Some(place) = &mut alerts.place {
                place.is_in_front = window.is_window_active();
            }
            alerts.see(cx);
        });
        self.place = Some(Place {
            window: window.window_handle(),
            is_in_front: window.is_window_active(),
            go_to,
            _activation: activation,
        });
    }

    /// La sesión con la que está el usuario, la del panel que tiene el foco.
    pub(crate) fn set_current(&mut self, current: Option<SessionId>, cx: &mut Context<Self>) {
        self.current = current;
        self.see(cx);
    }

    pub(crate) fn on_event(&mut self, event: &Event, cx: &mut Context<Self>) {
        match event {
            Event::Settings(loaded) => self.wanted = loaded.settings.sessions.notifications,
            Event::Sessions(photo) => self.on_photo(Arc::clone(photo), cx),
            // Se ha caído quien las lleva: lo que decían puede no ser ya verdad.
            Event::Error(error) if error.request == Request::LoadSessions => self.retire_all(cx),
            Event::Stopped => self.retire_all(cx),
            _ => {}
        }
    }

    fn on_photo(&mut self, photo: Arc<Sessions>, cx: &mut Context<Self>) {
        let before = std::mem::replace(&mut self.photo, photo);
        let photo = Arc::clone(&self.photo);
        let is_away = self.place.as_ref().is_some_and(|place| !place.is_in_front);
        for session in &photo.list {
            let Some(now) = cause(session) else { continue };
            let is_new = before.get(session.id).and_then(cause) != Some(now);
            if is_new && is_away && is_wanted(now.0, self.wanted) {
                cx.show_system_notification(notification(session, now.0));
                self.shown.insert(session.id, now);
            }
        }
        // Los nuevos ya han ocupado el sitio del suyo: quedan los que ya no son verdad.
        let is_over = |(id, shown): (&SessionId, &Cause)| {
            let now = photo.get(*id).and_then(cause);
            (now != Some(*shown)).then_some(*id)
        };
        for session in self.shown.iter().filter_map(is_over).collect::<Vec<_>>() {
            self.retire(session, cx);
        }
    }

    /// Lo que el usuario tiene delante ya no hace falta decírselo.
    fn see(&mut self, cx: &mut Context<Self>) {
        let is_in_front = self.place.as_ref().is_some_and(|place| place.is_in_front);
        if let Some(session) = self.current.filter(|_| is_in_front) {
            self.retire(session, cx);
        }
    }

    /// A dónde se va al pulsar el aviso `tag`. `None` si ya no hay ventana.
    fn pressed(&self, tag: &str) -> Option<Pressed> {
        let session = tag.parse().ok().map(SessionId::new);
        let place = self.place.as_ref()?;
        Some(Pressed {
            window: place.window,
            go_to: Rc::clone(&place.go_to),
            session: session.filter(|session| self.photo.get(*session).is_some()),
        })
    }

    fn retire(&mut self, session: SessionId, cx: &App) {
        if self.shown.remove(&session).is_some() {
            // Soltar la tarea no lo deja a medias.
            drop(cx.dismiss_system_notification(&tag(session)));
        }
    }

    fn retire_all(&mut self, cx: &App) {
        for session in self.shown.keys().copied().collect::<Vec<_>>() {
            self.retire(session, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::time::{Duration, UNIX_EPOCH};

    use gpui::{Empty, SystemNotificationResponse, TestAppContext, VisualTestContext};
    use tg_core::Error;
    use tg_core::session::{Access, Stopped};
    use tg_settings::LoadedSettings;
    use tg_types::WaitReason;

    use super::*;
    use crate::testing::session;

    const WORKING: SessionState = SessionState::Working;
    const WAITING: SessionState = SessionState::NeedsAnswer { reason: None };
    const DONE: SessionState = SessionState::ReadyForReview { failed: false };
    const IDLE: SessionState = SessionState::Idle;

    /// Los avisos con una ventana vacía, que no tiene el foco, y un núcleo de mentira.
    struct Bench {
        alerts: Entity<Alerts>,
        window: VisualTestContext,
        /// Las sesiones a las que se ha ido.
        gone_to: Rc<RefCell<Vec<u64>>>,
        /// Cuántos avisos se han mirado ya.
        seen: usize,
    }

    impl Bench {
        fn new(cx: &mut TestAppContext) -> Self {
            cx.update(|cx| {
                tg_ui::init(cx);
                identify(cx);
            });
            let alerts = cx.update(Alerts::start);
            let gone_to: Rc<RefCell<Vec<_>>> = Rc::default();
            let go_to: GoTo = {
                let (gone_to, alerts) = (Rc::clone(&gone_to), alerts.clone());
                Rc::new(move |session, _, cx| {
                    gone_to.borrow_mut().push(session.get());
                    // Como la ventana de verdad, que dice con cuál está.
                    alerts.update(cx, |alerts, cx| alerts.set_current(Some(session), cx));
                })
            };
            let window = cx.add_window(|window, cx| {
                alerts.update(cx, |alerts, cx| alerts.watch(window, go_to, cx));
                Empty
            });
            Self {
                alerts,
                window: VisualTestContext::from_window(window.into(), cx),
                gone_to,
                seen: 0,
            }
        }

        fn event(&mut self, event: Event) {
            (self.alerts).update(&mut self.window, |alerts, cx| alerts.on_event(&event, cx));
            self.window.run_until_parked();
        }

        /// Las sesiones, cada una con su estado y desde qué segundo.
        fn photo<const N: usize>(&mut self, list: [(u64, SessionState, u64); N]) {
            let list = list.map(|(id, state, since)| {
                let mut one = session(id, Phase::Agent(state));
                one.since = Some(UNIX_EPOCH + Duration::from_secs(since));
                one
            });
            self.sessions(list.into());
        }

        fn sessions(&mut self, list: Vec<SessionInfo>) {
            let photo = Sessions {
                access: Access::Own,
                list,
                ..Sessions::default()
            };
            self.event(Event::Sessions(Arc::new(photo)));
        }

        fn wants(&mut self, wanted: Notifications) {
            let mut loaded = LoadedSettings::default();
            loaded.settings.sessions.notifications = wanted;
            self.event(Event::Settings(Arc::new(loaded)));
        }

        fn focus(&mut self, session: Option<u64>) {
            let session = session.map(SessionId::new);
            (self.alerts).update(&mut self.window, |alerts, cx| {
                alerts.set_current(session, cx);
            });
        }

        fn bring_to_front(&mut self) {
            self.window.update(|window, _| window.activate_window());
            self.window.run_until_parked();
        }

        /// Los que han salido desde la última vez: de qué sesión, y qué dicen debajo.
        fn new_ones(&mut self) -> Vec<(String, String)> {
            let shown = self
                .window
                .shown_system_notifications()
                .split_off(self.seen);
            self.seen += shown.len();
            let text = |one: SystemNotification| (one.tag.to_string(), one.body.to_string());
            shown.into_iter().map(text).collect()
        }

        /// De qué sesiones hay uno puesto.
        fn standing(&self) -> Vec<String> {
            let standing = self.window.delivered_system_notifications();
            standing.iter().map(|one| one.tag.to_string()).collect()
        }

        fn press(&mut self, tag: &str) {
            let tag = tag.to_owned().into();
            let action_id = None;
            (self.window).simulate_system_notification_response(SystemNotificationResponse {
                tag,
                action_id,
            });
            self.window.run_until_parked();
        }

        fn is_in_front(&mut self) -> bool {
            self.window.update(|window, _| window.is_window_active())
        }
    }

    fn waits(id: &str) -> (String, String) {
        let body = "Claude Code · necesita respuesta";
        (id.to_owned(), body.to_owned())
    }

    fn done(id: &str) -> (String, String) {
        let body = "Claude Code · lista para revisar";
        (id.to_owned(), body.to_owned())
    }

    /// Cada vez que se pone a esperar o acaba, uno; y si sigue igual, ninguno más. De otro estado
    /// no se avisa.
    #[gpui::test]
    fn avisa_al_ponerse_a_esperar_y_al_acabar(cx: &mut TestAppContext) {
        let mut bench = Bench::new(cx);
        bench.photo([(1, WORKING, 1), (2, IDLE, 1), (3, SessionState::Unknown, 1)]);
        assert_eq!(bench.new_ones(), []);
        bench.photo([(1, WAITING, 2), (2, IDLE, 1), (3, DONE, 2)]);
        assert_eq!(bench.new_ones(), [waits("1"), done("3")]);
        assert_eq!(bench.standing(), ["1", "3"]);
        // La misma foto, y una en la que cambia otra cosa.
        bench.photo([(1, WAITING, 2), (2, IDLE, 1), (3, DONE, 2)]);
        bench.photo([(1, WAITING, 2), (2, WORKING, 3), (3, DONE, 2)]);
        assert_eq!(bench.new_ones(), []);

        // El nuevo ocupa el sitio del suyo: otra espera, aunque no se haya visto lo de en medio, y
        // después el final.
        bench.photo([(1, WAITING, 4), (3, DONE, 2)]);
        assert_eq!(bench.new_ones(), [waits("1")]);
        bench.photo([(1, DONE, 5), (3, DONE, 2)]);
        assert_eq!(bench.new_ones(), [done("1")]);
        assert_eq!(bench.standing(), ["1", "3"]);
        assert_eq!(bench.window.dismissed_system_notifications(), [""; 0]);

        // Que se acabe el programa no es que haya terminado lo suyo.
        let mut ended = session(4, Phase::Agent(SessionState::Ended { exit_code: Some(1) }));
        ended.since = Some(UNIX_EPOCH);
        bench.sessions(vec![ended, session(5, Phase::Stopped(Stopped::Closed))]);
        assert_eq!(bench.new_ones(), []);
    }

    /// El que ya no es verdad se quita: porque sigue, porque el usuario ya lo ha visto en la barra,
    /// o porque la sesión no está.
    #[gpui::test]
    fn se_retira_cuando_deja_de_ser_verdad(cx: &mut TestAppContext) {
        let mut bench = Bench::new(cx);
        let all = [1, 2, 3, 4].map(|id| (id, WAITING, 1));
        bench.photo(all);
        assert_eq!(bench.standing(), ["1", "2", "3", "4"]);
        bench.photo([(1, WORKING, 2), (2, WAITING, 1), (3, WAITING, 1)]);
        assert_eq!(bench.standing(), ["2", "3"]);
        // Quien lleva las sesiones se cae: puede que ya no esperen.
        bench.event(Event::Error(Error {
            request: Request::Resize(tg_types::TerminalId::new(1)),
            detail: "otra cosa".to_owned(),
            gone: false,
        }));
        assert_eq!(bench.standing(), ["2", "3"]);
        bench.event(Event::Error(Error {
            request: Request::LoadSessions,
            detail: "roto".to_owned(),
            gone: false,
        }));
        assert_eq!(bench.standing(), [""; 0]);
        bench.photo([(2, WAITING, 3)]);
        assert_eq!(bench.standing(), ["2"]);
        bench.event(Event::Stopped);
        assert_eq!(bench.standing(), [""; 0]);
    }

    /// Con la ventana delante no sale ninguno. Al irse, tampoco de lo que ya pasaba.
    #[gpui::test]
    fn con_la_ventana_delante_no_sale(cx: &mut TestAppContext) {
        let mut bench = Bench::new(cx);
        bench.bring_to_front();
        bench.photo([(1, WAITING, 1), (2, WORKING, 1)]);
        assert_eq!(bench.new_ones(), []);
        bench.window.deactivate_window();
        bench.photo([(1, WAITING, 1), (2, WORKING, 1)]);
        assert_eq!(bench.new_ones(), []);
        bench.photo([(1, WAITING, 1), (2, WAITING, 2)]);
        assert_eq!(bench.new_ones(), [waits("2")]);
        // Con uno puesto, si espera por otra cosa delante del usuario, el de antes se quita.
        bench.bring_to_front();
        bench.photo([(1, WAITING, 1), (2, WAITING, 3)]);
        assert_eq!(bench.new_ones(), []);
        assert_eq!(bench.standing(), [""; 0]);
    }

    /// Ir a la sesión es tenerla delante: su panel con el foco, y la ventana también.
    #[gpui::test]
    fn se_retira_al_ir_a_la_sesion(cx: &mut TestAppContext) {
        let mut bench = Bench::new(cx);
        bench.focus(Some(1));
        bench.photo([1, 2, 3].map(|id| (id, WAITING, 1)));
        // Es la del panel, pero no se está viendo.
        assert_eq!(bench.new_ones().len(), 3);
        bench.bring_to_front();
        assert_eq!(bench.standing(), ["2", "3"]);
        bench.focus(Some(3));
        assert_eq!(bench.standing(), ["2"]);
        bench.focus(None);
        bench.window.deactivate_window();
        bench.focus(Some(2));
        assert_eq!(bench.standing(), ["2"]);
    }

    /// Lo que se elige en los ajustes, y desde el aviso siguiente.
    #[gpui::test]
    fn avisa_de_lo_que_dicen_los_ajustes(cx: &mut TestAppContext) {
        let mut bench = Bench::new(cx);
        let mut time = 0;
        let failed = SessionState::ReadyForReview { failed: true };
        for (wanted, waiting, finished) in [
            (None, true, true),
            (Some(Notifications::All), true, true),
            (Some(Notifications::Waiting), true, false),
            (Some(Notifications::Off), false, false),
        ] {
            if let Some(wanted) = wanted {
                let before = bench.standing();
                bench.wants(wanted);
                assert_eq!(bench.standing(), before);
            }
            time += 1;
            bench.photo([(1, WAITING, time), (2, DONE, time), (3, failed, time)]);
            let new = bench.new_ones();
            let new: Vec<_> = new.iter().map(|(id, _)| id.as_str()).collect();
            let expected = [("1", waiting), ("2", finished), ("3", finished)];
            let expected = expected.iter().filter(|(_, is_wanted)| *is_wanted);
            let expected: Vec<_> = expected.map(|(id, _)| *id).collect();
            assert_eq!(new, expected, "{wanted:?}");
        }
        assert_eq!(bench.standing(), [""; 0]);
    }

    /// Se va a la sesión con la ventana delante. A una que ya no está no se va, y la ventana sale
    /// igual: es lo que se ha pulsado.
    #[gpui::test]
    fn al_pulsarlo_se_va_a_la_sesion(cx: &mut TestAppContext) {
        let mut bench = Bench::new(cx);
        bench.photo([(1, WAITING, 1), (2, WAITING, 1)]);
        assert!(!bench.is_in_front());
        bench.press("2");
        assert!(bench.is_in_front());
        assert_eq!(*bench.gone_to.borrow(), [2]);
        assert_eq!(bench.standing(), ["1"]);

        // El sistema puede haberse quedado con uno que ya se retiró.
        bench.window.deactivate_window();
        bench.photo([(1, WAITING, 1)]);
        for tag in ["2", "otra cosa"] {
            bench.press(tag);
            assert!(bench.is_in_front());
            assert_eq!(*bench.gone_to.borrow(), [2]);
            bench.window.deactivate_window();
        }
    }

    /// Al cerrar la ventana no queda ninguno, no sale ninguno más y pulsar uno viejo no hace nada.
    #[gpui::test]
    fn al_cerrar_la_ventana_no_queda_ninguno(cx: &mut TestAppContext) {
        let mut bench = Bench::new(cx);
        bench.photo([(1, WAITING, 1)]);
        // Se cierra otra, que no es la suya.
        let other = cx.add_window(|_, _| Empty);
        other
            .update(cx, |_, window, _| window.remove_window())
            .unwrap();
        cx.run_until_parked();
        assert_eq!(bench.standing(), ["1"]);

        bench.window.update(|window, _| window.remove_window());
        cx.run_until_parked();
        assert_eq!(cx.delivered_system_notifications(), []);
        let photo = |since| {
            let mut one = session(1, Phase::Agent(WAITING));
            one.since = Some(UNIX_EPOCH + Duration::from_secs(since));
            Event::Sessions(Arc::new(Sessions {
                list: vec![one],
                ..Sessions::default()
            }))
        };
        (bench.alerts).update(cx, |alerts, cx| alerts.on_event(&photo(2), cx));
        assert_eq!(cx.delivered_system_notifications(), []);
        cx.simulate_system_notification_response(SystemNotificationResponse {
            tag: "1".into(),
            action_id: None,
        });
        assert_eq!(*bench.gone_to.borrow(), [0; 0]);
    }

    /// Si la app acaba sin cerrar antes la ventana, como al apagar el equipo, tampoco queda ninguno.
    #[gpui::test]
    fn al_acabar_la_app_no_queda_ninguno(cx: &mut TestAppContext) {
        let mut bench = Bench::new(cx);
        bench.photo([(1, WAITING, 1), (2, DONE, 1)]);
        assert_eq!(bench.standing(), ["1", "2"]);
        cx.quit();
        assert_eq!(bench.standing(), [""; 0]);
    }

    /// La ventana puede estar ya delante cuando se empieza a mirar por ella.
    #[gpui::test]
    fn si_ya_estaba_delante_no_sale(cx: &mut TestAppContext) {
        let mut bench = Bench::new(cx);
        bench.bring_to_front();
        let alerts = bench.alerts.clone();
        bench.window.update(|window, cx| {
            let go_to: GoTo = Rc::new(|_, _, _| {});
            alerts.update(cx, |alerts, cx| alerts.watch(window, go_to, cx));
        });
        bench.photo([(1, WAITING, 1)]);
        assert_eq!(bench.new_ones(), []);
        bench.window.deactivate_window();
        bench.photo([(1, WAITING, 2)]);
        assert_eq!(bench.new_ones(), [waits("1")]);
    }

    /// Lo que lleva: el nombre, limpio, el agente y qué pasa.
    #[test]
    fn lo_que_dice() {
        let mut one = session(7, Phase::Starting);
        one.name = "Arreglar\u{202E} el\nmenú".to_owned();
        for (state, body) in [
            (WAITING, "Claude Code · necesita respuesta"),
            (
                SessionState::NeedsAnswer {
                    reason: Some(WaitReason::Permission),
                },
                "Claude Code · necesita respuesta. Espera permiso para hacer algo",
            ),
            (DONE, "Claude Code · lista para revisar"),
            (
                SessionState::ReadyForReview { failed: true },
                "Claude Code · acabó con un error",
            ),
        ] {
            let expected = SystemNotification {
                tag: "7".into(),
                title: "Arreglar el menú".into(),
                body: body.into(),
                actions: Vec::new(),
            };
            assert_eq!(notification(&one, state), expected);
        }
    }

    /// Una compilación de las que se hacen a mano no se hace pasar por la instalada.
    #[gpui::test]
    fn quien_es_la_app(cx: &mut TestAppContext) {
        assert_eq!(identity("0.0.0"), DEVELOPMENT);
        for version in ["0.1.0-dev.5", "0.1.0", "0.0.1"] {
            assert_eq!(identity(version), INSTALLED);
        }
        assert_ne!(DEVELOPMENT.0, INSTALLED.0);
        cx.update(|cx| {
            tg_ui::init(cx);
            identify(cx);
        });
        let (id, name) = identity(crate::VERSION);
        assert_eq!(cx.app_identity(), Some((id.into(), name.into())));
    }
}
