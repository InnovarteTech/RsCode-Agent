//! The iPhone simulator beside the agent or the code. `serve-sim` streams the screen of Apple's simulator and takes the
//! touches; the hub starts it, shows its page in a webview and stops both when the panel closes, so nothing runs for a
//! panel nobody sees. The simulator itself stays on: the agent may still use it.

use std::fs::File;
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{AnyElement, App, Context, FontWeight, Task, Window, canvas, div, px, rgb};
use serde_json::Value;

use super::{edit, hub, region, ui};
use crate::webview::{self, Webview};
use crate::workbench::Workbench;

/// The npm package and the version of it this was tried with: a newer one runs only once somebody chose it.
pub const PACKAGE: &str = "serve-sim@0.1.50";
const NODE_FROM: u32 = 20;
/// The first start downloads the package and boots the simulator.
const START_LIMIT: Duration = Duration::from_secs(300);
const POLL: Duration = Duration::from_millis(250);
/// How often a server that runs is looked at, to say so when it ends.
const WATCH: Duration = Duration::from_secs(2);

pub const WIDTH: f32 = 380.;
/// The page sends every key to the iPhone: Control and Command together are the hub's own shortcuts, and go back to the
/// app when the page leaves them. Its name lies over the device's in a panel this narrow, which has its own title.
const SCRIPT: &str = r#"
for (const type of ['keydown', 'keyup']) {
  addEventListener(type, event => event.ctrlKey && event.metaKey && event.stopImmediatePropagation(), true);
}
addEventListener('DOMContentLoaded', () => {
  const style = document.createElement('style');
  style.textContent = "[aria-label='Open devices sidebar'] + * { display: none !important }";
  document.head.append(style);
});
"#;

enum State {
    Starting,
    Running(Webview),
    Failed(String),
}

pub(super) struct Simulator {
    state: State,
    /// Ends with the panel, as the task that waits for it does.
    process: Option<Process>,
    _start: Task<()>,
}

/// `npx` and what it started, a process group of its own that ends with this.
struct Process {
    child: Option<Child>,
    log: PathBuf,
}

impl Process {
    /// What it said last, once it ended.
    fn ended(&mut self) -> Option<String> {
        self.child.as_mut()?.try_wait().ok().flatten()?;
        self.child = None;
        Some(last_line(&std::fs::read_to_string(&self.log).unwrap_or_default()))
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        let Some(mut child) = self.child.take() else { return };
        #[cfg(unix)]
        // SAFETY: kill(2) takes no pointer. The child was not waited for yet, so its id still names its group.
        unsafe {
            libc::kill(-(child.id() as i32), libc::SIGTERM);
        }
        #[cfg(not(unix))]
        let _ = child.kill();
        // It can take a moment to end, which the window does not wait for.
        std::thread::spawn(move || child.wait());
    }
}

/// The last line with something in it, without the colors of a terminal.
fn last_line(log: &str) -> String {
    let line = log.lines().rev().map(str::trim).find(|line| !line.is_empty()).unwrap_or_default();
    let mut plain = String::new();
    let mut chars = line.chars();
    while let Some(char) = chars.next() {
        match char {
            '\u{1b}' => _ = chars.by_ref().find(|char| char.is_ascii_alphabetic()),
            char => plain.push(char),
        }
    }
    plain
}

/// Whether `simctl list devices -j` names an iPhone or iPad that can run.
fn has_device(list: &Value) -> bool {
    let runtimes = list["devices"].as_object().into_iter().flatten();
    runtimes.filter(|(runtime, _)| runtime.contains("iOS")).any(|(_, devices)| devices.as_array().is_some_and(|devices| devices.iter().any(|device| device["isAvailable"] != false)))
}

fn node_version(text: &str) -> Option<u32> {
    text.trim().strip_prefix('v')?.split('.').next()?.parse().ok()
}

/// A virtual Mac has no H.264 encoder: the page would show a first picture and wait for the rest forever.
fn virtual_machine() -> bool {
    cfg!(target_os = "macos") && Command::new("/usr/sbin/sysctl").args(["-n", "kern.hv_vmm_present"]).output().is_ok_and(|output| output.stdout.trim_ascii() == b"1")
}

/// Checks what the simulator needs, then starts the server. Blocks: `simctl` alone can take seconds.
fn launch(folder: &Path) -> Result<(Process, u16), String> {
    const NO_XCODE: &str = "Instale o Xcode pela App Store e abra-o uma vez, para ele baixar o simulador do iPhone.";
    let list = Command::new("xcrun").args(["simctl", "list", "devices", "available", "-j"]).stdin(Stdio::null()).output().map_err(|_| match cfg!(target_os = "macos") {
        true => NO_XCODE.to_owned(),
        false => "O simulador do iPhone só existe no macOS, com o Xcode instalado.".to_owned(),
    })?;
    if !list.status.success() {
        return Err(format!("{NO_XCODE}\n\n{}", last_line(&String::from_utf8_lossy(&list.stderr))));
    }
    if !has_device(&serde_json::from_slice(&list.stdout).unwrap_or_default()) {
        return Err("O Xcode não tem nenhum simulador de iPhone. Baixe um em Xcode → Settings → Components.".to_owned());
    }
    let node = Command::new("node").arg("--version").stdin(Stdio::null()).output().ok().and_then(|output| node_version(&String::from_utf8_lossy(&output.stdout)));
    if node.is_none_or(|version| version < NODE_FROM) {
        return Err(format!("O painel precisa do Node.js {NODE_FROM} ou mais novo. Instale e tente de novo."));
    }
    let failed = |error: std::io::Error| format!("Não deu para iniciar o serve-sim: {error}");
    // Taken and let go: serve-sim says so and ends if another program takes it in between.
    let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).and_then(|listener| listener.local_addr()).map_err(failed)?.port();
    std::fs::create_dir_all(folder).map_err(failed)?;
    let log = folder.join("simulator.log");
    let output = File::create(&log).map_err(failed)?;
    let mut command = Command::new("npx");
    command.args(["--yes", PACKAGE, "--port", &port.to_string(), "--panes", "none", "--fit"]).current_dir(folder);
    if virtual_machine() {
        command.args(["--codec", "mjpeg"]);
    }
    command.stdin(Stdio::null()).stdout(output.try_clone().map_err(failed)?).stderr(output);
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let child = command.spawn().map_err(failed)?;
    Ok((Process { child: Some(child), log }, port))
}

pub(super) fn toggle(window: &mut Window, cx: &mut App) {
    let open = hub(cx).is_some_and(|hub| hub.read(cx).simulator.is_some());
    match open {
        true => close(window, cx),
        false => show(window, cx),
    }
}

fn close(window: &mut Window, cx: &mut App) {
    edit(cx, |hub| hub.simulator = None);
    super::focus_front(window, cx);
    window.refresh();
}

/// Opens the panel, or tries again after a failure.
pub(super) fn show(window: &mut Window, cx: &mut App) {
    let Some(entity) = hub(cx) else { return };
    if entity.read(cx).simulator.as_ref().is_some_and(|simulator| !matches!(simulator.state, State::Failed(_))) {
        return;
    }
    restart(window, cx);
}

fn restart(window: &mut Window, cx: &mut App) {
    let Some(entity) = hub(cx) else { return };
    let folder = entity.read(cx).folder.clone();
    let start = window.spawn(cx, async move |cx| {
        let launched = cx.background_executor().spawn(async move { launch(&folder) }).await;
        let port = match launched {
            Ok((process, port)) => {
                let _ = cx.update(|_, cx| edit(cx, |hub| hub.simulator.as_mut().map(|simulator| simulator.process = Some(process))));
                port
            }
            Err(error) => return fail(error, cx),
        };
        let began = Instant::now();
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        let mut answers = false;
        loop {
            cx.background_executor().timer(if answers { WATCH } else { POLL }).await;
            let ended = cx.update(|_, cx| hub(cx)?.update(cx, |hub, _| hub.simulator.as_mut()?.process.as_mut()?.ended())).ok().flatten();
            if let Some(said) = ended {
                return fail(format!("O serve-sim parou.\n\n{said}"), cx);
            }
            if answers {
                continue;
            }
            if TcpStream::connect_timeout(&address, POLL).is_ok() {
                answers = true;
                let _ = cx.update(|window, cx| {
                    let page = webview::supported().then(|| Webview::page(window, cx, "hub-simulator", &format!("http://localhost:{port}/"), SCRIPT));
                    let state = page.map_or_else(|| State::Failed("Este sistema não mostra páginas dentro do app.".to_owned()), State::Running);
                    edit(cx, |hub| hub.simulator.as_mut().map(|simulator| simulator.state = state));
                    window.refresh();
                });
            } else if began.elapsed() > START_LIMIT {
                return fail("O simulador demorou demais para abrir. Tente de novo.".to_owned(), cx);
            }
        }
    });
    edit(cx, |hub| hub.simulator = Some(Simulator { state: State::Starting, process: None, _start: start }));
    window.refresh();
}

fn fail(error: String, cx: &mut gpui::AsyncWindowContext) {
    let _ = cx.update(|window, cx| {
        edit(cx, |hub| {
            if let Some(simulator) = &mut hub.simulator {
                simulator.state = State::Failed(error);
                simulator.process = None;
            }
        });
        window.refresh();
    });
}

/// What an agent is told once the panel opens: the same simulator, by command.
pub(super) fn guide() -> String {
    format!(
        "O painel do simulador está abrindo ao lado do usuário; na primeira vez pode levar alguns minutos. Instale e abra o app com xcodebuild e xcrun simctl (install booted, launch booted). \
        Para usar a tela, rode no terminal: npx -y {PACKAGE} ax --refs (lista os elementos com refs), tap @e1 --settle, type \"texto\", button home, screenshot tela.png. \
        Coordenadas de tap vão de 0 a 1. O usuário vê tudo ao vivo e pode tocar na tela também."
    )
}

fn message(text: &str) -> gpui::Div {
    div().px(px(28.)).text_center().text_size(px(13.)).text_color(rgb(ui::MUTED)).child(text.to_owned())
}

impl Workbench {
    /// The panel, `width` wide. Not a cached region: a frame that does not draw a native view hides it.
    pub(in crate::workbench) fn hub_simulator(&self, width: f32, cx: &mut Context<Self>) -> Option<AnyElement> {
        let entity = hub(cx)?;
        let hub = entity.read(cx);
        let simulator = hub.simulator.as_ref()?;
        let background = rgb(0x0a0a0a);
        let center = || div().size_full().flex().flex_col().items_center().justify_center().gap(px(14.));
        let body = match &simulator.state {
            State::Starting => center().child(ui::glyph("device-mobile", 30., rgb(ui::DIM), cx)).child(message("Abrindo o simulador…")).child(message("Na primeira vez pode levar alguns minutos.").text_size(px(12.))),
            State::Failed(error) => center()
                .child(ui::glyph("device-mobile", 30., rgb(ui::DIM), cx))
                .child(div().flex().flex_col().gap(px(8.)).children(error.split("\n\n").filter(|text| !text.is_empty()).map(message)))
                .child(ui::button("hub-simulator-again", "Tentar de Novo", true, restart)),
            State::Running(page) => {
                let element = page.element();
                let placed = element.is_none().then(|| page.view());
                let shown = element.clone();
                let place = canvas(
                    move |bounds, window, cx| {
                        if let Some(view) = &placed {
                            webview::place(view, window, bounds, cx);
                        }
                        if let Some(shown) = &shown {
                            shown.set_background(background, cx);
                        }
                    },
                    |_, _, _, _| {},
                );
                div().size_full().relative().child(place.size_full()).children(element.map(|element| div().key_context("Webview").absolute().top_0().left_0().size_full().child(element)))
            }
        };
        let header = div()
            .h(px(40.))
            .flex_none()
            .w_full()
            .pl(px(12.))
            .pr(px(6.))
            .flex()
            .items_center()
            .gap(px(8.))
            .border_b_1()
            .border_color(ui::line())
            .text_size(px(13.))
            .child(ui::glyph("device-mobile", 15., rgb(ui::MUTED), cx))
            .child(div().flex_1().font_weight(FontWeight::MEDIUM).child("Simulador"))
            .child(ui::icon_button("hub-simulator-restart", "refresh", restart, cx).tooltip(ui::tip("Reiniciar")))
            .child(ui::icon_button("hub-simulator-close", "close", close, cx).tooltip(ui::tip(format!("Fechar  {}", ui::keys("U")))));
        let content = div().size_full().flex().flex_col().child(header).child(div().flex_1().min_h_0().w_full().child(body));
        Some(div().w(px(width)).h_full().flex_none().text_color(rgb(ui::TEXT)).child(region::card(content.into_any_element(), background)).into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn only_an_available_iphone_counts() {
        let list = |runtime: &str, available: bool| json!({ "devices": { runtime: [{ "name": "x", "isAvailable": available }] } });
        assert!(has_device(&list("com.apple.CoreSimulator.SimRuntime.iOS-26-0", true)));
        assert!(!has_device(&list("com.apple.CoreSimulator.SimRuntime.iOS-26-0", false)));
        assert!(!has_device(&list("com.apple.CoreSimulator.SimRuntime.watchOS-26-0", true)));
        assert!(!has_device(&Value::Null));
    }

    #[test]
    fn the_last_line_is_plain_text() {
        assert_eq!(last_line("a\n\u{1b}[31mPort 1 is taken\u{1b}[0m\n\n"), "Port 1 is taken");
        assert_eq!(last_line(""), "");
        assert_eq!((node_version("v22.1.0\n"), node_version("")), (Some(22), None));
    }

    #[cfg(unix)]
    #[test]
    fn the_whole_group_ends_with_the_panel() {
        let mut command = Command::new("sh");
        command.args(["-c", "sleep 60 & echo $!; wait"]).stdout(Stdio::piped());
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let mut child = command.spawn().unwrap();
        let mut line = String::new();
        std::io::BufRead::read_line(&mut std::io::BufReader::new(child.stdout.take().unwrap()), &mut line).unwrap();
        let grandchild: i32 = line.trim().parse().unwrap();
        // SAFETY: signal 0 only asks whether the process is there.
        let alive = || unsafe { libc::kill(grandchild, 0) } == 0 && !std::fs::read_to_string(format!("/proc/{grandchild}/stat")).is_ok_and(|stat| stat.contains(") Z "));
        assert!(alive());
        drop(Process { child: Some(child), log: PathBuf::new() });
        let began = Instant::now();
        while alive() && began.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!alive());
    }
}
