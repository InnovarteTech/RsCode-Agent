//! The board's live flow: from the count of agents a wire goes to each project, and from there one to each of its agents
//! with what it does now. Light runs along the wires: out to who works, back from who waits for the user.

use std::f32::consts::{PI, TAU};
use std::time::Duration;

use gpui::prelude::*;
use gpui::{AnyElement, Bounds, Context, FontWeight, MouseButton, PathBuilder, Pixels, Point, Rgba, Window, canvas, div, linear_color_stop, linear_gradient, point, px, rgb, size};
use orchestrator::{Agent, AgentId, AgentKind, ItemId, Project, ProjectId, Status};

use super::region::Region;
use super::{Hub, commands, ui};

/// The smallest room the flow is worth drawing in.
pub const LEAST: (f32, f32) = (680., 400.);
const CORE: f32 = 64.;
const ORB: f32 = 52.;
/// The height of an agent's card, and of the same when there are many.
const CARD: f32 = 58.;
const LOW_CARD: f32 = 36.;
const CARD_GAP: f32 = 10.;
/// What a lane needs for its project's name, however few its agents.
const LANE: f32 = 96.;
const LANE_GAP: f32 = 18.;
const MARGIN: f32 = 28.;
const OPENING: Duration = Duration::from_millis(1100);

/// A project and its agents, or the agents of none.
struct Lane {
    project: Option<Project>,
    folders: String,
    status: Status,
    leaves: Vec<Leaf>,
    /// The agents left out for want of room.
    hidden: usize,
}

struct Leaf {
    id: AgentId,
    kind: AgentKind,
    title: String,
    detail: String,
    status: Status,
}

impl Lane {
    fn color(&self) -> u32 {
        self.project.as_ref().map_or(ui::HAZE, ui::tile_color)
    }

    fn height(&self, card: f32) -> f32 {
        let rows = self.leaves.len().max(1) as f32;
        (rows * (card + CARD_GAP) - CARD_GAP).max(LANE)
    }
}

/// The less, the sooner the user would look at it.
fn rank(status: Status) -> u8 {
    match status {
        Status::NeedsYou => 0,
        Status::Working => 1,
        Status::Done => 2,
        Status::Idle => 3,
        Status::Stopped => 4,
    }
}

fn lanes(hub: &Hub) -> Vec<Lane> {
    let leaf = |agent: &Agent| Leaf { id: agent.id, kind: agent.kind, title: hub.title(agent), detail: hub.detail(agent.id), status: hub.status(agent.id) };
    let lane = |project: Option<&Project>, agents: &[Agent]| {
        let leaves: Vec<Leaf> = agents.iter().map(leaf).collect();
        Lane {
            folders: project.map(|project| hub.model.folders_around(ItemId::Project(project.id)).iter().map(|folder| folder.name.as_str()).collect::<Vec<_>>().join(" › ")).unwrap_or_default(),
            project: project.cloned(),
            status: leaves.iter().map(|leaf| leaf.status).min_by_key(|status| rank(*status)).unwrap_or(Status::Stopped),
            leaves,
            hidden: 0,
        }
    };
    let loose = (!hub.model.loose.is_empty()).then(|| lane(None, &hub.model.loose));
    hub.model.projects().map(|project| lane(Some(project), &project.agents)).chain(loose).collect()
}

fn total(lanes: &[Lane], card: f32) -> f32 {
    lanes.iter().map(|lane| lane.height(card) + LANE_GAP).sum::<f32>() - LANE_GAP
}

/// Leaves out what `height` has no room for, those that do the least first: the height of a card, and how many lanes
/// are missing.
fn fit(lanes: &mut Vec<Lane>, height: f32) -> (f32, usize) {
    let card = if total(lanes, CARD) <= height { CARD } else { LOW_CARD };
    while total(lanes, card) > height {
        let fullest = lanes.iter_mut().filter(|lane| lane.height(card) > LANE).max_by_key(|lane| lane.leaves.len());
        let Some(lane) = fullest else { break };
        let least = lane.leaves.iter().enumerate().max_by_key(|(index, leaf)| (rank(leaf.status), *index)).map(|(index, _)| index).expect("a lane that high has agents");
        lane.leaves.remove(least);
        lane.hidden += 1;
    }
    let before = lanes.len();
    while lanes.len() > 1 && total(lanes, card) > height {
        let least = lanes.iter().enumerate().max_by_key(|(index, lane)| (rank(lane.status), *index)).map(|(index, _)| index).expect("more than one lane");
        lanes.remove(least);
    }
    (card, before - lanes.len())
}

fn color(status: Status) -> Option<u32> {
    match status {
        Status::NeedsYou => Some(ui::ORANGE),
        Status::Working => Some(ui::ACCENT),
        Status::Done => Some(ui::GREEN),
        Status::Idle | Status::Stopped => None,
    }
}

/// The part of the opening between `from` and `to`, eased at its end.
fn stage(opened: f32, from: f32, to: f32) -> f32 {
    1. - (1. - ((opened - from) / (to - from)).clamp(0., 1.)).powi(3)
}

fn stroke(window: &mut Window, width: f32, points: impl IntoIterator<Item = Point<Pixels>>, color: Rgba) {
    let mut path = PathBuilder::stroke(px(width));
    for (index, at) in points.into_iter().enumerate() {
        match index {
            0 => path.move_to(at),
            _ => path.line_to(at),
        }
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

fn arc(center: Point<Pixels>, radius: f32, from: f32, to: f32) -> impl Iterator<Item = Point<Pixels>> {
    let steps = (((to - from).abs() / TAU * 96.).ceil() as usize).max(2);
    (0..=steps).map(move |step| {
        let angle = from + (to - from) * step as f32 / steps as f32;
        point(center.x + px(angle.cos() * radius), center.y + px(angle.sin() * radius))
    })
}

fn dot(window: &mut Window, at: Point<Pixels>, radius: f32, color: Rgba) {
    window.paint_quad(gpui::fill(Bounds::new(point(at.x - px(radius), at.y - px(radius)), size(px(radius * 2.), px(radius * 2.))), color).corner_radii(px(radius)));
}

/// A curve that leaves and arrives level.
#[derive(Clone, Copy, Debug)]
struct Wire {
    from: (f32, f32),
    to: (f32, f32),
    status: Status,
    /// The color it has while nothing happens at its end.
    own: u32,
    /// When its light sets out, so the wires do not beat together.
    turn: f32,
    /// The part of the opening in which it is drawn.
    drawn: (f32, f32),
}

impl Wire {
    fn at(&self, along: f32) -> (f32, f32) {
        let middle = (self.from.0 + self.to.0) / 2.;
        let rest = 1. - along;
        let x = rest.powi(3) * self.from.0 + 3. * rest * along * middle + along.powi(3) * self.to.0;
        let y = rest * rest * (1. + 2. * along) * self.from.1 + along * along * (3. - 2. * along) * self.to.1;
        (x, y)
    }
}

/// Everything of the flow that is not a control.
struct Wires {
    core: (f32, f32),
    wires: Vec<Wire>,
    /// How many agents do what, for the ring around the middle.
    shares: Vec<(Status, usize)>,
    /// The seconds the flow has moved.
    time: f32,
    opened: f32,
}

impl Wires {
    fn paint(&self, bounds: Bounds<Pixels>, window: &mut Window) {
        let place = |(x, y): (f32, f32)| point(bounds.origin.x + px(x), bounds.origin.y + px(y));
        self.field(bounds, window);
        for wire in &self.wires {
            self.wire(wire, place, window);
        }
        self.ring(place(self.core), window);
    }

    /// A field of points that a slow wave from the middle lights.
    fn field(&self, bounds: Bounds<Pixels>, window: &mut Window) {
        const STEP: f32 = 36.;
        let (width, height) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        for column in 0..=(width / STEP) as i32 {
            for row in 0..=(height / STEP) as i32 {
                let (x, y) = (column as f32 * STEP + 14., row as f32 * STEP + 14.);
                let far = (x - self.core.0).hypot(y - self.core.1);
                let wave = ((far / 95. - self.time * 0.9).sin().max(0.)).powi(6);
                let light = (0.1 + 0.4 * wave) * (1. - far / width.max(height)).max(0.) * self.opened;
                if light > 0.015 {
                    dot(window, point(bounds.origin.x + px(x), bounds.origin.y + px(y)), 0.75 + 0.5 * wave, ui::tint(ui::ACCENT, light));
                }
            }
        }
    }

    fn wire(&self, wire: &Wire, place: impl Fn((f32, f32)) -> Point<Pixels>, window: &mut Window) {
        let drawn = stage(self.opened, wire.drawn.0, wire.drawn.1);
        if drawn <= 0. {
            return;
        }
        let line = |to: f32| (0..=30).map(move |step| step as f32 / 30. * to);
        let along = |to: f32| line(to).map(|along| place(wire.at(along)));
        let lit = color(wire.status);
        let tone = lit.unwrap_or(wire.own);
        if lit.is_some() {
            stroke(window, 6., along(drawn), ui::tint(tone, 0.07));
        }
        stroke(window, 1.25, along(drawn), ui::tint(tone, if lit.is_some() { 0.5 } else { 0.28 }));
        if drawn < 1. {
            return dot(window, place(wire.at(drawn)), 2.5, ui::tint(tone, 0.9));
        }
        // Light sets out from the middle, or comes back to it from who waits for the user.
        let (count, seconds, thick, long) = match wire.status {
            Status::Working => (2, 1.7, 3., 84.),
            Status::NeedsYou => (2, 2.4, 3., 70.),
            Status::Done => (1, 3.6, 2.2, 54.),
            Status::Idle | Status::Stopped => (1, 6.5, 1.6, 40.),
        };
        const PARTS: usize = 6;
        let strong = if lit.is_some() { 1. } else { 0.7 };
        let part = long / PARTS as f32 / (wire.to.0 - wire.from.0).hypot(wire.to.1 - wire.from.1).max(long);
        let at = |along: f32| place(wire.at(if wire.status == Status::NeedsYou { 1. - along } else { along }));
        for pulse in 0..count {
            let head = (self.time / seconds + wire.turn + pulse as f32 / count as f32).fract();
            let light = strong * ((head * PI).sin() * 1.6).clamp(0.1, 1.);
            for step in 0..PARTS {
                let (front, back) = (head - step as f32 * part, (head - (step + 1) as f32 * part).max(0.));
                if front <= back {
                    break;
                }
                let left = 1. - step as f32 / PARTS as f32;
                stroke(window, thick * (0.4 + 0.6 * left), [at(front), at((front + back) / 2.), at(back)], ui::tint(tone, light * left * left));
            }
            if lit.is_some() {
                dot(window, at(head), thick * 1.6, ui::tint(tone, light * 0.25));
                dot(window, at(head), thick * 0.7, ui::tint(0xffffff, light * 0.9));
            }
        }
    }

    /// The ring around the middle, a part of it for what each agent does, and what turns around it.
    fn ring(&self, center: Point<Pixels>, window: &mut Window) {
        const GAP: f32 = 0.1;
        let working = self.shares.iter().any(|(status, _)| *status == Status::Working);
        let waiting = self.shares.iter().any(|(status, _)| *status == Status::NeedsYou);
        let tone = if waiting { ui::ORANGE } else { ui::ACCENT };
        for ripple in 0..2 {
            let spread = (self.time / 4.5 + ripple as f32 / 2.).fract();
            stroke(window, 1., arc(center, CORE + 10. + spread * 46., 0., TAU), ui::tint(tone, (1. - spread).powi(2) * 0.32 * self.opened));
        }
        let total: usize = self.shares.iter().map(|(_, count)| count).sum();
        let gap = if self.shares.len() > 1 { GAP } else { 0. };
        let mut from = -PI / 2.;
        for (status, count) in &self.shares {
            let part = TAU * *count as f32 / total as f32 * stage(self.opened, 0., 0.7);
            let (start, end) = (from + gap / 2., (from + part - gap / 2.).max(from + gap / 2. + 0.01));
            let lit = color(*status);
            let tone = lit.unwrap_or(ui::HAZE);
            if lit.is_some() {
                stroke(window, 10., arc(center, CORE, start, end), ui::tint(tone, 0.15));
            }
            stroke(window, 3., arc(center, CORE, start, end), ui::tint(tone, if lit.is_some() { 1. } else { 0.28 }));
            from += part;
        }
        if total == 0 {
            stroke(window, 2., arc(center, CORE, 0., TAU), ui::tint(ui::HAZE, 0.2));
        }
        let speed = if working { 1.5 } else { 0.4 };
        for half in 0..2 {
            let start = self.time * speed + PI * half as f32;
            stroke(window, 1.5, arc(center, CORE - 9., start, start + 0.8), ui::tint(tone, 0.6 * self.opened));
        }
    }
}

fn orb(lane: &Lane, (x, y): (f32, f32), shown: f32, cx: &Context<Region>) -> AnyElement {
    const WIDTH: f32 = 150.;
    let lit = color(lane.status);
    let tone = lane.color();
    let id = lane.project.as_ref().map(|project| project.id);
    let agents = lane.leaves.len() + lane.hidden;
    let said = match (agents, lane.hidden) {
        (0, _) => "sem agentes".to_owned(),
        (1, 0) => "1 agente".to_owned(),
        (count, 0) => format!("{count} agentes"),
        (count, hidden) => format!("{count} agentes, {hidden} fora da tela"),
    };
    let name = lane.project.as_ref().map_or("Avulsos", |project| &project.name).to_owned();
    let tip = if lane.folders.is_empty() { name.clone() } else { format!("{} › {name}", lane.folders) };
    div()
        .id(("hub-flow-project", id.map_or(0, |id| id.0 as usize)))
        .absolute()
        .left(px(x - WIDTH / 2.))
        .top(px(y - ORB / 2.))
        .w(px(WIDTH))
        .flex()
        .flex_col()
        .items_center()
        .opacity(shown)
        .child(
            div()
                .size(px(ORB))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(rgb(ui::CARD))
                .border(px(1.5))
                .border_color(ui::tint(lit.unwrap_or(tone), if lit.is_some() { 0.95 } else { 0.6 }))
                .hover(|orb| orb.bg(rgb(ui::RAISED)))
                .shadow(ui::glow(lit.unwrap_or(tone), 28., if lit.is_some() { 0.42 } else { 0.15 }))
                .text_color(rgb(tone))
                .text_size(px(17.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(match &lane.project {
                    Some(project) => project.initials().into_any_element(),
                    None => ui::logo(AgentKind::Terminal, 20., cx).into_any_element(),
                }),
        )
        .child(div().mt(px(6.)).max_w_full().truncate().line_height(px(17.)).text_size(px(13.)).font_weight(FontWeight::MEDIUM).child(name))
        .child(div().max_w_full().truncate().line_height(px(15.)).text_size(px(11.)).text_color(rgb(ui::DIM)).child(said))
        .tooltip(ui::tip(tip))
        .when_some(id, |orb, id| {
            orb.on_click(move |_, window, cx| super::open_project(id, window, cx)).on_mouse_down(MouseButton::Right, move |event, window, cx| {
                cx.stop_propagation();
                commands::project_menu(id, Bounds { origin: event.position, size: Default::default() }, window, cx);
            })
        })
        .into_any_element()
}

/// Where a card of an agent stands.
struct Place {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

fn card(leaf: &Leaf, place: Place, time: f32, shown: f32, spin: u8, cx: &Context<Region>) -> AnyElement {
    let id = leaf.id;
    let lit = color(leaf.status);
    let low = place.height < CARD;
    let detail = if leaf.detail.is_empty() { "Parado".to_owned() } else { leaf.detail.clone() };
    // Who waits breathes, so it is found at a glance.
    let light = match leaf.status {
        Status::NeedsYou => 0.22 + 0.16 * (time * 3.).sin(),
        Status::Working => 0.2,
        _ => 0.12,
    };
    let sweep = (time / 1.9 + id.0 as f32 * 0.37).fract();
    div()
        .id(("hub-flow-agent", id.0 as usize))
        .absolute()
        .left(px(place.x + (1. - shown) * 28.))
        .top(px(place.y - place.height / 2.))
        .w(px(place.width))
        .h(px(place.height))
        .opacity(shown)
        .rounded(px(12.))
        .bg(rgb(ui::CARD))
        .border_1()
        .border_color(lit.map_or(ui::veil(0x1c), |color| ui::tint(color, 0.6)))
        .when_some(lit, |card, color| card.shadow(ui::glow(color, 24., light)))
        .hover(|card| card.bg(rgb(ui::RAISED)))
        .child(
            div()
                .size_full()
                .px(px(12.))
                .flex()
                .items_center()
                .gap(px(11.))
                .child(ui::logo(leaf.kind, 18., cx))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().truncate().line_height(px(18.)).text_size(px(13.)).font_weight(FontWeight::MEDIUM).when(lit.is_none(), |title| title.text_color(rgb(ui::MUTED))).child(leaf.title.clone()))
                        .when(!low, |text| text.child(div().truncate().line_height(px(16.)).text_size(px(11.5)).text_color(rgb(if leaf.status == Status::NeedsYou { ui::ORANGE } else { ui::DIM })).child(detail))),
                )
                .child(ui::state_mark(leaf.status, spin, cx)),
        )
        // A light that crosses the lower edge while it works.
        .when(leaf.status == Status::Working, |card| {
            let (track, long) = (place.width - 26., 90.);
            let from = (sweep * (track + long) - long).max(0.);
            let to = (sweep * (track + long)).min(track);
            card.child(
                div()
                    .absolute()
                    .bottom(px(-1.))
                    .left(px(12. + from))
                    .w(px((to - from).max(0.)))
                    .h(px(2.))
                    .rounded_full()
                    .bg(linear_gradient(90., linear_color_stop(ui::tint(ui::ACCENT, 0.), 0.), linear_color_stop(rgb(ui::ACCENT), 1.))),
            )
        })
        .on_click(move |_, window, cx| super::show_agent(id, window, cx))
        .on_mouse_down(MouseButton::Right, move |event, window, cx| {
            cx.stop_propagation();
            commands::agent_menu(id, Bounds { origin: event.position, size: Default::default() }, window, cx);
        })
        .into_any_element()
}

/// Where the first agent of a project will be.
fn start(project: ProjectId, place: Place, shown: f32, cx: &Context<Region>) -> AnyElement {
    div()
        .id(("hub-flow-start", project.0 as usize))
        .absolute()
        .left(px(place.x + (1. - shown) * 28.))
        .top(px(place.y - place.height / 2.))
        .w(px(place.width))
        .h(px(place.height))
        .opacity(shown)
        .px(px(12.))
        .flex()
        .items_center()
        .gap(px(11.))
        .rounded(px(12.))
        .border_1()
        .border_dashed()
        .border_color(ui::veil(0x2c))
        .text_color(rgb(ui::DIM))
        .hover(|card| card.bg(ui::veil(0x0c)).text_color(rgb(ui::TEXT)))
        .child(ui::glyph("add", 16., rgb(ui::DIM), cx))
        .child("Iniciar um agente")
        .on_mouse_down(MouseButton::Left, move |event, window, cx| {
            cx.stop_propagation();
            commands::new_agent_menu(Some(project), Bounds { origin: event.position, size: Default::default() }, window, cx);
        })
        .into_any_element()
}

/// The flow in a room of `width` by `height`, its first `top` pixels left to what stands over it.
pub fn flow(hub: &Hub, still: bool, (width, height, top): (f32, f32, f32), window: &mut Window, cx: &Context<Region>) -> AnyElement {
    let opened = if still { 1. } else { hub.board_since.map_or(1., |since| (since.elapsed().as_secs_f32() / OPENING.as_secs_f32()).min(1.)) };
    if opened < 1. {
        window.request_animation_frame();
    }
    let time = if still { 0. } else { hub.moved.as_secs_f32() };
    let mut lanes = lanes(hub);
    let room = height - top - MARGIN;
    let (card_height, missing) = fit(&mut lanes, room);
    let used = if lanes.is_empty() { 0. } else { total(&lanes, card_height) };
    let core = (MARGIN + CORE + 34., top + room / 2.);
    let card_width = (width * 0.3).clamp(210., 330.);
    let cards = width - MARGIN - card_width;
    let orbs = (core.0 + CORE + cards) / 2. - 10.;
    let mut wires = Vec::new();
    let mut nodes = Vec::new();
    let mut y = top + (room - used) / 2.;
    let count = lanes.len().max(1) as f32;
    for (index, lane) in lanes.iter().enumerate() {
        let late = index as f32 / count * 0.2;
        let own = lane.color();
        let lane_height = lane.height(card_height);
        // The name hangs under the orb, so the two together are in the middle of the lane.
        let middle = y + lane_height / 2.;
        let orb_at = (orbs, middle - 20.);
        wires.push(Wire { from: (core.0 + CORE + 6., core.1), to: (orbs - ORB / 2. - 5., orb_at.1), status: lane.status, own, turn: index as f32 * 0.29, drawn: (0.1 + late, 0.45 + late) });
        nodes.push(orb(lane, orb_at, stage(opened, 0.3 + late, 0.6 + late), cx));
        let rows = lane.leaves.len().max(1);
        let first = middle - (rows as f32 * (card_height + CARD_GAP) - CARD_GAP) / 2. + card_height / 2.;
        for row in 0..rows {
            let at = Place { x: cards, y: first + row as f32 * (card_height + CARD_GAP), width: card_width, height: card_height };
            let shown = stage(opened, 0.5 + late, 0.8 + late);
            let status = lane.leaves.get(row).map_or(Status::Stopped, |leaf| leaf.status);
            wires.push(Wire { from: (orbs + ORB / 2. + 5., orb_at.1), to: (cards - 4., at.y), status, own, turn: index as f32 * 0.29 + row as f32 * 0.17 + 0.5, drawn: (0.4 + late, 0.75 + late) });
            match (lane.leaves.get(row), &lane.project) {
                (Some(leaf), _) => nodes.push(card(leaf, at, time, shown, hub.spin, cx)),
                (None, Some(project)) => nodes.push(start(project.id, at, shown, cx)),
                (None, None) => {}
            }
        }
        y += lane_height + LANE_GAP;
    }
    let shares: Vec<_> = [Status::NeedsYou, Status::Working, Status::Done, Status::Idle, Status::Stopped].map(|status| (status, hub.count(status))).into_iter().filter(|(_, count)| *count > 0).collect();
    let agents: usize = shares.iter().map(|(_, count)| count).sum();
    let lit = if hub.count(Status::NeedsYou) > 0 { ui::ORANGE } else { ui::ACCENT };
    let middle = div()
        .absolute()
        .left(px(core.0 - CORE))
        .top(px(core.1 - CORE))
        .size(px(CORE * 2.))
        .rounded_full()
        .bg(rgb(ui::CARD))
        .shadow(ui::glow(lit, 100., (0.3 + 0.07 * (time * 1.4).sin()) * opened))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .child(div().text_size(px(40.)).line_height(px(42.)).font_weight(FontWeight::LIGHT).child(agents.to_string()))
        .child(div().text_size(px(12.)).line_height(px(16.)).text_color(rgb(ui::MUTED)).child(if agents == 1 { "agente" } else { "agentes" }));
    let paint = Wires { core, wires, shares, time, opened };
    div()
        .absolute()
        .size_full()
        .overflow_hidden()
        .child(middle)
        .child(canvas(|_, _, _| (), move |bounds, (), window, _| paint.paint(bounds, window)).absolute().size_full())
        .children(nodes)
        .when(missing > 0, |flow| flow.child(div().absolute().left(px(MARGIN)).bottom(px(16.)).text_size(px(12.)).text_color(rgb(ui::DIM)).child(if missing == 1 { "e mais 1 projeto na barra lateral".to_owned() } else { format!("e mais {missing} projetos na barra lateral") })))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lane(statuses: &[Status]) -> Lane {
        let leaves: Vec<Leaf> = statuses.iter().enumerate().map(|(index, status)| Leaf { id: AgentId(index as u64), kind: AgentKind::Claude, title: String::new(), detail: String::new(), status: *status }).collect();
        Lane { project: None, folders: String::new(), status: statuses.iter().copied().min_by_key(|status| rank(*status)).unwrap_or(Status::Stopped), leaves, hidden: 0 }
    }

    #[test]
    fn a_few_agents_all_show_at_full_height() {
        let mut lanes = vec![lane(&[Status::Idle, Status::Working]), lane(&[])];
        assert_eq!(fit(&mut lanes, 700.), (CARD, 0));
        assert_eq!(lanes.iter().map(|lane| lane.leaves.len()).collect::<Vec<_>>(), [2, 0]);
    }

    #[test]
    fn what_does_the_least_gives_way() {
        let mut full = vec![Status::Idle; 30];
        full[29] = Status::NeedsYou;
        let mut lanes: Vec<Lane> = (0..20).map(|_| lane(&[Status::Idle])).collect();
        lanes.push(lane(&full));
        let (card, missing) = fit(&mut lanes, 700.);
        assert_eq!(card, LOW_CARD);
        assert!(total(&lanes, card) <= 700.);
        assert_eq!(missing + lanes.len(), 21);
        let kept = lanes.iter().find(|lane| lane.status == Status::NeedsYou).expect("who waits stays");
        assert_eq!(kept.leaves.len() + kept.hidden, 30);
        assert!(kept.leaves.iter().any(|leaf| leaf.status == Status::NeedsYou));
    }

    #[test]
    fn a_wire_joins_its_ends() {
        let wire = Wire { from: (10., 20.), to: (110., 220.), status: Status::Idle, own: 0, turn: 0., drawn: (0., 1.) };
        assert_eq!((wire.at(0.), wire.at(1.)), ((10., 20.), (110., 220.)));
        assert_eq!(wire.at(0.5), (60., 120.));
    }

    #[test]
    fn a_stage_starts_and_ends() {
        assert_eq!((stage(0., 0.2, 0.6), stage(0.6, 0.2, 0.6), stage(1., 0.2, 0.6)), (0., 1., 1.));
    }
}
