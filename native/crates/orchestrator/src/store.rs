//! The hub's file: one JSON written whole beside itself and renamed, so a crash leaves the old or the new one.

use std::io::{self, Write};
use std::path::Path;

use crate::model::Hub;

/// The saved hub; an empty one when there is none yet. A file that does not parse is kept beside the new one as
/// `<name>.invalid`, never overwritten in silence.
pub fn load(path: &Path) -> io::Result<Hub> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Hub::default()),
        Err(error) => return Err(error),
    };
    match serde_json::from_str(&text) {
        Ok(hub) => Ok(hub),
        Err(_) => {
            std::fs::rename(path, path.with_added_extension("invalid"))?;
            Ok(Hub::default())
        }
    }
}

pub fn save(path: &Path, hub: &Hub) -> io::Result<()> {
    write_private(path, &serde_json::to_vec_pretty(hub)?)
}

/// Replaces `path` in one step with a file only the user can read.
pub fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let folder = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    std::fs::create_dir_all(folder)?;
    let mut file = tempfile::NamedTempFile::new_in(folder)?;
    file.write_all(bytes)?;
    file.persist(path).map_err(|error| error.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::AgentKind;

    #[test]
    fn what_is_saved_loads_again() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("new/hub.json");
        assert_eq!(load(&path).unwrap(), Hub::default());
        let mut hub = Hub::default();
        let project = hub.add_project(Path::new("/code/api"), None);
        hub.add_agent(Some(project), AgentKind::Claude);
        hub.add_agent(None, AgentKind::Terminal);
        save(&path, &hub).unwrap();
        assert_eq!(load(&path).unwrap(), hub);
    }

    #[test]
    fn a_broken_file_is_kept_aside() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("hub.json");
        std::fs::write(&path, "{ quebrado").unwrap();
        assert_eq!(load(&path).unwrap(), Hub::default());
        assert_eq!(std::fs::read_to_string(folder.path().join("hub.json.invalid")).unwrap(), "{ quebrado");
    }
}
