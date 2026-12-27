//! The tree of folders, projects and agents, and the same as a narrow strip of tiles beside the editor. Folders are the
//! user's own, nested as they like: a row dragged onto a folder goes in it, onto an edge of a row before or after it.

use gpui::prelude::*;
use gpui::{AnyElement, App, Bounds, Context, Div, ExternalPaths, FontWeight, MouseButton, MouseDownEvent, Stateful, Window, div, px, rgb};
use orchestrator::{Agent, AgentId, Folder, FolderId, ItemId, Place, Project, Row, Status};

use super::region::Region;
use super::{Hub, Screen, commands, dialogs, edit, hub, ui};

const INDENT: f32 = 14.;

/// A folder or a project on its way to another place.
#[derive(Clone)]
struct DraggedRow {
    id: ItemId,
    name: String,
}

impl Render for DraggedRow {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().px(px(10.)).py(px(5.)).rounded(px(7.)).bg(rgb(ui::RAISED)).border_1().border_color(ui::line()).text_size(px(13.)).text_color(rgb(ui::TEXT)).child(self.name.clone())
    }
}

/// Where a dragged row can fall on a row: a half or a third of it, marked while the pointer is there.
fn drop_zone(name: &'static str, index: usize, place: Place, line_on_top: bool) -> Stateful<Div> {
    let zone = div().id((name, index)).absolute().left_0().right_0();
    let zone = match place {
        Place::Into(_) => zone.drag_over::<DraggedRow>(|zone, _, _, _| zone.bg(ui::tint(ui::ACCENT, 0.2)).rounded(px(8.))),
        _ => zone.drag_over::<DraggedRow>(move |zone, _, _, _| match line_on_top {
            true => zone.border_t_2().border_color(rgb(ui::ACCENT)),
            false => zone.border_b_2().border_color(rgb(ui::ACCENT)),
        }),
    };
    zone.on_drop(move |row: &DraggedRow, _, cx| {
        cx.stop_propagation();
        let id = row.id;
        edit(cx, |hub| hub.model.move_item(id, place));
    })
}

fn row(id: impl Into<gpui::ElementId>, depth: usize, selected: bool) -> Stateful<Div> {
    div()
        .id(id)
        .relative()
        .flex_none()
        .w_full()
        .pl(px(10. + INDENT * depth as f32))
        .pr(px(8.))
        .flex()
        .items_center()
        .gap(px(9.))
        .rounded(px(8.))
        .when(selected, |row| {
            row.bg(ui::tint(ui::ACCENT, 0.12)).child(div().absolute().left_0().top(px(8.)).bottom(px(8.)).w(px(3.)).rounded_full().bg(rgb(ui::ACCENT)).shadow(ui::glow(ui::ACCENT, 10., 0.7)))
        })
        .when(!selected, |row| row.hover(|row| row.bg(ui::veil(0x0d))))
}

fn at(event: &MouseDownEvent) -> Bounds<gpui::Pixels> {
    Bounds { origin: event.position, size: Default::default() }
}

fn folder_row(folder: &Folder, depth: usize, waiting: usize, index: usize, dragging: bool, cx: &App) -> AnyElement {
    let id = folder.id;
    let chevron = if folder.collapsed { "chevron-right" } else { "chevron-down" };
    row(("hub-folder", id.0 as usize), depth, false)
        .group("hub-folder")
        .h(px(30.))
        .child(ui::glyph(chevron, 14., rgb(ui::DIM), cx))
        .child(div().flex_1().min_w_0().truncate().text_color(rgb(ui::MUTED)).child(folder.name.clone()))
        // What is inside a closed folder still says that it waits.
        .when(folder.collapsed && waiting > 0, |row| row.child(ui::state_mark(Status::NeedsYou, 0, cx)))
        .child(
            div()
                .id(("hub-folder-add", id.0 as usize))
                .size(px(20.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(5.))
                .hover(|button| button.bg(ui::veil(0x16)))
                .child(ui::glyph("add", 14., rgb(ui::DIM), cx))
                .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                    cx.stop_propagation();
                    commands::folder_add_menu(id, at(event), window, cx);
                }),
        )
        .on_click(move |_, _, cx| {
            edit(cx, |hub| {
                if let Some(folder) = hub.model.folder_mut(id) {
                    folder.collapsed = !folder.collapsed;
                }
            });
        })
        .on_mouse_down(MouseButton::Right, move |event, window, cx| {
            cx.stop_propagation();
            commands::folder_menu(id, at(event), window, cx);
        })
        .on_drag(DraggedRow { id: ItemId::Folder(id), name: folder.name.clone() }, |row, _, _, cx| cx.new(|_| row.clone()))
        .on_drop(move |paths: &ExternalPaths, window, cx| {
            cx.stop_propagation();
            for path in paths.paths().iter().filter(|path| path.is_dir()) {
                super::add_folder_as_project(path, Some(id), window, cx);
            }
        })
        .when(dragging, |row| {
            row.child(drop_zone("into-folder", index, Place::Into(Some(id)), false).top(px(8.)).bottom_0()).child(drop_zone("before-folder", index, Place::Before(ItemId::Folder(id)), true).top_0().h(px(8.)))
        })
        .into_any_element()
}

fn project_row(project: &Project, depth: usize, selected: bool, index: usize, dragging: bool, cx: &App) -> AnyElement {
    let id = project.id;
    row(("hub-project", id.0 as usize), depth, selected)
        .group("hub-project")
        .h(px(36.))
        .child(ui::tile(project, 24.))
        .child(div().flex_1().min_w_0().truncate().text_size(px(14.)).font_weight(FontWeight::MEDIUM).child(project.name.clone()))
        .child(
            div()
                .id(("hub-project-add", id.0 as usize))
                .size(px(20.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(5.))
                .invisible()
                .group_hover("hub-project", |button| button.visible())
                .hover(|button| button.bg(ui::veil(0x16)))
                .child(ui::glyph("add", 14., rgb(ui::DIM), cx))
                .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                    cx.stop_propagation();
                    commands::new_agent_menu(Some(id), at(event), window, cx);
                }),
        )
        .when(project.agents.is_empty(), |row| row.child(ui::state_mark(Status::Idle, 0, cx)))
        .on_click(move |_, window, cx| super::open_project(id, window, cx))
        .on_mouse_down(MouseButton::Right, move |event, window, cx| {
            cx.stop_propagation();
            commands::project_menu(id, at(event), window, cx);
        })
        .on_drag(DraggedRow { id: ItemId::Project(id), name: project.name.clone() }, |row, _, _, cx| cx.new(|_| row.clone()))
        .when(dragging, |row| {
            let place = ItemId::Project(id);
            row.child(drop_zone("before-project", index, Place::Before(place), true).top_0().h(px(18.))).child(drop_zone("after-project", index, Place::After(place), false).bottom_0().h(px(18.)))
        })
        .into_any_element()
}

fn agent_row(hub: &Hub, agent: &Agent, depth: usize, spin: u8, cx: &App) -> AnyElement {
    let id = agent.id;
    let status = hub.status(id);
    let detail = hub.detail(id);
    let front = hub.front() == Some(id) && hub.screen != Screen::Board;
    row(("hub-agent", id.0 as usize), depth, front && matches!(hub.screen, Screen::Loose(_)))
        .py(px(5.))
        .items_start()
        .child(div().w(px(24.)).h(px(18.)).flex_none().flex().items_center().justify_center().child(ui::state_mark(status, spin, cx)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(div().truncate().line_height(px(18.)).text_color(rgb(if front { ui::TEXT } else { 0xd3dbe9 })).when(front, |title| title.font_weight(FontWeight::MEDIUM)).child(hub.title(agent)))
                .when(!detail.is_empty(), |text| text.child(div().truncate().text_size(px(12.)).line_height(px(17.)).text_color(rgb(if status == Status::NeedsYou { ui::ORANGE } else { ui::DIM })).child(detail))),
        )
        .child(div().h(px(18.)).flex().items_center().child(ui::logo(agent.kind, 14., cx)))
        .on_click(move |_, window, cx| super::show_agent(id, window, cx))
        .on_mouse_down(MouseButton::Right, move |event, window, cx| {
            cx.stop_propagation();
            commands::agent_menu(id, at(event), window, cx);
        })
        .into_any_element()
}

/// How many agents under `folder` wait for the user.
fn waiting_in(hub: &Hub, folder: &Folder) -> usize {
    folder
        .items
        .iter()
        .map(|item| match item {
            orchestrator::Item::Folder(folder) => waiting_in(hub, folder),
            orchestrator::Item::Project(project) => project.agents.iter().filter(|agent| hub.status(agent.id) == Status::NeedsYou).count(),
        })
        .sum()
}

pub fn sidebar(window: &mut Window, cx: &mut Context<Region>) -> AnyElement {
    let Some(entity) = hub(cx) else { return div().into_any_element() };
    let dragging = cx.has_active_drag();
    let hub = entity.read(cx);
    let spin = hub.spin;
    let waiting = hub.count(Status::NeedsYou);
    let front = hub.project_in_front();
    let mut rows = Vec::new();
    for (index, (depth, row)) in hub.model.rows(false).into_iter().enumerate() {
        match row {
            Row::Folder(folder) => {
                let waiting = if folder.collapsed { waiting_in(hub, folder) } else { 0 };
                rows.push(folder_row(folder, depth, waiting, index, dragging, cx));
            }
            Row::Project(project) => {
                rows.push(project_row(project, depth, front == Some(project.id), index, dragging, cx));
                rows.extend(project.agents.iter().map(|agent| agent_row(hub, agent, depth, spin, cx)));
            }
        }
    }
    let empty = rows.is_empty();
    let search = div()
        .id("hub-search")
        .mx(px(10.))
        .mt(px(6.))
        .h(px(34.))
        .px(px(10.))
        .flex()
        .flex_none()
        .items_center()
        .gap(px(8.))
        .rounded(px(9.))
        .bg(ui::veil(0x0e))
        .hover(|field| field.bg(ui::veil(0x16)))
        .text_color(rgb(ui::DIM))
        .child(ui::glyph("search", 14., rgb(ui::DIM), cx))
        .child(div().flex_1().child("Ir para projeto"))
        .child(ui::chip(ui::keys("P")))
        .on_click(|_, window, cx| dialogs::go_to_project(window, cx));
    let all = row("hub-board", 0, hub.screen == Screen::Board)
        .h(px(34.))
        .child(ui::glyph("layout", 16., rgb(ui::TEXT), cx))
        .child(div().flex_1().min_w_0().truncate().child("Todos os agentes"))
        .when(waiting > 0, |row| {
            row.child(div().flex_none().px(px(7.)).h(px(20.)).flex().items_center().rounded(px(6.)).bg(ui::tint(ui::ORANGE, 0.18)).text_color(rgb(ui::ORANGE)).text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).child(waiting.to_string()))
        })
        .on_click(|_, window, cx| super::show_board(window, cx));
    let loose = div()
        .flex_none()
        .flex()
        .flex_col()
        .child(
            div()
                .h(px(30.))
                .mt(px(10.))
                .pl(px(10.))
                .pr(px(8.))
                .flex()
                .items_center()
                .child(div().flex_1().text_color(rgb(ui::MUTED)).child("Avulsos"))
                .child(ui::chip(ui::keys("T")).id("hub-loose-add").hover(|chip| chip.bg(ui::veil(0x1e))).on_mouse_down(MouseButton::Left, |event, window, cx| commands::new_agent_menu(None, at(event), window, cx))),
        )
        .children(hub.model.loose.iter().map(|agent| agent_row(hub, agent, 0, spin, cx)));
    let tree = div()
        .id("hub-tree")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .px(px(10.))
        .pt(px(8.))
        .pb(px(24.))
        .flex()
        .flex_col()
        .gap(px(1.))
        .children(rows)
        .when(empty, |tree| {
            tree.child(
                div()
                    .mt(px(6.))
                    .p(px(12.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(ui::line())
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(div().text_color(rgb(ui::MUTED)).child("Crie pastas como quiser e ponha seus projetos dentro."))
                    .child(div().flex().gap(px(8.)).child(ui::button("hub-first-project", "Abrir pasta…", true, |window, cx| dialogs::add_project(None, window, cx))).child(ui::button("hub-first-folder", "Nova pasta", false, |window, cx| dialogs::new_folder(None, window, cx)))),
            )
        })
        .child(loose)
        .on_drop(|row: &DraggedRow, _, cx| {
            let id = row.id;
            edit(cx, |hub| hub.model.move_item(id, Place::Into(None)));
        })
        .on_drop(|paths: &ExternalPaths, window, cx| {
            for path in paths.paths().iter().filter(|path| path.is_dir()) {
                super::add_folder_as_project(path, None, window, cx);
            }
        })
        .on_mouse_down(MouseButton::Right, |event, window, cx| commands::sidebar_menu(at(event), window, cx));
    let foot = div()
        .flex_none()
        .mx(px(10.))
        .mb(px(4.))
        .flex()
        .items_center()
        .gap(px(2.))
        .child(
            div()
                .id("hub-open-folder")
                .flex_1()
                .h(px(32.))
                .px(px(10.))
                .flex()
                .items_center()
                .gap(px(9.))
                .rounded(px(8.))
                .hover(|row| row.bg(ui::veil(0x0d)))
                .text_color(rgb(ui::MUTED))
                .child(ui::glyph("folder", 16., rgb(ui::MUTED), cx))
                .child("Abrir pasta…")
                .on_click(|_, window, cx| dialogs::add_project(None, window, cx)),
        )
        .child(ui::icon_button("hub-new-folder", "new-folder", |window, cx| dialogs::new_folder(None, window, cx), cx).tooltip(ui::tip("Nova pasta")));
    let _ = window;
    div().size_full().flex().flex_col().text_size(px(13.)).child(search).child(div().px(px(10.)).pt(px(8.)).flex_none().child(all)).child(tree).child(foot).into_any_element()
}

/// The projects as tiles, with what their agents do on the corner.
pub fn strip(_: &mut Window, cx: &mut Context<Region>) -> AnyElement {
    let Some(entity) = hub(cx) else { return div().into_any_element() };
    let hub = entity.read(cx);
    let front = hub.project_in_front();
    let tile = |project: &Project| {
        let id = project.id;
        let agents = || project.agents.iter().map(|agent| hub.status(agent.id));
        // The path of folders tells two projects of one name, or of the same initials, apart.
        let folders = hub.model.folders_around(ItemId::Project(id));
        let tip = folders.iter().map(|folder| folder.name.as_str()).chain([project.name.as_str()]).collect::<Vec<_>>().join(" › ");
        let badge = [Status::NeedsYou, Status::Working, Status::Done].into_iter().find(|status| agents().any(|other| other == *status));
        div()
            .id(("hub-tile", id.0 as usize))
            .flex_none()
            .relative()
            .p(px(3.))
            .rounded(px(11.))
            .border_2()
            .border_color(if front == Some(id) { rgb(ui::ACCENT) } else { gpui::rgba(0) })
            .child(ui::tile(project, 32.))
            .tooltip(ui::tip(tip))
            .children(badge.map(|status| div().absolute().top(px(-5.)).right(px(-5.)).rounded_full().bg(rgb(ui::FRAME)).child(ui::state_mark(status, hub.spin, cx))))
            .on_click(move |_, window, cx| match super::hub(cx).is_some_and(|hub| hub.read(cx).in_code()) {
                // Beside the editor a tile goes to that project's editor.
                true => {
                    edit(cx, |hub| hub.screen = Screen::Project(id));
                    let agent = super::hub(cx).and_then(|hub| hub.read(cx).front());
                    if let Some(agent) = agent {
                        super::ensure_running(agent, window, cx);
                    }
                    super::set_mode(orchestrator::Mode::Code, window, cx);
                }
                false => super::open_project(id, window, cx),
            })
            .on_mouse_down(MouseButton::Right, move |event, window, cx| {
                cx.stop_propagation();
                commands::project_menu(id, at(event), window, cx);
            })
    };
    let mut tiles: Vec<AnyElement> = Vec::new();
    let mut folder: Option<Option<FolderId>> = None;
    for project in hub.model.projects() {
        let top = hub.model.folders_around(ItemId::Project(project.id)).first().map(|folder| folder.id);
        if folder.is_some_and(|before| before != top) {
            tiles.push(div().w(px(24.)).h(px(1.)).my(px(4.)).bg(ui::line()).into_any_element());
        }
        folder = Some(top);
        tiles.push(tile(project).into_any_element());
    }
    div()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .pt(px(6.))
        .pb(px(6.))
        .gap(px(6.))
        .child(ui::icon_button("hub-strip-board", "layout", super::show_board, cx).size(px(34.)).tooltip(ui::tip(format!("Todos os agentes  {}", ui::keys("B")))))
        .child(div().id("hub-strip").flex_1().min_h_0().w_full().overflow_y_scroll().flex().flex_col().items_center().gap(px(6.)).pt(px(5.)).children(tiles))
        .child(ui::icon_button("hub-strip-add", "add", |window, cx| dialogs::add_project(None, window, cx), cx).size(px(34.)).tooltip(ui::tip(format!("Abrir pasta  {}", ui::keys("O")))))
        .into_any_element()
}

/// The agent's own name for a menu.
pub fn agent_title(id: AgentId, cx: &App) -> String {
    hub(cx).map(|hub| hub.read(cx)).and_then(|hub| hub.model.agent(id).map(|(_, agent)| hub.title(agent))).unwrap_or_default()
}
