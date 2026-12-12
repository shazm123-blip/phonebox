//! Settings persistence and destination-aware secret restoration.
use super::*;

fn norm_endpoint_url(raw: &str) -> String {
    let trimmed = raw.trim();
    let Some((sc, rest)) = trimmed.split_once("://") else {
        return trimmed.trim_end_matches('/').to_string();
    };
    let scl = sc.to_ascii_lowercase();
    // Split authority from path/query/fragment at the first '/', '?', or '#'
    let auth_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let auth = &rest[..auth_end];
    let tail = &rest[auth_end..];
    let path_end = tail.find(['?', '#']).unwrap_or(tail.len());
    let path = tail[..path_end].trim_end_matches('/');
    let qf = &tail[path_end..];

    // Keep userinfo case-sensitive, lowercase host, strip default ports
    let (userinfo, hostport) = match auth.rsplit_once('@') {
        Some((ui, hp)) => (Some(ui), hp),
        None => (None, auth),
    };
    let mut hp = hostport.to_ascii_lowercase();
    if (scl == "https" || scl == "wss") && hp.ends_with(":443") {
        hp.truncate(hp.len() - 4);
    } else if (scl == "http" || scl == "ws") && hp.ends_with(":80") {
        hp.truncate(hp.len() - 3);
    }
    match userinfo {
        Some(ui) => format!("{scl}://{ui}@{hp}{path}{qf}"),
        None => format!("{scl}://{hp}{path}{qf}"),
    }
}

// Names can change and rows can be reordered. Never transfer a credential to another host.
fn same_destination(section: &str, row: &Map<String, Value>, old: &Value) -> bool {
    let Some(old) = old.as_object() else {
        return false;
    };
    fn text<'a>(m: &'a Map<String, Value>, key: &str) -> &'a str {
        m.get(key).and_then(Value::as_str).unwrap_or("").trim()
    }
    if text(row, "host").is_empty() || !text(row, "host").eq_ignore_ascii_case(text(old, "host")) {
        return false;
    }
    if section == "bambu" {
        return !text(row, "serial").is_empty()
            && text(row, "serial").eq_ignore_ascii_case(text(old, "serial"));
    }
    let tls = |m: &Map<String, Value>| m.get("startTls").and_then(Value::as_bool).unwrap_or(false);
    let port = |m: &Map<String, Value>| {
        m.get("port")
            .and_then(Value::as_u64)
            .filter(|n| (1..=65535).contains(n))
            .unwrap_or(match section {
                "klipper" => 7125,
                "octoPrint" => 80,
                _ if tls(m) => 143,
                _ => 993,
            })
    };
    port(row) == port(old)
        && (section != "mail"
            || (tls(row) == tls(old) && text(row, "username") == text(old, "username")))
}

/// Restores omitted secrets and write-only credentials from the previously saved config
/// when `PUT /api/settings` submits a redacted copy (`SettingsSecrets.Restore`).
fn restore_omitted_secrets(
    merged: &mut Map<String, Value>,
    incoming: &Map<String, Value>,
    existing: &Map<String, Value>,
) {
    for (section, list, secret, flag) in ROW_SECRETS {
        let old = existing
            .get(section)
            .and_then(|s| s.get(list))
            .and_then(Value::as_array);
        if let Some(rows) = merged
            .get_mut(section)
            .and_then(|s| s.get_mut(list))
            .and_then(Value::as_array_mut)
        {
            for row in rows {
                let Some(obj) = row.as_object_mut() else {
                    continue;
                };
                obj.shift_remove(flag);
                if obj.get(secret).is_some_and(|v| !v.is_null()) {
                    continue;
                }
                let Some(old) = old else { continue };
                let matching = old
                    .iter()
                    .filter(|candidate| same_destination(section, obj, candidate));
                let mut matches = matching.peekable();
                let Some(first) = matches.next() else {
                    continue;
                };
                let saved = if matches.peek().is_none() {
                    Some(first)
                } else {
                    let want_name = obj.get("name").and_then(Value::as_str).unwrap_or("");
                    std::iter::once(first)
                        .chain(matches)
                        .find(|v| {
                            v.get("name")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .eq_ignore_ascii_case(want_name)
                        })
                        .or(Some(first))
                };
                if let Some(value) = saved.and_then(|v| v.get(secret)).and_then(Value::as_str) {
                    obj.insert(secret.to_string(), json!(value));
                }
            }
        }
    }
    let restore_field = |merged: &mut Map<String, Value>,
                         incoming: &Map<String, Value>,
                         existing: &Map<String, Value>,
                         section: &str,
                         field: &str,
                         flag: Option<&str>| {
        if let Some(flag_name) = flag
            && let Some(Value::Object(sec)) = merged.get_mut(section)
        {
            sec.shift_remove(flag_name);
        }
        let incoming_val = find_ci(incoming, section)
            .and_then(Value::as_object)
            .and_then(|s| find_ci(s, field))
            .and_then(Value::as_str);
        if let Some(s) = incoming_val {
            // Non-empty incoming secret keeps it; explicit empty/whitespace clears it.
            if s.trim().is_empty()
                && section != "mqtt"
                && let Some(Value::Object(sec)) = merged.get_mut(section)
            {
                sec.shift_remove(field);
            }
            return;
        }
        // Compare destinations on `merged` (already last-wins normalized!) vs `existing`
        // so duplicate case-variant JSON keys in `incoming` can never bypass host isolation.
        if section == "gitea" {
            let norm_host = |m: &Map<String, Value>| -> Option<String> {
                let raw = find_ci(m, "gitea")
                    .and_then(Value::as_object)
                    .and_then(|s| find_ci(s, "host"))
                    .and_then(Value::as_str)?
                    .trim();
                if !raw.contains("://") {
                    return None;
                }
                Some(norm_endpoint_url(raw))
            };
            if norm_host(merged) != norm_host(existing) {
                return;
            }
        }
        // Home Assistant, Jellyfin, OBS, Plex, and Immich secrets never transfer when the target URL changes (SettingsSecrets.SameAddress).
        let url_field = match (section, field) {
            ("homeAssistant", _) | ("jellyfin", _) | ("obs", _) => Some("url"),
            ("controls", "plexToken") => Some("plexUrl"),
            ("photos", "immichKey") => Some("immichUrl"),
            _ => None,
        };
        if let Some(uf) = url_field {
            let default_url = if section == "obs" {
                "ws://127.0.0.1:4455"
            } else {
                ""
            };
            let norm_url = |m: &Map<String, Value>| -> String {
                let raw = find_ci(m, section)
                    .and_then(Value::as_object)
                    .and_then(|s| find_ci(s, uf))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(default_url);
                norm_endpoint_url(raw)
            };
            if norm_url(merged) != norm_url(existing) {
                return;
            }
        }
        // MQTT password never transfers to a different broker (MqttConfig.SameBroker).
        if section == "mqtt" {
            let broker_key = |m: &Map<String, Value>| {
                let obj = find_ci(m, "mqtt").and_then(Value::as_object);
                let s = |k: &str| {
                    obj.and_then(|o| find_ci(o, k))
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .unwrap_or("")
                        .to_string()
                };
                let port = obj
                    .and_then(|o| find_ci(o, "port"))
                    .and_then(Value::as_i64)
                    .filter(|&p| (1..=65535).contains(&p))
                    .unwrap_or(1883);
                let transport = if s("transport").eq_ignore_ascii_case("websocket") {
                    "websocket".to_string()
                } else {
                    "tcp".to_string()
                };
                let ws_path = {
                    let p = s("webSocketPath");
                    if p.is_empty() {
                        "/mqtt".to_string()
                    } else if p.starts_with('/') {
                        p
                    } else {
                        format!("/{p}")
                    }
                };
                let tls =
                    obj.and_then(|o| find_ci(o, "tls")).and_then(Value::as_bool) == Some(true);
                (
                    s("host").to_ascii_lowercase(),
                    port,
                    s("username"),
                    transport,
                    ws_path,
                    tls,
                )
            };
            if broker_key(merged) != broker_key(existing) {
                return;
            }
        }
        if let Some(old_val) = existing
            .get(section)
            .and_then(Value::as_object)
            .and_then(|s| s.get(field))
            .filter(|v| v.as_str().is_some_and(|s| !s.is_empty()))
            .cloned()
        {
            let sec = merged
                .entry(section.to_string())
                .or_insert_with(|| Value::Object(Map::new()));
            if let Value::Object(sm) = sec {
                sm.insert(field.to_string(), old_val);
            }
        }
    };

    for &(section, field) in SECRET_FIELDS {
        restore_field(merged, incoming, existing, section, field, None);
    }
    for &(section, field, flag) in WRITE_ONLY_FIELDS {
        restore_field(merged, incoming, existing, section, field, Some(flag));
    }
}

impl ConfigStore {
    /// Persists generated `lan.token` and `lan.webhookToken` to disk if missing, keeping Wi-Fi
    /// tokens stable across restarts (`ConfigStore.PersistGenerated`, `Config.cs:2185-2205`).
    pub fn persist_generated(&self) -> std::io::Result<()> {
        let mut cache = self.gate.write().unwrap_or_else(|e| e.into_inner());
        let raw = match fs::read_to_string(&self.path) {
            Ok(raw) => raw,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
        };
        let Ok(Value::Object(mut cfg)) = serde_json::from_str(&jsonc::strip_jsonc(&raw)) else {
            return Ok(());
        };
        // Only patch missing credentials, never rewrite layouts through normalization.
        let name = cfg
            .keys()
            .find(|k| k.eq_ignore_ascii_case("lan"))
            .cloned()
            .unwrap_or_else(|| "lan".into());
        let Some(lan) = cfg.entry(name).or_insert_with(|| json!({})).as_object_mut() else {
            return Ok(());
        };
        let mut changed = false;
        for name in ["token", "webhookToken"] {
            if !find_ci(lan, name)
                .and_then(Value::as_str)
                .is_some_and(|s| !s.trim().is_empty())
            {
                lan.retain(|k, _| !k.eq_ignore_ascii_case(name));
                lan.insert(name.into(), json!(new_token()));
                changed = true;
            }
        }
        if !changed {
            return Ok(());
        }
        let serialized = jsonc::to_dotnet_json(&Value::Object(cfg), true, false);
        let tmp = self.path.with_extension("json.tmp");
        paths::write_all_private(&tmp, serialized.as_bytes())?;
        if let Err(error) = fs::rename(&tmp, &self.path) {
            let _ = fs::remove_file(&tmp);
            return Err(error);
        }
        *cache = None;
        drop(cache);
        self.notify_changed();
        Ok(())
    }

    /// Validates and saves `PUT /api/settings`.
    pub fn save_settings(
        &self,
        body: &str,
        expected_version: Option<i64>,
        our_ports: &[u16],
    ) -> Result<i64, (u16, String)> {
        if let Some(port_err) = endpoint::save_error(body, our_ports) {
            return Err((400, port_err));
        }
        let cleaned = jsonc::strip_jsonc(body);
        let parsed: Value = serde_json::from_str(&cleaned).map_err(|e| {
            (
                400,
                format!(
                    "Invalid JSON: {}",
                    jsonc::format_dotnet_json_error(&cleaned, &e)
                ),
            )
        })?;
        let Some(obj) = parsed.as_object() else {
            return Err((400, "Settings must be a JSON object".to_string()));
        };

        let mut cache = self.gate.write().unwrap_or_else(|e| e.into_inner());
        let current_version = paths::file_mtime_dotnet_ticks(&self.path);
        if let Some(exp) = expected_version
            && exp != current_version
        {
            return Err((409, CONFLICT_ERROR.to_string()));
        }

        let existing = match cache.as_ref() {
            Some((cached_ticks, arc)) if *cached_ticks == current_version => (**arc).clone(),
            _ => load_normalized_config(&self.path).0,
        };
        let mut merged = default_config_object();
        merge_object(&mut merged, obj);
        normalize_credentials(&mut merged);
        restore_omitted_secrets(&mut merged, obj, &existing);
        ensure_lan_tokens(&mut merged);
        if let Some(err) = validate_merged_settings(&merged) {
            return Err((400, err));
        }
        normalize_display_tier2(&mut merged);
        let pages = normalize_pages(merged.get("pages"));
        merged.insert("pages".to_string(), pages);
        let shortcuts = normalize_shortcuts(merged.get("shortcuts"));
        merged.insert("shortcuts".to_string(), shortcuts);
        let live_page_ids: Vec<String> = merged
            .get("pages")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|p| p.get("id").and_then(Value::as_str).map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let mut val = Value::Object(merged);
        strip_nulls_in_place(&mut val);
        let serialized = jsonc::to_dotnet_json(&val, true, false);

        let prev_mtime = fs::metadata(&self.path).and_then(|m| m.modified()).ok();
        if let Ok(prev_raw) = fs::read(&self.path) {
            let bak = PathBuf::from(format!("{}.bak", self.path.display()));
            let _ = paths::write_all_private(&bak, &prev_raw);
        }
        let tmp = self.path.with_extension("json.tmp");
        paths::write_all_private(&tmp, serialized.as_bytes())
            .map_err(|e| (500, format!("Could not write settings: {e}")))?;
        fs::rename(&tmp, &self.path)
            .map_err(|e| (500, format!("Could not replace settings: {e}")))?;
        if let Some(prev) = prev_mtime
            && let Ok(now_m) = fs::metadata(&self.path).and_then(|m| m.modified())
            && now_m <= prev
            && let Ok(f) = fs::OpenOptions::new().write(true).open(&self.path)
        {
            let _ = f.set_modified(prev + std::time::Duration::from_millis(1));
        }
        let new_ticks = paths::file_mtime_dotnet_ticks(&self.path);
        let mut cached_map = match val {
            Value::Object(m) => m,
            _ => unreachable!(),
        };
        if let Some(repo) = cached_map
            .get_mut("updates")
            .and_then(|u| u.get_mut("repo"))
            && repo
                .as_str()
                .is_some_and(|r| r.trim().eq_ignore_ascii_case("ersinkoc/phonebox"))
        {
            *repo = json!(paths::UPDATE_REPO);
        }
        *cache = Some((new_ticks, std::sync::Arc::new(cached_map)));
        drop(cache);
        self.page_pictures.cleanup(&live_page_ids);
        self.notify_changed();
        Ok(new_ticks)
    }

    /// Advances `config.json` mtime monotonically without rewriting its contents (`ConfigStore.Touch`,
    /// `Config.cs:1584-1597`) and returns the new `.NET` mtime ticks.
    pub fn touch(&self) -> i64 {
        let mut cache = self.gate.write().unwrap_or_else(|e| e.into_inner());
        let before = fs::metadata(&self.path).and_then(|m| m.modified()).ok();
        let now = std::time::SystemTime::now();
        let target = match before {
            Some(prev) if now <= prev => prev + std::time::Duration::from_millis(1),
            _ => now,
        };
        if let Ok(f) = fs::OpenOptions::new().write(true).open(&self.path) {
            let _ = f.set_modified(target);
        } else if let Ok(raw) = fs::read(&self.path) {
            let _ = fs::write(&self.path, raw);
        }
        let new_ticks = paths::file_mtime_dotnet_ticks(&self.path);
        if let Some((ticks, _)) = cache.as_mut() {
            *ticks = new_ticks;
        }
        drop(cache);
        self.notify_changed();
        new_ticks
    }

    pub fn config_dir(&self) -> PathBuf {
        self.path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(paths::config_dir)
    }
}

#[cfg(test)]
mod tests;
