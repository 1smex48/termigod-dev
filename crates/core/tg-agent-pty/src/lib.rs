//! Los agentes que corren en un terminal, sin modificar: Claude Code, Codex y opencode.
//!
//! - [`agents`] da los tres. Lo que cambia de uno a otro está en su definición, un archivo
//!   TOML de `agents/`: cómo se llama su programa, qué contesta a `--version`, con qué
//!   argumentos empieza y sigue una conversación, qué variables se le quitan, cómo se sale
//!   de él y cómo se le dan los comentarios de una revisión. De dónde sale cada dato está
//!   dicho allí.
//! - [`LocalMachine`] es la [`Machine`](tg_agent::Machine) de verdad: busca en el `PATH`, y
//!   le pregunta a un programa su versión.
//!
//! ```no_run
//! use tg_agent::{AgentAdapter, EnvVars};
//! use tg_agent_pty::{LocalMachine, agents};
//!
//! let machine = LocalMachine::new(EnvVars::new(std::env::vars_os().collect()));
//! for agent in agents()? {
//!     println!("{}: {:?}", agent.descriptor().name, agent.detect(&machine, None));
//! }
//! # Ok::<_, tg_agent_pty::DefinitionError>(())
//! ```
//!
//! # Lo que cuida
//!
//! - **De un agente solo se miran su programa y su versión.** Ni su configuración, ni sus
//!   credenciales, ni sus conversaciones.
//! - **No le cambia los permisos.** Ningún argumento de los que pone Termigod los toca, y
//!   los que ponga el usuario van detrás, tal cual.
//! - **Aquí no se lanza ninguna sesión**: [`plan`](tg_agent::AgentAdapter::plan) dice qué
//!   hay que lanzar, y lo hace otro.
//!
//! Lo decidido está en la nota `docs/decisions/0015-tg-agent.md`, «Decisiones (2026-12-26),
//! paquete P35».

#![warn(missing_docs)]

mod adapter;
mod definition;
mod machine;

pub use adapter::{PtyAgent, agents};
pub use definition::DefinitionError;
pub use machine::LocalMachine;
