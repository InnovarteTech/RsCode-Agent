//! The hub's questions: a name in the quick input, a project in a list, a directory in the system's dialog.

use gpui::{App, PromptLevel, Window};
use orchestrator::{AgentId, FolderId, ItemId, Place, ProjectId, Row, SavedId, Status};
use serde_json::Value;

use super::{Mode, edit, hub, ui};
use crate::quick_input::{Entry, Item, Kind, QuickInput};

/// Asks for one line and hands over what the user typed, unless it is empty.
fn ask(title: &str, placeholder: &str, value: String, window: &mut Window, cx: &mut App, then: impl FnOnce(String, &mut Window, &mut App) + 'static) {
    let Some(shown) = hub(cx).map(|hub| hub.read(cx).shown()) else { return };
    let mut input = QuickInput::new(0, Kind::InputBox);
    input.title = Some(title.to_owned());
    input.placeholder = Some(placeholder.to_owned());
    let length = value.encode_utf16().count();
    input.set_value(value);
    input.value_selection = Some((0, length));
    let answer = shown.update(cx, |workbench, cx| workbench.ask_input(input, window, cx));
    let handle = window.window_handle();
    cx.spawn(async move |cx| {
        let Ok(Ok(Value::String(text))) = answer.await else { return };
        if !text.trim().is_empty() {
            let _ = handle.update(cx, |_, window, cx| then(text, window, cx));
        }
    })
    .detach();
}

/// Lets the user pick one of `items`, whose handles are their places in it.
fn pick(placeholder: &str, items: Vec<Item>, window: &mut Window, cx: &mut App, then: impl FnOnce(usize, &mut Window, &mut App) + 'static) {
    let Some(shown) = hub(cx).map(|hub| hub.read(cx).shown()) else { return };
    let mut input = QuickInput::new(0, Kind::QuickPick);
    input.placeholder = Some(placeholder.to_owned());
    input.match_on_description = true;
    input.set_items(items.into_iter().enumerate().map(|(index, item)| Entry::Item(Item { handle: index as i64, ..item })).collect());
    let answer = shown.update(cx, |workbench, cx| workbench.choose(input, window, cx));
    let handle = window.window_handle();
    cx.spawn(async move |cx| {
        let Ok(Ok(Value::Number(index))) = answer.await else { return };
        let Some(index) = index.as_u64() else { return };
        let _ = handle.update(cx, |_, window, cx| then(index as usize, window, cx));
    })
    .detach();
}

/// "Clientes › Loja", the folders around an item.
fn around(id: ItemId, cx: &App) -> String {
    let Some(hub) = hub(cx) else { return String::new() };
    hub.read(cx).model.folders_around(id).iter().map(|folder| folder.name.as_str()).collect::<Vec<_>>().join(" › ")
}

pub fn go_to_project(window: &mut Window, cx: &mut App) {
    let Some(hub) = hub(cx) else { return };
    let projects: Vec<(ProjectId, String, std::path::PathBuf, bool)> = hub.read_with(cx, |hub, _| {
        let waits = |project: &orchestrator::Project| project.agents.iter().any(|agent| hub.status(agent.id) == Status::NeedsYou);
        hub.model.projects().map(|project| (project.id, project.name.clone(), project.path.clone(), waits(project))).collect()
    });
    let items = projects.iter().map(|(id, name, path, waits)| {
        let folders = around(ItemId::Project(*id), cx);
        let description = if folders.is_empty() { ui::short_path(path) } else { format!("{folders}   {}", ui::short_path(path)) };
        Item { label: name.clone(), description: Some(description), detail: waits.then(|| "Espera você".to_owned()), ..Item::default() }
    });
    let items = items.collect();
    pick("Ir para projeto", items, window, cx, move |index, window, cx| {
        if let Some((id, ..)) = projects.get(index) {
            match super::hub(cx).is_some_and(|hub| hub.read(cx).in_code()) {
                true => {
                    edit(cx, |hub| hub.screen = super::Screen::Project(*id));
                    super::set_mode(Mode::Code, window, cx);
                }
                false => super::open_project(*id, window, cx),
            }
        }
    });
}

pub fn new_folder(parent: Option<FolderId>, window: &mut Window, cx: &mut App) {
    let title = if parent.is_some() { "Nova Subpasta" } else { "Nova Pasta" };
    ask(title, "Nome da pasta", String::new(), window, cx, move |name, _, cx| {
        edit(cx, |hub| {
            hub.model.add_folder(&name, parent);
            if let Some(folder) = parent.and_then(|parent| hub.model.folder_mut(parent)) {
                folder.collapsed = false;
            }
        });
    });
}

pub fn rename_folder(id: FolderId, window: &mut Window, cx: &mut App) {
    let Some(name) = hub(cx).and_then(|hub| hub.read(cx).model.folder(id).map(|folder| folder.name.clone())) else { return };
    ask("Renomear Pasta", "Nome da pasta", name, window, cx, move |name, _, cx| { edit(cx, |hub| hub.model.rename_folder(id, &name)); });
}

pub fn rename_project(id: ProjectId, window: &mut Window, cx: &mut App) {
    let Some(name) = hub(cx).and_then(|hub| hub.read(cx).model.project(id).map(|project| project.name.clone())) else { return };
    ask("Renomear Projeto", "Nome mostrado; o diretório não muda", name, window, cx, move |name, _, cx| { edit(cx, |hub| hub.model.rename_project(id, &name)); });
}

pub fn rename_agent(id: AgentId, window: &mut Window, cx: &mut App) {
    let name = super::sidebar::agent_title(id, cx);
    ask("Renomear Agente", "Nome do agente", name, window, cx, move |name, _, cx| { edit(cx, |hub| hub.model.rename_agent(id, &name)); });
}

/// The saved terminals of a project and of all of them, to open one, save a new one or forget one.
pub fn saved_terminals(project: Option<ProjectId>, window: &mut Window, cx: &mut App) {
    let (ids, mut items) = saved_items(project, cx);
    items.push(Item { label: "Salvar Novo Terminal…".to_owned(), icon: Some("add".to_owned()), ..Item::default() });
    if !ids.is_empty() {
        items.push(Item { label: "Esquecer um Terminal Salvo…".to_owned(), icon: Some("trash".to_owned()), ..Item::default() });
    }
    pick("Terminais salvos", items, window, cx, move |index, window, cx| match ids.get(index) {
        Some(id) => super::open_saved(project, *id, window, cx),
        None if index == ids.len() => save_terminal(project, window, cx),
        None => {
            let (ids, items) = saved_items(project, cx);
            pick("Qual terminal esquecer?", items, window, cx, move |index, _, cx| {
                if let Some(id) = ids.get(index) {
                    edit(cx, |hub| hub.model.forget_saved(*id));
                }
            });
        }
    });
}

fn saved_items(project: Option<ProjectId>, cx: &App) -> (Vec<SavedId>, Vec<Item>) {
    let Some(hub) = hub(cx) else { return Default::default() };
    let saved = hub.read(cx).model.saved_for(project).into_iter().map(|(project, saved)| {
        let detail = if project.is_none() { Some("Em todos os projetos".to_owned()) } else { None };
        (saved.id, Item { label: saved.name.clone(), description: Some(saved.command.clone()), detail, icon: Some("terminal".to_owned()), ..Item::default() })
    });
    saved.unzip()
}

/// Asks for a name, a command and, from a project, where it shows; saves the terminal and opens it.
pub fn save_terminal(project: Option<ProjectId>, window: &mut Window, cx: &mut App) {
    ask("Salvar Terminal", "Nome, como Banco de Dados", String::new(), window, cx, move |name, window, cx| {
        ask("Comando do Terminal", "Como ssh loja ou psql loja. Fica salvo em texto: não ponha senhas", String::new(), window, cx, move |command, window, cx| {
            let save = move |target: Option<ProjectId>, window: &mut Window, cx: &mut App| {
                if let Some(id) = edit(cx, |hub| hub.model.save_terminal(target, &name, &command)).flatten() {
                    super::open_saved(target, id, window, cx);
                }
            };
            let Some(title) = project.and_then(|id| super::hub(cx)?.read(cx).model.project(id).map(|project| project.name.clone())) else { return save(None, window, cx) };
            let items = [format!("Só em {title}"), "Em todos os projetos".to_owned()].map(|label| Item { label, ..Item::default() });
            pick("Onde ele aparece?", items.into(), window, cx, move |index, window, cx| save(project.filter(|_| index == 0), window, cx));
        });
    });
}

/// Moves a folder or a project into another folder, picked from a list.
pub fn move_to(id: ItemId, window: &mut Window, cx: &mut App) {
    let Some(hub) = hub(cx) else { return };
    let folders: Vec<FolderId> = hub.read(cx).model.rows(true).into_iter().filter_map(|(_, row)| if let Row::Folder(folder) = row { Some(folder.id) } else { None }).collect();
    // A folder does not go into itself or what it holds.
    let inside = |folder: FolderId, cx: &App| ItemId::Folder(folder) == id || hub.read(cx).model.folders_around(ItemId::Folder(folder)).iter().any(|around| ItemId::Folder(around.id) == id);
    let targets: Vec<Option<FolderId>> = std::iter::once(None).chain(folders.into_iter().filter(|folder| !inside(*folder, cx)).map(Some)).collect();
    let items = targets.iter().map(|target| match target {
        None => Item { label: "Fora das pastas".to_owned(), icon: Some("home".to_owned()), ..Item::default() },
        Some(folder) => {
            let label = hub.read(cx).model.folder(*folder).map(|folder| folder.name.clone()).unwrap_or_default();
            Item { label, description: Some(around(ItemId::Folder(*folder), cx)).filter(|around| !around.is_empty()), icon: Some("folder".to_owned()), ..Item::default() }
        }
    });
    let items = items.collect();
    pick("Mover para a pasta", items, window, cx, move |index, _, cx| {
        if let Some(target) = targets.get(index) {
            edit(cx, |hub| hub.model.move_item(id, Place::Into(*target)));
        }
    });
}

/// Asks for directories and puts them in the sidebar; the last one opens.
pub fn add_project(folder: Option<FolderId>, window: &mut Window, cx: &mut App) {
    let dialog = crate::file_dialog::FileDialog { title: Some("Abrir Pasta".to_owned()), button_label: Some("Abrir".to_owned()), folders: true, multiple: true, ..Default::default() };
    let picked = crate::file_dialog::show_open_dialog(dialog, cx);
    let handle = window.window_handle();
    cx.spawn(async move |cx| {
        let Ok(paths) = picked.await else { return };
        let _ = handle.update(cx, |_, window, cx| {
            let Some((last, others)) = paths.split_last() else { return };
            edit(cx, |hub| {
                for path in others {
                    hub.model.add_project(path, folder);
                }
            });
            super::add_folder_as_project(last, folder, window, cx);
        });
    })
    .detach();
}

/// Closes an agent, asking first while it works.
pub fn confirm_close(id: AgentId, window: &mut Window, cx: &mut App) {
    let busy = hub(cx).is_some_and(|hub| matches!(hub.read(cx).status(id), Status::Working | Status::NeedsYou));
    if !busy {
        return super::close_agent(id, window, cx);
    }
    let message = format!("Encerrar \"{}\"?", super::sidebar::agent_title(id, cx));
    confirm(message, "O agente ainda está trabalhando.", "Encerrar", window, cx, move |window, cx| super::close_agent(id, window, cx));
}

pub fn confirm_remove_project(id: ProjectId, window: &mut Window, cx: &mut App) {
    let Some(name) = hub(cx).and_then(|hub| hub.read(cx).model.project(id).map(|project| project.name.clone())) else { return };
    confirm(format!("Tirar {name} da barra lateral?"), "Nada é apagado do disco. Os agentes abertos nele são encerrados.", "Tirar", window, cx, move |window, cx| super::remove_project(id, window, cx));
}

/// Asks before the window closes on agents in the middle of a turn: whether to leave. `None` with none.
pub fn confirm_leave(window: &mut Window, cx: &mut App) -> Option<gpui::Task<bool>> {
    let hub = hub(cx)?;
    let working = hub.read(cx).count(orchestrator::Status::Working) + hub.read(cx).count(orchestrator::Status::NeedsYou);
    let message = match working {
        0 => return None,
        1 => "1 agente está trabalhando. Sair mesmo assim?".to_owned(),
        working => format!("{working} agentes estão trabalhando. Sair mesmo assim?"),
    };
    let answer = crate::dialog::show_message_box(window, crate::dialog::InTests::Confirm, PromptLevel::Warning, &message, Some("A tarefa é interrompida. As conversas voltam de onde pararam quando você abrir de novo."), &["Sair", "Cancelar"], None, cx);
    Some(cx.background_executor().spawn(async move { matches!(answer.await, Ok((0, _))) }))
}

fn confirm(message: String, detail: &str, button: &str, window: &mut Window, cx: &mut App, then: impl FnOnce(&mut Window, &mut App) + 'static) {
    let answer = crate::dialog::show_message_box(window, crate::dialog::InTests::Confirm, PromptLevel::Warning, &message, Some(detail), &[button, "Cancelar"], None, cx);
    let handle = window.window_handle();
    cx.spawn(async move |cx| {
        if let Ok((0, _)) = answer.await {
            let _ = handle.update(cx, |_, window, cx| then(window, cx));
        }
    })
    .detach();
}
