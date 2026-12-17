use serde_json::Value;

fn overlay(base: &mut Value, patch: &Value) {
    if let (Some(base), Some(patch)) = (base.as_object_mut(), patch.as_object()) {
        for (key, value) in patch {
            overlay(base.entry(key).or_insert(Value::Null), value);
        }
    } else {
        *base = patch.clone();
    }
}

pub fn left(art: &Value) -> Value {
    let patch = &art["facings"]["left"];
    assert_eq!(patch["direction"], "left");
    let mut left = art.clone();
    overlay(&mut left, patch);
    left
}

pub fn parts(art: &Value, body: &Value) -> Value {
    let mut parts = art["parts"].clone();
    for (key, patch) in body["parts"].as_object().into_iter().flatten() {
        // A new head replaces the entire face set, including any omitted expressions.
        parts[key]
            .as_object_mut()
            .unwrap_or_else(|| panic!("undefined part {key}"))
            .extend(patch.as_object().unwrap().clone());
    }
    parts
}
