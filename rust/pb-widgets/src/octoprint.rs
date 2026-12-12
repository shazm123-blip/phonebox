//! OctoPrint 3D printer monitor (`OctoPrintConfig.cs`, `OctoPrintMonitor.cs`).
//! Reuses `klipper.rs` local-only HTTP transport and `KlipperPrinterStatus`/`KlipperJob` DTOs.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pb_config::ConfigStore;
use serde::Serialize;
use serde_json::{Map, Value, json};
use tokio::sync::watch;

use crate::klipper::{
    KlipperJob, KlipperPrinter, KlipperPrinterStatus, KlipperTool, clean_gcode_filename,
    clean_text_max, json_f64, local_http_get_json, local_http_get_raw, now_epoch_ms,
    parse_klipper_config, printer_wanted, resolve_test_printer, round1, wanted_printer_names,
};

pub const OCTOPRINT_DEFAULT_PORT: u16 = 80;
const CONFIG_CHECK: Duration = Duration::from_secs(1);
const POLL_EVERY: Duration = Duration::from_secs(5);
const FIRST_RETRY: Duration = Duration::from_secs(5);
const MAX_RETRY: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OctoPrintTestResult {
    pub ok: bool,
    pub error_kind: Option<String>,
    pub version: Option<String>,
    pub state: Option<String>,
}

fn map_octoprint_status(
    raw_state: Option<&str>,
    has_file: bool,
    completion: Option<f64>,
) -> String {
    let Some(s) = raw_state.map(str::trim).filter(|s| !s.is_empty()) else {
        return "offline".to_string();
    };
    let lc = s.to_ascii_lowercase();
    if lc.starts_with("error") || lc.contains("after error") {
        "error".to_string()
    } else if lc.starts_with("paus") {
        "paused".to_string()
    } else if lc.starts_with("cancel") {
        "cancelled".to_string()
    } else if lc.starts_with("printing")
        || lc.starts_with("starting")
        || lc.starts_with("resuming")
        || lc.starts_with("finishing")
        || lc.starts_with("sending")
        || lc.starts_with("transferring")
    {
        "printing".to_string()
    } else if lc.starts_with("operational") || lc.starts_with("ready") {
        if has_file && completion.is_some_and(|c| c >= 100.0) {
            "complete".to_string()
        } else {
            "standby".to_string()
        }
    } else {
        "offline".to_string()
    }
}

pub fn parse_octoprint_report(
    job_doc: &Value,
    printer_doc: Option<&Value>,
    seen_ms: i64,
) -> Result<KlipperJob, &'static str> {
    let jo = job_doc.as_object().ok_or("notOctoPrint")?;
    let job_obj = jo.get("job").and_then(Value::as_object);
    let prog = jo.get("progress").and_then(Value::as_object);
    let file_obj = job_obj
        .and_then(|j| j.get("file"))
        .and_then(Value::as_object);

    let raw_file = file_obj
        .and_then(|f| f.get("display").and_then(Value::as_str))
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            file_obj
                .and_then(|f| f.get("name").and_then(Value::as_str))
                .filter(|s| !s.trim().is_empty())
        })
        .or_else(|| {
            file_obj
                .and_then(|f| f.get("path").and_then(Value::as_str))
                .filter(|s| !s.trim().is_empty())
        });
    let file = clean_gcode_filename(raw_file);
    let completion = prog.and_then(|p| json_f64(p.get("completion")));
    let raw_state = jo.get("state").and_then(Value::as_str);

    let status = if printer_doc.is_none() {
        "offline".to_string()
    } else {
        map_octoprint_status(raw_state, file.is_some(), completion)
    };

    let percent = if matches!(status.as_str(), "standby" | "offline") {
        None
    } else {
        completion.map(|c| c.clamp(0.0, 100.0).floor() as i64)
    };

    let elapsed_raw = prog.and_then(|p| json_f64(p.get("printTime")));
    let elapsed_sec = elapsed_raw.filter(|&e| e >= 0.0).map(|e| e.round() as i64);

    let remaining_sec = if matches!(status.as_str(), "printing" | "paused") {
        let left = prog
            .and_then(|p| json_f64(p.get("printTimeLeft")))
            .filter(|&v| v >= 0.0)
            .or_else(|| match (completion, elapsed_raw) {
                (Some(c), Some(el)) if c > 1.0 && c < 100.0 && el > 0.0 => {
                    Some(el * (100.0 - c) / c)
                }
                _ => None,
            });
        left.map(|v| v.max(0.0).round() as i64)
    } else {
        None
    };
    let remaining_at = remaining_sec.map(|_| seen_ms);

    let message = if status == "error" {
        let raw = jo
            .get("error")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .or(raw_state);
        clean_text_max(raw, 160)
    } else {
        None
    };

    let temp_obj = printer_doc
        .and_then(|d| d.get("temperature"))
        .and_then(Value::as_object);
    let bed = temp_obj
        .and_then(|t| t.get("bed"))
        .and_then(Value::as_object)
        .and_then(|b| json_f64(b.get("actual")))
        .and_then(round1);
    let bed_target = temp_obj
        .and_then(|t| t.get("bed"))
        .and_then(Value::as_object)
        .and_then(|b| json_f64(b.get("target")))
        .and_then(round1);
    let chamber = temp_obj
        .and_then(|t| t.get("chamber"))
        .and_then(Value::as_object)
        .and_then(|c| json_f64(c.get("actual")))
        .and_then(round1);

    let mut tools = Vec::new();
    if let Some(tmap) = temp_obj {
        for idx in 0..8usize {
            let key = format!("tool{idx}");
            let Some(to) = tmap.get(&key).and_then(Value::as_object) else {
                continue;
            };
            let Some(actual) = json_f64(to.get("actual")).and_then(round1) else {
                continue;
            };
            let target = json_f64(to.get("target")).and_then(round1);
            tools.push(KlipperTool {
                index: idx,
                temp: actual,
                target,
                color: None,
                material: None,
                active: false,
            });
        }
    }

    Ok(KlipperJob {
        status,
        percent,
        remaining_sec,
        remaining_at,
        elapsed_sec,
        layer: None,
        layers: None,
        file,
        message,
        bed,
        bed_target,
        chamber,
        tools,
    })
}

struct OctoLink {
    signature: String,
    state: String,
    error_kind: Option<String>,
    updated: Option<i64>,
    job: Option<KlipperJob>,
    cancel_tx: watch::Sender<bool>,
}

pub struct OctoPrintMonitor {
    cfg: Arc<ConfigStore>,
    links: Arc<Mutex<HashMap<String, OctoLink>>>,
}

impl OctoPrintMonitor {
    pub fn new(cfg: Arc<ConfigStore>) -> Self {
        Self {
            cfg,
            links: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// `GET /api/octoprint`.
    pub fn snapshot_json(&self) -> Value {
        let (live, _) = self.cfg.get_cached();
        let (enabled, printers) = parse_klipper_config(&live, "octoPrint", OCTOPRINT_DEFAULT_PORT);
        let guard = self.links.lock().unwrap_or_else(|e| e.into_inner());
        let list: Vec<KlipperPrinterStatus> = printers
            .into_iter()
            .map(|p| {
                if !enabled {
                    return KlipperPrinterStatus {
                        name: p.name,
                        state: "off".to_string(),
                        error_kind: None,
                        updated: None,
                        job: None,
                    };
                }
                let sig = p.signature();
                match guard.get(&p.name) {
                    Some(link) if link.signature == sig => KlipperPrinterStatus {
                        name: p.name,
                        state: link.state.clone(),
                        error_kind: link.error_kind.clone(),
                        updated: link.updated,
                        job: link.job.clone(),
                    },
                    Some(_) => KlipperPrinterStatus {
                        name: p.name,
                        state: "connecting".to_string(),
                        error_kind: None,
                        updated: None,
                        job: None,
                    },
                    None => KlipperPrinterStatus {
                        name: p.name,
                        state: "off".to_string(),
                        error_kind: None,
                        updated: None,
                        job: None,
                    },
                }
            })
            .collect();
        json!({ "enabled": enabled, "printers": list })
    }

    /// `POST /api/octoprint/test` (local-only).
    pub async fn test_printer(&self, sent: &Map<String, Value>) -> OctoPrintTestResult {
        let (live, _) = self.cfg.get_cached();
        let (_, stored) = parse_klipper_config(&live, "octoPrint", OCTOPRINT_DEFAULT_PORT);
        let printer = match resolve_test_printer(sent, &stored, OCTOPRINT_DEFAULT_PORT) {
            Ok(p) => p,
            Err(ek) => {
                return OctoPrintTestResult {
                    ok: false,
                    error_kind: Some(ek.to_string()),
                    version: None,
                    state: None,
                };
            }
        };
        if printer.api_key.is_none() {
            return OctoPrintTestResult {
                ok: false,
                error_kind: Some("auth".to_string()),
                version: None,
                state: None,
            };
        }

        tokio::task::spawn_blocking(move || {
            let ver_doc = match local_http_get_json(
                &printer.host,
                printer.port,
                printer.api_key.as_deref(),
                "/api/version",
                "notOctoPrint",
            ) {
                Ok(v) => v,
                Err(ek) => {
                    return OctoPrintTestResult {
                        ok: false,
                        error_kind: Some(ek.to_string()),
                        version: None,
                        state: None,
                    };
                }
            };
            let api_s = ver_doc
                .get("api")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty());
            let srv_s = ver_doc
                .get("server")
                .and_then(Value::as_str)
                .and_then(|s| clean_text_max(Some(s), 32));
            if api_s.is_none() || srv_s.is_none() {
                return OctoPrintTestResult {
                    ok: false,
                    error_kind: Some("notOctoPrint".to_string()),
                    version: None,
                    state: None,
                };
            }
            let job_state = local_http_get_json(
                &printer.host,
                printer.port,
                printer.api_key.as_deref(),
                "/api/job",
                "notOctoPrint",
            )
            .ok()
            .and_then(|j| {
                j.get("state")
                    .and_then(Value::as_str)
                    .and_then(|s| clean_text_max(Some(s), 48))
            });
            OctoPrintTestResult {
                ok: true,
                error_kind: None,
                version: srv_s,
                state: job_state,
            }
        })
        .await
        .unwrap_or(OctoPrintTestResult {
            ok: false,
            error_kind: Some("other".to_string()),
            version: None,
            state: None,
        })
    }

    pub fn spawn(self: &Arc<Self>, mut shutdown: watch::Receiver<bool>) {
        let me = Arc::clone(self);
        tokio::spawn(async move {
            loop {
                if *shutdown.borrow() {
                    break;
                }
                me.reconcile(&shutdown);
                tokio::select! {
                    _ = tokio::time::sleep(CONFIG_CHECK) => {}
                    _ = shutdown.changed() => { break; }
                }
            }
            let mut g = me.links.lock().unwrap_or_else(|e| e.into_inner());
            for (_, link) in g.drain() {
                let _ = link.cancel_tx.send(true);
            }
        });
    }

    fn reconcile(&self, shutdown: &watch::Receiver<bool>) {
        let (live, _) = self.cfg.get_cached();
        let (enabled, printers) = parse_klipper_config(&live, "octoPrint", OCTOPRINT_DEFAULT_PORT);
        let wanted = if enabled {
            wanted_printer_names(&live, "octoprint")
        } else {
            None
        };

        let mut desired: HashMap<String, KlipperPrinter> = HashMap::new();
        for p in printers {
            if printer_wanted(&wanted, &p.name) {
                desired.insert(p.name.clone(), p);
            }
        }

        let mut g = self.links.lock().unwrap_or_else(|e| e.into_inner());
        let drop_keys: Vec<String> = g
            .iter()
            .filter(|(name, link)| {
                desired
                    .get(*name)
                    .is_none_or(|p| p.signature() != link.signature)
            })
            .map(|(k, _)| k.clone())
            .collect();
        for k in drop_keys {
            if let Some(old) = g.remove(&k) {
                let _ = old.cancel_tx.send(true);
            }
        }

        for (name, printer) in desired {
            if g.contains_key(&name) {
                continue;
            }
            let sig = printer.signature();
            let (cancel_tx, cancel_rx) = watch::channel(false);
            g.insert(
                name.clone(),
                OctoLink {
                    signature: sig.clone(),
                    state: "connecting".to_string(),
                    error_kind: None,
                    updated: None,
                    job: None,
                    cancel_tx,
                },
            );
            let links = Arc::clone(&self.links);
            let mut global_sd = shutdown.clone();
            tokio::spawn(async move {
                run_octoprint_worker(printer, sig, links, cancel_rx, &mut global_sd).await;
            });
        }
    }
}

async fn run_octoprint_worker(
    printer: KlipperPrinter,
    sig: String,
    links: Arc<Mutex<HashMap<String, OctoLink>>>,
    mut cancel_rx: watch::Receiver<bool>,
    global_sd: &mut watch::Receiver<bool>,
) {
    let mut backoff = FIRST_RETRY;
    loop {
        if *cancel_rx.borrow() || *global_sd.borrow() {
            break;
        }
        let host = printer.host.clone();
        let port = printer.port;
        let key = printer.api_key.clone();

        let poll_res = tokio::task::spawn_blocking(move || {
            let job_doc =
                local_http_get_json(&host, port, key.as_deref(), "/api/job", "notOctoPrint")?;
            let seen = now_epoch_ms();
            let (p_status, p_body) = local_http_get_raw(
                &host,
                port,
                key.as_deref(),
                "/api/printer?exclude=sd,history",
            )?;
            let printer_doc = match p_status {
                200..=299 => {
                    let v: Value = serde_json::from_slice(&p_body).map_err(|_| "notOctoPrint")?;
                    if !v.is_object() {
                        return Err("notOctoPrint");
                    }
                    Some(v)
                }
                409 => None, // printer disconnected from OctoPrint -> offline
                401 | 403 => return Err("auth"),
                _ => return Err("http"),
            };
            let job = parse_octoprint_report(&job_doc, printer_doc.as_ref(), seen)?;
            Ok::<_, &'static str>((job, seen))
        })
        .await;

        let sleep_dur = match poll_res {
            Ok(Ok((job, seen))) => {
                backoff = FIRST_RETRY;
                let mut g = links.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(link) = g.get_mut(&printer.name)
                    && link.signature == sig
                {
                    link.state = "connected".to_string();
                    link.error_kind = None;
                    link.updated = Some(seen);
                    link.job = Some(job);
                }
                POLL_EVERY
            }
            Ok(Err(ek)) => {
                {
                    let mut g = links.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(link) = g.get_mut(&printer.name)
                        && link.signature == sig
                    {
                        link.state = "error".to_string();
                        link.error_kind = Some(ek.to_string());
                        link.job = None;
                    }
                }
                let wait = backoff;
                backoff = (backoff * 2).min(MAX_RETRY);
                wait
            }
            Err(_) => {
                let wait = backoff;
                backoff = (backoff * 2).min(MAX_RETRY);
                wait
            }
        };

        tokio::select! {
            _ = tokio::time::sleep(sleep_dur) => {}
            _ = cancel_rx.changed() => { break; }
            _ = global_sd.changed() => { break; }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_octoprint_printing_and_offline_reports() {
        let job_doc = json!({
            "state": "Printing",
            "job": { "file": { "display": "gearbox.gcode" } },
            "progress": { "completion": 50.6, "printTime": 600.0, "printTimeLeft": null }
        });
        let printer_doc = json!({
            "temperature": {
                "bed": { "actual": 60.12, "target": 60.0 },
                "tool0": { "actual": 215.04, "target": 215.0 },
                "chamber": { "actual": 32.0 }
            }
        });
        let job = parse_octoprint_report(&job_doc, Some(&printer_doc), 1_700_000_000_000).unwrap();
        assert_eq!(job.status, "printing");
        assert_eq!(job.percent, Some(50));
        assert_eq!(job.file.as_deref(), Some("gearbox"));
        assert_eq!(job.elapsed_sec, Some(600));
        // fallback pace: 600 * (100 - 50.6) / 50.6 = 585.77 -> 586
        assert_eq!(job.remaining_sec, Some(586));
        assert_eq!(job.tools.len(), 1);
        assert_eq!(job.tools[0].temp, 215.0);
        assert_eq!(job.chamber, Some(32.0));

        // 409 conflict -> printer_doc is None -> offline with null percent
        let off = parse_octoprint_report(&job_doc, None, 1_700_000_000_000).unwrap();
        assert_eq!(off.status, "offline");
        assert_eq!(off.percent, None);
        assert!(off.tools.is_empty());
    }
}
