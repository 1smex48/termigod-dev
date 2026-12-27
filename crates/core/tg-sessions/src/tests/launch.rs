//! Lanzar y reanudar: qué conversación se abre, qué se guarda, y seguir a un agente hasta que
//! acaba.

use std::time::Duration;

use tg_agent::{AgentId, Opening};
use tg_term::{ProgramExit, TermUpdate};
use tg_types::{SessionId, SessionState, WaitReason};
use tg_vt::ProgramState::{Blocked, Done, Idle, Working};
use tg_vt::StatusKind;

use super::world::{App, run};
use crate::{Error, NewSession, Phase, Resume, Sessions, Stopped};

const ONE: SessionId = SessionId::new(1);
const TWO: SessionId = SessionId::new(2);

/// Lo último con lo que se ha lanzado un agente.
fn last_open(app: &App) -> String {
    app.world.calls("open").pop().unwrap()
}

fn ended(code: i32) -> Phase {
    Phase::Agent(SessionState::Ended {
        exit_code: Some(code),
    })
}

/// El agente trabaja, acaba el turno y sale bien.
async fn work_and_exit(app: &mut App, id: u64) {
    let terminal = app.info(id).terminal.unwrap();
    app.world.report(terminal, &[("", Working), ("", Done)]);
    app.world.exit(terminal, 0);
    app.until_phase(id, ended(0)).await;
}

#[test]
fn en_su_worktree_se_sigue_la_ultima_de_la_carpeta() {
    run(async |world| {
        let mut app = world.app().await;
        app.create(1, "menú").await;
        work_and_exit(&mut app, 1).await;
        // El terminal sigue abierto, para leer lo último que dijo.
        assert!(app.info(1).terminal.is_some());
        assert!(app.info(1).can.resume);
        world.take_log();
        app.manager.resume(ONE, Resume::Previous).await.unwrap();
        // El de antes se cierra justo antes de abrir el otro.
        assert_eq!(
            world.take_log(),
            [
                "take wt/repo/menú",
                "without repo wt wt/repo/menú",
                "detect claude-code",
                "close term-1",
                "open última en wt/repo/menú",
            ]
        );
        let info = app.info(1);
        assert_eq!(info.opening, Some(Opening::Resumed));
        assert_eq!(info.phase, Phase::Agent(SessionState::Unknown));
        app.settle().await;
        // Aunque esta vez no trabaje, en esa conversación ya se había trabajado.
        app.idle(1).await;
        app.settle().await;
        assert_eq!(app.saved(1)["launch"]["worked"], true);

        world.exit(app.info(1).terminal.unwrap(), 0);
        app.until_phase(1, ended(0)).await;
        app.manager.resume(ONE, Resume::New).await.unwrap();
        assert!(last_open(&app).starts_with("open nueva"));
        assert_eq!(app.info(1).opening, Some(Opening::New));
        app.settle().await;
        // En la nueva, no se sabe.
        assert_eq!(app.saved(1)["launch"]["worked"], serde_json::Value::Null);
    });
}

#[test]
fn en_una_carpeta_compartida_se_sigue_por_el_identificador() {
    run(async |world| {
        let mut app = world.app().await;
        app.create(1, "menú").await;
        work_and_exit(&mut app, 1).await;
        // Con otro agente en su carpeta no hay duda: cada uno tiene sus conversaciones.
        let other = NewSession {
            agent: AgentId::new("codex").unwrap(),
            ..app.loose_session(3, "wt/repo/menú")
        };
        app.manager.create(other).await.unwrap();
        app.manager.resume(ONE, Resume::Previous).await.unwrap();
        assert!(last_open(&app).starts_with("open última"));
        world.exit(app.info(1).terminal.unwrap(), 0);
        app.until_phase(1, ended(0)).await;

        let id = app.saved(1)["launch"]["conversation"].clone();
        // Otra sesión del mismo agente en su carpeta: la última puede ser la de la otra.
        app.manager
            .create(app.loose_session(2, "wt/repo/menú"))
            .await
            .unwrap();
        app.manager.resume(ONE, Resume::Previous).await.unwrap();
        let expected = format!("open seguir {} en wt/repo/menú", id.as_str().unwrap());
        assert_eq!(last_open(&app), expected);
        app.settle().await;
        assert_eq!(app.saved(1)["launch"]["conversation"], id);
    });
}

/// Un agente que no sabe seguir ahí empieza otra, y se dice.
#[test]
fn si_no_se_puede_seguir_se_dice() {
    run(async |world| {
        let mut app = world.app().await;
        let new = NewSession {
            agent: AgentId::new("codex").unwrap(),
            ..app.new_session(1, "menú")
        };
        app.manager.create(new).await.unwrap();
        // No cuenta nada: no se sabe si trabajó, y no se calla.
        world.exit(app.info(1).terminal.unwrap(), 0);
        app.until_phase(1, ended(0)).await;
        app.manager.resume(ONE, Resume::Previous).await.unwrap();
        assert_eq!(app.info(1).opening, Some(Opening::NotResumed));
    });
}

#[test]
fn si_nunca_trabajo_empieza_de_cero() {
    run(async |world| {
        let mut app = world.app().await;
        app.create(1, "menú").await;
        app.settle().await;
        // Con él vivo no se escribe que no: si la app muriera ahora, no se sabría.
        assert_eq!(app.saved(1)["launch"]["worked"], serde_json::Value::Null);
        world.exit(app.info(1).terminal.unwrap(), 0);
        app.until_phase(1, ended(0)).await;
        app.settle().await;
        assert_eq!(app.saved(1)["launch"]["worked"], false);
        app.manager.resume(ONE, Resume::Previous).await.unwrap();
        assert_eq!(app.info(1).opening, Some(Opening::New));
    });
}

/// La última de la carpeta puede no estar: el agente lo dice y acaba mal.
#[test]
fn si_seguir_la_ultima_falla_la_proxima_va_por_el_identificador() {
    run(async |world| {
        let mut app = world.app().await;
        app.create(1, "menú").await;
        work_and_exit(&mut app, 1).await;
        let mut opens = Vec::new();
        for _ in 0..3 {
            app.manager.resume(ONE, Resume::Previous).await.unwrap();
            opens.push(last_open(&app).split(' ').nth(1).unwrap().to_owned());
            world.exit(app.info(1).terminal.unwrap(), 1);
            app.until_phase(1, ended(1)).await;
        }
        assert_eq!(opens, ["última", "seguir", "última"]);
        // El que trabaja y después se cae sí la había encontrado.
        app.manager.resume(ONE, Resume::Previous).await.unwrap();

        world.exit(app.info(1).terminal.unwrap(), 0);
        app.until_phase(1, ended(0)).await;
        app.manager.resume(ONE, Resume::Previous).await.unwrap();
        assert!(last_open(&app).starts_with("open última"));
        // El que sale bien también, aunque no haya trabajado.
        world.exit(app.info(1).terminal.unwrap(), 0);
        app.until_phase(1, ended(0)).await;
        app.manager.resume(ONE, Resume::Previous).await.unwrap();
        assert!(last_open(&app).starts_with("open última"));
        let terminal = app.info(1).terminal.unwrap();
        world.report(terminal, &[("", Working)]);
        world.exit(terminal, 1);
        app.until_phase(1, ended(1)).await;
        app.manager.resume(ONE, Resume::Previous).await.unwrap();
        assert!(last_open(&app).starts_with("open última"));
        world.exit(app.info(1).terminal.unwrap(), 0);
        app.until_phase(1, ended(0)).await;
        // Si lo para el usuario, no es que haya fallado.
        app.manager.resume(ONE, Resume::New).await.unwrap();
        work_and_exit(&mut app, 1).await;
        app.manager.resume(ONE, Resume::Previous).await.unwrap();
        app.manager.stop(ONE).await.unwrap();
        app.manager.resume(ONE, Resume::Previous).await.unwrap();
        assert!(last_open(&app).starts_with("open última"));
    });
}

/// Lo que se guarda de un lanzamiento vuelve entero si el agente no llega a nacer: con el
/// identificador nuevo, la conversación de antes se habría perdido.
#[test]
fn si_no_se_abre_el_terminal_se_conserva_la_conversacion_de_antes() {
    run(async |world| {
        let mut app = world.app().await;
        app.create(1, "menú").await;
        work_and_exit(&mut app, 1).await;
        tokio::time::sleep(Duration::from_secs(6)).await;
        let before = app.saved(1)["launch"].clone();
        assert_eq!(before["running"], false);

        for what in [Resume::New, Resume::Previous] {
            world.fail("open", 1);
            let failed = app.manager.resume(ONE, what).await;
            let why = Error::Terminal("no quiere".to_owned());
            assert_eq!(failed, Err(why.clone()));
            let info = app.info(1);
            assert_eq!(info.phase, Phase::Stopped(Stopped::Failed(why)));
            assert!(info.can.resume);
            app.settle().await;
            assert_eq!(app.saved(1)["launch"], before, "{what:?}");
        }
    });
}

/// En una carpeta que comparten dos: la conversación de antes solo se encuentra por su
/// identificador.
#[test]
fn pararla_al_nacer_deja_la_conversacion_de_antes() {
    for works in [false, true] {
        run(async |world| {
            let mut app = world.app().await;
            for id in [1, 2] {
                let created = app.manager.create(app.loose_session(id, "suelta"));
                created.await.unwrap();
            }
            work_and_exit(&mut app, 1).await;
            tokio::time::sleep(Duration::from_secs(6)).await;
            let before = app.saved(1)["launch"].clone();
            assert_eq!(before["worked"], true);

            world.hold("open");
            world.hold("close");
            let resumed = app.manager.resume(ONE, Resume::New);
            world.wait("close", 1).await;
            world.let_go("close");
            world.wait("open", 3).await;
            app.manager.stop(ONE).await.unwrap();
            world.hold("close");
            world.let_go("open");
            world.wait("close", 2).await;
            if works {
                // Le ha dado tiempo a ponerse con algo: la que vale es la suya.
                world.report(app.info(1).terminal.unwrap(), &[("", Working)]);
            }
            app.settle().await;
            world.let_go("close");
            assert_eq!(resumed.await, Err(Error::Cancelled));
            assert_eq!(app.info(1).phase, ended(0));
            app.settle().await;
            let after = app.saved(1)["launch"].clone();
            assert_eq!(after == before, !works);
            assert_eq!(
                (&after["worked"], &after["running"]),
                (&true.into(), &false.into())
            );
            app.manager.resume(ONE, Resume::Previous).await.unwrap();
            assert_eq!(app.info(1).opening, Some(Opening::Resumed));
            let id = after["conversation"].as_str().unwrap();
            assert_eq!(last_open(&app), format!("open seguir {id} en suelta"));
        });
    }
}

/// Acaba mal porque lo mata la app, y no porque no haya encontrado la última de la carpeta.
#[test]
fn a_la_que_se_para_al_nacer_no_le_ha_fallado_nada() {
    run(async |world| {
        let mut app = world.app().await;
        app.create(1, "menú").await;
        work_and_exit(&mut app, 1).await;
        world.hold("open");
        let resumed = app.manager.resume(ONE, Resume::Previous);
        world.wait("open", 2).await;
        app.manager.stop(ONE).await.unwrap();
        world.let_go("open");
        assert_eq!(resumed.await, Err(Error::Cancelled));
        app.manager.resume(ONE, Resume::Previous).await.unwrap();
        assert!(last_open(&app).starts_with("open última"));
    });
}

/// El terminal de una falla. El agente sigue vivo, y se cierra después.
async fn break_terminal(app: &mut App, id: u64) -> tg_types::TerminalId {
    let terminal = app.info(id).terminal.unwrap();
    let update = TermUpdate {
        failure: Some("se rompió".to_owned()),
        ..TermUpdate::default()
    };
    app.world.send(terminal, update);
    let why = Error::Terminal("se rompió".to_owned());
    app.until_phase(id, Phase::Stopped(Stopped::Failed(why)))
        .await;
    terminal
}

/// El usuario la reanuda mientras el agente de antes todavía se está cerrando. Lo que cuente ese
/// es de su conversación, y que acabe no quiere decir que acabe el nuevo.
#[test]
fn lo_que_cuenta_el_agente_de_antes_no_es_del_nuevo() {
    run(async |world| {
        let mut app = world.app().await;
        app.create(1, "menú").await;
        tokio::time::sleep(Duration::from_secs(60)).await;
        let old = break_terminal(&mut app, 1).await;
        world.hold("close");
        let resumed = app.manager.resume(ONE, Resume::New);
        world.wait("close", 1).await;
        world.report(old, &[("", Working)]);
        let failure = TermUpdate {
            failure: Some("quedan programas suyos".to_owned()),
            ..TermUpdate::default()
        };
        world.send(old, failure);
        app.settle().await;
        assert_eq!(app.info(1).phase, Phase::Starting);
        assert_eq!(app.saved(1)["launch"]["worked"], false);
        world.let_go("close");
        resumed.await.unwrap();
        app.idle(1).await;
        tokio::time::sleep(Duration::from_secs(60)).await;
        let launch = &app.saved(1)["launch"];
        assert_eq!(
            (&launch["running"], &launch["worked"]),
            (&true.into(), &serde_json::Value::Null)
        );
        // Al nuevo sí se le ve acabar.
        world.exit(app.info(1).terminal.unwrap(), 0);
        tokio::time::sleep(Duration::from_secs(6)).await;
        assert_eq!(app.saved(1)["launch"]["running"], false);
    });
}

/// El usuario se arrepiente antes de que nazca el nuevo: la sesión queda con lo último que le
/// pasó al de antes.
#[test]
fn pararla_mientras_se_cierra_el_de_antes() {
    run(async |world| {
        let mut app = world.app().await;
        app.create(1, "menú").await;
        let old = break_terminal(&mut app, 1).await;
        world.hold("close");
        let resumed = app.manager.resume(ONE, Resume::New);
        world.wait("close", 1).await;
        let failure = TermUpdate {
            failure: Some("quedan programas suyos".to_owned()),
            ..TermUpdate::default()
        };
        world.send(old, failure);
        app.settle().await;
        app.manager.stop(ONE).await.unwrap();
        world.let_go("close");
        assert_eq!(resumed.await, Err(Error::Cancelled));
        let why = Error::Terminal("quedan programas suyos".to_owned());
        assert_eq!(app.info(1).phase, Phase::Stopped(Stopped::Failed(why)));
        app.settle().await;
        assert_eq!(app.saved(1)["launch"]["running"], false);
        assert_eq!(world.calls("open").len(), 1);
    });
}

/// Y si el nuevo no llega a nacer, vale lo de antes, con lo último que contó.
#[test]
fn si_el_nuevo_no_nace_vale_lo_que_conto_el_de_antes() {
    // Puede acabar mientras se busca el programa, o al cerrarlo.
    for step in ["detect", "close"] {
        run(async |world| {
            let mut app = world.app().await;
            app.create(1, "menú").await;
            tokio::time::sleep(Duration::from_secs(60)).await;
            let before = app.saved(1)["launch"].clone();
            let old = break_terminal(&mut app, 1).await;
            world.hold(step);
            world.fail("open", 1);
            let resumed = app.manager.resume(ONE, Resume::New);
            world.wait(step, 1 + usize::from(step == "detect")).await;
            world.report(old, &[("", Working)]);
            world.exit(old, 0);
            app.settle_blocked().await;
            world.let_go(step);
            assert!(resumed.await.is_err());
            app.settle().await;
            let after = app.saved(1)["launch"].clone();
            assert_eq!(after["conversation"], before["conversation"]);
            assert_eq!(
                (&after["worked"], &after["running"]),
                (&true.into(), &false.into()),
                "{step}"
            );
        });
    }
}

#[cfg(windows)]
#[test]
fn una_carpeta_de_red_no_se_reescribe() {
    use std::path::PathBuf;
    for (real, plain) in [
        (r"\\?\C:\proyectos\web", Some(r"C:\proyectos\web")),
        // Es adonde lleva `Z:\web`, y ahí `cmd` no trabaja.
        (r"\\?\UNC\servidor\proyectos\web", None),
        (
            r"\\?\Volume{0f8fad5b-d9cb-469f-a165-70867728950e}\web",
            None,
        ),
    ] {
        let said = crate::launch::plain(real.into());
        assert_eq!(said, plain.map(PathBuf::from), "{real}");
    }
}

/// Si no se notara que es la misma, la última conversación de la carpeta podría ser la de la otra
/// sesión.
#[test]
fn una_carpeta_escrita_de_otra_forma_es_la_misma() {
    run(async |world| {
        let mut app = world.app().await;
        app.create(1, "menú").await;
        work_and_exit(&mut app, 1).await;
        let other = world.other_way("wt/repo/menú");
        let created = app.manager.create(app.loose_session(2, &other));
        created.await.unwrap();
        // Y se lanza en la carpeta escrita igual, que es por lo que busca el agente.
        assert_eq!(app.info(2).folder, app.info(1).folder);
        assert!(last_open(&app).ends_with(" en wt/repo/menú"));
        app.manager.resume(ONE, Resume::Previous).await.unwrap();
        assert!(last_open(&app).starts_with("open seguir"));
    });
}

/// Lo que hay en el disco mientras nace el agente, por si la app muere justo ahí: siguiendo una,
/// que se había trabajado en ella; empezando otra, que no hay nada que seguir.
#[test]
fn lo_que_queda_si_la_app_muere_mientras_nace_el_agente() {
    run(async |world| {
        let mut app = world.app().await;
        app.create(1, "menú").await;
        work_and_exit(&mut app, 1).await;
        app.settle().await;
        let before = app.saved(1)["launch"].clone();
        world.hold("open");
        for (what, count, worked) in [(Resume::Previous, 2, true), (Resume::New, 3, false)] {
            let _resumed = app.manager.resume(ONE, what);
            world.wait("open", count).await;
            let launch = app.saved(1)["launch"].clone();
            assert_eq!(
                (&launch["worked"], &launch["running"]),
                (&worked.into(), &true.into())
            );
            assert_eq!(launch["conversation"] == before["conversation"], worked);
            app.manager.stop(ONE).await.unwrap();
            world.let_go("open");
            app.until_phase(1, ended(0)).await;
            world.hold("open");
        }
    });
}

/// Si algo falla antes de lanzarlo, lo último que dijo el agente sigue ahí.
#[test]
fn si_no_se_puede_reanudar_el_terminal_de_antes_se_queda() {
    run(async |world| {
        let mut app = world.app().await;
        app.create(1, "menú").await;
        work_and_exit(&mut app, 1).await;
        let terminal = app.info(1).terminal;
        world.fail("detect", 1);
        assert!(app.manager.resume(ONE, Resume::Previous).await.is_err());
        assert_eq!(app.info(1).terminal, terminal);
        // Y a medio quitar no se puede trabajar.
        world.fail("take", 1);
        let failed = app.manager.resume(ONE, Resume::Previous).await;
        let why = tg_worktree::Error::Broken(world.path("wt/repo/menú"));
        assert_eq!(failed, Err(Error::Worktree(why)));
        assert_eq!(world.calls("close"), [""; 0]);
        std::fs::remove_dir_all(world.path("wt/repo/menú")).unwrap();
        let failed = app.manager.resume(ONE, Resume::Previous).await;
        assert_eq!(failed, Err(Error::NoFolder(world.path("wt/repo/menú"))));
    });
}

#[test]
fn pararla_mientras_se_reanuda_la_deja_como_estaba() {
    run(async |world| {
        let mut app = world.app().await;
        app.create(1, "menú").await;
        work_and_exit(&mut app, 1).await;
        world.hold("detect");
        let resumed = app.manager.resume(ONE, Resume::Previous);
        assert_eq!(app.info(1).phase, Phase::Starting);
        world.wait("detect", 2).await;
        app.manager.stop(ONE).await.unwrap();
        assert_eq!(resumed.await, Err(Error::Cancelled));
        assert_eq!(app.info(1).phase, ended(0));
        world.let_go("detect");
        app.settle().await;
        assert_eq!(app.saved(1)["launch"]["running"], false);
        assert_eq!(world.calls("open").len(), 1);
    });
}

/// Codex 0.152 con un argumento que no entiende: acaba con un 2 a los 29 ms.
#[test]
fn uno_que_muere_al_nacer_no_se_relanza_nunca_solo() {
    run(async |world| {
        let mut app = world.app().await;
        app.create(1, "menú").await;
        world.exit(app.info(1).terminal.unwrap(), 2);
        let info = app.until_phase(1, ended(2)).await;
        // Con su terminal abierto, para leer el error.
        assert!(info.terminal.is_some() && info.can.resume);
        app.settle().await;
        assert_eq!(app.saved(1)["launch"]["running"], false);
        tokio::time::sleep(Duration::from_secs(600)).await;
        assert_eq!(world.calls("open").len(), 1);

        world.copy_disk("después");
        let mut app = world.app_in("después").await;
        app.manager.restore_all().await;
        assert_eq!(app.info(1).phase, Phase::Stopped(Stopped::Closed));
        assert_eq!(world.calls("open").len(), 1);
    });
}

/// Al apagar el equipo, el sistema puede matar a los agentes un momento antes que a la app.
#[test]
fn que_ha_acabado_solo_se_apunta_un_rato_despues() {
    run(async |world| {
        let mut app = world.app().await;
        app.create(1, "menú").await;
        app.create(2, "ayuda").await;
        tokio::time::sleep(Duration::from_secs(60)).await;
        world.exit(app.info(1).terminal.unwrap(), 0);
        app.until_phase(1, ended(0)).await;
        tokio::time::sleep(Duration::from_secs(3)).await;
        let running = |id| app.saved(id)["launch"]["running"] == true;
        assert!(running(1));
        tokio::time::sleep(Duration::from_secs(3)).await;
        assert!(!running(1) && running(2));

        // Si en ese rato se vuelve a lanzar, el que cuenta es el nuevo.
        app.manager.resume(ONE, Resume::New).await.unwrap();
        tokio::time::sleep(Duration::from_secs(60)).await;
        world.exit(app.info(1).terminal.unwrap(), 0);
        app.until_phase(1, ended(0)).await;
        tokio::time::sleep(Duration::from_secs(2)).await;
        app.manager.resume(ONE, Resume::New).await.unwrap();
        tokio::time::sleep(Duration::from_secs(60)).await;
        assert_eq!(app.saved(1)["launch"]["running"], true);
        world.exit(app.info(1).terminal.unwrap(), 0);
        app.until_phase(1, ended(0)).await;
        tokio::time::sleep(Duration::from_secs(60)).await;

        // Si en ese rato el usuario intenta reanudarla, la app sigue ahí: ya no estaba en marcha.
        app.manager.resume(ONE, Resume::New).await.unwrap();
        tokio::time::sleep(Duration::from_secs(60)).await;
        world.exit(app.info(1).terminal.unwrap(), 0);
        app.until_phase(1, ended(0)).await;
        world.fail("open", 1);
        assert!(app.manager.resume(ONE, Resume::New).await.is_err());
        app.settle().await;
        assert_eq!(app.saved(1)["launch"]["running"], false);

        // Si en ese rato se cierra la app, se reanuda la próxima vez, tarde lo que tarde en
        // cerrarse.
        world.exit(app.info(2).terminal.unwrap(), 0);
        app.until_phase(2, ended(0)).await;
        world.hold("close");
        let closed = app.manager.shutdown();
        tokio::time::sleep(Duration::from_secs(60)).await;
        world.let_go("close");
        closed.await;
        assert_eq!(app.saved(2)["launch"]["running"], true);
    });
}

#[test]
fn se_reanudan_de_una_en_una_y_una_atascada_no_para_a_las_demas() {
    run(async |world| {
        let mut app = world.app().await;
        for (id, name) in [(1, "uno"), (2, "dos"), (3, "tres")] {
            app.create(id, name).await;
        }
        app.create(4, "parada").await;
        app.manager.stop(SessionId::new(4)).await.unwrap();
        app.manager.shutdown().await;

        let mut app = world.app().await;
        world.hold("open");
        let restored = app.manager.restore_all();
        world.wait("open", 5).await;
        let phases = |app: &mut App| {
            let now = app.watch.now();
            now.list
                .iter()
                .map(|session| session.phase.clone())
                .collect::<Vec<_>>()
        };
        let closed = Phase::Stopped(Stopped::Closed);
        let waiting = Phase::Starting;
        assert_eq!(
            phases(&mut app),
            [&waiting, &waiting, &waiting, &closed].map(Clone::clone)
        );
        tokio::time::sleep(Duration::from_secs(5)).await;
        assert_eq!(world.calls("open").len(), 5);
        // La tercera la para el usuario antes de que le toque, y no espera a su turno.
        app.manager.stop(SessionId::new(3)).await.unwrap();
        assert_eq!(app.info(3).phase, closed);
        tokio::time::sleep(Duration::from_secs(6)).await;
        assert_eq!(world.calls("open").len(), 6);
        world.let_go("open");
        restored.await;
        app.settle().await;
        let live = Phase::Agent(SessionState::Unknown);
        assert_eq!(
            phases(&mut app),
            [&live, &live, &closed, &closed].map(Clone::clone)
        );
        assert_eq!(world.calls("open").len(), 6);
        assert_eq!(app.saved(3)["launch"]["running"], false);
    });
}

/// El usuario saca una de la cola y la lanza él: cuando le toque, no se lanza otra vez.
#[test]
fn la_que_se_lanza_a_mano_no_se_lanza_tambien_desde_la_cola() {
    run(async |world| {
        let mut app = world.app().await;
        app.create(1, "uno").await;
        app.create(2, "dos").await;
        app.manager.shutdown().await;
        let mut app = world.app().await;
        world.hold("open");
        let restored = app.manager.restore_all();
        world.wait("open", 3).await;
        app.manager.stop(TWO).await.unwrap();
        let resumed = app.manager.resume(TWO, Resume::New);
        world.wait("open", 4).await;
        restored.await;
        app.settle().await;
        assert_eq!(world.calls("open").len(), 4);
        world.let_go("open");
        resumed.await.unwrap();
        let live = Phase::Agent(SessionState::Unknown);
        app.until_phase(1, live.clone()).await;
        assert_eq!(app.info(2).phase, live);
        assert_eq!(world.calls("open").len(), 4);
    });
}

/// Un disco sin conectar, o un agente desinstalado. La próxima vez se vuelve a intentar.
#[test]
fn si_una_no_se_puede_reanudar_se_dice_y_sigue_la_siguiente() {
    run(async |world| {
        let mut app = world.app().await;
        for (id, name) in [(1, "uno"), (2, "dos"), (3, "tres")] {
            app.create(id, name).await;
        }
        app.manager.shutdown().await;
        let (here, away) = (world.path("wt/repo/uno"), world.path("fuera"));
        std::fs::rename(&here, &away).unwrap();
        world.fail("detect", 1);

        let mut app = world.app().await;
        app.manager.restore_all().await;
        app.settle().await;
        let failed = |why| Phase::Stopped(Stopped::Failed(why));
        assert_eq!(app.info(1).phase, failed(Error::NoFolder(here.clone())));
        // No se hace otra carpeta.
        assert!(!here.exists());
        assert!(matches!(
            app.info(2).phase,
            Phase::Stopped(Stopped::Failed(Error::Agent(..)))
        ));
        assert_eq!(app.info(3).phase, Phase::Agent(SessionState::Unknown));
        for id in 1..=3 {
            assert_eq!(app.saved(id)["launch"]["running"], true);
        }
    });
}

/// La salida del programa puede llegar antes que lo último que contó.
#[test]
fn lo_que_cuenta_despues_de_salir_todavia_vale() {
    run(async |world| {
        let mut app = world.app().await;
        let info = app.create(1, "menú").await;
        let terminal = info.terminal.unwrap();
        world.send(
            terminal,
            TermUpdate {
                exit: Some(ProgramExit::Code(0)),
                ..TermUpdate::default()
            },
        );
        app.settle().await;
        world.report(terminal, &[("", Working), ("", Done)]);
        let update = TermUpdate {
            output_ended: true,
            ..TermUpdate::default()
        };
        world.send(terminal, update);
        app.until_phase(1, ended(0)).await;
        app.settle().await;
        assert_eq!(app.saved(1)["launch"]["worked"], true);
    });
}

/// Un hijo suyo que siga pegado al terminal impide que llegue el final de la salida.
#[test]
fn no_se_espera_sin_fin_a_lo_ultimo_que_escribio() {
    run(async |world| {
        let mut app = world.app().await;
        let info = app.create(1, "menú").await;
        let start = tokio::time::Instant::now();
        world.send(
            info.terminal.unwrap(),
            TermUpdate {
                exit: Some(ProgramExit::Signal(9)),
                ..TermUpdate::default()
            },
        );
        app.until_phase(1, ended(137)).await;
        assert_eq!(start.elapsed().as_secs(), 1);
        assert!(app.info(1).terminal.is_some());
    });
}

#[test]
fn un_terminal_que_falla_deja_la_sesion_parada_y_lo_dice() {
    run(async |world| {
        let mut app = world.app().await;
        let info = app.create(1, "menú").await;
        world.send(
            info.terminal.unwrap(),
            TermUpdate {
                failure: Some("se rompió".to_owned()),
                ended: true,
                ..TermUpdate::default()
            },
        );
        let why = Error::Terminal("se rompió".to_owned());
        app.until_phase(1, Phase::Stopped(Stopped::Failed(why)))
            .await;
        app.settle().await;
        let info = app.info(1);
        assert_eq!(info.terminal, None);
        assert!(info.can.resume && !info.can.stop);
    });
}

fn waiting(now: &Sessions) -> Vec<u64> {
    now.waiting.iter().map(|id| id.get()).collect()
}

#[test]
fn la_cola_de_las_que_esperan() {
    run(async |world| {
        let mut app = world.app().await;
        let mut terminals = Vec::new();
        for (id, name) in [(1, "uno"), (2, "dos"), (3, "tres")] {
            terminals.push(app.create(id, name).await.terminal.unwrap());
        }
        for (at, count) in [(2, 1), (0, 2), (1, 3)] {
            world.report(terminals[at], &[("", Blocked)]);
            app.until("que espere", |now| now.waiting.len() == count)
                .await;
        }
        // La que cambia de motivo no pierde el sitio.
        world.ask_for(terminals[2], StatusKind::Auth);
        let reason = Some(WaitReason::Auth);
        app.until_phase(3, Phase::Agent(SessionState::NeedsAnswer { reason }))
            .await;
        let now = app.watch.now();
        assert_eq!(waiting(&now), [3, 1, 2]);
        assert_eq!(now.next_waiting(None), Some(SessionId::new(3)));
        assert_eq!(now.next_waiting(Some(SessionId::new(3))), Some(ONE));
        // Después de la última, la primera, y desde una que no espera, también.
        assert_eq!(now.next_waiting(Some(TWO)), Some(SessionId::new(3)));
        assert_eq!(
            now.next_waiting(Some(SessionId::new(8))),
            Some(SessionId::new(3))
        );

        world.report(terminals[2], &[("", Working)]);
        app.until("que siga", |now| now.waiting.len() == 2).await;
        world.report(terminals[2], &[("", Blocked)]);
        let now = app.until("que espere", |now| now.waiting.len() == 3).await;
        assert_eq!(waiting(&now), [1, 2, 3]);
        app.manager.stop(ONE).await.unwrap();
        app.manager.stop(TWO).await.unwrap();
        let now = app.watch.now();
        assert_eq!(waiting(&now), [3]);
        assert_eq!(now.next_waiting(Some(SessionId::new(3))), None);
    });
}

/// Los tres informes llegan en la misma actualización: la segunda espera es otra, y hay que
/// avisar otra vez.
#[test]
fn una_espera_nueva_se_nota_aunque_no_se_viera_lo_de_en_medio() {
    run(async |world| {
        let mut app = world.app().await;
        let terminal = app.create(1, "menú").await.terminal.unwrap();
        let blocked = Phase::Agent(SessionState::NeedsAnswer { reason: None });
        world.report(terminal, &[("", Blocked)]);
        let first = app.until_phase(1, blocked.clone()).await;
        // Repetir lo mismo no es otra espera.
        world.report(terminal, &[("", Blocked)]);
        app.settle().await;
        assert_eq!(app.info(1).since, first.since);
        world.report(terminal, &[("", Working), ("", Blocked)]);
        app.settle().await;
        let second = app.info(1);
        assert_eq!(second.phase, blocked);
        assert!(second.since > first.since);
    });
}

/// La barra no se vuelve a pintar por algo que no se ve (`docs/identidad-visual.md`, punto 6).
#[test]
fn lo_que_no_cambia_nada_a_la_vista_no_avisa() {
    run(async |world| {
        let mut app = world.app().await;
        let terminal = app.create(1, "menú").await.terminal.unwrap();
        app.settle().await;
        app.watch.now();
        world.report(terminal, &[("", Idle), ("hijo", Idle)]);
        app.manager.mark_seen(ONE);
        app.manager.set_watched(&[ONE]);
        let changed = tokio::time::timeout(Duration::from_secs(60), app.watch.changed());
        assert!(changed.await.is_err());
        world.report(terminal, &[("", Working)]);
        assert!(app.watch.changed().await.is_some());
    });
}

#[test]
fn verla_la_deja_inactiva_desde_que_acabo() {
    run(async |world| {
        let mut app = world.app().await;
        let terminal = app.create(1, "menú").await.terminal.unwrap();
        let ready = Phase::Agent(SessionState::ReadyForReview { failed: false });
        let idle = Phase::Agent(SessionState::Idle);
        let turn = [("", Working), ("", Done)];
        world.report(terminal, &turn);
        let done = app.until_phase(1, ready.clone()).await;
        app.manager.set_watched(&[ONE, TWO]);
        assert_eq!(app.info(1).phase, idle);
        assert_eq!(app.info(1).since, done.since);
        // Mientras mira, lo que acabe ya está visto.
        world.report(terminal, &turn);
        app.settle().await;
        assert_eq!(app.info(1).phase, idle);
        app.manager.set_watched(&[]);
        world.report(terminal, &turn);
        app.until_phase(1, ready).await;
        app.manager.mark_seen(ONE);
        assert_eq!(app.info(1).phase, idle);
    });
}

/// La interfaz abre el panel nada más pedirla, y a veces antes de que exista.
#[test]
fn la_que_se_esta_mirando_puede_no_existir_todavia() {
    run(async |world| {
        let mut app = world.app().await;
        app.manager.set_watched(&[ONE]);
        let terminal = app.create(1, "menú").await.terminal.unwrap();
        world.report(terminal, &[("", Working), ("", Done)]);
        app.settle().await;
        assert_eq!(app.info(1).phase, Phase::Agent(SessionState::Idle));
        // Y al volver a lanzarlo se sigue mirando.
        world.exit(terminal, 0);
        app.until_phase(1, ended(0)).await;
        app.manager.resume(ONE, Resume::Previous).await.unwrap();
        let terminal = app.info(1).terminal.unwrap();
        world.report(terminal, &[("", Working), ("", Done)]);
        app.settle().await;
        assert_eq!(app.info(1).phase, Phase::Agent(SessionState::Idle));
    });
}

/// El dato con el que se pregunta al cerrar no es el estado.
#[test]
fn que_algo_trabaje_se_sabe_aunque_espere_respuesta() {
    run(async |world| {
        let mut app = world.app().await;
        let terminal = app.create(1, "menú").await.terminal.unwrap();
        assert!(!app.info(1).is_working);
        world.report(terminal, &[("hijo", Working), ("", Blocked)]);
        let blocked = Phase::Agent(SessionState::NeedsAnswer { reason: None });
        assert!(app.until_phase(1, blocked).await.is_working);
        world.report(terminal, &[("hijo", Idle)]);
        app.settle().await;
        assert!(!app.info(1).is_working);
    });
}

/// Ni lo que cuenta el agente ni sus argumentos salen de aquí.
#[test]
fn lo_que_escribe_el_agente_no_se_guarda_ni_se_ensena() {
    run(async |world| {
        let mut app = world.app().await;
        let terminal = app.create(1, "menú").await.terminal.unwrap();
        world.report(
            terminal,
            &[("SECRETO", Working), ("", Working), ("", Blocked)],
        );
        app.settle().await;
        let photo = format!("{:?}", app.watch.now());
        let disk = world.read_disk().to_string();
        for text in [photo, disk] {
            assert!(text.contains("menú"));
            assert!(
                !text.contains("SECRETO") && !text.contains("secreta"),
                "{text}"
            );
        }
    });
}
