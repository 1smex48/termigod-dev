//! Qué es un agente para Termigod, sin nada de ninguno en concreto.
//!
//! - [`AgentAdapter`]: lo que sabe hacer quien conoce a un agente: decir cómo se
//!   llama ([`AgentDescriptor`]), qué admite ([`AgentCaps`]), si está instalado
//!   ([`Installation`]) y **qué hay que lanzar** ([`LaunchPlan`]). No lanza nada:
//!   eso es del gestor de sesiones.
//! - [`StatusTracker`]: en qué está una sesión, por lo que cuenta su agente con OSC 7501.
//!
//! Aquí no hay procesos, ni hilos, ni reloj, ni disco. Lo que un adaptador necesita
//! preguntarle a la máquina se lo da quien lo llama ([`Machine`]), y todo lo demás
//! son datos que entran y salen: así se prueba sin lanzar ningún programa.
//!
//! La forma del trait la fija la nota `docs/decisions/0015-tg-agent.md`, y
//! cambiarla pide otra.
//!
//! De lo que escribe un agente solo se guardan los identificadores de sus registros de
//! estado, mientras dura. Lo que puede llevar una clave de API, que son el entorno y los
//! argumentos, no sale en ningún `Debug`.

#![warn(missing_docs)]

mod adapter;
mod detect;
mod env;
mod ids;
mod plan;
mod status;

pub use adapter::{AgentAdapter, AgentCaps, AgentDescriptor, AuthPolicy};
pub use detect::{AgentVersion, DetectError, Installation, Machine, VersionCheck};
pub use env::{EnvChanges, EnvVars};
pub use ids::{AgentId, ConversationId, InvalidId};
pub use plan::{
    ClosePolicy, ExitRequest, ExitStep, LaunchPlan, Opening, PlanRequest, Previous, Start,
    TerminalPlan,
};
pub use status::{ProcessExit, StatusTracker};
