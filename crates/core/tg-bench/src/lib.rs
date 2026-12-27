//! El arnés de rendimiento de Termigod: cuánto cuesta el núcleo de terminal, y
//! cuánto tarda en verse lo que escribe un programa, sin interfaz.
//!
//! La lista está en [`benches`]: el caudal de `feed`, el coste de `snapshot`, la
//! memoria de un terminal y la latencia, de bytes del pseudoterminal a fotograma
//! a través de `tg-term`. Cada benchmark tiene un nombre que no cambia,
//! con el que se elige ([`select`]) y se guarda su historia. [`run`] ejecuta
//! uno de dos formas ([`Mode`]) y devuelve un [`Record`], que el binario
//! `tg-bench` escribe como una línea de JSON:
//!
//! - **Midiendo**, con la entrada grande y varias pasadas, de las que da la
//!   mediana y la mejor. Cada pasada es un proceso nuevo, así que la cifra de un
//!   benchmark no depende de cuáles se ejecuten con él ni en qué orden. Solo
//!   vale compilado con `--release`.
//! - **La pasada pequeña** (`--quick`), una sola, que comprueba que el
//!   benchmark funciona y dice cuánto trabajo hizo, sin medir nada. No mira la
//!   hora, no lanza hilos ni procesos y hace siempre lo mismo: es la que
//!   `cargo xtask bench --quick` (P20) ejecutará bajo cachegrind en Linux, un
//!   benchmark por proceso, para contar sus instrucciones. Los de memoria solo
//!   comprueban ahí que funcionan: la memoria se vigila midiendo. Y **los de
//!   latencia no se cuentan** ([`Bench::counted`]): llevan hilos, y miran la hora
//!   para no esperar sin fin, así que se ejecutan solo para ver que funcionan.
//!
//! ```text
//! cargo run -p tg-bench --release -- --list
//! cargo run -p tg-bench --release -- --json --filter snapshot
//! ```
//!
//! La latencia llega hasta que quien mira el terminal **tiene** el fotograma, y
//! el presupuesto de `docs/plan.md` hasta que está pintado: la parte de pintar,
//! que es de la vista, falta. Lo que se mide en la app (arranque, inundación, de
//! tecla a píxel) no va aquí.
//!
//! # Que se mida lo que se dice
//!
//! Ningún trabajo se puede quitar al compilar: el de cada pasada cruza la
//! frontera con libghostty-vt, que ya está compilada, y lo que devuelve pasa
//! por [`std::hint::black_box`] o se cuenta. Además, cada pasada mira que hizo
//! lo suyo (la pantalla con texto, las filas que tenía que traer cada
//! fotograma, el modo 2027 como toca, las líneas de historial que tenían que
//! quedar) y, si no, es un fallo: S3 llegó a medir fotogramas con la pantalla
//! vacía sin que se notara (nota 0004, «Coste de `snapshot`»). Y al medir, todas
//! las pasadas tienen que hacer el mismo trabajo ([`Work`]).
//!
//! Qué se mide exactamente (tamaños, bytes, fotogramas) está escrito otra vez en
//! los tests: cambiarlo deja sin valor lo que se midió antes, y tiene que ser a
//! propósito.

#![warn(missing_docs)]

mod child;
mod error;
mod latency;
mod list;
mod loads;
mod memory;
mod program;
mod record;
mod run;
mod terminal;

pub use child::child;
pub use error::{Error, Result};
pub use list::{Bench, Better, Pick, Unit, benches, select};
pub use record::{Measure, Record, Work};
pub use run::{Mode, run};
