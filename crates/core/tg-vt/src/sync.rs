//! La política del plazo de la salida sincronizada (modo 2026), común a los
//! backends.
//!
//! Un programa abre una retención con `ESC [ ? 2026 h` para que no se pinte
//! nada hasta que la cierre con `ESC [ ? 2026 l`. Si no la cierra, la
//! retención vence a los 150 ms ([`SYNC_HOLD_TIMEOUT`], como `vte`), y desde
//! entonces el backend deja de respetarla hasta el siguiente
//! `ESC [ ? 2026 h`, sin escribir nada al núcleo ni cambiar el modo.
//!
//! El reloj no se mira: la hora llega desde fuera, con
//! [`TerminalBackend::tick`](crate::TerminalBackend::tick), para que un test
//! la pueda mover. [`SyncHold`] guarda esa hora y el plazo, y cada backend lo
//! usa para contestar a `next_deadline`, a `tick` y a si el fotograma lleva
//! [`sync_held`](crate::Frame::sync_held).

use std::time::{Duration, Instant};

/// Lo que dura como mucho una retención de salida sincronizada: 150 ms, lo
/// mismo que `vte` (`SYNC_UPDATE_TIMEOUT`, en su `src/ansi.rs`).
pub const SYNC_HOLD_TIMEOUT: Duration = Duration::from_millis(150);

/// El estado de la retención de salida sincronizada de un backend, con su
/// plazo.
///
/// El backend le cuenta tres cosas: la hora, cada vez que recibe un `tick`
/// ([`tick`](Self::tick)); que el programa abrió una retención
/// ([`open`](Self::open)), con `ESC [ ? 2026 h`; y que se cerró
/// ([`close`](Self::close)), porque el programa mandó `ESC [ ? 2026 l` o
/// porque el núcleo la terminó por su cuenta, como al cambiar de tamaño. Con
/// eso dice si hay una retención sin vencer ([`is_held`](Self::is_held)) y
/// cuándo vence ([`deadline`](Self::deadline)).
///
/// Reglas:
///
/// - Una retención cuenta desde la última hora que recibió `tick`, no desde
///   la hora de verdad: quien lleva el backend le da la hora antes de cada
///   `feed`.
/// - Sin ninguna hora, no hay retención: `open` no hace nada hasta que llegue
///   el primer `tick`. Un backend al que nadie da la hora no retiene nunca,
///   en lugar de quedarse retenido para siempre.
/// - Una hora anterior a la última que recibió no cuenta: el reloj no va
///   hacia atrás.
/// - Con una retención abierta, otro `open` no la alarga.
/// - Vence cuando `tick` recibe una hora igual o posterior al plazo. Desde
///   entonces no hay retención hasta el siguiente `open`.
///
/// ```
/// use std::time::{Duration, Instant};
/// use tg_vt::{SYNC_HOLD_TIMEOUT, SyncHold};
///
/// let t0 = Instant::now();
/// let mut hold = SyncHold::new();
/// hold.tick(t0);
/// hold.open();
/// assert!(hold.is_held());
/// assert_eq!(hold.deadline(), Some(t0 + SYNC_HOLD_TIMEOUT));
///
/// hold.tick(t0 + Duration::from_millis(149));
/// assert!(hold.is_held());
/// hold.tick(t0 + Duration::from_millis(150));
/// assert!(!hold.is_held());
/// assert_eq!(hold.deadline(), None);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SyncHold {
    /// La hora más reciente que se ha recibido con `tick`. `None` si todavía
    /// no ha llegado ninguna.
    now: Option<Instant>,
    /// Cuándo vence la retención abierta. `None` si no hay ninguna.
    deadline: Option<Instant>,
}

impl SyncHold {
    /// Sin retención y sin hora.
    pub const fn new() -> Self {
        Self {
            now: None,
            deadline: None,
        }
    }

    /// El programa abrió una retención (`ESC [ ? 2026 h`).
    ///
    /// Si ya hay una abierta, no hace nada: no la alarga. Si no, abre una que
    /// vence [`SYNC_HOLD_TIMEOUT`] después de la última hora que recibió
    /// [`tick`](Self::tick). Si no ha recibido ninguna, o si esa hora más el
    /// plazo no cabe en un `Instant`, no abre nada.
    pub fn open(&mut self) {
        if self.deadline.is_none() {
            self.deadline = self.now.and_then(|now| now.checked_add(SYNC_HOLD_TIMEOUT));
        }
    }

    /// La retención se cerró: el programa mandó `ESC [ ? 2026 l`, o el núcleo
    /// la terminó por su cuenta. Si no había ninguna, no hace nada.
    pub fn close(&mut self) {
        self.deadline = None;
    }

    /// Qué hora es. Si es anterior a la última que recibió, no cuenta. Si la
    /// retención abierta llega a su plazo, vence.
    pub fn tick(&mut self, now: Instant) {
        let now = match self.now {
            Some(last) => last.max(now),
            None => now,
        };
        self.now = Some(now);
        if self.deadline.is_some_and(|deadline| now >= deadline) {
            self.deadline = None;
        }
    }

    /// `true` si hay una retención abierta y sin vencer.
    pub const fn is_held(&self) -> bool {
        self.deadline.is_some()
    }

    /// Cuándo vence la retención abierta. `None` si no hay ninguna.
    pub const fn deadline(&self) -> Option<Instant> {
        self.deadline
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(millis: u64) -> Duration {
        Duration::from_millis(millis)
    }

    #[test]
    fn el_plazo_es_de_150_ms() {
        assert_eq!(SYNC_HOLD_TIMEOUT, ms(150));
    }

    #[test]
    fn sin_retencion_no_hay_plazo() {
        let t0 = Instant::now();
        let mut hold = SyncHold::new();
        assert_eq!(hold, SyncHold::default());
        assert!(!hold.is_held());
        assert_eq!(hold.deadline(), None);
        hold.tick(t0);
        assert!(!hold.is_held());
        assert_eq!(hold.deadline(), None);
        // Cerrar sin nada abierto no hace nada.
        hold.close();
        assert_eq!(hold.deadline(), None);
    }

    #[test]
    fn abrir_retiene_hasta_el_plazo_y_al_llegar_vence() {
        let t0 = Instant::now();
        let mut hold = SyncHold::new();
        hold.tick(t0);
        hold.open();
        assert!(hold.is_held());
        assert_eq!(hold.deadline(), Some(t0 + ms(150)));

        hold.tick(t0 + ms(149));
        assert!(hold.is_held());
        assert_eq!(hold.deadline(), Some(t0 + ms(150)));

        hold.tick(t0 + ms(150));
        assert!(!hold.is_held());
        assert_eq!(hold.deadline(), None);

        // Vencida, una hora más no la abre.
        hold.tick(t0 + ms(500));
        assert!(!hold.is_held());
    }

    #[test]
    fn un_tick_muy_posterior_tambien_la_vence() {
        let t0 = Instant::now();
        let mut hold = SyncHold::new();
        hold.tick(t0);
        hold.open();
        hold.tick(t0 + Duration::from_secs(3600));
        assert!(!hold.is_held());
    }

    #[test]
    fn cerrar_antes_del_plazo_la_quita() {
        let t0 = Instant::now();
        let mut hold = SyncHold::new();
        hold.tick(t0);
        hold.open();
        hold.tick(t0 + ms(50));
        hold.close();
        assert!(!hold.is_held());
        assert_eq!(hold.deadline(), None);
        // Llegar al plazo de la que se cerró no cambia nada.
        hold.tick(t0 + ms(150));
        assert!(!hold.is_held());
    }

    #[test]
    fn la_retencion_cuenta_desde_la_ultima_hora_recibida() {
        let t0 = Instant::now();
        let mut hold = SyncHold::new();
        hold.tick(t0);
        hold.tick(t0 + ms(40));
        hold.open();
        assert_eq!(hold.deadline(), Some(t0 + ms(190)));
        // Un `tick` posterior no la mueve.
        hold.tick(t0 + ms(100));
        assert_eq!(hold.deadline(), Some(t0 + ms(190)));
        hold.tick(t0 + ms(189));
        assert!(hold.is_held());
        hold.tick(t0 + ms(190));
        assert!(!hold.is_held());
    }

    #[test]
    fn otra_apertura_con_la_retencion_abierta_no_la_alarga() {
        let t0 = Instant::now();
        let mut hold = SyncHold::new();
        hold.tick(t0);
        hold.open();
        hold.tick(t0 + ms(100));
        hold.open();
        assert_eq!(hold.deadline(), Some(t0 + ms(150)));
    }

    #[test]
    fn tras_vencer_la_siguiente_apertura_retiene_otra_vez() {
        let t0 = Instant::now();
        let mut hold = SyncHold::new();
        hold.tick(t0);
        hold.open();
        hold.tick(t0 + ms(150));
        assert!(!hold.is_held());
        hold.tick(t0 + ms(300));
        hold.open();
        assert!(hold.is_held());
        assert_eq!(hold.deadline(), Some(t0 + ms(450)));
    }

    #[test]
    fn tras_cerrar_la_siguiente_apertura_cuenta_desde_la_ultima_hora() {
        let t0 = Instant::now();
        let mut hold = SyncHold::new();
        hold.tick(t0);
        hold.open();
        hold.close();
        hold.open();
        assert_eq!(hold.deadline(), Some(t0 + ms(150)));
        hold.close();
        hold.tick(t0 + ms(70));
        hold.open();
        assert_eq!(hold.deadline(), Some(t0 + ms(220)));
    }

    #[test]
    fn una_hora_anterior_no_cuenta() {
        let t0 = Instant::now();
        let mut hold = SyncHold::new();
        hold.tick(t0 + ms(500));
        hold.tick(t0 + ms(300));
        hold.open();
        assert_eq!(hold.deadline(), Some(t0 + ms(650)));

        // Con la retención abierta, tampoco la vence ni la mueve.
        hold.tick(t0 + ms(649));
        hold.tick(t0 + ms(10));
        assert!(hold.is_held());
        assert_eq!(hold.deadline(), Some(t0 + ms(650)));
        hold.tick(t0 + ms(650));
        assert!(!hold.is_held());
    }

    /// La última hora que cabe en un `Instant`, o una a menos de un
    /// nanosegundo de ella.
    fn latest_instant() -> Instant {
        let mut latest = Instant::now();
        let mut step = Duration::MAX;
        while !step.is_zero() {
            if let Some(later) = latest.checked_add(step) {
                latest = later;
            }
            step /= 2;
        }
        latest
    }

    /// Si la hora más el plazo no cabe en un `Instant`, no se abre nada, en
    /// lugar de que el programa se pare.
    #[test]
    fn una_hora_sin_sitio_para_el_plazo_no_abre_nada() {
        let latest = latest_instant();
        assert_eq!(latest.checked_add(SYNC_HOLD_TIMEOUT), None);
        let mut hold = SyncHold::new();
        hold.tick(latest);
        hold.open();
        assert!(!hold.is_held());
        assert_eq!(hold.deadline(), None);
    }

    #[test]
    fn sin_ninguna_hora_no_se_abre_nada() {
        let mut hold = SyncHold::new();
        hold.open();
        assert!(!hold.is_held());
        assert_eq!(hold.deadline(), None);

        // La primera hora no abre la que se pidió antes: hace falta otro
        // `open`.
        let t0 = Instant::now();
        hold.tick(t0);
        assert!(!hold.is_held());
        hold.open();
        assert_eq!(hold.deadline(), Some(t0 + ms(150)));
    }
}
