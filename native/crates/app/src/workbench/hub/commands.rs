//! The hub's commands and menus. Every workbench of the window has the commands, so a shortcut works on either side;
//! their titles, keys and palette entries come from the built-in `agent-hub` extension.

use gpui::{App, Bounds, Context, Pixels, Window};
use orchestrator::{AgentId, AgentKind, FolderId, ItemId, OpenWith, ProjectId};
use serde_json::{Value, json};

use super::{Mode, Role, dialogs, edit, hub, run_later};
use crate::commands::Outcome;
use crate::menus::MenuAction;
use crate::workbench::Workbench;

type Action = fn(Option<u64>, &mut Window, &mut App);

/// How many saved terminals a menu shows; the list of `hub.savedTerminals` has them all.
const SAVED_IN_MENU: usize = 9;

const COMMANDS: &[(&str, Action)] = &[
    ("hub.toggleCode", |_, window, cx| super::toggle_mode(window, cx)),
    ("hub.goToProject", |_, window, cx| dialogs::go_to_project(window, cx)),
    ("hub.nextWaiting", |_, window, cx| super::next_waiting(window, cx)),
    ("hub.showBoard", |_, window, cx| super::show_board(window, cx)),
    ("hub.toggleTerminal", |_, window, cx| super::toggle_floating(window, cx)),
    ("hub.split", |_, window, cx| super::split(window, cx)),
    ("hub.toggleSimulator", |_, window, cx| super::simulator::toggle(window, cx)),
    ("hub.nextAgent", |_, window, cx| super::cycle(1, window, cx)),
    ("hub.previousAgent", |_, window, cx| super::cycle(-1, window, cx)),
    ("hub.toggleChat", |_, window, cx| {
        let Some(hub) = hub(cx).map(|hub| hub.read(cx)) else { return };
        let Some((_, agent)) = hub.front().and_then(|agent| hub.model.agent(agent)) else { return };
        let (id, claude, open) = (agent.id, agent.kind == AgentKind::Claude, hub.chats.contains_key(&agent.id));
        if claude {
            super::chat_view::toggle(id, !open, window, cx);
        }
    }),
    ("hub.newClaude", |project, window, cx| new_agent(project, AgentKind::Claude, window, cx)),
    ("hub.newCodex", |project, window, cx| new_agent(project, AgentKind::Codex, window, cx)),
    ("hub.newTerminal", |project, window, cx| new_agent(project, AgentKind::Terminal, window, cx)),
    ("hub.newLooseClaude", |_, window, cx| { super::new_agent(None, AgentKind::Claude, None, window, cx); }),
    ("hub.newLooseCodex", |_, window, cx| { super::new_agent(None, AgentKind::Codex, None, window, cx); }),
    ("hub.newLooseTerminal", |_, window, cx| { super::new_agent(None, AgentKind::Terminal, None, window, cx); }),
    ("hub.savedTerminals", |project, window, cx| dialogs::saved_terminals(project.map(ProjectId).or_else(|| front(cx)), window, cx)),
    ("hub.saveTerminal", |project, window, cx| dialogs::save_terminal(project.map(ProjectId).or_else(|| front(cx)), window, cx)),
    ("hub.openCode", |project, window, cx| {
        if let Some(project) = project {
            edit(cx, |hub| hub.screen = super::Screen::Project(ProjectId(project)));
        }
        super::set_mode(Mode::Code, window, cx);
    }),
    ("hub.closeCode", |project, window, cx| {
        if let Some(project) = project.map(ProjectId).or_else(|| front(cx)) {
            super::close_code(project, window, cx);
        }
    }),
    ("hub.closeAgent", |agent, window, cx| {
        if let Some(agent) = agent.map(AgentId).or_else(|| hub(cx).and_then(|hub| hub.read(cx).front())) {
            dialogs::confirm_close(agent, window, cx);
        }
    }),
    ("hub.renameAgent", |agent, window, cx| {
        if let Some(agent) = agent.map(AgentId).or_else(|| hub(cx).and_then(|hub| hub.read(cx).front())) {
            dialogs::rename_agent(agent, window, cx);
        }
    }),
    ("hub.restartAgent", |agent, window, cx| {
        if let Some(agent) = agent {
            super::main_card::resume(AgentId(agent), window, cx);
        }
    }),
    ("hub.addProject", |folder, window, cx| dialogs::add_project(folder.map(FolderId), window, cx)),
    ("hub.newFolder", |folder, window, cx| dialogs::new_folder(folder.map(FolderId), window, cx)),
    ("hub.renameFolder", |folder, window, cx| {
        if let Some(folder) = folder {
            dialogs::rename_folder(FolderId(folder), window, cx);
        }
    }),
    ("hub.moveFolder", |folder, window, cx| {
        if let Some(folder) = folder {
            dialogs::move_to(ItemId::Folder(FolderId(folder)), window, cx);
        }
    }),
    ("hub.removeFolder", |folder, _, cx| {
        if let Some(folder) = folder {
            edit(cx, |hub| hub.model.remove_folder(FolderId(folder)));
        }
    }),
    ("hub.renameProject", |project, window, cx| {
        if let Some(project) = project.map(ProjectId).or_else(|| front(cx)) {
            dialogs::rename_project(project, window, cx);
        }
    }),
    ("hub.moveProject", |project, window, cx| {
        if let Some(project) = project.map(ProjectId).or_else(|| front(cx)) {
            dialogs::move_to(ItemId::Project(project), window, cx);
        }
    }),
    ("hub.removeProject", |project, window, cx| {
        if let Some(project) = project.map(ProjectId).or_else(|| front(cx)) {
            dialogs::confirm_remove_project(project, window, cx);
        }
    }),
    ("hub.nextColor", |project, _, cx| {
        if let Some(project) = project {
            edit(cx, |hub| {
                if let Some(project) = hub.model.project_mut(ProjectId(project)) {
                    project.color = (project.color + 1) % orchestrator::model::TILE_COLORS;
                }
            });
        }
    }),
    ("hub.revealProject", |project, _, cx| {
        let path = project.map(ProjectId).or_else(|| front(cx)).and_then(|id| hub(cx)?.read(cx).model.project(id).map(|project| project.path.clone()));
        if let Some(path) = path {
            cx.reveal_path(&path);
        }
    }),
    ("hub.openWithClaude", |project, _, cx| open_with(project, OpenWith::Claude, cx)),
    ("hub.openWithCodex", |project, _, cx| open_with(project, OpenWith::Codex, cx)),
    ("hub.openWithTerminal", |project, _, cx| open_with(project, OpenWith::Terminal, cx)),
    ("hub.openWithLast", |project, _, cx| open_with(project, OpenWith::Last, cx)),
];

fn front(cx: &App) -> Option<ProjectId> {
    hub(cx).and_then(|hub| hub.read(cx).project_in_front())
}

fn new_agent(project: Option<u64>, kind: AgentKind, window: &mut Window, cx: &mut App) {
    let project = project.map(ProjectId).or_else(|| hub(cx).and_then(|hub| hub.read(cx).project_in_front().or(hub.read(cx).model.active)));
    super::new_agent(project, kind, None, window, cx);
}

fn open_with(project: Option<u64>, open_with: OpenWith, cx: &mut App) {
    if let Some(project) = project.map(ProjectId).or_else(|| front(cx)) {
        edit(cx, |hub| {
            if let Some(project) = hub.model.project_mut(project) {
                project.open_with = open_with;
            }
        });
    }
}

/// Whether a command does its work on the home workbench itself: its terminals, its lists and the window. Every other
/// command is the editor's, and brings the project's editor to the front.
fn stays_home(id: &str) -> bool {
    const HERE: &[&str] = &["hub.", "list.", "quickInput.", "notification.", "notifications.", "workbench.action.zoom", "workbench.action.quickOpenSelect", "workbench.action.quickOpenNavigate"];
    const EDITOR_TERMINALS: &[&str] = &["workbench.action.terminal.new", "workbench.action.terminal.split", "workbench.action.terminal.toggleTerminal", "workbench.action.terminal.focus", "workbench.action.terminal.openSettings", "workbench.action.terminal.selectDefaultShell"];
    const ALSO: &[&str] = &[
        "workbench.action.quit",
        "workbench.action.closeWindow",
        "workbench.action.toggleFullScreen",
        "workbench.action.newWindow",
        "workbench.action.reloadWindow",
        "workbench.action.showCommands",
        "workbench.action.closeQuickOpen",
        "workbench.action.acceptSelectedQuickOpenItem",
        "workbench.action.minimizeWindow",
        "workbench.action.showAboutDialog",
        "runCommands",
        "setContext",
    ];
    let terminal = id.starts_with("workbench.action.terminal.") && !(EDITOR_TERMINALS.contains(&id) || id.starts_with("workbench.action.terminal.new"));
    terminal || HERE.iter().any(|prefix| id.starts_with(prefix)) || ALSO.contains(&id) || id.starts_with('_')
}

impl Workbench {
    pub(in crate::workbench) fn register_hub_commands(&mut self) {
        for &(id, action) in COMMANDS {
            self.commands.register(id, move |_, args, window, cx| {
                let argument = args.first().and_then(Value::as_u64);
                run_later(window, cx, move |window, cx| action(argument, window, cx));
                Outcome::done()
            });
        }
        // A menu hands every one of its commands the same argument, the project: the place in the list is in the id.
        for index in 0..SAVED_IN_MENU {
            self.commands.register(&format!("hub.openSaved{index}"), move |_, args, window, cx| {
                let project = args.first().and_then(Value::as_u64).map(ProjectId);
                run_later(window, cx, move |window, cx| {
                    let saved = hub(cx).and_then(|hub| hub.read(cx).model.saved_for(project).get(index).map(|(_, saved)| saved.id));
                    if let Some(saved) = saved {
                        super::open_saved(project, saved, window, cx);
                    }
                });
                Outcome::done()
            });
        }
    }

    /// Hands a command the hub's own workbench has no use for to the project's editor. The arguments come back when
    /// it runs here.
    pub(crate) fn forward_to_editor(&mut self, id: &str, args: Vec<Value>, window: &mut Window, cx: &mut Context<Self>) -> Result<Outcome, Vec<Value>> {
        // What is typed in a quick input stays in it.
        if self.hub_role != Role::Home || hub(cx).is_none() || stays_home(id) || self.quick_inputs.current().is_some() {
            return Err(args);
        }
        // Closing an agent is what closing an editor means here.
        if matches!(id, "workbench.action.closeActiveEditor" | "workbench.action.terminal.kill" | "workbench.action.terminal.killEditor") {
            run_later(window, cx, |window, cx| {
                if let Some(agent) = hub(cx).and_then(|hub| hub.read(cx).front()) {
                    dialogs::confirm_close(agent, window, cx);
                }
            });
            return Ok(Outcome::done());
        }
        let id = id.to_owned();
        run_later(window, cx, move |window, cx| super::forward(id, args, window, cx));
        Ok(Outcome::done())
    }
}

fn item(id: &str, title: &str) -> MenuAction {
    checked(id, title, false)
}

fn checked(id: &str, title: &str, checked: bool) -> MenuAction {
    MenuAction::Command { id: id.to_owned(), title: title.to_owned(), enabled: true, checked, alt: None }
}

fn show(actions: Vec<MenuAction>, argument: Option<u64>, anchor: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
    let Some(shown) = hub(cx).map(|hub| hub.read(cx).shown()) else { return };
    shown.update(cx, |workbench, cx| {
        let context = workbench.key_context(window);
        workbench.show_context_menu_actions(actions, &context, anchor, argument.map(|argument| json!(argument)).into_iter().collect(), window, cx);
        cx.notify();
    });
}

/// The `+` of a project's tabs, or of the loose terminals.
pub fn new_agent_menu(project: Option<ProjectId>, anchor: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
    let mut actions = match project {
        Some(_) => vec![item("hub.newClaude", "Claude Code"), item("hub.newCodex", "Codex"), item("hub.newTerminal", "Terminal"), MenuAction::Separator, item("hub.toggleCode", "Código")],
        None => vec![item("hub.newLooseTerminal", "Terminal"), item("hub.newLooseClaude", "Claude Code"), item("hub.newLooseCodex", "Codex")],
    };
    let saved: Vec<String> = hub(cx).map(|hub| hub.read(cx).model.saved_for(project).into_iter().map(|(_, saved)| saved.name.clone()).collect()).unwrap_or_default();
    actions.push(MenuAction::Separator);
    // An ampersand in a menu's title marks the key that picks it.
    actions.extend(saved.iter().take(SAVED_IN_MENU).enumerate().map(|(index, name)| item(&format!("hub.openSaved{index}"), &name.replace('&', "&&"))));
    actions.push(if saved.is_empty() { item("hub.saveTerminal", "Salvar Terminal…") } else { item("hub.savedTerminals", "Terminais Salvos…") });
    show(actions, project.map(|project| project.0), anchor, window, cx);
}

pub fn folder_add_menu(folder: FolderId, anchor: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
    show(vec![item("hub.addProject", "Adicionar Projeto…"), item("hub.newFolder", "Nova Subpasta…")], Some(folder.0), anchor, window, cx);
}

pub fn sidebar_menu(anchor: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
    show(vec![item("hub.addProject", "Abrir Pasta…"), item("hub.newFolder", "Nova Pasta…"), MenuAction::Separator, item("hub.newLooseTerminal", "Terminal Avulso")], None, anchor, window, cx);
}

pub fn folder_menu(folder: FolderId, anchor: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
    let actions = vec![
        item("hub.addProject", "Adicionar Projeto…"),
        item("hub.newFolder", "Nova Subpasta…"),
        MenuAction::Separator,
        item("hub.renameFolder", "Renomear…"),
        item("hub.moveFolder", "Mover para…"),
        MenuAction::Separator,
        item("hub.removeFolder", "Desfazer Pasta"),
    ];
    show(actions, Some(folder.0), anchor, window, cx);
}

pub fn project_menu(id: ProjectId, anchor: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
    let Some(hub) = hub(cx) else { return };
    let Some(open_with) = hub.read(cx).model.project(id).map(|project| project.open_with) else { return };
    let editor = hub.read(cx).mounted.contains_key(&id);
    let choice = |id: &str, title: &str, value: OpenWith| checked(id, title, open_with == value);
    let mut actions = vec![
        item("hub.newClaude", "Novo Claude Code"),
        item("hub.newCodex", "Novo Codex"),
        item("hub.newTerminal", "Novo Terminal"),
        item("hub.openCode", "Abrir Código"),
        MenuAction::Separator,
        MenuAction::Submenu {
            title: "Ao Clicar, Abrir".to_owned(),
            actions: vec![choice("hub.openWithClaude", "Claude Code", OpenWith::Claude), choice("hub.openWithCodex", "Codex", OpenWith::Codex), choice("hub.openWithTerminal", "Terminal", OpenWith::Terminal), choice("hub.openWithLast", "Onde Parei", OpenWith::Last)],
            checked: false,
        },
        MenuAction::Separator,
        item("hub.renameProject", "Renomear…"),
        item("hub.moveProject", "Mover para…"),
        item("hub.nextColor", "Trocar Cor"),
        item("hub.revealProject", if cfg!(target_os = "macos") { "Mostrar no Finder" } else { "Mostrar no Gerenciador de Arquivos" }),
        MenuAction::Separator,
    ];
    if editor {
        actions.push(item("hub.closeCode", "Fechar Código"));
    }
    actions.push(item("hub.removeProject", "Tirar da Barra Lateral…"));
    show(actions, Some(id.0), anchor, window, cx);
}

pub fn agent_menu(id: AgentId, anchor: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
    let running = hub(cx).is_some_and(|hub| hub.read(cx).terminals.contains_key(&id));
    let mut actions = vec![item("hub.renameAgent", "Renomear…")];
    if !running {
        actions.push(item("hub.restartAgent", "Retomar"));
    }
    actions.extend([MenuAction::Separator, item("hub.closeAgent", "Encerrar")]);
    show(actions, Some(id.0), anchor, window, cx);
}

#[cfg(test)]
mod tests {
    use super::stays_home;

    #[test]
    fn the_editor_s_commands_go_to_the_editor() {
        for id in ["hub.toggleCode", "workbench.action.terminal.copySelection", "workbench.action.quit", "list.focusDown"] {
            assert!(stays_home(id), "{id}");
        }
        for id in ["workbench.action.quickOpen", "workbench.action.findInFiles", "workbench.action.terminal.new", "workbench.action.terminal.toggleTerminal", "workbench.action.files.save"] {
            assert!(!stays_home(id), "{id}");
        }
    }
}
