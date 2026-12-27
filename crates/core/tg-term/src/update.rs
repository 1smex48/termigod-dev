//! Lo que un terminal le cuenta a quien lo mira.

use std::collections::HashSet;
use std::mem;
use std::process::ExitStatus;

use serde::{Deserialize, Serialize};
use tg_vt::{Frame, TermEvent};

use crate::status::{self, Reader};

/// Cuántos avisos y marcas de prompt se guardan como mucho para quien no los lee. Del
/// título, la carpeta y la campana solo se guarda el último, y lo que el programa cuenta
/// de su estado tiene su propio tope ([`status::MAX_STATUSES`]): un aviso no se lleva
/// nada de eso.
///
/// Son muchos más de los que alguien querría ver, y el límite evita que un
/// programa que avisa sin parar se coma la memoria.
pub(crate) const MAX_EVENTS: usize = 256;

/// Todo lo que ha pasado en un terminal desde la última vez.
///
/// Es una sola cosa, y no una lista de avisos, porque lo que no se ha leído se
/// junta: quien tarda en volver recibe **una** actualización con lo último, no
/// todas las que se perdió. Nunca lleva los bytes del programa, solo
/// fotogramas y eventos.
///
/// Los eventos son de antes del fotograma o de su mismo instante: cuando llega
/// uno que enseña algo, ya han llegado los eventos de lo que enseña. La salida
/// del programa ([`exit`](Self::exit)) no tiene orden con lo demás: el sistema
/// la cuenta por otro lado, y lo último que escribió puede llegar después.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct TermUpdate {
    /// Lo que cambió en la pantalla, para aplicarlo con [`Frame::apply`] a lo que
    /// se tenía. `None` si no ha cambiado, y siempre para quien solo escucha
    /// ([`TerminalHost::listen`](crate::TerminalHost::listen)).
    pub frame: Option<Frame>,
    /// Lo que contó el terminal, en orden.
    ///
    /// Del título, de la carpeta y de la campana solo llega lo último. De los
    /// avisos y las marcas de prompt llegan todos, salvo los que diga
    /// [`lost_events`](Self::lost_events).
    ///
    /// De cada registro de estado llega lo que hace falta para acabar sabiendo lo
    /// mismo que quien lo leyó todo: los cambios, sin las repeticiones ni lo que un
    /// turno nuevo deja sin valor. Si en un turno hay demasiados, solo cómo está cada uno
    /// ahora y lo que hace falta para saber si el agente ha trabajado y ha acabado. Puede
    /// haber delante un borrado de todos que el programa no ha mandado, para quien ya
    /// supiera algo.
    pub events: Vec<TermEvent>,
    /// Cuántos avisos y marcas de prompt se han tirado, los más antiguos, por no
    /// leerlos.
    pub lost_events: u64,
    /// Cuántas veces no se pudo contestar al programa porque no lee su entrada y
    /// la cola está llena.
    pub lost_replies: u64,
    /// Cómo acabó el programa, si ya ha acabado. El terminal sigue ahí, con lo
    /// que quedó en la pantalla, hasta que alguien lo cierre.
    pub exit: Option<ProgramExit>,
    /// Si no va a salir nada más por el terminal, porque ya no queda ningún
    /// programa dentro. Puede llegar antes o después que `exit`.
    pub output_ended: bool,
    /// Por qué ha dejado de funcionar el terminal, si ha fallado. Desde entonces
    /// se está cerrando solo.
    pub failure: Option<String>,
    /// Si el terminal se ha cerrado del todo: es la última actualización. Ya no
    /// queda ni el programa ni nada que lo use, salvo lo que se soltó de él con
    /// permiso ([`ClosePolicy`](tg_pty::ClosePolicy)) o lo que diga `failure`.
    pub ended: bool,
}

/// Cómo acabó el programa.
///
/// No es [`ExitStatus`] porque ese no se puede mandar a otro proceso.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProgramExit {
    /// Salió con este código. En Windows acaban todos así, también los que se
    /// matan (1) y los que cierra la consola (`0xC000013A`, que como `i32` es
    /// negativo).
    Code(i32),
    /// Lo mató esta señal. Solo en Linux y macOS.
    Signal(i32),
    /// Ha acabado, y el sistema no pudo decir cómo.
    Unknown,
}

impl From<ExitStatus> for ProgramExit {
    fn from(status: ExitStatus) -> Self {
        #[cfg(unix)]
        if let Some(signal) = std::os::unix::process::ExitStatusExt::signal(&status) {
            return Self::Signal(signal);
        }
        status.code().map_or(Self::Unknown, Self::Code)
    }
}

impl TermUpdate {
    /// Si no hay nada que contar.
    pub(crate) fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Añade `newer`, que es posterior, a la pantalla que falta por leer.
    pub(crate) fn add_frame(&mut self, mut newer: Frame) {
        let Some(old) = &mut self.frame else {
            self.frame = Some(newer);
            return;
        };
        if newer.full {
            *old = newer;
            return;
        }
        // Un cambio de tamaño da siempre uno completo, así que son del mismo.
        let mut rows = mem::take(&mut old.rows);
        for row in mem::take(&mut newer.rows) {
            match rows.binary_search_by_key(&row.y, |row| row.y) {
                Ok(at) => rows[at] = row,
                Err(at) => rows.insert(at, row),
            }
        }
        *old = Frame {
            rows,
            full: old.full,
            ..newer
        };
    }

    /// Añade eventos, y tira los que sobran. `reader` es quien los va a leer.
    pub(crate) fn add_events(
        &mut self,
        newer: impl IntoIterator<Item = TermEvent>,
        reader: Reader<'_>,
    ) {
        let mut has_reports = false;
        let mut others = 0;
        for event in newer {
            match event {
                TermEvent::ProgramStatus(new) => {
                    status::add(&mut self.events, new);
                    has_reports = true;
                }
                event => {
                    self.events.push(event);
                    others += 1;
                    // No solo al final: cada informe se compara con todo lo que hay, y un
                    // trozo de salida puede traer miles de campanas.
                    if others % MAX_EVENTS == 0 {
                        self.drop_old_events();
                    }
                }
            }
        }
        if has_reports {
            status::make_room(&mut self.events, reader);
        }
        if others > 0 {
            self.drop_old_events();
        }
    }

    /// Deja lo último de lo que solo vale lo último, y de lo demás, lo que cabe. De los
    /// informes de estado no toca ninguno.
    fn drop_old_events(&mut self) {
        let mut seen = HashSet::new();
        let mut room = MAX_EVENTS;
        let mut kept = Vec::with_capacity(self.events.len());
        // Del último al primero: los que se quedan son los nuevos.
        for event in mem::take(&mut self.events).into_iter().rev() {
            match event {
                TermEvent::ProgramStatus(_) => {}
                TermEvent::Title(_) | TermEvent::Cwd(_) | TermEvent::Bell => {
                    if !seen.insert(mem::discriminant(&event)) {
                        continue;
                    }
                }
                TermEvent::Notification { .. } | TermEvent::Prompt { .. } => {
                    if room == 0 {
                        self.lost_events += 1;
                        continue;
                    }
                    room -= 1;
                }
            }
            kept.push(event);
        }
        kept.reverse();
        self.events = kept;
    }

    /// Deja solo lo que sigue siendo verdad para quien llegue después: cómo está
    /// el terminal, y no lo que pasó en él. De lo que el programa cuenta de su
    /// estado se queda todo, porque de ahí sale en qué está.
    pub(crate) fn keep_state(&mut self) {
        self.events.retain(is_state);
        self.lost_events = 0;
        self.lost_replies = 0;
    }
}

/// Si el evento dice cómo está el terminal, y no algo que pasó.
pub(crate) fn is_state(event: &TermEvent) -> bool {
    matches!(
        event,
        TermEvent::Title(_) | TermEvent::Cwd(_) | TermEvent::ProgramStatus(_)
    )
}

#[cfg(test)]
mod tests {
    use tg_types::GridSize;
    use tg_vt::{Cell, FrameRow};

    use super::*;

    /// Un fotograma de 1 por 5 con esas filas, cada una con su letra.
    fn frame(full: bool, rows: &[(u16, char)], title: &str) -> Frame {
        let blank = Frame::blank(GridSize::new(1, 5).unwrap());
        let row = |&(y, ch): &(u16, char)| FrameRow {
            cells: vec![Cell { ch, ..Cell::BLANK }],
            ..FrameRow::blank(y, 1)
        };
        Frame {
            full,
            rows: rows.iter().map(row).collect(),
            title: title.to_owned(),
            ..blank
        }
    }

    #[test]
    fn lo_que_falta_por_leer_se_junta() {
        let mut pending = TermUpdate::default();
        pending.add_frame(frame(false, &[(1, 'a'), (3, 'b')], "uno"));
        pending.add_frame(frame(false, &[(0, 'c'), (3, 'd'), (4, 'e')], "dos"));
        let expected = frame(false, &[(0, 'c'), (1, 'a'), (3, 'd'), (4, 'e')], "dos");
        assert_eq!(pending.frame.as_ref(), Some(&expected));
        // Uno completo se queda solo, y lo que llega después no lo deshace.
        let full = [(0, 'v'), (1, 'w'), (2, 'x'), (3, 'y'), (4, 'z')];
        pending.add_frame(frame(true, &full, "tres"));
        assert_eq!(pending.frame, Some(frame(true, &full, "tres")));
        pending.add_frame(frame(false, &[(2, 'f')], "cuatro"));
        let mut expected = frame(true, &full, "cuatro");
        expected.rows[2] = frame(false, &[(2, 'f')], "").rows.remove(0);
        assert_eq!(pending.frame, Some(expected));
    }
}
