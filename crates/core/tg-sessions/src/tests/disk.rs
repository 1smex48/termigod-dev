//! Lo que se guarda, leerlo mal, y dos apps a la vez.

use std::fs;
use std::time::Duration;

use serde_json::json;
use tg_settings::Os;
use tg_settings::store::StoreError;
use tg_types::{SessionId, SessionState};

use super::world::run;
use crate::record::{Launched, Owner, Place, Record, Saved, Tree};
use crate::{Access, Error, Phase, Stopped, new_session_id, sessions_dir};

/// Lo que se escribe, letra por letra: es lo que leerán las versiones que vengan.
const TEXT: &str = r#"{
  "version": 1,
  "restore_attempts": 1,
  "worktrees": [
    {
      "repository": "/proyectos/web",
      "root": "/datos/wt"
    }
  ],
  "sessions": [
    {
      "id": 1798362000123,
      "agent": "claude-code",
      "name": "Arreglar el menú",
      "folder": "/datos/wt/web-1a2b/arreglar-el-menu",
      "repository": "/proyectos/web",
      "worktree": {
        "branch": "termigod/arreglar-el-menu",
        "base": "refs/heads/main"
      },
      "launch": {
        "conversation": "0f8fad5b-d9cb-469f-a165-70867728950e",
        "worked": true,
        "running": true
      },
      "archived": false
    }
  ]
}"#;

fn saved() -> Saved {
    Saved {
        restore_attempts: 1,
        worktrees: vec![Place {
            repository: "/proyectos/web".into(),
            root: "/datos/wt".into(),
        }],
        sessions: vec![Record {
            id: SessionId::new(1_798_362_000_123),
            agent: tg_agent::AgentId::new("claude-code").unwrap(),
            name: "Arreglar el menú".to_owned(),
            folder: Some("/datos/wt/web-1a2b/arreglar-el-menu".into()),
            repository: Some("/proyectos/web".into()),
            worktree: Some(Tree {
                branch: Some("termigod/arreglar-el-menu".to_owned()),
                base: Some("refs/heads/main".to_owned()),
            }),
            launch: Launched {
                conversation: tg_agent::ConversationId::new("0f8fad5b-d9cb-469f-a165-70867728950e")
                    .ok(),
                worked: Some(true),
                running: true,
            },
            archived: false,
        }],
        ..Saved::default()
    }
}

#[test]
fn el_formato_del_archivo() {
    assert_eq!(serde_json::to_string_pretty(&saved()).unwrap(), TEXT);
    assert_eq!(serde_json::from_str::<Saved>(TEXT).unwrap(), saved());
}

#[test]
fn lo_que_no_se_entiende_se_rechaza_entero() {
    let cases = [
        ("\"version\": 1", "\"version\": 2"),
        ("\"archived\": false", "\"archived\": false, \"color\": 1"),
        ("\"running\": true", "\"running\": true, \"pid\": 7"),
        // Acabaría en los argumentos del agente.
        ("0f8fad5b-", "--dangerously-"),
        ("\"claude-code\"", "\"Claude Code\""),
    ];
    for (good, bad) in cases {
        let text = TEXT.replacen(good, bad, 1);
        assert_ne!(text, TEXT);
        assert!(serde_json::from_str::<Saved>(&text).is_err(), "{bad}");
    }
}

#[test]
fn los_numeros_no_se_repiten_aunque_el_reloj_no_ande() {
    let at = |ms| std::time::UNIX_EPOCH + Duration::from_millis(ms);
    let far = 4_000_000_000_000;
    let first = new_session_id(at(far));
    assert_eq!(first.get(), far);
    // En el mismo milisegundo, y con el reloj hacia atrás.
    assert_eq!(new_session_id(at(far)).get(), far + 1);
    assert_eq!(new_session_id(at(5)).get(), far + 2);
    assert_eq!(new_session_id(at(far + 9)).get(), far + 9);
}

#[test]
fn van_junto_a_las_grabaciones() {
    let var = |name: &str| (name == "HOME").then(|| "/casa/yo".into());
    let folder = sessions_dir(Os::Linux, var).unwrap();
    let folder = folder.to_str().unwrap().replace('\\', "/");
    assert_eq!(folder, "/casa/yo/.local/state/termigod/sessions");
    assert!(sessions_dir(Os::Windows, var).is_err());
}

#[test]
fn sin_archivo_no_hay_ninguna_ni_se_escribe_nada() {
    run(async |world| {
        let mut app = world.app().await;
        app.settle().await;
        let now = app.watch.now();
        assert_eq!((now.list.len(), &now.problem), (0, &None));
        assert!(!world.path("sesiones/sessions.json").exists());
    });
}

/// Una carpeta en su sitio no se deja leer, y no se sabe si el de verdad volverá.
#[test]
fn uno_que_no_se_deja_leer_no_se_pisa() {
    run(async |world| {
        let file = world.path("sesiones/sessions.json");
        fs::create_dir_all(&file).unwrap();
        let mut app = world.start_in("sesiones");
        assert_eq!(app.watch.now().access, Access::Loading);
        let new = app.new_session(1, "menú");
        assert_eq!(app.manager.create(new.clone()).await, Err(Error::NotReady));

        let now = app.until("el problema", |now| now.problem.is_some()).await;
        assert_eq!(now.access, Access::Loading);
        let problem = now.problem.clone().unwrap();
        assert!(
            matches!(problem, StoreError::Unreadable { .. }),
            "{problem}"
        );
        assert_eq!(app.manager.create(new).await, Err(Error::Store(problem)));

        // Vuelve a estar, y se lee solo.
        fs::remove_dir(&file).unwrap();
        world.write_disk(TEXT);
        let now = app
            .until("que se lea", |now| now.access == Access::Own)
            .await;
        assert_eq!((now.list.len(), &now.problem), (1, &None));
        assert_eq!(world.calls("open"), [""; 0]);
    });
}

/// La app que lo intentaba leer las tenía ya para ella, aunque no llegara a verlas.
#[test]
fn cerrarse_sin_haberlas_podido_leer_las_suelta() {
    run(async |world| {
        let file = world.path("sesiones/sessions.json");
        fs::create_dir_all(&file).unwrap();
        let mut first = world.start_in("sesiones");
        first
            .until("el problema", |now| now.problem.is_some())
            .await;
        first.manager.shutdown().await;
        // Que se entere de que se está cerrando con el archivo todavía sin poderse leer.
        tokio::time::sleep(Duration::from_secs(20)).await;
        fs::remove_dir(&file).unwrap();
        world.write_disk(TEXT);
        let mut second = world.start_in("sesiones");
        let now = second
            .until("quedárselas", |now| now.access == Access::Own)
            .await;
        assert_eq!(now.list.len(), 1);
    });
}

/// A la segunda le falla una lectura: sigue enseñando lo que sabía.
#[test]
fn un_error_al_leer_las_de_otra_app_no_borra_lo_que_se_veia() {
    run(async |world| {
        let mut first = world.app().await;
        first.create(1, "menú").await;
        first.settle().await;
        let mut second = world.start_in("sesiones");
        second.until("la sesión", |now| now.list.len() == 1).await;
        let file = world.path("sesiones/sessions.json");
        let text = fs::read_to_string(&file).unwrap();
        fs::remove_file(&file).unwrap();
        fs::create_dir(&file).unwrap();
        let now = second
            .until("el problema", |now| now.problem.is_some())
            .await;
        assert_eq!((now.access, now.list.len()), (Access::OtherApp, 1));
        fs::remove_dir(&file).unwrap();
        world.write_disk(&text);
        second
            .until("que se arregle", |now| now.problem.is_none())
            .await;
    });
}

#[test]
fn uno_que_no_se_entiende_se_aparta_al_guardar_y_no_antes() {
    run(async |world| {
        world.write_disk("{\"version\": 7}");
        let mut app = world.app().await;
        let problem = app.watch.now().problem.clone();
        assert!(matches!(problem, Some(StoreError::Invalid { .. })));
        app.settle().await;
        let kept = world.path("sesiones/sessions.json.bak");
        assert!(!kept.exists());

        app.create(1, "menú").await;
        assert_eq!(fs::read_to_string(kept).unwrap(), "{\"version\": 7}");
        assert_eq!(app.saved(1)["name"], "menú");
        assert_eq!(app.watch.now().problem, None);
    });
}

/// Pone en el sitio del archivo algo que no se puede apartar ni sustituir.
fn block(world: &super::world::World) {
    for name in ["sessions.json/x", "sessions.json.bak/x"] {
        fs::create_dir_all(world.path("sesiones").join(name)).unwrap();
    }
}

fn unblock(world: &super::world::World) {
    for name in ["sessions.json", "sessions.json.bak"] {
        fs::remove_dir_all(world.path("sesiones").join(name)).unwrap();
    }
}

#[test]
fn si_no_se_puede_guardar_no_se_crea_nada() {
    run(async |world| {
        let mut app = world.app().await;
        block(&world);
        let failed = app.manager.create(app.new_session(1, "menú")).await;
        assert!(
            matches!(failed, Err(Error::Store(StoreError::NotSaved { .. }))),
            "{failed:?}"
        );
        assert_eq!(app.watch.now().list.len(), 0);
        assert_eq!(world.calls("create"), [""; 0]);
    });
}

#[test]
fn lo_que_no_se_pudo_guardar_se_reintenta_solo() {
    run(async |world| {
        let mut app = world.app().await;
        app.create(1, "menú").await;
        app.settle().await;
        fs::remove_file(world.path("sesiones/sessions.json")).unwrap();
        block(&world);
        app.manager.archive(SessionId::new(1)).await.unwrap();
        let now = app.until("el problema", |now| now.problem.is_some()).await;
        assert!(matches!(now.problem, Some(StoreError::NotSaved { .. })));
        // No impide seguir: la sesión está parada y archivada.
        assert!(now.get(SessionId::new(1)).unwrap().archived);
        unblock(&world);
        app.until("que se guarde", |now| now.problem.is_none())
            .await;
        assert_eq!(app.saved(1)["archived"], true);
    });
}

#[test]
fn la_segunda_app_las_ensena_y_no_las_toca() {
    run(async |world| {
        let mut first = world.app().await;
        first.create(1, "menú").await;
        first.settle().await;
        let asked = world.calls("status").len();

        let mut second = world.start_in("sesiones");
        let now = second
            .until("que se vean", |now| now.access == Access::OtherApp)
            .await;
        let shown = now.get(SessionId::new(1)).unwrap();
        assert_eq!(shown.name, "menú");
        assert_eq!(shown.phase, Phase::Stopped(Stopped::Closed));
        assert_eq!(shown.can, crate::Can::default());
        second.manager.refresh(SessionId::new(1));
        second.settle().await;
        assert_eq!(world.calls("status").len(), asked);
        world.take_log();
        let id = SessionId::new(1);
        let resumed = second.manager.resume(id, crate::Resume::Previous).await;
        assert_eq!(resumed, Err(Error::OtherApp));
        assert_eq!(second.manager.stop(id).await, Err(Error::OtherApp));
        let new = second.new_session(2, "otra");
        assert_eq!(second.manager.create(new).await, Err(Error::OtherApp));
        // Lo que cree la otra se ve aquí.
        first.create(2, "ayuda").await;
        second.until("la nueva", |now| now.list.len() == 2).await;
        assert_eq!(world.calls("open").len(), 1);
    });
}

/// Quien cierra una ventana no espera que en otra arranquen sus agentes.
#[test]
fn si_la_primera_se_cierra_mucho_despues_la_segunda_se_las_queda_sin_lanzarlas() {
    run(async |world| {
        let mut first = world.app().await;
        first.create(1, "menú").await;
        let mut second = world.start_in("sesiones");
        second.manager.restore_all().await;
        assert_eq!(second.watch.now().access, Access::OtherApp);

        first.manager.shutdown().await;
        let start = tokio::time::Instant::now();
        let now = second
            .until("quedárselas", |now| now.access == Access::Own)
            .await;
        assert!(start.elapsed() <= Duration::from_secs(5));
        let session = now.get(SessionId::new(1)).unwrap();
        assert_eq!(session.phase, Phase::Stopped(Stopped::Closed));
        assert!(session.can.resume);
        tokio::time::sleep(Duration::from_secs(60)).await;
        assert_eq!(world.calls("open").len(), 1);
        // Seguían en marcha: la próxima vez sí.
        assert_eq!(second.saved(1)["launch"]["running"], true);
    });
}

/// Cerrar y volver a abrir deprisa.
#[test]
fn si_la_primera_se_esta_cerrando_la_segunda_la_espera_y_las_reanuda() {
    run(async |world| {
        let mut first = world.app().await;
        first.create(1, "menú").await;
        let mut second = world.start_in("sesiones");
        let restored = second.manager.restore_all();
        second
            .until("que las tenga la otra", |now| {
                now.access == Access::OtherApp
            })
            .await;
        tokio::time::sleep(Duration::from_secs(10)).await;
        first.manager.shutdown().await;
        restored.await;
        assert_eq!(second.info(1).phase, Phase::Agent(SessionState::Unknown));
        assert_eq!(world.calls("open").len(), 2);
    });
}

/// Si no se espera al final, puede quedar un agente vivo, y otra app lo lanzaría por segunda vez.
#[test]
fn cerrarse_a_medias_no_suelta_las_sesiones() {
    run(async |world| {
        let mut first = world.app().await;
        first.create(1, "menú").await;
        world.hold("close");
        let closing = tokio::time::timeout(Duration::from_secs(5), first.manager.shutdown());
        assert!(closing.await.is_err());
        let mut second = world.start_in("sesiones");
        second.manager.restore_all().await;
        assert_eq!(second.watch.now().access, Access::OtherApp);
        // En cuanto acaba, sí.
        world.let_go("close");
        second
            .until("quedárselas", |now| now.access == Access::Own)
            .await;
    });
}

/// Ni aunque se suelte todo menos el proceso: es lo que pasa si `tg-core` se cansa de esperar.
#[test]
fn olvidar_que_se_manda_no_lo_suelta() {
    run(async |world| {
        let folder = world.path("sesiones");
        {
            let _first = Owner::take(&folder).unwrap();
            assert!(Owner::take(&folder).is_none());
        }
        assert!(Owner::take(&folder).is_none());

        let other = world.path("otras");
        Owner::take(&other).unwrap().release();
        assert!(Owner::take(&other).is_some());
    });
}

/// Una de las sesiones puede ser la que tumba la app, y entonces no se podría abrir nunca.
#[test]
fn si_la_app_muere_dos_veces_nada_mas_reanudar_a_la_tercera_no_reanuda() {
    run(async |world| {
        let mut app = world.app().await;
        app.create(1, "menú").await;
        app.create(2, "ayuda").await;
        app.settle().await;
        let opened = world.calls("open").len();
        world.copy_disk("muere-1");
        for (from, to, attempts) in [("muere-1", "muere-2", 1), ("muere-2", "muere-3", 2)] {
            let mut app = world.app_in(from).await;
            world.hold("open");
            let before = world.calls("open").len();
            let restored = app.manager.restore_all();
            world.wait("open", before + 1).await;
            // Se apunta antes de lanzar la primera, que puede ser la que tumbe la app.
            let text = fs::read(world.path(from).join("sessions.json")).unwrap();
            let disk: serde_json::Value = serde_json::from_slice(&text).unwrap();
            assert_eq!(disk["restore_attempts"], attempts);
            world.let_go("open");
            restored.await;
            assert!(!app.watch.now().restore_skipped);
            fs::create_dir_all(world.path(to)).unwrap();
            fs::write(world.path(to).join("sessions.json"), text).unwrap();
        }
        assert_eq!(world.calls("open").len(), opened + 4);

        let mut app = world.app_in("muere-3").await;
        app.manager.restore_all().await;
        let now = app.watch.now();
        assert!(now.restore_skipped);
        assert!(now.list.iter().all(|session| session.can.resume));
        assert_eq!(world.calls("open").len(), opened + 4);
        app.settle().await;
        let text = fs::read(world.path("muere-3/sessions.json")).unwrap();
        let disk: serde_json::Value = serde_json::from_slice(&text).unwrap();
        assert_eq!(disk["restore_attempts"], 0);
        assert_eq!(disk["sessions"][0]["launch"]["running"], false);
    });
}

#[test]
fn si_la_app_dura_o_se_cierra_bien_la_cuenta_vuelve_a_cero() {
    run(async |world| {
        let mut app = world.app().await;
        app.create(1, "menú").await;
        app.manager.shutdown().await;
        let attempts = || world.read_disk()["restore_attempts"].clone();

        let app = world.app().await;
        app.manager.restore_all().await;
        assert_eq!(attempts(), json!(1));
        tokio::time::sleep(Duration::from_secs(31)).await;
        app.settle().await;
        assert_eq!(attempts(), json!(0));
        app.manager.shutdown().await;

        let app = world.app().await;
        app.manager.restore_all().await;
        assert_eq!(attempts(), json!(1));
        app.manager.shutdown().await;
        assert_eq!(attempts(), json!(0));
    });
}
