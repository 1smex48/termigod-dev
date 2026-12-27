//! Las teclas y el ratón: las tablas de entrada de `tg-testkit`, que también
//! pasa `vt-suite`, con el arnés y sin su primer `resize`.

use tg_testkit::{CORPUS_OPTIONS, Step, input_tables, verify_input_tables};

use crate::support::{backend_with, feed, size};

#[test]
fn las_tablas_de_teclas_y_raton_se_cumplen() {
    let mut new_backend = |size, input| backend_with(size, CORPUS_OPTIONS, input);
    let summary = verify_input_tables(&input_tables(), &mut new_backend)
        .unwrap_or_else(|failure| panic!("{failure}"));
    println!("{summary:?}");
}

/// El arnés da siempre un `resize` antes de empezar, así que esto no lo puede
/// probar: hasta el primero, el backend no sabe cuánto mide una celda.
#[test]
fn antes_del_primer_resize_salen_los_mismos_bytes() {
    for table in input_tables() {
        let case = table.case;
        let grid = size(case.size.0, case.size.1);
        let mut backend = backend_with(grid, CORPUS_OPTIONS, table.config).unwrap();
        for step in &case.steps {
            match step {
                Step::Feed(bytes) => {
                    feed(backend.as_mut(), bytes);
                }
                Step::Input(probe) => {
                    let mut out = Vec::new();
                    backend.encode_input(&probe.event, &mut out).unwrap();
                    assert_eq!(
                        Some(out.as_slice()),
                        probe.expect.expected(),
                        "tabla «{}», entrada «{}»",
                        case.name,
                        probe.label
                    );
                }
                other => panic!("tabla «{}»: aquí no se sabe dar {other:?}", case.name),
            }
        }
    }
}
