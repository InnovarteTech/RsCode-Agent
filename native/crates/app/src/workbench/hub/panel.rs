//! The panel beside the agent: what changed in the project and its files, `.env` among them, one click from the editor.

use std::path::{Path, PathBuf};

use gpui::prelude::*;
use gpui::{AnyElement, App, Context, FontWeight, div, px, rgb};
use orchestrator::Mode;
use orchestrator::git::ChangeKind;

use super::region::Region;
use super::{Hub, edit, hub, ui};

/// More rows than anyone reads in a side panel; the editor's own views have no such limit.
const MAX_CHANGES: usize = 200;

fn change_color(kind: ChangeKind) -> (u32, &'static str) {
    match kind {
        ChangeKind::Added => (0x81b88b, "A"),
        ChangeKind::Untracked => (0x73c991, "U"),
        ChangeKind::Modified => (0xe2c08d, "M"),
        ChangeKind::Renamed => (0x73c991, "R"),
        ChangeKind::Deleted => (0xc74e39, "D"),
        ChangeKind::Conflict => (0xe4676b, "!"),
    }
}

/// The rows of `folder` and of the open directories in it.
fn files(hub: &Hub, folder: &Path, depth: usize, rows: &mut Vec<AnyElement>, cx: &App) {
    let Some(entries) = hub.listings.get(folder) else { return };
    for entry in entries.iter() {
        let path = folder.join(&entry.name);
        let open = entry.directory && hub.expanded.contains(&path);
        let environment = entry.name == ".env" || entry.name.starts_with(".env.");
        let color = match () {
            _ if environment => 0xf5d97e,
            _ if entry.ignored => 0x777777,
            _ => 0xd8d8d8,
        };
        let icon = match (entry.directory, open) {
            (true, true) => "chevron-down",
            (true, false) => "chevron-right",
            _ => "file",
        };
        let (target, directory) = (path.clone(), entry.directory);
        rows.push(
            div()
                .id(("hub-file", rows.len()))
                .h(px(25.))
                .pl(px(8. + 14. * depth as f32))
                .pr(px(8.))
                .flex()
                .items_center()
                .gap(px(8.))
                .rounded(px(6.))
                .hover(|row| row.bg(ui::veil(0x0d)))
                .child(ui::glyph(icon, 14., rgb(ui::DIM), cx))
                .child(div().flex_1().min_w_0().truncate().text_color(rgb(color)).child(entry.name.clone()))
                .when(environment && entry.ignored, |row| row.child(div().text_size(px(11.)).text_color(rgb(ui::DIM)).child("fora do git")))
                .on_click(move |_, window, cx| match directory {
                    true => toggle_directory(target.clone(), cx),
                    false => super::open_file(target.clone(), None, window, cx),
                })
                .into_any_element(),
        );
        if open {
            files(hub, &path, depth + 1, rows, cx);
        }
    }
}

fn toggle_directory(path: PathBuf, cx: &mut App) {
    let opened = edit(cx, |hub| match hub.expanded.remove(&path) {
        true => false,
        false => hub.expanded.insert(path),
    });
    if opened == Some(true) {
        super::refresh_now(cx);
    }
}

fn heading(title: &'static str) -> gpui::Div {
    div().h(px(28.)).px(px(8.)).flex().items_center().child(div().flex_1().font_weight(FontWeight::SEMIBOLD).child(title))
}

pub fn panel(cx: &mut Context<Region>) -> AnyElement {
    let Some(entity) = hub(cx) else { return div().into_any_element() };
    let hub = entity.read(cx);
    let Some(project) = hub.project_in_front().and_then(|project| hub.model.project(project)) else { return div().into_any_element() };
    let changes = hub.changes.get(&project.id).filter(|changes| !changes.files.is_empty());
    let top = project.path.clone();
    let changed = changes.map(|changes| {
        let rows = changes.files.iter().take(MAX_CHANGES).enumerate().map(|(index, file)| {
            let (color, letter) = change_color(file.kind);
            let (folder, name) = file.path.rsplit_once('/').map_or(("", file.path.as_str()), |(folder, name)| (folder, name));
            let name = if name.is_empty() { folder } else { name };
            let (added, removed) = file.lines.unwrap_or_default();
            let path = top.join(&file.path);
            div()
                .id(("hub-change", index))
                .h(px(25.))
                .px(px(8.))
                .flex()
                .items_center()
                .gap(px(8.))
                .rounded(px(6.))
                .hover(|row| row.bg(ui::veil(0x0d)))
                .child(ui::glyph("file", 14., rgb(ui::DIM), cx))
                .child(div().flex_1().min_w_0().truncate().text_color(rgb(color)).when(file.kind == ChangeKind::Deleted, |name| name.line_through()).child(name.to_owned()))
                .child(ui::lines_changed(added, removed).text_size(px(11.)))
                .child(div().w(px(10.)).text_size(px(11.)).text_color(rgb(color)).child(letter))
                .on_click(move |_, window, cx| {
                    if path.is_file() {
                        super::open_file(path.clone(), None, window, cx);
                    }
                })
        });
        let more = changes.files.len().saturating_sub(MAX_CHANGES);
        div()
            .mb(px(12.))
            .child(heading("Alterações").child(ui::lines_changed(changes.added(), changes.removed()).text_size(px(12.))))
            .children(rows)
            .when(more > 0, |list| list.child(div().px(px(8.)).text_color(rgb(ui::DIM)).child(format!("e mais {more}"))))
    });
    let mut rows = Vec::new();
    files(hub, &project.path, 0, &mut rows, cx);
    div()
        .size_full()
        .flex()
        .flex_col()
        .text_size(px(13.))
        .child(
            div().id("hub-panel-list").flex_1().min_h_0().overflow_y_scroll().p(px(8.)).children(changed).child(heading("Arquivos").child(ui::chip(ui::editor_keys("P")))).children(rows),
        )
        .child(
            div().p(px(10.)).flex_none().child(
                div()
                    .id("hub-open-editor")
                    .h(px(38.))
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(9.))
                    .rounded(px(9.))
                    .bg(ui::veil(0x14))
                    .hover(|button| button.bg(ui::veil(0x20)))
                    .font_weight(FontWeight::MEDIUM)
                    .child(ui::glyph("code", 15., rgb(ui::TEXT), cx))
                    .child("Abrir no editor")
                    .child(ui::chip(ui::keys("E")))
                    .on_click(|_, window, cx| super::set_mode(Mode::Code, window, cx)),
            ),
        )
        .into_any_element()
}
