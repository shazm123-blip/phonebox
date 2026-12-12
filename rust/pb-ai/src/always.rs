//! Port of `WorkBuddyAlways.cs`: per-workspace read-only tool "Always allow" store
//! (`~/.workbuddy/phonebox-always.json`) exposed to the local Settings UI via `/api/workbuddy/always`.

use std::collections::HashMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

use serde_json::{Map, Value, json};

pub const MAX_ENTRIES: usize = 256;
pub const FILE_NAME: &str = "phonebox-always.json";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Remembered {
    pub key: String,
    pub path: String,
    pub tool: String,
    pub allowed_at: i64,
}

/// Fail-closed read-only tool allowlist matching `WorkBuddyAlways.IsAlwaysTool`.
pub fn is_always_tool(tool: &str) -> bool {
    matches!(tool, "Read" | "Glob" | "Grep" | "LS" | "TodoWrite")
}

/// Normalizes a fully-qualified workspace path for macOS/Unix (case-sensitive, `.`/`..` resolved,
/// no trailing `/`, rejects relative paths, leading-whitespace paths, and root `/`).
pub fn workspace_key(cwd: &str) -> Option<String> {
    if !cwd.starts_with('/') {
        return None;
    }
    let mut normalized = PathBuf::new();
    for comp in Path::new(cwd).components() {
        match comp {
            Component::RootDir => normalized.push("/"),
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            Component::Normal(seg) => normalized.push(seg),
            Component::Prefix(_) => return None,
        }
    }
    let s = normalized.to_string_lossy();
    let stripped = s.trim_end_matches('/');
    if stripped.is_empty() || stripped.ends_with(':') {
        return None;
    }
    Some(stripped.to_string())
}

pub fn key(cwd: &str, tool: &str) -> Option<String> {
    workspace_key(cwd).map(|w| format!("{w}|{tool}"))
}

pub fn rememberable(cwd: &str, tool: &str) -> bool {
    is_always_tool(tool) && workspace_key(cwd).is_some()
}

/// Checks whether `(cwd, tool)` has been saved under WorkBuddy "Always allow" (`WorkBuddyAlways.IsAlways`).
pub fn is_always(cwd: &str, tool: &str, home_dir: Option<&Path>) -> bool {
    if !rememberable(cwd, tool) {
        return false;
    }
    let Some(k) = key(cwd, tool) else {
        return false;
    };
    let Some(file) = store_path(home_dir) else {
        return false;
    };
    read_entries(&file).is_some_and(|entries| entries.contains_key(&k))
}

fn store_path(home_dir: Option<&Path>) -> Option<PathBuf> {
    let home = match home_dir {
        Some(h) => h.to_path_buf(),
        None => std::env::var_os("HOME").map(PathBuf::from)?,
    };
    if home.as_os_str().is_empty() {
        return None;
    }
    Some(home.join(".workbuddy").join(FILE_NAME))
}

fn read_entries(file: &Path) -> Option<HashMap<String, Remembered>> {
    let text = match fs::read_to_string(file) {
        Ok(s) => s,
        Err(e) if e.kind() == ErrorKind::NotFound => return Some(HashMap::new()),
        Err(_) => return None,
    };
    let mut out = HashMap::new();
    let Ok(Value::Object(obj)) = serde_json::from_str::<Value>(&text) else {
        return Some(out);
    };
    for (k, v) in obj {
        let Some(entry_obj) = v.as_object() else {
            continue;
        };
        let Some(tool) = entry_obj
            .get("tool")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let Some(allowed_at) = entry_obj.get("allowedAt").and_then(Value::as_i64) else {
            continue;
        };
        let path = entry_obj
            .get("path")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| {
                k.rfind('|')
                    .map(|idx| k[..idx].to_string())
                    .unwrap_or_default()
            });
        if !rememberable(&path, tool) || key(&path, tool).as_deref() != Some(k.as_str()) {
            continue;
        }
        out.insert(
            k.clone(),
            Remembered {
                key: k,
                path,
                tool: tool.to_string(),
                allowed_at,
            },
        );
    }
    trim_entries(&mut out);
    Some(out)
}

fn trim_entries(entries: &mut HashMap<String, Remembered>) {
    if entries.len() <= MAX_ENTRIES {
        return;
    }
    let mut ordered: Vec<(String, i64)> = entries
        .iter()
        .map(|(k, v)| (k.clone(), v.allowed_at))
        .collect();
    ordered.sort_by_key(|(_, ts)| *ts);
    let drop_n = entries.len() - MAX_ENTRIES;
    for (k, _) in ordered.into_iter().take(drop_n) {
        entries.remove(&k);
    }
}

fn write_entries(file: &Path, entries: &HashMap<String, Remembered>) -> bool {
    let mut obj = Map::new();
    for (k, e) in entries {
        obj.insert(
            k.clone(),
            json!({
                "allowedAt": e.allowed_at,
                "tool": e.tool,
                "path": e.path,
            }),
        );
    }
    let tmp = file.with_extension("json.tmp");
    let serialized = match serde_json::to_string_pretty(&Value::Object(obj)) {
        Ok(s) => s,
        Err(_) => return false,
    };
    if pb_config::paths::write_all_private(&tmp, serialized.as_bytes()).is_err() {
        let _ = fs::remove_file(&tmp);
        return false;
    }
    if fs::rename(&tmp, file).is_err() {
        let _ = fs::remove_file(&tmp);
        return false;
    }
    true
}

fn delete_file(file: &Path) -> bool {
    match fs::remove_file(file) {
        Ok(()) => true,
        Err(e) if e.kind() == ErrorKind::NotFound => true,
        Err(_) => false,
    }
}

fn project_name(path: &str) -> String {
    Path::new(path)
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(path)
        .to_string()
}

/// Returns `{"entries": [...]}` newest-first for `GET /api/workbuddy/always`, or `None` if unreadable.
pub fn for_settings(home_dir: Option<&Path>) -> Option<Value> {
    let Some(file) = store_path(home_dir) else {
        return Some(json!({ "entries": [] }));
    };
    let map = read_entries(&file)?;
    let mut list: Vec<Remembered> = map.into_values().collect();
    list.sort_by_key(|item| std::cmp::Reverse(item.allowed_at));
    let entries: Vec<Value> = list
        .into_iter()
        .map(|e| {
            json!({
                "key": e.key,
                "name": project_name(&e.path),
                "path": e.path,
                "tool": e.tool,
                "allowedAt": e.allowed_at,
            })
        })
        .collect();
    Some(json!({ "entries": entries }))
}

/// Forgets one remembered pair by key, or deletes the entire file when `key` is `None`.
pub fn forget_from_settings(target_key: Option<&str>, home_dir: Option<&Path>) -> bool {
    let Some(file) = store_path(home_dir) else {
        return true;
    };
    match target_key {
        None => delete_file(&file),
        Some(k) => {
            let Some(mut entries) = read_entries(&file) else {
                return false;
            };
            if entries.remove(k).is_none() {
                return true;
            }
            if entries.is_empty() {
                delete_file(&file)
            } else {
                write_entries(&file, &entries)
            }
        }
    }
}

/// Remembers a workspace+tool pair on disk (used by WorkBuddy approval flows and tests).
pub fn remember(cwd: &str, tool: &str, allowed_at: i64, home_dir: Option<&Path>) -> bool {
    if !rememberable(cwd, tool) {
        return false;
    }
    let Some(file) = store_path(home_dir) else {
        return false;
    };
    let Some(k) = key(cwd, tool) else {
        return false;
    };
    let Some(mut entries) = read_entries(&file) else {
        return false;
    };
    entries.insert(
        k.clone(),
        Remembered {
            key: k,
            path: cwd.to_string(),
            tool: tool.to_string(),
            allowed_at,
        },
    );
    trim_entries(&mut entries);
    write_entries(&file, &entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workbuddy_always_roundtrip_and_fail_closed() {
        let tmp = std::env::temp_dir().join(format!("pb-wb-always-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).expect("mkdir");

        // Missing file returns empty entries
        assert_eq!(for_settings(Some(&tmp)), Some(json!({ "entries": [] })));

        // Non-read-only tool or relative path refused
        assert!(!remember("/tmp/ws", "Bash", 1000, Some(&tmp)));
        assert!(!remember("relative/ws", "Read", 1000, Some(&tmp)));
        assert!(!remember("/", "Read", 1000, Some(&tmp)));

        // Valid read-only tools persisted newest-first
        assert!(remember("/tmp/alpha", "Read", 1000, Some(&tmp)));
        assert!(remember("/tmp/beta", "Grep", 2000, Some(&tmp)));
        let listed = for_settings(Some(&tmp)).expect("listed");
        let arr = listed["entries"].as_array().expect("entries array");
        assert_eq!(arr.len(), 2);
        assert_eq!(arr[0]["tool"], "Grep");
        assert_eq!(arr[0]["name"], "beta");
        assert_eq!(arr[1]["tool"], "Read");

        // Forget one
        assert!(forget_from_settings(Some("/tmp/beta|Grep"), Some(&tmp)));
        assert_eq!(
            for_settings(Some(&tmp)).unwrap()["entries"]
                .as_array()
                .unwrap()
                .len(),
            1
        );

        // Forget all
        assert!(forget_from_settings(None, Some(&tmp)));
        assert_eq!(for_settings(Some(&tmp)), Some(json!({ "entries": [] })));
        let _ = fs::remove_dir_all(&tmp);
    }
}
