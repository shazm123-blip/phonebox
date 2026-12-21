//! Local session discovery. Only inspect known account layouts, never account registries or credentials.
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};

// Copies can change between directory scans. Refresh mtimes before deduplication,
// preserving discovery order (primary home first) when the timestamps match.
pub(crate) fn newest_first<T: Clone>(
    candidates: &[T],
    path: impl Fn(&T) -> &Path,
    cutoff_ms: i64,
) -> Vec<(std::time::SystemTime, T, fs::Metadata)> {
    let mut recent: Vec<_> = candidates
        .iter()
        .filter_map(|candidate| {
            let meta = path(candidate).symlink_metadata().ok()?;
            let modified = meta.modified().ok()?;
            (meta.is_file() && super::system_time_to_epoch_ms(modified) > cutoff_ms)
                .then(|| (modified, candidate.clone(), meta))
        })
        .collect();
    recent.sort_by_key(|(modified, _, _)| std::cmp::Reverse(*modified));
    recent
}

const GLOBAL: &str = "Library/Application Support/CindyGlobal";
const LEGACY_CINDY: &str = "Library/Application Support/Cindy";

pub(crate) fn subdirs(parent: &Path, prefix: &str) -> Vec<PathBuf> {
    let mut dirs: Vec<_> = fs::read_dir(parent)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            e.file_name().to_str().is_some_and(|s| {
                s.starts_with(prefix)
                    && s.len() > prefix.len()
                    && (!prefix.is_empty() || !s.starts_with('.'))
            }) && e.file_type().is_ok_and(|t| t.is_dir())
        })
        .map(|e| e.path())
        .collect();
    dirs.sort();
    dirs
}

// Check each fixed path component before descending into an account.
pub(crate) fn directory(base: &Path, relative: &str) -> Option<PathBuf> {
    let mut path = base.to_owned();
    for part in Path::new(relative) {
        path.push(part);
        if !path.symlink_metadata().ok()?.is_dir() {
            return None;
        }
    }
    Some(path)
}

// Stable across restarts and changes to the set of active accounts. Never publish
// local paths, owner IDs, login names or a directory enumeration index.
pub(super) fn cindy_key(home: &Path, root: &Path) -> String {
    let relative = root.strip_prefix(home).unwrap_or(root);
    let digest = Sha256::digest(relative.as_os_str().as_encoded_bytes());
    format!("cindy-{}", hex::encode(&digest[..4]))
}

pub(crate) fn cindy_codex_roots(home: &Path) -> Vec<PathBuf> {
    cindy_codex_log_dirs(home, &["sessions"])
}

pub(crate) fn cindy_codex_log_dirs(home: &Path, dirs: &[&str]) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(global) = directory(home, GLOBAL) {
        if let Some(root) = directory(&global, "codex-home") {
            roots.extend(dirs.iter().filter_map(|dir| directory(&root, dir)));
        }
        if let Some(accounts) = directory(&global, "codex-accounts") {
            for account in subdirs(&accounts, "") {
                roots.extend(dirs.iter().filter_map(|dir| directory(&account, dir)));
            }
        }
    }
    for account in subdirs(home, ".codex-cindy-") {
        roots.extend(dirs.iter().filter_map(|dir| directory(&account, dir)));
    }
    roots
}

pub(crate) fn cindy_usage_ledger_files(home: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for base in [GLOBAL, LEGACY_CINDY] {
        let Some(owners) = directory(home, base).and_then(|g| directory(&g, "owners")) else {
            continue;
        };
        for owner in subdirs(&owners, "") {
            let p = owner.join("provider-usage-by-party.json");
            if p.symlink_metadata().is_ok_and(|m| m.is_file()) {
                files.push(p);
            }
        }
    }
    files
}

/// Collects Cindy's non-credential briefing watermark maps (`sessions: { <conv-uuid>: ... }`)
/// so Antigravity conversations run by Cindy inside `~/.gemini/antigravity-cli/brain` can be
/// attributed to Cindy without double-counting into external CLI usage.
pub(crate) fn cindy_agy_watermark_files(home: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for base in [GLOBAL, LEGACY_CINDY] {
        let Some(owners) = directory(home, base).and_then(|g| directory(&g, "owners")) else {
            continue;
        };
        for owner in subdirs(&owners, "") {
            let p = owner.join("plugin-engine-briefing-watermarks.json");
            if p.symlink_metadata().is_ok_and(|m| m.is_file()) {
                files.push(p);
            }
        }
    }
    files
}

pub(crate) fn cindy_antigravity_roots(home: &Path) -> Vec<(PathBuf, bool, String)> {
    let mut roots = Vec::new();
    let Some(owners) = directory(home, GLOBAL).and_then(|g| directory(&g, "owners")) else {
        return roots;
    };
    for owner in subdirs(&owners, "") {
        let Some(agy) = directory(
            &owner,
            "plugin-engine-accounts/_root__cindy-antigravity-acp/agy",
        ) else {
            continue;
        };
        for account in subdirs(&agy, "cindy-") {
            for (path, cli) in [
                (".gemini/antigravity", false),
                (".gemini/antigravity-cli", true),
            ] {
                if let Some(root) = directory(&account, path) {
                    roots.push((root, cli, cindy_key(home, &account)));
                }
            }
        }
    }
    roots
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sessions::SessionMonitor;
    use std::sync::Arc;
    use std::time::{Duration, SystemTime};

    struct Home(PathBuf);
    impl Home {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("pb-cindy-{}", pb_config::new_token()));
            fs::create_dir(&path).unwrap();
            Self(path)
        }

        fn monitor(&self, enabled: bool) -> Arc<SessionMonitor> {
            let config = self.0.join("config.json");
            fs::write(
                &config,
                format!(r#"{{"antigravity":{{"sessions":{enabled},"shareSessionTitles":false}}}}"#),
            )
            .unwrap();
            SessionMonitor::with_paths(
                Arc::new(pb_config::ConfigStore::new(config)),
                self.0.clone(),
                self.0.join(".codex/sessions"),
            )
        }

        fn cli(&self, owner: &str, account: &str) -> PathBuf {
            self.0.join(GLOBAL).join(format!(
                "owners/{owner}/plugin-engine-accounts/_root__cindy-antigravity-acp/agy/cindy-{account}/.gemini/antigravity-cli"
            ))
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn write(path: &Path, content: &str, age_secs: u64) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
        fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(SystemTime::now() - Duration::from_secs(age_secs))
            .unwrap();
    }

    fn rollout(root: &Path, file: &str, id: &str, age: u64) {
        let path = root.join(format!("sessions/2026/12/13/rollout-{file}.jsonl"));
        let meta = serde_json::json!({
            "type": "session_meta",
            "payload": {
                "id": id, "cwd": "/work/Example",
                "thread_source": if id == "review" { "guardian_review" } else { "user" }
            }
        });
        write(
            &path,
            &format!(
                "{meta}\n{{\"type\":\"event_msg\",\"payload\":{{\"type\":\"task_started\"}}}}\n"
            ),
            age,
        );
    }

    fn chat(root: &Path, id: &str, age: u64) {
        write(
            &root.join(format!(
                "brain/{id}/.system_generated/logs/transcript.jsonl"
            )),
            "{\"type\":\"USER_INPUT\",\"text\":\"private prompt\"}\n",
            age,
        );
    }

    #[test]
    fn codex_merges_accounts_by_thread_or_filename_and_rechecks_latest_copy() {
        let home = Home::new();
        let local = home.0.join(".codex");
        let account = home.0.join(".codex-cindy-first");
        let global = home.0.join(GLOBAL);
        rollout(&local, "original", "same", 300);
        rollout(&account, "renamed", "same", 1);
        rollout(&account, "review", "review", 0);
        rollout(&home.0.join(".codex-cindy-second"), "other", "other", 400);
        rollout(&global.join("codex-home"), "other", "other", 600);
        rollout(&global.join("codex-home"), "legacy", "legacy", 0);
        rollout(&global.join("codex-accounts/a"), "extra", "extra", 2);
        rollout(&global.join("codex-home"), "expired", "expired", 10801);
        let monitor = home.monitor(false);
        let rows = monitor.snapshot();
        assert_eq!(rows.len(), 4);
        assert!(
            rows.iter()
                .any(|s| s.id == "codex:rollout-renamed.jsonl" && s.status == "busy")
        );
        assert!(
            rows.iter()
                .any(|s| s.id == "codex:rollout-other.jsonl" && s.status == "idle")
        );
        assert!(rows.iter().any(|s| s.id == "codex:rollout-extra.jsonl"));
        assert!(rows.iter().any(|s| s.id == "codex:rollout-legacy.jsonl"));
        assert!(
            rows.iter()
                .all(|s| s.title.is_none() && s.project == "Example")
        );
        rollout(&local, "original", "same", 0);
        monitor.cache.lock().unwrap().last_refresh = None;
        let rows = monitor.snapshot();
        assert_eq!(rows.len(), 4);
        assert!(
            rows.iter()
                .any(|s| s.id == "codex:rollout-original.jsonl" && s.status == "busy")
        );
    }

    #[test]
    fn antigravity_uses_each_accounts_history_and_respects_switches_without_default_root() {
        let home = Home::new();
        let a = home.cli("one", "first");
        let b = home.cli("two", "second");
        chat(&a, "shared", 500);
        chat(&a, "first", 400);
        chat(&a, "expired", 10801);
        chat(&b, "shared", 1);
        chat(&b, "archived", 0);
        write(&b.join("annotations/archived.pbtxt"), "archived: true", 0);
        write(
            &b.join("annotations/shared.pbtxt"),
            "title: \"Private title\"",
            0,
        );
        write(
            &a.join("history.jsonl"),
            "{\"conversationId\":\"first\",\"workspace\":\"/a/First\"}\n{\"conversationId\":\"shared\",\"workspace\":\"/a/Old\"}\n",
            0,
        );
        write(
            &b.join("history.jsonl"),
            "{\"conversationId\":\"shared\",\"workspace\":\"/b/Second\"}\n",
            0,
        );
        let monitor = home.monitor(false);
        assert!(monitor.snapshot().is_empty());
        let set = |enabled, titles| {
            let (_, version) = monitor.config.get_live();
            let cfg =
                serde_json::json!({"antigravity":{"sessions":enabled,"shareSessionTitles":titles}});
            monitor
                .config
                .save_settings(&cfg.to_string(), Some(version), &[8765])
                .unwrap();
        };
        set(true, false);
        let rows = monitor.snapshot();
        assert_eq!(rows.len(), 2);
        assert!(
            rows.iter()
                .any(|s| s.id == "antigravity:first" && s.project == "First" && s.status == "idle")
        );
        assert!(
            rows.iter().any(|s| s.id == "antigravity:shared"
                && s.project == "Second"
                && s.status == "busy")
        );
        let feed = monitor.build_work_feed(false).to_string();
        for secret in [
            "Private title",
            "private prompt",
            "CindyGlobal",
            "cindy-second",
            "/b/Second",
        ] {
            assert!(!feed.contains(secret));
        }
        set(true, true);
        assert!(
            monitor
                .snapshot()
                .iter()
                .any(|s| s.title.as_deref() == Some("Private title"))
        );
        set(true, false);
        assert!(monitor.snapshot().iter().all(|s| s.title.is_none()));
        set(false, false);
        assert!(monitor.snapshot().is_empty());
    }

    #[test]
    fn account_keys_are_private_stable_and_follow_the_winning_copy() {
        let home = Home::new();
        let a = home.cli("one", "private-owner");
        let b = home.cli("two", "private-owner");
        chat(&a, "alpha", 1);
        chat(&a, "beta", 5);
        chat(&b, "beta", 2);
        chat(&a, "gamma", 2);
        chat(&home.0.join(".gemini/antigravity-cli"), "cli", 3);
        rollout(&home.0.join(".codex"), "local", "local", 1);
        let codex = home.0.join(".codex-cindy-private-codex");
        rollout(&codex, "one", "one", 0);
        let monitor = home.monitor(true);
        let rows = monitor.snapshot();
        let key = |id: &str| {
            rows.iter()
                .find(|s| s.id == id)
                .unwrap()
                .account_key
                .as_deref()
                .unwrap()
        };
        assert_eq!(key("antigravity:alpha"), key("antigravity:gamma"));
        assert_ne!(key("antigravity:alpha"), key("antigravity:beta"));
        assert_eq!(key("antigravity:cli"), "local-cli");
        assert_eq!(key("codex:rollout-local.jsonl"), "local");
        let first = key("codex:rollout-one.jsonl");
        assert!(first.starts_with("cindy-"));
        rollout(&home.0.join(".codex-cindy-earlier"), "two", "two", 1);
        let other = SessionMonitor::with_paths(
            monitor.config.clone(),
            home.0.clone(),
            codex.join("sessions"),
        );
        let refreshed = other.build_work_feed(false);
        let sessions = refreshed["sessions"].as_array().unwrap();
        let matched = sessions
            .iter()
            .find(|s| s["id"] == "codex:rollout-one.jsonl")
            .unwrap();
        assert_eq!(matched["accountKey"], first);
        assert!(!refreshed.to_string().contains("private-"));
    }

    #[test]
    fn discovery_picks_up_new_accounts_and_ignores_unrelated_or_linked_directories() {
        let home = Home::new();
        let monitor = home.monitor(true);
        assert!(monitor.snapshot().is_empty());
        let other = home.0.join(".codex-unrelated");
        rollout(&other, "hidden", "hidden", 1);
        std::os::unix::fs::symlink(&other, home.0.join(".codex-cindy-link")).unwrap();
        let actual = home.0.join(".codex-cindy-new");
        rollout(&actual, "new", "new", 1);
        std::os::unix::fs::symlink(other.join("sessions"), actual.join("sessions/link")).unwrap();
        let local = home.0.join(".gemini/antigravity");
        chat(&local, "duplicate", 600);
        chat(&home.cli("owner", "new"), "duplicate", 1);
        chat(
            &home.0.join("unrelated/.gemini/antigravity-cli"),
            "hidden",
            1,
        );
        {
            let mut cache = monitor.cache.lock().unwrap();
            cache.last_refresh = None;
            cache.last_discovery = None;
            cache.antigravity.clear();
        }
        let rows = monitor.snapshot();
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().any(|s| s.id == "codex:rollout-new.jsonl"));
        assert!(
            rows.iter()
                .any(|s| s.id == "antigravity:duplicate" && s.status == "busy")
        );
    }
}
