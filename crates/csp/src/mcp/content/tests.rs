use serde_json::json;

use super::*;

#[test]
fn resolve_content_selection_maps_default_all_and_single() {
    let default = [ContentType::Docs, ContentType::Code];
    // None → the server default, normalized to enum order.
    assert_eq!(
        resolve_content_selection(None, &default),
        vec![ContentType::Code, ContentType::Docs]
    );
    assert_eq!(
        resolve_content_selection(Some(ContentSelection::All), &default),
        vec![ContentType::Code, ContentType::Docs, ContentType::Config]
    );
    assert_eq!(
        resolve_content_selection(Some(ContentSelection::Config), &default),
        vec![ContentType::Config]
    );
}

#[test]
fn content_selection_deserializes_lowercase_only() {
    for (raw, want) in [
        ("code", ContentSelection::Code),
        ("docs", ContentSelection::Docs),
        ("config", ContentSelection::Config),
        ("all", ContentSelection::All),
    ] {
        let got: ContentSelection = serde_json::from_value(json!(raw)).unwrap();
        assert_eq!(got, want);
    }
    assert!(serde_json::from_value::<ContentSelection>(json!("Docs")).is_err());
    assert!(serde_json::from_value::<ContentSelection>(json!("tests")).is_err());
}
