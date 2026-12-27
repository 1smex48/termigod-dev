//! La vista: qué guarda, cuándo se repinta y qué le manda al núcleo.

use std::collections::VecDeque;
use std::sync::Arc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, AppContext, Bounds, Context, CursorStyle, Entity, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Pixels, Point, Render, Size, Styled,
    Subscription, Task, Window, div, px,
};
use gpui_component::ActiveTheme;
use tg_core::{Command, CoreHandle, TermUpdate};
use tg_settings::{FontSettings, InputSettings, MinContrast, Settings};
use tg_types::TerminalId;
use tg_ui::{CellText, Theme, motion, sizes};
use tg_vt::{
    CellPixels, CellWidth, Cursor, Frame, FrameError, FrameRow, GridSize, InputConfig, InputEvent,
    TextSpan,
};

use crate::blink::Blink;
use crate::element::Grid;
use crate::keys::Keyboard;
use crate::links::{self, Link};
use crate::metrics::Metrics;
use crate::paint::{CursorLook, Order, Overlay, Row, Screen};
use crate::selection::Selection;
use crate::spans::{Colors, Spans};
use crate::text::Letters;
use crate::typing::Typing;

mod clipboard;
mod input;
mod mouse;

pub(crate) use input::Ime;
use mouse::Mouse;
pub(crate) use mouse::Thumb;

/// Las filas que puede ocupar la dirección de un enlace: una para a quién lleva y otra para
/// lo demás.
const LABEL_LINES: usize = 2;

/// Está puesta en una ventana. Lo retiene el fotograma en el que se pintó la vista por
/// última vez: cuando no lo tiene nadie, es que la han quitado.
pub(crate) struct Shown;

/// La vista de un terminal.
///
/// Se pinta solo cuando cambia algo de lo que enseña: en reposo, ni una vez.
/// [`renders`](Self::renders) dice cuántas lleva.
pub struct TerminalView {
    terminal: TerminalId,
    send: Box<dyn Fn(Command)>,
    font: FontSettings,
    min_contrast: MinContrast,
    contrast: CellText,

    /// Lo último que ha dicho el núcleo.
    frame: Frame,
    /// Las filas de `frame` que no son como las de `screen`.
    stale: Vec<bool>,
    /// Lo que se pinta. `None` hasta la primera vez.
    screen: Option<Screen>,
    /// Lo que se está componiendo, preparado para pintarlo encima.
    overlay: Option<Overlay>,
    /// La esquina de la rejilla, en píxeles del dispositivo.
    origin: Point<i32>,
    /// Lo que ocupa, con la parte de fila y de columna que sobra.
    room: Size<Pixels>,

    /// El tamaño que cabe y el que se ha mandado.
    fits: Option<(GridSize, CellPixels)>,
    sent: Option<(GridSize, CellPixels)>,
    /// La espera entre un cambio de tamaño y el siguiente.
    resize_pause: Option<Task<()>>,

    focus: FocusHandle,
    /// La vista tiene el foco y su ventana está delante.
    focused: bool,
    pub(crate) blink: Blink,
    renders: u64,

    keyboard: Keyboard,
    typing: Typing,
    /// Los formatos de teclas que deja usar el usuario.
    input: InputConfig,
    /// El programa sigue en marcha, así que hay a quién escribir.
    alive: bool,

    mouse: Mouse,
    selection: Option<Selection>,
    /// El enlace que se abriría con un clic.
    link: Option<Link>,
    /// Lo que se pintó la última vez de lo que depende del puntero.
    thumb: Option<Thumb>,
    style: CursorStyle,
    /// El puntero está en la ventana.
    in_window: bool,
    /// Lo que se ha pedido para copiarlo y no ha llegado, por orden.
    reading: VecDeque<TextSpan>,
    /// La tecla con la que se ha copiado, si sigue pulsada.
    copy_key: Option<String>,
    /// Lo último que sabe el programa del foco. `None` si no lo pide.
    told_focus: Option<bool>,
    /// El aviso de que la han quitado, desde que se pinta.
    shown: Option<Subscription>,
    _blur: Subscription,
    _activation: Subscription,
    _layout: Subscription,
    _keystrokes: Subscription,
}

impl TerminalView {
    /// La vista de `terminal`, que se ve como `screen`: lo que trae
    /// [`Event::Opened`](tg_core::Event::Opened).
    ///
    /// Los ajustes que usa son la letra, el contraste mínimo y los formatos de teclas que
    /// se admiten. Si cambian, van a [`set_settings`](Self::set_settings).
    pub fn new(
        terminal: TerminalId,
        screen: Frame,
        core: Arc<CoreHandle>,
        settings: &Settings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let send = Box::new(move |command| core.send(command));
        Self::with_sender(terminal, screen, send, settings, window, cx)
    }

    pub(crate) fn with_sender(
        terminal: TerminalId,
        screen: Frame,
        send: Box<dyn Fn(Command)>,
        settings: &Settings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        input::bind_keys(cx);
        // Cuando el foco cambia y la vista está puesta, GPUI repinta la ventana entera y
        // lo mira `render`. Esto es para cuando la quitan, por ejemplo al cambiar de
        // pestaña: ya no se pinta, y el reloj seguiría.
        let blur = cx.on_blur(&focus, window, |view, window, cx| {
            view.focused = false;
            view.follow_focus();
            view.follow_blink(false, cx);
            view.stop_typing(window);
        });
        // Al cambiar la ventana que está delante también se repinta, pero no enseguida si no
        // se ve, como al minimizarla.
        let activation = cx.observe_window_activation(window, |view, window, cx| {
            view.focused = view.focus.is_focused(window) && window.is_window_active();
            view.follow_focus();
            view.window_changed(cx);
        });
        let keystrokes = cx.observe_keystrokes(|view, event, window, _| {
            view.keystroke_done(event, window);
        });
        let this = cx.weak_entity();
        let layout = cx.on_keyboard_layout_change(move |cx| {
            // Si la vista ya no está, no hay nada que cambiar.
            let _ = this.update(cx, |view, cx| view.keyboard = Keyboard::new(cx));
        });
        // Una pantalla que no viene entera se pone sobre una vacía: las filas que falten
        // se quedan en blanco hasta que lleguen. Si no se puede ni eso, queda la vacía.
        let mut frame = Frame::blank(screen.size);
        let _ = frame.apply(screen);
        Self {
            terminal,
            send,
            font: settings.font.clone(),
            min_contrast: settings.terminal.min_contrast,
            contrast: CellText::new(settings.terminal.min_contrast),
            stale: vec![true; frame.rows.len()],
            frame,
            screen: None,
            overlay: None,
            origin: Point::default(),
            room: Size::default(),
            fits: None,
            sent: None,
            resize_pause: None,
            focus,
            focused: false,
            blink: Blink::default(),
            renders: 0,
            keyboard: Keyboard::new(cx),
            typing: Typing::default(),
            input: input_config(settings.input),
            alive: true,
            mouse: Mouse::default(),
            selection: None,
            link: None,
            thumb: None,
            style: CursorStyle::IBeam,
            in_window: false,
            reading: VecDeque::new(),
            copy_key: None,
            told_focus: None,
            shown: None,
            _blur: blur,
            _activation: activation,
            _layout: layout,
            _keystrokes: keystrokes,
        }
    }

    /// Qué terminal es.
    pub fn terminal(&self) -> TerminalId {
        self.terminal
    }

    /// La pantalla, con todo lo que se le ha aplicado. También dice el título, y dónde
    /// cae lo que se ve dentro del historial.
    pub fn frame(&self) -> &Frame {
        &self.frame
    }

    /// Si hay algo seleccionado, y por tanto algo que copiar.
    pub fn has_selection(&self) -> bool {
        self.selected().is_some()
    }

    /// Cuántas veces se ha pintado desde que existe.
    pub fn renders(&self) -> u64 {
        self.renders
    }

    /// Aplica lo que ha pasado en el terminal: la pantalla y si ha acabado el programa,
    /// que desde entonces no recibe nada. Lo demás, como los avisos, es cosa de quien
    /// lo recibe, que lo lee antes.
    ///
    /// Varias seguidas se pintan una sola vez, y una que no cambia nada de lo que se ve
    /// no se pinta. Con [`Frame::sync_held`] tampoco: el programa ha pedido que se
    /// espere a que acabe.
    ///
    /// Un error es de un fotograma que no se puede aplicar al que se tenía, y la
    /// pantalla se queda como estaba. No debería pasar; para volver a tenerla entera
    /// está [`CoreHandle::subscribe`], que la manda otra vez, y
    /// [`set_screen`](Self::set_screen).
    pub fn apply(&mut self, update: TermUpdate, cx: &mut Context<Self>) -> Result<(), FrameError> {
        if update.exit.is_some() || update.ended {
            self.stop_program(cx);
        }
        match update.frame {
            Some(frame) => self.set_screen(frame, cx),
            None => Ok(()),
        }
    }

    /// Aplica un fotograma suelto, entero o parcial. Es lo que hace
    /// [`apply`](Self::apply) con el que trae.
    pub fn set_screen(&mut self, frame: Frame, cx: &mut Context<Self>) -> Result<(), FrameError> {
        let before = seen(&self.frame.cursor);
        let same_size = frame.size == self.frame.size;
        let changed: Vec<usize> = frame
            .rows
            .iter()
            .filter(|row| {
                let held = self.frame.rows.get(usize::from(row.y));
                !held.is_some_and(|held| looks_same(held, row))
            })
            .map(|row| usize::from(row.y))
            .collect();
        let loses_selection = self.loses_selection(&frame);
        self.frame.apply(frame)?;

        if !same_size {
            self.stale = vec![true; self.frame.rows.len()];
        }
        for y in changed {
            if let Some(stale) = self.stale.get_mut(y) {
                *stale = true;
            }
        }
        if loses_selection {
            self.deselect(cx);
        }
        let moved = seen(&self.frame.cursor) != before;
        let blinked = self.follow_blink(moved, cx);
        let shows = !self.frame.sync_held;
        if (self.is_behind() && shows) || blinked {
            cx.notify();
        } else if shows && self.settle_top() {
            // Lo que se ve es lo mismo, pero en otras líneas.
            cx.notify();
        }
        if shows {
            self.follow_pointer(cx);
        }
        self.follow_focus();
        Ok(())
    }

    /// Usa los ajustes nuevos: lo que trae [`Event::Settings`](tg_core::Event::Settings).
    /// Los de apariencia los lleva [`tg_ui::set_appearance`].
    pub fn set_settings(&mut self, settings: &Settings, cx: &mut Context<Self>) {
        self.input = input_config(settings.input);
        let min_contrast = settings.terminal.min_contrast;
        if self.font == settings.font && self.min_contrast == min_contrast {
            return;
        }
        self.font = settings.font.clone();
        if self.min_contrast != min_contrast {
            self.min_contrast = min_contrast;
            self.contrast = CellText::new(min_contrast);
            self.stale.fill(true);
        }
        cx.notify();
    }

    /// Si lo que se pinta ya no es lo que ha dicho el núcleo.
    fn is_behind(&self) -> bool {
        let painted = self.screen.as_ref().map(|screen| screen.cursor);
        self.stale.contains(&true) || painted != Some(seen(&self.frame.cursor))
    }

    /// Pone el parpadeo como toca ahora. Devuelve si cambia lo que se ve.
    fn follow_blink(&mut self, moved: bool, cx: &mut Context<Self>) -> bool {
        let cursor = self.frame.cursor;
        let composes = self.typing.composition.is_some();
        let blinks = self.focused && cursor.visible && cursor.blinking && !composes;
        let policy = blinks.then(|| cx.theme().cursor_blink);
        self.blink.follow(policy, moved, cx)
    }

    /// Lo que tiene que retener el fotograma que la pinta.
    ///
    /// Perder el foco no basta para saber que la han quitado: puede perderlo y seguir ahí, o
    /// haberlo perdido antes.
    pub(crate) fn shown(&mut self, cx: &mut Context<Self>) -> Entity<Shown> {
        let shown = cx.new(|_| Shown);
        // El del fotograma de antes se suelta al pintar este, y ya no avisa.
        self.shown = Some(cx.observe_release(&shown, |view, _, cx| view.hidden(cx)));
        shown
    }

    /// Deja al día lo que se pinta en ese sitio, y le dice al núcleo cuánto cabe.
    pub(crate) fn prepare(
        &mut self,
        origin: Point<i32>,
        available: Size<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.origin = origin;
        self.room = available;
        self.prepare_screen(available, window, cx);
        if !self.frame.sync_held {
            // Lo que cambie se pinta ahora mismo.
            self.settle_top();
        }
        self.settle_pointer(cx);
        self.prepare_overlay(window);
    }

    fn prepare_overlay(&mut self, window: &mut Window) {
        let before = self
            .overlay
            .take()
            .map(|before| (before.y, before.cols.start));
        let (Some(composition), Some(screen)) = (&self.typing.composition, &mut self.screen) else {
            return;
        };
        let grid = self.frame.size.cols();
        let placed = composition.place(screen.cursor_cols.start, grid);
        let colors = Colors::new(screen.theme);
        let spans = Spans::new(&placed.row, &colors, &mut self.contrast);
        let text = window.text_system().clone();
        let row = Row::new(&spans, &screen.metrics, &mut screen.letters, &text);
        let (y, start) = (screen.cursor_y, placed.cols.start);
        self.overlay = Some(Overlay {
            row,
            y,
            cols: placed.cols,
            caret: placed.caret,
            grid,
        });
        // La ventana de candidatos va detrás de lo que se compone.
        if before != Some((y, start)) {
            window.invalidate_character_coordinates();
        }
    }

    /// Dónde se está escribiendo: lo que ocupa lo que se compone, o la celda del cursor.
    fn writing_bounds(&self) -> Option<Bounds<Pixels>> {
        let screen = self.screen.as_ref()?;
        let (y, cols) = match &self.overlay {
            Some(overlay) => (overlay.y, &overlay.cols),
            None => (screen.cursor_y, &screen.cursor_cols),
        };
        Some(screen.cells(self.origin, y, cols))
    }

    fn prepare_screen(
        &mut self,
        available: Size<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = window.text_system().clone();
        let theme = Theme::of(cx);
        let metrics = Metrics::new(
            &text,
            self.font.family.as_str(),
            cx.theme().mono_font_family.clone(),
            px(self.font.size.get()),
            window.scale_factor(),
        );
        // Si no cabe ni una celda se queda como estaba: una rejilla vacía no existe.
        if let Some(fits) = metrics.grid(available) {
            self.fits = Some(fits);
            self.resize(cx);
        }

        let kept = self
            .screen
            .take()
            .filter(|screen| screen.metrics == metrics && screen.theme.scheme == theme.scheme);
        let mut screen = match kept {
            // El programa ha pedido que lo nuevo no se vea todavía.
            Some(screen) if self.frame.sync_held => {
                self.screen = Some(screen);
                return;
            }
            Some(screen) => screen,
            None => {
                self.stale.fill(true);
                Screen {
                    metrics,
                    theme,
                    letters: Letters::default(),
                    rows: Vec::new(),
                    cursor: None,
                    cursor_y: 0,
                    cursor_cols: 0..0,
                    top_line: self.frame.top_line,
                    is_down: true,
                }
            }
        };

        screen.rows.resize_with(self.frame.rows.len(), Row::default);
        if self.stale.contains(&true) {
            let colors = Colors::new(theme);
            let rows = self.frame.rows.iter().zip(&mut screen.rows);
            for ((row, painted), stale) in rows.zip(&mut self.stale) {
                if std::mem::take(stale) {
                    let spans = Spans::new(row, &colors, &mut self.contrast);
                    *painted = Row::new(&spans, &screen.metrics, &mut screen.letters, &text);
                }
            }
        }
        screen.cursor = seen(&self.frame.cursor);
        screen.cursor_y = self.frame.cursor.y;
        screen.cursor_cols = cursor_cols(&self.frame);
        self.screen = Some(screen);
    }

    pub(crate) fn orders(&self, origin: Point<i32>, send: &mut impl FnMut(Order)) {
        if let Some(screen) = &self.screen {
            screen.orders(origin, send);
        }
    }

    /// Lo que se resalta en la pantalla: lo seleccionado y el enlace que se abriría.
    pub(crate) fn highlight_orders(&self, origin: Point<i32>, send: &mut impl FnMut(Order)) {
        let Some(screen) = &self.screen else {
            return;
        };
        for (y, cols) in self.selected_rows() {
            screen.selected_orders(origin, y, &cols, send);
        }
        for (y, cols) in self.link.iter().flat_map(|link| &link.cells) {
            screen.link_orders(origin, *y, cols, send);
        }
    }

    /// El tirador de la barra, si se ve. Va en su sitio de la ventana.
    pub(crate) fn thumb_orders(&self, send: &mut impl FnMut(Order)) {
        if let (Some(screen), Some(thumb)) = (&self.screen, &self.thumb) {
            screen.thumb_orders(thumb, send);
        }
    }

    /// La forma del puntero encima de la rejilla.
    pub(crate) fn style(&self) -> CursorStyle {
        self.style
    }

    /// Lo que va encima de la pantalla: el cursor o, si se está componiendo algo, eso.
    pub(crate) fn cursor_orders(&self, origin: Point<i32>, send: &mut impl FnMut(Order)) {
        let Some(screen) = &self.screen else {
            return;
        };
        if let Some(overlay) = &self.overlay {
            return screen.overlay_orders(origin, overlay, self.focused, send);
        }
        let look = match screen.cursor {
            Some(cursor) if self.focused => CursorLook::Solid(cursor.shape),
            _ => CursorLook::Hollow,
        };
        if !self.blink.is_hidden() {
            screen.cursor_orders(origin, look, send);
        }
    }

    #[cfg(test)]
    pub(crate) fn screen(&self) -> &Screen {
        self.screen.as_ref().unwrap()
    }

    #[cfg(test)]
    pub(crate) fn has_clocks(&self) -> bool {
        let waits = self.resize_pause.is_some() || self.mouse.autoscroll.is_some();
        self.blink.is_ticking() || waits
    }

    /// Le dice al programa si el terminal tiene el foco, si lo pide y si no lo sabe ya.
    ///
    /// Cuando lo pide se le dice cómo está, aunque no haya cambiado nada: si no, uno que
    /// arranca con el foco puesto no lo sabría hasta perderlo.
    fn follow_focus(&mut self) {
        let asks = self.alive && self.frame.modes.focus_events;
        let state = asks.then_some(self.focused);
        if self.told_focus == state {
            return;
        }
        self.told_focus = state;
        if let Some(focused) = state {
            self.input(InputEvent::Focus(focused));
        }
    }

    /// La dirección del enlace que hay debajo del puntero: el texto puede decir otra. Va
    /// abajo o, si taparía el enlace, arriba, y no se interpone entre el ratón y la
    /// rejilla.
    ///
    /// De un servidor manda el final, así que, si no cabe, lo que se corta es el principio:
    /// `https://www.banco.es.….otro.com` no puede pasar por el banco.
    fn link_label(&self, link: &Link, cx: &Context<Self>) -> impl IntoElement {
        let theme = Theme::of(cx);
        let padding = sizes::ROW_PADDING_Y + sizes::SEPARATOR;
        let height = sizes::TEXT_SMALL.line_height * LABEL_LINES as f32 + padding * 2.;
        let covers = self.screen.as_ref().is_some_and(|screen| {
            let covered = screen.metrics.device(height) / screen.metrics.tile.height + 1;
            let last = link.cells.last().map_or(0, |(y, _)| i32::from(*y));
            last + covered >= i32::from(self.frame.size.rows())
        });
        let (place, rest) = links::label(&link.address);
        // Cada parte, en una sola fila, y las dos en la misma si caben. Al resto no se le
        // dan más: si hay que cortarlo y no tiene espacios, GPUI deja solo los puntos.
        let place = div().truncate().text_ellipsis_start().child(place);
        let rest = div().truncate().child(rest.to_owned());
        div()
            .absolute()
            .left_0()
            .map(|label| {
                if covers {
                    label.top_0()
                } else {
                    label.bottom_0()
                }
            })
            .max_w_full()
            .flex()
            .flex_wrap()
            .px(sizes::ROW_PADDING_X)
            .py(sizes::ROW_PADDING_Y)
            .bg(theme.surface.panel)
            .border(sizes::SEPARATOR)
            .border_color(theme.border.separator)
            .text_color(theme.text.primary)
            .text_size(sizes::TEXT_SMALL.size)
            .line_height(sizes::TEXT_SMALL.line_height)
            .child(place)
            .child(rest)
    }

    /// Manda al núcleo el tamaño que cabe, si no es el que ya tiene.
    ///
    /// El primero sale en el acto y los siguientes, con una pausa entre uno y otro. Al
    /// arrastrar el borde de la ventana cabe otra cosa en cada fotograma, y con cada
    /// tamaño el programa repinta su pantalla entera. El último se manda siempre.
    fn resize(&mut self, cx: &mut Context<Self>) {
        if self.resize_pause.is_some() || self.fits == self.sent {
            return;
        }
        let Some((size, cell_px)) = self.fits else {
            return;
        };
        self.sent = self.fits;
        (self.send)(Command::Resize {
            terminal: self.terminal,
            size,
            cell_px,
        });
        self.resize_pause = Some(cx.spawn(async move |view, cx| {
            cx.background_executor().timer(motion::DURATION_FAST).await;
            // Si la vista ya no está, no hay nada que mandar.
            let _ = view.update(cx, |view, cx| {
                view.resize_pause = None;
                view.resize(cx);
            });
        }));
    }
}

/// Si dos filas se ven igual. Si la línea sigue en la de abajo y a dónde llevan sus
/// enlaces no se ve.
fn looks_same(one: &FrameRow, other: &FrameRow) -> bool {
    one.cells == other.cells && one.graphemes == other.graphemes
}

/// Lo que se ve de un cursor: nada, si el programa lo esconde. Si parpadea no cambia lo
/// que hay que preparar.
fn seen(cursor: &Cursor) -> Option<Cursor> {
    cursor.visible.then_some(Cursor {
        blinking: false,
        ..*cursor
    })
}

/// Las columnas de la celda en la que está el cursor: las dos, si es un carácter ancho y
/// esté en la mitad que esté.
fn cursor_cols(frame: &Frame) -> std::ops::Range<u16> {
    let x = frame.cursor.x;
    let row = frame.rows.get(usize::from(frame.cursor.y));
    let width = row
        .and_then(|row| row.cells.get(usize::from(x)))
        .map(|cell| cell.width);
    match width {
        Some(CellWidth::Wide) => x..x.saturating_add(2),
        Some(CellWidth::SpacerTail) => x.saturating_sub(1)..x.saturating_add(1),
        _ => x..x.saturating_add(1),
    }
}

/// Los formatos que deja usar el usuario, como los quiere `tg-vt`. Es lo mismo que hace
/// `tg-core` con el terminal, y las dos tienen que decir lo mismo.
fn input_config(settings: InputSettings) -> InputConfig {
    InputConfig {
        kitty_keyboard: settings.kitty_keyboard,
        win32_input: settings.win32_input,
    }
}

impl Focusable for TerminalView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for TerminalView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.renders += 1;
        // Al cambiar el foco, la ventana que está delante o el ajuste del parpadeo, GPUI
        // repinta la ventana entera, así que basta con mirarlo aquí.
        self.focused = self.focus.is_focused(window) && window.is_window_active();
        if !self.focus.is_focused(window) {
            self.typing.compose(None);
        }
        self.follow_blink(false, cx);
        self.follow_focus();
        // GPUI lo dice repintando la ventana.
        let in_window = window.is_window_hovered();
        if std::mem::replace(&mut self.in_window, in_window) && !in_window {
            self.left_window();
        }
        let link = self.link.as_ref().map(|link| self.link_label(link, cx));
        div()
            .track_focus(&self.focus)
            .key_context(input::context(self.alive))
            .when(self.alive, |div| {
                div.on_key_down(cx.listener(Self::key_down))
                    .on_key_up(cx.listener(Self::key_up))
            })
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::copy_if_selected))
            .on_action(cx.listener(Self::paste))
            .on_modifiers_changed(cx.listener(Self::modifiers_changed))
            .size_full()
            .overflow_hidden()
            .bg(Theme::of(cx).terminal.background)
            .px(sizes::TERMINAL_PADDING_X)
            .py(sizes::TERMINAL_PADDING_Y)
            .child(Grid { view: cx.entity() })
            .children(link)
    }
}

#[cfg(test)]
mod tests;
