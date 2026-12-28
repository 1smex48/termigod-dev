use std::collections::BTreeMap;

use tg_git::Difference;
use tg_testkit::Rng;

use super::*;
use crate::patch::LineKind;
use crate::testing::{Files, changes, files, patch, tree, write_patch};

/// Sigue las líneas de `a.txt` si pasa de un texto al otro, con cualquier contexto: tiene que dar lo
/// mismo.
#[track_caller]
fn follow(before: &str, after: &str, lines: RangeInclusive<u32>) -> (RangeInclusive<u32>, Fate) {
    let (before, after) = (files([("a.txt", before)]), files([("a.txt", after)]));
    let mut traces = [0, 1, 3, 1000].map(|context| {
        let bytes = write_patch(&before, &after, &BTreeMap::new(), context);
        let changes = ChangeSet::read(tree(1), tree(2), &patch(&bytes), Vec::new()).unwrap();
        let trace = changes.trace(Path::new("a.txt"), &lines);
        assert_eq!(trace.path, Path::new("a.txt"));
        (trace.lines, trace.fate)
    });
    traces.sort_by_key(|(lines, _)| *lines.start());
    assert_eq!(traces[0], traces[3], "según el contexto");
    traces[0].clone()
}

#[test]
fn una_linea_que_no_cambia_se_sigue_a_donde_vaya() {
    let base = "a\nb\nc\nd\ne\nf\n";
    for (after, line, now) in [
        (base, 3, 3),
        // Más abajo, más arriba y con cambios a los dos lados.
        ("x\ny\na\nb\nc\nd\ne\nf\n", 3, 5),
        ("c\nd\ne\nf\n", 3, 1),
        ("a\nx\nc\ny\ne\nf\n", 3, 3),
        ("x\nc\n", 3, 2),
        ("a\nb\nc\nd\ne\nx\nf\n", 6, 7),
        ("a\nb\nc\nd\ne\nx\n", 5, 5),
        ("a\nb\nc\nd\ne\nf\nx\n", 6, 6),
    ] {
        let found = follow(base, after, line..=line);
        assert_eq!(found, (now..=now, Fate::Same), "{after:?}, línea {line}");
    }
}

#[test]
fn si_cambia_su_linea_se_queda_en_su_sitio_con_una_marca() {
    let base = "a\nb\nc\nd\ne\nf\n";
    for (after, line, now) in [
        // Otra en su lugar, aunque lo de arriba se haya movido.
        ("a\nb\nC\nd\ne\nf\n", 3, 3),
        ("x\na\nb\nC\nd\ne\nf\n", 3, 4),
        // Varias en lugar de varias: la del mismo puesto.
        ("a\nX\nY\nZ\ne\nf\n", 3, 3),
        ("a\nX\ne\nf\n", 4, 2),
        // Nada en su lugar: la de encima.
        ("a\nb\nd\ne\nf\n", 3, 2),
        ("b\nc\nd\ne\nf\n", 1, 1),
        ("a\nb\nc\nd\ne\n", 6, 5),
        // El archivo se queda vacío, y no hay ninguna.
        ("", 4, 1),
    ] {
        let found = follow(base, after, line..=line);
        assert_eq!(found, (now..=now, Fate::Changed), "{after:?}, línea {line}");
    }
}

#[test]
fn de_varias_lineas_basta_con_que_cambie_una() {
    let base = "a\nb\nc\nd\ne\nf\n";
    for (after, now, fate) in [
        ("x\na\nb\nc\nd\ne\nf\n", 3..=5, Fate::Same),
        ("b\nc\nd\n", 1..=3, Fate::Same),
        ("a\nb\nC\nd\ne\nf\n", 2..=4, Fate::Changed),
        // Falta la de en medio, la primera o la última: se queda con las que hay.
        ("a\nb\nd\ne\nf\n", 2..=3, Fate::Changed),
        ("a\nc\nd\ne\nf\n", 2..=3, Fate::Changed),
        ("a\nb\nc\ne\nf\n", 2..=3, Fate::Changed),
        // Otra metida entre ellas también es un cambio.
        ("a\nb\nx\nc\nd\ne\nf\n", 2..=5, Fate::Changed),
        // Y pegada a ellas, no.
        ("a\nx\nb\nc\nd\ny\ne\nf\n", 3..=5, Fate::Same),
        ("a\ne\nf\n", 1..=1, Fate::Changed),
        ("a\nX\ne\nf\n", 2..=2, Fate::Changed),
    ] {
        let found = follow(base, after, 2..=4);
        assert_eq!(found, (now, fate), "{after:?}");
    }
}

/// Al añadir algo detrás de la última línea, git la quita y la vuelve a poner con su salto. Lo que
/// pone es lo mismo.
#[test]
fn la_ultima_linea_no_cambia_porque_se_escriba_detras() {
    for (before, after, lines, now, fate) in [
        ("a\nb", "a\nb\nc\n", 2..=2, 2..=2, Fate::Same),
        ("a\nb", "x\na\nb\nc", 1..=2, 2..=3, Fate::Same),
        ("a\nb", "a\nx\nb\n", 2..=2, 3..=3, Fate::Same),
        ("a\nb\n", "a\nb", 2..=2, 2..=2, Fate::Same),
        ("a\nb\nc\n", "a\nb", 1..=2, 1..=2, Fate::Same),
        ("a\nb", "a\nB\nc\n", 2..=2, 2..=2, Fate::Changed),
        // Si lo de detrás acaba igual, es la primera.
        ("a\n}", "a\n}\n\nb\n}\n", 2..=2, 2..=2, Fate::Same),
    ] {
        let found = follow(before, after, lines);
        assert_eq!(found, (now, fate), "{before:?} y {after:?}");
    }
}

/// Lo que hay alrededor de un trozo que se mueve.
const FUNCTIONS: [&str; 3] = [
    "fn abrir_el_menu() {\n    pintar_todo();\n}\n",
    "fn cerrar_el_menu() {\n    borrar_todo();\n}\n",
    "fn mover_el_raton() {\n    pintar_todo();\n    borrar_todo();\n}\n",
];

#[test]
fn un_trozo_que_se_mueve_entero_se_sigue() {
    let [open, close, mouse] = FUNCTIONS;
    let before = [open, close, mouse].concat();
    let after = [close, mouse, open].concat();
    // También la llave, que está tres veces: cuenta lo que tiene encima.
    for (lines, now) in [
        (1..=1, 8..=8),
        (2..=2, 9..=9),
        (3..=3, 10..=10),
        (1..=3, 8..=10),
        (4..=4, 1..=1),
        (10..=10, 7..=7),
    ] {
        let found = follow(&before, &after, lines.clone());
        // Unas se han movido, y las otras son las que git deja en su sitio.
        let stays = *lines.start() > 3;
        let fate = if stays { Fate::Same } else { Fate::Moved };
        assert_eq!(found, (now, fate), "líneas {lines:?}");
    }
    // Si por el camino cambia algo, la que no ha cambiado se sigue y la que sí, no.
    let changed = after.replace("fn abrir_el_menu", "pub fn abrir_el_menu");
    assert_eq!(follow(&before, &changed, 1..=1).1, Fate::Changed);
    assert_eq!(follow(&before, &changed, 1..=3).1, Fate::Changed);
    // Y lo que queda, `pintar_todo();` y una llave, es demasiado poco para saber que es lo mismo.
    assert_eq!(follow(&before, &changed, 2..=2).1, Fate::Changed);
}

#[test]
fn si_puede_ser_mas_de_un_sitio_no_se_sigue() {
    let [open, close, mouse] = FUNCTIONS;
    let before = [open, close, mouse].concat();
    let twice = [close, mouse, open, "\n", open].concat();
    assert_eq!(follow(&before, &twice, 1..=1).1, Fate::Changed);
    // Una de las dos copias se parece más, porque sigue igual por debajo.
    let half = [
        close,
        mouse,
        open,
        "\n",
        "fn abrir_el_menu() {\n    otra();\n}\n",
    ]
    .concat();
    assert_eq!(follow(&before, &half, 1..=1), (8..=8, Fate::Moved));
    let half = [
        close,
        mouse,
        "fn abrir_el_menu() {\n    otra();\n}\n",
        "\n",
        open,
    ]
    .concat();
    assert_eq!(follow(&before, &half, 1..=1), (12..=12, Fate::Moved));

    // Con veinte letras o números se sigue, y con menos no.
    let context = "a\nb\nc\nd\ne\n";
    for (line, fate) in [
        ("let x = abcdefghijkl1234;\n", Fate::Moved),
        ("let x = abcdefghijkl123;\n", Fate::Changed),
        // Una letra con tilde también es una letra, y en la cuenta vale por dos.
        ("ñandú, pingüíno y ácana\n", Fate::Moved),
        ("}\n", Fate::Changed),
    ] {
        let (before, after) = ([line, context].concat(), [context, line].concat());
        assert_eq!(follow(&before, &after, 1..=1).1, fate, "{line}");
    }

    // Las letras pueden estar lejos: aquí cada línea tiene dos, y hacen falta diez de ellas.
    let context: String = (0..20).map(|line| format!("{line}\n")).collect();
    for (lines, fate) in [(10, Fate::Moved), (9, Fate::Changed)] {
        let block: String = (0..lines).map(|line| format!("({line}, x);\n")).collect();
        let (before, after) = ([&block, &*context].concat(), [&*context, &block].concat());
        assert_eq!(follow(&before, &after, 1..=1).1, fate, "{lines}");
        assert_eq!(follow(&before, &after, lines..=lines).1, fate, "{lines}");
    }
}

/// Una sentencia que se quita de una función y se escribe igual en otra puede no ser la misma, y no se
/// sabe: se sigue, porque puede serlo, y se dice.
#[test]
fn una_linea_igual_en_otra_funcion_lleva_marca() {
    let write = "    fs::write(ruta, texto.as_bytes())?;\n";
    let save = |write: &str, rest: &str| {
        format!("fn guardar() {{\n    let ruta = 1;\n{write}{rest}    Ok(())\n}}\n")
    };
    let export = format!("\nfn exportar() {{\n    let texto = 2;\n{write}    Ok(())\n}}\n");
    let rest = "    avisar();\n    contar();\n    revisar();\n";
    let (before, after) = (save(write, rest), save("", rest) + &export);
    assert_eq!(follow(&before, &after, 3..=3), (11..=11, Fate::Moved));
    // Con la de encima, que no se ha ido, ya no es el mismo trozo.
    assert_eq!(follow(&before, &after, 2..=3), (2..=2, Fate::Changed));

    // El límite: si entre las dos hay menos líneas iguales que detrás de ella, para git la sentencia no
    // se ha tocado, y lo nuevo es lo de en medio. Aquí se dice lo mismo que enseña el parche.
    let (before, after) = (save(write, ""), save("", "") + &export);
    assert_eq!(follow(&before, &after, 3..=3), (8..=8, Fate::Same));
}

/// Una línea que se quita en un archivo y se pone en otro puede no tener nada que ver.
#[test]
fn a_otro_archivo_no_se_sigue() {
    let line = "use std::path::{Path, PathBuf};\n";
    let before = files([("a.rs", &format!("{line}a\n")), ("b.rs", "b\n")]);
    let after = files([("a.rs", "a\n"), ("b.rs", &format!("{line}b\n"))]);
    let trace = changes(1, 2, &before, &after).trace(Path::new("a.rs"), &(1..=1));
    assert_eq!(trace.path, Path::new("a.rs"));
    assert_eq!((trace.lines, trace.fate), (1..=1, Fate::Changed));
}

/// Miles de líneas iguales no pueden tener esperando a nadie.
#[test]
fn la_misma_linea_mil_veces_no_se_busca_para_siempre() {
    let lines = |kind, count| {
        let line = Line {
            kind,
            text: b"una l\xc3\xadnea con m\xc3\xa1s de veinte letras".to_vec(),
            ends: true,
        };
        vec![line; count]
    };
    let hunks = |added: u32| {
        let removed = Hunk {
            before: 1..3001,
            after: 1..1,
            lines: lines(LineKind::Removed, 3000),
        };
        let added = Hunk {
            before: 3002..3002,
            after: 2..2 + added,
            lines: lines(LineKind::Added, added as usize),
        };
        [removed, added]
    };
    assert_eq!(land(&hunks(1), &(1500..=1500)), (2..=2, Fate::Moved));
    for added in [2, 3000] {
        let (_, fate) = land(&hunks(added), &(1500..=1500));
        assert_eq!(fate, Fate::Changed, "{added}");
    }
}

#[test]
fn lo_que_le_pasa_al_archivo() {
    let text = "a\nb\nc\n";
    let before = files([
        ("igual", text),
        ("nombre", text),
        ("borrado", text),
        ("clase", text),
    ]);
    let after = files([("igual", text), ("nuevo", "x\na\nb\nc\n"), ("clase", "a")]);
    let renames = [("nombre".to_owned(), "nuevo".to_owned())].into();
    let mut bytes = write_patch(&before, &after, &renames, 3);
    // Uno que no es de texto.
    let id = "587be6b4c3f93f93c489c0111bba5596147a26cb";
    let binary = format!("index {id}..{id} 100644\nBinary files a/bin and b/bin differ\n");
    bytes.extend(format!("diff --git a/bin b/bin\n{binary}").into_bytes());
    let changes = ChangeSet::read(tree(1), tree(2), &patch(&bytes), Vec::new()).unwrap();
    for (path, now, lines, fate) in [
        ("igual", "igual", 2..=3, Fate::Same),
        ("no está", "no está", 2..=3, Fate::Same),
        ("nombre", "nuevo", 3..=4, Fate::Same),
        ("borrado", "borrado", 2..=3, Fate::Gone),
        ("bin", "bin", 2..=3, Fate::Changed),
        // El de ahora, que antes no estaba.
        ("nuevo", "nuevo", 2..=3, Fate::Same),
    ] {
        let trace = changes.trace(Path::new(path), &(2..=3));
        let expected = Trace {
            path: now.into(),
            lines,
            fate,
        };
        assert_eq!(trace, expected, "{path}");
    }

    // De una lista sin leer se sabe a qué archivo ha ido, y no a qué línea.
    let from = "nombre".into();
    let list = [Difference {
        path: "nuevo".into(),
        kind: DifferenceKind::Renamed { from },
    }];
    let list = ChangeSet::list(tree(1), tree(2), &list, Vec::new());
    let trace = list.trace(Path::new("nombre"), &(2..=3));
    let place = (trace.path.to_str(), trace.lines, trace.fate);
    assert_eq!(place, (Some("nuevo"), 2..=3, Fate::Changed));
}

/// Un archivo que pasa a ser un enlace es otro por dentro.
#[test]
fn si_es_de_otra_clase_ha_cambiado() {
    let zero = "0".repeat(40);
    let id = "587be6b4c3f93f93c489c0111bba5596147a26cb";
    let text = format!(
        "diff --git a/x b/x\ndeleted file mode 100644\nindex {id}..{zero}\n--- a/x\n+++ /dev/null\n\
         @@ -1,3 +0,0 @@\n-a\n-b\n-c\n\
         diff --git a/x b/x\nnew file mode 120000\nindex {zero}..{id}\n--- /dev/null\n+++ b/x\n\
         @@ -0,0 +1 @@\n+destino\n\\ No newline at end of file\n"
    );
    let changes = ChangeSet::read(tree(1), tree(2), &patch(text.as_bytes()), Vec::new()).unwrap();
    let trace = changes.trace(Path::new("x"), &(3..=3));
    assert_eq!((trace.lines, trace.fate), (1..=1, Fate::Changed));

    // También si pone lo mismo: lo que era un texto ahora es adónde lleva el enlace.
    let id = "e2d596c89fd258adc4640108fecaa748263193ec";
    let text = format!(
        "diff --git a/x b/x\ndeleted file mode 100644\nindex {id}..{zero}\n--- a/x\n+++ /dev/null\n\
         @@ -1 +0,0 @@\n-destino\n\\ No newline at end of file\n\
         diff --git a/x b/x\nnew file mode 120000\nindex {zero}..{id}\n--- /dev/null\n+++ b/x\n\
         @@ -0,0 +1 @@\n+destino\n\\ No newline at end of file\n"
    );
    let changes = ChangeSet::read(tree(1), tree(2), &patch(text.as_bytes()), Vec::new()).unwrap();
    let trace = changes.trace(Path::new("x"), &(1..=1));
    assert_eq!((trace.lines, trace.fate), (1..=1, Fate::Changed));
}

/// Unos números que no son de ninguna línea no son un pánico, ni tardan.
#[test]
fn con_numeros_imposibles_tampoco_falla() {
    let (before, after) = (files([("a", "a\nb\n")]), files([("a", "x\na\n")]));
    let changes = changes(1, 2, &before, &after);
    for lines in [
        0..=0,
        0..=u32::MAX,
        1..=u32::MAX,
        u32::MAX..=u32::MAX,
        5..=9,
    ] {
        let trace = changes.trace(Path::new("a"), &lines);
        assert!(trace.lines.start() <= trace.lines.end(), "{lines:?}");
        assert!(*trace.lines.start() > 0, "{lines:?}");
    }
    #[expect(clippy::reversed_empty_ranges)]
    let empty = 5..=2;
    assert_eq!(changes.trace(Path::new("a"), &empty).fate, Fate::Changed);
}

/// Una línea del modelo: cuál es, y qué pone.
type Row = (u64, String);

fn write(rows: &[Row]) -> Vec<u8> {
    let rows = rows.iter().map(|(_, text)| format!("{text}\n"));
    rows.collect::<String>().into_bytes()
}

/// Cambia un archivo al azar: pone, quita, sustituye y mueve líneas.
fn edit(rng: &mut Rng, rows: &mut Vec<Row>, new: &mut dyn FnMut(&mut Rng) -> Row) {
    for _ in 0..rng.below(4) {
        let len = rows.len() as u64;
        let at = rng.below(len + 1) as usize;
        let end = (at + 1 + rng.below(5) as usize).min(rows.len());
        match rng.below(5) {
            0 | 1 => rows.insert(at, new(rng)),
            2 => drop(rows.drain(at.min(end)..end)),
            3 if at < rows.len() => rows[at] = new(rng),
            _ => {
                let block: Vec<_> = rows.drain(at.min(end)..end).collect();
                let to = rng.below(rows.len() as u64 + 1) as usize;
                drop(rows.splice(to..to, block));
            }
        }
    }
}

/// Dónde queda lo que ha cambiado, mirando el archivo entero línea a línea: de las comentadas, la primera
/// y la última que siguen o que tienen otra en su puesto, o la de encima si no hay ninguna.
fn one_by_one(hunks: &[Hunk], count: u32, lines: &RangeInclusive<u32>) -> RangeInclusive<u32> {
    let mut now = BTreeMap::new();
    let (mut before, mut after, mut above) = (1, 1, 1);
    let same = |now: &mut BTreeMap<_, _>, before: &mut u32, after: &mut u32| {
        now.insert(*before, *after);
        (*before, *after) = (*before + 1, *after + 1);
    };
    for hunk in hunks {
        while before < hunk.before.start {
            same(&mut now, &mut before, &mut after);
        }
        let mut rest = &hunk.lines[..];
        while let Some(line) = rest.first() {
            if line.kind == LineKind::Same {
                same(&mut now, &mut before, &mut after);
                rest = &rest[1..];
                continue;
            }
            let count = |kind| {
                let change = rest.iter().take_while(|line| line.kind != LineKind::Same);
                change.filter(|line| line.kind == kind).count() as u32
            };
            let (removed, added) = (count(LineKind::Removed), count(LineKind::Added));
            now.extend((0..removed.min(added)).map(|index| (before + index, after + index)));
            (before, after) = (before + removed, after + added);
            if lines.contains(&(before - 1)) || (before - removed..before).contains(lines.start()) {
                above = after.max(2) - 1;
            }
            rest = &rest[(removed + added) as usize..];
        }
    }
    while before <= count {
        same(&mut now, &mut before, &mut after);
    }
    let mut found = now.range(lines.clone()).map(|(_, after)| *after);
    let first = found.next().unwrap_or(above);
    first..=found.next_back().unwrap_or(first)
}

/// Al azar, con un modelo aparte que sabe cuál es cada línea. Como todas son distintas, un comentario
/// tiene que acabar justo en las suyas si siguen juntas y en orden, aunque se hayan movido, y con una
/// marca si no. Y el sitio que se da existe siempre.
#[test]
fn acaba_en_su_linea_o_marcado() {
    let (mut kept, mut marked, mut moved) = (0, 0, 0);
    for seed in 0..400 {
        let mut rng = Rng::new(seed);
        let mut last = 0;
        let mut new = |_: &mut Rng| {
            last += 1;
            (
                last,
                format!("esta es la línea número {last}, y no hay otra"),
            )
        };
        let mut rows: Vec<_> = (0..30).map(|_| new(&mut rng)).collect();
        let first = rng.below(28) as usize;
        let own = rows[first..first + 1 + rng.below(3) as usize].to_vec();
        let mut lines = first as u32 + 1..=(first + own.len()) as u32;
        let (mut path, mut is_same) = ("0.txt".to_owned(), true);
        for step in 1..6 {
            let before: Files = [(path.clone(), write(&rows))].into();
            edit(&mut rng, &mut rows, &mut new);
            let now = if rng.below(4) == 0 {
                format!("{step}.txt")
            } else {
                path.clone()
            };
            let after = [(now.clone(), write(&rows))].into();
            let renames = [(path.clone(), now.clone())].into();
            let context = [0, 3, 100][rng.below(3) as usize];
            let bytes = write_patch(&before, &after, &renames, context);
            let changes = ChangeSet::read(tree(1), tree(2), &patch(&bytes), Vec::new()).unwrap();
            let trace = changes.trace(Path::new(&path), &lines);

            let at = format!("semilla {seed}, paso {step}");
            assert_eq!(trace.path, Path::new(&now), "{at}");
            let count = before[&path].split(|byte| *byte == b'\n').count() as u32 - 1;
            let hunks = changes.files.first().map_or(&[][..], FileChange::hunks);
            if trace.fate == Fate::Changed {
                assert_eq!(trace.lines, one_by_one(hunks, count, &lines), "{at}");
            }
            let place = rows.windows(own.len()).position(|some| some == own);
            if let (true, Some(place)) = (is_same, place) {
                let place = place as u32 + 1;
                let expected = place..=place + own.len() as u32 - 1;
                assert_eq!(trace.lines, expected, "{at}");
                // Sin marca, solo si para git no se han quitado.
                let removed: u32 = changes
                    .files
                    .iter()
                    .map(|file| file.removed_in(&lines))
                    .sum();
                let fate = if removed == 0 {
                    Fate::Same
                } else {
                    Fate::Moved
                };
                assert_eq!(trace.fate, fate, "{at}");
                kept += 1;
                moved += u32::from(fate == Fate::Moved);
            } else {
                // Una vez marcado, el sitio es solo una pista, y puede volver a seguirse bien.
                assert!(!is_same || trace.fate == Fate::Changed, "{at}");
                is_same = false;
                marked += 1;
            }
            assert!(
                *trace.lines.start() > 0 && trace.lines.start() <= trace.lines.end(),
                "{at}"
            );
            assert!(*trace.lines.end() as usize <= rows.len().max(1), "{at}");
            (path, lines) = (now, trace.lines);
        }
    }
    assert!(
        kept > 500 && marked > 300 && moved > 20,
        "{kept}, {marked} y {moved}"
    );
}

/// Lo mismo con líneas que se repiten mucho, como en el código. Ahí no siempre se sabe cuál es cuál,
/// pero lo que no lleva marca pone lo mismo, letra a letra.
#[test]
fn sin_marca_pone_lo_mismo() {
    let texts = [
        "}",
        "",
        "    }",
        "    let menu = abrir();",
        "fn cerrar_el_menu_de_antes() {",
    ];
    let mut kept = 0;
    for seed in 0..400 {
        let mut rng = Rng::new(seed);
        let mut new = |rng: &mut Rng| (0, texts[rng.below(5) as usize].to_owned());
        let mut rows: Vec<_> = (0..25).map(|_| new(&mut rng)).collect();
        let before: Files = [("a".to_owned(), write(&rows))].into();
        let old = rows.clone();
        edit(&mut rng, &mut rows, &mut new);
        let after = [("a".to_owned(), write(&rows))].into();
        let changes = changes(1, 2, &before, &after);
        for first in 0..old.len() {
            for last in first..(first + 3).min(old.len()) {
                let lines = first as u32 + 1..=last as u32 + 1;
                let trace = changes.trace(Path::new("a"), &lines);
                let now = *trace.lines.start() as usize - 1..*trace.lines.end() as usize;
                assert!(now.end <= rows.len().max(1), "semilla {seed}, {lines:?}");
                if trace.fate == Fate::Same {
                    assert_eq!(rows[now], old[first..=last], "semilla {seed}, {lines:?}");
                    kept += 1;
                }
            }
        }
    }
    assert!(kept > 5000, "{kept}");
}
