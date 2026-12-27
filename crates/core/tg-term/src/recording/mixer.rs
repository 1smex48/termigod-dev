//! La cuenta con la que una grabación se resume y se comprueba.

/// Una cuenta de 64 bits de lo que se le va dando, en orden.
///
/// Es parte del formato: solo usa operaciones de enteros que dan lo mismo en todos
/// los sistemas y en todas las compilaciones. Cada paso se puede deshacer, así que
/// cambiar **una** palabra de todas las que se le dan cambia siempre el resultado;
/// con varias, falla una vez de cada 2^64. No protege de quien quiera engañarla.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Mixer(u64);

impl Mixer {
    pub(crate) const fn new() -> Self {
        Self(0x9E37_79B9_7F4A_7C15)
    }

    pub(crate) const fn word(&mut self, word: u64) {
        // Un número impar, los bits de arriba mezclados con los de abajo.
        self.0 = (self.0 ^ word).wrapping_mul(0xD6E8_FEB8_6659_FD93);
        self.0 ^= self.0 >> 32;
    }

    /// Primero cuántos son, y después de ocho en ocho, con ceros detrás de los
    /// últimos.
    pub(crate) fn bytes(&mut self, bytes: &[u8]) {
        self.word(bytes.len() as u64);
        let (words, rest) = bytes.as_chunks();
        for word in words {
            self.word(u64::from_le_bytes(*word));
        }
        if !rest.is_empty() {
            let mut last = [0; 8];
            last[..rest.len()].copy_from_slice(rest);
            self.word(u64::from_le_bytes(last));
        }
    }

    pub(crate) const fn value(self) -> u64 {
        self.0
    }
}
