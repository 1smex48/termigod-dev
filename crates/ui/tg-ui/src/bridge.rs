//! El puente entre el núcleo y GPUI: los eventos, al ritmo al que se pinta.

use std::pin::pin;
use std::time::Duration;

use futures::channel::oneshot;
use futures::future::{self, Either};
use gpui::{AnyWindowHandle, App, AsyncApp, Task};
use tg_core::{Event, Events};

/// Cuántos eventos se entregan como mucho en una vuelta. Es por si llegan tan
/// deprisa como se aplican: sin tope, esa vuelta no acabaría.
const MAX_PER_TURN: usize = 64;

/// Cuánto se espera un fotograma antes de seguir sin él.
///
/// Con la ventana minimizada o tapada no llega ninguno, y aun así hay que
/// enterarse de que un programa ha acabado o ha mandado un aviso. Es más que lo
/// que tarda un fotograma en una ventana sin foco, unos 33 ms, que es lo más lento
/// a lo que pinta GPUI una que se ve.
const WITHOUT_FRAMES: Duration = Duration::from_millis(100);

/// Lleva los eventos del núcleo al hilo de la interfaz, y se los da a `deliver` en
/// orden.
///
/// En cada vuelta entrega de una vez todo lo que haya, y hasta el fotograma
/// siguiente no vuelve a mirar: el núcleo hace los de los terminales al ritmo al
/// que se leen ([`Events`]). Un evento suelto se entrega en cuanto llega. Sin
/// ninguna ventana a la vista sigue, a unas diez vueltas por segundo.
///
/// Acaba después de entregar [`Event::Stopped`]. Soltar la tarea es dejar de
/// escuchar.
pub fn listen(
    events: Events,
    cx: &App,
    deliver: impl FnMut(Event, &mut App) + 'static,
) -> Task<()> {
    listen_to(events, cx, deliver)
}

/// De dónde salen los eventos. Es [`Events`]; los tests ponen otro.
trait Source {
    async fn next(&mut self) -> Option<Event>;
    fn try_next(&mut self) -> Option<Event>;
}

impl Source for Events {
    async fn next(&mut self) -> Option<Event> {
        Events::next(self).await
    }

    fn try_next(&mut self) -> Option<Event> {
        Events::try_next(self)
    }
}

fn listen_to(
    mut source: impl Source + 'static,
    cx: &App,
    mut deliver: impl FnMut(Event, &mut App) + 'static,
) -> Task<()> {
    cx.spawn(async move |cx| {
        let mut frames = Frames::default();
        while let Some(first) = source.next().await {
            // Todos en la misma actualización: las vistas que cambien se pintan una
            // vez.
            cx.update(|cx| {
                deliver(first, cx);
                for _ in 1..MAX_PER_TURN {
                    let Some(event) = source.try_next() else {
                        break;
                    };
                    deliver(event, cx);
                }
            });
            frames.next(cx).await;
        }
    })
}

/// La espera de los fotogramas.
#[derive(Default)]
struct Frames {
    /// El que se pidió y no ha llegado, y a qué ventana.
    ///
    /// Se guarda para no pedir otro: una ventana que no pinta se los queda todos
    /// hasta que vuelva a pintar.
    asked: Option<(AnyWindowHandle, oneshot::Receiver<()>)>,
}

impl Frames {
    /// Espera al fotograma siguiente de la ventana que se está mirando, o
    /// [`WITHOUT_FRAMES`] si no llega.
    async fn next(&mut self, cx: &AsyncApp) {
        let timer = cx.background_executor().timer(WITHOUT_FRAMES);
        let Some(window) = cx.update(watched_window) else {
            timer.await;
            return;
        };
        let mut frame = match self.asked.take() {
            Some((asked, frame)) if asked == window => frame,
            _ => {
                let (painted, frame) = oneshot::channel();
                cx.update(|cx| {
                    // Si la ventana se ha cerrado, `painted` se suelta aquí y la
                    // espera acaba.
                    let _ = window.update(cx, |_, window, _| {
                        window.on_next_frame(move |_, _| {
                            let _ = painted.send(());
                        });
                    });
                });
                frame
            }
        };
        let timed_out = matches!(
            future::select(&mut frame, pin!(timer)).await,
            Either::Right(_)
        );
        if timed_out {
            self.asked = Some((window, frame));
        }
    }
}

/// La ventana que marca el ritmo: la que tiene el foco o, si no se ve, cualquiera
/// que se vea. Las que no tienen el foco pintan más despacio.
fn watched_window(cx: &mut App) -> Option<AnyWindowHandle> {
    let windows: Vec<_> = cx.active_window().into_iter().chain(cx.windows()).collect();
    windows.into_iter().find(|window| {
        window
            .update(cx, |_, window, _| window.is_visible())
            .unwrap_or(false)
    })
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::ops::Range;
    use std::rc::Rc;

    use futures::StreamExt;
    use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
    use gpui::{Context, Empty, IntoElement, Render, TestAppContext, Window, WindowVisibility};

    use super::*;

    impl Source for UnboundedReceiver<Event> {
        async fn next(&mut self) -> Option<Event> {
            StreamExt::next(self).await
        }

        fn try_next(&mut self) -> Option<Event> {
            self.try_recv().ok()
        }
    }

    /// Un núcleo de mentira, y lo que ha llegado a la interfaz.
    struct Desk {
        core: UnboundedSender<Event>,
        delivered: Rc<RefCell<Vec<u64>>>,
        task: Task<()>,
    }

    impl Desk {
        fn new(cx: &mut TestAppContext) -> Self {
            let (core, source) = unbounded();
            let delivered = Rc::new(RefCell::new(Vec::new()));
            let task = cx.update(|cx| {
                let delivered = Rc::clone(&delivered);
                listen_to(source, cx, move |event, _| match event {
                    Event::Lost(number) => delivered.borrow_mut().push(number),
                    other => panic!("no se ha mandado {other:?}"),
                })
            });
            Self {
                core,
                delivered,
                task,
            }
        }

        /// Manda eventos numerados y deja que la interfaz haga lo que pueda sin que
        /// pase el tiempo.
        fn send(&self, numbers: Range<u64>, cx: &TestAppContext) {
            for number in numbers {
                self.core.unbounded_send(Event::Lost(number)).unwrap();
            }
            cx.run_until_parked();
        }

        /// Lo que ha llegado desde la última vez.
        fn take(&self) -> Vec<u64> {
            self.delivered.take()
        }
    }

    fn window(cx: &mut TestAppContext) -> AnyWindowHandle {
        cx.add_window(|_, _| Empty).into()
    }

    /// Un fotograma de esa ventana. Devuelve cuántos lo estaban esperando.
    fn paint(window: AnyWindowHandle, cx: &mut TestAppContext) -> usize {
        let waiting = cx.update(|cx| {
            window
                .update(cx, |_, window, cx| window.simulate_next_frame(cx))
                .unwrap()
        });
        cx.run_until_parked();
        waiting
    }

    fn pass(time: Duration, cx: &TestAppContext) {
        cx.executor().advance_clock(time);
        cx.run_until_parked();
    }

    #[gpui::test]
    fn uno_suelto_llega_sin_esperar_a_ningun_fotograma(cx: &mut TestAppContext) {
        let window = window(cx);
        let desk = Desk::new(cx);

        desk.send(0..1, cx);
        assert_eq!(desk.take(), [0]);
        paint(window, cx);

        // Ya se ha pintado lo anterior, así que tampoco espera.
        desk.send(1..2, cx);
        assert_eq!(desk.take(), [1]);
    }

    #[gpui::test]
    fn en_cada_fotograma_se_lleva_todo_lo_que_haya(cx: &mut TestAppContext) {
        let window = window(cx);
        let desk = Desk::new(cx);

        desk.send(0..3, cx);
        assert_eq!(desk.take(), [0, 1, 2]);

        desk.send(3..5, cx);
        desk.send(5..6, cx);
        assert_eq!(desk.take(), [0; 0], "se ha leído sin haber pintado");

        paint(window, cx);
        assert_eq!(desk.take(), [3, 4, 5]);
    }

    #[gpui::test]
    fn una_vuelta_no_pasa_del_tope(cx: &mut TestAppContext) {
        let window = window(cx);
        let desk = Desk::new(cx);
        let max = MAX_PER_TURN as u64;

        desk.send(0..max + 1, cx);
        assert_eq!(desk.take(), Vec::from_iter(0..max));

        paint(window, cx);
        assert_eq!(desk.take(), [max]);
    }

    #[gpui::test]
    fn en_reposo_no_pide_fotogramas(cx: &mut TestAppContext) {
        let window = window(cx);
        let desk = Desk::new(cx);

        cx.run_until_parked();
        assert_eq!(paint(window, cx), 0);

        desk.send(0..1, cx);
        assert_eq!(paint(window, cx), 1);
        assert_eq!(paint(window, cx), 0);
    }

    #[gpui::test]
    fn sin_fotogramas_sigue_mas_despacio(cx: &mut TestAppContext) {
        // Sin ventanas, con una escondida y con una que no pinta.
        for case in 0..3 {
            if case == 1 {
                let hidden = window(cx);
                cx.simulate_window_visibility_change(hidden, WindowVisibility::Hidden);
            } else if case == 2 {
                window(cx);
            }
            let desk = Desk::new(cx);
            desk.send(0..1, cx);
            desk.send(1..3, cx);
            assert_eq!(desk.take(), [0], "caso {case}");

            pass(WITHOUT_FRAMES - Duration::from_millis(1), cx);
            assert_eq!(desk.take(), [0; 0], "caso {case}");
            pass(Duration::from_millis(1), cx);
            assert_eq!(desk.take(), [1, 2], "caso {case}");
        }
    }

    #[gpui::test]
    fn a_una_ventana_que_no_pinta_se_le_pide_un_solo_fotograma(cx: &mut TestAppContext) {
        let window = window(cx);
        let desk = Desk::new(cx);

        for turn in 0..5 {
            desk.send(turn..turn + 1, cx);
            pass(WITHOUT_FRAMES, cx);
        }
        assert_eq!(desk.take(), [0, 1, 2, 3, 4]);
        assert_eq!(paint(window, cx), 1);
    }

    #[gpui::test]
    fn el_ritmo_lo_marca_una_que_se_vea(cx: &mut TestAppContext) {
        let first = window(cx);
        let second = window(cx);
        let desk = Desk::new(cx);

        // Esconder la que lo marcaba pasa el turno a la otra.
        for (hidden, seen) in [(first, second), (second, first)] {
            cx.simulate_window_visibility_change(seen, WindowVisibility::Visible);
            cx.simulate_window_visibility_change(hidden, WindowVisibility::Hidden);
            desk.send(0..1, cx);
            desk.send(1..2, cx);
            assert_eq!(desk.take(), [0]);

            assert_eq!(paint(hidden, cx), 0);
            assert_eq!(paint(seen, cx), 1);
            assert_eq!(desk.take(), [1]);
            assert_eq!(paint(seen, cx), 1);
        }
    }

    /// Las que no tienen el foco pintan más despacio, así que el fotograma se le pide a
    /// la que lo tiene.
    #[gpui::test]
    fn entre_las_que_se_ven_manda_la_del_foco(cx: &mut TestAppContext) {
        let first = window(cx);
        let second = window(cx);
        let desk = Desk::new(cx);

        for (focused, other) in [(first, second), (second, first)] {
            cx.update(|cx| focused.update(cx, |_, window, _| window.activate_window()))
                .unwrap();
            desk.send(0..1, cx);
            assert_eq!(paint(other, cx), 0);
            assert_eq!(paint(focused, cx), 1);
        }

        // Al cerrarla, la plataforma de los tests la sigue dando por la del foco: una que
        // ya no está no cuenta como que se vea.
        cx.update(|cx| second.update(cx, |_, window, _| window.remove_window()))
            .unwrap();
        desk.take();
        desk.send(0..1, cx);
        desk.send(1..2, cx);
        assert_eq!(desk.take(), [0], "no se ha esperado a la otra");
        assert_eq!(paint(first, cx), 1);
        assert_eq!(desk.take(), [1]);
    }

    /// Si la ventana a la que se le pidió el fotograma se esconde antes de pintarlo, se
    /// le pide a la que se vea ahora, y no se sigue esperando a la primera.
    #[gpui::test]
    fn un_fotograma_pendiente_no_vale_para_otra_ventana(cx: &mut TestAppContext) {
        let first = window(cx);
        let second = window(cx);
        cx.simulate_window_visibility_change(second, WindowVisibility::Hidden);
        let desk = Desk::new(cx);
        desk.send(0..1, cx);

        cx.simulate_window_visibility_change(first, WindowVisibility::Hidden);
        cx.simulate_window_visibility_change(second, WindowVisibility::Visible);
        desk.send(1..2, cx);
        pass(WITHOUT_FRAMES, cx);
        desk.send(2..3, cx);
        assert_eq!(desk.take(), [0, 1]);

        assert_eq!(paint(second, cx), 1);
        assert_eq!(desk.take(), [2]);
    }

    #[gpui::test]
    fn los_de_una_vuelta_se_pintan_una_sola_vez(cx: &mut TestAppContext) {
        /// Una vista que cuenta las veces que se pinta.
        struct Painted(Rc<Cell<usize>>);

        impl Render for Painted {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                self.0.set(self.0.get() + 1);
                Empty
            }
        }

        let painted = Rc::new(Cell::new(0));
        let window = cx.add_window(|_, _| Painted(Rc::clone(&painted)));
        cx.run_until_parked();
        painted.set(0);

        let (core, source) = unbounded();
        for number in 0..3 {
            core.unbounded_send(Event::Lost(number)).unwrap();
        }
        let delivered = Rc::new(Cell::new(0));
        let _task = cx.update(|cx| {
            let delivered = Rc::clone(&delivered);
            listen_to(source, cx, move |_, cx| {
                delivered.set(delivered.get() + 1);
                window.update(cx, |_, _, cx| cx.notify()).unwrap();
            })
        });
        cx.run_until_parked();

        assert_eq!((delivered.get(), painted.get()), (3, 1));
    }

    #[gpui::test]
    fn cerrar_la_ventana_no_la_deja_esperando(cx: &mut TestAppContext) {
        let window = window(cx);
        let desk = Desk::new(cx);
        desk.send(0..1, cx);
        desk.send(1..2, cx);
        assert_eq!(desk.take(), [0]);

        cx.update(|cx| window.update(cx, |_, window, _| window.remove_window()))
            .unwrap();
        cx.run_until_parked();

        assert_eq!(desk.take(), [1]);
    }

    #[gpui::test]
    fn acaba_cuando_se_acaban_los_eventos(cx: &mut TestAppContext) {
        let desk = Desk::new(cx);
        desk.send(0..1, cx);
        assert!(!desk.task.is_ready());

        desk.core.close_channel();
        pass(WITHOUT_FRAMES, cx);

        assert!(desk.task.is_ready());
        assert_eq!(desk.take(), [0]);
    }

    #[gpui::test]
    fn soltar_la_tarea_es_dejar_de_escuchar(cx: &mut TestAppContext) {
        let Desk {
            core,
            delivered,
            task,
        } = Desk::new(cx);

        drop(task);
        cx.run_until_parked();

        assert!(core.unbounded_send(Event::Lost(0)).is_err());
        assert_eq!(delivered.take(), [0; 0]);
    }
}
