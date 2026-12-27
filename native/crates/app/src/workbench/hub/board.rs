//! Every agent of every project: the live flow, and beside it who needs the user; and the questions agents ask through
//! the editor.

use std::time::Instant;

use gpui::prelude::*;
use gpui::{AnyElement, Bounds, Context, FontWeight, MouseButton, Window, div, px, rgb};
use orchestrator::{Agent, Project, Status};

use super::region::{self, Region};
use super::{Hub, commands, dialogs, flow, hub, now, simulator, tools, ui};

/// The width of the list beside the flow.
const QUEUE: f32 = 360.;
/// The height of what stands over the flow.
const HEAD: f32 = 96.;

fn card(entity: &gpui::Entity<Hub>, project: Option<&Project>, agent: &Agent, cx: &mut Context<Region>) -> AnyElement {
    let ask = tools::ask_card(entity, agent.id, false, cx);
    let hub = entity.read(cx);
    let id = agent.id;
    let status = hub.status(id);
    let live = hub.live.get(&id);
    let detail = hub.detail(id);
    let changes = project.and_then(|project| hub.changes.get(&project.id));
    let branch = changes.map(|changes| changes.branch.clone()).filter(|branch| !branch.is_empty());
    let name = project.map_or("Avulso", |project| &project.name).to_owned();
    let code = project.map(|project| project.id);
    let link = |id: (&'static str, usize), label: &'static str| div().id(id).text_color(rgb(ui::ACCENT)).hover(|link| link.text_color(rgb(ui::TEXT))).child(label);
    div()
        .id(("hub-card", id.0 as usize))
        .w_full()
        .p(px(14.))
        .flex()
        .flex_col()
        .gap(px(9.))
        .rounded(px(11.))
        .bg(rgb(ui::CARD))
        .border_1()
        .border_color(if status == Status::NeedsYou { ui::tint(ui::ORANGE, 0.55) } else { ui::veil(0x14) })
        .hover(|card| card.bg(rgb(ui::RAISED)))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .children(project.map(|project| ui::tile(project, 20.)))
                .child(div().flex_1().min_w_0().truncate().text_color(rgb(ui::MUTED)).child(name))
                .child(ui::logo(agent.kind, 14., cx)),
        )
        .child(div().flex().items_center().gap(px(7.)).child(ui::state_mark(status, hub.spin, cx)).child(div().flex_1().min_w_0().truncate().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).child(hub.title(agent))))
        .children(branch.map(|branch| div().flex().items_center().gap(px(5.)).text_size(px(12.)).text_color(rgb(ui::DIM)).child(ui::glyph("git-branch", 12., rgb(ui::DIM), cx)).child(div().truncate().child(branch))))
        .when(ask.is_none() && !detail.is_empty(), |card| card.child(div().text_color(rgb(ui::MUTED)).line_clamp(3).child(detail)))
        .children(ask)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .text_size(px(12.))
                .text_color(rgb(ui::DIM))
                .child(div().flex_1().child(live.map(|live| ui::ago(live.since, now())).unwrap_or_default()))
                .child(link(("hub-card-agent", id.0 as usize), "Abrir").on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    super::show_agent(id, window, cx);
                }))
                .children(code.map(|project| {
                    link(("hub-card-code", id.0 as usize), "Código").on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        super::show_agent(id, window, cx);
                        super::set_mode(orchestrator::Mode::Code, window, cx);
                        let _ = project;
                    })
                })),
        )
        .on_click(move |_, window, cx| super::show_agent(id, window, cx))
        .into_any_element()
}

/// The room the board has, which its card fills.
fn room(hub: &Hub, window: &Window) -> (f32, f32) {
    let viewport = window.viewport_size();
    let left = if hub.model.sidebar_hidden { region::STRIP_WIDTH } else { region::SIDEBAR_WIDTH };
    let phone = if hub.simulator.is_some() { simulator::WIDTH + 8. } else { 0. };
    (f32::from(viewport.width) - left - phone - 10., f32::from(viewport.height) - region::TITLE_HEIGHT - region::BOTTOM_HEIGHT - 2.)
}

/// What goes on, in the words that matter most now.
fn headline(waiting: usize, working: usize, done: usize, agents: usize, projects: usize) -> String {
    match (waiting, working, done) {
        (1, ..) => "1 agente espera você".to_owned(),
        (2.., ..) => format!("{waiting} agentes esperam você"),
        (_, 1, _) => "1 agente trabalhando".to_owned(),
        (_, 2.., _) => format!("{working} agentes trabalhando"),
        (_, _, 1) => "1 agente pronto para revisar".to_owned(),
        (_, _, 2..) => format!("{done} agentes prontos para revisar"),
        _ if agents > 0 => "Tudo parado".to_owned(),
        _ if projects > 0 => "Escolha um projeto para começar".to_owned(),
        _ => "Abra uma pasta para começar".to_owned(),
    }
}

fn counted(count: usize, one: &str, many: &str) -> String {
    if count == 1 { format!("1 {one}") } else { format!("{count} {many}") }
}

pub fn board(window: &mut Window, cx: &mut Context<Region>) -> AnyElement {
    let Some(entity) = hub(cx) else { return div().into_any_element() };
    entity.update(cx, |hub, _| _ = hub.board_since.get_or_insert_with(Instant::now));
    // The cards read the hub again for what they ask, so the lists are taken out first.
    let agents: Vec<(Option<Project>, Agent)> = entity.read(cx).model.agents().map(|(project, agent)| (project.cloned(), agent.clone())).collect();
    let waits = entity.read(cx).count(Status::NeedsYou) > 0;
    let (width, height) = room(entity.read(cx), window);
    let beside = if waits { width - QUEUE } else { width };
    // Without room for the flow the list has it all, and then says also who works and who is done.
    let flows = beside >= flow::LEAST.0 && height >= flow::LEAST.1;
    let mut lists = Vec::new();
    for (title, status, color) in [("Precisa de você", Status::NeedsYou, ui::ORANGE), ("Trabalhando", Status::Working, ui::ACCENT), ("Pronto para revisar", Status::Done, ui::GREEN)] {
        let mut cards: Vec<_> = agents.iter().filter(|(_, agent)| entity.read(cx).status(agent.id) == status).collect();
        if cards.is_empty() || flows && status != Status::NeedsYou {
            continue;
        }
        cards.sort_by_key(|(_, agent)| std::cmp::Reverse(entity.read(cx).live.get(&agent.id).map_or(0, |live| live.since)));
        let count = cards.len();
        let cards: Vec<_> = cards.into_iter().map(|(project, agent)| card(&entity, project.as_ref(), agent, cx)).collect();
        lists.push(
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(9.))
                        .child(div().size(px(7.)).rounded_full().bg(rgb(color)).shadow(ui::glow(color, 10., 0.8)))
                        .child(div().flex_1().font_weight(FontWeight::SEMIBOLD).child(title))
                        .child(div().text_color(rgb(ui::DIM)).child(count.to_string())),
                )
                .children(cards),
        );
    }
    let hub = entity.read(cx);
    let empty = lists.is_empty();
    let front = hub.model.active;
    let projects = hub.model.projects().count();
    let (waiting, working, done) = (hub.count(Status::NeedsYou), hub.count(Status::Working), hub.count(Status::Done));
    let head = div()
        .w_full()
        .flex()
        .items_start()
        .gap(px(16.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(div().text_size(px(30.)).line_height(px(38.)).font_weight(FontWeight::LIGHT).child(headline(waiting, working, done, agents.len(), projects)))
                .child(div().mt(px(2.)).text_color(rgb(ui::DIM)).child(format!("{} em {}", counted(agents.len(), "agente", "agentes"), counted(projects, "projeto", "projetos")))),
        )
        .child(match projects + agents.len() {
            0 => ui::button("hub-board-open", "Abrir pasta…", true, |window, cx| dialogs::add_project(None, window, cx)),
            _ => ui::button("hub-board-new", "Novo agente", true, |_, _| {}).on_mouse_down(MouseButton::Left, move |event, window, cx| {
                cx.stop_propagation();
                commands::new_agent_menu(front, Bounds { origin: event.position, size: Default::default() }, window, cx);
            }),
        });
    let queue = div().id("hub-queue").size_full().overflow_y_scroll().flex().flex_col().gap(px(24.)).children(lists).when(empty, |queue| {
        queue.child(div().text_color(rgb(ui::DIM)).line_height(px(20.)).child("Quem trabalhar, terminar ou precisar de você aparece aqui."))
    });
    let board = div().size_full().text_size(px(13.));
    if !flows {
        return board.p(px(20.)).flex().flex_col().gap(px(20.)).child(head).child(div().flex_1().min_h_0().w_full().child(queue)).into_any_element();
    }
    let still = hub.home.read(cx).is_motion_reduced();
    let flow = flow::flow(hub, still, (beside, height, HEAD), window, cx);
    board
        .flex()
        .child(div().relative().flex_1().min_w_0().h_full().overflow_hidden().child(flow).child(div().absolute().left_0().right_0().top_0().px(px(28.)).pt(px(24.)).child(head)))
        .when(!empty, |board| board.child(div().w(px(QUEUE)).flex_none().h_full().p(px(18.)).border_l_1().border_color(ui::line()).bg(ui::veil(0x05)).child(queue)))
        .into_any_element()
}

/// What agents ask to do through the editor, over whatever is in front.
pub fn approvals(cx: &mut Context<Region>) -> AnyElement {
    let Some(entity) = hub(cx) else { return div().into_any_element() };
    let hub = entity.read(cx);
    let cards: Vec<_> = hub
        .approvals
        .iter()
        .map(|approval| {
            let request = approval.request;
            let who = hub.model.agent(approval.agent).map(|(project, agent)| match project {
                Some(project) => format!("{} · {}", hub.title(agent), project.name),
                None => hub.title(agent),
            });
            div()
                .occlude()
                .p(px(14.))
                .flex()
                .flex_col()
                .gap(px(10.))
                .rounded(px(12.))
                .bg(rgb(ui::ASKING))
                .border_1()
                .border_color(ui::tint(ui::ORANGE, 0.6))
                .shadow_lg()
                .children(who.map(|who| div().text_size(px(12.)).text_color(rgb(ui::DIM)).truncate().child(who)))
                .child(div().flex().gap(px(8.)).child(ui::state_mark(Status::NeedsYou, 0, cx)).child(div().flex_1().min_w_0().font_weight(FontWeight::SEMIBOLD).child(approval.text.clone())))
                // The whole text: what is allowed is what was read.
                .children(approval.detail.clone().map(|detail| div().id(("hub-approval-text", request as usize)).max_h(px(160.)).overflow_y_scroll().p(px(9.)).rounded(px(7.)).bg(rgb(ui::WELL)).text_size(px(12.)).child(detail)))
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(ui::button(("hub-approve", request as usize), "Permitir", true, move |window, cx| tools::decide(request, true, window, cx)))
                        .child(ui::button(("hub-refuse", request as usize), "Negar", false, move |window, cx| tools::decide(request, false, window, cx))),
                )
        })
        .collect();
    div().size_full().flex().flex_col().gap(px(10.)).text_size(px(13.)).text_color(rgb(ui::TEXT)).children(cards).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::headline;

    #[test]
    fn the_headline_says_what_matters_most() {
        assert_eq!(headline(1, 3, 2, 6, 4), "1 agente espera você");
        assert_eq!(headline(0, 3, 2, 6, 4), "3 agentes trabalhando");
        assert_eq!(headline(0, 0, 1, 6, 4), "1 agente pronto para revisar");
        assert_eq!(headline(0, 0, 0, 6, 4), "Tudo parado");
        assert_eq!(headline(0, 0, 0, 0, 0), "Abra uma pasta para começar");
    }
}
