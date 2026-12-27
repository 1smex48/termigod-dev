//! Dónde está cada cosa en el disco.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf, absolute};

use tg_core::{CoreConfig, WorktreesRoot};
use tg_ui::Theme;
use tg_vt::ColorScheme;

use crate::args::Options;

/// La carpeta del par de ConPTY, en la del ejecutable. La llena `build.rs`.
const CONPTY: &str = "conpty";
/// La de las letras, en el mismo sitio y llena por el mismo.
const FONTS: &str = "fonts";
/// El registro de fallos, en la carpeta de los datos.
const CRASHES: &str = "crash.log";

/// Cómo empiezan las variables con las que Velopack, el instalador, le dice al programa que
/// es la primera vez que se abre o que se acaba de actualizar.
const FROM_INSTALLER: &[u8] = b"VELOPACK_";

/// Con qué arranca el núcleo, y dónde se apuntan los fallos.
pub(crate) struct Files {
    /// Con el tema oscuro: el que toca no se sabe hasta que arranca GPUI.
    pub(crate) core: CoreConfig,
    pub(crate) crashes: PathBuf,
}

impl Files {
    /// Las carpetas del usuario, que salen de `env`, con lo que cambien `options`. `exe` es
    /// la ruta completa del ejecutable: el par se busca junto a él, y nunca en la carpeta
    /// en la que se esté ni en el `PATH`.
    ///
    /// `env` es también el entorno de los programas, sin lo que deje puesto el instalador: es
    /// para Termigod, y otra app instalada igual lo creería suyo.
    ///
    /// El error es para enseñárselo a una persona.
    pub(crate) fn find(
        options: &Options,
        exe: &Path,
        mut env: Vec<(OsString, OsString)>,
    ) -> Result<Self, String> {
        env.retain(|(name, _)| {
            let start = name.as_encoded_bytes().get(..FROM_INSTALLER.len());
            !start.is_some_and(|start| start.eq_ignore_ascii_case(FROM_INSTALLER))
        });
        let conpty = exe.with_file_name(CONPTY);
        let theme = Theme::for_scheme(ColorScheme::Dark).for_core();
        let mut core = match (&options.settings, &options.data) {
            // Si las dos se dicen, no hace falta saber cuáles son las del usuario.
            (Some(_), Some(_)) => CoreConfig {
                conpty_dir: conpty,
                settings_file: PathBuf::new(),
                layouts_dir: PathBuf::new(),
                recordings_dir: PathBuf::new(),
                sessions_dir: PathBuf::new(),
                worktrees_root: WorktreesRoot::Always(PathBuf::new()),
                env,
                theme,
            },
            _ => CoreConfig::for_user(conpty, theme, env).map_err(|error| error.to_string())?,
        };
        let full = |path: &Path| absolute(path).map_err(|error| unusable(path, &error));
        if let Some(settings) = &options.settings {
            core.settings_file = full(settings)?;
        }
        if let Some(data) = &options.data {
            let data = full(data)?;
            core.layouts_dir = data.join("layouts");
            core.recordings_dir = data.join("recordings");
            core.sessions_dir = data.join("sessions");
            // Digan lo que digan los ajustes, que pueden ser los del usuario: en su raíz
            // están las carpetas de sus sesiones.
            core.worktrees_root = WorktreesRoot::Always(data.join("wt"));
        }
        // Junto a la de las disposiciones, que es donde la app guarda lo suyo.
        let crashes = core.layouts_dir.with_file_name(CRASHES);
        Ok(Self { core, crashes })
    }
}

/// La carpeta de las letras que vienen con la app. `exe` es la ruta completa del ejecutable.
pub(crate) fn fonts(exe: &Path) -> PathBuf {
    exe.with_file_name(FONTS)
}

pub(crate) fn unusable(path: &Path, error: &io::Error) -> String {
    format!("no se puede usar «{}»: {error}", path.display())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un entorno en el que están las carpetas del usuario de cada sistema.
    fn home() -> Vec<(OsString, OsString)> {
        let folder = if cfg!(windows) { r"C:\u" } else { "/u" };
        ["APPDATA", "LOCALAPPDATA", "HOME"]
            .map(|name| (name.into(), folder.into()))
            .into()
    }

    #[test]
    fn el_par_y_las_letras_se_buscan_junto_al_ejecutable() {
        let exe = absolute("sitio/termigod.exe").unwrap();
        let files = Files::find(&Options::default(), &exe, home()).unwrap();
        assert_eq!(files.core.conpty_dir, absolute("sitio/conpty").unwrap());
        assert!(files.core.conpty_dir.is_absolute());
        assert_eq!(fonts(&exe), absolute("sitio/fonts").unwrap());
    }

    #[test]
    fn sin_opciones_son_las_del_usuario() {
        let files = Files::find(&Options::default(), "x".as_ref(), home()).unwrap();
        let user = CoreConfig::for_user(
            "conpty".into(),
            Theme::for_scheme(ColorScheme::Dark).for_core(),
            home(),
        )
        .unwrap();
        assert_eq!(files.core.settings_file, user.settings_file);
        assert_eq!(files.core.layouts_dir, user.layouts_dir);
        assert_eq!(files.core.recordings_dir, user.recordings_dir);
        assert_eq!(files.core.sessions_dir, user.sessions_dir);
        assert_eq!(files.core.worktrees_root, user.worktrees_root);
        assert_eq!(files.crashes.parent(), user.layouts_dir.parent());
    }

    #[test]
    fn lo_que_se_dice_cambia_solo_lo_suyo_y_queda_con_la_ruta_entera() {
        let user = Files::find(&Options::default(), "x".as_ref(), home()).unwrap();
        let options = Options {
            data: Some("datos".into()),
            ..Options::default()
        };
        let files = Files::find(&options, "x".as_ref(), home()).unwrap();
        let data = absolute("datos").unwrap();
        assert_eq!(files.core.settings_file, user.core.settings_file);
        assert_eq!(files.core.layouts_dir, data.join("layouts"));
        assert_eq!(files.core.recordings_dir, data.join("recordings"));
        assert_eq!(files.core.sessions_dir, data.join("sessions"));
        let trees = WorktreesRoot::Always(data.join("wt"));
        assert_eq!(files.core.worktrees_root, trees);
        assert_eq!(files.crashes, data.join("crash.log"));

        let options = Options {
            settings: Some("s.toml".into()),
            ..Options::default()
        };
        let files = Files::find(&options, "x".as_ref(), home()).unwrap();
        assert_eq!(files.core.settings_file, absolute("s.toml").unwrap());
        assert_eq!(files.core.layouts_dir, user.core.layouts_dir);
        assert_eq!(files.core.worktrees_root, user.core.worktrees_root);
    }

    #[test]
    fn lo_que_deja_puesto_el_instalador_no_llega_a_los_programas() {
        let pairs = |names: &[&str]| -> Vec<(OsString, OsString)> {
            names.iter().map(|name| (name.into(), "x".into())).collect()
        };
        let kept = pairs(&["PATH", "VELOPACK", "MI_VELOPACK_X", "VELO", "ñ"]);
        let mut env = pairs(&["VELOPACK_FIRSTRUN", "velopack_restart", "VELOPACK_"]);
        env.extend(kept.clone());
        let both = Options {
            settings: Some("s.toml".into()),
            data: Some("datos".into()),
            ..Options::default()
        };
        let files = Files::find(&both, "x".as_ref(), env.clone()).unwrap();
        assert_eq!(files.core.env, kept);
        // También con las carpetas del usuario.
        env.extend(home());
        let files = Files::find(&Options::default(), "x".as_ref(), env).unwrap();
        assert_eq!(files.core.env, [kept, home()].concat());
    }

    #[test]
    fn sin_carpetas_del_usuario_hay_que_decir_las_dos() {
        let mut options = Options::default();
        let find = |options: &Options| Files::find(options, "x".as_ref(), Vec::new());
        assert!(find(&options).is_err_and(|error| !error.is_empty()));
        options.data = Some("datos".into());
        assert!(find(&options).is_err());
        options.settings = Some("s.toml".into());
        let files = find(&options).unwrap();
        assert_eq!(files.crashes, absolute("datos/crash.log").unwrap());
    }
}
