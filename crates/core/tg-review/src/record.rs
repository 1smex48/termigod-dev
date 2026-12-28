//! Lo que se guarda de una revisión: `reviews/SESIÓN/review.json`.
//!
//! Lo escribe [`tg_settings::store`], en la carpeta que diga quien llama. **Lleva lo que ha escrito
//! el usuario y ningún trozo de código**: de lo comentado, solo dónde está, y lo que ponía se lee de
//! la foto. Los tipos rechazan los campos que no conocen: uno nuevo pide subir la versión.

use std::path::{Path, PathBuf};

use tg_settings::store::{self, StoreError};
use tg_types::SessionId;

use crate::review::Saved;
use crate::{Delivery, Review, TreeId};

#[cfg(test)]
mod tests;

/// El archivo de una revisión.
const FILE: &str = "review.json";

/// Una revisión leída del disco.
#[derive(Debug)]
pub struct Loaded {
    /// La revisión. Vacía, si no había nada o si no se entiende.
    pub review: Review,
    /// Había un archivo y no se entiende: está dañado, o es de otra versión. **Hay que decirlo**: los
    /// comentarios que llevara no salen. Se queda como está hasta que se guarde encima, y entonces
    /// se aparta, acabado en `.bak`.
    pub problem: Option<StoreError>,
}

/// La carpeta de una sesión, dentro de la de las revisiones. Ahí va también el almacén de sus fotos.
pub fn session_folder(reviews: &Path, session: SessionId) -> PathBuf {
    reviews.join(session.get().to_string())
}

/// Lee la revisión de esa carpeta. Es para cuando no la tiene nadie, al abrir la app: un lote que se
/// estuviera mandando, o que estuviera pegado, sale como «no se sabe», porque el agente ha muerto con
/// la app.
///
/// Si no se puede leer ahora es un error, y **no hay revisión**: puede haber una buena, y guardar
/// otra encima la perdería. Se vuelve a intentar.
pub fn load(folder: &Path) -> Result<Loaded, StoreError> {
    let (mut review, problem) = match store::load::<Review>(folder, FILE) {
        Ok(review) => (review.unwrap_or_default(), None),
        Err(StoreError::Invalid { path, why }) => {
            let why = without_content(why);
            (Review::default(), Some(StoreError::Invalid { path, why }))
        }
        Err(error) => return Err(error),
    };
    if let Some(open) = &mut review.0.open {
        open.delivery = Delivery::Unsure;
    }
    Ok(Loaded { review, problem })
}

/// Guarda la revisión en esa carpeta. Bloquea, como todo lo de [`store`].
pub fn save(folder: &Path, review: &Review) -> Result<(), StoreError> {
    store::save(folder, FILE, review)
}

/// Lo que le pasa al archivo, sin nada de lo que pone en él.
///
/// Si un dato no es de la clase que toca, `serde` lo repite en su mensaje, y ahí puede ir el texto de
/// un comentario. De esos mensajes, que van entre comillas, solo pasan los de Termigod.
fn without_content(why: String) -> String {
    let Some((place, said)) = why.split_once(": «") else {
        return why;
    };
    // Eso se mira con el archivo leído entero, y no está en ninguna línea.
    if said.starts_with(Saved::WRONG) {
        return format!("«{}»", Saved::WRONG);
    }
    let ours = [TreeId::WRONG, "es de la versión "];
    // Uno que no es JSON lo dice sin repetir nada.
    if why.starts_with("no es JSON") || ours.iter().any(|ours| said.starts_with(ours)) {
        return why;
    }
    format!("{place}: no es lo que tendría que haber ahí")
}
