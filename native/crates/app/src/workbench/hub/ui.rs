//! The hub's colors and the small pieces its regions share.

use gpui::prelude::*;
use gpui::{AnyElement, AnyView, App, BoxShadow, Context, Div, FontWeight, Rgba, SharedString, Stateful, Svg, Transformation, Window, div, percentage, px, rgb, rgba, svg};
use orchestrator::{AgentKind, Project, Status};

use crate::AppState;

/// The hub is one dark surface around the editor's own theme, whose terminal background its card takes. Light is what it
/// says things with: the accent for what is in front or works, orange for what waits for the user, green for what ended.
pub const FRAME: u32 = 0x0c0f16;
pub const TEXT: u32 = 0xecf1fa;
pub const MUTED: u32 = 0xaab4c6;
pub const DIM: u32 = 0x8591a8;
/// The dark of what stands on the main card, of the same under the pointer, and of a well in it.
pub const CARD: u32 = 0x0e121b;
pub const RAISED: u32 = 0x161c29;
pub const WELL: u32 = 0x06080c;
pub const ACCENT: u32 = 0x5ad7ff;
/// What is written on the accent.
pub const ON_ACCENT: u32 = 0x04141c;
/// The light of lines and quiet marks.
pub const HAZE: u32 = 0xc4d8ff;
pub const ORANGE: u32 = 0xff9a4d;
pub const GREEN: u32 = 0x3ee0a1;
pub const RED: u32 = 0xff7a85;
/// What a question of an agent stands on.
pub const ASKING: u32 = 0x1b130d;
pub const CLAUDE: u32 = 0xd97757;
const TILES: [u32; orchestrator::model::TILE_COLORS as usize] = [0x8ec5ff, 0xffb4a2, 0xa7e8bd, 0xd7b8ff, 0xf5d97e, 0xffadd2, 0x9be7e0, 0xc9d1d9];

/// The haze over what is below, in 256ths.
pub fn veil(alpha: u32) -> Rgba {
    rgba(HAZE << 8 | alpha)
}

/// `color`, as much of it as `light` says.
pub fn tint(color: u32, light: f32) -> Rgba {
    Rgba { a: light, ..rgb(color) }
}

/// The light `color` throws around what it is on.
pub fn glow(color: u32, reach: f32, light: f32) -> Vec<BoxShadow> {
    vec![BoxShadow::new(px(0.), px(0.), tint(color, light).into()).blur_radius(px(reach))]
}

pub fn line() -> Rgba {
    veil(0x18)
}

pub fn glyph(name: &str, size: f32, color: impl Into<gpui::Hsla>, cx: &App) -> Svg {
    let path = crate::codicons::svg_path(&cx.global::<AppState>().app_root, name);
    svg().external_path(path.to_string_lossy().into_owned()).size(px(size)).flex_none().text_color(color)
}

pub fn tile_color(project: &Project) -> u32 {
    TILES[usize::from(project.color) % TILES.len()]
}

/// The square with a project's two letters, lit in the project's color.
pub fn tile(project: &Project, size: f32) -> Div {
    let color = tile_color(project);
    div()
        .size(px(size))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px((size * 0.25).round()))
        .bg(tint(color, 0.13))
        .border_1()
        .border_color(tint(color, 0.45))
        .text_color(rgb(color))
        .text_size(px((size * 0.4).round()))
        .font_weight(FontWeight::BOLD)
        .child(project.initials())
}

/// What an agent is doing, as a 14px mark. `spin` turns the one that works.
pub fn state_mark(status: Status, spin: u8, cx: &App) -> AnyElement {
    let ring = |color: Rgba| div().size(px(11.)).flex_none().rounded_full().border(px(1.5)).border_color(color);
    let mark = match status {
        Status::Working => glyph("loading", 14., rgb(ACCENT), cx).with_transformation(Transformation::rotate(percentage(f32::from(spin % 8) / 8.))).into_any_element(),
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
        div().px(px(8.)).py(px(4.)).rounded(px(6.)).bg(rgb(RAISED)).border_1().border_color(line()).text_size(px(12.)).text_color(rgb(TEXT)).child(self.0.clone())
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

/// A button with a label; the main one is lit.
pub fn button(id: impl Into<gpui::ElementId>, label: impl Into<SharedString>, main: bool, action: impl Fn(&mut Window, &mut App) + 'static) -> Stateful<Div> {
    let button = div().id(id).flex_none().h(px(28.)).px(px(12.)).flex().items_center().gap(px(6.)).rounded(px(7.)).text_size(px(13.)).font_weight(FontWeight::MEDIUM);
    let button = match main {
        true => button.bg(rgb(ACCENT)).text_color(rgb(ON_ACCENT)).shadow(glow(ACCENT, 18., 0.28)).hover(|button| button.bg(rgb(0x8ee5ff))),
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
