//! Archivos trampa donde los agentes guardan lo suyo: de un agente, Termigod no escribe nada
//! (criterio 8 de `docs/plan-hito-2.md`).
//!
//! Los hay en todas las pruebas de `tests/sesiones/`: en la carpeta del usuario, en el
//! repositorio y en la carpeta sin worktree en la que trabajan casi todas las demás. Se miran al
//! acabar cada una. En un worktree no, porque ahí trabajan los agentes y las propias pruebas: lo
//! que aparezca lo nota la que cuente sus cambios. Que no se **leen** no lo ve ninguna prueba.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Lo de los tres en la carpeta del usuario, en cualquier sistema. Los sitios salen de sus
/// documentos y están de memoria, sin mirar ninguna instalación. Si falta alguno se nota igual
/// que se escriba en él, porque se mira la carpeta entera.
const AT_HOME: [&str; 16] = [
    ".claude.json",
    ".claude/.credentials.json",
    ".claude/settings.json",
    ".claude/projects/x/conversacion.jsonl",
    ".codex/auth.json",
    ".codex/config.toml",
    ".codex/history.jsonl",
    ".codex/sessions/2026/12/27/rollout-x.jsonl",
    ".cache/opencode/version",
    ".config/opencode/opencode.json",
    ".local/share/opencode/auth.json",
    ".local/share/opencode/opencode.db",
    ".local/state/opencode/kv.json",
    "AppData/Local/opencode/opencode.db",
    "AppData/Roaming/opencode/opencode.json",
    "Library/Application Support/opencode/opencode.db",
];

/// Lo que puede haber de ellos en la carpeta de un proyecto, sea un repositorio o no.
const IN_PROJECT: [&str; 6] = [
    "AGENTS.md",
    "CLAUDE.md",
    ".claude/settings.json",
    ".codex/config.toml",
    ".opencode/agents/x.md",
    "opencode.json",
];

/// Lo que hay en una carpeta: de cada archivo, lo que lleva y cuándo se cambió. De una carpeta y
/// de un enlace, solo que están.
type Contents = BTreeMap<PathBuf, Option<(Vec<u8>, SystemTime)>>;

/// Una carpeta que no tiene que cambiar.
pub struct Traps {
    folder: PathBuf,
    before: Contents,
}

impl Traps {
    /// Pone las de la carpeta del usuario.
    pub fn at_home(folder: PathBuf) -> Self {
        Self::set(folder, &AT_HOME)
    }

    /// Pone las de la carpeta de un proyecto. Lo que git guarda en ella no cuenta.
    pub fn in_project(folder: PathBuf) -> Self {
        Self::set(folder, &IN_PROJECT)
    }

    fn set(folder: PathBuf, files: &[&str]) -> Self {
        for file in files {
            let path = folder.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, format!("trampa: {file}\n")).unwrap();
        }
        let before = contents(&folder);
        Self { folder, before }
    }

    /// Qué ha cambiado, qué falta y qué ha aparecido, con `/` en todos los sistemas.
    pub fn changes(&self) -> Vec<String> {
        let now = contents(&self.folder);
        let mut changes = Vec::new();
        for (path, before) in &self.before {
            match now.get(path) {
                Some(now) if now == before => {}
                Some(_) => changes.push(("ha cambiado", path)),
                None => changes.push(("falta", path)),
            }
        }
        let new = now.keys().filter(|path| !self.before.contains_key(*path));
        changes.extend(new.map(|path| ("ha aparecido", path)));
        let own = Path::new(self.folder.file_name().unwrap());
        let changes = changes.into_iter();
        let changes = changes.map(|(what, path)| format!("{what} {}", own.join(path).display()));
        changes.map(|change| change.replace('\\', "/")).collect()
    }
}

fn contents(folder: &Path) -> Contents {
    let mut contents = Contents::new();
    let mut pending = vec![folder.to_owned()];
    while let Some(next) = pending.pop() {
        for entry in fs::read_dir(next).unwrap() {
            let path = entry.unwrap().path();
            let name = path.strip_prefix(folder).unwrap().to_owned();
            if name == Path::new(".git") {
                continue;
            }
            let about = fs::symlink_metadata(&path).unwrap();
            let seen = about
                .is_file()
                .then(|| (fs::read(&path).unwrap(), about.modified().unwrap()));
            contents.insert(name, seen);
            if about.is_dir() {
                pending.push(path);
            }
        }
    }
    contents
}

/// Una trampa que no salta haría pasar todas las pruebas.
#[test]
fn una_trampa_nota_lo_que_cambia_lo_que_falta_y_lo_que_aparece() {
    let home = crate::support::Home::new();
    let traps = Traps::at_home(home.dir().join("usuario"));
    assert_eq!(traps.changes(), [""; 0]);
    let file = |name: &str| traps.folder.join(name);
    fs::write(file(".codex/config.toml"), "otra cosa").unwrap();
    // Lo mismo, escrito otra vez.
    let trap = fs::File::options()
        .write(true)
        .open(file(".claude.json"))
        .unwrap();
    trap.set_modified(SystemTime::UNIX_EPOCH).unwrap();
    fs::remove_file(file(".codex/auth.json")).unwrap();
    fs::create_dir(file(".claude/skills")).unwrap();
    let expected = [
        "ha cambiado usuario/.claude.json",
        "falta usuario/.codex/auth.json",
        "ha cambiado usuario/.codex/config.toml",
        "ha aparecido usuario/.claude/skills",
    ];
    assert_eq!(traps.changes(), expected);
}
