//! The conversation of a Claude Code agent as messages, read from the JSON lines it keeps (`transcript_path` in its
//! hooks). Reading goes on from where it stopped, so a long conversation costs only what is new.

use std::fs::File;
use std::io::{self, BufRead, BufReader, Seek, SeekFrom};
use std::path::Path;

use serde_json::Value;

use crate::status::one_line;

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Message {
    User(String),
    /// Markdown.
    Assistant(String),
    Tool { name: String, detail: String },
}

#[derive(Default)]
pub struct Chat {
    pub messages: Vec<Message>,
    read: u64,
}

impl Chat {
    /// Reads the lines added since the last call; true when there are new messages. Never on the main thread.
    pub fn update(&mut self, path: &Path) -> io::Result<bool> {
        let mut file = File::open(path)?;
        if file.metadata()?.len() < self.read {
            *self = Chat::default();
        }
        file.seek(SeekFrom::Start(self.read))?;
        let before = self.messages.len();
        let mut reader = BufReader::new(file);
        let mut line = Vec::new();
        loop {
            line.clear();
            let read = reader.read_until(b'\n', &mut line)?;
            // A line still being written is read whole the next time.
            if read == 0 || line.last() != Some(&b'\n') {
                return Ok(self.messages.len() != before);
            }
            self.read += read as u64;
            if let Ok(entry) = serde_json::from_slice(&line) {
                self.push(&entry);
            }
        }
    }

    fn push(&mut self, entry: &Value) {
        // A subagent's side conversation and what the CLI tells itself are not the chat.
        if entry["isSidechain"] == true || entry["isMeta"] == true {
            return;
        }
        let content = &entry["message"]["content"];
        match entry["type"].as_str() {
            Some("user") => {
                let text = match content {
                    Value::String(text) => text.clone(),
                    Value::Array(parts) => parts.iter().filter(|part| part["type"] == "text").filter_map(|part| part["text"].as_str()).collect::<Vec<_>>().join("\n"),
                    _ => String::new(),
                };
                // Slash commands and system notes are recorded in tags.
                if !text.trim().is_empty() && !text.trim_start().starts_with('<') {
                    self.messages.push(Message::User(text));
                }
            }
            Some("assistant") => {
                for part in content.as_array().into_iter().flatten() {
                    match part["type"].as_str() {
                        Some("text") => self.messages.extend(part["text"].as_str().filter(|text| !text.trim().is_empty()).map(|text| Message::Assistant(text.to_owned()))),
                        Some("tool_use") => {
                            let input = &part["input"];
                            let detail = ["command", "file_path", "pattern", "description", "query", "url"].iter().find_map(|key| input[key].as_str()).unwrap_or_default();
                            self.messages.push(Message::Tool { name: part["name"].as_str().unwrap_or_default().to_owned(), detail: one_line(detail) });
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use serde_json::json;

    use super::*;

    #[test]
    fn a_conversation_is_read_as_it_grows() {
        let file = tempfile::NamedTempFile::new().unwrap();
        let mut chat = Chat::default();
        let write = |text: &str| file.as_file().write_all(text.as_bytes()).unwrap();
        write(&format!("{}\n", json!({ "type": "user", "message": { "content": "oi" } })));
        write(&format!("{}\n", json!({ "type": "user", "message": { "content": "<command-name>/x</command-name>" } })));
        write(&format!("{}\n", json!({ "type": "user", "message": { "content": [{ "type": "tool_result", "content": "x" }] } })));
        let reply = json!({ "type": "assistant", "message": { "content": [{ "type": "text", "text": "**Oi**" }, { "type": "tool_use", "name": "Bash", "input": { "command": "ls" } }] } }).to_string();
        write(&reply[..20]);
        assert!(chat.update(file.path()).unwrap());
        assert_eq!(chat.messages, [Message::User("oi".into())]);
        assert!(!chat.update(file.path()).unwrap());
        write(&format!("{}\n", &reply[20..]));
        assert!(chat.update(file.path()).unwrap());
        assert_eq!(chat.messages[1..], [Message::Assistant("**Oi**".into()), Message::Tool { name: "Bash".into(), detail: "ls".into() }]);
    }
}
