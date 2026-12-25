//! What changed in a project, for its panel: the branch and the files that differ from the last commit, asked of `git`
//! without its optional locks, so it never gets in the way of one the user or an agent runs.

use std::collections::HashMap;
use std::io;
use std::path::Path;
use std::process::{Command, Stdio};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ChangeKind {
    Added,
    Modified,
    Deleted,
    Renamed,
    Untracked,
    Conflict,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Change {
    /// From the top of the repository.
    pub path: String,
    pub kind: ChangeKind,
    /// Lines in and out; `None` for a binary or an untracked file.
    pub lines: Option<(u32, u32)>,
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Changes {
    /// The branch, or the short commit of a detached head.
    pub branch: String,
    pub files: Vec<Change>,
}

impl Changes {
    pub fn added(&self) -> u32 {
        self.files.iter().filter_map(|file| file.lines).map(|lines| lines.0).sum()
    }

    pub fn removed(&self) -> u32 {
        self.files.iter().filter_map(|file| file.lines).map(|lines| lines.1).sum()
    }
}

fn git(folder: &Path, args: &[&str]) -> io::Result<Option<Vec<u8>>> {
    let output = Command::new("git").arg("--no-optional-locks").args(args).current_dir(folder).stdin(Stdio::null()).output()?;
    Ok(output.status.success().then_some(output.stdout))
}

/// `None` outside a repository. Runs `git` and waits for it: never on the main thread.
pub fn changes(folder: &Path) -> io::Result<Option<Changes>> {
    let Some(status) = git(folder, &["status", "--porcelain=v2", "--branch", "-z", "--untracked-files=normal", "."])? else { return Ok(None) };
    let mut changes = read_status(&String::from_utf8_lossy(&status));
    // A repository without a commit has no HEAD to compare with.
    if let Some(numbers) = git(folder, &["diff", "--numstat", "-z", "--no-renames", "HEAD", "--", "."])? {
        let lines = read_numstat(&String::from_utf8_lossy(&numbers));
        for file in changes.files.iter_mut() {
            file.lines = lines.get(&file.path).copied();
        }
    }
    Ok(Some(changes))
}

fn read_status(text: &str) -> Changes {
    let mut changes = Changes::default();
    let mut commit = String::new();
    let mut records = text.split('\0');
    while let Some(record) = records.next() {
        let (mark, rest) = record.split_once(' ').unwrap_or((record, ""));
        let mut push = |path: Option<&str>, kind| {
            if let Some(path) = path {
                changes.files.push(Change { path: path.to_owned(), kind, lines: None });
            }
        };
        match mark {
            "#" => match rest.split_once(' ') {
                Some(("branch.oid", id)) => commit = id.chars().take(7).collect(),
                Some(("branch.head", name)) => changes.branch = name.to_owned(),
                _ => {}
            },
            "1" => push(rest.splitn(8, ' ').nth(7), kind_of(rest)),
            // The old path is a record of its own.
            "2" => {
                push(rest.splitn(9, ' ').nth(8), ChangeKind::Renamed);
                records.next();
            }
            "u" => push(rest.splitn(10, ' ').nth(9), ChangeKind::Conflict),
            "?" => push(Some(rest), ChangeKind::Untracked),
            _ => {}
        }
    }
    if changes.branch == "(detached)" {
        changes.branch = commit;
    }
    changes
}

/// The kind from a record's two letters, the index's and the working tree's.
fn kind_of(rest: &str) -> ChangeKind {
    let letters = rest.split(' ').next().unwrap_or_default();
    match (letters.contains('D'), letters.contains('A')) {
        (true, _) => ChangeKind::Deleted,
        (_, true) => ChangeKind::Added,
        _ => ChangeKind::Modified,
    }
}

fn read_numstat(text: &str) -> HashMap<String, (u32, u32)> {
    let read = |record: &str| {
        let mut parts = record.splitn(3, '\t');
        let (added, removed, path) = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?, parts.next()?);
        Some((path.to_owned(), (added, removed)))
    };
    text.split('\0').filter_map(read).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(folder: &Path, args: &[&str]) {
        let identity = ["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"];
        assert!(Command::new("git").args(identity).args(args).current_dir(folder).stdout(Stdio::null()).status().unwrap().success());
    }

    #[test]
    fn a_repository_shows_each_kind_of_change() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path();
        assert_eq!(changes(path).unwrap(), None);
        run(path, &["init", "-q", "-b", "main"]);
        std::fs::write(path.join("novo.txt"), "x").unwrap();
        assert_eq!(changes(path).unwrap().unwrap().files[0].kind, ChangeKind::Untracked);
        std::fs::remove_file(path.join("novo.txt")).unwrap();
        for name in ["edita com espaço.txt", "apaga.txt", "move.txt"] {
            std::fs::write(path.join(name), format!("{name}\num\ndois\n")).unwrap();
        }
        run(path, &["add", "."]);
        run(path, &["commit", "-qm", "a"]);
        std::fs::write(path.join("edita com espaço.txt"), "um\ndois\ntres\nquatro\n").unwrap();
        std::fs::remove_file(path.join("apaga.txt")).unwrap();
        run(path, &["mv", "move.txt", "movido.txt"]);
        std::fs::write(path.join("solto.txt"), "x").unwrap();
        let found = changes(path).unwrap().unwrap();
        let mut files: Vec<(&str, ChangeKind)> = found.files.iter().map(|file| (file.path.as_str(), file.kind)).collect();
        files.sort_by_key(|file| file.0);
        assert_eq!(files, [("apaga.txt", ChangeKind::Deleted), ("edita com espaço.txt", ChangeKind::Modified), ("movido.txt", ChangeKind::Renamed), ("solto.txt", ChangeKind::Untracked)]);
        assert_eq!(found.branch, "main");
        assert_eq!(found.files.iter().find(|file| file.kind == ChangeKind::Modified).unwrap().lines, Some((2, 1)));
        assert_eq!((found.added(), found.removed()), (5, 4));
    }

    #[test]
    fn a_detached_head_shows_its_commit() {
        assert_eq!(read_status("# branch.oid 0123456789ab\0# branch.head (detached)\0").branch, "0123456");
    }
}
