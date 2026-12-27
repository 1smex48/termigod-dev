//! El tamaño de una rejilla de terminal y el error de pedir uno que no existe.

use std::fmt;

use serde::{Deserialize, Serialize};

/// Columnas y filas de una rejilla de terminal, en celdas.
///
/// Es el tamaño que reciben el pseudoterminal (`Pty::resize` y
/// `SpawnSpec::size`, en `tg-pty`) y el núcleo de terminal
/// (`TerminalBackend::resize`, en `tg-vt`). Vive aquí para que ninguno de los
/// dos crates dependa del otro; los dos lo reexportan.
///
/// **No existe una rejilla con cero columnas o con cero filas.** Ni los
/// pseudoterminales ni los núcleos de terminal la aceptan, así que el tipo no
/// deja construirla: [`GridSize::new`] devuelve un error, y deserializar un
/// cero falla con ese mismo error. Por eso los campos no son públicos y se
/// leen con [`cols`](Self::cols) y [`rows`](Self::rows). Quien recibe un
/// `GridSize` sabe que las dos medidas valen al menos 1.
///
/// El máximo es el de un `u16`, 65 535. Quien tenga un límite más bajo (la
/// API de consola de Windows cuenta con enteros de 16 bits con signo) lo
/// comprueba él y devuelve su propio error.
///
/// Se copia por valor, y se serializa como `{"cols":80,"rows":24}`. Al
/// deserializar, un campo que falta, uno que sobra o un número que no es un
/// entero de 1 a 65 535 se rechaza.
///
/// ```
/// use tg_types::GridSize;
///
/// let size = GridSize::new(80, 24)?;
/// assert_eq!((size.cols(), size.rows()), (80, 24));
/// assert_eq!(size.to_string(), "80x24");
/// assert!(GridSize::new(80, 0).is_err());
/// # Ok::<(), tg_types::GridSizeError>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "GridSizeWire")]
pub struct GridSize {
    cols: u16,
    rows: u16,
}

impl GridSize {
    /// Crea un tamaño de `cols` columnas por `rows` filas.
    ///
    /// Falla si alguna de las dos es cero.
    pub const fn new(cols: u16, rows: u16) -> Result<Self, GridSizeError> {
        if cols == 0 || rows == 0 {
            return Err(GridSizeError { cols, rows });
        }
        Ok(Self { cols, rows })
    }

    /// Número de columnas. Al menos 1.
    pub const fn cols(self) -> u16 {
        self.cols
    }

    /// Número de filas. Al menos 1.
    pub const fn rows(self) -> u16 {
        self.rows
    }
}

/// Se muestra como `columnas x filas`, por ejemplo `80x24`.
impl fmt::Display for GridSize {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}x{}", self.cols, self.rows)
    }
}

/// Lo que se lee del texto antes de comprobarlo. `serde` rellena este tipo y
/// [`GridSize`] sale de él pasando por [`GridSize::new`].
///
/// `expecting` es lo que `serde` dice que esperaba cuando encuentra otra
/// cosa; sin él diría el nombre de este tipo, que es privado.
#[derive(Deserialize)]
#[serde(
    rename = "GridSize",
    deny_unknown_fields,
    expecting = "un tamaño de rejilla (un objeto con `cols` y `rows`)"
)]
struct GridSizeWire {
    cols: u16,
    rows: u16,
}

impl TryFrom<GridSizeWire> for GridSize {
    type Error = GridSizeError;

    fn try_from(wire: GridSizeWire) -> Result<Self, Self::Error> {
        Self::new(wire.cols, wire.rows)
    }
}

/// Se pidió una rejilla con cero columnas o con cero filas.
///
/// Guarda las dos medidas que se pidieron, para que el mensaje las diga:
/// «tamaño de rejilla no válido (0 columnas por 24 filas): hacen falta al
/// menos una columna y una fila».
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct GridSizeError {
    cols: u16,
    rows: u16,
}

impl GridSizeError {
    /// Las columnas que se pidieron.
    pub const fn cols(self) -> u16 {
        self.cols
    }

    /// Las filas que se pidieron.
    pub const fn rows(self) -> u16 {
        self.rows
    }
}

impl fmt::Display for GridSizeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let cols = if self.cols == 1 {
            "columna"
        } else {
            "columnas"
        };
        let rows = if self.rows == 1 { "fila" } else { "filas" };
        write!(
            f,
            "tamaño de rejilla no válido ({} {cols} por {} {rows}): \
             hacen falta al menos una columna y una fila",
            self.cols, self.rows
        )
    }
}

impl std::error::Error for GridSizeError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conserva_las_columnas_y_las_filas() {
        let size = GridSize::new(80, 24).unwrap();
        assert_eq!(size.cols(), 80);
        assert_eq!(size.rows(), 24);
    }

    #[test]
    fn admite_desde_una_celda_hasta_el_maximo_de_u16() {
        let min = GridSize::new(1, 1).unwrap();
        assert_eq!((min.cols(), min.rows()), (1, 1));
        let max = GridSize::new(u16::MAX, u16::MAX).unwrap();
        assert_eq!((max.cols(), max.rows()), (u16::MAX, u16::MAX));
    }

    #[test]
    fn no_se_construye_con_cero_columnas_ni_con_cero_filas() {
        for (cols, rows) in [(0, 24), (80, 0), (0, 0)] {
            let err = GridSize::new(cols, rows).unwrap_err();
            assert_eq!((err.cols(), err.rows()), (cols, rows));
        }
    }

    #[test]
    fn el_error_dice_en_espanol_que_se_pidio_y_que_hace_falta() {
        assert_eq!(
            GridSize::new(0, 24).unwrap_err().to_string(),
            "tamaño de rejilla no válido (0 columnas por 24 filas): \
             hacen falta al menos una columna y una fila"
        );
    }

    #[test]
    fn el_error_concuerda_en_numero_con_una_sola_columna_o_una_sola_fila() {
        assert_eq!(
            GridSize::new(1, 0).unwrap_err().to_string(),
            "tamaño de rejilla no válido (1 columna por 0 filas): \
             hacen falta al menos una columna y una fila"
        );
        assert_eq!(
            GridSize::new(0, 1).unwrap_err().to_string(),
            "tamaño de rejilla no válido (0 columnas por 1 fila): \
             hacen falta al menos una columna y una fila"
        );
    }

    #[test]
    fn el_error_es_un_error_estandar_que_se_puede_mandar_a_otro_hilo() {
        fn assert_error<E: std::error::Error + Send + Sync + 'static>() {}
        assert_error::<GridSizeError>();
    }

    #[test]
    fn dos_tamanos_son_iguales_solo_si_coinciden_columnas_y_filas() {
        assert_eq!(
            GridSize::new(80, 24).unwrap(),
            GridSize::new(80, 24).unwrap()
        );
        assert_ne!(
            GridSize::new(80, 24).unwrap(),
            GridSize::new(24, 80).unwrap()
        );
    }

    #[test]
    fn se_muestra_como_columnas_por_filas() {
        assert_eq!(GridSize::new(120, 30).unwrap().to_string(), "120x30");
    }

    #[test]
    fn va_y_vuelve_por_json_con_sus_dos_campos() {
        let size = GridSize::new(80, 24).unwrap();
        let json = serde_json::to_string(&size).unwrap();
        assert_eq!(json, r#"{"cols":80,"rows":24}"#);
        assert_eq!(serde_json::from_str::<GridSize>(&json).unwrap(), size);
    }

    #[test]
    fn al_deserializar_rechaza_un_cero_con_el_mismo_error_que_el_constructor() {
        for (json, cols, rows) in [
            (r#"{"cols":0,"rows":24}"#, 0, 24),
            (r#"{"cols":80,"rows":0}"#, 80, 0),
            (r#"{"cols":0,"rows":0}"#, 0, 0),
        ] {
            let expected = GridSize::new(cols, rows).unwrap_err().to_string();
            let found = serde_json::from_str::<GridSize>(json)
                .unwrap_err()
                .to_string();
            assert!(
                found.starts_with(&expected),
                "{json} dio «{found}», y se esperaba «{expected}»"
            );
        }
    }

    #[test]
    fn al_deserializar_rechaza_lo_que_no_tiene_la_forma_exacta() {
        for json in [
            // Falta un campo.
            r#"{"cols":80}"#,
            r#"{"rows":24}"#,
            r#"{}"#,
            // Sobra un campo: no se ignora.
            r#"{"cols":80,"rows":24,"depth":1}"#,
            // Un campo repetido.
            r#"{"cols":80,"cols":81,"rows":24}"#,
            // Números que no caben en un u16 o que no son enteros sin signo.
            r#"{"cols":65536,"rows":24}"#,
            r#"{"cols":80,"rows":99999999999999999999999999}"#,
            r#"{"cols":-80,"rows":24}"#,
            r#"{"cols":80.5,"rows":24}"#,
            r#"{"cols":1e400,"rows":24}"#,
            r#"{"cols":"80","rows":24}"#,
            r#"{"cols":null,"rows":24}"#,
            // Otra cosa que no es el objeto.
            "null",
            "80",
            "\"80x24\"",
        ] {
            assert!(
                serde_json::from_str::<GridSize>(json).is_err(),
                "se aceptó {json}"
            );
        }
    }

    #[test]
    fn un_rechazo_por_la_forma_dice_que_se_esperaba_sin_nombrar_el_tipo_interno() {
        // El tipo con el que se lee antes de comprobar es privado: su nombre
        // no le dice nada a quien escribió el texto. El resto del mensaje es
        // de `serde`, en inglés.
        let size = "un tamaño de rejilla (un objeto con `cols` y `rows`)";
        for (json, expected) in [
            ("80", format!("invalid type: integer `80`, expected {size}")),
            ("null", format!("invalid type: null, expected {size}")),
            (
                "\"80x24\"",
                format!("invalid type: string \"80x24\", expected {size}"),
            ),
            ("[80]", format!("invalid length 1, expected {size}")),
        ] {
            let message = serde_json::from_str::<GridSize>(json)
                .unwrap_err()
                .to_string();
            assert!(
                message.starts_with(&expected),
                "{json} dio «{message}» y se esperaba «{expected}»"
            );
        }
        // En la forma de lista, que `serde` también admite, vale lo mismo.
        assert_eq!(
            serde_json::from_str::<GridSize>("[80,24]").unwrap(),
            GridSize::new(80, 24).unwrap()
        );
        assert!(serde_json::from_str::<GridSize>("[80,0]").is_err());
        assert!(serde_json::from_str::<GridSize>("[80,24,1]").is_err());
    }
}
