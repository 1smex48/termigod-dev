//! Los traits: abrir un pseudoterminal, usarlo y esperar a su programa.

use std::io::{Read, Write};
use std::process::ExitStatus;

use tg_types::GridSize;

use crate::{Result, SpawnSpec};

/// Lo que abre pseudoterminales.
pub trait PtySystem {
    /// Abre un pseudoterminal y lanza dentro el programa de `spec`.
    ///
    /// Si algo falla no queda nada a medias: ni pseudoterminal, ni programa.
    ///
    /// Vuelve en cuanto el programa arranca, salvo en macOS si otro hilo de este
    /// proceso lanza otro programa en ese mismo instante: entonces puede no
    /// volver hasta que acabe ese otro. La biblioteca estándar sabe que el
    /// programa arrancó porque se cierra una tubería, y allí el otro puede
    /// haberla heredado. Es muy raro, pero no se llama desde un hilo que no
    /// pueda pararse.
    fn spawn(&self, spec: SpawnSpec) -> Result<Box<dyn Pty>>;
}

/// Un pseudoterminal con su programa dentro.
///
/// **Soltarlo lo cierra**, igual que [`close`](Self::close).
///
/// La salida del programa y el fin de lo que escribe son dos avisos distintos,
/// y pueden llegar separados: si el programa deja otro en marcha en el mismo
/// terminal, el lector sigue hasta que acabe también ese.
///
/// El lector y el escritor se mueven cada uno a su hilo. Tienen que ser hilos
/// del sistema, no tareas de tokio, y el que lee no puede esperar nunca al que
/// escribe: si nadie lee la salida, el terminal deja de aceptar entrada.
pub trait Pty: Send {
    /// Lo que escribe el programa. Se pide una vez; la segunda es un error.
    ///
    /// El fin de flujo es una lectura de 0 bytes, sea cual sea el error que dé
    /// el sistema, y llega solo cuando no queda ningún programa dentro.
    ///
    /// En macOS llega también cuando sale el hijo directo, aunque deje otros:
    /// el sistema les quita el terminal. Y allí hay que estar leyendo: si nadie
    /// lee durante algo más de medio segundo mientras acaba el último programa,
    /// el sistema tira lo que quedara.
    ///
    /// Hay que leer hasta ahí o soltarlo. Un lector guardado sin leer para al
    /// programa en cuanto llena lo que cabe, también después de
    /// [`close`](Self::close); y soltarlo es, para un programa que siga
    /// escribiendo, como cerrar el terminal.
    fn take_reader(&mut self) -> Result<Box<dyn Read + Send>>;

    /// Lo que se le escribe al programa. Se pide una vez; la segunda es un
    /// error.
    ///
    /// Escribir no bloquea nunca: va a una cola y un hilo propio la vacía.
    /// `flush` tampoco espera. Si el programa no lee y la cola se llena, da un
    /// error y no se queda con nada de lo que se le dio. Cuando ya no queda
    /// ningún programa dentro también es un error, aunque no el primero: se
    /// sabe al vaciar la cola.
    ///
    /// Soltar el escritor es el fin de la entrada: se entrega antes todo lo que
    /// haya en la cola. Es como cerrar la ventana del terminal: el programa no
    /// lee un fin de archivo, sino que recibe el aviso de cierre, y acaba por
    /// él. Quien solo ha terminado de escribir no lo suelta; y un fin de archivo
    /// para un programa de Unix es escribir un Ctrl+D, el byte 4.
    fn take_writer(&mut self) -> Result<Box<dyn Write + Send>>;

    /// Cambia el tamaño, sin esperar a que el programa se entere.
    ///
    /// Tampoco bloquea si nadie lee la salida: en Windows lo hace un hilo
    /// propio, y de varios seguidos puede que solo se aplique el último. Si uno
    /// falla, el error sale en el siguiente. Cuando ya no queda ningún programa
    /// dentro no hace nada; después de [`close`](Self::close) es un error.
    fn resize(&self, size: GridSize) -> Result<()>;

    /// Si salió ya el hijo directo, sin esperar a nada, tampoco al fin de
    /// flujo.
    ///
    /// En Unix es un error si lo recogió otra parte de este proceso, que no
    /// puede esperar a hijos que no son suyos ni ignorar SIGCHLD: ya no se sabe
    /// cómo acabó, y [`kill`](Self::kill) tampoco puede saber a quién matar.
    fn try_wait(&mut self) -> Result<Option<ExitStatus>>;

    /// Algo con lo que esperar en otro hilo a que salga el hijo directo. Se
    /// puede pedir más de una vez, y sirve aunque el `Pty` ya no exista.
    fn exit_waiter(&mut self) -> Result<Box<dyn ExitWaiter>>;

    /// El identificador del hijo directo. No pasa a ser de otro proceso mientras
    /// exista el `Pty`.
    fn pid(&self) -> u32;

    /// Mata el árbol entero: el hijo directo y todo lo que lanzó. Lo que se
    /// soltó de él con permiso (ver [`ClosePolicy`](crate::ClosePolicy)) muere
    /// también si sigue pegado al terminal, y si no, sigue vivo.
    ///
    /// No espera a que acaben. En Windows, si el terminal está abierto, otro
    /// hilo mira durante unos diez segundos, como mucho, si llega a él alguno
    /// que estuviera arrancando, y lo mata. También vale después de
    /// [`close`](Self::close), y si ya no queda nadie no hace nada.
    ///
    /// No cierra el terminal, y en Windows lo que sigue vivo puede retener el
    /// fin de flujo: pasa con Git Bash. Con `kill` y `close`, en cualquier orden,
    /// llega siempre, pero puede perderse lo último que se escribió. Quien lo
    /// quiera espera un poco al fin de flujo antes de cerrar.
    ///
    /// En Unix es un error si alguno no se deja matar, como uno lanzado con
    /// `sudo`, que es de otro usuario; los demás mueren igual.
    fn kill(&mut self) -> Result<()>;

    /// Cierra el pseudoterminal y hace con los programas lo que diga
    /// [`SpawnSpec::on_close`]. No espera a ningún programa, y el lector sigue
    /// hasta el fin de flujo. Cerrar otra vez no hace nada.
    ///
    /// En Windows, el cierre va en otro hilo, y si el programa está arrancando
    /// espera a que llegue al terminal, para que reciba el aviso. En Unix lo hace el que llama, igual
    /// que [`kill`](Self::kill): lo que tarda depende de cuántos procesos haya en
    /// el sistema, porque mira la lista entera, varias veces si hay que matar.
    ///
    /// Después hay que seguir leyendo o soltar el lector: en Windows, con uno
    /// guardado sin leer, un programa que esté parado escribiendo no recibe el
    /// aviso de cierre y solo acaba con [`kill`](Self::kill).
    ///
    /// En Unix, el terminal se cuelga de verdad cuando sale el hijo directo, o
    /// al matarlo. Entonces el lector acaba aunque quede algún programa que no
    /// hizo caso del aviso. Se cuelga ya al cerrar si se había soltado el lector,
    /// porque nadie va a leer el final, o si el hijo directo es de otro usuario,
    /// como `sudo`, porque a ese solo lo puede avisar el sistema.
    fn close(&mut self) -> Result<()>;
}

/// La espera a que salga el hijo directo, para otro hilo.
pub trait ExitWaiter: Send {
    /// Bloquea hasta que sale.
    fn wait(self: Box<Self>) -> Result<ExitStatus>;
}
