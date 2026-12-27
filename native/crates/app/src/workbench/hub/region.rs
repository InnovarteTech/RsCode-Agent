//! The parts of the hub's window, each its own cached view: what one shows changing redraws it and not the others, so a
//! working agent's output never redraws the sidebar and typing never redraws the board.

use gpui::prelude::*;
use gpui::{AnyElement, AnyView, App, Context, Entity, StyleRefinement, Subscription, Window, div, px, rgb};

use super::{Role, Screen, hub, simulator, ui};
use crate::workbench::Workbench;
use crate::workbench::title_bar_style;

pub const SIDEBAR_WIDTH: f32 = 272.;
pub const STRIP_WIDTH: f32 = 56.;
pub const DOCK_WIDTH: f32 = 440.;
const PANEL_WIDTH: f32 = 280.;
pub const TITLE_HEIGHT: f32 = 35.;
pub const BOTTOM_HEIGHT: f32 = 26.;
/// Under this width the right panel gives its room to the agent.
const PANEL_FROM: f32 = 1080.;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Kind {
    TitleBar,
    Sidebar,
    /// The sidebar as a column of tiles, beside the editor.
    Strip,
    Tabs,
    Terminal,
    Panel,
    Bottom,
    Board,
    Float,
    /// What a tool call of an agent asks.
    Approvals,
}

pub struct Region {
    kind: Kind,
    _hub_changed: Subscription,
    _home_changed: Option<Subscription>,
}

impl Render for Region {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = match self.kind {
            Kind::TitleBar => super::main_card::title_bar(window, cx),
            Kind::Sidebar => super::sidebar::sidebar(window, cx),
            Kind::Strip => super::sidebar::strip(window, cx),
            Kind::Tabs => super::main_card::tabs(cx),
            Kind::Terminal => super::main_card::agents(window, cx),
            Kind::Panel => super::panel::panel(cx),
            Kind::Bottom => super::main_card::bottom_bar(cx),
            Kind::Board => super::board::board(window, cx),
            Kind::Float => super::main_card::floating(window, cx),
            Kind::Approvals => super::board::approvals(cx),
        };
        div().size_full().child(content)
    }
}

/// The cached view of `kind`, filling the box it is put in.
pub fn region(kind: Kind, cx: &mut App) -> AnyElement {
    let Some(hub) = hub(cx) else { return div().into_any_element() };
    let view = match hub.read(cx).regions.get(&kind) {
        Some(view) => view.clone(),
        None => {
            let home = hub.read(cx).home.clone();
            let view = cx.new(|cx| Region {
                kind,
                _hub_changed: cx.observe(&hub, |_, _, cx| cx.notify()),
                // The home workbench keeps the terminals' selection, focus and find: what they draw follows it.
                _home_changed: matches!(kind, Kind::Terminal | Kind::Float).then(|| cx.observe(&home, |_, _, cx| cx.notify())),
            });
            hub.update(cx, |hub, _| hub.regions.insert(kind, view.clone()));
            view
        }
    };
    AnyView::from(view).cached(StyleRefinement::default().size_full()).into_any_element()
}

/// The board, whose flow moves more finely than the marks turn.
pub fn move_board(hub: &Entity<super::Hub>, cx: &mut App) {
    if let Some(view) = hub.read(cx).regions.get(&Kind::Board).map(Entity::entity_id) {
        App::notify(cx, view);
    }
}

/// The regions beside the board that show a turning mark.
pub fn spin(hub: &Entity<super::Hub>, cx: &mut App) {
    let views: Vec<_> = [Kind::Sidebar, Kind::Strip, Kind::Tabs].into_iter().filter_map(|kind| hub.read(cx).regions.get(&kind).map(Entity::entity_id)).collect();
    for view in views {
        App::notify(cx, view);
    }
}

pub(super) fn card(content: AnyElement, background: gpui::Rgba) -> gpui::Div {
    div().size_full().rounded(px(12.)).overflow_hidden().bg(background).border_1().border_color(ui::veil(0x10)).child(content)
}

impl Workbench {
    /// The window with the agents or the board in front.
    fn hub_agents(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let background = self.theme.on_workbench("terminal.background").or(self.theme.on_workbench("editor.background")).unwrap_or(rgb(ui::WELL));
        let Some(hub) = hub(cx) else { return div().size_full().bg(rgb(ui::FRAME)).into_any_element() };
        let (screen, hidden, floating, asks) = hub.read_with(cx, |hub, _| (hub.screen, hub.model.sidebar_hidden, hub.floating.is_some(), !hub.approvals.is_empty()));
        let width = f32::from(window.viewport_size().width);
        let left = if hidden { STRIP_WIDTH } else { SIDEBAR_WIDTH };
        let main = match screen {
            Screen::Board => div().size_full().child(region(Kind::Board, cx)),
            _ => {
                let beside = if hub.read(cx).simulator.is_some() { simulator::WIDTH } else { 0. };
                let panel = matches!(screen, Screen::Project(_)) && width - left - beside >= PANEL_FROM - SIDEBAR_WIDTH;
                div()
                    .size_full()
                    .flex()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .flex_col()
                            .child(div().h(px(44.)).flex_none().w_full().border_b_1().border_color(ui::line()).child(region(Kind::Tabs, cx)))
                            .child(div().flex_1().min_h_0().w_full().child(region(Kind::Terminal, cx))),
                    )
                    .when(panel, |row| row.child(div().w(px(PANEL_WIDTH)).flex_none().h_full().border_l_1().border_color(ui::line()).child(region(Kind::Panel, cx))))
            }
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(ui::FRAME))
            .text_color(rgb(ui::TEXT))
            .child(div().w_full().h(px(TITLE_HEIGHT)).flex_none().child(region(Kind::TitleBar, cx)))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .child(div().w(px(left)).flex_none().h_full().child(region(if hidden { Kind::Strip } else { Kind::Sidebar }, cx)))
                    .child(div().flex_1().min_w_0().h_full().pr(px(8.)).child(card(main.into_any_element(), background)))
                    .children(self.hub_simulator(simulator::WIDTH, cx).map(|panel| div().h_full().flex_none().pr(px(8.)).child(panel))),
            )
            .child(div().w_full().h(px(BOTTOM_HEIGHT)).flex_none().child(region(Kind::Bottom, cx)))
            .children(self.hub_overlays(floating, asks, cx))
            .into_any_element()
    }

    /// What floats over either side of the window.
    fn hub_overlays(&self, floating: bool, asks: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut overlays = Vec::new();
        if floating {
            overlays.push(div().absolute().right(px(24.)).bottom(px(44.)).w(px(640.)).h(px(380.)).max_w_full().child(region(Kind::Float, cx)).into_any_element());
        }
        if asks {
            overlays.push(div().absolute().right(px(24.)).top(px(TITLE_HEIGHT + 12.)).w(px(420.)).h(px(320.)).child(region(Kind::Approvals, cx)).into_any_element());
        }
        overlays
    }

    /// The whole window of the hub's own workbench: the regions, and over them the overlays every workbench has.
    pub(in crate::workbench) fn render_hub_home(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.auxiliary_windows.main_window = Some(window.window_handle());
        let viewport = window.viewport_size();
        let content = self.hub_agents(window, cx);
        self.hovers.forget_painted_targets(|_| true);
        let quick_input = self.quick_input_widget(window, cx);
        let notifications = self.notifications_widget(viewport, window, cx);
        let context_menu = self.context_menu_widget(window, cx);
        let action_widget = self.action_widget(window, cx);
        let hover = self.hover_widget(window, cx);
        let dialog = self.custom_dialog_widget(window, cx);
        self.schedule_menubar_update(window, cx);
        self.sync_window_title(window);
        div()
            .relative()
            .size_full()
            .overflow_hidden()
            .text_color(self.color("foreground"))
            .text_size(px(13.))
            .capture_key_up(cx.listener(|workbench, event: &gpui::KeyUpEvent, window, cx| workbench.key_up(event, window, cx)))
            .on_key_down(cx.listener(Self::tab_key_down))
            .child(content)
            .children(title_bar_style::resize_edges(window))
            .children(quick_input.map(|widget| div().absolute().left_0().top_0().child(widget)))
            .children(notifications)
            .children(context_menu)
            .children(dialog)
            .children(action_widget)
            .children(hover.map(|hover| gpui::deferred(hover).with_priority(2)))
            .capture_any_mouse_down(cx.listener(|workbench, event: &gpui::MouseDownEvent, _, _| {
                workbench.cancel_keybinding_repeat();
                workbench.cancel_terminal_selection_on_press(event.button);
            }))
            .into_any_element()
    }

    /// The room the hub's strip, dock and simulator take beside this workbench, when it is a project's in the hub's window.
    pub(in crate::workbench) fn hub_sides(&self, window: &Window, cx: &gpui::App) -> Option<(f32, f32, f32)> {
        let hub = hub(cx).filter(|_| self.hub_role == Role::Project)?;
        let hub = hub.read(cx);
        let room = f32::from(window.viewport_size().width) - STRIP_WIDTH;
        let phone = if hub.simulator.is_some() { simulator::WIDTH + 8. } else { 0. };
        // The editor keeps its room: a narrow window shows the simulator in place of the agent.
        let dock = if hub.dock_hidden || hub.front().is_none() || room - phone < if phone > 0. { 1000. } else { 760. } { 0. } else { DOCK_WIDTH.min(room * 0.4).round() };
        Some((STRIP_WIDTH, dock, phone))
    }

    pub(in crate::workbench) fn hub_dock(&self, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let background = self.theme.on_workbench("terminal.background").or(self.theme.on_workbench("editor.background")).unwrap_or(rgb(ui::WELL));
        let content = div()
            .size_full()
            .flex()
            .flex_col()
            .child(div().h(px(40.)).flex_none().w_full().border_b_1().border_color(ui::line()).child(region(Kind::Tabs, cx)))
            .child(div().flex_1().min_h_0().w_full().child(region(Kind::Terminal, cx)));
        div().w(px(width)).h_full().flex_none().p(px(4.)).text_color(rgb(ui::TEXT)).child(card(content.into_any_element(), background)).into_any_element()
    }

    /// Over a project's editor: the floating terminal, what agents ask, and the menu of a docked terminal.
    pub(in crate::workbench) fn hub_project_overlays(&self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(hub) = hub(cx).filter(|_| self.hub_role == Role::Project) else { return Vec::new() };
        let (home, floating, asks) = hub.read_with(cx, |hub, _| (hub.home.clone(), hub.floating.is_some(), !hub.approvals.is_empty()));
        let mut overlays = self.hub_overlays(floating, asks, cx);
        overlays.extend(home.update(cx, |home, cx| home.context_menu_widget(window, cx)));
        overlays
    }
}
