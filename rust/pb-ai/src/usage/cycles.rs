//! Codex uses account-scoped requests throughout. Other providers use reconciled
//! totals for dates fully inside each cycle. Only
//! timestamped requests can be assigned to a partial first day.
use super::{
    RecentTurn, TokenTotals, local_day_and_hour, price_book::PriceBook, pricing::Estimate,
};
use crate::quotas::QuotaProvider;
use serde_json::{Value, json};

const FIVE: i64 = 18_000;
const WEEK: i64 = 604_800;
// Below 2%, 0.1%-step rounding and early cache variance distort linear projection.
const MIN_ESTIMATE_PCT: f64 = 2.0;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Pool {
    Gemini,
    Codex,
    Partners,
    Claude,
    Antigravity,
}

impl Pool {
    fn name(self) -> &'static str {
        match self {
            Self::Gemini => "AG · Gemini",
            Self::Partners => "AG · Claude/GPT",
            Self::Codex => "Codex",
            Self::Claude => "Claude Code",
            Self::Antigravity => "Antigravity",
        }
    }

    fn matches(self, family: &str, model: &str) -> bool {
        match self {
            Self::Gemini => family == "antigravity" && model.starts_with("Gemini"),
            Self::Partners => {
                family == "antigravity" && (model.starts_with("Claude") || model.starts_with("GPT"))
            }
            Self::Codex => family == "codex",
            Self::Claude => family == "claude",
            Self::Antigravity => family == "antigravity",
        }
    }
}

struct Cycle {
    pool: Pool,
    seconds: i64,
    end: Option<i64>,
    quota_updated_at: Option<i64>,
    passive_sample: bool,
    attributable: bool,
    first_full_day: i64,
    subagent_tokens: i64,
    percent: f64,
    tokens: i64,
    price: Estimate,
}

pub(super) struct Cycles {
    now: i64,
    windows: Vec<Cycle>,
}

impl Cycles {
    pub(super) fn new(providers: &[QuotaProvider], now: i64, codex_attributed: bool) -> Self {
        let mut windows = Vec::new();
        for provider in providers {
            let grouped = provider
                .limits
                .iter()
                .any(|l| l.label.contains("(Gemini)") || l.label.contains("(Claude/GPT)"));
            for limit in &provider.limits {
                let Some(seconds @ (FIVE | WEEK)) = limit.window_sec else {
                    continue;
                };
                if !limit.percent.is_finite() || limit.percent < 0. {
                    continue;
                }
                let pool = match provider.id.as_str() {
                    "codex" => Pool::Codex,
                    "claude" if !limit.label.contains('·') => Pool::Claude,
                    "antigravity" if limit.label.contains("(Gemini)") => Pool::Gemini,
                    "antigravity" if limit.label.contains("(Claude/GPT)") => Pool::Partners,
                    "antigravity" if !grouped => Pool::Antigravity,
                    _ => continue,
                };
                // Never roll an expired reset forward or synthesize another provider's cycle.
                let end = limit
                    .resets_at
                    .filter(|&ts| ts > now && ts <= now.saturating_add(seconds * 1000));
                if windows
                    .iter()
                    .any(|w: &Cycle| w.pool == pool && w.seconds == seconds)
                {
                    continue;
                }
                windows.push(Cycle {
                    pool,
                    seconds,
                    end,
                    passive_sample: provider.id == "codex" && provider.source == "local",
                    attributable: pool != Pool::Codex || codex_attributed,
                    quota_updated_at: provider.updated_at.filter(|&ts| ts > 0),
                    first_full_day: end.map_or(i64::MAX, |ts| {
                        let start = ts - seconds * 1000;
                        let (day, _, offset) = local_day_and_hour(start);
                        day + i64::from((start + offset * 1000).rem_euclid(86_400_000) != 0)
                    }),
                    subagent_tokens: 0,
                    percent: limit.percent.min(100.),
                    tokens: 0,
                    price: Estimate::default(),
                });
            }
        }
        windows.sort_by_key(|w| (w.pool, w.seconds));
        Self { now, windows }
    }

    pub(super) fn add_turn(
        &mut self,
        family: &str,
        turn: &RecentTurn,
        child: bool,
        book: &PriceBook,
    ) {
        if turn.ts_ms > self.now || turn.totals.total() == 0 {
            return;
        }
        let mut estimate = None;
        for window in &mut self.windows {
            let Some(end) = window.end else { continue };
            if (window.pool != Pool::Codex && turn.day >= window.first_full_day)
                || turn.ts_ms < end - window.seconds * 1000
                || !window.pool.matches(family, &turn.model)
            {
                continue;
            }
            window.tokens = window.tokens.saturating_add(turn.totals.total());
            if child {
                window.subagent_tokens = window.subagent_tokens.saturating_add(turn.totals.total());
            }
            window
                .price
                .add(estimate.get_or_insert_with(|| turn.totals.estimate(&turn.model, book)));
        }
    }

    pub(super) fn add_day(
        &mut self,
        day: i64,
        family: &str,
        model: &str,
        totals: &TokenTotals,
        children: i64,
        book: &PriceBook,
    ) {
        for window in &mut self.windows {
            if window.pool == Pool::Codex
                || day < window.first_full_day
                || !window.pool.matches(family, model)
            {
                continue;
            }
            window.tokens = window.tokens.saturating_add(totals.total());
            window.subagent_tokens = window.subagent_tokens.saturating_add(children);
            window.price.add(&totals.estimate(model, book));
        }
    }

    pub(super) fn rows(&self) -> Vec<Value> {
        self.windows.iter().map(Cycle::row).collect()
    }
}

impl Cycle {
    fn row(&self) -> Value {
        let start = self.end.map(|end| end - self.seconds * 1000);
        let used =
            self.attributable && self.end.is_some() && (self.tokens > 0 || self.percent == 0.);
        let low_sample =
            used && self.tokens > 0 && self.percent > 0. && self.percent < MIN_ESTIMATE_PCT;
        let ratio = if self.attributable && self.end.is_some() && self.percent == 100. {
            Some(0.)
        } else if used && !low_sample && self.tokens > 0 && self.percent > 0. {
            Some((100. - self.percent) / self.percent)
        } else {
            None
        };
        let dollars = ratio.and_then(|factor| {
            if factor == 0. {
                Some(0.)
            } else {
                self.price.total().map(|p| p * factor)
            }
        });
        let mut row = json!({
            "provider": self.pool.name(), "windowSec": self.seconds,
            "quotaUpdatedAt": self.quota_updated_at,
            "startsAt": start, "resetsAt": self.end, "usedPct": self.percent,
            "usedTokens": used.then_some(self.tokens), "estimateUsd": used.then_some(&self.price),
            "subagentTokens": used.then_some(self.subagent_tokens),
            "remainingTokens": ratio.map(|factor| (self.tokens as f64 * factor).round() as i64),
            "remainingUsd": dollars,
        });
        if self.passive_sample {
            row["passiveSample"] = json!(true);
        }
        if low_sample {
            row["lowSample"] = json!(true);
        }
        row
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usage::{Detail, TokenTotals};
    fn provider(id: &str, limits: Value) -> QuotaProvider {
        serde_json::from_value(
            json!({"id":id,"name":id,"plan":"","source":"local","limits":limits}),
        )
        .unwrap()
    }
    fn limit(label: &str, seconds: i64, end: Option<i64>, pct: f64) -> Value {
        json!({"label":label,"windowSec":seconds,"resetsAt":end,"percent":pct,"severity":"normal"})
    }
    fn turn(ts_ms: i64, model: &str) -> RecentTurn {
        RecentTurn {
            ts_ms,
            model: model.into(),
            day: local_day_and_hour(ts_ms).0,
            hour: 0,
            detail: Detail::default(),
            totals: TokenTotals {
                input: 100_000,
                ..Default::default()
            },
        }
    }

    #[test]
    fn actual_reset_boundaries_and_separate_pools() {
        let noon = 1_800_000_000_000i64;
        let now =
            noon - (noon + local_day_and_hour(noon).2 * 1000).rem_euclid(86_400_000) + 43_200_000;
        let start = now - 3600000;
        let weekly = now - 2 * 86400000;
        let mut p = provider(
            "antigravity",
            json!([
                limit("5-hour (Gemini)", FIVE, Some(start + FIVE * 1000), 25.),
                limit("Weekly (Gemini)", WEEK, Some(weekly + WEEK * 1000), 50.),
                limit(
                    "Weekly (Claude/GPT)",
                    WEEK,
                    Some(weekly + WEEK * 1000),
                    100.
                )
            ]),
        );
        p.updated_at = Some(now - 15000);
        let mut c = Cycles::new(&[p], now, true);
        let book = PriceBook::default();
        for ts in [weekly - 1, weekly, start - 1, start, now, now + 1] {
            let t = turn(ts, "Gemini 4 Neon");
            c.add_turn("antigravity", &t, ts == start, &book);
            if ts <= now {
                c.add_day(
                    t.day,
                    "antigravity",
                    &t.model,
                    &t.totals,
                    if ts == start { 100_000 } else { 0 },
                    &book,
                );
            }
        }
        let t = turn(now, "Claude Opus 5.5");
        c.add_day(t.day, "antigravity", &t.model, &t.totals, 0, &book);
        c.add_day(t.day, "codex", "GPT-6.3 Astra", &t.totals, 0, &book);
        let rows = c.rows();
        assert!(rows.iter().all(|r| r["quotaUpdatedAt"] == now - 15000));
        assert_eq!(rows[0]["subagentTokens"], 100000);
        assert_eq!(rows[1]["subagentTokens"], 100000);
        assert_eq!(rows[0]["usedTokens"], 200000);
        assert_eq!(rows[0]["remainingTokens"], 600000);
        assert!((rows[0]["remainingUsd"].as_f64().unwrap() - 1.8).abs() < 1e-8);
        assert_eq!(rows[1]["usedTokens"], 400000);
        assert_eq!(rows[1]["remainingTokens"], 400000);
        assert_eq!(rows[2]["usedTokens"], 100000);
        assert_eq!(rows[2]["remainingTokens"], 0);
    }
    #[test]
    fn unavailable_or_empty_cycle_has_no_invented_capacity() {
        for (end, pct) in [
            (None, 0.),
            (Some(1000), 20.),
            (Some(2000), 0.),
            (Some(2000), 40.),
        ] {
            let p = provider("codex", json!([limit("Weekly", WEEK, end, pct)]));
            let c = Cycles::new(&[p], 1000, true);
            let rows = c.rows();
            assert_eq!(rows.len(), 1);
            assert!(rows[0]["remainingTokens"].is_null());
            assert!(rows[0]["remainingUsd"].is_null());
            assert_eq!(rows[0]["passiveSample"], true);
        }
    }

    #[test]
    fn low_usage_percent_suppresses_noisy_projection() {
        let now = 1_800_000_000_000i64;
        let book = PriceBook::default();
        let ag_low = provider(
            "antigravity",
            json!([limit("5-hour (Gemini)", FIVE, Some(now + 3_600_000), 0.2)]),
        );
        let mut c = Cycles::new(&[ag_low], now, true);
        c.add_turn("antigravity", &turn(now, "Gemini 4 Neon"), false, &book);
        let row = &c.rows()[0];
        assert_eq!(row["usedTokens"], 100_000);
        assert_eq!(row["lowSample"], true);
        assert!(row["remainingTokens"].is_null());
        assert!(row["remainingUsd"].is_null());
        assert!(row.get("passiveSample").is_none());

        let ag_ok = provider(
            "antigravity",
            json!([limit("5-hour (Gemini)", FIVE, Some(now + 3_600_000), 2.0)]),
        );
        let mut c = Cycles::new(&[ag_ok], now, true);
        c.add_turn("antigravity", &turn(now, "Gemini 4 Neon"), false, &book);
        let row = &c.rows()[0];
        assert!(row.get("lowSample").is_none());
        assert_eq!(row["remainingTokens"], 4_900_000);
    }
}
