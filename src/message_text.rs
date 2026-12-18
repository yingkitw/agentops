//! Parse user-facing message blobs (XML wrappers, JSON, YAML-ish) for titles and body text.

use crate::providers::cursor_transcript::truncate_label;

/// Short label for session lists (extracts `<user_query>`, first line, etc.).
pub fn display_title(raw: &str, max: usize) -> String {
    let body = normalize_user_body(raw);
    let first = body
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("(untitled)");
    truncate_label(first, max)
}

/// Full conversational text for flow nodes / detail panes.
pub fn normalize_user_body(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    if let Some(q) = extract_xml_tag(trimmed, "user_query") {
        return q.trim().to_string();
    }

    if trimmed.starts_with('{') || trimmed.starts_with('[') {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(trimmed) {
            return json_value_to_text(&v);
        }
    }

    if looks_like_yaml_user_message(trimmed) {
        return trimmed.to_string();
    }

    strip_xml_wrapper_tags(trimmed)
}

fn extract_xml_tag(s: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = s.find(&open)? + open.len();
    let rest = s.get(start..)?;
    let end = rest.find(&close)?;
    Some(rest[..end].trim().to_string())
}

fn strip_xml_wrapper_tags(s: &str) -> String {
    let mut out = String::new();
    let mut i = 0;
    let bytes = s.as_bytes();
    while i < bytes.len() {
        if bytes[i] == b'<' {
            if let Some(close) = s[i..].find('>') {
                i += close + 1;
                continue;
            }
        }
        out.push(bytes[i] as char);
        i += 1;
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn looks_like_yaml_user_message(s: &str) -> bool {
    s.lines().any(|l| {
        let t = l.trim();
        t.contains(": ")
            && !t.starts_with('<')
            && !t.starts_with('{')
            && t.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
    })
}

fn json_value_to_text(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Object(map) => {
            for key in ["text", "message", "content", "user_query", "query", "prompt"] {
                if let Some(val) = map.get(key) {
                    let t = json_value_to_text(val);
                    if !t.is_empty() {
                        return t;
                    }
                }
            }
            serde_json::to_string_pretty(v).unwrap_or_else(|_| v.to_string())
        }
        serde_json::Value::Array(arr) => arr
            .iter()
            .map(json_value_to_text)
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n"),
        _ => v.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_user_query_from_cursor_xml() {
        let raw = "<timestamp>Fri</timestamp>\n<user_query>\nbuild a cli\n</user_query>";
        assert_eq!(display_title(raw, 40), "build a cli");
        assert_eq!(normalize_user_body(raw), "build a cli");
    }

    #[test]
    fn plain_text_unchanged() {
        assert_eq!(normalize_user_body("hello world"), "hello world");
    }
}