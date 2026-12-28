//! Grabar una sesión y reproducirla.

use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use tg_testkit::{Op, Rng, script};
use tg_types::TerminalId;
use tg_vt::{
    Cell, CellAttrs, CellPixels, CellWidth, Color, ColorScheme, Cursor, CursorShape, Frame,
    FrameRow, InputConfig, LineBounds, Palette, Rgb, Scroll, SnapshotKind, TermEvent,
    TerminalBackend, TerminalColors, TerminalOptions, Underline,
};
use tg_vt_ghostty::GhosttyBackend;

use super::closing::SHORT;
use super::fake::{Fake, Program};
use super::filter::ASKED;
use super::support::{BAD_FEED, Viewer, cell_px, paste, poll, size, theme, wait, wait_for};
use crate::recorder::{Studio, cost};
use crate::recording::{
    EXTENSION, Entry, Part, Problem, Progress, Reader, ReplayError, Start, Summary, Traffic,
    Writer, replay,
};
use crate::{HiddenQueries, OpenSpec, Pasted, TerminalHost, Theme};

/// Un disco de mentira, con un solo archivo.
pub struct Disk {
    written: Mutex<Vec<u8>>,
    /// Lo que cabe. Con más, da un error.
    room: AtomicUsize,
    /// Si no contesta.
    stuck: Mutex<bool>,
    changed: Condvar,
}

struct DiskFile(Arc<Disk>);

impl Write for DiskFile {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let disk = &self.0;
        disk.wait();
        let mut written = disk.written.lock().unwrap();
        if written.len() + bytes.len() > disk.room.load(Ordering::Relaxed) {
            return Err(io::Error::other("no queda sitio"));
        }
        written.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Disk {
    fn stick(&self, stuck: bool) {
        *self.stuck.lock().unwrap() = stuck;
        self.changed.notify_all();
    }

    /// Espera a que conteste.
    fn wait(&self) {
        let stuck = self.stuck.lock().unwrap();
        drop(self.changed.wait_while(stuck, |stuck| *stuck).unwrap());
    }

    fn bytes(&self) -> Vec<u8> {
        self.written.lock().unwrap().clone()
    }
}

/// Un anfitrión de mentira que graba en ese disco, con un resumen detrás de cada
/// cosa, y sin esperar entre los cambios de tamaño.
fn recorded() -> (Fake, Arc<Disk>) {
    let disk = Arc::new(Disk {
        written: Mutex::default(),
        room: usize::MAX.into(),
        stuck: Mutex::new(false),
        changed: Condvar::new(),
    });
    let mut fake = Fake::new();
    fake.host.timing.resize = Duration::ZERO;
    fake.host.studio = Studio {
        new_file: {
            let disk = Arc::clone(&disk);
            Arc::new(move |_| {
                // Si no contesta, ni se crea: de la cola no sale nada.
                disk.wait();
                Ok(Box::new(DiskFile(Arc::clone(&disk))))
            })
        },
        every: Duration::ZERO,
        ..Studio::default()
    };
    (fake, disk)
}

fn spec() -> OpenSpec {
    OpenSpec {
        record_to: Some("da igual".into()),
        ..Fake::spec()
    }
}

/// Lo primero que lleva la grabación de un terminal como ese.
fn start(system: &str, spec: OpenSpec) -> Start {
    Start {
        system: system.to_owned(),
        size: spec.spawn.size,
        cell_px: spec.cell_px,
        options: spec.options,
        input: spec.input,
        theme: spec.theme,
        hidden_queries: spec.hidden_queries,
    }
}

#[track_caller]
fn open(fake: &Fake, spec: OpenSpec) -> (TerminalId, Arc<Program>, Viewer) {
    let id = wait(fake.host.open(spec)).unwrap();
    let program = fake.born.recv().unwrap();
    (id, program, Viewer::attach(&fake.host, id))
}

/// Con el mismo núcleo que grabó.
pub fn replay_here(recording: &[u8]) -> Result<Progress, ReplayError> {
    replay(recording, |size, options, input| {
        Ok(Box::new(GhosttyBackend::new(size, options, input)?))
    })
}

/// Todo lo que lleva, hasta donde se puede leer, y por qué no se puede más.
fn entries(recording: &[u8]) -> (Vec<(u64, Entry)>, Option<Problem>) {
    let mut reader = Reader::new(recording).unwrap();
    let mut entries = Vec::new();
    loop {
        match reader.next() {
            Ok(entry) => {
                entries.push(entry);
                if entries.last().unwrap().1 == Entry::End {
                    return (entries, reader.finish().err());
                }
            }
            Err(problem) => return (entries, Some(problem)),
        }
    }
}

fn write(entries: &[(u64, Entry)]) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut writer = Writer::new(&mut bytes).unwrap();
    for (time, entry) in entries {
        writer.write(*time, entry).unwrap();
    }
    bytes
}

/// Lo que escribió el programa, según la grabación.
pub fn output(recording: &[u8]) -> Vec<u8> {
    let outputs = entries(recording).0.into_iter().filter_map(|(_, entry)| {
        let Entry::Output(bytes) = entry else {
            return None;
        };
        Some(bytes)
    });
    outputs.collect::<Vec<_>>().concat()
}

/// Los avisos de que se ha cortado, con su motivo.
fn notices(viewer: &Viewer) -> Vec<&str> {
    let events = viewer.events.iter();
    events
        .filter_map(|event| match event {
            TermEvent::Notification { title, body } => {
                assert_eq!(title, "La grabación se ha cortado");
                Some(body.as_str())
            }
            _ => None,
        })
        .collect()
}

/// Una carpeta que no existe todavía. Al soltarla se borra.
pub struct Folder(PathBuf);

impl Folder {
    pub fn new() -> Self {
        static LAST: AtomicUsize = AtomicUsize::new(0);
        let number = LAST.fetch_add(1, Ordering::Relaxed);
        let name = format!("tg-term-{}-{number}", std::process::id());
        let path = std::env::temp_dir().join(name);
        assert!(!path.exists(), "{path:?}");
        Self(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// La única grabación que hay dentro.
    #[track_caller]
    pub fn recording(&self) -> Vec<u8> {
        let files = files(&self.0);
        assert_eq!(files.len(), 1, "{files:?}");
        fs::read(&files[0]).unwrap()
    }
}

fn files(folder: &Path) -> Vec<PathBuf> {
    let files = fs::read_dir(folder).unwrap();
    files.map(|file| file.unwrap().path()).collect()
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
        // Un test pone un archivo en su lugar.
        let _ = fs::remove_file(&self.0);
    }
}

/// Lo mismo que se hizo está en el archivo, y en su orden.
#[test]
fn lleva_lo_que_vio_el_nucleo_y_nada_mas() {
    let (fake, disk) = recorded();
    let mut secret = spec();
    secret.spawn.env = vec![("CLAVE".into(), "del-entorno".into())];
    secret.spawn.cwd = std::env::temp_dir().join("la-carpeta");
    secret.spawn.command = tg_pty::CommandSpec::Args {
        program: "/el-programa".into(),
        args: vec!["el-argumento".into()],
    };
    let (id, program, mut viewer) = open(&fake, secret);
    program.write("uno\x1b[c");
    viewer.until_text("uno");
    // Moverse también se lo ve el núcleo, y escribir lo devuelve abajo.
    wait(fake.host.scroll(id, Scroll::By(-3))).unwrap();
    wait(fake.host.input(id, paste("lo-tecleado"))).unwrap();
    wait(fake.host.input(id, paste("lo-tecleado"))).unwrap();
    wait(fake.host.resize(id, size(100, 30), cell_px())).unwrap();
    let light = theme(ColorScheme::Light, 0xf0);
    wait(fake.host.set_theme(light.clone())).unwrap();
    program.write("dos");
    viewer.until_text("unodos");
    wait(fake.host.close(id)).unwrap();
    viewer.until_ended();
    let bytes = disk.bytes();
    let (all, problem) = entries(&bytes);
    assert_eq!(problem, None);
    let no_summaries: Vec<_> = all
        .iter()
        .map(|(_, entry)| entry)
        .filter(|entry| !matches!(entry, Entry::Summary(_)))
        .cloned()
        .collect();
    let system = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
    let expected = [
        Entry::Start(Box::new(start(&system, spec()))),
        Entry::Output(b"uno\x1b[c".to_vec()),
        Entry::Scroll(Scroll::By(-3)),
        Entry::Scroll(Scroll::Bottom),
        Entry::Size(size(100, 30), cell_px()),
        Entry::Theme(Box::new(light)),
        Entry::Output(b"dos".to_vec()),
        Entry::End,
    ];
    assert_eq!(no_summaries, expected);
    // El último resumen es el de cómo quedó.
    assert!(matches!(all[all.len() - 2].1, Entry::Summary(_)));
    assert!(all.is_sorted_by_key(|(time, _)| *time));
    let text = String::from_utf8_lossy(&bytes);
    for hidden in [
        "del-entorno",
        "CLAVE",
        "la-carpeta",
        "el-programa",
        "el-argumento",
        "lo-tecleado",
    ] {
        assert!(!text.contains(hidden), "{hidden}");
    }
    assert_eq!(notices(&viewer), [""; 0]);
    let reached = replay_here(&bytes).unwrap();
    assert_eq!(reached.bytes, 9);
    assert!(reached.summaries >= 2);
}

/// Lo que se le escribe a un agente sin que lo teclee nadie, tampoco. Solo está si él lo
/// repite.
#[test]
fn no_lleva_lo_que_se_pega_ni_la_senal() {
    let (fake, disk) = recorded();
    let (id, program, mut viewer) = open(&fake, spec());
    program.write("\x1b[?2004hlisto");
    viewer.until_text("listo");
    let (parts, sign) = (vec!["el-lote".to_owned()], "la-señal".to_owned());
    let pasted = wait(fake.host.paste_framed(id, parts, sign)).unwrap();
    let Pasted::Done { paste, .. } = pasted else {
        panic!("{pasted:?}");
    };
    program.write("\r\nrecibido");
    viewer.until_text("recibido");
    assert!(!wait(fake.host.since(id, paste)).unwrap().seen);
    wait(fake.host.close(id)).unwrap();
    viewer.until_ended();
    let bytes = disk.bytes();
    let text = String::from_utf8_lossy(&bytes);
    assert!(text.contains("recibido"));
    for hidden in ["el-lote", "la-señal"] {
        assert!(!text.contains(hidden), "{hidden}");
    }
    replay_here(&bytes).unwrap();
}

/// Con el terminal quieto no se apunta un resumen tras otro.
#[test]
fn solo_hay_un_resumen_nuevo_si_ha_pasado_algo() {
    let (mut fake, disk) = recorded();
    fake.host.studio.every = SHORT;
    let (id, program, mut viewer) = open(&fake, spec());
    program.write("a");
    // Lo pide el tiempo, no lo que venga después.
    let summaries = || {
        let (all, _) = entries(&disk.bytes());
        let summaries = all
            .iter()
            .filter(|(_, one)| matches!(one, Entry::Summary(_)));
        summaries.count()
    };
    wait_for("el resumen", String::new, || {
        !disk.bytes().is_empty() && summaries() > 0
    });
    let after = Instant::now();
    wait_for("que pasen otros cinco plazos", String::new, || {
        after.elapsed() > 5 * SHORT
    });
    wait(fake.host.close(id)).unwrap();
    viewer.until_ended();
    // El de lo que ha escrito, que puede partirse en dos, y el del final.
    assert!((2..=3).contains(&summaries()), "{}", summaries());
}

/// Con el terminal escribiendo sin parar, uno por plazo como mucho, y el del final.
#[test]
fn no_hay_mas_de_un_resumen_por_plazo() {
    let (mut fake, disk) = recorded();
    fake.host.studio.every = SHORT;
    let start = Instant::now();
    let (id, program, mut viewer) = open(&fake, spec());
    let mut turn = 0;
    while start.elapsed() < 3 * SHORT {
        program.write(format!("\x1b[Hturno {turn}."));
        viewer.until_text(&format!("turno {turn}."));
        turn += 1;
    }
    wait(fake.host.close(id)).unwrap();
    viewer.until_ended();
    let most = start.elapsed().as_nanos() / SHORT.as_nanos() + 1;
    let reached = replay_here(&disk.bytes()).unwrap();
    assert!(u128::from(reached.summaries) <= most, "{reached}");
}

/// La pantalla subida por el historial es parte de lo que se resume: sin saber
/// adónde se movió, la reproducción vería otra.
#[test]
fn una_sesion_con_la_pantalla_subida_se_reproduce_igual() {
    let (fake, disk) = recorded();
    let (id, program, mut viewer) = open(&fake, spec());
    program.write((0..60).map(|n| format!("{n}\r\n")).collect::<String>());
    viewer.until("todas", |viewer| viewer.screen.lines.last == 60);
    wait(fake.host.scroll(id, Scroll::By(-20))).unwrap();
    viewer.until("veinte más arriba", |viewer| {
        viewer.screen.lines_below() == 20
    });
    program.write("fin\r\n");
    viewer.until("otra debajo", |viewer| viewer.screen.lines_below() == 21);
    wait(fake.host.close(id)).unwrap();
    viewer.until_ended();
    let bytes = disk.bytes();
    replay_here(&bytes).unwrap();
    let (mut all, _) = entries(&bytes);
    all.retain(|(_, entry)| !matches!(entry, Entry::Scroll(_)));
    let error = replay_here(&write(&all)).unwrap_err();
    let parts = vec![Part::Screen, Part::Cursor, Part::Lines];
    assert_eq!(error.problem, Problem::Mismatch(parts));
}

/// Sesiones al azar, con pantallas partidas, retenciones, ráfagas de cambios de
/// tamaño y de tema, alguien mirando a ratos y la pantalla subiendo y bajando.
#[test]
fn una_sesion_al_azar_se_reproduce_igual() {
    for seed in 0..24 {
        let (fake, disk) = recorded();
        let script = script(seed, 160);
        let mut start = spec();
        start.spawn.size = size(script.size.0, script.size.1);
        let (id, program, mut viewer) = open(&fake, start);
        for (turn, op) in script.ops.iter().enumerate() {
            match op {
                Op::Feed(bytes) if bytes.is_empty() => {}
                Op::Feed(bytes) => program.write(bytes),
                Op::Resize { cols, rows } => {
                    wait(fake.host.resize(id, size(*cols, *rows), cell_px())).unwrap();
                }
                Op::Tick(_) => {
                    let gray = turn as u8;
                    wait(fake.host.set_theme(theme(ColorScheme::Light, gray))).unwrap();
                }
                Op::Input(event) => wait(fake.host.input(id, event.clone())).unwrap(),
                Op::Checkpoint => {
                    wait(fake.host.scroll(id, wander(turn))).unwrap();
                    viewer.is_idle();
                }
            }
        }
        program.exit(0);
        program.end_output();
        viewer.until("el fin de flujo", |viewer| viewer.output_ended);
        wait(fake.host.close(id)).unwrap();
        viewer.until_ended();
        let bytes = disk.bytes();
        let reached = replay_here(&bytes).unwrap_or_else(|error| panic!("{seed}: {error}"));
        assert!(reached.summaries > 10, "{seed}: {reached}");
    }
}

/// Adónde se mueve la pantalla en la vuelta `turn` de un guion: casi siempre
/// hacia arriba.
fn wander(turn: usize) -> Scroll {
    match turn % 10 {
        0 => Scroll::Bottom,
        1 => Scroll::To(turn as u64 / 5),
        2 | 3 => Scroll::By(turn as i64 % 7),
        _ => Scroll::By(-(turn as i64 % 11)),
    }
}

/// Lo mismo, con un reloj que se adelanta: aquí las retenciones vencen muchas
/// veces.
#[test]
fn la_hora_de_cada_cosa_se_reproduce_igual() {
    let mut expired = 0;
    for seed in 100..160 {
        let script = script(seed, 160);
        let (bytes, times) = record_script(&script);
        expired += times;
        replay_here(&bytes).unwrap_or_else(|error| panic!("{seed}: {error}"));
    }
    assert!(expired > 60, "{expired}");
}

/// Graba un guion como lo haría el actor. Da también cuántas retenciones han
/// vencido.
fn record_script(script: &tg_testkit::Script) -> (Vec<u8>, usize) {
    let mut spec = spec();
    spec.spawn.size = size(script.size.0, script.size.1);
    let start = start("prueba", spec);
    let mut core = GhosttyBackend::new(start.size, start.options, start.input).unwrap();
    crate::recording::set_up(&mut core, &start.theme, start.size, start.cell_px).unwrap();
    let base = Instant::now();
    let mut now = Duration::ZERO;
    let mut traffic = Traffic::new();
    let mut entries = vec![(0, Entry::Start(Box::new(start)))];
    let mut expired = 0;
    for (turn, op) in script.ops.iter().enumerate() {
        let held = core.next_deadline().is_some();
        core.tick(base + now);
        expired += usize::from(held && core.next_deadline().is_none());
        let time = now.as_nanos() as u64;
        match op {
            Op::Feed(bytes) => {
                let mut replies = Vec::new();
                entries.push((time, Entry::Output(bytes.clone())));
                core.feed(bytes, &mut replies).unwrap();
                traffic.add(&core.drain_events(), &replies);
            }
            Op::Resize { cols, rows } => {
                entries.push((time, Entry::Size(size(*cols, *rows), cell_px())));
                core.resize(size(*cols, *rows), cell_px()).unwrap();
            }
            Op::Tick(ms) => now += Duration::from_millis(*ms),
            // Alguien mira y se mueve, también a mitad de una retención.
            Op::Input(_) => {
                drop(core.snapshot(SnapshotKind::SinceLast).unwrap());
                entries.push((time, Entry::Scroll(wander(turn))));
                core.scroll(wander(turn)).unwrap();
            }
            Op::Checkpoint => {
                if core.next_deadline().is_none() {
                    let frame = core.snapshot(SnapshotKind::Full).unwrap();
                    entries.push((time, Entry::Summary(Summary::new(&frame, &traffic))));
                }
            }
        }
    }
    entries.push((now.as_nanos() as u64, Entry::End));
    (write(&entries), expired)
}

/// Una retención que vence sola vence igual al reproducirla, y sin esperar.
#[test]
fn una_retencion_que_vence_vence_tambien_al_reproducirla() {
    let (fake, disk) = recorded();
    let (id, program, mut viewer) = open(&fake, spec());
    program.write("\x1b[?2026hprimera");
    // Se ve cuando vence.
    viewer.until_text("primera");
    program.write(" segunda\x1b[?2026l\x1b[?2026hfin");
    program.end_output();
    viewer.until("el fin de flujo", |viewer| viewer.output_ended);
    wait(fake.host.close(id)).unwrap();
    viewer.until_ended();
    // Mientras dura, el actor espera sin dar vueltas.
    let ticks = fake.control.ticks.load(Ordering::Relaxed);
    assert!(ticks < 100, "{ticks}");
    let bytes = disk.bytes();
    let reached = replay_here(&bytes).unwrap();
    assert!(reached.time >= Duration::from_millis(150), "{reached}");
    let (mut all, _) = entries(&bytes);
    // La que queda abierta al acabarse la salida no deja sin resumen el final.
    assert!(matches!(all[all.len() - 2].1, Entry::Summary(_)));
    // Lo que tarda no tiene que ver con lo que duró: una hora después, igual.
    let hour = Duration::from_secs(3600);
    let later = &mut all[1..];
    later
        .iter_mut()
        .for_each(|(time, _)| *time += hour.as_nanos() as u64);
    let late = replay_here(&write(&all)).unwrap();
    assert_eq!(late.time, reached.time + hour);
    assert_eq!((reached.checked, late.checked), (reached.time, late.time));
    // Sin las horas no sale lo mismo.
    all.iter_mut().for_each(|(time, _)| *time = 0);
    let error = replay_here(&write(&all)).unwrap_err();
    assert!(matches!(error.problem, Problem::Mismatch(_)), "{error}");
}

/// Un programa que repinta sin parar no impide los resúmenes, tampoco si nadie lo
/// mira.
#[test]
fn quien_repinta_sin_parar_con_retenciones_tambien_se_resume() {
    let (fake, disk) = recorded();
    fake.control.endless_holds.store(true, Ordering::Relaxed);
    wait(fake.host.open(spec())).unwrap();
    let program = fake.born.recv().unwrap();
    for turn in 0..20 {
        program.write(format!("\x1b[?2026l\x1b[?2026h\x1b[H{turn}\x1b[c"));
        program.wait_input(r"ESC[?62;22c");
    }
    drop(fake);
    let (all, _) = entries(&disk.bytes());
    let summaries = all
        .iter()
        .filter(|(_, one)| matches!(one, Entry::Summary(_)));
    assert!(summaries.count() >= 19);
}

/// Una sesión pequeña, con de todo.
fn small() -> Vec<u8> {
    let (fake, disk) = recorded();
    let (id, program, mut viewer) = open(&fake, spec());
    program.write("\x1b[31mrojo\x1b[m \x1b[5 q\x1b[?2004h\x1b]0;nombre\x07 fin");
    viewer.until_text("fin");
    wait(fake.host.resize(id, size(40, 5), cell_px())).unwrap();
    wait(fake.host.close(id)).unwrap();
    viewer.until_ended();
    disk.bytes()
}

/// Cada cosa que cambia se nota, y se dice cuál es. Nada de lo que se dice sale de
/// la sesión.
#[test]
fn si_algo_no_es_igual_se_sabe_que_y_cuando() {
    use Part::{Cursor, Events, Lines, Modes, Replies, Screen, Title};
    let bytes = small();
    replay_here(&bytes).unwrap();
    for (old, new, parts) in [
        ("rojo", "rofo", &[Screen][..]),
        ("\x1b[31m", "\x1b[32m", &[Screen]),
        ("\x1b[31m", "\x1b[4;31m", &[Screen]),
        ("\x1b[31m", "\x1b[38;2;205;0;0m", &[Screen]),
        (" fin", "\x1b[C fin", &[Screen, Cursor]),
        (" fin", " fin\x1b[D", &[Cursor]),
        ("\x1b[5 q", "\x1b[3 q", &[Cursor]),
        ("\x1b[?2004h", "", &[Modes]),
        ("\x1b[?2004h", "\x1b[?2004h\x1b[?1004h", &[Modes]),
        ("nombre", "hombre", &[Title, Events]),
        (" fin", " fin\x07", &[Events]),
        (" fin", " fin\x1b[c", &[Replies]),
        ("\x1b[31m", "\x1b[24S\x1b[31m", &[Lines]),
    ] {
        let (mut all, _) = entries(&bytes);
        let output = all.iter_mut().find_map(|(_, entry)| match entry {
            Entry::Output(bytes) => Some(bytes),
            _ => None,
        });
        let output = output.unwrap();
        let text = String::from_utf8(output.clone()).unwrap();
        assert_eq!(text.matches(old).count(), 1);
        *output = text.replace(old, new).into_bytes();
        let error = replay_here(&write(&all)).unwrap_err();
        assert_eq!(error.problem, Problem::Mismatch(parts.to_vec()), "{new:?}");
        assert_eq!(error.reached.bytes, output_len(&all));
        assert!(error.reached.checked <= error.reached.time);
        let said = format!("{error} {error:?}");
        for word in ["rojo", "rofo", "fin", "ombre"] {
            assert!(!said.contains(word), "{said}");
        }
    }
    // Y otro tamaño u otro tema.
    let (mut all, _) = entries(&bytes);
    for (_, entry) in &mut all {
        if let Entry::Size(size_after, _) = entry {
            *size_after = size(41, 5);
        }
    }
    let error = replay_here(&write(&all)).unwrap_err();
    assert_eq!(error.problem, Problem::Mismatch(vec![Screen]));
    assert!(error.reached.summaries > 0);
}

fn output_len(entries: &[(u64, Entry)]) -> u64 {
    let outputs = entries.iter().map(|(_, entry)| match entry {
        Entry::Output(bytes) => bytes.len() as u64,
        _ => 0,
    });
    outputs.sum()
}

/// Una grabación que se corta por cualquier sitio se lee hasta ahí.
#[test]
fn cortada_por_cualquier_sitio_se_lee_hasta_ahi() {
    let bytes = small();
    let whole = replay_here(&bytes).unwrap();
    let mut best = Progress::default();
    for len in 0..bytes.len() {
        let error = replay_here(&bytes[..len]).unwrap_err();
        assert_eq!(error.problem, Problem::Cut, "{len}");
        assert!(error.reached.summaries >= best.summaries && error.reached.time >= best.time);
        best = error.reached;
    }
    // Solo falta decir que ha acabado.
    assert_eq!(best, whole);
}

#[test]
fn un_archivo_danado_da_un_error_y_nada_mas() {
    let bytes = small();
    let problem = |bytes: &[u8]| replay_here(bytes).unwrap_err().problem;
    // Un byte cambiado, en cualquier sitio.
    let mut rng = Rng::new(2024);
    for _ in 0..3_000 {
        let mut changed = bytes.clone();
        for _ in 0..=rng.below(3) {
            let at = rng.below(changed.len() as u64) as usize;
            changed[at] ^= 1 << rng.below(8);
        }
        if changed != bytes {
            problem(&changed);
        }
    }
    // Y sin nada que ver.
    for _ in 0..200 {
        let len = rng.below(400) as usize;
        let mut noise: Vec<u8> = (0..len).map(|_| rng.next_u64() as u8).collect();
        problem(&noise);
        noise.splice(..0, bytes[..12].iter().copied());
        problem(&noise);
    }
    assert_eq!(problem(b""), Problem::Cut);
    assert_eq!(problem(b"esto es un texto"), Problem::NotARecording);
    // Ni las de antes de que se pudiera mover la pantalla, ni aquellas en las que el
    // cursor de serie no parpadeaba, ni las de mañana.
    for version in [1, 2, 4] {
        let mut other = bytes.clone();
        other[8] = version;
        assert_eq!(problem(&other), Problem::Version(version.into()));
    }
    let mut huge = bytes.clone();
    huge[12 + 1 + 8..][..4].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(problem(&huge), Problem::Damaged);
    assert_eq!(
        problem(&[bytes.as_slice(), b"\0"].concat()),
        Problem::Damaged
    );
}

/// Aunque las sumas estén bien.
#[test]
fn lo_que_no_puede_ser_se_rechaza() {
    let (all, _) = entries(&small());
    let problem = |all: &[(u64, Entry)]| replay_here(&write(all)).unwrap_err().problem;
    assert_eq!(problem(&all[1..]), Problem::Damaged);
    assert_eq!(problem(&[]), Problem::Cut);
    let twice = [&all[..1], &all[..]].concat();
    assert_eq!(problem(&twice), Problem::Damaged);
    let enormous = (0, Entry::Size(size(u16::MAX, u16::MAX), cell_px()));
    let resized = [&all[..1], &[enormous]].concat();
    assert_eq!(problem(&resized), Problem::Damaged);
    let mut start = all[0].clone();
    if let Entry::Start(start) = &mut start.1 {
        start.size = size(u16::MAX, u16::MAX);
    }
    assert_eq!(problem(&[start]), Problem::Damaged);
    // Un tipo de registro que no existe, con su suma bien.
    let mut unknown = write(&[]);
    unknown.extend([2]);
    unknown.extend([0; 12]);
    unknown.extend(0x8488_e56f_f76b_741d_u64.to_le_bytes());
    assert_eq!(replay_here(&unknown).unwrap_err().problem, Problem::Damaged);
    let next = Reader::new(unknown.as_slice()).unwrap().next();
    assert_eq!(next, Err(Problem::Damaged));
    // Dentro de seiscientos años: da igual qué diga, pero sin pánico.
    let mut late = all.clone();
    late.iter_mut().for_each(|(time, _)| *time = u64::MAX);
    let _ = replay_here(&write(&late));
}

/// Lo que hay que hacer si cambia algo del formato: los nombres de los campos y los
/// números son parte de él, y las grabaciones de antes no valdrían.
const NEW_VERSION: &str = "ha cambiado el formato: hay que subir `VERSION`, no solo este test";

/// Una grabación con todo lo que puede llevar, y sus bytes escritos aquí. Quien lee y
/// quien escribe cambian a la vez, así que los demás tests no notan un nombre nuevo.
#[test]
fn el_archivo_tiene_la_forma_que_dice_la_nota() {
    let palette = Palette::new([Rgb::new(7, 8, 9); 256]);
    let palette_json = [r#"{"r":7,"g":8,"b":9}"#; 256].join(",");
    let colors = |background| TerminalColors {
        foreground: Rgb::new(1, 2, 3),
        background,
        cursor: Rgb::new(4, 5, 6),
        palette: palette.clone(),
    };
    let start = Start {
        system: "prueba-x86_64".to_owned(),
        size: size(20, 4),
        cell_px: cell_px(),
        options: TerminalOptions {
            scrollback_lines: 100,
            scrollback_max_bytes: None,
            grapheme_clustering: true,
            resize_pulls_scrollback: false,
            kitty_image_storage_limit: 0,
        },
        input: InputConfig {
            kitty_keyboard: true,
            win32_input: false,
        },
        theme: Theme {
            scheme: ColorScheme::Dark,
            colors: colors(Rgb::new(10, 11, 12)),
        },
        hidden_queries: HiddenQueries {
            cell_size: true,
            ..HiddenQueries::default()
        },
    };
    let light = Theme {
        scheme: ColorScheme::Light,
        colors: colors(Rgb::new(13, 14, 15)),
    };
    // Con todos los eventos que hay.
    let first = "\x1b]0;título\x07\x1b]7;file://equipo/ruta\x07\x1b]9;aviso\x07\x07\
                 \x1b]7501;state=working\x07\x1b]133;A\x07\x1b[1;31mrojo\x1b[m é漢\x1b[c";
    let second = "\r\n\x1b[?2004h\x1b]8;;https://example.com/\x07enlace\x1b]8;;\x07\x1b[4:3mfin";
    let summary = concat!(
        r#"{"Summary":[5482017588878673562,1279520550133888560,16519193003753984566,"#,
        r#"5404556780916238292,16883730529699199136,11195196038559045274,"#,
        r#"3187313972005819745]}"#,
    );
    let later = 1_000_000_007;
    let records: [(u64, Entry, String, u64); 10] = [
        (
            0,
            Entry::Start(Box::new(start)),
            concat!(
                r#"{"Start":{"system":"prueba-x86_64","size":{"cols":20,"rows":4},"#,
                r#""cell_px":{"width":8,"height":16},"options":{"scrollback_lines":100,"#,
                r#""scrollback_max_bytes":null,"grapheme_clustering":true,"#,
                r#""resize_pulls_scrollback":false,"kitty_image_storage_limit":0},"#,
                r#""input":{"kitty_keyboard":true,"win32_input":false},"#,
                r#""theme":{"scheme":"Dark","colors":{"foreground":{"r":1,"g":2,"b":3},"#,
                r#""background":{"r":10,"g":11,"b":12},"cursor":{"r":4,"g":5,"b":6},"#,
                r#""palette":[PALETTE]}},"hidden_queries":{"version":false,"#,
                r#""cell_size":true,"program_status":false,"kitty_images":false}}}"#,
            )
            .replace("PALETTE", &palette_json),
            0xf125_af53_ecde_b7a2,
        ),
        (
            5,
            Entry::Output(first.into()),
            first.to_owned(),
            0x8102_ed46_70f4_c294,
        ),
        (
            6,
            Entry::Size(size(10, 5), CellPixels::new(9, 18).unwrap()),
            r#"{"Size":[{"cols":10,"rows":5},{"width":9,"height":18}]}"#.to_owned(),
            0xf416_c980_64be_b846,
        ),
        (
            6,
            Entry::Theme(Box::new(light)),
            concat!(
                r#"{"Theme":{"scheme":"Light","colors":{"foreground":{"r":1,"g":2,"b":3},"#,
                r#""background":{"r":13,"g":14,"b":15},"cursor":{"r":4,"g":5,"b":6},"#,
                r#""palette":[PALETTE]}}}"#,
            )
            .replace("PALETTE", &palette_json),
            0x0342_98df_7426_0796,
        ),
        (
            later,
            Entry::Output(second.into()),
            second.to_owned(),
            0xd87f_1ff1_f7b0_4924,
        ),
        (
            later,
            serde_json::from_str(summary).expect(NEW_VERSION),
            summary.to_owned(),
            0xb878_d352_9469_5ab3,
        ),
        (
            later,
            Entry::Scroll(Scroll::To(0)),
            r#"{"Scroll":{"To":0}}"#.to_owned(),
            0xb1ef_893f_f2dd_8e69,
        ),
        (
            later,
            Entry::Scroll(Scroll::By(-1)),
            r#"{"Scroll":{"By":-1}}"#.to_owned(),
            0x4147_3b4d_12ec_a4f4,
        ),
        (
            later,
            Entry::Scroll(Scroll::Bottom),
            r#"{"Scroll":"Bottom"}"#.to_owned(),
            0x9095_be6f_f88f_fec6,
        ),
        (
            later,
            Entry::End,
            r#""End""#.to_owned(),
            0xa39f_96f9_bc7d_db13,
        ),
    ];
    let mut expected = b"tgrecord\x03\0\0\0".to_vec();
    let mut all = Vec::new();
    for (time, entry, content, sum) in records {
        let is_output = matches!(entry, Entry::Output(_));
        if !is_output {
            let json = serde_json::to_string(&entry).unwrap();
            assert_eq!(json, content, "{NEW_VERSION}");
        }
        expected.push(u8::from(!is_output));
        expected.extend(time.to_le_bytes());
        expected.extend((content.len() as u32).to_le_bytes());
        expected.extend(content.as_bytes());
        expected.extend(sum.to_le_bytes());
        all.push((time, entry));
    }
    let bytes = write(&all);
    assert!(bytes == expected, "{NEW_VERSION}");
    // Y el núcleo ve lo mismo, y se resume igual, en todos los sistemas.
    let reached = replay_here(&expected);
    let reached = reached
        .unwrap_or_else(|error| panic!("el núcleo ya no ve lo mismo, o {NEW_VERSION}: {error}"));
    assert_eq!((reached.summaries, reached.bytes), (1, 155));
}

/// Los números son parte del formato.
#[test]
fn el_resumen_de_una_pantalla_es_siempre_el_mismo() {
    let cell = Cell {
        ch: 'e',
        grapheme: 1,
        width: CellWidth::Narrow,
        fg: Color::Indexed(1),
        bg: Color::Rgb(1, 2, 3),
        attrs: CellAttrs::BOLD,
        underline: Underline::Curly,
        underline_color: Color::Rgb(255, 0, 0),
        link: 1,
    };
    let frame = Frame {
        rows: vec![FrameRow {
            y: 0,
            wrapped: true,
            cells: vec![cell, Cell::BLANK],
            graphemes: vec!["e\u{301}".to_owned()],
            links: vec!["https://example.com/".to_owned()],
        }],
        cursor: Cursor {
            x: 1,
            y: 0,
            visible: true,
            shape: CursorShape::Bar,
            blinking: true,
        },
        title: "título".to_owned(),
        top_line: 7,
        lines: LineBounds { first: 2, last: 7 },
        ..Frame::blank(size(2, 1))
    };
    let mut traffic = Traffic::new();
    traffic.add(&[TermEvent::Bell], b"\x1b[0n");
    let summary = serde_json::to_string(&Summary::new(&frame, &traffic)).unwrap();
    assert_eq!(
        summary,
        "[5090857126529837352,11552405530658531689,10652215886746964330,\
         5404556780916238292,50747972160027128,1422235804995866143,\
         16767457940831621988]",
        "{NEW_VERSION}"
    );
}

/// Que no se pueda leer no es que esté mal.
#[test]
fn si_no_se_puede_leer_se_dice_por_que() {
    struct Broken;
    impl Read for Broken {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::ErrorKind::PermissionDenied.into())
        }
    }
    let bytes = small();
    let expected = Problem::Read(io::ErrorKind::PermissionDenied);
    // Al empezar, a medias y cuando solo falta ver que no hay nada más.
    for len in [0, 8, 12, 20, bytes.len() / 2, bytes.len()] {
        let recording = bytes[..len].chain(Broken);
        let error = replay(recording, |size, options, input| {
            Ok(Box::new(GhosttyBackend::new(size, options, input)?))
        });
        assert_eq!(error.unwrap_err().problem, expected, "{len}");
    }
}

/// Si el disco falla a medias, se dice una vez y el terminal sigue como si nada.
#[test]
fn un_disco_que_falla_no_para_el_terminal() {
    let (fake, disk) = recorded();
    disk.room.store(20_000, Ordering::Relaxed);
    let (id, program, mut viewer) = open(&fake, spec());
    program.write("antes");
    viewer.until_text("antes");
    for turn in 0..40 {
        program.write(format!("\x1b[H{}\r\nturno {turn}.", "x".repeat(999)));
        viewer.until_text(&format!("turno {turn}."));
    }
    viewer.until("el aviso", |viewer| !notices(viewer).is_empty());
    program.write("después");
    viewer.until_text("después");
    wait(fake.host.close(id)).unwrap();
    viewer.until_ended();
    assert_eq!(notices(&viewer), ["no queda sitio"]);
    assert_eq!(viewer.failure, None);
    // Lo que cupo vale.
    let error = replay_here(&disk.bytes()).unwrap_err();
    assert_eq!(error.problem, Problem::Cut);
}

/// Un disco que no contesta tampoco: ni mientras se usa el terminal ni al cerrarlo.
#[test]
fn un_disco_que_no_contesta_no_para_el_terminal() {
    let (mut fake, disk) = recorded();
    fake.host.studio.queue = 100_000;
    disk.stick(true);
    let (id, program, mut viewer) = open(&fake, spec());
    for turn in 0..200 {
        program.write(format!("\x1b[H{}\r\nturno {turn}.", "x".repeat(999)));
    }
    viewer.until_text("turno 199.");
    // Ha dejado de guardar cosas en la memoria.
    assert_eq!(notices(&viewer), ["el disco va demasiado lento"]);
    let sent = program.take_input();
    assert_eq!(sent, "");
    wait(fake.host.close(id)).unwrap();
    viewer.until_ended();
    assert_eq!(notices(&viewer).len(), 1);
    disk.stick(false);
}

/// El aviso no se pierde si en ese momento no hay nadie, y solo se da una vez.
#[test]
fn si_se_corta_sin_nadie_mirando_se_dice_al_que_llegue() {
    let (mut fake, disk) = recorded();
    fake.host.studio.queue = 2_000;
    disk.stick(true);
    let id = wait(fake.host.open(spec())).unwrap();
    let program = fake.born.recv().unwrap();
    program.write("x".repeat(2_000) + "\x1b[c");
    // Cuando contesta ya se ha cortado.
    program.wait_input(r"ESC[?62;22c");
    let mut first = Viewer::attach(&fake.host, id);
    first.until("el aviso", |viewer| !notices(viewer).is_empty());
    let mut second = Viewer::attach(&fake.host, id);
    program.write("fin");
    second.until_text("fin");
    assert_eq!(notices(&first), ["el disco va demasiado lento"]);
    assert_eq!(notices(&second), [""; 0]);
    disk.stick(false);
}

/// Lo que sale mal al apuntar un resumen se dice en el acto: puede que no vuelva a
/// pasar nada en ese terminal.
#[test]
fn lo_que_falla_al_apuntar_un_resumen_se_dice_en_el_acto() {
    let (mut fake, disk) = recorded();
    fake.host.studio.every = SHORT;
    disk.stick(true);
    // Cabe todo menos el resumen.
    let start = Entry::Start(Box::new(start("", spec())));
    fake.host.studio.queue = cost(&start) + cost(&Entry::Output(b"a".to_vec()));
    let (_id, program, mut viewer) = open(&fake, spec());
    program.write("a");
    viewer.until("el aviso", |viewer| !notices(viewer).is_empty());
    assert_eq!(notices(&viewer), ["el disco va demasiado lento"]);
    disk.stick(false);
}

/// Lo mismo si lo que falla es el núcleo, aunque el programa no haga caso y haya que
/// esperar para matarlo.
#[test]
fn si_el_nucleo_falla_en_un_resumen_se_dice_en_el_acto() {
    let (mut fake, disk) = recorded();
    fake.host.studio.every = SHORT;
    // Que tampoco avise el hilo que escribe, porque acabe.
    disk.stick(true);
    let (_id, program, mut viewer) = open(&fake, spec());
    program.deaf.store(true, Ordering::Relaxed);
    fake.control
        .fail_full_snapshot
        .store(true, Ordering::Relaxed);
    program.write("a");
    viewer.until("el fallo", |viewer| viewer.failure.is_some());
    assert_eq!(fake.control.count("mata"), 0);
    disk.stick(false);
    program.exit(0);
    program.end_output();
}

#[test]
fn al_cerrar_se_espera_al_disco_pero_no_para_siempre() {
    let (mut fake, disk) = recorded();
    fake.host.studio.grace = SHORT;
    disk.stick(true);
    let (id, program, mut viewer) = open(&fake, spec());
    program.write("a");
    viewer.until_text("a");
    let start = Instant::now();
    wait(fake.host.close(id)).unwrap();
    viewer.until_ended();
    assert!(start.elapsed() >= SHORT);
    assert_eq!(notices(&viewer), ["el disco va demasiado lento"]);
    assert_eq!((viewer.failure, fake.control.count("mata")), (None, 0));
    // El plazo del cierre manda sobre el del disco.
    fake.host.studio.grace = Duration::from_secs(3600);
    fake.host.timing.close = SHORT;
    let (_id, program, _viewer) = open(&fake, spec());
    program.write("a");
    drop(fake);
    disk.stick(false);
}

/// Se guarda entera aunque se cierre en el acto.
#[test]
fn al_cerrar_se_acaba_de_escribir() {
    let (fake, disk) = recorded();
    disk.stick(true);
    let (id, program, mut viewer) = open(&fake, spec());
    program.write("lo último\x1b[c");
    program.wait_input(r"ESC[?62;22c");
    wait(fake.host.close(id)).unwrap();
    viewer.until("el fin de flujo", |viewer| viewer.output_ended);
    assert!(!viewer.ended);
    disk.stick(false);
    viewer.until_ended();
    assert_eq!(output(&disk.bytes()), "lo último\x1b[c".as_bytes());
    replay_here(&disk.bytes()).unwrap();
}

/// Lo que se guarda sin escribir no ocupa más de lo que dice el límite, también si
/// el programa escribe de poco en poco.
#[test]
fn en_la_cola_cuenta_lo_que_ocupa_cada_cosa() {
    const QUEUE: usize = 20_000;
    let (mut fake, disk) = recorded();
    fake.host.studio.queue = QUEUE;
    // Sin resúmenes, para que solo haya trozos.
    fake.host.studio.every = Duration::from_secs(3600);
    disk.stick(true);
    let (id, program, mut viewer) = open(&fake, spec());
    while notices(&viewer).is_empty() {
        // Cada una es un trozo: se espera a la respuesta.
        program.write("\x1b[c");
        program.wait_input(r"ESC[?62;22c");
        viewer.is_idle();
    }
    wait(fake.host.close(id)).unwrap();
    viewer.until_ended();
    drop(fake);
    // Al contestar el disco se escribe lo que había, y se suelta el archivo.
    disk.stick(false);
    wait_for("que se escriba", String::new, || {
        Arc::strong_count(&disk) == 1
    });
    let kept = entries(&disk.bytes()).0.len();
    assert!(kept > 100, "{kept}");
    let used = kept * size_of::<(u64, Entry)>();
    assert!(used <= QUEUE, "{kept} cosas son {used} bytes");
    // Y lo que lleve aparte.
    let theme = Entry::Theme(Box::new(spec().theme));
    assert!(cost(&theme) > size_of::<Theme>());
}

/// Lo que ya se ha escrito no cuenta para el límite de la cola.
#[test]
fn una_grabacion_larga_con_un_disco_que_contesta_no_se_corta() {
    let (mut fake, disk) = recorded();
    fake.host.studio.queue = 20_000;
    let (id, program, mut viewer) = open(&fake, spec());
    for turn in 0..40 {
        let said = format!("turno {turn}.");
        program.write(format!("\x1b[H{}\r\n{said}", "x".repeat(999)));
        wait_for("que se escriba", String::new, || {
            String::from_utf8_lossy(&disk.bytes()).contains(&said)
        });
    }
    wait(fake.host.close(id)).unwrap();
    viewer.until_ended();
    assert_eq!(notices(&viewer), [""; 0]);
    replay_here(&disk.bytes()).unwrap();
}

#[test]
fn una_grabacion_no_crece_sin_limite() {
    let (mut fake, disk) = recorded();
    fake.host.studio.file = 50_000;
    let (_id, program, mut viewer) = open(&fake, spec());
    for turn in 0..200 {
        program.write(format!("\x1b[H{}\r\nturno {turn}.", "x".repeat(999)));
        viewer.until_text(&format!("turno {turn}."));
    }
    viewer.until("el aviso", |viewer| !notices(viewer).is_empty());
    assert_eq!(notices(&viewer), ["ha llegado al tamaño máximo"]);
    let len = disk.bytes().len();
    assert!((50_000..52_000).contains(&len), "{len}");
    let error = replay_here(&disk.bytes()).unwrap_err();
    assert_eq!(error.problem, Problem::Cut);
}

/// Lo que hizo fallar al núcleo es lo último que hay.
#[test]
fn si_el_nucleo_falla_la_grabacion_lleva_con_que() {
    let (fake, disk) = recorded();
    let (_id, program, mut viewer) = open(&fake, spec());
    program.write("bien");
    viewer.until_text("bien");
    program.write(BAD_FEED);
    viewer.until_ended();
    let (all, problem) = entries(&disk.bytes());
    assert_eq!(problem, Some(Problem::Cut));
    let last = Entry::Output(BAD_FEED.as_bytes().to_vec());
    assert_eq!(all.last().unwrap().1, last);
    // El que se queja es el espía: el de verdad llega hasta ahí.
    let error = replay_here(&disk.bytes()).unwrap_err();
    assert_eq!(error.problem, Problem::Cut);
    // Y uno que falla lo dice, sin el detalle.
    let error = replay(disk.bytes().as_slice(), |_, _, _| {
        Err(tg_vt::Error::new("crear el núcleo", "un texto cualquiera"))
    });
    let error = error.unwrap_err();
    assert_eq!(
        error.problem,
        Problem::Backend("crear el núcleo".to_owned())
    );
    assert!(!format!("{error:?} {error}").contains("cualquiera"));
}

/// También si le hace fallar moverse. Y lo que ya no le llega, porque el terminal se
/// está cerrando, no está.
#[test]
fn se_graba_el_movimiento_con_el_que_falla_el_nucleo() {
    let (fake, disk) = recorded();
    let (id, program, mut viewer) = open(&fake, spec());
    program.deaf.store(true, Ordering::Relaxed);
    fake.control.fail_scroll.store(true, Ordering::Relaxed);
    wait(fake.host.scroll(id, Scroll::To(3))).unwrap_err();
    let mut close = pin!(fake.host.close(id));
    assert!(poll(close.as_mut()).is_pending());
    wait(fake.host.scroll(id, Scroll::To(4))).unwrap_err();
    program.exit(0);
    program.end_output();
    wait(close).unwrap();
    viewer.until_ended();
    let (mut all, _) = entries(&disk.bytes());
    all.retain(|(_, entry)| matches!(entry, Entry::Scroll(_)));
    let moves: Vec<_> = all.into_iter().map(|(_, entry)| entry).collect();
    assert_eq!(moves, [Entry::Scroll(Scroll::To(3))]);
}

/// Se graba lo que ve el núcleo, así que al reproducirlo no hace falta filtrar
/// nada; y qué se quitó está apuntado.
#[test]
fn con_consultas_escondidas_se_graba_lo_que_queda() {
    let (fake, disk) = recorded();
    let mut spec = spec();
    spec.hidden_queries.cell_size = true;
    let hidden_queries = spec.hidden_queries;
    let (id, program, mut viewer) = open(&fake, spec);
    let (query, _) = ASKED[1];
    program.write(format!("a{query}b\x1b[c"));
    program.wait_input(r"ESC[?62;22c");
    program.write("\x1b[16");
    wait(fake.host.close(id)).unwrap();
    viewer.until_ended();
    let bytes = disk.bytes();
    assert_eq!(output(&bytes), b"ab\x1b[c\x1b[16");
    let (all, _) = entries(&bytes);
    assert!(matches!(&all[0].1, Entry::Start(start) if start.hidden_queries == hidden_queries));
    replay_here(&bytes).unwrap();
}

/// En un disco de verdad: una carpeta nueva, un archivo por terminal y ninguno que
/// se pise.
#[test]
fn cada_terminal_tiene_su_archivo() {
    const TERMINALS: usize = 8;
    let folder = Folder::new();
    let fake = Fake::new();
    let spec = OpenSpec {
        record_to: Some(folder.path().join("dentro")),
        ..Fake::spec()
    };
    let opened: Vec<_> = (0..TERMINALS).map(|_| open(&fake, spec.clone())).collect();
    for (turn, (id, program, mut viewer)) in opened.into_iter().enumerate() {
        program.write(format!("soy {turn}"));
        viewer.until_text(&format!("soy {turn}"));
        wait(fake.host.close(id)).unwrap();
        viewer.until_ended();
        assert_eq!(notices(&viewer), [""; 0]);
    }
    let files = files(&folder.path().join("dentro"));
    assert_eq!(files.len(), TERMINALS);
    let mut said: Vec<_> = files
        .iter()
        .map(|file| {
            let bytes = fs::read(file).unwrap();
            replay_here(&bytes).unwrap();
            String::from_utf8(output(&bytes)).unwrap()
        })
        .collect();
    said.sort();
    let expected: Vec<_> = (0..TERMINALS).map(|turn| format!("soy {turn}")).collect();
    assert_eq!(said, expected);
    for file in files {
        assert_eq!(file.extension().unwrap(), EXTENSION);
        // La hora, el proceso y el número: nada más.
        let name = file.file_stem().unwrap().to_str().unwrap();
        let numbers = name.strip_prefix("term-").unwrap();
        assert!(numbers.split('-').all(|part| part.parse::<u64>().is_ok()));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&file), 0o600);
            assert_eq!(mode(file.parent().unwrap()), 0o700);
        }
    }
}

/// Una carpeta que no se puede crear se dice, sin su ruta, y el terminal sirve.
#[test]
fn si_no_se_puede_crear_el_archivo_el_terminal_se_abre_igual() {
    let folder = Folder::new();
    fs::write(folder.path(), "no soy una carpeta").unwrap();
    let fake = Fake::new();
    let spec = OpenSpec {
        record_to: Some(folder.path().join("dentro")),
        ..Fake::spec()
    };
    let (_id, program, mut viewer) = open(&fake, spec);
    viewer.until("el aviso", |viewer| !notices(viewer).is_empty());
    program.write("sigo");
    viewer.until_text("sigo");
    let notices = notices(&viewer);
    assert_eq!(notices.len(), 1);
    assert!(!notices[0].contains("tg-term"), "{notices:?}");
}
