//! What arrives from the agents: the hooks that tell what each does, and the tool calls that arrange the sidebar or work
//! with other agents. A call that starts, stops, reads or types into something is carried out only after the user
//! allows it, with its whole text on the screen (`Approval`).

use std::rc::Rc;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{AnyElement, App, Context, Entity, FontWeight, Window, div, px, rgb};
use orchestrator::mcp::{self, ToolCall};
use orchestrator::server::{Answer, Inbound};
use orchestrator::{AgentId, AgentKind};

use super::region::Region;
use super::{Approval, Event, Hub, edit, hub, now, ui};

/// The lines `read_agent` answers.
const SCREEN_LINES: i64 = 120;
/// A CLI takes a paste and the Enter behind it as one paste when they come together.
const ENTER_AFTER_PASTE: Duration = Duration::from_millis(150);

pub fn receive(message: Inbound, window: &mut Window, cx: &mut App) {
    match message {
        Inbound::Hook { agent, hook, answer } => {
            let reread = matches!(hook.event, Event::ToolEnded(_) | Event::TurnEnded(_));
            let known = edit(cx, |hub| {
                // A program of an agent already closed can still post its end.
                let Some(known) = hub.model.agent_mut(agent) else { return false };
                if let Some(session) = hook.session.filter(|_| known.kind == AgentKind::Claude) {
                    known.session = Some(session);
                }
                if let Event::Prompt(prompt) = &hook.event {
                    known.resumable = true;
                    hub.model.title_from_prompt(agent, prompt);
                }
                let live = hub.live.entry(agent).or_default();
                if hook.transcript.is_some() {
                    live.transcript = hook.transcript;
                }
                live.apply(hook.event, now());
                if let Some((request, sender)) = answer {
                    hub.answers.insert(request, sender);
                }
                // A permission given in the terminal, or gone with its turn: what holds it open is let go.
                let open: std::collections::HashSet<u64> = hub.live.values().flat_map(|live| live.asks.iter().filter_map(|ask| ask.request)).collect();
                hub.answers.retain(|request, _| open.contains(request));
                true
            });
            if known == Some(true) && reread {
                super::refresh_now(cx);
            }
        }
        Inbound::Withdrawn { agent, request } => {
            edit(cx, |hub| {
                hub.approvals.retain(|approval| approval.request != request);
                hub.answers.remove(&request);
                hub.live.entry(agent).or_default().answered(request, now());
            });
        }
        Inbound::Tool { agent, request, call, reply } => match call.needs_approval() {
            true => {
                // The user is not asked about what cannot be done.
                if let Some(refusal) = hub(cx).and_then(|hub| impossible(hub.read(cx), &call)) {
                    let _ = reply.send(Err(refusal));
                    return;
                }
                edit(cx, |hub| {
                    let (text, detail) = call.question(&hub.model);
                    hub.approvals.push(Approval { agent, request, call, reply, text, detail });
                });
            }
            false => {
                let _ = reply.send(carry_out(agent, call, window, cx));
            }
        },
    }
}

fn not_running(agent: AgentId) -> String {
    format!("O agente {agent} não está rodando.")
}

fn impossible(hub: &Hub, call: &ToolCall) -> Option<String> {
    match call {
        ToolCall::StopAgent { agent } | ToolCall::ReadAgent { agent } | ToolCall::SendToAgent { agent, .. } => (!hub.terminals.contains_key(agent)).then(|| not_running(*agent)),
        ToolCall::StartAgent { project, .. } | ToolCall::RemoveProject { project } | ToolCall::OpenTerminal { project: Some(project), .. } => hub.model.find_project(project).err().map(|error| error.to_string()),
        _ => None,
    }
}

/// The user's answer to a tool call.
pub fn decide(request: u64, allow: bool, window: &mut Window, cx: &mut App) {
    let approval = edit(cx, |hub| {
        let index = hub.approvals.iter().position(|approval| approval.request == request)?;
        Some(hub.approvals.remove(index))
    });
    let Some(Some(approval)) = approval else { return };
    let result = match allow {
        true => carry_out(approval.agent, approval.call, window, cx),
        false => Err("O usuário não permitiu.".to_owned()),
    };
    let _ = approval.reply.send(result);
}

fn carry_out(caller: AgentId, call: ToolCall, window: &mut Window, cx: &mut App) -> Result<String, String> {
    let entity = hub(cx).ok_or("O editor está fechando.")?;
    if let ToolCall::RemoveProject { project } = &call {
        let (id, name) = entity.read(cx).model.find_project(project).map(|project| (project.id, project.name.clone())).map_err(|error| error.to_string())?;
        let open = entity.read(cx).mounted.contains_key(&id);
        super::remove_project(id, window, cx);
        if open {
            return Ok(format!("{name} sai da barra lateral. Se houver arquivos não salvos nele, o editor pergunta ao usuário antes."));
        }
        return Ok(format!("{name} saiu da barra lateral. Nada foi apagado do disco."));
    }
    let arranged = edit(cx, |hub| mcp::apply(&mut hub.model, &hub.live, caller, &call)).flatten();
    if let Some(result) = arranged {
        return result;
    }
    let project = |reference: &str, cx: &App| entity.read(cx).model.find_project(reference).map(|project| project.id).map_err(|error| error.to_string());
    let terminal = |agent: AgentId, cx: &App| entity.read(cx).terminals.get(&agent).copied().ok_or_else(|| not_running(agent));
    match call {
        ToolCall::OpenFile { path, line } => {
            let (id, front) = entity.read_with(cx, |hub, _| (hub.model.project_containing(&path).map(|project| project.id), hub.project_in_front()));
            if let Some(id) = id.filter(|id| Some(*id) != front) {
                edit(cx, |hub| hub.screen = super::Screen::Project(id));
            }
            let shown = path.display().to_string();
            super::open_file(path, line, window, cx);
            Ok(format!("Aberto no editor: {shown}"))
        }
        ToolCall::OpenSimulator => {
            super::simulator::show(window, cx);
            Ok(super::simulator::guide())
        }
        ToolCall::StartAgent { project: reference, kind, prompt } => {
            let project = project(&reference, cx)?;
            let id = super::add_agent(Some(project), kind, prompt, window, cx).ok_or("O projeto não existe mais.")?;
            Ok(format!("{} iniciado com o id {id}.", kind.label()))
        }
        ToolCall::OpenTerminal { project: reference, command } => {
            let project = reference.map(|reference| project(&reference, cx)).transpose()?;
            let id = edit(cx, |hub| {
                let id = hub.model.add_agent(project, AgentKind::Terminal)?;
                hub.model.agent_mut(id)?.command = command;
                Some(id)
            });
            let id = id.flatten().ok_or("O projeto não existe mais.")?;
            super::start_agent(id, None, window, cx);
            Ok(format!("Terminal aberto com o id {id}."))
        }
        ToolCall::StopAgent { agent } => {
            terminal(agent, cx)?;
            super::close_agent(agent, window, cx);
            Ok("Encerrado.".to_owned())
        }
        ToolCall::ReadAgent { agent } => {
            let terminal = terminal(agent, cx)?;
            let home = entity.read(cx).home.clone();
            let text = home.read(cx).terminal_view.instance(terminal).map(|instance| {
                let end = instance.term.history_size() as i64 + instance.term.screen_lines() as i64;
                let lines: Vec<String> = ((end - SCREEN_LINES).max(0)..end).map(|line| instance.row_text(line)).collect();
                lines.join("\n").trim_matches('\n').to_owned()
            });
            Ok(text.filter(|text| !text.is_empty()).unwrap_or_else(|| "A tela está vazia.".to_owned()))
        }
        ToolCall::SendToAgent { agent, text } => {
            terminal(agent, cx)?;
            send(agent, text, cx);
            Ok("Enviado.".to_owned())
        }
        _ => Err("O editor não sabe fazer isso.".to_owned()),
    }
}

/// Types a message into an agent's terminal and sends it.
pub fn send(agent: AgentId, text: String, cx: &mut App) {
    let Some(entity) = hub(cx) else { return };
    let (home, terminal) = entity.read_with(cx, |hub, _| (hub.home.clone(), hub.terminals.get(&agent).copied()));
    let Some(terminal) = terminal else { return };
    home.update(cx, |home, cx| {
        if let Some(instance) = home.terminal_view.instance_mut(terminal) {
            instance.paste(&text, false);
        }
        cx.spawn(async move |home, cx| {
            cx.background_executor().timer(ENTER_AFTER_PASTE).await;
            let _ = home.update(cx, |home, _| {
                if let Some(instance) = home.terminal_view.instance_mut(terminal) {
                    instance.input("\r");
                }
            });
        })
        .detach();
    });
}

/// The permission an agent waits for, with its buttons; `framed` as a card of its own under the terminal.
pub fn ask_card(entity: &Entity<Hub>, agent: AgentId, framed: bool, cx: &mut Context<Region>) -> Option<AnyElement> {
    let hub = entity.read(cx);
    let ask = hub.live.get(&agent)?.asks.iter().rev().find(|ask| ask.request.is_some() || !framed).cloned()?;
    let more = hub.live.get(&agent)?.asks.len() - 1;
    let ask = Rc::new(ask);
    let buttons = ask.request.map(|request| {
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(ui::button(("hub-allow", request as usize), "Permitir", true, move |_, cx| super::answer(agent, request, Answer::Allow, cx)))
            .child(ui::button(("hub-deny", request as usize), "Negar", false, move |_, cx| super::answer(agent, request, Answer::Deny, cx)))
            .when(more > 0, |row| row.child(div().text_size(px(12.)).text_color(rgb(ui::DIM)).child(format!("mais {more} na fila"))))
    });
    let content = div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(match framed {
            true => div().flex().items_center().gap(px(8.)).child(ui::state_mark(orchestrator::Status::NeedsYou, 0, cx)).child(div().flex_1().min_w_0().font_weight(FontWeight::SEMIBOLD).child(ask.text.clone())),
            false => div().text_color(rgb(ui::ORANGE)).child(ask.text.clone()),
        })
        .when(!ask.diff.is_empty(), |card| card.child(div().p(px(9.)).rounded(px(7.)).bg(rgb(ui::WELL)).child(ui::diff(&ask.diff))))
        .children(buttons);
    Some(match framed {
        true => content.p(px(12.)).rounded(px(11.)).bg(rgb(ui::ASKING)).border_1().border_color(ui::tint(ui::ORANGE, 0.5)).text_size(px(13.)).into_any_element(),
        false => content.into_any_element(),
    })
}
