//! JSONC comment/trailing-comma stripping and `.NET System.Text.Json`-compatible escaping.

use serde_json::Value;

/// Strips `//` line comments, `/* ... */` block comments, and trailing commas before `}` / `]`
/// while preserving string literals verbatim.
pub fn strip_jsonc(input: &str) -> String {
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut no_comments = String::with_capacity(len);
    let mut i = 0;
    let mut in_str = false;
    let mut escaped = false;

    while i < len {
        let b = bytes[i];
        if in_str {
            let ch = input[i..].chars().next().unwrap();
            no_comments.push(ch);
            i += ch.len_utf8();
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_str = false;
            }
            continue;
        }
        if b == b'"' {
            in_str = true;
            no_comments.push('"');
            i += 1;
            continue;
        }
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
            i += 2;
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                if bytes[i] == b'\n' {
                    no_comments.push('\n');
                }
                i += 1;
            }
            i = (i + 2).min(len);
            continue;
        }
        let ch = input[i..].chars().next().unwrap();
        no_comments.push(ch);
        i += ch.len_utf8();
    }

    // Second pass: remove trailing commas before `}` or `]` outside strings
    let nb = no_comments.as_bytes();
    let nlen = nb.len();
    let mut out = String::with_capacity(nlen);
    let mut j = 0;
    in_str = false;
    escaped = false;

    while j < nlen {
        let b = nb[j];
        if in_str {
            let ch = no_comments[j..].chars().next().unwrap();
            out.push(ch);
            j += ch.len_utf8();
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_str = false;
            }
            continue;
        }
        if b == b'"' {
            in_str = true;
            out.push('"');
            j += 1;
            continue;
        }
        if b == b',' {
            let mut k = j + 1;
            while k < nlen && nb[k].is_ascii_whitespace() {
                k += 1;
            }
            if k < nlen && (nb[k] == b'}' || nb[k] == b']') {
                j += 1;
                continue;
            }
        }
        let ch = no_comments[j..].chars().next().unwrap();
        out.push(ch);
        j += ch.len_utf8();
    }
    out
}

/// Escapes a string with UTF-16 surrogate pairs for astral code points (`> U+FFFF`) and `\u00A0`
/// to match `.NET System.Text.Json`'s default JSON string output (`IconText.cs` / `Results.Json`).
pub fn write_dotnet_json_string(out: &mut String, s: &str, escape_html: bool) {
    out.push('"');
    for ch in s.chars() {
        let cp = ch as u32;
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\x08' => out.push_str("\\b"),
            '\x0C' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '<' if escape_html => out.push_str("\\u003C"),
            '>' if escape_html => out.push_str("\\u003E"),
            '&' if escape_html => out.push_str("\\u0026"),
            '\'' if escape_html => out.push_str("\\u0027"),
            '+' if escape_html => out.push_str("\\u002B"),
            _ if cp < 0x20
                || cp == 0x7F
                || cp == 0x00A0
                || cp == 0x00AD
                || cp == 0x2028
                || cp == 0x2029 =>
            {
                out.push_str(&format!("\\u{cp:04X}"));
            }
            _ if cp > 0xFFFF => {
                let mut buf = [0u16; 2];
                for unit in ch.encode_utf16(&mut buf) {
                    out.push_str(&format!("\\u{unit:04X}"));
                }
            }
            _ => out.push(ch),
        }
    }
    out.push('"');
}

/// Formats a `serde_json::Value` using `.NET System.Text.Json` conventions:
/// - `pretty`: 2-space indentation, empty `{}` and `[]` stay compact on one line (matches `WriteIndented = true`).
/// - `escape_astral_all`: `true` for `Results.Json` (escapes astral `> U+FFFF` as UTF-16 surrogate pairs and `\u00A0`,
///   leaving BMP UTF-8 and `'` intact); `false` for `ConfigStore.WriteOpts` (only forces astral escaping on `icon` fields).
pub fn to_dotnet_json(val: &Value, pretty: bool, escape_astral_all: bool) -> String {
    let mut out = String::new();
    write_val(&mut out, val, pretty, escape_astral_all, 0, false);
    out
}

fn write_indent(out: &mut String, depth: usize) {
    for _ in 0..depth {
        out.push_str("  ");
    }
}

fn write_val(
    out: &mut String,
    val: &Value,
    pretty: bool,
    escape_astral_all: bool,
    depth: usize,
    force_escape_astral: bool,
) {
    match val {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => out.push_str(&n.to_string()),
        Value::String(s) => {
            if escape_astral_all || force_escape_astral {
                write_dotnet_json_string(out, s, false);
            } else {
                // UnsafeRelaxedJsonEscaping keeps UTF-8 verbatim (only escapes control chars / quotes / backslashes)
                if let Ok(encoded) = serde_json::to_string(s) {
                    out.push_str(&encoded);
                } else {
                    write_dotnet_json_string(out, s, false);
                }
            }
        }
        Value::Array(arr) => {
            if arr.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push('[');
            for (idx, item) in arr.iter().enumerate() {
                if idx > 0 {
                    out.push(',');
                }
                if pretty {
                    out.push('\n');
                    write_indent(out, depth + 1);
                }
                write_val(out, item, pretty, escape_astral_all, depth + 1, false);
            }
            if pretty {
                out.push('\n');
                write_indent(out, depth);
            }
            out.push(']');
        }
        Value::Object(map) => {
            if map.is_empty() {
                out.push_str("{}");
                return;
            }
            out.push('{');
            for (idx, (k, v)) in map.iter().enumerate() {
                if idx > 0 {
                    out.push(',');
                }
                if pretty {
                    out.push('\n');
                    write_indent(out, depth + 1);
                }
                write_dotnet_json_string(out, k, false);
                out.push_str(if pretty { ": " } else { ":" });
                let is_icon = k == "icon";
                write_val(out, v, pretty, escape_astral_all, depth + 1, is_icon);
            }
            if pretty {
                out.push('\n');
                write_indent(out, depth);
            }
            out.push('}');
        }
    }
}

/// Formats a `serde_json::Error` using `.NET System.Text.Json.JsonReaderException` diagnostics
/// (0-based `LineNumber` and `BytePositionInLine`, offending character description).
pub fn format_dotnet_json_error(input: &str, err: &serde_json::Error) -> String {
    let line_num = err.line().saturating_sub(1);
    let col_idx = err.column().saturating_sub(1);
    let line_str = input.split('\n').nth(line_num).unwrap_or("");
    let byte_pos = line_str
        .char_indices()
        .nth(col_idx)
        .map(|(b, _)| b)
        .unwrap_or(line_str.len());
    let offending = line_str[byte_pos..].chars().next();
    let raw = err.to_string();

    if raw.starts_with("key must be a string")
        && let Some(ch) = offending
    {
        return format!(
            "'{ch}' is an invalid start of a property name. Expected a '\"'. Path: $ | LineNumber: {line_num} | BytePositionInLine: {byte_pos}."
        );
    }
    if raw.starts_with("expected value")
        && let Some(ch) = offending
    {
        return format!(
            "'{ch}' is an invalid start of a value. Path: $ | LineNumber: {line_num} | BytePositionInLine: {byte_pos}."
        );
    }
    if raw.starts_with("trailing characters")
        && let Some(ch) = offending
    {
        return format!(
            "'{ch}' is invalid after a single JSON value. Expected end of data. Path: $ | LineNumber: {line_num} | BytePositionInLine: {byte_pos}."
        );
    }
    if raw.starts_with("EOF while parsing") {
        if input.trim().is_empty() {
            return format!(
                "The input does not contain any JSON tokens. Expected the input to start with a valid JSON token, when isFinalBlock is true. Path: $ | LineNumber: {line_num} | BytePositionInLine: {byte_pos}."
            );
        }
        return format!(
            "Expected depth to be zero at the end of the JSON payload. There is an open JSON object or array that should be closed. Path: $ | LineNumber: {line_num} | BytePositionInLine: {byte_pos}."
        );
    }
    raw
}
