//! Crear una sesión: qué se hace y en qué orden, qué queda si un paso falla y qué si la app muere
//! en él.

use std::time::Duration;

use tg_agent::{AgentId, DetectError, Opening};
use tg_types::{SessionId, SessionState};
use tg_worktree::{PrepareEnd, State};

use super::world::run;
use crate::{Error, NewSession, Phase, Removal, Resume, Stopped};

const ONE: SessionId = SessionId::new(1);

#[test]
fn crear_una_en_su_carpeta() {
    run(async |world| {
        let mut app = world.app().await;
        let created = app.manager.create(app.new_session(1, "menú"));
        // Ya está en la lista, antes de esperar a nada.
        let info = app.info(1);
        assert_eq!((&info.phase, &info.folder), (&Phase::Creating, &None));
        assert!(info.can.stop && !info.can.remove && !info.can.archive && !info.can.resume);
        let created = created.await.unwrap();
        assert_eq!(created.warnings.len(), 1);
        assert_eq!(
            world.take_log(),
            [
                // Ni en el repositorio ni en los worktrees se busca un agente.
                "without repo wt",
                "detect claude-code",
                "create menú de su rama en repo",
                "created menú",
                "open nueva c1 en wt/repo/menú",
            ]
            .map(|call| call.replace("c1", &conversation(&app)))
        );
        let info = app.info(1);
        assert_eq!(info.phase, Phase::Agent(SessionState::Unknown));
        assert_eq!(info.name, "menú");
        assert_eq!(info.agent_name, "El agente");
        assert_eq!(info.project, world.path("repo"));
        assert_eq!(info.folder, Some(world.path("wt/repo/menú")));
        assert!(info.own_folder && info.since.is_some());
        assert_eq!(info.opening, Some(Opening::New));

        // Hasta que trabaje no se sabe si hay conversación, y se apunta así.
        app.settle().await;
        let launch = &app.saved(1)["launch"];
        assert_eq!(
            (&launch["running"], &launch["worked"]),
            (&true.into(), &().into())
        );
        assert_eq!(app.saved(1)["worktree"]["base"], "refs/heads/main");
    });
}

fn conversation(app: &super::world::App) -> String {
    let id = &app.saved(1)["launch"]["conversation"];
    id.as_str().unwrap().to_owned()
}

#[test]
fn en_una_carpeta_del_usuario_no_se_toca_nada() {
    run(async |world| {
        let mut app = world.app().await;
        let created = app.manager.create(app.loose_session(1, "suelta"));
        // No hay carpeta que hacer.
        assert_eq!(app.info(1).phase, Phase::Starting);
        created.await.unwrap();
        let log = world.take_log();
        assert_eq!(log[..2], ["without suelta wt", "detect claude-code"]);
        assert!(log[2].starts_with("open nueva") && log[2].ends_with("en suelta"));
        assert_eq!(log.len(), 3);
        let info = app.info(1);
        // Sin nombre, el de su carpeta.
        assert_eq!((&info.name[..], info.own_folder), ("suelta", false));
        assert_eq!(info.project, world.path("suelta"));
        assert_eq!(app.saved(1)["repository"], serde_json::Value::Null);

        // En una de un repositorio se agrupa con las demás, y se apunta que se usa, por si es un
        // worktree de otra.
        let sub = world.path("repo/web");
        std::fs::create_dir(&sub).unwrap();
        app.manager
            .create(app.loose_session(2, "repo/web"))
            .await
            .unwrap();
        assert_eq!(app.info(2).project, world.path("repo"));
        assert_eq!(world.calls("take"), ["take repo"]);
        assert_eq!(
            world.calls("without").pop().unwrap(),
            "without repo repo/web wt"
        );
    });
}

/// En una subcarpeta del worktree de otra sesión, un `claude` que haya en él es del repositorio
/// igual que uno que haya en el principal.
#[test]
fn en_una_carpeta_de_dentro_de_un_worktree() {
    run(async |world| {
        let mut app = world.app().await;
        app.create(1, "menú").await;
        std::fs::create_dir(world.path("wt/repo/menú/web")).unwrap();
        world.take_log();
        app.manager
            .create(app.loose_session(2, "wt/repo/menú/web"))
            .await
            .unwrap();
        let log = world.take_log();
        let without = "without repo wt wt/repo/menú wt/repo/menú/web";
        assert_eq!(log[..2], ["take wt/repo/menú", without]);

        // La orden de preparación que se enseña es la que se ejecutaría, que es la del principal.
        let text = format!(
            "[worktrees.prepare]\n'{}' = \"npm install\"\n'{}' = \"otra\"\n",
            world.path("repo").display(),
            world.path("wt/repo/menú").display(),
        );
        let loaded = tg_settings::parse(text.as_bytes()).unwrap();
        assert_eq!(loaded.problems, []);
        app.manager.set_settings(std::sync::Arc::new(loaded));
        let info = app.manager.look_at(world.path("wt/repo/menú/web")).await;
        assert_eq!(info.unwrap().prepare.as_deref(), Some("npm install"));
    });
}

/// Una sola que no se pudiera escribir impediría guardar todas las demás.
#[test]
fn lo_que_no_se_puede_guardar_no_se_crea() {
    run(async |world| {
        let app = world.app().await;
        // La carpeta principal, que la dice git.
        world.fail("text", 1);
        let failed = app.manager.create(app.new_session(1, "menú")).await;
        let bad = super::world::not_text(&world.path("repo"));
        assert_eq!(failed, Err(Error::BadFolder(bad)));
        assert_eq!(world.calls("create"), [""; 0]);

        // La del worktree: la raíz era de texto, y lleva por un enlace a otra que no.
        world.fail("link", 1);
        let failed = app.manager.create(app.new_session(1, "menú")).await;
        let bad = super::world::not_text(&world.path("wt/repo/menú"));
        assert_eq!(failed, Err(Error::BadFolder(bad)));
        assert_eq!(world.calls("open"), [""; 0]);
        app.settle().await;
        assert_eq!(world.read_disk()["sessions"], serde_json::json!([]));
        let mut app = app;
        assert_eq!(app.watch.now().problem, None);
    });
}

/// Sin git, o con uno que no se fía del repositorio, se puede trabajar en una carpeta. Pero el
/// repositorio es el mismo, y un `claude` que haya en él tampoco vale.
#[test]
fn sin_git_tampoco_se_busca_el_agente_en_el_repositorio() {
    run(async |world| {
        let mut app = world.app().await;
        for name in ["ajeno/.git", "ajeno/web/src"] {
            std::fs::create_dir_all(world.path(name)).unwrap();
        }
        world.fail("repository", 1);
        app.manager
            .create(app.loose_session(1, "ajeno/web/src"))
            .await
            .unwrap();
        assert_eq!(world.take_log()[0], "without ajeno ajeno/web/src wt");
        assert_eq!(app.info(1).project, world.path("ajeno/web/src"));
    });
}

#[test]
fn lo_que_no_se_puede_pedir() {
    run(async |world| {
        let mut app = world.app().await;
        app.create(1, "menú").await;
        world.take_log();
        let good = app.new_session(2, "x");
        let unknown = AgentId::new("otro").unwrap();
        let cases = [
            (app.new_session(1, "x"), Error::Taken(ONE)),
            (
                NewSession {
                    agent: unknown.clone(),
                    ..good.clone()
                },
                Error::UnknownAgent(unknown),
            ),
            (
                NewSession {
                    folder: "repo".into(),
                    ..good.clone()
                },
                Error::BadFolder("repo".into()),
            ),
        ];
        for (new, error) in cases {
            assert_eq!(app.manager.create(new).await, Err(error));
        }
        assert_eq!(world.take_log(), [""; 0]);

        let gone = world.path("no está");
        let new = NewSession {
            folder: gone.clone(),
            ..good.clone()
        };
        assert_eq!(app.manager.create(new).await, Err(Error::NoFolder(gone)));
        let loose = world.path("suelta");
        let new = NewSession {
            folder: loose.clone(),
            ..good
        };
        let failed = app.manager.create(new).await;
        assert_eq!(failed, Err(Error::NoRepository(loose)));
        assert_eq!(app.watch.now().list.len(), 1);
        assert_eq!(world.take_log(), [""; 0]);
    });
}

/// Con un error no queda ni sesión, ni worktree, ni nada en el disco.
#[test]
fn si_un_paso_falla_no_queda_nada() {
    let undone = "remove wt/repo/menú sin perder";
    for (step, calls) in [
        ("repository", &[][..]),
        ("detect", &["detect"]),
        ("create", &["detect", "create"]),
        ("open", &["detect", "create", "created", "open", undone]),
    ] {
        run(async |world| {
            let mut app = world.app().await;
            world.fail(step, 1);
            let failed = app.manager.create(app.new_session(1, "menú")).await;
            match (step, failed.unwrap_err()) {
                ("repository", Error::Git(_)) => {}
                ("detect", error) => {
                    let why = DetectError::NotInstalled;
                    assert_eq!(error, Error::Agent("El agente".to_owned(), why));
                }
                ("create", Error::Worktree(tg_worktree::Error::NoCommits)) => {}
                ("open", error) => assert_eq!(error, Error::Terminal("no quiere".to_owned())),
                (_, error) => panic!("{step}: {error:?}"),
            }
            assert_eq!(app.watch.now().list.len(), 0, "{step}");
            app.settle().await;
            let log = world.take_log();
            let log: Vec<_> = log
                .iter()
                .filter(|call| !call.starts_with("without"))
                .collect();
            assert_eq!(log.len(), calls.len(), "{step}: {log:?}");
            assert!(
                log.iter()
                    .zip(calls)
                    .all(|(call, start)| call.starts_with(start))
            );
            assert_eq!(app.watch.now().leftovers.len(), 0, "{step}");
            let disk = world.path("sesiones/sessions.json");
            if disk.exists() {
                assert_eq!(world.read_disk()["sessions"], serde_json::json!([]));
            }
            // Y se puede volver a pedir con el mismo número.
            app.create(1, "menú").await;
        });
    }
}

/// Lo que haya puesto el usuario, desde que lo pone.
#[test]
fn los_ajustes_cuentan_al_crear_y_al_lanzar() {
    run(async |world| {
        let mut app = world.app().await;
        app.create(1, "antes").await;
        let quoted = |name: &str| format!("'{}'", world.path(name).display());
        let text = format!(
            "[worktrees]\nroot = {}\n\n[worktrees.prepare]\n{} = \"npm install\"\n\n\
             [agents.claude-code]\nprogram = 'otro'\nargs = [\"--model\", \"a b\"]\n",
            quoted("corta"),
            quoted("repo"),
        );
        let loaded = tg_settings::parse(text.as_bytes()).unwrap();
        assert_eq!(loaded.problems, []);
        app.manager.set_settings(std::sync::Arc::new(loaded));
        world.take_log();

        // La orden es la del repositorio, aunque se pida desde una carpeta de dentro.
        std::fs::create_dir(world.path("repo/web")).unwrap();
        let info = app.manager.look_at(world.path("repo/web")).await.unwrap();
        assert_eq!(info.prepare.as_deref(), Some("npm install"));
        let new = NewSession {
            folder: world.path("repo/web"),
            from: Some("refs/heads/otra".to_owned()),
            ..app.new_session(2, "ayuda")
        };
        app.manager.create(new).await.unwrap();
        let log = world.take_log();
        // Tampoco en la raíz de antes: ahí sigue lo que se hizo.
        assert_eq!(log[0], "without corta repo repo/web wt");
        assert_eq!(log[1], "detect otro");
        let created = "create ayuda de refs/heads/otra en repo con «npm install»";
        assert_eq!(log[2], created);
        assert!(
            log[4].ends_with(" --model a b en corta/repo/ayuda"),
            "{log:?}"
        );
        app.settle().await;
        assert_eq!(app.saved(2)["worktree"]["base"], "refs/heads/otra");

        // Las carpetas sin sesión se buscan en las dos raíces: la de antes puede tener alguna.
        app.manager.shutdown().await;
        world.take_log();
        let app = world.app().await;
        app.settle().await;
        assert_eq!(
            world.calls("list"),
            ["list repo en wt", "list repo en corta"]
        );
    });
}

/// En ella puede haber algo de la orden de preparación, y no se borra sin preguntar.
#[test]
fn si_quitar_la_carpeta_perderia_algo_la_sesion_se_queda() {
    run(async |world| {
        let mut app = world.app().await;
        world.fail("open", 1);
        world.fail("remove", 1);
        let created = app.manager.create(app.new_session(1, "menú")).await;
        assert_eq!(created.unwrap().warnings.len(), 1);
        let info = app.info(1);
        let why = Error::Terminal("no quiere".to_owned());
        assert_eq!(info.phase, Phase::Stopped(Stopped::Failed(why)));
        assert!(info.can.resume && info.can.remove);
        assert!(world.path("wt/repo/menú").exists());
        app.settle().await;
        assert_eq!(app.saved(1)["launch"]["running"], false);
        assert_eq!(app.watch.now().leftovers.len(), 0);

        app.manager.resume(ONE, Resume::Previous).await.unwrap();
        // No llegó a trabajar: empieza de cero, y no hay nada que contar.
        assert_eq!(app.info(1).opening, Some(Opening::New));
    });
}

#[test]
fn pararla_mientras_se_busca_el_agente() {
    run(async |world| {
        let mut app = world.app().await;
        world.hold("detect");
        let created = app.manager.create(app.new_session(1, "menú"));
        world.wait("detect", 1).await;
        app.manager.stop(ONE).await.unwrap();
        // No espera a que el programa conteste.
        assert_eq!(created.await, Err(Error::Cancelled));
        assert_eq!(app.watch.now().list.len(), 0);
        world.let_go("detect");
        app.settle().await;
        assert_eq!(world.calls("create"), [""; 0]);
    });
}

/// Parar corta la orden de preparación, y después se deshace como siempre.
#[test]
fn pararla_mientras_se_hace_la_carpeta() {
    for loses in [false, true] {
        run(async |world| {
            let mut app = world.app().await;
            world.hold("created");
            let created = app.manager.create(app.new_session(1, "menú"));
            world.wait("created", 1).await;
            app.manager.stop(ONE).await.unwrap();
            assert_eq!(app.info(1).phase, Phase::Creating);
            if loses {
                world.fail("remove", 1);
            }
            world.let_go("created");
            let created = created.await;
            assert_eq!(world.calls("open"), [""; 0]);
            assert_eq!(world.path("wt/repo/menú").exists(), loses);
            if loses {
                assert_eq!(created.unwrap().prepared.unwrap().end, PrepareEnd::Stopped);
                assert_eq!(app.info(1).phase, Phase::Stopped(Stopped::Closed));
            } else {
                assert_eq!(created, Err(Error::Cancelled));
                assert_eq!(app.watch.now().list.len(), 0);
            }
        });
    }
}

/// Sin la respuesta no se sabe si el agente ha nacido: se espera, se cierra y se deshace.
#[test]
fn pararla_mientras_nace_el_agente() {
    run(async |world| {
        let mut app = world.app().await;
        world.hold("open");
        let created = app.manager.create(app.new_session(1, "menú"));
        world.wait("open", 1).await;
        app.manager.stop(ONE).await.unwrap();
        app.settle().await;
        assert_eq!(app.info(1).phase, Phase::Starting);
        world.let_go("open");
        assert_eq!(created.await, Err(Error::Cancelled));
        let log = world.take_log();
        let last = ["close term-1", "remove wt/repo/menú sin perder"];
        assert_eq!(log[log.len() - 2..], last);
        assert_eq!(app.watch.now().list.len(), 0);
    });
}

/// Lo que hay al volver, según dónde muriera la app. Nada se borra solo, y nada se queda sin que
/// se diga.
#[test]
fn si_la_app_muere_en_cada_paso() {
    for step in ["detect", "create", "created", "open"] {
        run(async |world| {
            let app = world.app().await;
            world.hold(step);
            let _created = app.manager.create(app.new_session(1, "menú"));
            world.wait(step, 1).await;
            // Que dé tiempo a guardar lo que se guarde sin haberlo pedido.
            app.settle_blocked().await;
            world.copy_disk("después");
            let folder = world.path("wt/repo/menú");
            assert_eq!(folder.exists(), matches!(step, "created" | "open"));

            let mut app = world.app_in("después").await;
            if step == "created" {
                app.until("la carpeta", |now| !now.leftovers.is_empty())
                    .await;
            }
            app.settle_blocked().await;
            let now = app.watch.now();
            if step == "detect" {
                assert_eq!((now.list.len(), now.leftovers.len()), (0, 0));
                return;
            }
            let info = app.info(1);
            let left: Vec<_> = now.leftovers.iter().map(|one| &one.id.path).collect();
            if step == "open" {
                assert_eq!(info.phase, Phase::Stopped(Stopped::Closed));
                assert_eq!(left.len(), 0);
                world.let_go("open");
                app.manager.restore_all().await;
                assert_eq!(app.info(1).opening, Some(Opening::New));
                return;
            }
            assert_eq!(info.phase, Phase::Stopped(Stopped::Interrupted));
            assert!(info.can.remove && !info.can.resume && !info.can.archive);
            let expected = if step == "created" {
                vec![&folder]
            } else {
                vec![]
            };
            assert_eq!(left, expected);
            app.manager.restore_all().await;
            let resumed = app.manager.resume(ONE, Resume::New).await;
            assert_eq!(resumed, Err(Error::Interrupted));
            app.manager.remove(ONE, Removal::KeepFolder).await.unwrap();
            assert_eq!(app.watch.now().list.len(), 0);
            assert_eq!(folder.exists(), step == "created");
        });
    }
}

/// No se deshace: el usuario no la ha parado, y la próxima vez se lanza.
#[test]
fn si_la_app_se_cierra_mientras_se_crea_se_lanza_la_proxima_vez() {
    run(async |world| {
        let app = world.app().await;
        world.hold("created");
        let created = app.manager.create(app.new_session(1, "menú"));
        world.wait("created", 1).await;
        let closed = app.manager.shutdown();
        world.let_go("created");
        assert!(created.await.is_ok());
        closed.await;
        assert_eq!(world.calls("open"), [""; 0]);
        assert_eq!(world.calls("remove"), [""; 0]);

        let mut app = world.app().await;
        app.manager.restore_all().await;
        assert_eq!(app.info(1).opening, Some(Opening::New));
        assert_eq!(world.calls("open").len(), 1);
    });
}

/// Antes de que haya carpeta no hay nada que guardar.
#[test]
fn si_la_app_se_cierra_antes_de_hacer_la_carpeta_no_queda_sesion() {
    run(async |world| {
        let app = world.app().await;
        world.hold("detect");
        let created = app.manager.create(app.new_session(1, "menú"));
        let loose = app.manager.create(app.loose_session(2, "suelta"));
        world.wait("detect", 2).await;
        app.manager.shutdown().await;
        assert_eq!(created.await, Err(Error::Closing));
        assert_eq!(loose.await, Err(Error::Closing));
        world.let_go("detect");

        // Cuatro se están haciendo, y la quinta está apuntada y espera su turno.
        let app = world.app().await;
        world.hold("created");
        let created: Vec<_> = (1..=5)
            .map(|id| app.manager.create(app.new_session(id, &format!("t{id}"))))
            .collect();
        world.wait("created", 4).await;
        app.settle_blocked().await;
        let closed = app.manager.shutdown();
        world.let_go("created");
        let mut kept = 0;
        for created in created {
            kept += usize::from(created.await.is_ok());
        }
        closed.await;
        assert_eq!(kept, 4);
        let mut app = world.app().await;
        let now = app.watch.now();
        assert_eq!(now.list.len(), 4);
        assert!(now.list.iter().all(|session| session.folder.is_some()));
    });
}

/// La había parado el usuario antes de cerrar: se deshace igual.
#[test]
fn cerrar_la_app_no_salva_a_la_que_se_habia_parado() {
    run(async |world| {
        let app = world.app().await;
        world.hold("created");
        let created = app.manager.create(app.new_session(1, "menú"));
        world.wait("created", 1).await;
        app.manager.stop(ONE).await.unwrap();
        let closed = app.manager.shutdown();
        world.let_go("created");
        assert_eq!(created.await, Err(Error::Cancelled));
        closed.await;
        assert!(!world.path("wt/repo/menú").exists());
    });
}

/// Una orden de preparación puede durar media hora.
#[test]
fn crear_varias_no_impide_reanudar_ni_quitar_otra() {
    run(async |world| {
        let mut app = world.app().await;
        app.create(9, "vieja").await;
        app.manager.stop(SessionId::new(9)).await.unwrap();
        world.hold("created");
        for id in 1..=6 {
            let _created = app.manager.create(app.new_session(id, &format!("t{id}")));
        }
        world.wait("created", 5).await;
        app.settle_blocked().await;
        // De cuatro en cuatro, contando la de antes.
        assert_eq!(world.calls("created").len(), 5);
        let old = SessionId::new(9);
        let resumed = app.manager.resume(old, Resume::Previous);
        resumed.await.unwrap();
        world.exit(app.info(9).terminal.unwrap(), 0);
        app.until("que acabe", |now| now.get(old).unwrap().can.remove)
            .await;
        let safe = Removal::Folder(tg_worktree::RemoveMode::Safe);
        app.manager.remove(old, safe).await.unwrap();
        world.let_go("created");
        app.until("que estén todas", |now| {
            let is_live = |phase: &Phase| matches!(phase, Phase::Agent(_));
            // Las seis: ninguna se ha cansado de esperar.
            now.list.len() == 6 && now.list.iter().all(|session| is_live(&session.phase))
        })
        .await;
    });
}

#[test]
fn que_hay_en_una_carpeta_y_que_agentes() {
    run(async |world| {
        let mut app = world.app().await;
        let info = app.manager.look_at(world.path("repo")).await.unwrap();
        assert_eq!(info.repository.unwrap().main, world.path("repo"));
        assert_eq!(info.branches.len(), 1);
        assert_eq!(info.prepare, None);
        let info = app.manager.look_at(world.path("suelta")).await.unwrap();
        assert_eq!((info.repository, info.branches.len()), (None, 0));
        let gone = world.path("no está");
        let looked = app.manager.look_at(gone.clone()).await;
        assert_eq!(looked, Err(Error::NoFolder(gone)));
        let looked = app.manager.look_at("repo".into()).await;
        assert_eq!(looked, Err(Error::BadFolder("repo".into())));
        // Si git no contesta se puede trabajar en ella, que es lo que hace `create`: no es un
        // error, y se dice por qué no hay worktree.
        for failing in ["repository", "branches"] {
            world.fail(failing, 1);
            let info = app.manager.look_at(world.path("repo")).await.unwrap();
            assert_eq!((info.repository, info.branches.len()), (None, 0));
            assert!(info.problem.is_some(), "{failing}");
        }
        let info = app.manager.look_at(world.path("suelta")).await.unwrap();
        assert_eq!(info.problem, None);

        app.create(1, "menú").await;
        world.take_log();
        world.fail("detect", 1);
        let agents = app.manager.find_agents().await;
        let names: Vec<_> = agents.iter().map(|one| one.agent.name.clone()).collect();
        assert_eq!(names, ["El agente", "El callado"]);
        assert_eq!(agents.iter().filter(|one| one.found.is_ok()).count(), 1);
        // Un `claude` de un repositorio no se ejecuta ni para preguntarle la versión.
        assert_eq!(world.calls("without"), ["without repo", "without repo"]);
    });
}

/// Las que se están haciendo no son sobras, y las que deja otra app tampoco lo parecen.
#[test]
fn las_carpetas_sin_sesion() {
    run(async |world| {
        let mut app = world.app().await;
        app.create(1, "menú").await;
        world.put_tree("rota", State::Broken);
        world.put_tree("a-medias", State::Unfinished);
        world.put_tree("suya", State::Ready);
        world.put_tree("ocupada", State::Busy);
        world.put_tree("perdida", State::Missing);
        // Se miran al abrir, y al crear o quitar algo.
        app.manager.shutdown().await;
        let mut app = world.app().await;
        let now = app
            .until("las que sobran", |now| !now.leftovers.is_empty())
            .await;
        let names = |now: &crate::Sessions| {
            let names = now.leftovers.iter().map(|one| world.short(&one.id.path));
            names.collect::<Vec<_>>()
        };
        assert_eq!(
            names(&now),
            ["wt/repo/rota", "wt/repo/a-medias", "wt/repo/suya"]
        );

        let loose = now.leftovers[2].id.clone();
        world.fail("remove", 1);
        let safe = tg_worktree::RemoveMode::Safe;
        let failed = app.manager.remove_leftover(loose.clone(), safe.clone());
        let Err(Error::Worktree(tg_worktree::Error::WouldLose(losses))) = failed.await else {
            panic!("no dice lo que se perdería");
        };
        let mode = tg_worktree::RemoveMode::Discard(losses);
        app.manager
            .remove_leftover(loose.clone(), mode)
            .await
            .unwrap();
        assert_eq!(
            names(&app.watch.now()),
            ["wt/repo/rota", "wt/repo/a-medias"]
        );
        // La de una sesión no es una sobra.
        let owned = tg_worktree::WorktreeId {
            path: world.path("wt/repo/menú"),
            ..loose
        };
        let refused = app.manager.remove_leftover(owned.clone(), safe).await;
        assert_eq!(refused, Err(Error::NoFolder(owned.path)));

        // Mientras se crea una, no se sabe si la suya es una de esas.
        world.hold("created");
        let _created = app.manager.create(app.new_session(2, "ayuda"));
        world.wait("created", 2).await;
        assert_eq!(app.watch.now().leftovers.len(), 0);
        world.let_go("created");
        let now = app
            .until("las que sobran", |now| !now.leftovers.is_empty())
            .await;
        assert_eq!(names(&now).len(), 2);
    });
}

/// Una lista que se pidió antes de quitar una carpeta y llega después no la trae de vuelta.
#[test]
fn una_lista_de_antes_no_devuelve_la_carpeta_que_se_ha_quitado() {
    run(async |world| {
        let mut app = world.app().await;
        app.create(1, "menú").await;
        world.put_tree("suelta", State::Ready);
        app.manager.shutdown().await;
        let mut app = world.app().await;
        let now = app
            .until("la que sobra", |now| now.leftovers.len() == 1)
            .await;
        let loose = now.leftovers[0].id.clone();
        // Un intento que no sale hace que se listen otra vez, y esa lista se queda a medias.
        world.take_log();
        world.hold("list");
        world.fail("remove", 1);
        let safe = tg_worktree::RemoveMode::Safe;
        let failed = app.manager.remove_leftover(loose.clone(), safe.clone());
        assert!(failed.await.is_err());
        world.wait("list", 1).await;
        app.manager.remove_leftover(loose, safe).await.unwrap();
        assert_eq!(app.watch.now().leftovers, []);
        // La siguiente no puede arreglar nada: lo que se ve es lo que dejó la de antes.
        world.fail("lists", 1);
        world.let_go("list");
        world.wait("list", 2).await;
        assert_eq!(app.watch.now().leftovers, []);
    });
}

/// Una que se ha quedado sin carpeta, o a la que le faltan archivos, se dice al abrir la app.
#[test]
fn una_sesion_sin_su_carpeta_se_nota_sin_abrirla() {
    run(async |world| {
        let mut app = world.app().await;
        app.create(1, "menú").await;
        app.create(2, "ayuda").await;
        app.manager.shutdown().await;
        world.set_tree("menú", State::Missing);
        world.set_tree("ayuda", State::Broken);
        let mut app = world.app().await;
        let why = Error::NoFolder(world.path("wt/repo/menú"));
        app.until_phase(1, Phase::Stopped(Stopped::Failed(why)))
            .await;
        let why = tg_worktree::Error::Broken(world.path("wt/repo/ayuda"));
        app.until_phase(2, Phase::Stopped(Stopped::Failed(why.into())))
            .await;
    });
}

/// `since` cuenta desde que cambió, y la hora es la que se da desde fuera.
#[test]
fn la_hora_es_la_de_fuera() {
    run(async |world| {
        let mut app = world.app().await;
        app.create(1, "menú").await;
        let since = app.info(1).since.unwrap();
        let start = std::time::UNIX_EPOCH + Duration::from_secs(1_798_000_000);
        assert!(since > start && since < start + Duration::from_secs(1000));
    });
}
