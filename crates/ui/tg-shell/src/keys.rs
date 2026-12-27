//! Los atajos de los ajustes, como los quiere GPUI.
//!
//! Son los de serie ([`ACTIONS`]) con los del usuario detrás. No se mezclan antes de
//! dárselos: si dos se escriben distinto y son la misma tecla, como Ctrl+Mayús+1 y Ctrl+!
//! en un teclado español, eso solo lo sabe GPUI, y de dos iguales gana el último.

use std::rc::Rc;

use gpui::{
    Action, App, FocusHandle, InvalidKeystrokeError, KeyBinding, KeyBindingContextPredicate,
    KeyContext, KeybindingKeystroke, Keymap, NoAction, OperatingSystem, Unbind, Window,
};
use tg_settings::{Binding, ComboKey, ComboModifiers, KeyCombo, Keybindings};

use crate::actions::{ACTIONS, Entry};

/// El contexto de teclas de la ventana: el de la raíz de [`Shell`](crate::Shell). Es
/// también lo que distingue estos atajos de los de los demás.
pub(crate) const CONTEXT: &str = "Shell";

/// El de la paleta. Dentro va el de su campo.
pub(crate) const PALETTE_CONTEXT: &str = "Palette";

/// El de un campo de texto de GPUI Kit.
const FIELD_CONTEXT: &str = "Input";

/// El del panel de una sesión sin agente.
pub(crate) const ENDED_SESSION_CONTEXT: &str = "EndedSession";

/// Pone los atajos de serie con los de `user` por encima, en lugar de los que hubiera
/// puesto antes esta función. Los de los demás se quedan como están. Devuelve lo que haya
/// que decirle al usuario de los suyos.
///
/// Con [`Binding::Unbound`] la tecla deja de ser un atajo y le llega al terminal. Uno con
/// una acción que no existe es como si no estuviera: el de serie sigue.
///
/// Los que valen van otra vez para el campo de la paleta ([`in_palette`]). Y en una sesión sin
/// agente, Tab y Mayús+Tab no hacen nada: la raíz de GPUI Kit se llevaría el foco a otra
/// parte de la ventana a mitad de lo que se estuviera escribiendo.
pub(crate) fn bind(user: &Keybindings, cx: &mut App) -> Vec<String> {
    let named = |name: &'static str| KeyBindingContextPredicate::Identifier(name.into());
    let window = Rc::new(named(CONTEXT));
    let palette = Rc::new(KeyBindingContextPredicate::Descendant(
        Box::new(named(PALETTE_CONTEXT)),
        Box::new(named(FIELD_CONTEXT)),
    ));
    let ended = Rc::new(named(ENDED_SESSION_CONTEXT));
    let others = cx.key_bindings();
    let mut bindings: Vec<KeyBinding> = (others.borrow().bindings())
        .filter(|binding| {
            let context = binding.predicate();
            let is_ours = |ours| context.as_ref() == Some(ours);
            ![&window, &palette, &ended].into_iter().any(is_ours)
        })
        .cloned()
        .collect();

    let defaults = ACTIONS.iter().filter_map(|entry| {
        // Que todos valen lo mira un test.
        let combo: KeyCombo = entry.keys()?.parse().ok()?;
        Some((combo, (entry.action)()))
    });
    let mut problems = Vec::new();
    let own = user.iter().filter_map(|(combo, binding)| {
        let action: Box<dyn Action> = match binding {
            Binding::Unbound => Box::new(NoAction),
            Binding::Action(name) => {
                let known = ACTIONS.iter().find(|entry| entry.name == name.as_str());
                let Some(entry) = known else {
                    let text = format!("El atajo «{combo}» pide «{name}», que no existe");
                    problems.push(text);
                    return None;
                };
                (entry.action)()
            }
        };
        Some((combo, action))
    });
    let mut ours = Vec::new();
    for (combo, action) in defaults.chain(own).collect::<Vec<_>>() {
        match load(combo, action, &window, cx) {
            Ok(binding) => ours.push((combo, binding)),
            Err(error) => problems.push(format!("El atajo «{combo}» no se puede usar: {error}")),
        }
    }
    let again = in_palette(&ours, &palette, cx);
    bindings.extend(ours.into_iter().map(|(_, binding)| binding));
    bindings.extend(again);
    let still = [("tab", "root::Tab"), ("shift-tab", "root::TabPrev")];
    bindings.extend(still.into_iter().filter_map(|(keys, action)| {
        let (action, context) = (Box::new(Unbind(action.into())), Some(Rc::clone(&ended)));
        // Que valen lo mira un test.
        KeyBinding::load(keys, action, context, false, None, cx).ok()
    }));

    cx.clear_key_bindings();
    cx.bind_keys(bindings);
    problems
}

/// Los de `ours` que valen en la ventana, otra vez, para el campo de la paleta.
///
/// El campo está más adentro que la ventana, y a igual tecla gana lo suyo: Alt+Mayús+← no
/// llevaría al panel de la izquierda, sino que seleccionaría una letra. A la misma altura gana
/// el último que se pone. No van los que atiende la vista de un panel: con el teclado en el
/// campo, copiar y pegar es cosa de él.
fn in_palette(
    ours: &[(KeyCombo, KeyBinding)],
    palette: &Rc<KeyBindingContextPredicate>,
    cx: &App,
) -> Vec<KeyBinding> {
    let keymap = Keymap::new(ours.iter().map(|(_, binding)| binding.clone()).collect());
    let mut window = KeyContext::default();
    window.add(CONTEXT);
    let window = [window];
    let mut again = Vec::new();
    for (combo, binding) in ours {
        let action = binding.action();
        // No vale si el usuario ha quitado la tecla, o se la ha dado a otra acción.
        let (found, _) = keymap.bindings_for_input(binding.keystrokes(), &window);
        let wins = (found.first()).is_some_and(|first| first.action().partial_eq(action));
        let is_it = |entry: &&Entry| (entry.action)().partial_eq(action);
        let by_view = (ACTIONS.iter().find(is_it)).is_none_or(|entry| entry.by_view);
        if !wins || by_view {
            continue;
        }
        // Va detrás de uno que tapa lo del campo. Si no, GPUI haría también eso cuando la
        // acción deja seguir la tecla.
        let pair: [Box<dyn Action>; 2] = [Box::new(NoAction), action.boxed_clone()];
        // No puede fallar: esta tecla ya se ha leído una vez.
        again
            .extend((pair.into_iter()).filter_map(|action| load(*combo, action, palette, cx).ok()));
    }
    again
}

fn load(
    combo: KeyCombo,
    action: Box<dyn Action>,
    context: &Rc<KeyBindingContextPredicate>,
    cx: &App,
) -> Result<KeyBinding, InvalidKeystrokeError> {
    let context = Some(Rc::clone(context));
    KeyBinding::load(&keystroke(combo), action, context, false, None, cx)
}

/// Una combinación, como la escribe GPUI.
fn keystroke(combo: KeyCombo) -> String {
    let ComboModifiers {
        ctrl,
        alt,
        shift,
        super_key,
    } = combo.modifiers();
    let held = [
        ("ctrl-", ctrl),
        ("alt-", alt),
        ("shift-", shift),
        ("cmd-", super_key),
    ];
    let mut text: String = held
        .into_iter()
        .filter_map(|(name, held)| held.then_some(name))
        .collect();
    match combo.key() {
        ComboKey::Char('+') => text.push('+'),
        // Las demás se llaman igual.
        key => text += &key.to_string(),
    }
    text
}

/// El atajo que hace `action` con el foco en `from`, como se lee en este sistema. Es el que
/// vale de verdad, sea de serie, del usuario o de la vista de un panel.
pub(crate) fn shown(
    action: &dyn Action,
    from: &FocusHandle,
    window: &Window,
    cx: &App,
) -> Option<String> {
    let binding = window.highest_precedence_binding_for_action_in(action, from)?;
    let os = cx.platform_info().os;
    let strokes = binding.keystrokes().iter().map(|one| readable(one, os));
    Some(strokes.collect::<Vec<_>>().join(" "))
}

/// El atajo que hace `action` en toda la ventana, lo tenga quien lo tenga el foco, como se lee
/// en este sistema. A diferencia de [`shown`], no hace falta que se haya pintado nada.
pub(crate) fn in_window(action: &dyn Action, cx: &App) -> Option<String> {
    let mut window = KeyContext::default();
    window.add(CONTEXT);
    let window = [window];
    let keymap = cx.key_bindings();
    let keymap = keymap.borrow();
    let mut bindings = keymap.bindings().rev();
    let binding = bindings.find(|binding| {
        let is_it = |one: &KeyBinding| one.action().partial_eq(action);
        let (found, _) = keymap.bindings_for_input(binding.keystrokes(), &window);
        // No vale si el usuario le ha dado la tecla a otra acción, o la ha quitado.
        is_it(binding) && found.first().is_some_and(is_it)
    })?;
    let os = cx.platform_info().os;
    let strokes = binding.keystrokes().iter().map(|one| readable(one, os));
    Some(strokes.collect::<Vec<_>>().join(" "))
}

/// Una tecla, con los nombres de un teclado español. En macOS, los modificadores van con sus
/// signos, sin nada en medio y en el orden de sus menús.
fn readable(stroke: &KeybindingKeystroke, os: OperatingSystem) -> String {
    let held = stroke.modifiers();
    let (names, between) = if matches!(os, OperatingSystem::Mac | OperatingSystem::Ios) {
        (["⌃", "⌥", "⇧", "⌘"], "")
    } else {
        (["Ctrl", "Alt", "Mayús", "Win"], "+")
    };
    let held = [held.control, held.alt, held.shift, held.platform];
    let held = names.into_iter().zip(held).filter(|(_, held)| *held);
    let key = match stroke.key() {
        "left" => "←",
        "up" => "↑",
        "right" => "→",
        "down" => "↓",
        "pageup" => "RePág",
        "pagedown" => "AvPág",
        "home" => "Inicio",
        "end" => "Fin",
        "insert" => "Insertar",
        "delete" => "Supr",
        "backspace" => "Retroceso",
        "enter" => "Intro",
        "escape" => "Esc",
        "space" => "Espacio",
        "tab" => "Tab",
        key => &key.to_uppercase(),
    };
    let mut parts: Vec<_> = held.map(|(name, _)| name).collect();
    parts.push(key);
    parts.join(between)
}

#[cfg(test)]
mod tests;
