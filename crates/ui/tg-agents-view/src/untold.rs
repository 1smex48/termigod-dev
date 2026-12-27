//! Lo que ha quedado por contar de las sesiones que se han acabado de crear con el cuadro de
//! «nueva sesión» ya cerrado.
//!
//! Lo apunta el cuadro y lo enseña la barra de la misma ventana, que está a la vista y no se lleva
//! el teclado: abrir otra vez el cuadro taparía lo que se esté haciendo, y el Escape con el que se
//! querría quitar se lo llevaría el agente de debajo.

use std::collections::HashMap;

use gpui::{AppContext as _, Context, Entity, EventEmitter, Global, WeakEntity, Window, WindowId};
use tg_types::SessionId;

use crate::new_session::News;

/// Lo de una ventana, en el orden en que ha llegado.
#[derive(Default)]
pub(crate) struct Untold {
    news: Vec<News>,
}

/// El usuario quiere verlo: que lo enseñe el cuadro.
pub(crate) struct Show(pub(crate) News);

impl EventEmitter<Show> for Untold {}

/// El de cada ventana, mientras lo tenga alguien.
#[derive(Default)]
struct ByWindow(HashMap<WindowId, WeakEntity<Untold>>);

impl Global for ByWindow {}

impl Untold {
    /// El de esta ventana. Da igual quién lo pida primero, la barra o el cuadro.
    pub(crate) fn of<V>(window: &Window, cx: &mut Context<V>) -> Entity<Self> {
        let id = window.window_handle().window_id();
        let known = &cx.default_global::<ByWindow>().0;
        if let Some(known) = known.get(&id).and_then(WeakEntity::upgrade) {
            return known;
        }
        let new = cx.new(|_| Self::default());
        let windows = &mut cx.default_global::<ByWindow>().0;
        windows.retain(|_, one| one.upgrade().is_some());
        windows.insert(id, new.downgrade());
        new
    }

    pub(crate) fn add(&mut self, news: News, cx: &mut Context<Self>) {
        self.news.push(news);
        cx.notify();
    }

    /// Lo que toca contar.
    pub(crate) fn first(&self) -> Option<&News> {
        self.news.first()
    }

    /// Se queda solo con lo de las que cumplen `is_there`: de una que se ha quitado no hay nada que
    /// contar.
    pub(crate) fn retain(&mut self, is_there: impl Fn(SessionId) -> bool, cx: &mut Context<Self>) {
        let count = self.news.len();
        self.news.retain(|news| is_there(news.session));
        if self.news.len() != count {
            cx.notify();
        }
    }

    /// Quita lo que se está contando y, si se pide, lo enseña.
    pub(crate) fn answer(&mut self, is_shown: bool, cx: &mut Context<Self>) {
        if self.news.is_empty() {
            return;
        }
        let news = self.news.remove(0);
        if is_shown {
            cx.emit(Show(news));
        }
        cx.notify();
    }
}
