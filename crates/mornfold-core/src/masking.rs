//! Secret masking for display hints and log redaction (D-15, Pitfall 9).
//!
//! [`mask`] produces the `masked_hint` stored next to every vault row at
//! write time, so the UI never needs the plaintext to show which key is
//! which. [`redact_text`] is a defence-in-depth filter for log lines: it
//! hides known provider tokens, `Bearer` tokens and the values of
//! `Authorization`, `x-api-key` and `x-goog-api-key` headers.
//!
//! No regex crate is used; the scanner works on ASCII patterns and walks
//! UTF-8 text char by char, so multi-byte input never panics.

use std::borrow::Cow;

/// Known provider key prefixes. For masking only the single LONGEST
/// matching prefix is considered.
const KNOWN_PREFIXES: &[&str] = &[
    "sk-ant-",
    "sk-or-v1-",
    "sk-or-",
    "sk-proj-",
    "sk-svcacct-",
    "sk-admin-",
    "sk-",
    "AIza",
    "ghp_",
    "github_pat_",
    "xoxb-",
    "xoxp-",
];

/// Header names whose whole value is redacted (matched case-insensitively,
/// including the trailing colon).
const SECRET_HEADERS: &[&str] = &["authorization:", "x-api-key:", "x-goog-api-key:"];

const BEARER: &str = "bearer ";
const DOTS: &str = "••••";
const STARS: &str = "****";

/// Minimum number of token characters after a prefix before `redact_text`
/// treats the run as a secret.
const MIN_TOKEN_CHARS: usize = 8;

/// Masks a secret for display: `sk-ant-••••a1b2`.
///
/// Rules (D-15):
/// - fewer than 12 chars: `••••` plus the last 2 chars (values under 6 chars
///   show only `••••`, so a tiny value is never mostly revealed);
/// - otherwise take the single longest known prefix the value starts with;
///   if one exists and at least 8 chars stay hidden between it and the last
///   4, show `prefix••••last4`; else `••••last4`. Shorter prefixes are never
///   tried as a fallback.
///
/// Never reveals more than 4 trailing characters.
pub fn mask(value: &str) -> String {
    let chars: Vec<char> = value.chars().collect();
    let n = chars.len();

    if n < 12 {
        if n < 6 {
            return DOTS.to_string();
        }
        let tail: String = chars[n - 2..].iter().collect();
        return format!("{DOTS}{tail}");
    }

    let tail: String = chars[n - 4..].iter().collect();
    let prefix = KNOWN_PREFIXES
        .iter()
        .filter(|p| value.starts_with(**p))
        .max_by_key(|p| p.len());

    match prefix {
        // Prefixes are ASCII, so byte length == char count.
        Some(p) if n - p.len() - 4 >= 8 => format!("{p}{DOTS}{tail}"),
        _ => format!("{DOTS}{tail}"),
    }
}

/// Redacts secrets from free text (log lines, error messages).
///
/// - `Authorization:`, `x-api-key:` and `x-goog-api-key:` (any case): the
///   rest of the value up to end-of-line or a quote becomes ` ****`.
/// - A known key prefix or `Bearer ` at a word boundary followed by at least
///   8 chars of `[A-Za-z0-9_.-]`: the prefix is kept, the run becomes `****`.
///
/// Returns `Cow::Borrowed` when nothing matched (no allocation).
pub fn redact_text(input: &str) -> Cow<'_, str> {
    let bytes = input.as_bytes();
    let mut out: Option<String> = None;
    let mut copied_until = 0usize;
    let mut i = 0usize;

    while i < bytes.len() {
        if let Some((keep_end, skip_end, replacement)) = match_at(input, i) {
            let buf = out.get_or_insert_with(|| String::with_capacity(input.len()));
            buf.push_str(&input[copied_until..keep_end]);
            buf.push_str(replacement);
            copied_until = skip_end;
            i = skip_end;
            continue;
        }
        // Advance one full UTF-8 char.
        i += input[i..].chars().next().map_or(1, char::len_utf8);
    }

    match out {
        None => Cow::Borrowed(input),
        Some(mut buf) => {
            buf.push_str(&input[copied_until..]);
            Cow::Owned(buf)
        }
    }
}

/// Tries every redaction rule at byte offset `i` (always a char boundary).
/// Returns `(end of kept text, end of skipped text, replacement)`.
fn match_at(input: &str, i: usize) -> Option<(usize, usize, &'static str)> {
    let rest = &input.as_bytes()[i..];

    for header in SECRET_HEADERS {
        if starts_with_ignore_case(rest, header.as_bytes()) {
            let keep_end = i + header.len();
            let value_end = input[keep_end..]
                .find(['\n', '\r', '"', '\''])
                .map_or(input.len(), |off| keep_end + off);
            // Skip only if there is something to hide.
            if input[keep_end..value_end].trim().is_empty() {
                return None;
            }
            return Some((keep_end, value_end, " ****"));
        }
    }

    if !at_word_boundary(input, i) {
        return None;
    }

    let prefix_len = KNOWN_PREFIXES
        .iter()
        .filter(|p| rest.starts_with(p.as_bytes()))
        .map(|p| p.len())
        .max()
        .or_else(|| starts_with_ignore_case(rest, BEARER.as_bytes()).then_some(BEARER.len()))?;

    let token_start = i + prefix_len;
    let token_len = input.as_bytes()[token_start..]
        .iter()
        .take_while(|b| is_token_byte(**b))
        .count();
    if token_len < MIN_TOKEN_CHARS {
        return None;
    }
    Some((token_start, token_start + token_len, STARS))
}

fn starts_with_ignore_case(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.len() >= needle.len() && haystack[..needle.len()].eq_ignore_ascii_case(needle)
}

fn is_token_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.')
}

/// True when the char before `i` is not part of a word/token, so `task-…`
/// or `disk-…` never count as an `sk-` prefix.
fn at_word_boundary(input: &str, i: usize) -> bool {
    match input[..i].chars().next_back() {
        None => true,
        Some(c) => !(c.is_alphanumeric() || c == '_' || c == '-' || c == '.'),
    }
}
