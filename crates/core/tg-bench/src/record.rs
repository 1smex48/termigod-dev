//! Lo que sale de ejecutar un benchmark.

use serde::{Deserialize, Serialize};

use crate::latency::Percentiles;
use crate::{Bench, Better, Mode, Unit};

/// El resultado de un benchmark. El binario lo escribe como una línea de JSON;
/// los campos que no tocan no salen.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Record {
    /// El nombre del benchmark.
    pub name: String,
    /// `quick`, la pasada pequeña, o `measure`.
    pub mode: String,
    /// La unidad de [`measure`](Self::measure).
    pub unit: Unit,
    /// Qué valor es mejor: `higher` o `lower`.
    pub better: Better,
    /// Lo que hizo una pasada. Falta si falló.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work: Option<Work>,
    /// Lo medido. Falta en la pasada pequeña, que no mide, y si falló.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measure: Option<Measure>,
    /// Por qué falló, si falló.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// El trabajo de una pasada. Es el mismo en todas las pasadas de un modo: si
/// una hace otro, el benchmark falla.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Work {
    /// Bytes que recibió el terminal.
    pub bytes: u64,
    /// Eventos que salieron de ellos: títulos, avisos y demás. En los de
    /// latencia no se cuentan: los que llegan juntos dependen del momento.
    pub events: u64,
    /// Fotogramas que se sacaron y se miden. No cuenta los de comprobar ni los
    /// de calentar.
    pub frames: u64,
    /// Filas que trajeron esos fotogramas. En `latency-echo-own-flood` no se
    /// cuentan, por lo mismo.
    pub rows: u64,
    /// Líneas que conserva el terminal al acabar, pantalla incluida.
    pub lines: u64,
    /// Una huella de lo que se ve al acabar.
    pub digest: String,
}

/// Lo medido en varias pasadas, en la unidad del benchmark. En los de latencia,
/// **el valor de una pasada es su percentil 99**, que es el que tiene un tope
/// (`docs/plan.md`, «Presupuesto de rendimiento»).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Measure {
    /// La mediana.
    pub median: f64,
    /// La mejor: la más alta o la más baja, según la unidad.
    pub best: f64,
    /// Todas, en el orden en que se hicieron.
    pub passes: Vec<f64>,
    /// La mediana de los percentiles 50 de las pasadas. Solo en los de latencia.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub p50: Option<f64>,
    /// La de los percentiles 90.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub p90: Option<f64>,
}

impl Measure {
    /// La mediana y la mejor de `passes`. `None` si no hay ninguna.
    pub(crate) fn of(passes: Vec<f64>, better: Better) -> Option<Self> {
        let mut sorted = passes.clone();
        sorted.sort_by(f64::total_cmp);
        let best = match better {
            Better::Higher => sorted.last(),
            Better::Lower => sorted.first(),
        };
        let best = *best?;
        // Con un número par, la media de las dos del medio, que con uno impar
        // son la misma.
        let low = sorted.get((sorted.len() - 1) / 2)?;
        let high = sorted.get(sorted.len() / 2)?;
        Some(Self {
            median: (low + high) / 2.0,
            best,
            passes,
            p50: None,
            p90: None,
        })
    }

    /// La de los percentiles de cada pasada.
    pub(crate) fn of_percentiles(passes: &[Percentiles], better: Better) -> Option<Self> {
        let of = |percentile: fn(&Percentiles) -> f64| {
            Self::of(passes.iter().map(percentile).collect(), better)
        };
        Some(Self {
            p50: Some(of(|pass| pass.p50)?.median),
            p90: Some(of(|pass| pass.p90)?.median),
            ..of(|pass| pass.p99)?
        })
    }
}

impl Record {
    pub(crate) fn new(
        bench: &Bench,
        mode: Mode,
        result: crate::Result<(Work, Option<Measure>)>,
    ) -> Self {
        let (work, measure, error) = match result {
            Ok((work, measure)) => (Some(work), measure, None),
            Err(error) => (None, None, Some(error.to_string())),
        };
        Self {
            name: bench.name.to_owned(),
            mode: mode.label().to_owned(),
            unit: bench.unit(),
            better: bench.unit().better(),
            work,
            measure,
            error,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_mediana_y_la_mejor_salen_de_todas_las_pasadas() {
        let of = |passes: &[f64], better| {
            let measure = Measure::of(passes.to_vec(), better).unwrap();
            assert_eq!(measure.passes, passes);
            (measure.median, measure.best)
        };
        assert_eq!(of(&[3.0, 1.0, 2.0], Better::Higher), (2.0, 3.0));
        assert_eq!(of(&[3.0, 1.0, 2.0], Better::Lower), (2.0, 1.0));
        assert_eq!(of(&[4.0, 1.0, 2.0, 3.0], Better::Lower), (2.5, 1.0));
        assert_eq!(of(&[9.0, 5.0, 1.0, 2.0, 3.0], Better::Lower), (3.0, 1.0));
        assert_eq!(of(&[5.0], Better::Higher), (5.0, 5.0));
        assert_eq!(Measure::of(Vec::new(), Better::Higher), None);
    }

    #[test]
    fn en_los_de_latencia_el_valor_es_el_percentil_99_y_los_otros_van_aparte() {
        let pass = |p50, p90, p99| Percentiles { p50, p90, p99 };
        // El orden de las pasadas es otro en cada percentil.
        let passes = [
            pass(3.0, 10.0, 200.0),
            pass(1.0, 30.0, 100.0),
            pass(2.0, 20.0, 300.0),
        ];
        let measure = Measure::of_percentiles(&passes, Better::Lower).unwrap();
        assert_eq!(measure.passes, [200.0, 100.0, 300.0]);
        assert_eq!((measure.median, measure.best), (200.0, 100.0));
        assert_eq!((measure.p50, measure.p90), (Some(2.0), Some(20.0)));
        let json = serde_json::to_string(&measure).unwrap();
        assert_eq!(
            json,
            r#"{"median":200.0,"best":100.0,"passes":[200.0,100.0,300.0],"p50":2.0,"p90":20.0}"#
        );
        assert_eq!(serde_json::from_str::<Measure>(&json).unwrap(), measure);
        assert_eq!(Measure::of_percentiles(&[], Better::Lower), None);
    }

    #[test]
    fn el_json_de_cada_resultado_lleva_lo_suyo_y_se_vuelve_a_leer() {
        let bench = &crate::benches()[0];
        let work = Work {
            bytes: 10,
            events: 2,
            frames: 3,
            rows: 4,
            lines: 5,
            digest: "00ff".to_owned(),
        };
        let measure = Measure::of(vec![2.5, 1.5], Better::Higher);
        let start = r#"{"name":"feed-ascii","mode":"#;
        let unit = r#","unit":"MB/s","better":"higher","#;
        let done =
            r#""work":{"bytes":10,"events":2,"frames":3,"rows":4,"lines":5,"digest":"00ff"}"#;
        let failed = Err(crate::Error::new("no «va»"));
        for (mode, result, expected) in [
            (
                Mode::Quick,
                Ok((work.clone(), None)),
                format!("{start}\"quick\"{unit}{done}}}"),
            ),
            (
                Mode::Measure { passes: 2 },
                Ok((work, measure)),
                format!(
                    r#"{start}"measure"{unit}{done},"measure":{{"median":2.0,"best":2.5,"passes":[2.5,1.5]}}}}"#
                ),
            ),
            (
                Mode::Quick,
                failed,
                format!(r#"{start}"quick"{unit}"error":"no «va»"}}"#),
            ),
        ] {
            let record = Record::new(bench, mode, result);
            let json = serde_json::to_string(&record).unwrap();
            assert_eq!(json, expected);
            assert_eq!(serde_json::from_str::<Record>(&json).unwrap(), record);
        }
    }
}
