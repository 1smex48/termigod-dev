//! Un programa sin terminal: lo que se lanza para preguntarle algo, como git.
//!
//! No es un pseudoterminal. Está en este crate porque matar un programa con todo lo
//! que haya lanzado pide lo mismo que ya hace para un terminal: un job en Windows y
//! una sesión propia en Linux y macOS (nota 0018, punto 2).

use std::io;
use std::process::{Command, ExitStatus};
use std::thread;
use std::time::{Duration, Instant};

#[cfg(unix)]
use crate::unix::program::Tree;
#[cfg(windows)]
use crate::windows::program::Tree;

/// Lo que se espera a que muera lo que se mata. De sobra: solo tarda más lo que está
/// parado dentro del sistema, por ejemplo leyendo de un disco de red que no contesta,
/// y a ese no se le puede matar hasta que vuelva.
const DYING: Duration = Duration::from_secs(2);

/// Un programa sin terminal ni ventana, con todo lo que lance.
///
/// Nada de lo suyo le sobrevive: al acabar, al matarlo y al soltarlo mueren también
/// los programas que haya dejado en marcha. Lo que se escapa en Linux y macOS es lo
/// que, cuando el programa acaba solo, está ya en otro grupo de procesos, y lo que
/// pidió su propia sesión y se quedó sin padre. En Windows no se escapa nada, salvo
/// que a este proceso lo maten justo mientras lo lanza: el programa puede quedarse
/// entonces parado para siempre, sin haber hecho nada.
///
/// ```no_run
/// let mut command = std::process::Command::new("/usr/bin/git");
/// command.arg("version");
/// let mut program = tg_pty::Program::spawn(command)?;
/// while program.try_wait()?.is_none() {
///     std::thread::sleep(std::time::Duration::from_millis(5));
/// }
/// # Ok::<_, std::io::Error>(())
/// ```
pub struct Program(Tree);

impl Program {
    /// Lanza `command`, con su entrada, su salida, su entorno y su carpeta.
    ///
    /// La entrada y las salidas las pone quien llama: las tuberías que se pidan con
    /// `Stdio::piped` no se pueden leer desde aquí.
    pub fn spawn(command: Command) -> io::Result<Self> {
        Ok(Self(Tree::spawn(command)?))
    }

    /// Cómo acabó, si ha acabado. No espera.
    pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        self.0.try_wait()
    }

    /// Lo mata, con todo lo que haya lanzado, y espera a que acabe, dos segundos
    /// como mucho. Si ya había acabado no hace nada.
    pub fn kill(&mut self) {
        let start = Instant::now();
        // Si no se puede saber, no hay nada que esperar.
        while let Ok(None) = self.0.try_wait() {
            // En cada vuelta, por si la anterior falló o nació otro.
            self.0.kill();
            if start.elapsed() > DYING {
                break;
            }
            thread::sleep(Duration::from_millis(1));
        }
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        self.kill();
    }
}
