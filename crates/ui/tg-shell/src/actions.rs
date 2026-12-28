//! Las acciones de la ventana, con su nombre en los ajustes y sus atajos de serie.
//!
//! La lista es [`ACTIONS`], y es la única: de ella salen los atajos (`crate::keys`), los
//! nombres que valen en los ajustes, lo que enseña la paleta (`crate::palette`) y lo que
//! [`Shell`] sabe hacer.

use gpui::{Action, App, Context, Window, actions};
use tg_terminal_view::actions::{Copy, Paste};
use tg_types::{PanelSpec, Surface};

use crate::shell::Shell;
use crate::terminal::Wish;
use crate::tree::{Place, Side};

actions!(
    shell,
    [
        /// Abre un terminal en una pestaña.
        NewTerminal,
        /// Cierra el panel que tiene el foco.
        ClosePanel,
        /// Abre un terminal a la derecha.
        SplitRight,
        /// Abre un terminal debajo.
        SplitDown,
        /// Pasa a la pestaña siguiente del grupo.
        NextTab,
        /// Pasa a la pestaña anterior del grupo.
        PreviousTab,
        /// Lleva el foco al panel de la izquierda.
        FocusLeft,
        /// Lleva el foco al panel de la derecha.
        FocusRight,
        /// Lleva el foco al panel de arriba.
        FocusUp,
        /// Lleva el foco al panel de abajo.
        FocusDown,
        /// Pone el terminal delante.
        ShowTerminal,
        /// Pone el editor delante.
        ShowEditor,
        /// Pone los agentes delante.
        ShowAgents,
        /// Vuelve a la disposición de fábrica de la superficie que se ve.
        ResetLayout,
        /// Abre donde se pide una sesión de agente nueva.
        NewSession,
        /// Va a la siguiente sesión que espera respuesta.
        NextWaiting,
        /// Vuelve a lanzar el agente de la sesión, con la conversación que tenía.
        ResumeSession,
        /// Lo lanza con otra conversación.
        StartOver,
        /// Para la sesión.
        StopSession,
        /// Aparta la sesión.
        ArchiveSession,
        /// Abre la paleta de acciones, o la cierra.
        OpenPalette,
    ]
);

/// Una acción de la lista.
pub(crate) struct Entry {
    /// Cómo se llama en los ajustes: `grupo.accion`.
    pub(crate) name: &'static str,
    /// Cómo se llama en la paleta.
    pub(crate) title: &'static str,
    /// La acción de GPUI.
    pub(crate) action: fn() -> Box<dyn Action>,
    /// Si haría algo ahora, desde ese panel.
    pub(crate) can: fn(&Shell, PanelSpec, &App) -> bool,
    /// Lo que hace [`Shell`] con ella.
    pub(crate) run: fn(&mut Shell, &mut Window, &mut Context<Shell>),
    /// Si es cosa de la vista de un panel. Entonces su atajo lo atiende ella, y `run` es
    /// solo para la paleta: se lo pide a la del panel que tenía el foco.
    pub(crate) by_view: bool,
    /// Si dejar la tecla apretada la repite. Lo que abre o cierra algo, no.
    pub(crate) repeats: bool,
    /// Su atajo de serie, escrito como en los ajustes, si tiene: el de Windows y Linux, y el de
    /// macOS.
    keys: Option<[&'static str; 2]>,
}

impl Entry {
    /// Su atajo de serie en este sistema, si tiene.
    pub(crate) fn keys(&self) -> Option<&'static str> {
        let [keys, mac_keys] = self.keys?;
        Some(if cfg!(target_os = "macos") {
            mac_keys
        } else {
            keys
        })
    }
}

/// La única que la paleta no enseña, porque es ella.
pub(crate) const PALETTE: &str = "palette.open";

/// Todas las acciones, en el orden de la paleta.
///
/// Un atajo de serie le quita la tecla al programa que haya en el terminal, así que
/// ninguno puede ser de los que usan los shells, los editores y los agentes. Con qué se ha
/// comparado, y por qué se descartaron otros, está en la nota 0013. Los de copiar y pegar
/// son la excepción: son los de cualquier terminal.
pub(crate) const ACTIONS: &[Entry] = &[
    Entry {
        name: "terminal.new",
        title: "Nuevo terminal",
        action: || Box::new(NewTerminal),
        can: |shell, here, _| shell.can_open(Place::Tab, here),
        run: |shell, window, cx| shell.open_terminal(Place::Tab, window, cx),
        by_view: false,
        repeats: false,
        keys: Some(["ctrl+shift+t", "super+t"]),
    },
    // Las hace la vista del terminal, que en cada sistema les pone además otras teclas.
    Entry {
        name: "terminal.copy",
        title: "Copiar",
        action: || Box::new(Copy),
        can: Shell::can_copy,
        run: Shell::copy,
        by_view: true,
        repeats: true,
        keys: Some(["ctrl+shift+c", "super+c"]),
    },
    Entry {
        name: "terminal.paste",
        title: "Pegar",
        action: || Box::new(Paste),
        can: Shell::can_paste,
        run: Shell::paste,
        by_view: true,
        repeats: true,
        keys: Some(["ctrl+shift+v", "super+v"]),
    },
    Entry {
        name: "session.new",
        title: "Nueva sesión",
        action: || Box::new(NewSession),
        can: |shell, _, _| shell.can_start_session(),
        run: Shell::start_session,
        by_view: false,
        repeats: false,
        keys: Some(["ctrl+shift+n", "super+n"]),
    },
    Entry {
        name: "session.next_waiting",
        title: "Ir a la siguiente que espera",
        action: || Box::new(NextWaiting),
        can: |shell, here, _| shell.can_go_to_waiting(here),
        run: Shell::go_to_waiting,
        by_view: false,
        repeats: false,
        keys: Some(["ctrl+shift+r", "shift+super+r"]),
    },
    // Estas cuatro, de la sesión del panel que tiene el foco.
    Entry {
        name: "session.resume",
        title: "Reanudar la sesión",
        action: || Box::new(ResumeSession),
        can: |shell, here, _| shell.can_wish(here, Wish::Resume),
        run: |shell, window, cx| shell.wish(Wish::Resume, window, cx),
        by_view: false,
        repeats: false,
        keys: None,
    },
    Entry {
        name: "session.stop",
        title: "Parar la sesión",
        action: || Box::new(StopSession),
        can: |shell, here, _| shell.can_wish(here, Wish::Stop),
        run: |shell, window, cx| shell.wish(Wish::Stop, window, cx),
        by_view: false,
        repeats: false,
        keys: None,
    },
    Entry {
        name: "session.archive",
        title: "Archivar la sesión",
        action: || Box::new(ArchiveSession),
        can: |shell, here, _| shell.can_wish(here, Wish::Archive),
        run: |shell, window, cx| shell.wish(Wish::Archive, window, cx),
        by_view: false,
        repeats: false,
        keys: None,
    },
    // El nombre lo dice entero, porque en la paleta no sale el aviso de su botón: la que hay se
    // queda sin forma de reanudarla desde aquí.
    Entry {
        name: "session.start_over",
        title: "Dejar esta conversación y empezar otra",
        action: || Box::new(StartOver),
        can: |shell, here, _| shell.can_wish(here, Wish::StartOver),
        run: |shell, window, cx| shell.wish(Wish::StartOver, window, cx),
        by_view: false,
        repeats: false,
        keys: None,
    },
    Entry {
        name: "panel.close",
        title: "Cerrar el panel",
        action: || Box::new(ClosePanel),
        can: |_, _, _| true,
        run: Shell::close_focused,
        by_view: false,
        repeats: false,
        keys: Some(["ctrl+shift+w", "super+w"]),
    },
    Entry {
        name: "panel.split_right",
        title: "Dividir a la derecha",
        action: || Box::new(SplitRight),
        can: |shell, here, _| shell.can_open(Place::Right, here),
        run: |shell, window, cx| shell.open_terminal(Place::Right, window, cx),
        by_view: false,
        repeats: false,
        keys: Some(["ctrl+shift+d", "super+d"]),
    },
    Entry {
        name: "panel.split_down",
        title: "Dividir abajo",
        action: || Box::new(SplitDown),
        can: |shell, here, _| shell.can_open(Place::Below, here),
        run: |shell, window, cx| shell.open_terminal(Place::Below, window, cx),
        by_view: false,
        repeats: false,
        keys: Some(["ctrl+shift+a", "shift+super+d"]),
    },
    Entry {
        name: "tab.next",
        title: "Pestaña siguiente",
        action: || Box::new(NextTab),
        can: |shell, here, _| shell.tab_beside(here, true).is_some(),
        run: |shell, window, cx| shell.turn_tab(true, window, cx),
        by_view: false,
        repeats: true,
        keys: Some(["ctrl+shift+pagedown", "shift+super+right"]),
    },
    Entry {
        name: "tab.previous",
        title: "Pestaña anterior",
        action: || Box::new(PreviousTab),
        can: |shell, here, _| shell.tab_beside(here, false).is_some(),
        run: |shell, window, cx| shell.turn_tab(false, window, cx),
        by_view: false,
        repeats: true,
        keys: Some(["ctrl+shift+pageup", "shift+super+left"]),
    },
    Entry {
        name: "panel.focus_left",
        title: "Ir al panel de la izquierda",
        action: || Box::new(FocusLeft),
        can: |shell, here, _| shell.panel_beside(here, Side::Left).is_some(),
        run: |shell, window, cx| shell.focus_side(Side::Left, window, cx),
        by_view: false,
        repeats: true,
        keys: Some(["alt+shift+left", "alt+super+left"]),
    },
    Entry {
        name: "panel.focus_right",
        title: "Ir al panel de la derecha",
        action: || Box::new(FocusRight),
        can: |shell, here, _| shell.panel_beside(here, Side::Right).is_some(),
        run: |shell, window, cx| shell.focus_side(Side::Right, window, cx),
        by_view: false,
        repeats: true,
        keys: Some(["alt+shift+right", "alt+super+right"]),
    },
    Entry {
        name: "panel.focus_up",
        title: "Ir al panel de arriba",
        action: || Box::new(FocusUp),
        can: |shell, here, _| shell.panel_beside(here, Side::Up).is_some(),
        run: |shell, window, cx| shell.focus_side(Side::Up, window, cx),
        by_view: false,
        repeats: true,
        keys: Some(["alt+shift+up", "alt+super+up"]),
    },
    Entry {
        name: "panel.focus_down",
        title: "Ir al panel de abajo",
        action: || Box::new(FocusDown),
        can: |shell, here, _| shell.panel_beside(here, Side::Down).is_some(),
        run: |shell, window, cx| shell.focus_side(Side::Down, window, cx),
        by_view: false,
        repeats: true,
        keys: Some(["alt+shift+down", "alt+super+down"]),
    },
    Entry {
        name: "layout.terminal_first",
        title: "Poner el terminal delante",
        action: || Box::new(ShowTerminal),
        can: |shell, here, _| shell.can_show(Surface::TerminalFirst, here),
        run: |shell, window, cx| shell.show(Surface::TerminalFirst, window, cx),
        by_view: false,
        repeats: true,
        keys: Some(["ctrl+shift+f1", "super+1"]),
    },
    Entry {
        name: "layout.editor_first",
        title: "Poner el editor delante",
        action: || Box::new(ShowEditor),
        // No se ofrece mientras no haya editor: pondría delante una zona vacía. Su atajo sigue.
        can: |_, _, _| false,
        run: |shell, window, cx| shell.show(Surface::EditorFirst, window, cx),
        by_view: false,
        repeats: true,
        keys: Some(["ctrl+shift+f2", "super+2"]),
    },
    Entry {
        name: "layout.agents_first",
        title: "Poner los agentes delante",
        action: || Box::new(ShowAgents),
        can: |shell, here, _| shell.can_show(Surface::AgentsFirst, here),
        run: |shell, window, cx| shell.show(Surface::AgentsFirst, window, cx),
        by_view: false,
        repeats: true,
        keys: Some(["ctrl+shift+f3", "super+3"]),
    },
    Entry {
        name: "layout.reset",
        title: "Volver a la disposición de fábrica",
        action: || Box::new(ResetLayout),
        can: |shell, here, _| shell.can_reset(here),
        run: Shell::reset_layout,
        by_view: false,
        repeats: true,
        keys: Some(["ctrl+shift+f5", "alt+super+0"]),
    },
    Entry {
        name: PALETTE,
        title: "Abrir la paleta de acciones",
        action: || Box::new(OpenPalette),
        can: |_, _, _| true,
        run: Shell::toggle_palette,
        by_view: false,
        repeats: false,
        keys: Some(["ctrl+shift+p", "shift+super+p"]),
    },
];

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use tg_settings::{ActionName, ComboKey, KeyCombo};

    use super::*;

    /// Los de los dos sistemas, o ninguno.
    fn both(entry: &Entry) -> impl Iterator<Item = KeyCombo> {
        let keys = entry.keys.into_iter().flatten();
        keys.map(|keys| keys.parse().unwrap())
    }

    /// Los nombres y los atajos valen en los ajustes, están escritos como los escriben
    /// ellos, y ninguno se repite.
    #[test]
    fn la_lista_esta_bien_escrita() {
        let mut names = HashSet::new();
        let mut actions = HashSet::new();
        let mut used = [HashSet::new(), HashSet::new()];
        for entry in ACTIONS {
            let name: ActionName = entry.name.parse().unwrap();
            assert_eq!(name.as_str(), entry.name);
            assert!(names.insert(entry.name), "{}", entry.name);
            assert!(actions.insert((entry.action)().name()), "{}", entry.name);
            let written = entry.keys.into_iter().flatten();
            for ((combo, keys), used) in both(entry).zip(written).zip(&mut used) {
                assert_eq!(combo.to_string(), keys);
                assert!(used.insert(combo), "{keys} está dos veces");
            }
        }
    }

    /// Las teclas que ya usan los programas, el sistema y GPUI Kit, y que serían un atajo
    /// posible. De dónde sale cada una está en la nota 0013.
    const TAKEN: &[&str] = &[
        // PSReadLine, en sus dos modos.
        "ctrl+shift+enter",
        "ctrl+shift+left",
        "ctrl+shift+right",
        "ctrl+pageup",
        "ctrl+pagedown",
        "shift+f3",
        "shift+f8",
        "alt+f7",
        "f1",
        "f2",
        "f3",
        "f4",
        "f8",
        "alt+backspace",
        // Claude Code.
        "ctrl+shift+b",
        "ctrl+shift+-",
        "ctrl+shift+_",
        "ctrl+shift+c",
        "ctrl+enter",
        "ctrl+up",
        "ctrl+down",
        "ctrl+home",
        "ctrl+end",
        "alt+up",
        "alt+down",
        "shift+up",
        "shift+down",
        "shift+left",
        "shift+right",
        "shift+home",
        "shift+end",
        "shift+tab",
        "super+c",
        "super+k",
        // vim.
        "ctrl+tab",
        "ctrl+shift+v",
        "ctrl+shift+q",
        // bash y zsh.
        "alt+left",
        "alt+right",
        "ctrl+left",
        "ctrl+right",
        // Los sistemas.
        "alt+tab",
        "alt+f4",
        "alt+space",
        "ctrl+alt+up",
        "ctrl+alt+down",
        "ctrl+alt+left",
        "ctrl+alt+right",
        "ctrl+shift+e",
        "ctrl+shift+u",
        "ctrl+shift+escape",
        "super+q",
        "super+h",
        "super+m",
        "super+v",
        "super+x",
        "super+tab",
        "super+space",
        "shift+super+3",
        "shift+super+4",
        "shift+super+5",
        // GPUI Kit, este último solo en depuración.
        "shift+f10",
        "ctrl+shift+i",
        "alt+super+i",
    ];

    /// Ninguno le quita a un programa una tecla que usa: ni las de arriba, ni un carácter
    /// con Ctrl o con Alt a secas, ni con los dos, que en Windows es AltGr.
    #[test]
    fn los_de_serie_no_le_quitan_nada_a_nadie() {
        let taken: HashSet<KeyCombo> = TAKEN.iter().map(|keys| keys.parse().unwrap()).collect();
        assert_eq!(taken.len(), TAKEN.len());
        let is_usual = |entry: &&Entry| ["terminal.copy", "terminal.paste"].contains(&entry.name);
        for combo in ACTIONS
            .iter()
            .filter(|entry| !is_usual(entry))
            .flat_map(both)
        {
            assert!(!taken.contains(&combo), "{combo}");
            let held = combo.modifiers();
            let types = matches!(combo.key(), ComboKey::Char(_)) && !held.super_key;
            assert!(!types || (held.ctrl && held.shift && !held.alt), "{combo}");
        }
    }

    /// En macOS y en Linux un número o un signo con Mayús llega como el signo que
    /// escribe, y cuál es depende del teclado: el atajo no se podría pulsar.
    #[test]
    fn ninguno_lleva_mayus_y_un_signo() {
        for combo in ACTIONS.iter().flat_map(both) {
            if let ComboKey::Char(c) = combo.key() {
                assert!(
                    !combo.modifiers().shift || c.is_ascii_lowercase(),
                    "{combo}"
                );
            }
        }
    }
}
