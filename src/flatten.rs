use serde_json::Value;

/// Turns one MQTT message into the (topic, value) rows shown in the list.
/// `/` in topics becomes `_`; JSON objects are flattened to `topic_key_subkey`,
/// arrays to `topic_index`, booleans to `1`/`0`.
pub fn flatten_message(topic: &str, payload: &str) -> Vec<(String, String)> {
    let topic = topic.replace('/', "_");
    match serde_json::from_str::<Value>(payload) {
        Ok(Value::Object(map)) => {
            let mut out = Vec::new();
            for (k, v) in &map {
                flatten(&format!("{topic}_{k}"), v, &mut out);
            }
            out
        }
        _ => vec![(topic, payload.to_string())],
    }
}

fn flatten(prefix: &str, value: &Value, out: &mut Vec<(String, String)>) {
    match value {
        Value::Object(map) => {
            for (k, v) in map {
                flatten(&format!("{prefix}_{k}"), v, out);
            }
        }
        Value::Array(items) => {
            for (i, v) in items.iter().enumerate() {
                flatten(&format!("{prefix}_{i}"), v, out);
            }
        }
        leaf => out.push((prefix.replace(": ", ":"), leaf_to_string(leaf))),
    }
}

fn leaf_to_string(v: &Value) -> String {
    match v {
        Value::Bool(b) => (if *b { "1" } else { "0" }).into(),
        Value::Null => "None".into(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(v: &[(&str, &str)]) -> Vec<(String, String)> {
        v.iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect()
    }

    #[test]
    fn plain_payload() {
        assert_eq!(flatten_message("a/b", "hello"), rows(&[("a_b", "hello")]));
        assert_eq!(flatten_message("a", "42"), rows(&[("a", "42")]));
        assert_eq!(flatten_message("a", "[1,2]"), rows(&[("a", "[1,2]")]));
    }

    #[test]
    fn nested_json() {
        let p = r#"{"temp": 21.5, "on": true, "name": "x", "list": [1, {"k": false}], "sub": {"a": null}, "n": 2.0}"#;
        assert_eq!(
            flatten_message("home/room", p),
            rows(&[
                ("home_room_temp", "21.5"),
                ("home_room_on", "1"),
                ("home_room_name", "x"),
                ("home_room_list_0", "1"),
                ("home_room_list_1_k", "0"),
                ("home_room_sub_a", "None"),
                ("home_room_n", "2.0"),
            ])
        );
    }

    #[test]
    fn colon_space_in_key() {
        assert_eq!(
            flatten_message("t", r#"{"a: b": 1}"#),
            rows(&[("t_a:b", "1")])
        );
    }
}
