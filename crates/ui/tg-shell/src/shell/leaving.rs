//! Lo que ya no está y todavía se ve irse: el terminal de un panel que se ha cerrado, un
//! aviso, la paleta y una pregunta.
//!
//! Se pinta encima de lo que ha ocupado su sitio, que está ya como va a quedar: nada cambia
//! de tamaño por esto. No recibe el ratón ni las teclas, y el programa de ese terminal se ha
//! mandado cerrar antes de empezar: lo que se ve es su última pantalla.

use std::time::Duration;

use gpui::{
    AnyElement, AnyView, Bounds, Context, Entity, InteractiveElement as _, IntoElement as _,
    ParentElement as _, Pixels, SharedString, Styled as _, Window, div,
};
use tg_terminal_view::TerminalView;
use tg_ui::{motion, sizes};

use super::Shell;
use crate::movement::{Passage, Untouchable};

/// Algo que se va.
pub(super) struct Leaving {
    what: Gone,
    passage: Passage,
    /// Lo que se ha ido, de 0 a 1.
    gone: f32,
}

/// Qué es.
pub(super) enum Gone {
    /// La vista de un terminal, y dónde estaba en la ventana.
    Terminal(Entity<TerminalView>, Bounds<Pixels>),
    /// Un aviso, y cuántos tenía debajo.
    Notice(SharedString, usize),
    /// Lo que estaba abierto encima de todo, cuánto tardó en entrar y hacia dónde se va.
    Overlay {
        view: AnyView,
        entered: Duration,
        toward: Pixels,
    },
}

impl Shell {
    /// Lo deja a la vista mientras se va. Con el movimiento reducido no se llega a ver.
    pub(super) fn leave(&mut self, what: Gone, cx: &mut Context<Self>) {
        let entered = match what {
            Gone::Terminal(..) => motion::DURATION_SLOW,
            Gone::Notice(..) => motion::DURATION_NORMAL,
            Gone::Overlay { entered, .. } => entered,
        };
        let passage = Passage::start(motion::exit_duration(entered), cx);
        self.leaving.push(Leaving {
            what,
            passage,
            gone: 0.,
        });
        cx.notify();
    }

    /// Mira por dónde va cada cosa que se mueve: suelta lo que ya se ha ido, y olvida lo que ya
    /// ha entrado.
    ///
    /// El reloj se mira aquí y no otra vez al pintar. Si el tiempo de algo se acabara entre las
    /// dos veces, se quedaría guardado sin que nadie pidiera otro fotograma para soltarlo.
    pub(super) fn forget_moved(&mut self, window: &Window, cx: &Context<Self>) {
        self.leaving.retain_mut(|leaving| {
            let progress = leaving.passage.step(window, cx);
            leaving.gone = motion::EASING_EXIT.curve()(progress.unwrap_or(1.));
            progress.is_some()
        });
        let mut entering = self.entering.borrow_mut();
        entering.retain(|_, passage| passage.progress(cx).is_some());
    }

    /// Los terminales que se van, para pintarlos encima del dock y en su misma esquina.
    pub(super) fn leaving_terminals(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        let dock = self.area.read(cx).bounds().origin;
        let terminals = self.leaving.iter().filter_map(|leaving| {
            let Gone::Terminal(view, place) = &leaving.what else {
                return None;
            };
            let gone = leaving.gone;
            let corner = place.origin - dock;
            // Se desliza dentro de su sitio, sin salirse.
            let inside = div()
                .debug_selector(|| "leaving-terminal".to_owned())
                .relative()
                .top(motion::DISTANCE_MEDIUM * gone)
                .size_full()
                .opacity(1. - gone)
                .child(view.clone());
            let terminal = div()
                .absolute()
                .left(corner.x)
                .top(corner.y)
                .w(place.size.width)
                .h(place.size.height)
                .overflow_hidden()
                .child(inside);
            Some(Untouchable::new(terminal).into_any_element())
        });
        terminals.collect()
    }

    /// Los avisos y lo que estaba abierto y se va, para pintarlos encima de la ventana entera.
    pub(super) fn leaving_others(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        let others = self.leaving.iter().filter_map(|leaving| {
            let gone = leaving.gone;
            let element = match &leaving.what {
                Gone::Terminal(..) => return None,
                Gone::Notice(text, below) => {
                    let place = sizes::STATUS_BAR_HEIGHT * *below as f32;
                    // Un lector de pantalla ya no lo cuenta: no lleva papel.
                    let text = div().child(text.clone());
                    Self::notice(text, Self::notice_cross(0., cx), cx)
                        .debug_selector(|| "leaving-notice".to_owned())
                        .absolute()
                        .left_0()
                        .w_full()
                        .bottom(place - motion::DISTANCE_MEDIUM * gone)
                        .opacity(1. - gone)
                }
                Gone::Overlay { view, toward, .. } => div()
                    .absolute()
                    .left_0()
                    .top(*toward * gone)
                    .size_full()
                    .opacity(1. - gone)
                    .child(view.clone()),
            };
            Some(Untouchable::new(element).into_any_element())
        });
        others.collect()
    }
}
