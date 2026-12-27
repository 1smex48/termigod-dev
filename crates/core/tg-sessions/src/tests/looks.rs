//! Cuándo se le pregunta a git, y sobre todo cuándo no.

use std::time::Duration;

use tg_agent::AgentId;
use tg_git::Distance;
use tg_term::{ProgramExit, TermUpdate};
use tg_types::SessionId;
use tg_vt::ProgramState::{Blocked, Done, Idle, Working};

use super::world::run;
use crate::{NewSession, Removal, Resume};

const ONE: SessionId = SessionId::new(1);
const TWO: SessionId = SessionId::new(2);

#[test]
fn lo_que_se_ve_de_git() {
    run(async |world| {
        let mut app = world.app().await;
        app.create(1, "menú").await;
        app.settle().await;
        let git = app.info(1).git;
        assert_eq!(git.branch.as_deref(), Some("rama-de-menú"));
        // Se compara con la rama de la que salió.
        assert_eq!(
            git.distance,
            Some(Distance {
                ahead: 2,
                behind: 1
            })
        );
        assert_eq!(git.changes.map(|seen| seen.value), Some(3));
        assert_eq!(git.problem, None);
        // Si el agente ha cambiado de rama, se guarda la última, y es la que se ve al volver
        // hasta que se mire otra vez.
        assert_eq!(app.saved(1)["worktree"]["branch"], "rama-de-menú");
        world.copy_disk("después");
        world.hold("status");
        let mut after = world.app_in("después").await;
        assert_eq!(after.info(1).git.branch.as_deref(), Some("rama-de-menú"));
        assert_eq!(after.info(1).git.changes, None);
        world.let_go("status");

        app.manager
            .create(app.loose_session(2, "repo"))
            .await
            .unwrap();
        app.idle(2).await;
        app.settle().await;
        // En una carpeta del usuario, con la rama a la que siga, que aquí no hay.
        let git = app.info(2).git;
        assert_eq!(
            (git.branch.as_deref(), git.distance),
            (Some("rama-de-repo"), None)
        );
    });
}

#[test]
fn si_git_falla_se_dice_y_se_queda_lo_ultimo() {
    run(async |world| {
        let mut app = world.app().await;
        app.create(1, "menú").await;
        app.settle().await;
        let before = app.info(1).git;
        // Lo mismo da cuál de las dos cosas sea.
        for failing in ["status", "changes"] {
            world.fail(failing, 1);
            app.manager.refresh(ONE);
            app.settle().await;
            let git = app.info(1).git;
            assert!(git.problem.is_some(), "{failing}");
            assert_eq!(git.branch, before.branch);
            assert_eq!(git.changes.is_some(), before.changes.is_some());
            app.manager.refresh(ONE);
            app.settle().await;
            assert_eq!(app.info(1).git.problem, None);
        }
    });
}

/// La raíz espera una respuesta y un hijo sigue escribiendo: el estado no dice que trabaje.
#[test]
fn nunca_se_abren_los_archivos_mientras_algo_trabaja() {
    run(async |world| {
        let mut app = world.app().await;
        let terminal = app.create(1, "menú").await.terminal.unwrap();
        app.settle().await;
        let before = world.calls("changes").len();
        world.report(terminal, &[("hijo", Working), ("", Blocked)]);
        app.settle().await;
        let statuses = world.calls("status").len();
        app.manager.refresh(ONE);
        app.manager.refresh(ONE);
        tokio::time::sleep(Duration::from_secs(600)).await;
        // Ni a mano. La rama, que no los abre, sí.
        assert_eq!(world.calls("changes").len(), before);
        assert!(world.calls("status").len() > statuses);

        world.report(terminal, &[("hijo", Done)]);
        app.settle().await;
        assert_eq!(world.calls("changes").len(), before + 1);
    });
}

/// Se mira por carpeta: que acabe una no quiere decir que la otra haya acabado.
#[test]
fn dos_sesiones_en_la_misma_carpeta() {
    run(async |world| {
        let mut app = world.app().await;
        let one = app.create(1, "menú").await.terminal.unwrap();
        app.manager
            .create(app.loose_session(2, "wt/repo/menú"))
            .await
            .unwrap();
        let two = app.idle(2).await.terminal.unwrap();
        world.report(one, &[("", Working)]);
        world.report(two, &[("", Working)]);
        app.settle().await;
        let before = world.calls("changes").len();
        world.report(one, &[("", Done)]);
        world.exit(one, 0);
        app.settle().await;
        assert_eq!(world.calls("changes").len(), before);
        world.report(two, &[("", Done)]);
        app.settle().await;
        assert_eq!(world.calls("changes").len(), before + 1);
        // Vale para las dos.
        assert_eq!(app.info(1).git, app.info(2).git);
    });
}

/// De uno que no cuenta en qué está no se sabe. El usuario sí lo sabe, que lo está viendo.
#[test]
fn con_un_agente_callado_solo_a_mano() {
    run(async |world| {
        let mut app = world.app().await;
        let new = NewSession {
            agent: AgentId::new("codex").unwrap(),
            ..app.new_session(1, "menú")
        };
        app.manager.create(new).await.unwrap();
        // Y con otra al lado que sí lo cuenta, y que está en reposo.
        app.manager
            .create(app.loose_session(2, "wt/repo/menú"))
            .await
            .unwrap();
        let two = app.idle(2).await.terminal.unwrap();
        world.report(two, &[("", Working), ("", Idle)]);
        tokio::time::sleep(Duration::from_secs(60)).await;
        assert_eq!(world.calls("changes").len(), 0);
        app.manager.refresh(ONE);
        app.settle().await;
        assert_eq!(world.calls("changes").len(), 1);
        // Al acabar ya no hay duda.
        world.exit(app.info(1).terminal.unwrap(), 0);
        app.settle().await;
        assert_eq!(world.calls("changes").len(), 2);
    });
}

/// Ha acabado el agente, y algo que lanzó puede seguir escribiendo.
#[test]
fn con_un_hijo_suelto_tampoco() {
    run(async |world| {
        let mut app = world.app().await;
        let terminal = app.create(1, "menú").await.terminal.unwrap();
        world.report(terminal, &[("", Working)]);
        app.settle().await;
        let before = world.calls("changes").len();
        world.send(
            terminal,
            TermUpdate {
                exit: Some(ProgramExit::Code(0)),
                ..TermUpdate::default()
            },
        );
        tokio::time::sleep(Duration::from_secs(60)).await;
        app.manager.refresh(ONE);
        app.settle().await;
        assert_eq!(world.calls("changes").len(), before);
        // El último ha muerto.
        world.send(
            terminal,
            TermUpdate {
                output_ended: true,
                ..TermUpdate::default()
            },
        );
        app.settle().await;
        assert_eq!(world.calls("changes").len(), before + 1);
    });
}

/// Mientras esperaba su turno ha empezado a trabajar algo.
#[test]
fn se_vuelve_a_comprobar_justo_antes_de_lanzarlo() {
    run(async |world| {
        let mut app = world.app().await;
        let terminal = app.create(1, "menú").await.terminal.unwrap();
        app.settle().await;
        let before = world.calls("changes").len();
        world.hold("status");
        app.manager.refresh(ONE);
        world.wait("status", 3).await;
        world.report(terminal, &[("", Working)]);
        app.until("que trabaje", |now| now.list[0].is_working).await;
        world.let_go("status");
        tokio::time::sleep(Duration::from_secs(60)).await;
        assert_eq!(world.calls("changes").len(), before);
        world.report(terminal, &[("", Idle)]);
        app.settle().await;
        assert_eq!(world.calls("changes").len(), before + 1);
    });
}

/// Una que se está lanzando puede ponerse a trabajar en cualquier momento.
#[test]
fn al_abrir_la_app_no_se_miran_las_que_se_van_a_reanudar() {
    run(async |world| {
        let mut app = world.app().await;
        app.create(1, "menú").await;
        app.create(2, "ayuda").await;
        app.manager.archive(TWO).await.unwrap();
        app.manager.shutdown().await;
        let before = world.calls("changes").len();
        world.hold("open");
        let app = world.start_in("sesiones");
        let restored = app.manager.restore_all();
        world.wait("open", 3).await;
        tokio::time::sleep(Duration::from_secs(5)).await;
        let looked = world.calls("changes").split_off(before);
        // Antes de ponerse a reanudar pudo mirarse una vez; las archivadas, nunca.
        assert!(looked.len() <= 1, "{looked:?}");
        assert!(looked.iter().all(|call| call == "changes wt/repo/menú"));
        app.manager.refresh(ONE);
        app.settle().await;
        assert_eq!(world.calls("changes").len(), before + looked.len());
        world.let_go("open");
        restored.await;
    });
}

/// Con el git de la propia app mirando la carpeta, Windows no dejaría borrarla.
#[test]
fn quitar_espera_a_que_se_acabe_de_mirar_y_no_se_vuelve_a_mirar() {
    run(async |world| {
        let mut app = world.app().await;
        app.create(1, "menú").await;
        app.manager.stop(ONE).await.unwrap();
        app.settle().await;
        world.hold("changes");
        let before = world.calls("changes").len();
        app.manager.refresh(ONE);
        world.wait("changes", before + 1).await;
        let removed = app
            .manager
            .remove(ONE, Removal::Folder(tg_worktree::RemoveMode::Safe));
        app.manager.refresh(ONE);
        app.settle_blocked().await;
        assert_eq!(world.calls("remove"), [""; 0]);
        world.let_go("changes");
        removed.await.unwrap();
        app.settle().await;
        assert_eq!(world.calls("remove").len(), 1);
        assert_eq!(world.calls("changes").len(), before + 1);
    });
}

/// La sesión sigue ahí mientras se cierra su terminal, que es después de borrar la carpeta.
#[test]
fn una_carpeta_que_ya_no_esta_no_se_mira() {
    run(async |world| {
        let mut app = world.app().await;
        app.create(1, "menú").await;
        world.exit(app.info(1).terminal.unwrap(), 0);
        app.settle().await;
        let (looks, closed) = (world.calls("changes").len(), world.calls("close").len());
        world.hold("close");
        let removed = app
            .manager
            .remove(ONE, Removal::Folder(tg_worktree::RemoveMode::Safe));
        world.wait("close", closed + 1).await;
        assert_eq!(world.calls("remove").len(), 1);
        app.manager.refresh(ONE);
        app.settle().await;
        assert_eq!(world.calls("changes").len(), looks);
        world.let_go("close");
        removed.await.unwrap();
    });
}

/// Ni cincuenta hilos, ni cincuenta git.
#[test]
fn cincuenta_sesiones() {
    run(async |world| {
        let mut app = world.app().await;
        for id in 1..=50 {
            app.create(id, &format!("tarea-{id}")).await;
        }
        app.manager.shutdown().await;
        // Ninguna consulta acaba: las que hay son las que caben.
        world.hold("status");
        let before = world.calls("status").len();
        let mut app = world.app().await;
        world.wait("status", before + 2).await;
        app.settle_blocked().await;
        assert_eq!(world.calls("status").len(), before + 2);
        app.manager.restore_all().await;
        for id in 1..=50 {
            app.idle(id).await;
        }
        world.let_go("status");
        app.settle().await;
        let now = app.watch.now();
        assert_eq!(now.list.len(), 50);
        // Son todas del mismo repositorio.
        assert_eq!(world.read_disk()["worktrees"].as_array().unwrap().len(), 1);
        assert!(now.list.iter().all(|session| session.git.changes.is_some()));
        assert_eq!(world.most_asking(), 2);
        app.manager.shutdown().await;
    });
}

/// La carpeta de una sesión sin worktree puede ser cualquiera del repositorio: hay que preguntar
/// de cuál es.
#[test]
fn al_abrir_se_averigua_de_que_copia_es_una_carpeta_del_usuario() {
    run(async |world| {
        std::fs::create_dir(world.path("repo/web")).unwrap();
        let app = world.app().await;
        for (id, folder) in [(1, "repo/web"), (2, "suelta"), (3, "repo/web")] {
            app.manager
                .create(app.loose_session(id, folder))
                .await
                .unwrap();
        }
        app.manager.archive(SessionId::new(3)).await.unwrap();
        app.manager.shutdown().await;
        world.take_log();
        let mut app = world.app().await;
        app.settle().await;
        assert_eq!(app.info(1).git.branch.as_deref(), Some("rama-de-repo"));
        assert_eq!(app.info(2).git, crate::GitInfo::default());
        // La que no estaba en git no se vuelve a preguntar, salvo a mano. Y la archivada no se ve.
        assert_eq!(world.calls("repository"), ["repository repo/web"]);
        app.manager.refresh(TWO);
        app.settle().await;
        assert_eq!(world.calls("repository").len(), 2);

        // Si no se puede saber, se dice en la sesión.
        app.manager.shutdown().await;
        world.fail("repository", 1);
        let mut app = world.app().await;
        app.settle().await;
        assert!(app.info(1).git.problem.is_some());
        app.manager.resume(ONE, Resume::New).await.unwrap();
        app.settle().await;
        assert_eq!(app.info(1).git.branch.as_deref(), Some("rama-de-repo"));
    });
}

/// Una carpeta sin git en la que el agente crea un proyecto, que es de lo más corriente, y otra
/// sesión que se abre después al lado: de la primera no se sabe que está en el repositorio.
#[test]
fn una_que_trabaja_donde_despues_hay_un_repositorio() {
    run(async |world| {
        let mut app = world.app().await;
        app.manager
            .create(app.loose_session(1, "suelta"))
            .await
            .unwrap();
        let one = app.idle(1).await.terminal.unwrap();
        world.git_init("suelta");
        world.report(one, &[("", Working)]);
        app.manager
            .create(app.loose_session(2, "suelta"))
            .await
            .unwrap();
        app.idle(2).await;
        app.manager.refresh(TWO);
        tokio::time::sleep(Duration::from_secs(60)).await;
        assert!(app.info(1).is_working);
        assert_eq!(world.calls("changes"), [""; 0]);
        // La rama, sí.
        assert_eq!(app.info(2).git.branch.as_deref(), Some("rama-de-suelta"));
        world.report(one, &[("", Idle)]);
        app.settle().await;
        assert_eq!(world.calls("changes"), ["changes suelta"]);
    });
}

/// Git no contesta mientras se lanza una: no se sabe en qué copia trabaja, y puede ser esta.
#[test]
fn una_que_trabaja_y_no_se_sabe_en_que_copia() {
    run(async |world| {
        std::fs::create_dir(world.path("repo/web")).unwrap();
        let mut app = world.app().await;
        app.manager
            .create(app.loose_session(1, "repo"))
            .await
            .unwrap();
        app.idle(1).await;
        app.manager.stop(ONE).await.unwrap();
        app.settle().await;
        world.fail("repository", usize::MAX);
        app.manager
            .create(app.loose_session(2, "repo/web"))
            .await
            .unwrap();
        let two = app.idle(2).await.terminal.unwrap();
        world.report(two, &[("", Working)]);
        app.settle().await;
        let before = world.calls("changes").len();
        app.manager.refresh(ONE);
        tokio::time::sleep(Duration::from_secs(60)).await;
        assert_eq!(world.calls("changes").len(), before);
        // Se dice, y se vuelve a preguntar con cada cosa que le pasa.
        assert!(app.info(2).git.problem.is_some());
        world.fail("repository", 0);
        world.report(two, &[("", Idle)]);
        app.settle().await;
        assert_eq!(app.info(2).git, app.info(1).git);
        assert_eq!(app.info(2).git.problem, None);
        assert_eq!(world.calls("changes").len(), before + 1);
    });
}

/// Un agente trabaja también más abajo de donde se lanza, aunque ahí empiece otro repositorio:
/// Claude Code hace worktrees dentro del suyo.
#[test]
fn una_que_trabaja_en_la_carpeta_de_encima() {
    run(async |world| {
        std::fs::create_dir(world.path("suelta/web")).unwrap();
        world.git_init("suelta/web");
        let mut app = world.app().await;
        for (id, folder) in [(1, "suelta"), (2, "suelta/web"), (3, "repo")] {
            app.manager
                .create(app.loose_session(id, folder))
                .await
                .unwrap();
            app.idle(id).await;
        }
        app.settle().await;
        let before = world.calls("changes").len();
        world.report(app.info(1).terminal.unwrap(), &[("", Working)]);
        app.settle().await;
        for id in 1..=3 {
            app.manager.refresh(SessionId::new(id));
        }
        app.settle().await;
        // En la que no tiene nada que ver se mira.
        assert_eq!(world.calls("changes")[before..], ["changes repo"]);
    });
}

/// Una vez que git no contesta no puede hacer que la carpeta de la sesión pase por otra copia: en
/// `repo/web`, `git status` abre los archivos de todo `repo`.
#[test]
fn si_git_falla_al_abrir_no_se_inventa_la_copia() {
    run(async |world| {
        for name in ["repo/web", "repo/api"] {
            std::fs::create_dir(world.path(name)).unwrap();
        }
        let app = world.app().await;
        app.manager
            .create(app.loose_session(1, "repo/web"))
            .await
            .unwrap();
        app.manager.stop(ONE).await.unwrap();
        app.manager.shutdown().await;
        world.fail("repository", 1);
        let mut app = world.app().await;
        app.settle().await;
        assert!(app.info(1).git.problem.is_some());
        // Mientras contesta, lo que se pida se junta en una vez más.
        world.fail("repository", 2);
        world.hold("repository");
        let asked = world.calls("repository").len();
        for _ in 0..3 {
            app.manager.refresh(ONE);
        }
        world.wait("repository", asked + 1).await;
        app.settle_blocked().await;
        assert_eq!(world.calls("repository").len(), asked + 1);
        world.let_go("repository");
        app.settle().await;
        assert_eq!(world.calls("repository").len(), asked + 2);
        // Y al lanzarla lo pregunta quien la lanza, y nadie más.
        app.manager.resume(ONE, Resume::New).await.unwrap();
        app.settle().await;
        assert_eq!(world.calls("repository").len(), asked + 3);
        app.manager.stop(ONE).await.unwrap();
        app.manager.shutdown().await;

        world.fail("repository", 1);
        let mut app = world.app().await;
        app.settle().await;
        app.manager
            .create(app.loose_session(2, "repo/api"))
            .await
            .unwrap();
        let two = app.idle(2).await.terminal.unwrap();
        world.report(two, &[("", Working)]);
        app.settle().await;
        let before = world.calls("changes").len();
        app.manager.refresh(ONE);
        app.settle().await;
        assert_eq!(world.calls("changes").len(), before);
        assert_eq!(app.info(1).git.branch.as_deref(), Some("rama-de-repo"));
    });
}
