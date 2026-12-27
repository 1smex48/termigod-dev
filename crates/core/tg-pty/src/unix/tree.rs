//! A quién hay que matar: qué procesos son de un terminal.
//!
//! El programa es el líder de su sesión, y todo lo que se lanza desde él está en
//! ella, en el grupo de procesos que sea, salvo lo que pida una propia con
//! `setsid`. No basta con matar un grupo: un shell interactivo le da uno a cada
//! trabajo.

use std::collections::BTreeSet;

/// Un proceso de la lista del sistema.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Listed {
    pub(super) pid: i32,
    pub(super) parent: i32,
    pub(super) group: i32,
    pub(super) session: i32,
}

#[cfg(any(target_os = "linux", test))]
impl Listed {
    /// Lo lee de `/proc/PID/stat`: el identificador, el nombre del programa
    /// entre paréntesis, el estado, el padre, el grupo, la sesión y más cosas.
    /// El nombre puede llevar cualquier byte, también paréntesis y espacios.
    pub(super) fn from_stat(stat: &[u8]) -> Option<Self> {
        let open = stat.iter().position(|&byte| byte == b'(')?;
        let close = stat.iter().rposition(|&byte| byte == b')')?;
        let number = |text: &str| text.trim().parse().ok();
        let mut fields = str::from_utf8(stat.get(close + 1..)?)
            .ok()?
            .split_ascii_whitespace()
            // El estado.
            .skip(1);
        Some(Self {
            pid: number(str::from_utf8(&stat[..open]).ok()?)?,
            parent: number(fields.next()?)?,
            group: number(fields.next()?)?,
            session: number(fields.next()?)?,
        })
    }
}

/// Si en el grupo `group` queda alguien de la sesión `session`. El número de un
/// grupo en el que ya no queda nadie puede ser el de otro cualquiera.
pub(super) fn has_group(all: &[Listed], group: i32, session: i32) -> bool {
    all.iter()
        .any(|process| process.group == group && process.session == session)
}

/// Los programas de un terminal, según se van encontrando.
pub(super) struct Tree {
    /// Las sesiones que son enteras suyas.
    sessions: BTreeSet<i32>,
    /// Si cuenta también lo que se puso en una sesión propia.
    whole: bool,
    /// Los que ya se han dado.
    given: BTreeSet<i32>,
}

impl Tree {
    /// Los del programa `root`. Con `whole`, también sus descendientes que
    /// pidieron una sesión propia, y los de esa sesión.
    pub(super) fn new(root: i32, whole: bool) -> Self {
        Self {
            sessions: BTreeSet::from([root]),
            whole,
            given: BTreeSet::new(),
        }
    }

    /// Los de `all` que son suyos y no se habían dado todavía.
    ///
    /// A un descendiente se le reconoce por su padre, así que tiene que estar en
    /// la misma lista que él: cuando el padre muere pasa a ser hijo de otro.
    pub(super) fn next(&mut self, all: &[Listed]) -> Vec<i32> {
        let mut found = BTreeSet::new();
        loop {
            let before = found.len();
            for process in all {
                let ours = self.sessions.contains(&process.session)
                    || self.whole && found.contains(&process.parent);
                // El 0 y el 1 son del sistema, y para él significan otra cosa.
                if ours && process.pid > 1 && found.insert(process.pid) && process.session > 1 {
                    self.sessions.insert(process.session);
                }
            }
            if found.len() == before {
                break;
            }
        }
        found
            .into_iter()
            .filter(|pid| self.given.insert(*pid))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listed([pid, parent, group, session]: [i32; 4]) -> Listed {
        Listed {
            pid,
            parent,
            group,
            session,
        }
    }

    #[test]
    fn se_lee_de_proc_con_cualquier_nombre() {
        let expected = Some(listed([4321, 77, 4000, 3999]));
        for name in ["sh", "a b", "x) R 1 2 3 (y", "((", ")", "\n"] {
            let stat = format!("4321 ({name}) S 77 4000 3999 34816 4000 4194560 1 2 3\n");
            assert_eq!(Listed::from_stat(stat.as_bytes()), expected, "{name:?}");
        }
        // El nombre se corta a los 15 bytes, y puede quedar una letra a medias.
        let cut = b"4321 (\xc3) S 77 4000 3999 0 -1 0\n";
        assert_eq!(Listed::from_stat(cut), expected);
        for wrong in ["", "1", "1 (a", "1 (a) S 2 3", "x (a) S 2 3 4", ") 1 ("] {
            assert_eq!(Listed::from_stat(wrong.as_bytes()), None, "{wrong:?}");
        }
    }

    /// Un shell (100) con un trabajo de dos programas (110 y 111), otro (120) y
    /// un hijo de este ya huérfano (121). El 130 pidió su propia sesión, y en
    /// ella hay otro (131) y uno en otro grupo (132) que ya es huérfano. El 140,
    /// hijo del 131, pidió otra más.
    const TERMINAL: [[i32; 4]; 9] = [
        [140, 131, 140, 140],
        [132, 1, 132, 130],
        [131, 130, 130, 130],
        [130, 110, 130, 130],
        [121, 1, 120, 100],
        [120, 100, 120, 100],
        [111, 100, 110, 100],
        [110, 100, 110, 100],
        [100, 50, 100, 100],
    ];

    /// Los que no son de ese terminal: los del sistema, este proceso (50), otro
    /// hijo suyo (51), otro terminal (200) y uno que se quedó huérfano en su
    /// propia sesión (300).
    const OTHERS: [[i32; 4]; 6] = [
        [1, 0, 1, 1],
        [2, 0, 0, 0],
        [50, 1, 50, 50],
        [51, 50, 50, 50],
        [200, 50, 200, 200],
        [300, 1, 300, 300],
    ];

    fn all() -> Vec<Listed> {
        TERMINAL.into_iter().chain(OTHERS).map(listed).collect()
    }

    #[test]
    fn son_suyos_los_de_su_sesion_en_cualquier_grupo() {
        let mut tree = Tree::new(100, false);
        assert_eq!(tree.next(&all()), [100, 110, 111, 120, 121]);
    }

    #[test]
    fn el_arbol_entero_lleva_ademas_lo_que_pidio_su_sesion() {
        let mut tree = Tree::new(100, true);
        let expected = [100, 110, 111, 120, 121, 130, 131, 132, 140];
        assert_eq!(tree.next(&all()), expected);
    }

    #[test]
    fn cada_uno_se_da_una_vez_y_los_que_nacen_despues_tambien() {
        let mut tree = Tree::new(100, true);
        tree.next(&all());
        assert_eq!(tree.next(&all()), [0; 0]);
        // Ya no queda más que el líder, y han nacido uno en cada sesión, los
        // dos con otro padre.
        let left = [
            [100, 50, 100, 100],
            [150, 1, 120, 100],
            [151, 1, 132, 130],
            [152, 1, 152, 152],
        ];
        let left: Vec<_> = left.into_iter().chain(OTHERS).map(listed).collect();
        assert_eq!(tree.next(&left), [150, 151]);
    }

    /// El terminal se acuerda del grupo que estuvo en primer plano aunque ya no
    /// quede nadie en él.
    #[test]
    fn un_grupo_es_suyo_si_queda_alguien_de_su_sesion() {
        assert!(has_group(&all(), 110, 100));
        // El líder del grupo ya no está, pero queda otro.
        let left = [[111, 100, 110, 100], [130, 1, 130, 130]].map(listed);
        assert!(has_group(&left, 110, 100));
        // El 130 pidió su sesión, y del 115 no queda nadie.
        assert!(!has_group(&all(), 130, 100));
        assert!(!has_group(&all(), 115, 100));
        // Ese número es ya de otro terminal.
        assert!(!has_group(&all(), 200, 100));
    }

    /// Dentro de un contenedor hay procesos cuya sesión o cuyo padre están
    /// fuera, y el sistema dice 0.
    #[test]
    fn el_0_y_el_1_no_son_de_nadie() {
        let mut tree = Tree::new(100, true);
        let all = [
            [100, 50, 100, 100],
            [101, 100, 0, 0],
            [102, 0, 0, 0],
            [1, 100, 1, 1],
            [0, 100, 0, 100],
        ];
        assert_eq!(tree.next(&all.map(listed)), [100, 101]);
    }
}
