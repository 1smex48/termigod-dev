//! Buscar un agente, lanzarlo, seguirlo hasta que acaba y cerrar su terminal.

use std::ffi::OsString;
use std::fs;
use std::future::pending;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use tg_agent::{
    AgentAdapter, DetectError, ExitRequest, ExitStep, Installation, LaunchPlan, Opening,
    PlanRequest, Previous, ProcessExit, Start, StatusTracker, TerminalPlan,
};
use tg_term::{ProgramExit, TermUpdate, Updates};
use tg_types::{SessionId, TerminalId};
use tg_vt::{ProgramStatus, TermEvent};
use tg_worktree::{InUse, WorktreeId};
use tokio::time::{Instant, sleep, timeout, timeout_at};

use crate::cut::{Cut, unless};
use crate::manager::{Shared, blocking, permit};
use crate::record::Launched;
use crate::registry::{Run, ToClose, check_path, root_of};
use crate::{Error, Launch, Outside, Repository, Result, Resume, Terminals};

/// Lo que se espera a lo último que escribió un agente que ya ha acabado. Hace falta un plazo:
/// si algo suyo sigue pegado al terminal, el final de la salida no llega.
const LAST_WORDS: Duration = Duration::from_secs(1);

/// Un agente que dura menos que esto no ha llegado a arrancar. Es también lo que se espera antes
/// de apuntar que uno ha acabado solo.
pub(crate) const SHORT: Duration = Duration::from_secs(5);

/// Lo que hay que saber para buscar el agente de una sesión. **Todo bloquea**: va en otro hilo.
pub(crate) struct Search {
    pub(crate) outside: Arc<dyn Outside>,
    pub(crate) agent: Arc<dyn AgentAdapter>,
    /// El programa que haya puesto el usuario en sus ajustes.
    pub(crate) chosen: Option<PathBuf>,
    /// La carpeta de la sesión.
    pub(crate) folder: PathBuf,
    /// Donde no se busca: un repositorio puede traer su propio `claude`.
    pub(crate) without: Vec<PathBuf>,
}

/// Lo que se ha encontrado, listo para lanzarlo.
pub(crate) struct Found {
    pub(crate) installation: Installation,
    pub(crate) in_use: Option<InUse>,
}

/// Comprueba que una carpeta está, y que se puede guardar.
pub(crate) fn check_folder(folder: &Path) -> Result<()> {
    check_path(folder)?;
    let is_there = folder.is_dir();
    is_there
        .then_some(())
        .ok_or_else(|| Error::NoFolder(folder.to_owned()))
}

/// Una carpeta que está, escrita siempre igual: sin enlaces, nombres cortos ni otras mayúsculas,
/// que es como la dice git. Así se sabe cuándo dos sesiones trabajan en la misma, y el agente,
/// que busca sus conversaciones por la ruta, las encuentra.
///
/// Se queda como estaba si así no se podría guardar y, en Windows, si es de red: `cmd` no trabaja
/// en `\\servidor\carpeta`, y sí en una unidad `Z:` que lleve a ella.
pub(crate) fn real(folder: PathBuf) -> PathBuf {
    let real = fs::canonicalize(&folder).ok();
    real.and_then(plain).unwrap_or(folder)
}

/// Sin el prefijo que le pone Windows al quitarle los enlaces, si así se puede guardar.
pub(crate) fn plain(real: PathBuf) -> Option<PathBuf> {
    let short = real.to_str().and_then(|path| path.strip_prefix(r"\\?\"));
    // Una de red se queda en `UNC\servidor\carpeta`, que no es una ruta completa.
    let real = short.map_or_else(|| real.clone(), PathBuf::from);
    check_path(&real).is_ok().then_some(real)
}

impl Search {
    /// El repositorio de la carpeta, que tiene que estar.
    pub(crate) fn repository(&self) -> Result<Option<Repository>> {
        check_folder(&self.folder)?;
        Ok(self.outside.repository(&self.folder)?)
    }

    pub(crate) fn detect(&self, more: &[PathBuf]) -> Result<Installation, DetectError> {
        let without = [&self.without[..], more].concat();
        let machine = self.outside.machine(&without);
        self.agent.detect(&*machine, self.chosen.as_deref())
    }

    /// Busca el agente, sin contar los que haya en ese repositorio.
    pub(crate) fn agent(&self, repository: Option<&Repository>) -> Result<Installation> {
        let repository = repository.map(|found| [found.root.clone(), found.main.clone()]);
        let mut without = vec![self.folder.clone()];
        without.extend(repository.into_iter().flatten());
        // Si git no se fía de él, o no hay git, no dice cuál es, y es cuando más importa.
        let around = self.folder.ancestors();
        let around = around.filter(|folder| folder.join(".git").exists());
        without.extend(around.map(Path::to_owned));
        let name = || self.agent.descriptor().name.clone();
        self.detect(&without)
            .map_err(|why| Error::Agent(name(), why))
    }

    /// Lo que hace falta para lanzarlo en una carpeta que ya está, y lo que ha dicho git de ella.
    /// Sin git también se puede trabajar, así que un error suyo no impide nada, pero no se calla:
    /// no es lo mismo que no estar en un repositorio. `roots`, las de los worktrees.
    pub(crate) fn run(self, roots: &[PathBuf]) -> Result<(Result<Option<Repository>>, Found)> {
        check_folder(&self.folder)?;
        let said = self.outside.repository(&self.folder);
        let repository = said.as_ref().ok().and_then(Option::as_ref);
        let in_use = match repository {
            Some(repository) => self.take(repository, roots)?,
            None => None,
        };
        let installation = self.agent(repository)?;
        let found = Found {
            installation,
            in_use,
        };
        Ok((said.map_err(Error::Git), found))
    }

    /// Apunta que se usa la carpeta, si es un worktree de Termigod: también si la eligió el
    /// usuario, porque puede ser el de otra sesión.
    fn take(&self, repository: &Repository, roots: &[PathBuf]) -> Result<Option<InUse>> {
        let root = root_of(roots, &repository.root);
        let Ok(trees) = self.outside.worktrees(root) else {
            return Ok(None);
        };
        let id = WorktreeId {
            repo: repository.main.clone(),
            path: repository.root.clone(),
        };
        match trees.take(&id) {
            Ok(in_use) => Ok(Some(in_use)),
            Err(why @ (tg_worktree::Error::InUse(_) | tg_worktree::Error::Broken(_))) => {
                Err(why.into())
            }
            // No es uno de los suyos, y entonces la app tampoco lo quita.
            Err(_) => Ok(None),
        }
    }
}

impl<T: Terminals> Shared<T> {
    /// Vuelve a lanzar el agente de una sesión, que ya está en `Starting`.
    pub(crate) async fn resume(
        self: Arc<Self>,
        id: SessionId,
        what: Resume,
        cut: Arc<Cut>,
    ) -> Result<()> {
        let done = self.try_resume(id, what, &cut).await;
        if let Err(why) = &done {
            let now = self.outside.now();
            self.change(|registry| registry.fail_job(id, why, now));
        }
        done
    }

    async fn try_resume(self: &Arc<Self>, id: SessionId, what: Resume, cut: &Cut) -> Result<()> {
        let to = self.registry().to_launch(id).ok_or(Error::NoSession(id))?;
        let roots = self.trees_roots();
        let search = self.search(&to.agent.descriptor().id, to.folder, roots.clone())?;
        let looked = async {
            let permit = permit(&self.quotas.launch).await?;
            blocking(permit, move || search.run(&roots)).await
        };
        let (repository, found) = cut.or(looked).await?;
        self.change(|registry| registry.answer(id, repository));
        self.launch(id, what, found, cut).await
    }

    /// Lanza el agente de una sesión. Si no llega a nacer, lo que se guarda de ella queda como
    /// estaba.
    pub(crate) async fn launch(
        self: &Arc<Self>,
        id: SessionId,
        what: Resume,
        found: Found,
        cut: &Cut,
    ) -> Result<()> {
        let to = self.registry().to_launch(id).ok_or(Error::NoSession(id))?;
        let before = to.before;
        let previous = Previous {
            conversation: before.conversation.as_ref(),
            own_folder: to.is_own_folder,
            worked: before.worked,
        };
        let settings = self.settings();
        let args = &settings.settings.agents;
        let args = &args.get(to.agent.descriptor().id.as_str()).args;
        let args: Vec<OsString> = args.iter().map(Into::into).collect();
        let LaunchPlan::Terminal(plan) = to.agent.plan(&PlanRequest {
            installation: &found.installation,
            cwd: &to.folder,
            start: match what {
                Resume::Previous => Start::Resume(previous),
                Resume::New => Start::New,
            },
            env: self.outside.env(),
            extra_args: &args,
            random: self.outside.random(),
        });
        let is_resumed = plan.opening == Opening::Resumed;
        let launched = Launched {
            conversation: plan.conversation.clone(),
            // Si es otra, todavía no ha trabajado: si la app muere aquí, no se busca una
            // conversación que no existe, ni se vuelve a la que el usuario ha dejado.
            worked: if is_resumed {
                before.worked
            } else {
                Some(false)
            },
            running: true,
        };
        self.change(|registry| registry.begin_launch(id, launched));
        let (terminal, updates) = match self.open(id, &plan, cut).await {
            Ok(opened) => opened,
            Err(why) => {
                self.change(|registry| registry.undo_launch(id));
                return Err(why);
            }
        };

        let caps = to.agent.capabilities();
        let run = Run {
            terminal,
            // Uno nuevo, que es lo mismo que `process_started`.
            tracker: StatusTracker::new(),
            exit: plan.exit,
            in_use: found.in_use,
            resumed: is_resumed.then_some(before.worked),
            has_other_way: is_resumed
                && to.is_own_folder
                && caps.resumes_by_id
                && plan.conversation.is_some(),
            has_exited: false,
            output_ended: false,
        };
        let what = (plan.opening, found.installation.version);
        let now = self.outside.now();
        let is_stopped = self.change(|registry| registry.started(id, run, what, now));
        self.runtime
            .spawn(Arc::clone(self).follow((id, terminal), updates));
        if is_stopped {
            self.close_terminal(id).await;
            self.change(|registry| registry.undo_launch(id));
            return Err(Error::Cancelled);
        }
        Ok(())
    }

    async fn open(
        self: &Arc<Self>,
        id: SessionId,
        plan: &TerminalPlan,
        cut: &Cut,
    ) -> Result<(TerminalId, T::Updates)> {
        cut.check()?;
        // Si no se puede guardar se sigue: se reintenta solo, y se dice.
        let _ = self.save().await;
        cut.check()?;
        // El de antes se deja abierto hasta aquí, por si algo de lo anterior falla: es donde está
        // lo último que dijo el agente. Pero nunca hay dos en la misma conversación.
        self.close_terminal(id).await;
        cut.check()?;
        let launch = Launch {
            program: plan.program.clone(),
            args: plan.args.clone(),
            cwd: plan.cwd.clone(),
            env: plan.env.apply(self.outside.env()),
            on_close: plan.on_close,
        };
        // Desde aquí no se corta: sin la respuesta no se sabría si el agente ha nacido.
        Ok(self.terminals.open(launch).await?)
    }

    /// Lleva lo que cuenta un agente, hasta que se cierra su terminal.
    async fn follow(self: Arc<Self>, it: (SessionId, TerminalId), mut updates: T::Updates) {
        let born = Instant::now();
        let mut exit = None;
        let mut output_ended = false;
        // Hasta cuándo se espera a lo último, desde que ha acabado y mientras no se ha dicho.
        let mut deadline = None;
        let mut is_told = false;
        loop {
            let next = match deadline.filter(|_| !is_told) {
                Some(deadline) => timeout_at(deadline, updates.next()).await,
                None => Ok(updates.next().await),
            };
            let is_late = next.is_err();
            let update = match next {
                Ok(Some(update)) => update,
                // No debería acabar sin decirlo, pero entonces tampoco hay nada que seguir.
                Ok(None) => TermUpdate {
                    ended: true,
                    ..TermUpdate::default()
                },
                Err(_) => TermUpdate::default(),
            };
            let now = self.outside.now();
            let is_last = update.ended;
            exit = exit.or(update.exit);
            output_ended |= update.output_ended;
            // Primero lo que ha contado y después que ha acabado: al revés no contaría. Lo que no
            // es del estado, como un aviso o la carpeta, se tira aquí.
            let is_status = |event| match event {
                TermEvent::ProgramStatus(status) => Some(status),
                _ => None,
            };
            let said: Vec<ProgramStatus> =
                update.events.into_iter().filter_map(is_status).collect();
            if !said.is_empty() || exit.is_some() || update.failure.is_some() {
                self.change(|registry| {
                    for status in &said {
                        registry.report(it, status, now);
                    }
                    registry.saw_end(it, exit.is_some(), output_ended);
                    if let Some(why) = update.failure {
                        registry.terminal_failed(it, why, now);
                    }
                });
            }
            if exit.is_some() {
                deadline.get_or_insert_with(|| Instant::now() + LAST_WORDS);
            }
            let has_said_all = exit.is_some() && (output_ended || is_late);
            if !is_told && (has_said_all || is_last) {
                is_told = true;
                self.ended(it, exit, born.elapsed() < SHORT);
            }
            if is_last {
                let (id, terminal) = it;
                return self.change(|registry| registry.terminal_gone(id, terminal));
            }
        }
    }

    fn ended(
        self: &Arc<Self>,
        it: (SessionId, TerminalId),
        exit: Option<ProgramExit>,
        short: bool,
    ) {
        let exit = match exit {
            Some(ProgramExit::Code(code)) => ProcessExit::Code(code),
            Some(ProgramExit::Signal(signal)) => ProcessExit::Signal(signal),
            Some(ProgramExit::Unknown) | None => ProcessExit::Unknown,
        };
        let now = self.outside.now();
        if self.change(|registry| registry.ended(it, exit, short, now)) {
            let shared = Arc::clone(self);
            self.runtime.spawn(async move {
                sleep(SHORT).await;
                shared.change(|registry| registry.ended_long_ago(it.0, it.1));
            });
        }
    }

    /// Acaba de parar o de archivar una, que ya está apuntada como ocupada si había algo que
    /// cerrar.
    pub(crate) async fn close_if(self: Arc<Self>, id: SessionId, is_open: bool) -> Result<()> {
        if is_open {
            let close = self.registry().to_close(id);
            if let Some(ToClose { terminal, exit }) = close
                && let Some(exit) = exit
            {
                self.ask_to_exit((id, terminal), &exit).await;
            }
            self.close_terminal(id).await;
            self.change(|registry| registry.end_busy(id));
        }
        Ok(())
    }

    /// Da los pasos con los que se sale del agente, y los deja en cuanto ha salido o se acaba el
    /// plazo.
    async fn ask_to_exit(&self, (id, terminal): (SessionId, TerminalId), exit: &ExitRequest) {
        let has_exited = self.until(|registry| registry.has_exited(id, terminal));
        let ask = async {
            for step in &exit.steps {
                match step {
                    // Si no se puede, ya se le matará.
                    ExitStep::Press(key) => {
                        let _ = self.terminals.press(terminal, key.clone()).await;
                    }
                    ExitStep::Wait(time) => sleep(*time).await,
                }
            }
            pending::<()>().await
        };
        let _ = timeout(exit.deadline, unless(has_exited, ask)).await;
    }

    /// Cierra el terminal de una sesión, si está abierto, y espera a que no quede nada de lo que
    /// se lanzó en él.
    pub(crate) async fn close_terminal(self: &Arc<Self>, id: SessionId) {
        let close = self.registry().to_close(id);
        let Some(ToClose { terminal, .. }) = close else {
            return;
        };
        if let Err(error) = self.terminals.close(terminal).await {
            let now = self.outside.now();
            self.change(|registry| {
                registry.terminal_failed((id, terminal), error.detail().to_owned(), now);
                // Quien lo abrió ya no sabe de él, y no va a contar cómo acaba. Con otro error
                // sigue cerrándose, y queda algo vivo hasta que lo diga.
                if error.is_closed() {
                    registry.terminal_gone(id, terminal);
                }
            });
        }
        self.until(|registry| !registry.has_terminal(id, terminal))
            .await;
    }
}
