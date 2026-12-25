//! The command line that starts each CLI in a terminal, wired to the hub's server: hooks and MCP for Claude Code through
//! files of their own (`--settings`, `--mcp-config`), MCP and terminal notifications for Codex through `-c`. Nothing is
//! written to the user's configuration, and the token travels in the environment, never in the arguments.

use std::io;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::model::{Agent, AgentKind};
use crate::store::write_private;

pub const TOKEN_VARIABLE: &str = "AGENT_HUB_TOKEN";
/// The server's name in the CLIs, which prefixes its tools.
const SERVER_NAME: &str = "editor";
/// A permission waits for the user, however long they are away.
const PERMISSION_SECONDS: u32 = 24 * 60 * 60;
/// Longer than the server itself waits for an approval.
const TOOL_SECONDS: u32 = 10 * 60;

#[derive(Clone, PartialEq, Debug)]
pub struct Launch {
    pub program: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
}

/// The files Claude Code is pointed at, rewritten when the hub starts since the port changes.
pub struct ClaudeFiles {
    settings: PathBuf,
    mcp: PathBuf,
}

impl ClaudeFiles {
    pub fn write(folder: &Path, port: u16) -> io::Result<ClaudeFiles> {
        let files = ClaudeFiles { settings: folder.join("claude-settings.json"), mcp: folder.join("claude-mcp.json") };
        write_private(&files.settings, claude_settings(port).to_string().as_bytes())?;
        write_private(&files.mcp, claude_mcp(port).to_string().as_bytes())?;
        Ok(files)
    }
}

fn claude_settings(port: u16) -> Value {
    let hook = |timeout: u32| {
        json!([{ "hooks": [{
            "type": "http",
            "url": format!("http://127.0.0.1:{port}/hook"),
            "timeout": timeout,
            "headers": { "Authorization": format!("Bearer ${TOKEN_VARIABLE}") },
            "allowedEnvVars": [TOKEN_VARIABLE],
        }] }])
    };
    let events = ["UserPromptSubmit", "PreToolUse", "PostToolUse", "PostToolUseFailure", "Notification", "Stop", "StopFailure", "Interrupt", "SessionEnd"];
    let mut hooks: serde_json::Map<String, Value> = events.iter().map(|event| ((*event).to_owned(), hook(5))).collect();
    hooks.insert("PermissionRequest".to_owned(), hook(PERMISSION_SECONDS));
    // The hub asks for what needs asking itself (mcp.rs `needs_approval`); a second question would only be in the way.
    json!({ "hooks": hooks, "permissions": { "allow": [format!("mcp__{SERVER_NAME}")] } })
}

fn claude_mcp(port: u16) -> Value {
    json!({ "mcpServers": { SERVER_NAME: {
        "type": "http",
        "url": format!("http://127.0.0.1:{port}/mcp"),
        "headers": { "Authorization": format!("Bearer ${{{TOKEN_VARIABLE}}}") },
    } } })
}

/// The command for a Claude Code or Codex agent; `None` for a terminal, which is the user's shell. A new Claude Code
/// conversation gets its id here (`agent.session`), so it can be resumed in the next run.
pub fn launch(agent: &Agent, files: &ClaudeFiles, port: u16, token: &str, prompt: Option<&str>) -> Option<Launch> {
    let text = |path: &Path| path.to_string_lossy().into_owned();
    let mut args: Vec<String> = Vec::new();
    let program = match agent.kind {
        AgentKind::Terminal => return None,
        AgentKind::Claude => {
            args.extend(["--mcp-config".into(), text(&files.mcp), "--settings".into(), text(&files.settings)]);
            if let Some(session) = &agent.session {
                args.extend([if agent.resumable { "--resume" } else { "--session-id" }.into(), session.clone()]);
            }
            "claude"
        }
        AgentKind::Codex => {
            if let Some(session) = agent.session.as_ref().filter(|_| agent.resumable) {
                args.extend(["resume".into(), session.clone()]);
            }
            for setting in [
                format!("mcp_servers.{SERVER_NAME}.url=\"http://127.0.0.1:{port}/mcp\""),
                format!("mcp_servers.{SERVER_NAME}.bearer_token_env_var=\"{TOKEN_VARIABLE}\""),
                format!("mcp_servers.{SERVER_NAME}.tool_timeout_sec={TOOL_SECONDS}"),
                // The editor asks the user itself before a tool that starts, stops or types.
                format!("mcp_servers.{SERVER_NAME}.default_tools_approval_mode=\"approve\""),
                "tui.notifications=true".into(),
                "tui.notification_method=\"osc9\"".into(),
                "tui.notification_condition=\"always\"".into(),
                "tui.terminal_title=[\"spinner\",\"thread-title\"]".into(),
            ] {
                args.extend(["-c".into(), setting]);
            }
            "codex"
        }
    };
    if let Some(prompt) = prompt {
        // After `--`, a prompt that starts with a dash is still a prompt.
        args.extend(["--".into(), prompt.to_owned()]);
    }
    Some(Launch { program: program.into(), args, env: vec![(TOKEN_VARIABLE.into(), token.into())] })
}

/// A random UUID, version 4, for `--session-id`.
pub fn new_session_id() -> io::Result<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(io::Error::other)?;
    bytes[6] = bytes[6] & 0x0f | 0x40;
    bytes[8] = bytes[8] & 0x3f | 0x80;
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    Ok(format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..]))
}

/// The id of the conversation Codex began in `cwd` at or after `since`, from the first line of the files it keeps in
/// `<home>/sessions/<year>/<month>/<day>`. Codex names it only there.
pub fn codex_session(home: &Path, cwd: &Path, since: std::time::SystemTime) -> Option<String> {
    let newest = |folder: PathBuf| {
        let mut entries: Vec<PathBuf> = std::fs::read_dir(folder).ok()?.flatten().map(|entry| entry.path()).collect();
        entries.sort();
        Some(entries.into_iter().rev())
    };
    // A turn begun before midnight is in the day before.
    let days = newest(home.join("sessions"))?.take(2).filter_map(newest).flat_map(|months| months.take(2)).filter_map(newest).flat_map(|days| days.take(2));
    let files = days.filter_map(newest).flatten().take(200);
    files.filter(|path| path.metadata().and_then(|data| data.modified()).is_ok_and(|time| time >= since)).find_map(|path| {
        let mut line = String::new();
        io::BufRead::read_line(&mut io::BufReader::new(std::fs::File::open(path).ok()?), &mut line).ok()?;
        let meta: Value = serde_json::from_str(&line).ok()?;
        let payload = &meta["payload"];
        (payload["cwd"].as_str().map(Path::new) == Some(cwd)).then(|| payload["id"].as_str().map(str::to_owned)).flatten()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Hub;

    fn agent(kind: AgentKind, session: Option<&str>, resumable: bool) -> Agent {
        let mut hub = Hub::default();
        let id = hub.add_agent(None, kind).unwrap();
        Agent { session: session.map(str::to_owned), resumable, ..hub.agent(id).unwrap().1.clone() }
    }

    fn start(agent: &Agent, prompt: Option<&str>) -> Launch {
        let files = ClaudeFiles { settings: "/h/s.json".into(), mcp: "/h/m.json".into() };
        launch(agent, &files, 9, "segredo", prompt).unwrap()
    }

    #[test]
    fn claude_starts_a_named_conversation_and_resumes_it() {
        let new = start(&agent(AgentKind::Claude, Some("u"), false), Some("--ajuda"));
        assert_eq!(new.args, ["--mcp-config", "/h/m.json", "--settings", "/h/s.json", "--session-id", "u", "--", "--ajuda"]);
        assert_eq!(start(&agent(AgentKind::Claude, Some("u"), true), None).args[4..], ["--resume", "u"]);
    }

    #[test]
    fn the_token_is_never_in_the_arguments_or_the_files() {
        for kind in [AgentKind::Claude, AgentKind::Codex] {
            let launch = start(&agent(kind, None, false), None);
            assert!(!launch.args.concat().contains("segredo"));
            assert_eq!(launch.env, [(TOKEN_VARIABLE.to_owned(), "segredo".to_owned())]);
        }
        assert_eq!(claude_mcp(9)["mcpServers"]["editor"]["headers"]["Authorization"], "Bearer ${AGENT_HUB_TOKEN}");
        assert_eq!(claude_settings(9)["hooks"]["Stop"][0]["hooks"][0]["headers"]["Authorization"], "Bearer $AGENT_HUB_TOKEN");
    }

    #[test]
    fn codex_resumes_only_a_conversation_it_has() {
        assert_eq!(start(&agent(AgentKind::Codex, Some("t"), true), None).args[..2], ["resume", "t"]);
        assert_eq!(start(&agent(AgentKind::Codex, None, false), None).args[0], "-c");
    }

    #[test]
    fn session_ids_are_version_4_uuids() {
        let id = new_session_id().unwrap();
        assert_eq!((id.len(), &id[14..15]), (36, "4"));
        assert_ne!(id, new_session_id().unwrap());
    }

    #[test]
    fn codex_conversations_are_found_by_folder_and_time() {
        let home = tempfile::tempdir().unwrap();
        let day = home.path().join("sessions/2026/12/24");
        std::fs::create_dir_all(&day).unwrap();
        for (id, cwd) in [("a", "/x"), ("b", "/y")] {
            std::fs::write(day.join(format!("rollout-{id}.jsonl")), json!({ "type": "session_meta", "payload": { "id": id, "cwd": cwd } }).to_string()).unwrap();
        }
        let past = std::time::SystemTime::UNIX_EPOCH;
        assert_eq!(codex_session(home.path(), Path::new("/x"), past).as_deref(), Some("a"));
        assert_eq!(codex_session(home.path(), Path::new("/z"), past), None);
        assert_eq!(codex_session(home.path(), Path::new("/x"), std::time::SystemTime::now() + std::time::Duration::from_secs(60)), None);
    }
}
