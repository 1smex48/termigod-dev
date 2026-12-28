//! Lo que comparten los tests.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use std::{env, fs, thread};

use gpui::TestAppContext;
use tg_core::session::{AgentId, Can, GitInfo, Phase, SessionInfo};
use tg_testkit::fake_agent::{self, Order, Script};
use tg_types::SessionId;

use crate::args::Options;
use crate::files::Files;

/// Todo lo del usuario, en `folder`.
pub(crate) fn options(folder: &Path) -> Options {
    Options {
        perf_log: Some(folder.join("perf.log")),
        settings: Some(folder.join("settings.toml")),
        data: Some(folder.into()),
    }
}

/// El programa que tiene al lado la carpeta `name`, que llena `build.rs`. El de los tests está
/// más adentro.
pub(crate) fn program_beside(name: &str) -> Option<PathBuf> {
    let test = env::current_exe().unwrap();
    let mut folders = test.ancestors();
    let folder = folders.find(|folder| folder.join(name).is_dir())?;
    Some(folder.join("termigod.exe"))
}

/// Con qué arranca el núcleo de un usuario que no existe y cuya carpeta es `home`, con el par que
/// `build.rs` deja junto al ejecutable y `more` en el entorno de sus programas.
pub(crate) fn user_files(
    home: &Path,
    more: impl IntoIterator<Item = (&'static str, OsString)>,
) -> Files {
    let own = ["SystemRoot", "ProgramFiles"];
    let own = own.map(|name| Some((name, env::var_os(name)?)));
    let folders = ["HOME", "USERPROFILE", "TEMP", "TMP"].map(|name| (name, home.into()));
    let all = own.into_iter().flatten().chain(folders).chain(more);
    let all = all.map(|(name, value)| (name.into(), value)).collect();
    // Fuera de Windows no hay par.
    let exe = program_beside("conpty").unwrap_or_else(|| home.join("termigod.exe"));
    Files::find(&options(home), &exe, all).unwrap()
}

/// Los ajustes de ese usuario, que se devuelven: `more`, y un shell de mentira que dice «en
/// marcha» y se queda.
pub(crate) fn write_settings(home: &Path, more: &str) -> String {
    let script = Script::from([Order::Write("en marcha".into()), Order::Hang]);
    fs::write(home.join("guion.txt"), script.to_string()).unwrap();
    let shell = fake_agent::path().unwrap();
    let shell = shell.display();
    let settings = format!("[shell]\nprogram = '{shell}'\nargs = ['guion.txt']\n{more}");
    fs::write(home.join("settings.toml"), &settings).unwrap();
    settings
}

/// Escribe uno de los archivos que la app guarda de las disposiciones, y da su ruta.
pub(crate) fn write_layout_file(home: &Path, name: &str, text: &str) -> PathBuf {
    let layouts = home.join("layouts");
    fs::create_dir_all(&layouts).unwrap();
    let file = layouts.join(name);
    fs::write(&file, text).unwrap();
    file
}

/// Lo que se espera a algo que pasa en otro hilo o en otro proceso: largo, para que una máquina
/// cargada no haga fallar el test, y la mitad de lo que vive `fake-agent`.
const LIMIT: Duration = Duration::from_secs(60);
const _: () = assert!(LIMIT.as_millis() * 2 <= fake_agent::LIFETIME_MS as u128);

#[track_caller]
pub(crate) fn wait_until(what: &str, cx: &TestAppContext, ready: impl Fn() -> bool) {
    const TURN: Duration = Duration::from_millis(5);
    let start = Instant::now();
    while !ready() {
        assert!(start.elapsed() < LIMIT, "no pasa: {what}");
        // El reloj de los tests de GPUI solo anda si se le dice.
        thread::sleep(TURN);
        cx.executor().advance_clock(TURN);
        cx.run_until_parked();
    }
}

/// La sesión `id`, que se llama «Tarea N», en esa fase.
pub(crate) fn session(id: u64, phase: Phase) -> SessionInfo {
    SessionInfo {
        id: SessionId::new(id),
        name: format!("Tarea {id}"),
        agent: AgentId::new("claude-code").unwrap(),
        agent_name: "Claude Code".to_owned(),
        project: "termigod".into(),
        folder: None,
        own_folder: false,
        phase,
        since: None,
        is_working: false,
        archived: false,
        terminal: None,
        opening: None,
        version: None,
        git: GitInfo::default(),
        can: Can::default(),
    }
}

/// Una carpeta propia y vacía, que se borra al soltarla.
pub(crate) struct Folder(PathBuf);

impl Folder {
    /// `name` la distingue de las de los demás tests.
    pub(crate) fn new(name: &str) -> Self {
        let folder = format!("tg-app-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(folder);
        fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // Si no se puede, se queda en la carpeta temporal del sistema.
        _ = fs::remove_dir_all(&self.0);
    }
}
