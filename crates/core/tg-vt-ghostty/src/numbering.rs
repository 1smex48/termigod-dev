//! La numeración absoluta de las líneas ([`tg_vt::LineBounds`]).
//!
//! libghostty-vt no lleva la cuenta de cuántas filas han pasado por el
//! historial: dice cuántas hay ahora (`GHOSTTY_TERMINAL_DATA_SCROLLBACK_ROWS`)
//! y deja seguir una fila con una referencia con seguimiento
//! (`grid_ref_tracked.h`). La primera línea conservada solo cambia cuando se
//! sueltan filas por arriba: al podarse el historial o al borrarse.
//!
//! Tras cada trozo de `feed` y cada cambio de tamaño se miran cinco
//! referencias, puestas en la puesta al día anterior en la fila más
//! antigua, en la más reciente del historial y en tres filas de la pantalla
//! (arriba, en medio y abajo). Si una fila que tenía el número `n` está
//! ahora en la fila `y` contando desde la más antigua, la más antigua es la
//! `n - y`. Qué referencias valen, medido en P9:
//!
//! 1. Las del historial. Sus filas no se mueven: al podarse o borrarse, la
//!    referencia se queda sin punto.
//! 2. Si no queda ninguna, las de la pantalla que han pasado al historial
//!    al desplazarse la pantalla entera. Una región de desplazamiento
//!    (`DECSTBM`) puede mover la de una fila borrada a la fila de arriba, y
//!    entonces da un número de más: vale la menor.
//! 3. Si tampoco, las de la pantalla que siguen en su fila, como tras
//!    borrar el historial (`CSI 3 J`).
//!
//! Después se vuelven a poner las cinco en esas filas, con sus números. Si
//! no queda ninguna, como tras un reinicio completo (`ESC c`), se dan por
//! perdidas todas las filas que había: la más antigua de ahora recibe el
//! número siguiente a la última de antes. La primera línea no baja nunca; el
//! número de la última sí puede bajar, si la pantalla encoge antes de un
//! `ESC c` recibido con la alternativa puesta.
//!
//! Sin historial, libghostty suelta las filas que salen por arriba y mueve
//! sus referencias a otra fila; con un historial de una página, al podarlo
//! suelta de golpe todas las que se seguían. Por eso la terminal siempre
//! guarda varias páginas, y más líneas de las que piden las opciones, y la
//! numeración enseña solo las pedidas: la primera línea que da no baja de la
//! de arriba de la pantalla menos las pedidas (ver `history_limits`, en el
//! backend).
//!
//! Una referencia también cambia lo que hace la biblioteca. Al quitar filas,
//! suelta antes las que están en blanco debajo del texto, y al estrechar no
//! rehace esas, salvo las que tienen un fondo de color; pero ninguna de las
//! dos cosas si las señala una referencia, y entonces lo que sale por arriba
//! es el texto. Por eso, antes de un cambio de tamaño se sueltan las de la
//! pantalla que no están en su fila de arriba ([`Numbering::before_resize`]),
//! y las que no hacen falta no se guardan (nota 0004, «Encoger la pantalla
//! (2026-12-25)»).
//!
//! Cuántas guarda la terminal de más depende del tamaño de sus páginas, que
//! no es el mismo en todos los sistemas, así que una línea que dejó de
//! enseñarse no vuelve a hacerlo aunque la terminal la conserve: la primera
//! línea que se da tampoco baja, como dice [`tg_vt::LineBounds`]. Cuenta en
//! dos casos. Al crecer en filas trayendo historial
//! (`resize_pulls_scrollback`), se enseñan las pedidas menos las que subieron
//! a la pantalla, hasta que se escriben más. Y al ensanchar, las filas de una
//! línea partida se juntan y quedan menos de las pedidas: se enseñan esas. Al
//! cambiar de columnas los números cambian, y una sexta referencia, en la
//! primera fila que se enseña, dice cuál es después. La excepción es crecer
//! en más filas de las que se enseñan del historial: las que pasan a la
//! pantalla se ven, se enseñaran antes o no.
//!
//! Mientras la pantalla alternativa está activa no se toca nada: las
//! referencias siguen en la principal, que no cambia, y una nueva se pegaría
//! a la alternativa. La alternativa no tiene historial; sus filas se numeran
//! desde la fila de arriba de la principal al entrar.
//!
//! Aquí se guarda también dónde está subida la vista
//! ([`tg_vt::TerminalBackend::scroll`]): la línea de su fila de arriba. Sin
//! cambiar de columnas basta su número. Al cambiarlas los números cambian y
//! la sigue una séptima referencia, que solo existe mientras la vista está
//! subida. Si esa línea deja de enseñarse, la vista pasa a la primera que se
//! enseña, y si no queda ninguna por encima de la pantalla, vuelve abajo. Se
//! mira en cada puesta al día y no al pedir el fotograma: quien borra el
//! historial y sigue escribiendo deja la vista abajo, no en lo alto del
//! historial nuevo.

use tg_vt::{GridSize, LineBounds, Scroll};

use crate::ffi;
use crate::handles::{TerminalHandle, TrackedRef};
use crate::sink::terminal_get;

/// Una referencia con seguimiento, el número de la fila en la que se puso y,
/// si se puso en la pantalla, en qué fila de ella.
struct Anchor {
    tracked: TrackedRef,
    line: u64,
    active_row: Option<u64>,
}

/// Dónde está subida la vista: la línea de su fila de arriba y una referencia
/// a esa fila.
struct View {
    line: u64,
    row: TrackedRef,
}

/// La numeración de una terminal.
pub(crate) struct Numbering {
    /// La línea más antigua que conserva la pantalla principal.
    first: u64,
    /// La línea de la fila de arriba de la pantalla principal.
    top_line: u64,
    /// La línea más antigua que se enseña de la pantalla principal.
    first_shown: u64,
    /// Filas de la pantalla en la última puesta al día.
    rows: u16,
    /// Columnas en la última puesta al día.
    cols: u16,
    /// Las columnas han cambiado desde la última puesta al día de la pantalla
    /// principal: sus filas se han rehecho y sus números han cambiado.
    reflowed: bool,
    /// La pantalla alternativa está activa.
    alternate: bool,
    /// Cuántas líneas del historial se enseñan como mucho.
    visible_history: u64,
    anchors: Vec<Anchor>,
    /// La referencia de la fila de `first_shown`.
    shown_row: TrackedRef,
    /// Dónde está subida la vista de la pantalla principal; `None`, abajo. Su
    /// línea está siempre entre `first_shown` y la de antes de `top_line`.
    view: Option<View>,
}

impl Numbering {
    /// La numeración de una terminal recién creada, de tamaño `size`, que
    /// enseña como mucho `visible_history` líneas del historial.
    pub(crate) fn new(
        terminal: &TerminalHandle,
        size: GridSize,
        visible_history: u64,
    ) -> tg_vt::Result<Self> {
        let top = ffi::Point::new(ffi::POINT_TAG_ACTIVE, 0, 0);
        let mut numbering = Self {
            first: 0,
            top_line: 0,
            first_shown: 0,
            rows: size.rows(),
            cols: size.cols(),
            reflowed: false,
            alternate: false,
            visible_history,
            anchors: Vec::with_capacity(5),
            shown_row: TrackedRef::new(terminal, top)?,
            view: None,
        };
        numbering.place(terminal, 0)?;
        Ok(numbering)
    }

    /// Suelta las referencias de las filas de la pantalla que no son la de
    /// arriba. Hay que llamarla justo antes de cambiar el tamaño de la terminal:
    /// la biblioteca no quita una fila en blanco si la señala una. Las que quedan
    /// bastan para saber qué número tiene cada línea después, también con la
    /// pantalla alternativa activa, cuando no se pueden poner otras en la
    /// principal.
    pub(crate) fn before_resize(&mut self) {
        self.anchors
            .retain(|anchor| anchor.active_row.is_none_or(|row| row == 0));
    }

    /// Pone al día la numeración tras un cambio en la terminal, que ahora mide
    /// `size`.
    pub(crate) fn update(
        &mut self,
        terminal: &TerminalHandle,
        size: GridSize,
    ) -> tg_vt::Result<()> {
        // SAFETY: la terminal está viva; los datos son de los tipos que dice
        // la cabecera.
        let (screen, scrollback) = unsafe {
            (
                terminal_get::<i32>(
                    terminal.raw(),
                    ffi::DATA_ACTIVE_SCREEN,
                    "leer la pantalla activa",
                )?,
                terminal_get::<usize>(
                    terminal.raw(),
                    ffi::DATA_SCROLLBACK_ROWS,
                    "leer las filas del historial",
                )?,
            )
        };
        let screen = screen.ok_or_else(|| {
            tg_vt::Error::new("numerar las líneas", "no se pudo leer la pantalla activa")
        })?;
        let previous_rows = self.rows;
        self.rows = size.rows();
        self.reflowed |= self.cols != size.cols();
        self.cols = size.cols();
        if screen == ffi::SCREEN_ALTERNATE {
            self.alternate = true;
            return Ok(());
        }
        self.alternate = false;
        let scrollback = scrollback
            .and_then(|rows| u64::try_from(rows).ok())
            .ok_or_else(|| {
                tg_vt::Error::new("numerar las líneas", "no se pudo leer el historial")
            })?;

        let mut in_history: Option<u64> = None;
        let mut scrolled: Option<u64> = None;
        let mut unmoved: Option<u64> = None;
        for anchor in &self.anchors {
            let Some(point) = anchor.tracked.point(ffi::POINT_TAG_SCREEN)? else {
                continue;
            };
            let y = u64::from(point.y);
            let first = anchor.line.saturating_sub(y);
            match anchor.active_row {
                None => in_history = Some(in_history.map_or(first, |best| best.max(first))),
                Some(_) if y < scrollback => {
                    scrolled = Some(scrolled.map_or(first, |best| best.min(first)));
                }
                Some(row) if y == scrollback + row => {
                    unmoved = Some(unmoved.map_or(first, |best| best.max(first)));
                }
                Some(_) => {}
            }
        }
        // Si no sobrevive ninguna fila de las que se seguían, se perdieron todas
        // las que había.
        let first = in_history
            .or(scrolled)
            .or(unmoved)
            .unwrap_or_else(|| self.top_line.saturating_add(u64::from(previous_rows)));
        self.first = self.first.max(first);
        self.top_line = self.first.saturating_add(scrollback);
        let reflowed = std::mem::take(&mut self.reflowed);
        self.update_first_shown(reflowed)?;
        self.update_view(terminal, reflowed)?;
        self.place(terminal, scrollback)
    }

    /// Pone al día la primera línea que se enseña, con las demás ya al día.
    /// `reflowed` dice si las filas se han rehecho a otras columnas.
    fn update_first_shown(&mut self, reflowed: bool) -> tg_vt::Result<()> {
        let kept = if reflowed {
            // Los números han cambiado: la fila que era la primera dice cuál
            // es ahora. Si se podó, todas las que quedan son posteriores.
            self.shown_row
                .point(ffi::POINT_TAG_SCREEN)?
                .map_or(self.first, |point| {
                    self.first.saturating_add(u64::from(point.y))
                })
        } else {
            self.first_shown
        };
        self.first_shown = kept
            .max(self.first)
            .max(self.top_line.saturating_sub(self.visible_history))
            .min(self.top_line);
        Ok(())
    }

    /// Pone al día dónde está la vista, si está subida, con lo demás ya al
    /// día.
    fn update_view(&mut self, terminal: &TerminalHandle, reflowed: bool) -> tg_vt::Result<()> {
        let Some(view) = &self.view else {
            return Ok(());
        };
        let line = if reflowed {
            // Como en `update_first_shown`: si la fila se soltó, todas las
            // que quedan son posteriores.
            view.row
                .point(ffi::POINT_TAG_SCREEN)?
                .map_or(self.first_shown, |point| {
                    self.first.saturating_add(u64::from(point.y))
                })
        } else {
            view.line
        };
        self.look_at(terminal, line)
    }

    /// Deja la vista en `line`, o en la primera línea que se enseña si es
    /// anterior, o abajo si es de la pantalla.
    fn look_at(&mut self, terminal: &TerminalHandle, line: u64) -> tg_vt::Result<()> {
        let line = line.max(self.first_shown);
        if line >= self.top_line {
            self.view = None;
            return Ok(());
        }
        let y = u32::try_from(line - self.first).unwrap_or(u32::MAX);
        let point = ffi::Point::new(ffi::POINT_TAG_SCREEN, 0, y);
        match &mut self.view {
            Some(view) => {
                view.row.set(terminal, point)?;
                view.line = line;
            }
            None => {
                let row = TrackedRef::new(terminal, point)?;
                self.view = Some(View { line, row });
            }
        }
        Ok(())
    }

    /// Mueve la vista, como dice [`tg_vt::TerminalBackend::scroll`]. Con la
    /// alternativa activa no hay por dónde moverse: solo se atiende volver
    /// abajo, que olvida dónde estaba subida la principal.
    pub(crate) fn scroll(&mut self, terminal: &TerminalHandle, to: Scroll) -> tg_vt::Result<()> {
        if self.alternate {
            if to == Scroll::Bottom {
                self.view = None;
            }
            return Ok(());
        }
        let top = self.view.as_ref().map_or(self.top_line, |view| view.line);
        match to.target(top, self.first_shown, self.top_line) {
            Some(line) => self.look_at(terminal, line),
            None => {
                self.view = None;
                Ok(())
            }
        }
    }

    /// La línea de la fila de arriba de la vista si está subida por el
    /// historial. Con la alternativa activa se ve la alternativa.
    pub(crate) fn scrolled_to(&self) -> Option<u64> {
        if self.alternate {
            return None;
        }
        self.view.as_ref().map(|view| view.line)
    }

    /// Vuelve a poner las referencias en sus filas, con sus números. No deja
    /// ninguna de más: seguiría puesta en una fila que ya nadie mira.
    fn place(&mut self, terminal: &TerminalHandle, scrollback: u64) -> tg_vt::Result<()> {
        let rows = u64::from(self.rows.max(1));
        // (número de la línea, fila contando desde la más antigua, fila de
        // la pantalla)
        let mut points: Vec<(u64, u32, Option<u64>)> = Vec::with_capacity(5);
        let mut push = |line: u64, offset: u64, active_row: Option<u64>| {
            if let Ok(y) = u32::try_from(offset) {
                points.push((line, y, active_row));
            }
        };
        if scrollback > 0 {
            push(self.first, 0, None);
            push(self.first + scrollback - 1, scrollback - 1, None);
        }
        for row in [0, rows / 2, rows - 1] {
            push(self.top_line + row, scrollback + row, Some(row));
        }
        self.anchors.truncate(points.len());
        for (index, (line, y, active_row)) in points.into_iter().enumerate() {
            let point = ffi::Point::new(ffi::POINT_TAG_SCREEN, 0, y);
            match self.anchors.get_mut(index) {
                Some(anchor) => {
                    anchor.tracked.set(terminal, point)?;
                    anchor.line = line;
                    anchor.active_row = active_row;
                }
                None => self.anchors.push(Anchor {
                    tracked: TrackedRef::new(terminal, point)?,
                    line,
                    active_row,
                }),
            }
        }
        let shown = u32::try_from(self.first_shown - self.first).unwrap_or(u32::MAX);
        self.shown_row
            .set(terminal, ffi::Point::new(ffi::POINT_TAG_SCREEN, 0, shown))
    }

    /// La fila de arriba de la pantalla activa.
    pub(crate) fn top_line(&self) -> u64 {
        self.top_line
    }

    /// La línea más antigua que guarda libghostty de la pantalla principal,
    /// se enseñe o no: la que está en la fila 0 de sus coordenadas.
    pub(crate) fn first(&self) -> u64 {
        self.first
    }

    /// Si la pantalla alternativa estaba activa en la última puesta al día.
    pub(crate) fn alternate(&self) -> bool {
        self.alternate
    }

    /// Primera y última línea de la pantalla activa, de `rows` filas.
    pub(crate) fn bounds(&self, rows: u16) -> LineBounds {
        let last = self.top_line.saturating_add(u64::from(rows.max(1)) - 1);
        let first = if self.alternate {
            self.top_line
        } else {
            self.first_shown
        };
        LineBounds { first, last }
    }
}
