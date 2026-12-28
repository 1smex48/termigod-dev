//! Los paneles: quién hace la vista de cada uno, y cuáles están vivos.

use std::any::Any;
use std::collections::HashMap;
use std::sync::Arc;

use gpui::{
    AnyView, App, AppContext as _, Context, Entity, FocusHandle, Focusable, IntoElement,
    ParentElement as _, Render, Role, SharedString, Styled as _, WeakEntity, Window, div,
};
use gpui_component::dock::{BasePanelView, PanelId as DockPanelId, PanelState, TabGroup};
use tg_types::{PanelKind, PanelSpec, SessionId};
use tg_ui::{Theme, sizes};

use crate::convert;
use crate::notice::spoken;
use crate::terminal::{SessionTab, TerminalPanel};

/// Lo que va dentro de un panel del dock.
///
/// El foco es el de [`Focusable`], que se pide una sola vez, al hacer el panel: cuando le
/// toca, el foco del teclado va ahí. En un [`TerminalPanel`] va a la vista del terminal.
pub trait Panel: Focusable + Render {
    /// Lo que pone su pestaña. Se vuelve a pedir cuando el panel avisa con
    /// `cx.notify()`.
    fn title(&self, cx: &App) -> SharedString;
}

/// Un [`Panel`], sin decir de qué tipo.
trait AnyPanel: 'static + Send + Sync {
    fn id(&self) -> DockPanelId;
    fn title(&self, cx: &App) -> SharedString;
    fn focus(&self, cx: &App) -> FocusHandle;
    fn view(&self) -> AnyView;
}

impl<P: Panel> AnyPanel for Entity<P> {
    fn id(&self) -> DockPanelId {
        self.entity_id().into()
    }

    fn title(&self, cx: &App) -> SharedString {
        self.read(cx).title(cx)
    }

    fn focus(&self, cx: &App) -> FocusHandle {
        self.focus_handle(cx)
    }

    fn view(&self) -> AnyView {
        self.clone().into()
    }
}

type Factory = Box<dyn Fn(PanelSpec, &mut Window, &mut App) -> Box<dyn AnyPanel>>;

/// Con qué clase de panel se trata: el de una sesión es un terminal más. Lo hace quien hace
/// los terminales, y entre ellos se heredan el foco y el sitio. Las revisiones son todas de la
/// misma, que se nombra con una sesión cualquiera.
pub(crate) fn class(kind: PanelKind) -> PanelKind {
    match kind {
        PanelKind::Terminal | PanelKind::Session(_) => PanelKind::Terminal,
        PanelKind::Review(_) => PanelKind::Review(SessionId::new(0)),
        PanelKind::Editor | PanelKind::Agents => kind,
    }
}

/// Quién hace la vista de cada panel, por su tipo.
///
/// Un tipo sin nadie que lo haga sale como una zona vacía: hoy, el editor y las revisiones. Los
/// terminales, y las sesiones, los hace [`TerminalPanel::factory`]; la zona de los agentes, quien
/// monta la ventana, porque la barra de sesiones es de otro crate.
#[derive(Default)]
pub struct Panels {
    /// Por su clase ([`class`]).
    factories: HashMap<PanelKind, Factory>,
    /// Las vistas de los paneles de las disposiciones que ya se han puesto, mientras sigan
    /// en alguna de las tres, aunque no sea la que se ve. Por eso un panel es siempre la
    /// misma entidad.
    live: HashMap<PanelSpec, Arc<PanelHandle>>,
}

impl Panels {
    /// Ninguno: todos los tipos salen como zonas vacías.
    pub fn new() -> Self {
        Self::default()
    }

    /// Los paneles de tipo `kind` los hace `make`, que recibe cuál es. Los de una sesión los
    /// hace quien hace los terminales: es el mismo panel. En una revisión da igual la sesión
    /// que lleve `kind`: se hacen todas.
    ///
    /// Se le llama una vez por panel, la primera vez que se pone una disposición que lo
    /// lleva, y mientras tanto no puede usar el [`Shell`](crate::Shell).
    ///
    /// También con uno que está detrás de otra pestaña: ese se hace sin pintarlo, así que
    /// no sabe lo que mide hasta que se elige.
    #[must_use]
    pub fn with<P: Panel>(
        mut self,
        kind: PanelKind,
        make: impl Fn(PanelSpec, &mut Window, &mut App) -> Entity<P> + 'static,
    ) -> Self {
        let make: Factory = Box::new(move |spec, window, cx| Box::new(make(spec, window, cx)));
        self.factories.insert(class(kind), make);
        self
    }

    /// Hace los de `panels` que falten. Devuelve los que son terminales.
    pub(crate) fn ensure(
        &mut self,
        panels: impl IntoIterator<Item = PanelSpec>,
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<(PanelSpec, Entity<TerminalPanel>)> {
        let mut terminals = Vec::new();
        for spec in panels {
            if self.live.contains_key(&spec) {
                continue;
            }
            let panel = match self.factories.get(&class(spec.kind)) {
                Some(make) => make(spec, window, cx),
                None => Box::new(cx.new(|cx| EmptyPanel::new(spec.kind, cx))),
            };
            let terminal = panel.view().downcast::<TerminalPanel>().ok();
            terminals.extend(terminal.clone().map(|terminal| (spec, terminal)));
            let handle = PanelHandle {
                spec,
                focus: panel.focus(cx),
                panel,
                terminal,
            };
            self.live.insert(spec, Arc::new(handle));
        }
        terminals
    }

    /// Suelta el que se ha cerrado.
    pub(crate) fn remove(&mut self, panel: PanelSpec) {
        self.live.remove(&panel);
    }

    pub(crate) fn live(&self) -> &HashMap<PanelSpec, Arc<PanelHandle>> {
        &self.live
    }

    /// El de un panel vivo.
    pub(crate) fn get(&self, panel: PanelSpec) -> Option<&PanelHandle> {
        self.live.get(&panel).map(Arc::as_ref)
    }

    /// Los terminales que hay, se vean o no.
    pub(crate) fn terminals(&self) -> impl Iterator<Item = &Entity<TerminalPanel>> {
        self.live.values().filter_map(|handle| handle.terminal())
    }
}

/// Un panel vivo, como lo quiere el dock: la vista y cuál es.
pub(crate) struct PanelHandle {
    pub(crate) spec: PanelSpec,
    /// Se guarda para poder dar el foco aunque el panel se esté cambiando, que entonces
    /// no se le puede preguntar nada.
    focus: FocusHandle,
    panel: Box<dyn AnyPanel>,
    /// El mismo, si es un terminal.
    terminal: Option<Entity<TerminalPanel>>,
}

impl PanelHandle {
    /// El que hay detrás de un panel del dock. Los de `tg-shell` son todos de estos.
    pub(crate) fn of(panel: &Arc<dyn BasePanelView>) -> Option<&Self> {
        panel.as_any().downcast_ref()
    }

    pub(crate) fn title(&self, cx: &App) -> SharedString {
        self.panel.title(cx)
    }

    /// Lo que se dice de su sesión, si es de una.
    pub(crate) fn session_tab(&self, cx: &App) -> Option<SessionTab> {
        self.terminal.as_ref()?.read(cx).session_tab(cx)
    }

    pub(crate) fn terminal(&self) -> Option<&Entity<TerminalPanel>> {
        self.terminal.as_ref()
    }

    /// El foco del panel: el de [`Focusable`].
    pub(crate) fn outer(&self) -> &FocusHandle {
        &self.focus
    }

    /// A quién se le da el foco. En un terminal es la vista, que cambia si se abre otro.
    pub(crate) fn target(&self, cx: &App) -> FocusHandle {
        let terminal = self.terminal.as_ref();
        terminal.map_or_else(
            || self.focus.clone(),
            |terminal| terminal.read(cx).target(cx),
        )
    }

    /// Si tiene el foco, él o algo de dentro. Una vista recién puesta todavía no se ha
    /// pintado, y GPUI no sabe que está dentro.
    pub(crate) fn has_focus(&self, window: &Window, cx: &App) -> bool {
        self.focus.contains_focused(window, cx) || self.target(cx).is_focused(window)
    }
}

impl BasePanelView for PanelHandle {
    fn panel_name(&self, _: &App) -> &'static str {
        convert::panel_name(self.spec.kind)
    }

    fn panel_id(&self, _: &App) -> DockPanelId {
        self.panel.id()
    }

    fn closable(&self, _: &App) -> bool {
        true
    }

    fn zoomable(&self, _: &App) -> bool {
        false
    }

    fn visible(&self, _: &App) -> bool {
        true
    }

    fn set_active(&self, _: bool, _: &mut Window, _: &mut App) {}

    fn set_zoomed(&self, _: bool, _: &mut Window, _: &mut App) {}

    fn on_added_to(&self, _: WeakEntity<TabGroup>, _: &mut Window, _: &mut App) {}

    fn on_removed(&self, _: &mut Window, _: &mut App) {}

    fn view(&self) -> AnyView {
        self.panel.view()
    }

    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.target(cx)
    }

    fn dump(&self, _: &App) -> PanelState {
        convert::panel_state(self.spec)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// La zona de algo que todavía no existe.
///
/// Es una propuesta que falta que vea el usuario (nota 0013): el documento de identidad
/// no dice cómo se ve una zona vacía.
struct EmptyPanel {
    kind: PanelKind,
    focus: FocusHandle,
}

impl EmptyPanel {
    fn new(kind: PanelKind, cx: &mut Context<Self>) -> Self {
        Self {
            kind,
            focus: cx.focus_handle(),
        }
    }
}

/// Lo que pone en la pestaña de una zona vacía, y dentro.
fn empty_texts(kind: PanelKind) -> (&'static str, &'static str) {
    match kind {
        PanelKind::Terminal => ("Terminal", "Aquí irá un terminal"),
        PanelKind::Editor => ("Editor", "Aquí irá el editor"),
        PanelKind::Agents => ("Agentes", "Aquí irán los agentes"),
        PanelKind::Session(_) => ("Sesión", "Aquí irá una sesión"),
        PanelKind::Review(_) => ("Revisión", "Aquí irá una revisión"),
    }
}

impl Panel for EmptyPanel {
    fn title(&self, _: &App) -> SharedString {
        empty_texts(self.kind).0.into()
    }
}

impl Focusable for EmptyPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for EmptyPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(cx);
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .p(sizes::PANEL_PADDING)
            .overflow_hidden()
            .bg(theme.surface.panel)
            .text_color(theme.text.tertiary)
            .text_size(sizes::TEXT.size)
            .line_height(sizes::TEXT.line_height)
            .child(spoken("empty", Role::Label, empty_texts(self.kind).1))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui::TestAppContext;

    use super::*;
    use crate::testing::{review, session, terminal};

    /// Quien hace las revisiones las hace todas, sea la que sea la sesión con la que se ha puesto, y
    /// no hace nada más.
    #[gpui::test]
    fn quien_hace_las_revisiones_las_hace_todas(cx: &mut TestAppContext) {
        let reviews = [review(5, 7), review(6, u64::MAX), review(7, 0)];
        let others = [terminal(1), session(2, 7)];
        let made = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&made);
        let mut panels = Panels::new().with(review(0, 1).kind, move |panel, _, cx| {
            log.borrow_mut().push(panel);
            cx.new(|cx| EmptyPanel::new(panel.kind, cx))
        });
        let cx = cx.add_empty_window();
        cx.update(|window, cx| panels.ensure(reviews.into_iter().chain(others), window, cx));
        assert_eq!(*made.borrow(), reviews);
        assert_eq!(panels.live().len(), reviews.len() + others.len());
    }

    /// La pestaña y el centro hablan de lo mismo, y cada tipo de lo suyo.
    #[test]
    fn cada_zona_vacia_dice_lo_que_va_en_ella() {
        for (kind, name) in [
            (PanelKind::Terminal, "terminal"),
            (PanelKind::Editor, "editor"),
            (PanelKind::Agents, "agentes"),
            (session(1, 7).kind, "sesión"),
            (review(1, 7).kind, "revisión"),
        ] {
            let (title, text) = empty_texts(kind);
            assert_eq!(title.to_lowercase(), name);
            assert!(text.ends_with(name), "{text}");
        }
    }
}
