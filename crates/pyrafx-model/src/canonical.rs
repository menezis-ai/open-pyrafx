//! Canonical serialization of `.pyra` documents.
//!
//! The canonical form is a byte-exact contract (see `docs/spec/v0.1.md`):
//!
//! * object keys sorted lexicographically (B-tree ordering on the raw UTF-8)
//! * all strings normalized to Unicode NFC
//! * two-space indentation, LF line endings
//! * exactly one trailing newline
//!
//! `serde_json` is built without the `preserve_order` feature, so its
//! `Value` maps are backed by `BTreeMap` and already serialize with sorted
//! keys — the only extra work here is NFC normalization.

use serde::Serialize;
use serde_json::Value;
use unicode_normalization::UnicodeNormalization;

use crate::error::ModelError;

/// Serializes a value to its canonical `.pyra` byte representation.
pub fn to_canonical_string<T: Serialize>(value: &T) -> Result<String, ModelError> {
    let value = serde_json::to_value(value).map_err(|e| ModelError::Serialize(e.to_string()))?;
    let value = normalize_nfc(value);
    let mut out =
        serde_json::to_string_pretty(&value).map_err(|e| ModelError::Serialize(e.to_string()))?;
    out.push('\n');
    Ok(out)
}

/// Recursively normalizes every string (keys included) to Unicode NFC.
fn normalize_nfc(value: Value) -> Value {
    match value {
        Value::String(s) => Value::String(s.nfc().collect()),
        Value::Array(items) => Value::Array(items.into_iter().map(normalize_nfc).collect()),
        Value::Object(map) => Value::Object(
            map.into_iter()
                .map(|(k, v)| (k.nfc().collect(), normalize_nfc(v)))
                .collect(),
        ),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entities::PyraFile;

    #[test]
    fn object_keys_are_sorted() {
        let value = serde_json::json!({ "zebra": 1, "alpha": 2, "mike": 3 });
        let out = to_canonical_string(&value).unwrap();
        let alpha = out.find("alpha").unwrap();
        let mike = out.find("mike").unwrap();
        let zebra = out.find("zebra").unwrap();
        assert!(alpha < mike && mike < zebra);
    }

    #[test]
    fn ends_with_single_newline() {
        let out = to_canonical_string(&serde_json::json!({})).unwrap();
        assert!(out.ends_with("}\n"));
        assert!(!out.ends_with("\n\n"));
    }

    #[test]
    fn nfd_input_is_normalized_to_nfc() {
        // "é" as e + COMBINING ACUTE ACCENT (NFD) must become U+00E9 (NFC).
        let nfd = serde_json::json!({ "name": "d\u{0065}\u{0301}mo" });
        let out = to_canonical_string(&nfd).unwrap();
        assert!(out.contains("d\u{00e9}mo"));
        assert!(!out.contains("\u{0301}"));
    }

    #[test]
    fn nfd_keys_are_normalized_too() {
        let nfd = serde_json::json!({ "cl\u{0065}\u{0301}": 1 });
        let out = to_canonical_string(&nfd).unwrap();
        assert!(out.contains("\"cl\u{00e9}\""));
    }

    #[test]
    fn output_is_stable_across_calls() {
        let value = serde_json::json!({ "b": [1, 2, { "z": true, "a": null }], "a": "x" });
        let first = to_canonical_string(&value).unwrap();
        let second = to_canonical_string(&value).unwrap();
        assert_eq!(first, second);
    }

    #[test]
    fn document_roundtrip_is_byte_identical() {
        let show = crate::entities::Show {
            id: pyrafx_core::Id::from_uuid(pyrafx_core::Uuid::nil()),
            name: "Roundtrip".to_owned(),
            author: Some("Menezis SL".to_owned()),
            description: None,
            created_with: Some(format!("pyrafx {}", env!("CARGO_PKG_VERSION"))),
            duration: pyrafx_core::Micros::from_seconds(30),
            extensions: Default::default(),
        };
        let doc = PyraFile::new(show);
        let bytes1 = doc.to_canonical_string().unwrap();
        let parsed = PyraFile::parse(&bytes1).unwrap();
        let bytes2 = parsed.to_canonical_string().unwrap();
        assert_eq!(bytes1, bytes2);
    }
}
