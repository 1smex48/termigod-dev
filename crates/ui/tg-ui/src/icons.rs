//! Los iconos que van dentro del programa.

use std::borrow::Cow;

use gpui::{AssetSource, SharedString};
use gpui_kit_assets::{Assets, icon_assets};

// Los que usan nuestras vistas y el kit no incrusta de serie. El catálogo entero no va:
// son 1.830.
icon_assets!(
    Extra,
    [CircleDashed, CircleQuestionMark, MessageCircleQuestionMark]
);

/// Los de los componentes de GPUI Kit y los de nuestras vistas.
pub(crate) struct Icons;

impl AssetSource for Icons {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        match Extra.load(path)? {
            Some(icon) => Ok(Some(icon)),
            None => Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        let mut icons = Assets.list(path)?;
        icons.extend(Extra.list(path)?);
        Ok(icons)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn van_los_del_kit_y_los_nuestros() {
        for path in ["icons/close.svg", "icons/circle-dashed.svg"] {
            let icon = Icons.load(path).unwrap();
            assert!(icon.is_some_and(|svg| svg.starts_with(b"<svg")), "{path}");
        }
        assert!(Icons.load("icons/no-existe.svg").is_err());
    }

    /// Si otra versión del kit incrusta uno de los nuestros, aquí sobra.
    #[test]
    fn ninguno_esta_dos_veces() {
        let kit = Assets.list("icons/").unwrap();
        let ours = Extra.list("icons/").unwrap();
        assert_eq!(ours.len(), 3);
        assert!(ours.iter().all(|icon| !kit.contains(icon)), "{ours:?}");
        let all = Icons.list("icons/").unwrap();
        assert_eq!(all.len(), kit.len() + ours.len());
    }
}
