//! The colours of T3 Code's built-in themes (`themes/*.json`). The app wears
//! the theme that the user has in T3 Code: see `T3::theme` and `ui/theme.js`.

use serde_json::{Value, json};

const FILES: [(&str, &str); 6] = [
    ("ember", include_str!("../themes/ember.json")),
    ("grove", include_str!("../themes/grove.json")),
    ("iris", include_str!("../themes/iris.json")),
    ("ocean", include_str!("../themes/ocean.json")),
    ("t3-chat", include_str!("../themes/t3-chat.json")),
    ("t3-code", include_str!("../themes/t3-code.json")),
];

pub fn all() -> Vec<Value> {
    FILES.iter().map(|(id, text)| json!({ "id": id, "data": serde_json::from_str::<Value>(text).unwrap_or_default() })).collect()
}

#[cfg(test)]
#[test]
fn every_theme_has_colours() {
    for t in all() {
        assert!(t["data"]["colors"].is_object() || t["data"]["canvas"].is_string(), "{}", t["id"]);
    }
}
