//! Los enlaces que escribe un programa (OSC 8): cuáles se pueden abrir y qué ocupan.
//!
//! La dirección la pone cualquiera que escriba en el terminal, y el texto que se ve puede
//! decir otra. Por eso solo se abre lo que lleva a un navegador o a un programa de correo,
//! y se enseña a dónde lleva antes de abrirlo.

use std::ops::Range;

use tg_vt::FrameRow;

/// Un enlace que se puede abrir y está a la vista.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Link {
    /// Lo que se abre.
    pub address: String,
    /// Las celdas de cada fila.
    pub cells: Vec<(u16, Range<u16>)>,
}

/// El enlace que pasa por una celda, entero hasta donde se ve. `None` si no hay ninguno o
/// si no se puede abrir.
///
/// Lo que ocupa son las celdas seguidas con la misma dirección. Pasa a la fila de abajo, o
/// viene de la de arriba, si entre las dos solo hay blancos o las rayas de un marco: así lo
/// parte un programa que coloca él su texto, como los agentes.
pub(crate) fn find(rows: &[FrameRow], y: u16, col: u16) -> Option<Link> {
    let wanted = target(rows.get(usize::from(y))?, col)?;
    let address = address(wanted)?;
    let runs = |y: u16| Runs::new(rows.get(usize::from(y))?, wanted);

    let here = runs(y)?.around(col)?;
    let mut cells = vec![(y, here.clone())];
    // Hacia arriba, mientras lo de abajo sea lo primero de su fila.
    let (mut below, mut run) = (y, here.clone());
    while let Some(above) = below.checked_sub(1) {
        let is_first = runs(below).and_then(|row| row.first()) == Some(run);
        match runs(above).and_then(|row| row.last()) {
            Some(last) if is_first => (below, run) = (above, last),
            _ => break,
        }
        cells.insert(0, (below, run.clone()));
    }
    // Y hacia abajo, mientras lo de arriba sea lo último.
    let (mut above, mut run) = (y, here);
    while let Some(below) = above.checked_add(1) {
        let is_last = runs(above).and_then(|row| row.last()) == Some(run);
        match runs(below).and_then(|row| row.first()) {
            Some(first) if is_last => (above, run) = (below, first),
            _ => break,
        }
        cells.push((above, run.clone()));
    }
    Some(Link { address, cells })
}

/// Las celdas de una fila que llevan a `target`.
struct Runs<'a> {
    row: &'a FrameRow,
    target: &'a str,
    cols: u16,
}

impl<'a> Runs<'a> {
    fn new(row: &'a FrameRow, target: &'a str) -> Option<Self> {
        let cols = u16::try_from(row.cells.len()).ok()?;
        Some(Self { row, target, cols })
    }

    fn has(&self, col: u16) -> bool {
        target(self.row, col) == Some(self.target)
    }

    /// Las celdas seguidas del enlace que pasa por `col`.
    fn around(&self, col: u16) -> Option<Range<u16>> {
        let start = (0..=col).rev().take_while(|&col| self.has(col)).last()?;
        let last = (col..self.cols).take_while(|&col| self.has(col)).last()?;
        Some(start..last + 1)
    }

    /// Las primeras de la fila, sin contar el relleno, si son del enlace.
    fn first(&self) -> Option<Range<u16>> {
        let mut cols = 0..self.cols;
        self.around(cols.find(|&col| !is_filler(self.row, col))?)
    }

    fn last(&self) -> Option<Range<u16>> {
        let mut cols = (0..self.cols).rev();
        self.around(cols.find(|&col| !is_filler(self.row, col))?)
    }
}

/// La dirección que lleva una celda. El núcleo la da también en las que ocupa de más un
/// carácter ancho.
fn target(row: &FrameRow, col: u16) -> Option<&str> {
    row.link_of(row.cells.get(usize::from(col))?)
}

/// Un blanco o la raya de un marco.
fn is_filler(row: &FrameRow, col: u16) -> bool {
    // En las celdas que ocupa de más un carácter ancho hay un espacio.
    let is_empty = |ch: char| ch.is_whitespace() || ('\u{2500}'..='\u{257F}').contains(&ch);
    let cell = row.cells.get(usize::from(col));
    cell.is_some_and(|cell| is_empty(cell.ch))
}

/// Lo que se abre, si se puede abrir: `http`, `https` y `mailto`, y nada más. `file:` o el
/// esquema de otra app pueden ejecutar algo.
///
/// Sale solo con caracteres ASCII: lo demás va con `%`, que un navegador lee igual. Así no
/// engaña con una letra de otro alfabeto que parece latina ni con una marca que le dé la
/// vuelta al texto, y unas comillas no se salen de la orden con la que Windows abre el
/// navegador. Con un blanco, un carácter de control o una barra invertida, no se abre: no
/// son de una dirección, y cada navegador los entiende a su manera.
pub(crate) fn address(target: &str) -> Option<String> {
    let strange = |ch: char| ch.is_control() || ch.is_whitespace() || ch == '\\';
    if target.contains(strange) {
        return None;
    }
    let (scheme, rest) = target.split_once(':')?;
    let leads_somewhere = match &*scheme.to_ascii_lowercase() {
        "http" | "https" => !host(rest)?.is_empty(),
        "mailto" => !rest.is_empty(),
        _ => false,
    };
    if !leads_somewhere {
        return None;
    }
    let mut address = String::with_capacity(target.len());
    for ch in target.chars() {
        if ch.is_ascii() && !"\"<>^`{|}".contains(ch) {
            address.push(ch);
            continue;
        }
        for byte in ch.encode_utf8(&mut [0; 4]).bytes() {
            address.push_str(&format!("%{byte:02X}"));
        }
    }
    Some(address)
}

/// El servidor de lo que sigue a `http:`, sin el usuario ni el puerto. Vacío, si no lo hay.
fn host(rest: &str) -> Option<&str> {
    let authority = rest.strip_prefix("//")?.split(['/', '?', '#']).next()?;
    let server = authority.rsplit('@').next().unwrap_or(authority);
    // Una dirección IPv6 lleva los suyos entre corchetes.
    let bracket = server.find(']').unwrap_or(0);
    let port = server[bracket..].find(':').map(|colon| bracket + colon);
    let (host, port) = server.split_at(port.unwrap_or(server.len()));
    // `:65535` es el más largo que existe. Uno con ceros delante también vale para un
    // navegador, y con bastantes no se vería otra cosa.
    (port.len() <= 6).then_some(host)
}

/// Lo que se enseña de una dirección, en dos partes: la que dice a quién lleva, que tiene
/// que verse siempre, y lo demás.
///
/// Va sin el usuario. En `https://banco.es@otro.com/`, el servidor es el segundo, y el
/// primero solo está para que no se note.
pub(crate) fn label(address: &str) -> (String, &str) {
    let web = address
        .split_once("://")
        .filter(|(scheme, _)| !scheme.contains(':'));
    let Some((scheme, after)) = web else {
        let end = address.find('?').unwrap_or(address.len());
        return (address[..end].to_owned(), &address[end..]);
    };
    let end = after.find(['/', '?', '#']).unwrap_or(after.len());
    let (server, rest) = after.split_at(end);
    let place = match server.rfind('@') {
        Some(user) => format!("{scheme}://…{}", &server[user..]),
        None => format!("{scheme}://{server}"),
    };
    (place, rest)
}

#[cfg(test)]
mod tests;
