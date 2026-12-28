//! El icono, como recurso del ejecutable de Windows. Lo usa `build.rs`, y la biblioteca, solo para
//! probarlo.
//!
//! El enlazador coge los recursos de un archivo `.res`: uno detrás de otro, cada uno con una
//! cabecera que dice de qué tipo es, qué número lleva y cuánto ocupa. Un `.ico` son varios: cada
//! imagen, y uno más con la lista, que es el icono de verdad.

/// El número del icono. **Tiene que ser el 1**: es el que pide GPUI para la ventana (`load_icon`, en
/// `src/platform.rs` de `gpui_platform_windows` 0.3.0). El del archivo es el del número más bajo, y no
/// hay otro.
const ICON: u16 = 1;

/// `RT_ICON`: una imagen.
const IMAGE: u16 = 3;
/// `RT_GROUP_ICON`: la lista de las imágenes de un icono.
const GROUP: u16 = 14;

/// El `.res` con el icono que hay en `ico`, el contenido de un `.ico`.
pub(crate) fn resource(ico: &[u8]) -> Result<Vec<u8>, String> {
    let broken = || "el .ico está mal hecho".to_owned();
    let (header, entries) = ico.split_at_checked(6).ok_or_else(broken)?;
    // Reservado, que es un icono y no un cursor, y cuántas imágenes hay.
    let [0, 0, 1, 0, count, more] = *header else {
        return Err(broken());
    };
    let count = u16::from_le_bytes([count, more]);
    // Empieza por uno vacío, que dice que es un `.res` de 32 bits.
    let mut file = Vec::new();
    push(&mut file, 0, 0, &[]);
    let mut group = header.to_vec();
    let mut entries = entries.as_chunks::<16>().0.iter();
    for number in 1..=count {
        // Sus medidas y sus colores, 8 bytes; lo que ocupa, 4; y dónde está, otros 4.
        let [about @ .., a, b, c, d, e, f, g, h] = entries.next().ok_or_else(broken)?;
        let size = [*a, *b, *c, *d];
        let [length, start] = [size, [*e, *f, *g, *h]].map(|one| u32::from_le_bytes(one) as usize);
        let image = ico.get(start..).and_then(|rest| rest.get(..length));
        push(&mut file, IMAGE, number, image.ok_or_else(broken)?);
        // En la lista, en vez de dónde está, su número.
        group.extend_from_slice(about);
        group.extend(size);
        group.extend(number.to_le_bytes());
    }
    push(&mut file, GROUP, ICON, &group);
    Ok(file)
}

/// Añade un recurso: su cabecera, de 32 bytes, y lo que lleva, hasta un múltiplo de 4.
fn push(file: &mut Vec<u8>, kind: u16, number: u16, bytes: &[u8]) {
    // Cabe de sobra: el linker tampoco admite más.
    let length = u32::try_from(bytes.len()).unwrap_or(u32::MAX);
    file.extend(length.to_le_bytes());
    file.extend(32_u32.to_le_bytes());
    for name in [kind, number] {
        // Que es un número y no un texto.
        file.extend([0xFF, 0xFF]);
        file.extend(name.to_le_bytes());
    }
    // La versión de los datos, 4 bytes; los permisos, que ya no mira nadie, y el idioma, que es
    // cualquiera, 2 y 2; y otra versión y unas notas, 4 y 4.
    file.extend([0; 16]);
    file.extend_from_slice(bytes);
    file.resize(file.len().next_multiple_of(4), 0);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un `.ico` con dos imágenes de mentira, de 16 y de 256.
    fn ico() -> Vec<u8> {
        let mut file = vec![0, 0, 1, 0, 2, 0];
        file.extend([16, 16, 0, 0, 1, 0, 32, 0, 5, 0, 0, 0, 38, 0, 0, 0]);
        file.extend([0, 0, 0, 0, 1, 0, 32, 0, 4, 0, 0, 0, 43, 0, 0, 0]);
        file.extend(b"chicagran");
        file
    }

    #[test]
    fn cada_imagen_es_un_recurso_y_la_lista_otro() {
        let numbered = |length: u8, kind: u8, number: u8| {
            let start = [length, 0, 0, 0, 32, 0, 0, 0];
            let names = [0xFF, 0xFF, kind, 0, 0xFF, 0xFF, number, 0];
            [&start[..], &names, &[0; 16]].concat()
        };
        let list = [
            &[0, 0, 1, 0, 2, 0][..],
            &[16, 16, 0, 0, 1, 0, 32, 0, 5, 0, 0, 0, 1, 0],
            &[0, 0, 0, 0, 1, 0, 32, 0, 4, 0, 0, 0, 2, 0],
        ]
        .concat();
        let expected = [
            numbered(0, 0, 0),
            numbered(5, 3, 1),
            b"chica\0\0\0".to_vec(),
            numbered(4, 3, 2),
            b"gran".to_vec(),
            numbered(34, 14, 1),
            list,
            vec![0, 0],
        ];
        assert_eq!(resource(&ico()).unwrap(), expected.concat());
    }

    #[test]
    fn uno_roto_se_dice() {
        let whole = ico();
        // Cortado por cualquier sitio.
        for length in 0..whole.len() {
            assert!(resource(&whole[..length]).is_err(), "{length}");
        }
        // Un cursor, y una imagen que se sale.
        for (at, byte) in [(2, 2), (21, 0xFF), (17, 0xFF)] {
            let mut odd = whole.clone();
            odd[at] = byte;
            assert!(resource(&odd).is_err(), "{at}");
        }
    }
}
