//! Tests de la familia de disposiciones: construcción, ida y vuelta por JSON,
//! el formato fijado, lo que se rechaza por las dos vías (constructor y
//! deserialización) y la entrada hostil.

use std::collections::BTreeMap;

use super::*;
use crate::{PanelId, SessionId};

// ---------------------------------------------------------------------------
// Utilidades
// ---------------------------------------------------------------------------

fn id(raw: u64) -> PanelId {
    PanelId::new(raw)
}

fn terminal(raw: u64) -> PanelSpec {
    PanelSpec::new(id(raw), PanelKind::Terminal)
}

/// Un panel con esa sesión.
fn session(raw: u64, session: u64) -> PanelSpec {
    PanelSpec::new(id(raw), PanelKind::Session(SessionId::new(session)))
}

/// El panel de la revisión de esa sesión.
fn review(raw: u64, session: u64) -> PanelSpec {
    PanelSpec::new(id(raw), PanelKind::Review(SessionId::new(session)))
}

/// Un grupo con un solo panel de terminal.
fn leaf(raw: u64) -> LayoutNode {
    LayoutNode::panel(id(raw), PanelKind::Terminal)
}

fn path(indices: &[usize]) -> LayoutPath {
    LayoutPath::from(indices.to_vec())
}

/// El JSON de una disposición de la versión actual con esa raíz, sin validar.
fn spec_json(root: &LayoutNode) -> String {
    format!(
        r#"{{"version":{},"root":{}}}"#,
        LayoutSpec::FORMAT_VERSION,
        serde_json::to_string(root).unwrap()
    )
}

fn parse(json: &str) -> Result<LayoutSpec, serde_json::Error> {
    serde_json::from_str(json)
}

/// Un árbol con exactamente `levels` niveles: cada división lleva a la
/// izquierda la división siguiente y a la derecha un panel, alternando el eje.
/// El nodo del último nivel está en la ruta `[0, 0, ...]`.
fn chain(levels: usize) -> LayoutNode {
    let mut next_id = 0;
    let mut node = leaf(next_id);
    for level in 1..levels {
        next_id += 1;
        let axis = if level % 2 == 0 {
            Axis::Horizontal
        } else {
            Axis::Vertical
        };
        node = LayoutNode::split(axis, [(1, node), (1, leaf(next_id))]);
    }
    node
}

/// Una disposición que usa todo lo que el formato sabe decir: los dos ejes,
/// pesos distintos, un grupo con dos pestañas y la segunda activa, y los cinco
/// tipos de panel, con una sesión y su revisión.
fn sample() -> LayoutSpec {
    let agents = PanelSpec::new(id(3), PanelKind::Agents);
    LayoutSpec::new(LayoutNode::split(
        Axis::Horizontal,
        [
            (
                1,
                LayoutNode::tabs(0, [agents, session(5, 7), review(6, 7)]),
            ),
            (
                3,
                LayoutNode::split(
                    Axis::Vertical,
                    [
                        (2, LayoutNode::tabs(1, [terminal(1), terminal(4)])),
                        (1, LayoutNode::panel(id(2), PanelKind::Editor)),
                    ],
                ),
            ),
        ],
    ))
    .unwrap()
}

/// El texto exacto de [`sample`] en el formato 3. Si este texto tiene que
/// cambiar, ha cambiado el formato: sube `LayoutSpec::FORMAT_VERSION`, sigue
/// leyendo lo que ya hay guardado y deja aquí un texto del formato anterior, como
/// los de [`FACTORY_V2`].
const SAMPLE_JSON: &str = concat!(
    r#"{"version":3,"root":{"split":{"axis":"horizontal","children":["#,
    r#"{"weight":1,"node":{"tabs":{"active":0,"panels":["#,
    r#"{"id":3,"kind":"agents"},{"id":5,"kind":{"session":7}},"#,
    r#"{"id":6,"kind":{"review":7}}]}}},"#,
    r#"{"weight":3,"node":{"split":{"axis":"vertical","children":["#,
    r#"{"weight":2,"node":{"tabs":{"active":1,"panels":["#,
    r#"{"id":1,"kind":"terminal"},{"id":4,"kind":"terminal"}]}}},"#,
    r#"{"weight":1,"node":{"tabs":{"active":0,"panels":[{"id":2,"kind":"editor"}]}}}"#,
    r#"]}}}"#,
    r#"]}}}"#,
);

/// [`SAMPLE_JSON`] con un solo trozo cambiado. Falla si el trozo no está, para
/// que un caso de la tabla no pase por una errata en vez de por lo que prueba.
fn sample_with(from: &str, to: &str) -> String {
    assert!(
        SAMPLE_JSON.contains(from),
        "el JSON de muestra no lleva {from}"
    );
    SAMPLE_JSON.replacen(from, to, 1)
}

/// La parte de la ventana que ocupa cada grupo de pestañas, con el tipo de su
/// panel activo.
fn shares(spec: &LayoutSpec) -> Vec<(PanelKind, f64)> {
    fn walk(node: &LayoutNode, share: f64, out: &mut Vec<(PanelKind, f64)>) {
        match node {
            LayoutNode::Split(split) => {
                let total = split.total_weight() as f64;
                for child in &split.children {
                    walk(&child.node, share * f64::from(child.weight) / total, out);
                }
            }
            LayoutNode::Tabs(tabs) => out.push((tabs.panels[tabs.active].kind, share)),
        }
    }
    let mut out = Vec::new();
    walk(spec.root(), 1.0, &mut out);
    out
}

// ---------------------------------------------------------------------------
// Construcción
// ---------------------------------------------------------------------------

#[test]
fn los_constructores_de_nodos_montan_lo_que_dicen() {
    assert_eq!(
        LayoutNode::panel(id(7), PanelKind::Editor),
        LayoutNode::Tabs(TabGroup {
            active: 0,
            panels: vec![PanelSpec {
                id: id(7),
                kind: PanelKind::Editor
            }],
        })
    );
    assert_eq!(
        LayoutNode::tabs(1, [terminal(1), terminal(2)]),
        LayoutNode::Tabs(TabGroup {
            active: 1,
            panels: vec![terminal(1), terminal(2)],
        })
    );
    assert_eq!(
        LayoutNode::split(Axis::Vertical, [(2, leaf(1)), (5, leaf(2))]),
        LayoutNode::Split(Split {
            axis: Axis::Vertical,
            children: vec![
                SplitChild {
                    weight: 2,
                    node: leaf(1)
                },
                SplitChild {
                    weight: 5,
                    node: leaf(2)
                },
            ],
        })
    );
}

#[test]
fn una_disposicion_valida_se_construye_y_devuelve_su_arbol() {
    let root = LayoutNode::split(Axis::Horizontal, [(1, leaf(1)), (2, leaf(2))]);
    let spec = LayoutSpec::new(root.clone()).unwrap();
    assert_eq!(spec.root(), &root);
    assert_eq!(spec.into_root(), root);
}

#[test]
fn un_solo_grupo_de_pestanas_ya_es_una_disposicion() {
    LayoutSpec::new(leaf(1)).unwrap();
    LayoutSpec::new(LayoutNode::tabs(2, [terminal(1), terminal(2), terminal(3)])).unwrap();
}

#[test]
fn dos_divisiones_anidadas_valen_si_cambian_de_eje() {
    let inner = LayoutNode::split(Axis::Vertical, [(1, leaf(1)), (1, leaf(2))]);
    LayoutSpec::new(LayoutNode::split(
        Axis::Horizontal,
        [(1, inner), (1, leaf(3))],
    ))
    .unwrap();
}

#[test]
fn panels_recorre_los_paneles_en_el_orden_del_arbol() {
    let spec = sample();
    let found: Vec<(u64, PanelKind)> = spec.panels().map(|p| (p.id.get(), p.kind)).collect();
    assert_eq!(
        found,
        [
            (3, PanelKind::Agents),
            (5, PanelKind::Session(SessionId::new(7))),
            (6, PanelKind::Review(SessionId::new(7))),
            (1, PanelKind::Terminal),
            (4, PanelKind::Terminal),
            (2, PanelKind::Editor),
        ]
    );
}

#[test]
fn el_peso_total_de_una_division_suma_los_de_sus_hijos_sin_desbordar() {
    let child = |weight, raw| SplitChild {
        weight,
        node: leaf(raw),
    };
    let split = Split {
        axis: Axis::Horizontal,
        children: vec![child(u16::MAX, 1), child(u16::MAX, 2), child(1, 3)],
    };
    assert_eq!(split.total_weight(), 2 * 65_535 + 1);
    let empty = Split {
        axis: Axis::Horizontal,
        children: Vec::new(),
    };
    assert_eq!(empty.total_weight(), 0);
}

#[test]
fn la_version_y_los_topes_son_los_documentados() {
    assert_eq!(LayoutSpec::FORMAT_VERSION, 3);
    assert_eq!(LayoutSpec::OLDEST_VERSION, 1);
    assert_eq!(LayoutSpec::MAX_DEPTH, 16);
    assert_eq!(LayoutSpec::MAX_PANELS, 1024);
}

#[test]
fn admite_justo_el_tope_de_niveles_por_las_dos_vias() {
    let root = chain(LayoutSpec::MAX_DEPTH);
    let spec = LayoutSpec::new(root.clone()).unwrap();
    assert_eq!(parse(&spec_json(&root)).unwrap(), spec);
}

#[test]
fn admite_justo_el_tope_de_paneles_por_las_dos_vias() {
    let root = LayoutNode::tabs(0, (0..1024).map(terminal));
    let spec = LayoutSpec::new(root.clone()).unwrap();
    assert_eq!(spec.panels().count(), LayoutSpec::MAX_PANELS);
    assert_eq!(parse(&spec_json(&root)).unwrap(), spec);
}

#[test]
fn una_ruta_se_muestra_como_se_llega_a_ella_en_el_json() {
    assert_eq!(LayoutPath::root().to_string(), "root");
    assert!(LayoutPath::root().indices().is_empty());
    let nested = path(&[1, 0]);
    assert_eq!(nested.indices(), [1, 0]);
    assert_eq!(
        nested.to_string(),
        "root.split.children[1].node.split.children[0].node"
    );
}

// ---------------------------------------------------------------------------
// Ida y vuelta por JSON y formato fijado
// ---------------------------------------------------------------------------

#[test]
fn el_formato_3_es_exactamente_este_texto() {
    assert_eq!(serde_json::to_string(&sample()).unwrap(), SAMPLE_JSON);
    assert_eq!(parse(SAMPLE_JSON).unwrap(), sample());
}

#[test]
fn una_disposicion_va_y_vuelve_por_json() {
    let spec = sample();
    let json = serde_json::to_string_pretty(&spec).unwrap();
    assert_eq!(parse(&json).unwrap(), spec);
}

#[test]
fn las_tres_de_fabrica_van_y_vuelven_por_json() {
    for surface in Surface::ALL {
        let spec = preset(surface);
        let json = serde_json::to_string(&spec).unwrap();
        assert_eq!(parse(&json).unwrap(), spec, "{surface:?}");
    }
}

#[test]
fn las_superficies_se_escriben_con_su_nombre_con_guiones() {
    for (surface, json) in [
        (Surface::TerminalFirst, r#""terminal-first""#),
        (Surface::EditorFirst, r#""editor-first""#),
        (Surface::AgentsFirst, r#""agents-first""#),
    ] {
        assert_eq!(serde_json::to_string(&surface).unwrap(), json);
        assert_eq!(serde_json::from_str::<Surface>(json).unwrap(), surface);
    }
    for json in [
        r#""TerminalFirst""#,
        r#""terminal_first""#,
        r#""browser-first""#,
        "0",
        "null",
    ] {
        assert!(
            serde_json::from_str::<Surface>(json).is_err(),
            "se aceptó {json}"
        );
    }
}

#[test]
fn los_ejes_y_los_tipos_de_panel_se_escriben_en_minusculas() {
    for (axis, json) in [
        (Axis::Horizontal, r#""horizontal""#),
        (Axis::Vertical, r#""vertical""#),
    ] {
        assert_eq!(serde_json::to_string(&axis).unwrap(), json);
        assert_eq!(serde_json::from_str::<Axis>(json).unwrap(), axis);
    }
    for (kind, json) in [
        (PanelKind::Terminal, r#""terminal""#),
        (PanelKind::Editor, r#""editor""#),
        (PanelKind::Agents, r#""agents""#),
        (PanelKind::Session(SessionId::new(7)), r#"{"session":7}"#),
        (
            PanelKind::Session(SessionId::new(u64::MAX)),
            r#"{"session":18446744073709551615}"#,
        ),
        (PanelKind::Review(SessionId::new(7)), r#"{"review":7}"#),
        (
            PanelKind::Review(SessionId::new(u64::MAX)),
            r#"{"review":18446744073709551615}"#,
        ),
    ] {
        assert_eq!(serde_json::to_string(&kind).unwrap(), json);
        assert_eq!(serde_json::from_str::<PanelKind>(json).unwrap(), kind);
    }
}

#[test]
fn las_tres_disposiciones_caben_en_un_mapa_por_superficie_y_vuelven() {
    let saved: BTreeMap<Surface, LayoutSpec> = Surface::ALL
        .into_iter()
        .map(|surface| (surface, preset(surface)))
        .collect();
    let json = serde_json::to_string(&saved).unwrap();
    assert!(
        json.starts_with(r#"{"terminal-first":{"version":3,"root":"#),
        "{json}"
    );
    let back: BTreeMap<Surface, LayoutSpec> = serde_json::from_str(&json).unwrap();
    assert_eq!(back, saved);
}

#[test]
fn una_mal_formada_dentro_de_un_mapa_hace_fallar_el_mapa_con_el_mensaje_de_la_regla() {
    // Quien guarde las tres juntas las leerá así. Una sola mal formada basta
    // para que no se lea ninguna, y el mensaje empieza por el de la regla;
    // detrás, el lector pone la línea y la columna.
    let good = serde_json::to_string(&preset(Surface::TerminalFirst)).unwrap();
    let bad = sample_with(r#""active":1"#, r#""active":2"#);
    let json = format!(r#"{{"terminal-first":{good},"editor-first":{bad}}}"#);
    let message = serde_json::from_str::<BTreeMap<Surface, LayoutSpec>>(&json)
        .unwrap_err()
        .to_string();
    let expected = LayoutError::ActiveOutOfRange {
        at: path(&[1, 0]),
        active: 2,
        panels: 2,
    }
    .to_string();
    assert!(
        message.starts_with(&expected),
        "dio «{message}» y se esperaba «{expected}»"
    );
    assert!(message.contains(" at line 1 column "), "{message}");
}

#[test]
fn un_nodo_suelto_se_lee_sin_validar_pero_una_disposicion_no() {
    // `LayoutNode` es la pieza con la que se monta el árbol: se puede leer
    // una mal formada. Lo que no se puede es sacar de ella un `LayoutSpec`.
    let json = r#"{"tabs":{"active":5,"panels":[]}}"#;
    let node: LayoutNode = serde_json::from_str(json).unwrap();
    assert_eq!(node, LayoutNode::tabs(5, []));
    assert!(LayoutSpec::new(node).is_err());
    assert!(parse(&format!(r#"{{"version":3,"root":{json}}}"#)).is_err());
}

// ---------------------------------------------------------------------------
// Lo que ya hay guardado en los formatos 1 y 2
// ---------------------------------------------------------------------------

/// Las tres de fábrica del hito 1, en el formato 1.
///
/// Es lo que tiene en el disco quien usó la app antes de que hubiera sesiones.
/// Están escritas a mano y **no se cambian**, tampoco si cambian las de fábrica:
/// por eso no se comparan con las de [`preset`], sino con un árbol montado aquí.
const FACTORY_V1: [&str; 3] = [
    concat!(
        r#"{"version":1,"root":{"split":{"axis":"horizontal","children":["#,
        r#"{"weight":18,"node":{"tabs":{"active":0,"panels":[{"id":3,"kind":"agents"}]}}},"#,
        r#"{"weight":52,"node":{"tabs":{"active":0,"panels":[{"id":1,"kind":"terminal"}]}}},"#,
        r#"{"weight":30,"node":{"tabs":{"active":0,"panels":[{"id":2,"kind":"editor"}]}}}"#,
        r#"]}}}"#,
    ),
    concat!(
        r#"{"version":1,"root":{"split":{"axis":"horizontal","children":["#,
        r#"{"weight":18,"node":{"tabs":{"active":0,"panels":[{"id":3,"kind":"agents"}]}}},"#,
        r#"{"weight":82,"node":{"split":{"axis":"vertical","children":["#,
        r#"{"weight":68,"node":{"tabs":{"active":0,"panels":[{"id":2,"kind":"editor"}]}}},"#,
        r#"{"weight":32,"node":{"tabs":{"active":0,"panels":[{"id":1,"kind":"terminal"}]}}}"#,
        r#"]}}}"#,
        r#"]}}}"#,
    ),
    concat!(
        r#"{"version":1,"root":{"split":{"axis":"horizontal","children":["#,
        r#"{"weight":55,"node":{"tabs":{"active":0,"panels":[{"id":3,"kind":"agents"}]}}},"#,
        r#"{"weight":45,"node":{"split":{"axis":"vertical","children":["#,
        r#"{"weight":50,"node":{"tabs":{"active":0,"panels":[{"id":1,"kind":"terminal"}]}}},"#,
        r#"{"weight":50,"node":{"tabs":{"active":0,"panels":[{"id":2,"kind":"editor"}]}}}"#,
        r#"]}}}"#,
        r#"]}}}"#,
    ),
];

/// Una del formato 1 que ya ha movido el usuario, como la deja la app en su
/// archivo: sin la zona de los agentes, con terminales nuevos y con los pesos que
/// salen de arrastrar un borde. Tampoco se cambia.
const MOVED_V1: &str = r#"{
  "version": 1,
  "root": {
    "split": {
      "axis": "horizontal",
      "children": [
        {
          "weight": 6213,
          "node": {
            "tabs": {
              "active": 1,
              "panels": [
                {
                  "id": 1,
                  "kind": "terminal"
                },
                {
                  "id": 12,
                  "kind": "terminal"
                },
                {
                  "id": 4,
                  "kind": "terminal"
                }
              ]
            }
          }
        },
        {
          "weight": 3787,
          "node": {
            "split": {
              "axis": "vertical",
              "children": [
                {
                  "weight": 1,
                  "node": {
                    "tabs": {
                      "active": 0,
                      "panels": [
                        {
                          "id": 2,
                          "kind": "editor"
                        }
                      ]
                    }
                  }
                },
                {
                  "weight": 9999,
                  "node": {
                    "tabs": {
                      "active": 0,
                      "panels": [
                        {
                          "id": 9,
                          "kind": "terminal"
                        }
                      ]
                    }
                  }
                }
              ]
            }
          }
        }
      ]
    }
  }
}
"#;

/// Las tres de fábrica del hito 2, en el formato 2. Tampoco se cambian: son las que
/// tiene en el disco quien usó la app antes de que hubiera revisiones, sean las de
/// [`preset`] las que sean.
const FACTORY_V2: [&str; 3] = [
    concat!(
        r#"{"version":2,"root":{"split":{"axis":"horizontal","children":["#,
        r#"{"weight":260,"node":{"tabs":{"active":0,"panels":[{"id":3,"kind":"agents"}]}}},"#,
        r#"{"weight":1020,"node":{"tabs":{"active":0,"panels":[{"id":1,"kind":"terminal"}]}}}"#,
        r#"]}}}"#,
    ),
    concat!(
        r#"{"version":2,"root":{"split":{"axis":"horizontal","children":["#,
        r#"{"weight":260,"node":{"tabs":{"active":0,"panels":[{"id":3,"kind":"agents"}]}}},"#,
        r#"{"weight":1020,"node":{"split":{"axis":"vertical","children":["#,
        r#"{"weight":68,"node":{"tabs":{"active":0,"panels":[{"id":2,"kind":"editor"}]}}},"#,
        r#"{"weight":32,"node":{"tabs":{"active":0,"panels":[{"id":1,"kind":"terminal"}]}}}"#,
        r#"]}}}"#,
        r#"]}}}"#,
    ),
    concat!(
        r#"{"version":2,"root":{"split":{"axis":"horizontal","children":["#,
        r#"{"weight":55,"node":{"tabs":{"active":0,"panels":[{"id":3,"kind":"agents"}]}}},"#,
        r#"{"weight":45,"node":{"tabs":{"active":0,"panels":[{"id":1,"kind":"terminal"}]}}}"#,
        r#"]}}}"#,
    ),
];

/// Una del formato 2 movida por el usuario, como la deja la app en su archivo: con
/// dos sesiones, una en pestañas con un terminal y otra debajo. El número de la
/// primera cambiaría si se leyera con decimales. Tampoco se cambia.
const MOVED_V2: &str = r#"{
  "version": 2,
  "root": {
    "split": {
      "axis": "horizontal",
      "children": [
        {
          "weight": 2031,
          "node": {
            "tabs": {
              "active": 0,
              "panels": [
                {
                  "id": 3,
                  "kind": "agents"
                }
              ]
            }
          }
        },
        {
          "weight": 7969,
          "node": {
            "split": {
              "axis": "vertical",
              "children": [
                {
                  "weight": 6000,
                  "node": {
                    "tabs": {
                      "active": 1,
                      "panels": [
                        {
                          "id": 1,
                          "kind": "terminal"
                        },
                        {
                          "id": 5,
                          "kind": {
                            "session": 9007199254740993
                          }
                        }
                      ]
                    }
                  }
                },
                {
                  "weight": 4000,
                  "node": {
                    "tabs": {
                      "active": 0,
                      "panels": [
                        {
                          "id": 8,
                          "kind": {
                            "session": 12
                          }
                        }
                      ]
                    }
                  }
                }
              ]
            }
          }
        }
      ]
    }
  }
}
"#;

/// Ese texto, guardado por una versión anterior, es la disposición de `root`, y al
/// guardarla otra vez solo cambia el número de la versión.
#[track_caller]
fn assert_stored(text: &str, root: LayoutNode) {
    let spec = parse(text).unwrap();
    assert_eq!(spec, LayoutSpec::new(root).unwrap(), "{text}");
    let mut expected: serde_json::Value = serde_json::from_str(text).unwrap();
    assert_ne!(expected["version"], LayoutSpec::FORMAT_VERSION, "{text}");
    expected["version"] = LayoutSpec::FORMAT_VERSION.into();
    assert_eq!(serde_json::to_value(&spec).unwrap(), expected, "{text}");
}

#[test]
fn lo_guardado_en_el_formato_2_se_lee_y_no_cambia_nada_de_sitio() {
    let editor = || LayoutNode::panel(id(2), PanelKind::Editor);
    let agents = || LayoutNode::panel(id(3), PanelKind::Agents);
    let beside = |children: [(u16, LayoutNode); 2]| LayoutNode::split(Axis::Horizontal, children);
    let stacked = |children: [(u16, LayoutNode); 2]| LayoutNode::split(Axis::Vertical, children);
    let [terminal_first, editor_first, agents_first] = FACTORY_V2;
    assert_stored(terminal_first, beside([(260, agents()), (1020, leaf(1))]));
    let right = stacked([(68, editor()), (32, leaf(1))]);
    assert_stored(editor_first, beside([(260, agents()), (1020, right)]));
    assert_stored(agents_first, beside([(55, agents()), (45, leaf(1))]));
    let above = LayoutNode::tabs(1, [terminal(1), session(5, 9_007_199_254_740_993)]);
    let below = LayoutNode::tabs(0, [session(8, 12)]);
    let right = stacked([(6000, above), (4000, below)]);
    assert_stored(MOVED_V2, beside([(2031, agents()), (7969, right)]));
}

/// Cada versión solo añade algo a la de antes: lo que ya se podía escribir dice lo
/// mismo con cualquiera de sus números.
#[test]
fn las_de_fabrica_dan_lo_mismo_escritas_en_cualquier_version() {
    let versions = LayoutSpec::OLDEST_VERSION..=LayoutSpec::FORMAT_VERSION;
    for (texts, own) in [(FACTORY_V1, 1), (FACTORY_V2, 2)] {
        for text in texts {
            let spec = parse(text).unwrap();
            let own = format!(r#""version":{own}"#);
            assert!(text.contains(&own), "{text}");
            for version in versions.clone() {
                let same = text.replacen(&own, &format!(r#""version":{version}"#), 1);
                assert_eq!(parse(&same).unwrap(), spec, "{same}");
            }
        }
    }
}

#[test]
fn lo_guardado_en_el_formato_1_se_lee_y_no_cambia_nada_de_sitio() {
    let editor = || LayoutNode::panel(id(2), PanelKind::Editor);
    let agents = || LayoutNode::panel(id(3), PanelKind::Agents);
    let beside = |children: Vec<(u16, LayoutNode)>| LayoutNode::split(Axis::Horizontal, children);
    let stacked = |children: Vec<(u16, LayoutNode)>| LayoutNode::split(Axis::Vertical, children);
    let [terminal_first, editor_first, agents_first] = FACTORY_V1;
    for (text, root) in [
        (
            terminal_first,
            beside(vec![(18, agents()), (52, leaf(1)), (30, editor())]),
        ),
        (
            editor_first,
            beside(vec![
                (18, agents()),
                (82, stacked(vec![(68, editor()), (32, leaf(1))])),
            ]),
        ),
        (
            agents_first,
            beside(vec![
                (55, agents()),
                (45, stacked(vec![(50, leaf(1)), (50, editor())])),
            ]),
        ),
        (
            MOVED_V1,
            beside(vec![
                (
                    6213,
                    LayoutNode::tabs(1, [terminal(1), terminal(12), terminal(4)]),
                ),
                (3787, stacked(vec![(1, editor()), (9999, leaf(9))])),
            ]),
        ),
    ] {
        assert_stored(text, root);
    }
}

#[test]
fn las_reglas_valen_igual_en_el_formato_1() {
    let repeated = MOVED_V1.replacen(r#""id": 9"#, r#""id": 12"#, 1);
    let expected = LayoutError::DuplicatePanelId {
        id: id(12),
        first: path(&[0]),
        second: path(&[1, 1]),
    };
    let message = parse(&repeated).unwrap_err().to_string();
    assert_eq!(message, expected.to_string());
    let extra = MOVED_V1.replacen(r#""id": 9"#, r#""id": 9, "title": "pwsh""#, 1);
    let message = parse(&extra).unwrap_err().to_string();
    assert!(message.contains("unknown field `title`"), "{message}");
}

// ---------------------------------------------------------------------------
// Los paneles de una sesión y los de su revisión
// ---------------------------------------------------------------------------

#[test]
fn un_panel_de_sesion_se_lee_sin_mirar_si_la_sesion_existe_ni_si_se_repite() {
    // Una disposición dura más que sus sesiones, y aquí no se sabe cuáles hay. Dos
    // paneles con la misma tampoco son motivo para perder la disposición entera:
    // qué se pinta en cada uno es de quien la aplica.
    let root = LayoutNode::split(
        Axis::Horizontal,
        [
            (
                1,
                LayoutNode::tabs(1, [session(1, 7), session(2, u64::MAX)]),
            ),
            (1, LayoutNode::tabs(0, [session(3, 7)])),
        ],
    );
    let spec = LayoutSpec::new(root.clone()).unwrap();
    assert_eq!(parse(&spec_json(&root)).unwrap(), spec);
    // El número de la sesión es suyo: no choca con el de ningún panel.
    LayoutSpec::new(LayoutNode::tabs(0, [session(7, 7), terminal(8)])).unwrap();
}

#[test]
fn un_panel_de_revision_se_lee_sin_mirar_su_sesion() {
    // Junto a su sesión, sin ella, de una que no existe o repetido: nada de eso es
    // motivo para perder la disposición entera.
    let root = LayoutNode::split(
        Axis::Horizontal,
        [
            (1, LayoutNode::tabs(1, [session(1, 7), review(2, 7)])),
            (
                1,
                LayoutNode::tabs(2, [review(3, 7), review(4, 0), review(5, u64::MAX)]),
            ),
        ],
    );
    let spec = LayoutSpec::new(root.clone()).unwrap();
    assert_eq!(parse(&spec_json(&root)).unwrap(), spec);
    // Y sin ningún panel de otra cosa.
    LayoutSpec::new(LayoutNode::tabs(0, [review(7, 7)])).unwrap();
}

#[test]
fn en_un_texto_de_una_version_anterior_se_admiten_los_paneles_que_trajo_otra() {
    // Ninguna app lo ha escrito, pero quien lo ponga a mano no pierde nada: se
    // entiende entero, y al guardarlo ya va con la última.
    for version in LayoutSpec::OLDEST_VERSION..LayoutSpec::FORMAT_VERSION {
        let json = sample_with(r#""version":3"#, &format!(r#""version":{version}"#));
        let spec = parse(&json).unwrap();
        assert_eq!(serde_json::to_string(&spec).unwrap(), SAMPLE_JSON);
    }
}

// ---------------------------------------------------------------------------
// Disposiciones mal formadas: la misma tabla por las dos vías
// ---------------------------------------------------------------------------

struct Malformed {
    name: &'static str,
    root: LayoutNode,
    expected: LayoutError,
}

fn malformed_cases() -> Vec<Malformed> {
    let split = |axis, children: Vec<(u16, LayoutNode)>| LayoutNode::split(axis, children);
    vec![
        Malformed {
            name: "división sin hijos",
            root: split(Axis::Horizontal, vec![]),
            expected: LayoutError::SplitTooFewChildren {
                at: path(&[]),
                found: 0,
            },
        },
        Malformed {
            name: "división con un solo hijo",
            root: split(Axis::Vertical, vec![(1, leaf(1))]),
            expected: LayoutError::SplitTooFewChildren {
                at: path(&[]),
                found: 1,
            },
        },
        Malformed {
            name: "división anidada sin hijos",
            root: split(
                Axis::Horizontal,
                vec![(1, leaf(1)), (1, split(Axis::Vertical, vec![]))],
            ),
            expected: LayoutError::SplitTooFewChildren {
                at: path(&[1]),
                found: 0,
            },
        },
        Malformed {
            name: "peso cero",
            root: split(Axis::Horizontal, vec![(1, leaf(1)), (0, leaf(2))]),
            expected: LayoutError::ZeroWeight {
                at: path(&[]),
                child: 1,
            },
        },
        Malformed {
            name: "peso cero en una división anidada",
            root: split(
                Axis::Horizontal,
                vec![
                    (1, leaf(1)),
                    (1, leaf(2)),
                    (1, split(Axis::Vertical, vec![(0, leaf(3)), (1, leaf(4))])),
                ],
            ),
            expected: LayoutError::ZeroWeight {
                at: path(&[2]),
                child: 0,
            },
        },
        Malformed {
            name: "división dentro de otra del mismo eje",
            root: split(
                Axis::Horizontal,
                vec![
                    (1, split(Axis::Horizontal, vec![(1, leaf(1)), (1, leaf(2))])),
                    (1, leaf(3)),
                ],
            ),
            expected: LayoutError::SameAxisNesting {
                at: path(&[0]),
                axis: Axis::Horizontal,
            },
        },
        Malformed {
            name: "división vertical dentro de otra vertical, más abajo",
            root: split(
                Axis::Horizontal,
                vec![
                    (1, leaf(1)),
                    (
                        1,
                        split(
                            Axis::Vertical,
                            vec![
                                (1, leaf(2)),
                                (1, split(Axis::Vertical, vec![(1, leaf(3)), (1, leaf(4))])),
                            ],
                        ),
                    ),
                ],
            ),
            expected: LayoutError::SameAxisNesting {
                at: path(&[1, 1]),
                axis: Axis::Vertical,
            },
        },
        Malformed {
            name: "grupo de pestañas sin paneles",
            root: LayoutNode::tabs(0, []),
            expected: LayoutError::EmptyTabs { at: path(&[]) },
        },
        Malformed {
            name: "grupo sin paneles dentro de una división",
            root: split(
                Axis::Vertical,
                vec![(1, leaf(1)), (1, LayoutNode::tabs(0, []))],
            ),
            expected: LayoutError::EmptyTabs { at: path(&[1]) },
        },
        Malformed {
            name: "pestaña activa justo fuera de rango",
            root: LayoutNode::tabs(2, [terminal(1), terminal(2)]),
            expected: LayoutError::ActiveOutOfRange {
                at: path(&[]),
                active: 2,
                panels: 2,
            },
        },
        Malformed {
            name: "pestaña activa enorme",
            root: split(
                Axis::Horizontal,
                vec![
                    (1, LayoutNode::tabs(usize::MAX, [terminal(1)])),
                    (1, leaf(2)),
                ],
            ),
            expected: LayoutError::ActiveOutOfRange {
                at: path(&[0]),
                active: usize::MAX,
                panels: 1,
            },
        },
        Malformed {
            name: "identificador repetido en el mismo grupo",
            root: LayoutNode::tabs(0, [terminal(7), terminal(8), terminal(7)]),
            expected: LayoutError::DuplicatePanelId {
                id: id(7),
                first: path(&[]),
                second: path(&[]),
            },
        },
        Malformed {
            name: "identificador repetido en grupos distintos, con otro tipo de panel",
            root: split(
                Axis::Horizontal,
                vec![
                    (1, leaf(7)),
                    (
                        1,
                        split(
                            Axis::Vertical,
                            vec![
                                (1, leaf(8)),
                                (1, LayoutNode::panel(id(7), PanelKind::Editor)),
                            ],
                        ),
                    ),
                ],
            ),
            expected: LayoutError::DuplicatePanelId {
                id: id(7),
                first: path(&[0]),
                second: path(&[1, 1]),
            },
        },
        Malformed {
            name: "un nivel más que el tope",
            root: chain(LayoutSpec::MAX_DEPTH + 1),
            expected: LayoutError::TooDeep {
                at: path(&[0; 16]),
                max: 16,
            },
        },
        Malformed {
            name: "un panel más que el tope",
            root: LayoutNode::tabs(0, (0..1025).map(terminal)),
            expected: LayoutError::TooManyPanels { max: 1024 },
        },
        Malformed {
            name: "un panel más que el tope, repartidos en dos grupos",
            root: split(
                Axis::Horizontal,
                vec![
                    (1, LayoutNode::tabs(0, (0..1024).map(terminal))),
                    (1, leaf(5000)),
                ],
            ),
            expected: LayoutError::TooManyPanels { max: 1024 },
        },
    ]
}

#[test]
fn el_constructor_rechaza_cada_disposicion_mal_formada_con_su_error() {
    for case in malformed_cases() {
        assert_eq!(
            LayoutSpec::new(case.root).unwrap_err(),
            case.expected,
            "{}",
            case.name
        );
    }
}

#[test]
fn la_deserializacion_rechaza_las_mismas_y_dice_lo_mismo() {
    for case in malformed_cases() {
        let message = parse(&spec_json(&case.root)).unwrap_err().to_string();
        match &case.expected {
            // Al leer, el tope de niveles salta antes de tener el árbol, así
            // que no hay ruta: el sitio lo da el lector, con línea y columna.
            LayoutError::TooDeep { .. } => assert!(
                message.starts_with(
                    "la disposición tiene más de 16 niveles de anidamiento at line 1 column "
                ),
                "{}: dio «{message}»",
                case.name
            ),
            // Lo demás se comprueba con el árbol ya leído, y el mensaje es el
            // del constructor, con el sitio dentro.
            expected => assert_eq!(message, expected.to_string(), "{}", case.name),
        }
    }
}

#[test]
fn con_dos_fallos_se_informa_del_nodo_de_arriba_antes_que_de_sus_hijos() {
    // El peso cero es de la raíz; el grupo vacío está antes en el texto, pero
    // un nivel más abajo.
    let root = LayoutNode::split(
        Axis::Horizontal,
        [(1, LayoutNode::tabs(0, [])), (0, leaf(1))],
    );
    assert_eq!(
        LayoutSpec::new(root).unwrap_err(),
        LayoutError::ZeroWeight {
            at: path(&[]),
            child: 1
        }
    );
    // Entre hermanos, el primero.
    let root = LayoutNode::split(
        Axis::Horizontal,
        [
            (1, LayoutNode::tabs(0, [])),
            (1, LayoutNode::tabs(9, [terminal(1)])),
        ],
    );
    assert_eq!(
        LayoutSpec::new(root).unwrap_err(),
        LayoutError::EmptyTabs { at: path(&[0]) }
    );
}

#[test]
fn cada_error_dice_en_espanol_que_esta_mal_y_donde() {
    let at = path(&[1]);
    for (error, text) in [
        (
            LayoutError::UnsupportedVersion { found: 4 },
            "en `version`: la versión 4 del formato de disposición es desconocida; \
             esta versión de Termigod solo entiende de la 1 a la 3",
        ),
        (
            LayoutError::TooDeep {
                at: at.clone(),
                max: 16,
            },
            "la disposición tiene más de 16 niveles de anidamiento; \
             el primer nodo que sobra es `root.split.children[1].node`",
        ),
        (
            LayoutError::TooManyPanels { max: 1024 },
            "la disposición tiene más de 1024 paneles",
        ),
        (
            LayoutError::SplitTooFewChildren {
                at: at.clone(),
                found: 1,
            },
            "en `root.split.children[1].node.split.children`: \
             una división necesita al menos 2 hijos y tiene 1",
        ),
        (
            LayoutError::ZeroWeight {
                at: at.clone(),
                child: 3,
            },
            "en `root.split.children[1].node.split.children[3].weight`: \
             el peso de un hijo no puede ser 0",
        ),
        (
            LayoutError::SameAxisNesting {
                at: at.clone(),
                axis: Axis::Vertical,
            },
            "en `root.split.children[1].node`: una división vertical no puede ser hija \
             directa de otra división vertical; sus hijos se escriben en la de arriba",
        ),
        (
            LayoutError::EmptyTabs { at: at.clone() },
            "en `root.split.children[1].node.tabs.panels`: \
             un grupo de pestañas necesita al menos un panel",
        ),
        (
            LayoutError::ActiveOutOfRange {
                at: at.clone(),
                active: 3,
                panels: 2,
            },
            "en `root.split.children[1].node.tabs.active`: el índice de la pestaña activa \
             es 3 y tiene que ser menor que el número de paneles del grupo, que es 2",
        ),
        (
            LayoutError::DuplicatePanelId {
                id: id(7),
                first: LayoutPath::root(),
                second: at.clone(),
            },
            "en `root.split.children[1].node.tabs.panels`: el identificador de panel 7 \
             ya está en `root.tabs.panels`",
        ),
    ] {
        assert_eq!(error.to_string(), text);
    }
}

#[test]
fn el_error_es_un_error_estandar_que_se_puede_mandar_a_otro_hilo() {
    fn assert_error<E: std::error::Error + Send + Sync + 'static>() {}
    assert_error::<LayoutError>();
}

// ---------------------------------------------------------------------------
// Lo que solo puede pasar al deserializar
// ---------------------------------------------------------------------------

#[test]
fn una_version_que_no_se_conoce_se_rechaza_diciendolo() {
    for version in [0, 4, 7, u32::MAX] {
        let json = sample_with(r#""version":3"#, &format!(r#""version":{version}"#));
        let message = parse(&json).unwrap_err().to_string();
        let expected = LayoutError::UnsupportedVersion { found: version }.to_string();
        assert!(
            message.starts_with(&expected),
            "dio «{message}» y se esperaba «{expected}»"
        );
    }
}

#[test]
fn un_formato_futuro_se_rechaza_por_su_version_y_no_por_su_forma() {
    // Así escribiría una versión posterior algo que esta no entiende. Como
    // `version` va delante, que es como se escribe, se lee antes que lo demás.
    let json = r#"{"version":4,"root":{"docks":{"left":null}},"focus":7}"#;
    let message = parse(json).unwrap_err().to_string();
    let expected = LayoutError::UnsupportedVersion { found: 4 }.to_string();
    assert!(
        message.starts_with(&expected),
        "dio «{message}» y se esperaba «{expected}»"
    );
}

#[test]
fn con_la_version_detras_tambien_se_rechaza_una_que_no_se_conoce() {
    let root = serde_json::to_string(sample().root()).unwrap();
    let message = parse(&format!(r#"{{"root":{root},"version":4}}"#))
        .unwrap_err()
        .to_string();
    let expected = LayoutError::UnsupportedVersion { found: 4 }.to_string();
    assert!(
        message.starts_with(&expected),
        "dio «{message}» y se esperaba «{expected}»"
    );
    // Y con la versión buena detrás, se lee.
    assert_eq!(
        parse(&format!(r#"{{"root":{root},"version":3}}"#)).unwrap(),
        sample()
    );
    // Un formato futuro con la versión detrás se rechaza igual, aunque el
    // mensaje sea el de lo primero que no se entiende.
    assert!(parse(r#"{"root":{"docks":{}},"version":4}"#).is_err());
}

/// Cambios de un solo trozo sobre el JSON de muestra que `serde` rechaza antes
/// de que llegue nuestra validación, con un trozo del mensaje que tiene que
/// dar. Los mensajes son de `serde` y de `serde_json`, en inglés.
const REJECTED_BY_SERDE: &[(&str, &str, &str, &str)] = &[
    // --- versión ---
    (
        "sin versión",
        r#""version":3,"#,
        "",
        "missing field `version`",
    ),
    (
        "versión negativa",
        r#""version":3"#,
        r#""version":-1"#,
        "invalid value",
    ),
    (
        "versión como texto",
        r#""version":3"#,
        r#""version":"3""#,
        "invalid type",
    ),
    (
        "versión con decimales",
        r#""version":3"#,
        r#""version":3.0"#,
        "invalid type",
    ),
    (
        "versión que no cabe en un u32",
        r#""version":3"#,
        r#""version":4294967296"#,
        "invalid value",
    ),
    (
        "versión repetida",
        r#""version":3,"#,
        r#""version":3,"version":3,"#,
        "duplicate field `version`",
    ),
    // --- pesos ---
    (
        "peso negativo",
        r#""weight":3"#,
        r#""weight":-3"#,
        "invalid value",
    ),
    (
        "peso con decimales",
        r#""weight":3"#,
        r#""weight":3.5"#,
        "invalid type",
    ),
    (
        "peso que no cabe en un u16",
        r#""weight":3"#,
        r#""weight":65536"#,
        "invalid value",
    ),
    (
        "peso enorme",
        r#""weight":3"#,
        r#""weight":99999999999999999999999999999"#,
        "invalid type",
    ),
    (
        "peso infinito",
        r#""weight":3"#,
        r#""weight":1e999"#,
        "number out of range",
    ),
    (
        "peso que no es un número",
        r#""weight":3"#,
        r#""weight":NaN"#,
        "expected value",
    ),
    (
        "peso como texto",
        r#""weight":3"#,
        r#""weight":"3""#,
        "invalid type",
    ),
    (
        "peso nulo",
        r#""weight":3"#,
        r#""weight":null"#,
        "invalid type",
    ),
    (
        "hijo sin peso",
        r#"{"weight":3,"node""#,
        r#"{"node""#,
        "missing field `weight`",
    ),
    (
        "hijo sin nodo",
        r#"{"weight":1,"node":{"tabs":{"active":0,"panels":[{"id":2,"kind":"editor"}]}}}"#,
        r#"{"weight":1}"#,
        "missing field `node`",
    ),
    (
        "pesos aparte, como en GPUI Kit",
        r#""axis":"vertical","#,
        r#""axis":"vertical","sizes":[2,1],"#,
        "unknown field `sizes`",
    ),
    // --- divisiones ---
    (
        "eje desconocido",
        r#""axis":"vertical""#,
        r#""axis":"diagonal""#,
        "unknown variant `diagonal`",
    ),
    (
        "eje como número, como en GPUI Kit",
        r#""axis":"vertical""#,
        r#""axis":1"#,
        "expected value",
    ),
    (
        "división sin eje",
        r#""axis":"vertical","#,
        "",
        "missing field `axis`",
    ),
    (
        "hijos que no son una lista",
        r#""children":[{"weight":2,"#,
        r#""children":{"weight":2,"#,
        "invalid type",
    ),
    (
        // La lista no se da por vacía cuando falta: se rechaza por faltar,
        // antes de que la regla de los dos hijos diga nada.
        "división sin lista de hijos",
        concat!(
            r#""axis":"vertical","children":["#,
            r#"{"weight":2,"node":{"tabs":{"active":1,"panels":["#,
            r#"{"id":1,"kind":"terminal"},{"id":4,"kind":"terminal"}]}}},"#,
            r#"{"weight":1,"node":{"tabs":{"active":0,"panels":[{"id":2,"kind":"editor"}]}}}"#,
            r#"]"#,
        ),
        r#""axis":"vertical""#,
        "missing field `children`",
    ),
    // --- grupos de pestañas ---
    (
        "pestaña activa negativa",
        r#""active":1"#,
        r#""active":-1"#,
        "invalid value",
    ),
    (
        "pestaña activa con decimales",
        r#""active":1"#,
        r#""active":0.5"#,
        "invalid type",
    ),
    (
        "pestaña activa que no cabe en ningún entero",
        r#""active":1"#,
        r#""active":99999999999999999999999999999"#,
        "invalid type",
    ),
    (
        "grupo sin pestaña activa",
        r#""active":1,"#,
        "",
        "missing field `active`",
    ),
    (
        "pestaña activa repetida",
        r#""active":1,"#,
        r#""active":1,"active":0,"#,
        "duplicate field `active`",
    ),
    (
        "grupo sin lista de paneles",
        r#"{"active":1,"panels":[{"id":1,"kind":"terminal"},{"id":4,"kind":"terminal"}]}"#,
        r#"{"active":1}"#,
        "missing field `panels`",
    ),
    // --- paneles ---
    (
        "identificador negativo",
        r#""id":4"#,
        r#""id":-4"#,
        "invalid value",
    ),
    (
        "identificador con decimales",
        r#""id":4"#,
        r#""id":4.5"#,
        "invalid type",
    ),
    (
        "identificador como texto",
        r#""id":4"#,
        r#""id":"terminal-4""#,
        "invalid type",
    ),
    (
        "identificador que no cabe en un u64",
        r#""id":4"#,
        r#""id":18446744073709551616"#,
        "invalid type",
    ),
    (
        "panel sin identificador",
        r#"{"id":4,"kind":"terminal"}"#,
        r#"{"kind":"terminal"}"#,
        "missing field `id`",
    ),
    (
        "tipo de panel desconocido",
        r#""kind":"editor""#,
        r#""kind":"browser""#,
        "unknown variant `browser`",
    ),
    (
        "tipo de panel con otra forma",
        r#""kind":"editor""#,
        r#""kind":{"editor":{"path":"a.rs"}}"#,
        "invalid type",
    ),
    (
        "panel de sesión sin decir cuál",
        r#""kind":{"session":7}"#,
        r#""kind":"session""#,
        "invalid type",
    ),
    (
        "sesión nula",
        r#""kind":{"session":7}"#,
        r#""kind":{"session":null}"#,
        "invalid type",
    ),
    (
        "número de sesión negativo",
        r#""kind":{"session":7}"#,
        r#""kind":{"session":-7}"#,
        "invalid value",
    ),
    (
        "número de sesión como texto",
        r#""kind":{"session":7}"#,
        r#""kind":{"session":"7"}"#,
        "invalid type",
    ),
    (
        "número de sesión que no cabe en un u64",
        r#""kind":{"session":7}"#,
        r#""kind":{"session":18446744073709551616}"#,
        "invalid type",
    ),
    (
        "sesión con algo más que su número",
        r#""kind":{"session":7}"#,
        r#""kind":{"session":7,"agent":"codex"}"#,
        "expected value",
    ),
    (
        "sesión al lado del tipo, y no dentro",
        r#""kind":{"session":7}"#,
        r#""kind":"terminal","session":7"#,
        "unknown field `session`",
    ),
    (
        "revisión sin decir de qué sesión",
        r#""kind":{"review":7}"#,
        r#""kind":"review""#,
        "invalid type",
    ),
    (
        "revisión de una sesión nula",
        r#""kind":{"review":7}"#,
        r#""kind":{"review":null}"#,
        "invalid type",
    ),
    (
        "revisión con algo más que el número de su sesión",
        r#""kind":{"review":7}"#,
        r#""kind":{"review":7,"file":"a.rs"}"#,
        "expected value",
    ),
    (
        "panel sin tipo",
        r#"{"id":4,"kind":"terminal"}"#,
        r#"{"id":4}"#,
        "missing field `kind`",
    ),
    // --- nodos ---
    (
        "tipo de nodo desconocido",
        r#"{"tabs":{"active":0,"panels":[{"id":2,"kind":"editor"}]}}"#,
        r#"{"grid":{}}"#,
        "unknown variant `grid`",
    ),
    (
        "nodo con los dos tipos a la vez",
        r#"{"tabs":{"active":0,"panels":[{"id":2,"kind":"editor"}]}}"#,
        r#"{"tabs":{"active":0,"panels":[{"id":2,"kind":"editor"}]},"split":{"axis":"vertical","children":[]}}"#,
        "expected value",
    ),
    (
        "nodo vacío",
        r#"{"tabs":{"active":0,"panels":[{"id":2,"kind":"editor"}]}}"#,
        "{}",
        "expected value",
    ),
    (
        "nodo nulo",
        r#"{"tabs":{"active":0,"panels":[{"id":2,"kind":"editor"}]}}"#,
        "null",
        "expected value",
    ),
    (
        "nodo que es solo el nombre de su tipo",
        r#"{"tabs":{"active":0,"panels":[{"id":2,"kind":"editor"}]}}"#,
        r#""tabs""#,
        "invalid type",
    ),
    // --- campos que no existen, en cada nivel: no se ignoran ---
    (
        "campo desconocido en la disposición",
        r#"{"version":3,"#,
        r#"{"version":3,"focus":3,"#,
        "unknown field `focus`",
    ),
    (
        "campo desconocido en una división",
        r#""axis":"horizontal","#,
        r#""axis":"horizontal","locked":true,"#,
        "unknown field `locked`",
    ),
    (
        "campo desconocido en un hijo",
        r#"{"weight":3,"#,
        r#"{"weight":3,"min":100,"#,
        "unknown field `min`",
    ),
    (
        "campo desconocido en un grupo",
        r#""active":1,"#,
        r#""active":1,"zoomed":true,"#,
        "unknown field `zoomed`",
    ),
    (
        "campo desconocido en un panel",
        r#"{"id":4,"#,
        r#"{"id":4,"title":"pwsh","#,
        "unknown field `title`",
    ),
    // --- la raíz ---
    (
        "la raíz con otro nombre",
        r#""root":{"split""#,
        r#""raiz":{"split""#,
        "unknown field `raiz`",
    ),
];

#[test]
fn serde_rechaza_lo_que_no_tiene_la_forma_del_formato() {
    let mut failures = Vec::new();
    for (name, from, to, fragment) in REJECTED_BY_SERDE {
        let json = sample_with(from, to);
        match parse(&json) {
            Ok(spec) => failures.push(format!("{name}: se aceptó {json} y dio {spec:?}")),
            Err(err) => {
                let message = err.to_string();
                if !message.contains(fragment) || !message.contains(" at line 1 column ") {
                    failures.push(format!(
                        "{name}: dio «{message}» y se esperaba algo con «{fragment}», \
                         con línea y columna"
                    ));
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn lo_que_no_es_un_objeto_con_la_disposicion_se_rechaza() {
    for json in [
        "",
        "null",
        "1",
        "\"terminal-first\"",
        "[]",
        "{}",
        r#"{"version":3}"#,
        r#"{"version":3,"root":null}"#,
        r#"{"version":3,"root":[]}"#,
    ] {
        assert!(parse(json).is_err(), "se aceptó {json}");
    }
    // Texto de más detrás de una disposición buena.
    assert!(parse(&format!("{SAMPLE_JSON} {SAMPLE_JSON}")).is_err());
    assert!(parse(&format!("{SAMPLE_JSON}}}")).is_err());
}

#[test]
fn un_rechazo_por_la_forma_dice_que_se_esperaba_sin_nombrar_tipos_internos() {
    use serde::Deserialize;
    use serde::de::value::{Error, U64Deserializer};

    // Los tipos con los que se lee antes de validar son privados: su nombre
    // no le dice nada a quien editó el archivo. El resto del mensaje es de
    // `serde`, en inglés.
    let spec = "una disposición (un objeto con `version` y `root`)";
    for (json, expected) in [
        ("7", format!("invalid type: integer `7`, expected {spec}")),
        (
            "true",
            format!("invalid type: boolean `true`, expected {spec}"),
        ),
        (
            r#""x""#,
            format!("invalid type: string \"x\", expected {spec}"),
        ),
        ("[]", format!("invalid length 0, expected {spec}")),
        ("[1]", format!("invalid length 1, expected {spec}")),
    ] {
        let message = parse(json).unwrap_err().to_string();
        assert!(
            message.starts_with(&expected),
            "{json} dio «{message}» y se esperaba «{expected}»"
        );
    }
    // `serde_json` rechaza por su cuenta lo que no puede ser un nodo, sin
    // preguntar qué se esperaba; otro lector sí lo pregunta.
    let message = LayoutNode::deserialize(U64Deserializer::<Error>::new(7))
        .unwrap_err()
        .to_string();
    assert_eq!(
        message,
        "invalid type: integer `7`, expected un nodo de disposición (`split` o `tabs`)"
    );
    // Y en ningún rechazo de la tabla sale un nombre interno.
    for (name, from, to, _) in REJECTED_BY_SERDE {
        let message = parse(&sample_with(from, to)).unwrap_err().to_string();
        for internal in ["SpecIn", "SpecOut", "NodeWire", "KnownVersion", "ReadLevel"] {
            assert!(!message.contains(internal), "{name}: dio «{message}»");
        }
    }
}

// ---------------------------------------------------------------------------
// Entrada hostil
// ---------------------------------------------------------------------------

/// Cien mil niveles: muy por encima de lo que aguanta la pila si algo los
/// recorriera sin tope.
const HOSTILE_DEPTH: usize = 100_000;

#[test]
fn cien_mil_divisiones_anidadas_en_el_texto_se_rechazan_sin_recorrerlas() {
    let open = r#"{"split":{"axis":"horizontal","children":[{"weight":1,"node":"#;
    let close = "}]}}";
    let leaf_json = r#"{"tabs":{"active":0,"panels":[{"id":1,"kind":"terminal"}]}}"#;
    let node_json = format!(
        "{}{leaf_json}{}",
        open.repeat(HOSTILE_DEPTH),
        close.repeat(HOSTILE_DEPTH)
    );
    let message = parse(&format!(r#"{{"version":3,"root":{node_json}}}"#))
        .unwrap_err()
        .to_string();
    assert!(
        message.starts_with("la disposición tiene más de 16 niveles de anidamiento"),
        "{message}"
    );
    // El mismo texto como nodo suelto, sin pasar por `LayoutSpec`.
    let message = serde_json::from_str::<LayoutNode>(&node_json)
        .unwrap_err()
        .to_string();
    assert!(
        message.starts_with("la disposición tiene más de 16 niveles de anidamiento"),
        "{message}"
    );
}

#[test]
fn el_tope_de_lectura_cuenta_niveles_y_no_nodos_y_se_recupera_tras_un_fallo() {
    // Tres ramas, cada una con el máximo de niveles que cabe bajo la raíz:
    // si el contador no bajara al salir de cada rama, la segunda no entraría.
    let branch = |first_id: u64| {
        let mut next_id = first_id;
        let mut node = leaf(next_id);
        for level in 1..LayoutSpec::MAX_DEPTH - 1 {
            next_id += 1;
            let axis = if level % 2 == 0 {
                Axis::Vertical
            } else {
                Axis::Horizontal
            };
            node = LayoutNode::split(axis, [(1, node), (1, leaf(next_id))]);
        }
        node
    };
    let root = LayoutNode::split(
        Axis::Horizontal,
        [(1, branch(0)), (1, branch(100)), (1, branch(200))],
    );
    let spec = LayoutSpec::new(root.clone()).unwrap();
    let json = spec_json(&root);
    assert_eq!(parse(&json).unwrap(), spec);

    // Tras un rechazo por niveles, en el mismo hilo se sigue leyendo bien.
    assert!(parse(&spec_json(&chain(LayoutSpec::MAX_DEPTH + 1))).is_err());
    assert_eq!(parse(&json).unwrap(), spec);
    // Y tras un rechazo a media lectura por otra causa, también.
    assert!(parse(&json.replacen(r#""kind":"terminal""#, r#""kind":"x""#, 1)).is_err());
    assert_eq!(parse(&json).unwrap(), spec);
    assert!(parse(&spec_json(&chain(LayoutSpec::MAX_DEPTH + 1))).is_err());
}

#[test]
fn cien_mil_corchetes_donde_va_un_nodo_o_un_numero_se_rechazan() {
    let deep = format!("{}{}", "[".repeat(HOSTILE_DEPTH), "]".repeat(HOSTILE_DEPTH));
    // Donde va la raíz.
    assert!(parse(&format!(r#"{{"version":3,"root":{deep}}}"#)).is_err());
    // Donde va un peso, un identificador o la versión.
    assert!(
        parse(&sample_with(
            r#""weight":3"#,
            &format!(r#""weight":{deep}"#)
        ))
        .is_err()
    );
    assert!(parse(&sample_with(r#""id":4"#, &format!(r#""id":{deep}"#))).is_err());
    assert!(
        parse(&sample_with(
            r#""version":3"#,
            &format!(r#""version":{deep}"#)
        ))
        .is_err()
    );
    // En un campo que no existe: se rechaza por el nombre, sin leer su valor.
    let message = parse(&sample_with(
        r#"{"version":3,"#,
        &format!(r#"{{"version":3,"extra":{deep},"#),
    ))
    .unwrap_err()
    .to_string();
    assert!(message.contains("unknown field `extra`"), "{message}");
}

#[test]
fn un_arbol_en_memoria_mucho_mas_hondo_que_el_tope_se_rechaza_en_el_primer_nivel_que_sobra() {
    // Mil niveles: la validación deja de bajar en el 17.
    assert_eq!(
        LayoutSpec::new(chain(1000)).unwrap_err(),
        LayoutError::TooDeep {
            at: path(&[0; 16]),
            max: 16
        }
    );
}

#[test]
fn cien_mil_niveles_en_memoria_se_rechazan_por_el_constructor_sin_agotar_la_pila() {
    // El constructor recibe el árbol por valor y, si lo rechaza, es él quien
    // lo suelta. Soltado como suelta Rust un árbol, bajando por él, unos
    // miles de niveles agotan la pila, y eso no es un pánico que se pueda
    // atrapar: el proceso muere.
    assert_eq!(
        LayoutSpec::new(chain(HOSTILE_DEPTH)).unwrap_err(),
        LayoutError::TooDeep {
            at: path(&[0; 16]),
            max: 16
        }
    );
    // Lo mismo si el rechazo es por otra regla y salta arriba, sin haber
    // llegado a mirar la rama honda.
    let root = LayoutNode::split(
        Axis::Horizontal,
        [(1, leaf(u64::MAX)), (0, chain(HOSTILE_DEPTH))],
    );
    assert_eq!(
        LayoutSpec::new(root).unwrap_err(),
        LayoutError::ZeroWeight {
            at: path(&[]),
            child: 1
        }
    );
    // Y con la rama honda colgando del último hijo en cada nivel, no del
    // primero. El primer nodo que sobra es el panel que la división del
    // nivel 16 lleva delante de la rama.
    let mut node = leaf(0);
    for level in 1..HOSTILE_DEPTH {
        let axis = if level % 2 == 0 {
            Axis::Horizontal
        } else {
            Axis::Vertical
        };
        node = LayoutNode::split(axis, [(1, leaf(level as u64)), (1, node)]);
    }
    let mut first_too_deep = [1; 16];
    first_too_deep[15] = 0;
    assert_eq!(
        LayoutSpec::new(node).unwrap_err(),
        LayoutError::TooDeep {
            at: path(&first_too_deep),
            max: 16
        }
    );
}

#[test]
fn los_numeros_mas_grandes_que_caben_se_tratan_como_cualquier_otro() {
    // El identificador y el peso más grandes son válidos.
    let root = LayoutNode::split(
        Axis::Horizontal,
        [
            (
                u16::MAX,
                LayoutNode::panel(id(u64::MAX), PanelKind::Terminal),
            ),
            (u16::MAX, leaf(0)),
        ],
    );
    let spec = LayoutSpec::new(root.clone()).unwrap();
    let json = spec_json(&root);
    assert!(json.contains("18446744073709551615"), "{json}");
    assert_eq!(parse(&json).unwrap(), spec);
    // Una pestaña activa enorme no desborda nada: es un índice fuera de rango.
    let message = parse(&sample_with(r#""active":1"#, r#""active":4000000000"#))
        .unwrap_err()
        .to_string();
    let expected = LayoutError::ActiveOutOfRange {
        at: path(&[1, 0]),
        active: 4_000_000_000,
        panels: 2,
    }
    .to_string();
    assert!(
        message.starts_with(&expected),
        "dio «{message}» y se esperaba «{expected}»"
    );
}

#[test]
fn un_grupo_con_cien_mil_paneles_se_rechaza_por_el_tope_de_paneles() {
    let root = LayoutNode::tabs(0, (0..100_000).map(terminal));
    let expected = LayoutError::TooManyPanels { max: 1024 };
    let message = parse(&spec_json(&root)).unwrap_err().to_string();
    assert!(message.starts_with(&expected.to_string()), "{message}");
    assert_eq!(LayoutSpec::new(root).unwrap_err(), expected);
}

// ---------------------------------------------------------------------------
// Las tres disposiciones de fábrica
// ---------------------------------------------------------------------------

#[test]
fn hay_tres_superficies_y_cada_una_pone_delante_su_tipo_de_panel() {
    assert_eq!(
        Surface::ALL,
        [
            Surface::TerminalFirst,
            Surface::EditorFirst,
            Surface::AgentsFirst
        ]
    );
    assert_eq!(Surface::TerminalFirst.front(), PanelKind::Terminal);
    assert_eq!(Surface::EditorFirst.front(), PanelKind::Editor);
    assert_eq!(Surface::AgentsFirst.front(), PanelKind::Agents);
}

#[test]
fn las_tres_de_fabrica_pasan_la_validacion() {
    for surface in Surface::ALL {
        let spec = preset(surface);
        assert_eq!(
            LayoutSpec::new(spec.clone().into_root()),
            Ok(spec),
            "{surface:?}"
        );
    }
}

/// El texto exacto de cada disposición de fábrica: su forma, el orden de sus
/// paneles y sus pesos, que son los del dibujo de la documentación de
/// `preset`. Son datos y no formato: cambiar una a propósito es cambiar su
/// texto aquí, sin subir la versión. Lo que este texto impide es que cambien
/// sin querer, porque las demás comprobaciones (válidas, distintas, con sus
/// paneles y con el suyo delante) dejan pasar otros repartos.
const PRESET_JSON: [(Surface, &str); 3] = [
    (
        Surface::TerminalFirst,
        concat!(
            r#"{"version":3,"root":{"split":{"axis":"horizontal","children":["#,
            r#"{"weight":260,"node":{"tabs":{"active":0,"panels":[{"id":3,"kind":"agents"}]}}},"#,
            r#"{"weight":1020,"node":{"tabs":{"active":0,"panels":[{"id":1,"kind":"terminal"}]}}}"#,
            r#"]}}}"#,
        ),
    ),
    (
        Surface::EditorFirst,
        concat!(
            r#"{"version":3,"root":{"split":{"axis":"horizontal","children":["#,
            r#"{"weight":260,"node":{"tabs":{"active":0,"panels":[{"id":3,"kind":"agents"}]}}},"#,
            r#"{"weight":1020,"node":{"split":{"axis":"vertical","children":["#,
            r#"{"weight":68,"node":{"tabs":{"active":0,"panels":[{"id":2,"kind":"editor"}]}}},"#,
            r#"{"weight":32,"node":{"tabs":{"active":0,"panels":[{"id":1,"kind":"terminal"}]}}}"#,
            r#"]}}}"#,
            r#"]}}}"#,
        ),
    ),
    (
        Surface::AgentsFirst,
        concat!(
            r#"{"version":3,"root":{"split":{"axis":"horizontal","children":["#,
            r#"{"weight":55,"node":{"tabs":{"active":0,"panels":[{"id":3,"kind":"agents"}]}}},"#,
            r#"{"weight":45,"node":{"tabs":{"active":0,"panels":[{"id":1,"kind":"terminal"}]}}}"#,
            r#"]}}}"#,
        ),
    ),
];

#[test]
fn cada_disposicion_de_fabrica_es_exactamente_este_texto() {
    assert_eq!(PRESET_JSON.map(|(surface, _)| surface), Surface::ALL);
    for (surface, json) in PRESET_JSON {
        let spec = preset(surface);
        assert_eq!(serde_json::to_string(&spec).unwrap(), json, "{surface:?}");
        assert_eq!(parse(json).unwrap(), spec, "{surface:?}");
    }
}

#[test]
fn las_tres_de_fabrica_son_distintas_entre_si() {
    for a in Surface::ALL {
        for b in Surface::ALL {
            assert_eq!(preset(a) == preset(b), a == b, "{a:?} y {b:?}");
        }
    }
}

#[test]
fn cada_panel_de_fabrica_lleva_el_mismo_numero_en_todas() {
    // El mismo identificador en todas las que lo llevan, para que al cambiar de
    // disposición cada panel siga siendo el mismo y solo cambie de sitio. La
    // zona del editor, que todavía está vacía, solo está donde va delante.
    let (terminal, editor, agents) = (
        (1, PanelKind::Terminal),
        (2, PanelKind::Editor),
        (3, PanelKind::Agents),
    );
    for (surface, expected) in [
        (Surface::TerminalFirst, vec![agents, terminal]),
        (Surface::EditorFirst, vec![agents, editor, terminal]),
        (Surface::AgentsFirst, vec![agents, terminal]),
    ] {
        let spec = preset(surface);
        let found: Vec<_> = spec.panels().map(|p| (p.id.get(), p.kind)).collect();
        assert_eq!(found, expected, "{surface:?}");
    }
}

#[test]
fn cada_disposicion_de_fabrica_pone_delante_la_superficie_de_su_nombre() {
    // «Delante» es tener más sitio que todos los demás paneles juntos: más
    // de la mitad de la ventana.
    for surface in Surface::ALL {
        let spec = preset(surface);
        let shares = shares(&spec);
        let total: f64 = shares.iter().map(|(_, share)| share).sum();
        assert!((total - 1.0).abs() < 1e-9, "{surface:?}: suman {total}");
        for (kind, share) in shares {
            if kind == surface.front() {
                assert!(share > 0.5, "{surface:?}: {kind:?} ocupa {share}");
            } else {
                assert!(share < 0.5, "{surface:?}: {kind:?} ocupa {share}");
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Ninguna vía da una disposición sin validar
// ---------------------------------------------------------------------------

#[test]
fn escrita_como_listas_en_vez_de_objetos_pasa_por_la_misma_validacion() {
    // `serde` admite, además de los objetos con nombre, cada objeto como una
    // lista con sus campos en orden. No es la forma en que se escribe, pero
    // si alguien la usa no se salta nada.
    let positional = r#"[3,{"split":["horizontal",[[1,{"tabs":[0,[[1,"terminal"]]]}],[2,{"tabs":[0,[[2,"editor"]]]}]]]}]"#;
    let expected = LayoutSpec::new(LayoutNode::split(
        Axis::Horizontal,
        [
            (1, leaf(1)),
            (2, LayoutNode::panel(id(2), PanelKind::Editor)),
        ],
    ))
    .unwrap();
    assert_eq!(parse(positional).unwrap(), expected);

    // La versión y las reglas valen igual.
    let other_version = positional.replacen("[3,", "[4,", 1);
    let message = parse(&other_version).unwrap_err().to_string();
    let expected = LayoutError::UnsupportedVersion { found: 4 }.to_string();
    assert!(
        message.starts_with(&expected),
        "dio «{message}» y se esperaba «{expected}»"
    );
    let repeated = positional.replacen(r#"[2,"editor"]"#, r#"[1,"editor"]"#, 1);
    assert_eq!(
        parse(&repeated).unwrap_err().to_string(),
        LayoutError::DuplicatePanelId {
            id: id(1),
            first: path(&[0]),
            second: path(&[1]),
        }
        .to_string()
    );
    // Y un elemento de más en una lista se rechaza, como un campo de más.
    let extra = positional.replacen(r#"[2,"editor"]"#, r#"[2,"editor",true]"#, 1);
    assert!(parse(&extra).is_err());
}

#[test]
fn ningun_cambio_de_un_caracter_da_un_panico_ni_una_disposicion_mal_formada() {
    // Para cada posición del JSON de muestra: cortar ahí, quitar ese
    // carácter, repetirlo y cambiarlo por otros. Lo que salga se rechaza o es
    // una disposición que vuelve a pasar la validación.
    let bytes = SAMPLE_JSON.as_bytes();
    let mut accepted = 0;
    let mut rejected = 0;
    let mut check = |candidate: Vec<u8>| {
        let Ok(text) = String::from_utf8(candidate) else {
            return;
        };
        match parse(&text) {
            Ok(spec) => {
                assert_eq!(
                    LayoutSpec::new(spec.clone().into_root()),
                    Ok(spec),
                    "{text}"
                );
                accepted += 1;
            }
            Err(_) => rejected += 1,
        }
    };
    for at in 0..bytes.len() {
        check(bytes[..at].to_vec());
        let mut removed = bytes.to_vec();
        removed.remove(at);
        check(removed);
        let mut doubled = bytes.to_vec();
        doubled.insert(at, bytes[at]);
        check(doubled);
        for replacement in *b"0159-.e\"{}[]:, xn" {
            let mut replaced = bytes.to_vec();
            replaced[at] = replacement;
            check(replaced);
        }
    }
    // Cambiar un dígito por otro o repetirlo da a veces otra disposición
    // válida; casi todo lo demás se rechaza. Si no hubiera de las dos cosas,
    // el test no estaría probando lo que dice.
    assert!(accepted > 10, "solo se aceptaron {accepted}");
    assert!(rejected > 1000, "solo se rechazaron {rejected}");
}
