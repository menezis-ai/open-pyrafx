//! Runs the byte-level conformance vectors of `fixtures/canonicalization/`.
//!
//! These vectors are normative for third-party implementations (see the
//! corpus README): this test guarantees the reference implementation itself
//! never drifts from them.

use std::fs;
use std::path::PathBuf;

use pyrafx_model::PyraFile;
use serde::Deserialize;
use sha2::{Digest, Sha256};

#[derive(Deserialize)]
struct Corpus {
    vectors: Vec<Vector>,
}

#[derive(Deserialize)]
struct Vector {
    name: String,
    input: String,
    expect: String,
    canonical: Option<String>,
    sha256: Option<String>,
    error_contains: Option<String>,
}

fn corpus_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/canonicalization")
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[test]
fn conformance_vectors_hold() {
    let manifest = fs::read_to_string(corpus_dir().join("vectors.json")).expect("vectors.json");
    let corpus: Corpus = serde_json::from_str(&manifest).expect("vectors.json parses");
    assert!(!corpus.vectors.is_empty(), "corpus must not be empty");

    for vector in &corpus.vectors {
        let name = &vector.name;
        let input = fs::read(corpus_dir().join(&vector.input))
            .unwrap_or_else(|e| panic!("{name}: reading input: {e}"));
        let input =
            String::from_utf8(input).unwrap_or_else(|e| panic!("{name}: input is not UTF-8: {e}"));

        match vector.expect.as_str() {
            "accept" => {
                let doc = PyraFile::parse(&input)
                    .unwrap_or_else(|e| panic!("{name}: expected accept, got: {e}"));
                let canonical = doc.to_canonical_string().expect("canonicalizes");

                let expected_file = vector
                    .canonical
                    .as_ref()
                    .unwrap_or_else(|| panic!("{name}: accept vector without `canonical`"));
                let expected = fs::read_to_string(corpus_dir().join(expected_file))
                    .unwrap_or_else(|e| panic!("{name}: reading canonical: {e}"));
                assert_eq!(canonical, expected, "{name}: canonical bytes differ");

                let expected_hash = vector
                    .sha256
                    .as_ref()
                    .unwrap_or_else(|| panic!("{name}: accept vector without `sha256`"));
                assert_eq!(
                    &sha256_hex(canonical.as_bytes()),
                    expected_hash,
                    "{name}: sha256 differs"
                );

                let again = PyraFile::parse(&canonical)
                    .unwrap_or_else(|e| panic!("{name}: canonical form re-parses: {e}"))
                    .to_canonical_string()
                    .expect("re-canonicalizes");
                assert_eq!(
                    again, canonical,
                    "{name}: canonicalization is not a fixpoint"
                );
            }
            "reject" => {
                let err = PyraFile::parse(&input)
                    .expect_err(&format!("{name}: expected reject, document parsed"));
                if let Some(needle) = &vector.error_contains {
                    let message = err.to_string();
                    assert!(
                        message.contains(needle),
                        "{name}: diagnostic `{message}` does not contain `{needle}`"
                    );
                }
            }
            other => panic!("{name}: unknown expect `{other}`"),
        }
    }
}
