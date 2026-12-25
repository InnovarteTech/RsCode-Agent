//! The loopback server the agents talk to: `/hook` takes Claude Code's hooks and `/mcp` the tool calls. Every agent has
//! its own token, so a post is known by who sent it, and nothing without one gets in. What arrives goes to the
//! editor's thread through one callback; a permission and a tool call hold their connection until it answers.

use std::collections::HashMap;
use std::io;
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::http::{self, Request};
use crate::mcp::{self, ToolCall};
use crate::model::AgentId;
use crate::status::{Event, Hook, read_hook};

/// Agents run many tools at once; past this many open connections new ones are turned away.
const MAX_CONNECTIONS: usize = 256;
/// How long a tool call waits for the user before the agent is told nobody answered.
const APPROVAL_LIMIT: Duration = Duration::from_secs(9 * 60);
/// How often a held connection is checked for the agent having gone.
const HOLD_STEP: Duration = Duration::from_millis(200);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Answer {
    Allow,
    Deny,
}

pub enum Inbound {
    /// A hook, with the way to answer it when it asks a permission.
    Hook { agent: AgentId, hook: Hook, answer: Option<(u64, Sender<Answer>)> },
    /// A held permission or tool call the agent no longer waits for.
    Withdrawn { agent: AgentId, request: u64 },
    Tool { agent: AgentId, request: u64, call: ToolCall, reply: Sender<Result<String, String>> },
}

type Deliver = Arc<dyn Fn(Inbound) + Send + Sync>;

pub struct Server {
    port: u16,
    tokens: Arc<Mutex<HashMap<String, AgentId>>>,
}

struct Connection {
    tokens: Arc<Mutex<HashMap<String, AgentId>>>,
    requests: Arc<AtomicU64>,
    home: Option<PathBuf>,
    deliver: Deliver,
}

impl Server {
    /// Listens on a free loopback port. `deliver` is called from the server's threads.
    pub fn start(home: Option<PathBuf>, deliver: impl Fn(Inbound) + Send + Sync + 'static) -> io::Result<Server> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let port = listener.local_addr()?.port();
        let tokens = Arc::new(Mutex::new(HashMap::new()));
        let connection = Arc::new(Connection { tokens: tokens.clone(), requests: Arc::new(AtomicU64::new(1)), home, deliver: Arc::new(deliver) });
        let open = Arc::new(AtomicUsize::new(0));
        std::thread::Builder::new().name("agent-server".into()).spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else {
                    // Out of file descriptors: accepting again at once would spin.
                    std::thread::sleep(Duration::from_millis(50));
                    continue;
                };
                if open.fetch_add(1, Ordering::Relaxed) >= MAX_CONNECTIONS {
                    open.fetch_sub(1, Ordering::Relaxed);
                    _ = http::respond(&stream, 503, b"");
                    continue;
                }
                let (connection, counter) = (connection.clone(), open.clone());
                let spawned = std::thread::Builder::new().name("agent-request".into()).stack_size(256 * 1024).spawn(move || {
                    // An agent that went away mid-request needs no answer.
                    _ = connection.serve(&stream);
                    counter.fetch_sub(1, Ordering::Relaxed);
                });
                if spawned.is_err() {
                    open.fetch_sub(1, Ordering::Relaxed);
                }
            }
        })?;
        Ok(Server { port, tokens })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// A fresh token for an agent about to start; the one it had stops working.
    pub fn register(&self, agent: AgentId) -> io::Result<String> {
        let mut bytes = [0; 32];
        getrandom::fill(&mut bytes).map_err(io::Error::other)?;
        let token: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        let mut tokens = self.tokens.lock().unwrap_or_else(PoisonError::into_inner);
        tokens.retain(|_, other| *other != agent);
        tokens.insert(token.clone(), agent);
        Ok(token)
    }

    pub fn forget(&self, agent: AgentId) {
        self.tokens.lock().unwrap_or_else(PoisonError::into_inner).retain(|_, other| *other != agent);
    }
}

impl Connection {
    fn serve(&self, stream: &TcpStream) -> io::Result<()> {
        let request = match http::read_request(stream) {
            Ok(request) => request,
            Err(error) if error.kind() == io::ErrorKind::InvalidData => return http::respond(stream, 400, b""),
            Err(error) => return Err(error),
        };
        // A web page can post to loopback; it always says where from, and it is never an agent.
        if request.header("origin").is_some() {
            return http::respond(stream, 403, b"");
        }
        let agent = request.bearer().and_then(|token| self.tokens.lock().unwrap_or_else(PoisonError::into_inner).get(token).copied());
        let Some(agent) = agent else { return http::respond(stream, 401, b"") };
        match (request.method.as_str(), request.path.as_str()) {
            ("POST", "/hook") => self.hook(stream, agent, &request),
            ("POST", "/mcp") => self.mcp(stream, agent, &request),
            (_, "/hook" | "/mcp") => http::respond(stream, 405, b""),
            _ => http::respond(stream, 404, b""),
        }
    }

    fn hook(&self, stream: &TcpStream, agent: AgentId, request: &Request) -> io::Result<()> {
        let Ok(body) = serde_json::from_slice::<Value>(&request.body) else { return http::respond(stream, 400, b"") };
        let id = self.requests.fetch_add(1, Ordering::Relaxed);
        let hook = read_hook(&body, id);
        let holds = matches!(&hook.event, Event::Permission(ask) if ask.request.is_some());
        if !holds {
            (self.deliver)(Inbound::Hook { agent, hook, answer: None });
            return http::respond(stream, 200, b"{}");
        }
        let (sender, receiver) = channel();
        (self.deliver)(Inbound::Hook { agent, hook, answer: Some((id, sender)) });
        let decision = match hold(stream, &receiver, None) {
            Held::Answered(Answer::Allow) => json!({ "behavior": "allow" }),
            Held::Answered(Answer::Deny) => json!({ "behavior": "deny", "message": "O usuário negou." }),
            Held::Gone => {
                (self.deliver)(Inbound::Withdrawn { agent, request: id });
                return Ok(());
            }
            // The editor let go of it: the terminal's own question stands.
            Held::Dropped | Held::TimedOut => return http::respond(stream, 200, b"{}"),
        };
        let output = json!({ "hookSpecificOutput": { "hookEventName": "PermissionRequest", "decision": decision } });
        http::respond(stream, 200, output.to_string().as_bytes())
    }

    fn mcp(&self, stream: &TcpStream, agent: AgentId, request: &Request) -> io::Result<()> {
        let Ok(message) = serde_json::from_slice::<Value>(&request.body) else { return http::respond(stream, 400, b"") };
        let answer = mcp::handle(&message, self.home.as_deref(), |call| {
            let id = self.requests.fetch_add(1, Ordering::Relaxed);
            let (reply, receiver) = channel();
            (self.deliver)(Inbound::Tool { agent, request: id, call, reply });
            match hold(stream, &receiver, Some(APPROVAL_LIMIT)) {
                Held::Answered(result) => result,
                Held::TimedOut => {
                    (self.deliver)(Inbound::Withdrawn { agent, request: id });
                    Err("O usuário não respondeu a tempo. Nada foi feito.".to_owned())
                }
                Held::Gone => {
                    (self.deliver)(Inbound::Withdrawn { agent, request: id });
                    Err(String::new())
                }
                Held::Dropped => Err("O editor não pôde responder. Nada foi feito.".to_owned()),
            }
        });
        match answer {
            Some(answer) => http::respond(stream, 200, answer.to_string().as_bytes()),
            None => http::respond(stream, 202, b""),
        }
    }
}

enum Held<T> {
    Answered(T),
    Gone,
    Dropped,
    TimedOut,
}

/// Waits for the editor's answer while the agent is still there to hear it.
fn hold<T>(stream: &TcpStream, receiver: &Receiver<T>, limit: Option<Duration>) -> Held<T> {
    let start = Instant::now();
    loop {
        match receiver.recv_timeout(HOLD_STEP) {
            Ok(answer) => return Held::Answered(answer),
            Err(RecvTimeoutError::Disconnected) => return Held::Dropped,
            Err(RecvTimeoutError::Timeout) if limit.is_some_and(|limit| start.elapsed() >= limit) => return Held::TimedOut,
            Err(RecvTimeoutError::Timeout) if http::is_closed(stream) => return Held::Gone,
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};

    use super::*;

    struct Fixture {
        server: Server,
        inbox: Receiver<Inbound>,
        token: String,
    }

    fn fixture() -> Fixture {
        let (sender, inbox) = channel();
        let server = Server::start(None, move |inbound| _ = sender.send(inbound)).unwrap();
        let token = server.register(AgentId(7)).unwrap();
        Fixture { server, inbox, token }
    }

    impl Fixture {
        fn send(&self, path: &str, headers: &str, body: &Value) -> TcpStream {
            let body = body.to_string();
            let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, self.server.port())).unwrap();
            write!(stream, "POST {path} HTTP/1.1\r\nAuthorization: Bearer {}\r\n{headers}Content-Length: {}\r\n\r\n{body}", self.token, body.len()).unwrap();
            stream
        }

        fn next(&self) -> Inbound {
            self.inbox.recv_timeout(Duration::from_secs(5)).unwrap()
        }
    }

    fn answer(mut stream: TcpStream) -> (String, Value) {
        let mut text = String::new();
        stream.read_to_string(&mut text).unwrap();
        let (head, body) = text.split_once("\r\n\r\n").unwrap();
        (head.lines().next().unwrap().to_owned(), serde_json::from_str(body).unwrap_or(Value::Null))
    }

    fn permission() -> Value {
        json!({ "hook_event_name": "PermissionRequest", "tool_name": "Bash", "tool_input": { "command": "ls" }, "session_id": "s" })
    }

    #[test]
    fn a_hook_reaches_the_editor_and_returns_at_once() {
        let fixture = fixture();
        let stream = fixture.send("/hook", "", &json!({ "hook_event_name": "UserPromptSubmit", "prompt": "oi" }));
        assert_eq!(answer(stream), ("HTTP/1.1 200 OK".into(), json!({})));
        let Inbound::Hook { agent, hook, answer: None } = fixture.next() else { panic!() };
        assert_eq!((agent, hook.event), (AgentId(7), Event::Prompt("oi".into())));
    }

    #[test]
    fn a_permission_waits_for_the_answer() {
        let fixture = fixture();
        for (given, behavior) in [(Answer::Allow, "allow"), (Answer::Deny, "deny")] {
            let stream = fixture.send("/hook", "", &permission());
            let Inbound::Hook { answer: Some((_, sender)), .. } = fixture.next() else { panic!() };
            sender.send(given).unwrap();
            assert_eq!(answer(stream).1["hookSpecificOutput"]["decision"]["behavior"], behavior);
        }
    }

    #[test]
    fn a_permission_answered_in_the_terminal_is_withdrawn() {
        let fixture = fixture();
        let stream = fixture.send("/hook", "", &permission());
        let Inbound::Hook { answer: Some((id, _sender)), .. } = fixture.next() else { panic!() };
        drop(stream);
        let Inbound::Withdrawn { agent: AgentId(7), request } = fixture.next() else { panic!() };
        assert_eq!(request, id);
    }

    #[test]
    fn a_tool_call_gets_what_the_editor_replies() {
        let fixture = fixture();
        let stream = fixture.send("/mcp", "", &json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "stop_agent", "arguments": { "agent": 3 } } }));
        let Inbound::Tool { call, reply, .. } = fixture.next() else { panic!() };
        assert_eq!(call, ToolCall::StopAgent { agent: AgentId(3) });
        reply.send(Err("não".into())).unwrap();
        assert_eq!(answer(stream).1["result"], json!({ "content": [{ "type": "text", "text": "não" }], "isError": true }));
    }

    #[test]
    fn strangers_and_web_pages_stay_out() {
        let mut fixture = fixture();
        let body = json!({ "id": 1, "method": "tools/list" });
        assert_eq!(answer(fixture.send("/mcp", "Origin: https://example.com\r\n", &body)).0, "HTTP/1.1 403 Forbidden");
        assert_eq!(answer(fixture.send("/other", "", &body)).0, "HTTP/1.1 404 Not Found");
        let old = std::mem::replace(&mut fixture.token, "x".into());
        assert_eq!(answer(fixture.send("/mcp", "", &body)).0, "HTTP/1.1 401 Unauthorized");
        fixture.token = old;
        fixture.server.forget(AgentId(7));
        assert_eq!(answer(fixture.send("/mcp", "", &body)).0, "HTTP/1.1 401 Unauthorized");
    }
}
