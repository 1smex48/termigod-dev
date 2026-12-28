use std::fs;

use super::*;
use crate::testing::{Folder, changes, files, tree};
use crate::{CommentState, Side, Step};

/// Una revisión con algo de todo, y el lote en el estado que deje `steps`.
fn full(steps: &[Step]) -> Review {
    let mut review = Review::default();
    let before = files([("src/menú.rs", "uno\ndos\n"), ("b", "b\n")]);
    let after = files([("src/menú.rs", "uno\n"), ("b", "B\n")]);
    let shown = changes(1, 2, &before, &after);
    let path = Path::new("src/menú.rs");
    let add = |review: &mut Review, side, line, text| {
        review.add(&shown, path, side, line..=line, text).unwrap();
    };
    for text in ["una\nronda \"mandada\"", "otra"] {
        add(&mut review, Side::After, 1, text);
        let batch = review.compose(&tree(2), "", |_, _| None).unwrap();
        review.start(&batch).unwrap();
        if text != "otra" {
            review.step(batch.round(), Step::Working).unwrap();
        }
    }
    steps.iter().for_each(|step| review.step(2, *step).unwrap());
    add(&mut review, Side::Before, 2, "¿Seguro? 🎨");
    review.set_seen(&shown, Path::new("b"), true).unwrap();
    review
}

#[test]
fn va_y_vuelve_por_el_disco() {
    let folder = Folder::new("ida-y-vuelta");
    let reviews = folder.path().join("reviews");
    let own = session_folder(&reviews, SessionId::new(12));
    assert_eq!(own, reviews.join("12"));
    let nothing = load(&own).unwrap();
    assert_eq!((nothing.review, nothing.problem), (Review::default(), None));

    let review = full(&[Step::Unsure]);
    save(&own, &review).unwrap();
    let loaded = load(&own).unwrap();
    assert_eq!((loaded.review, loaded.problem), (review, None));
    let names = fs::read_dir(&own)
        .unwrap()
        .map(|entry| entry.unwrap().file_name());
    let mut names: Vec<_> = names.collect();
    names.sort();
    assert_eq!(names, ["lock", "review.json"]);
}

/// El formato, entero: si cambia, hay que subir la versión y seguir leyendo este.
#[test]
fn el_archivo_por_dentro() {
    let review = full(&[Step::Pasted]);
    let json = serde_json::to_value(&review).unwrap();
    // En Windows, la ruta va con la barra del sistema.
    let path = json["comments"][0]["origin"]["path"].as_str().unwrap();
    assert_eq!(path.replace('\\', "/"), "src/menú.rs");
    let id = |number: u32| tree(number).as_str().to_owned();
    let spot = |number, line| {
        let lines = serde_json::json!({ "start": line, "end": line });
        serde_json::json!({ "tree": id(number), "path": path, "lines": lines })
    };
    let now = serde_json::json!({ "now": { "at": spot(2, 1), "fate": "same" } });
    let expected = serde_json::json!({
        "version": 1,
        "last_comment": 3,
        "last_round": 2,
        "comments": [
            { "id": 1, "origin": spot(2, 1), "place": now, "text": "una\nronda \"mandada\"", "round": 1 },
            { "id": 2, "origin": spot(2, 1), "place": now, "text": "otra", "round": 2 },
            { "id": 3, "origin": spot(1, 2), "place": { "before": { "removed": true } }, "text": "¿Seguro? 🎨", "round": null },
        ],
        "seen": [{ "tree": id(2), "path": "b" }],
        "open": { "round": 2, "photo": id(2), "delivery": "pasted" },
        "sent": { "round": 1, "photo": id(2) },
    });
    assert_eq!(json, expected);
    assert_eq!(serde_json::from_value::<Review>(expected).unwrap(), review);
}

/// La app se cierra, o se muere, con un lote a medias: el agente ha muerto con ella, y no se sabe.
#[test]
fn un_lote_a_medias_vuelve_como_no_se_sabe() {
    let folder = Folder::new("a-medias");
    for (steps, is_open) in [
        (&[][..], true),
        (&[Step::Pasted], true),
        (&[Step::Unsure], true),
        (&[Step::Working], false),
        (&[Step::NotWritten], false),
    ] {
        let review = full(steps);
        save(folder.path(), &review).unwrap();
        let loaded = load(folder.path()).unwrap().review;
        let states = loaded.comments().iter().map(|one| loaded.state(one));
        let second = match steps {
            [Step::Working] => CommentState::Sent { round: 2 },
            [Step::NotWritten] => CommentState::Draft,
            _ => CommentState::Unsure { round: 2 },
        };
        let expected = [CommentState::Sent { round: 1 }, second, CommentState::Draft];
        assert_eq!(states.collect::<Vec<_>>(), expected, "{steps:?}");
        assert_eq!(loaded.open().is_some(), is_open);
        // Lo resuelto vuelve igual.
        assert!(is_open || loaded == review);
    }
}

/// Uno que no se entiende no se pierde, y se dice.
#[test]
fn uno_que_no_se_entiende_se_aparta() {
    let good = serde_json::to_string(&full(&[])).unwrap();
    let cases = [
        ("vacio", String::new(), "está cortado"),
        ("cortado", good[..good.len() / 2].to_owned(), "está cortado"),
        (
            "roto",
            good.replace("\"comments\"", "comments"),
            "no es JSON (línea 1, columna",
        ),
        (
            "nuevo",
            good.replace("\"version\":1", "\"version\":2"),
            "es de la versión 2",
        ),
        (
            "de-mas",
            good.replace("\"seen\"", "\"vistos\":[],\"seen\""),
            "no es lo que tendría",
        ),
        (
            "imposible",
            good.replace("\"last_comment\":3", "\"last_comment\":2"),
            "«lo que dice no puede ser»",
        ),
    ];
    for (label, text, why) in cases {
        let folder = Folder::new(label);
        let file = folder.path().join("review.json");
        fs::write(&file, &text).unwrap();
        let loaded = load(folder.path()).unwrap();
        assert_eq!(loaded.review, Review::default(), "{label}");
        let problem = loaded.problem.unwrap().to_string();
        // De uno que no es JSON se dice también por qué, y entre comillas.
        assert!(label != "roto" || problem.ends_with("»)"), "{problem}");
        assert!(problem.contains(why), "{label}: {problem}");
        // Solo se dice dónde si se sabe: lo que no puede ser no está en ningún sitio.
        assert!(!problem.contains("línea 0"), "{problem}");
        // Leerlo no lo toca. Al guardar encima se queda al lado, entero.
        assert_eq!(fs::read_to_string(&file).unwrap(), text, "{label}");
        save(folder.path(), &loaded.review).unwrap();
        let aside = folder.path().join("review.json.bak");
        assert_eq!(fs::read_to_string(aside).unwrap(), text, "{label}");
        let again = load(folder.path()).unwrap();
        assert_eq!((again.review, again.problem), (Review::default(), None));
    }
}

/// Si no se deja leer puede ser uno bueno: no se da una revisión vacía, que al guardarse lo pisaría.
#[test]
fn uno_que_no_se_puede_leer_no_es_uno_vacio() {
    let folder = Folder::new("sin-leer");
    // Una carpeta en su sitio no se puede leer nunca, en ningún sistema.
    fs::create_dir(folder.path().join("review.json")).unwrap();
    let error = load(folder.path()).unwrap_err();
    assert!(matches!(error, StoreError::Unreadable { .. }), "{error}");
}

/// Lo que está bien escrito y no lo ha podido escribir la app. Con ello, algo de lo demás no
/// cuadraría: un número repetido, dos rondas a la vez o una línea que no existe.
#[test]
fn lo_que_no_puede_ser_no_se_da_por_bueno() {
    let good = serde_json::to_value(full(&[])).unwrap();
    serde_json::from_value::<Review>(good.clone()).unwrap();
    let (max_comment, max_round) = (u64::MAX, u32::MAX);
    let cases = [
        ("/last_comment", serde_json::json!(max_comment)),
        ("/last_round", serde_json::json!(max_round)),
        ("/last_round", serde_json::json!(1)),
        ("/comments/0/id", serde_json::json!(2)),
        ("/comments/0/id", serde_json::json!(0)),
        ("/comments/0/id", serde_json::json!(4)),
        ("/comments/0/text", serde_json::json!(" ")),
        (
            "/comments/0/text",
            serde_json::json!("x".repeat(crate::MAX_TEXT + 1)),
        ),
        ("/comments/0/round", serde_json::json!(3)),
        ("/comments/0/round", serde_json::json!(0)),
        (
            "/comments/0/origin/lines",
            serde_json::json!({ "start": 0, "end": 1 }),
        ),
        (
            "/comments/0/origin/lines",
            serde_json::json!({ "start": 2, "end": 1 }),
        ),
        (
            "/comments/0/place/now/at/lines",
            serde_json::json!({ "start": 0, "end": 0 }),
        ),
        ("/comments/0/origin/tree", serde_json::json!("HEAD")),
        ("/comments/0/place/now/fate", serde_json::json!("lost")),
        ("/open/round", serde_json::json!(1)),
        ("/open", serde_json::json!(null)),
        ("/sent", serde_json::json!(null)),
        ("/sent/round", serde_json::json!(2)),
    ];
    for (place, value) in cases {
        let mut json = good.clone();
        *json.pointer_mut(place).unwrap() = value.clone();
        let read = serde_json::from_value::<Review>(json);
        assert!(read.is_err(), "se aceptó {place} con {value:.40}");
    }
}

/// Un archivo dañado puede tener el texto de un comentario en el sitio de otra cosa, y el lector lo
/// repite en su mensaje.
#[test]
fn el_texto_no_sale_en_el_problema() {
    let folder = Folder::new("sin-texto");
    let good = serde_json::to_string(&full(&[])).unwrap();
    let secret = "\"SECRETO: «es de la versión »\"";
    let mut found = 0;
    for (old, new) in [
        ("\"same\"", secret),
        ("\"id\":1", &format!("\"id\":{secret}")),
        ("\"id\":1", &format!("{secret}:1")),
        ("\"version\":1", &format!("\"version\":{secret}")),
        ("\"round\":null", &format!("\"round\":{secret}")),
        ("\"comments\":[", &format!("\"comments\":[{secret},")),
        (
            "\"delivery\":\"sending\"",
            &format!("\"delivery\":{secret}"),
        ),
        (tree(2).as_str(), "SECRETO"),
        (&good, secret),
        ("\"text\"", &format!("\"text\":{secret},")),
    ] {
        let text = good.replace(old, new);
        assert_ne!(text, good, "{old}");
        fs::write(folder.path().join(FILE), text).unwrap();
        let loaded = load(folder.path()).unwrap();
        let problem = loaded.problem.as_ref().unwrap();
        let shown = format!("{problem} {loaded:?}");
        assert!(!shown.contains("SECRETO"), "{old}: {shown}");
        found += u32::from(shown.contains("columna"));
    }
    assert!(found > 8, "se sigue diciendo dónde está");
}

/// Ningún trozo de código llega al disco: de lo comentado va solo dónde está.
#[test]
fn el_codigo_no_se_guarda() {
    let code = "let clave_de_verdad = 1;\n";
    let mut review = Review::default();
    let shown = changes(1, 2, &files([]), &files([("a.rs", code)]));
    let path = Path::new("a.rs");
    review.add(&shown, path, Side::After, 1..=1, "no").unwrap();
    let read = |_: &TreeId, _: &Path| Some(code.as_bytes().to_vec());
    let batch = review.compose(&tree(2), "", read).unwrap();
    assert!(batch.text().contains("clave_de_verdad"));
    review.start(&batch).unwrap();
    let json = serde_json::to_string(&review).unwrap();
    assert!(!json.contains("clave"), "{json}");
    assert!(!json.contains("He revisado"), "{json}");
}
