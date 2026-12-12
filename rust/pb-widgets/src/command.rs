//! Custom Command widget background runner (`agent/PhoneBox.Agent/CommandRunner.cs`).

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Read;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use pb_ai::time_util::now_epoch_ms;
use pb_config::ConfigStore;
use serde::Serialize;
use serde_json::Value;

const TIMEOUT: Duration = Duration::from_secs(20);
const MAX_STREAM_BYTES: usize = 65_536;
const MAX_OUTPUT_UTF16: usize = 4_000;
const MAX_COMMAND_CACHE: usize = 128;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandResult {
    pub output: String,
    pub at: i64,
    pub ok: bool,
    pub running: bool,
    pub duration_ms: f64,
}

struct State {
    cache: HashMap<String, CommandResult>,
    running: HashSet<String>,
}

pub struct CommandRunner {
    cfg: Arc<ConfigStore>,
    state: Arc<Mutex<State>>,
}

impl CommandRunner {
    pub fn new(cfg: Arc<ConfigStore>) -> Self {
        Self {
            cfg,
            state: Arc::new(Mutex::new(State {
                cache: HashMap::new(),
                running: HashSet::new(),
            })),
        }
    }

    /// `GET /api/widget/{page}/{widget}?force=...` (`CommandRunner.cs`).
    /// Returns `None` (`404`) if the enabled page/command widget does not exist.
    pub fn read(
        self: &Arc<Self>,
        page_id: &str,
        widget_id: &str,
        force: bool,
    ) -> Option<CommandResult> {
        let (live, _) = self.cfg.get_cached();
        let (command, interval_sec) = find_command_widget(&live, page_id, widget_id)?;

        let key = cache_key(page_id, widget_id, &command);
        let prefix = format!("{page_id}/{widget_id}:");
        let now = now_epoch_ms();

        let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        g.cache.retain(|k, _| !k.starts_with(&prefix) || k == &key);

        let cached = g.cache.get(&key).cloned();
        let stale = match &cached {
            None => true,
            Some(c) => now - c.at < 0 || now - c.at >= interval_sec * 1000,
        };

        let mut started = false;
        if (stale || force) && !command.trim().is_empty() && g.running.insert(key.clone()) {
            started = true;
            let runner = Arc::clone(self);
            let p_id = page_id.to_string();
            let w_id = widget_id.to_string();
            let cmd_s = command.clone();
            let k = key.clone();
            thread::spawn(move || {
                runner.execute_worker(p_id, w_id, cmd_s, k);
            });
        }
        let is_running = started || g.running.contains(&key);
        drop(g);

        match cached {
            Some(mut c) => {
                c.running = is_running;
                Some(c)
            }
            None => Some(CommandResult {
                output: if command.trim().is_empty() {
                    "(no command)".to_string()
                } else {
                    String::new()
                },
                at: 0,
                ok: true,
                running: is_running,
                duration_ms: 0.0,
            }),
        }
    }

    fn still_current(&self, page_id: &str, widget_id: &str, command: &str) -> bool {
        let (live, _) = self.cfg.get_cached();
        find_command_widget(&live, page_id, widget_id).is_some_and(|(cmd, _)| cmd == command)
    }

    fn execute_worker(&self, page_id: String, widget_id: String, command: String, key: String) {
        let finish = |res: Option<CommandResult>| {
            let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(r) = res
                && self.still_current(&page_id, &widget_id, &command)
            {
                if g.cache.len() >= MAX_COMMAND_CACHE
                    && !g.cache.contains_key(&key)
                    && let Some(oldest) = g
                        .cache
                        .iter()
                        .min_by_key(|(_, v)| v.at)
                        .map(|(k, _)| k.clone())
                {
                    g.cache.remove(&oldest);
                }
                g.cache.insert(key.clone(), r);
            }
            g.running.remove(&key);
        };

        if !self.still_current(&page_id, &widget_id, &command) {
            finish(None);
            return;
        }

        let res = run_shell_command(&command);
        finish(Some(res));
    }
}

fn cache_key(page_id: &str, widget_id: &str, command: &str) -> String {
    let mut h = DefaultHasher::new();
    command.hash(&mut h);
    format!("{page_id}/{widget_id}:{:x}", h.finish())
}

fn find_command_widget(
    cfg: &serde_json::Map<String, Value>,
    page_id: &str,
    widget_id: &str,
) -> Option<(String, i64)> {
    let pages = cfg.get("pages")?.as_array()?;
    let page = pages.iter().find(|p| {
        p.get("enabled").and_then(Value::as_bool) != Some(false)
            && p.get("id").and_then(Value::as_str) == Some(page_id)
    })?;
    let widget = page.get("widgets")?.as_array()?.iter().find(|w| {
        w.get("id").and_then(Value::as_str) == Some(widget_id)
            && w.get("type").and_then(Value::as_str) == Some("command")
    })?;
    let opts = widget.get("options").and_then(Value::as_object);
    let cmd_unix = opts
        .and_then(|o| o.get("commandUnix"))
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty());
    let cmd_win = opts
        .and_then(|o| o.get("command"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let cmd = cmd_unix.unwrap_or(cmd_win).to_string();
    let interval = opts
        .and_then(|o| o.get("interval"))
        .and_then(|v| {
            v.as_i64()
                .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
        })
        .unwrap_or(30)
        .clamp(5, 86_400);
    Some((cmd, interval))
}

fn run_shell_command(command: &str) -> CommandResult {
    let started = Instant::now();
    let home = pb_config::paths::home_dir();
    let workdir = if home.is_dir() {
        home
    } else {
        std::env::temp_dir()
    };

    let mut cmd = Command::new("/bin/zsh");
    cmd.args(["-lc", command])
        .current_dir(workdir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // Put child in its own process group so timeout kills the entire tree cleanly.
    unsafe {
        cmd.pre_exec(|| {
            libc::setpgid(0, 0);
            Ok(())
        });
    }

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            return CommandResult {
                output: e.to_string(),
                at: now_epoch_ms(),
                ok: false,
                running: false,
                duration_ms: started.elapsed().as_secs_f64() * 1000.0,
            };
        }
    };

    let pid = child.id() as libc::pid_t;
    let out_pipe = child.stdout.take();
    let err_pipe = child.stderr.take();
    let (out_tx, out_rx) = std::sync::mpsc::channel();
    let (err_tx, err_rx) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let _ = out_tx.send(read_stream_capped(out_pipe, MAX_STREAM_BYTES));
    });
    thread::spawn(move || {
        let _ = err_tx.send(read_stream_capped(err_pipe, MAX_STREAM_BYTES));
    });

    let deadline = started + TIMEOUT;
    let mut timed_out = false;
    let exit_code = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st.code().unwrap_or(-1),
            Ok(None) => {
                if Instant::now() >= deadline {
                    timed_out = true;
                    unsafe {
                        libc::kill(-pid, libc::SIGKILL);
                    }
                    let _ = child.kill();
                    let _ = child.wait();
                    break -1;
                }
                thread::sleep(Duration::from_millis(20));
            }
            Err(_) => {
                unsafe {
                    libc::kill(-pid, libc::SIGKILL);
                }
                let _ = child.kill();
                let _ = child.wait();
                break -1;
            }
        }
    };

    let duration_ms = (started.elapsed().as_secs_f64() * 1000.0 * 100.0).round() / 100.0;
    if timed_out {
        return CommandResult {
            output: "timed out after 20 s".to_string(),
            at: now_epoch_ms(),
            ok: false,
            running: false,
            duration_ms,
        };
    }

    let stdout_bytes = out_rx
        .recv_timeout(Duration::from_secs(1))
        .unwrap_or_default();
    let stderr_bytes = err_rx
        .recv_timeout(Duration::from_secs(1))
        .unwrap_or_default();

    let stdout = decode_capped_utf8(&stdout_bytes);
    let stderr = decode_capped_utf8(&stderr_bytes);
    let out_trimmed = stdout.trim_end();
    let err_trimmed = stderr.trim();
    let combined = if out_trimmed.is_empty() && !err_trimmed.is_empty() {
        err_trimmed
    } else {
        out_trimmed
    };

    CommandResult {
        output: truncate_utf16(combined, MAX_OUTPUT_UTF16),
        at: now_epoch_ms(),
        ok: exit_code == 0,
        running: false,
        duration_ms,
    }
}

fn read_stream_capped<R: Read>(pipe: Option<R>, max_bytes: usize) -> Vec<u8> {
    let Some(mut reader) = pipe else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                let rem = max_bytes.saturating_sub(out.len());
                if rem > 0 {
                    out.extend_from_slice(&buf[..n.min(rem)]);
                }
            }
            Err(_) => break,
        }
    }
    out
}

fn decode_capped_utf8(bytes: &[u8]) -> String {
    // Trim incomplete trailing UTF-8 sequence at cap boundary.
    let mut end = bytes.len();
    if end == MAX_STREAM_BYTES {
        for back in 1..=3 {
            if end < back {
                break;
            }
            let b = bytes[end - back];
            if (b & 0xc0) != 0x80 {
                let expected = if b < 0x80 {
                    1
                } else if (b & 0xe0) == 0xc0 {
                    2
                } else if (b & 0xf0) == 0xe0 {
                    3
                } else if (b & 0xf8) == 0xf0 {
                    4
                } else {
                    1
                };
                if back < expected {
                    end -= back;
                }
                break;
            }
        }
    }
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

pub fn truncate_utf16(s: &str, max_units: usize) -> String {
    let mut units = 0usize;
    for (idx, ch) in s.char_indices() {
        let w = ch.len_utf16();
        if units + w > max_units {
            let mut out = s[..idx].to_string();
            out.push('…');
            return out;
        }
        units += w;
    }
    s.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn runs_command_widget_asynchronously_and_caches_output() {
        let dir = std::env::temp_dir().join(format!("pb-cmd-{}", pb_config::new_token()));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg_path = dir.join("config.json");
        let cfg_json = json!({
            "pages": [{
                "id": "ops",
                "enabled": true,
                "widgets": [{
                    "id": "cmd1",
                    "type": "command",
                    "options": { "commandUnix": "echo hello-rust", "interval": 30 }
                }]
            }]
        });
        std::fs::write(&cfg_path, cfg_json.to_string()).unwrap();
        let store = Arc::new(ConfigStore::new(cfg_path));
        let runner = Arc::new(CommandRunner::new(store));

        assert!(runner.read("missing", "cmd1", false).is_none());
        let first = runner.read("ops", "cmd1", false).unwrap();
        assert!(first.running);

        let mut done = None;
        for _ in 0..40 {
            thread::sleep(Duration::from_millis(50));
            let cur = runner.read("ops", "cmd1", false).unwrap();
            if !cur.running && cur.at > 0 {
                done = Some(cur);
                break;
            }
        }
        let res = done.expect("command finished");
        assert!(res.ok);
        assert_eq!(res.output, "hello-rust");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
