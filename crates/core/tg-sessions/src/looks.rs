//! Mirar git de fondo: la rama, el adelanto, los cambios sin guardar y los worktrees que hay.
//!
//! Se mira por copia de trabajo y no por sesión, así que lo que se ve vale para todas las que
//! estén en ella, y **que nada trabaje ahí se comprueba en todas las que puedan tocarla**: git
//! abre los archivos para compararlos, y en Windows eso puede romperle la escritura a un agente
//! (`docs/plan-hito-2.md`, «Lo que ya no cuadra con el plan general», punto 10).

use std::path::PathBuf;
use std::sync::Arc;

use tg_git::Base;
use tg_types::SessionId;

use crate::manager::{Shared, blocking, permit};
use crate::record::Place;
use crate::{Error, Terminals};

impl<T: Terminals> Shared<T> {
    /// Mira una copia de trabajo, que ya está apuntada como que se está mirando. Lo que se pida
    /// mientras tanto se junta en una vez más.
    pub(crate) async fn look(self: Arc<Self>, root: PathBuf) {
        let turn = self.registry().turn(&root);
        let turn = turn.lock_owned().await;
        if let Some(base) = self.change(|registry| registry.begin_status(&root)) {
            let Ok(permit) = permit(&self.quotas.git).await else {
                return;
            };
            let (outside, folder) = (Arc::clone(&self.outside), root.clone());
            let status = blocking(permit, move || {
                let base = base.as_deref().map_or(Base::Upstream, Base::Ref);
                Ok(outside.status(&folder, base)?)
            });
            let status = status.await;
            self.change(|registry| registry.saw_status(&root, status));
        }
        let Ok(permit) = permit(&self.quotas.git).await else {
            return;
        };
        // Lo último antes de lanzarlo.
        if self.change(|registry| registry.begin_changes(&root)) {
            let (outside, folder) = (Arc::clone(&self.outside), root.clone());
            let changes = blocking(permit, move || Ok(outside.changes(&folder)?)).await;
            let now = self.outside.now();
            self.change(|registry| registry.saw_changes(&root, changes, now));
        }
        drop(turn);
        self.change(|registry| registry.end_look(&root));
    }

    /// Averigua de qué copia de trabajo es la carpeta de una sesión, y con eso se mira.
    pub(crate) async fn resolve(self: Arc<Self>, id: SessionId, folder: PathBuf) {
        let Ok(permit) = permit(&self.quotas.git).await else {
            return;
        };
        let outside = Arc::clone(&self.outside);
        let found = blocking(permit, move || Ok(outside.repository(&folder)?)).await;
        self.change(|registry| registry.answer(id, found));
    }

    /// Mira qué worktrees hay en esos sitios.
    pub(crate) async fn list(self: Arc<Self>, places: Vec<Place>) {
        let _turn = self.list_turn.lock().await;
        for place in places {
            let Ok(permit) = permit(&self.quotas.git).await else {
                return;
            };
            let (outside, asked) = (Arc::clone(&self.outside), place.clone());
            let removals = self.registry().removals();
            let found = blocking(permit, move || {
                let trees = outside.worktrees(&asked.root)?;
                Ok::<_, Error>(trees.list(&asked.repository)?)
            });
            // De uno que no se puede mirar, porque ya no está o es de un disco sin conectar, se
            // queda lo último que se supo.
            if let Ok(found) = found.await {
                self.change(|registry| registry.saw_list(&place, found, removals));
            }
        }
    }
}
