//! En qué está una sesión, por lo que cuenta su agente.

use std::mem;

use tg_types::{SessionState, WaitReason};
use tg_vt::{ProgramState, ProgramStatus, StatusKind};

/// Lo que puede medir el identificador de un registro, en bytes. Es el tope de la
/// especificación. Que esté bien escrito ya lo mira el núcleo de terminal; el largo
/// se mira aquí otra vez para que lo que ocupa esto tenga un tope suyo.
const MAX_ID_BYTES: usize = 128;

/// Lleva la cuenta de lo que cuenta un agente y dice en qué está su sesión.
///
/// Entran sus informes de OSC 7501 ([`report`](Self::report)), el principio y el
/// final de su proceso, y si el usuario la está mirando. Salen el estado que se
/// enseña ([`state`](Self::state)) y, aparte, si algo suyo sigue trabajando
/// ([`is_anything_working`](Self::is_anything_working)). No hay nada más: ni la
/// campana, ni el título, ni un aviso, ni la pantalla cambian el estado.
///
/// No mira el reloj ni lanza nada, y de lo que escribe el agente solo guarda los
/// identificadores de sus registros. Vale para una sesión, también cuando se reanuda.
///
/// # Qué estado sale
///
/// Lo primero de esta lista que se cumpla:
///
/// 1. El proceso ha acabado: terminada, con su código.
/// 2. Algún registro está bloqueado: necesita respuesta.
/// 3. El turno está en marcha: trabajando. Del turno habla **la raíz**, que es el
///    registro sin identificador; los hijos, solo si la raíz no ha contado nada.
/// 4. Algo ha acabado y el usuario no lo ha visto: lista para revisar.
/// 5. No queda ningún registro: sin estado.
/// 6. Si no: inactiva.
///
/// «Algo ha acabado» es un registro que dice que ha terminado o que ha fallado, o un
/// turno que estaba en marcha y ya no lo está, aunque el agente solo diga que está en
/// reposo. Lo que hay que ver no se pierde porque el agente cambie después de
/// registro o lo borre: se quita cuando el usuario mira, o cuando empieza otro turno.
///
/// Acabó con un error si lo dice la raíz, o si ella no ha dicho cómo acabó y ha fallado
/// algún hijo. De cada hijo vale lo último que dijo al acabar: el que falla, lo reintenta
/// y acaba bien no ha fallado.
///
/// ```
/// use tg_agent::StatusTracker;
/// use tg_types::SessionState;
/// use tg_vt::{ProgramState, ProgramStatus};
///
/// let says = |state| ProgramStatus {
///     state,
///     kind: None,
///     progress: None,
///     id: String::new(),
///     app: "codex".to_owned(),
///     title: String::new(),
///     message: String::new(),
/// };
/// let mut session = StatusTracker::new();
/// assert_eq!(session.state(), SessionState::Unknown);
/// session.report(&says(ProgramState::Working));
/// assert_eq!(session.state(), SessionState::Working);
/// session.report(&says(ProgramState::Done));
/// assert_eq!(session.state(), SessionState::ReadyForReview { failed: false });
/// session.set_watched(true);
/// assert_eq!(session.state(), SessionState::Idle);
/// ```
#[derive(Debug, Clone, Default)]
pub struct StatusTracker {
    /// El registro del propio agente.
    root: Option<Doing>,
    /// Los demás, del que hace más que no cuenta nada al último.
    children: Vec<Child>,
    /// Si el turno ha trabajado y todavía no se ha parado.
    turn_open: bool,
    /// Que la raíz dijo que había acabado y el usuario no lo ha visto, aunque ella ya no
    /// lo diga. Dentro, si fue con un error.
    root_unseen: Option<bool>,
    /// Lo mismo, de lo que no lo dijo la raíz ni lo tiene apuntado ningún hijo: los que
    /// ya no están, y un turno que se paró.
    left_unseen: Option<bool>,
    watched: bool,
    /// `None` mientras no ha contado nada.
    has_worked: Option<bool>,
    /// Si ha acabado el proceso, y con qué código.
    ended: Option<Option<i32>>,
}

/// Cómo acabó el proceso de un agente.
///
/// Es lo mismo que cuenta `tg_term::ProgramExit`, que aquí no se conoce: este crate no
/// depende de quien lanza procesos.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProcessExit {
    /// Salió con este código.
    Code(i32),
    /// Lo mató esta señal. Solo en Linux y macOS.
    Signal(i32),
    /// Ha acabado, y no se sabe cómo.
    Unknown,
}

impl ProcessExit {
    /// El código que lleva [`SessionState::Ended`]: el de una señal es 128 más su
    /// número, como en los shells, para que un agente que se cae no parezca uno que
    /// salió bien.
    fn code(self) -> Option<i32> {
        match self {
            Self::Code(code) => Some(code),
            Self::Signal(signal) => Some(signal.saturating_add(128)),
            Self::Unknown => None,
        }
    }
}

/// Lo último que dijo un registro.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Doing {
    Idle,
    Working,
    Blocked(Option<WaitReason>),
    Finished { failed: bool },
}

/// Un registro que no es la raíz.
#[derive(Debug, Clone)]
struct Child {
    id: String,
    doing: Doing,
    /// Que acabó y el usuario no lo ha visto, haga lo que haga ahora. Dentro, si fue con
    /// un error, y solo de la última vez que acabó.
    unseen: Option<bool>,
}

impl StatusTracker {
    /// Cuántos registros se guardan como mucho, contando la raíz. Es el tope de la
    /// especificación: al pasarse se olvida el que hace más que no cuenta nada, y
    /// nunca la raíz.
    pub const MAX_RECORDS: usize = 256;

    /// Una sesión que acaba de arrancar y no ha contado nada.
    pub fn new() -> Self {
        Self::default()
    }

    /// El agente ha mandado un informe.
    ///
    /// Sustituye entero al anterior del mismo registro. Uno que llega con el proceso
    /// ya acabado se ignora: lo último que escribe un programa puede llegar después
    /// de su final.
    pub fn report(&mut self, status: &ProgramStatus) {
        let id = status.id.as_str();
        if self.ended.is_some() || id.len() > MAX_ID_BYTES {
            return;
        }
        match status.state {
            ProgramState::Clear => self.clear(id),
            ProgramState::Idle => self.put(id, Doing::Idle),
            ProgramState::Working => self.put(id, Doing::Working),
            ProgramState::Blocked => {
                let reason = status.kind.map(|kind| match kind {
                    StatusKind::Permission => WaitReason::Permission,
                    StatusKind::Question => WaitReason::Question,
                    StatusKind::Auth => WaitReason::Auth,
                });
                self.put(id, Doing::Blocked(reason));
            }
            ProgramState::Done => self.put(id, Doing::Finished { failed: false }),
            ProgramState::Error => self.put(id, Doing::Finished { failed: true }),
        }
        self.follow_turn();
    }

    /// El usuario se ha puesto a mirar la sesión, o ha dejado de hacerlo.
    ///
    /// Mirarla es tener su panel a la vista con la ventana delante. Mientras dura, lo
    /// que acabe ya está visto. Por eso da igual si esto llega antes o después que el
    /// informe de que ha acabado: mirando, sale inactiva en los dos órdenes.
    pub fn set_watched(&mut self, watched: bool) {
        self.watched = watched;
        if watched {
            self.mark_seen();
        }
    }

    /// El usuario da por vista la sesión, sin quedarse mirándola. Vale para lo que
    /// haya acabado hasta ahora, y no para lo que acabe después.
    pub fn mark_seen(&mut self) {
        self.root_unseen = None;
        self.left_unseen = None;
        for child in &mut self.children {
            child.unseen = None;
        }
    }

    /// El proceso del agente ha acabado. Lo que contaba se olvida, y si llega otro
    /// final vale el primero.
    pub fn process_ended(&mut self, exit: ProcessExit) {
        if self.ended.is_none() {
            *self = Self {
                watched: self.watched,
                has_worked: self.has_worked,
                ended: Some(exit.code()),
                ..Self::default()
            };
        }
    }

    /// El agente ha vuelto a arrancar, en esta misma sesión.
    ///
    /// Es como empezar de cero, menos si el usuario la está mirando: quien la reanuda
    /// suele quedarse delante, y nadie va a avisar otra vez de que mira.
    pub fn process_started(&mut self) {
        *self = Self {
            watched: self.watched,
            ..Self::default()
        };
    }

    /// En qué está la sesión.
    pub fn state(&self) -> SessionState {
        if let Some(exit_code) = self.ended {
            SessionState::Ended { exit_code }
        } else if let Some(reason) = self.waiting() {
            SessionState::NeedsAnswer { reason }
        } else if self.is_turn(|doing| doing == Doing::Working) {
            SessionState::Working
        } else if let Some(failed) = self.unseen() {
            SessionState::ReadyForReview { failed }
        } else if self.all().next().is_none() {
            SessionState::Unknown
        } else {
            SessionState::Idle
        }
    }

    /// Si algún registro está trabajando, sea la raíz o un hijo.
    ///
    /// No es lo mismo que [`SessionState::Working`]: una sesión que necesita respuesta
    /// o que está lista para revisar puede tener algo suyo escribiendo archivos. De
    /// esto, y no del estado, depende si se le pregunta a git por ellos y si se pide
    /// confirmación al cerrar. Con el proceso acabado, nunca.
    ///
    /// De un agente con más de [`MAX_RECORDS`](Self::MAX_RECORDS) registros a la vez
    /// puede no verse uno que lleve mucho sin contar nada.
    pub fn is_anything_working(&self) -> bool {
        self.all().any(|doing| doing == Doing::Working)
    }

    /// Si el agente ha llegado a trabajar en algo desde que arrancó, y por tanto hay
    /// una conversación que reanudar.
    ///
    /// `None` si no ha contado nada: **no es lo mismo que no haber trabajado**. De un
    /// agente que no cuenta su estado no se sabe nunca, y puede haber una conversación.
    ///
    /// Un fallo sin haber trabajado no cuenta, ni tampoco lo que haga un hijo con la
    /// raíz en reposo.
    pub fn has_worked(&self) -> Option<bool> {
        self.has_worked
    }

    /// Los registros que hay, la raíz incluida.
    fn all(&self) -> impl Iterator<Item = Doing> {
        let children = self.children.iter().map(|child| child.doing);
        children.chain(self.root)
    }

    /// Si lo que habla del turno está así: la raíz o, si no ha contado nada, algún
    /// hijo.
    fn is_turn(&self, is: impl Fn(Doing) -> bool) -> bool {
        match self.root {
            Some(root) => is(root),
            None => self.all().any(is),
        }
    }

    /// Qué se espera del usuario, si algo espera. Manda lo que diga la raíz; si no lo
    /// dice, lo que digan los hijos que esperan, si es lo mismo todos.
    fn waiting(&self) -> Option<Option<WaitReason>> {
        if let Some(Doing::Blocked(Some(reason))) = self.root {
            return Some(Some(reason));
        }
        let blocked = |child: &Child| match child.doing {
            Doing::Blocked(reason) => Some(reason),
            _ => None,
        };
        let children = self.children.iter().filter_map(blocked);
        let agreed = children.reduce(|one, other| if one == other { one } else { None });
        let root = matches!(self.root, Some(Doing::Blocked(_))).then_some(None);
        agreed.or(root)
    }

    /// Si hay algo que ha acabado sin que el usuario lo vea, si fue con un error. Manda
    /// lo que dijera la raíz; si no lo dijo, con que uno haya fallado basta.
    fn unseen(&self) -> Option<bool> {
        let children = self.children.iter().filter_map(|child| child.unseen);
        let others = children.chain(self.left_unseen);
        self.root_unseen
            .or_else(|| others.reduce(|one, other| one || other))
    }

    /// Si un registro que decía una cosa y ahora dice otra ha acabado sin que el usuario
    /// lo vea, si fue con un error. Repetir que ha acabado, y de la misma forma, no es
    /// otro resultado: si ya se había visto, visto está.
    fn ending(&self, before: Option<Doing>, now: Doing) -> Option<bool> {
        match now {
            Doing::Finished { failed } if !self.watched && before != Some(now) => Some(failed),
            _ => None,
        }
    }

    /// Apunta lo último que ha dicho un registro, en lugar de lo que dijera antes. Lo que
    /// hubiera que ver de él sigue, si no ha acabado otra vez.
    fn put(&mut self, id: &str, doing: Doing) {
        if id.is_empty() {
            let before = self.root.replace(doing);
            self.root_unseen = self.ending(before, doing).or(self.root_unseen);
            return;
        }
        let at = self.children.iter().position(|child| child.id == id);
        let old = at.map(|at| self.children.remove(at));
        // Uno de los sitios es de la raíz, aunque no haya contado nada.
        if self.children.len() + 1 == Self::MAX_RECORDS {
            let oldest = self.children.remove(0);
            self.leave(&oldest);
        }
        let ending = self.ending(old.as_ref().map(|old| old.doing), doing);
        self.children.push(Child {
            id: id.to_owned(),
            doing,
            unseen: ending.or(old.and_then(|old| old.unseen)),
        });
    }

    /// Un hijo deja de estar. Si había que verlo, sigue habiendo que verlo.
    fn leave(&mut self, gone: &Child) {
        if let Some(failed) = gone.unseen {
            self.left_unseen = Some(failed || self.left_unseen == Some(true));
        }
    }

    /// Borra un registro y los que cuelgan de él, o todos.
    fn clear(&mut self, id: &str) {
        let is_below = |key: &str| {
            let rest = key.strip_prefix(id);
            rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        };
        let children = mem::take(&mut self.children).into_iter();
        let (gone, kept): (Vec<_>, _) =
            children.partition(|child| id.is_empty() || is_below(&child.id));
        self.children = kept;
        for child in &gone {
            self.leave(child);
        }
        if id.is_empty() {
            // Quien lo borra todo, porque sale o porque se reinicia el terminal, no
            // dice que haya terminado lo que hacía: deja de saberse.
            self.root = None;
            self.turn_open = false;
        }
    }

    /// Mira si el turno ha empezado o se ha parado con lo último que se ha contado.
    fn follow_turn(&mut self) {
        if self.is_turn(|doing| doing == Doing::Working) {
            self.has_worked = Some(true);
            if !self.turn_open {
                // Lo que quedara por ver era de antes, y al acabar este habrá otra cosa.
                // Solo al empezar: lo que acabe durante el turno es suyo.
                self.turn_open = true;
                self.mark_seen();
            }
            return;
        }
        if self.is_turn(|doing| doing == Doing::Finished { failed: false }) {
            // El «trabajando» de antes puede haberse juntado con esto por el camino.
            self.has_worked = Some(true);
        }
        // Ya ha contado algo: si no ha trabajado, se sabe.
        self.has_worked.get_or_insert(false);
        let is_waiting = self.is_turn(|doing| matches!(doing, Doing::Blocked(_)));
        if self.turn_open && !is_waiting {
            self.turn_open = false;
            if !self.watched {
                self.left_unseen.get_or_insert(false);
            }
        }
    }

    #[cfg(test)]
    fn records(&self) -> usize {
        self.all().count()
    }
}

#[cfg(test)]
mod tests;
