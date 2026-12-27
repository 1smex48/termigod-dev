//! Arrancar el núcleo y hablar con él.

use std::ffi::OsString;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread;
use std::time::SystemTime;

use tg_agent::EnvVars;
use tg_sessions::{LocalOutside, Outside, new_session_id, sessions_dir};
use tg_settings::{MissingFolder, Os, recordings_dir, settings_file};
use tg_term::{TerminalHost, Theme};
use tg_types::{SessionId, TerminalId};
use tg_worktree::default_root;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

use crate::engine::{self, Message, Patience};
use crate::env::Env;
use crate::mailbox::mailbox;
use crate::terminals::Numbers;
use crate::{Command, Events, layouts_dir, packaged};

/// Dónde está cada cosa, y con qué se empieza.
#[derive(Clone)]
pub struct CoreConfig {
    /// La carpeta con el par de ConPTY empaquetado (`conpty.dll` y
    /// `OpenConsole.exe`), con la ruta completa. En Linux y macOS no se mira.
    pub conpty_dir: PathBuf,
    /// El archivo de configuración. Puede no existir.
    pub settings_file: PathBuf,
    /// La carpeta de las disposiciones. Se crea al guardar la primera.
    pub layouts_dir: PathBuf,
    /// La carpeta de las grabaciones, si los ajustes encienden la grabación y no
    /// dicen otra. Se crea al empezar la primera.
    pub recordings_dir: PathBuf,
    /// La carpeta de las sesiones de agentes. Se crea con la primera orden que hable de
    /// ellas.
    pub sessions_dir: PathBuf,
    /// Dónde van las carpetas de trabajo de las sesiones.
    pub worktrees_root: WorktreesRoot,
    /// El entorno: con él se buscan los shells, git y los agentes, y es el que ven los
    /// programas, con las variables del terminal cambiadas por las nuestras y sin las que
    /// un agente les deja a los suyos, por si la app se ha abierto desde uno.
    pub env: Vec<(OsString, OsString)>,
    /// El tema con el que se empieza: un programa puede preguntar los colores nada
    /// más nacer.
    pub theme: Theme,
}

/// Dónde van las carpetas de trabajo de las sesiones.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorktreesRoot {
    /// En esta, si los ajustes no dicen otra.
    UnlessSet(PathBuf),
    /// Siempre en esta, digan lo que digan los ajustes. Es para una app que guarda lo suyo
    /// aparte: con los ajustes del usuario encontraría también las carpetas de sus sesiones,
    /// no sabría de quién son y ofrecería quitarlas.
    Always(PathBuf),
}

impl CoreConfig {
    /// La de un usuario, con sus carpetas sacadas de `env`, que suele ser
    /// `std::env::vars_os()`. Falla si no dice dónde están.
    pub fn for_user(
        conpty_dir: PathBuf,
        theme: Theme,
        env: Vec<(OsString, OsString)>,
    ) -> Result<Self, MissingFolder> {
        let variables = Env::new(env.clone());
        let var = |name: &str| variables.get(name).map(OsString::from);
        Ok(Self {
            conpty_dir,
            settings_file: settings_file(Os::current(), var)?,
            layouts_dir: layouts_dir(Os::current(), var)?,
            recordings_dir: recordings_dir(Os::current(), var)?,
            sessions_dir: sessions_dir(Os::current(), var)?,
            worktrees_root: WorktreesRoot::UnlessSet(default_root(Os::current(), var)?),
            env,
            theme,
        })
    }
}

/// El núcleo en marcha: lo único con lo que hablan las vistas.
///
/// Corre en su hilo, con su runtime. **Nada de aquí bloquea**, así que se puede
/// usar desde el hilo de la interfaz.
///
/// Soltarlo lo cierra, igual que [`Command::Quit`], y no espera: se guardan las
/// disposiciones pedidas, se les pide a los agentes que salgan, se cierran los terminales y
/// para el hilo. Suele ser un instante, y como mucho lo que tarde en rendirse un programa
/// que no se quiere cerrar o un disco que no contesta. **Quien vaya a acabar el proceso
/// espera antes a [`Event::Stopped`](crate::Event::Stopped)**, que llega cuando ya no
/// queda nada.
pub struct CoreHandle {
    messages: UnboundedSender<Message>,
    /// De aquí salen también los de las sesiones.
    numbers: Arc<Numbers>,
}

impl CoreHandle {
    /// Arranca el núcleo. Vuelve enseguida: leer los ajustes y preparar los
    /// terminales se hace en su hilo. Si no se pueden abrir terminales lo dice
    /// el error de cada [`Command::Open`].
    ///
    /// Falla solo si el sistema no da un hilo.
    pub fn start(config: CoreConfig) -> io::Result<Self> {
        let new_host = |config: &CoreConfig| packaged::new_host(&config.conpty_dir);
        let new_outside = |env| Arc::new(LocalOutside::new(env)) as Arc<dyn Outside>;
        Self::start_with(config, Patience::default(), new_host, new_outside)
    }

    /// Lo mismo, con otro anfitrión, otros plazos y otro `Outside` para las sesiones.
    /// `new_host` se llama en el hilo del núcleo, y `new_outside`, si alguien pregunta por
    /// las sesiones, en uno que puede esperar.
    pub(crate) fn start_with<H: TerminalHost + 'static>(
        config: CoreConfig,
        patience: Patience,
        new_host: impl FnOnce(&CoreConfig) -> Result<H, String> + Send + 'static,
        new_outside: impl FnOnce(EnvVars) -> Arc<dyn Outside> + Send + 'static,
    ) -> io::Result<Self> {
        // Con un hilo basta: el trabajo de verdad lo hacen los de los terminales.
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .thread_name("tg-core-disco")
            .build()?;
        let (messages, inbox) = unbounded_channel();
        let to_core = messages.clone();
        let numbers = Arc::new(Numbers::default());
        let parts = engine::Parts {
            config,
            patience,
            numbers: Arc::clone(&numbers),
            new_outside: Box::new(new_outside),
        };
        thread::Builder::new()
            .name("tg-core".to_owned())
            .spawn(move || engine::run(parts, new_host, runtime, inbox, to_core))?;
        Ok(Self { messages, numbers })
    }

    /// Un número para un terminal nuevo, que no se repite. Con él se le pueden
    /// mandar órdenes desde el momento en que se pide abrirlo.
    pub fn new_terminal_id(&self) -> TerminalId {
        self.numbers.next()
    }

    /// Un número para una sesión de agente nueva, que no se repite: ver
    /// [`NewSession`](crate::session::NewSession).
    pub fn new_session_id(&self) -> SessionId {
        new_session_id(SystemTime::now())
    }

    /// Le pide algo al núcleo. No espera: lo que pase llega como un evento.
    pub fn send(&self, command: Command) {
        // Si ya se ha parado, no hay nada que hacer.
        let _ = self.messages.send(Message::Command(command));
    }

    /// Empieza a recibir eventos. Puede haber varios suscriptores, y cada uno los
    /// recibe a su ritmo.
    pub fn subscribe(&self) -> Events {
        let (sink, events) = mailbox();
        // Si ya se ha parado, el buzón se suelta aquí y lo dice.
        let _ = self.messages.send(Message::Subscribe(sink));
        events
    }
}

impl Drop for CoreHandle {
    fn drop(&mut self) {
        self.send(Command::Quit);
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use tg_vt::{ColorScheme, Palette, Rgb, TerminalColors};

    use super::*;

    #[test]
    fn las_carpetas_de_un_usuario_salen_de_su_entorno() {
        let gray = Rgb::new(1, 1, 1);
        let theme = Theme {
            scheme: ColorScheme::Dark,
            colors: TerminalColors {
                foreground: gray,
                background: gray,
                cursor: gray,
                palette: Palette::xterm([gray; 16]),
            },
        };
        let (env, settings, data, trees): (&[(&str, &str)], _, _, _) = match Os::current() {
            Os::Windows => (
                &[
                    ("AppData", r"C:\u\Roaming"),
                    ("LocalAppData", r"C:\u\Local"),
                ],
                r"C:\u\Roaming\Termigod\settings.toml",
                r"C:\u\Local\Termigod",
                r"C:\u\Local\Termigod\wt",
            ),
            Os::Linux => (
                &[("HOME", "/u")],
                "/u/.config/termigod/settings.toml",
                "/u/.local/state/termigod",
                "/u/.local/state/termigod/wt",
            ),
            Os::MacOs => (
                &[("HOME", "/u")],
                "/u/.config/termigod/settings.toml",
                "/u/Library/Application Support/Termigod",
                "/u/.local/state/termigod/wt",
            ),
        };
        let env: Vec<(OsString, OsString)> = env
            .iter()
            .map(|(name, value)| (name.into(), value.into()))
            .collect();
        let config = CoreConfig::for_user("par".into(), theme.clone(), env.clone()).unwrap();
        assert_eq!(config.conpty_dir, PathBuf::from("par"));
        assert_eq!(config.settings_file, PathBuf::from(settings));
        assert_eq!(config.layouts_dir, Path::new(data).join("layouts"));
        assert_eq!(config.recordings_dir, Path::new(data).join("recordings"));
        assert_eq!(config.sessions_dir, Path::new(data).join("sessions"));
        let trees = WorktreesRoot::UnlessSet(trees.into());
        assert_eq!(config.worktrees_root, trees);
        assert_eq!((config.env, &config.theme), (env, &theme));
        assert!(CoreConfig::for_user("par".into(), theme, Vec::new()).is_err());
    }
}
