//! Render phases and resource-dependency schedule validation.
//!
//! Implements the ordered phases and declared resource slots of
//! `docs/architecture.md` §8.2 so passes validate their read-before-write
//! dependencies and intra-phase ordering constraints without requiring a
//! full dynamic render graph.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use thiserror::Error;

/// Ordered phases of a rendered frame (`docs/architecture.md` §8.1–8.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RenderPhase {
    /// Phase 1: draw tile layers, sprites, and painted layers into the G-buffer.
    Scene = 0,
    /// Phase 2: shade the G-buffer into the HDR `lit` target.
    Lighting = 1,
    /// Phase 3: convert G-buffer + `lit` into `cells.world`.
    Glyphize = 2,
    /// Phase 4: cell-space compute effects (`cells.world` → `cells.world.fx`).
    CellFx = 3,
    /// Phase 5: extract and blur `glow.*` from glowing cells and emissive.
    Glow = 4,
    /// Phase 6: draw world cells and free-glyph particles into `world_color`.
    Composite = 5,
    /// Phase 7: composite `world_color` + `glow` + optional CRT to `frame`.
    PostFinal = 6,
    /// Phase 8: draw protected UI cell layers on top of `frame`.
    UiLayer = 7,
    /// Phase 9: editor-only overlays.
    EditorOverlay = 8,
}

/// Named resource slots read and written by a pass.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PassResources {
    /// Slots read by the pass.
    pub reads: Vec<&'static str>,
    /// Slots written by the pass.
    pub writes: Vec<&'static str>,
}

impl PassResources {
    /// Creates an empty resource declaration.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Declares a read dependency on `slot`.
    #[must_use]
    pub fn read(mut self, slot: &'static str) -> Self {
        self.reads.push(slot);
        self
    }

    /// Declares a write output to `slot`.
    #[must_use]
    pub fn write(mut self, slot: &'static str) -> Self {
        self.writes.push(slot);
        self
    }
}

/// Errors returned by [`PassSchedule::validate`].
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum ScheduleError {
    /// Two passes in the same phase have a cyclic `before`/`after` constraint.
    #[error("cycle in render phase {phase:?} involving pass `{pass}`")]
    Cycle {
        /// Phase containing the cycle.
        phase: RenderPhase,
        /// One of the passes participating in the cycle.
        pass: &'static str,
    },
    /// A pass reads a resource slot that no earlier pass writes.
    #[error("pass `{pass}` reads `{resource}` before any pass writes it")]
    MissingWrite {
        /// Pass with the unsatisfied read.
        pass: &'static str,
        /// Resource slot name.
        resource: &'static str,
    },
    /// Duplicate pass name registered in the schedule.
    #[error("duplicate render pass name `{0}`")]
    DuplicatePass(&'static str),
}

#[derive(Clone, Debug)]
struct PassEntry {
    phase: RenderPhase,
    name: &'static str,
    resources: PassResources,
    before: Vec<&'static str>,
    after: Vec<&'static str>,
}

/// Lightweight phase-ordered pass schedule and resource validator.
#[derive(Clone, Debug, Default)]
pub struct PassSchedule {
    passes: Vec<PassEntry>,
    external_inputs: BTreeSet<&'static str>,
}

impl PassSchedule {
    /// Creates an empty schedule.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Marks a resource slot as externally provided before Phase 1 (e.g. `"atlas"`).
    pub fn seed_external(&mut self, slot: &'static str) {
        self.external_inputs.insert(slot);
    }

    /// Registers a pass in `phase` with its declared reads/writes and ordering hints.
    pub fn add_pass(
        &mut self,
        phase: RenderPhase,
        name: &'static str,
        resources: PassResources,
        before: &[&'static str],
        after: &[&'static str],
    ) {
        self.passes.push(PassEntry {
            phase,
            name,
            resources,
            before: before.to_vec(),
            after: after.to_vec(),
        });
    }

    /// Validates ordering and resource dependencies, returning the resolved pass order.
    ///
    /// # Errors
    ///
    /// Returns [`ScheduleError`] if pass names collide, intra-phase constraints
    /// form a cycle, or a pass reads a resource before any pass writes it.
    pub fn validate(&self) -> Result<Vec<&'static str>, ScheduleError> {
        let mut seen_names = BTreeSet::new();
        for entry in &self.passes {
            if !seen_names.insert(entry.name) {
                return Err(ScheduleError::DuplicatePass(entry.name));
            }
        }

        let mut by_phase: BTreeMap<RenderPhase, Vec<&PassEntry>> = BTreeMap::new();
        for entry in &self.passes {
            by_phase.entry(entry.phase).or_default().push(entry);
        }

        let mut ordered_entries: Vec<&PassEntry> = Vec::with_capacity(self.passes.len());
        for (phase, entries) in by_phase {
            let sorted = sort_phase(phase, &entries)?;
            ordered_entries.extend(sorted);
        }

        let mut available: BTreeSet<&'static str> = self.external_inputs.clone();
        let mut resolved = Vec::with_capacity(ordered_entries.len());
        for entry in ordered_entries {
            for read in &entry.resources.reads {
                if !available.contains(read) {
                    return Err(ScheduleError::MissingWrite {
                        pass: entry.name,
                        resource: read,
                    });
                }
            }
            for write in &entry.resources.writes {
                available.insert(write);
            }
            resolved.push(entry.name);
        }

        Ok(resolved)
    }
}

fn sort_phase<'a>(
    phase: RenderPhase,
    entries: &[&'a PassEntry],
) -> Result<Vec<&'a PassEntry>, ScheduleError> {
    let n = entries.len();
    if n <= 1 {
        return Ok(entries.to_vec());
    }

    let mut index_of: BTreeMap<&'static str, usize> = BTreeMap::new();
    for (idx, entry) in entries.iter().enumerate() {
        index_of.insert(entry.name, idx);
    }

    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut indegree: Vec<usize> = vec![0; n];

    for (idx, entry) in entries.iter().enumerate() {
        for target in &entry.before {
            if let Some(&t_idx) = index_of.get(target) {
                adj[idx].push(t_idx);
                indegree[t_idx] += 1;
            }
        }
        for dep in &entry.after {
            if let Some(&d_idx) = index_of.get(dep) {
                adj[d_idx].push(idx);
                indegree[idx] += 1;
            }
        }
    }

    let mut queue: VecDeque<usize> = VecDeque::new();
    for (idx, &deg) in indegree.iter().enumerate() {
        if deg == 0 {
            queue.push_back(idx);
        }
    }

    let mut out = Vec::with_capacity(n);
    while let Some(u) = queue.pop_front() {
        out.push(entries[u]);
        for &v in &adj[u] {
            indegree[v] -= 1;
            if indegree[v] == 0 {
                queue.push_back(v);
            }
        }
    }

    if out.len() != n {
        let stuck = entries
            .iter()
            .enumerate()
            .find(|(i, _)| indegree[*i] > 0)
            .map_or("", |(_, e)| e.name);
        return Err(ScheduleError::Cycle { phase, pass: stuck });
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[allow(clippy::too_many_lines)]
    fn canonical_m5_schedule_validates_cleanly() {
        let mut schedule = PassSchedule::new();
        schedule.seed_external("atlas");
        schedule.seed_external("material.table");
        schedule.seed_external("glyph.desc");
        schedule.seed_external("cells.ui");

        schedule.add_pass(
            RenderPhase::Scene,
            "scene",
            PassResources::new()
                .write("gbuffer.albedo")
                .write("gbuffer.normal")
                .write("gbuffer.depth")
                .write("gbuffer.material")
                .write("gbuffer.emissive"),
            &[],
            &[],
        );
        schedule.add_pass(
            RenderPhase::Lighting,
            "lighting",
            PassResources::new()
                .read("gbuffer.albedo")
                .read("gbuffer.normal")
                .read("gbuffer.depth")
                .write("lit"),
            &[],
            &[],
        );
        schedule.add_pass(
            RenderPhase::Glyphize,
            "glyphize",
            PassResources::new()
                .read("lit")
                .read("gbuffer.depth")
                .read("gbuffer.material")
                .read("gbuffer.emissive")
                .read("material.table")
                .read("glyph.desc")
                .write("cells.world"),
            &[],
            &[],
        );
        schedule.add_pass(
            RenderPhase::CellFx,
            "cell_fx",
            PassResources::new()
                .read("cells.world")
                .write("cells.world.fx"),
            &[],
            &[],
        );
        schedule.add_pass(
            RenderPhase::Composite,
            "world_present",
            PassResources::new()
                .read("cells.world.fx")
                .read("atlas")
                .write("world_color"),
            &["free_glyphs"],
            &[],
        );
        schedule.add_pass(
            RenderPhase::Composite,
            "free_glyphs",
            PassResources::new()
                .read("world_color")
                .read("atlas")
                .write("world_color"),
            &[],
            &["world_present"],
        );
        schedule.add_pass(
            RenderPhase::Glow,
            "glow",
            PassResources::new()
                .read("cells.world.fx")
                .read("gbuffer.emissive")
                .write("glow"),
            &[],
            &[],
        );
        schedule.add_pass(
            RenderPhase::PostFinal,
            "post_final",
            PassResources::new()
                .read("world_color")
                .read("glow")
                .read("gbuffer.depth")
                .write("frame"),
            &[],
            &[],
        );
        schedule.add_pass(
            RenderPhase::UiLayer,
            "ui_present",
            PassResources::new()
                .read("frame")
                .read("cells.ui")
                .read("atlas")
                .write("frame"),
            &[],
            &[],
        );

        let order = schedule.validate().expect("valid schedule");
        assert_eq!(
            order,
            vec![
                "scene",
                "lighting",
                "glyphize",
                "cell_fx",
                "glow",
                "world_present",
                "free_glyphs",
                "post_final",
                "ui_present",
            ]
        );
    }

    #[test]
    fn rejects_cycle_within_phase() {
        let mut schedule = PassSchedule::new();
        schedule.add_pass(RenderPhase::CellFx, "a", PassResources::new(), &["b"], &[]);
        schedule.add_pass(RenderPhase::CellFx, "b", PassResources::new(), &["a"], &[]);

        let err = schedule.validate().expect_err("cycle must fail");
        assert!(matches!(
            err,
            ScheduleError::Cycle {
                phase: RenderPhase::CellFx,
                ..
            }
        ));
    }

    #[test]
    fn rejects_read_before_write() {
        let mut schedule = PassSchedule::new();
        schedule.add_pass(
            RenderPhase::PostFinal,
            "post_final",
            PassResources::new().read("glow").write("frame"),
            &[],
            &[],
        );

        let err = schedule.validate().expect_err("missing write must fail");
        assert_eq!(
            err,
            ScheduleError::MissingWrite {
                pass: "post_final",
                resource: "glow",
            }
        );
    }
}
