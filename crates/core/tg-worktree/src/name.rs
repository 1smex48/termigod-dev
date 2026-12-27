//! Los nombres: de lo que escribe el usuario sale uno que vale para una rama y para una
//! carpeta en los tres sistemas.

use std::path::Path;

use sha2::{Digest, Sha256};

/// Lo más que ocupa el nombre de una tarea, sin el número. Lo que sobre de los 259
/// caracteres de Windows es para los archivos del repositorio.
const MAX_TASK: usize = 30;

/// Lo más que ocupa el nombre de un repositorio, sin el trozo de hash.
const MAX_REPOSITORY: usize = 20;

/// Los que Windows se guarda para sus dispositivos, también en una carpeta.
const RESERVED: [&str; 4] = ["aux", "con", "nul", "prn"];

/// El nombre de una tarea: letras sin tilde, cifras y guiones, en minúsculas.
///
/// Siempre da uno, también si no queda nada de lo que escribió el usuario, porque lo que se
/// enseña en la app es lo que él puso. Dos tareas distintas pueden dar el mismo, y entonces
/// se numeran.
pub(crate) fn task(text: &str) -> String {
    let name = simple(text, MAX_TASK);
    let port = name
        .strip_prefix("com")
        .or_else(|| name.strip_prefix("lpt"));
    let is_port = port.is_some_and(|number| matches!(number.as_bytes(), [b'0'..=b'9']));
    if name.is_empty() {
        "tarea".to_owned()
    } else if is_port || RESERVED.contains(&name.as_str()) {
        format!("tarea-{name}")
    } else {
        name
    }
}

/// La carpeta de un repositorio, por dónde está el principal: dos que se llamen igual no
/// comparten la suya.
pub(crate) fn repository(main: &Path) -> String {
    let name = main.file_name().unwrap_or_default().to_string_lossy();
    let name = simple(name.strip_suffix(".git").unwrap_or(&name), MAX_REPOSITORY);
    let name = if name.is_empty() { "repo" } else { &name };
    let hash = Sha256::digest(main.as_os_str().as_encoded_bytes());
    let hash: String = hash
        .iter()
        .take(4)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("{name}-{hash}")
}

/// Como mucho `max` letras y cifras sin tilde, con un guion donde había otra cosa.
fn simple(text: &str, max: usize) -> String {
    let mut name = String::new();
    for c in text.chars().flat_map(char::to_lowercase) {
        // Una tilde puede venir suelta, detrás de su letra: así escribe macOS los nombres.
        if ('\u{300}'..='\u{36f}').contains(&c) {
            continue;
        }
        let c = plain(c);
        // Ni dos guiones seguidos ni uno al principio, que git tomaría por una opción.
        if name.len() < max && (c != '-' || !(name.is_empty() || name.ends_with('-'))) {
            name.push(c);
        }
    }
    name.trim_end_matches('-').to_owned()
}

/// La letra sin tilde, o un guion si no es ni letra ni cifra.
fn plain(c: char) -> char {
    match c {
        'a'..='z' | '0'..='9' => c,
        'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' | 'ā' | 'ą' => 'a',
        'ç' | 'ć' | 'č' => 'c',
        'é' | 'è' | 'ê' | 'ë' | 'ē' | 'ę' | 'ě' => 'e',
        'í' | 'ì' | 'î' | 'ï' | 'ī' => 'i',
        'ñ' | 'ń' | 'ň' => 'n',
        'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ø' | 'ō' => 'o',
        'ř' => 'r',
        'ś' | 'š' | 'ş' | 'ß' => 's',
        'ú' | 'ù' | 'û' | 'ü' | 'ū' | 'ů' => 'u',
        'ý' | 'ÿ' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        _ => '-',
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn de_una_tarea_sale_un_nombre_que_vale_en_todas_partes() {
        for (text, expected) in [
            ("Arreglar el menú", "arreglar-el-menu"),
            ("  ¿Qué   pasa? ", "que-pasa"),
            ("ÑANDÚ_v2.0", "nandu-v2-0"),
            // Con la tilde suelta.
            ("menu\u{301}s", "menus"),
            ("../../etc", "etc"),
            (r"C:\Windows", "c-windows"),
            ("--force", "force"),
            ("arreglado 🚀 ya", "arreglado-ya"),
            ("a.lock", "a-lock"),
            ("fin. . ", "fin"),
            ("a\0b\nc", "a-b-c"),
            // De esto no queda nada.
            ("", "tarea"),
            (" . ", "tarea"),
            ("🚀🚀", "tarea"),
            ("修复菜单", "tarea"),
            // Los de Windows.
            ("CON", "tarea-con"),
            ("aux.txt", "aux-txt"),
            ("nul.", "tarea-nul"),
            ("Com1", "tarea-com1"),
            ("lpt0", "tarea-lpt0"),
            ("com10", "com10"),
            ("consola", "consola"),
        ] {
            assert_eq!(task(text), expected, "{text:?}");
        }
    }

    #[test]
    fn se_recorta_sin_dejar_un_guion_al_final() {
        let long = task(&"abcde ".repeat(20));
        assert_eq!(long, "abcde-abcde-abcde-abcde-abcde");
        assert_eq!(task(&"a".repeat(500)).len(), MAX_TASK);
        assert_eq!(task(&"ñ".repeat(500)), "n".repeat(MAX_TASK));
    }

    #[test]
    fn cada_repositorio_tiene_su_carpeta() {
        let name = |path: &str| repository(Path::new(path));
        let one = name("/casa/ana/Mi Proyecto");
        assert!(one.starts_with("mi-proyecto-"), "{one}");
        assert_eq!(one.len(), "mi-proyecto-".len() + 8);
        assert_eq!(one, name("/casa/ana/Mi Proyecto"));
        assert_ne!(one, name("/casa/eva/Mi Proyecto"));
        assert!(name("/casa/repo.git").starts_with("repo-"));
        assert!(name("/casa/🚀").starts_with("repo-"));
        assert!(name("/").starts_with("repo-"));
        let long = name(&format!("/{}", "a".repeat(200)));
        assert_eq!(long.len(), MAX_REPOSITORY + 9);
    }
}
