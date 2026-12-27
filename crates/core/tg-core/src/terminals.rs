//! Los terminales que ha habido, y por dónde se le habla a cada uno.
//!
//! Los que abre la interfaz y los de las sesiones de agentes están juntos, con números del
//! mismo sitio: una vista los trata igual.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use tg_types::TerminalId;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::terminal::Order;

/// Da los números de los terminales, que no se repiten. Son los que ve la interfaz, y no los
/// que tienen en su anfitrión.
#[derive(Default)]
pub(crate) struct Numbers(AtomicU64);

impl Numbers {
    pub(crate) fn next(&self) -> TerminalId {
        TerminalId::new(self.0.fetch_add(1, Ordering::Relaxed) + 1)
    }
}

/// Todos los que ha habido. De los cerrados queda el número, para distinguirlos de los que no
/// han existido.
#[derive(Default)]
pub(crate) struct Terminals(Mutex<BTreeMap<TerminalId, Known>>);

struct Known {
    /// `None` si está cerrado: el canal ocupa unos 2 KiB.
    orders: Option<UnboundedSender<Order>>,
    /// Qué número tiene en su anfitrión, si es el de una sesión.
    inside: Option<TerminalId>,
}

/// Por qué no se le puede pedir nada a uno.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Missing {
    /// Ha existido, y está cerrado.
    Closed,
    /// No ha existido.
    Unknown,
}

impl Terminals {
    fn lock(&self) -> MutexGuard<'_, BTreeMap<TerminalId, Known>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Apunta uno nuevo, y da por dónde le llegan las órdenes. `inside`, si es el de una
    /// sesión, es su número en el anfitrión. `None` si ya ha habido uno con ese número.
    pub(crate) fn add(
        &self,
        id: TerminalId,
        inside: Option<TerminalId>,
    ) -> Option<UnboundedReceiver<Order>> {
        let mut all = self.lock();
        if all.contains_key(&id) {
            return None;
        }
        // De los que se han cerrado solos, el canal ya no hace falta.
        for known in all.values_mut() {
            known.orders.take_if(|orders| orders.is_closed());
        }
        let (orders, queue) = unbounded_channel();
        let orders = Some(orders);
        all.insert(id, Known { orders, inside });
        Some(queue)
    }

    /// Le manda una orden.
    pub(crate) fn order(&self, id: TerminalId, order: Order) -> Result<(), Missing> {
        let all = self.lock();
        let known = all.get(&id).ok_or(Missing::Unknown)?;
        let orders = known.orders.as_ref().ok_or(Missing::Closed)?;
        orders.send(order).map_err(|_| Missing::Closed)
    }

    /// Los que abrió la interfaz y no están cerrados.
    pub(crate) fn of_the_interface(&self) -> Vec<TerminalId> {
        let all = self.lock();
        let open = all
            .iter()
            .filter(|(_, known)| known.inside.is_none() && known.orders.is_some());
        open.map(|(&id, _)| id).collect()
    }

    /// Si es el de una sesión, y no está cerrado.
    pub(crate) fn is_of_an_agent(&self, id: TerminalId) -> bool {
        let all = self.lock();
        let known = all.get(&id);
        known.is_some_and(|known| known.inside.is_some() && known.orders.is_some())
    }

    /// Qué número tiene en su anfitrión, si es el de una sesión. También con él cerrado.
    pub(crate) fn inside(&self, id: TerminalId) -> Option<TerminalId> {
        self.lock().get(&id)?.inside
    }

    /// Ya no atiende a nadie. Lo que se le hubiera pedido antes sí se hace.
    pub(crate) fn hang_up(&self, id: TerminalId) {
        if let Some(known) = self.lock().get_mut(&id) {
            known.orders = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn de_un_cerrado_queda_el_numero_y_no_el_canal() {
        let terminals = Terminals::default();
        let [closed, open, agent, new] = [1, 2, 3, 4].map(TerminalId::new);
        let mut queue = terminals.add(closed, None).unwrap();
        let mut others = terminals.add(open, None).unwrap();
        let _agent = terminals.add(agent, Some(new)).unwrap();
        assert_eq!(terminals.of_the_interface(), [closed, open]);
        queue.close();
        assert_eq!(terminals.order(closed, Order::Close), Err(Missing::Closed));
        // El canal se suelta al abrir otro, y no se puede volver a usar su número.
        assert!(terminals.add(closed, None).is_none());
        let _new = terminals.add(new, None).unwrap();
        let has_channel = |id| terminals.lock()[&id].orders.is_some();
        let all = [closed, open, agent, new].map(has_channel);
        assert_eq!(all, [false, true, true, true]);
        assert_eq!(terminals.of_the_interface(), [open, new]);
        assert_eq!(terminals.order(closed, Order::Close), Err(Missing::Closed));
        let unknown = TerminalId::new(77);
        assert_eq!(
            terminals.order(unknown, Order::Close),
            Err(Missing::Unknown)
        );
        assert_eq!(terminals.order(open, Order::Close), Ok(()));
        assert!(others.try_recv().is_ok());
    }

    #[test]
    fn el_de_una_sesion_se_sabe_tambien_cerrado() {
        let terminals = Terminals::default();
        let [shell, agent, inside] = [1, 2, 9].map(TerminalId::new);
        let _shell = terminals.add(shell, None).unwrap();
        let mut queue = terminals.add(agent, Some(inside)).unwrap();
        terminals.order(agent, Order::Close).unwrap();
        let is_agent = || [shell, agent, inside].map(|id| terminals.is_of_an_agent(id));
        assert_eq!(is_agent(), [false, true, false]);
        terminals.hang_up(agent);
        assert_eq!(is_agent(), [false; 3]);
        // Lo de antes se hace, y después no hay más.
        assert!(queue.try_recv().is_ok());
        assert!(queue.is_closed());
        assert_eq!(terminals.order(agent, Order::Close), Err(Missing::Closed));
        assert_eq!(terminals.inside(agent), Some(inside));
        assert_eq!(terminals.inside(shell), None);
        assert_eq!(terminals.inside(inside), None);
    }
}
