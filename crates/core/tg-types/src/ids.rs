//! Identificadores: números envueltos en un tipo propio, para que el
//! compilador impida confundir el de una cosa con el de otra.

use std::fmt;

use serde::{Deserialize, Serialize};

/// Identificador de un terminal abierto.
///
/// Envuelve un `u64` en un tipo propio para que el compilador impida
/// confundirlo con un número cualquiera o con el identificador de otra cosa.
/// Vale mientras el terminal está abierto. Se serializa como ese número, sin
/// envoltorio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TerminalId(u64);

impl TerminalId {
    /// Crea un identificador a partir de su valor numérico.
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// Devuelve el valor numérico.
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl fmt::Display for TerminalId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "term-{}", self.0)
    }
}

/// Identificador de un panel dentro de una disposición
/// ([`LayoutSpec`](crate::LayoutSpec)).
///
/// Es de la disposición y no del terminal: una disposición guardada sigue en
/// el disco cuando sus terminales ya se han cerrado, y al restaurarla cada
/// hueco vuelve a llenarse con un terminal nuevo, que tendrá otro
/// [`TerminalId`]. Por eso un panel no se identifica con el `TerminalId` de
/// lo que tiene dentro. Quien pinta la ventana lleva la cuenta de qué hay en
/// cada panel.
///
/// Dentro de una disposición no se repite. El mismo panel lleva el mismo
/// identificador en las distintas disposiciones de una ventana, y así al
/// cambiar de una a otra sigue siendo el mismo panel, con su proceso y su
/// contenido. Se serializa como su número, sin envoltorio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PanelId(u64);

impl PanelId {
    /// Crea un identificador a partir de su valor numérico.
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// Devuelve el valor numérico.
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl fmt::Display for PanelId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "panel-{}", self.0)
    }
}

/// Identificador de una sesión de agente.
///
/// Dura más que la app: con él se guarda la sesión, y con él la nombran en una
/// disposición guardada su panel ([`PanelKind::Session`](crate::PanelKind::Session)) y
/// el de su revisión ([`PanelKind::Review`](crate::PanelKind::Review)).
/// No es el [`TerminalId`] de su terminal, que es otro cada vez que se reanuda,
/// ni el identificador con el que el agente guarda su conversación, que es suyo.
///
/// **No se reutiliza**, tampoco el de una sesión que ya no existe: en el disco
/// puede quedar una disposición que la nombre, y en ese panel saldría otra. De
/// eso se encarga quien los reparte. Se serializa como su número, sin envoltorio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SessionId(u64);

impl SessionId {
    /// Crea un identificador a partir de su valor numérico.
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// Devuelve el valor numérico.
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl fmt::Display for SessionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "session-{}", self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conserva_el_valor_con_el_que_se_creo() {
        assert_eq!(TerminalId::new(7).get(), 7);
    }

    #[test]
    fn dos_identificadores_son_iguales_solo_si_su_valor_lo_es() {
        assert_eq!(TerminalId::new(1), TerminalId::new(1));
        assert_ne!(TerminalId::new(1), TerminalId::new(2));
    }

    #[test]
    fn se_muestra_con_el_prefijo_term() {
        assert_eq!(TerminalId::new(42).to_string(), "term-42");
    }

    #[test]
    fn un_terminal_id_va_y_vuelve_por_json_como_un_numero() {
        for raw in [0, 42, u64::MAX] {
            let id = TerminalId::new(raw);
            let json = serde_json::to_string(&id).unwrap();
            assert_eq!(json, raw.to_string());
            assert_eq!(serde_json::from_str::<TerminalId>(&json).unwrap(), id);
        }
    }

    #[test]
    fn un_terminal_id_no_sale_de_algo_que_no_sea_un_entero_sin_signo() {
        for json in [
            "-1",
            "1.5",
            "\"7\"",
            "null",
            "[7]",
            "{\"id\":7}",
            "18446744073709551616",
        ] {
            assert!(
                serde_json::from_str::<TerminalId>(json).is_err(),
                "se aceptó {json}"
            );
        }
    }

    #[test]
    fn un_panel_id_conserva_su_valor_y_se_ordena_por_el() {
        assert_eq!(PanelId::new(7).get(), 7);
        assert_eq!(PanelId::new(1), PanelId::new(1));
        assert_ne!(PanelId::new(1), PanelId::new(2));
        assert!(PanelId::new(1) < PanelId::new(2));
    }

    #[test]
    fn un_panel_id_se_muestra_con_el_prefijo_panel() {
        assert_eq!(PanelId::new(42).to_string(), "panel-42");
    }

    #[test]
    fn un_panel_id_va_y_vuelve_por_json_como_un_numero() {
        for raw in [0, 3, u64::MAX] {
            let id = PanelId::new(raw);
            let json = serde_json::to_string(&id).unwrap();
            assert_eq!(json, raw.to_string());
            assert_eq!(serde_json::from_str::<PanelId>(&json).unwrap(), id);
        }
    }

    #[test]
    fn un_panel_id_no_sale_de_algo_que_no_sea_un_entero_sin_signo() {
        for json in ["-1", "1.5", "\"7\"", "null", "18446744073709551616"] {
            assert!(
                serde_json::from_str::<PanelId>(json).is_err(),
                "se aceptó {json}"
            );
        }
    }

    #[test]
    fn un_session_id_conserva_su_valor_y_se_ordena_por_el() {
        assert_eq!(SessionId::new(7).get(), 7);
        assert_eq!(SessionId::new(1), SessionId::new(1));
        assert!(SessionId::new(1) < SessionId::new(2));
    }

    #[test]
    fn un_session_id_se_muestra_con_el_prefijo_session() {
        assert_eq!(SessionId::new(42).to_string(), "session-42");
    }

    #[test]
    fn un_session_id_va_y_vuelve_por_json_como_un_numero() {
        for raw in [0, 3, u64::MAX] {
            let id = SessionId::new(raw);
            let json = serde_json::to_string(&id).unwrap();
            assert_eq!(json, raw.to_string());
            assert_eq!(serde_json::from_str::<SessionId>(&json).unwrap(), id);
        }
    }

    #[test]
    fn un_session_id_no_sale_de_algo_que_no_sea_un_entero_sin_signo() {
        for json in ["-1", "1.5", "\"7\"", "null", "18446744073709551616"] {
            assert!(
                serde_json::from_str::<SessionId>(json).is_err(),
                "se aceptó {json}"
            );
        }
    }
}
