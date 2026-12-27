//! Quien le abre los terminales al gestor de las sesiones.

use std::sync::Arc;

use tg_agent::ClosePolicy;
use tg_sessions::Launch;
use tg_term::TerminalHost;
use tg_types::TerminalId;
use tg_vt::{InputEvent, KeyEvent};
use tokio::sync::oneshot;

use crate::env::in_our_terminal;
use crate::terminal::{self, Program, Shared};

/// Los terminales de las sesiones: en el mismo anfitrión que los demás, con los mismos
/// ajustes y el mismo tema.
///
/// Tiene dentro a quien los tiene todos, así que el gestor se suelta antes de cerrar el
/// anfitrión.
pub(crate) struct AgentTerminals<H>(pub(crate) Arc<Shared<H>>);

impl<H: TerminalHost + 'static> tg_sessions::Terminals for AgentTerminals<H> {
    type Updates = H::Updates;

    async fn open(&self, launch: Launch) -> tg_term::Result<(TerminalId, H::Updates)> {
        let shared = Arc::clone(&self.0);
        let (opened, answer) = oneshot::channel();
        // En su tarea: si se deja de esperar, hay que saber cuál se ha abierto para cerrarlo.
        tokio::spawn(async move {
            let result = open(&shared, launch).await;
            if let Err(Ok((id, _))) = opened.send(result) {
                let _ = close(&shared, id).await;
            }
        });
        let answer = answer.await;
        answer.unwrap_or_else(|_| Err(tg_term::Error::closed("abrir un terminal", "se cierra")))
    }

    async fn press(&self, terminal: TerminalId, key: KeyEvent) -> tg_term::Result<()> {
        let shared = &self.0;
        let inside = inside(shared, "escribir en", terminal)?;
        shared.host()?.input(inside, InputEvent::Key(key)).await
    }

    async fn close(&self, terminal: TerminalId) -> tg_term::Result<()> {
        close(&self.0, terminal).await
    }
}

/// Lo abre y lo escucha. Al volver ya se le puede escribir y mirar con el número que da.
async fn open<H: TerminalHost + 'static>(
    shared: &Arc<Shared<H>>,
    launch: Launch,
) -> tg_term::Result<(TerminalId, H::Updates)> {
    let settings = Arc::clone(&shared.settings.borrow());
    let cells = *shared.agent_cells.borrow();
    let inside = terminal::open_in(shared, program(launch), &settings.settings, cells).await?;
    let host = shared.host()?;
    let updates = match host.listen(inside).await {
        Ok(updates) => updates,
        Err(error) => {
            let _ = host.close(inside).await;
            return Err(error);
        }
    };
    let (id, orders) = loop {
        let id = shared.numbers.next();
        // Uno que ha usado la interfaz sin pedirlo es de su terminal: vale el siguiente.
        if let Some(orders) = shared.terminals.add(id, Some(inside)) {
            break (id, orders);
        }
    };
    let shared = Arc::clone(shared);
    tokio::spawn(async move { terminal::attend(&shared, id, Some(inside), orders).await });
    Ok((id, updates))
}

/// Qué se lanza. **No se graba nunca**, aunque los ajustes lo pidan: de un agente no se guarda
/// nada de lo que escribe.
fn program(launch: Launch) -> Program {
    Program {
        program: launch.program,
        args: launch.args,
        cwd: launch.cwd,
        env: in_our_terminal(launch.env.into_vec()),
        on_close: match launch.on_close {
            ClosePolicy::KillTree => tg_pty::ClosePolicy::KillTree,
            ClosePolicy::LeaveDetached => tg_pty::ClosePolicy::LeaveDetached,
        },
        record_to: None,
    }
}

async fn close<H: TerminalHost>(shared: &Shared<H>, id: TerminalId) -> tg_term::Result<()> {
    let inside = inside(shared, "cerrar", id)?;
    // La interfaz ya no le puede pedir nada, y quien lo mira ve cómo acaba.
    shared.terminals.hang_up(id);
    shared.host()?.close(inside).await
}

/// Su número en el anfitrión, o el error de que ese terminal no existe.
fn inside<H>(shared: &Shared<H>, doing: &str, id: TerminalId) -> tg_term::Result<TerminalId> {
    let inside = shared.terminals.inside(id);
    inside.ok_or_else(|| tg_term::Error::closed(format!("{doing} {id}"), "no existe"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lo que mata a todo lo que haya lanzado el agente, y lo que se guarda de él: nada.
    #[test]
    fn un_agente_muere_con_todo_lo_suyo_y_no_se_graba() {
        let launch = Launch {
            program: "agente".into(),
            args: vec!["a b".into()],
            cwd: "carpeta".into(),
            env: tg_agent::EnvVars::new(vec![
                ("CLAVE".into(), "valor".into()),
                ("TERM".into(), "dumb".into()),
            ]),
            on_close: ClosePolicy::KillTree,
        };
        let env = in_our_terminal(launch.env.clone().into_vec());
        let made = program(launch.clone());
        assert_eq!(
            (made.program, made.args, made.cwd),
            (
                launch.program.clone(),
                launch.args.clone(),
                launch.cwd.clone()
            )
        );
        assert_eq!(made.env, env);
        assert!(!env.contains(&("TERM".into(), "dumb".into())));
        assert_eq!(made.on_close, tg_pty::ClosePolicy::KillTree);
        assert_eq!(made.record_to, None);
        let on_close = ClosePolicy::LeaveDetached;
        let made = program(Launch { on_close, ..launch });
        assert_eq!(made.on_close, tg_pty::ClosePolicy::LeaveDetached);
    }
}
