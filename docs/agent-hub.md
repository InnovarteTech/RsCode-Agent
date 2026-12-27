# The agent hub

The hub is this fork's own feature: upstream has no counterpart. The first window of the app organizes projects in folders, runs Claude Code, Codex and plain terminals inside them, and opens the whole editor on a project with one key.

## Where things are

- `native/crates/orchestrator`: everything that needs no window. The model and its file (`orchestrator/src/model.rs`, `orchestrator/src/store.rs`), the state of an agent (`orchestrator/src/status.rs::Live`), the loopback server (`orchestrator/src/server.rs::Server`), the MCP tools (`orchestrator/src/mcp.rs::ToolCall`), the command line of each agent (`orchestrator/src/launch.rs::launch`), Git and file lists, and the reader of Claude Code's transcripts. Its tests run without the app.
- `app/src/workbench/hub.rs`: the hub's state (`app/src/workbench/hub.rs::Hub`) and every action on it. `app/src/workbench/hub/`: the views and the commands.
- `extensions/builtin/agent-hub`: the theme, the default settings and the keybindings. A keybinding or a color changes there, not in Rust.

## Folders and projects

A folder is a name in the sidebar and nothing else: it nests to any depth and says nothing about the disk. A project is one directory anywhere on the disk, in one folder or at the top. An agent belongs to one project, or to none ("Avulsos"). Moving or removing any of them never touches a file on the disk. The tree is saved in `User/agent-hub/hub.json` inside the user data folder, 400 ms after the last change, through a temporary file and a rename.

## One window, many workbenches

- The home workbench (`app/src/workbench/hub.rs::Role`, `Home`) owns every agent's terminal, for as long as the window lives. A terminal is always a real pty, so the agent's own interface works as it does in any terminal.
- A project's workbench (`Project`) is a full editor on the project's directory with its own extension host. It is built the first time the project shows its code, and then kept: `app/src/workbench/hub.rs::set_mode` swaps the window's root with `Window::set_root`, a change of the port to GPUI.
- A workbench out of sight is still open. A loop over `cx.windows()` misses it: call `app/src/workbench/hub.rs::update_parked` too when every workbench has to hear of a change. Closing the window or quitting asks each of them about unsaved files (`app/src/workbench/lifecycle.rs`, `veto_shutdown`).

## Drawing

Each part of the hub is a cached view of its own (`app/src/workbench/hub/region.rs`), so an agent's output draws its terminal and not the sidebar. `app/src/workbench/hub.rs::edit` is the one way to change the hub: it notifies the views and saves. Git and directory lists are read on a background thread, for the project in front only, and only while the window is active.

The board's flow (`app/src/workbench/hub/flow.rs`) is one canvas for the wires and the light on them, with the projects and the agents as elements over it. It moves 30 times a second and draws the board's region alone, only while the board is in front and the window is active (`app/src/workbench/hub.rs`, `animate`), and it stands still when the system or `workbench.reduceMotion` asks for less motion. What does not fit gives way by what it does least (`fit`); a window too small for it shows the list of agents.

Colors are in `app/src/workbench/hub/ui.rs` and, for the editor, in the theme of `extensions/builtin/agent-hub`: the two share their backgrounds and the accent, so change both.

## How the state of an agent is known

- Claude Code: HTTP hooks, given on the command line with `--settings`. The user's own settings files are never written. A `PermissionRequest` hook stays open until the user answers in the hub or in the terminal, whichever comes first.
- Codex: its terminal title (a spinner while it works) and its terminal notifications, both turned on with `-c` on the command line. An approval of Codex is answered in its terminal.
- A plain terminal has no state.

A finished Claude Code or Codex keeps its session id, and opening it again resumes the conversation.

## Saved terminals

A saved terminal is a name and a command, kept by a project or by the hub for all of them (`orchestrator/src/model.rs::Saved`). The `+` menus and `hub.savedTerminals` open one as a plain terminal. A terminal that had a command and comes back after a restart gets it typed without Enter, since it may be one not to repeat.

## The iPhone simulator

`app/src/workbench/hub/simulator.rs` starts [serve-sim](https://github.com/EvanBacon/serve-sim) with `npx`, at the version `PACKAGE` pins, on a loopback port, and shows its page in a webview (`app/src/webview.rs::Webview::page`). serve-sim boots a simulator when none is on, streams the screen as H.264 and takes the touches through Apple's private frameworks, so an Xcode update can break it until a newer version is pinned. A virtual Mac has no H.264 encoder and gets MJPEG (`virtual_machine`). `macos-simulator.yml` opens the panel of a built app on a real simulator and keeps the screenshots: run it before changing the version.

The panel closing drops `Simulator`, which ends the server's process group and the page; the simulator stays on for the agent. The page sends every key to the iPhone but Control and Command together, which its `SCRIPT` leaves to the hub's shortcuts. The panel is drawn by the workbench and is not a cached region, because a native view hides in a frame that does not draw it. The MCP tool `open_simulator` opens it and tells the agent the commands that tap, type and take screenshots of the same device.

## The MCP server

Every agent the hub starts is connected to the MCP server named `editor`, on the same loopback server as the hooks. Arranging folders and projects, listing them and opening a file run at once. Starting, stopping, reading or writing to another agent, opening a terminal and removing a project ask the user first (`orchestrator/src/mcp.rs`, `needs_approval`).

The server listens on 127.0.0.1 only. Each agent has a token of its own, passed in the `AGENT_HUB_TOKEN` variable and never on the command line, and every request without a known token is refused. The token dies with the agent.

## Traps

- A hub key has to pass the terminal: a command that starts with `hub.` skips the shell (`app/src/workbench/terminal_view.rs`, `skips_shell`).
- An action that swaps the window's root cannot run inside an update of the workbench it replaces: use `app/src/workbench/hub.rs::run_later`.
- macOS hands typed letters over through the input method and not as keys (`app/src/workbench/terminal_view/ime.rs`, `focused`), so typing can break there while paste, delete and every Linux test work. `macos-typing.yml` types into a built app: run it after a change to focus or to where a terminal shows.
- Text of the hub is in Portuguese in the source. It has no language pack entries.
