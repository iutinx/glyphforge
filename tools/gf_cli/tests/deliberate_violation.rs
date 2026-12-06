//! Milestone 0 acceptance: the layer check must fail on a deliberate
//! violation. This builds a throwaway workspace on disk, with `gf_render`
//! depending on `gf_ui` (both in L4), and runs the real checker over it.

use std::fs;
use std::path::{Path, PathBuf};

use gf_cli::layering::{self, Reason};

fn write(path: &Path, contents: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create directory");
    }
    fs::write(path, contents).expect("write file");
}

#[test]
fn same_layer_dependency_in_a_real_workspace_is_rejected() {
    let root: PathBuf =
        std::env::temp_dir().join(format!("gf_cli_layer_violation_{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);

    write(
        &root.join("Cargo.toml"),
        "[workspace]\nresolver = \"2\"\nmembers = [\"gf_render\", \"gf_ui\"]\n",
    );
    write(
        &root.join("gf_render/Cargo.toml"),
        "[package]\nname = \"gf_render\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n\
         [dependencies]\ngf_ui = { path = \"../gf_ui\" }\n",
    );
    write(&root.join("gf_render/src/lib.rs"), "");
    write(
        &root.join("gf_ui/Cargo.toml"),
        "[package]\nname = \"gf_ui\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    );
    write(&root.join("gf_ui/src/lib.rs"), "");

    let metadata = cargo_metadata::MetadataCommand::new()
        .manifest_path(root.join("Cargo.toml"))
        .no_deps()
        .exec()
        .expect("`cargo metadata` should succeed for the throwaway workspace");

    let graph = layering::graph_from_metadata(&metadata);
    let violations = layering::check(&graph);

    assert!(
        violations.iter().any(|violation| {
            violation.from == "gf_render"
                && violation.to.as_deref() == Some("gf_ui")
                && violation.reason == Reason::SameLayer { layer: 4 }
        }),
        "expected a same-layer violation for gf_render -> gf_ui, got: {violations:?}"
    );

    fs::remove_dir_all(&root).expect("clean up the throwaway workspace");
}
