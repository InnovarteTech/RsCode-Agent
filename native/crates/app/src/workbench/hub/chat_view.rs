//! A Claude Code conversation as a chat: the same session the terminal runs, read from the transcript the CLI keeps, with
//! what is typed here sent to the CLI. Only the messages on the screen are laid out (`gpui::list`).

use std::ops::Range;
use std::path::PathBuf;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Bounds, Context, ElementInputHandler, Entity, EntityInputHandler, FocusHandle, FontWeight, HighlightStyle, KeyDownEvent, ListAlignment, ListState, MouseButton, Pixels, StyledText,
    TextLayout, UTF16Selection, Window, canvas, div, fill, list, point, px, rgb, size,
};
use orchestrator::chat::{Chat, Message};
use orchestrator::{AgentId, Status};

use super::region::{Kind, Region};
use super::{edit, hub, tools, ui};

/// How often an open chat looks whether its transcript grew.
const POLL: Duration = Duration::from_millis(600);
const WIDTH: f32 = 760.;

/// An open chat.
pub struct Reading {
    pub messages: Vec<Message>,
    list: ListState,
    composer: Entity<Composer>,
}

/// Shows an agent as a chat, or as its terminal again.
pub fn toggle(agent: AgentId, chat: bool, window: &mut Window, cx: &mut App) {
    let Some(entity) = hub(cx) else { return };
    if entity.read(cx).chats.contains_key(&agent) == chat {
        return;
    }
    if !chat {
        edit(cx, |hub| hub.chats.remove(&agent));
        return super::focus_agent(agent, window, cx);
    }
    let composer = cx.new(|cx| Composer { agent, text: String::new(), selected: 0..0, reversed: false, marked: None, focus: cx.focus_handle(), layout: None });
    let focus = composer.read(cx).focus.clone();
    window.focus(&focus, cx);
    edit(cx, |hub| hub.chats.insert(agent, Reading { messages: Vec::new(), list: ListState::new(0, ListAlignment::Bottom, px(600.)), composer }));
    cx.spawn(async move |cx| {
        let mut chat = Chat::default();
        let mut path: Option<PathBuf> = None;
        // A resumed conversation shows at once: no hook tells its file before the next message.
        let session = cx.update(|cx| hub(cx).and_then(|hub| hub.read(cx).model.agent(agent).and_then(|(_, agent)| agent.session.clone())));
        let home = std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from).or_else(|| crate::home_dir().map(|home| home.join(".claude")));
        let mut found = match session.zip(home) {
            Some((session, home)) => cx.background_executor().spawn(async move { orchestrator::chat::transcript(&home, &session) }).await,
            None => None,
        };
        loop {
            let now = cx.update(|cx| hub(cx).filter(|hub| hub.read(cx).chats.contains_key(&agent)).map(|hub| hub.read(cx).live.get(&agent).and_then(|live| live.transcript.clone())));
            let Some(now) = now else { return };
            let now = now.or(found.take());
            // `/clear` starts another conversation in another file.
            let restarted = now.is_some() && now != path;
            if restarted {
                chat = Chat::default();
                path = now;
            }
            if let Some(path) = path.clone() {
                let (read, new) = cx
                    .background_executor()
                    .spawn(async move {
                        let _ = chat.update(&path);
                        let new = std::mem::take(&mut chat.messages);
                        (chat, new)
                    })
                    .await;
                chat = read;
                if restarted || !new.is_empty() {
                    cx.update(|cx| {
                        let Some(entity) = hub(cx) else { return };
                        entity.update(cx, |hub, cx| {
                            let Some(reading) = hub.chats.get_mut(&agent) else { return };
                            if restarted {
                                reading.messages.clear();
                                reading.list.reset(0);
                            }
                            let before = reading.messages.len();
                            reading.list.splice(before..before, new.len());
                            reading.messages.extend(new);
                            if let Some(view) = hub.regions.get(&Kind::Terminal) {
                                view.update(cx, |_, cx| cx.notify());
                            }
                        });
                    });
                }
            }
            cx.background_executor().timer(POLL).await;
        }
    })
    .detach();
}

pub fn chat(agent: AgentId, _: &mut Window, cx: &mut Context<Region>) -> AnyElement {
    let Some(entity) = hub(cx) else { return div().into_any_element() };
    let hub = entity.read(cx);
    let Some(reading) = hub.chats.get(&agent) else { return div().into_any_element() };
    let status = hub.status(agent);
    let (state, composer, empty) = (reading.list.clone(), reading.composer.clone(), reading.messages.is_empty());
    let focus = composer.read(cx).focus.clone();
    let messages = list(state, move |index, _, cx| {
        let Some(hub) = super::hub(cx) else { return div().into_any_element() };
        let Some(message) = hub.read(cx).chats.get(&agent).and_then(|reading| reading.messages.get(index)).cloned() else { return div().into_any_element() };
        div().w_full().flex().justify_center().px(px(24.)).py(px(7.)).child(div().w_full().max_w(px(WIDTH)).child(show(&message, cx))).into_any_element()
    })
    .size_full();
    let send = composer.clone();
    let ask = super::tools::ask_card(&entity, agent, true, cx);
    div()
        .size_full()
        .flex()
        .flex_col()
        .text_size(px(14.))
        .line_height(px(22.))
        .child(match empty {
            true => div().flex_1().flex().items_center().justify_center().text_color(rgb(ui::DIM)).child("O que vamos fazer?").into_any_element(),
            false => div().flex_1().min_h_0().w_full().child(messages).into_any_element(),
        })
        .when(status == Status::Working, |chat| {
            chat.child(div().flex_none().w_full().flex().justify_center().px(px(24.)).child(div().w_full().max_w(px(WIDTH)).flex().items_center().gap(px(8.)).text_size(px(13.)).text_color(rgb(ui::DIM)).child(ui::state_mark(status, entity.read(cx).spin, cx)).child("Trabalhando")))
        })
        .children(ask.map(|card| div().flex_none().w_full().flex().justify_center().px(px(24.)).pt(px(8.)).child(div().w_full().max_w(px(WIDTH)).child(card))))
        .child(
            div().flex_none().w_full().flex().justify_center().px(px(24.)).pt(px(8.)).pb(px(16.)).child(
                div()
                    .id("hub-composer")
                    .w_full()
                    .max_w(px(WIDTH))
                    .min_h(px(46.))
                    .pl(px(14.))
                    .pr(px(8.))
                    .py(px(8.))
                    .flex()
                    .items_end()
                    .gap(px(8.))
                    .rounded(px(12.))
                    .bg(ui::veil(0x10))
                    .border_1()
                    .border_color(ui::veil(0x20))
                    .cursor_text()
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| window.focus(&focus, cx))
                    .child(div().flex_1().min_w_0().py(px(4.)).child(composer))
                    .child(
                        div()
                            .id("hub-send")
                            .size(px(30.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(8.))
                            .bg(rgb(ui::ACCENT))
                            .cursor_pointer()
                            .child(ui::glyph("arrow-up", 16., rgb(ui::ON_ACCENT), cx))
                            .on_click(move |_, _, cx| send.update(cx, |composer, cx| composer.send(cx))),
                    ),
            ),
        )
        .into_any_element()
}

fn show(message: &Message, cx: &App) -> AnyElement {
    match message {
        Message::User(text) => div().flex().justify_end().child(div().max_w(px(WIDTH * 0.8)).px(px(14.)).py(px(9.)).rounded(px(13.)).bg(ui::veil(0x18)).child(text.trim().to_owned())).into_any_element(),
        Message::Assistant(text) => markdown(text),
        Message::Tool { name, detail } => div()
            .flex()
            .items_center()
            .gap(px(8.))
            .text_size(px(13.))
            .text_color(rgb(ui::DIM))
            .child(ui::glyph("tools", 13., rgb(ui::DIM), cx))
            .child(div().flex_none().text_color(rgb(ui::MUTED)).child(name.clone()))
            .child(div().min_w_0().truncate().child(detail.clone()))
            .into_any_element(),
    }
}

/// The blocks Claude writes: paragraphs, headings, lists and code.
fn markdown(text: &str) -> AnyElement {
    let mut blocks: Vec<AnyElement> = Vec::new();
    let mut code: Option<Vec<&str>> = None;
    let mono = if cfg!(target_os = "macos") { "Menlo" } else if cfg!(windows) { "Consolas" } else { "monospace" };
    let fence = |lines: Vec<&str>| div().my(px(3.)).p(px(12.)).rounded(px(9.)).bg(ui::veil(0x0c)).font_family(mono).text_size(px(12.5)).line_height(px(19.)).child(lines.join("\n")).into_any_element();
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            match code.take() {
                Some(lines) => blocks.push(fence(lines)),
                None => code = Some(Vec::new()),
            }
            continue;
        }
        if let Some(lines) = &mut code {
            lines.push(line);
            continue;
        }
        let trimmed = line.trim_start();
        let indent = (line.len() - trimmed.len()) as f32 * 7.;
        let heading = trimmed.trim_start_matches('#');
        let level = trimmed.len() - heading.len();
        blocks.push(match trimmed {
            "" => div().h(px(8.)).into_any_element(),
            _ if (1..=6).contains(&level) && heading.starts_with(' ') => div().pt(px(6.)).text_size(px(if level < 3 { 17. } else { 15. })).font_weight(FontWeight::SEMIBOLD).child(inline(heading.trim())).into_any_element(),
            _ => match trimmed.strip_prefix("- ").or_else(|| trimmed.strip_prefix("* ")) {
                Some(item) => div().pl(px(indent + 4.)).flex().gap(px(9.)).child(div().flex_none().text_color(rgb(ui::DIM)).child("•")).child(div().flex_1().min_w_0().child(inline(item))).into_any_element(),
                None => div().pl(px(indent)).child(inline(trimmed)).into_any_element(),
            },
        });
    }
    // A reply still being written can end inside its code.
    blocks.extend(code.map(fence));
    div().flex().flex_col().children(blocks).into_any_element()
}

fn inline(text: &str) -> StyledText {
    let (text, marks) = inline_marks(text);
    let marks = marks.into_iter().map(|(range, code)| {
        let style = match code {
            true => HighlightStyle { color: Some(rgb(0xf0b48a).into()), background_color: Some(ui::veil(0x12).into()), ..Default::default() },
            false => HighlightStyle { font_weight: Some(FontWeight::SEMIBOLD), ..Default::default() },
        };
        (range, style)
    });
    StyledText::new(text).with_highlights(marks.collect::<Vec<_>>())
}

/// The text without its `code` and **bold** signs, and where each stood; true is code.
fn inline_marks(text: &str) -> (String, Vec<(Range<usize>, bool)>) {
    let mut plain = String::with_capacity(text.len());
    let mut marks = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find(['`', '*']) {
        plain.push_str(&rest[..at]);
        rest = &rest[at..];
        let sign = if rest.starts_with('`') { "`" } else if rest.starts_with("**") { "**" } else { "" };
        let inside = rest.get(sign.len()..).filter(|_| !sign.is_empty()).and_then(|inside| inside.find(sign).filter(|end| *end > 0).map(|end| &inside[..end]));
        match inside {
            Some(inside) => {
                marks.push((plain.len()..plain.len() + inside.len(), sign == "`"));
                plain.push_str(inside);
                rest = &rest[inside.len() + 2 * sign.len()..];
            }
            None => {
                plain.push_str(&rest[..1]);
                rest = &rest[1..];
            }
        }
    }
    plain.push_str(rest);
    (plain, marks)
}

/// The box a message to an agent is written in. Offsets are bytes; the platform's are UTF-16 units.
pub struct Composer {
    agent: AgentId,
    text: String,
    selected: Range<usize>,
    reversed: bool,
    marked: Option<Range<usize>>,
    focus: FocusHandle,
    layout: Option<TextLayout>,
}

impl Composer {
    fn send(&mut self, cx: &mut Context<Self>) {
        let text = std::mem::take(&mut self.text);
        (self.selected, self.marked) = (0..0, None);
        cx.notify();
        if !text.trim().is_empty() {
            let agent = self.agent;
            cx.defer(move |cx| tools::send(agent, text, cx));
        }
    }

    fn head(&self) -> usize {
        if self.reversed { self.selected.start } else { self.selected.end }
    }

    fn select_to(&mut self, head: usize, extend: bool) {
        let anchor = if !extend { head } else if self.reversed { self.selected.end } else { self.selected.start };
        self.reversed = head < anchor;
        self.selected = anchor.min(head)..anchor.max(head);
    }

    fn replace(&mut self, range: Range<usize>, new: &str) {
        self.text.replace_range(range.clone(), new);
        self.selected = range.start + new.len()..range.start + new.len();
        (self.reversed, self.marked) = (false, None);
    }

    fn before(&self, at: usize) -> usize {
        self.text[..at].char_indices().next_back().map_or(0, |(index, _)| index)
    }

    fn after(&self, at: usize) -> usize {
        self.text[at..].chars().next().map_or(at, |next| at + next.len_utf8())
    }

    /// The start of the word before `at`, or the end of the one after it.
    fn word(&self, at: usize, forward: bool) -> usize {
        let word = |c: char| c.is_alphanumeric() || c == '_';
        match forward {
            true => {
                let rest = &self.text[at..];
                let start = rest.find(word).unwrap_or(rest.len());
                at + start + rest[start..].find(|c| !word(c)).unwrap_or(rest.len() - start)
            }
            false => {
                let rest = self.text[..at].trim_end_matches(|c| !word(c));
                rest.trim_end_matches(word).len()
            }
        }
    }

    fn vertical(&self, down: bool) -> usize {
        let Some(layout) = &self.layout else { return self.head() };
        let Some(position) = layout.position_for_index(self.head()) else { return self.head() };
        let line = layout.line_height();
        let target = if down { position.y + line * 1.5 } else { position.y - line * 0.5 };
        let (Ok(index) | Err(index)) = layout.index_for_position(point(position.x, target));
        index.min(self.text.len())
    }

    fn key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.marked.is_some() {
            return;
        }
        let modifiers = event.keystroke.modifiers;
        let main = modifiers.secondary(cx);
        let by_word = if cfg!(target_os = "macos") { modifiers.alt } else { modifiers.control };
        let head = self.head();
        let left = if by_word { self.word(head, false) } else { self.before(head) };
        let right = if by_word { self.word(head, true) } else { self.after(head) };
        let line_start = self.text[..head].rfind('\n').map_or(0, |index| index + 1);
        let line_end = self.text[head..].find('\n').map_or(self.text.len(), |index| head + index);
        let mac_edge = cfg!(target_os = "macos") && modifiers.platform;
        match event.keystroke.key.as_str() {
            "enter" if modifiers.shift || modifiers.alt => self.replace(self.selected.clone(), "\n"),
            "enter" => self.send(cx),
            "backspace" => {
                let range = if self.selected.is_empty() { (if mac_edge { line_start } else { left })..head } else { self.selected.clone() };
                self.replace(range, "");
            }
            "delete" => {
                let range = if self.selected.is_empty() { head..right } else { self.selected.clone() };
                self.replace(range, "");
            }
            "left" if !modifiers.shift && !by_word && !mac_edge && !self.selected.is_empty() => self.select_to(self.selected.start, false),
            "right" if !modifiers.shift && !by_word && !mac_edge && !self.selected.is_empty() => self.select_to(self.selected.end, false),
            "left" => self.select_to(if mac_edge { line_start } else { left }, modifiers.shift),
            "right" => self.select_to(if mac_edge { line_end } else { right }, modifiers.shift),
            "home" => self.select_to(line_start, modifiers.shift),
            "end" => self.select_to(line_end, modifiers.shift),
            "up" => self.select_to(self.vertical(false), modifiers.shift),
            "down" => self.select_to(self.vertical(true), modifiers.shift),
            "a" if main => {
                self.selected = 0..self.text.len();
                self.reversed = false;
            }
            "c" | "x" if main => {
                if !self.selected.is_empty() {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(self.text[self.selected.clone()].to_owned()));
                    if event.keystroke.key == "x" {
                        self.replace(self.selected.clone(), "");
                    }
                }
            }
            "v" if main => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    self.replace(self.selected.clone(), &text.replace("\r\n", "\n"));
                }
            }
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        let units = |at: usize| self.text[..at].encode_utf16().count();
        units(range.start)..units(range.end)
    }

    fn from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        let bytes = |wanted: usize| {
            let mut units = 0;
            self.text.char_indices().find_map(|(index, c)| { let here = units >= wanted; units += c.len_utf16(); here.then_some(index) }).unwrap_or(self.text.len())
        };
        bytes(range.start)..bytes(range.end)
    }
}

impl EntityInputHandler for Composer {
    fn text_for_range(&mut self, range: Range<usize>, adjusted: &mut Option<Range<usize>>, _: &mut Window, _: &mut Context<Self>) -> Option<String> {
        let range = self.from_utf16(&range);
        *adjusted = Some(self.to_utf16(&range));
        Some(self.text[range].to_owned())
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: self.to_utf16(&self.selected), reversed: self.reversed })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|marked| self.to_utf16(marked))
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.marked = None;
    }

    fn replace_text_in_range(&mut self, range: Option<Range<usize>>, text: &str, _: &mut Window, cx: &mut Context<Self>) {
        let range = range.map(|range| self.from_utf16(&range)).or(self.marked.clone()).unwrap_or(self.selected.clone());
        self.replace(range, text);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(&mut self, range: Option<Range<usize>>, text: &str, selected: Option<Range<usize>>, _: &mut Window, cx: &mut Context<Self>) {
        let range = range.map(|range| self.from_utf16(&range)).or(self.marked.clone()).unwrap_or(self.selected.clone());
        let start = range.start;
        self.replace(range, text);
        self.marked = (!text.is_empty()).then(|| start..start + text.len());
        if let Some(selected) = selected {
            let units = self.text[..start].encode_utf16().count();
            self.selected = self.from_utf16(&(units + selected.start..units + selected.end));
        }
        cx.notify();
    }

    fn bounds_for_range(&mut self, range: Range<usize>, _: Bounds<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        let layout = self.layout.as_ref()?;
        let origin = layout.position_for_index(self.from_utf16(&range).start)?;
        Some(Bounds::new(origin, size(px(2.), layout.line_height())))
    }

    fn character_index_for_point(&mut self, _: gpui::Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        None
    }
}

impl Render for Composer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let empty = self.text.is_empty();
        // The room of an empty last line, which the layout would not give.
        let shown = match empty {
            true => "Peça algo. / para comandos, @ para citar arquivos".to_owned(),
            false if self.text.ends_with('\n') => format!("{}\u{200b}", self.text),
            false => self.text.clone(),
        };
        let mut marks = Vec::new();
        if !self.selected.is_empty() {
            marks.push((self.selected.clone(), HighlightStyle { background_color: Some(ui::tint(ui::ACCENT, 0.3).into()), ..Default::default() }));
        } else if let Some(marked) = &self.marked {
            marks.push((marked.clone(), HighlightStyle { underline: Some(gpui::UnderlineStyle { thickness: px(1.), ..Default::default() }), ..Default::default() }));
        }
        let text = StyledText::new(shown).with_highlights(marks);
        let layout = text.layout().clone();
        self.layout = Some(layout.clone());
        let (entity, focus, head) = (cx.entity(), self.focus.clone(), if empty { 0 } else { self.head() });
        let caret = self.focus.is_focused(window) && self.selected.is_empty();
        div()
            .id("hub-composer-text")
            .relative()
            .w_full()
            .max_h(px(220.))
            .overflow_y_scroll()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|composer, event: &gpui::MouseDownEvent, window, cx| {
                    window.focus(&composer.focus, cx);
                    if let Some(layout) = &composer.layout {
                        let (Ok(index) | Err(index)) = layout.index_for_position(event.position);
                        composer.select_to(index.min(composer.text.len()), event.modifiers.shift);
                    }
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|composer, event: &gpui::MouseMoveEvent, _, cx| {
                if event.pressed_button == Some(MouseButton::Left)
                    && let Some(layout) = &composer.layout
                {
                    let (Ok(index) | Err(index)) = layout.index_for_position(event.position);
                    composer.select_to(index.min(composer.text.len()), true);
                    cx.notify();
                }
            }))
            .child(div().text_color(rgb(if empty { ui::DIM } else { ui::TEXT })).child(text))
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, cx| {
                        window.handle_input(&focus, ElementInputHandler::new(bounds, entity), cx);
                        if caret && let Some(origin) = layout.position_for_index(head) {
                            window.paint_quad(fill(Bounds::new(point(origin.x, origin.y + px(2.)), size(px(1.5), layout.line_height() - px(4.))), rgb(ui::TEXT)));
                        }
                    },
                )
                .absolute()
                .size_full(),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::inline_marks;

    #[test]
    fn code_and_bold_lose_their_signs() {
        assert_eq!(inline_marks("rode `cargo test` **agora**"), ("rode cargo test agora".to_owned(), vec![(5..15, true), (16..21, false)]));
    }

    #[test]
    fn a_sign_without_its_pair_stays() {
        assert_eq!(inline_marks("2 * 3 e `aberto"), ("2 * 3 e `aberto".to_owned(), vec![]));
        assert_eq!(inline_marks("**é** ``").1, vec![(0..2, false)]);
    }
}
