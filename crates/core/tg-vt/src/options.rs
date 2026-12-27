//! Las opciones con las que se construye un backend.

use serde::{Deserialize, Serialize};

/// Opciones con las que se construye un backend.
///
/// El trait no las ve: cada backend las recibe en su constructor, y después
/// no cambian. Los valores los decide quien abre el terminal, con los ajustes
/// del usuario y sabiendo qué pseudoterminal hay debajo; aquí solo está la
/// forma. Lo decidido hasta hoy sobre cada valor está en la nota 0004,
/// «Decisiones (2026-12-17)».
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TerminalOptions {
    /// Líneas de historial que el terminal enseña por encima de la pantalla:
    /// exactamente estas cuando ya han salido tantas por arriba, y hasta
    /// entonces, todas las que hayan salido. Son filas de la pantalla: una
    /// línea larga partida en varias cuenta varias. Con 0 no hay historial.
    /// Las que el núcleo guarde de más no se enseñan.
    ///
    /// Un backend enseña menos:
    ///
    /// - si antes se alcanza el límite en bytes
    ///   ([`scrollback_max_bytes`](Self::scrollback_max_bytes)): entonces, lo
    ///   que quepa;
    /// - con la pantalla alternativa activa, que no tiene historial: ninguna;
    /// - después de que el programa vacíe el historial, con `CSI 3 J` o con
    ///   un reinicio completo (`ESC c`): se empieza otra vez de cero;
    /// - tras crecer en filas trayendo historial
    ///   ([`resize_pulls_scrollback`](Self::resize_pulls_scrollback)), porque
    ///   las que pasan a la pantalla dejan de estar en el historial, y tras
    ///   ensanchar, porque las líneas partidas se juntan y ocupan menos
    ///   filas. En los dos casos, solo hasta que se escriben las que faltan.
    ///
    /// Si hay otros casos en los que enseñe alguna de menos o de más, los dice
    /// la documentación de cada backend.
    pub scrollback_lines: usize,
    /// Límite del historial en bytes, para el núcleo que lo tenga
    /// (libghostty). `None`: sin límite.
    pub scrollback_max_bytes: Option<usize>,
    /// El agrupamiento de grafemas (modo 2027) arranca encendido. Tiene que
    /// casar con cómo mide las anchuras el pseudoterminal (`GlyphWidth`, en
    /// `tg-pty`).
    pub grapheme_clustering: bool,
    /// Al crecer en filas, el núcleo trae filas del historial a la pantalla.
    /// `false` con ConPTY, que lleva su propia pantalla sin historial.
    pub resize_pulls_scrollback: bool,
    /// Bytes que el núcleo puede guardar en imágenes del protocolo de kitty.
    /// 0: el protocolo está apagado.
    pub kitty_image_storage_limit: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn las_opciones_van_y_vuelven_por_json_con_sus_cinco_campos() {
        let options = TerminalOptions {
            scrollback_lines: 10_000,
            scrollback_max_bytes: None,
            grapheme_clustering: true,
            resize_pulls_scrollback: false,
            kitty_image_storage_limit: 0,
        };
        let json = serde_json::to_string(&options).unwrap();
        assert_eq!(
            json,
            concat!(
                r#"{"scrollback_lines":10000,"scrollback_max_bytes":null,"#,
                r#""grapheme_clustering":true,"resize_pulls_scrollback":false,"#,
                r#""kitty_image_storage_limit":0}"#,
            )
        );
        assert_eq!(
            serde_json::from_str::<TerminalOptions>(&json).unwrap(),
            options
        );

        let other = TerminalOptions {
            scrollback_lines: 0,
            scrollback_max_bytes: Some(64 * 1024 * 1024),
            grapheme_clustering: false,
            resize_pulls_scrollback: true,
            kitty_image_storage_limit: u64::MAX,
        };
        let json = serde_json::to_string(&other).unwrap();
        assert_eq!(
            serde_json::from_str::<TerminalOptions>(&json).unwrap(),
            other
        );
    }
}
