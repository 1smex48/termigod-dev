//! Los parches de estos tests los escribió git 2.55.0 con las opciones de `tg_git::Git::diff` y una
//! línea alrededor, y están copiados sin tocar, menos los que dicen otra cosa.

use std::path::PathBuf;

use tg_git::LeftOutReason;
use tg_testkit::Rng;

use super::*;
use crate::testing::{Files, files as testing_files, patch, tree, write_patch};

/// Un archivo de cada clase.
const REAL: &str = "\
diff --git a/bin.dat b/bin.dat
index 20b5be91886d0b6f26dc98a225c0dac05fe2c86e..88f37001cec36655decf891d4244853aaa51a00a 100644
Binary files a/bin.dat and b/bin.dat differ
diff --git a/borrado.txt b/borrado.txt
deleted file mode 100644
index 587be6b4c3f93f93c489c0111bba5596147a26cb..0000000000000000000000000000000000000000
--- a/borrado.txt
+++ /dev/null
@@ -1 +0,0 @@
-x
diff --git a/cambia.txt b/cambia.txt
index 9feeb3c3b0c8ec40febc74892012b4dfc6bcca3b..f56c39504d38d3ab166e13bc668a1ab60bdca0d1 100644
--- a/cambia.txt
+++ b/cambia.txt
@@ -1,3 +1,3 @@
 uno
-dos
+DOS
 tres
@@ -8,3 +8,3 @@ siete
 ocho
-nueve
+nueve y medio
 diez
diff --git a/con espacio/ñandú b.txt b/con espacio/ñandú b.txt
index e43848767ec2d4a55daa5e73115631ee1b651ef7..4723a1ba8df59360ed5f5cb86a34cc8ad08dca31 100644
--- a/con espacio/ñandú b.txt\t
+++ b/con espacio/ñandú b.txt\t
@@ -1 +1 @@
-uno
+dos
diff --git a/final.txt b/final.txt
index 002f3c03fac1c3c2463f8c81fc166254d734517e..ea1a86bcc4e4fae8215165c14eea18056d1a821d 100644
--- a/final.txt
+++ b/final.txt
@@ -1 +1,2 @@
-sin salto
\\ No newline at end of file
+sin salto
+otra
diff --git a/viejo.txt b/igual.txt
similarity index 100%
rename from viejo.txt
rename to igual.txt
diff --git a/modo.sh b/modo.sh
old mode 100644
new mode 100755
diff --git a/viejo2.txt b/nuevo sitio.txt
similarity index 86%
rename from viejo2.txt
rename to nuevo sitio.txt
index 5872f02cc4ac652370ceced0218b67e23e2b4c47..45d14a76ff218a7066a6c8bf7c30786814177e78 100644
--- a/viejo2.txt
+++ b/nuevo sitio.txt\t
@@ -2,3 +2,3 @@ l1
 l2
-l3
+L3
 l4
diff --git a/con espacio/ vacio b.txt b/nuevo-vacio.txt
similarity index 100%
rename from con espacio/ vacio b.txt
rename to nuevo-vacio.txt
diff --git a/nuevo.txt b/nuevo.txt
new file mode 100644
index 0000000000000000000000000000000000000000..5fe505c40a66723fd3cc999fcf9908e94bcc595d
--- /dev/null
+++ b/nuevo.txt
@@ -0,0 +1,2 @@
+n1
+n2
\\ No newline at end of file
diff --git a/raro.txt b/raro.txt
index 1d1c804457b309fa9750d1f1ba632ac31e042b97..d7c3d7eeccc07ce04279ca5dd418d64baed4e2b5 100644
--- a/raro.txt
+++ b/raro.txt
@@ -1,4 +1,4 @@
--- guion
-++ mas
-@@ -1 +1 @@
-diff --git a/x b/x
+- guion
++ mas
+@@ -1 +1 @@ x
+diff --git a/y b/y
diff --git a/sub b/sub
index 1111111111111111111111111111111111111111..2222222222222222222222222222222222222222 160000
--- a/sub
+++ b/sub
@@ -1 +1 @@
-Subproject commit 1111111111111111111111111111111111111111
+Subproject commit 2222222222222222222222222222222222222222
diff --git a/tipo.txt b/tipo.txt
deleted file mode 100644
index e2d596c89fd258adc4640108fecaa748263193ec..0000000000000000000000000000000000000000
--- a/tipo.txt
+++ /dev/null
@@ -1 +0,0 @@
-destino
\\ No newline at end of file
diff --git a/tipo.txt b/tipo.txt
new file mode 120000
index 0000000000000000000000000000000000000000..e2d596c89fd258adc4640108fecaa748263193ec
--- /dev/null
+++ b/tipo.txt
@@ -0,0 +1 @@
+destino
\\ No newline at end of file
diff --git a/vacio-borrado.txt b/vacio-borrado.txt
deleted file mode 100644
index e69de29bb2d1d6434b8b29ae775ad8c2e48c5391..0000000000000000000000000000000000000000
diff --git a/vacio.txt b/vacio.txt
index e69de29bb2d1d6434b8b29ae775ad8c2e48c5391..3ac495d26222c34744428c36ae2714811109de78 100644
--- a/vacio.txt
+++ b/vacio.txt
@@ -0,0 +1 @@
+algo
";

/// Rutas con de todo, y archivos que cambian a la vez de nombre, de permisos y por dentro.
const REAL_ODD: &[u8] = b"\
diff --git a/bin.a b/bin.b
old mode 100644
new mode 100755
similarity index 99%
rename from bin.a
rename to bin.b
index cf3a4b9f1e90dfc848bab9eacc685e2e621022fa..0e77b68aa14bfed313edd65f38bc27868993b607
Binary files a/bin.a and b/bin.b differ
diff --git \"a/dentro/barra\\\\y \\\"c\\\".txt\" \"b/dentro/barra\\\\y \\\"c\\\".txt\"
old mode 100644
new mode 100755
diff --git a/dentro/caf\xe9.txt b/dentro/caf\xe9.txt
index 587be6b4c3f93f93c489c0111bba5596147a26cb..975fbec8256d3e8a3797e7a3611380f27c49f4ac 100644
--- a/dentro/caf\xe9.txt
+++ b/dentro/caf\xe9.txt
@@ -1 +1 @@
-x
+y
diff --git \"a/dentro/com\\\"illas\\ttab.txt\" \"b/dentro/com\\\"illas\\ttab.txt\"
index e43848767ec2d4a55daa5e73115631ee1b651ef7..4723a1ba8df59360ed5f5cb86a34cc8ad08dca31 100644
--- \"a/dentro/com\\\"illas\\ttab.txt\"
+++ \"b/dentro/com\\\"illas\\ttab.txt\"
@@ -1 +1 @@
-uno
+dos
diff --git \"a/dentro/sa\\nlto\\033\\001\\177.txt\" \"b/dentro/sa\\nlto\\033\\001\\177.txt\"
index 587be6b4c3f93f93c489c0111bba5596147a26cb..975fbec8256d3e8a3797e7a3611380f27c49f4ac 100644
--- \"a/dentro/sa\\nlto\\033\\001\\177.txt\"
+++ \"b/dentro/sa\\nlto\\033\\001\\177.txt\"
@@ -1 +1 @@
-x
+y
diff --git a/enlace b/enlace
index c1b0730e0133447badcfd47fd144e254807b06e1..e25f1814e51579d5f55c0f1fe0135ddb28a47f4a 120000
--- a/enlace
+++ b/enlace
@@ -1 +1 @@
-x
\\ No newline at end of file
+y
\\ No newline at end of file
diff --git \"a/mueve \\\"a.sh\" b/mueve.sh
old mode 100644
new mode 100755
similarity index 73%
rename from \"mueve \\\"a.sh\"
rename to mueve.sh
index 535d2b01d3397c2228490875defc92370602ca46..9760310beda857c382322d5ac646c5e470df8160
--- \"a/mueve \\\"a.sh\"\t
+++ b/mueve.sh
@@ -7,2 +7,2 @@
 7
-8
+ocho
diff --git a/sub b/sub
deleted file mode 160000
index 1111111111111111111111111111111111111111..0000000000000000000000000000000000000000
--- a/sub
+++ /dev/null
@@ -1 +0,0 @@
-Subproject commit 1111111111111111111111111111111111111111
diff --git a/sub b/sub
new file mode 100644
index 0000000000000000000000000000000000000000..21c2a0c9deff04d2e78043fcf13b89b6450ea292
--- /dev/null
+++ b/sub
@@ -0,0 +1 @@
+era un submodulo
";

fn read(bytes: &[u8]) -> Result<Vec<FileChange>, PatchError> {
    ChangeSet::read(tree(1), tree(2), &patch(bytes), Vec::new()).map(|changes| changes.files)
}

/// Un archivo en una línea: qué le pasa, los permisos y lo que cambia dentro.
fn sum_up(file: &FileChange) -> String {
    let kind = match &file.kind {
        DifferenceKind::Added => "nuevo".to_owned(),
        DifferenceKind::Deleted => "borrado".to_owned(),
        DifferenceKind::Modified => "cambiado".to_owned(),
        DifferenceKind::Retyped => "de otra clase".to_owned(),
        DifferenceKind::Renamed { from } => format!("era {}", from.display()),
    };
    let modes = [file.mode_before, file.mode_after].map(|mode| match mode {
        None => '-',
        Some(FileMode::Regular) => 'r',
        Some(FileMode::Executable) => 'x',
        Some(FileMode::Link) => 'l',
        Some(FileMode::Submodule) => 's',
    });
    let inside = match &file.content {
        Content::Text(hunks) => {
            let hunks = hunks.iter().map(|hunk| {
                let lines = hunk.lines.iter().map(|line| {
                    let mark = match line.kind {
                        LineKind::Same => ' ',
                        LineKind::Removed => '-',
                        LineKind::Added => '+',
                    };
                    let end = if line.ends { "" } else { "$" };
                    format!("{mark}{}{end}", line.text.escape_ascii())
                });
                let lines = lines.collect::<Vec<_>>().join("|");
                format!(" {:?}>{:?} {lines}", hunk.before, hunk.after)
            });
            hunks.collect()
        }
        other => format!(" {other:?}"),
    };
    let (path, [before, after]) = (file.path.display(), modes);
    // En Windows, la ruta va con la barra del sistema.
    format!("{path}: {kind} {before}{after}{inside}").replace('\\', "/")
}

#[test]
fn cada_clase_de_cambio() {
    let files = read(REAL.as_bytes()).unwrap();
    let found: Vec<_> = files.iter().map(sum_up).collect();
    let expected = [
        "bin.dat: cambiado rr Binary",
        "borrado.txt: borrado r- 1..2>1..1 -x",
        "cambia.txt: cambiado rr 1..4>1..4  uno|-dos|+DOS| tres \
         8..11>8..11  ocho|-nueve|+nueve y medio| diez",
        "con espacio/ñandú b.txt: cambiado rr 1..2>1..2 -uno|+dos",
        "final.txt: cambiado rr 1..2>1..3 -sin salto$|+sin salto|+otra",
        "igual.txt: era viejo.txt --",
        "modo.sh: cambiado rx",
        "nuevo sitio.txt: era viejo2.txt rr 2..5>2..5  l2|-l3|+L3| l4",
        "nuevo-vacio.txt: era con espacio/ vacio b.txt --",
        "nuevo.txt: nuevo -r 1..1>1..3 +n1|+n2$",
        // Lo de dentro parece una cabecera, y no lo es.
        "raro.txt: cambiado rr 1..5>1..5 --- guion|-++ mas|-@@ -1 +1 @@|-diff --git a/x b/x\
         |+- guion|++ mas|+@@ -1 +1 @@ x|+diff --git a/y b/y",
        "sub: cambiado ss 1..2>1..2 -Subproject commit 1111111111111111111111111111111111111111\
         |+Subproject commit 2222222222222222222222222222222222222222",
        // En el parche son dos: el borrado y el nuevo.
        "tipo.txt: de otra clase rl 1..2>1..2 -destino$|+destino$",
        "vacio-borrado.txt: borrado r-",
        "vacio.txt: cambiado rr 1..1>1..2 +algo",
    ];
    assert_eq!(found, expected);
    let counts = files.iter().map(|file| (file.added(), file.removed()));
    assert_eq!(counts.clone().nth(2), Some((2, 2)));
    assert_eq!(counts.clone().nth(9), Some((2, 0)));
    let paths =
        |file: &FileChange| [file.path_before(), file.path_after()].map(|path| path.is_some());
    assert_eq!(paths(&files[1]), [true, false]);
    assert_eq!(paths(&files[9]), [false, true]);
    assert_eq!(files[5].path_before(), Some(Path::new("viejo.txt")));
    assert_eq!(files[2].path_before(), files[2].path_after());
}

#[test]
fn las_rutas_con_de_todo() {
    let files = read(REAL_ODD).unwrap();
    let kinds: Vec<_> = files.iter().map(|file| (&file.path, &file.kind)).collect();
    // Lo que no es UTF-8 llega entero en Linux y en macOS; Windows no tiene rutas así.
    #[cfg(unix)]
    let coffee = {
        use std::os::unix::ffi::OsStrExt as _;
        PathBuf::from(std::ffi::OsStr::from_bytes(b"dentro/caf\xe9.txt"))
    };
    #[cfg(windows)]
    let coffee = PathBuf::from("dentro/caf\u{fffd}.txt");
    let from = "bin.a".into();
    let odd_from = "mueve \"a.sh".into();
    // En Windows, una barra invertida separa carpetas.
    let expected = [
        ("bin.b".into(), DifferenceKind::Renamed { from }),
        ("dentro/barra\\y \"c\".txt".into(), DifferenceKind::Modified),
        (coffee, DifferenceKind::Modified),
        (
            "dentro/com\"illas\ttab.txt".into(),
            DifferenceKind::Modified,
        ),
        (
            "dentro/sa\nlto\u{1b}\u{1}\u{7f}.txt".into(),
            DifferenceKind::Modified,
        ),
        ("enlace".into(), DifferenceKind::Modified),
        (
            "mueve.sh".into(),
            DifferenceKind::Renamed { from: odd_from },
        ),
        ("sub".into(), DifferenceKind::Retyped),
    ];
    let expected: Vec<(&PathBuf, _)> = expected.iter().map(|(path, kind)| (path, kind)).collect();
    assert_eq!(kinds, expected);
    let modes = |index: usize| (files[index].mode_before, files[index].mode_after);
    let shell = (Some(FileMode::Regular), Some(FileMode::Executable));
    assert_eq!([0, 1, 6].map(modes), [shell; 3]);
    assert_eq!(
        modes(7),
        (Some(FileMode::Submodule), Some(FileMode::Regular))
    );
}

/// Los identificadores de un repositorio con SHA-256 son más largos, y el del archivo vacío es otro.
#[test]
fn con_identificadores_largos() {
    let zero = "0".repeat(64);
    let empty = "473a0f4c3be8a93681a267e3b1e9a7dcda1185436fe141f7749120a303721813";
    let full = "14f5162e2fe3d240d0d37aaab0f90e4af9a7cfa79639f3bab005b5bfb4174d9f";
    let text = format!(
        "diff --git a/v b/v\nnew file mode 100644\nindex {zero}..{empty}\n\
         diff --git a/w b/w\nnew file mode 100644\nindex {zero}..{full}\n--- /dev/null\n+++ b/w\n\
         @@ -0,0 +1 @@\n+x\n"
    );
    let files = read(text.as_bytes()).unwrap();
    let found: Vec<_> = files.iter().map(sum_up).collect();
    assert_eq!(found, ["v: nuevo -r", "w: nuevo -r 1..1>1..2 +x"]);
}

#[test]
fn sin_nada_alrededor_los_trozos_tambien_encajan() {
    let text = "diff --git a/p b/p\n\
        index d68dd4031d2ad5b7a3829ad7df6635e27a7daa22..1f284ad3379b16eaacb1dd1a6458e5ae5ce6b067 \
        100644\n--- a/p\n+++ b/p\n@@ -1,0 +2 @@ a\n+x\n@@ -4 +4,0 @@ c\n-d\n";
    let files = read(text.as_bytes()).unwrap();
    assert_eq!(
        sum_up(&files[0]),
        "p: cambiado rr 2..2>2..3 +x 4..5>5..5 -d"
    );
    assert_eq!(read(b"").unwrap(), []);
}

/// Solo son un mismo archivo un borrado y un nuevo seguidos con la misma ruta.
#[test]
fn uno_borrado_y_otro_nuevo_son_dos() {
    let (before, after) = (
        testing_files([("a", "a\n")]),
        testing_files([("b", "otra\n")]),
    );
    let files = read(&write_patch(&before, &after, &[].into(), 3)).unwrap();
    let kinds: Vec<_> = files
        .iter()
        .map(|file| (file.path.to_str(), &file.kind))
        .collect();
    let (deleted, added) = (DifferenceKind::Deleted, DifferenceKind::Added);
    assert_eq!(kinds, [(Some("a"), &deleted), (Some("b"), &added)]);
}

/// Tampoco son uno si solo se parecen en que su nombre no es UTF-8: en Windows, la ruta de los dos se
/// lee igual.
#[test]
fn dos_nombres_que_no_son_utf8_son_dos_archivos() {
    let text = b"\
diff --git a/caf\xe8.txt b/caf\xe8.txt
deleted file mode 100644
index 15bf6080d09b9cbbb0047710dc9ee9e86742ae81..0000000000000000000000000000000000000000
--- a/caf\xe8.txt
+++ /dev/null
@@ -1,3 +0,0 @@
-uno
-dos
-tres
diff --git a/caf\xe9.txt b/caf\xe9.txt
new file mode 100644
index 0000000000000000000000000000000000000000..97c200398517ebb7888cbf7b9bfab3e9ae6d48d4
--- /dev/null
+++ b/caf\xe9.txt
@@ -0,0 +1,2 @@
+otra cosa
+del todo
";
    let files = read(text).unwrap();
    let kinds: Vec<_> = files.iter().map(|file| &file.kind).collect();
    assert_eq!(kinds, [&DifferenceKind::Deleted, &DifferenceKind::Added]);
    assert_eq!((files[0].removed(), files[1].added()), (3, 2));
}

/// Todos los escapes que escribe git en una ruta, menos el de la barra invertida: en Windows separa
/// carpetas.
#[test]
fn una_ruta_con_todos_los_escapes() {
    let text = r#"diff --git "a/\a\b\t\n\v\f\r\"\001z" "b/\a\b\t\n\v\f\r\"\001z"
index 587be6b4c3f93f93c489c0111bba5596147a26cb..975fbec8256d3e8a3797e7a3611380f27c49f4ac 100644
--- "a/\a\b\t\n\v\f\r\"\001z"
+++ "b/\a\b\t\n\v\f\r\"\001z"
@@ -1 +1 @@
-x
+y
"#;
    let files = read(text.as_bytes()).unwrap();
    let path = files[0].path.to_str().unwrap();
    assert_eq!(path, "\u{7}\u{8}\t\n\u{b}\u{c}\r\"\u{1}z");
}

/// Un parche cortado por cualquier sitio que no sea entre dos archivos o entre dos trozos es un
/// error, y nunca un archivo de menos o a medias.
#[test]
fn uno_cortado_no_vale() {
    for text in [REAL.as_bytes(), REAL_ODD] {
        let whole = read(text).unwrap();
        // Los que son dos en el parche se cuentan por separado.
        let starts = |text: &[u8]| {
            let start = b"\ndiff --git ";
            text.windows(start.len())
                .filter(|part| part == start)
                .count()
                + 1
        };
        let mut good = 0;
        for end in 1..text.len() {
            let Ok(files) = read(&text[..end]) else {
                continue;
            };
            good += 1;
            let rest = &text[end..];
            let is_between = rest.starts_with(b"diff --git ") || rest.starts_with(b"@@ -");
            // Quitar solo la marca de que la última línea no acaba en un salto no se nota.
            let is_mark = rest.starts_with(b"\\ No newline");
            // Ni que falte lo de dentro, si hasta ahí ya se dice que ha cambiado algo.
            let is_head = text[..end].ends_with(b" mode 100755\n") || is_renamed(&text[..end]);
            let last = String::from_utf8_lossy(&text[end.saturating_sub(60)..end]);
            assert!(is_between || is_mark || is_head, "cortado detrás de {last}");
            assert!(files.len() <= whole.len() && files.len() <= starts(&text[..end]));
        }
        assert!(good >= whole.len() - 1, "{good}");
    }
}

/// Si acaba en un cambio de nombre, que puede no llevar nada más.
fn is_renamed(text: &[u8]) -> bool {
    let line = text[..text.len() - 1].rsplit(|byte| *byte == b'\n').next();
    line.is_some_and(|line| line.starts_with(b"rename to "))
}

/// Cada cosa que no escribe git, con lo que se dice de ella.
#[test]
fn lo_que_no_se_entiende_es_un_error() {
    const IDS: &str =
        "index 587be6b4c3f93f93c489c0111bba5596147a26cb..975fbec8256d3e8a3797e7a3611380f27c49f4ac";
    let file = |hunks: &str| format!("diff --git a/x b/x\n{IDS} 100644\n--- a/x\n+++ b/x\n{hunks}");
    let empty = "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391";
    for (text, line, why) in [
        ("hola\n".to_owned(), 1, "no empieza ningún archivo"),
        ("diff --cc x\n".to_owned(), 1, "no empieza ningún archivo"),
        (
            "diff --git a/x b/x\n".to_owned(),
            1,
            "no se dice qué ha cambiado",
        ),
        (
            "diff --git a/x b/y\nold mode 100644\nnew mode 100755\n".to_owned(),
            1,
            "no se sabe de qué",
        ),
        (
            "diff --git x x\nold mode 100644\nnew mode 100755\n".to_owned(),
            1,
            "no se sabe de qué",
        ),
        (
            "diff --git a/ b/\nold mode 100644\nnew mode 100755\n".to_owned(),
            1,
            "no se sabe de qué",
        ),
        (
            "diff --git a/x-b/x\nold mode 100644\nnew mode 100755\n".to_owned(),
            1,
            "no se sabe de qué",
        ),
        (
            format!("diff --git a/x b/x\n{}g 100644\n", &IDS[..IDS.len() - 1]),
            2,
            "«index»",
        ),
        (
            file(
                "@@ -1 +1 @@\n-a\n+b\n\\ No newline at end of file\n\\ No newline at end of file\n",
            ),
            9,
            "no acaba en un salto",
        ),
        (
            "diff --git a/x b/y\nrename from x\n".to_owned(),
            1,
            "no se sabe cómo se llama",
        ),
        (
            "diff --git a/x b/y\ncopy from x\ncopy to y\n".to_owned(),
            1,
            "no se sabe de qué",
        ),
        (
            "diff --git a/x b/y\nrename from \"x\nrename to y\n".to_owned(),
            2,
            "la ruta",
        ),
        (
            "diff --git a/x b/y\nrename from \"\\x\"\nrename to y\n".to_owned(),
            2,
            "la ruta",
        ),
        (
            "diff --git a/x b/y\nrename from \"\\400\"\nrename to y\n".to_owned(),
            2,
            "la ruta",
        ),
        (
            "diff --git a/x b/y\nrename from \"\\28\"\nrename to y\n".to_owned(),
            2,
            "la ruta",
        ),
        (
            "diff --git a/x b/y\nrename from \"x\" \nrename to y\n".to_owned(),
            2,
            "la ruta",
        ),
        (
            "diff --git a/x b/x\nold mode 100600\nnew mode 100755\n".to_owned(),
            2,
            "qué clase",
        ),
        (
            "diff --git a/x b/x\nnew file mode 100644\n".to_owned(),
            2,
            "falta la línea «index»",
        ),
        (
            format!("diff --git a/x b/x\n{IDS} 100644\n"),
            2,
            "falta lo que ha cambiado",
        ),
        (
            format!("diff --git a/x b/x\nnew file mode 100644\n{IDS}\n"),
            3,
            "falta lo que ha cambiado",
        ),
        (
            "diff --git a/x b/x\nindex 587be6b..975fbec 100644\n".to_owned(),
            2,
            "«index»",
        ),
        (
            format!("diff --git a/x b/x\nindex {empty}.{empty}\n"),
            2,
            "«index»",
        ),
        (
            format!(
                "diff --git a/x b/x\nnew file mode 100644\ndeleted file mode 100644\nindex {empty}..{empty}\n"
            ),
            1,
            "nuevo y borrado",
        ),
        (
            format!("diff --git a/x b/x\n{IDS} 100644\nGIT binary patch\n"),
            2,
            "falta lo que ha cambiado",
        ),
        (
            format!("diff --git a/x b/x\n{IDS} 100644\nBinary files a/x and b/x\n"),
            3,
            "no es de texto",
        ),
        (
            format!("diff --git a/x b/x\n{IDS} 100644\n--- a/y\n+++ b/x\n"),
            3,
            "el nombre",
        ),
        (
            format!("diff --git a/x b/x\n{IDS} 100644\n--- /dev/null\n+++ b/x\n"),
            3,
            "el nombre",
        ),
        (
            format!("diff --git a/x b/x\n{IDS} 100644\n--- a/x\n+++ b/y\n"),
            4,
            "el nombre",
        ),
        (
            format!("diff --git a/x b/x\n{IDS} 100644\n--- a/x\nhola\n"),
            3,
            "falta la línea «+++»",
        ),
        (file(""), 4, "falta lo que ha cambiado"),
        (file("@@ -1 +1 @\n-a\n+b\n"), 5, "«@@»"),
        (file("@@ -1 1 @@\n-a\n+b\n"), 5, "«@@»"),
        (file("@@ -0 +1 @@\n-a\n+b\n"), 5, "«@@»"),
        (file("@@ -+1 +1 @@\n-a\n+b\n"), 5, "«@@»"),
        (file("@@ -1,4294967295 +1 @@\n-a\n+b\n"), 5, "«@@»"),
        (file("@@ -4294967296 +1 @@\n-a\n+b\n"), 5, "«@@»"),
        (file("@@ -2 +1 @@\n-a\n+b\n"), 5, "no encajan"),
        (
            file("@@ -1 +1 @@\n-a\n+b\n@@ -1 +1 @@\n-a\n+b\n"),
            8,
            "no encajan",
        ),
        (
            file("@@ -1 +1 @@\n-a\n+b\n@@ -5 +6 @@\n-a\n+b\n"),
            8,
            "no encajan",
        ),
        (file("@@ -1,2 +1 @@\n-a\n+b\n"), 8, "está cortado"),
        (
            file("@@ -1,2 +1 @@\n-a\n+b\ndiff --git a/y b/y\n"),
            8,
            "antes de tiempo",
        ),
        (file("@@ -1,2 +1 @@\n-a\n+b\n\n"), 8, "antes de tiempo"),
        (file("@@ -1 +1 @@\n+b\n+c\n-a\n"), 7, "más líneas"),
        (
            file("@@ -1 +1 @@\n-a\n+b\n+c\n"),
            8,
            "no empieza ningún archivo",
        ),
        (
            file("@@ -1 +1 @@\n\\ No newline at end of file\n-a\n+b\n"),
            6,
            "no acaba en un salto",
        ),
        (
            file("@@ -1 +1 @@\n-a\n+b\n\\ No newline at end of file, casi\n"),
            8,
            "no acaba en un salto",
        ),
        (file("@@ -1 +1 @@\n-a\n+b"), 7, "está cortado"),
    ] {
        let error = read(text.as_bytes()).unwrap_err();
        let shown = error.to_string();
        assert!(shown.contains(why), "{text}\n{shown}");
        assert!(
            shown.ends_with(&format!("(línea {line})")),
            "{text}\n{shown}"
        );
    }
}

/// Lo que pasa de 20 MiB sale en el parche como si no fuera de texto, y `tg_git` dice cuáles son.
#[test]
fn lo_demasiado_grande_no_es_lo_mismo_que_lo_binario() {
    let too_big = vec![PathBuf::from("bin.dat"), PathBuf::from("cambia.txt")];
    let patch = Patch {
        too_big,
        ..patch(REAL.as_bytes())
    };
    let changes = ChangeSet::read(tree(1), tree(2), &patch, Vec::new()).unwrap();
    let content = |path: &str| &changes.file(Path::new(path)).unwrap().content;
    assert_eq!(content("bin.dat"), &Content::TooBig);
    assert!(matches!(content("cambia.txt"), Content::Text(_)));
    assert_eq!(changes.file(Path::new("viejo.txt")), None);
}

/// Cuando el parche entero no cabe: primero la lista, y después archivo a archivo.
#[test]
fn una_lista_se_completa_por_archivos() {
    let whole = read(REAL.as_bytes()).unwrap();
    let list = whole.iter().map(|file| Difference {
        path: file.path.clone(),
        kind: file.kind.clone(),
    });
    let list: Vec<_> = list.collect();
    let mut changes = ChangeSet::list(tree(1), tree(2), &list, Vec::new());
    assert!(
        changes
            .files
            .iter()
            .all(|file| file.content == Content::Unread)
    );
    assert_eq!(changes.files.len(), whole.len());

    let start = REAL.find("diff --git a/viejo2.txt").unwrap();
    let end = REAL.find("diff --git a/con espacio/ vacio").unwrap();
    changes.fill(&patch(&REAL.as_bytes()[start..end])).unwrap();
    let read_now = |changes: &ChangeSet| {
        let files = changes.files.iter();
        files.filter(|file| file.content != Content::Unread).count()
    };
    assert_eq!(read_now(&changes), 1);
    assert_eq!(changes.files[7], whole[7]);

    // Con una sola de las dos rutas, un cambio de nombre sale como nuevo: no es lo que se pidió.
    let alone = "diff --git a/igual.txt b/igual.txt\nnew file mode 100644\n\
        index 0000000000000000000000000000000000000000..e69de29bb2d1d6434b8b29ae775ad8c2e48c5391\n";
    let before = changes.clone();
    let mut both = REAL.as_bytes()[..REAL.find("diff --git a/borrado").unwrap()].to_vec();
    both.extend(alone.as_bytes());
    for bytes in [alone.as_bytes(), &both] {
        assert_eq!(changes.fill(&patch(bytes)), Err(PatchError::NotListed));
        assert_eq!(changes, before);
    }
    changes.fill(&patch(REAL.as_bytes())).unwrap();
    assert_eq!(changes.files, whole);
}

#[test]
fn lo_que_no_ha_entrado_en_la_foto_va_con_su_motivo() {
    let left_out = vec![
        LeftOut {
            path: "vendor/otro".into(),
            reason: LeftOutReason::Repository,
        },
        LeftOut {
            path: "datos.bin".into(),
            reason: LeftOutReason::TooBig(30_000_000),
        },
    ];
    let changes = ChangeSet::read(tree(1), tree(2), &patch(b""), left_out.clone()).unwrap();
    assert_eq!(changes.left_out, left_out);
    for (path, is_out) in [
        ("datos.bin", true),
        ("vendor/otro", true),
        ("vendor/otro/dentro/a.rs", true),
        ("vendor/otros", false),
        ("vendor", false),
    ] {
        assert_eq!(changes.is_left_out(Path::new(path)), is_out, "{path}");
    }
}

/// Ni en un registro ni en un error sale nada del código.
#[test]
fn el_codigo_no_sale_en_un_debug() {
    let changes = ChangeSet::read(tree(1), tree(2), &patch(REAL.as_bytes()), Vec::new());
    let shown = format!("{changes:?}");
    assert!(
        shown.contains("cambia.txt") && shown.contains("Removed(3 bytes)"),
        "{shown}"
    );
    for code in ["uno", "nueve", "destino", "Subproject", "siete"] {
        assert!(!shown.contains(code), "sale «{code}»");
    }
    let cut = REAL.replace("+DOS\n", "SECRETO\n");
    let error = read(cut.as_bytes()).unwrap_err();
    let shown = format!("{error} {error:?}");
    assert!(!shown.contains("SECRETO"), "{shown}");
}

/// Aplica lo que se ha leído a los archivos de antes. Tiene que dar los de ahora, byte a byte.
fn apply(changes: &[FileChange], before: &Files) -> Files {
    let mut after = before.clone();
    for file in changes {
        let text = |path: Option<&Path>| path.map(|path| path.to_str().unwrap().replace('\\', "/"));
        let old = text(file.path_before()).and_then(|path| after.remove(&path));
        let Some(new) = text(file.path_after()) else {
            continue;
        };
        let old = old.unwrap_or_default();
        let mut lines: Vec<_> = old
            .split_inclusive(|byte| *byte == b'\n')
            .map(<[u8]>::to_vec)
            .collect();
        for hunk in file.hunks().iter().rev() {
            let old = hunk
                .lines
                .iter()
                .filter(|line| line.kind != LineKind::Added);
            let new = hunk
                .lines
                .iter()
                .filter(|line| line.kind != LineKind::Removed);
            let whole =
                |line: &Line| [&line.text[..], if line.ends { b"\n" } else { b"" }].concat();
            let new: Vec<_> = new.map(whole).collect();
            assert_eq!(new.len(), hunk.after.len());
            let place = hunk.before.start as usize - 1..hunk.before.end as usize - 1;
            let replaced: Vec<_> = lines.splice(place, new).collect();
            assert_eq!(replaced, old.map(whole).collect::<Vec<_>>());
        }
        after.insert(new, lines.concat());
    }
    after
}

/// Al azar: lo que se lee de un parche es exactamente lo que ha cambiado.
#[test]
fn con_lo_leido_se_hace_el_archivo_nuevo() {
    for seed in 0..60 {
        let mut rng = Rng::new(seed);
        let text = |rng: &mut Rng, base: &[u8]| {
            let mut lines: Vec<_> = base
                .split_inclusive(|byte| *byte == b'\n')
                .map(<[u8]>::to_vec)
                .collect();
            for _ in 0..1 + rng.below(6) {
                let place = rng.below(lines.len() as u64 + 1) as usize;
                let odd: [&[u8]; 7] = [
                    b"\n",
                    b"}\n",
                    b"-- a\n",
                    b"@@ -1 +1 @@\r\n",
                    b"\xff\0\n",
                    b"diff --git a/x b/x\n",
                    b"+++ b/x\n",
                ];
                match rng.below(3) {
                    0 if place < lines.len() => drop(lines.remove(place)),
                    _ => lines.insert(place, odd[rng.below(7) as usize].to_vec()),
                }
            }
            let mut text = lines.concat();
            if rng.below(3) == 0 {
                text.pop();
            }
            text
        };
        let base = b"uno\ndos\ntres\n}\ncuatro\n\ncinco\n}\nseis\nsiete\n".repeat(3);
        let before: Files = [
            "a.txt",
            "con espacio b/x.txt",
            "ñ.txt",
            "se borra.txt",
            "se mueve.txt",
        ]
        .map(|path| (path.to_owned(), text(&mut rng, &base)))
        .into();
        let mut after: Files = before
            .iter()
            .map(|(path, old)| (path.clone(), text(&mut rng, old)))
            .collect();
        after.remove("se borra.txt");
        let moved = after.remove("se mueve.txt").unwrap();
        after.insert("otro sitio/b/y.txt".to_owned(), moved);
        after.insert("nuevo.txt".to_owned(), text(&mut rng, b""));
        let renames = [("se mueve.txt".to_owned(), "otro sitio/b/y.txt".to_owned())].into();
        for context in [0, 1, 3, 1000] {
            let bytes = write_patch(&before, &after, &renames, context);
            let changes = read(&bytes).unwrap_or_else(|error| {
                panic!(
                    "semilla {seed}: {error}\n{}",
                    String::from_utf8_lossy(&bytes)
                )
            });
            assert_eq!(
                apply(&changes, &before),
                after,
                "semilla {seed}, contexto {context}"
            );
        }
    }
}

/// Al azar: con un parche estropeado de cualquier forma se da un error o algo que se sostiene, y no
/// un pánico. Todo lo que cuenta con lo leído también aguanta.
#[test]
fn uno_estropeado_no_es_un_panico() {
    let (mut good, mut bad) = (0, 0);
    for seed in 0..1500 {
        let mut rng = Rng::new(seed);
        let mut text = [REAL.as_bytes(), REAL_ODD][rng.below(2) as usize].to_vec();
        for _ in 0..1 + rng.below(3) {
            let at = rng.below(text.len() as u64) as usize;
            let end = (at + rng.below(40) as usize).min(text.len());
            match rng.below(4) {
                0 => text[at] = rng.below(256) as u8,
                1 => drop(text.drain(at..end)),
                2 => {
                    let copy = text[at..end].to_vec();
                    let to = rng.below(text.len() as u64) as usize;
                    drop(text.splice(to..to, copy));
                }
                _ => text[at] = b"0123456789+- \\\"\n"[rng.below(16) as usize],
            }
        }
        match read(&text) {
            Err(_) => bad += 1,
            Ok(files) => {
                good += 1;
                let changes = ChangeSet {
                    from: tree(1),
                    to: tree(2),
                    files,
                    left_out: Vec::new(),
                };
                for file in &changes.files {
                    file.hunks().iter().for_each(|hunk| drop(hunk.words()));
                    if let Some(path) = file.path_before() {
                        let trace = changes.trace(path, &(1..=8));
                        assert!(trace.lines.start() <= trace.lines.end());
                    }
                }
            }
        }
    }
    assert!(good > 50 && bad > 50, "{good} buenos y {bad} malos");
}
