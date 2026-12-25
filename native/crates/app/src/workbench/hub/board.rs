//! Every agent of every project, by what it needs from the user; and the questions agents ask through the editor.

use gpui::prelude::*;
use gpui::{AnyElement, Bounds, Context, FontWeight, MouseButton, Window, div, px, rgb};
use orchestrator::{Agent, Project, Status};

use super::region::Region;
use super::{Hub, commands, hub, now, tools, ui};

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
    let link = |id: (&'static str, usize), label: &'static str| div().id(id).text_color(rgb(ui::BLUE)).hover(|link| link.text_color(rgb(ui::TEXT))).child(label);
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
        .border_color(if status == Status::NeedsYou { gpui::rgba(0xfb923c70) } else { ui::veil(0x14) })
        .hover(|card| card.bg(rgb(0x191919)))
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

pub fn board(_: &mut Window, cx: &mut Context<Region>) -> AnyElement {
    let Some(entity) = hub(cx) else { return div().into_any_element() };
    // The cards read the hub again for what they ask, so the lists are taken out first.
    let agents: Vec<(Option<Project>, Agent)> = entity.read(cx).model.agents().map(|(project, agent)| (project.cloned(), agent.clone())).collect();
    let column = |title: &'static str, color: u32, empty: &'static str, wanted: &[Status], cx: &mut Context<Region>| {
        let mut cards: Vec<_> = agents.iter().filter(|(_, agent)| wanted.contains(&entity.read(cx).status(agent.id))).collect();
        cards.sort_by_key(|(_, agent)| std::cmp::Reverse(entity.read(cx).live.get(&agent.id).map_or(0, |live| live.since)));
        let count = cards.len();
        let cards: Vec<_> = cards.into_iter().map(|(project, agent)| card(&entity, project.as_ref(), agent, cx)).collect();
        div()
            .flex_1()
            .min_w(px(220.))
            .h_full()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(div().flex().items_center().gap(px(8.)).child(div().size(px(8.)).rounded_full().bg(rgb(color))).child(div().font_weight(FontWeight::SEMIBOLD).child(title)).child(div().text_color(rgb(ui::DIM)).child(count.to_string())))
            .child(
                div().id(title).flex_1().min_h_0().overflow_y_scroll().flex().flex_col().gap(px(10.)).children(cards).when(count == 0, |list| {
                    list.child(div().p(px(14.)).rounded(px(11.)).border_1().border_color(ui::veil(0x10)).text_color(rgb(ui::DIM)).child(empty))
                }),
            )
    };
    let needs = column("Precisa de você", ui::ORANGE, "Ninguém espera você.", &[Status::NeedsYou], cx);
    let working = column("Trabalhando", ui::YELLOW, "Nenhum agente trabalhando.", &[Status::Working], cx);
    let done = column("Pronto para revisar", ui::GREEN, "O que terminar aparece aqui.", &[Status::Done], cx);
    let front = entity.read(cx).model.active;
    div()
        .size_full()
        .p(px(24.))
        .flex()
        .flex_col()
        .gap(px(20.))
        .text_size(px(13.))
        .child(
            div().flex().items_center().child(div().flex_1().text_size(px(24.)).font_weight(FontWeight::SEMIBOLD).child("Todos os agentes")).child(
                ui::button("hub-board-new", "Novo agente", true, |_, _| {}).on_mouse_down(MouseButton::Left, move |event, window, cx| {
                    cx.stop_propagation();
                    commands::new_agent_menu(front, Bounds { origin: event.position, size: Default::default() }, window, cx);
                }),
            ),
        )
        .child(div().flex_1().min_h_0().flex().gap(px(16.)).child(needs).child(working).child(done))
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
                .bg(rgb(0x1c1510))
                .border_1()
                .border_color(gpui::rgba(0xfb923c90))
                .shadow_lg()
                .children(who.map(|who| div().text_size(px(12.)).text_color(rgb(ui::DIM)).truncate().child(who)))
                .child(div().flex().gap(px(8.)).child(ui::state_mark(Status::NeedsYou, 0, cx)).child(div().flex_1().min_w_0().font_weight(FontWeight::SEMIBOLD).child(approval.text.clone())))
                // The whole text: what is allowed is what was read.
                .children(approval.detail.clone().map(|detail| div().id(("hub-approval-text", request as usize)).max_h(px(160.)).overflow_y_scroll().p(px(9.)).rounded(px(7.)).bg(rgb(0x0a0a0a)).text_size(px(12.)).child(detail)))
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
