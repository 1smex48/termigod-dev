//! Un archivo de texto en el disco: abrirlo, guardarlo sin estropear nada, saber si otro lo ha
//! cambiado y guardar una copia de lo que aún no está guardado.
//!
//! Es un crate de la base del núcleo: no depende de ningún otro del workspace, ni de tokio, ni de
//! la interfaz. **No lleva el texto en memoria**: el texto, deshacer y los colores son del editor,
//! y aquí se le pasa entero cada vez. Las decisiones, con sus motivos, están en
//! `docs/decisions/0022-editor.md`.
//!
//! # Lo que cuida
//!
//! - **En el disco hay siempre lo de antes o lo nuevo, entero**, aunque se mate el proceso, se
//!   llene el disco o lo tenga abierto otro. Se escribe en un archivo aparte, en la misma
//!   carpeta, y se le cambia el nombre. Si no se puede así, no se guarda y se dice.
//! - **No se escribe encima de lo que no se ha visto.** Un [`Document`] recuerda la huella de lo
//!   que se leyó. Si al guardar hay otra cosa, es [`SaveError::Changed`] y no se toca. Queda sin
//!   mirar lo que tarda el cambio de nombre, unas décimas de milisegundo (nota 0022, punto 4).
//! - **Lo que no se ha tocado no cambia**: ni la marca BOM, ni los saltos de línea mezclados, ni
//!   que falte el último. Sin cambios, guardar ni siquiera escribe.
//! - **El texto no sale en ningún mensaje**, ni en un `Debug` ni en un error. La ruta, sí.
//!
//! # Cómo se usa
//!
//! ```
//! use tg_doc::{Drafts, OnDisk, Opened, SaveError, TextFile};
//!
//! # let folder = std::env::temp_dir().join(format!("tg-doc-ejemplo-{}", std::process::id()));
//! # std::fs::create_dir_all(&folder)?;
//! # let path = folder.join("notas.txt");
//! # std::fs::write(&path, "una\r\n")?;
//! let drafts = Drafts::new(folder.join("sin-guardar"));
//! let (mut document, mut text) = match tg_doc::open(&path)? {
//!     Opened::Text(TextFile { document, text }) => (document, text),
//!     Opened::NotEditable(why) => panic!("no se puede editar: {why}"),
//! };
//!
//! // Antes de dejar editar se mira si quedó algo sin guardar la otra vez: `keep` lo quitaría.
//! assert_eq!(drafts.of(&document)?, None);
//!
//! // Se edita y, cuando se deja de teclear un momento, se guarda una copia.
//! text.push_str("dos\n");
//! drafts.keep(&document, &text)?;
//!
//! // Al guardar, la copia sobra. La línea nueva acaba como las demás.
//! document.save(&text)?;
//! drafts.discard(&document)?;
//! assert_eq!(std::fs::read(&path)?, b"una\r\ndos\r\n");
//!
//! // Otro lo cambia: ni se pisa ni se calla.
//! std::fs::write(&path, "tres\n")?;
//! assert_eq!(document.check()?, OnDisk::Changed);
//! assert!(matches!(document.save("cuatro\n"), Err(SaveError::Changed { .. })));
//! # std::fs::remove_dir_all(&folder)?;
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! Para guardar encima de lo que ha puesto otro, primero se vuelve a [abrir](open), que es verlo,
//! y se guarda con el [`Document`] nuevo. Si el archivo ya no está, [`Document::recreate`].
//!
//! Todo bloquea el hilo que lo llama: normalmente unos milisegundos, y segundos si otro programa
//! no suelta el archivo.

#![warn(missing_docs)]

mod disk;
mod document;
mod drafts;
#[cfg(test)]
mod testing;
mod text;

pub use disk::NotKept;
pub use document::{Document, MAX_BYTES, OnDisk, Opened, SaveError, TextFile, Unreadable, open};
pub use drafts::{Draft, DraftError, DraftList, Drafts};
pub use text::NotEditable;
