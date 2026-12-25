//! The hub's colors and the small pieces its regions share.

use gpui::prelude::*;
use gpui::{AnyElement, AnyView, App, Context, Div, FontWeight, Rgba, SharedString, Stateful, Svg, Transformation, Window, div, percentage, px, rgb, rgba, svg};
use orchestrator::{AgentKind, Project, Status};

use crate::AppState;

/// The hub is one dark surface around the editor's own theme, whose terminal background its card takes.
pub const FRAME: u32 = 0x1f1f1f;
pub const TEXT: u32 = 0xf0f0f0;
pub const MUTED: u32 = 0xb0b0b0;
pub const DIM: u32 = 0x9a9a9a;
pub const CARD: u32 = 0x141414;
pub const YELLOW: u32 = 0xeab308;
pub const ORANGE: u32 = 0xfb923c;
pub const GREEN: u32 = 0x34d399;
pub const RED: u32 = 0xf87171;
pub const BLUE: u32 = 0x6cb0ff;
pub const CLAUDE: u32 = 0xd97757;
const TILES: [u32; orchestrator::model::TILE_COLORS as usize] = [0x8ec5ff, 0xffb4a2, 0xa7e8bd, 0xd7b8ff, 0xf5d97e, 0xffadd2, 0x9be7e0, 0xc9d1d9];

/// White over what is below, in 256ths.
pub fn veil(alpha: u32) -> Rgba {
    rgba(0xffffff00 | alpha)
}

pub fn line() -> Rgba {
    veil(0x18)
}

pub fn glyph(name: &str, size: f32, color: impl Into<gpui::Hsla>, cx: &App) -> Svg {
    let path = crate::codicons::svg_path(&cx.global::<AppState>().app_root, name);
    svg().external_path(path.to_string_lossy().into_owned()).size(px(size)).flex_none().text_color(color)
}

/// The square with a project's two letters.
pub fn tile(project: &Project, size: f32) -> Div {
    let color = TILES[usize::from(project.color) % TILES.len()];
    div()
        .size(px(size))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px((size * 0.25).round()))
        .bg(rgb(color))
        .text_color(rgb(0x111111))
        .text_size(px((size * 0.42).round()))
        .font_weight(FontWeight::BOLD)
        .child(project.initials())
}

/// What an agent is doing, as a 14px mark. `spin` turns the one that works.
pub fn state_mark(status: Status, spin: u8, cx: &App) -> AnyElement {
    let ring = |color: Rgba| div().size(px(11.)).flex_none().rounded_full().border(px(1.5)).border_color(color);
    let mark = match status {
        Status::Working => glyph("loading", 14., rgb(YELLOW), cx).with_transformation(Transformation::rotate(percentage(f32::from(spin % 8) / 8.))).into_any_element(),
        Status::NeedsYou => div()
            .size(px(13.))
            .flex_none()
            .rounded_full()
            .bg(rgb(ORANGE))
            .text_color(rgb(FRAME))
            .text_size(px(10.))
            .line_height(px(13.))
            .font_weight(FontWeight::BLACK)
            .flex()
            .justify_center()
            .child("!")
            .into_any_element(),
        Status::Done => glyph("pass", 14., rgb(GREEN), cx).into_any_element(),
        Status::Idle => ring(veil(0x60)).into_any_element(),
        Status::Stopped => glyph("debug-stop", 12., veil(0x60), cx).into_any_element(),
    };
    div().size(px(16.)).flex_none().flex().items_center().justify_center().child(mark).into_any_element()
}

pub fn logo(kind: AgentKind, size: f32, cx: &App) -> Svg {
    match kind {
        AgentKind::Claude => glyph("claude", size, rgb(CLAUDE), cx),
        AgentKind::Codex => glyph("openai", size, rgb(TEXT), cx),
        AgentKind::Terminal => glyph("terminal", size, rgb(MUTED), cx),
    }
}

/// A shortcut of the hub, as its keys are written on this system.
pub fn keys(key: &str) -> String {
    match cfg!(target_os = "macos") {
        true => format!("⌃⌘{key}"),
        false => format!("Ctrl+Alt+{key}"),
    }
}

/// A shortcut of the editor: Cmd on macOS, Ctrl elsewhere.
pub fn editor_keys(key: &str) -> String {
    match cfg!(target_os = "macos") {
        true => format!("⌘{key}"),
        false => format!("Ctrl+{key}"),
    }
}

pub fn chip(text: impl Into<SharedString>) -> Div {
    div().flex_none().px(px(6.)).h(px(18.)).flex().items_center().rounded(px(5.)).bg(veil(0x12)).text_size(px(11.)).text_color(rgb(MUTED)).child(text.into())
}

struct Tip(SharedString);

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().px(px(8.)).py(px(4.)).rounded(px(6.)).bg(rgb(0x2a2a2a)).border_1().border_color(line()).text_size(px(12.)).text_color(rgb(TEXT)).child(self.0.clone())
    }
}

/// What a control without a label is, for `tooltip`: its name, and its shortcut when it has one.
pub fn tip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView {
    let text = text.into();
    move |_, cx| cx.new(|_| Tip(text.clone())).into()
}

/// A button of one icon.
pub fn icon_button(id: impl Into<gpui::ElementId>, icon: &str, action: impl Fn(&mut Window, &mut App) + 'static, cx: &App) -> Stateful<Div> {
    div()
        .id(id)
        .size(px(24.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .hover(|button| button.bg(veil(0x16)))
        .child(glyph(icon, 16., rgb(MUTED), cx))
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            action(window, cx);
        })
}

/// A button with a label; the main one is white.
pub fn button(id: impl Into<gpui::ElementId>, label: impl Into<SharedString>, main: bool, action: impl Fn(&mut Window, &mut App) + 'static) -> Stateful<Div> {
    let button = div().id(id).flex_none().h(px(28.)).px(px(12.)).flex().items_center().gap(px(6.)).rounded(px(7.)).text_size(px(13.)).font_weight(FontWeight::MEDIUM);
    let button = match main {
        true => button.bg(rgb(0xededed)).text_color(rgb(0x111111)).hover(|button| button.bg(rgb(0xffffff))),
        false => button.bg(veil(0x16)).text_color(rgb(TEXT)).hover(|button| button.bg(veil(0x24))),
    };
    button.child(label.into()).on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation()).on_click(move |_, window, cx| {
        cx.stop_propagation();
        action(window, cx);
    })
}

/// "+48 −2", without the side that is zero.
pub fn lines_changed(added: u32, removed: u32) -> Div {
    div()
        .flex()
        .flex_none()
        .gap(px(5.))
        .when(added > 0, |row| row.child(div().text_color(rgb(GREEN)).child(format!("+{added}"))))
        .when(removed > 0, |row| row.child(div().text_color(rgb(RED)).child(format!("−{removed}"))))
}

/// The lines a permission would change.
pub fn diff(lines: &[orchestrator::status::DiffLine]) -> Div {
    let font = if cfg!(target_os = "macos") { "Menlo" } else if cfg!(windows) { "Consolas" } else { "monospace" };
    div().flex().flex_col().font_family(font).text_size(px(12.)).line_height(px(18.)).children(lines.iter().map(|line| {
        let (sign, color) = if line.added { ("+", GREEN) } else { ("-", RED) };
        div().text_color(rgb(color)).truncate().child(format!("{sign} {}", line.text))
    }))
}

/// "agora", "há 4 min", "há 2 h", "há 3 d".
pub fn ago(since: u64, now: u64) -> String {
    match now.saturating_sub(since) {
        0..60 => "agora".to_owned(),
        seconds @ 60..3600 => format!("há {} min", seconds / 60),
        seconds @ 3600..86400 => format!("há {} h", seconds / 3600),
        seconds => format!("há {} d", seconds / 86400),
    }
}

/// `path` with the user's home as `~`.
pub fn short_path(path: &std::path::Path) -> String {
    match crate::home_dir().and_then(|home| path.strip_prefix(&home).map(|rest| rest.to_owned()).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Some(rest) => format!("~{}{}", std::path::MAIN_SEPARATOR, rest.display()),
        None => path.display().to_string(),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_time_reads_in_its_largest_unit() {
        let ago = |seconds: u64| super::ago(1_000_000 - seconds, 1_000_000);
        assert_eq!([ago(5), ago(60), ago(3599), ago(7200), ago(200_000)], ["agora", "há 1 min", "há 59 min", "há 2 h", "há 2 d"]);
    }
}
