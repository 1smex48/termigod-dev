//! Lo que la vista hace con un atajo.
//!
//! Son acciones de GPUI, y cada una tiene ya sus teclas de serie. Quien monta la app les
//! puede poner otras, o quitárselas con [`gpui::Unbind`]: las suyas van siempre antes.

gpui::actions!(
    terminal,
    [
        /// Copia lo seleccionado y quita la selección. Sin nada seleccionado no hace nada,
        /// y la tecla no le llega al programa. De serie, Ctrl+Mayús+C, y Cmd+C en macOS.
        Copy,
        /// Lo mismo, pero sin nada seleccionado la tecla es para el programa. De serie,
        /// Ctrl+C en Windows y Linux.
        CopyIfSelected,
        /// Le manda al programa el texto del portapapeles, entero. De serie, Ctrl+Mayús+V y
        /// Mayús+Insertar, además Ctrl+V en Windows, y Cmd+V en macOS.
        Paste,
    ]
);
