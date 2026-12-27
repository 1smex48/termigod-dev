//! Qué se admite en una definición.

use super::*;

/// Una que vale, para estropearla de una en una.
const GOOD: &str = r#"
id = "de-mentira"
name = "De mentira"
program = "mentira"
verified = true
minimum_version = "1.2.3"
version_answer = "mentira {version} (x)"
unset_env = ["MENTIRA"]

[args]
new = ["--uno", "{conversation}"]
resume_latest = ["--dos"]
resume_by_id = ["{conversation}", "--tres"]

[args.since]
--dos = "1.0.0"
--tres = "1.3.0"

[exit]
steps = [{ press = "ctrl-c" }, { wait_ms = 5 }]
deadline_ms = 50
"#;

#[test]
fn una_que_vale() {
    let definition = Definition::parse(GOOD).unwrap();
    assert!(definition.verified);
    assert_eq!(definition.minimum_version, AgentVersion::new(1, 2, 3));
    let said = definition.version_answer.find("mentira 4.5.6-beta (x)");
    assert_eq!(said, Some(AgentVersion::new(4, 5, 6)));
    let args = definition.args;
    let any = VersionCheck::NoAnswer;
    assert_eq!(args.fill(&args.new, "a b", any), ["--uno", "a b"]);
    let by_id = args.resume_by_id.as_ref().unwrap();
    assert_eq!(args.fill(by_id, "a b", any), ["a b", "--tres"]);
}

/// Un argumento que esa versión no entiende no se le da, sea la versión de las que se avisa
/// o no. Si no se sabe cuál es, va.
#[test]
fn cada_argumento_desde_su_version() {
    let args = Definition::parse(GOOD).unwrap().args;
    let latest = args.resume_latest.as_ref().unwrap();
    let by_id = args.resume_by_id.as_ref().unwrap();
    let older = |a, b, c| VersionCheck::Older(AgentVersion::new(a, b, c));
    let supported = |a, b, c| VersionCheck::Supported(AgentVersion::new(a, b, c));
    for (version, dos, tres) in [
        (older(0, 9, 9), false, false),
        (older(1, 0, 0), true, false),
        (supported(1, 2, 9), true, false),
        (supported(1, 3, 0), true, true),
        (VersionCheck::Unreadable, true, true),
        (VersionCheck::NoAnswer, true, true),
    ] {
        let with = |list, arg: &str| args.fill(list, "x", version).iter().any(|had| had == arg);
        let had = (with(latest, "--dos"), with(by_id, "--tres"));
        assert_eq!(had, (dos, tres), "{version:?}");
        assert_eq!(args.fill(&args.new, "x", version), ["--uno", "x"]);
        assert!(with(by_id, "x"));
    }
}

/// Las dos formas de reanudar pueden faltar: es que el agente no sabe.
#[test]
fn lo_que_puede_faltar() {
    let is_optional = |line: &&str| {
        let optional = ["resume", "[args.since]", "--dos = ", "--tres = "];
        optional.iter().any(|start| line.starts_with(start))
    };
    let without: Vec<_> = GOOD.lines().filter(|line| !is_optional(line)).collect();
    let definition = Definition::parse(&without.join("\n")).unwrap();
    assert!(definition.args.resume_latest.is_none());
    assert!(definition.args.resume_by_id.is_none());
}

/// Un error de una letra no se pasa por alto: ni lo que sobra ni lo que falta.
#[test]
fn lo_que_sobra_y_lo_que_falta_se_dice() {
    for (table, place) in [
        ("arriba", "id = \"de-mentira\"\n"),
        ("[args]", "[args]\n"),
        ("[exit]", "[exit]\n"),
    ] {
        let extra = GOOD.replace(place, &format!("{place}sobra = 1\n"));
        let error = Definition::parse(&extra).unwrap_err().to_string();
        assert!(error.contains("sobra"), "{table}: {error}");
    }
    for name in [
        "id",
        "name",
        "program",
        "verified",
        "minimum_version",
        "version_answer",
        "unset_env",
        "new",
        "steps",
        "deadline_ms",
    ] {
        let start = format!("{name} = ");
        let lines = GOOD.lines().filter(|line| !line.starts_with(&start));
        let without = lines.collect::<Vec<_>>().join("\n");
        let error = Definition::parse(&without).unwrap_err().to_string();
        assert!(error.contains(name), "sin {name}: {error}");
    }
}

#[test]
fn lo_que_esta_mal_escrito_tampoco_vale() {
    for (good, bad) in [
        ("\"de-mentira\"", "\"De mentira\""),
        // El programa es un nombre, para que no se salga de las carpetas del `PATH`, y sin
        // extensión, que la pone cada sistema.
        ("\"mentira\"", "\"../mentira\""),
        ("\"mentira\"", "\"C:/mentira\""),
        ("\"mentira\"", "\"mentira.exe\""),
        ("\"mentira\"", "\"\""),
        ("\"1.2.3\"", "\"1.2\""),
        ("mentira {version} (x)", "mentira"),
        ("mentira {version} (x)", "{version} {version}"),
        // Dónde va el identificador: cuando el agente deja elegirlo, una vez; al reanudar
        // la última, no se sabe cuál es; y al reanudar una, hace falta.
        ("\"--uno\"", "\"{conversation}\""),
        ("\"--dos\"", "\"{conversation}\""),
        ("[\"{conversation}\", \"--tres\"]", "[\"--tres\"]"),
        // Es un argumento entero, y no hay otras palabras que poner.
        ("\"--uno\"", "\"--uno={conversation}\""),
        ("\"--uno\"", "\"{carpeta}\""),
        // Una errata aquí dejaría pasar el argumento que esa versión no entiende.
        ("--dos = ", "--doss = "),
        ("\"1.0.0\"", "\"1.0\""),
        ("\"ctrl-c\"", "\"ctrl-d\""),
        ("wait_ms = 5 ", "wait_ms = 5, press = \"ctrl-c\" "),
        ("wait_ms = 5 ", "wait_ms = 50 "),
        ("[\"MENTIRA\"]", "[\"MENTIRA=1\"]"),
        ("[\"MENTIRA\"]", "[\"\"]"),
    ] {
        let text = GOOD.replacen(good, bad, 1);
        assert_ne!(text, GOOD, "{good}");
        assert!(Definition::parse(&text).is_err(), "se aceptó {bad}");
    }
}
