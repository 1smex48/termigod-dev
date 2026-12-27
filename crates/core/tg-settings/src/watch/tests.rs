use std::cell::Cell;
use std::fs;

use super::*;
use crate::testing::TempDir;

const INTERVALS: WatchIntervals = WatchIntervals {
    poll: Duration::from_secs(50),
    settle: Duration::from_secs(1),
    settle_cut: Duration::from_secs(3),
    reread: Duration::from_secs(1_000),
};

/// Lanza la vigilancia de un archivo que todavía no existe con un reloj de
/// mentira, sin hilo y sin esperar nada. El archivo aparece durante la primera
/// espera, y el vigilante se suelta en la número `stop_at`. Devuelve las esperas
/// que pidió y cuántos avisos dio.
fn run(label: &str, stop_at: usize) -> (Vec<Duration>, usize) {
    let dir = TempDir::new(label);
    let path = dir.path().join("settings.toml");
    let file = SettingsFile::open(&path);
    let mut now = Instant::now();
    let mut waits = Vec::new();
    let notices = Cell::new(0);
    let sleep = |wait| {
        if waits.is_empty() {
            fs::write(&path, "[font]\nsize = 20\n").unwrap();
        }
        waits.push(wait);
        now += wait;
        (waits.len() < stop_at).then_some(now)
    };
    file.run(&INTERVALS, sleep, |loaded| {
        assert_eq!(loaded.settings.font.size.get(), 20.0);
        notices.set(notices.get() + 1);
    });
    (waits, notices.get())
}

/// Un cambio visto se confirma al plazo corto, y no en el sondeo siguiente. La
/// espera de cero es la pregunta de si se soltó el vigilante.
#[test]
fn espera_lo_que_pide_cada_sondeo() {
    let WatchIntervals { poll, settle, .. } = INTERVALS;
    let (waits, notices) = run("esperas", 6);
    assert_eq!(waits, [poll, settle, Duration::ZERO, poll, poll, poll]);
    assert_eq!(notices, 1);
}

/// Si se suelta mientras lee, que en una carpeta de red puede ser mucho rato, lo
/// que leyó ya no se avisa.
#[test]
fn soltado_mientras_lee_ya_no_avisa() {
    let (waits, notices) = run("soltado-leyendo", 3);
    assert_eq!(waits[2], Duration::ZERO);
    assert_eq!(notices, 0);
}
