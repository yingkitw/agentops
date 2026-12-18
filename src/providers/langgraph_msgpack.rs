//! Optional msgpack decode for LangGraph `writes.value` blobs.

/// Human-readable preview of a msgpack write blob (truncated).
pub fn write_value_preview(data: &[u8]) -> Option<String> {
    if data.is_empty() {
        return None;
    }
    let val: rmpv::Value = rmp_serde::from_slice(data).ok()?;
    let text = rmpv_value_to_string(&val);
    if text.is_empty() {
        return None;
    }
    Some(crate::providers::cursor_transcript::truncate_label(&text, 240))
}

fn rmpv_value_to_string(v: &rmpv::Value) -> String {
    match v {
        rmpv::Value::Nil => String::new(),
        rmpv::Value::Boolean(b) => b.to_string(),
        rmpv::Value::Integer(i) => i.to_string(),
        rmpv::Value::F32(f) => f.to_string(),
        rmpv::Value::F64(f) => f.to_string(),
        rmpv::Value::String(s) => s.as_str().unwrap_or("").to_string(),
        rmpv::Value::Binary(b) => format!("<{} bytes>", b.len()),
        rmpv::Value::Array(a) => {
            let parts: Vec<String> = a.iter().map(rmpv_value_to_string).filter(|s| !s.is_empty()).collect();
            if parts.len() == 1 {
                parts[0].clone()
            } else {
                format!("[{}]", parts.join(", "))
            }
        }
        rmpv::Value::Map(m) => {
            let mut pairs: Vec<String> = m
                .iter()
                .filter_map(|(k, v)| {
                    let ks = rmpv_value_to_string(k);
                    let vs = rmpv_value_to_string(v);
                    if ks.is_empty() && vs.is_empty() {
                        None
                    } else {
                        Some(format!("{ks}: {vs}"))
                    }
                })
                .collect();
            pairs.sort();
            pairs.join("; ")
        }
        rmpv::Value::Ext(_, b) => format!("<ext {} bytes>", b.len()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_msgpack_map_preview() {
        let blob = rmp_serde::to_vec(&serde_json::json!({ "channel": "messages", "n": 3 })).unwrap();
        let preview = write_value_preview(&blob).unwrap();
        assert!(preview.contains("messages"));
    }
}