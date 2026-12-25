//! One directory of a project for the panel's tree, directories first, with what git ignores marked: `.env` is there.

use std::io::{self, Write};
use std::path::Path;
use std::process::{Command, Stdio};

/// Past this a directory shows its first entries only, as nobody reads the rest in a side panel.
const MAX_ENTRIES: usize = 1000;

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Entry {
    pub name: String,
    pub directory: bool,
    pub ignored: bool,
}

/// Reads a directory and asks `git` which entries it ignores: never on the main thread.
pub fn list(folder: &Path) -> io::Result<Vec<Entry>> {
    let mut entries = Vec::new();
    for entry in std::fs::read_dir(folder)?.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if matches!(name.as_str(), ".git" | ".DS_Store" | "Thumbs.db") {
            continue;
        }
        // Follows links, so a linked directory opens.
        let directory = std::fs::metadata(entry.path()).is_ok_and(|data| data.is_dir());
        entries.push(Entry { name, directory, ignored: false });
    }
    entries.sort_by_cached_key(|entry| (!entry.directory, entry.name.to_lowercase()));
    entries.truncate(MAX_ENTRIES);
    // Without git the tree still shows, only unmarked.
    let ignored = ignored(folder, &entries).unwrap_or_default();
    for entry in entries.iter_mut() {
        entry.ignored = ignored.contains(&entry.name);
    }
    Ok(entries)
}

fn ignored(folder: &Path, entries: &[Entry]) -> io::Result<Vec<String>> {
    let mut child = Command::new("git").args(["--no-optional-locks", "check-ignore", "-z", "--stdin"]).current_dir(folder).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
    let names: Vec<u8> = entries.iter().flat_map(|entry| entry.name.bytes().chain([0])).collect();
    // At most a thousand names go in before any comes out; git reads them all, so neither side waits on the other for long.
    let writer = child.stdin.take().map(|mut input| std::thread::spawn(move || input.write_all(&names)));
    let output = child.wait_with_output()?;
    if let Some(writer) = writer {
        // Outside a repository git leaves without reading.
        _ = writer.join();
    }
    Ok(String::from_utf8_lossy(&output.stdout).split('\0').filter(|name| !name.is_empty()).map(str::to_owned).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directories_come_first_and_ignored_files_stay_marked() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path();
        std::fs::create_dir(path.join("src")).unwrap();
        for (name, text) in [(".env", "A=1"), (".gitignore", ".env\n"), ("Zeta.md", ""), ("alfa.md", "")] {
            std::fs::write(path.join(name), text).unwrap();
        }
        assert!(list(path).unwrap().iter().all(|entry| !entry.ignored));
        assert!(Command::new("git").args(["init", "-q"]).current_dir(path).status().unwrap().success());
        let shown: Vec<(String, bool)> = list(path).unwrap().into_iter().map(|entry| (entry.name, entry.ignored)).collect();
        let expected = [("src", false), (".env", true), (".gitignore", false), ("alfa.md", false), ("Zeta.md", false)];
        assert_eq!(shown, expected.map(|(name, ignored)| (name.to_owned(), ignored)));
    }
}
