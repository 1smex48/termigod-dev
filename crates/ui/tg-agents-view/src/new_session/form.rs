//! Lo que se decide en el cuadro: con qué agente, dónde y desde qué rama, qué falta para poder
//! crear la sesión y qué se va a ejecutar.
//!
//! Sin ventana: entran lo que ha elegido el usuario ([`Choice`]) y lo que ha dicho el núcleo
//! ([`Known`]), y salen palabras ([`Shown`]).

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::SharedString;
use tg_core::session::{
    Access, AgentId, FolderInfo, FoundAgent, GitErrorKind, Phase, SessionInfo, Sessions,
};
use tg_settings::{LoadedSettings, ProgramName};
use tg_types::SessionId;
use tg_ui::names::{name, one_line, quoted};

use crate::pieces::{AgentLine, Mark, told};
use crate::rows::folder_name;

/// Dónde trabaja una sesión.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Place {
    /// En una carpeta y una rama hechas para ella.
    Own,
    /// En la que ha elegido el usuario.
    Folder,
}

/// Lo que ha elegido el usuario. El nombre no está: lo tiene su campo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Choice {
    pub(crate) agent: Option<AgentId>,
    /// Vacía si no hay ninguna.
    pub(crate) folder: PathBuf,
    /// Si la quiere en su propia carpeta. No cambia sola porque en esta no se pueda: al elegir
    /// otra en la que sí, vuelve a valer.
    pub(crate) wants_own: bool,
    /// En esta carpeta trabaja en ella, aunque quiera otra cosa para las demás: no se podía hacer
    /// una propia y lo ha dicho, o así fue la última vez.
    settles: bool,
    /// La rama de la que sale, por su nombre entero, si no es la de ahora.
    pub(crate) from: Option<String>,
}

impl Default for Choice {
    fn default() -> Self {
        Self {
            agent: None,
            folder: PathBuf::new(),
            wants_own: true,
            settles: false,
            from: None,
        }
    }
}

impl Choice {
    /// Pone otra carpeta. La rama que se hubiera elegido era de la de antes, aunque en esta haya
    /// una que se llame igual.
    pub(crate) fn set_folder(&mut self, folder: PathBuf) {
        if self.folder != folder {
            self.folder = folder;
            self.settles = false;
            self.from = None;
        }
    }

    /// Lo que ha elegido el usuario en «Dónde trabaja».
    pub(crate) fn set_place(&mut self, place: Place, known: &Known) {
        match place {
            Place::Own => (self.wants_own, self.settles) = (true, false),
            // La otra no se podía elegir: vale para esta carpeta, y no para las demás.
            Place::Folder if known.obstacle(&self.folder).is_some() => self.settles = true,
            Place::Folder => self.wants_own = false,
        }
    }

    /// Pone lo que falte de lo de la última vez.
    pub(crate) fn fill(&mut self, last: Self) {
        self.agent = self.agent.take().or(last.agent);
        if self.folder.as_os_str().is_empty() {
            self.folder = last.folder;
            self.settles = last.settles;
        }
    }
}

/// Por qué una sesión no puede ir en su propia carpeta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Obstacle {
    NoRepository,
    NoCommits,
    /// Git no ha podido mirarla.
    Unknown,
}

impl Obstacle {
    fn text(self) -> &'static str {
        match self {
            Self::NoRepository => "Hace falta un repositorio de git.",
            Self::NoCommits => "Hace falta algo guardado en git: un primer commit.",
            Self::Unknown => "No se puede mientras git no pueda mirar la carpeta.",
        }
    }
}

/// Lo que ha dicho el núcleo.
#[derive(Debug, Clone, Default)]
pub(crate) struct Known {
    pub(crate) photo: Arc<Sessions>,
    pub(crate) settings: Arc<LoadedSettings>,
    /// `None` si todavía no los ha buscado.
    pub(crate) agents: Option<Vec<FoundAgent>>,
    /// Se ha caído quien lleva las sesiones.
    pub(crate) is_down: bool,
    /// Lo último que ha dicho de una carpeta, y de cuál.
    pub(crate) looked: Option<(PathBuf, Result<FolderInfo, String>)>,
    /// Se ha vuelto a preguntar por ella: lo de antes se ve, y no vale para crear.
    pub(crate) is_looking: bool,
}

impl Known {
    /// Lo de la sesión más nueva. `None` si no hay ninguna.
    ///
    /// Si no iba en su propia carpeta no se sabe si se eligió o es que allí no se podía, así que
    /// vale solo para esa: en otra, lo de serie, que es lo que no toca nada del usuario.
    pub(crate) fn last_choice(&self) -> Option<Choice> {
        let last = self.photo.list.last()?;
        Some(Choice {
            agent: Some(last.agent.clone()),
            folder: folder_of(last).to_owned(),
            settles: !last.own_folder,
            ..Choice::default()
        })
    }

    /// Las carpetas en las que hay sesiones, de la más reciente a la más antigua.
    pub(crate) fn projects(&self) -> Vec<PathBuf> {
        let mut projects = Vec::new();
        for session in self.photo.list.iter().rev() {
            let folder = folder_of(session);
            if !projects.iter().any(|one| one == folder) {
                projects.push(folder.to_owned());
            }
        }
        projects
    }

    /// El primero que se puede usar.
    pub(crate) fn first_agent(&self) -> Option<AgentId> {
        let usable = self.agents.iter().flatten().find(|one| one.found.is_ok());
        usable.map(|one| one.agent.id.clone())
    }

    /// Lo que se sabe de `folder`, y no de otra.
    fn info(&self, folder: &Path) -> Option<&Result<FolderInfo, String>> {
        let (of, found) = self.looked.as_ref()?;
        (of == folder).then_some(found)
    }

    fn obstacle(&self, folder: &Path) -> Option<Obstacle> {
        let info = self.info(folder)?.as_ref().ok()?;
        match &info.repository {
            _ if info.problem.is_some() => Some(Obstacle::Unknown),
            None => Some(Obstacle::NoRepository),
            Some(repository) => {
                let has_commits = repository.head.commit.is_some();
                (!has_commits).then_some(Obstacle::NoCommits)
            }
        }
    }

    /// Dónde trabajaría. `None` si lo tiene que decir el usuario.
    ///
    /// **Si git no ha podido mirar la carpeta no se pasa solo a la del proyecto**: puede llegar
    /// mientras se escribe el nombre, y el agente se pondría a cambiar lo que hay a medias.
    pub(crate) fn place(&self, choice: &Choice) -> Option<Place> {
        if !choice.wants_own || choice.settles {
            return Some(Place::Folder);
        }
        match self.obstacle(&choice.folder) {
            None => Some(Place::Own),
            Some(Obstacle::NoRepository | Obstacle::NoCommits) => Some(Place::Folder),
            Some(Obstacle::Unknown) => None,
        }
    }

    /// Las ramas de las que puede salir, si va en su carpeta. Delante, la de ahora.
    pub(crate) fn branches(&self, choice: &Choice) -> Option<Branches> {
        if self.place(choice) != Some(Place::Own) {
            return None;
        }
        let info = self.info(&choice.folder)?.as_ref().ok()?;
        let head = &info.repository.as_ref()?.head;
        // Una que no es texto no se encuentra por su nombre: sale del commit en el que está.
        let is_text = |name: &String| !name.contains(char::REPLACEMENT_CHARACTER);
        let current = head.branch.as_ref().filter(|name| is_text(name));
        // Se manda la que se enseña: si mientras tanto cambia la de la carpeta, no se nota.
        let current = current.map(|name| format!("refs/heads/{name}"));
        let title = head.branch.as_ref().map_or_else(
            || "El commit de ahora".to_owned(),
            |branch| format!("{}, la de ahora", name(branch)),
        );
        let first = BranchItem {
            title: title.into(),
            value: current.clone(),
        };
        let others = info.branches.iter();
        let others = others
            .filter(|one| is_text(&one.full_name) && Some(&one.full_name) != current.as_ref());
        let others = others.map(|one| BranchItem {
            title: name(one.name()).into(),
            value: Some(one.full_name.clone()),
        });
        let items: Vec<_> = std::iter::once(first).chain(others).collect();
        let is_chosen = |one: &BranchItem| choice.from.is_some() && one.value == choice.from;
        // La que ya no está vuelve a la de ahora.
        let chosen = items.iter().position(is_chosen).unwrap_or(0);
        Some(Branches { items, chosen })
    }

    fn agent_name(&self, id: &AgentId) -> String {
        let found = self.agents.iter().flatten();
        let mut found = found.filter(|one| one.agent.id == *id);
        let found = found.next().map(|one| &one.agent.name);
        let seen = self.photo.list.iter().rev().find(|one| one.agent == *id);
        let known = found.or(seen.map(|session| &session.agent_name));
        name(known.map_or(id.as_str(), String::as_str))
    }
}

/// La carpeta que se eligió para esa sesión: con la suya propia, la del proyecto; sin ella, en la
/// que trabaja, que puede ser una de dentro.
fn folder_of(session: &SessionInfo) -> &Path {
    let own = session.folder.as_ref().filter(|_| !session.own_folder);
    own.unwrap_or(&session.project)
}

/// Una rama de la lista.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BranchItem {
    pub(crate) title: SharedString,
    /// Lo que se le manda al núcleo. `None`: el commit en el que está la carpeta.
    pub(crate) value: Option<String>,
}

/// Las ramas, y cuál está elegida.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Branches {
    pub(crate) items: Vec<BranchItem>,
    pub(crate) chosen: usize,
}

impl Branches {
    /// Lo que se le manda al núcleo.
    pub(crate) fn from(&self) -> Option<String> {
        self.items.get(self.chosen)?.value.clone()
    }
}

/// Un agente de la lista.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AgentOption {
    pub(crate) id: AgentId,
    pub(crate) line: AgentLine,
    pub(crate) can_be_chosen: bool,
}

/// Una de las dos de «Dónde trabaja».
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PlaceOption {
    pub(crate) place: Place,
    pub(crate) title: &'static str,
    pub(crate) note: &'static str,
    pub(crate) can_be_chosen: bool,
}

/// Cómo de bien va algo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mood {
    Fine,
    Doubtful,
    Wrong,
}

/// Lo que se dice de la carpeta, debajo de su campo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FolderNote {
    pub(crate) text: String,
    pub(crate) mood: Mood,
}

/// Algo de los ajustes que se va a ejecutar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Run {
    pub(crate) label: String,
    /// Entero, y con lo que no se ve a la vista.
    pub(crate) text: String,
    /// Qué partes del texto son el código de algo que no se ve: `\n` escrito así es otra cosa.
    pub(crate) codes: Vec<Range<usize>>,
}

impl Run {
    fn new(label: String) -> Self {
        Self {
            label,
            text: String::new(),
            codes: Vec::new(),
        }
    }

    /// Añade un texto que se va a ejecutar, con lo que no se ve escrito con su código: un salto de
    /// línea, o un carácter que da la vuelta a lo que tiene detrás.
    fn push(&mut self, text: &str) {
        // Entero: los hay que solo se ven con los que llevan al lado, como los de un emoji.
        let is_plain = one_line(text) == text;
        for letter in text.chars() {
            let alone = letter.to_string();
            if is_plain || letter == ' ' || one_line(&alone) == alone {
                self.text.push(letter);
            } else {
                let start = self.text.len();
                self.text.extend(letter.escape_default());
                self.codes.push(start..self.text.len());
            }
        }
    }

    /// Añade un argumento, como se escribiría: con comillas si no se vería dónde empieza y dónde
    /// acaba.
    fn push_arg(&mut self, arg: &str) {
        if !self.text.is_empty() {
            self.text.push(' ');
        }
        if arg.is_empty() || arg.contains(char::is_whitespace) {
            self.push(&format!("\"{arg}\""));
        } else {
            self.push(arg);
        }
    }
}

/// Dónde se arregla lo que impide crear.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Spot {
    Agents,
    /// El botón de elegir la carpeta.
    Choose,
    /// El campo de la carpeta.
    Folder,
    Places,
}

/// Lo que impide crear.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Blocker {
    pub(crate) text: String,
    /// `None` si no se arregla aquí: hay que esperar, o cerrar la app.
    pub(crate) spot: Option<Spot>,
}

impl Blocker {
    fn new(text: impl Into<String>, spot: impl Into<Option<Spot>>) -> Self {
        Self {
            text: text.into(),
            spot: spot.into(),
        }
    }
}

/// Todo lo que se ve, ya en palabras. Dos iguales se pintan igual.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Shown {
    /// Lo que pone el campo del nombre si está vacío.
    pub(crate) name_hint: String,
    pub(crate) agents: Vec<AgentOption>,
    pub(crate) agent: Option<usize>,
    /// Si todavía no se sabe qué agentes hay.
    pub(crate) is_searching: bool,
    /// Lo que hay que saber de todos juntos.
    pub(crate) agents_note: Option<&'static str>,
    pub(crate) folder_note: Option<FolderNote>,
    /// Si se puede volver a mirar la carpeta, porque ahora no ha ido bien.
    pub(crate) can_look_again: bool,
    pub(crate) places: Vec<PlaceOption>,
    pub(crate) place: Option<usize>,
    pub(crate) branches: Option<Branches>,
    pub(crate) runs: Vec<Run>,
    /// Que va a trabajar donde el usuario no había dicho, si es así.
    pub(crate) caution: Option<&'static str>,
    pub(crate) blocker: Option<Blocker>,
    /// Por dónde va, si se está creando.
    pub(crate) progress: Option<String>,
    /// Por qué no se ha podido crear la última vez.
    pub(crate) error: Option<String>,
}

impl Shown {
    /// `pending` es la que se está creando, si se está creando alguna.
    pub(crate) fn of(
        choice: &Choice,
        known: &Known,
        pending: Option<SessionId>,
        error: Option<&str>,
    ) -> Self {
        let agents = agents(choice, known);
        let is_agent = |one: &AgentOption| Some(&one.id) == choice.agent.as_ref();
        let place = known.place(choice);
        let places = places(known.obstacle(&choice.folder));
        let folder_note = folder_note(choice, known);
        let is_fine = |note: &FolderNote| note.mood == Mood::Fine;
        let is_moved = choice.wants_own && !choice.settles && place == Some(Place::Folder);
        Self {
            name_hint: name_hint(&choice.folder),
            agent: agents.iter().position(is_agent),
            is_searching: known.agents.is_none() && !known.is_down,
            agents_note: agents_note(known),
            agents,
            can_look_again: folder_note.as_ref().is_some_and(|note| !is_fine(note)),
            folder_note,
            place: place.and_then(|place| places.iter().position(|one| one.place == place)),
            places,
            branches: known.branches(choice),
            runs: runs(choice, known, place),
            caution: is_moved.then_some("Trabajará en tu carpeta, sobre tus archivos."),
            blocker: blocker(choice, known, place),
            progress: pending.map(|session| progress(known, session)),
            error: error.map(told),
        }
    }

    pub(crate) fn is_creating(&self) -> bool {
        self.progress.is_some()
    }

    /// Si se puede crear ahora.
    pub(crate) fn can_create(&self) -> bool {
        self.blocker.is_none() && !self.is_creating()
    }
}

fn name_hint(folder: &Path) -> String {
    if folder.as_os_str().is_empty() {
        "En blanco, se llama como la carpeta".to_owned()
    } else {
        format!("En blanco, se llama {}", quoted(&folder_name(folder)))
    }
}

fn agents(choice: &Choice, known: &Known) -> Vec<AgentOption> {
    let Some(agents) = &known.agents else {
        // Buscarlos tarda, y con el de la última vez se puede ir empezando: si ya no está, lo dirá
        // el núcleo.
        let last = choice.agent.as_ref().map(|id| AgentOption {
            id: id.clone(),
            line: AgentLine {
                mark: Mark::Fine,
                name: known.agent_name(id),
                note: Some("El de la última vez".to_owned()),
            },
            can_be_chosen: true,
        });
        return last.into_iter().collect();
    };
    let agents = agents.iter().map(|one| AgentOption {
        id: one.agent.id.clone(),
        line: AgentLine::in_two(one),
        can_be_chosen: one.found.is_ok(),
    });
    agents.collect()
}

fn agents_note(known: &Known) -> Option<&'static str> {
    let none = "No se puede usar ninguno. Instala uno y vuelve a abrir este cuadro; si no sale, \
                cierra Termigod y vuelve a abrirlo.";
    match &known.agents {
        None => (!known.is_down).then_some("Buscando agentes…"),
        Some(_) => known.first_agent().is_none().then_some(none),
    }
}

fn folder_note(choice: &Choice, known: &Known) -> Option<FolderNote> {
    if choice.folder.as_os_str().is_empty() || known.is_down {
        return None;
    }
    let fine = |text: String| (text, Mood::Fine);
    let (text, mood) = match known.info(&choice.folder) {
        None => fine("Mirando la carpeta…".to_owned()),
        Some(Err(why)) => (told(why), Mood::Wrong),
        Some(Ok(info)) => match (&info.problem, &info.repository) {
            (Some(problem), _) => {
                let mut text = told(&problem.to_string());
                if problem.kind() == GitErrorKind::NotFound {
                    text += " Si lo instalas, cierra Termigod y vuelve a abrirlo.";
                }
                (text, Mood::Doubtful)
            }
            (None, None) => fine("No está en ningún repositorio de git.".to_owned()),
            (None, Some(repository)) => {
                fine(match (&repository.head.commit, &repository.head.branch) {
                    (None, _) => "Repositorio de git, todavía sin ningún commit.".to_owned(),
                    (Some(_), Some(branch)) => {
                        format!("Repositorio de git, en la rama {}.", name(branch))
                    }
                    (Some(_), None) => "Repositorio de git, en un commit suelto.".to_owned(),
                })
            }
        },
    };
    Some(FolderNote { text, mood })
}

fn places(obstacle: Option<Obstacle>) -> Vec<PlaceOption> {
    let own = "Una copia del proyecto solo para ella, con lo último guardado en git. Lo que tengas \
               a medias se queda en la tuya.";
    vec![
        PlaceOption {
            place: Place::Own,
            title: "En su propia carpeta y su rama",
            note: obstacle.map_or(own, Obstacle::text),
            can_be_chosen: obstacle.is_none(),
        },
        PlaceOption {
            place: Place::Folder,
            title: "En la carpeta del proyecto",
            note: "Toca tus archivos, también los que tengas a medias.",
            can_be_chosen: true,
        },
    ]
}

/// Lo que sale de los ajustes y se va a ejecutar. **Se enseña antes de crear, entero.**
fn runs(choice: &Choice, known: &Known, place: Option<Place>) -> Vec<Run> {
    let info = known
        .info(&choice.folder)
        .and_then(|info| info.as_ref().ok());
    let prepare = info.and_then(|info| info.prepare.as_ref());
    let prepare = prepare.filter(|_| place == Some(Place::Own)).map(|order| {
        let mut run = Run::new("Tus ajustes ejecutan antes".to_owned());
        run.push(order);
        run
    });
    let agent = choice.agent.as_ref().and_then(|id| {
        let agent = known.settings.settings.agents.get(id.as_str());
        let program = agent.program.as_ref().map(ProgramName::as_str);
        let mut run = Run::new(format!("Tus ajustes abren {} con", known.agent_name(id)));
        for part in program
            .into_iter()
            .chain(agent.args.iter().map(String::as_str))
        {
            run.push_arg(part);
        }
        (!run.text.is_empty()).then_some(run)
    });
    prepare.into_iter().chain(agent).collect()
}

fn blocker(choice: &Choice, known: &Known, place: Option<Place>) -> Option<Blocker> {
    if known.is_down {
        let text = "Las sesiones han dejado de funcionar. Cierra Termigod y vuelve a abrirlo.";
        return Some(Blocker::new(text, None));
    }
    match known.photo.access {
        Access::Own => {}
        Access::OtherApp => {
            let text = "Las sesiones las lleva otra ventana de Termigod.";
            return Some(Blocker::new(text, None));
        }
        Access::Loading => return Some(Blocker::new("Leyendo las sesiones guardadas…", None)),
    }
    if let Some(blocker) = agent_blocker(choice.agent.as_ref(), known) {
        return Some(blocker);
    }
    if choice.folder.as_os_str().is_empty() {
        return Some(Blocker::new("Falta la carpeta del proyecto.", Spot::Choose));
    }
    match known.info(&choice.folder) {
        Some(_) if known.is_looking => Some(Blocker::new("Mirando la carpeta…", None)),
        None => Some(Blocker::new("Mirando la carpeta…", None)),
        Some(Err(_)) => Some(Blocker::new("No se puede usar esa carpeta.", Spot::Folder)),
        Some(Ok(_)) if place.is_none() => {
            let text = "Git no ha podido mirar la carpeta. Elige dónde trabaja.";
            Some(Blocker::new(text, Spot::Places))
        }
        Some(Ok(_)) => None,
    }
}

/// Si el elegido ha dejado de valer **no se cambia por otro**: puede llegar mientras se escribe el
/// nombre, y se lanzaría uno que no se ha pedido.
fn agent_blocker(agent: Option<&AgentId>, known: &Known) -> Option<Blocker> {
    let blocked = |text: String| Some(Blocker::new(text, Spot::Agents));
    let Some(agents) = &known.agents else {
        return match agent {
            None => Some(Blocker::new("Buscando agentes…", None)),
            Some(_) => None,
        };
    };
    let found = agents.iter().find(|one| Some(&one.agent.id) == agent);
    match found {
        Some(one) if one.found.is_ok() => None,
        _ if known.first_agent().is_none() => Some(Blocker::new(
            "No hay ningún agente que se pueda usar.",
            None,
        )),
        Some(one) => blocked(format!(
            "{} no se puede usar. Elige otro.",
            name(&one.agent.name)
        )),
        None => blocked("Elige un agente.".to_owned()),
    }
}

fn progress(known: &Known, session: SessionId) -> String {
    match known.photo.get(session) {
        // Todavía no ha salido en la foto, o acaba de salir de ella porque ha fallado.
        None => "Creando…".to_owned(),
        Some(session) if session.phase == Phase::Creating => "Preparando su carpeta…".to_owned(),
        Some(session) => format!("Lanzando {}…", name(&session.agent_name)),
    }
}

#[cfg(test)]
mod tests;
