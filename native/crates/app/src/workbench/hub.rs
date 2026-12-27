//! The agent hub (docs/agent-hub.md): the window that organizes projects in folders and runs Claude Code, Codex and
//! plain terminals in them, with the whole editor one key away. One workbench, `home`, owns every agent's terminal and
//! is the window's root while the agents are in front; each project's own workbench is built the first time its code is
//! asked for and becomes the root then, so an agent never restarts and a project never loads twice.
//!
//! The model is the `orchestrator` crate. What the screen shows is drawn by `Region`s (hub/region.rs), cached views that
//! observe the hub. Nothing here holds the hub's entity while it calls a workbench, or the other way round: every action
//! is a function of the window and the app, and one started inside a workbench is deferred (`run_later`).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use gpui::{AnyView, AnyWindowHandle, App, AppContext, Context, Entity, EntityId, Global, Task, Window};
use orchestrator::files::Entry;
use orchestrator::git::Changes;
use orchestrator::launch::ClaudeFiles;
use orchestrator::mcp;
use orchestrator::server::{Answer, Server};
use orchestrator::status::Event;
use orchestrator::{AgentId, AgentKind, Hub as Model, Live, Mode, OpenWith, ProjectId, Status, launch, store};

use super::Workbench;
use super::lifecycle::ShutdownReason;
use super::terminal_view::TerminalLocation;
use crate::terminal::ShellLaunchConfig;
use crate::windows_state::{UiState, WindowState};
use crate::{AppState, WindowRequest};

mod board;
mod chat_view;
pub(super) mod commands;
mod dialogs;
mod flow;
mod main_card;
mod panel;
mod region;
mod sidebar;
mod simulator;
mod tools;
mod ui;

pub(super) use region::{Kind, TITLE_HEIGHT, region};
pub(super) use ui::FRAME;

/// The storage and backup folder of the hub's own workbench, by which a saved window is known to be the hub's.
pub(crate) const WINDOW_ID: &str = "agent-hub";
const SPIN_STEP: Duration = Duration::from_millis(125);
/// The step of the board's flow, which moves only while it is in front.
const FLOW_STEP: Duration = Duration::from_millis(33);
const SAVE_DELAY: Duration = Duration::from_millis(400);
/// How often the project in front is compared with git while its window is active, at least.
const REFRESH_INTERVAL: Duration = Duration::from_secs(5);

/// A workbench's part in the hub's window.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum Role {
    /// A window of its own, as in VS Code.
    #[default]
    None,
    Home,
    Project,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(super) enum Screen {
    #[default]
    Board,
    Project(ProjectId),
    /// A terminal or an agent of no project.
    Loose(AgentId),
}

/// A tool call of an agent that waits for the user.
pub(super) struct Approval {
    pub agent: AgentId,
    pub request: u64,
    pub call: mcp::ToolCall,
    pub reply: Sender<Result<String, String>>,
    pub text: String,
    pub detail: Option<String>,
}

pub(super) struct Hub {
    pub model: Model,
    pub live: HashMap<AgentId, Live>,
    /// The home workbench's terminal of each running agent.
    pub terminals: HashMap<AgentId, u32>,
    /// The title a terminal's shell or Codex set last.
    pub titles: HashMap<AgentId, String>,
    pub screen: Screen,
    /// The loose terminal that floats over whatever is in front.
    pub floating: Option<AgentId>,
    /// The agent beside the one in front.
    pub split: HashMap<ProjectId, AgentId>,
    pub dock_hidden: bool,
    /// The panel of the iPhone simulator, while it is open.
    simulator: Option<simulator::Simulator>,
    pub approvals: Vec<Approval>,
    pub changes: HashMap<ProjectId, Rc<Changes>>,
    pub listings: HashMap<PathBuf, Rc<Vec<Entry>>>,
    pub expanded: HashSet<PathBuf>,
    /// The agents shown as a chat, with the conversation read so far.
    pub chats: HashMap<AgentId, chat_view::Reading>,
    /// The step of the marks of the agents that work (`animate`).
    pub spin: u8,
    /// How long the board's flow has moved.
    pub moved: Duration,
    /// When the board came in front, once it was drawn.
    board_since: Option<Instant>,
    animating: bool,
    pub home: Entity<Workbench>,
    pub mounted: HashMap<ProjectId, Entity<Workbench>>,
    pub window: AnyWindowHandle,
    pub press: super::title_bar_style::TitleBarPress,
    regions: HashMap<Kind, Entity<region::Region>>,
    /// The way to answer each permission an agent holds open.
    answers: HashMap<u64, Sender<Answer>>,
    server: Option<Server>,
    claude_files: Option<ClaudeFiles>,
    folder: PathBuf,
    save: Option<Task<()>>,
    refreshing: bool,
    /// The status each agent had when the user was last told of it (`announce`).
    told: HashMap<AgentId, Status>,
    _refresh: Option<Task<()>>,
}

struct Global_(Entity<Hub>);

impl Global for Global_ {}

pub(super) fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

/// The hub, while its window is open.
pub(super) fn hub(cx: &App) -> Option<Entity<Hub>> {
    cx.try_global::<Global_>().map(|global| global.0.clone())
}

impl Hub {
    /// The agent the main card shows.
    pub fn front(&self) -> Option<AgentId> {
        match self.screen {
            Screen::Board => None,
            Screen::Loose(agent) => Some(agent),
            Screen::Project(project) => self.model.project(project).and_then(|project| project.active),
        }
    }

    pub fn project_in_front(&self) -> Option<ProjectId> {
        match self.screen {
            Screen::Project(project) => Some(project),
            _ => None,
        }
    }

    /// Whether the project's editor is what the window shows.
    pub fn in_code(&self) -> bool {
        self.project_in_front().and_then(|project| self.model.project(project)).is_some_and(|project| project.mode == Mode::Code)
    }

    pub fn status(&self, agent: AgentId) -> Status {
        match self.approvals.iter().any(|approval| approval.agent == agent) {
            true => Status::NeedsYou,
            false => self.live.get(&agent).map_or(Status::Idle, |live| live.status),
        }
    }

    /// The line under an agent's title.
    pub fn detail(&self, agent: AgentId) -> String {
        if let Some(approval) = self.approvals.iter().find(|approval| approval.agent == agent) {
            return approval.text.clone();
        }
        let live = self.live.get(&agent);
        match live.map(|live| (live.status, live.detail.as_str())) {
            Some((Status::Working, "")) => "Trabalhando".to_owned(),
            Some((Status::Done, "")) => "Pronto para revisar".to_owned(),
            Some((Status::Stopped, _)) => "Encerrado".to_owned(),
            Some((_, detail)) => detail.to_owned(),
            None => String::new(),
        }
    }

    /// What an agent is called: its title, or for a plain terminal what its shell runs.
    pub fn title(&self, agent: &orchestrator::Agent) -> String {
        if agent.title.is_empty()
            && agent.kind == AgentKind::Terminal
            && let Some(title) = self.titles.get(&agent.id).filter(|title| !title.is_empty())
        {
            return title.clone();
        }
        agent.display_title().to_owned()
    }

    /// Whether the board's flow is in front and may move.
    fn flows(&self, cx: &App) -> bool {
        self.screen == Screen::Board && !self.home.read(cx).is_motion_reduced()
    }

    /// Whether anything in the window moves by itself.
    fn moves(&self, cx: &App) -> bool {
        self.count(Status::Working) > 0 || self.flows(cx)
    }

    pub fn count(&self, status: Status) -> usize {
        self.model.agents().filter(|(_, agent)| self.status(agent.id) == status).count()
    }

    /// The agents that wait for the user, the one that waits longest first.
    pub fn waiting(&self) -> Vec<AgentId> {
        let mut waiting: Vec<AgentId> = self.model.agents().map(|(_, agent)| agent.id).filter(|agent| self.status(*agent) == Status::NeedsYou).collect();
        waiting.sort_by_key(|agent| self.live.get(agent).map_or(0, |live| live.since));
        waiting
    }

    fn agent_of_terminal(&self, terminal: u32) -> Option<AgentId> {
        self.terminals.iter().find_map(|(agent, id)| (*id == terminal).then_some(*agent))
    }
}

/// Draws the hub again and saves its model soon.
fn changed(hub: &Entity<Hub>, cx: &mut App) {
    hub.update(cx, |hub, cx| {
        cx.notify();
        hub.save = Some(cx.spawn(async move |hub, cx| {
            cx.background_executor().timer(SAVE_DELAY).await;
            let Ok((path, model)) = hub.update(cx, |hub, _| (hub.folder.join("hub.json"), hub.model.clone())) else { return };
            let saved = cx.background_executor().spawn(async move { store::save(&path, &model) }).await;
            if let Err(error) = saved {
                eprintln!("[hub] saving: {error}");
            }
        }));
    });
    announce(hub, cx);
    animate(hub, cx);
}

/// Tells the user through the system that an agent waits for them or has ended its turn, while they are in another app.
/// A notification of an agent goes when it works again.
fn announce(hub: &Entity<Hub>, cx: &mut App) {
    let news: Vec<(AgentId, Option<(String, String)>)> = hub.update(cx, |hub, _| {
        let now: HashMap<AgentId, Status> = hub.live.keys().copied().chain(hub.approvals.iter().map(|approval| approval.agent)).map(|agent| (agent, hub.status(agent))).collect();
        let changed: Vec<(AgentId, Status)> = now.iter().filter(|(agent, status)| hub.told.get(agent) != Some(status)).map(|(agent, status)| (*agent, *status)).collect();
        hub.told = now;
        let text = |id: AgentId, status: Status| {
            let (project, agent) = hub.model.agent(id)?;
            let place = project.map_or(agent.kind.label(), |project| project.name.as_str());
            match status {
                Status::NeedsYou => Some((format!("{place} espera você"), hub.detail(id))),
                Status::Done => Some((format!("{place}: {} terminou", hub.title(agent)), hub.detail(id))),
                _ => None,
            }
        };
        changed.into_iter().map(|(agent, status)| (agent, text(agent, status))).collect()
    });
    let away = cx.active_window().is_none();
    for (agent, text) in news {
        let tag = format!("hub-agent-{agent}");
        match text.filter(|_| away) {
            Some((title, body)) => cx.show_system_notification(gpui::SystemNotification { tag: tag.into(), title: title.into(), body: body.into(), actions: Vec::new() }),
            None => cx.dismiss_system_notification(&tag).detach(),
        }
    }
}

/// Turns the marks of the agents that work, a step at a time and only while there are some and the window is in use: a
/// display-rate animation would draw the sidebar at every frame for as long as an agent works. The board's flow
/// takes finer steps, for as long as it is in front.
fn animate(hub: &Entity<Hub>, cx: &mut App) {
    if hub.read(cx).animating || !hub.read(cx).moves(cx) {
        return;
    }
    hub.update(cx, |hub, _| hub.animating = true);
    let hub = hub.downgrade();
    cx.spawn(async move |cx| {
        let mut before = Instant::now();
        loop {
            let step = cx.update(|cx| match hub.upgrade() {
                Some(hub) if cx.active_window() == Some(hub.read(cx).window) && hub.read(cx).flows(cx) => FLOW_STEP,
                _ => SPIN_STEP,
            });
            cx.background_executor().timer(step).await;
            let goes_on = cx.update(|cx| {
                let Some(hub) = hub.upgrade() else { return false };
                let handle = hub.read(cx).window;
                let passed = std::mem::replace(&mut before, Instant::now()).elapsed().min(SPIN_STEP);
                if !hub.read(cx).moves(cx) {
                    hub.update(cx, |hub, _| hub.animating = false);
                    return false;
                }
                if cx.active_window() == Some(handle) {
                    let turned = hub.update(cx, |hub, _| {
                        hub.moved += passed;
                        let spin = (hub.moved.as_millis() / SPIN_STEP.as_millis()) as u8;
                        std::mem::replace(&mut hub.spin, spin) != spin
                    });
                    if turned {
                        region::spin(&hub, cx);
                    }
                    if hub.read(cx).flows(cx) || turned && hub.read(cx).screen == Screen::Board {
                        region::move_board(&hub, cx);
                    }
                }
                true
            });
            if !goes_on {
                return;
            }
        }
    })
    .detach();
}

/// Changes the hub and draws it.
pub(super) fn edit<R>(cx: &mut App, change: impl FnOnce(&mut Hub) -> R) -> Option<R> {
    let hub = hub(cx)?;
    let result = hub.update(cx, |hub, _| change(hub));
    changed(&hub, cx);
    Some(result)
}

/// Runs a hub action once nothing on the stack holds a workbench.
pub(super) fn run_later(window: &Window, cx: &mut App, action: impl FnOnce(&mut Window, &mut App) + 'static) {
    window.defer(cx, action);
}

/// The hub's place among the windows of the last session, taken out of them.
pub(crate) fn take_window(windows: &mut Vec<WindowState>) -> Option<UiState> {
    let index = windows.iter().position(|window| window.backup_path.as_deref().and_then(Path::file_name).is_some_and(|name| name == WINDOW_ID))?;
    windows.remove(index).ui
}

/// The directory of a workspace that can be a project: one local folder.
pub(crate) fn project_folder(workspace: &config::workspace::Workspace) -> Option<PathBuf> {
    match (&workspace.file, workspace.folders.as_slice()) {
        (None, [folder]) if folder.uri().scheme == "file" => Some(folder.fs_path().to_owned()).filter(|path| path.is_dir()),
        _ => None,
    }
}

/// Opens the hub's window, or brings it to the front, with `folder` as the project in front.
pub(crate) fn open(ui: Option<UiState>, folder: Option<PathBuf>, cx: &mut App) -> anyhow::Result<()> {
    let handle = match hub(cx) {
        Some(hub) => hub.read(cx).window,
        None => {
            let handle = crate::open_window(WindowRequest { hub_role: Role::Home, ui, ..WindowRequest::default() }, cx)?;
            handle.update(cx, |_, window, cx| {
                let home = cx.entity();
                run_later(window, cx, move |window, cx| start(home, window, cx));
            })?;
            handle.into()
        }
    };
    cx.defer(move |cx| {
        // After `start`, which was deferred first.
        let _ = handle.update(cx, |_, window, cx| {
            window.activate_window();
            if let Some(folder) = folder {
                add_folder_as_project(&folder, None, window, cx);
            }
        });
    });
    Ok(())
}

fn start(home: Entity<Workbench>, window: &mut Window, cx: &mut App) {
    let app = cx.global::<AppState>();
    let folder = app.user_data.join("User").join("agent-hub");
    let model = store::load(&folder.join("hub.json")).unwrap_or_else(|error| {
        eprintln!("[hub] reading: {error}");
        Model::default()
    });
    let (sender, mut inbound) = futures::channel::mpsc::unbounded();
    let server = Server::start(crate::home_dir(), move |message| drop(sender.unbounded_send(message)));
    let server = server.inspect_err(|error| eprintln!("[hub] starting the agents' server: {error}")).ok();
    let claude_files = server.as_ref().and_then(|server| ClaudeFiles::write(&folder, server.port()).inspect_err(|error| eprintln!("[hub] writing the agents' settings: {error}")).ok());
    let handle = window.window_handle();
    home.update(cx, |home, _| home.terminal_view.hub = true);
    let hub = cx.new(|cx| {
        cx.on_app_quit(|hub: &mut Hub, _| {
            hub.simulator = None;
            let _ = store::save(&hub.folder.join("hub.json"), &hub.model);
            async {}
        })
        .detach();
        Hub {
            screen: model.active.filter(|active| model.project(*active).is_some()).map_or(Screen::Board, Screen::Project),
            model,
            live: HashMap::new(),
            terminals: HashMap::new(),
            titles: HashMap::new(),
            floating: None,
            split: HashMap::new(),
            dock_hidden: false,
            simulator: None,
            approvals: Vec::new(),
            changes: HashMap::new(),
            listings: HashMap::new(),
            expanded: HashSet::new(),
            chats: HashMap::new(),
            spin: 0,
            moved: Duration::ZERO,
            board_since: None,
            animating: false,
            home,
            mounted: HashMap::new(),
            window: handle,
            press: Default::default(),
            regions: HashMap::new(),
            answers: HashMap::new(),
            server,
            claude_files,
            folder,
            save: None,
            refreshing: false,
            told: HashMap::new(),
            _refresh: None,
        }
    });
    cx.set_global(Global_(hub.clone()));
    // A notification of an agent brings it to the front.
    cx.on_system_notification_response(move |response, cx| {
        let Some(agent) = response.tag.strip_prefix("hub-agent-").and_then(|id| id.parse().ok()).map(AgentId) else { return };
        let _ = handle.update(cx, |_, window, cx| {
            window.activate_window();
            show_agent(agent, window, cx);
        });
    });
    cx.spawn(async move |cx| {
        while let Some(message) = futures::StreamExt::next(&mut inbound).await {
            if handle.update(cx, |_, window, cx| tools::receive(message, window, cx)).is_err() {
                break;
            }
        }
    })
    .detach();
    let refresh = cx.spawn(async move |cx| {
        let mut wait = REFRESH_INTERVAL;
        loop {
            cx.background_executor().timer(wait).await;
            let started = std::time::Instant::now();
            let Ok(task) = handle.update(cx, |_, window, cx| window.is_window_active().then(|| refresh(cx)).flatten()) else { return };
            if let Some(task) = task {
                task.await;
            }
            // A repository git takes long to read is read less often.
            wait = REFRESH_INTERVAL.max(started.elapsed() * 20);
        }
    });
    hub.update(cx, |hub, _| hub._refresh = Some(refresh));
    match hub.read(cx).project_in_front() {
        Some(project) => {
            let code = hub.read(cx).in_code();
            // Its editor is built after the first frame, so the window shows at once.
            edit(cx, |hub| {
                if let Some(project) = hub.model.project_mut(project) {
                    project.mode = Mode::Agent;
                }
            });
            open_project(project, window, cx);
            if code {
                run_later(window, cx, move |window, cx| set_mode(Mode::Code, window, cx));
            }
        }
        None => window.refresh(),
    }
}

/// The hub's window closed: everything it held goes with it.
pub(super) fn closed(cx: &mut App) {
    let Some(hub) = hub(cx) else { return };
    let (path, model) = hub.update(cx, |hub, _| {
        hub.simulator = None;
        (hub.folder.join("hub.json"), hub.model.clone())
    });
    if let Err(error) = store::save(&path, &model) {
        eprintln!("[hub] saving: {error}");
    }
    cx.remove_global::<Global_>();
}

/// The workbenches of the hub's window other than `root`, which closing or quitting asks too.
pub(super) fn others(root: EntityId, cx: &App) -> Vec<Entity<Workbench>> {
    let Some(hub) = hub(cx) else { return Vec::new() };
    let hub = hub.read(cx);
    let all: Vec<_> = hub.mounted.values().chain([&hub.home]).cloned().collect();
    match all.iter().any(|workbench| workbench.entity_id() == root) {
        true => all.into_iter().filter(|workbench| workbench.entity_id() != root).collect(),
        false => Vec::new(),
    }
}

/// The hub's window as it is saved among the others, whatever it shows.
pub(super) fn window_state(role: Role, ui: UiState, home: Option<PathBuf>) -> Option<WindowState> {
    if role == Role::None {
        return None;
    }
    // Every backup folder stands beside the hub's own.
    let backups = home.as_deref().and_then(Path::parent).map(|backups| backups.join(WINDOW_ID));
    Some(WindowState { workspace: None, backup_path: backups, ui: Some(ui), ..WindowState::default() })
}

pub(super) fn is_open(cx: &App) -> bool {
    hub(cx).is_some()
}

pub(super) use dialogs::confirm_leave;

/// Runs `run` in every workbench of the hub's window that is out of sight, which a loop over the windows misses.
pub(super) fn update_parked(cx: &mut App, run: impl Fn(&mut Workbench, &mut Window, &mut Context<Workbench>)) {
    let Some(hub) = hub(cx) else { return };
    let (window, root) = (hub.read(cx).window, hub.read(cx).shown().entity_id());
    for workbench in others(root, cx) {
        let _ = window.update(cx, |_, window, cx| workbench.update(cx, |workbench, cx| run(workbench, window, cx)));
    }
}

/// What a second launch of the app was given, taken by the hub: folders become projects, and a file of a project opens
/// in its editor. The rest is left to the windows.
pub(super) fn open_from_command_line(workspaces: &mut Vec<PathBuf>, files: &mut Vec<super::command_line::FileToOpen>, cx: &mut App) {
    let Some(entity) = hub(cx) else { return };
    let folders: Vec<PathBuf> = workspaces.extract_if(.., |path| path.is_dir()).collect();
    let owned: Vec<_> = files.extract_if(.., |file| entity.read(cx).model.project_containing(&file.path).is_some()).collect();
    if folders.is_empty() && owned.is_empty() {
        return;
    }
    let window = entity.read(cx).window;
    let _ = window.update(cx, |_, window, cx| {
        window.activate_window();
        for folder in folders {
            add_folder_as_project(&folder, None, window, cx);
        }
        for file in owned {
            let project = entity.read(cx).model.project_containing(&file.path).map(|project| project.id);
            if let Some(project) = project {
                edit(cx, |hub| hub.screen = Screen::Project(project));
                open_file(file.path, file.line, window, cx);
            }
        }
    });
}

impl Hub {
    /// The workbench the window shows.
    pub fn shown(&self) -> Entity<Workbench> {
        let code = self.project_in_front().filter(|_| self.in_code()).and_then(|project| self.mounted.get(&project));
        code.unwrap_or(&self.home).clone()
    }
}

/// The workbench a key goes to in the hub's window: the home's while one of its terminals has the focus.
pub(super) fn key_owner(root: &Entity<Workbench>, window: &Window, cx: &App) -> Option<Entity<Workbench>> {
    let hub = hub(cx)?;
    let hub = hub.read(cx);
    if hub.window != window.window_handle() || hub.home.entity_id() == root.entity_id() {
        return None;
    }
    hub.home.read(cx).terminal_view.focus.is_focused(window).then(|| hub.home.clone())
}

/// Makes what the hub's state says the window's root, and puts the focus in it.
fn show(window: &mut Window, cx: &mut App) {
    let Some(hub) = hub(cx) else { return };
    let shown = hub.read(cx).shown();
    let before = window.root::<Workbench>().flatten();
    if before.as_ref().map(Entity::entity_id) != Some(shown.entity_id()) {
        if let Some(before) = before {
            before.update(cx, |workbench, cx| workbench.park(window, cx));
        }
        window.blur(cx);
        let glass = shown.read(cx).theme.window_background();
        window.set_background_appearance(glass);
        window.set_root(AnyView::from(shown.clone()));
        shown.update(cx, |workbench, cx| {
            workbench.lifecycle.title.clear();
            cx.notify();
        });
    }
    changed(&hub, cx);
    window.refresh();
}

/// The keyboard goes to the agent in front.
pub(super) fn focus_agent(agent: AgentId, window: &mut Window, cx: &mut App) {
    let Some(hub) = hub(cx) else { return };
    let (home, terminal) = hub.read_with(cx, |hub, _| (hub.home.clone(), hub.terminals.get(&agent).copied()));
    if let Some(terminal) = terminal {
        home.update(cx, |home, cx| {
            home.terminal_view.set_active(terminal);
            window.focus(&home.terminal_view.focus, cx);
            cx.notify();
        });
    }
}

/// A click on a project: its agents, starting its usual one when it has none.
pub(super) fn open_project(id: ProjectId, window: &mut Window, cx: &mut App) {
    let Some(hub) = hub(cx) else { return };
    let Some(project) = hub.read(cx).model.project(id).cloned() else { return };
    if project.open_with == OpenWith::Last && project.mode == Mode::Code && hub.read(cx).mounted.contains_key(&id) {
        edit(cx, |hub| {
            hub.screen = Screen::Project(id);
            hub.model.active = Some(id);
        });
        return set_mode(Mode::Code, window, cx);
    }
    let agent = project.active.filter(|agent| project.agent(*agent).is_some()).or(project.agents.first().map(|agent| agent.id));
    match agent {
        Some(agent) => show_agent(agent, window, cx),
        None => {
            let kind = match project.open_with {
                OpenWith::Codex => AgentKind::Codex,
                OpenWith::Terminal => AgentKind::Terminal,
                OpenWith::Claude | OpenWith::Last => AgentKind::Claude,
            };
            new_agent(Some(id), kind, None, window, cx);
        }
    }
    refresh_now(cx);
}

/// Puts an agent in front, starting its program again when it does not run since the hub opened.
pub(super) fn show_agent(id: AgentId, window: &mut Window, cx: &mut App) {
    let Some(hub) = hub(cx) else { return };
    let Some(project) = hub.read(cx).model.agent(id).map(|(project, _)| project.map(|project| project.id)) else { return };
    hub.update(cx, |hub, _| {
        match project {
            Some(project) => {
                hub.screen = Screen::Project(project);
                hub.model.active = Some(project);
                if hub.split.get(&project) == Some(&id) {
                    hub.split.remove(&project);
                }
                if let Some(project) = hub.model.project_mut(project) {
                    project.active = Some(id);
                    project.mode = Mode::Agent;
                }
            }
            None => hub.screen = Screen::Loose(id),
        }
        if hub.floating == Some(id) {
            hub.floating = None;
        }
    });
    ensure_running(id, window, cx);
    show(window, cx);
    focus_agent(id, window, cx);
}

/// Starts an agent that has no terminal, unless the user saw it end: that one waits for "Retomar".
pub(super) fn ensure_running(id: AgentId, window: &mut Window, cx: &mut App) {
    let Some(hub) = hub(cx) else { return };
    if !hub.read(cx).terminals.contains_key(&id) && hub.read(cx).status(id) != Status::Stopped {
        start_agent(id, None, window, cx);
    }
}

pub(super) fn show_board(window: &mut Window, cx: &mut App) {
    edit(cx, |hub| {
        if hub.screen != Screen::Board {
            hub.board_since = None;
        }
        hub.screen = Screen::Board;
    });
    show(window, cx);
}

/// The next agent that waits for the user, after the one in front; the board when none does.
pub(super) fn next_waiting(window: &mut Window, cx: &mut App) {
    let Some(hub) = hub(cx) else { return };
    let (waiting, front) = hub.read_with(cx, |hub, _| (hub.waiting(), hub.front()));
    let after = front.and_then(|front| waiting.iter().position(|agent| *agent == front)).map_or(0, |index| index + 1);
    match waiting.get(after).or(waiting.first()).copied().filter(|agent| Some(*agent) != front) {
        Some(agent) => show_agent(agent, window, cx),
        None => show_board(window, cx),
    }
}

/// The agent `step` tabs away from the one in front.
pub(super) fn cycle(step: isize, window: &mut Window, cx: &mut App) {
    let Some(hub) = hub(cx) else { return };
    let Some(project) = hub.read(cx).project_in_front().and_then(|project| hub.read(cx).model.project(project)) else { return };
    let index = project.agents.iter().position(|agent| Some(agent.id) == project.active).unwrap_or_default() as isize;
    let next = project.agents.get((index + step).rem_euclid(project.agents.len().max(1) as isize) as usize).map(|agent| agent.id);
    if let Some(next) = next {
        show_agent(next, window, cx);
    }
}

/// Adds an agent and puts it in front. The way every new agent starts.
pub(super) fn new_agent(project: Option<ProjectId>, kind: AgentKind, prompt: Option<String>, window: &mut Window, cx: &mut App) -> Option<AgentId> {
    let id = add_agent(project, kind, prompt, window, cx)?;
    show_agent(id, window, cx);
    Some(id)
}

/// Opens a saved terminal and puts it in front.
pub(super) fn open_saved(project: Option<ProjectId>, id: orchestrator::SavedId, window: &mut Window, cx: &mut App) {
    if let Some(agent) = edit(cx, |hub| hub.model.open_saved(project, id)).flatten() {
        start_agent(agent, None, window, cx);
        show_agent(agent, window, cx);
    }
}

/// Adds an agent and starts it, leaving what is in front.
pub(super) fn add_agent(project: Option<ProjectId>, kind: AgentKind, prompt: Option<String>, window: &mut Window, cx: &mut App) -> Option<AgentId> {
    let id = edit(cx, |hub| {
        let front = project.and_then(|project| hub.model.project(project)).and_then(|project| project.active);
        let id = hub.model.add_agent(project, kind);
        if let Some(project) = project.and_then(|project| hub.model.project_mut(project)) {
            project.active = front.or(id);
        }
        id
    })??;
    start_agent(id, prompt, window, cx);
    Some(id)
}

/// Runs an agent's program in a terminal of the home workbench.
pub(super) fn start_agent(id: AgentId, prompt: Option<String>, window: &mut Window, cx: &mut App) {
    let Some(hub) = hub(cx) else { return };
    let started = hub.update(cx, |hub, _| {
        let cwd = hub.model.agent(id).and_then(|(project, agent)| project.map(|project| project.path.clone()).or(agent.cwd.clone()));
        let agent = hub.model.agent_mut(id)?;
        // Claude Code takes the id of a new conversation, so the hub can resume it whatever happens to the program.
        if agent.kind == AgentKind::Claude && agent.session.is_none() {
            agent.session = launch::new_session_id().ok();
        }
        if agent.kind == AgentKind::Codex && agent.session.is_none() {
            agent.resumable = false;
        }
        let agent = agent.clone();
        let token = hub.server.as_ref().and_then(|server| server.register(id).inspect_err(|error| eprintln!("[hub] {error}")).ok());
        let program = match (&hub.claude_files, &hub.server, &token) {
            (Some(files), Some(server), Some(token)) => launch::launch(&agent, files, server.port(), token, prompt.as_deref()),
            _ => None,
        };
        hub.live.entry(id).or_default().started(now());
        Some((agent, program, cwd, hub.home.clone()))
    });
    let Some((agent, program, cwd, home)) = started else { return };
    let cwd = cwd.filter(|cwd| cwd.is_dir()).or_else(crate::home_dir).unwrap_or_else(|| PathBuf::from("/"));
    let terminal = home.update(cx, |home, cx| {
        let launch = match program {
            Some(program) => ShellLaunchConfig {
                name: Some(agent.kind.label().to_owned()),
                executable: PathBuf::from(program.program),
                args: program.args,
                cwd: cwd.clone(),
                env: home.terminal_environment(&program.env.into_iter().map(|(key, value)| (key, Some(value))).collect()),
                // The CLIs draw a whole screen of their own: no shell integration to inject.
                is_feature_terminal: true,
                ..ShellLaunchConfig::default()
            },
            None => home.shell_launch_config(&home.default_terminal_profile(), cwd.clone()),
        };
        let terminal = home.add_terminal_at(launch, TerminalLocation::Editor, window, cx);
        if let (AgentKind::Terminal, Some(command)) = (agent.kind, &agent.command)
            && let Some(instance) = home.terminal_view.instance_mut(terminal)
        {
            // A command that ran before may be one not to repeat, such as a deploy: the user presses Enter.
            instance.send_text(command, !agent.ran);
        }
        terminal
    });
    if agent.kind == AgentKind::Codex && !agent.resumable {
        find_codex_session(id, cwd, cx);
    }
    edit(cx, |hub| {
        hub.terminals.insert(id, terminal);
        if let Some(agent) = hub.model.agent_mut(id).filter(|agent| agent.command.is_some()) {
            agent.ran = true;
        }
    });
}

/// Codex writes its conversation once the first prompt is sent: the id to resume it by is read from there.
fn find_codex_session(id: AgentId, cwd: PathBuf, cx: &mut App) {
    let Some(home) = std::env::var_os("CODEX_HOME").map(PathBuf::from).or_else(|| crate::home_dir().map(|home| home.join(".codex"))) else { return };
    let since = SystemTime::now();
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(Duration::from_secs(5)).await;
            let (home, cwd) = (home.clone(), cwd.clone());
            let session = cx.background_executor().spawn(async move { launch::codex_session(&home, &cwd, since) }).await;
            let done = cx.update(|cx| {
                let Some(hub) = hub(cx) else { return true };
                if !hub.read(cx).terminals.contains_key(&id) {
                    return true;
                }
                let Some(session) = session else { return false };
                edit(cx, |hub| {
                    // Two agents started in one directory never share a conversation.
                    if hub.model.agents().any(|(_, agent)| agent.session.as_ref() == Some(&session)) {
                        return;
                    }
                    if let Some(agent) = hub.model.agent_mut(id) {
                        agent.session = Some(session);
                        agent.resumable = true;
                    }
                });
                hub.read(cx).model.agent(id).is_none_or(|(_, agent)| agent.resumable)
            });
            if done {
                return;
            }
        }
    })
    .detach();
}

/// Ends an agent and takes it out of the sidebar.
pub(super) fn close_agent(id: AgentId, window: &mut Window, cx: &mut App) {
    let Some(hub) = hub(cx) else { return };
    let (home, terminal, next) = hub.update(cx, |hub, _| {
        let shown = hub.front() == Some(id);
        let removed = hub.model.agent(id).and_then(|(project, _)| project).map(|project| project.id);
        let terminal = hub.terminals.remove(&id);
        hub.model.remove_agent(id);
        hub.live.remove(&id);
        hub.titles.remove(&id);
        hub.chats.remove(&id);
        hub.split.retain(|_, agent| *agent != id);
        hub.approvals.retain(|approval| approval.agent != id);
        hub.floating = hub.floating.filter(|agent| *agent != id);
        if let Some(server) = &hub.server {
            server.forget(id);
        }
        if hub.screen == Screen::Loose(id) {
            hub.screen = hub.model.active.map_or(Screen::Board, Screen::Project);
        }
        let next = removed.filter(|_| shown).and_then(|project| hub.model.project(project)).and_then(|project| project.active);
        (hub.home.clone(), terminal, next)
    });
    if let Some(terminal) = terminal {
        home.update(cx, |home, cx| home.kill_terminal(terminal, window, cx));
    }
    match next.filter(|_| !hub.read(cx).in_code()) {
        Some(next) => show_agent(next, window, cx),
        None => show(window, cx),
    }
}

/// The program of terminal `terminal` ended (`dispose_terminal`): a shell's tab goes, an agent can be resumed.
pub(super) fn terminal_ended(terminal: u32, cx: &mut App) {
    let Some(hub) = hub(cx) else { return };
    let Some(agent) = hub.read(cx).agent_of_terminal(terminal) else { return };
    let window = hub.read(cx).window;
    edit(cx, |hub| {
        hub.terminals.remove(&agent);
        hub.live.entry(agent).or_default().stopped(now());
        hub.approvals.retain(|approval| approval.agent != agent);
        if let Some(server) = &hub.server {
            server.forget(agent);
        }
    });
    let shell = hub.read(cx).model.agent(agent).is_some_and(|(_, agent)| agent.kind == AgentKind::Terminal);
    if shell {
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| close_agent(agent, window, cx));
        });
    }
}

/// The output of terminal `terminal` was read: its title and OSC 9 notifications tell what Codex and a shell do.
pub(super) fn terminal_output(terminal: u32, title: Option<&str>, notifications: Vec<String>, cx: &mut App) {
    let Some(hub) = hub(cx) else { return };
    let Some(agent) = hub.read(cx).agent_of_terminal(terminal) else { return };
    let same = title.is_none_or(|title| hub.read(cx).titles.get(&agent).is_some_and(|before| before == title));
    if same && notifications.is_empty() {
        return;
    }
    let redraw = hub.update(cx, |hub, _| {
        let Some(kind) = hub.model.agent(agent).map(|(_, agent)| agent.kind) else { return false };
        let mut redraw = false;
        if let Some(title) = title.filter(|_| !same) {
            redraw = kind == AgentKind::Terminal;
            hub.titles.insert(agent, title.to_owned());
            if kind == AgentKind::Codex {
                redraw |= hub.live.entry(agent).or_default().codex_title(title, now());
                // The rest of the title is the conversation's, which Codex makes from its first prompt.
                let named = title.trim_start_matches(|c: char| ('\u{2800}'..='\u{28ff}').contains(&c)).trim();
                if !named.is_empty() && !named.eq_ignore_ascii_case("codex") {
                    hub.model.title_from_prompt(agent, named);
                }
            }
        }
        if kind == AgentKind::Codex {
            for message in &notifications {
                redraw |= hub.live.entry(agent).or_default().codex_notification(message, now());
            }
        }
        redraw
    });
    if redraw {
        hub.update(cx, |_, cx| cx.notify());
        announce(&hub, cx);
        animate(&hub, cx);
    }
}

/// A key typed into Codex answers what it asked.
pub(super) fn typed(terminal: Option<u32>, cx: &mut App) {
    let Some(hub) = hub(cx) else { return };
    let Some(agent) = terminal.and_then(|terminal| hub.read(cx).agent_of_terminal(terminal)) else { return };
    let codex = hub.read(cx).model.agent(agent).is_some_and(|(_, agent)| agent.kind == AgentKind::Codex);
    if codex && hub.read(cx).status(agent) == Status::NeedsYou {
        edit(cx, |hub| hub.live.entry(agent).or_default().codex_answered(now()));
    }
}

/// What a shown terminal draws changed: the views that show terminals, and nothing else, draw again.
pub(super) fn terminal_changed(terminal: u32, cx: &mut App) {
    let Some(hub) = hub(cx) else { return };
    let hub = hub.read(cx);
    let Some(agent) = hub.agent_of_terminal(terminal) else { return };
    let beside = hub.project_in_front().and_then(|project| hub.split.get(&project));
    let kind = match () {
        _ if hub.floating == Some(agent) => Kind::Float,
        _ if hub.front() == Some(agent) || beside == Some(&agent) => Kind::Terminal,
        _ => return,
    };
    if let Some(view) = hub.regions.get(&kind).map(Entity::entity_id) {
        App::notify(cx, view);
    }
}

/// `Mode::Code` shows the project's editor, built the first time, and `Mode::Agent` its agents.
pub(super) fn set_mode(mode: Mode, window: &mut Window, cx: &mut App) {
    let Some(hub) = hub(cx) else { return };
    let project = hub.read(cx).project_in_front().or(hub.read(cx).model.active);
    let Some(project) = project.and_then(|project| hub.read(cx).model.project(project).cloned()) else {
        return dialogs::add_project(None, window, cx);
    };
    if mode == Mode::Code && !hub.read(cx).mounted.contains_key(&project.id) {
        let request = WindowRequest { workspace: Some(config::workspace::Workspace::open(project.path.clone())), hub_role: Role::Project, no_recent_entry: false, ..WindowRequest::default() };
        match crate::mount_workbench(request, window, cx) {
            Ok(workbench) => {
                hub.update(cx, |hub, _| hub.mounted.insert(project.id, workbench));
            }
            Err(error) => {
                eprintln!("[hub] opening {}: {error:#}", project.path.display());
                let shown = hub.read(cx).shown();
                return shown.update(cx, |shown, cx| {
                    shown.notify_error(format!("Não foi possível abrir o editor de {}: {error:#}", project.name));
                    cx.notify();
                });
            }
        }
    }
    hub.update(cx, |hub, _| {
        hub.screen = Screen::Project(project.id);
        hub.model.active = Some(project.id);
        if let Some(project) = hub.model.project_mut(project.id) {
            project.mode = mode;
        }
    });
    show(window, cx);
    match mode {
        Mode::Code => {
            let shown = hub.read(cx).shown();
            shown.update(cx, |workbench, cx| window.focus(&workbench.editor_focus, cx));
        }
        Mode::Agent => open_project(project.id, window, cx),
    }
}

pub(super) fn toggle_mode(window: &mut Window, cx: &mut App) {
    let code = hub(cx).is_some_and(|hub| hub.read(cx).in_code());
    set_mode(if code { Mode::Agent } else { Mode::Code }, window, cx);
}

/// A command the home workbench does not have a use for runs in the project's editor, which comes to the front.
/// False when there is no project to run it in.
pub(super) fn forward(id: String, args: Vec<serde_json::Value>, window: &mut Window, cx: &mut App) {
    let Some(hub) = hub(cx) else { return };
    if !hub.read(cx).in_code() {
        set_mode(Mode::Code, window, cx);
    }
    let shown = hub.read(cx).shown();
    if shown.entity_id() != hub.read(cx).home.entity_id() {
        shown.update(cx, |workbench, cx| drop(workbench.execute_command(&id, args, window, cx)));
    }
}

/// Opens a file of the project in front in its editor.
pub(super) fn open_file(path: PathBuf, line: Option<u32>, window: &mut Window, cx: &mut App) {
    set_mode(Mode::Code, window, cx);
    let Some(hub) = hub(cx) else { return };
    let shown = hub.read(cx).shown();
    if shown.entity_id() == hub.read(cx).home.entity_id() {
        return;
    }
    shown.update(cx, |workbench, cx| {
        let files = super::command_line::FilesToOpen { open: vec![super::command_line::FileToOpen { path, line, column: None }], ..Default::default() };
        workbench.open_command_line_files(files, None, window, cx);
    });
}

/// Puts a directory in the sidebar and opens it.
pub(super) fn add_folder_as_project(path: &Path, folder: Option<orchestrator::FolderId>, window: &mut Window, cx: &mut App) {
    if let Some(project) = edit(cx, |hub| hub.model.add_project(path, folder)) {
        open_project(project, window, cx);
    }
}

/// Lets a project's editor go, asking about unsaved files as closing a window does. Its agents go on.
pub(super) fn close_code(id: ProjectId, window: &mut Window, cx: &mut App) {
    let Some(workbench) = hub(cx).and_then(|hub| hub.read(cx).mounted.get(&id).cloned()) else { return };
    workbench.update(cx, |workbench, cx| {
        workbench.shutdown(ShutdownReason::Load, window, cx, move |workbench, window, cx| {
            workbench.lifecycle.window_closed = true;
            workbench.delete_wait_markers();
            workbench.remove_auxiliary_windows(cx);
            run_later(window, cx, move |window, cx| {
                let front = hub(cx).is_some_and(|hub| hub.read(cx).project_in_front() == Some(id) && hub.read(cx).in_code());
                if front {
                    set_mode(Mode::Agent, window, cx);
                }
                edit(cx, |hub| hub.mounted.remove(&id));
            });
        });
    });
}

/// Takes a project out of the sidebar with its agents; its files stay. Its editor, when it is open, asks about unsaved
/// files first, and Cancel there keeps the project.
pub(super) fn remove_project(id: ProjectId, window: &mut Window, cx: &mut App) {
    match hub(cx).and_then(|hub| hub.read(cx).mounted.get(&id).cloned()) {
        Some(workbench) => workbench.update(cx, |workbench, cx| {
            workbench.shutdown(ShutdownReason::Load, window, cx, move |workbench, window, cx| {
                workbench.lifecycle.window_closed = true;
                workbench.delete_wait_markers();
                workbench.remove_auxiliary_windows(cx);
                run_later(window, cx, move |window, cx| forget_project(id, window, cx));
            });
        }),
        None => forget_project(id, window, cx),
    }
}

fn forget_project(id: ProjectId, window: &mut Window, cx: &mut App) {
    let Some(hub) = hub(cx) else { return };
    let agents: Vec<AgentId> = hub.read(cx).model.project(id).map(|project| project.agents.iter().map(|agent| agent.id).collect()).unwrap_or_default();
    if hub.read(cx).project_in_front() == Some(id) {
        show_board(window, cx);
    }
    for agent in agents {
        close_agent(agent, window, cx);
    }
    edit(cx, |hub| {
        hub.mounted.remove(&id);
        hub.split.remove(&id);
        hub.changes.remove(&id);
        hub.model.remove_project(id);
    });
}

/// The loose terminal over the screen: shown, or hidden when it is.
pub(super) fn toggle_floating(window: &mut Window, cx: &mut App) {
    let Some(hub) = hub(cx) else { return };
    if hub.read(cx).floating.is_some() {
        edit(cx, |hub| hub.floating = None);
        return focus_front(window, cx);
    }
    let front = hub.read(cx).front();
    let last = hub.read(cx).model.loose.iter().rev().find(|agent| agent.kind == AgentKind::Terminal && Some(agent.id) != front).map(|agent| agent.id);
    let agent = match last {
        Some(agent) => {
            ensure_running(agent, window, cx);
            Some(agent)
        }
        None => add_agent(None, AgentKind::Terminal, None, window, cx),
    };
    edit(cx, |hub| hub.floating = agent);
    if let Some(agent) = agent {
        focus_agent(agent, window, cx);
    }
}

/// The keyboard goes back to what the window shows.
pub(super) fn focus_front(window: &mut Window, cx: &mut App) {
    let Some(hub) = hub(cx) else { return };
    match (hub.read(cx).in_code(), hub.read(cx).front()) {
        (false, Some(agent)) => focus_agent(agent, window, cx),
        (true, _) => {
            let shown = hub.read(cx).shown();
            shown.update(cx, |workbench, cx| window.focus(&workbench.editor_focus, cx));
        }
        _ => {}
    }
}

/// Shows an agent beside the one in front, or takes it away.
pub(super) fn split(window: &mut Window, cx: &mut App) {
    let Some(hub) = hub(cx) else { return };
    let Some(project) = hub.read(cx).project_in_front() else { return };
    if hub.read(cx).split.contains_key(&project) {
        edit(cx, |hub| hub.split.remove(&project));
        return focus_front(window, cx);
    }
    let front = hub.read(cx).front();
    let other = hub.read(cx).model.project(project).and_then(|project| project.agents.iter().map(|agent| agent.id).find(|agent| Some(*agent) != front));
    let other = match other {
        Some(other) => {
            ensure_running(other, window, cx);
            Some(other)
        }
        None => add_agent(Some(project), AgentKind::Terminal, None, window, cx),
    };
    if let Some(other) = other {
        edit(cx, |hub| hub.split.insert(project, other));
        focus_agent(other, window, cx);
    }
}

/// The user's answer to a permission: Claude Code goes on at once.
pub(super) fn answer(agent: AgentId, request: u64, answer: Answer, cx: &mut App) {
    edit(cx, |hub| {
        if let Some(sender) = hub.answers.remove(&request) {
            let _ = sender.send(answer);
        }
        hub.live.entry(agent).or_default().answered(request, now());
    });
}

pub(super) fn refresh_now(cx: &mut App) {
    if let Some(task) = refresh(cx) {
        task.detach();
    }
}

/// Reads the project in front again: its branch, its changes and the directories its tree shows.
pub(super) fn refresh(cx: &mut App) -> Option<Task<()>> {
    let hub = hub(cx)?;
    let (id, path, folders) = hub.update(cx, |hub, _| {
        let project = hub.project_in_front().and_then(|project| hub.model.project(project))?;
        if std::mem::replace(&mut hub.refreshing, true) {
            return None;
        }
        let path = project.path.clone();
        let folders: Vec<PathBuf> = std::iter::once(path.clone()).chain(hub.expanded.iter().filter(|folder| folder.starts_with(&path)).cloned()).collect();
        Some((project.id, path, folders))
    })?;
    let hub = hub.downgrade();
    Some(cx.spawn(async move |cx| {
        let read = cx.background_executor().spawn(async move {
            let changes = orchestrator::git::changes(&path).ok().flatten();
            let listings: Vec<(PathBuf, Option<Vec<Entry>>)> = folders.into_iter().map(|folder| { let entries = orchestrator::files::list(&folder).ok(); (folder, entries) }).collect();
            (changes, listings)
        });
        let (changes, listings) = read.await;
        let _ = hub.update(cx, |hub, cx| {
            hub.refreshing = false;
            let mut redraw = false;
            match changes {
                Some(changes) if hub.changes.get(&id).is_none_or(|before| **before != changes) => {
                    hub.changes.insert(id, Rc::new(changes));
                    redraw = true;
                }
                Some(_) => {}
                None => redraw |= hub.changes.remove(&id).is_some(),
            }
            for (folder, entries) in listings {
                match entries {
                    Some(entries) if hub.listings.get(&folder).is_none_or(|before| **before != entries) => {
                        hub.listings.insert(folder, Rc::new(entries));
                        redraw = true;
                    }
                    Some(_) => {}
                    None => redraw |= hub.listings.remove(&folder).is_some(),
                }
            }
            if redraw {
                cx.notify();
            }
        });
    }))
}

impl Workbench {
    pub(super) fn is_hub_home(&self) -> bool {
        self.hub_role == Role::Home
    }

    /// What replacing the window's workbench means in the hub's window: another folder is another project beside the
    /// others, no folder is the agents, and a reload builds the project's editor again.
    pub(super) fn relaunch_in_hub(&mut self, reason: ShutdownReason, workspace: Option<&config::workspace::Workspace>, window: &mut Window, cx: &mut Context<Self>) -> Option<crate::commands::Outcome> {
        if self.hub_role == Role::None {
            return None;
        }
        let project = hub(cx)?.read(cx).project_in_front();
        match (reason, workspace) {
            (ShutdownReason::Reload, _) => {
                if let Some(project) = project.filter(|_| self.hub_role == Role::Project) {
                    self.shutdown(reason, window, cx, move |workbench, window, cx| {
                        workbench.lifecycle.window_closed = true;
                        workbench.delete_wait_markers();
                        workbench.remove_auxiliary_windows(cx);
                        run_later(window, cx, move |window, cx| {
                            set_mode(Mode::Agent, window, cx);
                            edit(cx, |hub| hub.mounted.remove(&project));
                            run_later(window, cx, |window, cx| set_mode(Mode::Code, window, cx));
                        });
                    });
                }
            }
            (_, Some(workspace)) => {
                // A `.code-workspace` of several folders is not one project: it keeps a window of its own.
                let Some(folder) = project_folder(workspace) else {
                    let request = WindowRequest { workspace: Some(workspace.clone()), ..WindowRequest::default() };
                    cx.defer(move |cx| {
                        if let Err(error) = crate::open_window(request, cx) {
                            eprintln!("[hub] opening a workspace: {error:#}");
                        }
                    });
                    return Some(crate::commands::Outcome::done());
                };
                run_later(window, cx, move |window, cx| {
                    if let Some(project) = edit(cx, |hub| hub.model.add_project(&folder, None)) {
                        edit(cx, |hub| hub.screen = Screen::Project(project));
                        set_mode(Mode::Code, window, cx);
                    }
                });
            }
            (_, None) => run_later(window, cx, |window, cx| set_mode(Mode::Agent, window, cx)),
        }
        Some(crate::commands::Outcome::done())
    }

    /// The native views a workbench out of sight would leave over the one in front.
    fn park(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for panel in &self.webview_panels.panels {
            if let Some(webview) = &panel.webview {
                webview.hide();
            }
        }
        self.hide_context_menu(window, cx);
    }
}
