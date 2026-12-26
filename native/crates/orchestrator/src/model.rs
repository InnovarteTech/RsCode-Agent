//! The sidebar's tree: folders the user makes to organize, nested as deep as they like, holding projects. A project
//! points at a directory anywhere on disk and has its agents; a folder is only a name. Loose terminals belong to no
//! project. Every change is a method here, so the sidebar and the MCP server make the same one.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Projects get one of this many tile colors, in turn.
pub const TILE_COLORS: u8 = 8;
/// The longest title or name kept, in characters.
const MAX_NAME: usize = 80;

macro_rules! id {
    ($name:ident) => {
        #[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub u64);

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                self.0.fmt(f)
            }
        }
    };
}

id!(FolderId);
id!(ProjectId);
id!(AgentId);
id!(SavedId);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentKind {
    Claude,
    Codex,
    Terminal,
}

impl AgentKind {
    pub fn label(self) -> &'static str {
        match self {
            AgentKind::Claude => "Claude Code",
            AgentKind::Codex => "Codex",
            AgentKind::Terminal => "Terminal",
        }
    }
}

/// What a click on a project opens when none of its agents is running.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OpenWith {
    #[default]
    Claude,
    Codex,
    Terminal,
    /// The agent or the editor that was in front when the project was left.
    Last,
}

/// Which side of a project is in front.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Agent,
    Code,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Agent {
    pub id: AgentId,
    pub kind: AgentKind,
    /// Empty until the first prompt or a rename.
    #[serde(default)]
    pub title: String,
    /// True once the user named it: a prompt no longer changes the title.
    #[serde(default)]
    pub renamed: bool,
    /// The CLI's own id of the conversation.
    #[serde(default)]
    pub session: Option<String>,
    /// The conversation has a first prompt, so the CLI has it on disk and can resume it.
    #[serde(default)]
    pub resumable: bool,
    /// Loose terminals start here; an agent of a project starts in its directory.
    #[serde(default)]
    pub cwd: Option<PathBuf>,
    /// The command a terminal was opened with, typed into its shell.
    #[serde(default)]
    pub command: Option<String>,
    /// The command ran once: when the terminal comes back it is typed, and the user presses Enter.
    #[serde(default)]
    pub ran: bool,
}

/// A command the user keeps to open a terminal with, such as the way into a database or a server.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Saved {
    pub id: SavedId,
    pub name: String,
    pub command: String,
}

impl Agent {
    pub fn display_title(&self) -> &str {
        match self.title.as_str() {
            "" => self.kind.label(),
            title => title,
        }
    }
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Project {
    pub id: ProjectId,
    pub name: String,
    pub path: PathBuf,
    #[serde(default)]
    pub color: u8,
    #[serde(default)]
    pub open_with: OpenWith,
    #[serde(default)]
    pub mode: Mode,
    #[serde(default)]
    pub agents: Vec<Agent>,
    /// The agent in front, an id of `agents`.
    #[serde(default)]
    pub active: Option<AgentId>,
    #[serde(default)]
    pub saved: Vec<Saved>,
}

impl Project {
    pub fn agent(&self, id: AgentId) -> Option<&Agent> {
        self.agents.iter().find(|agent| agent.id == id)
    }

    /// The two letters on the project's tile: the first of the first two words, or the first two letters.
    pub fn initials(&self) -> String {
        let mut words = self.name.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty());
        let first: Vec<char> = words.next().unwrap_or("?").chars().collect();
        let second = words.next().and_then(|word| word.chars().next()).or(first.get(1).copied());
        first.first().copied().into_iter().chain(second).flat_map(char::to_uppercase).collect()
    }
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Folder {
    pub id: FolderId,
    pub name: String,
    #[serde(default)]
    pub collapsed: bool,
    #[serde(default)]
    pub items: Vec<Item>,
}

/// What a folder holds, in the order the user gave it.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Item {
    Folder(Folder),
    Project(Project),
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ItemId {
    Folder(FolderId),
    Project(ProjectId),
}

impl Item {
    pub fn id(&self) -> ItemId {
        match self {
            Item::Folder(folder) => ItemId::Folder(folder.id),
            Item::Project(project) => ItemId::Project(project.id),
        }
    }
}

/// Where a moved or a new item goes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Place {
    /// Last in a folder, or last in the sidebar with none.
    Into(Option<FolderId>),
    Before(ItemId),
    After(ItemId),
}

/// A row of the sidebar's tree, outside its collapsed folders.
#[derive(Clone, Copy, Debug)]
pub enum Row<'a> {
    Folder(&'a Folder),
    Project(&'a Project),
}

/// What the hub keeps between runs.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Hub {
    #[serde(default)]
    pub items: Vec<Item>,
    /// Terminals and agents that belong to no project.
    #[serde(default)]
    pub loose: Vec<Agent>,
    /// Terminals saved for no project, offered in all of them.
    #[serde(default)]
    pub saved: Vec<Saved>,
    #[serde(default)]
    pub active: Option<ProjectId>,
    #[serde(default)]
    pub sidebar_hidden: bool,
    #[serde(default)]
    next_id: u64,
    #[serde(default)]
    next_color: u8,
}

#[derive(Clone, PartialEq, Debug)]
pub struct NotFound(pub String);

impl std::fmt::Display for NotFound {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// One line, trimmed, at most `MAX_NAME` characters.
pub fn clean_name(text: &str) -> String {
    let line = text.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or_default();
    let visible = line.chars().filter(|c| !c.is_control());
    let mut name: String = visible.clone().take(MAX_NAME).collect();
    if visible.count() > MAX_NAME {
        name.pop();
        name.truncate(name.trim_end().len());
        name.push('…');
    }
    name
}

fn walk<'a>(items: &'a [Item], visit: &mut impl FnMut(&'a Item)) {
    for item in items {
        visit(item);
        if let Item::Folder(folder) = item {
            walk(&folder.items, visit);
        }
    }
}

fn walk_projects<'a>(items: &'a mut [Item], visit: &mut impl FnMut(&'a mut Project)) {
    for item in items {
        match item {
            Item::Folder(folder) => walk_projects(&mut folder.items, visit),
            Item::Project(project) => visit(project),
        }
    }
}

fn find_folder(items: &mut Vec<Item>, id: FolderId) -> Option<&mut Folder> {
    items.iter_mut().find_map(|item| match item {
        Item::Folder(folder) => match folder.id == id {
            true => Some(folder),
            false => find_folder(&mut folder.items, id),
        },
        Item::Project(_) => None,
    })
}

/// The list that holds `id`, and its place there.
fn find_item(items: &mut Vec<Item>, id: ItemId) -> Option<(&mut Vec<Item>, usize)> {
    if let Some(index) = items.iter().position(|item| item.id() == id) {
        return Some((items, index));
    }
    items.iter_mut().find_map(|item| match item {
        Item::Folder(folder) => find_item(&mut folder.items, id),
        Item::Project(_) => None,
    })
}

fn rows_of<'a>(items: &'a [Item], depth: usize, all: bool, rows: &mut Vec<(usize, Row<'a>)>) {
    for item in items {
        match item {
            Item::Folder(folder) => {
                rows.push((depth, Row::Folder(folder)));
                if all || !folder.collapsed {
                    rows_of(&folder.items, depth + 1, all, rows);
                }
            }
            Item::Project(project) => rows.push((depth, Row::Project(project))),
        }
    }
}

impl Hub {
    fn next_id(&mut self) -> u64 {
        // A file edited by hand can hold ids above the counter.
        let saved = self.saved.iter().chain(self.projects().flat_map(|project| &project.saved)).map(|saved| saved.id.0);
        let mut used = self.agents().map(|(_, agent)| agent.id.0).chain(saved).max().unwrap_or(0);
        walk(&self.items, &mut |item| {
            used = used.max(match item.id() {
                ItemId::Folder(id) => id.0,
                ItemId::Project(id) => id.0,
            });
        });
        self.next_id = self.next_id.max(used) + 1;
        self.next_id
    }

    /// The tree as rows with their depth: without what collapsed folders hold, or with `all`.
    pub fn rows(&self, all: bool) -> Vec<(usize, Row<'_>)> {
        let mut rows = Vec::new();
        rows_of(&self.items, 0, all, &mut rows);
        rows
    }

    pub fn projects(&self) -> impl Iterator<Item = &Project> {
        let mut projects = Vec::new();
        walk(&self.items, &mut |item| {
            if let Item::Project(project) = item {
                projects.push(project);
            }
        });
        projects.into_iter()
    }

    fn projects_mut(&mut self) -> impl Iterator<Item = &mut Project> {
        let mut projects = Vec::new();
        walk_projects(&mut self.items, &mut |project| projects.push(project));
        projects.into_iter()
    }

    pub fn project(&self, id: ProjectId) -> Option<&Project> {
        self.projects().find(|project| project.id == id)
    }

    pub fn project_mut(&mut self, id: ProjectId) -> Option<&mut Project> {
        self.projects_mut().find(|project| project.id == id)
    }

    pub fn project_at(&self, path: &Path) -> Option<&Project> {
        self.projects().find(|project| project.path == path)
    }

    /// The project whose directory holds `path`, the deepest one when they are nested.
    pub fn project_containing(&self, path: &Path) -> Option<&Project> {
        self.projects().filter(|project| path.starts_with(&project.path)).max_by_key(|project| project.path.components().count())
    }

    /// Every agent with its project, loose ones last and with none.
    pub fn agents(&self) -> impl Iterator<Item = (Option<&Project>, &Agent)> {
        let projects = self.projects().flat_map(|project| project.agents.iter().map(move |agent| (Some(project), agent)));
        projects.chain(self.loose.iter().map(|agent| (None, agent)))
    }

    pub fn agent(&self, id: AgentId) -> Option<(Option<&Project>, &Agent)> {
        self.agents().find(|(_, agent)| agent.id == id)
    }

    pub fn agent_mut(&mut self, id: AgentId) -> Option<&mut Agent> {
        if let Some(index) = self.loose.iter().position(|agent| agent.id == id) {
            return self.loose.get_mut(index);
        }
        self.projects_mut().flat_map(|project| &mut project.agents).find(|agent| agent.id == id)
    }

    pub fn folder(&self, id: FolderId) -> Option<&Folder> {
        self.rows(true).into_iter().find_map(|(_, row)| match row {
            Row::Folder(folder) if folder.id == id => Some(folder),
            _ => None,
        })
    }

    pub fn folder_mut(&mut self, id: FolderId) -> Option<&mut Folder> {
        find_folder(&mut self.items, id)
    }

    /// The names of the folders around an item, outermost first.
    pub fn folders_around(&self, id: ItemId) -> Vec<&Folder> {
        fn search<'a>(items: &'a [Item], id: ItemId, path: &mut Vec<&'a Folder>) -> bool {
            items.iter().any(|item| {
                if item.id() == id {
                    return true;
                }
                let Item::Folder(folder) = item else { return false };
                path.push(folder);
                let found = search(&folder.items, id, path);
                if !found {
                    path.pop();
                }
                found
            })
        }
        let mut path = Vec::new();
        search(&self.items, id, &mut path);
        path
    }

    /// A new folder, last in `parent`. Two folders of one parent never share a name: that one is returned.
    pub fn add_folder(&mut self, name: &str, parent: Option<FolderId>) -> Option<FolderId> {
        let name = clean_name(name);
        let siblings = match parent {
            Some(parent) => &self.folder(parent)?.items,
            None => &self.items,
        };
        let same = siblings.iter().find_map(|item| match item {
            Item::Folder(folder) if folder.name.to_lowercase() == name.to_lowercase() => Some(folder.id),
            _ => None,
        });
        if name.is_empty() || same.is_some() {
            return same;
        }
        let id = FolderId(self.next_id());
        self.insert(Item::Folder(Folder { id, name, collapsed: false, items: Vec::new() }), Place::Into(parent));
        Some(id)
    }

    /// The folder at a path such as `Clientes/Loja`, with every folder on the way made when it is missing. An empty
    /// path is the sidebar itself.
    pub fn folder_at(&mut self, path: &str) -> Option<FolderId> {
        path.split('/').map(str::trim).filter(|name| !name.is_empty()).fold(None, |parent, name| self.add_folder(name, parent).or(parent))
    }

    pub fn rename_folder(&mut self, id: FolderId, name: &str) {
        let name = clean_name(name);
        if let Some(folder) = self.folder_mut(id).filter(|_| !name.is_empty()) {
            folder.name = name;
        }
    }

    /// Takes a folder out of the sidebar; what it holds takes its place.
    pub fn remove_folder(&mut self, id: FolderId) {
        let Some((items, index)) = find_item(&mut self.items, ItemId::Folder(id)) else { return };
        if let Item::Folder(folder) = items.remove(index) {
            items.splice(index..index, folder.items);
        }
    }

    /// Adds the directory as a project, or returns the one that already has it, moved to `folder` when one is named.
    pub fn add_project(&mut self, path: &Path, folder: Option<FolderId>) -> ProjectId {
        if let Some(id) = self.project_at(path).map(|project| project.id) {
            if folder.is_some() {
                self.move_item(ItemId::Project(id), Place::Into(folder));
            }
            return id;
        }
        let id = ProjectId(self.next_id());
        let name = path.file_name().map_or_else(|| path.to_string_lossy().into_owned(), |name| name.to_string_lossy().into_owned());
        let color = self.next_color % TILE_COLORS;
        self.next_color = (color + 1) % TILE_COLORS;
        let project = Project { id, name, path: path.to_owned(), color, open_with: OpenWith::default(), mode: Mode::default(), agents: Vec::new(), active: None, saved: Vec::new() };
        self.insert(Item::Project(project), Place::Into(folder));
        id
    }

    pub fn rename_project(&mut self, id: ProjectId, name: &str) {
        let name = clean_name(name);
        if let Some(project) = self.project_mut(id).filter(|_| !name.is_empty()) {
            project.name = name;
        }
    }

    /// Puts `item` in place, or last in the sidebar when the place is gone, so nothing is ever lost.
    fn insert(&mut self, item: Item, place: Place) {
        let (items, index) = match place {
            Place::Into(Some(id)) if self.folder(id).is_some() => {
                let items = self.folder_mut(id).map(|folder| &mut folder.items);
                let Some(items) = items else { return };
                let end = items.len();
                (items, end)
            }
            Place::Before(id) | Place::After(id) if find_item(&mut self.items, id).is_some() => {
                let Some((items, index)) = find_item(&mut self.items, id) else { return };
                (items, index + usize::from(matches!(place, Place::After(_))))
            }
            _ => {
                let end = self.items.len();
                (&mut self.items, end)
            }
        };
        items.insert(index, item);
    }

    /// Moves a folder, with all it holds, or a project. False when it would land inside itself or is not there.
    pub fn move_item(&mut self, id: ItemId, place: Place) -> bool {
        let target = match place {
            Place::Into(None) => None,
            Place::Into(Some(folder)) => Some(ItemId::Folder(folder)),
            Place::Before(other) | Place::After(other) => Some(other),
        };
        if let Some(target) = target {
            let inside = matches!(id, ItemId::Folder(moved) if self.folders_around(target).iter().any(|folder| folder.id == moved));
            if target == id || inside || find_item(&mut self.items, target).is_none() {
                return false;
            }
        }
        let Some((items, index)) = find_item(&mut self.items, id) else { return false };
        let item = items.remove(index);
        self.insert(item, place);
        true
    }

    /// Takes the project out of the sidebar. Nothing on disk changes.
    pub fn remove_project(&mut self, id: ProjectId) -> Option<Project> {
        let (items, index) = find_item(&mut self.items, ItemId::Project(id))?;
        let Item::Project(project) = items.remove(index) else { return None };
        if self.active == Some(id) {
            self.active = None;
        }
        Some(project)
    }

    /// Adds an agent to a project, in front, or to the loose ones.
    pub fn add_agent(&mut self, project: Option<ProjectId>, kind: AgentKind) -> Option<AgentId> {
        let id = AgentId(self.next_id());
        let agent = Agent { id, kind, title: String::new(), renamed: false, session: None, resumable: false, cwd: None, command: None, ran: false };
        match project {
            Some(project) => {
                let project = self.project_mut(project)?;
                project.agents.push(agent);
                project.active = Some(id);
            }
            None => self.loose.push(agent),
        }
        Some(id)
    }

    /// The saved terminals a project offers with the project each runs in: its own, then those of no project.
    pub fn saved_for(&self, project: Option<ProjectId>) -> Vec<(Option<ProjectId>, &Saved)> {
        let own = project.and_then(|id| self.project(id)).into_iter().flat_map(|project| project.saved.iter().map(|saved| (Some(project.id), saved)));
        own.chain(self.saved.iter().map(|saved| (None, saved))).collect()
    }

    /// Saves a terminal for a project, or for all of them with none. One of the same name there gets the new command.
    pub fn save_terminal(&mut self, project: Option<ProjectId>, name: &str, command: &str) -> Option<SavedId> {
        let (name, command) = (clean_name(name), command.lines().map(str::trim).find(|line| !line.is_empty())?.to_owned());
        if name.is_empty() {
            return None;
        }
        let id = SavedId(self.next_id());
        let list = match project {
            Some(project) => &mut self.project_mut(project)?.saved,
            None => &mut self.saved,
        };
        if let Some(saved) = list.iter_mut().find(|saved| saved.name.to_lowercase() == name.to_lowercase()) {
            saved.command = command;
            return Some(saved.id);
        }
        list.push(Saved { id, name, command });
        Some(id)
    }

    pub fn forget_saved(&mut self, id: SavedId) {
        self.saved.retain(|saved| saved.id != id);
        for project in self.projects_mut() {
            project.saved.retain(|saved| saved.id != id);
        }
    }

    /// A new terminal that runs a saved one's command, called by its name.
    pub fn open_saved(&mut self, project: Option<ProjectId>, id: SavedId) -> Option<AgentId> {
        let (project, saved) = self.saved_for(project).into_iter().find(|(_, saved)| saved.id == id)?;
        let (name, command) = (saved.name.clone(), saved.command.clone());
        let agent = self.add_agent(project, AgentKind::Terminal)?;
        self.rename_agent(agent, &name);
        self.agent_mut(agent)?.command = Some(command);
        Some(agent)
    }

    /// Removes the agent; its right neighbor, or else its left one, takes the front.
    pub fn remove_agent(&mut self, id: AgentId) -> Option<Agent> {
        if let Some(index) = self.loose.iter().position(|agent| agent.id == id) {
            return Some(self.loose.remove(index));
        }
        let project = self.projects_mut().find(|project| project.agents.iter().any(|agent| agent.id == id))?;
        let index = project.agents.iter().position(|agent| agent.id == id)?;
        let agent = project.agents.remove(index);
        if project.active == Some(id) {
            project.active = project.agents.get(index).or(project.agents.last()).map(|agent| agent.id);
        }
        Some(agent)
    }

    pub fn rename_agent(&mut self, id: AgentId, title: &str) {
        let title = clean_name(title);
        if let Some(agent) = self.agent_mut(id) {
            agent.renamed = !title.is_empty();
            agent.title = title;
        }
    }

    /// Names an agent the user has not named after its first prompt.
    pub fn title_from_prompt(&mut self, id: AgentId, prompt: &str) {
        let title = clean_name(prompt);
        if let Some(agent) = self.agent_mut(id).filter(|agent| agent.title.is_empty() && !title.is_empty() && !title.starts_with('/')) {
            agent.title = title;
        }
    }

    /// Finds a project by what an agent calls it: its id, its path or its name, whatever the case.
    pub fn find_project(&self, reference: &str) -> Result<&Project, NotFound> {
        let reference = reference.trim();
        let by_id = reference.parse().ok().and_then(|id| self.project(ProjectId(id)));
        let by_path = || self.project_at(Path::new(reference));
        if let Some(project) = by_id.or_else(by_path) {
            return Ok(project);
        }
        let named: Vec<&Project> = self.projects().filter(|project| project.name.to_lowercase() == reference.to_lowercase()).collect();
        match named.as_slice() {
            [project] => Ok(project),
            [] => {
                let names: Vec<&str> = self.projects().map(|project| project.name.as_str()).collect();
                Err(NotFound(format!("Não há projeto \"{reference}\". Projetos: {}.", if names.is_empty() { "nenhum".to_owned() } else { names.join(", ") })))
            }
            many => {
                let paths: Vec<String> = many.iter().map(|project| format!("{} ({})", project.id, project.path.display())).collect();
                Err(NotFound(format!("Há mais de um projeto \"{reference}\"; use o id: {}.", paths.join(", "))))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hub() -> (Hub, ProjectId, ProjectId) {
        let mut hub = Hub::default();
        let folder = hub.folder_at("Clientes/Loja");
        let api = hub.add_project(Path::new("/code/loja-api"), folder);
        let site = hub.add_project(Path::new("/elsewhere/site"), None);
        (hub, api, site)
    }

    fn shown(hub: &Hub) -> Vec<String> {
        let row = |(depth, row): (usize, Row)| match row {
            Row::Folder(folder) => format!("{}{}/", " ".repeat(depth), folder.name),
            Row::Project(project) => format!("{}{}", " ".repeat(depth), project.name),
        };
        hub.rows(false).into_iter().map(row).collect()
    }

    #[test]
    fn folders_nest_and_hold_directories_from_anywhere() {
        let (mut hub, _, site) = hub();
        let loja = hub.folder_at("clientes / loja");
        hub.move_item(ItemId::Project(site), Place::Into(loja));
        assert_eq!(shown(&hub), ["Clientes/", " Loja/", "  loja-api", "  site"]);
        assert_eq!(hub.folders_around(ItemId::Project(site)).iter().map(|folder| folder.name.as_str()).collect::<Vec<_>>(), ["Clientes", "Loja"]);
        hub.folder_mut(loja.unwrap()).unwrap().collapsed = true;
        assert_eq!(shown(&hub), ["Clientes/", " Loja/"]);
        assert_eq!(hub.projects().count(), 2);
    }

    #[test]
    fn a_directory_is_added_once_and_moves_when_a_folder_is_named() {
        let (mut hub, api, _) = hub();
        let other = hub.add_folder("Pessoal", None);
        assert_eq!(hub.add_project(Path::new("/code/loja-api"), other), api);
        assert_eq!(hub.add_project(Path::new("/code/loja-api"), None), api);
        assert_eq!(shown(&hub), ["Clientes/", " Loja/", "site", "Pessoal/", " loja-api"]);
    }

    #[test]
    fn a_folder_never_moves_into_itself() {
        let (mut hub, api, site) = hub();
        let (clientes, loja) = (hub.folder_at("Clientes").unwrap(), hub.folder_at("Clientes/Loja").unwrap());
        let before = hub.clone();
        assert!(!hub.move_item(ItemId::Folder(clientes), Place::Into(Some(loja))));
        assert!(!hub.move_item(ItemId::Folder(clientes), Place::Into(Some(clientes))));
        assert!(!hub.move_item(ItemId::Folder(clientes), Place::Before(ItemId::Project(api))));
        assert!(!hub.move_item(ItemId::Folder(clientes), Place::Into(Some(FolderId(999)))));
        assert_eq!(hub, before);
        assert!(hub.move_item(ItemId::Folder(loja), Place::After(ItemId::Project(site))));
        assert!(hub.move_item(ItemId::Project(site), Place::Before(ItemId::Project(api))));
        assert_eq!(shown(&hub), ["Clientes/", "Loja/", " site", " loja-api"]);
    }

    #[test]
    fn removing_a_folder_keeps_what_it_holds() {
        let (mut hub, ..) = hub();
        let clientes = hub.folder_at("Clientes").unwrap();
        hub.remove_folder(clientes);
        assert_eq!(shown(&hub), ["Loja/", " loja-api", "site"]);
    }

    #[test]
    fn closing_the_agent_in_front_shows_its_neighbor() {
        let (mut hub, api, _) = hub();
        let ids: Vec<AgentId> = (0..3).filter_map(|_| hub.add_agent(Some(api), AgentKind::Claude)).collect();
        hub.project_mut(api).unwrap().active = Some(ids[1]);
        hub.remove_agent(ids[1]);
        assert_eq!(hub.project(api).unwrap().active, Some(ids[2]));
        hub.remove_agent(ids[2]);
        assert_eq!(hub.project(api).unwrap().active, Some(ids[0]));
        hub.remove_agent(ids[0]);
        assert_eq!(hub.project(api).unwrap().active, None);
    }

    #[test]
    fn ids_are_never_reused_after_a_reload() {
        let (mut hub, api, _) = hub();
        let gone = hub.add_agent(Some(api), AgentKind::Codex).unwrap();
        hub.remove_agent(gone);
        let mut hub: Hub = serde_json::from_str(&serde_json::to_string(&hub).unwrap()).unwrap();
        assert!(hub.add_agent(None, AgentKind::Terminal).unwrap() > gone);
    }

    #[test]
    fn the_first_prompt_names_an_agent_once() {
        let (mut hub, api, _) = hub();
        let id = hub.add_agent(Some(api), AgentKind::Claude).unwrap();
        hub.title_from_prompt(id, "/clear");
        assert_eq!(hub.agent(id).unwrap().1.display_title(), "Claude Code");
        hub.title_from_prompt(id, "\n  Arruma o login\ncom detalhes");
        hub.title_from_prompt(id, "Outra coisa");
        assert_eq!(hub.agent(id).unwrap().1.title, "Arruma o login");
    }

    #[test]
    fn long_names_are_cut_on_characters() {
        let name = clean_name(&"ção ".repeat(60));
        assert!(name.chars().count() <= MAX_NAME && name.ends_with('…'));
    }

    #[test]
    fn initials_take_two_words_or_two_letters() {
        let (hub, api, site) = hub();
        assert_eq!(hub.project(api).unwrap().initials(), "LA");
        assert_eq!(hub.project(site).unwrap().initials(), "SI");
    }

    #[test]
    fn projects_are_found_by_id_path_or_name() {
        let (mut hub, api, _) = hub();
        for reference in [api.to_string().as_str(), "/code/loja-api", "LOJA-API"] {
            assert_eq!(hub.find_project(reference).unwrap().id, api);
        }
        assert!(hub.find_project("nada").unwrap_err().0.contains("loja-api, site"));
        hub.add_project(Path::new("/old/site"), None);
        assert!(hub.find_project("site").unwrap_err().0.contains("use o id"));
    }

    #[test]
    fn the_deepest_project_owns_a_path() {
        let (mut hub, api, _) = hub();
        let nested = hub.add_project(Path::new("/code/loja-api/web"), None);
        assert_eq!(hub.project_containing(Path::new("/code/loja-api/web/a.ts")).unwrap().id, nested);
        assert_eq!(hub.project_containing(Path::new("/code/loja-api/a.ts")).unwrap().id, api);
        assert!(hub.project_containing(Path::new("/code/loja-api-2")).is_none());
    }

    #[test]
    fn a_saved_terminal_opens_with_its_name_and_command() {
        let mut hub = Hub::default();
        let (api, front) = (hub.add_project(Path::new("/x/api"), None), hub.add_project(Path::new("/x/front"), None));
        let database = hub.save_terminal(Some(api), " Banco ", "psql loja\n").unwrap();
        let server = hub.save_terminal(None, "Servidor", "ssh loja").unwrap();
        assert_eq!(hub.save_terminal(Some(api), "banco", "psql outra"), Some(database), "the same name is the same terminal");
        assert_eq!((hub.save_terminal(None, "", "ls"), hub.save_terminal(None, "Vazio", " \n")), (None, None));
        assert_eq!(hub.saved_for(Some(api)).iter().map(|(project, saved)| (*project, saved.id)).collect::<Vec<_>>(), [(Some(api), database), (None, server)]);
        assert_eq!(hub.open_saved(Some(front), database), None, "a project's own is only its own");

        let agent = hub.open_saved(Some(api), database).unwrap();
        let (project, agent) = hub.agent(agent).unwrap();
        assert_eq!((project.map(|project| project.id), agent.display_title(), agent.command.as_deref(), agent.ran), (Some(api), "Banco", Some("psql outra"), false));
        let loose = hub.open_saved(Some(api), server).unwrap();
        assert!(hub.agent(loose).unwrap().0.is_none());

        hub.forget_saved(database);
        hub.forget_saved(server);
        assert!(hub.saved_for(Some(api)).is_empty());
    }
}
