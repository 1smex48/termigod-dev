//! Los hashes con los que `cargo xtask fetch-native` comprueba lo que
//! descarga y lo que ya tiene instalado (ver `native.rs`).
//!
//! Los calcula el crate `sha2`, la única dependencia que trajo ese comando.
//! Aquí solo se escriben como texto, en las dos formas en que están fijados:
//! el SHA-256 en hexadecimal con minúsculas, que es como lo publica
//! `SHA256SUMS` y como lo escribe `sha256sum`, y el SHA-512 en base64, que es
//! como lo publica el catálogo de NuGet.
//!
//! La comparación es de textos y no tarda lo mismo con unos datos que con
//! otros. No hace falta: los hashes fijados son públicos y no hay ningún
//! secreto que adivinar midiendo tiempos.

use sha2::{Digest, Sha256, Sha512};

/// SHA-256 de `bytes`: 64 cifras hexadecimales, con minúsculas.
pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// SHA-512 de `bytes` en base64, con su relleno: 88 caracteres.
pub fn sha512_base64(bytes: &[u8]) -> String {
    base64(&Sha512::digest(bytes))
}

/// `bytes` en base64 (RFC 4648, apartado 4), con el alfabeto normal y con
/// relleno.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::new();
    for group in bytes.chunks(3) {
        // Tres bytes son 24 bits, que se escriben de seis en seis. Al último
        // grupo le pueden faltar bytes: valen cero y su sitio lo ocupa `=`.
        let bits = group.iter().enumerate().fold(0u32, |bits, (index, byte)| {
            bits | (u32::from(*byte) << (16 - 8 * index))
        });
        for position in 0..4 {
            if position <= group.len() {
                let index = (bits >> (18 - 6 * position)) & 0x3f;
                text.push(char::from(ALPHABET[index as usize]));
            } else {
                text.push('=');
            }
        }
    }
    text
}

/// Un hash fijado en el código: con qué algoritmo y cuánto tiene que dar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pinned {
    /// SHA-256, en hexadecimal con minúsculas.
    Sha256Hex(&'static str),
    /// SHA-512, en base64 con relleno.
    Sha512Base64(&'static str),
}

impl Pinned {
    /// El nombre del algoritmo, para los mensajes.
    pub fn algorithm(self) -> &'static str {
        match self {
            Self::Sha256Hex(_) => "SHA-256",
            Self::Sha512Base64(_) => "SHA-512",
        }
    }

    /// Lo que tiene que dar, tal como está fijado.
    pub fn expected(self) -> &'static str {
        match self {
            Self::Sha256Hex(expected) | Self::Sha512Base64(expected) => expected,
        }
    }

    /// Lo que dan `bytes`, escrito igual que el fijado.
    pub fn actual(self, bytes: &[u8]) -> String {
        match self {
            Self::Sha256Hex(_) => sha256_hex(bytes),
            Self::Sha512Base64(_) => sha512_base64(bytes),
        }
    }

    /// `Ok` si `bytes` dan el hash fijado. Si no, el error dice cuál dan y
    /// cuál se esperaba.
    pub fn check(self, bytes: &[u8]) -> Result<(), String> {
        let actual = self.actual(bytes);
        if actual == self.expected() {
            Ok(())
        } else {
            Err(format!(
                "su {} es `{actual}` y se esperaba `{}`",
                self.algorithm(),
                self.expected()
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// SHA-256 de la cadena vacía y de `abc`, de los ejemplos de la norma
    /// (FIPS 180-4).
    const SHA256_EMPTY: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
    const SHA256_ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    /// SHA-512 de lo mismo, pasado a base64 con `sha512sum`, `xxd` y `base64`
    /// el 2026-12-19.
    const SHA512_EMPTY: &str =
        "z4PhNX7vuL3xVChQ1m2AB9Yg5AULVxXcg/SpIdNs6c5H0NE8XYXysP+DGNKHfuwvY7kxvUdBeoGlODJ6+SfaPg==";
    const SHA512_ABC: &str =
        "3a81oZNherrMQXNJriBBMRLm+k6JqX6iCp7u5ktV05ohkpkqJ0/BqDa6PCOj/uu9RU1EI2Q86A4qmslPpUyknw==";

    #[test]
    fn sha256_da_los_valores_de_la_norma() {
        assert_eq!(sha256_hex(b""), SHA256_EMPTY);
        assert_eq!(sha256_hex(b"abc"), SHA256_ABC);
        // Un mensaje de más de un bloque, también de la norma.
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn sha512_da_los_valores_de_la_norma_en_base64() {
        assert_eq!(sha512_base64(b""), SHA512_EMPTY);
        assert_eq!(sha512_base64(b"abc"), SHA512_ABC);
        assert_eq!(sha512_base64(b"abc").len(), 88);
    }

    #[test]
    fn base64_da_los_ejemplos_de_la_rfc_4648() {
        for (text, expected) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64(text.as_bytes()), expected, "{text}");
        }
        // Los dos últimos caracteres del alfabeto y todos los bits a uno.
        assert_eq!(base64(&[0xfb, 0xff]), "+/8=");
        assert_eq!(base64(&[0xff, 0xff, 0xff]), "////");
        assert_eq!(base64(&[0, 0, 0]), "AAAA");
    }

    #[test]
    fn los_datos_buenos_pasan_la_comprobacion() {
        assert_eq!(Pinned::Sha256Hex(SHA256_ABC).check(b"abc"), Ok(()));
        assert_eq!(Pinned::Sha512Base64(SHA512_ABC).check(b"abc"), Ok(()));
        assert_eq!(Pinned::Sha256Hex(SHA256_EMPTY).check(b""), Ok(()));
        assert_eq!(Pinned::Sha512Base64(SHA512_EMPTY).check(b""), Ok(()));
    }

    #[test]
    fn los_datos_malos_no_pasan_y_el_error_dice_los_dos_hashes() {
        for bytes in [
            // Un byte cambiado, uno de más, uno de menos, nada y otro orden.
            &b"abd"[..],
            b"abc\n",
            b"ab",
            b"",
            b"cba",
            b"ABC",
        ] {
            let error = Pinned::Sha256Hex(SHA256_ABC)
                .check(bytes)
                .expect_err(&format!("pasaron {bytes:?}"));
            assert!(error.contains("SHA-256"), "{error}");
            assert!(error.contains(SHA256_ABC), "{error}");
            assert!(error.contains(&sha256_hex(bytes)), "{error}");

            let error = Pinned::Sha512Base64(SHA512_ABC)
                .check(bytes)
                .expect_err(&format!("pasaron {bytes:?}"));
            assert!(error.contains("SHA-512"), "{error}");
            assert!(error.contains(SHA512_ABC), "{error}");
            assert!(error.contains(&sha512_base64(bytes)), "{error}");
        }
    }

    #[test]
    fn un_hash_fijado_con_otra_forma_no_cuadra_con_nada() {
        // En mayúsculas, recortado, vacío, o el de un algoritmo puesto como
        // si fuera del otro.
        let uppercase: &'static str = SHA256_ABC.to_ascii_uppercase().leak();
        for pinned in [
            Pinned::Sha256Hex(uppercase),
            Pinned::Sha256Hex(&SHA256_ABC[..63]),
            Pinned::Sha256Hex(""),
            Pinned::Sha256Hex(SHA512_ABC),
            Pinned::Sha512Base64(SHA256_ABC),
            Pinned::Sha512Base64(&SHA512_ABC[..86]),
            Pinned::Sha512Base64(""),
        ] {
            assert!(pinned.check(b"abc").is_err(), "{pinned:?}");
        }
    }

    #[test]
    fn cada_hash_fijado_dice_su_algoritmo_y_su_valor() {
        let sha256 = Pinned::Sha256Hex(SHA256_ABC);
        assert_eq!(sha256.algorithm(), "SHA-256");
        assert_eq!(sha256.expected(), SHA256_ABC);
        assert_eq!(sha256.actual(b"abc"), SHA256_ABC);

        let sha512 = Pinned::Sha512Base64(SHA512_ABC);
        assert_eq!(sha512.algorithm(), "SHA-512");
        assert_eq!(sha512.expected(), SHA512_ABC);
        assert_eq!(sha512.actual(b"abc"), SHA512_ABC);
    }
}
