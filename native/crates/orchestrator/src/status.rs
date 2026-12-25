//! What each agent is doing, read from the hooks Claude Code posts (https://code.claude.com/docs/en/hooks) and from
//! the title and notifications Codex sends its terminal. The hub only ever draws `Live`.

use std::hash::{Hash, Hasher};
use std::path::PathBuf;

use serde_json::Value;

/// The longest status line, in characters.
const MAX_DETAIL: usize = 140;
/// The lines of a change a permission card shows.
const MAX_DIFF_LINES: usize = 8;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Status {
    /// Open and waiting for a prompt.
    #[default]
    Idle,
    Working,
    NeedsYou,
    /// Finished a turn nobody has answered yet.
    Done,
    /// Its process ended, or it has not been started in this run.
    Stopped,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DiffLine {
    pub added: bool,
    pub text: String,
}

/// Something an agent waits for the user to answer.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Ask {
    /// The held request that Allow and Deny answer; with none, only its terminal can.
    pub request: Option<u64>,
    pub text: String,
    pub diff: Vec<DiffLine>,
    /// Which tool call it is about, as `call_key`: its end says the terminal answered.
    pub call: Option<u64>,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Live {
    pub status: Status,
    /// One line on what it is doing, did or asks.
    pub detail: String,
    /// When the status last changed, in milliseconds since the epoch.
    pub since: u64,
    pub asks: Vec<Ask>,
    pub transcript: Option<PathBuf>,
}

/// A hook post, as far as the hub cares.
#[derive(Clone, PartialEq, Debug)]
pub struct Hook {
    pub session: Option<String>,
    pub transcript: Option<PathBuf>,
    pub event: Event,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Event {
    Prompt(String),
    ToolStarted(String),
    /// A tool that is itself a question, answered in the terminal.
    Question(String),
    ToolEnded(u64),
    Permission(Ask),
    /// Claude Code says it waits on the user for something no other hook reports.
    Attention(String),
    TurnEnded(String),
    TurnFailed(String),
    Interrupted,
    SessionEnded,
    Other,
}

pub fn read_hook(body: &Value, request: u64) -> Hook {
    let text = |key: &str| body[key].as_str().unwrap_or_default();
    let tool = text("tool_name");
    let input = &body["tool_input"];
    let event = match text("hook_event_name") {
        "UserPromptSubmit" => Event::Prompt(text("prompt").to_owned()),
        "PreToolUse" => match question(tool, input) {
            Some(question) => Event::Question(question),
            None => Event::ToolStarted(describe_tool(tool, input)),
        },
        "PostToolUse" | "PostToolUseFailure" => Event::ToolEnded(call_key(tool, input)),
        // The answer to a question is a choice, which Allow does not make.
        "PermissionRequest" => match question(tool, input) {
            Some(text) => Event::Permission(Ask { request: None, text, diff: Vec::new(), call: Some(call_key(tool, input)) }),
            None => Event::Permission(Ask { request: Some(request), text: ask_tool(tool, input), diff: diff_of(input), call: Some(call_key(tool, input)) }),
        },
        "Notification" => match text("notification_type") {
            "permission_prompt" | "elicitation_dialog" | "elicitation_url_dialog" | "agent_needs_input" => Event::Attention(one_line(text("message"))),
            _ => Event::Other,
        },
        "Stop" => Event::TurnEnded(one_line(text("last_assistant_message"))),
        "StopFailure" => Event::TurnFailed(one_line(text("error"))),
        "Interrupt" => Event::Interrupted,
        "SessionEnd" => Event::SessionEnded,
        _ => Event::Other,
    };
    let owned = |key: &str| Some(text(key)).filter(|value| !value.is_empty()).map(str::to_owned);
    Hook { session: owned("session_id"), transcript: owned("transcript_path").map(PathBuf::from), event }
}

impl Live {
    fn enter(&mut self, status: Status, detail: String, now: u64) {
        if self.status != status {
            self.since = now;
        }
        self.status = status;
        self.detail = detail;
        if status != Status::NeedsYou {
            self.asks.clear();
        }
    }

    pub fn started(&mut self, now: u64) {
        self.enter(Status::Idle, String::new(), now);
    }

    pub fn stopped(&mut self, now: u64) {
        self.enter(Status::Stopped, String::new(), now);
    }

    /// Takes a hook in; false when nothing the hub draws changed.
    pub fn apply(&mut self, event: Event, now: u64) -> bool {
        let before = self.clone();
        match event {
            Event::Prompt(prompt) => self.enter(Status::Working, one_line(&prompt), now),
            Event::Question(text) => {
                self.enter(Status::NeedsYou, text.clone(), now);
                self.asks = vec![Ask { request: None, text, diff: Vec::new(), call: None }];
            }
            // The permission this tool waited for was given in the terminal: Claude Code reports only the tool's end.
            Event::ToolEnded(call) if self.asks.iter().any(|ask| ask.call == Some(call)) => {
                self.asks.retain(|ask| ask.call != Some(call));
                self.settle(now);
            }
            // Another tool of the same turn can run while a permission is open.
            Event::ToolStarted(_) | Event::ToolEnded(_) if self.asks.iter().any(|ask| ask.request.is_some()) => {}
            Event::ToolStarted(detail) => self.enter(Status::Working, detail, now),
            Event::ToolEnded(_) => {
                let detail = std::mem::take(&mut self.detail);
                self.enter(Status::Working, detail, now);
            }
            Event::Permission(ask) => {
                // PreToolUse of a question already holds it.
                self.asks.retain(|other| other.request.is_some());
                self.enter(Status::NeedsYou, ask.text.clone(), now);
                self.asks.push(ask);
            }
            Event::Attention(text) => {
                if self.asks.is_empty() {
                    self.enter(Status::NeedsYou, text.clone(), now);
                    self.asks.push(Ask { request: None, text, diff: Vec::new(), call: None });
                }
            }
            Event::TurnEnded(detail) => self.enter(Status::Done, detail, now),
            Event::TurnFailed(error) => {
                let text = if error.is_empty() { "Parou por um erro".to_owned() } else { format!("Parou por um erro: {error}") };
                self.enter(Status::NeedsYou, text.clone(), now);
                self.asks = vec![Ask { request: None, text, diff: Vec::new(), call: None }];
            }
            Event::Interrupted => self.enter(Status::Idle, "Interrompido".to_owned(), now),
            Event::SessionEnded => self.enter(Status::Idle, String::new(), now),
            Event::Other => {}
        }
        *self != before
    }

    /// A held permission was answered, here or in the terminal.
    pub fn answered(&mut self, request: u64, now: u64) {
        let before = self.asks.len();
        self.asks.retain(|ask| ask.request != Some(request));
        if self.asks.len() == before {
            return;
        }
        self.settle(now);
    }

    /// After an answer: on to the next open question, or back to work.
    fn settle(&mut self, now: u64) {
        match self.asks.last() {
            Some(ask) => self.detail = ask.text.clone(),
            None => self.enter(Status::Working, String::new(), now),
        }
    }

    /// Codex's terminal title: it starts with a spinner while a turn runs.
    pub fn codex_title(&mut self, title: &str, now: u64) -> bool {
        let spinning = title.chars().next().is_some_and(|c| ('\u{2800}'..='\u{28ff}').contains(&c));
        match (spinning, self.status) {
            (true, Status::Idle | Status::Done) => {
                self.enter(Status::Working, String::new(), now);
                true
            }
            // A turn the user stopped ends without a notification; the one of a turn that ended says so by itself.
            (false, Status::Working) => {
                self.enter(Status::Idle, String::new(), now);
                true
            }
            _ => false,
        }
    }

    /// A notification Codex sent its terminal: a question, or the end of a turn.
    pub fn codex_notification(&mut self, message: &str, now: u64) -> bool {
        let text = one_line(message);
        let asks = ["approval requested", "codex wants to", "question", "input requested"].iter().any(|start| text.to_lowercase().starts_with(start));
        match asks {
            true => {
                let asked = |start: &str| text.get(..start.len()).filter(|begin| begin.eq_ignore_ascii_case(start)).map(|_| text[start.len()..].trim());
                let text = match (asked("Approval requested:"), asked("Codex wants to edit")) {
                    (Some(command), _) => format!("Quer rodar: {command}"),
                    (_, Some(file)) => format!("Quer editar {file}"),
                    _ => text,
                };
                self.apply(Event::Attention(text), now)
            }
            false => self.apply(Event::TurnEnded(text), now),
        }
    }

    /// The user typed an answer in the terminal of an agent that has no hook to say so.
    pub fn codex_answered(&mut self, now: u64) -> bool {
        let waiting = self.status == Status::NeedsYou;
        if waiting {
            self.enter(Status::Working, String::new(), now);
        }
        waiting
    }
}

/// The first line that says something, cut to `MAX_DETAIL`, without Markdown's marks.
pub fn one_line(text: &str) -> String {
    let line = text.lines().map(|line| line.trim_start_matches(['#', '>', '-', '*', ' ']).trim()).find(|line| !line.is_empty()).unwrap_or_default();
    let plain: String = line.chars().filter(|c| !c.is_control() && *c != '`').collect::<String>().replace("**", "");
    match plain.char_indices().nth(MAX_DETAIL) {
        Some((end, _)) => format!("{}…", plain[..end].trim_end()),
        None => plain,
    }
}

/// A tool call by what it is given: a permission request carries no id of the call it is about.
fn call_key(tool: &str, input: &Value) -> u64 {
    let mut hasher = std::hash::DefaultHasher::new();
    tool.hash(&mut hasher);
    input.to_string().hash(&mut hasher);
    hasher.finish()
}

fn question(tool: &str, input: &Value) -> Option<String> {
    match tool {
        "AskUserQuestion" => Some(one_line(input["questions"][0]["question"].as_str().unwrap_or("Tem uma pergunta para você"))),
        "ExitPlanMode" => Some("O plano está pronto para você aprovar".to_owned()),
        _ => None,
    }
}

fn file_name(input: &Value) -> String {
    let path = input["file_path"].as_str().or(input["notebook_path"].as_str()).or(input["path"].as_str()).unwrap_or_default();
    path.rsplit(['/', '\\']).next().unwrap_or_default().to_owned()
}

fn describe_tool(tool: &str, input: &Value) -> String {
    let text = |key: &str| input[key].as_str().unwrap_or_default();
    let line = match tool {
        "Bash" => format!("Rodando {}", text("command")),
        "Edit" | "MultiEdit" | "NotebookEdit" => format!("Editando {}", file_name(input)),
        "Write" => format!("Escrevendo {}", file_name(input)),
        "Read" => format!("Lendo {}", file_name(input)),
        "Grep" | "Glob" => format!("Buscando {}", text("pattern")),
        "WebSearch" => format!("Pesquisando {}", text("query")),
        "WebFetch" => format!("Abrindo {}", text("url")),
        "Task" | "Agent" => format!("Subagente: {}", text("description")),
        _ => match tool.strip_prefix("mcp__").and_then(|name| name.split_once("__")) {
            Some((server, name)) => format!("{server}: {name}"),
            None => tool.to_owned(),
        },
    };
    one_line(&line)
}

fn ask_tool(tool: &str, input: &Value) -> String {
    let text = |key: &str| input[key].as_str().unwrap_or_default();
    let line = match tool {
        "Bash" => format!("Quer rodar: {}", text("command")),
        "Edit" | "MultiEdit" | "NotebookEdit" => format!("Quer editar {}", file_name(input)),
        "Write" => format!("Quer escrever {}", file_name(input)),
        "Read" => format!("Quer ler {}", file_name(input)),
        "WebFetch" => format!("Quer abrir {}", text("url")),
        _ => match tool.strip_prefix("mcp__").and_then(|name| name.split_once("__")) {
            Some((server, name)) => format!("Quer usar {name} de {server}"),
            None => format!("Quer usar {tool}"),
        },
    };
    one_line(&line)
}

/// The lines an edit takes out and puts in, without the ones both sides share at its ends.
fn diff_of(input: &Value) -> Vec<DiffLine> {
    let text = |key: &str| input[key].as_str().unwrap_or_default();
    let old: Vec<&str> = text("old_string").lines().collect();
    let new: Vec<&str> = text("new_string").lines().collect();
    let start = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let end = old[start..].iter().rev().zip(new[start..].iter().rev()).take_while(|(a, b)| a == b).count();
    let removed = old[start..old.len() - end].iter().map(|text| DiffLine { added: false, text: (*text).to_owned() });
    let added = new[start..new.len() - end].iter().map(|text| DiffLine { added: true, text: (*text).to_owned() });
    // Half for each side, so a long removal does not hide what replaces it.
    let half = MAX_DIFF_LINES / 2;
    removed.take(half).chain(added.take(half)).collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn post(live: &mut Live, body: Value, now: u64) -> bool {
        live.apply(read_hook(&body, now).event, now)
    }

    #[test]
    fn a_turn_goes_from_working_to_done() {
        let mut live = Live::default();
        post(&mut live, json!({ "hook_event_name": "UserPromptSubmit", "prompt": "arruma" }), 1);
        assert_eq!((live.status, live.since), (Status::Working, 1));
        post(&mut live, json!({ "hook_event_name": "PreToolUse", "tool_name": "Edit", "tool_input": { "file_path": "/a/rota.ts" } }), 2);
        assert_eq!((live.detail.as_str(), live.since), ("Editando rota.ts", 1));
        assert!(!post(&mut live, json!({ "hook_event_name": "PostToolUse", "tool_name": "Edit" }), 3));
        post(&mut live, json!({ "hook_event_name": "Stop", "last_assistant_message": "\n## **Pronto**: `a`\nresto" }), 4);
        assert_eq!((live.status, live.detail.as_str(), live.since), (Status::Done, "Pronto: a", 4));
    }

    #[test]
    fn a_permission_stays_until_it_is_answered() {
        let mut live = Live::default();
        post(&mut live, json!({ "hook_event_name": "PermissionRequest", "tool_name": "Bash", "tool_input": { "command": "npm run migrate" } }), 7);
        post(&mut live, json!({ "hook_event_name": "PreToolUse", "tool_name": "Read", "tool_input": {} }), 8);
        post(&mut live, json!({ "hook_event_name": "Notification", "notification_type": "permission_prompt", "message": "Claude needs" }), 9);
        assert_eq!((live.status, live.asks.len(), live.detail.as_str()), (Status::NeedsYou, 1, "Quer rodar: npm run migrate"));
        live.answered(99, 10);
        assert_eq!(live.status, Status::NeedsYou);
        live.answered(7, 10);
        assert_eq!((live.status, live.asks.len()), (Status::Working, 0));
    }

    #[test]
    fn a_permission_given_in_the_terminal_ends_with_its_tool() {
        let mut live = Live::default();
        let call = |event: &str, command: &str| json!({ "hook_event_name": event, "tool_name": "Bash", "tool_input": { "command": command } });
        post(&mut live, call("PermissionRequest", "a"), 1);
        post(&mut live, call("PostToolUse", "b"), 2);
        assert_eq!(live.status, Status::NeedsYou);
        post(&mut live, call("PostToolUse", "a"), 3);
        assert_eq!((live.status, live.asks.len()), (Status::Working, 0));
    }

    #[test]
    fn two_permissions_are_answered_one_by_one() {
        let mut live = Live::default();
        for (id, command) in [(1, "a"), (2, "b")] {
            post(&mut live, json!({ "hook_event_name": "PermissionRequest", "tool_name": "Bash", "tool_input": { "command": command } }), id);
        }
        live.answered(2, 3);
        assert_eq!((live.status, live.detail.as_str()), (Status::NeedsYou, "Quer rodar: a"));
    }

    #[test]
    fn a_question_has_no_allow() {
        let mut live = Live::default();
        let input = json!({ "questions": [{ "question": "Qual banco?" }] });
        post(&mut live, json!({ "hook_event_name": "PreToolUse", "tool_name": "AskUserQuestion", "tool_input": input }), 1);
        post(&mut live, json!({ "hook_event_name": "PermissionRequest", "tool_name": "AskUserQuestion", "tool_input": input }), 2);
        assert_eq!((live.asks.len(), live.asks[0].request, live.asks[0].text.as_str()), (1, None, "Qual banco?"));
        post(&mut live, json!({ "hook_event_name": "PostToolUse", "tool_name": "AskUserQuestion" }), 3);
        assert_eq!(live.status, Status::Working);
    }

    #[test]
    fn an_idle_notification_is_not_a_question() {
        let mut live = Live::default();
        assert!(!post(&mut live, json!({ "hook_event_name": "Notification", "notification_type": "idle_prompt", "message": "waiting" }), 1));
    }

    #[test]
    fn an_edit_shows_only_the_lines_it_changes() {
        let diff = diff_of(&json!({ "old_string": "a\nb\nc", "new_string": "a\nB\nB2\nc" }));
        let shown: Vec<(bool, &str)> = diff.iter().map(|line| (line.added, line.text.as_str())).collect();
        assert_eq!(shown, [(false, "b"), (true, "B"), (true, "B2")]);
        assert_eq!(diff_of(&json!({ "old_string": "x", "new_string": "x\nx" })).len(), 1);
    }

    #[test]
    fn codex_works_while_its_title_spins() {
        let mut live = Live::default();
        assert!(!live.codex_title("api", 1));
        assert!(live.codex_title("⠋ api", 2));
        assert_eq!(live.status, Status::Working);
        live.codex_notification("Approval requested: npm test", 3);
        assert_eq!((live.status, live.detail.as_str()), (Status::NeedsYou, "Quer rodar: npm test"));
        assert!(!live.codex_title("⠙ api", 4));
        assert!(live.codex_answered(5));
        live.codex_notification("Terminei a rota", 6);
        assert_eq!((live.status, live.detail.as_str()), (Status::Done, "Terminei a rota"));
        assert!(!live.codex_title("api", 7));
        live.codex_title("⠋ api", 8);
        assert!(live.codex_title("api", 9));
        assert_eq!(live.status, Status::Idle);
    }

    #[test]
    fn a_status_line_is_cut_on_characters() {
        assert_eq!(one_line(&"é".repeat(500)).chars().count(), MAX_DETAIL + 1);
    }
}
