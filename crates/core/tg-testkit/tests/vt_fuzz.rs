//! El binario `vt-fuzz` con el backend de este sistema: unas pocas vueltas, los
//! argumentos y los códigos. Que un fallo se encuentra y se repite lo miran los
//! tests de `arnes/long.rs`, con el juguete.
//!
//! Solo se compila con la feature `vt-fuzz`: `cargo xtask check` la enciende.

#[cfg(test)]
mod tests {
    use std::process::{Command, Output};

    fn vt_fuzz(args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_vt-fuzz"))
            .args(args)
            .output()
            .unwrap()
    }

    fn text(bytes: &[u8]) -> String {
        String::from_utf8(bytes.to_vec()).unwrap()
    }

    /// Pocas y siempre las mismas: que no falle hoy uno que ayer pasaba. Las
    /// largas son las de la noche.
    #[test]
    fn unas_pocas_vueltas_pasan_en_los_sistemas_que_tienen_backend() {
        let output = vt_fuzz(&["--seed", "1000", "--rounds", "4"]);
        let said = text(&output.stdout);
        let has_backend = cfg!(any(
            all(windows, target_arch = "x86_64"),
            all(
                target_os = "linux",
                target_arch = "x86_64",
                target_env = "gnu"
            ),
            all(target_os = "macos", target_arch = "aarch64"),
        ));
        if !has_backend {
            assert_eq!(output.status.code(), Some(1), "{said}");
            assert!(said.contains("no hay ninguno para este sistema"), "{said}");
            return;
        }
        assert_eq!(output.status.code(), Some(0), "{said}");
        assert!(said.contains("4 vueltas, desde la semilla 1000"), "{said}");
        assert!(said.contains("vt-fuzz: pasa: 4 vueltas, "), "{said}");
        // Lo que se dicen los dos procesos no sale.
        assert!(!said.contains('@'), "{said}");
    }

    #[test]
    fn sin_un_tiempo_ni_unas_vueltas_es_un_error_de_uso() {
        for (args, problem) in [
            (&[][..], "hace falta"),
            (&["--worker"], "hace falta"),
            (&["--minutes"], "a `--minutes` le falta"),
            (&["--rounds", "2", "algo"], "no se entiende «algo»"),
        ] {
            let output = vt_fuzz(args);
            let said = text(&output.stderr);
            assert_eq!(output.status.code(), Some(2), "{args:?}: {said}");
            assert!(said.contains(problem), "{args:?}: {said}");
            assert!(said.contains("Uso: vt-fuzz"), "{args:?}: {said}");
            assert_eq!(text(&output.stdout), "", "{args:?}");
        }
    }

    #[test]
    fn la_ayuda_dice_las_opciones() {
        let output = vt_fuzz(&["--help"]);
        assert_eq!(output.status.code(), Some(0));
        let said = text(&output.stdout);
        for part in ["Uso: vt-fuzz", "--minutes", "--rounds", "--seed"] {
            assert!(said.contains(part), "falta «{part}» en {said}");
        }
    }
}
