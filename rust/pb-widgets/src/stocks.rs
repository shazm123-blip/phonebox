//! Stock quotes & intraday minute series (`agent/PhoneBox.Agent/Stocks.cs`).

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use encoding_rs::GB18030;
use pb_ai::time_util::now_epoch_ms;
use pb_config::ConfigStore;
use regex::Regex;
use serde::Serialize;
use serde_json::{Value, json};
use tokio::sync::broadcast;

use crate::net::{CurlOptions, curl_fetch};

const MAX_SYMBOLS: usize = 20;
const QUOTE_TTL_MS: i64 = 15_000;
const MINUTE_TTL_MS: i64 = 30_000;
const TIMEOUT: Duration = Duration::from_secs(6);
const MAX_BYTES: usize = 2 * 1024 * 1024;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StockQuote {
    pub code: String,
    pub name: String,
    pub price: f64,
    pub prev_close: f64,
    pub change: f64,
    pub change_pct: f64,
    pub market: String,
    pub time: String,
    pub english_name: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StockSnapshot {
    pub quotes: Vec<StockQuote>,
    pub updated: i64,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct MinuteResult {
    pub points: Option<Vec<(String, f64)>>,
    pub prev_close: f64,
    pub date: String,
    pub updated: i64,
    pub error: Option<String>,
}

impl MinuteResult {
    pub fn to_ok_json(&self) -> Value {
        let pts: Vec<Value> = self
            .points
            .as_deref()
            .unwrap_or_default()
            .iter()
            .map(|(t, p)| json!([t, p]))
            .collect();
        json!({
            "points": pts,
            "prevClose": self.prev_close,
            "date": self.date,
            "updated": self.updated,
            "error": self.error,
        })
    }
}

/// Exact port of `StockService.NormalizeCode` (`Stocks.cs:37-44`).
pub fn normalize_code(code: Option<&str>) -> Option<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let s = code?.trim().to_ascii_lowercase();
    let re = RE.get_or_init(|| {
        Regex::new(r"\A(?:(?:sh|sz|bj)[0-9]{6}|hk[0-9]{5}|us[a-z][a-z0-9]{0,7})\z").expect("regex")
    });
    re.is_match(&s).then_some(s)
}

/// Exact port of `StockService.Sanitize` (`Stocks.cs:167-169`).
pub fn sanitize_code(code: &str) -> String {
    if let Some(rest) = code.strip_prefix("us") {
        format!("us{}", rest.to_ascii_uppercase())
    } else {
        code.to_string()
    }
}

/// Extracts and normalizes `config.stocks` (deduped, capped at 20).
pub fn watchlist_from_config(cfg: &serde_json::Map<String, Value>) -> Vec<String> {
    let Some(arr) = cfg.get("stocks").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for item in arr {
        if let Some(code) = normalize_code(item.as_str())
            && seen.insert(code.clone())
        {
            out.push(code);
            if out.len() >= MAX_SYMBOLS {
                break;
            }
        }
    }
    out
}

/// True when any enabled page or enabled Smart Stack card has a `stocks` widget (optionally with `mode == "chart"`).
pub fn has_stocks_widget(cfg: &serde_json::Map<String, Value>, chart_only: bool) -> bool {
    pb_ai::http_client::enabled_widgets(cfg)
        .into_iter()
        .any(|w| {
            if w.wtype != "stocks" {
                return false;
            }
            if !chart_only {
                return true;
            }
            w.opt_str("mode") == Some("chart")
        })
}

struct QuoteCache {
    symbols_key: String,
    last_attempt: i64,
    updated_at: i64,
    error: Option<String>,
    quotes: HashMap<String, StockQuote>,
}

enum MinuteSlot {
    InFlight(broadcast::Sender<MinuteResult>),
    Done(i64, MinuteResult),
}

pub struct StockService {
    cfg: Arc<ConfigStore>,
    quote_gate: Mutex<QuoteCache>,
    fetch_gate: Mutex<()>,
    minute_gate: Mutex<HashMap<String, MinuteSlot>>,
}

impl StockService {
    pub fn new(cfg: Arc<ConfigStore>) -> Self {
        Self {
            cfg,
            quote_gate: Mutex::new(QuoteCache {
                symbols_key: String::new(),
                last_attempt: 0,
                updated_at: 0,
                error: None,
                quotes: HashMap::new(),
            }),
            fetch_gate: Mutex::new(()),
            minute_gate: Mutex::new(HashMap::new()),
        }
    }

    pub fn has_widget(&self, chart_only: bool) -> bool {
        let (live, _) = self.cfg.get_cached();
        has_stocks_widget(&live, chart_only)
    }

    pub fn snapshot(&self) -> StockSnapshot {
        let (live, _) = self.cfg.get_cached();
        let list = watchlist_from_config(&live);
        if list.is_empty() {
            return StockSnapshot {
                quotes: Vec::new(),
                updated: 0,
                error: None,
            };
        }
        let key = list.join(",");
        let live_set: HashSet<&str> = list.iter().map(String::as_str).collect();

        // Fast path: serve cached quotes without contending with any network fetch.
        let need_fetch = {
            let mut g = self.quote_gate.lock().unwrap_or_else(|e| e.into_inner());
            g.quotes.retain(|k, _| live_set.contains(k.as_str()));
            let now = now_epoch_ms();
            key != g.symbols_key || now - g.last_attempt > QUOTE_TTL_MS
        };

        if need_fetch {
            // Serialize network fetches separately so `quote_gate` is NEVER held across network I/O.
            let _fg = self.fetch_gate.lock().unwrap_or_else(|e| e.into_inner());
            let still_due = {
                let mut g = self.quote_gate.lock().unwrap_or_else(|e| e.into_inner());
                let now = now_epoch_ms();
                if key != g.symbols_key || now - g.last_attempt > QUOTE_TTL_MS {
                    g.symbols_key = key.clone();
                    g.last_attempt = now;
                    true
                } else {
                    false
                }
            };
            if still_due {
                let query = list
                    .iter()
                    .map(|s| sanitize_code(s))
                    .collect::<Vec<_>>()
                    .join(",");
                let url = format!("https://qt.gtimg.cn/q={query}");
                let mut opts = CurlOptions::get(&url);
                opts.user_agent = "";
                opts.timeout = TIMEOUT;
                opts.connect_timeout = TIMEOUT;
                opts.max_body_bytes = MAX_BYTES;
                opts.allow_redirects = None;
                opts.compressed = false;

                let fetched = curl_fetch(&opts);
                let mut g = self.quote_gate.lock().unwrap_or_else(|e| e.into_inner());
                g.quotes.retain(|k, _| live_set.contains(k.as_str()));
                match fetched {
                    Ok(resp) if (200..300).contains(&resp.status) => {
                        let (decoded, _, _) = GB18030.decode(&resp.body);
                        let parsed = parse_tencent_quotes(&decoded, &live_set);
                        if parsed.is_empty() {
                            g.error = Some("no quotes".to_string());
                        } else if parsed.len() < list.len() {
                            for q in parsed {
                                g.quotes.insert(q.code.clone(), q);
                            }
                            g.error = Some("incomplete quotes".to_string());
                        } else {
                            for q in parsed {
                                g.quotes.insert(q.code.clone(), q);
                            }
                            g.updated_at = now_epoch_ms();
                            g.error = None;
                        }
                    }
                    _ => {
                        g.error = Some("fetch failed".to_string());
                    }
                }
            }
        }

        let g = self.quote_gate.lock().unwrap_or_else(|e| e.into_inner());
        let quotes = list
            .iter()
            .filter_map(|code| g.quotes.get(code).cloned())
            .collect();
        StockSnapshot {
            quotes,
            updated: g.updated_at,
            error: g.error.clone(),
        }
    }

    pub async fn minutes(&self, raw_code: Option<&str>) -> Result<MinuteResult, String> {
        let (live, _) = self.cfg.get_cached();
        let list = watchlist_from_config(&live);
        let Some(code) = normalize_code(raw_code).filter(|c| list.contains(c)) else {
            return Err("code not in watchlist".to_string());
        };

        let mut rx_opt = None;
        let mut prev_ok: Option<MinuteResult> = None;
        let tx_opt = {
            let mut g = self.minute_gate.lock().unwrap_or_else(|e| e.into_inner());
            let live_set: HashSet<&str> = list.iter().map(String::as_str).collect();
            g.retain(|k, _| live_set.contains(k.as_str()));
            let now = now_epoch_ms();

            match g.get(&code) {
                Some(MinuteSlot::Done(attempted, res)) if now - *attempted < MINUTE_TTL_MS => {
                    return if res.points.is_some() {
                        Ok(res.clone())
                    } else {
                        Err(res.error.clone().unwrap_or_else(|| "no data".to_string()))
                    };
                }
                Some(MinuteSlot::InFlight(tx)) => {
                    rx_opt = Some(tx.subscribe());
                    None
                }
                Some(MinuteSlot::Done(_, res)) => {
                    if res.points.is_some() {
                        prev_ok = Some(res.clone());
                    }
                    let (tx, _) = broadcast::channel(1);
                    g.insert(code.clone(), MinuteSlot::InFlight(tx.clone()));
                    Some((now, tx))
                }
                None => {
                    let (tx, _) = broadcast::channel(1);
                    g.insert(code.clone(), MinuteSlot::InFlight(tx.clone()));
                    Some((now, tx))
                }
            }
        };

        if let Some(mut rx) = rx_opt {
            return match rx.recv().await {
                Ok(res) if res.points.is_some() => Ok(res),
                Ok(res) => Err(res.error.unwrap_or_else(|| "no data".to_string())),
                Err(_) => Err("fetch failed".to_string()),
            };
        }

        let (started, tx) = tx_opt.expect("in-flight tx");
        let code_c = code.clone();
        let fetched = tokio::task::spawn_blocking(move || fetch_minutes_blocking(&code_c))
            .await
            .unwrap_or(Err(()));

        let result = match fetched {
            Ok(ok_res) => ok_res,
            Err(()) => {
                if let Some(mut prev) = prev_ok {
                    prev.error = Some("stale".to_string());
                    prev
                } else {
                    MinuteResult {
                        points: None,
                        prev_close: 0.0,
                        date: String::new(),
                        updated: 0,
                        error: Some("fetch failed".to_string()),
                    }
                }
            }
        };

        {
            let mut g = self.minute_gate.lock().unwrap_or_else(|e| e.into_inner());
            g.insert(code, MinuteSlot::Done(started, result.clone()));
        }
        let _ = tx.send(result.clone());

        if result.points.is_some() {
            Ok(result)
        } else {
            Err(result.error.unwrap_or_else(|| "no data".to_string()))
        }
    }
}

pub fn parse_tencent_quotes(body: &str, allowed: &HashSet<&str>) -> Vec<StockQuote> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r#"v_(\w+)="([^"]*)""#).expect("regex"));
    let mut out = Vec::new();
    for cap in re.captures_iter(body) {
        let Some(code) = normalize_code(cap.get(1).map(|m| m.as_str())) else {
            continue;
        };
        if !allowed.contains(code.as_str()) {
            continue;
        }
        let raw = cap.get(2).map(|m| m.as_str()).unwrap_or("");
        let fields: Vec<&str> = raw.split('~').collect();
        if fields.len() < 34 {
            continue;
        }
        let Ok(price) = fields[3].trim().parse::<f64>() else {
            continue;
        };
        if !price.is_finite() || price <= 0.0 {
            continue;
        }
        let num = |idx: usize| -> f64 {
            fields
                .get(idx)
                .and_then(|s| s.trim().parse::<f64>().ok())
                .filter(|v| v.is_finite())
                .unwrap_or(0.0)
        };
        let market = if code.starts_with("hk") {
            "HK"
        } else if code.starts_with("us") {
            "US"
        } else {
            "A"
        };
        let english_name = if matches!(market, "HK" | "US") {
            fields
                .get(46)
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        } else {
            None
        };
        out.push(StockQuote {
            code,
            name: fields[1].trim().to_string(),
            price,
            prev_close: num(4),
            change: num(31),
            change_pct: num(32),
            market: market.to_string(),
            time: fields[30].trim().to_string(),
            english_name,
        });
    }
    out
}

fn fetch_minutes_blocking(code: &str) -> Result<MinuteResult, ()> {
    let symbol = sanitize_code(code);
    let market_path = if code.starts_with("us") {
        "UsMinute"
    } else {
        "minute"
    };
    let url = format!(
        "https://proxy.finance.qq.com/ifzqgtimg/appstock/app/{market_path}/query?code={symbol}"
    );
    let mut opts = CurlOptions::get(&url);
    opts.user_agent = "";
    opts.timeout = TIMEOUT;
    opts.connect_timeout = TIMEOUT;
    opts.max_body_bytes = MAX_BYTES;
    opts.allow_redirects = None;

    let resp = curl_fetch(&opts).map_err(|_| ())?;
    if !(200..300).contains(&resp.status) {
        return Err(());
    }
    parse_minutes_json(&resp.body, &symbol, now_epoch_ms())
}

fn parse_minutes_json(body: &[u8], symbol: &str, now_ms: i64) -> Result<MinuteResult, ()> {
    let root: Value = serde_json::from_slice(body).map_err(|_| ())?;
    let sym_obj = root.get("data").and_then(|d| d.get(symbol)).ok_or(())?;
    let data_obj = sym_obj.get("data").ok_or(())?;
    let date = data_obj
        .get("date")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let arr = data_obj.get("data").and_then(Value::as_array).ok_or(())?;
    let mut points = Vec::new();
    for entry in arr {
        let Some(line) = entry.as_str() else {
            continue;
        };
        let mut parts = line.split_whitespace();
        let Some(hhmm) = parts.next() else {
            continue;
        };
        let Some(price) = parts
            .next()
            .and_then(|s| s.parse::<f64>().ok())
            .filter(|v| v.is_finite() && *v > 0.0)
        else {
            continue;
        };
        points.push((hhmm.to_string(), price));
    }
    if points.is_empty() {
        return Err(());
    }
    let prev_close = sym_obj
        .get("qt")
        .and_then(|q| q.get(symbol))
        .and_then(Value::as_array)
        .and_then(|arr| arr.get(4))
        .and_then(|v| {
            v.as_str()
                .and_then(|s| s.parse::<f64>().ok())
                .or_else(|| v.as_f64())
        })
        .filter(|v| v.is_finite() && *v > 0.0)
        .unwrap_or(0.0);

    Ok(MinuteResult {
        points: Some(points),
        prev_close,
        date,
        updated: now_ms,
        error: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_codes_and_parses_tencent_quotes_and_minutes() {
        assert_eq!(normalize_code(Some("  SH600519 ")), Some("sh600519".into()));
        assert_eq!(normalize_code(Some("usAAPL")), Some("usaapl".into()));
        assert_eq!(sanitize_code("usaapl"), "usAAPL");
        assert_eq!(normalize_code(Some("bad!")), None);

        let mut fields = vec![""; 48];
        fields[1] = "Apple";
        fields[3] = "210.50";
        fields[4] = "208.00";
        fields[30] = "2026-12-12 16:00:00";
        fields[31] = "2.50";
        fields[32] = "1.20";
        fields[46] = "Apple Inc.";
        let raw = format!("v_usAAPL=\"{}\";", fields.join("~"));
        let allowed = HashSet::from(["usaapl"]);
        let quotes = parse_tencent_quotes(&raw, &allowed);
        assert_eq!(quotes.len(), 1);
        assert_eq!(quotes[0].market, "US");
        assert_eq!(quotes[0].english_name.as_deref(), Some("Apple Inc."));
        assert_eq!(quotes[0].price, 210.50);

        let min_json = json!({
            "data": {
                "usAAPL": {
                    "data": { "date": "20261212", "data": ["0930 209.10 100 0", "0931 210.50 200 0"] },
                    "qt": { "usAAPL": ["0", "Apple", "AAPL", "210.5", "208.0"] }
                }
            }
        });
        let m = parse_minutes_json(min_json.to_string().as_bytes(), "usAAPL", 12345).unwrap();
        assert_eq!(m.date, "20261212");
        assert_eq!(m.prev_close, 208.0);
        assert_eq!(m.points.unwrap().len(), 2);
    }
}
