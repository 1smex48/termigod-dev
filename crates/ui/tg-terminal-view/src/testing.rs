//! Lo que comparten los tests: una ventana con una vista dentro, y unas fuentes de
//! mentira que hacen todo lo que descoloca una rejilla.

use std::borrow::Cow;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use gpui::{
    App, AppContext, Bounds, Context, DevicePixels, Entity, Focusable, Font, FontId, FontMetrics,
    FontRun, FontStyle, FontWeight, GlyphId, Hsla, InputHandler, InteractiveElement, IntoElement,
    KeyDownEvent, KeyUpEvent, LineLayout, Modifiers as Held, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, OperatingSystem, ParentElement, Pixels, PlatformInfo,
    PlatformInput, PlatformTarget, PlatformTextSystem, Point, Render, RenderGlyphParams,
    ScrollDelta, ScrollEvent, ShapedGlyph, ShapedRun, Size, Styled, TestAppContext,
    TextRenderingMode, VisualTestContext, Window, div, point, px, size,
};
use gpui_component::scroll::ScrollbarMode;
use tg_core::Command;
use tg_settings::{AppearanceSettings, Motion, Settings, Theme};
use tg_types::TerminalId;
use tg_vt::{Cell, CellPixels, CellWidth, Frame, GridSize, InputEvent, KeyEvent};

use crate::keys::tests::{down, stroke, windows};
use crate::paint::Order;
use crate::view::{Ime, TerminalView};

/// El sistema de texto de verdad, con Lilex tal como viene con la app y sin abrir ninguna
/// ventana. En macOS solo se puede preparar en el hilo principal, y los tests van en otros: allí
/// lo mira `letras`, en `tg-ui`.
///
/// **Solo hay uno a la vez**, como en la app: el siguiente espera a que se suelte este. En
/// Windows todos comparten el mismo DirectWrite, y con varios en marcha a uno le sale a veces la
/// letra que le tocaba a otro.
#[cfg(any(windows, target_os = "linux"))]
pub(crate) struct RealText {
    text: gpui::WindowTextSystem,
    _turn: std::sync::MutexGuard<'static, ()>,
}

#[cfg(any(windows, target_os = "linux"))]
impl std::ops::Deref for RealText {
    type Target = gpui::WindowTextSystem;

    fn deref(&self) -> &Self::Target {
        &self.text
    }
}

#[cfg(any(windows, target_os = "linux"))]
pub(crate) fn text_with_lilex() -> RealText {
    static TURN: Mutex<()> = Mutex::new(());
    // Si otro test ha fallado con él, el turno sigue valiendo.
    let turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    // En Windows, con `true` da uno que no tiene letras.
    let system = gpui_platform::current_platform(cfg!(target_os = "linux")).text_system();
    let text = gpui::TextSystem::new(system);
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../tg-ui/assets/fonts/lilex");
    let fonts = ["Regular", "Bold", "Italic", "BoldItalic"].map(|style| {
        let file = format!("{folder}/Lilex-{style}.ttf");
        Cow::Owned(std::fs::read(file).unwrap())
    });
    text.add_fonts(fonts.into()).unwrap();
    RealText {
        text: gpui::WindowTextSystem::new(Arc::new(text)),
        _turn: turn,
    }
}

/// Las dos familias que hay: la que se pide y la que queda si no.
pub(crate) const INSTALLED: [&str; 2] = ["Rejilla", "De reserva"];
/// La fuente de lo que no está en ellas.
pub(crate) const FALLBACK: FontId = FontId(99);

/// Fuentes de mentira. El glifo de un carácter es su número en Unicode.
///
/// - Una letra mide 0,6 veces su tamaño, y 0,65 en negrita.
/// - `→→` es una ligadura: un glifo, `⟹`, para los dos caracteres.
/// - Los ideogramas (1), `⏺` (1,5), `·` (0,3) y los emoji (1,3) salen de otra fuente, y
///   ninguno mide lo que su sitio.
/// - Un acento suelto no avanza y va hacia atrás, y lo que sigue a U+200D no se ve. El
///   punto de debajo, U+0323, sale de la otra fuente.
/// - `De reserva` es más alta que la celda.
/// - Si una familia se pide otra vez con otro nombre u otras opciones, sus letras salen
///   desde entonces con otro número, también las de quien ya la tenía. Así lo hacen
///   Windows, con la variante que se pide, y macOS, con todas las de la familia.
#[derive(Default)]
pub(crate) struct Fonts {
    /// Las formas en las que se ha pedido cada familia, en orden.
    asked: Mutex<[Vec<Font>; 3]>,
    /// Los glifos que GPUI ha ido a pintar: fuente, glifo y si es un emoji.
    pub painted: Mutex<Vec<(FontId, GlyphId, bool)>>,
    /// El color de cada letra que se pinta, una por una. En `painted`, en cambio, GPUI solo
    /// pregunta por un glifo la primera vez.
    pub inks: Mutex<Vec<Hsla>>,
}

impl Fonts {
    /// Lo que sube el número de una fuente cada vez que se pide su familia de otra forma.
    const AGAIN: usize = 1000;

    /// Cuál es la fuente, se haya pedido de las formas que se haya pedido: el número que
    /// tuvo la primera vez.
    pub fn face(font: FontId) -> FontId {
        FontId(font.0 % Self::AGAIN)
    }

    /// El número con el que salen ahora las letras de `font`.
    fn latest(&self, font: FontId) -> FontId {
        let face = Self::face(font).0;
        let asked = self.asked.lock().unwrap_or_else(PoisonError::into_inner);
        let times = asked.get(face / 10).map_or(1, Vec::len);
        FontId(face + (times - 1) * Self::AGAIN)
    }
}

impl PlatformTextSystem for Fonts {
    fn add_fonts(&self, _: Vec<Cow<'static, [u8]>>) -> gpui::Result<()> {
        Ok(())
    }

    fn all_font_names(&self) -> Vec<String> {
        INSTALLED.map(str::to_owned).to_vec()
    }

    fn font_id(&self, font: &Font) -> gpui::Result<FontId> {
        let named = |name: &&str| font.family.eq_ignore_ascii_case(name);
        let family = INSTALLED.iter().position(named);
        // GPUI prueba con las suyas si una no está, y sin ninguna es un pánico.
        let family = family.or((font.family == "Arial").then_some(2));
        let Some(family) = family else {
            return Err(std::io::Error::other("no está instalada").into());
        };
        let bold = usize::from(font.weight == FontWeight::BOLD);
        let italic = usize::from(font.style == FontStyle::Italic);

        let wanted = Font {
            weight: FontWeight::default(),
            style: FontStyle::default(),
            ..font.clone()
        };
        let asked = &mut self.asked.lock().unwrap_or_else(PoisonError::into_inner)[family];
        let time = asked.iter().position(|font| *font == wanted);
        let time = time.unwrap_or_else(|| {
            asked.push(wanted);
            asked.len() - 1
        });
        Ok(FontId(time * Self::AGAIN + 10 * family + bold + 2 * italic))
    }

    fn font_metrics(&self, font: FontId) -> FontMetrics {
        let tall = Self::face(font).0 / 10 == 1;
        FontMetrics {
            units_per_em: 1000,
            ascent: if tall { 1400. } else { 900. },
            descent: if tall { -800. } else { -200. },
            line_gap: 0.,
            underline_position: -100.,
            underline_thickness: 50.,
            cap_height: 700.,
            x_height: 500.,
            bounding_box: Bounds {
                origin: point(0., -200.),
                size: size(600., 1100.),
            },
        }
    }

    fn typographic_bounds(&self, _: FontId, _: GlyphId) -> gpui::Result<Bounds<f32>> {
        Ok(Bounds::default())
    }

    fn advance(&self, _: FontId, _: GlyphId) -> gpui::Result<Size<f32>> {
        Ok(size(600., 0.))
    }

    fn glyph_for_char(&self, _: FontId, ch: char) -> Option<GlyphId> {
        Some(GlyphId(u32::from(ch)))
    }

    fn glyph_raster_bounds(
        &self,
        params: &RenderGlyphParams,
    ) -> gpui::Result<Bounds<DevicePixels>> {
        let mut painted = self.painted.lock().unwrap_or_else(PoisonError::into_inner);
        painted.push((params.font_id, params.glyph_id, params.is_emoji));
        Ok(Bounds {
            origin: Point::default(),
            size: size(DevicePixels(1), DevicePixels(1)),
        })
    }

    fn rasterize_glyph(
        &self,
        params: &RenderGlyphParams,
        bounds: Bounds<DevicePixels>,
    ) -> gpui::Result<(Size<DevicePixels>, Vec<u8>)> {
        let bytes = if params.is_emoji { 4 } else { 1 };
        Ok((bounds.size, vec![0; bytes]))
    }

    fn layout_line(&self, text: &str, font_size: Pixels, runs: &[FontRun]) -> LineLayout {
        let font_at = |byte: usize| {
            let mut end = 0;
            let run = runs.iter().find(|run| {
                end += run.len;
                byte < end
            });
            run.map_or(FALLBACK, |run| self.latest(run.font_id))
        };
        let mut layout = LineLayout {
            font_size,
            len: text.len(),
            ascent: font_size * 0.9,
            descent: font_size * 0.2,
            ..LineLayout::default()
        };
        let mut chars = text.char_indices().peekable();
        while let Some((index, ch)) = chars.next() {
            let own = font_at(index);
            let bold = own.0 % 2 == 1;
            let (mut id, mut offset) = (u32::from(ch), Point::default());
            let (font, advance) = match ch {
                '→' if chars.next_if(|(_, next)| *next == '→').is_some() => {
                    id = u32::from('⟹');
                    (own, 1.2)
                }
                '\u{323}' => (FALLBACK, 0.),
                '\u{300}'..='\u{36F}' => {
                    offset = point(font_size * -0.5, px(-2.));
                    (own, 0.)
                }
                '\u{200D}' => {
                    chars.next();
                    continue;
                }
                '⏺' => (FALLBACK, 1.5),
                '·' => (FALLBACK, 0.3),
                '\u{1F000}'.. => (FALLBACK, 1.3),
                '\u{2E80}'.. => (FALLBACK, 1.),
                _ => (own, if bold { 0.65 } else { 0.6 }),
            };
            let glyph = ShapedGlyph {
                id: GlyphId(id),
                position: point(layout.width, px(0.)) + offset,
                index,
                is_emoji: ch >= '\u{1F000}',
            };
            match layout.runs.last_mut() {
                Some(run) if run.font_id == font => run.glyphs.push(glyph),
                _ => layout.runs.push(ShapedRun {
                    font_id: font,
                    glyphs: std::iter::once(glyph).collect(),
                }),
            }
            layout.width += font_size * advance;
        }
        layout
    }

    fn glyph_dilation_for_color(&self, color: Hsla) -> u8 {
        let mut inks = self.inks.lock().unwrap_or_else(PoisonError::into_inner);
        inks.push(color);
        0
    }

    fn recommended_rendering_mode(&self, _: FontId, _: Pixels) -> TextRenderingMode {
        TextRenderingMode::Grayscale
    }
}

/// Una vista sola en su ventana, con el foco, y lo que le ha mandado al núcleo.
pub(crate) struct Bench {
    pub view: Entity<TerminalView>,
    pub cx: VisualTestContext,
    pub sent: Rc<RefCell<Vec<Command>>>,
    pub fonts: Arc<Fonts>,
}

/// Los ajustes de los tests: una letra que está instalada y sin contraste mínimo, para
/// que los colores salgan como se piden.
pub(crate) fn settings() -> Settings {
    let mut settings = Settings::default();
    settings.font.family = tg_settings::FontFamily::new(INSTALLED[0]).unwrap();
    settings.terminal.min_contrast = tg_settings::MinContrast::new(1.).unwrap();
    settings
}

/// La apariencia de los tests, que no depende de cómo tenga puesto Windows quien los
/// ejecuta.
pub(crate) fn appearance() -> AppearanceSettings {
    AppearanceSettings {
        theme: Theme::Dark,
        motion: Motion::Full,
        cursor_blink: true,
    }
}

impl Bench {
    /// Con `screen` en una ventana en la que cabe justo: con el foco, la pantalla al 100 %
    /// y el primer tamaño ya mandado.
    pub fn new(cx: &mut TestAppContext, screen: Frame) -> Self {
        let mut bench = Self::open(cx, screen);
        bench.settle(1.);
        bench
    }

    /// La ventana en la que caben justo esas celdas, de 8 por 17, con los márgenes.
    pub fn room_for(cols: u16, rows: u16) -> Size<Pixels> {
        let (cols, rows) = (f32::from(cols), f32::from(rows));
        size(px(cols * 8. + 16.), px(rows * 17. + 8.))
    }

    /// Recién abierta: sin el foco y con la pantalla al 200 %, que es como abre GPUI las
    /// ventanas de los tests.
    pub fn open(cx: &mut TestAppContext, screen: Frame) -> Self {
        let fonts = Arc::new(Fonts::default());
        let room = Self::room_for(screen.size.cols(), screen.size.rows());
        let mut bench = Self::open_with(cx, fonts.clone(), screen, &settings(), room);
        bench.fonts = fonts;
        bench
    }

    /// Con otras fuentes, otros ajustes y otra ventana.
    pub fn open_with(
        cx: &mut TestAppContext,
        text: Arc<dyn PlatformTextSystem>,
        screen: Frame,
        settings: &Settings,
        room: Size<Pixels>,
    ) -> Self {
        let sent = Rc::new(RefCell::new(Vec::new()));
        let sender = Rc::clone(&sent);
        let bench = Self::open_view(cx, text, room, |window, cx| {
            let send = Box::new(move |command| sender.borrow_mut().push(command));
            let terminal = TerminalId::new(7);
            TerminalView::with_sender(terminal, screen, send, settings, window, cx)
        });
        Self { sent, ..bench }
    }

    /// Como [`Self::new`], en Windows aunque el test se ejecute en otro sistema.
    pub fn on_windows(cx: &mut TestAppContext, screen: Frame) -> Self {
        set_os(cx, OperatingSystem::Windows);
        Self::new(cx, screen)
    }

    /// Con otra vista. Lo que mande, si no es a `sent`, es cosa de quien la hace.
    pub fn open_view(
        cx: &mut TestAppContext,
        text: Arc<dyn PlatformTextSystem>,
        room: Size<Pixels>,
        build: impl FnOnce(&mut Window, &mut Context<TerminalView>) -> TerminalView,
    ) -> Self {
        let platform = cx.update(|cx| cx.platform_info());
        let mut cx = TestAppContext::build_with_text_system(
            cx.dispatcher.clone(),
            cx.test_function_name(),
            text,
        );
        cx.set_platform_info(platform);
        cx.update(|cx| {
            tg_ui::init(cx);
            tg_ui::set_appearance(appearance(), cx);
            // La barra, como sale de serie en Windows. En los demás depende del sistema.
            gpui_component::Theme::set_scrollbar_mode(ScrollbarMode::Hover, cx);
        });
        let window = cx.open_window(room, build);
        let view = window.root(&mut cx).unwrap();
        let cx = VisualTestContext::from_window(*window, &cx);
        cx.run_until_parked();
        Self {
            view,
            cx,
            sent: Rc::default(),
            fonts: Arc::default(),
        }
    }

    /// Pone la pantalla a esa escala y el foco en la vista, y deja que se asiente.
    pub fn settle(&mut self, scale: f32) {
        self.cx.simulate_scale_factor_change(scale);
        self.wait(Duration::from_secs(1));
        self.sent.borrow_mut().clear();
        self.focus();
    }

    /// Le da el foco a la vista y pone su ventana delante.
    pub fn focus(&mut self) {
        let focus = self
            .view
            .read_with(&self.cx, |view, cx| view.focus_handle(cx));
        self.cx.update(|window, cx| {
            window.activate_window();
            focus.focus(window, cx);
        });
        self.cx.run_until_parked();
    }

    pub fn update<R>(
        &mut self,
        f: impl FnOnce(&mut TerminalView, &mut Context<TerminalView>) -> R,
    ) -> R {
        let result = self.view.update(&mut self.cx, f);
        self.cx.run_until_parked();
        result
    }

    /// Lo que llega del núcleo.
    pub fn show(&mut self, frame: Frame) {
        self.update(|view, cx| view.set_screen(frame, cx)).unwrap();
    }

    pub fn renders(&mut self) -> u64 {
        self.view.read_with(&self.cx, |view, _| view.renders())
    }

    /// Cuántas veces se pinta mientras se hace `f`.
    pub fn renders_in(&mut self, f: impl FnOnce(&mut Self)) -> u64 {
        let before = self.renders();
        f(self);
        self.renders() - before
    }

    pub fn wait(&mut self, time: Duration) {
        self.cx.executor().advance_clock(time);
        self.cx.run_until_parked();
    }

    /// Si la vista tiene algún reloj en marcha. No se le pregunta a GPUI: su reloj de los
    /// tests sigue contando los de las tareas que ya se han soltado.
    pub fn has_clocks(&mut self) -> bool {
        self.view.read_with(&self.cx, |view, _| view.has_clocks())
    }

    /// Lo que se pinta, con la rejilla en la esquina: primero todo menos el cursor, y
    /// después el cursor.
    pub fn orders(&mut self) -> (Vec<Order>, Vec<Order>) {
        self.view.read_with(&self.cx, |view, _| {
            let (mut content, mut cursor) = (Vec::new(), Vec::new());
            view.orders(Point::default(), &mut |order| content.push(order));
            view.cursor_orders(Point::default(), &mut |order| cursor.push(order));
            (content, cursor)
        })
    }

    /// Lo que se resalta y el tirador de la barra, con la rejilla en su sitio.
    pub fn highlights(&mut self) -> (Vec<Order>, Vec<Order>) {
        self.view.read_with(&self.cx, |view, _| {
            let (mut marks, mut thumb) = (Vec::new(), Vec::new());
            view.highlight_orders(point(8, 4), &mut |order| marks.push(order));
            view.thumb_orders(&mut |order| thumb.push(order));
            (marks, thumb)
        })
    }

    /// Pone el teclado español de Windows.
    pub fn use_spanish_keyboard(&mut self) {
        self.update(|view, _| view.set_keyboard(windows()));
    }

    /// Pulsa una tecla como lo hace un sistema: se la da a la ventana, que mira los
    /// atajos y se la pasa a la vista, y si nadie se la queda da el texto que escribe,
    /// que es `gives`. Devuelve si se la ha quedado alguien. Las teclas se escriben como
    /// en [`down`].
    pub fn press(&mut self, keys: &str, typed: &str, gives: &[&str]) -> bool {
        self.press_event(down(keys, typed), gives)
    }

    pub fn press_event(&mut self, event: KeyDownEvent, gives: &[&str]) -> bool {
        let event = PlatformInput::KeyDown(event);
        let result = self
            .cx
            .update(|window, cx| window.dispatch_event(event, cx));
        if result.propagate {
            for text in gives {
                self.ime(|ime, window, cx| ime.replace_text_in_range(None, text, window, cx));
            }
        }
        self.cx.run_until_parked();
        !result.propagate
    }

    /// Suelta una tecla. Devuelve si se la ha quedado alguien.
    pub fn release(&mut self, keys: &str) -> bool {
        let keystroke = stroke(keys, "");
        let event = PlatformInput::KeyUp(KeyUpEvent { keystroke });
        let result = self
            .cx
            .update(|window, cx| window.dispatch_event(event, cx));
        self.cx.run_until_parked();
        !result.propagate
    }

    /// Lo que el sistema le pide a la vista cuando escribe en ella.
    pub fn ime<R>(&mut self, f: impl FnOnce(&mut Ime, &mut Window, &mut App) -> R) -> R {
        let mut ime = Ime::new(self.view.downgrade());
        let result = self.cx.update(|window, cx| f(&mut ime, window, cx));
        self.cx.run_until_parked();
        result
    }

    /// La pone dentro de la raíz de GPUI Kit, como en la app, con un espacio de trabajo en
    /// medio.
    pub fn in_root(&mut self) {
        let terminal = self.view.clone();
        self.cx.update(|window, cx| {
            let content = cx.new(|_| Workspace(terminal));
            window.replace_root(cx, |window, cx| {
                gpui_component::Root::new(content, window, cx)
            });
        });
        self.focus();
        self.sent.borrow_mut().clear();
    }

    /// Pulsa un botón del ratón, que es el clic `count` de una serie.
    pub fn mouse_down(&mut self, at: Point<Pixels>, button: MouseButton, held: Held, count: usize) {
        self.cx.simulate_event(MouseDownEvent {
            button,
            position: at,
            modifiers: held,
            click_count: count,
            first_mouse: false,
        });
    }

    pub fn mouse_up(&mut self, at: Point<Pixels>, button: MouseButton, held: Held) {
        self.cx.simulate_event(MouseUpEvent {
            button,
            position: at,
            modifiers: held,
            click_count: 1,
        });
    }

    /// Mueve el puntero, con ese botón pulsado si lo hay.
    pub fn mouse_move(&mut self, at: Point<Pixels>, button: Option<MouseButton>, held: Held) {
        self.cx.simulate_event(MouseMoveEvent {
            position: at,
            pressed_button: button,
            modifiers: held,
        });
    }

    /// Gira la rueda: hacia arriba, en positivo.
    pub fn wheel(&mut self, at: Point<Pixels>, delta: ScrollDelta, held: Held) {
        self.cx.simulate_event(ScrollEvent {
            position: at,
            delta,
            modifiers: held,
            ..ScrollEvent::default()
        });
    }

    /// Arrastra con el botón izquierdo de un sitio a otro, y lo suelta.
    pub fn drag(&mut self, from: Point<Pixels>, to: Point<Pixels>, held: Held) {
        self.mouse_down(from, MouseButton::Left, held, 1);
        self.mouse_move(to, Some(MouseButton::Left), held);
        self.mouse_up(to, MouseButton::Left, held);
    }

    /// Lo que se ha mandado desde la última vez.
    pub fn sent(&mut self) -> Vec<Command> {
        std::mem::take(&mut *self.sent.borrow_mut())
    }

    /// Las teclas que se han mandado desde la última vez.
    pub fn keys(&mut self) -> Vec<KeyEvent> {
        let sent = std::mem::take(&mut *self.sent.borrow_mut());
        let keys = sent.into_iter().map(|command| match command {
            Command::Input {
                terminal,
                event: InputEvent::Key(event),
            } => {
                assert_eq!(terminal, TerminalId::new(7));
                event
            }
            other => panic!("no es una tecla: {other:?}"),
        });
        keys.collect()
    }

    /// Los tamaños que se han mandado desde la última vez.
    pub fn sizes(&mut self) -> Vec<(u16, u16, CellPixels)> {
        let sent = std::mem::take(&mut *self.sent.borrow_mut());
        let sizes = sent.into_iter().map(|command| match command {
            Command::Resize {
                terminal,
                size,
                cell_px,
            } => {
                assert_eq!(terminal, TerminalId::new(7));
                (size.cols(), size.rows(), cell_px)
            }
            other => panic!("no es un tamaño: {other:?}"),
        });
        sizes.collect()
    }
}

/// Un espacio de trabajo con un terminal y nada más.
struct Workspace(Entity<TerminalView>);

impl Render for Workspace {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .key_context("Workspace")
            .child(self.0.clone())
    }
}

/// El centro de una celda, en una ventana de `Bench` al 100 %.
pub(crate) fn at(col: u16, row: u16) -> Point<Pixels> {
    near(f32::from(col) + 0.5, f32::from(row) + 0.5)
}

/// Un punto de esa ventana, en celdas desde la esquina de la rejilla.
pub(crate) fn near(col: f32, row: f32) -> Point<Pixels> {
    point(px(8. + col * 8.), px(4. + row * 17.))
}

/// Una pantalla de ese tamaño con esas filas, y lo demás vacío. El cursor no se ve.
pub(crate) fn screen(cols: u16, rows: u16, lines: &[Vec<Cell>]) -> Frame {
    let mut frame = Frame::blank(GridSize::new(cols, rows).unwrap());
    frame.cursor.visible = false;
    for (row, cells) in frame.rows.iter_mut().zip(lines) {
        assert!(cells.len() <= row.cells.len(), "no caben {}", cells.len());
        row.cells[..cells.len()].copy_from_slice(cells);
    }
    frame.validate().unwrap();
    frame
}

/// El texto en celdas, con las dos de cada carácter ancho.
pub(crate) fn cells(text: &str) -> Vec<Cell> {
    let mut cells = Vec::new();
    for ch in text.chars() {
        let cell = Cell::narrow(ch);
        if ch < '\u{2E80}' {
            cells.push(cell);
            continue;
        }
        let width = CellWidth::Wide;
        cells.push(Cell { width, ..cell });
        cells.push(Cell {
            width: CellWidth::SpacerTail,
            ..Cell::BLANK
        });
    }
    cells
}

/// Pone en esas celdas un enlace a `target`.
pub(crate) fn link(row: &mut tg_vt::FrameRow, cols: std::ops::Range<usize>, target: &str) {
    let known = row.links.iter().position(|known| known == target);
    let place = known.unwrap_or_else(|| {
        row.links.push(target.to_owned());
        row.links.len() - 1
    });
    for cell in &mut row.cells[cols] {
        cell.link = u16::try_from(place + 1).unwrap();
    }
}

/// El sistema del que son las teclas y los atajos de lo que se abra después.
pub(crate) fn set_os(cx: &mut TestAppContext, os: OperatingSystem) {
    let target = PlatformTarget::Native;
    cx.set_platform_info(PlatformInfo { os, target });
}

/// Un fotograma parcial de `base` con solo esas filas.
pub(crate) fn partial(base: &Frame, lines: &[(u16, Vec<Cell>)]) -> Frame {
    let mut frame = base.clone();
    frame.full = false;
    frame.rows = lines
        .iter()
        .map(|(y, cells)| {
            let mut row = tg_vt::FrameRow::blank(*y, base.size.cols());
            row.cells[..cells.len()].copy_from_slice(cells);
            row
        })
        .collect();
    frame.validate().unwrap();
    frame
}
