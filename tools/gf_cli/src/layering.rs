//! Mechanical enforcement of the crate layer table (architecture.md 4.3, 4.4).
//!
//! The rules, in one place:
//!
//! 1. Every engine crate (a workspace member under `crates/`) must appear in
//!    [`LAYER_TABLE`]. A new engine crate that is not listed is a violation,
//!    so the table cannot silently fall behind the workspace.
//! 2. A crate may depend only on crates in a **strictly lower** layer.
//!    Same-layer and upward edges are violations, for every dependency kind:
//!    normal, development and build.
//! 3. The crates in [`GPU_FREE_CRATES`] must not depend on the GPU, window or
//!    editor crates in [`BANNED_FOR_GPU_FREE`]. This mirrors the hard rule in
//!    CLAUDE.md; `deny.toml` covers the transitive case.
//! 4. Approved exceptions live in [`EXCEPTIONS`], which is empty. Adding an
//!    entry requires an ADR and a row in the exception table of the
//!    architecture document.
//!
//! Tools (`tools/*`) and games (`games/*`) are leaves in [`LEAF_LAYER`], as
//! the layer table says. They are classified by directory, not by name: the
//! tool crates are called `gf_cli`, `gf_assetc` and `gf_fontbake`, so a
//! name-based rule would mistake them for engine crates.
//!
//! External (non-workspace) dependencies are not layered here: licenses and
//! bans for those are enforced by `cargo deny`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::Path;

/// Layer of every engine crate, from the layer table in
/// docs/architecture.md section 4.3 as amended by ADR 0002.
pub const LAYER_TABLE: &[(&str, u8)] = &[
    // L0
    ("gf_core", 0),
    // L1
    ("gf_assets", 1),
    ("gf_gpu", 1),
    ("gf_platform", 1),
    // L2
    ("gf_cellgrid", 2),
    ("gf_reflect", 2),
    ("gf_sim", 2),
    // L3
    ("gf_input", 3),
    ("gf_world", 3),
    // L4
    ("gf_audio", 4),
    ("gf_render", 4),
    ("gf_ui", 4),
    // L5
    ("gf_app", 5),
    // L6
    ("gf_editor", 6),
    ("gf_net", 6),
    ("gf_script", 6),
    ("gf_testing", 6),
];

/// Layer of workspace members that are not engine crates: `tools/*` and
/// `games/*`.
pub const LEAF_LAYER: u8 = 6;

/// Crates that must stay free of GPU, window and editor dependencies
/// (the hard rule in CLAUDE.md).
pub const GPU_FREE_CRATES: &[&str] = &["gf_cellgrid", "gf_reflect", "gf_sim", "gf_ui", "gf_world"];

/// Direct dependencies forbidden for [`GPU_FREE_CRATES`].
pub const BANNED_FOR_GPU_FREE: &[&str] = &[
    "eframe",
    "egui",
    "egui-winit",
    "egui_dock",
    "egui_wgpu",
    "egui_winit",
    "wgpu",
    "winit",
];

/// Approved same-layer or upward edges, as `(from, to)` pairs.
///
/// Adding an entry requires an ADR (`docs/architecture.md` 4.3).
pub const EXCEPTIONS: &[(&str, &str)] = &[
    // ADR 0007 / Decision D11: games/sandbox and games/vertical_slice link gf_editor behind `--features editor`.
    ("sandbox", "gf_editor"),
    ("vertical_slice", "gf_editor"),
];

/// Where a workspace member lives, which decides how it is layered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    /// A crate under `crates/`. Must appear in [`LAYER_TABLE`].
    Engine,
    /// A crate under `tools/`. A leaf in [`LEAF_LAYER`].
    Tool,
    /// A crate under `games/`. A leaf in [`LEAF_LAYER`].
    Game,
}

/// A workspace member.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    /// The package name.
    pub name: String,
    /// Where the package lives in the workspace.
    pub category: Category,
}

/// How a dependency is declared in `Cargo.toml`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DepKind {
    /// A `[dependencies]` entry.
    Normal,
    /// A `[dev-dependencies]` entry.
    Development,
    /// A `[build-dependencies]` entry.
    Build,
}

impl fmt::Display for DepKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Normal => "normal",
            Self::Development => "dev",
            Self::Build => "build",
        })
    }
}

/// A direct dependency edge between two crates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edge {
    /// The crate that declares the dependency.
    pub from: String,
    /// The crate it depends on. For a renamed dependency this is the real
    /// crate name, not the alias.
    pub to: String,
    /// How the dependency is declared.
    pub kind: DepKind,
}

/// The part of a workspace this checker cares about: its members and the
/// direct dependencies between them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Graph {
    /// All workspace members.
    pub members: Vec<Member>,
    /// Direct dependencies declared by those members, including dependencies
    /// on external crates.
    pub edges: Vec<Edge>,
}

/// Why an edge (or a crate) breaks the rules.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reason {
    /// An engine crate is missing from [`LAYER_TABLE`].
    UnknownCrate,
    /// Both crates are in the same layer.
    SameLayer {
        /// The shared layer.
        layer: u8,
    },
    /// The dependency sits in a higher layer than the crate depending on it.
    Upward {
        /// Layer of the crate that declares the dependency.
        from_layer: u8,
        /// Layer of the dependency.
        to_layer: u8,
    },
    /// A GPU, window or editor crate inside a crate that must stay GPU-free.
    BannedCrate,
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownCrate => write!(
                f,
                "no layer assigned; add it to LAYER_TABLE and to the layer table in docs/architecture.md 4.3"
            ),
            Self::SameLayer { layer } => write!(f, "same-layer dependency (both in L{layer})"),
            Self::Upward {
                from_layer,
                to_layer,
            } => write!(f, "upward dependency (L{from_layer} -> L{to_layer})"),
            Self::BannedCrate => write!(f, "GPU, window and editor crates are forbidden here"),
        }
    }
}

/// One broken rule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation {
    /// The crate that breaks the rule.
    pub from: String,
    /// The dependency it must not have, when the violation is about an edge.
    pub to: Option<String>,
    /// The kind of that dependency, when the violation is about an edge.
    pub kind: Option<DepKind>,
    /// Why it is a violation.
    pub reason: Reason,
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (&self.to, self.kind) {
            (Some(to), Some(kind)) => write!(f, "{} -> {to} ({kind}): {}", self.from, self.reason),
            _ => write!(f, "{}: {}", self.from, self.reason),
        }
    }
}

/// Returns the layer of an engine crate, or `None` if it is missing from
/// [`LAYER_TABLE`].
///
/// Tools and games are not engine crates; use [`layer_of_member`] for them.
#[must_use]
pub fn layer_of(name: &str) -> Option<u8> {
    LAYER_TABLE
        .iter()
        .find(|(crate_name, _)| *crate_name == name)
        .map(|(_, layer)| *layer)
}

/// Returns the layer of a workspace member, or `None` if it is an engine
/// crate that is missing from [`LAYER_TABLE`].
#[must_use]
pub fn layer_of_member(member: &Member) -> Option<u8> {
    match member.category {
        Category::Engine => layer_of(&member.name),
        Category::Tool | Category::Game => Some(LEAF_LAYER),
    }
}

/// Checks a graph against the layer rules.
///
/// Returns every violation found; an empty vector means the graph is valid.
#[must_use]
pub fn check(graph: &Graph) -> Vec<Violation> {
    check_with_exceptions(graph, EXCEPTIONS)
}

/// Like [`check`], but with an explicit exception list.
#[must_use]
pub fn check_with_exceptions(graph: &Graph, exceptions: &[(&str, &str)]) -> Vec<Violation> {
    let members: BTreeMap<&str, &Member> = graph
        .members
        .iter()
        .map(|member| (member.name.as_str(), member))
        .collect();
    let mut violations = Vec::new();

    for member in &graph.members {
        if layer_of_member(member).is_none() {
            violations.push(Violation {
                from: member.name.clone(),
                to: None,
                kind: None,
                reason: Reason::UnknownCrate,
            });
        }
    }

    for edge in &graph.edges {
        let Some(from) = members.get(edge.from.as_str()) else {
            continue;
        };

        if GPU_FREE_CRATES.contains(&edge.from.as_str())
            && BANNED_FOR_GPU_FREE.contains(&edge.to.as_str())
        {
            violations.push(edge_violation(edge, Reason::BannedCrate));
            continue;
        }

        // External dependencies have no layer; cargo-deny governs those.
        let Some(to) = members.get(edge.to.as_str()) else {
            continue;
        };

        if exceptions.contains(&(edge.from.as_str(), edge.to.as_str())) {
            continue;
        }

        // Crates missing from the table are already reported above.
        let (Some(from_layer), Some(to_layer)) = (layer_of_member(from), layer_of_member(to))
        else {
            continue;
        };

        if to_layer == from_layer {
            violations.push(edge_violation(
                edge,
                Reason::SameLayer { layer: from_layer },
            ));
        } else if to_layer > from_layer {
            violations.push(edge_violation(
                edge,
                Reason::Upward {
                    from_layer,
                    to_layer,
                },
            ));
        }
    }

    violations
}

fn edge_violation(edge: &Edge, reason: Reason) -> Violation {
    Violation {
        from: edge.from.clone(),
        to: Some(edge.to.clone()),
        kind: Some(edge.kind),
        reason,
    }
}

/// Builds a [`Graph`] from `cargo metadata` output.
///
/// Only workspace members become nodes; their direct dependencies (including
/// external ones) become edges. Run the command with `no_deps()` so the
/// output stays small.
#[must_use]
pub fn graph_from_metadata(metadata: &cargo_metadata::Metadata) -> Graph {
    let workspace_root = metadata.workspace_root.as_std_path();
    let ids: BTreeSet<&cargo_metadata::PackageId> = metadata.workspace_members.iter().collect();

    let mut members = Vec::new();
    let mut edges = Vec::new();

    for package in &metadata.packages {
        if !ids.contains(&package.id) {
            continue;
        }
        let name = package.name.to_string();
        for dependency in &package.dependencies {
            edges.push(Edge {
                from: name.clone(),
                to: dependency.name.clone(),
                kind: dep_kind(dependency.kind),
            });
        }
        members.push(Member {
            name,
            category: category_of(package.manifest_path.as_std_path(), workspace_root),
        });
    }

    Graph { members, edges }
}

/// Classifies a member by the top-level directory of its manifest, relative
/// to the workspace root.
fn category_of(manifest_path: &Path, workspace_root: &Path) -> Category {
    let Ok(relative) = manifest_path.strip_prefix(workspace_root) else {
        return Category::Engine;
    };
    match relative
        .components()
        .next()
        .and_then(|component| component.as_os_str().to_str())
    {
        Some("tools") => Category::Tool,
        Some("games") => Category::Game,
        _ => Category::Engine,
    }
}

fn dep_kind(kind: cargo_metadata::DependencyKind) -> DepKind {
    match kind {
        cargo_metadata::DependencyKind::Development => DepKind::Development,
        cargo_metadata::DependencyKind::Build => DepKind::Build,
        // `DependencyKind` is non-exhaustive. Unknown kinds are treated as
        // normal dependencies, which is the strictest reading of the rules.
        _ => DepKind::Normal,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graph(crates: &[&str], edges: &[(&str, &str, DepKind)]) -> Graph {
        graph_with(
            &crates
                .iter()
                .map(|name| (*name, Category::Engine))
                .collect::<Vec<_>>(),
            edges,
        )
    }

    fn graph_with(members: &[(&str, Category)], edges: &[(&str, &str, DepKind)]) -> Graph {
        Graph {
            members: members
                .iter()
                .map(|(name, category)| Member {
                    name: (*name).to_string(),
                    category: *category,
                })
                .collect(),
            edges: edges
                .iter()
                .map(|(from, to, kind)| Edge {
                    from: (*from).to_string(),
                    to: (*to).to_string(),
                    kind: *kind,
                })
                .collect(),
        }
    }

    fn member(name: &str, category: Category) -> Member {
        Member {
            name: name.to_string(),
            category,
        }
    }

    #[test]
    fn layer_table_is_consistent() {
        let mut names: Vec<&str> = LAYER_TABLE.iter().map(|(name, _)| *name).collect();
        names.sort_unstable();
        let before = names.len();
        names.dedup();
        assert_eq!(before, names.len(), "LAYER_TABLE has duplicate entries");
        assert!(
            names.iter().all(|name| name.starts_with("gf_")),
            "LAYER_TABLE must only contain gf_* crates"
        );
        assert_eq!(LAYER_TABLE.len(), 17, "one entry per engine crate");
    }

    #[test]
    fn layer_of_resolves_engine_crates() {
        assert_eq!(layer_of("gf_core"), Some(0));
        assert_eq!(layer_of("gf_render"), Some(4));
        assert_eq!(layer_of("gf_net"), Some(6));
        assert_eq!(layer_of("gf_mystery"), None);
    }

    #[test]
    fn tools_and_games_are_leaves_whatever_they_are_called() {
        // The tool crates use the gf_ prefix, so name alone is not enough.
        assert_eq!(layer_of_member(&member("gf_cli", Category::Tool)), Some(6));
        assert_eq!(layer_of_member(&member("sandbox", Category::Game)), Some(6));
        // The same name under crates/ would be an unlisted engine crate.
        assert_eq!(layer_of_member(&member("gf_cli", Category::Engine)), None);
    }

    #[test]
    fn downward_dependencies_are_accepted() {
        let graph = graph_with(
            &[
                ("gf_core", Category::Engine),
                ("gf_sim", Category::Engine),
                ("gf_world", Category::Engine),
                ("gf_render", Category::Engine),
                ("gf_app", Category::Engine),
                ("sandbox", Category::Game),
            ],
            &[
                ("gf_sim", "gf_core", DepKind::Normal),
                ("gf_world", "gf_sim", DepKind::Normal),
                ("gf_render", "gf_world", DepKind::Normal),
                ("gf_app", "gf_render", DepKind::Normal),
                ("sandbox", "gf_app", DepKind::Normal),
            ],
        );
        assert_eq!(check(&graph), Vec::new());
    }

    #[test]
    fn same_layer_dependency_is_rejected() {
        let graph = graph(
            &["gf_render", "gf_ui"],
            &[("gf_render", "gf_ui", DepKind::Normal)],
        );
        assert_eq!(
            check(&graph),
            vec![Violation {
                from: "gf_render".to_string(),
                to: Some("gf_ui".to_string()),
                kind: Some(DepKind::Normal),
                reason: Reason::SameLayer { layer: 4 },
            }]
        );
    }

    #[test]
    fn upward_dependency_is_rejected() {
        let graph = graph(
            &["gf_core", "gf_sim"],
            &[("gf_core", "gf_sim", DepKind::Normal)],
        );
        assert_eq!(
            check(&graph),
            vec![Violation {
                from: "gf_core".to_string(),
                to: Some("gf_sim".to_string()),
                kind: Some(DepKind::Normal),
                reason: Reason::Upward {
                    from_layer: 0,
                    to_layer: 2,
                },
            }]
        );
    }

    #[test]
    fn assets_may_depend_on_core_only() {
        let graph = graph(
            &["gf_core", "gf_assets", "gf_gpu"],
            &[("gf_assets", "gf_gpu", DepKind::Normal)],
        );
        assert_eq!(
            check(&graph),
            vec![Violation {
                from: "gf_assets".to_string(),
                to: Some("gf_gpu".to_string()),
                kind: Some(DepKind::Normal),
                reason: Reason::SameLayer { layer: 1 },
            }]
        );
    }

    #[test]
    fn dev_and_build_dependencies_follow_the_same_rules() {
        for kind in [DepKind::Development, DepKind::Build] {
            let graph = graph(
                &["gf_world", "gf_testing"],
                &[("gf_world", "gf_testing", kind)],
            );
            let violations = check(&graph);
            assert_eq!(violations.len(), 1, "kind {kind} should be checked");
            assert_eq!(violations[0].kind, Some(kind));
            assert_eq!(
                violations[0].reason,
                Reason::Upward {
                    from_layer: 3,
                    to_layer: 6
                }
            );
        }
    }

    #[test]
    fn gpu_free_crates_reject_gpu_window_and_editor_crates() {
        for crate_name in GPU_FREE_CRATES {
            for banned in BANNED_FOR_GPU_FREE {
                let graph = graph(&[crate_name], &[(crate_name, banned, DepKind::Normal)]);
                assert_eq!(
                    check(&graph),
                    vec![Violation {
                        from: (*crate_name).to_string(),
                        to: Some((*banned).to_string()),
                        kind: Some(DepKind::Normal),
                        reason: Reason::BannedCrate,
                    }],
                    "{crate_name} must not depend on {banned}"
                );
            }
        }
    }

    #[test]
    fn gpu_crates_may_use_gpu_crates() {
        let graph = graph(
            &["gf_render", "gf_gpu"],
            &[("gf_render", "wgpu", DepKind::Normal)],
        );
        assert_eq!(check(&graph), Vec::new());
    }

    #[test]
    fn external_dependencies_are_not_layered() {
        let graph = graph(
            &["gf_core", "gf_sim"],
            &[
                ("gf_core", "glam", DepKind::Normal),
                ("gf_sim", "serde", DepKind::Normal),
            ],
        );
        assert_eq!(check(&graph), Vec::new());
    }

    #[test]
    fn unknown_engine_crate_is_reported() {
        let graph = graph(&["gf_core", "gf_mystery"], &[]);
        assert_eq!(
            check(&graph),
            vec![Violation {
                from: "gf_mystery".to_string(),
                to: None,
                kind: None,
                reason: Reason::UnknownCrate,
            }]
        );
    }

    #[test]
    fn edges_from_non_members_are_ignored() {
        let graph = graph(&["gf_core"], &[("gf_render", "gf_ui", DepKind::Normal)]);
        assert_eq!(check(&graph), Vec::new());
    }

    #[test]
    fn exceptions_are_honoured() {
        let graph = graph(
            &["gf_render", "gf_ui"],
            &[("gf_render", "gf_ui", DepKind::Normal)],
        );
        assert_eq!(
            check_with_exceptions(&graph, &[("gf_render", "gf_ui")]),
            Vec::new()
        );
    }

    #[test]
    fn sandbox_may_depend_on_gf_editor_per_adr_0007() {
        let graph = graph_with(
            &[
                ("sandbox", Category::Game),
                ("gf_editor", Category::Engine),
                ("gf_app", Category::Engine),
            ],
            &[("sandbox", "gf_editor", DepKind::Normal)],
        );
        assert_eq!(check(&graph), Vec::new());

        let illegal = graph_with(
            &[
                ("gf_app", Category::Engine),
                ("gf_editor", Category::Engine),
            ],
            &[("gf_app", "gf_editor", DepKind::Normal)],
        );
        assert_eq!(illegal.members.len(), 2);
        assert_eq!(check(&illegal).len(), 1);
    }

    #[test]
    fn violations_render_a_useful_message() {
        let graph = graph(
            &["gf_render", "gf_ui"],
            &[("gf_render", "gf_ui", DepKind::Normal)],
        );
        let message = check(&graph)[0].to_string();
        assert!(message.contains("gf_render -> gf_ui"), "{message}");
        assert!(message.contains("same-layer"), "{message}");
    }
}
