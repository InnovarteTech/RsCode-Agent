//! The agent hub's model, without a window: a tree of folders and projects, the agents in each, what every agent is doing, and
//! the loopback server through which Claude Code and Codex report to the editor and organize it (docs/agent-hub.md).

#![forbid(unsafe_code)]

pub mod chat;
pub mod files;
pub mod git;
pub mod http;
pub mod launch;
pub mod mcp;
pub mod model;
pub mod server;
pub mod status;
pub mod store;

pub use model::{Agent, AgentId, AgentKind, Folder, FolderId, Hub, Item, ItemId, Mode, OpenWith, Place, Project, ProjectId, Row, Saved, SavedId};
pub use status::{Live, Status};
