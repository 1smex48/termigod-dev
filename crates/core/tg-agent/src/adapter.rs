//! El trait de un agente, y lo que dice de sí mismo.

use std::path::Path;

use crate::{
    AgentId, AgentVersion, CommentMode, DetectError, Installation, LaunchPlan, Machine, PasteSign,
    PlanRequest,
};

/// Lo que Termigod necesita saber de un agente para tenerlo en una sesión.
///
/// Ningún método lanza al agente, ni escribe en el disco, ni lee nada suyo: ni su
/// configuración, ni sus credenciales, ni sus conversaciones. Con los mismos datos
/// contestan siempre lo mismo.
///
/// Cambiarlo pide una nota de decisión, como dice `AGENTS.md`; la que vale es la
/// 0015.
pub trait AgentAdapter: Send + Sync {
    /// Quién es.
    fn descriptor(&self) -> &AgentDescriptor;

    /// Qué sabe hacer.
    fn capabilities(&self) -> AgentCaps;

    /// Si está instalado: dónde, y en qué versión.
    ///
    /// `chosen` es el programa que el usuario haya puesto en sus ajustes. Si hay
    /// uno se mira ese y ningún otro: si no está, se dice, y no se usa el del
    /// `PATH` en su lugar.
    ///
    /// Un `.cmd` o un `.bat` es [`DetectError::NeedsExecutable`], también si lo eligió
    /// el usuario, y no se le pregunta la versión: preguntársela es ejecutarlo.
    ///
    /// Una versión vieja, o una que no se entiende, no es un error: se lanza igual,
    /// y [`Installation::version`] lo dice para que se avise.
    ///
    /// Puede tardar lo que tarde el agente en decir su versión, que lo limita
    /// `machine`. No se llama desde un hilo que no pueda esperar.
    fn detect(
        &self,
        machine: &dyn Machine,
        chosen: Option<&Path>,
    ) -> Result<Installation, DetectError>;

    /// Qué hay que lanzar para abrir esa sesión. **No lo lanza.**
    ///
    /// No falla: lo que no se pueda hacer como se pide, como reanudar donde el
    /// agente no sabe, se hace de otra forma y se dice en el propio plan
    /// ([`Opening::NotResumed`](crate::Opening::NotResumed)).
    fn plan(&self, request: &PlanRequest<'_>) -> LaunchPlan;
}

/// Quién es un agente: lo que no cambia de una sesión a otra.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentDescriptor {
    /// Con qué nombre se guarda. No cambia nunca: está en las sesiones guardadas.
    pub id: AgentId,
    /// Cómo se llama, para personas: «Claude Code».
    pub name: String,
    /// Quién hace el inicio de sesión.
    pub auth: AuthPolicy,
    /// La primera versión que cuenta su estado y entiende los argumentos que se le
    /// dan. Con una anterior se avisa.
    pub minimum_version: AgentVersion,
    /// Si alguien lo ha probado en Termigod con el agente de verdad. Si no, la
    /// interfaz dice «sin probar».
    pub verified: bool,
    /// Qué enseña en su cuadro al pegarle los comentarios de una revisión, si se sabe. Sin esto
    /// no se pulsa Intro después, lo pida quien lo pida. Está aquí y no en [`AgentCaps`] porque
    /// es un texto, y aquello se copia.
    pub paste_sign: Option<PasteSign>,
}

/// Quién hace el inicio de sesión de un agente, y con qué cuenta.
///
/// Hoy solo hay una respuesta, y por eso no se puede montar un descriptor con otra:
/// un agente que corre en un terminal inicia sesión él, allí. Un agente por ACP
/// (hito 6) traerá la suya, y con ella la interfaz podrá negarse a usar una
/// suscripción donde el proveedor no lo permite.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AuthPolicy {
    /// Lo hace el propio agente, en su terminal. Termigod no lo pide, ni lo lee, ni
    /// lo guarda.
    AgentOwned,
}

/// Qué sabe hacer un agente, de lo que cambia lo que ofrece Termigod.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AgentCaps {
    /// Cuenta en qué está, con OSC 7501. Si no, la sesión sale siempre «sin
    /// estado», y no se sabe si llegó a trabajar
    /// ([`Previous::worked`](crate::Previous::worked)).
    pub reports_status: bool,
    /// Sabe reanudar la última conversación de la carpeta en la que está. Solo
    /// sirve donde nadie más tiene las suyas ([`Previous::own_folder`](crate::Previous::own_folder)).
    pub resumes_latest: bool,
    /// Sabe reanudar una conversación por su identificador.
    pub resumes_by_id: bool,
    /// Cómo se le dan los comentarios de una revisión, mientras el usuario no ponga otra cosa en
    /// sus ajustes. Qué se hace al final lo dice
    /// [`CommentDelivery::of`](crate::CommentDelivery::of), que cuenta con las dos cosas y con
    /// que haya señal.
    pub review_comments: CommentMode,
}

#[cfg(test)]
mod tests;
