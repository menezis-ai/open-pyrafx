//! Strict JSON front end: rejects duplicate object member names.
//!
//! `serde_json`'s `Value` maps are `BTreeMap`s, so a plain
//! `from_str::<Value>` silently keeps the *last* occurrence of a duplicated
//! member name. For a format whose identity is a hash of its canonical bytes
//! that is a safety defect, not a nuisance: two parsers that are each
//! internally consistent (first-wins vs last-wins) would read two different
//! shows out of the same bytes (`docs/safety-contract.md` §5).
//!
//! This module parses into a [`Value`] in a single pass while rejecting any
//! object that declares the same member name twice — where "same" is judged
//! after JSON escape decoding (`"name"` collides with `"na\u006de"`) and
//! Unicode NFC normalization (`"\u0065\u0301"` collides with `"\u00e9"`), the
//! same normalization the canonical form applies (spec §6).

use std::collections::BTreeSet;
use std::fmt;

use serde::de::{self, Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Number, Value};
use unicode_normalization::UnicodeNormalization;

/// Parses a JSON text into a [`Value`], failing on duplicate member names
/// anywhere in the tree.
pub(crate) fn from_str_checked(input: &str) -> Result<Value, serde_json::Error> {
    serde_json::from_str::<CheckedValue>(input).map(|checked| checked.0)
}

/// A [`Value`] whose deserialization enforces member-name uniqueness.
struct CheckedValue(Value);

impl<'de> Deserialize<'de> for CheckedValue {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_any(CheckedVisitor)
    }
}

struct CheckedVisitor;

impl<'de> Visitor<'de> for CheckedVisitor {
    type Value = CheckedValue;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a JSON value with unique object member names")
    }

    fn visit_bool<E: de::Error>(self, v: bool) -> Result<Self::Value, E> {
        Ok(CheckedValue(Value::Bool(v)))
    }

    fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
        Ok(CheckedValue(Value::Number(Number::from(v))))
    }

    fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
        Ok(CheckedValue(Value::Number(Number::from(v))))
    }

    fn visit_f64<E: de::Error>(self, v: f64) -> Result<Self::Value, E> {
        // JSON cannot encode NaN/infinity, so this only fails on malformed
        // parser input — surface it instead of panicking.
        Number::from_f64(v)
            .map(|n| CheckedValue(Value::Number(n)))
            .ok_or_else(|| de::Error::custom("non-finite number"))
    }

    fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
        Ok(CheckedValue(Value::String(v.to_owned())))
    }

    fn visit_string<E: de::Error>(self, v: String) -> Result<Self::Value, E> {
        Ok(CheckedValue(Value::String(v)))
    }

    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(CheckedValue(Value::Null))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        let mut items = Vec::new();
        while let Some(CheckedValue(item)) = seq.next_element()? {
            items.push(item);
        }
        Ok(CheckedValue(Value::Array(items)))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut access: A) -> Result<Self::Value, A::Error> {
        let mut map = Map::new();
        let mut seen: BTreeSet<String> = BTreeSet::new();
        while let Some(key) = access.next_key::<String>()? {
            let normalized: String = key.nfc().collect();
            if !seen.insert(normalized) {
                return Err(de::Error::custom(format!(
                    "duplicate JSON member name `{key}` (member names must be \
                     unique after escape decoding and Unicode NFC normalization, \
                     spec §6)"
                )));
            }
            let CheckedValue(value) = access.next_value()?;
            map.insert(key, value);
        }
        Ok(CheckedValue(Value::Object(map)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_values_roundtrip() {
        let value = from_str_checked(r#"{"a": [1, -2, 3.5, true, null, "x"], "b": {}}"#).unwrap();
        assert_eq!(
            value,
            serde_json::json!({"a": [1, -2, 3.5, true, null, "x"], "b": {}})
        );
    }

    #[test]
    fn duplicate_root_member_is_rejected() {
        let err = from_str_checked(r#"{"name": "A", "name": "B"}"#).unwrap_err();
        assert!(
            err.to_string()
                .contains("duplicate JSON member name `name`")
        );
    }

    #[test]
    fn duplicate_nested_member_is_rejected() {
        let err = from_str_checked(r#"{"show": {"name": "A", "name": "B"}}"#).unwrap_err();
        assert!(err.to_string().contains("duplicate JSON member name"));
    }

    #[test]
    fn duplicate_inside_array_element_is_rejected() {
        let err = from_str_checked(r#"{"cues": [{"id": 1, "id": 2}]}"#).unwrap_err();
        assert!(err.to_string().contains("duplicate JSON member name `id`"));
    }

    #[test]
    fn escaped_collision_is_rejected() {
        // The second member name uses a JSON escape for `m` and decodes to
        // `name`, colliding with the first.
        let err = from_str_checked("{\"name\": \"A\", \"na\\u006de\": \"B\"}").unwrap_err();
        assert!(err.to_string().contains("duplicate JSON member name"));
    }

    #[test]
    fn nfc_collision_is_rejected() {
        // "e" + COMBINING ACUTE ACCENT normalizes to U+00E9.
        let input = "{\"e\u{0301}\": 1, \"\u{00e9}\": 2}";
        let err = from_str_checked(input).unwrap_err();
        assert!(err.to_string().contains("duplicate JSON member name"));
    }

    #[test]
    fn distinct_case_sensitive_keys_are_accepted() {
        let value = from_str_checked(r#"{"name": "a", "Name": "b", "NAME": "c"}"#).unwrap();
        assert_eq!(value.as_object().unwrap().len(), 3);
    }

    #[test]
    fn same_key_in_sibling_objects_is_accepted() {
        let value = from_str_checked(r#"{"a": {"k": 1}, "b": {"k": 2}}"#).unwrap();
        assert_eq!(value["a"]["k"], 1);
        assert_eq!(value["b"]["k"], 2);
    }
}
