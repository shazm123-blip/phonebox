//! Standard text API list prices in USD per million tokens, checked 2026-12-21.
//! Keep these separate from SDK cost, subscriptions, credits, and tool charges.
//! https://developers.openai.com/api/docs/pricing/
//! https://developers.openai.com/api/docs/models/gpt-6.2-astra
//! https://developers.openai.com/api/docs/models/gpt-5.6-luna
//! https://ai.google.dev/gemini-api/docs/pricing
//! https://cloud.google.com/model-garden/pricing
//! https://platform.claude.com/docs/en/about-claude/pricing

use super::{TokenTotals, price_book::PriceBook};
use serde::{Deserialize, Serialize};

// Preserve the counts (not prices) needed for per-request tiers in the disk cache.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(super) struct TierCounts {
    long: [i64; 4],
    pub(super) hour_writes: i64,
}

impl TierCounts {
    pub(super) fn add(&mut self, rhs: &Self) {
        for (n, extra) in self.long.iter_mut().zip(rhs.long) {
            *n = n.saturating_add(extra);
        }
        self.hour_writes = self.hour_writes.saturating_add(rhs.hour_writes);
    }
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Estimate {
    priced_tokens: i64,
    // Excluded usage remains in token counts but is outside price coverage.
    pub(super) excluded_tokens: i64,
    input: f64,
    output: f64,
    cache_read: f64,
    cache_write: f64,
}

impl Estimate {
    pub(super) fn add(&mut self, rhs: &Self) {
        self.priced_tokens = self.priced_tokens.saturating_add(rhs.priced_tokens);
        self.excluded_tokens = self.excluded_tokens.saturating_add(rhs.excluded_tokens);
        self.input += rhs.input;
        self.output += rhs.output;
        self.cache_read += rhs.cache_read;
        self.cache_write += rhs.cache_write;
    }
    pub(super) fn total(&self) -> Option<f64> {
        (self.priced_tokens > 0)
            .then_some(self.input + self.output + self.cache_read + self.cache_write)
    }
}

impl TokenTotals {
    // Never choose a context tier using the sum of a day's requests.
    pub(super) fn mark_request(mut self, threshold: i64) -> Self {
        if self
            .input
            .saturating_add(self.cache_read)
            .saturating_add(self.cache_write)
            > threshold
        {
            self.tiers.long = [self.input, self.output, self.cache_read, self.cache_write];
        }
        self
    }

    pub(super) fn estimate(&self, model: &str, book: &PriceBook) -> Estimate {
        let name = model.strip_suffix("[1m]").unwrap_or(model).trim();
        let Some(row) = book.find(name) else {
            // A configured rate always wins, even for the Codex auto-review alias.
            return Estimate {
                excluded_tokens: if name.eq_ignore_ascii_case("Codex Auto Review") {
                    self.total()
                } else {
                    0
                },
                ..Estimate::default()
            };
        };
        let standard = row.standard.values();
        let extended = row.long.as_ref().unwrap_or(&row.standard).values();
        let counts = [self.input, self.output, self.cache_read, self.cache_write];
        let mut amounts = [0.; 4];
        for i in 0..4 {
            let long = self.tiers.long[i].min(counts[i]);
            amounts[i] =
                ((counts[i] - long) as f64 * standard[i] + long as f64 * extended[i]) / 1_000_000.;
        }
        if let Some(hour) = row.hour_write {
            amounts[3] += self.tiers.hour_writes.min(self.cache_write) as f64
                * (hour - standard[3])
                / 1_000_000.;
        }
        Estimate {
            priced_tokens: self.total(),
            excluded_tokens: 0,
            input: amounts[0],
            output: amounts[1],
            cache_read: amounts[2],
            cache_write: amounts[3],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pricing_is_per_request_even_after_aggregation() {
        let short = TokenTotals {
            input: 2000,
            cache_read: 270000,
            output: 1000,
            ..Default::default()
        }
        .mark_request(272_000);
        let long = TokenTotals {
            input: 2001,
            cache_read: 270000,
            output: 1000,
            ..Default::default()
        }
        .mark_request(272_000);
        let mut day = short.clone();
        day.add(&short);
        day.add(&long);
        let price = day.estimate("GPT-6.3 Astra", &PriceBook::default());
        assert!((price.input - 0.064016).abs() < 1e-10);
        assert!((price.cache_read - 0.432).abs() < 1e-10);
        assert!((price.output - 0.14).abs() < 1e-10);
        assert_eq!(
            day.estimate("Codex Auto Review", &PriceBook::default())
                .total(),
            None
        );
    }

    #[test]
    fn model_rates_and_cache_duration_are_independent_of_sdk_cost() {
        let mut t = TokenTotals {
            input: 1_000_000,
            output: 1_000_000,
            cache_read: 1_000_000,
            cache_write: 1_000_000,
            cost_usd: 99.,
            ..Default::default()
        };
        assert_eq!(
            t.estimate("Gemini 4 Neon", &PriceBook::default()).total(),
            Some(21.15)
        );
        assert_eq!(
            t.estimate("Claude Opus 5.5", &PriceBook::default()).total(),
            Some(29.2)
        );
        t.tiers.hour_writes = 500_000;
        assert_eq!(
            t.estimate("Claude Opus 5.5", &PriceBook::default()).total(),
            Some(30.7)
        );
        assert!(
            (t.estimate("GPT-5.6 Luna[1m]", &PriceBook::default())
                .total()
                .unwrap()
                - 1.62)
                .abs()
                < 1e-10
        );
    }
}
