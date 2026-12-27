//! La vigilancia con su hilo de verdad y archivos de verdad.
//!
//! Lo que depende del orden exacto de los sondeos (a medio escribir, la misma
//! fecha, un cambio que no cambia nada) se prueba en `src/file/tests.rs` con el
//! reloj en la mano. Aquí nada supone que algo pase deprisa: cada test espera a
//! que ocurra lo que tiene que ocurrir, con un límite que solo se agota si no
//! ocurre nunca.

#[cfg(test)]
mod watch {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::mpsc::{self, Receiver};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use tg_settings::{LoadedSettings, SettingsFile, SettingsWatcher, WatchIntervals};

    /// Hasta cuándo se espera algo que tiene que pasar. Es un tope para no
    /// colgarse, no lo que tarda.
    const LIMIT: Duration = Duration::from_secs(60);

    /// Sondeos rápidos, para que los tests no duren.
    const FAST: WatchIntervals = WatchIntervals {
        poll: Duration::from_millis(5),
        settle: Duration::from_millis(5),
        settle_cut: Duration::from_millis(10),
        reread: Duration::from_millis(20),
    };

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            let name = format!("tg-settings-watch-{}-{label}", std::process::id());
            let path = std::env::temp_dir().join(name);
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn file(&self) -> PathBuf {
            self.0.join("settings.toml")
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn size(value: u32) -> String {
        format!("[font]\nsize = {value}\n")
    }

    fn watch(
        path: &Path,
        intervals: WatchIntervals,
    ) -> (SettingsWatcher, Receiver<LoadedSettings>) {
        let (sender, receiver) = mpsc::channel();
        let watcher = SettingsFile::open(path)
            .watch(intervals, move |loaded| {
                let _ = sender.send(loaded);
            })
            .unwrap();
        (watcher, receiver)
    }

    /// Recoge avisos hasta que llega uno que cumple `wanted`, y los devuelve
    /// todos.
    fn until(
        receiver: &Receiver<LoadedSettings>,
        wanted: impl Fn(&LoadedSettings) -> bool,
    ) -> Vec<LoadedSettings> {
        let deadline = Instant::now() + LIMIT;
        let mut seen = Vec::new();
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match receiver.recv_timeout(left) {
                Ok(loaded) => {
                    let done = wanted(&loaded);
                    seen.push(loaded);
                    if done {
                        return seen;
                    }
                }
                Err(error) => panic!("no llegó lo esperado ({error}); llegó {seen:?}"),
            }
        }
    }

    fn has_size(value: u32) -> impl Fn(&LoadedSettings) -> bool {
        move |loaded| loaded.problems.is_empty() && loaded.settings.font.size.get() == value as f32
    }

    #[test]
    fn avisa_de_cada_cambio_en_orden() {
        let dir = TempDir::new("orden");
        fs::write(dir.file(), size(10)).unwrap();
        let (_watcher, receiver) = watch(&dir.file(), FAST);
        for value in 11..=20 {
            fs::write(dir.file(), size(value)).unwrap();
            until(&receiver, has_size(value));
        }
    }

    /// Una ráfaga de cambios puede juntarse en menos avisos, pero el último
    /// estado llega siempre, y ninguno llega después de uno más nuevo.
    #[test]
    fn el_ultimo_estado_llega_siempre_y_ninguno_llega_tarde() {
        let dir = TempDir::new("rafaga");
        let (watcher, receiver) = watch(&dir.file(), FAST);
        // La familia va detrás del tamaño: si está, el tamaño se leyó entero,
        // aunque se leyera a medio escribir.
        for tenths in 60..=720 {
            let size = f64::from(tenths) / 10.0;
            let text = format!("[font]\nsize = {size}\nfamily = \"Ráfaga\"\n");
            fs::write(dir.file(), text).unwrap();
        }
        let seen: Vec<f32> = until(&receiver, |loaded| loaded.settings.font.size.get() == 72.0)
            .iter()
            .map(|loaded| &loaded.settings.font)
            .filter(|font| font.family.as_str() == "Ráfaga")
            .map(|font| font.size.get())
            .collect();
        assert!(
            seen.is_sorted_by(|before, after| before < after),
            "{seen:?}"
        );
        // Y nada más: al soltar el vigilante, el canal se cierra sin otro
        // aviso.
        drop(watcher);
        assert_eq!(
            receiver.recv_timeout(LIMIT),
            Err(mpsc::RecvTimeoutError::Disconnected)
        );
    }

    /// Ni abrirlo ni guardar un comentario avisan: el primer aviso que llega es
    /// el del cambio de verdad que se hace después.
    #[test]
    fn solo_avisa_de_lo_que_cambia() {
        let dir = TempDir::new("igual");
        fs::write(dir.file(), size(10)).unwrap();
        let (_watcher, receiver) = watch(&dir.file(), FAST);
        // Se guarda renombrando para que no se pueda leer a medio escribir.
        let other = dir.0.join("otro.toml");
        fs::write(&other, format!("{}# un comentario\n", size(10))).unwrap();
        replace(&other, &dir.file());
        // Da ocasión a que se lea el comentario antes del cambio. Si no llega a
        // leerse, el test comprueba menos, pero no falla.
        std::thread::sleep(FAST.reread * 5);
        fs::write(&other, size(11)).unwrap();
        replace(&other, &dir.file());
        let first = receiver.recv_timeout(LIMIT).unwrap();
        assert!(has_size(11)(&first), "{first:?}");
    }

    /// Lo que cambia entre cargar y empezar a vigilar no se pierde.
    #[test]
    fn un_cambio_entre_abrir_y_vigilar_no_se_pierde() {
        let dir = TempDir::new("entre-medias");
        fs::write(dir.file(), size(10)).unwrap();
        let file = SettingsFile::open(dir.file());
        fs::write(dir.file(), size(20)).unwrap();
        let (sender, receiver) = mpsc::channel();
        let _watcher = file
            .watch(FAST, move |loaded| {
                let _ = sender.send(loaded);
            })
            .unwrap();
        until(&receiver, has_size(20));
    }

    /// La vida entera de un archivo: ni la carpeta existe, aparece, se guarda
    /// renombrando, se borra, vuelve, se rompe y se arregla.
    #[test]
    fn sigue_al_archivo_aunque_desaparezca_y_vuelva() {
        let dir = TempDir::new("vida");
        let folder = dir.0.join("config/termigod");
        let path = folder.join("settings.toml");
        let (_watcher, receiver) = watch(&path, FAST);

        fs::create_dir_all(&folder).unwrap();
        fs::write(&path, size(20)).unwrap();
        until(&receiver, has_size(20));

        let temporary = folder.join("settings.toml.nuevo");
        fs::write(&temporary, size(21)).unwrap();
        replace(&temporary, &path);
        until(&receiver, has_size(21));

        fs::remove_file(&path).unwrap();
        until(&receiver, |loaded| *loaded == LoadedSettings::default());

        fs::write(&path, size(22)).unwrap();
        until(&receiver, has_size(22));

        // Renombrando: `fs::write` lo vacía antes de escribir, y si el test se
        // queda parado ahí en medio, vacío es TOML y son los de serie.
        fs::write(&temporary, "[font]\nsize = ").unwrap();
        replace(&temporary, &path);
        let seen = until(&receiver, LoadedSettings::is_rejected);
        assert_eq!(seen.last().unwrap().settings.font.size.get(), 22.0);

        fs::write(&path, size(23)).unwrap();
        until(&receiver, has_size(23));
    }

    /// Renombra encima. En Windows el sistema puede negarse un momento si
    /// alguien tiene abierto el destino, como hace el propio vigilante al
    /// leer; un editor lo reintenta igual.
    fn replace(from: &Path, to: &Path) {
        let deadline = Instant::now() + LIMIT;
        while let Err(error) = fs::rename(from, to) {
            assert!(Instant::now() < deadline, "{error}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Soltar el vigilante despierta a su hilo aunque falte una hora para el
    /// siguiente sondeo. El canal se cierra cuando el hilo acaba, porque la
    /// función que lo tiene se suelta con él.
    #[test]
    fn soltar_el_vigilante_para_su_hilo_sin_esperar_al_sondeo() {
        let dir = TempDir::new("soltar");
        let hour = Duration::from_secs(3_600);
        let slow = WatchIntervals {
            poll: hour,
            settle: hour,
            settle_cut: hour,
            reread: hour,
        };
        let (watcher, receiver) = watch(&dir.file(), slow);
        drop(watcher);
        assert_eq!(
            receiver.recv_timeout(LIMIT),
            Err(mpsc::RecvTimeoutError::Disconnected)
        );
    }

    /// Soltarlo desde la propia función que recibe los avisos no se cuelga.
    #[test]
    fn se_puede_soltar_desde_su_propio_aviso() {
        let dir = TempDir::new("desde-dentro");
        let slot: Arc<Mutex<Option<SettingsWatcher>>> = Arc::default();
        let (sender, receiver) = mpsc::channel();
        let inner = Arc::clone(&slot);
        let mut guard = slot.lock().unwrap();
        *guard = Some(
            SettingsFile::open(dir.file())
                .watch(FAST, move |_| {
                    drop(inner.lock().unwrap().take());
                    let _ = sender.send(());
                })
                .unwrap(),
        );
        drop(guard);
        fs::write(dir.file(), size(20)).unwrap();
        assert_eq!(receiver.recv_timeout(LIMIT), Ok(()));
        assert_eq!(
            receiver.recv_timeout(LIMIT),
            Err(mpsc::RecvTimeoutError::Disconnected)
        );
    }

    /// Soltarlo mientras su función está ocupada tampoco se cuelga: no espera
    /// a que vuelva.
    #[test]
    fn soltarlo_no_espera_a_un_aviso_en_marcha() {
        let dir = TempDir::new("ocupado");
        let (entered, wait_entered) = mpsc::channel();
        let (release, wait_release) = mpsc::channel::<()>();
        let watcher = SettingsFile::open(dir.file())
            .watch(FAST, move |_| {
                let _ = entered.send(());
                // Vuelve cuando el test suelta `release`, después de haber
                // soltado el vigilante.
                let _ = wait_release.recv();
            })
            .unwrap();
        fs::write(dir.file(), size(20)).unwrap();
        assert_eq!(wait_entered.recv_timeout(LIMIT), Ok(()));
        drop(watcher);
        drop(release);
        assert_eq!(
            wait_entered.recv_timeout(LIMIT),
            Err(mpsc::RecvTimeoutError::Disconnected)
        );
    }
}
