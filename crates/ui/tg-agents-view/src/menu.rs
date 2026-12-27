//! El menú de una fila: lo que se le puede hacer ahora.
//!
//! El dibujo y las flechas son de GPUI Kit. Se abre a mano, y no con su `context_menu`: ese,
//! con el teclado, sale al pie de la lista entera, y el foco lo devuelve siempre a donde
//! estaba. Aquí depende de con qué se haya cerrado (`AgentsView::give_back_focus`).

use gpui::{
    AnyElement, App, Context, DismissEvent, Entity, FocusHandle, Focusable as _, IntoElement as _,
    ParentElement as _, Pixels, Point, Subscription, WeakEntity, Window, anchored, deferred,
};
use gpui_component::menu::{PopupMenu, PopupMenuItem};
use tg_core::session::Sessions;
use tg_types::SessionId;
use tg_ui::{names, sizes};

use crate::AgentsView;
use crate::ask::{Act, REMOVE_FOLDER};
use crate::rows::{Row, RowId};

/// El menú abierto.
pub(crate) struct Menu {
    /// De qué fila es.
    pub(crate) row: RowId,
    pub(crate) view: Entity<PopupMenu>,
    /// El suyo. Se guarda porque mientras hace lo que se ha elegido no se le puede preguntar.
    focus: FocusHandle,
    pub(crate) at: Point<Pixels>,
    _subscriptions: [Subscription; 2],
}

impl Menu {
    /// Abre el de `row` en `at`, y le da el foco.
    pub(crate) fn open(
        row: &Row,
        photo: &Sessions,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<AgentsView>,
    ) -> Self {
        let id = row.id();
        let bar = cx.weak_entity();
        let view = PopupMenu::build(window, cx, |menu, _, _| match row {
            Row::Session(session) => {
                let can = photo.get(session.id).map(|info| info.can);
                let menu = menu.accessibility_label(label(&session.name));
                Act::of(can.unwrap_or_default()).fold(menu, |menu, act| {
                    // Lo que la aparta va separado de lo que la pone en marcha o la para.
                    let menu = if act == Act::Archive {
                        menu.separator()
                    } else {
                        menu
                    };
                    menu.item(session_item(act, session.id, bar.clone()))
                })
            }
            Row::Folder(folder) => menu
                .accessibility_label(label(&folder.name))
                .item(folder_item(id.clone(), bar.clone())),
            Row::Project { .. } | Row::Fold { .. } => menu,
        });
        let focus = view.focus_handle(cx);
        focus.focus(window, cx);
        let subscriptions = [
            cx.subscribe_in(&view, window, |view, _, _: &DismissEvent, window, cx| {
                view.on_menu_closed(window, cx);
            }),
            // Si el foco se va a otro sitio sin cerrarlo, como a la paleta, se quedaría encima.
            cx.on_focus_out(&focus, window, |view, _, window, cx| {
                view.on_menu_closed(window, cx);
            }),
        ];
        Self {
            row: id,
            view,
            focus,
            at,
            _subscriptions: subscriptions,
        }
    }

    pub(crate) fn has_focus(&self, window: &Window, cx: &App) -> bool {
        self.focus.contains_focused(window, cx)
    }

    /// Encima de todo, y sin salirse de la ventana.
    pub(crate) fn render(&self) -> AnyElement {
        let menu = anchored()
            .position(self.at)
            .snap_to_window_with_margin(sizes::SPACES[1])
            .child(self.view.clone());
        deferred(menu).with_priority(1).into_any_element()
    }
}

/// Cómo se llama el menú de algo para quien lo oye.
fn label(name: &str) -> String {
    format!("Acciones de {}", names::quoted(name))
}

fn session_item(act: Act, session: SessionId, bar: WeakEntity<AgentsView>) -> PopupMenuItem {
    PopupMenuItem::new(act.label()).on_click(move |_, window, cx| {
        // Si la barra ya no está, no hay nada que hacer.
        _ = bar.update(cx, |view, cx| view.act(act, session, window, cx));
    })
}

fn folder_item(row: RowId, bar: WeakEntity<AgentsView>) -> PopupMenuItem {
    PopupMenuItem::new(REMOVE_FOLDER).on_click(move |_, window, cx| {
        _ = bar.update(cx, |view, cx| view.remove_folder(&row, window, cx));
    })
}
