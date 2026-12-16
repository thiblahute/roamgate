//! What the companion's agent made, for the user to read back: the files
//! of its home folder (`companion_agent.home`), the day's facts each brief
//! writes (`day/<date>.json`), the drafts and documents it made there. Its
//! own working notes (`proactive/`, what its sweeps saw) are not listed:
//! they are not for the user. Only regular files are listed and read: no
//! hidden file or folder, no link (a link could point out of the folder),
//! at most a few levels deep.

use std::path::{Component, Path, PathBuf};

use serde_json::{Value, json};

/// Files listed at most, newest first.
pub const MAX_OUTPUTS: usize = 200;
/// Folders gone into below the home, at most.
const MAX_DEPTH: usize = 4;
/// A file read whole, at most (bytes).
pub const MAX_READ_BYTES: u64 = 256 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub struct Output {
    /// Its path in the home, with `/` between folders.
    pub path: String,
    pub size: u64,
    /// When it was last written (epoch milliseconds).
    pub at: i64,
}

impl Output {
    pub fn to_json(&self) -> Value {
        json!({"path": self.path, "size": self.size, "at": self.at})
    }
}

fn hidden(name: &std::ffi::OsStr) -> bool {
    name.to_string_lossy().starts_with('.')
}

/// The home's folders of the companion's own working notes, not listed.
pub const NOTES: [&str; 1] = ["proactive"];

/// The files in `home`, newest first ([`MAX_OUTPUTS`] at most); none when
/// it does not exist.
pub fn list(home: &Path) -> Vec<Output> {
    let mut found = Vec::new();
    walk(home, home, 0, &mut found);
    found.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.path.cmp(&b.path)));
    found.truncate(MAX_OUTPUTS);
    found
}

fn walk(home: &Path, dir: &Path, depth: usize, found: &mut Vec<Output>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if hidden(&entry.file_name()) {
            continue;
        }
        // Not followed: a link is neither listed nor gone into.
        let Ok(meta) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if meta.is_dir() {
            let notes = depth == 0 && NOTES.iter().any(|n| entry.file_name() == *n);
            if depth < MAX_DEPTH && !notes {
                walk(home, &path, depth + 1, found);
            }
        } else if meta.is_file()
            && let Ok(meta) = entry.metadata()
            && let Ok(relative) = path.strip_prefix(home)
        {
            let at = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_millis() as i64);
            found.push(Output {
                path: relative
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy())
                    .collect::<Vec<_>>()
                    .join("/"),
                size: meta.len(),
                at,
            });
        }
    }
}

/// Why a file is not read.
#[derive(Debug, Clone, PartialEq)]
pub enum Refused {
    /// Not a path in the home (absolute, `..`, hidden, too deep).
    BadPath,
    /// No such regular file there (or a link).
    Missing,
    TooLarge,
    /// Not text.
    NotText,
}

/// The path `relative` names in `home`, when it is one that may be read.
fn inside(home: &Path, relative: &str) -> Option<PathBuf> {
    let relative = Path::new(relative);
    let mut path = home.to_path_buf();
    let mut depth = 0;
    for component in relative.components() {
        match component {
            Component::Normal(name) if !hidden(name) => {
                path.push(name);
                depth += 1;
            }
            _ => return None,
        }
    }
    (depth > 0 && depth <= MAX_DEPTH + 1).then_some(path)
}

/// The text of the file `relative` in `home`.
pub fn read(home: &Path, relative: &str) -> Result<String, Refused> {
    let path = inside(home, relative).ok_or(Refused::BadPath)?;
    // No link anywhere on the way: each folder and the file itself.
    let mut walked = home.to_path_buf();
    for component in Path::new(relative).components() {
        walked.push(component);
        let meta = std::fs::symlink_metadata(&walked).map_err(|_| Refused::Missing)?;
        if meta.file_type().is_symlink() {
            return Err(Refused::Missing);
        }
    }
    let meta = std::fs::symlink_metadata(&path).map_err(|_| Refused::Missing)?;
    if !meta.is_file() {
        return Err(Refused::Missing);
    }
    if meta.len() > MAX_READ_BYTES {
        return Err(Refused::TooLarge);
    }
    let bytes = std::fs::read(&path).map_err(|_| Refused::Missing)?;
    String::from_utf8(bytes).map_err(|_| Refused::NotText)
}

#[cfg(test)]
mod tests;
