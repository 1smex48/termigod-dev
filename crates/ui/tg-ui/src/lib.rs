//! Lo común de las vistas de Termigod.
//!
//! - **El arranque**: [`application`] da la aplicación de GPUI con los iconos del
//!   paquete, e [`init_with_fonts`] prepara GPUI Kit con las letras que vienen con la app.
//!   [`init`] hace lo mismo sin ellas, para los tests.
//! - **El puente con el núcleo**: [`listen`] lleva los eventos de
//!   [`CoreHandle`](tg_core::CoreHandle) al hilo de la interfaz, al ritmo al que se
//!   pinta. Al revés no hace falta nada:
//!   [`send`](tg_core::CoreHandle::send) no bloquea.
//! - **El tema**: [`Theme`], claro y oscuro, con los colores de
//!   `docs/identidad-visual.md`; [`motion`] y [`sizes`], con sus duraciones, sus curvas
//!   y sus medidas; y [`set_appearance`], que elige con los ajustes del usuario. El tema
//!   de GPUI Kit va siempre con el nuestro.
//! - **El contraste**: [`contrast()`], y [`CellText`], que lleva el texto del terminal a
//!   un mínimo.
//! - **Las letras**: IBM Plex Sans y Lilex, que vienen con la app en archivos aparte;
//!   [`FontProblem`] dice por qué falta una de las dos, y
//!   [`terminal_fallbacks`] dice de dónde salen los símbolos que no tiene la del terminal.
//! - **Los mensajes**: [`show_message`] abre una ventana con un texto, para cuando no hay otra.
//! - **El estado de una sesión**: [`SessionStatus`] lo enseña, con su icono y su nombre, y
//!   [`session_label`] y [`session_detail`] dan solo las palabras. [`stop_question`] dice qué
//!   hay que preguntar antes de parar una.
//! - **Lo que escribe cualquiera**: [`names`] deja en una línea el nombre de una sesión o el de
//!   una rama.
//! - **Lo que se mueve una vez**: [`Passage`] y [`Fade`], para lo que sigue ahí después, y
//!   [`Untouchable`], para lo que se ve irse.
//!
//! Las decisiones, con sus motivos, están en `docs/decisions/0011-tg-ui.md`.
//!
//! ```no_run
//! # fn example(core: tg_core::CoreHandle) {
//! tg_ui::application().run(move |cx| {
//!     for problem in tg_ui::init_with_fonts("fonts".as_ref(), cx) {
//!         eprintln!("{}: {}", problem.file, problem.reason);
//!     }
//!     tg_ui::listen(core.subscribe(), cx, |event, _cx| println!("{event:?}")).detach();
//! });
//! # }
//! ```

#![warn(missing_docs)]

mod appearance;
mod bridge;
mod contrast;
#[cfg(test)]
mod document;
mod fonts;
mod icons;
mod kit;
mod message;
pub mod motion;
mod movement;
pub mod names;
mod session;
pub mod sizes;
mod stopping;
pub mod theme;
mod window;
mod working;

use std::path::Path;

use gpui::{App, Application};

pub use appearance::{observe_theme, set_appearance};
pub use bridge::listen;
pub use contrast::{CellText, contrast};
pub use fonts::{FontProblem, terminal_fallbacks};
pub use message::show_message;
pub use movement::{Fade, Passage, Untouchable};
pub use session::{SessionStatus, session_detail, session_label};
pub use stopping::{Stopping, stop_question};
pub use theme::{Theme, Tone};
pub use window::open_window;

/// La aplicación de GPUI para este sistema, sin arrancar y con los iconos que
/// usan los componentes de GPUI Kit y nuestras vistas.
pub fn application() -> Application {
    gpui_platform::application().with_assets(icons::Icons)
}

/// Prepara GPUI Kit y pone las letras y el tema, que hasta [`set_appearance`] va con el
/// sistema. Las letras son las que vienen con la app, que están en `folder`. Se llama una vez,
/// al arrancar y antes de abrir ninguna ventana.
///
/// Devuelve los archivos que faltan o están mal. La app sigue igual: esa familia no se carga, y
/// en su lugar sale una del sistema.
pub fn init_with_fonts(folder: &Path, cx: &mut App) -> Vec<FontProblem> {
    let (loaded, problems) = fonts::load(folder, cx);
    prepare(&loaded, cx);
    problems
}

/// Como [`init_with_fonts`], pero sin las letras de la app: salen las del sistema.
pub fn init(cx: &mut App) {
    prepare(&[], cx);
}

fn prepare(fonts: &[&'static str], cx: &mut App) {
    gpui_component::init(cx);
    fonts::init(fonts, cx);
    appearance::init(cx);
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;
    use gpui_component::ActiveTheme;

    use super::*;

    #[gpui::test]
    fn init_deja_listo_gpui_kit(cx: &mut TestAppContext) {
        cx.update(init);

        // Sin `init`, pedir el tema es un pánico.
        let radius = cx.update(|cx| cx.theme().radius);
        assert!(radius >= gpui::px(0.));
    }
}
