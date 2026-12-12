//! JSONC comment/trailing-comma stripping and `.NET System.Text.Json`-compatible escaping.

use std::fmt::Write as _;
use std::io;

use serde_json::Value;
use serde_json::ser::{CharEscape, Formatter};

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

const HEX_UPPER: &[u8; 16] = b"0123456789ABCDEF";

#[inline]
fn encode_u16_escape(unit: u16) -> [u8; 6] {
    [
        b'\\',
        b'u',
        HEX_UPPER[((unit >> 12) & 0xF) as usize],
        HEX_UPPER[((unit >> 8) & 0xF) as usize],
        HEX_UPPER[((unit >> 4) & 0xF) as usize],
        HEX_UPPER[(unit & 0xF) as usize],
    ]
}

#[inline]
fn push_u16_escape(out: &mut String, unit: u16) {
    let buf = encode_u16_escape(unit);
    // SAFETY: `encode_u16_escape` only emits ASCII bytes (`\u` + hex digits).
    out.push_str(unsafe { std::str::from_utf8_unchecked(&buf) });
}

#[inline]
fn needs_dotnet_escape_ascii(b: u8, escape_html: bool) -> bool {
    b < 0x20
        || b == b'"'
        || b == b'\\'
        || b == 0x7F
        || (escape_html && matches!(b, b'<' | b'>' | b'&' | b'\'' | b'+'))
}

#[inline]
fn needs_dotnet_escape_char(ch: char, escape_html: bool) -> bool {
    let cp = ch as u32;
    if cp < 0x80 {
        needs_dotnet_escape_ascii(cp as u8, escape_html)
    } else {
        cp > 0xFFFF || matches!(cp, 0x00A0 | 0x00AD | 0x2028 | 0x2029)
    }
}

/// Escapes a string with UTF-16 surrogate pairs for astral code points (`> U+FFFF`) and `\u00A0`
/// to match `.NET System.Text.Json`'s default JSON string output (`IconText.cs` / `Results.Json`).
pub fn write_dotnet_json_string(out: &mut String, s: &str, escape_html: bool) {
    out.push('"');
    let bytes = s.as_bytes();
    let mut start = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b < 0x80 {
            if !needs_dotnet_escape_ascii(b, escape_html) {
                i += 1;
                continue;
            }
            if i > start {
                out.push_str(&s[start..i]);
            }
            match b {
                b'"' => out.push_str("\\\""),
                b'\\' => out.push_str("\\\\"),
                0x08 => out.push_str("\\b"),
                0x0C => out.push_str("\\f"),
                b'\n' => out.push_str("\\n"),
                b'\r' => out.push_str("\\r"),
                b'\t' => out.push_str("\\t"),
                b'<' => out.push_str("\\u003C"),
                b'>' => out.push_str("\\u003E"),
                b'&' => out.push_str("\\u0026"),
                b'\'' => out.push_str("\\u0027"),
                b'+' => out.push_str("\\u002B"),
                _ => push_u16_escape(out, b as u16),
            }
            i += 1;
            start = i;
        } else {
            let ch = s[i..].chars().next().unwrap();
            let clen = ch.len_utf8();
            if !needs_dotnet_escape_char(ch, escape_html) {
                i += clen;
                continue;
            }
            if i > start {
                out.push_str(&s[start..i]);
            }
            let cp = ch as u32;
            if cp > 0xFFFF {
                let mut buf = [0u16; 2];
                for &mut unit in ch.encode_utf16(&mut buf) {
                    push_u16_escape(out, unit);
                }
            } else {
                push_u16_escape(out, cp as u16);
            }
            i += clen;
            start = i;
        }
    }
    if start < bytes.len() {
        out.push_str(&s[start..]);
    }
    out.push('"');
}

/// Zero-DOM compact `serde_json` formatter matching `to_dotnet_json(val, false, true)` byte-for-byte.
pub struct DotnetCompactFormatter;

impl Formatter for DotnetCompactFormatter {
    #[inline]
    fn write_char_escape<W>(&mut self, writer: &mut W, char_escape: CharEscape) -> io::Result<()>
    where
        W: ?Sized + io::Write,
    {
        match char_escape {
            CharEscape::Quote => writer.write_all(b"\\\""),
            CharEscape::ReverseSolidus => writer.write_all(b"\\\\"),
            CharEscape::Solidus => writer.write_all(b"\\/"),
            CharEscape::Backspace => writer.write_all(b"\\b"),
            CharEscape::FormFeed => writer.write_all(b"\\f"),
            CharEscape::LineFeed => writer.write_all(b"\\n"),
            CharEscape::CarriageReturn => writer.write_all(b"\\r"),
            CharEscape::Tab => writer.write_all(b"\\t"),
            CharEscape::AsciiControl(byte) => {
                let buf = encode_u16_escape(byte as u16);
                writer.write_all(&buf)
            }
        }
    }

    #[inline]
    fn write_string_fragment<W>(&mut self, writer: &mut W, fragment: &str) -> io::Result<()>
    where
        W: ?Sized + io::Write,
    {
        let bytes = fragment.as_bytes();
        // Fast path: pure printable ASCII without 0x7F needs zero scanning or escaping.
        if bytes.iter().all(|&b| (0x20..0x7F).contains(&b)) {
            return writer.write_all(bytes);
        }
        let mut start = 0usize;
        let mut i = 0usize;
        while i < bytes.len() {
            let b = bytes[i];
            if b < 0x80 {
                if b == 0x7F {
                    if i > start {
                        writer.write_all(&bytes[start..i])?;
                    }
                    writer.write_all(b"\\u007F")?;
                    i += 1;
                    start = i;
                } else {
                    i += 1;
                }
            } else {
                let ch = fragment[i..].chars().next().unwrap();
                let clen = ch.len_utf8();
                let cp = ch as u32;
                if cp > 0xFFFF || matches!(cp, 0x00A0 | 0x00AD | 0x2028 | 0x2029) {
                    if i > start {
                        writer.write_all(&bytes[start..i])?;
                    }
                    if cp > 0xFFFF {
                        let mut buf = [0u16; 2];
                        for &mut unit in ch.encode_utf16(&mut buf) {
                            writer.write_all(&encode_u16_escape(unit))?;
                        }
                    } else {
                        writer.write_all(&encode_u16_escape(cp as u16))?;
                    }
                    i += clen;
                    start = i;
                } else {
                    i += clen;
                }
            }
        }
        if start < bytes.len() {
            writer.write_all(&bytes[start..])?;
        }
        Ok(())
    }
}

/// Writes a JSON string using `UnsafeRelaxedJsonEscaping` (matches `serde_json::to_string` without temp allocation).
fn write_relaxed_json_string(out: &mut String, s: &str) {
    out.push('"');
    let bytes = s.as_bytes();
    let mut start = 0usize;
    for (i, &b) in bytes.iter().enumerate() {
        if b >= 0x20 && b != b'"' && b != b'\\' {
            continue;
        }
        if i > start {
            out.push_str(&s[start..i]);
        }
        match b {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            0x08 => out.push_str("\\b"),
            0x0C => out.push_str("\\f"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            _ => {
                // Match serde_json lowercase `\u00xx` for relaxed config strings.
                let _ = write!(out, "\\u{:04x}", b);
            }
        }
        start = i + 1;
    }
    if start < bytes.len() {
        out.push_str(&s[start..]);
    }
    out.push('"');
}

/// Formats a `serde_json::Value` using `.NET System.Text.Json` conventions:
/// - `pretty`: 2-space indentation, empty `{}` and `[]` stay compact on one line (matches `WriteIndented = true`).
/// - `escape_astral_all`: `true` for `Results.Json` (escapes astral `> U+FFFF` as UTF-16 surrogate pairs and `\u00A0`,
///   leaving BMP UTF-8 and `'` intact); `false` for `ConfigStore.WriteOpts` (only forces astral escaping on `icon` fields).
pub fn to_dotnet_json(val: &Value, pretty: bool, escape_astral_all: bool) -> String {
    let mut out = String::with_capacity(if pretty { 4096 } else { 512 });
    write_val(&mut out, val, pretty, escape_astral_all, 0, false);
    out
}

fn write_indent(out: &mut String, depth: usize) {
    const SPACES: &str = "                                ";
    let mut rem = depth * 2;
    while rem > 0 {
        let take = rem.min(SPACES.len());
        out.push_str(&SPACES[..take]);
        rem -= take;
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
        Value::Number(n) => {
            let _ = write!(out, "{n}");
        }
        Value::String(s) => {
            if escape_astral_all || force_escape_astral {
                write_dotnet_json_string(out, s, false);
            } else {
                write_relaxed_json_string(out, s);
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
