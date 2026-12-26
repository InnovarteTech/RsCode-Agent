//! The MCP server the hub gives the agents it starts: Streamable HTTP with one JSON answer per request, no session
//! (https://modelcontextprotocol.io/specification/2025-06-18/basic/transports). A call that only arranges the sidebar
//! runs at once (`apply`); one that starts, stops, reads or types into something waits for the user (`needs_approval`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::model::{AgentId, AgentKind, Hub, ItemId, OpenWith, Place, ProjectId, Row};
use crate::status::{Live, Status};

const VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];
const INSTRUCTIONS: &str = "Este servidor é o editor em que você está rodando. Use-o para organizar a barra lateral do usuário (pastas, subpastas e projetos), abrir arquivos no editor e trabalhar com outros agentes. Pastas são só organização: um projeto aponta para qualquer diretório do disco. Comece por list_projects. Ao rodar ou conferir um app de iPhone, chame open_simulator. Ações que iniciam, param, leem ou digitam em agentes e terminais pedem a confirmação do usuário na tela.";

#[derive(Clone, PartialEq, Debug)]
pub enum ToolCall {
    ListProjects,
    CreateFolder { path: String },
    RenameFolder { path: String, name: String },
    AddProject { path: PathBuf, folder: Option<String>, name: Option<String>, open_with: Option<OpenWith> },
    UpdateProject { project: String, name: Option<String>, folder: Option<String>, open_with: Option<OpenWith> },
    OpenFile { path: PathBuf, line: Option<u32> },
    RemoveProject { project: String },
    StartAgent { project: String, kind: AgentKind, prompt: Option<String> },
    StopAgent { agent: AgentId },
    ReadAgent { agent: AgentId },
    SendToAgent { agent: AgentId, text: String },
    OpenTerminal { project: Option<String>, command: Option<String> },
    OpenSimulator,
}

impl ToolCall {
    pub fn needs_approval(&self) -> bool {
        use ToolCall::*;
        match self {
            ListProjects | CreateFolder { .. } | RenameFolder { .. } | AddProject { .. } | UpdateProject { .. } | OpenFile { .. } | OpenSimulator => false,
            RemoveProject { .. } | StartAgent { .. } | StopAgent { .. } | ReadAgent { .. } | SendToAgent { .. } | OpenTerminal { .. } => true,
        }
    }

    /// What the approval card asks, and the text the user must see in full before allowing it.
    pub fn question(&self, hub: &Hub) -> (String, Option<String>) {
        let project = |reference: &str| hub.find_project(reference).map_or_else(|_| reference.to_owned(), |project| project.name.clone());
        let agent = |id: AgentId| match hub.agent(id) {
            Some((Some(project), agent)) => format!("\"{}\" em {}", agent.display_title(), project.name),
            Some((None, agent)) => format!("\"{}\"", agent.display_title()),
            None => format!("o agente {id}"),
        };
        match self {
            ToolCall::RemoveProject { project: reference } => (format!("Tirar {} da barra lateral?", project(reference)), Some("Nada é apagado do disco. Os agentes abertos nele são encerrados.".to_owned())),
            ToolCall::StartAgent { project: reference, kind, prompt } => (format!("Iniciar {} em {}?", kind.label(), project(reference)), prompt.clone()),
            ToolCall::StopAgent { agent: id } => (format!("Encerrar {}?", agent(*id)), None),
            ToolCall::ReadAgent { agent: id } => (format!("Ler a tela de {}?", agent(*id)), None),
            ToolCall::SendToAgent { agent: id, text } => (format!("Enviar esta mensagem para {}?", agent(*id)), Some(text.clone())),
            ToolCall::OpenTerminal { project: Some(reference), command } => (format!("Abrir um terminal em {}?", project(reference)), command.clone()),
            ToolCall::OpenTerminal { project: None, command } => ("Abrir um terminal avulso?".to_owned(), command.clone()),
            _ => (String::new(), None),
        }
    }
}

fn tool(name: &str, description: &str, properties: Value, required: &[&str], read_only: bool) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": { "type": "object", "properties": properties, "required": required, "additionalProperties": false },
        "annotations": { "readOnlyHint": read_only, "openWorldHint": false },
    })
}

fn tools() -> Value {
    let text = |description: &str| json!({ "type": "string", "description": description });
    let project = || text("Id, nome ou diretório do projeto, como em list_projects.");
    let agent = || json!({ "type": "integer", "description": "Id do agente, como em list_projects." });
    let folder = || text("Caminho da pasta da barra lateral, como \"Clientes/Loja\". As que faltarem são criadas; \"/\" é a raiz.");
    let open_with = || json!({ "type": "string", "enum": ["claude", "codex", "terminal", "last"], "description": "O que abre ao clicar no projeto; last é onde o usuário parou." });
    json!([
        tool("list_projects", "Mostra as pastas, os projetos e os agentes da barra lateral, com o estado de cada agente.", json!({}), &[], true),
        tool("create_folder", "Cria uma pasta ou subpasta de organização na barra lateral. Não cria nada no disco.", json!({ "path": folder() }), &["path"], false),
        tool("rename_folder", "Renomeia uma pasta da barra lateral.", json!({ "path": folder(), "name": text("O novo nome.") }), &["path", "name"], false),
        tool("add_project", "Põe um diretório que já existe no disco como projeto na barra lateral.", json!({ "path": text("Diretório absoluto; ~ é aceito."), "folder": folder(), "name": text("Nome mostrado; sem ele, o do diretório."), "open_with": open_with() }), &["path"], false),
        tool("update_project", "Renomeia um projeto, muda de pasta ou escolhe o que abre ao clicar nele.", json!({ "project": project(), "name": text("O novo nome mostrado."), "folder": folder(), "open_with": open_with() }), &["project"], false),
        tool("open_file", "Abre um arquivo no editor do usuário.", json!({ "path": text("Caminho absoluto do arquivo."), "line": { "type": "integer", "minimum": 1 } }), &["path"], false),
        tool("open_simulator", "Mostra ao usuário o simulador do iPhone num painel ao lado, no Mac, e diz como tocar, digitar e fotografar a tela dele pelo terminal. Use ao rodar ou conferir um app de iPhone.", json!({}), &[], false),
        tool("remove_project", "Tira um projeto da barra lateral, sem apagar nada do disco. O usuário confirma.", json!({ "project": project() }), &["project"], false),
        tool("start_agent", "Inicia outro agente em um projeto, com uma tarefa opcional. O usuário confirma.", json!({ "project": project(), "kind": { "type": "string", "enum": ["claude", "codex"] }, "prompt": text("A tarefa, completa: o novo agente não vê esta conversa.") }), &["project", "kind"], false),
        tool("stop_agent", "Encerra um agente. O usuário confirma.", json!({ "agent": agent() }), &["agent"], false),
        tool("read_agent", "Lê as últimas linhas da tela de outro agente ou terminal. O usuário confirma.", json!({ "agent": agent() }), &["agent"], true),
        tool("send_to_agent", "Envia uma mensagem para outro agente, como se o usuário a digitasse. O usuário confirma.", json!({ "agent": agent(), "text": text("A mensagem.") }), &["agent", "text"], false),
        tool("open_terminal", "Abre um terminal em um projeto, ou avulso, e roda um comando nele. O usuário confirma.", json!({ "project": project(), "command": text("O comando a rodar.") }), &[], false),
    ])
}

/// The directory or file an agent names, with `~` as the home.
fn absolute(text: &str, home: Option<&Path>) -> Result<PathBuf, String> {
    let path = match (text.strip_prefix('~'), home) {
        (Some(rest), Some(home)) if rest.is_empty() || rest.starts_with('/') => home.join(rest.trim_start_matches('/')),
        _ => PathBuf::from(text),
    };
    if !path.is_absolute() {
        return Err(format!("O caminho precisa ser absoluto: {text}"));
    }
    // Without `.`, `..` or a slash at the end, so one directory has one spelling.
    let mut clean = PathBuf::new();
    for part in path.components() {
        match part {
            std::path::Component::ParentDir => _ = clean.pop(),
            std::path::Component::CurDir => {}
            part => clean.push(part),
        }
    }
    Ok(clean)
}

/// Reads a tool call and checks what it names on disk. Runs on the server's thread.
pub fn parse_call(name: &str, arguments: &Value, home: Option<&Path>) -> Result<ToolCall, String> {
    let optional = |key: &str| arguments[key].as_str().map(str::trim).filter(|text| !text.is_empty()).map(str::to_owned);
    let text = |key: &str| optional(key).ok_or_else(|| format!("Falta o argumento {key}."));
    let agent = || arguments["agent"].as_u64().or_else(|| arguments["agent"].as_str()?.parse().ok()).map(AgentId).ok_or("Falta o id do agente.");
    let open_with = || match optional("open_with") {
        Some(value) => serde_json::from_value(Value::String(value)).map(Some).map_err(|_| "open_with é claude, codex, terminal ou last.".to_owned()),
        None => Ok(None),
    };
    Ok(match name {
        "list_projects" => ToolCall::ListProjects,
        "create_folder" => ToolCall::CreateFolder { path: text("path")? },
        "rename_folder" => ToolCall::RenameFolder { path: text("path")?, name: text("name")? },
        "add_project" => {
            let path = absolute(&text("path")?, home)?;
            if !path.is_dir() {
                return Err(format!("Não é um diretório que existe: {}", path.display()));
            }
            ToolCall::AddProject { path, folder: optional("folder"), name: optional("name"), open_with: open_with()? }
        }
        "update_project" => ToolCall::UpdateProject { project: text("project")?, name: optional("name"), folder: optional("folder"), open_with: open_with()? },
        "open_file" => {
            let path = absolute(&text("path")?, home)?;
            if !path.is_file() {
                return Err(format!("Não é um arquivo que existe: {}", path.display()));
            }
            ToolCall::OpenFile { path, line: arguments["line"].as_u64().and_then(|line| u32::try_from(line).ok()).filter(|line| *line > 0) }
        }
        "remove_project" => ToolCall::RemoveProject { project: text("project")? },
        "start_agent" => {
            let kind = match text("kind")?.as_str() {
                "claude" => AgentKind::Claude,
                "codex" => AgentKind::Codex,
                _ => return Err("kind é claude ou codex.".to_owned()),
            };
            ToolCall::StartAgent { project: text("project")?, kind, prompt: optional("prompt") }
        }
        "open_simulator" => ToolCall::OpenSimulator,
        "stop_agent" => ToolCall::StopAgent { agent: agent()? },
        "read_agent" => ToolCall::ReadAgent { agent: agent()? },
        "send_to_agent" => ToolCall::SendToAgent { agent: agent()?, text: text("text")? },
        "open_terminal" => ToolCall::OpenTerminal { project: optional("project"), command: optional("command") },
        _ => return Err(format!("Ferramenta desconhecida: {name}")),
    })
}

/// Runs a call that only reads or arranges the sidebar; `None` for the ones the editor itself has to carry out.
pub fn apply(hub: &mut Hub, live: &HashMap<AgentId, Live>, caller: AgentId, call: &ToolCall) -> Option<Result<String, String>> {
    let at_root = |path: &str| path.split('/').all(|name| name.trim().is_empty());
    let place = |hub: &mut Hub, path: &str| Place::Into(if at_root(path) { None } else { hub.folder_at(path) });
    let where_is = |hub: &Hub, id: ProjectId| {
        let names: Vec<&str> = hub.folders_around(ItemId::Project(id)).iter().map(|folder| folder.name.as_str()).collect();
        if names.is_empty() { "na raiz".to_owned() } else { format!("em {}", names.join("/")) }
    };
    Some(match call {
        ToolCall::ListProjects => Ok(describe(hub, live, caller)),
        ToolCall::CreateFolder { path } if at_root(path) => Err("Falta o nome da pasta.".to_owned()),
        ToolCall::CreateFolder { path } => {
            hub.folder_at(path);
            Ok(format!("Pasta \"{path}\" pronta."))
        }
        ToolCall::RenameFolder { path, name } => {
            let names: Vec<String> = path.split('/').map(|name| name.trim().to_lowercase()).filter(|name| !name.is_empty()).collect();
            let found = hub.rows(true).into_iter().find_map(|(_, row)| match row {
                Row::Folder(folder) => {
                    let around = hub.folders_around(ItemId::Folder(folder.id));
                    let path = around.iter().map(|folder| folder.name.to_lowercase()).chain([folder.name.to_lowercase()]);
                    path.eq(names.iter().cloned()).then_some(folder.id)
                }
                Row::Project(_) => None,
            });
            match found {
                Some(id) => {
                    hub.rename_folder(id, name);
                    Ok(format!("Agora se chama \"{name}\"."))
                }
                None => Err(format!("Não há pasta \"{path}\".")),
            }
        }
        ToolCall::AddProject { path, folder, name, open_with } => {
            let id = hub.add_project(path, None);
            update(hub, id, name.as_deref(), *open_with);
            if let Some(folder) = folder {
                let place = place(hub, folder);
                hub.move_item(ItemId::Project(id), place);
            }
            Ok(format!("Projeto {id} pronto {}.", where_is(hub, id)))
        }
        ToolCall::UpdateProject { project, name, folder, open_with } => match hub.find_project(project).map(|project| project.id) {
            Ok(id) => {
                update(hub, id, name.as_deref(), *open_with);
                if let Some(folder) = folder {
                    let place = place(hub, folder);
                    hub.move_item(ItemId::Project(id), place);
                }
                Ok(format!("Projeto {id} atualizado, {}.", where_is(hub, id)))
            }
            Err(error) => Err(error.0),
        },
        _ => return None,
    })
}

fn update(hub: &mut Hub, id: ProjectId, name: Option<&str>, open_with: Option<OpenWith>) {
    if let Some(name) = name {
        hub.rename_project(id, name);
    }
    if let (Some(open_with), Some(project)) = (open_with, hub.project_mut(id)) {
        project.open_with = open_with;
    }
}

fn describe(hub: &Hub, live: &HashMap<AgentId, Live>, caller: AgentId) -> String {
    let agent_line = |agent: &crate::model::Agent, depth: usize| {
        let state = live.get(&agent.id);
        let status = match state.map_or(Status::Stopped, |live| live.status) {
            Status::Idle => "ocioso",
            Status::Working => "trabalhando",
            Status::NeedsYou => "espera o usuário",
            Status::Done => "terminou",
            Status::Stopped => "parado",
        };
        let detail = state.map(|live| live.detail.as_str()).filter(|detail| !detail.is_empty()).map(|detail| format!(": {detail}")).unwrap_or_default();
        let you = if agent.id == caller { " (você)" } else { "" };
        format!("{}- agente {} [{}] \"{}\"{you}, {status}{detail}\n", "  ".repeat(depth), agent.id, agent.kind.label(), agent.display_title())
    };
    let mut text = String::new();
    for (depth, row) in hub.rows(true) {
        match row {
            Row::Folder(folder) => text += &format!("{}{}/\n", "  ".repeat(depth), folder.name),
            Row::Project(project) => {
                text += &format!("{}projeto {} \"{}\" em {}\n", "  ".repeat(depth), project.id, project.name, project.path.display());
                project.agents.iter().for_each(|agent| text += &agent_line(agent, depth + 1));
            }
        }
    }
    if !hub.loose.is_empty() {
        text += "Avulsos\n";
        hub.loose.iter().for_each(|agent| text += &agent_line(agent, 1));
    }
    if text.is_empty() { "Nenhum projeto ainda.".to_owned() } else { text }
}

/// Answers one JSON-RPC message; `None` for a notification. `run` carries a tool call out and can take long.
pub fn handle(message: &Value, home: Option<&Path>, run: impl FnOnce(ToolCall) -> Result<String, String>) -> Option<Value> {
    let id = message.get("id")?.clone();
    let params = &message["params"];
    let result = match message["method"].as_str().unwrap_or_default() {
        "initialize" => {
            let asked = params["protocolVersion"].as_str().unwrap_or_default();
            let version = VERSIONS.into_iter().find(|version| *version == asked).unwrap_or(VERSIONS[0]);
            json!({ "protocolVersion": version, "capabilities": { "tools": {} }, "serverInfo": { "name": "editor", "version": env!("CARGO_PKG_VERSION") }, "instructions": INSTRUCTIONS })
        }
        "ping" => json!({}),
        "tools/list" => json!({ "tools": tools() }),
        "tools/call" => {
            let result = parse_call(params["name"].as_str().unwrap_or_default(), &params["arguments"], home).and_then(run);
            let is_error = result.is_err();
            let text = result.unwrap_or_else(|error| error);
            json!({ "content": [{ "type": "text", "text": text }], "isError": is_error })
        }
        method => return Some(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": format!("Method not found: {method}") } })),
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(hub: &mut Hub, name: &str, arguments: Value) -> Result<String, String> {
        let call = parse_call(name, &arguments, None)?;
        assert!(!call.needs_approval());
        apply(hub, &HashMap::new(), AgentId(0), &call).unwrap()
    }

    #[test]
    fn an_agent_builds_the_tree_the_user_describes() {
        let disk = tempfile::tempdir().unwrap();
        for name in ["api", "front"] {
            std::fs::create_dir(disk.path().join(name)).unwrap();
        }
        let mut hub = Hub::default();
        for name in ["api", "front"] {
            call(&mut hub, "add_project", json!({ "path": disk.path().join(name).join("../").join(name), "folder": "Loja/Credenciado", "open_with": "codex" })).unwrap();
        }
        call(&mut hub, "update_project", json!({ "project": "front", "name": "Site", "folder": "/" })).unwrap();
        call(&mut hub, "rename_folder", json!({ "path": "loja/credenciado", "name": "Parceiros" })).unwrap();
        let text = call(&mut hub, "list_projects", Value::Null).unwrap();
        let shape: Vec<&str> = text.lines().map(|line| line.split(" em ").next().unwrap()).collect();
        assert_eq!(shape, ["Loja/", "  Parceiros/", "    projeto 1 \"api\"", "projeto 4 \"Site\""]);
        assert_eq!(hub.project_at(&disk.path().join("api")).unwrap().open_with, OpenWith::Codex);
    }

    #[test]
    fn a_wrong_call_says_what_is_wrong() {
        let mut hub = Hub::default();
        assert!(call(&mut hub, "add_project", json!({ "path": "relativo" })).unwrap_err().contains("absoluto"));
        assert!(call(&mut hub, "add_project", json!({ "path": "/nao/existe/aqui" })).unwrap_err().contains("diretório"));
        assert!(call(&mut hub, "update_project", json!({ "project": "x" })).is_err());
        assert!(call(&mut hub, "rename_folder", json!({ "path": "x", "name": "y" })).is_err());
        assert!(call(&mut hub, "create_folder", json!({ "path": " / " })).is_err());
        assert_eq!(hub, Hub::default());
    }

    #[test]
    fn what_acts_on_agents_waits_for_the_user() {
        let hub = Hub::default();
        for (name, arguments) in [
            ("remove_project", json!({ "project": "a" })),
            ("start_agent", json!({ "project": "a", "kind": "claude", "prompt": "faz" })),
            ("stop_agent", json!({ "agent": 1 })),
            ("read_agent", json!({ "agent": "1" })),
            ("send_to_agent", json!({ "agent": 1, "text": "oi" })),
            ("open_terminal", json!({ "command": "psql" })),
        ] {
            let call = parse_call(name, &arguments, None).unwrap();
            assert!(call.needs_approval(), "{name}");
            assert!(!call.question(&hub).0.is_empty(), "{name}");
            assert_eq!(apply(&mut Hub::default(), &HashMap::new(), AgentId(0), &call), None);
        }
    }

    #[test]
    fn every_listed_tool_parses() {
        for tool in tools().as_array().unwrap() {
            let error = parse_call(tool["name"].as_str().unwrap(), &Value::Null, None).err().unwrap_or_default();
            assert!(!error.contains("desconhecida"), "{error}");
        }
    }

    #[test]
    fn the_protocol_answers_requests_and_not_notifications() {
        let run = |_| Ok("feito".to_owned());
        assert_eq!(handle(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }), None, run), None);
        let start = handle(&json!({ "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-03-26" } }), None, run).unwrap();
        assert_eq!(start["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(handle(&json!({ "id": 1, "method": "x" }), None, run).unwrap()["error"]["code"], -32601);
        let done = handle(&json!({ "id": "a", "method": "tools/call", "params": { "name": "list_projects", "arguments": {} } }), None, run).unwrap();
        assert_eq!((done["id"].as_str(), done["result"]["content"][0]["text"].as_str(), done["result"]["isError"].as_bool()), (Some("a"), Some("feito"), Some(false)));
    }
}
