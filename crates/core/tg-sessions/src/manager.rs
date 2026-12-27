//! El gestor: lo que se le puede pedir, y lo que comparten sus tareas.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tg_agent::AgentAdapter;
use tg_settings::LoadedSettings;
use tg_settings::store::{self, StoreError};
use tg_types::SessionId;
use tg_worktree::{RemoveMode, WorktreeId};
use tokio::runtime::Handle;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, watch};
use tokio::time::{Instant, sleep, timeout, timeout_at};

use crate::launch::check_folder;
use crate::record::{FILE, Owner, Saved};
use crate::registry::{Registry, find_agent};
use crate::{
    Access, Created, Error, FolderInfo, FoundAgent, NewSession, Outside, Removal, Result, Resume,
    Sessions, Terminals, Watch,
};

/// Cada cuánto se vuelve a mirar si la otra app ha dejado las sesiones: deprisa al principio,
/// que es cuando se cierra una para abrir otra, y después sin prisa.
const RETRY_SOON: Duration = Duration::from_millis(500);
const RETRY: Duration = Duration::from_secs(5);

/// Lo que se espera a que otra app se cierre para reanudar lo que tenía ella.
const OTHER_APP_PATIENCE: Duration = Duration::from_secs(15);

/// Lo que se espera a una que se reanuda antes de pasar a la siguiente.
const STUCK: Duration = Duration::from_secs(10);

/// Lo que tiene que durar la app para dar por bueno que se hayan reanudado.
const SURVIVED: Duration = Duration::from_secs(30);

/// Dónde está cada cosa.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionsConfig {
    /// La carpeta de `sessions.json`: [`sessions_dir`](crate::sessions_dir).
    pub folder: PathBuf,
    /// Dónde van los worktrees si los ajustes no dicen otra: [`tg_worktree::default_root`].
    pub worktrees_root: PathBuf,
}

/// Las sesiones de agentes: las crea, las guarda, las reanuda, las vigila y las cierra.
///
/// Copiarlo es barato, y todas las copias son el mismo.
///
/// **Lo que se le pide cuenta desde que se llama**, y no desde que se espera el futuro que da:
/// crear una sesión y ponerse a mirarla justo después van en ese orden. Dejar de esperarlo no
/// deshace nada.
pub struct SessionManager<T>(Arc<Shared<T>>);

impl<T> Clone for SessionManager<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T: Terminals> SessionManager<T> {
    /// Lo pone en marcha y vuelve enseguida: leer el disco va aparte ([`Access::Loading`]).
    ///
    /// Se llama dentro de un runtime de tokio con reloj, y ahí corren sus tareas, que duran lo
    /// que él. No lanza ningún agente: eso lo pide [`restore_all`](Self::restore_all).
    pub fn start(
        config: SessionsConfig,
        settings: Arc<LoadedSettings>,
        agents: Vec<Arc<dyn AgentAdapter>>,
        terminals: T,
        outside: Arc<dyn Outside>,
    ) -> Self {
        let shared = Arc::new(Shared {
            terminals,
            outside,
            agents,
            config,
            runtime: Handle::current(),
            started: Instant::now(),
            settings: Mutex::new(settings),
            registry: Mutex::default(),
            photo: watch::Sender::default(),
            tick: watch::Sender::default(),
            disk: tokio::sync::Mutex::default(),
            list_turn: tokio::sync::Mutex::default(),
            quotas: Quotas::default(),
        });
        shared.runtime.spawn(Arc::clone(&shared).take_over());
        Self(shared)
    }

    /// Cómo están las sesiones, ahora y cada vez que cambie algo que se vea.
    pub fn subscribe(&self) -> Watch {
        Watch(self.0.photo.subscribe())
    }

    /// Los ajustes nuevos. Valen para lo que se cree o se lance desde entonces.
    pub fn set_settings(&self, settings: Arc<LoadedSettings>) {
        *lock(&self.0.settings) = settings;
    }

    /// Todas las que el usuario tiene a la vista con la ventana delante; las demás, no. Puede
    /// nombrar una que todavía no existe.
    pub fn set_watched(&self, watched: &[SessionId]) {
        self.0.change(|registry| registry.set_watched(watched));
    }

    /// Da una por vista sin abrirla.
    pub fn mark_seen(&self, session: SessionId) {
        self.0.change(|registry| registry.mark_seen(session));
    }

    /// Vuelve a mirar git en la carpeta de una. Lo que se vea sale en
    /// [`SessionInfo::git`](crate::SessionInfo::git). Con algo trabajando en ella, los cambios
    /// sin guardar se quedan para cuando acabe.
    pub fn refresh(&self, session: SessionId) {
        self.0.change(|registry| registry.refresh(session));
    }

    /// Reanuda, de una en una, las que estaban en marcha. Lo que falle queda en cada sesión.
    ///
    /// Espera a que estén leídas y, si las tiene otra app, hasta 15 s a que se cierre: es lo que
    /// pasa al cerrarla y volver a abrirla deprisa. Pasados, no reanuda nada. Tampoco si las dos
    /// últimas veces la app murió enseguida ([`Sessions::restore_skipped`]).
    pub fn restore_all(&self) -> impl Future<Output = ()> + Send + use<T> {
        let work = self.0.runtime.spawn(Arc::clone(&self.0).restore());
        async move {
            let _ = work.await;
        }
    }

    /// Crea una y lanza su agente. Con `Ok` la sesión existe, aunque el agente no haya arrancado:
    /// lo dice su fase. Con un error no queda sesión, y lo que se hubiera hecho se deshace.
    ///
    /// Lo de quitar su worktree se hace como siempre, mirando qué se pierde. Si la orden de
    /// preparación ha dejado algo, la carpeta y la sesión se quedan.
    pub fn create(&self, new: NewSession) -> impl Future<Output = Result<Created>> + Send + use<T> {
        let now = self.0.outside.now();
        let begin = |registry: &mut Registry| registry.begin_create(&new, &self.0.agents, now);
        let cut = self.0.change(begin);
        let work = cut.map(|cut| Arc::clone(&self.0).create(new, cut));
        self.detach(work)
    }

    /// Vuelve a lanzar el agente de una parada. Si estaba archivada, deja de estarlo.
    pub fn resume(
        &self,
        session: SessionId,
        what: Resume,
    ) -> impl Future<Output = Result<()>> + Send + use<T> {
        let now = self.0.outside.now();
        let cut = self
            .0
            .change(|registry| registry.begin_resume(session, now));
        let work = cut.map(|cut| Arc::clone(&self.0).resume(session, what, cut));
        self.detach(work)
    }

    /// Le pide al agente que salga y, si no, lo mata; y con él todo lo que haya lanzado, que es
    /// cerrar su terminal. En una que se está creando o lanzando, lo corta en cuanto se puede y
    /// no espera. En una que ya está parada no hace nada.
    pub fn stop(&self, session: SessionId) -> impl Future<Output = Result<()>> + Send + use<T> {
        let now = self.0.outside.now();
        let is_open = self.0.change(|registry| registry.begin_stop(session, now));
        self.detach(is_open.map(|is_open| Arc::clone(&self.0).close_if(session, is_open)))
    }

    /// La para, si hace falta, y la aparta. Su carpeta se queda.
    pub fn archive(&self, session: SessionId) -> impl Future<Output = Result<()>> + Send + use<T> {
        let is_open = self.0.change(|registry| registry.begin_archive(session));
        self.detach(is_open.map(|is_open| Arc::clone(&self.0).close_if(session, is_open)))
    }

    /// La quita, y con ella su worktree si es suyo. Tiene que estar parada.
    ///
    /// Si se perdería algo, el error es [`tg_worktree::Error::WouldLose`] con la lista, no se
    /// toca nada, y se confirma devolviendo esa lista. Una carpeta que eligió el usuario no se
    /// toca nunca. Con [`tg_worktree::Error::LeftBehind`] la sesión se quita igual: git ya no
    /// conoce la carpeta, y lo que quede hay que borrarlo a mano.
    pub fn remove(
        &self,
        session: SessionId,
        removal: Removal,
    ) -> impl Future<Output = Result<()>> + Send + use<T> {
        let tree = self.0.change(|registry| registry.begin_remove(session));
        let work = tree.map(|tree| Arc::clone(&self.0).remove(session, removal, tree));
        self.detach(work)
    }

    /// Quita una carpeta de worktree que no es de ninguna sesión: una de
    /// [`Sessions::leftovers`].
    pub fn remove_leftover(
        &self,
        folder: WorktreeId,
        mode: RemoveMode,
    ) -> impl Future<Output = Result<()>> + Send + use<T> {
        let is_there = self.0.change(|registry| {
            registry.check_own()?;
            let is_there = registry.has_leftover(&folder);
            is_there
                .then_some(())
                .ok_or_else(|| Error::NoFolder(folder.path.clone()))
        });
        self.detach(is_there.map(|()| Arc::clone(&self.0).remove_leftover(folder, mode)))
    }

    /// Qué agentes hay en esta máquina. Puede tardar medio minuto.
    pub fn find_agents(&self) -> impl Future<Output = Vec<FoundAgent>> + Send + use<T> {
        let work = self.0.runtime.spawn(Arc::clone(&self.0).find_agents());
        async move { work.await.unwrap_or_default() }
    }

    /// Qué hay en una carpeta, para crear ahí una sesión. Es un error si no está o si no se
    /// podría guardar; que git no conteste, no: en ella se puede trabajar igual
    /// ([`FolderInfo::problem`]).
    pub fn look_at(
        &self,
        folder: PathBuf,
    ) -> impl Future<Output = Result<FolderInfo>> + Send + use<T> {
        self.detach(Ok(Arc::clone(&self.0).look_at(folder)))
    }

    /// Cierra todas a la vez, bien, y acaba de guardar. Las que estaban en marcha se reanudan la
    /// próxima vez. Desde que se llama no se puede empezar nada.
    ///
    /// Quien llama pone el plazo. **Si no lo espera hasta el final, las sesiones no se sueltan
    /// para otra app hasta que muere el proceso**: puede quedar algún agente en marcha.
    pub fn shutdown(&self) -> impl Future<Output = ()> + Send + use<T> {
        self.0.change(Registry::begin_closing);
        let work = self.0.runtime.spawn(Arc::clone(&self.0).close_all());
        async move {
            let _ = work.await;
        }
    }

    /// Hace el trabajo en su tarea, si se ha podido empezar.
    fn detach<R, W>(&self, work: Result<W>) -> impl Future<Output = Result<R>> + Send + use<T, R, W>
    where
        R: Send + 'static,
        W: Future<Output = Result<R>> + Send + 'static,
    {
        let task = work.map(|work| self.0.runtime.spawn(work));
        async move {
            let done = task?.await;
            // Si no es un pánico, es que el runtime se ha parado.
            done.unwrap_or_else(|error| {
                Err(if error.is_panic() {
                    Error::Crashed
                } else {
                    Error::Closing
                })
            })
        }
    }
}

/// Lo que comparten las tareas de un gestor.
///
/// **Lo que va a otro hilo no se lleva nunca esto**, solo [`Outside`] y datos: un git que no
/// contesta tendría cogidos los terminales, y al cerrar la app nadie los cerraría.
pub(crate) struct Shared<T> {
    pub(crate) terminals: T,
    pub(crate) outside: Arc<dyn Outside>,
    pub(crate) agents: Vec<Arc<dyn AgentAdapter>>,
    config: SessionsConfig,
    pub(crate) runtime: Handle,
    started: Instant,
    settings: Mutex<Arc<LoadedSettings>>,
    /// Nadie lo tiene cogido mientras espera a algo.
    registry: Mutex<Registry>,
    photo: watch::Sender<Arc<Sessions>>,
    /// Avisa de cada cosa que pasa, se vea o no.
    tick: watch::Sender<()>,
    disk: tokio::sync::Mutex<Disk>,
    /// Los worktrees se listan de una vez en una: lo último que se vea es lo último que hay.
    pub(crate) list_turn: tokio::sync::Mutex<()>,
    pub(crate) quotas: Quotas,
}

/// Lo que hay en el disco.
#[derive(Default)]
struct Disk {
    saved: Saved,
    /// `None` mientras no mande esta app: entonces no se escribe.
    owner: Option<Owner>,
}

/// Cuántos hilos puede haber a la vez esperando a cada cosa, haya las sesiones que haya.
pub(crate) struct Quotas {
    /// Buscar el agente, mirar la carpeta y quitar worktrees.
    pub(crate) launch: Arc<Semaphore>,
    /// Crear worktrees. Va aparte porque una orden de preparación puede tardar media hora, y
    /// cuatro no pueden impedir que se reanude una sesión ni que se quite otra.
    pub(crate) trees: Arc<Semaphore>,
    /// Mirar git de fondo.
    pub(crate) git: Arc<Semaphore>,
}

impl Default for Quotas {
    fn default() -> Self {
        let quota = |threads| Arc::new(Semaphore::new(threads));
        Self {
            launch: quota(4),
            trees: quota(4),
            git: quota(2),
        }
    }
}

pub(crate) async fn permit(quota: &Arc<Semaphore>) -> Result<OwnedSemaphorePermit> {
    // Nadie los cierra.
    let permit = Arc::clone(quota).acquire_owned().await;
    permit.map_err(|_| Error::Crashed)
}

/// Hace en otro hilo algo que puede esperar. El sitio lo tiene el hilo, y no quien espera: si se
/// deja de esperar, el hilo sigue ahí.
pub(crate) async fn blocking<R: Send + 'static>(
    permit: OwnedSemaphorePermit,
    work: impl FnOnce() -> Result<R> + Send + 'static,
) -> Result<R> {
    let work = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        work()
    });
    work.await.unwrap_or(Err(Error::Crashed))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl<T: Terminals> Shared<T> {
    pub(crate) fn registry(&self) -> MutexGuard<'_, Registry> {
        lock(&self.registry)
    }

    pub(crate) fn settings(&self) -> Arc<LoadedSettings> {
        Arc::clone(&lock(&self.settings))
    }

    /// Las raíces en las que puede haber worktrees: primero la de ahora, y detrás aquellas en las
    /// que se han hecho otros. El usuario la puede cambiar, y los que había siguen en la suya.
    pub(crate) fn trees_roots(&self) -> Vec<PathBuf> {
        let mut roots = vec![self.trees_root()];
        for root in self.registry().roots() {
            if !roots.contains(root) {
                roots.push(root.clone());
            }
        }
        roots
    }

    /// La raíz de los worktrees, ahora.
    pub(crate) fn trees_root(&self) -> PathBuf {
        let settings = self.settings();
        let chosen = settings.settings.worktrees.root.as_ref();
        chosen.map_or_else(
            || self.config.worktrees_root.clone(),
            |root| root.as_path().to_owned(),
        )
    }

    /// Cambia algo, y hace lo que se deduzca de ello: enseñarlo, guardarlo y mirar git.
    pub(crate) fn change<R>(self: &Arc<Self>, change: impl FnOnce(&mut Registry) -> R) -> R {
        let (done, looks, questions, places) = {
            let mut registry = self.registry();
            let done = change(&mut registry);
            let (looks, places) = (registry.take_looks(), registry.take_list());
            let questions = registry.take_questions();
            let photo = registry.photo();
            // Con el registro cogido: si no, dos fotos podrían salir en otro orden.
            self.photo.send_if_modified(|old| {
                let is_new = **old != photo;
                if is_new {
                    *old = Arc::new(photo);
                }
                is_new
            });
            (done, looks, questions, places)
        };
        self.tick.send_replace(());
        for root in looks {
            self.runtime.spawn(Arc::clone(self).look(root));
        }
        for (session, folder) in questions {
            self.runtime
                .spawn(Arc::clone(self).resolve(session, folder));
        }
        if !places.is_empty() {
            self.runtime.spawn(Arc::clone(self).list(places));
        }
        done
    }

    /// Espera a que pase algo.
    pub(crate) async fn until(&self, has_happened: impl Fn(&Registry) -> bool) {
        let mut tick = self.tick.subscribe();
        loop {
            let is_done = has_happened(&self.registry());
            // El canal no se cierra: lo tiene `self`.
            if is_done || tick.changed().await.is_err() {
                return;
            }
        }
    }

    /// Guarda lo que haya cambiado, si ha cambiado algo. Van de uno en uno, y se guarda siempre
    /// lo último.
    pub(crate) async fn save(self: &Arc<Self>) -> Result<(), StoreError> {
        let mut disk = self.disk.lock().await;
        let saved = self.registry().saved();
        let saved = saved.filter(|saved| disk.owner.is_some() && *saved != disk.saved);
        let Some(saved) = saved else { return Ok(()) };
        let folder = self.config.folder.clone();
        let task = tokio::task::spawn_blocking(move || {
            let done = store::save(&folder, FILE, &saved);
            done.map(|()| saved)
        });
        let done = task.await.unwrap_or_else(|_| {
            Err(StoreError::NotSaved {
                path: self.config.folder.join(FILE),
                why: "ha fallado Termigod".to_owned(),
            })
        });
        let problem = done.as_ref().err().cloned();
        let done = done.map(|saved| disk.saved = saved);
        self.change(|registry| registry.set_problem(problem));
        done
    }

    /// Guarda cada cambio. Con un error lo vuelve a intentar, aunque no cambie nada más.
    async fn keep_saved(self: Arc<Self>) {
        let mut tick = self.tick.subscribe();
        loop {
            tick.borrow_and_update();
            if self.save().await.is_err() {
                sleep(RETRY).await;
            } else if tick.changed().await.is_err() {
                return;
            }
        }
    }

    /// Lee las sesiones y se queda con ellas en cuanto no las tenga otra app.
    async fn take_over(self: Arc<Self>) {
        let mut owner: Option<Owner> = None;
        loop {
            let folder = self.config.folder.clone();
            let kept = owner.take();
            let task = tokio::task::spawn_blocking(move || {
                // En este orden: la otra app puede guardar hasta que las suelta.
                let owner = kept.or_else(|| Owner::take(&folder));
                (owner, store::load::<Saved>(&folder, FILE))
            });
            let found = match task.await {
                Err(_) => None,
                Ok((None, found)) => {
                    self.change(|registry| match found {
                        Ok(saved) => {
                            registry.show(saved.unwrap_or_default(), &self.agents);
                            registry.set_problem(None);
                        }
                        Err(problem) => {
                            if registry.access() != Access::OtherApp {
                                registry.show(Saved::default(), &self.agents);
                            }
                            registry.set_problem(Some(problem));
                        }
                    });
                    None
                }
                // Puede ser uno bueno, y guardar encima lo perdería.
                Ok((Some(mine), Err(problem @ StoreError::Unreadable { .. }))) => {
                    owner = Some(mine);
                    self.change(|registry| registry.set_problem(Some(problem)));
                    None
                }
                Ok((Some(mine), Ok(saved))) => Some((mine, saved, None)),
                // Se aparta al guardar encima, y eso no pasa hasta que haya algo que guardar.
                Ok((Some(mine), Err(problem))) => Some((mine, None, Some(problem))),
            };
            if let Some((mine, saved, problem)) = found {
                return self.own(mine, saved.unwrap_or_default(), problem).await;
            }
            if self.registry().is_closing() {
                if let Some(owner) = owner {
                    owner.release();
                }
                return;
            }
            let is_soon = self.started.elapsed() < OTHER_APP_PATIENCE;
            sleep(if is_soon { RETRY_SOON } else { RETRY }).await;
        }
    }

    async fn own(self: Arc<Self>, owner: Owner, saved: Saved, problem: Option<StoreError>) {
        let mut disk = self.disk.lock().await;
        disk.saved = saved.clone();
        let is_ours = self.change(|registry| {
            // Si se está cerrando, quien la cierra ya no va a esperar a esto.
            let is_ours = !registry.is_closing();
            if is_ours {
                registry.set_problem(problem);
                registry.own(saved, &self.agents);
            }
            is_ours
        });
        if !is_ours {
            return owner.release();
        }
        disk.owner = Some(owner);
        drop(disk);
        self.runtime.spawn(Arc::clone(&self).keep_saved());
    }

    async fn restore(self: Arc<Self>) {
        let deadline = self.started + OTHER_APP_PATIENCE;
        let own = self.until(|registry| registry.access() == Access::Own || registry.is_closing());
        if timeout_at(deadline, own).await.is_err() {
            // Al archivo que no se deja leer sí se le espera: no lo tiene nadie más.
            self.until(|registry| registry.access() != Access::Loading || registry.is_closing())
                .await;
        }
        // Si son de otra app, o se está cerrando esta, no da ninguna.
        let now = self.outside.now();
        let sessions = self.change(|registry| registry.begin_restore(now));
        if sessions.is_empty() {
            return;
        }
        // Que se ha intentado está en el disco antes de que nazca la primera: siempre se guarda
        // justo antes de abrir un terminal.
        for session in sessions {
            let Some(cut) = self.registry().begin_queued(session) else {
                continue;
            };
            let resume = Arc::clone(&self).resume(session, Resume::Previous, cut);
            // Pasado el plazo se sigue sin cortarla: puede tardar en decir su versión.
            let _ = timeout(STUCK, self.runtime.spawn(resume)).await;
        }
        let shared = Arc::clone(&self);
        self.runtime.spawn(async move {
            sleep(SURVIVED).await;
            shared.change(Registry::has_survived);
        });
    }

    async fn close_all(self: Arc<Self>) {
        loop {
            let open = self.change(Registry::take_open);
            if open.is_empty() && self.registry().is_quiet() {
                break;
            }
            for session in open {
                self.runtime
                    .spawn(Arc::clone(&self).close_if(session, true));
            }
            // Lo que se estaba lanzando puede acabar con otro terminal que cerrar.
            self.until(Registry::is_quiet).await;
        }
        self.change(Registry::has_survived);
        // Si no se puede, queda lo último que sí se pudo.
        let _ = self.save().await;
        if let Some(owner) = self.disk.lock().await.owner.take() {
            owner.release();
        }
    }

    async fn find_agents(self: Arc<Self>) -> Vec<FoundAgent> {
        // Uno que haya dentro de un repositorio no es el del usuario, y preguntarle la versión
        // es ejecutarlo.
        let without = self.registry().projects();
        let mut searches = Vec::new();
        for agent in &self.agents {
            let id = agent.descriptor().id.clone();
            let search = self.search(&id, PathBuf::new(), without.clone());
            let agent = agent.descriptor().clone();
            let shared = Arc::clone(&self);
            searches.push(self.runtime.spawn(async move {
                let permit = permit(&shared.quotas.launch).await?;
                let found = blocking(permit, move || Ok(search?.detect(&[]))).await?;
                Ok::<_, Error>(FoundAgent { agent, found })
            }));
        }
        let mut found = Vec::new();
        for search in searches {
            found.extend(search.await.ok().and_then(Result::ok));
        }
        found
    }

    async fn look_at(self: Arc<Self>, folder: PathBuf) -> Result<FolderInfo> {
        let (outside, settings) = (Arc::clone(&self.outside), self.settings());
        let permit = permit(&self.quotas.launch).await?;
        blocking(permit, move || {
            check_folder(&folder)?;
            let looked = outside.repository(&folder).and_then(|found| {
                let Some(found) = found else {
                    return Ok((None, Vec::new()));
                };
                let branches = outside.branches(&found.root)?;
                Ok((Some(found), branches))
            });
            // Con un error no hay worktree que ofrecer, pero en la carpeta se puede trabajar.
            let ((repository, branches), problem) = match looked {
                Ok(looked) => (looked, None),
                Err(problem) => ((None, Vec::new()), Some(problem)),
            };
            let prepare = &settings.settings.worktrees.prepare;
            let prepare = repository
                .as_ref()
                .and_then(|found| prepare.for_repository(&found.main).map(str::to_owned));
            Ok(FolderInfo {
                repository,
                branches,
                prepare,
                problem,
            })
        })
        .await
    }

    /// Lo que hay que saber para buscar un agente, con lo que digan los ajustes ahora.
    pub(crate) fn search(
        &self,
        agent: &tg_agent::AgentId,
        folder: PathBuf,
        without: Vec<PathBuf>,
    ) -> Result<crate::launch::Search> {
        let found = find_agent(&self.agents, agent);
        let settings = self.settings();
        let chosen = settings.settings.agents.get(agent.as_str()).program.clone();
        Ok(crate::launch::Search {
            outside: Arc::clone(&self.outside),
            agent: found.ok_or_else(|| Error::UnknownAgent(agent.clone()))?,
            chosen: chosen.map(|program| program.as_path().to_owned()),
            folder,
            without,
        })
    }
}
