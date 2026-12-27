//! El ratón en la vista: a quién le toca cada cosa, y qué se hace con ella.
//!
//! Si el programa pide el ratón, es suyo. Con Mayús, con la vista subida por el historial o
//! con algo a medio componer es de la vista, que selecciona, abre enlaces y mueve el
//! historial. Lo que se empieza de una forma acaba de esa forma: quien recibe el botón
//! pulsado recibe todo lo demás hasta que se suelta.

use std::ops::Range;

use gpui::{
    Bounds, Context, CursorStyle, ModifiersChangedEvent, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, OperatingSystem, Pixels, Point, ScrollEvent, Task, Window, point, px, size,
};
use gpui_component::ActiveTheme;
use gpui_component::scroll::ScrollbarMode;
use tg_core::Command;
use tg_ui::{motion, sizes};
use tg_vt::{
    Frame, FrameRow, InputEvent, MouseButton, MouseEvent, MouseEventKind, MouseTracking, Scroll,
    TextSpan, WheelDirection,
};

use super::TerminalView;
use crate::keys;
use crate::links;
use crate::mouse::{self, Area, Spot, Turned, Wheel};
use crate::scrollbar::Scrollbar;
use crate::selection::{Edge, Selection, Text, Unit, cols_on, same_text};

/// Lo que ocupa de este panel el borde con el de al lado, por donde se arrastra para
/// cambiar lo que miden. Es de GPUI Kit, está por encima de la vista y no se puede cambiar.
const PANEL_EDGE: Pixels = px(4.);

/// Lo que se sabe del ratón.
#[derive(Default)]
pub(super) struct Mouse {
    /// Dónde está el puntero, si está encima de la vista o arrastra algo suyo.
    at: Option<Point<Pixels>>,
    modifiers: gpui::Modifiers,
    /// Los botones que el programa sabe pulsados, por orden.
    held: Vec<MouseButton>,
    /// La última celda que se le ha dicho al programa.
    told: Option<(u16, u16)>,
    /// Lo que hace la vista con el botón izquierdo pulsado.
    drag: Option<Drag>,
    wheel: Wheel,
    /// La espera entre una línea y la siguiente al seleccionar por fuera de la vista.
    pub autoscroll: Option<Task<()>>,
}

enum Drag {
    Select {
        /// Dónde se pulsó.
        from: Point<Pixels>,
        /// Ya se ha ido lo bastante lejos como para que no sea un clic.
        moving: bool,
    },
    Bar {
        /// Por dónde se ha cogido el tirador.
        grab: i32,
        /// Lo último que se ha pedido.
        asked: Option<Scroll>,
    },
    /// Se abrirá si se suelta en el mismo.
    Link(String),
}

/// El tirador de la barra, en píxeles del dispositivo desde la esquina de la ventana.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Thumb {
    pub x: Range<i32>,
    pub y: Range<i32>,
    /// El puntero está encima de la barra, o la arrastra.
    pub hot: bool,
}

impl TerminalView {
    /// Se pulsa un botón encima de la vista.
    pub(crate) fn mouse_down(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        self.mouse.at = Some(event.position);
        self.mouse.modifiers = event.modifiers;
        // Los de atrás y adelante no son de un terminal.
        let Some(button) = mouse::button(event.button) else {
            return;
        };
        let is_first = self.mouse.held.is_empty();
        if self.mouse.drag.is_none() && (!is_first || (self.is_program_s() && !self.is_on_bar())) {
            if is_first && button == MouseButton::Left {
                self.deselect(cx);
            }
            self.mouse.held.retain(|held| *held != button);
            self.mouse.held.push(button);
            self.tell(MouseEventKind::Press(button));
        } else if button == MouseButton::Left {
            self.start_drag(event, cx);
        }
        self.follow_pointer(cx);
    }

    fn start_drag(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        if let Some((bar, y)) = self.pointer_on_bar() {
            let grab = bar.grab(y);
            // Pulsar en el tirador no mueve nada: solo lo coge.
            let is_thumb = bar.thumb().contains(&y);
            let asked = is_thumb.then(|| bar.target(y, grab));
            self.mouse.drag = Some(Drag::Bar { grab, asked });
            self.drag_bar();
        } else if let Some(link) = self.link_under_pointer() {
            self.mouse.drag = Some(Drag::Link(link.address));
        } else {
            let before = self.selected();
            let unit = Unit::of_click(event.click_count);
            // El segundo clic no alarga lo del primero: elige una palabra. Con el ratón en
            // el programa, Mayús es la única forma de hacerlo.
            let extends = event.modifiers.shift && event.click_count <= 1 && before.is_some();
            if extends {
                self.extend_selection();
            } else {
                self.selection = self
                    .piece_under_pointer(unit)
                    .map(|piece| Selection::new(unit, piece));
            }
            self.mouse.drag = Some(Drag::Select {
                from: event.position,
                moving: false,
            });
            if self.selected() != before {
                cx.notify();
            }
        }
    }

    /// El puntero se mueve, por encima de la vista o por fuera.
    pub(crate) fn mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        hovered: bool,
        cx: &mut Context<Self>,
    ) {
        let is_busy = self.mouse.drag.is_some() || !self.mouse.held.is_empty();
        if is_busy && event.pressed_button.is_none() {
            // Se ha soltado donde no se podía ver.
            self.release_all(cx);
        } else if is_busy {
            let has_moved = self.mouse.at.replace(event.position) != Some(event.position);
            self.mouse.modifiers = event.modifiers;
            // Windows lo dice también sin moverse, cuando se repinta lo que hay debajo. En el
            // mismo punto hay ya otra línea si el programa ha escrito, y no la ha elegido
            // nadie.
            if !has_moved {
                return self.follow_pointer(cx);
            }
            match (self.mouse.held.first(), &self.mouse.drag) {
                (Some(&button), _) => self.move_to_program(Some(button)),
                (None, Some(Drag::Bar { .. })) => self.drag_bar(),
                (None, Some(Drag::Select { from, moving })) => {
                    if *moving || self.is_far_from(*from) {
                        self.mouse.drag = Some(Drag::Select {
                            from: *from,
                            moving: true,
                        });
                        if self.extend_selection() {
                            cx.notify();
                        }
                        self.autoscroll(cx);
                    }
                }
                (None, _) => {}
            }
            return self.follow_pointer(cx);
        }
        // Con un botón que se pulsó en otro sitio, se está arrastrando otra cosa por encima.
        if !hovered || event.pressed_button.is_some() {
            return self.pointer_left(cx);
        }
        self.mouse.at = Some(event.position);
        self.mouse.modifiers = event.modifiers;
        if self.is_program_s() && !self.is_on_bar() {
            self.move_to_program(None);
        }
        self.follow_pointer(cx);
    }

    /// Se suelta un botón, encima de la vista o fuera.
    pub(crate) fn mouse_up(&mut self, event: &MouseUpEvent, hovered: bool, cx: &mut Context<Self>) {
        let Some(button) = mouse::button(event.button) else {
            return;
        };
        let held = self.mouse.held.iter().position(|held| *held == button);
        let is_drag = button == MouseButton::Left && self.mouse.drag.is_some();
        if held.is_none() && !is_drag {
            return;
        }
        let has_moved = self.mouse.at.replace(event.position) != Some(event.position);
        self.mouse.modifiers = event.modifiers;
        if let Some(held) = held {
            self.mouse.held.remove(held);
            self.tell(MouseEventKind::Release(button));
        } else {
            if has_moved {
                if self.is_selecting() && self.extend_selection() {
                    cx.notify();
                }
                self.drag_bar();
            }
            if let Some(Drag::Link(address)) = self.mouse.drag.take() {
                let link = self.link_under_pointer();
                if link.is_some_and(|link| link.address == address) {
                    cx.open_url(&address);
                }
            }
            self.end_drag(cx);
        }
        let is_busy = !self.mouse.held.is_empty() || self.mouse.drag.is_some();
        if hovered || is_busy {
            self.follow_pointer(cx);
        } else {
            self.pointer_left(cx);
        }
    }

    /// Gira la rueda encima de la vista.
    pub(crate) fn wheel(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        self.mouse.at = Some(event.position);
        self.mouse.modifiers = event.modifiers;
        let Some(screen) = &self.screen else {
            return;
        };
        let modes = self.frame.modes;
        let can_write = self.alive && self.typing.composition.is_none();
        let whose = if self.mouse.drag.is_some() {
            Turned::History
        } else if (!self.mouse.held.is_empty() || self.is_program_s())
            && modes.mouse_tracking != MouseTracking::X10
        {
            Turned::Program
        } else if can_write && !event.modifiers.shift && modes.alt_screen && modes.alternate_scroll
        {
            Turned::Arrows
        } else {
            Turned::History
        };
        let turned = self.mouse.wheel.turn(
            whose,
            event.delta,
            event.modifiers.shift,
            screen.metrics.pixels(screen.metrics.tile.height),
            self.frame.size.rows(),
        );
        let times = |steps: i64| 0..steps.unsigned_abs();
        match whose {
            Turned::Program => {
                use WheelDirection::{Down, Left, Right, Up};
                let vertical = if turned.y < 0 { Up } else { Down };
                let horizontal = if turned.x < 0 { Left } else { Right };
                for _ in times(turned.y) {
                    self.tell(MouseEventKind::Wheel(vertical));
                }
                for _ in times(turned.x) {
                    self.tell(MouseEventKind::Wheel(horizontal));
                }
            }
            Turned::Arrows => {
                for _ in times(turned.y) {
                    for event in keys::arrow(turned.y < 0) {
                        self.input(InputEvent::Key(event));
                    }
                }
            }
            Turned::History => {
                let has_history = self.frame.history_lines() + self.frame.lines_below() > 0;
                if turned.y != 0 && has_history {
                    self.scroll(Scroll::By(turned.y));
                }
            }
        }
        self.follow_pointer(cx);
    }

    /// Se pulsa o se suelta Mayús, Ctrl o cualquiera de las otras.
    pub(super) fn modifiers_changed(
        &mut self,
        event: &ModifiersChangedEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.mouse.modifiers = event.modifiers;
        self.follow_pointer(cx);
    }

    /// La ventana pasa delante, o deja de estarlo. Lo que se pulse mientras tanto no llega
    /// aquí, y puede que ni se vea: si se estaba seleccionando por fuera, el historial no
    /// sigue solo.
    pub(super) fn window_changed(&mut self, cx: &mut Context<Self>) {
        self.mouse.modifiers = gpui::Modifiers::default();
        self.mouse.autoscroll = None;
        self.follow_pointer(cx);
    }

    /// Han quitado la vista, por ejemplo al cambiar de pestaña. Lo que haga ahora el ratón no
    /// llega aquí: sin esto, el programa se quedaría con el botón pulsado, y el historial
    /// seguiría moviéndose solo.
    pub(super) fn hidden(&mut self, cx: &mut Context<Self>) {
        self.release_all(cx);
        self.pointer_left(cx);
    }

    /// El puntero se ha ido, y no estaba arrastrando nada.
    fn pointer_left(&mut self, cx: &mut Context<Self>) {
        if self.mouse.at.take().is_some() {
            self.follow_pointer(cx);
        }
    }

    /// El puntero ha salido de la ventana. Si arrastra algo, sigue siendo suyo. Se llama al
    /// pintar, así que no pide que se repinte.
    pub(super) fn left_window(&mut self) {
        if self.mouse.held.is_empty() && self.mouse.drag.is_none() {
            self.mouse.at = None;
            self.link = None;
        }
    }

    /// Todo lo que estaba pulsado se ha soltado sin que se viera dónde.
    fn release_all(&mut self, cx: &mut Context<Self>) {
        for button in std::mem::take(&mut self.mouse.held) {
            self.tell(MouseEventKind::Release(button));
        }
        self.end_drag(cx);
    }

    fn end_drag(&mut self, cx: &mut Context<Self>) {
        self.mouse.drag = None;
        self.mouse.autoscroll = None;
        // Un clic sin arrastrar no selecciona nada.
        if self.selected().is_none() {
            self.deselect(cx);
        }
    }

    /// Si el ratón es ahora del programa.
    ///
    /// Con la vista subida no: lo que hay debajo del puntero no es lo que él tiene en su
    /// pantalla. Y con algo a medio componer tampoco: un clic lo descolocaría, y no se
    /// sabría en qué sitio va a caer cuando acabe.
    fn is_program_s(&self) -> bool {
        self.program_asks() && !self.mouse.modifiers.shift
    }

    fn program_asks(&self) -> bool {
        self.alive
            && self.frame.modes.mouse_tracking != MouseTracking::Off
            && self.frame.lines_below() == 0
            && self.typing.composition.is_none()
    }

    /// Se lo dice al programa, si quiere saberlo.
    fn tell(&mut self, kind: MouseEventKind) {
        if !self.alive || !mouse::wants(self.frame.modes.mouse_tracking, kind) {
            return;
        }
        let Some(spot) = self.spot() else {
            return;
        };
        self.mouse.told = Some((spot.col, spot.row));
        self.input(InputEvent::Mouse(MouseEvent {
            kind,
            mods: mouse::modifiers(self.mouse.modifiers),
            col: spot.col,
            row: spot.row,
        }));
    }

    /// Le dice al programa que el puntero está en otra celda, si es otra.
    fn move_to_program(&mut self, held: Option<MouseButton>) {
        let cell = self.spot().map(|spot| (spot.col, spot.row));
        if cell != self.mouse.told {
            self.tell(MouseEventKind::Move(held));
        }
    }

    pub(super) fn input(&self, event: InputEvent) {
        (self.send)(Command::Input {
            terminal: self.terminal,
            event,
        });
    }

    fn scroll(&self, to: Scroll) {
        (self.send)(Command::Scroll {
            terminal: self.terminal,
            to,
        });
    }

    fn area(&self) -> Option<Area> {
        let metrics = &self.screen.as_ref()?.metrics;
        Some(Area {
            origin: self.origin,
            width: metrics.tile.width,
            height: metrics.tile.height,
            size: self.frame.size,
            scale: metrics.scale,
        })
    }

    /// Lo que hay debajo del puntero.
    fn spot(&self) -> Option<Spot> {
        Some(self.area()?.spot(self.mouse.at?))
    }

    // La selección.

    /// Lo seleccionado, si hay algo.
    pub(super) fn selected(&self) -> Option<TextSpan> {
        self.selection.as_ref()?.span(self.frame.size.cols())
    }

    /// Quita la selección. Si se estaba haciendo, ya no sigue, y lo que queda hasta que se
    /// suelte el botón no es de nadie.
    pub(super) fn deselect(&mut self, cx: &mut Context<Self>) {
        if let Some(Drag::Select { .. }) = self.mouse.drag {
            self.mouse.drag = None;
        }
        if self.selected().is_some() {
            cx.notify();
        }
        self.selection = None;
    }

    /// Si lo que trae `next` ya no es lo que se seleccionó.
    pub(super) fn loses_selection(&self, next: &Frame) -> bool {
        if self.selection.is_none() {
            return false;
        }
        let frame = &self.frame;
        let cols = frame.size.cols();
        // Con otras columnas las líneas se parten por otro sitio, y cada pantalla cuenta las
        // suyas: las de antes ya no nombran nada.
        if next.size.cols() != cols || next.modes.alt_screen != frame.modes.alt_screen {
            return true;
        }
        let Some(span) = self.selected() else {
            return false;
        };
        // Se han ido del historial, o el programa ha vaciado el terminal.
        if span.to.line < next.lines.first || span.to.line > next.lines.last {
            return true;
        }
        // Mientras se arrastra no se quita de las manos.
        if let Some(Drag::Select { .. }) = self.mouse.drag {
            return false;
        }
        (frame.top_line..).zip(&frame.rows).any(|(line, before)| {
            let Some(cols) = cols_on(&span, line, cols) else {
                return false;
            };
            let after = line.checked_sub(next.top_line);
            let after = after.and_then(|y| row_after(frame, next, usize::try_from(y).ok()?));
            after.is_some_and(|after| !same_text(before, after, &cols))
        })
    }

    fn piece_under_pointer(&self, unit: Unit) -> Option<Range<Edge>> {
        let spot = self.spot()?;
        // La línea es la que se ve, que puede no ser todavía la que ha dicho el núcleo.
        let line = self.screen.as_ref()?.top_line + u64::from(spot.row);
        let text = Text {
            rows: &self.frame.rows,
            top: self.frame.top_line,
        };
        Some(text.piece(unit, line, spot.col, spot.edge))
    }

    /// Lleva la selección hasta el puntero. Devuelve si cambia.
    fn extend_selection(&mut self) -> bool {
        let before = self.selected();
        let unit = self.selection.as_ref().map(|selection| selection.unit);
        let piece = unit.and_then(|unit| self.piece_under_pointer(unit));
        if let (Some(selection), Some(piece)) = (&mut self.selection, piece) {
            selection.extend(piece);
        }
        self.selected() != before
    }

    /// Lo que se ve ya empieza en otra línea. Si se está seleccionando, el puntero está
    /// ahora en otro texto. Devuelve si cambia lo seleccionado.
    pub(super) fn settle_top(&mut self) -> bool {
        let (top_line, is_down) = (self.frame.top_line, self.frame.lines_below() == 0);
        let Some(screen) = &mut self.screen else {
            return false;
        };
        // Si se estaba abajo y se sigue abajo, lo ha movido lo que escribe el programa y no
        // quien selecciona.
        let has_scrolled = screen.top_line != top_line && !(screen.is_down && is_down);
        screen.top_line = top_line;
        screen.is_down = is_down;
        has_scrolled && self.is_selecting() && self.extend_selection()
    }

    fn is_selecting(&self) -> bool {
        matches!(self.mouse.drag, Some(Drag::Select { moving: true, .. }))
    }

    /// Si el puntero se ha alejado media celda de `from`: menos es que tiembla la mano.
    fn is_far_from(&self, from: Point<Pixels>) -> bool {
        let (Some(at), Some(area)) = (self.mouse.at, self.area()) else {
            return false;
        };
        let moved = (at - from).map(|moved| f32::from(moved).abs() * area.scale * 2.);
        moved.x >= area.width as f32 || moved.y >= area.height as f32
    }

    /// Mientras se selecciona por encima o por debajo de la vista, el historial se mueve
    /// solo: más líneas cuanto más lejos, y nunca más de una pantalla de golpe.
    fn autoscroll(&mut self, cx: &mut Context<Self>) {
        let beyond = self.spot().map_or(0, |spot| i64::from(spot.beyond));
        let left = if beyond < 0 {
            self.frame.history_lines()
        } else {
            self.frame.lines_below()
        };
        if !self.is_selecting() || beyond == 0 || left == 0 || self.mouse.autoscroll.is_some() {
            return;
        }
        let page = i64::from(self.frame.size.rows());
        self.scroll(Scroll::By(beyond.clamp(-page, page)));
        self.mouse.autoscroll = Some(cx.spawn(async move |view, cx| {
            cx.background_executor().timer(motion::DURATION_FAST).await;
            // Si la vista ya no está, no hay nada que mover.
            let _ = view.update(cx, |view, cx| {
                view.mouse.autoscroll = None;
                view.autoscroll(cx);
            });
        }));
    }

    /// Las filas a la vista con algo seleccionado, y sus columnas.
    pub(super) fn selected_rows(&self) -> impl Iterator<Item = (u16, Range<u16>)> {
        let top = self.screen.as_ref().map_or(0, |screen| screen.top_line);
        let (span, size) = (self.selected(), self.frame.size);
        (0..size.rows()).filter_map(move |y| {
            let cols = cols_on(span.as_ref()?, top + u64::from(y), size.cols())?;
            Some((y, cols))
        })
    }

    // La barra.

    /// La barra y por dónde se coge: de arriba abajo, desde el tirador hasta el final de la
    /// vista. El tirador deja libre [`PANEL_EDGE`], y por eso se mete un poco en la rejilla.
    fn bar(&self) -> Option<(Scrollbar, Bounds<i32>)> {
        let metrics = &self.screen.as_ref()?.metrics;
        let margin = metrics.device(sizes::TERMINAL_PADDING_X);
        let width = metrics.device(sizes::SEPARATOR_GRIP) + metrics.device(PANEL_EDGE);
        let above = metrics.device(sizes::TERMINAL_PADDING_Y);
        let height = metrics.device(self.room.height) + 2 * above;
        let bounds = Bounds {
            origin: point(
                self.origin.x + metrics.device(self.room.width) + margin - width,
                self.origin.y - above,
            ),
            size: size(width, height),
        };
        let bar = Scrollbar::new(&self.frame, height, metrics.device(sizes::HIT_AREA))?;
        Some((bar, bounds))
    }

    /// Lo que ocupa la barra, se vea o no, en píxeles de GPUI.
    pub(crate) fn bar_bounds(&self) -> Option<Bounds<Pixels>> {
        let (_, bounds) = self.bar()?;
        let metrics = &self.screen.as_ref()?.metrics;
        Some(bounds.map(|length| metrics.pixels(length)))
    }

    /// La barra, si el puntero está en ella, y a qué altura.
    fn pointer_on_bar(&self) -> Option<(Scrollbar, i32)> {
        let (bar, bounds) = self.bar()?;
        let metrics = &self.screen.as_ref()?.metrics;
        let at = self.mouse.at?.map(|length| metrics.device(length));
        bounds.contains(&at).then(|| (bar, at.y - bounds.origin.y))
    }

    fn is_on_bar(&self) -> bool {
        self.pointer_on_bar().is_some()
    }

    /// Lleva el tirador hasta el puntero, si es lo que se está arrastrando.
    fn drag_bar(&mut self) {
        let (Some((bar, bounds)), Some(at), Some(screen)) =
            (self.bar(), self.mouse.at, &self.screen)
        else {
            return;
        };
        let y = screen.metrics.device(at.y) - bounds.origin.y;
        let Some(Drag::Bar { grab, asked }) = &mut self.mouse.drag else {
            return;
        };
        let target = bar.target(y, *grab);
        if asked.replace(target) != Some(target) {
            self.scroll(target);
        }
    }

    pub(crate) fn is_dragging_bar(&self) -> bool {
        matches!(self.mouse.drag, Some(Drag::Bar { .. }))
    }

    /// El tirador, si se ve. Se ve con la vista subida, porque entonces dice dónde se está,
    /// y con el puntero encima. Aparece y se va de golpe: sin relojes no hay nada que
    /// repintar cuando no pasa nada.
    fn thumb(&self, cx: &Context<Self>) -> Option<Thumb> {
        let (bar, bounds) = self.bar()?;
        let hot = match &self.mouse.drag {
            Some(drag) => matches!(drag, Drag::Bar { .. }),
            None => self.mouse.held.is_empty() && self.is_on_bar(),
        };
        let is_always = cx.theme().scrollbar_mode == ScrollbarMode::Always;
        if !hot && !is_always && self.frame.lines_below() == 0 {
            return None;
        }
        let width = self.screen.as_ref()?.metrics.device(sizes::SEPARATOR_GRIP);
        let y = bar.thumb();
        Some(Thumb {
            x: bounds.origin.x..bounds.origin.x + width,
            y: bounds.origin.y + y.start..bounds.origin.y + y.end,
            hot,
        })
    }

    // Los enlaces y el puntero.

    /// El enlace que se abriría con un clic: con Ctrl, o Cmd en macOS, y el ratón de la
    /// vista.
    fn link_under_pointer(&self) -> Option<links::Link> {
        let held = self.mouse.modifiers;
        let asks = match self.keyboard.os {
            OperatingSystem::Mac | OperatingSystem::Ios => held.platform,
            // Con Alt también es AltGr.
            _ => held.control && !held.alt,
        };
        let is_free =
            self.mouse.held.is_empty() && matches!(self.mouse.drag, None | Some(Drag::Link(_)));
        if !asks || !is_free || self.is_program_s() {
            return None;
        }
        let spot = self.spot().filter(|spot| spot.inside)?;
        links::find(&self.frame.rows, spot.row, spot.col)
    }

    /// La forma del puntero encima de la rejilla. Con Mayús no cambia, aunque entonces el
    /// ratón sea de la vista: se repintaría con cada mayúscula que se escribe.
    fn pointer_style(&self) -> CursorStyle {
        let is_program_s = match &self.mouse.drag {
            Some(_) => false,
            None => !self.mouse.held.is_empty() || self.program_asks(),
        };
        if self.link.is_some() {
            CursorStyle::PointingHand
        } else if is_program_s {
            CursorStyle::Arrow
        } else {
            CursorStyle::IBeam
        }
    }

    /// Pone al día lo que depende de dónde está el puntero, y pide que se repinte solo si
    /// se ve distinto.
    pub(super) fn follow_pointer(&mut self, cx: &mut Context<Self>) {
        let link = self.link_under_pointer();
        let is_new = self.link != link;
        self.link = link;
        let looks = (self.thumb(cx), self.pointer_style());
        if is_new || self.thumb != looks.0 || (self.mouse.at.is_some() && self.style != looks.1) {
            cx.notify();
        }
    }

    /// Lo que se va a pintar de lo que depende del puntero.
    pub(super) fn settle_pointer(&mut self, cx: &Context<Self>) {
        self.thumb = self.thumb(cx);
        self.style = self.pointer_style();
    }
}

/// La fila `y` de la pantalla cuando se le aplique `next` a `frame`.
fn row_after<'a>(frame: &'a Frame, next: &'a Frame, y: usize) -> Option<&'a FrameRow> {
    if next.full {
        return next.rows.get(y);
    }
    let changed = next.rows.iter().find(|row| usize::from(row.y) == y);
    changed.or_else(|| frame.rows.get(y))
}

#[cfg(test)]
mod tests;
