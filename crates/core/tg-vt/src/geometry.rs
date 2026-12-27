//! Medidas que acompañan al trait: el tamaño de una celda en píxeles y la
//! numeración absoluta de las líneas.

use std::fmt;

use serde::{Deserialize, Serialize};
use tg_types::GridSize;

/// Tamaño de una celda de la rejilla, en píxeles.
///
/// Lo recibe [`TerminalBackend::resize`](crate::TerminalBackend::resize)
/// junto al tamaño en celdas. El núcleo lo necesita para contestar a las
/// consultas de tamaño en píxeles (`CSI 14 t` y `CSI 16 t`) y para los
/// informes de ratón en píxeles.
///
/// Son enteros: la vista redondea el tamaño real de su celda, que puede
/// llevar decimales con escalas como el 125 %. Por eso un punto de la ventana
/// no se convierte en celda dividiendo por estas medidas: la celda la calcula
/// la vista y viaja en el [`MouseEvent`](crate::MouseEvent).
///
/// **No existe una celda de cero píxeles de ancho o de alto.** Un núcleo
/// divide por estas medidas, así que el tipo no deja construirla:
/// [`CellPixels::new`] devuelve un error, y deserializar un cero falla con
/// ese mismo error. Quien no tiene ventana (un test, una herramienta sin
/// interfaz) da un tamaño cualquiera, como 8 por 16.
///
/// Se copia por valor y se serializa como `{"width":8,"height":16}`.
///
/// ```
/// use tg_vt::CellPixels;
///
/// let cell = CellPixels::new(8, 16)?;
/// assert_eq!((cell.width(), cell.height()), (8, 16));
/// assert!(CellPixels::new(0, 16).is_err());
/// # Ok::<(), tg_vt::CellPixelsError>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "CellPixelsWire")]
pub struct CellPixels {
    width: u16,
    height: u16,
}

impl CellPixels {
    /// Crea el tamaño de una celda de `width` píxeles de ancho por `height`
    /// de alto.
    ///
    /// Falla si alguna de las dos medidas es cero.
    pub const fn new(width: u16, height: u16) -> Result<Self, CellPixelsError> {
        if width == 0 || height == 0 {
            return Err(CellPixelsError { width, height });
        }
        Ok(Self { width, height })
    }

    /// Ancho de la celda, en píxeles. Al menos 1.
    pub const fn width(self) -> u16 {
        self.width
    }

    /// Alto de la celda, en píxeles. Al menos 1.
    pub const fn height(self) -> u16 {
        self.height
    }
}

/// Lo que se lee del texto antes de comprobarlo; [`CellPixels`] sale de él
/// pasando por [`CellPixels::new`].
#[derive(Deserialize)]
#[serde(
    rename = "CellPixels",
    deny_unknown_fields,
    expecting = "un tamaño de celda (un objeto con `width` y `height`)"
)]
struct CellPixelsWire {
    width: u16,
    height: u16,
}

impl TryFrom<CellPixelsWire> for CellPixels {
    type Error = CellPixelsError;

    fn try_from(wire: CellPixelsWire) -> Result<Self, Self::Error> {
        Self::new(wire.width, wire.height)
    }
}

/// Se pidió una celda de cero píxeles de ancho o de alto.
///
/// Guarda las dos medidas que se pidieron, para que el mensaje las diga.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CellPixelsError {
    width: u16,
    height: u16,
}

impl CellPixelsError {
    /// El ancho que se pidió.
    pub const fn width(self) -> u16 {
        self.width
    }

    /// El alto que se pidió.
    pub const fn height(self) -> u16 {
        self.height
    }
}

impl fmt::Display for CellPixelsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "tamaño de celda no válido ({} por {} píxeles): \
             hace falta al menos un píxel de ancho y uno de alto",
            self.width, self.height
        )
    }
}

impl std::error::Error for CellPixelsError {}

/// Los bytes con los que se avisa al programa de que el terminal mide `size`
/// celdas de `cell_px` píxeles cada una: el aviso de tamaño del modo 2048,
/// `CSI 48 ; filas ; columnas ; alto ; ancho t`, con el alto y el ancho de la
/// rejilla entera en píxeles.
///
/// [`TerminalBackend::resize`](crate::TerminalBackend::resize) no tiene por
/// dónde escribir al programa. Quien cambia el tamaño escribe estos bytes en
/// el PTY después de `resize`, y solo si el programa pidió el aviso
/// ([`Modes::in_band_size_reports`](crate::Modes::in_band_size_reports)).
///
/// ```
/// use tg_vt::{CellPixels, GridSize, in_band_size_report};
///
/// let report = in_band_size_report(GridSize::new(80, 24)?, CellPixels::new(8, 16)?);
/// assert_eq!(report, b"\x1b[48;24;80;384;640t");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn in_band_size_report(size: GridSize, cell_px: CellPixels) -> Vec<u8> {
    // Dos u16 multiplicados caben en un u32.
    let height = u32::from(size.rows()) * u32::from(cell_px.height());
    let width = u32::from(size.cols()) * u32::from(cell_px.width());
    format!("\x1b[48;{};{};{height};{width}t", size.rows(), size.cols()).into_bytes()
}

/// Primera y última línea que conserva el terminal, con numeración absoluta.
///
/// # Numeración absoluta
///
/// Una línea es una fila de la rejilla, esté en la pantalla o en el
/// historial. Cada una lleva un número que no cambia mientras se conserva:
///
/// - En un terminal recién creado, la fila de arriba de la pantalla es la
///   línea 0 y la de abajo, la `filas - 1`.
/// - Cada vez que la pantalla se desplaza y entra una fila nueva por abajo,
///   esa fila recibe el número siguiente, y [`last`](Self::last) sube en uno.
/// - Cuando el historial se llena y suelta su línea más antigua,
///   [`first`](Self::first) sube. Los números de las demás no cambian: eso es
///   lo que quiere decir «estable al rotar el historial».
///
/// Así, quien guarda un número de línea (una marca de prompt, el principio de
/// una selección) sigue apuntando al mismo texto aunque entre más salida, y
/// sabe que lo ha perdido cuando el número queda por debajo de `first`.
///
/// La numeración es la de la pantalla que está activa. Dos casos quedan sin
/// fijar hasta que el primer backend los mida, y hasta entonces quien guarde
/// números de línea los da por caducados cuando ocurren: un cambio de tamaño
/// que reajusta las líneas largas, y la entrada y la salida de la pantalla
/// alternativa, que no tiene historial.
///
/// Las dos cotas se incluyen, y siempre `first <= last`: un terminal tiene
/// al menos una fila.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct LineBounds {
    /// La línea más antigua que se conserva.
    pub first: u64,
    /// La última línea: la fila de abajo de la pantalla.
    pub last: u64,
}

impl LineBounds {
    /// `true` si la línea `line` se conserva todavía.
    pub const fn contains(self, line: u64) -> bool {
        self.first <= line && line <= self.last
    }

    /// El rango que abarca todo lo conservado, para pedírselo a
    /// [`TerminalBackend::scrollback_text`](crate::TerminalBackend::scrollback_text).
    pub const fn range(self) -> LineRange {
        LineRange {
            start: self.first,
            end: self.last.saturating_add(1),
        }
    }
}

/// Rango de líneas `[start, end)`, con la numeración absoluta que explica
/// [`LineBounds`].
///
/// Incluye `start` y no incluye `end`, como los rangos de Rust. Un rango con
/// `start >= end` está vacío. No tiene por qué caer dentro de lo conservado:
/// quien lo recibe usa solo la parte que se conserva
/// ([`clamp_to`](Self::clamp_to)).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct LineRange {
    /// La primera línea del rango.
    pub start: u64,
    /// La línea siguiente a la última del rango.
    pub end: u64,
}

impl LineRange {
    /// Crea el rango `[start, end)`.
    pub const fn new(start: u64, end: u64) -> Self {
        Self { start, end }
    }

    /// `true` si el rango no tiene ninguna línea.
    pub const fn is_empty(self) -> bool {
        self.start >= self.end
    }

    /// Cuántas líneas tiene el rango.
    pub const fn len(self) -> u64 {
        self.end.saturating_sub(self.start)
    }

    /// La parte del rango que cae dentro de `bounds`.
    ///
    /// Si no coinciden en nada, el resultado está vacío.
    pub fn clamp_to(self, bounds: LineBounds) -> Self {
        let kept = bounds.range();
        Self {
            start: self.start.max(kept.start),
            end: self.end.min(kept.end),
        }
    }
}

/// Una celda de una línea, esté en la pantalla o en el historial.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct CellPos {
    /// La línea, con la numeración absoluta que explica [`LineBounds`].
    pub line: u64,
    /// La columna, desde 0.
    pub col: u16,
}

impl CellPos {
    /// La celda de la columna `col` de la línea `line`.
    pub const fn new(line: u64, col: u16) -> Self {
        Self { line, col }
    }
}

/// Lo que hay entre dos celdas, las dos incluidas, leído como se lee: hasta el
/// final de la primera línea, las de en medio enteras y la última hasta su
/// celda. Es lo que se selecciona al arrastrar el ratón de una a otra, y da
/// igual cuál de las dos vaya delante.
///
/// Se le pide su texto a [`TerminalBackend::text`](crate::TerminalBackend::text).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TextSpan {
    /// Donde se empezó.
    pub from: CellPos,
    /// Donde se acabó.
    pub to: CellPos,
}

impl TextSpan {
    /// Lo que hay entre `from` y `to`.
    pub const fn new(from: CellPos, to: CellPos) -> Self {
        Self { from, to }
    }

    /// Lo mismo, con la celda que se lee antes en `from`.
    #[must_use]
    pub fn ordered(self) -> Self {
        Self {
            from: self.from.min(self.to),
            to: self.from.max(self.to),
        }
    }

    /// La parte que cae en las líneas de `bounds`, ya ordenada, en un terminal
    /// de `cols` columnas, o `None` si no queda nada. Una columna que no existe
    /// cuenta como la última.
    ///
    /// ```
    /// use tg_vt::{CellPos, LineBounds, TextSpan};
    ///
    /// let kept = LineBounds { first: 10, last: 20 };
    /// // La línea 8 ya no se conserva: empieza en la más antigua.
    /// let span = TextSpan::new(CellPos::new(12, 99), CellPos::new(8, 5));
    /// let expected = TextSpan::new(CellPos::new(10, 0), CellPos::new(12, 79));
    /// assert_eq!(span.clamp_to(kept, 80), Some(expected));
    /// ```
    pub fn clamp_to(self, bounds: LineBounds, cols: u16) -> Option<Self> {
        let Self { mut from, mut to } = self.ordered();
        let last_col = cols.saturating_sub(1);
        if to.line < bounds.first || from.line > bounds.last {
            return None;
        }
        if from.line < bounds.first {
            from = CellPos::new(bounds.first, 0);
        }
        if to.line > bounds.last {
            to = CellPos::new(bounds.last, last_col);
        }
        from.col = from.col.min(last_col);
        to.col = to.col.min(last_col);
        Some(Self { from, to })
    }
}

/// A dónde se mueve lo que se ve de un terminal por su historial: lo que
/// recibe [`TerminalBackend::scroll`](crate::TerminalBackend::scroll).
///
/// Las líneas llevan la numeración absoluta de [`LineBounds`].
///
/// ```
/// use tg_vt::Scroll;
///
/// // Con la línea 40 arriba, el historial desde la 10 y la pantalla desde
/// // la 50, tres líneas hacia arriba dejan arriba la 37.
/// assert_eq!(Scroll::By(-3).target(40, 10, 50), Some(37));
/// // Diez hacia abajo llegan a la pantalla, y otra vez se ve lo de abajo.
/// assert_eq!(Scroll::By(10).target(40, 10, 50), None);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Scroll {
    /// Abajo: se ve la pantalla, y se mueve con lo que escribe el programa.
    /// Así empieza un terminal.
    Bottom,
    /// Esta línea pasa a ser la primera que se ve. Es lo que pide quien
    /// arrastra la barra de desplazamiento o salta a una marca de prompt.
    To(u64),
    /// Estas líneas desde donde se está: hacia abajo si es positivo y hacia
    /// arriba si es negativo. Es lo que pide la rueda.
    By(i64),
}

impl Scroll {
    /// La línea que queda arriba tras este movimiento, o `None` si lo que se
    /// ve es la pantalla.
    ///
    /// `top` es la línea que hay arriba ahora; `first`, la más antigua que se
    /// conserva; y `screen_top`, la de la fila 0 de la pantalla. Ningún
    /// movimiento pasa de la más antigua, y llegar a la pantalla es estar
    /// abajo.
    ///
    /// La usan todos los backends, para que un movimiento acabe en el mismo
    /// sitio con cualquiera de ellos.
    pub const fn target(self, top: u64, first: u64, screen_top: u64) -> Option<u64> {
        let line = match self {
            Self::Bottom => return None,
            Self::To(line) => line,
            Self::By(lines) => top.saturating_add_signed(lines),
        };
        let line = if line < first { first } else { line };
        if line < screen_top { Some(line) } else { None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn de_lo_que_hay_entre_dos_celdas_solo_cuenta_lo_que_se_conserva() {
        let bounds = LineBounds { first: 5, last: 9 };
        let at = CellPos::new;
        for (from, to, expected) in [
            (at(6, 3), at(8, 1), Some((at(6, 3), at(8, 1)))),
            (at(6, 3), at(6, 3), Some((at(6, 3), at(6, 3)))),
            // Da igual por dónde se empiece, también en la misma línea.
            (at(8, 1), at(6, 3), Some((at(6, 3), at(8, 1)))),
            (at(6, 7), at(6, 2), Some((at(6, 2), at(6, 7)))),
            // Lo que falta por arriba empieza en la primera columna, y lo que
            // falta por abajo acaba en la última.
            (at(4, 7), at(5, 0), Some((at(5, 0), at(5, 0)))),
            (at(9, 9), at(10, 0), Some((at(9, 9), at(9, 9)))),
            (at(0, 0), at(u64::MAX, 0), Some((at(5, 0), at(9, 9)))),
            (at(5, 10), at(9, u16::MAX), Some((at(5, 9), at(9, 9)))),
            (at(0, 0), at(4, 9), None),
            (at(10, 0), at(12, 0), None),
        ] {
            let clamped = TextSpan::new(from, to).clamp_to(bounds, 10);
            let expected = expected.map(|(from, to)| TextSpan::new(from, to));
            assert_eq!(clamped, expected, "de {from:?} a {to:?}");
        }
    }

    #[test]
    fn un_movimiento_se_queda_entre_la_linea_mas_antigua_y_la_pantalla() {
        // El historial va de la 10 a la 49, y la pantalla empieza en la 50.
        for (to, top, expected) in [
            (Scroll::Bottom, 30, None),
            (Scroll::Bottom, 50, None),
            (Scroll::To(30), 50, Some(30)),
            (Scroll::To(10), 50, Some(10)),
            (Scroll::To(9), 50, Some(10)),
            (Scroll::To(0), 50, Some(10)),
            (Scroll::To(49), 30, Some(49)),
            (Scroll::To(50), 30, None),
            (Scroll::To(u64::MAX), 30, None),
            (Scroll::By(-1), 50, Some(49)),
            (Scroll::By(-20), 50, Some(30)),
            (Scroll::By(-40), 50, Some(10)),
            (Scroll::By(-41), 50, Some(10)),
            (Scroll::By(i64::MIN), 50, Some(10)),
            (Scroll::By(0), 30, Some(30)),
            (Scroll::By(0), 50, None),
            (Scroll::By(19), 30, Some(49)),
            (Scroll::By(20), 30, None),
            (Scroll::By(i64::MAX), 30, None),
            // La línea en la que se estaba ya no se conserva.
            (Scroll::By(0), 3, Some(10)),
            (Scroll::By(2), 3, Some(10)),
        ] {
            assert_eq!(to.target(top, 10, 50), expected, "{to:?} desde la {top}");
        }
    }

    #[test]
    fn sin_historial_siempre_se_ve_la_pantalla() {
        for to in [
            Scroll::Bottom,
            Scroll::To(0),
            Scroll::To(7),
            Scroll::By(-3),
            Scroll::By(i64::MIN),
        ] {
            assert_eq!(to.target(7, 7, 7), None, "{to:?}");
        }
    }

    #[test]
    fn un_movimiento_va_y_vuelve_por_json() {
        for (to, json) in [
            (Scroll::Bottom, r#""Bottom""#),
            (Scroll::To(12), r#"{"To":12}"#),
            (Scroll::By(-3), r#"{"By":-3}"#),
        ] {
            assert_eq!(serde_json::to_string(&to).unwrap(), json);
            assert_eq!(serde_json::from_str::<Scroll>(json).unwrap(), to);
        }
    }

    #[test]
    fn una_celda_conserva_su_ancho_y_su_alto() {
        let cell = CellPixels::new(9, 18).unwrap();
        assert_eq!((cell.width(), cell.height()), (9, 18));
        let max = CellPixels::new(u16::MAX, u16::MAX).unwrap();
        assert_eq!((max.width(), max.height()), (u16::MAX, u16::MAX));
    }

    #[test]
    fn no_hay_celdas_de_cero_pixeles() {
        for (width, height) in [(0, 16), (8, 0), (0, 0)] {
            let error = CellPixels::new(width, height).unwrap_err();
            assert_eq!((error.width(), error.height()), (width, height));
        }
        assert_eq!(
            CellPixels::new(0, 16).unwrap_err().to_string(),
            "tamaño de celda no válido (0 por 16 píxeles): \
             hace falta al menos un píxel de ancho y uno de alto"
        );
    }

    #[test]
    fn el_error_de_celda_es_un_error_estandar() {
        fn assert_error<E: std::error::Error + Send + Sync + 'static>() {}
        assert_error::<CellPixelsError>();
    }

    #[test]
    fn una_celda_va_y_vuelve_por_json() {
        let cell = CellPixels::new(8, 16).unwrap();
        let json = serde_json::to_string(&cell).unwrap();
        assert_eq!(json, r#"{"width":8,"height":16}"#);
        assert_eq!(serde_json::from_str::<CellPixels>(&json).unwrap(), cell);
    }

    #[test]
    fn al_deserializar_una_celda_se_rechaza_el_cero_y_lo_que_no_tiene_la_forma() {
        let expected = CellPixels::new(8, 0).unwrap_err().to_string();
        let found = serde_json::from_str::<CellPixels>(r#"{"width":8,"height":0}"#)
            .unwrap_err()
            .to_string();
        assert!(found.starts_with(&expected), "{found}");
        for json in [
            r#"{"width":0,"height":16}"#,
            r#"{"width":8}"#,
            r#"{"height":16}"#,
            r#"{"width":8,"height":16,"depth":1}"#,
            r#"{"width":65536,"height":16}"#,
            r#"{"width":-8,"height":16}"#,
            r#"{"width":8.5,"height":16}"#,
            "null",
            "8",
        ] {
            assert!(
                serde_json::from_str::<CellPixels>(json).is_err(),
                "se aceptó {json}"
            );
        }
        let message = serde_json::from_str::<CellPixels>("8")
            .unwrap_err()
            .to_string();
        assert!(
            message.contains("un tamaño de celda (un objeto con `width` y `height`)"),
            "{message}"
        );
    }

    #[test]
    fn el_aviso_de_tamano_lleva_filas_columnas_alto_y_ancho_en_ese_orden() {
        let size = GridSize::new(100, 30).unwrap();
        let cell = CellPixels::new(9, 18).unwrap();
        assert_eq!(in_band_size_report(size, cell), b"\x1b[48;30;100;540;900t");
        // El más pequeño y el más grande que existen: no se desborda.
        let one = GridSize::new(1, 1).unwrap();
        assert_eq!(
            in_band_size_report(one, CellPixels::new(1, 1).unwrap()),
            b"\x1b[48;1;1;1;1t"
        );
        let max = GridSize::new(u16::MAX, u16::MAX).unwrap();
        assert_eq!(
            in_band_size_report(max, CellPixels::new(u16::MAX, u16::MAX).unwrap()),
            b"\x1b[48;65535;65535;4294836225;4294836225t"
        );
        // Filas y columnas no se confunden, ni el alto con el ancho.
        assert_eq!(
            in_band_size_report(GridSize::new(2, 3).unwrap(), CellPixels::new(5, 7).unwrap()),
            b"\x1b[48;3;2;21;10t"
        );
    }

    #[test]
    fn las_cotas_incluyen_la_primera_y_la_ultima_linea() {
        let bounds = LineBounds {
            first: 10,
            last: 12,
        };
        assert!(!bounds.contains(9));
        assert!(bounds.contains(10));
        assert!(bounds.contains(11));
        assert!(bounds.contains(12));
        assert!(!bounds.contains(13));
    }

    #[test]
    fn el_rango_de_las_cotas_abarca_todo_lo_conservado() {
        let bounds = LineBounds {
            first: 10,
            last: 12,
        };
        assert_eq!(bounds.range(), LineRange::new(10, 13));
        assert_eq!(bounds.range().len(), 3);
        // Con el máximo no se desborda.
        let top = LineBounds {
            first: 0,
            last: u64::MAX,
        };
        assert_eq!(top.range(), LineRange::new(0, u64::MAX));
    }

    #[test]
    fn un_rango_incluye_el_principio_y_no_el_final() {
        let range = LineRange::new(3, 6);
        assert_eq!((range.start, range.end), (3, 6));
        assert_eq!(range.len(), 3);
        assert!(!range.is_empty());
    }

    #[test]
    fn un_rango_vacio_o_invertido_no_tiene_lineas() {
        for range in [LineRange::new(4, 4), LineRange::new(9, 2)] {
            assert!(range.is_empty(), "{range:?}");
            assert_eq!(range.len(), 0, "{range:?}");
        }
    }

    #[test]
    fn un_rango_se_recorta_a_lo_conservado() {
        let bounds = LineBounds {
            first: 10,
            last: 19,
        };
        // Dentro: no cambia.
        assert_eq!(
            LineRange::new(12, 15).clamp_to(bounds),
            LineRange::new(12, 15)
        );
        // Sobresale por los dos lados.
        assert_eq!(
            LineRange::new(0, 100).clamp_to(bounds),
            LineRange::new(10, 20)
        );
        // Sobresale por uno.
        assert_eq!(
            LineRange::new(5, 12).clamp_to(bounds),
            LineRange::new(10, 12)
        );
        assert_eq!(
            LineRange::new(18, 30).clamp_to(bounds),
            LineRange::new(18, 20)
        );
        // Fuera del todo: vacío.
        assert!(LineRange::new(0, 10).clamp_to(bounds).is_empty());
        assert!(LineRange::new(20, 30).clamp_to(bounds).is_empty());
        assert!(LineRange::new(15, 12).clamp_to(bounds).is_empty());
    }

    #[test]
    fn las_cotas_y_los_rangos_van_y_vuelven_por_json() {
        let bounds = LineBounds {
            first: 3,
            last: u64::MAX,
        };
        let json = serde_json::to_string(&bounds).unwrap();
        assert_eq!(json, r#"{"first":3,"last":18446744073709551615}"#);
        assert_eq!(serde_json::from_str::<LineBounds>(&json).unwrap(), bounds);

        let range = LineRange::new(3, 9);
        let json = serde_json::to_string(&range).unwrap();
        assert_eq!(json, r#"{"start":3,"end":9}"#);
        assert_eq!(serde_json::from_str::<LineRange>(&json).unwrap(), range);
    }
}
