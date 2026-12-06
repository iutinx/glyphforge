//! The real workspace must satisfy the layer rules, and the graph the checker
//! builds from `cargo metadata` must actually contain dependency edges:
//! otherwise the check would pass vacuously.

use gf_cli::layering::{self, Graph};

fn workspace_graph() -> Graph {
    let metadata = cargo_metadata::MetadataCommand::new()
        .no_deps()
        .exec()
        .expect("`cargo metadata` should succeed for the workspace");
    layering::graph_from_metadata(&metadata)
}

#[test]
fn workspace_respects_layer_rules() {
    let graph = workspace_graph();
    let violations = layering::check(&graph);
    assert!(
        violations.is_empty(),
        "layer rule violations:\n{}",
        violations
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n")
    );
}

#[test]
fn workspace_graph_contains_edges() {
    let graph = workspace_graph();
    let has_edge = |from: &str, to: &str| {
        graph
            .edges
            .iter()
            .any(|edge| edge.from == from && edge.to == to)
    };
    assert!(
        has_edge("gf_cli", "cargo_metadata"),
        "the checker did not see gf_cli -> cargo_metadata, so it is not reading \
         dependencies; edges found: {:?}",
        graph.edges
    );
}
