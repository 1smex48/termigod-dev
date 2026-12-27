//! La hora de una sesión, en palabras y en la hora local.
//!
//! En la fila va en absoluto, «desde 14:32»: un «hace 3 minutos» obligaría a repintar cada
//! minuto (`docs/identidad-visual.md`, punto 6). El relativo sale al pasar el ratón, que se
//! calcula al abrirlo.

use std::time::SystemTime;

use jiff::tz::TimeZone;
use jiff::{Timestamp, ZonedDateTime};

const MONTHS: [&str; 12] = [
    "enero",
    "febrero",
    "marzo",
    "abril",
    "mayo",
    "junio",
    "julio",
    "agosto",
    "septiembre",
    "octubre",
    "noviembre",
    "diciembre",
];

const SHORT_MONTHS: [&str; 12] = [
    "ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sept", "oct", "nov", "dic",
];

const WEEKDAYS: [&str; 7] = [
    "lunes",
    "martes",
    "miércoles",
    "jueves",
    "viernes",
    "sábado",
    "domingo",
];

/// Un momento y dónde: con respecto a qué se cuenta una hora.
#[derive(Debug, Clone)]
pub(crate) struct Moment {
    now: SystemTime,
    zone: TimeZone,
}

/// Una hora que ya ha pasado, y lo que hace falta para decirla.
struct Past {
    at: ZonedDateTime,
    is_today: bool,
    is_this_year: bool,
}

impl Moment {
    /// Ahora, en la zona del sistema.
    pub(crate) fn now() -> Self {
        Self::new(SystemTime::now(), TimeZone::system())
    }

    pub(crate) fn new(now: SystemTime, zone: TimeZone) -> Self {
        Self { now, zone }
    }

    /// `None` con una fecha que no cabe en un calendario.
    fn past(&self, at: SystemTime) -> Option<Past> {
        let local = |time| {
            let time = Timestamp::try_from(time).ok()?;
            Some(time.to_zoned_datetime(self.zone.clone()))
        };
        let (at, now) = (local(at)?, local(self.now)?);
        Some(Past {
            is_today: at.date() == now.date(),
            is_this_year: at.year() == now.year(),
            at,
        })
    }

    /// Lo que pone una fila: «desde 14:32» y, si no fue hoy, «desde el 26 dic».
    pub(crate) fn since(&self, at: SystemTime) -> Option<String> {
        let past = self.past(at)?;
        Some(if past.is_today {
            format!("desde {}", past.clock())
        } else {
            let month = named(&SHORT_MONTHS, past.at.month());
            format!("desde el {} {month}{}", past.at.day(), past.year(" "))
        })
    }

    /// Lo mismo, para oírlo: «desde las 14:32», «desde el 26 de diciembre».
    pub(crate) fn since_aloud(&self, at: SystemTime) -> Option<String> {
        let past = self.past(at)?;
        Some(if past.is_today {
            format!("desde {}", past.clock_aloud())
        } else {
            format!("desde el {}", past.day())
        })
    }

    /// Entera, y cuánto hace: «desde el domingo 27 de diciembre, 14:32 (hace 3 minutos)».
    pub(crate) fn since_in_full(&self, at: SystemTime) -> Option<String> {
        let past = self.past(at)?;
        let weekday = named(&WEEKDAYS, past.at.weekday().to_monday_one_offset());
        let ago = self.ago(at).map(|ago| format!(" ({ago})"));
        Some(format!(
            "desde el {weekday} {}, {}{}",
            past.day(),
            past.clock(),
            ago.unwrap_or_default(),
        ))
    }

    /// Cuándo se vio algo: «a las 14:20», «el 26 de diciembre a las 14:20».
    pub(crate) fn at(&self, at: SystemTime) -> Option<String> {
        let past = self.past(at)?;
        let clock = format!("a {}", past.clock_aloud());
        Some(if past.is_today {
            clock
        } else {
            format!("el {} {clock}", past.day())
        })
    }

    /// `None` si es de después de ahora: alguien ha cambiado el reloj.
    fn ago(&self, at: SystemTime) -> Option<String> {
        let minutes = self.now.duration_since(at).ok()?.as_secs() / 60;
        let (count, one, many) = match minutes {
            0 => return Some("hace un momento".to_owned()),
            1..60 => (minutes, "minuto", "minutos"),
            60..1440 => (minutes / 60, "hora", "horas"),
            _ => (minutes / 1440, "día", "días"),
        };
        let unit = if count == 1 { one } else { many };
        Some(format!("hace {count} {unit}"))
    }
}

impl Past {
    /// «14:32».
    fn clock(&self) -> String {
        format!("{:02}:{:02}", self.at.hour(), self.at.minute())
    }

    /// «las 14:32», «la 1:05».
    fn clock_aloud(&self) -> String {
        let hour = self.at.hour();
        let article = if hour == 1 { "la" } else { "las" };
        format!("{article} {hour}:{:02}", self.at.minute())
    }

    /// «26 de diciembre», y el año si no es este.
    fn day(&self) -> String {
        let month = named(&MONTHS, self.at.month());
        format!("{} de {month}{}", self.at.day(), self.year(" de "))
    }

    fn year(&self, before: &str) -> String {
        if self.is_this_year {
            String::new()
        } else {
            format!("{before}{}", self.at.year())
        }
    }
}

/// El de la lista que toca, contando desde uno.
fn named<const N: usize>(names: &[&'static str; N], number: i8) -> &'static str {
    let index = usize::try_from(number).ok();
    let name = index.and_then(|index| names.get(index.checked_sub(1)?));
    name.copied().unwrap_or_default()
}

#[cfg(test)]
pub(crate) mod tests {
    use std::time::Duration;

    use super::*;

    /// La hora de los tests: esa, en una zona con una hora de más que UTC todo el invierno.
    pub(crate) fn time(text: &str) -> SystemTime {
        let time: Timestamp = format!("{text}+01:00").parse().unwrap();
        SystemTime::try_from(time).unwrap()
    }

    /// Las 14:35 del domingo 27 de diciembre de 2026, si `now` no dice otra cosa.
    pub(crate) fn moment(now: &str) -> Moment {
        Moment::new(time(now), TimeZone::fixed(jiff::tz::offset(1)))
    }

    const NOW: &str = "2026-12-27T14:35:00";

    #[test]
    fn cada_hora_se_dice_de_cuatro_formas() {
        for (at, row, aloud, full, seen) in [
            (
                "2026-12-27T14:32:00",
                "desde 14:32",
                "desde las 14:32",
                "desde el domingo 27 de diciembre, 14:32 (hace 3 minutos)",
                "a las 14:32",
            ),
            (
                "2026-12-27T01:05:59",
                "desde 01:05",
                "desde la 1:05",
                "desde el domingo 27 de diciembre, 01:05 (hace 13 horas)",
                "a la 1:05",
            ),
            (
                "2026-12-27T00:00:00",
                "desde 00:00",
                "desde las 0:00",
                "desde el domingo 27 de diciembre, 00:00 (hace 14 horas)",
                "a las 0:00",
            ),
            (
                "2026-12-26T23:59:59",
                "desde el 26 dic",
                "desde el 26 de diciembre",
                "desde el sábado 26 de diciembre, 23:59 (hace 14 horas)",
                "el 26 de diciembre a las 23:59",
            ),
            (
                "2026-09-01T09:07:00",
                "desde el 1 sept",
                "desde el 1 de septiembre",
                "desde el martes 1 de septiembre, 09:07 (hace 117 días)",
                "el 1 de septiembre a las 9:07",
            ),
            (
                "2025-12-27T14:32:00",
                "desde el 27 dic 2025",
                "desde el 27 de diciembre de 2025",
                "desde el sábado 27 de diciembre de 2025, 14:32 (hace 365 días)",
                "el 27 de diciembre de 2025 a las 14:32",
            ),
        ] {
            let (now, time) = (moment(NOW), time(at));
            assert_eq!(now.since(time).as_deref(), Some(row));
            assert_eq!(now.since_aloud(time).as_deref(), Some(aloud));
            assert_eq!(now.since_in_full(time).as_deref(), Some(full));
            assert_eq!(now.at(time).as_deref(), Some(seen));
        }
    }

    #[test]
    fn cuanto_hace_en_singular_y_en_plural() {
        let now = moment(NOW);
        for (seconds, expected) in [
            (0, "hace un momento"),
            (59, "hace un momento"),
            (60, "hace 1 minuto"),
            (120, "hace 2 minutos"),
            (3_599, "hace 59 minutos"),
            (3_600, "hace 1 hora"),
            (86_399, "hace 23 horas"),
            (86_400, "hace 1 día"),
            (172_800, "hace 2 días"),
        ] {
            let at = now.now - Duration::from_secs(seconds);
            assert_eq!(now.ago(at).as_deref(), Some(expected), "{seconds}");
        }
    }

    /// Con el reloj atrasado, lo de hoy sigue siendo de hoy y no se dice cuánto hace.
    #[test]
    fn una_hora_que_no_ha_llegado() {
        let (now, later) = (moment(NOW), time("2026-12-27T18:00:00"));
        assert_eq!(now.since(later).as_deref(), Some("desde 18:00"));
        let full = now.since_in_full(later);
        let expected = "desde el domingo 27 de diciembre, 18:00";
        assert_eq!(full.as_deref(), Some(expected));
    }

    #[test]
    fn una_fecha_imposible_no_se_dice() {
        let now = moment(NOW);
        let far = SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(1 << 40));
        if let Some(far) = far {
            assert_eq!(now.since(far), None);
            assert_eq!(now.since_in_full(far), None);
        }
    }

    #[test]
    fn los_meses_y_los_dias_van_en_orden() {
        for (month, (long, short)) in MONTHS.into_iter().zip(SHORT_MONTHS).enumerate() {
            assert!(long.starts_with(&short[..3]), "{long}, {short}");
            let at = time(&format!("2026-{:02}-10T12:00:00", month + 1));
            let now = moment("2026-12-31T12:00:00");
            assert_eq!(now.since(at), Some(format!("desde el 10 {short}")));
            assert_eq!(now.since_aloud(at), Some(format!("desde el 10 de {long}")));
        }
        assert_eq!(named(&MONTHS, 0), "");
        assert_eq!(named(&MONTHS, 13), "");
    }

    /// La zona del sistema se encuentra, o es UTC: nunca es un error.
    #[test]
    fn la_hora_de_verdad_se_puede_decir() {
        let now = Moment::now();
        let since = now.since(SystemTime::now()).unwrap();
        assert!(since.starts_with("desde "), "{since}");
    }
}
