//! Los tests de `.github/workflows/nightly.yml`. No hay nada más: lo que hacen sus
//! trabajos está en `mutants`, en `gpui_canary`, en `first_screens` y en el binario `vt-fuzz`.

use std::collections::BTreeMap;
use std::fs;
use std::process::Command;

use crate::testing::TempFolder;
use crate::{first_screens, tools, workspace_root};

fn workflow() -> String {
    fs::read_to_string(workspace_root().join(".github/workflows/nightly.yml")).unwrap()
}

/// Cada trabajo con sus líneas, sin los comentarios. Un trabajo empieza en una línea con
/// dos espacios delante y dos puntos detrás, después de `jobs:`.
fn jobs(text: &str) -> BTreeMap<&str, Vec<&str>> {
    let mut jobs: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let mut current = "";
    let written = text.lines().skip_while(|line| *line != "jobs:").skip(1);
    for line in written.filter(|line| !line.trim_start().starts_with('#')) {
        if let Some(name) = line
            .strip_prefix("  ")
            .and_then(|line| line.strip_suffix(':'))
            && !name.starts_with(' ')
        {
            current = name;
        }
        jobs.entry(current).or_default().push(line);
    }
    jobs.remove("");
    jobs
}

/// Cuándo van solos: todos menos el canario, cada noche; y él, los domingos.
const EVERY_NIGHT: &str = "23 2 * * *";
const SUNDAYS: &str = "41 3 * * 0";

/// La condición de un trabajo: que lo pida quien lo lanza a mano, o que sea su hora. A mano no
/// hay hora ninguna, y a cada hora no van los de la otra.
fn condition(name: &str) -> String {
    let other = if name == "canario-gpui" {
        EVERY_NIGHT
    } else {
        SUNDAYS
    };
    format!(
        "contains(fromJSON('[\"todos\", \"{name}\"]'), inputs.trabajo || 'todos') && \
         github.event.schedule != '{other}'"
    )
}

#[test]
fn van_solos_a_su_hora_y_cada_trabajo_se_puede_lanzar_suelto() {
    let text = workflow();
    let on: Vec<&str> = text
        .lines()
        .skip_while(|line| *line != "on:")
        .skip(1)
        .take_while(|line| line.starts_with(' '))
        .collect();
    let times = [EVERY_NIGHT, SUNDAYS].map(|time| format!("    - cron: \"{time}\""));
    let expected = ["  schedule:", &times[0], &times[1], "  workflow_dispatch:"];
    assert_eq!(on[..4], expected);

    let jobs = jobs(&text);
    let names: Vec<&str> = jobs.keys().copied().collect();
    let expected = [
        "agentes",
        "canario-aviso",
        "canario-gpui",
        "entrada-aleatoria",
        "mutantes",
    ];
    assert_eq!(names, expected);
    let options = "        options: [todos, entrada-aleatoria, mutantes, canario-gpui, agentes]";
    assert!(on.contains(&options), "{on:?}");
    for (name, lines) in &jobs {
        let has = |start: &str| lines.iter().any(|line| line.starts_with(start));
        assert!(has("    timeout-minutes: "), "{name}");
        // Ninguno espera a otro, menos el aviso.
        assert_eq!(has("    needs: "), *name == "canario-aviso", "{name}");
        if *name != "canario-aviso" {
            let condition = format!("    if: {}", condition(name));
            assert!(lines.contains(&&*condition), "{name}: {lines:#?}");
        }
    }
}

#[test]
fn ningun_trabajo_puede_escribir_y_el_aviso_no_puede_nada() {
    let text = workflow();
    let jobs = jobs(&text);
    assert!(
        text.contains("\npermissions:\n  contents: read\n\n"),
        "{text}"
    );
    let notice = &jobs["canario-aviso"];
    assert!(notice.contains(&"    permissions: {}"), "{notice:#?}");
    assert_eq!(text.matches("permissions:").count(), 2, "{text}");
    // No ejecuta nada del repositorio ni de fuera, y lo que dijo el canario llega en una
    // variable, no escrito dentro del guion.
    assert!(
        notice.iter().all(|line| !line.contains("uses:")),
        "{notice:#?}"
    );
    assert!(!script(&text).contains("${{"), "{text}");
    // Y nadie se queda con el permiso de la ejecución.
    for (name, lines) in &jobs {
        assert!(
            lines.iter().all(|line| !line.contains("github.token")),
            "{name}"
        );
        let checkouts = |part: &str| lines.iter().filter(|line| line.contains(part)).count();
        assert_eq!(
            checkouts("uses: actions/checkout@"),
            checkouts("persist-credentials: false"),
            "{name}"
        );
    }
}

/// Los pasos de un trabajo, cada uno con sus líneas.
fn steps<'a>(lines: &[&'a str]) -> Vec<Vec<&'a str>> {
    let mut steps: Vec<Vec<&str>> = Vec::new();
    for line in lines
        .iter()
        .skip_while(|line| **line != "    steps:")
        .skip(1)
    {
        if line.starts_with("      - ") {
            steps.push(Vec::new());
        }
        steps.last_mut().unwrap().push(line);
    }
    steps
}

/// Todo lo que haría que un trabajo que falla saliera bien, o que se avisara sin que
/// fallara nada.
#[test]
fn un_fallo_se_ve_y_el_aviso_sale_solo_si_lo_hay() {
    let text = workflow();
    let jobs = jobs(&text);
    assert!(!text.contains("continue-on-error"), "{text}");

    let conditions = |name: &str| -> Vec<&str> {
        let lines = jobs[name].iter();
        lines
            .filter_map(|line| line.trim_start().strip_prefix("if: "))
            .collect()
    };
    assert_eq!(
        conditions("entrada-aleatoria"),
        [condition("entrada-aleatoria")]
    );
    // El resumen y la lista, aunque falle.
    assert_eq!(
        conditions("mutantes"),
        [condition("mutantes").as_str(), "always()", "always()"]
    );
    assert_eq!(
        conditions("canario-gpui"),
        [condition("canario-gpui").as_str(), "failure()"]
    );
    assert_eq!(
        conditions("canario-aviso"),
        ["always() && needs.canario-gpui.outputs.informe != ''"]
    );

    let not_windows = "runner.os != 'Windows'";
    assert_eq!(
        conditions("agentes"),
        [&condition("agentes"), not_windows, not_windows, "always()"]
    );

    // Con una tubería, un paso de Linux falla por lo que hay delante solo si pide
    // `shell: bash`, que pone `pipefail`.
    let mut piped = Vec::new();
    for (name, lines) in &jobs {
        for step in steps(lines) {
            let run = step.iter().skip_while(|line| !line.contains(" run: "));
            if !run
                .filter(|line| !line.ends_with("run: |"))
                .any(|line| line.contains('|'))
            {
                continue;
            }
            assert!(step.contains(&"        shell: bash"), "{name}: {step:#?}");
            piped.push(*name);
        }
    }
    assert_eq!(piped, ["entrada-aleatoria"]);
}

/// GitHub cancela la ejecución que ya esperaba en el mismo grupo cuando llega otra. Con uno
/// para todo el workflow, lanzar tres trabajos sueltos seguidos cancelaría el segundo.
#[test]
fn lanzar_uno_no_cancela_a_otro() {
    let text = workflow();
    assert!(!text.contains("concurrency:"), "{text}");
}

#[test]
fn instala_las_versiones_de_xtask_y_lanza_el_binario_ya_compilado() {
    let text = workflow();
    let jobs = jobs(&text);
    let tool = |tool: &tools::Tool| format!("{}@{}", tool.package, tool.version);
    let (mutants, nextest) = (tool(&tools::MUTANTS), tool(&tools::NEXTEST));
    // La de Linux y macOS se compila, y las de Windows se bajan.
    let (ghostty, windows) = ("build-ghostty", "fetch-native");
    for (job, tools, natives, command) in [
        (
            "entrada-aleatoria",
            None,
            &[ghostty][..],
            "vt-fuzz --minutes 30",
        ),
        (
            "mutantes",
            Some(format!("{mutants},{nextest}")),
            &[ghostty],
            "mutants ${{ github.run_number }} 60 target/mutantes.md",
        ),
        (
            "canario-gpui",
            Some(nextest),
            &[windows],
            "gpui-canary target/canario-gpui.md",
        ),
        (
            "agentes",
            None,
            &[windows, ghostty],
            "first-screens target/agentes.md",
        ),
    ] {
        let lines = &jobs[job];
        let position = |part: &str| lines.iter().position(|line| line.contains(part));
        let installed = tools.map(|tools| format!("          tool: {tools}"));
        let found = lines
            .iter()
            .find(|line| line.starts_with("          tool: "));
        assert_eq!(found.copied(), installed.as_deref(), "{job}");
        assert_eq!(
            installed.is_some(),
            position("fallback: none").is_some(),
            "{job}"
        );
        // Las bibliotecas nativas, antes de lo que las usa.
        let build = position("run: cargo build --locked --package xtask");
        let run = position(&format!("./target/debug/xtask {command}"));
        for native in natives {
            let native = position(&format!("run: ./target/debug/xtask {native}"));
            assert!(
                build.is_some() && build < native && native < run,
                "{job}: {lines:#?}"
            );
        }
        assert!(position("cargo run").is_none(), "{job}");
    }
    // El tope del trabajo deja sitio para lo que dura y para prepararlo.
    for (job, minutes) in [("entrada-aleatoria", 30), ("mutantes", 60)] {
        let limit = jobs[job]
            .iter()
            .find_map(|line| line.strip_prefix("    timeout-minutes: "));
        assert!(
            limit.unwrap().parse::<u32>().unwrap() >= minutes + 20,
            "{job}"
        );
    }
}

/// Ejecuta tres programas de fuera: no se le da nada que pudieran usar ni estropear. Qué versión
/// de cada uno se baja lo dice solo `first_screens.rs`.
#[test]
fn los_agentes_van_sin_cuenta_en_los_tres_sistemas_y_no_dejan_nada() {
    let text = workflow();
    let lines = &jobs(&text)["agentes"];
    let has = |part: &str| lines.iter().any(|line| line.contains(part));
    // Uno por cada sistema del que hay paquete, y que uno falle no para a los demás.
    let os = lines
        .iter()
        .find_map(|line| line.strip_prefix("        os: ["));
    let os: Vec<&str> = os.unwrap().trim_end_matches(']').split(", ").collect();
    // Cada runner con su arquitectura: `ubuntu-24.04-arm` y `macos-15-intel` son otras, y para
    // ellas no hay paquete.
    let runners = [
        ("windows-2025", ("windows", "x86_64")),
        ("ubuntu-24.04", ("linux", "x86_64")),
        ("macos-15", ("macos", "aarch64")),
    ];
    assert_eq!(os, runners.map(|(runner, _)| runner));
    assert_eq!(runners.map(|(_, system)| system), first_screens::SYSTEMS);
    assert!(has("      fail-fast: false"), "{lines:#?}");
    // Ni una variable más, ni otra forma de instalarlos, ni una versión que se quede vieja.
    for part in [
        " env:", "npm", "npx", "curl", "claude", "codex", "opencode", "KEY", "TOKEN",
    ] {
        assert!(!has(part), "{part}: {lines:#?}");
    }
    // Lo que se guarde después de ejecutarlos lo leería el CI: la caché solo se recupera.
    assert!(has("uses: actions/cache/restore@"), "{lines:#?}");
    for part in ["actions/cache@", "rust-cache@", "upload-artifact@"] {
        assert!(!has(part), "{part}: {lines:#?}");
    }
    let steps = steps(lines);
    // Las bibliotecas de Windows se bajan también en Windows: ese paso no lleva condición.
    let runs = |step: &&Vec<&str>| step.iter().any(|line| line.contains("xtask fetch-native"));
    let windows = steps.iter().find(runs).unwrap();
    assert!(
        !windows.iter().any(|line| line.contains(" if: ")),
        "{windows:#?}"
    );
    // Detrás de ellos solo queda enseñar el resumen, y si se cuelgan da tiempo a enseñarlo.
    let [.., launch, show] = &steps[..] else {
        panic!("{steps:#?}");
    };
    assert!(launch.contains(&"        run: ./target/debug/xtask first-screens target/agentes.md"));
    assert_eq!(show[1], "        if: always()");
    let minutes = |lines: &[&str], start: &str| -> u32 {
        let limit = lines.iter().find_map(|line| line.strip_prefix(start));
        limit.unwrap().parse().unwrap()
    };
    let step = minutes(launch, "        timeout-minutes: ");
    assert!(step + 10 < minutes(lines, "    timeout-minutes: "));
}

/// El guion que da el aviso.
fn script(text: &str) -> String {
    let jobs = jobs(text);
    let lines = jobs["canario-aviso"].iter();
    let body = lines.skip_while(|line| **line != "        run: |").skip(1);
    body.map(|line| format!("{}\n", line.strip_prefix("          ").unwrap_or_default()))
        .collect()
}

/// Ejecuta el guion de verdad, con el resumen de la ejecución en un archivo. Como los demás que
/// usan PowerShell, solo en Windows.
#[test]
fn el_aviso_va_al_resumen_y_el_trabajo_falla() {
    if !cfg!(windows) {
        return;
    }
    let folder = TempFolder::new("nightly-aviso");
    let path = folder.path().join("aviso.ps1");
    fs::write(&path, format!("\u{feff}{}", script(&workflow()))).unwrap();
    let summary = folder.path().join("resumen.md");
    let output = Command::new("pwsh")
        .args(["-NoProfile", "-NonInteractive", "-File"])
        .arg(&path)
        .current_dir(folder.path())
        .env("GITHUB_STEP_SUMMARY", &summary)
        .env("REPORT", "No compila: `x` $(y)\n")
        .env("SOURCE", "abc123")
        .output()
        .unwrap();

    // Falla a propósito, y no por un error del guion.
    assert_eq!(output.status.code(), Some(1));
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(errors.is_empty(), "{errors}");
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(
        said.starts_with("::error::Canario de GPUI: fallan"),
        "{said}"
    );
    // Lo que dijo el canario llega tal cual.
    let written = fs::read_to_string(summary).unwrap();
    assert_eq!(
        written.replace("\r\n", "\n"),
        "## Canario de GPUI: fallan las versiones más nuevas\n\nNo compila: `x` $(y)\n\n\
         Probado en el commit abc123.\n"
    );
}
