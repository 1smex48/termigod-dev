//! El programa, lanzado de verdad pero sin que llegue a abrir la ventana.

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;
    use std::process::{Command, Output, Stdio};

    const EXE: &str = env!("CARGO_BIN_EXE_termigod");

    fn run(args: &[&str]) -> Output {
        Command::new(EXE)
            .args(args)
            .stdin(Stdio::null())
            .output()
            .unwrap()
    }

    #[test]
    fn dice_su_version() {
        let output = run(&["--version"]);
        assert!(output.status.success());
        // La pone `build.rs`: la que se dé al compilar o, si no se da, la del paquete.
        let expected = concat!("Termigod ", env!("TERMIGOD_VERSION"), "\n");
        assert_eq!(String::from_utf8(output.stdout).unwrap(), expected);
        assert!(output.stderr.is_empty());
    }

    /// Sin dar ninguna al compilar son la misma, y no se notaría.
    #[test]
    fn nada_usa_la_version_del_paquete_en_lugar_de_la_que_se_da() {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let files = fs::read_dir(source)
            .unwrap()
            .map(|file| file.unwrap().path());
        let using: Vec<_> = files
            .filter(|file| {
                fs::read_to_string(file)
                    .unwrap()
                    .contains("CARGO_PKG_VERSION")
            })
            .collect();
        assert!(using.is_empty(), "{using:?}");
    }

    /// Que la variable cuente y que cambiarla vuelva a compilar. Desde aquí no se puede
    /// compilar otra vez para verlo: se miran las líneas que lo hacen.
    #[test]
    fn el_script_toma_la_version_de_la_variable_y_vuelve_a_compilar_si_cambia() {
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("build.rs");
        let script = fs::read_to_string(script).unwrap();
        for line in [
            r#"println!("cargo::rerun-if-env-changed={}", version::VARIABLE);"#,
            r#"match version::choose(env::var_os(version::VARIABLE), env!("CARGO_PKG_VERSION")) {"#,
            r#"Ok(chosen) => println!("cargo::rustc-env={}={chosen}", version::VARIABLE),"#,
            r#"Err(message) => println!("cargo::error={message}"),"#,
        ] {
            assert!(script.lines().any(|found| found.trim() == line), "{line}");
        }
    }

    #[test]
    fn ensena_la_ayuda() {
        let output = run(&["--help"]);
        assert!(output.status.success());
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(text.contains("\n  --perf-log ARCHIVO "));
        assert!(output.stderr.is_empty());
    }

    #[test]
    fn con_un_argumento_que_no_vale_acaba_con_2_y_dice_cual() {
        let output = run(&["--raro"]);
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        let text = String::from_utf8(output.stderr).unwrap();
        assert!(text.starts_with("termigod: no conozco «--raro»\n"));
        assert!(text.contains("--help"));
    }

    /// Lo que lanza el instalador: con otra cosa que no sea un 0 le dice al usuario que algo
    /// ha ido mal, y con una ventana se queda esperando.
    #[test]
    fn a_los_avisos_del_instalador_contesta_con_un_0_y_no_hace_nada() {
        let home = std::env::temp_dir().join(format!("tg-app-avisos-{}", std::process::id()));
        fs::create_dir(&home).unwrap();
        for hook in [
            "--veloapp-install",
            "--veloapp-updated",
            "--veloapp-obsolete",
            "--veloapp-uninstall",
        ] {
            for rest in [
                &["0.1.0-dev.1"][..],
                &[],
                &["--perf-log", "perf.log", "--data", ".", "--raro"],
            ] {
                let output = Command::new(EXE)
                    .arg(hook)
                    .args(rest)
                    .current_dir(&home)
                    .envs(["APPDATA", "LOCALAPPDATA", "HOME"].map(|name| (name, &home)))
                    .stdin(Stdio::null())
                    .output()
                    .unwrap();
                assert_eq!(output.status.code(), Some(0), "{hook} {rest:?}");
                assert!(output.stdout.is_empty() && output.stderr.is_empty());
            }
        }
        // Ni disposiciones, ni registros, ni nada. Solo se borra vacía.
        fs::remove_dir(&home).unwrap();
    }

    /// Las que copia `build.rs`, con sus licencias.
    #[test]
    fn las_letras_estan_junto_al_programa_tal_como_son() {
        let copies = Path::new(EXE).with_file_name("fonts");
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui/tg-ui/assets/fonts");
        let mut count = 0;
        for folder in ["ibm-plex-sans", "lilex"] {
            for file in fs::read_dir(assets.join(folder)).unwrap() {
                let name = Path::new(folder).join(file.unwrap().file_name());
                let [ours, copy] =
                    [&assets, &copies].map(|from| fs::read(from.join(&name)).unwrap());
                assert!(ours == copy, "{}", name.display());
                count += 1;
            }
        }
        assert_eq!(count, 10);
    }

    /// Lo que copia `build.rs`, y la biblioteca que copia el de `tg-vt-ghostty`.
    #[test]
    fn en_windows_las_bibliotecas_nativas_estan_junto_al_programa() {
        if !cfg!(all(windows, target_arch = "x86_64")) {
            return;
        }
        let folder = Path::new(EXE).parent().unwrap();
        for file in [
            "conpty/conpty.dll",
            "conpty/OpenConsole.exe",
            "ghostty-vt.dll",
        ] {
            assert!(folder.join(file).is_file(), "{file}");
        }
    }

    /// Un recurso del ejecutable: de qué tipo es, qué número lleva y lo que lleva.
    type Resource = (u32, u32, Vec<u8>);

    /// Lo que piden `build.rs` y `main.rs` y Windows lee del archivo antes de arrancarlo.
    struct Header {
        /// 2, sin consola, y 3, con ella.
        subsystem: u16,
        /// La pila del hilo principal, en bytes.
        stack: u64,
        /// Dónde busca Windows las bibliotecas que el programa lleva enlazadas.
        library_folders: u16,
        /// Cómo se llaman esas bibliotecas, en minúsculas.
        libraries: Vec<String>,
        resources: Vec<Resource>,
    }

    /// Lee la cabecera de un ejecutable de 64 bits (formato PE).
    fn header(file: &[u8]) -> Header {
        fn number<const N: usize>(file: &[u8], at: usize) -> [u8; N] {
            file[at..at + N].try_into().unwrap()
        }
        let short = |at| u16::from_le_bytes(number(file, at));
        let long = |at| u32::from_le_bytes(number(file, at)) as usize;
        let start = long(0x3c);
        assert_eq!(&file[start..start + 4], b"PE\0\0");
        let sections = start + 24 + usize::from(short(start + 20));
        let optional = start + 24;
        assert_eq!(short(optional), 0x20b, "no es de 64 bits");
        // Las tablas dan su sitio en la memoria: se busca la sección que lo tiene.
        let place = |address: usize| {
            (0..usize::from(short(start + 6)))
                .map(|index| sections + index * 40)
                .find_map(|section| {
                    let inside = address.checked_sub(long(section + 12))?;
                    (inside < long(section + 16)).then(|| long(section + 20) + inside)
                })
                .unwrap()
        };
        let table = |index: usize| place(long(optional + 112 + index * 8));
        // Una ficha de 20 bytes por biblioteca, y al final, una con todo a cero.
        let libraries = (0..)
            .map(|index| long(table(1) + index * 20 + 12))
            .take_while(|name| *name != 0)
            .map(|name| {
                let name = file[place(name)..].split(|byte| *byte == 0).next();
                String::from_utf8_lossy(name.unwrap()).to_lowercase()
            })
            .collect();
        // Un árbol de tres niveles: el tipo, el número y el idioma. Cada carpeta son 16 bytes y una
        // ficha de 8 por cada cosa: su número, y dónde está, contado desde la primera.
        let root = table(2);
        let inside = |folder: usize| {
            let count = usize::from(short(folder + 12)) + usize::from(short(folder + 14));
            let entries = (0..count).map(move |index| folder + 16 + index * 8);
            entries.map(|entry| (long(entry), root + (long(entry + 4) & 0x7FFF_FFFF)))
        };
        let numbers = inside(root).flat_map(|(kind, folder)| {
            inside(folder).map(move |(number, folder)| (kind, number, folder))
        });
        let resources = numbers.map(|(kind, number, folder)| {
            let (_, data) = inside(folder).next().unwrap();
            let start = place(long(data));
            let bytes = file[start..start + long(data + 4)].to_vec();
            (kind as u32, number as u32, bytes)
        });
        Header {
            resources: resources.collect(),
            subsystem: short(optional + 68),
            stack: u64::from_le_bytes(number(file, optional + 72)),
            library_folders: short(table(10) + 0x4e),
            libraries,
        }
    }

    #[test]
    fn en_windows_el_ejecutable_lleva_lo_que_pide_su_script() {
        if !cfg!(all(windows, target_arch = "x86_64")) {
            return;
        }
        let header = header(&fs::read(EXE).unwrap());
        assert_eq!(header.stack, 8_000_000);
        // Solo la de `release` va sin consola, y `check` no la prueba.
        let subsystem = if cfg!(debug_assertions) { 3 } else { 2 };
        assert_eq!(header.subsystem, subsystem);
        // 0x200 es la carpeta del ejecutable y 0x800, la del sistema: ni la actual ni las del
        // `PATH`, donde puede haber una con el mismo nombre que no es la nuestra. No se prueba
        // lanzando el programa sin su biblioteca, porque Windows lo dice en un diálogo.
        assert_eq!(header.library_folders, 0xa00);
        // Las de Visual C++ no vienen con Windows, y sin ellas no arrancaría.
        let libraries = header.libraries;
        assert!(libraries.iter().any(|name| name == "ghostty-vt.dll"));
        let from_visual_c = ["vcruntime", "msvcp", "concrt"];
        let missing = |name: &String| from_visual_c.iter().any(|start| name.starts_with(start));
        assert!(!libraries.iter().any(missing), "{libraries:?}");
    }

    /// El que dibuja `cargo xtask icon`, entero: las imágenes, que son del tipo 3, y su lista, del
    /// 14 y con el número 1, que es el que pide GPUI para la ventana.
    #[test]
    fn en_windows_el_ejecutable_lleva_el_icono() {
        if !cfg!(all(windows, target_arch = "x86_64")) {
            return;
        }
        let ico = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/termigod.ico");
        let ico = fs::read(ico).unwrap();
        let resources = header(&fs::read(EXE).unwrap()).resources;
        let of = |kind| {
            let of_kind = resources.iter().filter(move |one| one.0 == kind);
            of_kind.map(|(_, number, bytes)| (*number, bytes.as_slice()))
        };
        // Delante de las imágenes van la cabecera, de 6 bytes, y una ficha de 16 por cada una.
        let count = usize::from(ico[4]);
        let images: Vec<_> = of(3).collect();
        assert!(images.iter().map(|one| one.0).eq(1..=count as u32));
        let joined: Vec<_> = images.iter().flat_map(|one| one.1).copied().collect();
        assert!(joined == ico[6 + 16 * count..]);
        let [(1, list)] = of(14).collect::<Vec<_>>()[..] else {
            panic!("no hay un icono con el número 1, o hay más de uno");
        };
        assert_eq!(list[..6], ico[..6]);
        // En la lista, las fichas acaban con el número y no con el sitio.
        for (index, entry) in list[6..].chunks(14).enumerate() {
            let start = 6 + index * 16;
            assert_eq!(entry[..12], ico[start..start + 12]);
            assert_eq!(entry[12..], (index as u16 + 1).to_le_bytes());
        }
        assert_eq!(list.len(), 6 + 14 * count);
    }
}
