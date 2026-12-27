//! De la foto del núcleo a las filas: qué se enseña, en qué orden y con qué palabras. Sin
//! GPUI delante, para poder comparar dos fotos y saber si hay algo que repintar.

use std::collections::BTreeMap;
use std::ops::Range;
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

use gpui::{Pixels, SharedString, Size, size};
use tg_core::session::{
    Access, Can, GitInfo, Leftover, Opening, Phase, SessionInfo, Sessions, State, Stopped,
    VersionCheck, WorktreeId,
};
use tg_types::{SessionId, SessionState};
use tg_ui::names::{self, capitalized, one_line, quoted};
use tg_ui::{session_detail, session_label, sizes};

use crate::when::Moment;

#[cfg(test)]
mod tests;

/// Cuál es una fila. No depende de en qué sitio esté: con el número de la fila, un clic se
/// iría a otra sesión si entre apretar y soltar llega una nueva.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum RowId {
    /// El nombre de un proyecto, por su carpeta. No se puede elegir.
    Project(PathBuf),
    Session(SessionId),
    Fold(Fold),
    /// Una carpeta de trabajo que no es de ninguna sesión.
    Folder(PathBuf),
}

/// Lo que va plegado al final.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Fold {
    /// Las sesiones archivadas.
    Archived,
    /// Las carpetas de trabajo que no son de ninguna sesión.
    Folders,
}

/// Qué está desplegado.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Folds {
    archived: bool,
    folders: bool,
}

impl Folds {
    pub(crate) fn is_open(self, fold: Fold) -> bool {
        match fold {
            Fold::Archived => self.archived,
            Fold::Folders => self.folders,
        }
    }

    pub(crate) fn toggle(&mut self, fold: Fold) {
        match fold {
            Fold::Archived => self.archived = !self.archived,
            Fold::Folders => self.folders = !self.folders,
        }
    }
}

/// Una fila, con lo que se ve de ella y nada más.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Row {
    Project {
        path: PathBuf,
        name: SharedString,
    },
    Session(SessionRow),
    Fold {
        fold: Fold,
        count: usize,
        is_open: bool,
    },
    Folder(FolderRow),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SessionRow {
    pub(crate) id: SessionId,
    pub(crate) name: SharedString,
    pub(crate) agent: SharedString,
    /// Con el que se dibuja.
    pub(crate) state: SessionState,
    /// Lo que se dice en lugar de su nombre, si lo que pasa no es un estado.
    pub(crate) label: Option<&'static str>,
    /// Lo que va detrás, de lo más importante a lo menos.
    pub(crate) tail: Vec<Part>,
    /// Si espera respuesta: lleva el punto.
    pub(crate) waits: bool,
    /// Si se le puede hacer algo.
    pub(crate) has_menu: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct FolderRow {
    pub(crate) id: WorktreeId,
    pub(crate) name: SharedString,
    /// Cómo se llama su repositorio.
    pub(crate) repository: SharedString,
    state: State,
    pub(crate) branch: Option<SharedString>,
}

impl FolderRow {
    /// Cómo está.
    pub(crate) fn how(&self) -> &'static str {
        match self.state {
            State::Unfinished => "a medias",
            State::Broken => "le faltan archivos",
            State::Ready | State::Busy | State::Missing => "sin sesión",
        }
    }
}

/// Un trozo de la línea de estado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Part {
    /// Desde cuándo. Va pegada al estado, y del mismo color.
    Since(SharedString),
    /// Algo que hay que leer para decidir. No va nunca en terciario.
    Told(&'static str),
    /// Lo que se sabe de git.
    Git(SharedString),
    /// La rama. Es lo último, y se corta si no cabe entera.
    Branch(SharedString),
}

/// Lo que ocupa la barra entera.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Screen {
    /// Todavía no se sabe qué hay.
    #[default]
    Loading,
    /// No hay nada que listar: la primera pantalla.
    Empty,
    /// La lista.
    List,
}

/// Quién lleva las sesiones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Keeper {
    /// Todavía no se sabe.
    Unknown,
    /// Esta app.
    Us,
    /// Otra que está abierta. En qué está cada una no se sabe.
    OtherApp,
    /// Nadie: se ha caído quien las llevaba. De cada una solo se sabe que estaba.
    Nobody,
}

impl From<Access> for Keeper {
    fn from(access: Access) -> Self {
        match access {
            Access::Loading => Self::Unknown,
            Access::Own => Self::Us,
            Access::OtherApp => Self::OtherApp,
        }
    }
}

/// Algo que hay que decir de todas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Notice {
    /// Ya no las lleva nadie, y no hay nada que hacer desde aquí.
    Down,
    /// Las lleva otra app.
    OtherApp,
    /// Lo que pasa con el archivo en el que se guardan.
    Problem(SharedString),
    /// No se ha reanudado ninguna sola.
    NotRestored,
}

/// Todo lo que se pinta de una foto.
#[derive(Debug, Clone, Default)]
pub(crate) struct Rows {
    pub(crate) list: Vec<Row>,
    /// Lo que mide cada una, como lo quiere la lista virtual.
    pub(crate) sizes: Rc<Vec<Size<Pixels>>>,
    pub(crate) screen: Screen,
    /// Cuántas esperan respuesta.
    pub(crate) waiting: usize,
    pub(crate) can_create: bool,
    pub(crate) notices: Vec<Notice>,
}

impl Row {
    pub(crate) fn id(&self) -> RowId {
        match self {
            Self::Project { path, .. } => RowId::Project(path.clone()),
            Self::Session(row) => RowId::Session(row.id),
            Self::Fold { fold, .. } => RowId::Fold(*fold),
            Self::Folder(row) => RowId::Folder(row.id.path.clone()),
        }
    }

    pub(crate) fn height(&self) -> Pixels {
        match self {
            Self::Project { .. } | Self::Fold { .. } => sizes::ROW_HEIGHT,
            Self::Session(_) | Self::Folder(_) => sizes::SESSION_ROW_HEIGHT,
        }
    }

    pub(crate) fn can_be_chosen(&self) -> bool {
        !matches!(self, Self::Project { .. })
    }

    /// Si tiene menú, y con él el botón de «más acciones».
    pub(crate) fn has_menu(&self) -> bool {
        match self {
            Self::Session(row) => row.has_menu,
            Self::Folder(_) => true,
            Self::Project { .. } | Self::Fold { .. } => false,
        }
    }
}

impl Rows {
    pub(crate) fn of(photo: &Sessions, keeper: Keeper, folds: Folds, moment: &Moment) -> Self {
        let list = match keeper {
            Keeper::Unknown => Vec::new(),
            _ => list(photo, keeper, folds, moment),
        };
        let sizes = list.iter().map(|row| size(Pixels::ZERO, row.height()));
        let screen = match keeper {
            _ if !list.is_empty() => Screen::List,
            // Sin nadie que las lleve no se puede empezar.
            Keeper::Unknown | Keeper::Nobody => Screen::Loading,
            Keeper::Us | Keeper::OtherApp => Screen::Empty,
        };
        Self {
            sizes: Rc::new(sizes.collect()),
            list,
            screen,
            waiting: photo.waiting.len(),
            can_create: keeper == Keeper::Us,
            notices: notices(photo, keeper),
        }
    }

    pub(crate) fn position(&self, id: &RowId) -> Option<usize> {
        self.list.iter().position(|row| row.id() == *id)
    }

    /// Si se ve lo mismo que con `before`, cuando lo que se veía eran las filas `seen`.
    pub(crate) fn looks_like(&self, before: &Self, seen: &Range<usize>) -> bool {
        let around = |rows: &Self| (rows.screen, rows.waiting, rows.can_create);
        around(self) == around(before)
            && self.notices == before.notices
            && self.sizes == before.sizes
            && self.list.get(seen.clone()) == before.list.get(seen.clone())
    }

    /// Dónde empieza cada fila, contando desde la primera.
    pub(crate) fn top(&self, index: usize) -> Pixels {
        let above = self.sizes.iter().take(index).map(|size| size.height);
        above.fold(Pixels::ZERO, |sum, height| sum + height)
    }

    /// Cuánto hay que desplazar la lista para que no se mueva lo que se veía con `before`,
    /// desplazada `offset`: la primera fila que se veía y sigue estando se queda en su sitio.
    /// Los dos desplazamientos son hacia abajo, y no pueden ser negativos.
    pub(crate) fn keep_still(&self, before: &Self, offset: Pixels) -> Pixels {
        let mut top = Pixels::ZERO;
        for row in &before.list {
            let bottom = top + row.height();
            if bottom > offset
                && let Some(index) = self.position(&row.id())
            {
                return (self.top(index) - (top - offset)).max(Pixels::ZERO);
            }
            top = bottom;
        }
        offset
    }

    /// La fila que hay que elegir si `gone`, que estaba en `before`, ya no está: la que ocupa
    /// su sitio o, si era la última, la de antes.
    pub(crate) fn heir(&self, before: &Self, gone: &RowId) -> Option<RowId> {
        let index = before.position(gone)?;
        // Lo que tenía delante puede haber cambiado también.
        let after = before.list[index..].iter().map(Row::id);
        let mut after = after.filter_map(|id| self.position(&id));
        let place = after.next().unwrap_or(self.list.len());
        let (above, below) = self.list.split_at(place);
        let can = |row: &&Row| row.can_be_chosen();
        // Dentro de su grupo no se salta al siguiente si queda alguna encima.
        let next = below.first().filter(can);
        let found = next.or_else(|| above.iter().rfind(can));
        let found = found.or_else(|| below.iter().find(can));
        found.map(Row::id)
    }
}

fn list(photo: &Sessions, keeper: Keeper, folds: Folds, moment: &Moment) -> Vec<Row> {
    let (archived, active): (Vec<_>, Vec<_>) =
        photo.list.iter().partition(|session| session.archived);
    // Por nombre, y no por lo último que haya pasado: así nada cambia de sitio solo.
    let names = project_names(active.iter().map(|session| session.project.as_path()));
    let mut projects: BTreeMap<_, Vec<&SessionInfo>> = BTreeMap::new();
    for session in active {
        let name = names.get(session.project.as_path());
        let name = name.map(String::as_str).unwrap_or_default();
        let key = (name.to_lowercase(), session.project.as_path(), name);
        // Dentro de cada uno, de la más vieja a la más nueva, que es como vienen.
        projects.entry(key).or_default().push(session);
    }
    let mut rows = Vec::new();
    for ((_, path, name), sessions) in projects {
        rows.push(Row::Project {
            path: path.to_owned(),
            name: name.to_owned().into(),
        });
        rows.extend(
            sessions
                .into_iter()
                .map(|one| session_row(one, photo, keeper, moment)),
        );
    }
    let mut fold = |fold, inside: Vec<Row>| {
        if !inside.is_empty() {
            let is_open = folds.is_open(fold);
            rows.push(Row::Fold {
                fold,
                count: inside.len(),
                is_open,
            });
            rows.extend(inside.into_iter().filter(|_| is_open));
        }
    };
    let archived = archived.into_iter();
    fold(
        Fold::Archived,
        archived
            .map(|one| session_row(one, photo, keeper, moment))
            .collect(),
    );
    fold(
        Fold::Folders,
        photo.leftovers.iter().map(folder_row).collect(),
    );
    rows
}

fn session_row(session: &SessionInfo, photo: &Sessions, keeper: Keeper, moment: &Moment) -> Row {
    let (state, label, mut tail) = status(session, keeper, moment);
    let GitInfo {
        branch,
        distance,
        changes,
        ..
    } = &session.git;
    if let Some(changes) = changes.filter(|changes| changes.value > 0) {
        tail.push(Part::Git(format!("{} sin guardar", changes.value).into()));
    }
    let steps = distance.map(|distance| [("↑", distance.ahead), ("↓", distance.behind)]);
    let steps = steps.into_iter().flatten().filter(|(_, count)| *count > 0);
    let steps: Vec<_> = steps
        .map(|(arrow, count)| format!("{arrow}{count}"))
        .collect();
    if !steps.is_empty() {
        tail.push(Part::Git(steps.join(" ").into()));
    }
    if let Some(branch) = branch {
        tail.push(Part::Branch(names::name(branch).into()));
    }
    Row::Session(SessionRow {
        id: session.id,
        name: names::name(&session.name).into(),
        agent: names::name(&session.agent_name).into(),
        state,
        label,
        tail,
        waits: photo.waiting.contains(&session.id),
        has_menu: session.can != Can::default(),
    })
}

/// Con qué estado se dibuja, qué se dice en su lugar y lo primero que va detrás.
fn status(
    session: &SessionInfo,
    keeper: Keeper,
    moment: &Moment,
) -> (SessionState, Option<&'static str>, Vec<Part>) {
    let instead = match keeper {
        Keeper::Unknown | Keeper::Us => None,
        // El núcleo no sabe en qué están, y las da todas por cerradas.
        Keeper::OtherApp => Some("en otra ventana"),
        // Lo último que se supo puede no ser verdad.
        Keeper::Nobody => Some("sin noticias"),
    };
    if instead.is_some() {
        return (SessionState::Unknown, instead, Vec::new());
    }
    let state = session.phase.state();
    // Se está haciendo algo con ella que no se puede cortar.
    let is_busy = keeper == Keeper::Us && session.can == Can::default();
    let is_over = matches!(state, SessionState::Ended { .. });
    let (label, tail) = match &session.phase {
        Phase::Creating => (Some("creando"), None),
        Phase::Starting => (Some("arrancando"), None),
        _ if is_busy && is_over => (None, Some(Part::Told("quitándose"))),
        _ if is_busy => (None, Some(Part::Told("cerrándose"))),
        Phase::Agent(_) => {
            let since = session.since.and_then(|at| moment.since(at));
            (None, since.map(|since| Part::Since(since.into())))
        }
        Phase::Stopped(Stopped::Closed) => (None, None),
        Phase::Stopped(Stopped::Failed(_)) => (None, Some(Part::Told("ha fallado"))),
        Phase::Stopped(Stopped::Interrupted) => (None, Some(Part::Told("a medias"))),
    };
    let other = is_other_conversation(session).then_some(Part::Told("otra conversación"));
    (state, label, other.into_iter().chain(tail).collect())
}

/// Si el agente empezó otra conversación aunque se pidió la que tenía.
fn is_other_conversation(session: &SessionInfo) -> bool {
    let is_launched = matches!(session.phase, Phase::Agent(_));
    is_launched && session.opening == Some(Opening::NotResumed)
}

fn folder_row(leftover: &Leftover) -> Row {
    let branch = leftover.branch.as_deref();
    Row::Folder(FolderRow {
        id: leftover.id.clone(),
        name: folder_name(&leftover.id.path).into(),
        repository: folder_name(&leftover.id.repo).into(),
        state: leftover.state,
        branch: branch.map(|branch| names::name(branch).into()),
    })
}

/// Cómo se llama una carpeta: lo último de su ruta.
pub(crate) fn folder_name(path: &Path) -> String {
    tail_of(path, 1)
}

/// Lo último de una ruta, hasta `depth` carpetas: «trabajo/termigod».
fn tail_of(path: &Path, depth: usize) -> String {
    let parts = path.components().filter_map(|part| match part {
        Component::Normal(name) => Some(name.to_string_lossy()),
        _ => None,
    });
    let parts: Vec<_> = parts.collect();
    let last = &parts[parts.len().saturating_sub(depth)..];
    if last.is_empty() {
        // La raíz de un disco.
        return names::name(&path.display().to_string());
    }
    names::name(&last.join("/"))
}

/// Cómo se llama cada proyecto: su carpeta y, si dos se llaman igual, con las de encima que
/// hagan falta para distinguirlos.
pub(crate) fn project_names<'a>(
    projects: impl Iterator<Item = &'a Path>,
) -> BTreeMap<&'a Path, String> {
    let mut named: BTreeMap<_, _> = projects.map(|path| (path, folder_name(path))).collect();
    let deepest = named.keys().map(|path| path.components().count()).max();
    for depth in 2..=deepest.unwrap_or_default() {
        let mut times: BTreeMap<String, usize> = BTreeMap::new();
        for name in named.values() {
            *times.entry(name.to_lowercase()).or_default() += 1;
        }
        for (path, name) in &mut named {
            if times
                .get(&name.to_lowercase())
                .is_some_and(|&times| times > 1)
            {
                *name = tail_of(path, depth);
            }
        }
    }
    named
}

fn notices(photo: &Sessions, keeper: Keeper) -> Vec<Notice> {
    if keeper == Keeper::Nobody {
        // Lo demás ya da igual.
        return vec![Notice::Down];
    }
    let other = (keeper == Keeper::OtherApp).then_some(Notice::OtherApp);
    let problem = photo.problem.as_ref().map(|problem| {
        let text = capitalized(&one_line(&problem.to_string()));
        Notice::Problem(sentence(text).into())
    });
    // En cuanto el usuario reanuda una, ya lo sabe.
    let is_running = photo.list.iter().any(|session| match session.phase {
        Phase::Creating | Phase::Starting => true,
        Phase::Agent(state) => !matches!(state, SessionState::Ended { .. }),
        Phase::Stopped(_) => false,
    });
    let skipped = photo.restore_skipped && !is_running;
    let skipped = skipped.then_some(Notice::NotRestored);
    [other, problem, skipped].into_iter().flatten().collect()
}

/// Con su punto al final.
pub(crate) fn sentence(mut text: String) -> String {
    if !text.ends_with(['.', '…', '!', '?']) {
        text.push('.');
    }
    text
}

/// Lo que se dice de una sesión con palabras, para quien no la ve y para quien pasa el ratón.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Told {
    /// Cómo se lee la fila: «Arreglar el menú, Claude Code, necesita respuesta, desde las
    /// 14:32».
    pub(crate) name: String,
    /// La primera línea al pasar el ratón: el nombre entero.
    pub(crate) title: String,
    /// La segunda: el estado y la hora entera.
    pub(crate) status: String,
    /// Todo lo demás que se sabe, una frase por línea y sin punto final.
    pub(crate) details: Vec<String>,
}

impl Told {
    /// Lo mismo que se ve al pasar el ratón, para un lector de pantalla.
    pub(crate) fn description(&self) -> String {
        self.details.join(". ")
    }

    /// Lo que sale al pasar el ratón.
    pub(crate) fn lines(&self) -> Vec<String> {
        let lines = [&self.title, &self.status].into_iter();
        lines.chain(&self.details).cloned().collect()
    }
}

pub(crate) fn told(session: &SessionInfo, keeper: Keeper, moment: &Moment) -> Told {
    let (state, label, tail) = status(session, keeper, moment);
    let title = names::name(&session.name);
    let agent = names::name(&session.agent_name);
    let what = label.map_or_else(|| session_label(state).to_string(), str::to_owned);
    let parts = tail.iter().filter_map(|part| match part {
        Part::Told(text) => Some((*text).to_owned()),
        Part::Since(_) => session.since.and_then(|at| moment.since_aloud(at)),
        Part::Git(_) | Part::Branch(_) => None,
    });
    let heard = [title.clone(), agent.clone(), what.clone()];
    let heard: Vec<_> = heard.into_iter().chain(parts).collect();
    let is_timed = tail.iter().any(|part| matches!(part, Part::Since(_)));
    let since = session.since.filter(|_| is_timed);
    let since = since.and_then(|at| moment.since_in_full(at));
    let status = [Some(what), since];
    let status: Vec<_> = status.into_iter().flatten().collect();
    Told {
        name: heard.join(", "),
        title,
        status: capitalized(&status.join(" ")),
        details: details(session, keeper, &agent, moment),
    }
}

fn details(session: &SessionInfo, keeper: Keeper, agent: &str, moment: &Moment) -> Vec<String> {
    let is_ours = keeper == Keeper::Us;
    let mut lines = Vec::new();
    match &session.phase {
        Phase::Agent(state) if is_ours => {
            lines.extend(session_detail(*state).map(str::to_owned));
        }
        Phase::Stopped(Stopped::Failed(error)) if is_ours => {
            lines.push(capitalized(&one_line(&error.to_string())));
        }
        Phase::Stopped(Stopped::Interrupted) if is_ours => {
            let text = "Termigod se cerró mientras hacía su carpeta, y solo se puede quitar";
            lines.push(text.to_owned());
        }
        Phase::Creating | Phase::Starting | Phase::Agent(_) | Phase::Stopped(_) => {}
    }
    if is_other_conversation(session) {
        let text = "No se pudo seguir la conversación anterior: el agente empezó otra";
        lines.push(text.to_owned());
    }
    lines.push(match session.version {
        None => agent.to_owned(),
        Some(VersionCheck::Supported(version)) => format!("{agent} {version}"),
        Some(VersionCheck::Older(version)) => {
            format!("{agent} {version}, una versión antigua que puede no decir en qué está")
        }
        Some(VersionCheck::Unreadable | VersionCheck::NoAnswer) => {
            format!("{agent}, de una versión que no se sabe y que puede no decir en qué está")
        }
    });
    // Con su ruta: la fila del proyecto la dice también, pero no se puede elegir.
    lines.push(format!(
        "Proyecto {}, en {}",
        folder_name(&session.project),
        one_line(&session.project.display().to_string())
    ));
    let GitInfo {
        branch,
        distance,
        changes,
        problem,
    } = &session.git;
    if let Some(branch) = branch {
        lines.push(format!("Rama {}", names::name(branch)));
    }
    if let Some(changes) = changes {
        let count = match changes.value {
            0 => "Ningún archivo sin guardar".to_owned(),
            1 => "1 archivo sin guardar".to_owned(),
            count => format!("{count} archivos sin guardar"),
        };
        let seen = moment.at(changes.at).map(|at| format!(" {at}"));
        lines.push(count + &seen.unwrap_or_default());
    }
    if let Some(distance) = distance {
        let commits = |count| match count {
            1 => "1 commit".to_owned(),
            count => format!("{count} commits"),
        };
        match (distance.ahead, distance.behind) {
            (0, 0) => {}
            (ahead, 0) => lines.push(format!("{} por delante", commits(ahead))),
            (0, behind) => lines.push(format!("{} por detrás", commits(behind))),
            (ahead, behind) => {
                lines.push(format!(
                    "{} por delante y {behind} por detrás",
                    commits(ahead)
                ));
            }
        }
    }
    if let Some(problem) = problem {
        lines.push(capitalized(&one_line(problem)));
    }
    if let Some(folder) = &session.folder {
        lines.push(format!(
            "Carpeta {}",
            one_line(&folder.display().to_string())
        ));
    }
    lines
}

/// Lo que se dice de una carpeta sin sesión: su nombre, y lo que sale al pasar el ratón.
pub(crate) fn told_folder(row: &FolderRow) -> Told {
    let how = match row.state {
        State::Unfinished => "Termigod se cerró mientras la hacía",
        State::Broken => "Le faltan archivos, y solo se puede quitar",
        State::Ready | State::Busy | State::Missing => "No es de ninguna sesión",
    };
    let branch = row.branch.as_ref().map(|branch| format!("Rama {branch}"));
    let path = one_line(&row.id.path.display().to_string());
    let details = [
        Some(format!("Repositorio {}", row.repository)),
        branch,
        Some(format!("Carpeta {path}")),
    ];
    Told {
        name: format!("{}, {}, {}", row.name, row.repository, row.how()),
        title: row.name.to_string(),
        status: how.to_owned(),
        details: details.into_iter().flatten().collect(),
    }
}

/// Las que esperan, para el botón de la cabecera.
pub(crate) fn waiting_label(count: usize) -> Option<String> {
    match count {
        0 => None,
        1 => Some("1 espera respuesta".to_owned()),
        count => Some(format!("{count} esperan respuesta")),
    }
}

/// Lo que se le dice a quien oye la app, esté donde esté: que alguna se ha puesto a esperar.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Announcement {
    /// Distinto en cada uno: dos seguidos con las mismas palabras se oyen los dos.
    pub(crate) number: u64,
    /// Vacío si no hay nada que decir.
    pub(crate) text: String,
    /// De cuáles habla.
    about: Vec<SessionId>,
}

impl Announcement {
    /// Ha llegado `now` detrás de `before`. Da si lo que hay que decir es otra cosa.
    ///
    /// Cuenta cuáles esperan, y no cuántas: si una deja de esperar y otra empieza, son las mismas
    /// y hay algo nuevo; y si solo queda una menos, no lo hay.
    pub(crate) fn follow(&mut self, before: &Sessions, now: &Sessions) -> bool {
        let new = now.waiting.iter().copied();
        let new: Vec<_> = new.filter(|id| !before.waiting.contains(id)).collect();
        let is_over = self.about.iter().any(|id| !now.waiting.contains(id));
        if new.is_empty() && !is_over {
            return false;
        }
        self.text = match new.as_slice() {
            // Lo de antes ya no es verdad.
            [] => String::new(),
            [one] => {
                let name = now.get(*one).map(|session| quoted(&session.name));
                format!("{} espera respuesta", name.unwrap_or_default())
            }
            _ => format!("{} sesiones esperan respuesta", now.waiting.len()),
        };
        self.number += u64::from(!new.is_empty());
        self.about = new;
        true
    }
}
