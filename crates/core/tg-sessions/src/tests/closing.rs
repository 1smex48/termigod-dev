//! Parar, archivar, quitar y cerrar la app.

use std::time::Duration;

use tg_term::{ProgramExit, TermUpdate};
use tg_types::{SessionId, SessionState};
use tg_vt::ProgramState::Working;
use tg_worktree::RemoveMode;
use tokio::time::Instant;

use super::world::{App, run};
use crate::{Can, Error, Phase, Removal, Resume, Stopped};

const ONE: SessionId = SessionId::new(1);
const TWO: SessionId = SessionId::new(2);
const SAFE: Removal = Removal::Folder(RemoveMode::Safe);

fn ended(code: i32) -> Phase {
    Phase::Agent(SessionState::Ended {
        exit_code: Some(code),
    })
}

/// Con el agente acabado y su terminal abierto.
async fn finished(app: &mut App) {
    let info = app.create(1, "menú").await;
    app.world.exit(info.terminal.unwrap(), 0);
    app.until_phase(1, ended(0)).await;
    app.world.take_log();
}

#[test]
fn parar_es_pedirlo_esperar_su_plazo_y_cerrar() {
    run(async |world| {
        let mut app = world.app().await;
        app.create(1, "menú").await;
        world.take_log();
        let start = Instant::now();
        let stopped = app.manager.stop(ONE);
        // Mientras se para no se puede pedir otra cosa.
        assert_eq!(app.info(1).can, Can::default());
        assert_eq!(app.manager.stop(ONE).await, Err(Error::Busy));
        stopped.await.unwrap();
        // No ha hecho caso: el plazo entero, desde el primer paso.
        assert_eq!(start.elapsed(), Duration::from_secs(3));
        assert_eq!(
            world.take_log(),
            ["press term-1", "press term-1", "close term-1"]
        );
        let info = app.info(1);
        assert_eq!((&info.phase, info.terminal), (&ended(1), None));
        assert!(info.can.resume && info.can.archive && info.can.remove && !info.can.stop);
        app.settle().await;
        assert_eq!(app.saved(1)["launch"]["running"], false);
        // Otra vez no es un error.
        app.manager.stop(ONE).await.unwrap();
        assert_eq!(world.take_log(), [""; 0]);
        let unknown = SessionId::new(7);
        let failed = app.manager.stop(unknown).await;
        assert_eq!(failed, Err(Error::NoSession(unknown)));
    });
}

#[test]
fn los_pasos_se_dejan_en_cuanto_sale() {
    run(async |world| {
        let mut app = world.app().await;
        app.create(1, "menú").await;
        world.take_log();
        // Sale con el primero.
        world.fail("press", 1);
        let start = Instant::now();
        app.manager.stop(ONE).await.unwrap();
        assert!(start.elapsed() < Duration::from_millis(400));
        // Se cierra igual: es lo que mata a lo que haya dejado suelto.
        assert_eq!(world.take_log(), ["press term-1", "close term-1"]);
        assert_eq!(app.info(1).phase, ended(0));
    });
}

/// Que se pare a petición suya se apunta antes de pararla.
#[test]
fn si_la_app_muere_mientras_para_una_no_se_reanuda() {
    run(async |world| {
        let mut app = world.app().await;
        app.create(1, "menú").await;
        world.hold("close");
        let _stopped = app.manager.stop(ONE);
        // El plazo que se le da para salir.
        tokio::time::sleep(Duration::from_secs(4)).await;
        world.wait("close", 1).await;
        app.settle().await;
        assert_eq!(app.saved(1)["launch"]["running"], false);
    });
}

/// Quien abre los terminales ya no sabe de ese: no va a contar cómo acaba.
#[test]
fn un_terminal_que_no_se_puede_cerrar_no_deja_la_sesion_atascada() {
    run(async |world| {
        let mut app = world.app().await;
        app.create(1, "menú").await;
        world.fail("close", 1);
        app.manager.stop(ONE).await.unwrap();
        let info = app.info(1);
        let why = Error::Terminal("no existe".to_owned());
        assert_eq!(info.phase, Phase::Stopped(Stopped::Failed(why)));
        assert!(info.can.resume && info.terminal.is_none());
    });
}

/// Algo de lo que lanzó no se deja matar, y el terminal sigue cerrándose. Hasta que acabe, en la
/// carpeta queda algo vivo.
#[test]
fn si_algo_no_se_deja_matar_se_espera_a_que_acabe() {
    run(async |world| {
        let mut app = world.app().await;
        let terminal = app.create(1, "menú").await.terminal.unwrap();
        world.fail("kill", 1);
        let stopped = app.manager.stop(ONE);
        // El plazo que se le da para salir, y un rato más.
        tokio::time::sleep(Duration::from_secs(8)).await;
        world.wait("close", 1).await;
        app.settle().await;
        let info = app.info(1);
        assert_eq!((info.terminal, info.can), (Some(terminal), Can::default()));
        let end = TermUpdate {
            exit: Some(ProgramExit::Code(1)),
            output_ended: true,
            ended: true,
            ..TermUpdate::default()
        };
        world.send(terminal, end);
        stopped.await.unwrap();
        let info = app.info(1);
        let why = Error::Terminal("algo no se deja matar".to_owned());
        assert_eq!(info.phase, Phase::Stopped(Stopped::Failed(why)));
        assert!(info.can.resume && info.terminal.is_none());
    });
}

#[test]
fn archivar_la_para_y_la_aparta() {
    run(async |world| {
        let mut app = world.app().await;
        app.create(1, "menú").await;
        tokio::time::sleep(Duration::from_secs(60)).await;
        world.take_log();
        app.manager.archive(ONE).await.unwrap();
        assert_eq!(world.take_log().last().unwrap(), "close term-1");
        let info = app.info(1);
        assert!(info.archived && info.terminal.is_none());
        assert!(info.can.resume && info.can.remove && !info.can.archive);
        app.settle().await;
        let disk = app.saved(1);
        assert_eq!(
            (&disk["archived"], &disk["launch"]["running"]),
            (&true.into(), &false.into())
        );
        assert!(world.path("wt/repo/menú").exists());
        // Otra vez no hace nada, y volver a lanzarla la saca.
        app.manager.archive(ONE).await.unwrap();
        app.manager.resume(ONE, Resume::Previous).await.unwrap();
        assert!(!app.info(1).archived);
    });
}

#[test]
fn quitarla_quita_su_carpeta() {
    run(async |world| {
        let mut app = world.app().await;
        app.create(1, "menú").await;
        // En marcha no se puede.
        assert_eq!(app.manager.remove(ONE, SAFE).await, Err(Error::Busy));
        world.exit(app.info(1).terminal.unwrap(), 0);
        app.until_phase(1, ended(0)).await;
        world.take_log();
        app.manager.remove(ONE, SAFE).await.unwrap();
        let expected = ["remove wt/repo/menú sin perder", "close term-1"];
        assert_eq!(world.take_log(), expected);
        assert!(!world.path("wt/repo/menú").exists());
        app.settle().await;
        let now = app.watch.now();
        assert_eq!((now.list.len(), now.leftovers.len()), (0, 0));
        assert_eq!(world.read_disk()["sessions"], serde_json::json!([]));
        // Se sigue mirando ahí si queda alguna suelta.
        assert_eq!(world.read_disk()["worktrees"].as_array().unwrap().len(), 1);
    });
}

/// Preguntar no puede costar lo último que dijo el agente, que no está en ningún otro sitio.
#[test]
fn si_se_perderia_algo_no_se_toca_ni_el_terminal() {
    run(async |world| {
        let mut app = world.app().await;
        finished(&mut app).await;
        let before = app.info(1);
        world.fail("remove", 1);
        let failed = app.manager.remove(ONE, SAFE).await;
        let Err(Error::Worktree(tg_worktree::Error::WouldLose(losses))) = failed else {
            panic!("no dice lo que se perdería: {failed:?}");
        };
        let after = app.info(1);
        assert_eq!(
            (after.terminal, after.phase),
            (before.terminal, before.phase)
        );
        assert!(after.can.remove);

        // Ha dicho que sí: primero muere lo que quede, que podría seguir escribiendo.
        world.take_log();
        let confirmed = Removal::Folder(RemoveMode::Discard(losses));
        app.manager.remove(ONE, confirmed).await.unwrap();
        let expected = ["close term-1", "remove wt/repo/menú confirmado"];
        assert_eq!(world.take_log(), expected);
        assert_eq!(app.watch.now().list.len(), 0);
    });
}

/// El agente ha acabado, y algo que lanzó sigue en su terminal.
#[test]
fn con_algo_vivo_se_cierra_antes_de_quitarla() {
    run(async |world| {
        let mut app = world.app().await;
        let info = app.create(1, "menú").await;
        world.send(
            info.terminal.unwrap(),
            TermUpdate {
                exit: Some(ProgramExit::Code(0)),
                ..TermUpdate::default()
            },
        );
        app.until_phase(1, ended(0)).await;
        world.take_log();
        app.manager.remove(ONE, SAFE).await.unwrap();
        let expected = ["close term-1", "remove wt/repo/menú sin perder"];
        assert_eq!(world.take_log(), expected);
    });
}

/// Lo que lanzó el agente se puede haber soltado del terminal y tener abierta la carpeta: decirle
/// al usuario que cierre un programa que no ve no sirve de nada.
#[test]
fn si_algo_tiene_abierta_la_carpeta_se_cierra_el_terminal_y_se_prueba_otra_vez() {
    run(async |world| {
        let mut app = world.app().await;
        finished(&mut app).await;
        world.fail("open file", 1);
        app.manager.remove(ONE, SAFE).await.unwrap();
        let removed = "remove wt/repo/menú sin perder";
        assert_eq!(world.take_log(), [removed, "close term-1", removed]);

        // Si después sigue, es otro programa, y se dice.
        app.create(2, "ayuda").await;
        app.manager.stop(TWO).await.unwrap();
        world.fail("open file", 1);
        let failed = app.manager.remove(TWO, SAFE).await;
        assert!(matches!(
            failed,
            Err(Error::Worktree(tg_worktree::Error::Open(_)))
        ));
        assert!(app.info(2).can.remove);
    });
}

/// Git ya no la conoce, y no se podría quitar nunca.
#[test]
fn si_queda_algo_por_borrar_se_dice_y_la_sesion_se_va() {
    run(async |world| {
        let mut app = world.app().await;
        finished(&mut app).await;
        world.fail("leave behind", 1);
        let left = app.manager.remove(ONE, SAFE).await;
        assert!(matches!(
            left,
            Err(Error::Worktree(tg_worktree::Error::LeftBehind(_)))
        ));
        assert_eq!(app.watch.now().list.len(), 0);
    });
}

/// La salida cuando la carpeta no se puede quitar. No se olvida: sale como una que sobra.
#[test]
fn quitar_solo_la_sesion() {
    run(async |world| {
        let mut app = world.app().await;
        finished(&mut app).await;
        app.manager.remove(ONE, Removal::KeepFolder).await.unwrap();
        assert_eq!(world.take_log(), ["close term-1"]);
        assert_eq!(app.watch.now().list.len(), 0);
        let now = app
            .until("la carpeta", |now| !now.leftovers.is_empty())
            .await;
        assert_eq!(now.leftovers[0].id.path, world.path("wt/repo/menú"));
        assert!(world.path("wt/repo/menú").exists());
    });
}

/// El usuario ha cambiado la raíz de los worktrees en los ajustes, y los que había siguen en la
/// suya.
#[test]
fn lo_de_la_raiz_de_antes_se_sigue_pudiendo_usar_y_quitar() {
    run(async |world| {
        let mut app = world.app().await;
        app.create(1, "menú").await;
        app.create(2, "ayuda").await;
        app.manager.stop(TWO).await.unwrap();
        app.set_root("corta");
        // Se apunta que se usa: si la está quitando otra ventana, se nota.
        world.fail("claim", 1);
        let resumed = app.manager.resume(TWO, Resume::Previous).await;
        let in_use = tg_worktree::Error::InUse(world.path("wt/repo/ayuda"));
        assert_eq!(resumed, Err(in_use.into()));
        world.take_log();
        app.manager.resume(TWO, Resume::Previous).await.unwrap();
        // Y ahí tampoco se busca un agente.
        assert_eq!(
            world.calls("without"),
            ["without corta repo wt wt/repo/ayuda"]
        );

        app.manager.stop(TWO).await.unwrap();
        app.manager.remove(TWO, SAFE).await.unwrap();
        assert!(!world.path("wt/repo/ayuda").exists());
        app.manager.stop(ONE).await.unwrap();
        app.manager.remove(ONE, Removal::KeepFolder).await.unwrap();
        let now = app
            .until("la carpeta", |now| !now.leftovers.is_empty())
            .await;
        let left = now.leftovers[0].id.clone();
        app.manager
            .remove_leftover(left, RemoveMode::Safe)
            .await
            .unwrap();
        assert!(!world.path("wt/repo/menú").exists());
        // La nueva va en la de ahora.
        app.create(3, "otra").await;
        assert!(world.path("corta/repo/otra").exists());
    });
}

/// La carpeta de cada worktree sale sin enlaces aunque la raíz de los ajustes los lleve, y hay
/// que saber de cuál es cuando ya se ha cambiado.
#[test]
fn y_tambien_si_la_raiz_de_antes_llevaba_por_un_enlace() {
    run(async |world| {
        std::fs::create_dir(world.path("larga")).unwrap();
        let mut app = world.app().await;
        app.set_root(&world.other_way("larga"));
        app.create(1, "menú").await;
        assert_eq!(app.info(1).folder, Some(world.path("larga/repo/menú")));
        app.manager.stop(ONE).await.unwrap();
        app.manager.shutdown().await;

        let mut app = world.app().await;
        world.fail("claim", 1);
        let resumed = app.manager.resume(ONE, Resume::Previous).await;
        let in_use = tg_worktree::Error::InUse(world.path("larga/repo/menú"));
        assert_eq!(resumed, Err(in_use.into()));
        app.manager.remove(ONE, SAFE).await.unwrap();
        assert!(!world.path("larga/repo/menú").exists());
        let now = app.watch.now();
        assert_eq!((now.list.len(), now.leftovers.len()), (0, 0));
    });
}

/// La segunda se lanzó cuando git no contestaba, y no hay quien tenga apuntado que la usa.
#[test]
fn no_se_quita_una_carpeta_en_la_que_trabaja_otra() {
    run(async |world| {
        let mut app = world.app().await;
        app.create(1, "menú").await;
        app.manager.stop(ONE).await.unwrap();
        std::fs::create_dir(world.path("wt/repo/menú/web")).unwrap();
        world.fail("repository", usize::MAX);
        app.manager
            .create(app.loose_session(2, "wt/repo/menú/web"))
            .await
            .unwrap();
        let in_use = tg_worktree::Error::InUse(world.path("wt/repo/menú"));
        let refused = app.manager.remove(ONE, SAFE).await;
        assert_eq!(refused, Err(in_use.into()));
        assert_eq!(world.calls("remove"), [""; 0]);
        assert!(app.info(1).can.remove);
        // Acabada, aunque su terminal siga abierto, sí.
        world.exit(app.info(2).terminal.unwrap(), 0);
        app.until_phase(2, ended(0)).await;
        app.manager.remove(ONE, SAFE).await.unwrap();
    });
}

#[test]
fn la_carpeta_del_usuario_no_se_toca() {
    run(async |world| {
        let app = world.app().await;
        app.manager
            .create(app.loose_session(1, "suelta"))
            .await
            .unwrap();
        app.manager.stop(ONE).await.unwrap();
        app.manager.remove(ONE, SAFE).await.unwrap();
        assert!(world.path("suelta").exists());
        assert_eq!(world.calls("remove"), [""; 0]);
    });
}

#[test]
fn cerrar_la_app_las_cierra_a_la_vez_y_se_reanudan() {
    run(async |world| {
        let mut app = world.app().await;
        app.create(1, "menú").await;
        app.create(2, "ayuda").await;
        app.create(3, "parada").await;
        app.manager.stop(SessionId::new(3)).await.unwrap();
        world.report(app.info(2).terminal.unwrap(), &[("", Working)]);
        app.settle().await;
        let asked = world.calls("status").len();
        let start = Instant::now();
        let closed = app.manager.shutdown();
        // Desde que se pide, nada empieza.
        let new = app.new_session(4, "tarde");
        assert_eq!(app.manager.create(new).await, Err(Error::Closing));
        assert_eq!(app.info(1).can, Can::default());
        closed.await;
        assert_eq!(start.elapsed(), Duration::from_secs(3));
        assert_eq!(world.calls("close").len(), 3);
        // Ya no hay a quién enseñárselo.
        app.settle().await;
        assert_eq!(world.calls("status").len(), asked);
        let launch = |id| app.saved(id)["launch"].clone();
        assert_eq!(launch(1)["running"], true);
        // Lo que se sabe de si trabajó sí es definitivo.
        assert_eq!(launch(1)["worked"], false);
        assert_eq!(launch(2)["worked"], true);
        assert_eq!(launch(3)["running"], false);

        let mut app = world.app().await;
        app.manager.restore_all().await;
        let phase = |app: &mut App, id| app.info(id).phase;
        assert_eq!(phase(&mut app, 1), Phase::Agent(SessionState::Unknown));
        assert_eq!(phase(&mut app, 2), Phase::Agent(SessionState::Unknown));
        assert_eq!(phase(&mut app, 3), Phase::Stopped(Stopped::Closed));
    });
}

/// La que estaba naciendo acaba de nacer, y se cierra como las demás.
#[test]
fn cerrar_la_app_mientras_nace_un_agente() {
    run(async |world| {
        let app = world.app().await;
        world.hold("open");
        let created = app.manager.create(app.new_session(1, "menú"));
        world.wait("open", 1).await;
        let closed = app.manager.shutdown();
        app.settle().await;
        world.let_go("open");
        assert!(created.await.is_ok());
        closed.await;
        assert_eq!(world.calls("close"), ["close term-1"]);
        assert_eq!(app.saved(1)["launch"]["running"], true);
    });
}

/// El usuario quería lanzarla, y no le ha dado tiempo.
#[test]
fn cerrar_la_app_mientras_se_busca_el_agente_de_una() {
    run(async |world| {
        let mut app = world.app().await;
        app.create(1, "menú").await;
        app.manager.stop(ONE).await.unwrap();
        world.hold("detect");
        let resumed = app.manager.resume(ONE, Resume::Previous);
        world.wait("detect", 2).await;
        let closed = app.manager.shutdown();
        assert_eq!(resumed.await, Err(Error::Closing));
        closed.await;
        assert_eq!(app.saved(1)["launch"]["running"], true);
    });
}

#[test]
fn cerrar_una_app_sin_sesiones() {
    run(async |world| {
        let app = world.start_in("sesiones");
        app.manager.shutdown().await;
        // Y otra vez. Nada de lo que se pida después se queda esperando.
        app.manager.shutdown().await;
        app.manager.restore_all().await;
        let refused = app.manager.resume(ONE, Resume::New).await;
        assert_eq!(refused, Err(Error::Closing));
        // No se las queda después de cerrarse.
        let other = world.app().await;
        other.manager.shutdown().await;
    });
}
