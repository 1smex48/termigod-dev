//! Qué hay que lanzar para abrir una sesión.

use std::ffi::OsString;
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use tg_vt::KeyEvent;

use crate::{ConversationId, EnvChanges, EnvVars, Installation};

/// Lo que se le pide a un agente. No lleva `Debug`: dentro van el entorno y los
/// argumentos del usuario.
#[derive(Clone, Copy)]
pub struct PlanRequest<'a> {
    /// Lo que dio [`detect`](crate::AgentAdapter::detect).
    pub installation: &'a Installation,
    /// La carpeta de la sesión, con la ruta completa.
    pub cwd: &'a Path,
    /// Si empieza de cero o sigue donde estaba.
    pub start: Start<'a>,
    /// El entorno que tendría el programa sin los cambios del agente. Es para que
    /// el adaptador no pise lo que el usuario tenga puesto, no para que lo copie en
    /// ningún sitio.
    pub env: &'a EnvVars,
    /// Argumentos que el usuario haya puesto en sus ajustes para este agente. Van
    /// donde el agente los entienda, cada uno entero y sin mirarlos.
    pub extra_args: &'a [OsString],
    /// 128 bits al azar, distintos en cada petición. De aquí sale el identificador
    /// de una conversación nueva, si el agente deja elegirlo: así
    /// [`plan`](crate::AgentAdapter::plan) no saca nada al azar por su cuenta.
    pub random: u128,
}

/// Si una sesión empieza de cero o sigue donde estaba.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Start<'a> {
    /// De cero.
    New,
    /// Sigue la conversación que tenía.
    Resume(Previous<'a>),
}

/// Lo que se sabe de la conversación que tenía una sesión.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Previous<'a> {
    /// Su identificador, si se sabe. Puede no ser el último: el agente cambia de
    /// conversación si el usuario se lo pide.
    pub conversation: Option<&'a ConversationId>,
    /// Si la carpeta es solo de esta sesión, como cuando tiene su propio worktree.
    /// Entonces la última conversación de ahí es la suya. En una compartida puede
    /// ser la de otra.
    pub own_folder: bool,
    /// Si llegó a trabajar alguna vez, por lo que contó
    /// ([`StatusTracker::has_worked`](crate::StatusTracker::has_worked)).
    ///
    /// Solo con `Some(false)` no hay nada que reanudar, y se empieza de cero sin decir
    /// nada. **`None` es que no se sabe**, como con un agente que no cuenta su estado, y
    /// se trata igual que `Some(true)`: se intenta, y si no se puede se dice
    /// ([`Opening::NotResumed`]). Callarlo sería perder una conversación sin que el
    /// usuario se entere.
    pub worked: Option<bool>,
}

/// Qué hay que lanzar.
///
/// Un agente que no corra en un terminal, como uno por ACP (hito 6), será otra
/// variante de aquí, y no otro trait: quien lanza tendrá que decidir qué hace con
/// ella, porque sin eso no compila.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchPlan {
    /// Un programa en un terminal.
    Terminal(TerminalPlan),
}

/// Un programa en un terminal, con todo lo que cambia de un agente a otro.
///
/// Es una lista de argumentos y **nunca una línea de órdenes**: en ella hay cosas
/// que escribió el usuario. Su `Debug` no enseña los argumentos, solo cuántos son,
/// ni los valores del entorno: puede haber una clave en cualquiera de los dos.
#[derive(Clone, PartialEq, Eq)]
pub struct TerminalPlan {
    /// La ruta completa del programa.
    pub program: PathBuf,
    /// Sus argumentos, sin el nombre del programa. A cada uno le llega entero.
    pub args: Vec<OsString>,
    /// En qué carpeta se lanza.
    pub cwd: PathBuf,
    /// Qué cambia en su entorno.
    pub env: EnvChanges,
    /// Qué pasa con lo que haya lanzado, al cerrar su terminal.
    pub on_close: ClosePolicy,
    /// Cómo se le pide que salga antes de cerrar.
    pub exit: ExitRequest,
    /// Qué conversación abre.
    pub opening: Opening,
    /// El identificador que hay que guardar con la sesión, para reanudarla después.
    /// `None` si no se sabe.
    pub conversation: Option<ConversationId>,
}

impl fmt::Debug for TerminalPlan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TerminalPlan")
            .field("program", &self.program)
            .field("args", &format_args!("{} sin enseñar", self.args.len()))
            .field("cwd", &self.cwd)
            .field("env", &self.env)
            .field("on_close", &self.on_close)
            .field("exit", &self.exit)
            .field("opening", &self.opening)
            .field("conversation", &self.conversation)
            .finish()
    }
}

/// Qué conversación abre un plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Opening {
    /// Una nueva, y no se había pedido otra cosa, o no había ninguna que reanudar.
    New,
    /// La que tenía la sesión. Que siga existiendo lo dirá el agente al arrancar.
    Resumed,
    /// Se pidió la que tenía, y el agente no sabe reanudarla ahí: empieza otra.
    /// **Hay que decírselo al usuario.**
    NotResumed,
}

/// Qué pasa al cerrar un terminal con lo que se lanzó dentro.
///
/// Son los dos casos de `tg_pty::ClosePolicy`, repetidos: ese crate habla con el
/// sistema operativo, y depender de él por una palabra traería sus dependencias a
/// quien solo quiere saber en qué estado está una sesión. Quien lanza convierte uno
/// en otro, con un `match` que no compila si dejan de coincidir.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ClosePolicy {
    /// Se mata el árbol entero. Es lo de una sesión de agente.
    KillTree,
    /// Lo que se haya soltado del terminal sigue vivo.
    LeaveDetached,
}

/// Cómo se le pide a un programa que salga: lo que se hace, en orden, y cuánto se
/// espera. Si pasado el plazo sigue vivo, se cierra igual.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExitRequest {
    /// Los pasos. Se dejan de dar en cuanto el programa sale. Sin ninguno, se
    /// cierra sin pedírselo.
    pub steps: Vec<ExitStep>,
    /// Hasta cuándo se espera, contado desde el primer paso.
    pub deadline: Duration,
}

/// Un paso para salir de un programa.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExitStep {
    /// Una tecla. Se le manda como si la pulsara el usuario, codificada como el
    /// programa haya pedido: un Ctrl+C no es siempre el mismo byte.
    Press(KeyEvent),
    /// Esperar.
    Wait(Duration),
}
