use std::fs::{self, File};

use super::*;
use crate::ProblemKind;
use crate::testing::TempDir;

const INTERVALS: WatchIntervals = WatchIntervals {
    poll: Duration::from_millis(500),
    settle: Duration::from_millis(100),
    settle_cut: Duration::from_secs(1),
    reread: Duration::from_secs(2),
};

/// Un archivo vigilado con el reloj en la mano: nada de estos tests espera ni
/// depende de lo que tarde la máquina. Los sondeos se piden uno a uno con la
/// hora que se quiera.
struct Bench {
    dir: TempDir,
    file: SettingsFile,
    now: Instant,
}

impl Bench {
    /// Abre `settings.toml` en una carpeta nueva, con `initial` dentro o sin
    /// archivo.
    fn new(label: &str, initial: Option<&str>) -> Self {
        let dir = TempDir::new(label);
        if let Some(text) = initial {
            fs::write(dir.path().join("settings.toml"), text).unwrap();
        }
        let now = Instant::now();
        let file = SettingsFile::open_at(dir.path().join("settings.toml"), now);
        Self { dir, file, now }
    }

    fn path(&self) -> PathBuf {
        self.dir.path().join("settings.toml")
    }

    fn write(&self, text: &str) {
        fs::write(self.path(), text).unwrap();
    }

    fn date(&self) -> SystemTime {
        fs::metadata(self.path()).unwrap().modified().unwrap()
    }

    fn set_date(&self, date: SystemTime) {
        let file = File::options().write(true).open(self.path()).unwrap();
        file.set_modified(date).unwrap();
        drop(file);
        assert_eq!(self.date(), date);
    }

    /// Un sondeo, `after` después del anterior.
    fn look_after(&mut self, after: Duration) -> Look {
        self.now += after;
        self.file.look(self.now, &INTERVALS)
    }

    /// Un sondeo a su hora. Devuelve si hubo cambio que avisar.
    fn poll(&mut self) -> bool {
        self.look_after(INTERVALS.poll).changed
    }

    /// Sondea hasta que se aplica lo que hay ahora en el disco: un sondeo que
    /// lo ve y otro que lo confirma. Devuelve si hubo que avisar.
    fn settle(&mut self) -> bool {
        self.settle_in(INTERVALS.settle)
    }

    /// Lo mismo con algo que parece un guardado a medias, que tarda más.
    fn settle_cut(&mut self) -> bool {
        self.settle_in(INTERVALS.settle_cut)
    }

    /// Comprueba que se aplica cuando lleva `quiet` igual, y no antes.
    fn settle_in(&mut self, quiet: Duration) -> bool {
        // Con `reread` de por medio, el primero lee siempre.
        let mut look = self.look_after(INTERVALS.reread);
        let mut waited = Duration::ZERO;
        while waited < quiet {
            assert!(!look.changed, "se aplicó a los {waited:?}");
            assert_eq!(look.next, INTERVALS.settle);
            waited += look.next;
            look = self.look_after(look.next);
        }
        assert_eq!(look.next, INTERVALS.poll);
        look.changed
    }

    fn size(&self) -> f32 {
        self.file.loaded().settings.font.size.get()
    }

    fn problems(&self) -> &[Problem] {
        &self.file.loaded().problems
    }
}

fn size(value: u32) -> String {
    format!("[font]\nsize = {value}\n")
}

#[test]
fn los_plazos_de_serie() {
    assert_eq!(WatchIntervals::default(), INTERVALS);
}

#[test]
fn abrir_carga_lo_que_hay() {
    let bench = Bench::new("abrir", Some(&size(20)));
    assert_eq!(bench.size(), 20.0);
    assert_eq!(bench.problems(), []);
    assert_eq!(bench.file.path(), bench.path());
}

#[test]
fn abrir_sin_archivo_o_sin_carpeta_da_lo_de_serie() {
    let bench = Bench::new("abrir-sin-archivo", None);
    assert_eq!(*bench.file.loaded(), LoadedSettings::default());
    let file = SettingsFile::open(bench.dir.path().join("no/existe/settings.toml"));
    assert_eq!(*file.loaded(), LoadedSettings::default());
}

/// La carpeta actual puede cambiar después de abrirlo.
#[test]
fn una_ruta_relativa_se_fija_al_abrir() {
    let file = SettingsFile::open("no-existe.toml");
    let folder = std::env::current_dir().unwrap();
    assert!(file.path().is_absolute());
    assert_eq!(file.path(), folder.join("no-existe.toml"));
}

#[test]
fn abrir_un_archivo_mal_escrito_da_lo_de_serie_y_lo_dice() {
    let bench = Bench::new("abrir-mal", Some("[font\nsize = 20"));
    assert_eq!(bench.file.loaded().settings, Settings::default());
    assert_eq!(bench.problems().len(), 1);
    assert!(bench.file.loaded().is_rejected());
}

#[test]
fn si_nada_cambia_no_hay_aviso() {
    let mut bench = Bench::new("quieto", Some(&size(20)));
    for _ in 0..20 {
        let look = bench.look_after(INTERVALS.poll);
        assert_eq!(
            look,
            Look {
                next: INTERVALS.poll,
                changed: false
            }
        );
    }
}

/// Solo se lee si cambió la fecha o el tamaño, o si hace un rato que no se lee.
/// Lo dice la hora de la última lectura.
#[test]
fn no_se_lee_en_cada_sondeo() {
    let mut bench = Bench::new("lecturas", Some(&size(20)));
    let start = bench.now;
    let in_between = |bench: &mut Bench| {
        let read = bench.file.last_read;
        while bench.now + INTERVALS.poll < read + INTERVALS.reread {
            bench.poll();
            assert_eq!(bench.file.last_read, read, "leyó sin motivo");
        }
        bench.poll();
        assert_eq!(bench.file.last_read, bench.now, "no volvió a leer");
    };
    in_between(&mut bench);
    assert_eq!(bench.file.last_read, start + INTERVALS.reread);
    in_between(&mut bench);
    // Otra fecha con lo mismo dentro: se lee una vez, y se apunta.
    bench.poll();
    bench.set_date(bench.date() - Duration::from_secs(10));
    bench.poll();
    assert_eq!(bench.file.last_read, bench.now);
    in_between(&mut bench);
}

#[test]
fn un_cambio_se_ve_en_el_primer_sondeo_y_se_aplica_al_confirmarlo() {
    let mut bench = Bench::new("cambio", Some(&size(20)));
    // Con la fecha de antes: lo dice el tamaño del archivo.
    let date = bench.date();
    bench.write("[font]\nsize = 30 # más largo\n");
    bench.set_date(date);
    let look = bench.look_after(INTERVALS.poll);
    assert_eq!(
        look,
        Look {
            next: INTERVALS.settle,
            changed: false
        }
    );
    assert_eq!(bench.size(), 20.0);
    let look = bench.look_after(INTERVALS.settle);
    assert_eq!(
        look,
        Look {
            next: INTERVALS.poll,
            changed: true
        }
    );
    assert_eq!(bench.size(), 30.0);
    assert!(!bench.poll());
}

#[test]
fn el_archivo_puede_aparecer_despues() {
    let mut bench = Bench::new("aparece", None);
    assert!(!bench.poll());
    bench.write(&size(20));
    assert!(bench.settle());
    assert_eq!(bench.size(), 20.0);
}

#[test]
fn la_carpeta_puede_aparecer_despues() {
    let dir = TempDir::new("carpeta");
    let folder = dir.path().join("a/b");
    let now = Instant::now();
    let mut file = SettingsFile::open_at(folder.join("settings.toml"), now);
    assert!(!file.look(now + INTERVALS.poll, &INTERVALS).changed);
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("settings.toml"), size(20)).unwrap();
    let now = now + INTERVALS.reread;
    assert!(!file.look(now, &INTERVALS).changed);
    assert!(file.look(now + INTERVALS.settle, &INTERVALS).changed);
    assert_eq!(file.loaded().settings.font.size.get(), 20.0);
}

/// Del mismo largo y con otra fecha: lo dice la fecha, sin esperar a la
/// relectura.
#[test]
fn un_cambio_del_mismo_largo_se_ve_por_la_fecha() {
    let mut bench = Bench::new("fecha", Some(&size(20)));
    let date = bench.date();
    bench.write(&size(30));
    // Hacia atrás: la fecha de un archivo puede ser anterior a la de antes.
    bench.set_date(date - Duration::from_secs(10));
    assert_eq!(bench.look_after(INTERVALS.poll).next, INTERVALS.settle);
    assert!(bench.look_after(INTERVALS.settle).changed);
    assert_eq!(bench.size(), 30.0);
}

/// Otro programa lo tiene abierto sin compartirlo mientras lo guarda. Si dura,
/// se dice; al soltarlo se lee lo nuevo.
#[cfg(windows)]
#[test]
fn abierto_por_otro_programa_no_tira_lo_anterior() {
    use std::io::Write;
    use std::os::windows::fs::OpenOptionsExt;

    let mut bench = Bench::new("en-uso", Some(&size(20)));
    let mut other = File::options()
        .write(true)
        .truncate(true)
        .share_mode(0)
        .open(bench.path())
        .unwrap();
    other.write_all(size(30).as_bytes()).unwrap();
    assert!(bench.settle_cut());
    assert_eq!(bench.size(), 20.0);
    assert_eq!(
        bench.problems()[0].message(),
        "no se puede leer el archivo de configuración: no hay permiso, o lo tiene abierto otro \
         programa (código 32)"
    );
    drop(other);
    assert!(bench.settle());
    assert_eq!(bench.size(), 30.0);
    assert_eq!(bench.problems(), []);
}

/// No llegar hasta el archivo no es que no esté: la unidad se desconectó. Se
/// dice, siguen los ajustes de antes y, al volver, se lee.
#[cfg(windows)]
#[test]
fn una_unidad_que_desaparece_no_tira_lo_anterior() {
    // Una letra que no use esta máquina. Si las usa todas, no hay qué probar.
    let absent = ('D'..='Z')
        .map(|letter| PathBuf::from(format!(r"{letter}:\")))
        .find(|root| {
            fs::metadata(root).is_err_and(|error| error.kind() == io::ErrorKind::NotFound)
        });
    let Some(root) = absent else { return };
    let mut bench = Bench::new("unidad", Some(&size(20)));
    let path = std::mem::replace(&mut bench.file.path, root.join("a/settings.toml"));
    assert!(bench.settle_cut());
    assert_eq!(bench.size(), 20.0);
    assert_eq!(
        bench.problems()[0].message(),
        "no se puede leer el archivo de configuración: no responde la unidad o la carpeta de red \
         en la que está (código 3)"
    );
    bench.file.path = path;
    assert!(bench.settle());
    assert_eq!(bench.size(), 20.0);
    assert_eq!(bench.problems(), []);
}

/// En Windows, la biblioteca estándar llama igual a no encontrar el archivo que
/// a no llegar hasta él. Solo los códigos 2 y 3 dicen que no está.
#[cfg(windows)]
#[test]
fn en_windows_un_servidor_que_no_contesta_no_es_que_no_haya_archivo() {
    let dir = TempDir::new("codigos");
    let path = dir.path().join("a/settings.toml");
    let denied = "no hay permiso, o lo tiene abierto otro programa";
    let unreachable = "no responde la unidad o la carpeta de red en la que está";
    let other = "el sistema devolvió un error";
    for (code, why) in [
        (2, None),
        (3, None),
        (5, Some(denied)),
        (15, Some(unreachable)),
        (32, Some(denied)),
        (33, Some(denied)),
        (53, Some(unreachable)),
        (67, Some(unreachable)),
        // Se corta la conexión con el servidor.
        (64, Some(other)),
    ] {
        let message = match Observation::failed(&path, &io::Error::from_raw_os_error(code)) {
            Observation::Unreadable(why) => Some(why.problem().message().to_owned()),
            seen => {
                assert_eq!(seen, Observation::Missing);
                None
            }
        };
        let expected = why.map(|why| {
            format!("no se puede leer el archivo de configuración: {why} (código {code})")
        });
        assert_eq!(message, expected);
    }
}

/// Sin permiso para leerlo, siguen los ajustes de antes. En Windows quitar el
/// permiso pide otra API: allí lo prueba el código 5, en el test de arriba.
#[cfg(unix)]
#[test]
fn sin_permiso_no_tira_lo_anterior() {
    use std::os::unix::fs::PermissionsExt;

    let mut bench = Bench::new("sin-permiso", Some(&size(20)));
    let path = bench.path();
    let allow = |mode| fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
    bench.write(&size(30));
    allow(0o000);
    // El administrador lo lee todo.
    if File::open(&path).is_ok() {
        return;
    }
    assert!(bench.settle_cut());
    assert_eq!(bench.size(), 20.0);
    let message = bench.problems()[0].message();
    assert!(message.contains("no hay permiso"), "{message}");
    allow(0o644);
    assert!(bench.settle());
    assert_eq!(bench.size(), 30.0);
    assert_eq!(bench.problems(), []);
}

/// Lo que no es un archivo normal no se abre: una tubería se quedaría esperando
/// a que alguien escribiera en ella.
#[cfg(unix)]
#[test]
fn un_dispositivo_no_se_abre() {
    let file = SettingsFile::open("/dev/null");
    assert!(file.loaded().is_rejected());
}

#[test]
fn borrado_vuelve_a_lo_de_serie_y_puede_volver() {
    let mut bench = Bench::new("borrado", Some(&size(20)));
    fs::remove_file(bench.path()).unwrap();
    assert!(bench.settle_cut());
    assert_eq!(*bench.file.loaded(), LoadedSettings::default());
    bench.write(&size(20));
    assert!(bench.settle());
    assert_eq!(bench.size(), 20.0);
}

/// Un editor que borra y escribe de nuevo: el hueco no se ve.
#[test]
fn borrarlo_y_reponerlo_antes_de_confirmar_no_avisa() {
    let mut bench = Bench::new("hueco", Some(&size(20)));
    fs::remove_file(bench.path()).unwrap();
    assert_eq!(bench.look_after(INTERVALS.poll).next, INTERVALS.settle);
    bench.write(&size(20));
    assert!(!bench.look_after(INTERVALS.settle).changed);
    assert!(!bench.poll());
    assert_eq!(bench.size(), 20.0);
    // Lo que se vio a medias se olvida: si se repite, se confirma otra vez.
    fs::remove_file(bench.path()).unwrap();
    assert!(bench.settle_cut());
}

#[test]
fn guardar_renombrando_otro_encima_se_ve() {
    let mut bench = Bench::new("renombrar", Some(&size(20)));
    let other = bench.dir.path().join("settings.toml.tmp");
    fs::write(&other, size(30)).unwrap();
    fs::rename(&other, bench.path()).unwrap();
    assert!(bench.settle());
    assert_eq!(bench.size(), 30.0);
}

/// Dos cambios seguidos, del mismo largo y con la misma fecha: el tamaño y la
/// fecha no dicen nada, y la relectura lo encuentra.
#[test]
fn dos_cambios_con_la_misma_fecha_y_el_mismo_largo_se_ven() {
    let mut bench = Bench::new("misma-fecha", Some(&size(20)));
    let date = bench.date();
    bench.write(&size(30));
    bench.set_date(date);

    // El tamaño y la fecha son los de antes: los primeros sondeos no leen.
    let mut waited = Duration::ZERO;
    while waited + INTERVALS.poll < INTERVALS.reread {
        waited += INTERVALS.poll;
        assert_eq!(bench.look_after(INTERVALS.poll).next, INTERVALS.poll);
        assert_eq!(bench.size(), 20.0);
    }
    // Al cumplirse la relectura, sí.
    assert_eq!(bench.look_after(INTERVALS.poll).next, INTERVALS.settle);
    assert!(bench.look_after(INTERVALS.settle).changed);
    assert_eq!(bench.size(), 30.0);
}

/// Leído a medio escribir y acabado antes de confirmarlo: no se ve nunca, ni
/// aunque lo que había a medias fuera TOML válido, como un archivo vacío.
#[test]
fn a_medio_escribir_no_se_aplica() {
    for (index, half) in ["", "[font]\n", "[font]\nsize = 3", "[font]\nsi"]
        .into_iter()
        .enumerate()
    {
        let mut bench = Bench::new(&format!("a-medias-{index}"), Some(&size(20)));
        bench.write(half);
        assert_eq!(bench.look_after(INTERVALS.poll).next, INTERVALS.settle);
        bench.write("[font]\nsize = 30 # ya está entero\n");
        let look = bench.look_after(INTERVALS.settle);
        assert_eq!(look.next, INTERVALS.settle, "{half:?}");
        assert!(!look.changed, "{half:?}");
        assert_eq!(bench.size(), 20.0, "{half:?}");
        assert!(bench.look_after(INTERVALS.settle).changed, "{half:?}");
        assert_eq!(bench.size(), 30.0, "{half:?}");
        assert_eq!(bench.problems(), [], "{half:?}");
    }
}

/// Un guardado que se para a medias, se pare donde se pare, no quita nada de lo
/// que había mientras no dure un segundo. Al acabarse, se lee entero.
#[test]
fn un_guardado_que_se_para_a_medias_no_quita_nada() {
    let before = "[font]\nsize = 20\n[keybindings]\n\"ctrl+b\" = \"grupo.uno\"\n";
    let after = format!("[appearance]\ntheme = \"dark\"\n{before}");
    let mut bench = Bench::new("parado", Some(before));
    for end in 0..after.len() {
        bench.write(&after[..end]);
        let mut look = bench.look_after(INTERVALS.reread);
        let mut waited = Duration::ZERO;
        while waited + look.next < INTERVALS.settle_cut {
            waited += look.next;
            look = bench.look_after(look.next);
            assert!(!look.changed, "cortado en {end}, a los {waited:?}");
        }
        assert_eq!(bench.size(), 20.0);
    }
    bench.write(&after);
    assert!(bench.settle());
    let expected = parse(after.as_bytes()).unwrap();
    assert_eq!(*bench.file.loaded(), expected);
}

/// Si pasa de ahí se aplica lo que hay, porque un trozo que es TOML no se
/// distingue de haber borrado el resto. En cuanto se acaba, vuelve todo.
#[test]
fn borrar_una_clave_se_aplica_al_segundo_y_cambiarla_no_espera() {
    let both = "[font]\nsize = 20\n[input]\nwin32_input = false\n";
    let mut bench = Bench::new("borrar-clave", Some(both));
    bench.write(&size(20));
    assert!(bench.settle_cut());
    assert!(bench.file.loaded().settings.input.win32_input);
    bench.write(both);
    assert!(bench.settle());
    assert!(!bench.file.loaded().settings.input.win32_input);
    // Cambiar un valor, aunque sea por el de serie, no quita nada.
    bench.write("[font]\nsize = 14\n[input]\nwin32_input = true\n");
    assert!(bench.settle());
    assert_eq!(bench.file.loaded().settings, Settings::default());
}

/// También las que van más adentro: sin esto, la orden de un repositorio y los argumentos
/// de un agente se irían durante un momento cada vez que un editor guarda despacio.
#[test]
fn lo_de_una_seccion_dentro_de_otra_tampoco_se_quita_enseguida() {
    let folder = if cfg!(windows) { r"D:\" } else { "/" };
    let prepare = |name: &str| format!("'{folder}{name}' = \"make\"\n");
    let text = format!(
        "[worktrees.prepare]\n{}{}[agents.codex]\nargs = [\"-a\"]\n[agents.opencode]\nargs = [\"-b\"]\n",
        prepare("uno"),
        prepare("dos"),
    );
    let mut bench = Bench::new("dentro", Some(&text));
    assert_eq!(bench.problems(), []);
    for lost in [prepare("dos"), "args = [\"-b\"]\n".to_owned()] {
        bench.write(&text.replace(&lost, ""));
        assert!(bench.settle_cut(), "{lost}");
        bench.write(&text);
        assert!(bench.settle(), "{lost}");
    }
}

/// Un número cortado también es TOML, y se nota en que la línea no acaba. En un
/// archivo que ya acababa sin salto de línea no quiere decir nada.
#[test]
fn una_ultima_linea_sin_acabar_espera_solo_si_antes_acababa() {
    let lines = |count| format!("[terminal]\nscrollback_lines = {count}");
    let mut bench = Bench::new("sin-acabar", Some(&format!("{}\n", lines(50_000))));
    bench.write(&lines(5_000));
    assert!(bench.settle_cut());
    bench.write(&lines(60_000));
    assert!(bench.settle());
}

/// Con el archivo mal escrito siguen los ajustes de antes, así que lo que se
/// compara es lo escrito entonces: un arreglo a medias tampoco los quita.
#[test]
fn tras_un_error_se_compara_con_lo_ultimo_que_valio() {
    let mut bench = Bench::new("error-y-corte", Some(&size(20)));
    bench.write("[font");
    assert!(bench.settle_cut());
    assert_eq!(bench.size(), 20.0);
    bench.write("[font]\n");
    assert!(bench.settle_cut());
    assert_eq!(bench.size(), 14.0);
}

/// Si se queda a medias y no es TOML, no tira la configuración de antes, y al
/// acabarse de escribir se lee entero.
#[test]
fn un_archivo_mal_escrito_no_tira_la_configuracion_anterior() {
    let mut bench = Bench::new("mal", Some(&size(20)));
    bench.write("[font]\nsize = \"sin cerr");
    assert!(bench.settle_cut());
    assert_eq!(bench.size(), 20.0);
    assert!(bench.file.loaded().is_rejected());
    assert_eq!(bench.problems()[0].kind(), ProblemKind::FileRejected);
    assert_eq!(bench.problems()[0].position().unwrap().line, 2);

    bench.write(&size(30));
    assert!(bench.settle());
    assert_eq!(bench.size(), 30.0);
    assert!(!bench.file.loaded().is_rejected());
    assert_eq!(bench.problems(), []);
}

/// Corregir un archivo dejándolo como estaba no cambia los ajustes, pero sí
/// avisa: el problema ya no está.
#[test]
fn deshacer_un_error_avisa_de_que_ya_no_hay_problema() {
    let mut bench = Bench::new("deshacer", Some(&size(20)));
    bench.write("[font");
    assert!(bench.settle_cut());
    bench.write(&size(20));
    assert!(bench.settle());
    assert_eq!(bench.size(), 20.0);
    assert_eq!(bench.problems(), []);
}

/// Un comentario, un valor que ya valía eso o una clave con su valor de serie
/// no avisan, y no estorban al cambio siguiente.
#[test]
fn un_cambio_que_deja_todo_igual_no_avisa() {
    let mut bench = Bench::new("igual", Some(&size(20)));
    for text in [
        "# un comentario\n[font]\nsize = 20\n",
        "font = { size = 20.0 }\n",
        "[font]\nsize = 20\nfamily = \"Lilex\"\n",
    ] {
        bench.write(text);
        assert!(!bench.settle(), "{text}");
        assert!(!bench.poll(), "{text}");
    }
    bench.write("[font]\nsize = 30\nfamily = \"Lilex\"\n");
    assert!(bench.settle());
}

#[test]
fn lo_que_no_se_puede_leer_se_dice_y_no_tira_lo_anterior() {
    let mut bench = Bench::new("ilegible", Some(&size(20)));
    // Una carpeta con el nombre del archivo.
    fs::remove_file(bench.path()).unwrap();
    fs::create_dir(bench.path()).unwrap();
    assert!(bench.settle_cut());
    assert_eq!(bench.size(), 20.0);
    assert!(bench.file.loaded().is_rejected());
    let message = bench.problems()[0].to_string();
    assert_eq!(
        message,
        "la ruta del archivo de configuración no es la de un archivo; \
         el archivo no se usa hasta que se corrija"
    );
    // Seguir igual no vuelve a avisar.
    for _ in 0..10 {
        assert!(!bench.poll());
    }
    fs::remove_dir(bench.path()).unwrap();
    bench.write(&size(30));
    assert!(bench.settle());
    assert_eq!(bench.size(), 30.0);
}

#[test]
fn un_archivo_enorme_no_se_lee() {
    let mut bench = Bench::new("enorme", Some(&size(20)));
    let limit = usize::try_from(MAX_FILE_BYTES).unwrap();
    let mut text = size(30);
    text.push_str(&"#".repeat(limit - text.len() - 1));
    text.push('\n');
    bench.write(&text);
    assert!(bench.settle());
    assert_eq!(bench.size(), 30.0);
    text.push('\n');
    bench.write(&text);
    assert!(bench.settle_cut());
    assert_eq!(bench.size(), 30.0);
    let message = bench.problems()[0].to_string();
    assert!(message.contains("más de 1 MiB"), "{message}");
    // Y del que no se acaba nunca se lee solo hasta el tope.
    let endless = Observation::read_all(io::repeat(b'#')).unwrap();
    assert_eq!(endless, Observation::Unreadable(Unreadable::TooBig));
}

/// Un fallo de lectura se cuenta en español y con su código, sin la ruta.
#[test]
fn un_fallo_de_lectura_se_cuenta_en_espanol() {
    for (kind, text) in [
        (
            io::ErrorKind::PermissionDenied,
            "no hay permiso, o lo tiene abierto otro programa",
        ),
        (io::ErrorKind::TimedOut, "el sistema devolvió un error"),
    ] {
        let message = Unreadable::from(&io::Error::from(kind))
            .problem()
            .to_string();
        assert!(
            message.starts_with(&format!(
                "no se puede leer el archivo de configuración: {text}"
            )),
            "{message}"
        );
    }
    let with_code = Unreadable::from(&io::Error::from_raw_os_error(5)).problem();
    assert!(with_code.to_string().contains("(código 5)"), "{with_code}");
}
