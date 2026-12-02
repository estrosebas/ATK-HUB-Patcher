use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuoteKind {
    Double,
    Single,
    Template,
}

#[derive(Debug, Clone)]
struct StringSpan {
    start: usize,
    end: usize,
    inner_start: usize,
    inner_end: usize,
    quote: QuoteKind,
}

pub fn has_cjk(s: &str) -> bool {
    s.chars().any(|c| {
        ('\u{4E00}'..='\u{9FFF}').contains(&c) || ('\u{3040}'..='\u{30FF}').contains(&c)
    })
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b == b'$' || b >= 0x80
}

fn is_ident_part(b: u8) -> bool {
    is_ident_start(b) || b.is_ascii_digit()
}

fn keyword_allows_regex(word: &str) -> bool {
    matches!(
        word,
        "return"
            | "case"
            | "throw"
            | "in"
            | "of"
            | "typeof"
            | "void"
            | "delete"
            | "new"
            | "yield"
            | "await"
            | "else"
            | "do"
    )
}

fn is_lang_self_name(s: &str) -> bool {
    matches!(
        s.trim(),
        "简体中文" | "繁體中文" | "日本語" | "한국어" | "中文" | "日本語 (JP)"
    )
}

/// Extract JS string literals and template literal chunks accurately while respecting
/// comments, regex literals, escapes, and nested `${...}` expressions.
fn extract_js_spans(code: &str) -> Vec<StringSpan> {
    let bytes = code.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut results = Vec::new();
    let mut last_tok: u8 = 0; // 0 = empty/op (regex allowed), 1 = ident/num/close (division)
    let mut template_brace_depths: Vec<usize> = Vec::new();

    let read_template_part =
        |start_pos: usize, results: &mut Vec<StringSpan>, depths: &mut Vec<usize>| -> (usize, u8) {
            let mut j = start_pos + 1;
            while j < len {
                let c = bytes[j];
                if c == b'\\' {
                    j = (j + 2).min(len);
                    continue;
                }
                if c == b'`' {
                    results.push(StringSpan {
                        start: start_pos,
                        end: j + 1,
                        inner_start: start_pos + 1,
                        inner_end: j,
                        quote: QuoteKind::Template,
                    });
                    return (j + 1, 1);
                }
                if c == b'$' && j + 1 < len && bytes[j + 1] == b'{' {
                    results.push(StringSpan {
                        start: start_pos,
                        end: j + 2,
                        inner_start: start_pos + 1,
                        inner_end: j,
                        quote: QuoteKind::Template,
                    });
                    depths.push(0);
                    return (j + 2, 0);
                }
                j += 1;
            }
            (len, 1)
        };

    while i < len {
        let c = bytes[i];
        // ASCII whitespace
        if matches!(c, b' ' | b'\t' | b'\n' | b'\r') {
            i += 1;
            continue;
        }
        // Line comment
        if c == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
            i += 2;
            while i < len && bytes[i] != b'\n' && bytes[i] != b'\r' {
                i += 1;
            }
            continue;
        }
        // Block comment
        if c == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(len);
            continue;
        }
        // Single or double quoted string
        if c == b'"' || c == b'\'' {
            let q = c;
            let start = i;
            i += 1;
            while i < len {
                let ch = bytes[i];
                if ch == b'\\' {
                    i = (i + 2).min(len);
                    continue;
                }
                if ch == q {
                    i += 1;
                    break;
                }
                i += 1;
            }
            if i > start + 1 {
                results.push(StringSpan {
                    start,
                    end: i,
                    inner_start: start + 1,
                    inner_end: i - 1,
                    quote: if q == b'"' {
                        QuoteKind::Double
                    } else {
                        QuoteKind::Single
                    },
                });
            }
            last_tok = 1;
            continue;
        }
        // Template literal start
        if c == b'`' {
            let (next_i, next_tok) = read_template_part(i, &mut results, &mut template_brace_depths);
            i = next_i;
            last_tok = next_tok;
            continue;
        }
        // Braces inside template `${...}`
        if c == b'{' {
            if let Some(top) = template_brace_depths.last_mut() {
                *top += 1;
            }
            i += 1;
            last_tok = 0;
            continue;
        }
        if c == b'}' {
            if let Some(&top) = template_brace_depths.last() {
                if top == 0 {
                    template_brace_depths.pop();
                    let (next_i, next_tok) =
                        read_template_part(i, &mut results, &mut template_brace_depths);
                    i = next_i;
                    last_tok = next_tok;
                    continue;
                } else if let Some(top_mut) = template_brace_depths.last_mut() {
                    *top_mut -= 1;
                }
            }
            i += 1;
            last_tok = 1;
            continue;
        }
        // Regex literal vs division
        if c == b'/' {
            if last_tok == 0 {
                i += 1;
                let mut in_class = false;
                while i < len {
                    let ch = bytes[i];
                    if ch == b'\\' {
                        i = (i + 2).min(len);
                        continue;
                    }
                    if ch == b'[' {
                        in_class = true;
                    } else if ch == b']' {
                        in_class = false;
                    } else if ch == b'/' && !in_class {
                        i += 1;
                        break;
                    } else if ch == b'\n' || ch == b'\r' {
                        break;
                    }
                    i += 1;
                }
                while i < len && is_ident_part(bytes[i]) {
                    i += 1;
                }
                last_tok = 1;
                continue;
            } else {
                i += 1;
                last_tok = 0;
                continue;
            }
        }
        // Identifier / keyword
        if is_ident_start(c) {
            let start = i;
            i += 1;
            while i < len && is_ident_part(bytes[i]) {
                i += 1;
            }
            let word = &code[start..i];
            last_tok = if keyword_allows_regex(word) { 0 } else { 1 };
            continue;
        }
        // Number
        if c.is_ascii_digit() {
            i += 1;
            while i < len && (is_ident_part(bytes[i]) || bytes[i] == b'.') {
                i += 1;
            }
            last_tok = 1;
            continue;
        }
        last_tok = if c == b')' || c == b']' { 1 } else { 0 };
        i += 1;
    }

    results
}

fn escape_for_quote(input: &str, quote: QuoteKind) -> String {
    let mut out = String::with_capacity(input.len() + 8);
    let chars: Vec<char> = input.chars().collect();
    let len = chars.len();
    let mut i = 0;

    while i < len {
        let ch = chars[i];
        match ch {
            '\r' => out.push_str("\\r"),
            '\n' => out.push_str("\\n"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            '\\' => {
                // Keep existing escape sequences intact
                out.push('\\');
                if i + 1 < len {
                    i += 1;
                    out.push(chars[i]);
                }
            }
            '"' if quote == QuoteKind::Double => out.push_str("\\\""),
            '\'' if quote == QuoteKind::Single => out.push_str("\\'"),
            '`' if quote == QuoteKind::Template => out.push_str("\\`"),
            '$' if quote == QuoteKind::Template && i + 1 < len && chars[i + 1] == '{' => {
                out.push_str("\\${");
                i += 1;
            }
            _ => out.push(ch),
        }
        i += 1;
    }
    out
}

fn is_comparison_prefix(pre: &str) -> bool {
    let t = pre.trim_end();
    t.ends_with("===") || t.ends_with("!==") || t.ends_with("==") || t.ends_with("!=")
}

fn is_comparison_suffix(post: &str) -> bool {
    let t = post.trim_start();
    t.starts_with("===") || t.starts_with("!==") || t.starts_with("==") || t.starts_with("!=")
}

fn is_console_or_logger_call(pre: &str) -> bool {
    // Check if there's an unclosed logger call right before this string literal
    let markers = [
        "console.log(",
        "console.warn(",
        "console.error(",
        "console.info(",
        "console.debug(",
        "Oe.log(",
        "Oe.warn(",
        "Oe.error(",
        "Oe.info(",
        "Oe.debug(",
        "Ve.log(",
        "Ve.warn(",
        "Ve.error(",
        "Ve.info(",
        "Ve.debug(",
        "logger.log(",
        "logger.warn(",
        "logger.error(",
        "logger.info(",
        "logger.debug(",
    ];
    for m in markers {
        if let Some(pos) = pre.rfind(m) {
            let after = &pre[pos + m.len()..];
            if !after.contains(')') {
                return true;
            }
        }
    }
    false
}

fn floor_char_boundary(s: &str, mut idx: usize) -> usize {
    idx = idx.min(s.len());
    while idx > 0 && !s.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

fn ceil_char_boundary(s: &str, mut idx: usize) -> usize {
    idx = idx.min(s.len());
    while idx < s.len() && !s.is_char_boundary(idx) {
        idx += 1;
    }
    idx
}

/// Detect the pinyin-pro dictionary byte span in demoMode.store so we never touch it.
fn detect_pinyin_span(code: &str) -> Option<(usize, usize)> {
    let anchor = code.find("\"yī\":[\"一\"")?;
    let fallback_start = floor_char_boundary(code, anchor.saturating_sub(5000));
    let start = code[..anchor].rfind("={").unwrap_or(fallback_start);
    // Find the last pinyin tone character within 300 KB after start
    let search_end = floor_char_boundary(code, start + 350_000);
    let slice = &code[start..search_end];
    let mut last_tone_rel = 0usize;
    for (idx, ch) in slice.char_indices() {
        if matches!(
            ch,
            'ā' | 'á'
                | 'ǎ'
                | 'à'
                | 'ē'
                | 'é'
                | 'ě'
                | 'è'
                | 'ī'
                | 'í'
                | 'ǐ'
                | 'ì'
                | 'ō'
                | 'ó'
                | 'ǒ'
                | 'ò'
                | 'ū'
                | 'ú'
                | 'ǔ'
                | 'ù'
                | 'ǖ'
                | 'ǘ'
                | 'ǚ'
                | 'ǜ'
        ) {
            last_tone_rel = idx;
        }
    }
    let abs_last = start + last_tone_rel;
    let look_end = floor_char_boundary(code, abs_last + 500);
    let end = if let Some(rel_end) = code[abs_last..look_end].find("};") {
        abs_last + rel_end + 2
    } else {
        floor_char_boundary(code, abs_last + 200)
    };
    Some((start, end))
}

/// Replace all matching hardcoded CJK string literals in a JS or JSON file using `translations`.
/// Returns `(patched_code, replacement_count)`.
pub fn patch_hardcoded_strings(
    code: &str,
    is_json: bool,
    translations: &HashMap<String, String>,
) -> (String, usize) {
    if !has_cjk(code) {
        return (code.to_string(), 0);
    }

    let pinyin_span = if !is_json && code.len() > 2_000_000 {
        detect_pinyin_span(code)
    } else {
        None
    };

    let spans = extract_js_spans(code);
    let mut edits: Vec<(usize, usize, String)> = Vec::new();

    for sp in spans {
        if let Some((ps, pe)) = pinyin_span {
            if sp.start >= ps && sp.end <= pe {
                continue;
            }
        }
        if !code.is_char_boundary(sp.inner_start) || !code.is_char_boundary(sp.inner_end) {
            continue;
        }
        let raw = &code[sp.inner_start..sp.inner_end];
        if !has_cjk(raw) {
            continue;
        }
        if is_lang_self_name(raw) {
            continue;
        }

        let Some(es_text) = translations.get(raw) else {
            continue;
        };

        let post_end = floor_char_boundary(code, sp.end + 20);
        let post = &code[sp.end..post_end];

        if is_json {
            if post.trim_start().starts_with(':') {
                continue;
            }
        } else {
            let pre_start = ceil_char_boundary(code, sp.start.saturating_sub(64));
            let pre = &code[pre_start..sp.start];

            // Skip JS object keys ("中文": ...) unless part of a ternary (`? "中文" :`)
            if post.trim_start().starts_with(':') && !pre.trim_end().ends_with('?') {
                continue;
            }
            if is_comparison_prefix(pre) || is_comparison_suffix(post) {
                continue;
            }
            if is_console_or_logger_call(pre) {
                continue;
            }
        }

        let escaped = escape_for_quote(es_text, sp.quote);
        edits.push((sp.inner_start, sp.inner_end, escaped));
    }

    if edits.is_empty() {
        return (code.to_string(), 0);
    }

    // Apply edits from end to start so byte offsets remain valid
    let mut out = String::with_capacity(code.len() + edits.len() * 16);
    let mut cursor = 0usize;
    let mut count = 0usize;
    for (s, e, rep) in edits {
        if s < cursor {
            continue;
        }
        out.push_str(&code[cursor..s]);
        out.push_str(&rep);
        cursor = e;
        count += 1;
    }
    out.push_str(&code[cursor..]);
    (out, count)
}
