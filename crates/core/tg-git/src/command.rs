//! Con qué entorno y con qué configuración se ejecuta git, y qué se le pide.
//!
//! # Lo que puede ejecutar un repositorio
//!
//! La configuración de un repositorio está en su `.git/config`, y quien lo reparta
//! entero, en un zip o en un disco compartido, la elige. Probado con git 2.55.0 y las
//! consultas de este crate, esto es lo que llega a ejecutar, y lo que lo apaga:
//!
//! | Qué | Con qué consulta | Qué lo apaga |
//! |---|---|---|
//! | `core.fsmonitor` | la de los cambios | `core.fsmonitor=false` |
//! | Los filtros, `filter.*.clean` y `filter.*.process`, de los archivos que diga su `.gitattributes` | la de los cambios | Se le pregunta cuáles hay y se dejan en blanco: no hay una opción para todos |
//! | `lfs.extension.*.clean`, que no lo ejecuta git sino Git LFS, el filtro del usuario | la de los cambios | Si hay alguna, no se usa ningún filtro |
//! | Los ganchos (`core.hooksPath`, `hook.*.command`) que saltan al guardar el índice | la de los cambios | `GIT_OPTIONAL_LOCKS=0`: no se guarda |
//! | `core.sshCommand`, si le falta un objeto a un clon parcial, que git pide al remoto | casi todas | `GIT_NO_LAZY_FETCH=1` y `GIT_ALLOW_PROTOCOL` |
//! | Todo lo anterior en un submódulo, con su propia configuración | la de los cambios | `--ignore-submodules=dirty`: no se entra |
//!
//! Los paginadores, los editores, los alias, `diff.external`, `textconv` y los programas
//! de las credenciales no los usa ninguna. Si se añade otra consulta, hay que volver a
//! mirarlo, y ponerla en `Trap::nothing_runs`, en `tests/git/hostile.rs`.
//!
//! **Crear y quitar un worktree** ejecutan más, y se apaga también:
//!
//! | Qué | Al hacer qué | Qué lo apaga |
//! |---|---|---|
//! | Los ganchos `post-checkout`, `post-index-change` y `reference-transaction` | Crearlo; el segundo, también al quitarlo | `core.hooksPath` a un sitio que no existe |
//! | Los mismos, puestos con `hook.*.command` | igual | `hook.EVENTO.enabled=false` y, para los git que no lo entienden, `hook.NOMBRE.enabled=false` |
//! | Los filtros `filter.*.smudge` y `filter.*.process` | Sacar los archivos | Se dejan en blanco, como los otros |
//! | `core.sshCommand` y `lfs.customtransfer.*`, que los lanza Git LFS para bajar un archivo | Sacar los archivos | `GIT_LFS_SKIP_SMUDGE=1`: no baja ninguno |
//! | Los filtros `clean` | Quitarlo, porque hace un `git status` | Se dejan en blanco |
//!
//! **Sacar una foto** (`src/snapshot.rs`) es un `git status` y un `git add` sobre una copia del
//! índice: ejecutaría los filtros `clean`, `core.fsmonitor` y el gancho `post-index-change`, y se
//! apaga igual. Con esos filtros apagados, lo que pase por ellos no se puede comparar, y se aparta.
//! Y lanzaría otro git dentro de cada submódulo: a los que siguen en su commit no se le deja mirar.
//! Entre dos árboles se pregunta desde el almacén, sin la configuración de nadie.
//!
//! Y todo eso puede estar en un trozo de la configuración que solo cuente dentro de la
//! carpeta nueva (`includeIf`): por eso se pregunta desde ella antes de sacar los archivos.
//!
//! La configuración del usuario y la del sistema sí se usan, con sus filtros. **Un filtro
//! suyo puede leer también la del repositorio**, y lo que haga con ella no lo sabe git: de
//! los corrientes solo se ha mirado Git LFS.
//!
//! Apagar los filtros así, preguntando antes por sus nombres, es idea de Paneflow
//! (`crates/paneflow-git/src/command.rs`); el código no es suyo.

use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use crate::find::is_same;

/// Las variables de git que se dejan pasar: dónde está la configuración del usuario y la
/// del sistema, y hasta dónde se busca un repositorio. Las demás hablan de otro
/// repositorio (`GIT_DIR`), cambian lo que contesta o ejecutan algo.
const KEPT: [&str; 5] = [
    "GIT_CEILING_DIRECTORIES",
    "GIT_CONFIG_GLOBAL",
    "GIT_CONFIG_NOSYSTEM",
    "GIT_CONFIG_SYSTEM",
    "GIT_DISCOVERY_ACROSS_FILESYSTEM",
];

/// Lo que se pone siempre.
const OURS: [(&str, &str); 6] = [
    // Sin esto, mirar los cambios bloquea el índice un momento, y a un agente que haga
    // un commit entonces le falla.
    ("GIT_OPTIONAL_LOCKS", "0"),
    // Nada de pedir una contraseña.
    ("GIT_TERMINAL_PROMPT", "0"),
    // Nada de hablar con un remoto. Con cualquiera de las dos basta: la 2.38 no entiende la
    // primera, y la segunda, que solo admite los protocolos que nombre, la entienden todas.
    ("GIT_NO_LAZY_FETCH", "1"),
    ("GIT_ALLOW_PROTOCOL", "ninguno"),
    // Ni Git LFS al sacar un archivo, que lo pide con los programas que diga el repositorio.
    ("GIT_LFS_SKIP_SMUDGE", "1"),
    // Los errores se reconocen por su texto.
    ("LC_ALL", "C"),
];

/// El entorno de cada git: el que se da, sin lo que sobra. Le falta el `PATH`, que depende
/// de la carpeta por la que se pregunte.
pub(crate) fn environment(env: Vec<(OsString, OsString)>) -> Vec<(OsString, OsString)> {
    let is_kept = |name: &OsStr| {
        // `LANGUAGE` manda más que `LC_ALL` en algunos sistemas.
        let is_ours = is_same(name, "LANGUAGE") || OURS.iter().any(|(ours, _)| is_same(name, ours));
        let start = name.as_encoded_bytes().get(..4).unwrap_or_default();
        // En Unix, `git_dir` no es de git. Quitarla no molesta a nadie.
        let is_git = start.eq_ignore_ascii_case(b"GIT_");
        !is_ours
            && !is_same(name, "PATH")
            && (!is_git || KEPT.iter().any(|kept| is_same(name, kept)))
    };
    let env = env.into_iter().filter(|(name, _)| is_kept(name));
    env.chain(OURS.map(|(name, value)| (name.into(), value.into())))
        .collect()
}

/// Los archivos con cambios. Todo lo que se puede callar en la configuración va dicho.
pub(crate) const STATUS: [&str; 6] = [
    "status",
    "--porcelain=v2",
    "-z",
    "--untracked-files=normal",
    // Mira en qué commit está cada submódulo, sin lanzar otro git dentro.
    "--ignore-submodules=dirty",
    // Buscar los cambios de nombre es comparar archivos, y aquí da igual.
    "--no-renames",
];

/// Los filtros y los ganchos que hay en la configuración, y las extensiones de Git LFS, con
/// dónde está dicho cada uno. Y de paso, para la foto, si los atributos salen de otro sitio.
///
/// Las mayúsculas van dichas porque hay versiones de Git LFS que no las distinguen
/// *(de memoria; la 3.7.1 sí)*.
pub(crate) const PROGRAMS: [&str; 5] = [
    "config",
    "--show-scope",
    "-z",
    "--get-regexp",
    concat!(
        r"^(attr\.tree|filter\..*\.(clean|smudge|process)|hook\..*\.(command|event)",
        r"|lfs\.[eE][xX][tT][eE][nN][sS][iI][oO][nN]\..*)$",
    ),
];

/// Las claves que llevan una extensión de Git LFS dentro del valor. Él lee línea a línea lo
/// que dice `git config -l`, así que un valor con un salto de línea le dice lo que quiera.
///
/// Solo da el nombre de la clave: en un valor puede haber una contraseña.
pub(crate) const HIDDEN_EXTENSIONS: [&str; 7] = [
    "config",
    "--show-scope",
    "-z",
    "--name-only",
    "--get-regexp",
    ".",
    r"[lL][fF][sS]\.[eE][xX][tT][eE][nN][sS][iI][oO][nN]",
];

/// Lo que lee [`branches`](crate::parse::branches). Un nombre no puede llevar un salto de
/// línea.
pub(crate) const BRANCH_FORMAT: &str =
    "--format=%(refname)%00%(objectname)%00%(upstream)%00%(symref)";

/// Los ganchos que saltan al crear o al quitar un worktree.
const EVENTS: [&str; 3] = [
    "post-checkout",
    "post-index-change",
    "reference-transaction",
];

/// Lo que se le dice a git por encima de cualquier configuración, y de su entorno.
#[derive(Debug, Clone)]
pub(crate) struct Settings {
    config: Vec<(OsString, OsString)>,
    env: Vec<(OsString, OsString)>,
}

impl Default for Settings {
    fn default() -> Self {
        let config = vec![
            ("core.fsmonitor".into(), "false".into()),
            // Un repositorio sin archivos puede venir dentro de otro como una carpeta más,
            // con su configuración: por ahí sí llega con un `git clone` corriente.
            ("safe.bareRepository".into(), "explicit".into()),
            // Solo cuenta en Windows. Sin esto no abre las carpetas de más de 259
            // caracteres, y lo que haya dentro no sale.
            ("core.longpaths".into(), "true".into()),
        ];
        let env = Vec::new();
        Self { config, env }
    }
}

impl Settings {
    /// Lo de siempre, y sin esos filtros.
    pub(crate) fn without_filters(names: impl IntoIterator<Item = OsString>) -> Self {
        let mut all = Self::default();
        for name in names {
            // Con `process` en blanco git ya no mira `clean`, y va por si otra versión sí.
            // Con `required` daría por malo el archivo.
            for (key, value) in [
                ("clean", ""),
                ("smudge", ""),
                ("process", ""),
                ("required", "false"),
            ] {
                all.config
                    .push((full_key("filter", &name, key), value.into()));
            }
        }
        all
    }

    /// Y sin ganchos, para una orden que escribe. `nowhere` es una carpeta que no puede
    /// existir, y `names`, los que hay en la configuración.
    pub(crate) fn and_without_hooks(
        mut self,
        nowhere: PathBuf,
        names: &BTreeSet<OsString>,
    ) -> Self {
        self.config.push(("core.hooksPath".into(), nowhere.into()));
        let events = EVENTS.iter().map(OsStr::new);
        for name in events.chain(names.iter().map(OsString::as_os_str)) {
            self.config
                .push((full_key("hook", name, "enabled"), "false".into()));
        }
        // `git worktree remove` no miraría los archivos nuevos si el usuario los tiene
        // escondidos.
        self.and("status.showUntrackedFiles", "normal")
    }

    /// Y eso también.
    pub(crate) fn and(mut self, key: &str, value: impl Into<OsString>) -> Self {
        self.config.push((key.into(), value.into()));
        self
    }

    /// Y con esa variable en el entorno, aunque ya tuviera otro valor.
    pub(crate) fn and_env(mut self, name: &str, value: impl Into<OsString>) -> Self {
        self.env.push((name.into(), value.into()));
        self
    }

    /// Lo de siempre, y con esos patrones en lugar de los del usuario.
    pub(crate) fn and_ignoring(self, patterns: &Path) -> Self {
        // Lo que git pone en un repositorio nuevo, según cómo sean los discos del sistema.
        let is_ignored = cfg!(any(windows, target_os = "macos"));
        let is_ignored = if is_ignored { "true" } else { "false" };
        self.and("core.excludesFile", patterns)
            .and("core.ignoreCase", is_ignored)
    }

    /// La configuración va también en variables, y no con `-c`, que se parte por el primer `=`: el
    /// nombre de un filtro puede llevarlo.
    pub(crate) fn variables(&self) -> impl Iterator<Item = (OsString, OsString)> {
        let count = self.config.len().to_string();
        let count = ("GIT_CONFIG_COUNT".into(), count.into());
        let each = self.config.iter().enumerate();
        let each = each.flat_map(|(at, (key, value))| {
            [
                (format!("GIT_CONFIG_KEY_{at}").into(), key.clone()),
                (format!("GIT_CONFIG_VALUE_{at}").into(), value.clone()),
            ]
        });
        std::iter::once(count)
            .chain(each)
            .chain(self.env.iter().cloned())
    }
}

/// `SECCIÓN.NOMBRE.CLAVE`. El nombre puede llevar cualquier cosa.
fn full_key(section: &str, name: &OsStr, key: &str) -> OsString {
    let parts = [
        section.as_ref(),
        ".".as_ref(),
        name,
        ".".as_ref(),
        key.as_ref(),
    ];
    parts.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_entorno_pierde_lo_que_habla_de_otro_repositorio() {
        let given = [
            ("GIT_DIR", "/otro"),
            ("GIT_CONFIG_PARAMETERS", "x"),
            ("GIT_SSH_COMMAND", "x"),
            ("GIT_CONFIG_GLOBAL", "/mío"),
            ("GIT", "queda"),
            ("GITHUB_ACTIONS", "queda"),
            ("LANGUAGE", "es"),
            ("LC_ALL", "es_ES.UTF-8"),
            ("LANG", "es_ES.UTF-8"),
            ("PATH", ".:/a"),
            ("GIT_CEILING_DIRECTORIES", "/tope"),
            ("GIT_CONFIG_SYSTEM", "/todos"),
        ];
        let pair = |(name, value): (&str, &str)| (name.into(), value.into());
        let env = environment(given.map(pair).to_vec());
        let find = |name: &str| {
            let mut found = env.iter().rev().filter(|(key, _)| is_same(key, name));
            found.next().map(|(_, value)| value.to_str().unwrap())
        };
        for gone in [
            "GIT_DIR",
            "GIT_CONFIG_PARAMETERS",
            "GIT_SSH_COMMAND",
            "LANGUAGE",
            "PATH",
        ] {
            assert_eq!(find(gone), None);
        }
        for (name, value) in [
            ("GIT_CONFIG_GLOBAL", "/mío"),
            ("GIT", "queda"),
            ("GITHUB_ACTIONS", "queda"),
            ("LANG", "es_ES.UTF-8"),
            ("LC_ALL", "C"),
            ("GIT_CEILING_DIRECTORIES", "/tope"),
            ("GIT_CONFIG_SYSTEM", "/todos"),
            ("GIT_TERMINAL_PROMPT", "0"),
        ] {
            assert_eq!(find(name), Some(value), "{name}");
        }
    }
}
