//! The bars and the card in the middle: the title bar with the way between the agents and the code, the tabs of the
//! project's agents, their terminals, the floating terminal and the bar at the bottom.

use gpui::prelude::*;
use gpui::{AnyElement, App, Bounds, Context, FontWeight, MouseButton, Window, div, px, rgb};
use orchestrator::{AgentId, AgentKind, Mode, Status};

use super::region::Region;
use super::{Hub, Screen, chat_view, commands, edit, hub, tools, ui};
use crate::workbench::title_bar_style;

/// Room for the traffic lights of a macOS window.
const TRAFFIC_LIGHTS: f32 = 78.;

pub fn title_bar(window: &mut Window, cx: &mut Context<Region>) -> AnyElement {
    let Some(entity) = hub(cx) else { return div().into_any_element() };
    let hub = entity.read(cx);
    let (code, board) = (hub.in_code(), hub.screen == Screen::Board);
    let kind = hub.front().and_then(|agent| hub.model.agent(agent)).map_or(AgentKind::Claude, |(_, agent)| agent.kind);
    let full_screen = crate::full_screen::is_full_screen(window);
    let segment = |id: &'static str, selected: bool, icon: gpui::Svg, label: &'static str, mode: Mode| {
        div()
            .id(id)
            .h(px(24.))
            .px(px(11.))
            .flex()
            .items_center()
            .gap(px(7.))
            .rounded(px(7.))
            .text_size(px(13.))
            .font_weight(FontWeight::MEDIUM)
            .when(selected, |segment| segment.bg(ui::tint(ui::ACCENT, 0.18)).text_color(rgb(ui::TEXT)))
            .when(!selected, |segment| segment.text_color(rgb(ui::MUTED)).hover(|segment| segment.text_color(rgb(ui::TEXT))))
            .child(icon)
            .child(label)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(move |_, window, cx| super::set_mode(mode, window, cx))
    };
    let agent = if kind == AgentKind::Terminal { "Terminal" } else if kind == AgentKind::Codex { "Codex" } else { "Claude" };
    let middle = match hub.screen {
        Screen::Project(_) => div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .h(px(28.))
                    .p(px(2.))
                    .flex()
                    .items_center()
                    .rounded(px(9.))
                    .bg(rgb(ui::WELL))
                    .child(segment("hub-mode-agent", !code, ui::logo(kind, 14., cx), agent, Mode::Agent))
                    .child(segment("hub-mode-code", code, ui::glyph("code", 14., rgb(ui::MUTED), cx), "Código", Mode::Code)),
            )
            .child(ui::chip(ui::keys("E"))),
        _ => div().text_size(px(13.)).font_weight(FontWeight::MEDIUM).child(if board { "Todos os agentes" } else { "Avulso" }),
    };
    let home = hub.home.clone();
    let shown = hub.shown();
    let sidebar_icon = if hub.model.sidebar_hidden && !code { "layout-sidebar-left-off" } else { "layout-sidebar-left" };
    let left = div()
        .flex_1()
        .h_full()
        .flex()
        .items_center()
        .gap(px(4.))
        .pl(px(if cfg!(target_os = "macos") && !full_screen { TRAFFIC_LIGHTS } else { 12. }))
        .child(ui::icon_button(
            "hub-sidebar",
            sidebar_icon,
            move |window, cx| match code {
                true => run(&shown, "workbench.action.toggleSidebarVisibility", window, cx),
                false => {
                    edit(cx, |hub| hub.model.sidebar_hidden = !hub.model.sidebar_hidden);
                    window.refresh();
                }
            },
            cx,
        ).tooltip(ui::tip("Barra lateral")));
    let project = hub.project_in_front().and_then(|project| hub.model.project(project)).map(|project| project.name.clone());
    let shown = hub.shown();
    let (find, panel) = (shown.clone(), shown);
    let dock_hidden = hub.dock_hidden;
    let right = div()
        .flex_1()
        .h_full()
        .flex()
        .items_center()
        .justify_end()
        .gap(px(4.))
        .pr(px(8.))
        .when(code, |right| {
            right
                .children(project.map(|project| {
                    div()
                        .id("hub-find-file")
                        .h(px(24.))
                        .pl(px(10.))
                        .pr(px(4.))
                        .mr(px(4.))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .rounded(px(7.))
                        .bg(ui::veil(0x0e))
                        .hover(|field| field.bg(ui::veil(0x18)))
                        .text_size(px(12.))
                        .text_color(rgb(ui::MUTED))
                        .child(ui::glyph("search", 13., rgb(ui::DIM), cx))
                        .child(div().max_w(px(180.)).truncate().child(project))
                        .child(ui::chip(ui::editor_keys("P")))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(move |_, window, cx| run(&find, "workbench.action.quickOpen", window, cx))
                }))
                .child(ui::icon_button("hub-panel", "layout-panel", move |window, cx| run(&panel, "workbench.action.togglePanel", window, cx), cx).tooltip(ui::tip(format!("Painel  {}", ui::editor_keys("J")))))
                .child(ui::icon_button(
                    "hub-dock",
                    if dock_hidden { "layout-sidebar-right-off" } else { "layout-sidebar-right" },
                    |window, cx| {
                        edit(cx, |hub| hub.dock_hidden = !hub.dock_hidden);
                        window.refresh();
                    },
                    cx,
                ).tooltip(ui::tip("Agente ao lado do código")))
        });
    // Apple's simulator is on the Mac alone; the command tells so elsewhere.
    let right = right.when(cfg!(target_os = "macos"), |right| right.child(ui::icon_button("hub-simulator", "device-mobile", super::simulator::toggle, cx).tooltip(ui::tip(format!("Simulador do iPhone  {}", ui::keys("U"))))));
    let press = hub.press.clone();
    let controls = (cfg!(windows) || title_bar_style::draws_window_frame(window)) && !full_screen;
    let controls = controls.then(|| home.update(cx, |home, cx| home.window_controls(rgb(ui::TEXT), Some(rgb(ui::FRAME)), window, cx)));
    let bar = div().size_full().flex().items_center().text_color(rgb(ui::TEXT)).child(left).child(middle).child(right.children(controls).when(!code && !cfg!(target_os = "macos"), |right| right.pr_0()));
    match full_screen {
        true => bar.into_any_element(),
        false => title_bar_style::drag_region(bar, &press).into_any_element(),
    }
}

fn run(workbench: &gpui::Entity<crate::workbench::Workbench>, command: &'static str, window: &mut Window, cx: &mut App) {
    workbench.update(cx, |workbench, cx| drop(workbench.execute_command(command, Vec::new(), window, cx)));
}

pub fn tabs(cx: &mut Context<Region>) -> AnyElement {
    let Some(entity) = hub(cx) else { return div().into_any_element() };
    let hub = entity.read(cx);
    let front = hub.front();
    let project = hub.project_in_front().and_then(|project| hub.model.project(project));
    let agents: Vec<_> = match (project, front) {
        (Some(project), _) => project.agents.iter().collect(),
        (None, Some(front)) => hub.model.agent(front).map(|(_, agent)| agent).into_iter().collect(),
        _ => Vec::new(),
    };
    let tab = |agent: &orchestrator::Agent| {
        let id = agent.id;
        let selected = front == Some(id);
        let status = hub.status(id);
        div()
            .id(("hub-tab", id.0 as usize))
            .group("hub-tab")
            .h(px(28.))
            .pl(px(9.))
            .pr(px(if selected { 5. } else { 11. }))
            .flex()
            .flex_none()
            .max_w(px(220.))
            .items_center()
            .gap(px(7.))
            .rounded(px(8.))
            .when(selected, |tab| tab.bg(ui::tint(ui::ACCENT, 0.13)).text_color(rgb(ui::TEXT)))
            .when(!selected, |tab| tab.text_color(rgb(ui::MUTED)).hover(|tab| tab.bg(ui::veil(0x0d))))
            // An agent at rest shows whose it is, one that does something shows what.
            .child(if matches!(status, Status::Idle) { div().size(px(16.)).flex_none().flex().items_center().justify_center().child(ui::logo(agent.kind, 14., cx)).into_any_element() } else { ui::state_mark(status, hub.spin, cx) })
            .child(div().min_w_0().truncate().child(hub.title(agent)))
            .when(selected, |tab| tab.child(ui::icon_button(("hub-tab-close", id.0 as usize), "close", move |window, cx| super::dialogs::confirm_close(id, window, cx), cx).size(px(18.))))
            .on_click(move |_, window, cx| match super::hub(cx).is_some_and(|hub| hub.read(cx).in_code()) {
                true => {
                    edit(cx, |hub| {
                        if let Some(project) = hub.project_in_front().and_then(|project| hub.model.project_mut(project)) {
                            project.active = Some(id);
                        }
                    });
                    super::ensure_running(id, window, cx);
                    super::focus_agent(id, window, cx);
                }
                false => super::show_agent(id, window, cx),
            })
            .on_mouse_down(MouseButton::Middle, move |_, window, cx| super::dialogs::confirm_close(id, window, cx))
            .on_mouse_down(MouseButton::Right, move |event, window, cx| {
                cx.stop_propagation();
                commands::agent_menu(id, Bounds { origin: event.position, size: Default::default() }, window, cx);
            })
    };
    let target = project.map(|project| project.id);
    let chat = front.filter(|front| hub.model.agent(*front).is_some_and(|(_, agent)| agent.kind == AgentKind::Claude));
    let chat_open = front.is_some_and(|front| hub.chats.contains_key(&front));
    let split = target.is_some_and(|project| hub.split.contains_key(&project));
    let view = |id: &'static str, label: &'static str, selected: bool, agent: AgentId| {
        div()
            .id(id)
            .h(px(22.))
            .px(px(9.))
            .flex()
            .items_center()
            .rounded(px(6.))
            .text_size(px(12.))
            .when(selected, |button| button.bg(ui::tint(ui::ACCENT, 0.18)).text_color(rgb(ui::TEXT)))
            .when(!selected, |button| button.text_color(rgb(ui::DIM)).hover(|button| button.text_color(rgb(ui::TEXT))))
            .child(label)
            .on_click(move |_, window, cx| chat_view::toggle(agent, id == "hub-chat", window, cx))
    };
    div()
        .size_full()
        .px(px(8.))
        .flex()
        .items_center()
        .gap(px(4.))
        .text_size(px(13.))
        .child(
            div().id("hub-tabs").min_w_0().flex_shrink(1.).overflow_x_scroll().flex().items_center().gap(px(3.)).children(agents.into_iter().map(tab)),
        )
        .child(
            div()
                .id("hub-new")
                .size(px(26.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(7.))
                .hover(|button| button.bg(ui::veil(0x12)))
                .child(ui::glyph("add", 16., rgb(ui::MUTED), cx))
                .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                    cx.stop_propagation();
                    commands::new_agent_menu(target, Bounds { origin: event.position, size: Default::default() }, window, cx);
                }),
        )
        .child(div().flex_1())
        .children(chat.map(|agent| div().flex_none().p(px(2.)).flex().rounded(px(8.)).bg(ui::veil(0x0c)).child(view("hub-chat", "Chat", chat_open, agent)).child(view("hub-terminal", "Terminal", !chat_open, agent))))
        .when(target.is_some(), |bar| bar.child(ui::icon_button("hub-split", if split { "screen-normal" } else { "split-horizontal" }, super::split, cx).tooltip(ui::tip(format!("{}  {}", if split { "Juntar" } else { "Dividir" }, ui::keys("S"))))))
        .into_any_element()
}

/// One agent's terminal or chat, or what stands in for it once its program ended.
fn agent(hub: &gpui::Entity<Hub>, id: AgentId, window: &mut Window, cx: &mut Context<Region>) -> AnyElement {
    let state = hub.read(cx);
    if state.chats.contains_key(&id) {
        return chat_view::chat(id, window, cx);
    }
    let (home, terminal) = (state.home.clone(), state.terminals.get(&id).copied());
    let Some(terminal) = terminal else {
        let resumable = state.model.agent(id).is_some_and(|(_, agent)| agent.resumable);
        return div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(14.))
            .child(div().text_color(rgb(ui::MUTED)).child("O programa deste agente foi encerrado."))
            .child(div().flex().gap(px(8.)).child(ui::button("hub-resume", if resumable { "Retomar conversa" } else { "Iniciar de novo" }, true, move |window, cx| resume(id, window, cx))).child(ui::button("hub-remove", "Fechar", false, move |window, cx| super::close_agent(id, window, cx))))
            .into_any_element();
    };
    let focus = home.read(cx).terminal_view.focus.clone();
    let pane = home.update(cx, |home, cx| home.terminal_pane(terminal, false, gpui::rgba(0), cx).into_any_element());
    div().size_full().p(px(8.)).flex().track_focus(&focus).child(pane).into_any_element()
}

pub fn resume(id: AgentId, window: &mut Window, cx: &mut App) {
    super::start_agent(id, None, window, cx);
    super::focus_agent(id, window, cx);
}

pub fn agents(window: &mut Window, cx: &mut Context<Region>) -> AnyElement {
    let Some(entity) = hub(cx) else { return div().into_any_element() };
    let hub = entity.read(cx);
    let Some(front) = hub.front() else {
        let Some(project) = hub.project_in_front() else { return div().into_any_element() };
        return div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(14.))
            .child(div().text_color(rgb(ui::MUTED)).child("Nenhum agente aberto neste projeto."))
            .child(
                div().flex().gap(px(8.)).children([AgentKind::Claude, AgentKind::Codex, AgentKind::Terminal].map(|kind| {
                    ui::button(("hub-start", kind as usize), kind.label(), kind == AgentKind::Claude, move |window, cx| { super::new_agent(Some(project), kind, None, window, cx); })
                })),
            )
            .into_any_element();
    };
    let beside = hub.project_in_front().and_then(|project| hub.split.get(&project)).copied().filter(|other| *other != front && !hub.in_code());
    let permission = |id: AgentId, cx: &mut Context<Region>| tools::ask_card(&entity, id, true, cx).map(|card| div().flex_none().w_full().px(px(10.)).pb(px(10.)).child(card));
    let pane = |id: AgentId, window: &mut Window, cx: &mut Context<Region>| div().flex_1().min_w_0().h_full().flex().flex_col().child(div().flex_1().min_h_0().w_full().child(agent(&entity, id, window, cx))).children(if entity.read(cx).chats.contains_key(&id) { None } else { permission(id, cx) });
    let first = pane(front, window, cx);
    let second = beside.map(|other| pane(other, window, cx).border_l_1().border_color(ui::line()));
    div().size_full().flex().child(first).children(second).into_any_element()
}

pub fn floating(window: &mut Window, cx: &mut Context<Region>) -> AnyElement {
    let Some(entity) = hub(cx) else { return div().into_any_element() };
    let Some(id) = entity.read(cx).floating else { return div().into_any_element() };
    let hub = entity.read(cx);
    let title = hub.model.agent(id).map(|(_, agent)| hub.title(agent)).unwrap_or_default();
    let head = div()
        .h(px(34.))
        .flex_none()
        .px(px(10.))
        .flex()
        .items_center()
        .gap(px(8.))
        .border_b_1()
        .border_color(ui::line())
        .child(ui::glyph("terminal", 14., rgb(ui::MUTED), cx))
        .child(div().flex_1().min_w_0().truncate().child(title))
        .child(ui::chip(ui::keys("T")))
        .child(ui::icon_button("hub-float-open", "screen-full", move |window, cx| super::show_agent(id, window, cx), cx).tooltip(ui::tip("Abrir na janela")))
        .child(ui::icon_button("hub-float-hide", "chrome-minimize", super::toggle_floating, cx).tooltip(ui::tip(format!("Esconder  {}", ui::keys("T")))))
        .child(ui::icon_button("hub-float-close", "close", move |window, cx| super::dialogs::confirm_close(id, window, cx), cx).tooltip(ui::tip("Encerrar")));
    let content = agent(&entity, id, window, cx);
    div()
        .size_full()
        .occlude()
        .flex()
        .flex_col()
        .rounded(px(12.))
        .overflow_hidden()
        .bg(rgb(ui::WELL))
        .border_1()
        .border_color(ui::veil(0x30))
        .shadow_lg()
        .text_color(rgb(ui::TEXT))
        .text_size(px(13.))
        .child(head)
        .child(div().flex_1().min_h_0().w_full().child(content))
        .into_any_element()
}

pub fn bottom_bar(cx: &mut Context<Region>) -> AnyElement {
    let Some(entity) = hub(cx) else { return div().into_any_element() };
    let hub = entity.read(cx);
    let project = hub.project_in_front().and_then(|project| hub.model.project(project));
    let branch = project.and_then(|project| hub.changes.get(&project.id)).map(|changes| changes.branch.clone()).filter(|branch| !branch.is_empty());
    let left = match (project, hub.front().and_then(|agent| hub.model.agent(agent))) {
        (Some(project), _) => ui::short_path(&project.path),
        (None, Some((_, agent))) => agent.cwd.as_deref().map(ui::short_path).unwrap_or_else(|| "~".to_owned()),
        _ => match hub.model.projects().count() {
            1 => "1 projeto".to_owned(),
            count => format!("{count} projetos"),
        },
    };
    let (waiting, working) = (hub.count(Status::NeedsYou), hub.count(Status::Working));
    div()
        .size_full()
        .px(px(16.))
        .flex()
        .items_center()
        .gap(px(16.))
        .text_size(px(12.))
        .text_color(rgb(ui::DIM))
        .child(div().min_w_0().truncate().child(left))
        .children(branch.map(|branch| div().flex().items_center().gap(px(5.)).child(ui::glyph("git-branch", 13., rgb(ui::DIM), cx)).child(branch)))
        .child(div().flex_1())
        .when(waiting > 0, |bar| {
            bar.child(
                div()
                    .id("hub-next")
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_color(rgb(ui::ORANGE))
                    .child(ui::state_mark(Status::NeedsYou, 0, cx))
                    .child(if waiting == 1 { "1 espera você".to_owned() } else { format!("{waiting} esperam você") })
                    .child(ui::chip(ui::keys("A")))
                    .on_click(|_, window, cx| super::next_waiting(window, cx)),
            )
        })
        .when(working > 0, |bar| bar.child(format!("{working} trabalhando")))
        .into_any_element()
}
