//! Dejar a medias lo que tarda, cuando el usuario lo para o la app se cierra.

use std::future::poll_fn;
use std::pin::pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::Poll;

use tokio::sync::watch;

use crate::{Error, Result};

/// Por qué se deja a medias. **No es lo mismo**: lo que para el usuario se deshace, y lo que se
/// corta porque la app se cierra se queda para la próxima vez.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Why {
    Stopped,
    Closing,
}

/// Con lo que se corta una creación o un lanzamiento.
#[derive(Debug, Default)]
pub(crate) struct Cut {
    /// Lo mira quien crea el worktree, que está en otro hilo.
    flag: Arc<AtomicBool>,
    why: watch::Sender<Option<Why>>,
}

impl Cut {
    /// Lo corta. Si ya lo estaba, vale el primer motivo.
    pub(crate) fn now(&self, why: Why) {
        self.why.send_if_modified(|old| {
            let is_first = old.is_none();
            old.get_or_insert(why);
            is_first
        });
        self.flag.store(true, Ordering::Relaxed);
    }

    pub(crate) fn why(&self) -> Option<Why> {
        *self.why.borrow()
    }

    pub(crate) fn flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.flag)
    }

    /// El error de lo que se ha cortado, si se ha cortado.
    pub(crate) fn check(&self) -> Result<()> {
        match self.why() {
            None => Ok(()),
            Some(Why::Stopped) => Err(Error::Cancelled),
            Some(Why::Closing) => Err(Error::Closing),
        }
    }

    /// Hace `work`, o deja de esperarlo si se corta antes. Es para lo que no deja nada hecho: lo
    /// que ya esté en marcha en otro hilo acaba por su cuenta, y se tira.
    pub(crate) async fn or<T>(&self, work: impl Future<Output = Result<T>>) -> Result<T> {
        self.check()?;
        let mut why = self.why.subscribe();
        let is_cut = async {
            // No falla: quien lo manda es `self`.
            let _ = why.wait_for(Option::is_some).await;
        };
        match unless(is_cut, work).await {
            Some(done) => done,
            None => Err(self.check().err().unwrap_or(Error::Cancelled)),
        }
    }
}

/// Hace `work`, o da `None` si antes acaba `stopper`.
pub(crate) async fn unless<T>(
    stopper: impl Future<Output = ()>,
    work: impl Future<Output = T>,
) -> Option<T> {
    let (mut stopper, mut work) = (pin!(stopper), pin!(work));
    poll_fn(|context| match stopper.as_mut().poll(context) {
        Poll::Ready(()) => Poll::Ready(None),
        Poll::Pending => work.as_mut().poll(context).map(Some),
    })
    .await
}
