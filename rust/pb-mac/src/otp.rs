//! Exact zero-dependency linear-time OTP extractor (`agent/PhoneBox.Agent/OneTimeCode.cs`).
//!
//! Finds a login code only when sure: exactly one plausible 4–8 digit (or split `2–4 [ -] 2–4`) code
//! with a keyword within 30 chars on the same line, rejecting amounts, dates, years, card endings,
//! phone numbers, reference/order/invoice numbers, and non-login codes (zip/promo/tracking/code postal).

use std::collections::HashSet;

const MAX_GAP: usize = 30;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeSearch {
    pub code: Option<String>,
    pub ambiguous: bool,
}

/// Returns the single extracted code digits, or `None`.
pub fn find(text: &str) -> Option<String> {
    search(text).code
}

/// Folds text to lowercase chars with Greek accents stripped and `ς` -> `σ`.
pub fn fold_chars(text: &str) -> Vec<char> {
    let mut out = Vec::with_capacity(text.len());
    for ch in text.chars() {
        let lower = ch.to_lowercase().next().unwrap_or(ch);
        let folded = match lower {
            'ά' => 'α',
            'έ' => 'ε',
            'ή' => 'η',
            'ί' | 'ϊ' | 'ΐ' => 'ι',
            'ό' => 'ο',
            'ύ' | 'ϋ' | 'ΰ' => 'υ',
            'ώ' => 'ω',
            'ς' => 'σ',
            other => other,
        };
        out.push(folded);
    }
    out
}

fn is_word_letter(c: char) -> bool {
    c.is_alphabetic()
}

fn is_word_alnum(c: char) -> bool {
    c.is_alphanumeric()
}

fn slice_eq(chars: &[char], start: usize, needle: &str) -> bool {
    for (i, nc) in (start..).zip(needle.chars()) {
        if i >= chars.len() || chars[i] != nc {
            return false;
        }
    }
    true
}

fn ends_with_word(chars: &[char], end: usize, word: &str) -> bool {
    let wlen = word.chars().count();
    if end < wlen {
        return false;
    }
    let start = end - wlen;
    if start > 0 && is_word_alnum(chars[start - 1]) {
        return false;
    }
    slice_eq(chars, start, word)
}

fn is_excluded_keyword_prefix(chars: &[char], kw_start: usize) -> bool {
    if kw_start < 2 || chars[kw_start - 1] != ' ' {
        return false;
    }
    let prev_end = kw_start - 1;
    const BAD_PREFIXES: &[&str] = &[
        "zip",
        "postal",
        "post",
        "area",
        "country",
        "promo",
        "coupon",
        "voucher",
        "discount",
        "tracking",
        "error",
        "dial",
        "ταχυδρομικοσ",
        "ταχυδρομικου",
    ];
    BAD_PREFIXES
        .iter()
        .any(|w| ends_with_word(chars, prev_end, w))
}

fn chars_eq(slice: &[char], target: &str) -> bool {
    let mut it = target.chars();
    for &c in slice {
        if it.next() != Some(c) {
            return false;
        }
    }
    it.next().is_none()
}

fn chars_starts_with(slice: &[char], prefix: &str) -> bool {
    let mut s = slice.iter();
    for pc in prefix.chars() {
        if s.next() != Some(&pc) {
            return false;
        }
    }
    true
}

fn find_keywords(chars: &[char]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let n = chars.len();
    let mut i = 0;
    while i < n {
        if i > 0 && is_word_letter(chars[i - 1]) {
            i += 1;
            continue;
        }
        if !is_word_letter(chars[i]) {
            i += 1;
            continue;
        }
        // Scan full letter run
        let mut end = i;
        while end < n && is_word_letter(chars[end]) {
            end += 1;
        }
        let word = &chars[i..end];
        let matched = if chars_eq(word, "code") {
            // reject "code postal"
            !(end + 7 <= n
                && slice_eq(chars, end, " postal")
                && (end + 7 == n || !is_word_letter(chars[end + 7])))
        } else {
            chars_eq(word, "codes")
                || chars_eq(word, "otp")
                || chars_eq(word, "otps")
                || chars_eq(word, "pin")
                || chars_eq(word, "pins")
                || chars_eq(word, "verification")
                || chars_eq(word, "verifications")
                || chars_eq(word, "verify")
                || chars_eq(word, "verifys")
                || chars_eq(word, "password")
                || chars_eq(word, "passwords")
                || chars_starts_with(word, "κωδικ")
                || chars_starts_with(word, "επαληθευσ")
        };
        if matched && !is_excluded_keyword_prefix(chars, i) {
            out.push((i, end));
        }
        i = end;
    }
    out
}

const MONTHS: &[&str] = &[
    "january",
    "jan",
    "february",
    "feb",
    "march",
    "mar",
    "april",
    "apr",
    "may",
    "june",
    "jun",
    "july",
    "jul",
    "august",
    "aug",
    "september",
    "sept",
    "sep",
    "october",
    "oct",
    "november",
    "nov",
    "december",
    "dec",
    "ιανουαριοσ",
    "ιανουαριου",
    "ιαν",
    "φεβρουαριοσ",
    "φεβρουαριου",
    "φεβ",
    "μαρτιοσ",
    "μαρτιου",
    "μαρ",
    "απριλιοσ",
    "απριλιου",
    "απρ",
    "μαιοσ",
    "μαιου",
    "μαι",
    "ιουνιοσ",
    "ιουνιου",
    "ιουν",
    "ιουλιοσ",
    "ιουλιου",
    "ιουλ",
    "αυγουστοσ",
    "αυγουστου",
    "αυγ",
    "σεπτεμβριοσ",
    "σεπτεμβριου",
    "σεπ",
    "οκτωβριοσ",
    "οκτωβριου",
    "οκτ",
    "νοεμβριοσ",
    "νοεμβριου",
    "νοε",
    "δεκεμβριοσ",
    "δεκεμβριου",
    "δεκ",
];

fn has_bad_lookbehind(chars: &[char], start: usize) -> bool {
    if start == 0 {
        return false;
    }
    let prev = chars[start - 1];
    if is_word_alnum(prev) || matches!(prev, '*' | '#') {
        return true;
    }
    // Currency / copyright sign before digits with optional whitespace
    let mut k = start;
    while k > 0 && chars[k - 1].is_whitespace() {
        k -= 1;
    }
    if k > 0 && matches!(chars[k - 1], '€' | '$' | '£' | '¥' | '₹' | '©') {
        return true;
    }
    // Preceded by digit + separator ("210-555-1234", "23/11/2026", "1500.00")
    if start >= 2
        && chars[start - 2].is_ascii_digit()
        && matches!(prev, ' ' | '-' | '.' | '/' | ',' | ':')
    {
        return true;
    }
    // Preceded by currency code ("EUR 1500", "Rs. 1500")
    {
        let mut p = start;
        if p > 0 && chars[p - 1].is_whitespace() {
            p -= 1;
        }
        if p > 0 && chars[p - 1] == '.' {
            p -= 1;
        }
        const CURRENCIES: &[&str] = &["eur", "usd", "gbp", "chf", "inr", "rs", "ευρω"];
        if CURRENCIES.iter().any(|c| ends_with_word(chars, p, c)) {
            return true;
        }
    }
    // Preceded by label + optional '.' / ':' + space
    if prev == ' ' {
        let mut p = start - 1;
        if p > 0 && chars[p - 1] == ':' {
            p -= 1;
        }
        if p > 0 && chars[p - 1] == '.' {
            p -= 1;
        }
        const LABELS: &[&str] = &[
            "ending in",
            "ending with",
            "ending",
            "ends in",
            "ends with",
            "ends",
            "ref",
            "reference",
            "order",
            "invoice",
            "id",
            "no",
            "tel",
            "phone",
            "call",
            "τηλ",
        ];
        if LABELS.iter().any(|l| ends_with_word(chars, p, l)) {
            return true;
        }
        // Month before year: "24 Nov 2026" or "Nov. 2026" or "Nov, 2026"
        let mut mp = start - 1;
        if mp > 0 && chars[mp - 1] == ',' {
            mp -= 1;
        }
        if mp > 0 && chars[mp - 1] == '.' {
            mp -= 1;
        }
        if MONTHS.iter().any(|m| ends_with_word(chars, mp, m)) {
            return true;
        }
        // "November 24, 2026" or "Nov. 24th, 2026"
        if start >= 4 && chars[start - 2] == ',' {
            let mut dp = start - 2;
            // optional st/nd/rd/th
            if dp >= 2
                && matches!(
                    (chars[dp - 2], chars[dp - 1]),
                    ('s', 't') | ('n', 'd') | ('r', 'd') | ('t', 'h')
                )
            {
                dp -= 2;
            }
            let d_end = dp;
            while dp > 0 && chars[dp - 1].is_ascii_digit() {
                dp -= 1;
            }
            let d_len = d_end - dp;
            if (1..=2).contains(&d_len) && dp > 0 && chars[dp - 1] == ' ' {
                let mut m2 = dp - 1;
                if m2 > 0 && chars[m2 - 1] == '.' {
                    m2 -= 1;
                }
                if MONTHS.iter().any(|m| ends_with_word(chars, m2, m)) {
                    return true;
                }
            }
        }
    }
    false
}

fn has_bad_lookahead(chars: &[char], end: usize) -> bool {
    let n = chars.len();
    if end >= n {
        return false;
    }
    let next = chars[end];
    if is_word_alnum(next) || next == '…' {
        return true;
    }
    if matches!(next, ' ' | '-' | '.' | '/' | ',' | ':')
        && end + 1 < n
        && chars[end + 1].is_ascii_digit()
    {
        return true;
    }
    let mut p = end;
    if p < n && chars[p].is_whitespace() {
        p += 1;
    }
    if p < n {
        if matches!(chars[p], '€' | '$' | '£') {
            return true;
        }
        const TRAIL_CURRENCIES: &[&str] =
            &["euros", "euro", "eur", "usd", "gbp", "chf", "inr", "ευρω"];
        for &c in TRAIL_CURRENCIES {
            let clen = c.chars().count();
            if p + clen <= n
                && slice_eq(chars, p, c)
                && (p + clen == n || !is_word_alnum(chars[p + clen]))
            {
                return true;
            }
        }
    }
    false
}

fn near(chars: &[char], a_start: usize, a_end: usize, b_start: usize, b_end: usize) -> bool {
    let (from, to) = if a_end <= b_start {
        (a_end, b_start)
    } else if b_end <= a_start {
        (b_end, a_start)
    } else {
        (0, 0)
    };
    if to.saturating_sub(from) > MAX_GAP {
        return false;
    }
    !chars[from..to].iter().any(|&c| c == '\n' || c == '\r')
}

/// Extracts a one-time login code with ambiguity reporting (`OneTimeCode.Search`).
pub fn search(text: &str) -> CodeSearch {
    // Fast-path: a valid code always contains at least 4 ASCII digits.
    if text.len() < 4 || text.bytes().filter(u8::is_ascii_digit).take(4).count() < 4 {
        return CodeSearch {
            code: None,
            ambiguous: false,
        };
    }
    let chars = fold_chars(text);
    let keywords = find_keywords(&chars);
    if keywords.is_empty() {
        return CodeSearch {
            code: None,
            ambiguous: false,
        };
    }
    let starts: Vec<usize> = keywords.iter().map(|&(s, _)| s).collect();
    let n = chars.len();
    let mut found: HashSet<String> = HashSet::new();

    let mut i = 0;
    while i < n {
        if !chars[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        let mut d1 = 0;
        while i < n && chars[i].is_ascii_digit() {
            d1 += 1;
            i += 1;
        }
        // Check either 4..=8 continuous digits OR 2..=4 + (' ' | '-') + 2..=4
        let mut end = i;
        let mut valid_shape = (4..=8).contains(&d1);
        if (2..=4).contains(&d1)
            && i + 2 < n
            && matches!(chars[i], ' ' | '-')
            && chars[i + 1].is_ascii_digit()
        {
            let mut j = i + 1;
            let mut d2 = 0;
            while j < n && chars[j].is_ascii_digit() {
                d2 += 1;
                j += 1;
            }
            if (2..=4).contains(&d2) {
                end = j;
                i = j;
                valid_shape = true;
            }
        }
        if !valid_shape {
            continue;
        }
        if has_bad_lookbehind(&chars, start) || has_bad_lookahead(&chars, end) {
            continue;
        }
        let after = starts.partition_point(|&s| s < end);
        let is_near = (after < keywords.len()
            && near(&chars, keywords[after].0, keywords[after].1, start, end))
            || (after > 0
                && near(
                    &chars,
                    keywords[after - 1].0,
                    keywords[after - 1].1,
                    start,
                    end,
                ));
        if !is_near {
            continue;
        }
        let digits: String = chars[start..end]
            .iter()
            .copied()
            .filter(char::is_ascii_digit)
            .collect();
        if digits.len() >= 4 {
            found.insert(digits);
            if found.len() > 1 {
                return CodeSearch {
                    code: None,
                    ambiguous: true,
                };
            }
        }
    }

    if found.len() == 1 {
        CodeSearch {
            code: found.into_iter().next(),
            ambiguous: false,
        }
    } else {
        CodeSearch {
            code: None,
            ambiguous: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_standard_and_split_and_greek_codes() {
        assert_eq!(
            find("Your verification code is 482913."),
            Some("482913".into())
        );
        assert_eq!(find("Login OTP: 123-456"), Some("123456".into()));
        assert_eq!(find("Your code is 482 913"), Some("482913".into()));
        assert_eq!(
            find("Ο κωδικός επαλήθευσης είναι 774120"),
            Some("774120".into())
        );
    }

    #[test]
    fn rejects_non_codes_and_ambiguity() {
        assert_eq!(find("Your zip code is 90210"), None);
        assert_eq!(find("Promo code 5000 off"), None);
        assert_eq!(find("Code postal 75001"), None);
        assert_eq!(find("Card ending in 4321 verification failed"), None);
        assert_eq!(find("Verification receipt EUR 1500"), None);
        assert_eq!(find("Security code notice 24 Nov 2026"), None);
        assert_eq!(find("Your code is 1234…"), None);
        let amb = search("Your code is 123456 or 654321");
        assert!(amb.code.is_none());
        assert!(amb.ambiguous);
        // Fast-path skips messages with < 4 digits cleanly
        assert_eq!(
            search("Just saying hello, no code here!"),
            CodeSearch {
                code: None,
                ambiguous: false
            }
        );
        assert_eq!(
            search("Code 123"),
            CodeSearch {
                code: None,
                ambiguous: false
            }
        );
    }
}
