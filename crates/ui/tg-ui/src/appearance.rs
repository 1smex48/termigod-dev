//! El tema puesto en la aplicación: cuál toca, quién lo lee y qué se cambia con él.

use gpui::{App, Background, Fill, Global, Hsla, Rgba, Subscription, WindowAppearance};
use gpui_component::Root;
use gpui_component::input::CursorBlink;
use tg_settings::{AppearanceSettings, Motion, Theme as Choice};
use tg_vt::{ColorScheme, Rgb};

use crate::{Theme, Tone, kit, motion};

/// Lo que decide el tema.
struct Appearance {
    settings: AppearanceSettings,
    /// El claro o el oscuro del sistema, según la última ventana que lo ha dicho.
    system: ColorScheme,
    /// Si el sistema pide movimiento reducido. GPUI solo guarda el valor en uso: este es
    /// el que había antes de que un ajuste lo cambiara.
    system_reduces_motion: bool,
}

impl Global for Appearance {}

impl Appearance {
    fn scheme(&self) -> ColorScheme {
        match self.settings.theme {
            Choice::System => self.system,
            Choice::Light => ColorScheme::Light,
            Choice::Dark => ColorScheme::Dark,
        }
    }
}

impl Theme {
    /// El tema en uso. Al cambiar se repintan todas las ventanas, así que una vista lo
    /// pide cada vez que se pinta y no tiene que hacer nada más.
    ///
    /// Sin [`init`](crate::init) es un pánico.
    pub fn of(cx: &App) -> &'static Self {
        Self::for_scheme(cx.global::<Appearance>().scheme())
    }
}

/// Pone el tema con los ajustes de serie y sigue al sistema.
pub(crate) fn init(cx: &mut App) {
    cx.set_global(Appearance {
        settings: AppearanceSettings::default(),
        system: scheme(cx.window_appearance()),
        system_reduces_motion: cx.reduce_motion(),
    });
    install(cx);
    // Es la ventana la que avisa de que el sistema ha cambiado, y la primera vez lo hace
    // nada más abrirse: en Linux, sin una ventana no siempre se sabe. Todas las que usan
    // GPUI Kit llevan un `Root`.
    cx.observe_new::<Root>(|_, window, _| {
        if let Some(window) = window {
            window
                .observe_window_appearance(|window, cx| {
                    system_is(scheme(window.appearance()), cx);
                })
                .detach();
        }
    })
    .detach();
}

/// Apunta si el sistema va en claro o en oscuro, y cambia el tema si lo sigue.
fn system_is(system: ColorScheme, cx: &mut App) {
    let before = Theme::of(cx).scheme;
    cx.global_mut::<Appearance>().system = system;
    if Theme::of(cx).scheme != before {
        install(cx);
    }
}

/// Aplica los ajustes de apariencia: el tema, el movimiento y el parpadeo del cursor.
///
/// Se llama al recibir los ajustes y cada vez que cambian.
pub fn set_appearance(settings: AppearanceSettings, cx: &mut App) {
    let reduces_motion = cx.reduce_motion();
    let appearance = cx.global_mut::<Appearance>();
    let before = std::mem::replace(&mut appearance.settings, settings);
    if before.motion == Motion::System {
        appearance.system_reduces_motion = reduces_motion;
    }
    let reduce = match settings.motion {
        Motion::System => appearance.system_reduces_motion,
        Motion::Reduced => true,
        Motion::Full => false,
    };
    cx.set_reduce_motion(reduce);
    if settings != before {
        install(cx);
    }
}

/// Llama a `on_change` cuando el tema pasa del claro al oscuro o al revés, hasta que se
/// suelta lo que devuelve. Es para lo que no es una vista, como el núcleo:
///
/// ```no_run
/// # use std::sync::Arc;
/// # use gpui::App;
/// # use tg_core::{Command, CoreHandle};
/// # fn example(core: Arc<CoreHandle>, cx: &mut App) {
/// tg_ui::observe_theme(cx, move |theme, _| {
///     core.send(Command::SetTheme(Box::new(theme.for_core())));
/// })
/// .detach();
/// # }
/// ```
pub fn observe_theme(
    cx: &mut App,
    mut on_change: impl FnMut(&'static Theme, &mut App) + 'static,
) -> Subscription {
    let mut last = Theme::of(cx).scheme;
    cx.observe_global::<Appearance>(move |cx| {
        let theme = Theme::of(cx);
        if theme.scheme != last {
            last = theme.scheme;
            on_change(theme, cx);
        }
    })
}

/// Pasa el tema a GPUI Kit, que repinta todas las ventanas.
fn install(cx: &mut App) {
    let blinks = cx.global::<Appearance>().settings.cursor_blink && !cx.reduce_motion();
    let blink = if blinks {
        CursorBlink::blinking(motion::BLINK_INTERVAL).with_idle_timeout(motion::BLINK_IDLE_TIMEOUT)
    } else {
        CursorBlink::steady()
    };
    kit::install(Theme::of(cx), blink, cx);
}

fn scheme(appearance: WindowAppearance) -> ColorScheme {
    match appearance {
        WindowAppearance::Light | WindowAppearance::VibrantLight => ColorScheme::Light,
        WindowAppearance::Dark | WindowAppearance::VibrantDark => ColorScheme::Dark,
    }
}

impl From<Tone> for Rgba {
    fn from(tone: Tone) -> Self {
        let Rgb { r, g, b } = tone.into();
        let [r, g, b] = [r, g, b].map(|value| f32::from(value) / 255.);
        Self { r, g, b, a: 1. }
    }
}

impl From<Tone> for Hsla {
    fn from(tone: Tone) -> Self {
        Rgba::from(tone).into()
    }
}

impl From<Tone> for Background {
    fn from(tone: Tone) -> Self {
        Hsla::from(tone).into()
    }
}

impl From<Tone> for Fill {
    fn from(tone: Tone) -> Self {
        Hsla::from(tone).into()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Duration;

    use gpui::{
        AppContext, Context, IntoElement, Render, Styled, TestAppContext, WindowHandle, div,
    };
    use gpui_component::ActiveTheme;

    use super::*;

    fn set_theme(theme: Choice, cx: &mut App) {
        let settings = AppearanceSettings {
            theme,
            ..AppearanceSettings::default()
        };
        set_appearance(settings, cx);
    }

    /// El tema en uso y el de GPUI Kit, que tienen que ser el mismo.
    fn current(cx: &App) -> ColorScheme {
        let theme = Theme::of(cx);
        let kit = cx.theme();
        let name = match theme.scheme {
            ColorScheme::Light => "Termigod claro",
            ColorScheme::Dark => "Termigod oscuro",
        };
        assert_eq!(kit.theme_name(), name);
        assert_eq!(kit.is_dark(), theme.scheme == ColorScheme::Dark);
        assert_eq!(kit.background, theme.surface.base.into());
        assert_eq!(kit.tokens.background.color, theme.surface.base.into());
        theme.scheme
    }

    /// Una vista que apunta con qué fondo se pinta.
    struct Painted(Rc<RefCell<Vec<Tone>>>);

    impl Render for Painted {
        fn render(&mut self, _: &mut gpui::Window, cx: &mut Context<Self>) -> impl IntoElement {
            let base = Theme::of(cx).surface.base;
            self.0.borrow_mut().push(base);
            div().size_full().bg(base)
        }
    }

    fn open(cx: &mut TestAppContext) -> (WindowHandle<Root>, Rc<RefCell<Vec<Tone>>>) {
        let painted = Rc::new(RefCell::new(Vec::new()));
        let window = cx.add_window({
            let painted = Rc::clone(&painted);
            |window, cx| {
                let view = cx.new(|_| Painted(painted));
                Root::new(view, window, cx)
            }
        });
        cx.run_until_parked();
        (window, painted)
    }

    #[gpui::test]
    fn cambiar_de_tema_cambia_el_del_kit_y_repinta(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let (_window, painted) = open(cx);

        for choice in [Choice::Dark, Choice::Light] {
            painted.borrow_mut().clear();
            cx.update(|cx| set_theme(choice, cx));
            cx.run_until_parked();

            let scheme = cx.update(|cx| current(cx));
            let base = Theme::for_scheme(scheme).surface.base;
            assert_eq!(scheme == ColorScheme::Dark, choice == Choice::Dark);
            assert_eq!(*painted.borrow(), [base], "{choice:?}");
        }

        // Los mismos ajustes otra vez no repintan nada.
        painted.borrow_mut().clear();
        cx.update(|cx| set_theme(Choice::Light, cx));
        cx.run_until_parked();
        assert!(painted.borrow().is_empty());
    }

    #[gpui::test]
    fn sigue_al_sistema_si_se_lo_piden(cx: &mut TestAppContext) {
        cx.update(crate::init);
        cx.update(|cx| {
            assert_eq!(current(cx), ColorScheme::Light, "el de los tests");
            system_is(ColorScheme::Dark, cx);
            assert_eq!(current(cx), ColorScheme::Dark);

            // Con uno elegido, el sistema no manda, pero lo que dice se recuerda.
            set_theme(Choice::Dark, cx);
            system_is(ColorScheme::Light, cx);
            assert_eq!(current(cx), ColorScheme::Dark);
            set_theme(Choice::Light, cx);
            system_is(ColorScheme::Dark, cx);
            assert_eq!(current(cx), ColorScheme::Light);
            set_theme(Choice::System, cx);
            assert_eq!(current(cx), ColorScheme::Dark);

            // Y al revés: lo último que dijo no es lo que había antes de elegir.
            set_theme(Choice::Dark, cx);
            system_is(ColorScheme::Light, cx);
            set_theme(Choice::System, cx);
            assert_eq!(current(cx), ColorScheme::Light);
        });
    }

    /// Los «vibrant» son los de macOS.
    #[test]
    fn el_aspecto_del_sistema_es_claro_u_oscuro() {
        for (appearance, expected) in [
            (WindowAppearance::Light, ColorScheme::Light),
            (WindowAppearance::VibrantLight, ColorScheme::Light),
            (WindowAppearance::Dark, ColorScheme::Dark),
            (WindowAppearance::VibrantDark, ColorScheme::Dark),
        ] {
            assert_eq!(scheme(appearance), expected, "{appearance:?}");
        }
    }

    /// GPUI no deja simular desde fuera que el sistema cambia, pero avisa a cada
    /// ventana al abrirla por el mismo camino.
    #[gpui::test]
    fn escucha_a_cada_ventana(cx: &mut TestAppContext) {
        cx.update(crate::init);
        for _ in 0..2 {
            cx.update(|cx| system_is(ColorScheme::Dark, cx));
            open(cx);
            assert_eq!(cx.update(|cx| current(cx)), ColorScheme::Light);
        }
    }

    #[gpui::test]
    fn avisa_solo_cuando_cambia_el_tema(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let seen = Rc::new(RefCell::new(Vec::new()));
        let watching = cx.update(|cx| {
            let seen = Rc::clone(&seen);
            observe_theme(cx, move |theme, _| seen.borrow_mut().push(theme.scheme))
        });
        for choice in [Choice::Light, Choice::Dark, Choice::Dark, Choice::System] {
            cx.update(|cx| set_theme(choice, cx));
        }
        assert_eq!(*seen.borrow(), [ColorScheme::Dark, ColorScheme::Light]);

        drop(watching);
        cx.update(|cx| set_theme(Choice::Dark, cx));
        assert_eq!(seen.borrow().len(), 2);
    }

    #[gpui::test]
    fn el_movimiento_y_el_cursor_siguen_a_los_ajustes(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let check = |motion, cursor_blink, reduced: bool, blinks: bool| {
            cx.update(|cx| {
                let settings = AppearanceSettings {
                    motion,
                    cursor_blink,
                    ..AppearanceSettings::default()
                };
                set_appearance(settings, cx);
                assert_eq!(cx.reduce_motion(), reduced, "{settings:?}");
                let blink = cx.theme().cursor_blink;
                assert_eq!(!blink.is_steady(), blinks, "{settings:?}");
                if blinks {
                    assert_eq!(blink.interval(), Some(Duration::from_millis(500)));
                    assert_eq!(blink.idle_timeout(), Some(Duration::from_secs(5)));
                }
            });
        };
        check(Motion::System, true, false, true);
        check(Motion::System, false, false, false);
        check(Motion::Reduced, true, true, false);
        check(Motion::Full, true, false, true);
        check(Motion::Reduced, false, true, false);
        check(Motion::System, true, false, true);

        // Y si el sistema lo pide reducido, se vuelve a eso.
        cx.update(|cx| cx.set_reduce_motion(true));
        let check = |motion, reduced: bool| {
            cx.update(|cx| {
                let settings = AppearanceSettings {
                    motion,
                    ..AppearanceSettings::default()
                };
                set_appearance(settings, cx);
                assert_eq!(cx.reduce_motion(), reduced, "{motion:?}");
                assert_eq!(cx.theme().cursor_blink.is_steady(), reduced, "{motion:?}");
            });
        };
        check(Motion::Full, false);
        check(Motion::Reduced, true);
        check(Motion::Full, false);
        check(Motion::System, true);
    }
}
