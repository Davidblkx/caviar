//! Verifies every built-in node has a matching `docs/nodes/<key>.md` page and is listed in
//! `docs/nodes/README.md` (and that no stale doc files exist for removed nodes).

mod common;

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use caviar_nodes::build_default_registry;

fn docs_nodes_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("docs/nodes")
}

#[test]
fn every_builtin_node_has_documentation_and_index_entry() {
    let registry = build_default_registry(common::http()).unwrap();
    let expected: BTreeSet<String> = registry
        .all_metadata()
        .into_iter()
        .map(|entry| entry.key)
        .collect();

    let dir = docs_nodes_dir();
    assert!(
        dir.is_dir(),
        "expected node docs directory at {}",
        dir.display()
    );

    let readme = fs::read_to_string(dir.join("README.md")).expect("docs/nodes/README.md exists");

    let mut documented = BTreeSet::new();
    for entry in fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|e| e.to_str()) != Some("md") {
            continue;
        }
        let stem = path.file_stem().unwrap().to_str().unwrap().to_owned();
        if stem == "README" {
            continue;
        }
        let content = fs::read_to_string(&path).unwrap();
        assert!(
            !content.trim().is_empty(),
            "node doc {} must not be empty",
            path.display()
        );
        documented.insert(stem);
    }

    let missing: Vec<_> = expected.difference(&documented).collect();
    let extra: Vec<_> = documented.difference(&expected).collect();
    assert!(
        missing.is_empty(),
        "built-in nodes missing docs/nodes/<key>.md: {missing:?}"
    );
    assert!(
        extra.is_empty(),
        "orphaned docs/nodes/<key>.md with no matching built-in node: {extra:?}"
    );

    for key in &expected {
        let link = format!("({key}.md)");
        assert!(
            readme.contains(&link),
            "docs/nodes/README.md is missing a link to {link}"
        );
    }
}
