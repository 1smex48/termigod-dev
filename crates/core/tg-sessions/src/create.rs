//! Crear una sesión con su carpeta, y quitarla.
//!
//! # Qué queda si la app muere
//!
//! | Cuándo | Qué hay al volver |
//! |---|---|
//! | Mientras se busca el repositorio y el agente | Nada: todavía no se ha apuntado ni se ha hecho nada |
//! | Desde que se apunta hasta que se sabe cuál es su carpeta | La sesión, [`Interrupted`](crate::Stopped::Interrupted). Si la carpeta llegó a hacerse, en [`Sessions::leftovers`](crate::Sessions::leftovers): no se borra sola |
//! | Después | La sesión, con su carpeta. Se reanuda como cualquier otra, y como no había trabajado empieza de cero |

use std::path::PathBuf;
use std::sync::Arc;

use tg_types::SessionId;
use tg_worktree::{RemoveMode, TaskSpec, WorktreeId};

use crate::cut::Cut;
use crate::launch::{Found, real};
use crate::manager::{Shared, blocking, permit};
use crate::record::{Place, Tree};
use crate::registry::{check_path, root_of};
use crate::{Created, Error, NewSession, Removal, Repository, Result, Resume, Terminals};

impl<T: Terminals> Shared<T> {
    /// Crea una sesión, que ya está en la lista.
    pub(crate) async fn create(self: Arc<Self>, new: NewSession, cut: Arc<Cut>) -> Result<Created> {
        let id = new.id;
        let done = if new.worktree {
            self.create_with_tree(new, &cut).await
        } else {
            self.create_in(new, &cut).await
        };
        match done {
            // Ya hay carpeta: se queda como está, y se lanza la próxima vez.
            Err(why @ Error::Closing) if self.registry().has_folder(id) => {
                let now = self.outside.now();
                self.change(|registry| registry.fail_job(id, &why, now));
                Ok(Created::default())
            }
            Err(why) => {
                self.change(|registry| registry.forget(id));
                // Si no se puede, se reintenta solo.
                let _ = self.save().await;
                Err(why)
            }
            Ok(created) => Ok(created),
        }
    }

    /// En una carpeta del usuario.
    async fn create_in(self: &Arc<Self>, new: NewSession, cut: &Cut) -> Result<Created> {
        let id = new.id;
        let roots = self.trees_roots();
        let mut search = self.search(&new.agent, new.folder, roots.clone())?;
        let looked = async {
            let permit = permit(&self.quotas.launch).await?;
            blocking(permit, move || {
                let folder = real(search.folder);
                search.folder = folder.clone();
                Ok((folder, search.run(&roots)?))
            })
            .await
        };
        let (folder, (repository, found)) = cut.or(looked).await?;
        self.change(|registry| {
            registry.keep(id, None);
            registry.set_folder(id, folder);
            registry.answer(id, repository);
        });
        self.save().await.map_err(Error::Store)?;
        // Si falla no hay nada que deshacer: en la carpeta no se ha hecho nada.
        self.launch(id, Resume::New, found, cut).await?;
        Ok(Created::default())
    }

    /// En un worktree nuevo.
    async fn create_with_tree(self: &Arc<Self>, new: NewSession, cut: &Cut) -> Result<Created> {
        let id = new.id;
        let root = self.trees_root();
        check_path(&root)?;
        let search = self.search(&new.agent, new.folder, self.trees_roots())?;
        let prepare = self.settings().settings.worktrees.prepare.clone();
        let looked = async {
            let permit = permit(&self.quotas.launch).await?;
            blocking(permit, move || {
                let repository = search.repository()?;
                let repository =
                    repository.ok_or_else(|| Error::NoRepository(search.folder.clone()))?;
                check_path(&repository.main)?;
                let installation = search.agent(Some(&repository))?;
                let prepare = prepare.for_repository(&repository.main).map(str::to_owned);
                Ok((repository, installation, prepare))
            })
            .await
        };
        let (repository, installation, prepare) = cut.or(looked).await?;

        // Se apunta antes de hacer nada: si la app muere, la carpeta que haya se sabe de quién era.
        let head = repository.head.branch.as_ref();
        let base = new.from.clone();
        let base = base.or_else(|| head.map(|branch| format!("refs/heads/{branch}")));
        let name = self.change(|registry| {
            registry.keep(id, Some(Tree { branch: None, base }));
            registry.set_project(id, &repository.main);
            registry.add_place(Place {
                repository: repository.main.clone(),
                root: root.clone(),
            });
            registry.name(id)
        });
        self.save().await.map_err(Error::Store)?;

        let task = TaskSpec {
            task: name,
            from: new.from,
            prepare,
        };
        let made = self.make_tree(repository, root, task, cut).await?;
        let created = Created {
            warnings: made.warnings,
            prepared: made.prepared,
        };
        if let Err(why) = check_path(&made.id.path) {
            // La raíz era de texto, pero lleva por un enlace a otra que no. Si no se deja quitar,
            // sale como una que sobra.
            drop(made.in_use);
            let _ = self.remove_tree(made.id, RemoveMode::Safe).await;
            return Err(why);
        }
        self.change(|registry| registry.set_tree(id, made.id.path.clone(), made.branch));
        let found = Found {
            installation,
            in_use: Some(made.in_use),
        };
        match self.launch(id, Resume::New, found, cut).await {
            Ok(()) => Ok(created),
            Err(Error::Closing) => Err(Error::Closing),
            Err(why) => self.undo(id, made.id, why, created).await,
        }
    }

    /// Hace el worktree. Una vez empezado no se deja de esperar, aunque se corte: hay que saber
    /// qué ha quedado.
    async fn make_tree(
        &self,
        repository: Repository,
        root: PathBuf,
        task: TaskSpec,
        cut: &Cut,
    ) -> Result<tg_worktree::Created> {
        let permit = cut.or(permit(&self.quotas.trees)).await?;
        let outside = Arc::clone(&self.outside);
        let flag = cut.flag();
        blocking(permit, move || {
            let trees = outside.worktrees(&root)?;
            Ok(trees.create(&repository.root, &task, &flag)?)
        })
        .await
    }

    /// El agente no ha arrancado, o el usuario lo ha parado al nacer. Quita el worktree **por el
    /// camino de siempre**, que se niega si se perdería algo: entonces la sesión se queda, y es
    /// el usuario quien dice qué hacer con ella.
    async fn undo(
        self: &Arc<Self>,
        id: SessionId,
        tree: WorktreeId,
        why: Error,
        created: Created,
    ) -> Result<Created> {
        if self.remove_tree(tree, RemoveMode::Safe).await.is_ok() {
            return Err(why);
        }
        let now = self.outside.now();
        self.change(|registry| registry.fail_job(id, &why, now));
        Ok(created)
    }

    /// Quita una sesión, que ya está apuntada como ocupada. `tree` es su worktree, si tiene.
    pub(crate) async fn remove(
        self: Arc<Self>,
        id: SessionId,
        removal: Removal,
        tree: Option<WorktreeId>,
    ) -> Result<()> {
        let done = match (removal, tree) {
            (Removal::Folder(mode), Some(tree)) => self.remove_with_tree(id, tree, mode).await,
            _ => Ok(()),
        };
        // Si git ya no la conoce, no se podría quitar nunca.
        let is_gone = matches!(
            done,
            Ok(()) | Err(Error::Worktree(tg_worktree::Error::LeftBehind(_)))
        );
        if is_gone {
            self.close_terminal(id).await;
            self.change(|registry| registry.forget(id));
            // Si la app muere antes de guardarlo la sesión vuelve sin carpeta, y quitarla otra vez
            // funciona.
            let _ = self.save().await;
        } else {
            self.change(|registry| registry.end_busy(id));
        }
        done
    }

    /// El terminal se queda abierto mientras se pregunta: si se perdería algo y el usuario dice
    /// que no, ahí sigue lo último que dijo el agente. Se cierra antes si ha dicho que sí, o si
    /// queda algo vivo que puede estar escribiendo.
    async fn remove_with_tree(
        self: &Arc<Self>,
        id: SessionId,
        tree: WorktreeId,
        mode: RemoveMode,
    ) -> Result<()> {
        if matches!(mode, RemoveMode::Discard(_)) || self.registry().has_programs(id) {
            self.close_terminal(id).await;
        }
        let done = self.remove_tree(tree.clone(), mode.clone()).await;
        let is_open = matches!(done, Err(Error::Worktree(tg_worktree::Error::Open(_))));
        if is_open && self.registry().to_close(id).is_some() {
            // Puede ser algo que lanzó el agente y se soltó del terminal: muere al cerrarlo.
            self.close_terminal(id).await;
            return self.remove_tree(tree, mode).await;
        }
        done
    }

    /// Quita una carpeta que no es de ninguna sesión.
    pub(crate) async fn remove_leftover(
        self: Arc<Self>,
        folder: WorktreeId,
        mode: RemoveMode,
    ) -> Result<()> {
        self.remove_tree(folder, mode).await
    }

    async fn remove_tree(self: &Arc<Self>, tree: WorktreeId, mode: RemoveMode) -> Result<()> {
        let path = tree.path.clone();
        if self.registry().is_used(&path) {
            return Err(tg_worktree::Error::InUse(path).into());
        }
        // Que no la esté mirando un git nuestro: Windows no dejaría borrarla, y se le diría al
        // usuario que la tiene abierta un programa.
        let turn = self.registry().turn(&path);
        let turn = turn.lock_owned().await;
        let permit = permit(&self.quotas.launch).await?;
        let (outside, roots) = (Arc::clone(&self.outside), self.trees_roots());
        let done = blocking(permit, move || {
            let trees = outside.worktrees(root_of(&roots, &tree.path));
            let trees = trees.map_err(Error::from);
            let done = trees.and_then(|trees| Ok(trees.remove(&tree, &mode)?));
            Ok((turn, done))
        })
        .await;
        // El turno se suelta con esto ya apuntado: quien esperaba para mirarla sabe si sigue ahí.
        let (_turn, done) = match done {
            Ok((turn, done)) => (Some(turn), done),
            Err(error) => (None, Err(error)),
        };
        let is_gone = done.is_ok();
        self.change(|registry| registry.tried_to_remove(&path, is_gone));
        done
    }
}
