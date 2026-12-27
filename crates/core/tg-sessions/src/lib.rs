//! El gestor de las sesiones de agentes: crearlas, cada una en su carpeta, guardarlas,
//! reanudarlas al volver a abrir la app, saber en qué están y cerrarlas.
//!
//! - [`SessionManager`]: lo que se le puede pedir. Cada petición da un futuro con cómo ha ido.
//! - [`Sessions`]: cómo están todas. No hay eventos sueltos: quien mira ([`Watch`]) recibe la
//!   foto entera cada vez que cambia algo que se vea, y quien lee tarde ve lo último.
//! - [`Terminals`] y [`Outside`]: lo que no hace él. El primero lo cumple `tg-core`, que es quien
//!   abre los terminales; el segundo es [`LocalOutside`], con git, los agentes instalados y el
//!   reloj de verdad.
//!
//! # Lo que cuida
//!
//! - **Nunca hay dos agentes en la misma conversación.** Al volver a lanzar uno se espera a que
//!   no quede nada del anterior, y de dos apps abiertas solo una lanza los agentes.
//! - **Nada queda sin dueño sin que se diga.** Una sesión se apunta antes de hacer su carpeta, y
//!   lo que hubiera a medias si la app muere sale en [`Sessions::leftovers`]. No se borra solo.
//! - **Ninguna carpeta se borra sin mirar qué se pierde**: siempre por
//!   [`tg_worktree::WorktreeProvider::remove`], también al deshacer una creación.
//! - **Nunca se abren los archivos de una carpeta mientras algo trabaje en ella**, ni aunque lo
//!   pida el usuario. La rama y el adelanto, que no los abren, sí se miran.
//! - **De un agente no se guarda nada de lo que escribe.** En el disco están el agente, la
//!   carpeta, la rama, el nombre que puso el usuario, el identificador de la conversación y si
//!   llegó a trabajar.
//! - **Nada se relanza solo** mientras la app está abierta, y al abrirla, solo lo que estaba en
//!   marcha.
//!
//! # Quien lo use
//!
//! Va dentro de un runtime de tokio, que pone los hilos: lo que tarda, como git, buscar un agente
//! o el disco, va a los de bloqueo, once a la vez como mucho haya las sesiones que haya.
//!
//! Lo decidido, con sus motivos, está en `docs/decisions/0016-tg-sessions.md`.

#![warn(missing_docs)]

mod api;
mod create;
mod cut;
mod error;
mod launch;
mod looks;
mod manager;
mod outside;
mod record;
mod registry;

#[cfg(test)]
mod tests;

pub use api::{
    Access, Can, Created, FolderInfo, FoundAgent, GitInfo, Leftover, NewSession, Phase, Removal,
    Resume, Seen, SessionInfo, Sessions, Stopped, Watch, new_session_id, sessions_dir,
};
pub use error::{Error, Result};
pub use manager::{SessionManager, SessionsConfig};
pub use outside::{Launch, LocalOutside, Outside, Repository, Terminals};
