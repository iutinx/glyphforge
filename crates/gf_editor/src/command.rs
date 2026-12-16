//! Undo/redo command stack with drag coalescing and transactions
//! (`docs/architecture.md` §13.7).

use std::any::Any;
use std::collections::{BTreeMap, BTreeSet};

use gf_cellgrid::glyphize::GlyphizeSettings;
use gf_cellgrid::material::GlyphMaterialFile;
use gf_core::fixed::Vec2Fx;
use gf_core::ids::SimId;
use gf_reflect::ReflectValue;
use gf_sim::ids::SimIdAllocator;
use gf_world::components::{Identity, Name, PaintedLayer, TileLayer, Transform25};
use gf_world::ecs::{Entity, World};
use gf_world::scene::EntityBlueprint;
use gf_world::{
    Camera25, Collider, GraphicsSettings, Light25, Material, Mesh25, Orientation25, Sprite,
    TypeRegistry, WaterBody,
};

use crate::error::EditorError;

/// Mutable editor targets passed to [`EditorCommand::apply`] and [`EditorCommand::revert`].
pub struct EditorCommandCtx<'a> {
    /// Active simulation/editor ECS world.
    pub world: &'a mut World,
    /// Live glyphize pass settings.
    pub glyphize_settings: &'a mut GlyphizeSettings,
    /// Live engine graphics/accessibility settings.
    pub graphics_settings: &'a mut GraphicsSettings,
    /// Editable glyph materials keyed by material ID.
    pub materials: &'a mut BTreeMap<String, GlyphMaterialFile>,
    /// Material IDs with unsaved in-editor edits.
    pub dirty_materials: &'a mut BTreeSet<String>,
}

/// Reversible edit operation on editor state.
pub trait EditorCommand: Send + Sync {
    /// Human-readable label shown in `Edit -> Undo <label>` / `Redo <label>`.
    fn label(&self) -> &str;

    /// Applies the edit.
    ///
    /// # Errors
    ///
    /// Returns [`EditorError::Command`] if the target no longer exists or fails validation.
    fn apply(&mut self, ctx: &mut EditorCommandCtx<'_>) -> Result<(), EditorError>;

    /// Reverts the edit.
    ///
    /// # Errors
    ///
    /// Returns [`EditorError::Command`] if the target no longer exists or fails validation.
    fn revert(&mut self, ctx: &mut EditorCommandCtx<'_>) -> Result<(), EditorError>;

    /// Type-erased reference for coalescing in [`EditorCommand::merge_with`].
    fn as_any(&self) -> &dyn Any;

    /// Attempts to coalesce `newer` into `self` (e.g. continuous slider drags).
    fn merge_with(&mut self, _newer: &dyn EditorCommand) -> bool {
        false
    }
}

struct TransactionCommand {
    label: String,
    commands: Vec<Box<dyn EditorCommand>>,
}

impl EditorCommand for TransactionCommand {
    fn label(&self) -> &str {
        &self.label
    }

    fn apply(&mut self, ctx: &mut EditorCommandCtx<'_>) -> Result<(), EditorError> {
        for cmd in &mut self.commands {
            cmd.apply(ctx)?;
        }
        Ok(())
    }

    fn revert(&mut self, ctx: &mut EditorCommandCtx<'_>) -> Result<(), EditorError> {
        for cmd in self.commands.iter_mut().rev() {
            cmd.revert(ctx)?;
        }
        Ok(())
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// Undo/redo history stack with drag coalescing and multi-step transactions.
#[derive(Default)]
pub struct CommandStack {
    undo_stack: Vec<Box<dyn EditorCommand>>,
    redo_stack: Vec<Box<dyn EditorCommand>>,
    active_transaction: Option<(String, Vec<Box<dyn EditorCommand>>)>,
    merge_sealed: bool,
    epoch: u64,
}

impl CommandStack {
    /// Creates an empty command stack.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Current drag-coalescing epoch. Incremented on [`Self::seal_merge`].
    #[must_use]
    pub const fn epoch(&self) -> u64 {
        self.epoch
    }

    /// Prevents the next command from coalescing into the current top of the undo stack.
    pub fn seal_merge(&mut self) {
        self.merge_sealed = true;
        self.epoch = self.epoch.saturating_add(1);
    }

    /// Executes `cmd` immediately and pushes it onto the undo stack (or active transaction).
    ///
    /// # Errors
    ///
    /// Returns [`EditorError`] if `cmd.apply` fails; on failure the command is not recorded.
    pub fn execute(
        &mut self,
        mut cmd: Box<dyn EditorCommand>,
        ctx: &mut EditorCommandCtx<'_>,
    ) -> Result<(), EditorError> {
        cmd.apply(ctx)?;
        self.redo_stack.clear();

        if let Some((_, ref mut tx)) = self.active_transaction {
            tx.push(cmd);
            return Ok(());
        }

        if !self.merge_sealed
            && let Some(top) = self.undo_stack.last_mut()
            && top.merge_with(cmd.as_ref())
        {
            return Ok(());
        }

        self.merge_sealed = false;
        self.undo_stack.push(cmd);
        Ok(())
    }

    /// Begins a named multi-command transaction.
    pub fn begin_transaction(&mut self, label: impl Into<String>) {
        if self.active_transaction.is_none() {
            self.seal_merge();
            self.active_transaction = Some((label.into(), Vec::new()));
        }
    }

    /// Commits the active transaction as a single undoable entry (no-op if empty).
    pub fn commit_transaction(&mut self) {
        if let Some((label, commands)) = self.active_transaction.take()
            && !commands.is_empty()
        {
            self.undo_stack
                .push(Box::new(TransactionCommand { label, commands }));
            self.merge_sealed = true;
        }
    }

    /// Whether at least one command can be undone.
    #[must_use]
    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    /// Whether at least one command can be redone.
    #[must_use]
    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    /// Label of the next command to undo, if any.
    #[must_use]
    pub fn undo_label(&self) -> Option<&str> {
        self.undo_stack.last().map(|c| c.label())
    }

    /// Label of the next command to redo, if any.
    #[must_use]
    pub fn redo_label(&self) -> Option<&str> {
        self.redo_stack.last().map(|c| c.label())
    }

    /// Number of entries currently on the undo stack.
    #[must_use]
    pub fn undo_len(&self) -> usize {
        self.undo_stack.len()
    }

    /// Undoes the most recent command or transaction.
    ///
    /// # Errors
    ///
    /// Returns [`EditorError`] if `revert` fails.
    pub fn undo(&mut self, ctx: &mut EditorCommandCtx<'_>) -> Result<bool, EditorError> {
        let Some(mut cmd) = self.undo_stack.pop() else {
            return Ok(false);
        };
        cmd.revert(ctx)?;
        self.redo_stack.push(cmd);
        self.seal_merge();
        Ok(true)
    }

    /// Redoes the most recently undone command or transaction.
    ///
    /// # Errors
    ///
    /// Returns [`EditorError`] if `apply` fails.
    pub fn redo(&mut self, ctx: &mut EditorCommandCtx<'_>) -> Result<bool, EditorError> {
        let Some(mut cmd) = self.redo_stack.pop() else {
            return Ok(false);
        };
        cmd.apply(ctx)?;
        self.undo_stack.push(cmd);
        self.seal_merge();
        Ok(true)
    }
}

pub(crate) fn find_entity_by_sim_id(world: &mut World, sim_id: SimId) -> Option<Entity> {
    let mut query = world.query::<(Entity, &Identity)>();
    query
        .iter(world)
        .find_map(|(entity, id)| (id.0 == sim_id).then_some(entity))
}

/// Mutates a single reflected field on an entity identified by [`SimId`].
pub struct SetComponentFieldCmd {
    /// Stable simulation entity identity.
    pub entity_id: SimId,
    /// Registered component name (e.g. `"Transform25"`).
    pub component: &'static str,
    /// Reflected field name (e.g. `"position"`).
    pub field: &'static str,
    /// Previous field value.
    pub before: ReflectValue,
    /// New field value.
    pub after: ReflectValue,
    /// Drag-coalescing epoch.
    pub epoch: u64,
    label: String,
}

impl SetComponentFieldCmd {
    /// Creates a component field edit command.
    #[must_use]
    pub fn new(
        entity_id: SimId,
        component: &'static str,
        field: &'static str,
        before: ReflectValue,
        after: ReflectValue,
        epoch: u64,
    ) -> Self {
        Self {
            entity_id,
            component,
            field,
            before,
            after,
            epoch,
            label: format!("Edit {component}.{field}"),
        }
    }

    fn apply_value(&self, world: &mut World, value: &ReflectValue) -> Result<(), EditorError> {
        let entity = find_entity_by_sim_id(world, self.entity_id).ok_or_else(|| {
            EditorError::Command(format!("entity {:?} no longer exists", self.entity_id))
        })?;
        let registry = world
            .remove_resource::<TypeRegistry>()
            .ok_or_else(|| EditorError::Command("TypeRegistry resource missing".to_owned()))?;
        let res = registry
            .apply_component_field(world, entity, self.component, self.field, value)
            .map_err(|e| EditorError::Command(e.to_string()));
        world.insert_resource(registry);
        res
    }
}

impl EditorCommand for SetComponentFieldCmd {
    fn label(&self) -> &str {
        &self.label
    }

    fn apply(&mut self, ctx: &mut EditorCommandCtx<'_>) -> Result<(), EditorError> {
        let value = self.after.clone();
        self.apply_value(ctx.world, &value)
    }

    fn revert(&mut self, ctx: &mut EditorCommandCtx<'_>) -> Result<(), EditorError> {
        let value = self.before.clone();
        self.apply_value(ctx.world, &value)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn merge_with(&mut self, newer: &dyn EditorCommand) -> bool {
        let Some(other) = newer.as_any().downcast_ref::<Self>() else {
            return false;
        };
        if self.entity_id == other.entity_id
            && self.component == other.component
            && self.field == other.field
            && self.epoch == other.epoch
        {
            self.after = other.after.clone();
            return true;
        }
        false
    }
}

/// Replaces [`GlyphizeSettings`] with undo/redo and drag coalescing.
pub struct SetGlyphizeSettingsCmd {
    /// Previous settings.
    pub before: GlyphizeSettings,
    /// New settings.
    pub after: GlyphizeSettings,
    /// Drag-coalescing epoch.
    pub epoch: u64,
}

impl EditorCommand for SetGlyphizeSettingsCmd {
    #[allow(clippy::unnecessary_literal_bound)]
    fn label(&self) -> &str {
        "Edit Glyphize Settings"
    }

    fn apply(&mut self, ctx: &mut EditorCommandCtx<'_>) -> Result<(), EditorError> {
        *ctx.glyphize_settings = self.after;
        Ok(())
    }

    fn revert(&mut self, ctx: &mut EditorCommandCtx<'_>) -> Result<(), EditorError> {
        *ctx.glyphize_settings = self.before;
        Ok(())
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn merge_with(&mut self, newer: &dyn EditorCommand) -> bool {
        let Some(other) = newer.as_any().downcast_ref::<Self>() else {
            return false;
        };
        if self.epoch == other.epoch {
            self.after = other.after;
            return true;
        }
        false
    }
}

/// Replaces [`GraphicsSettings`] with undo/redo and drag coalescing.
pub struct SetGraphicsSettingsCmd {
    /// Previous settings.
    pub before: GraphicsSettings,
    /// New settings.
    pub after: GraphicsSettings,
    /// Drag-coalescing epoch.
    pub epoch: u64,
}

impl EditorCommand for SetGraphicsSettingsCmd {
    #[allow(clippy::unnecessary_literal_bound)]
    fn label(&self) -> &str {
        "Edit Graphics Settings"
    }

    fn apply(&mut self, ctx: &mut EditorCommandCtx<'_>) -> Result<(), EditorError> {
        *ctx.graphics_settings = self.after.clone();
        Ok(())
    }

    fn revert(&mut self, ctx: &mut EditorCommandCtx<'_>) -> Result<(), EditorError> {
        *ctx.graphics_settings = self.before.clone();
        Ok(())
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn merge_with(&mut self, newer: &dyn EditorCommand) -> bool {
        let Some(other) = newer.as_any().downcast_ref::<Self>() else {
            return false;
        };
        if self.epoch == other.epoch {
            self.after = other.after.clone();
            return true;
        }
        false
    }
}

/// Edits a [`GlyphMaterialFile`] in the editor material table and marks it dirty.
pub struct EditMaterialCmd {
    /// Material ID key.
    pub id: String,
    /// Previous material definition.
    pub before: GlyphMaterialFile,
    /// New material definition.
    pub after: GlyphMaterialFile,
    /// Drag-coalescing epoch.
    pub epoch: u64,
    label: String,
}

impl EditMaterialCmd {
    /// Creates a material edit command.
    #[must_use]
    pub fn new(
        id: impl Into<String>,
        before: GlyphMaterialFile,
        after: GlyphMaterialFile,
        epoch: u64,
    ) -> Self {
        let id = id.into();
        let label = format!("Edit Material `{id}`");
        Self {
            id,
            before,
            after,
            epoch,
            label,
        }
    }
}

impl EditorCommand for EditMaterialCmd {
    fn label(&self) -> &str {
        &self.label
    }

    fn apply(&mut self, ctx: &mut EditorCommandCtx<'_>) -> Result<(), EditorError> {
        ctx.materials.insert(self.id.clone(), self.after.clone());
        ctx.dirty_materials.insert(self.id.clone());
        Ok(())
    }

    fn revert(&mut self, ctx: &mut EditorCommandCtx<'_>) -> Result<(), EditorError> {
        ctx.materials.insert(self.id.clone(), self.before.clone());
        ctx.dirty_materials.insert(self.id.clone());
        Ok(())
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn merge_with(&mut self, newer: &dyn EditorCommand) -> bool {
        let Some(other) = newer.as_any().downcast_ref::<Self>() else {
            return false;
        };
        if self.id == other.id && self.epoch == other.epoch {
            self.after = other.after.clone();
            return true;
        }
        false
    }
}

/// Allocates the next unused [`SimId`] in `world` deterministically.
#[must_use]
pub fn allocate_next_sim_id(world: &mut World) -> SimId {
    let mut query = world.query::<&Identity>();
    let max_id = query.iter(world).map(|id| id.0.as_u64()).max().unwrap_or(0);
    SimId::new(max_id.saturating_add(1))
}

/// Captures an [`EntityBlueprint`] for `entity` in `world`.
#[must_use]
pub fn capture_entity_blueprint(world: &World, entity: Entity, sim_id: SimId) -> EntityBlueprint {
    let er = world.entity(entity);
    EntityBlueprint {
        name: er.get::<Name>().map(|n| n.0.clone()),
        sim_id: Some(sim_id),
        transform: er.get::<Transform25>().copied(),
        orientation: er.get::<Orientation25>().copied(),
        sprite: er.get::<Sprite>().cloned(),
        mesh: er.get::<Mesh25>().cloned(),
        tile_layer: er.get::<TileLayer>().cloned(),
        painted_layer: er.get::<PaintedLayer>().cloned(),
        material: er.get::<Material>().cloned(),
        light: er.get::<Light25>().copied(),
        water_body: er.get::<WaterBody>().cloned(),
        collider: er.get::<Collider>().copied(),
        camera: er.get::<Camera25>().copied(),
    }
}

/// Places the root of a prefab in the world (undoable).
///
/// The prefab is a file of the project (`*.prefab.ron`): a root entity and
/// what it carries. Placing it is the first half of authoring with prefabs;
/// the other half is writing a prefab from what is in the world, which the
/// prefab panel does.
pub struct InstantiatePrefabCmd {
    /// Human-readable command label.
    pub cmd_label: String,
    /// The prefab to place.
    pub prefab: gf_world::scene::PrefabFile,
    /// Where it is placed, added to the transform of the root.
    pub offset: gf_core::fixed::Vec2Fx,
    /// The identity of what was placed, for the undo.
    pub placed: Option<SimId>,
}

impl EditorCommand for InstantiatePrefabCmd {
    fn label(&self) -> &str {
        &self.cmd_label
    }

    fn apply(&mut self, ctx: &mut EditorCommandCtx<'_>) -> Result<(), EditorError> {
        let mut alloc = SimIdAllocator::new();
        let entity =
            gf_world::scene::spawn_prefab(ctx.world, &self.prefab, &mut alloc, self.offset);
        self.placed = ctx.world.get::<Identity>(entity).map(|id| id.0);
        Ok(())
    }

    fn revert(&mut self, ctx: &mut EditorCommandCtx<'_>) -> Result<(), EditorError> {
        let Some(id) = self.placed else {
            return Err(EditorError::Command(
                "InstantiatePrefabCmd placed nothing".to_owned(),
            ));
        };
        let entity = find_entity_by_sim_id(ctx.world, id)
            .ok_or_else(|| EditorError::Command(format!("entity {id:?} not found")))?;
        ctx.world.despawn(entity);
        Ok(())
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// Spawns a new entity from `blueprint` with a fixed [`SimId`] (undoable).
pub struct CreateEntityCmd {
    /// Human-readable command label.
    pub cmd_label: String,
    /// Blueprint to spawn (must have `sim_id: Some(...)`).
    pub blueprint: EntityBlueprint,
}

impl EditorCommand for CreateEntityCmd {
    fn label(&self) -> &str {
        &self.cmd_label
    }

    fn apply(&mut self, ctx: &mut EditorCommandCtx<'_>) -> Result<(), EditorError> {
        let mut alloc = SimIdAllocator::new();
        let _ = self.blueprint.spawn_into(ctx.world, &mut alloc);
        Ok(())
    }

    fn revert(&mut self, ctx: &mut EditorCommandCtx<'_>) -> Result<(), EditorError> {
        let Some(id) = self.blueprint.sim_id else {
            return Err(EditorError::Command(
                "CreateEntityCmd missing sim_id".to_owned(),
            ));
        };
        let entity = find_entity_by_sim_id(ctx.world, id)
            .ok_or_else(|| EditorError::Command(format!("entity {id:?} not found")))?;
        ctx.world.despawn(entity);
        Ok(())
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// Deletes an entity by [`SimId`], restoring its exact [`EntityBlueprint`] on undo.
pub struct DeleteEntityCmd {
    /// Target entity ID.
    pub sim_id: SimId,
    /// Captured blueprint populated on first `apply`.
    pub captured: Option<EntityBlueprint>,
}

impl EditorCommand for DeleteEntityCmd {
    fn label(&self) -> &'static str {
        "Delete Entity"
    }

    fn apply(&mut self, ctx: &mut EditorCommandCtx<'_>) -> Result<(), EditorError> {
        let entity = find_entity_by_sim_id(ctx.world, self.sim_id)
            .ok_or_else(|| EditorError::Command(format!("entity {:?} not found", self.sim_id)))?;
        if self.captured.is_none() {
            self.captured = Some(capture_entity_blueprint(ctx.world, entity, self.sim_id));
        }
        ctx.world.despawn(entity);
        Ok(())
    }

    fn revert(&mut self, ctx: &mut EditorCommandCtx<'_>) -> Result<(), EditorError> {
        let Some(bp) = &self.captured else {
            return Err(EditorError::Command(
                "DeleteEntityCmd has no captured blueprint".to_owned(),
            ));
        };
        let mut alloc = SimIdAllocator::new();
        let _ = bp.spawn_into(ctx.world, &mut alloc);
        Ok(())
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// Coalescing 2.5D translation command for Scene View gizmo drags.
pub struct MoveEntityCmd {
    /// Target entity ID.
    pub sim_id: SimId,
    /// Ground position before move.
    pub before_pos: Vec2Fx,
    /// Height before move.
    pub before_height: i32,
    /// Ground position after move.
    pub after_pos: Vec2Fx,
    /// Height after move.
    pub after_height: i32,
    /// Drag-coalescing epoch.
    pub epoch: u64,
}

impl EditorCommand for MoveEntityCmd {
    fn label(&self) -> &'static str {
        "Move Entity"
    }

    fn apply(&mut self, ctx: &mut EditorCommandCtx<'_>) -> Result<(), EditorError> {
        let entity = find_entity_by_sim_id(ctx.world, self.sim_id)
            .ok_or_else(|| EditorError::Command(format!("entity {:?} not found", self.sim_id)))?;
        let Some(mut t) = ctx.world.get_mut::<Transform25>(entity) else {
            return Err(EditorError::Command("entity has no Transform25".to_owned()));
        };
        t.position = self.after_pos;
        t.height = self.after_height;
        Ok(())
    }

    fn revert(&mut self, ctx: &mut EditorCommandCtx<'_>) -> Result<(), EditorError> {
        let entity = find_entity_by_sim_id(ctx.world, self.sim_id)
            .ok_or_else(|| EditorError::Command(format!("entity {:?} not found", self.sim_id)))?;
        let Some(mut t) = ctx.world.get_mut::<Transform25>(entity) else {
            return Err(EditorError::Command("entity has no Transform25".to_owned()));
        };
        t.position = self.before_pos;
        t.height = self.before_height;
        Ok(())
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn merge_with(&mut self, newer: &dyn EditorCommand) -> bool {
        let Some(other) = newer.as_any().downcast_ref::<Self>() else {
            return false;
        };
        if self.sim_id == other.sim_id && self.epoch == other.epoch {
            self.after_pos = other.after_pos;
            self.after_height = other.after_height;
            return true;
        }
        false
    }
}

/// Reversible tile-painting stroke on a [`TileLayer`].
pub struct PaintTilesCmd {
    /// Target [`TileLayer`] entity ID.
    pub layer_id: SimId,
    /// `(tile_index, old_tile_id, new_tile_id)` entries.
    pub edits: Vec<(usize, u32, u32)>,
}

impl EditorCommand for PaintTilesCmd {
    fn label(&self) -> &'static str {
        "Paint Tiles"
    }

    fn apply(&mut self, ctx: &mut EditorCommandCtx<'_>) -> Result<(), EditorError> {
        let entity = find_entity_by_sim_id(ctx.world, self.layer_id)
            .ok_or_else(|| EditorError::Command(format!("layer {:?} not found", self.layer_id)))?;
        let Some(mut layer) = ctx.world.get_mut::<TileLayer>(entity) else {
            return Err(EditorError::Command("entity has no TileLayer".to_owned()));
        };
        for &(idx, _, new_val) in &self.edits {
            if let Some(slot) = layer.tiles.get_mut(idx) {
                *slot = new_val;
            }
        }
        Ok(())
    }

    fn revert(&mut self, ctx: &mut EditorCommandCtx<'_>) -> Result<(), EditorError> {
        let entity = find_entity_by_sim_id(ctx.world, self.layer_id)
            .ok_or_else(|| EditorError::Command(format!("layer {:?} not found", self.layer_id)))?;
        let Some(mut layer) = ctx.world.get_mut::<TileLayer>(entity) else {
            return Err(EditorError::Command("entity has no TileLayer".to_owned()));
        };
        for &(idx, old_val, _) in self.edits.iter().rev() {
            if let Some(slot) = layer.tiles.get_mut(idx) {
                *slot = old_val;
            }
        }
        Ok(())
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gf_core::fixed::Vec2Fx;
    use gf_world::components::Transform25;

    fn test_world() -> (World, SimId) {
        let mut world = World::new();
        world.insert_resource(TypeRegistry::with_core_components());
        let id = SimId::new(1);
        world.spawn((Identity(id), Transform25::at(Vec2Fx::new(0, 0))));
        (world, id)
    }

    #[test]
    fn slider_drag_coalesces_until_sealed() {
        let (mut world, id) = test_world();
        let mut glyphize = GlyphizeSettings::default();
        let mut graphics = GraphicsSettings::default();
        let mut materials = BTreeMap::new();
        let mut dirty = BTreeSet::new();
        let mut stack = CommandStack::new();

        {
            let mut ctx = EditorCommandCtx {
                world: &mut world,
                glyphize_settings: &mut glyphize,
                graphics_settings: &mut graphics,
                materials: &mut materials,
                dirty_materials: &mut dirty,
            };

            for step in 1..=10 {
                let cmd = SetComponentFieldCmd::new(
                    id,
                    "Transform25",
                    "height",
                    ReflectValue::I32((step - 1) * 16),
                    ReflectValue::I32(step * 16),
                    stack.epoch(),
                );
                stack.execute(Box::new(cmd), &mut ctx).expect("execute");
            }
            assert_eq!(stack.undo_len(), 1, "drag coalesced into 1 undo entry");
            stack.seal_merge();

            let cmd2 = SetComponentFieldCmd::new(
                id,
                "Transform25",
                "height",
                ReflectValue::I32(160),
                ReflectValue::I32(320),
                stack.epoch(),
            );
            stack.execute(Box::new(cmd2), &mut ctx).expect("execute 2");
            assert_eq!(stack.undo_len(), 2, "new drag starts a new entry");

            assert!(stack.undo(&mut ctx).expect("undo 1"));
            assert!(stack.undo(&mut ctx).expect("undo 2"));
        }

        let mut query = world.query::<&Transform25>();
        let t = query.single(&world).expect("transform");
        assert_eq!(t.height, 0);
    }

    #[test]
    fn transaction_undoes_and_redoes_multiple_commands_as_one() {
        let (mut world, id) = test_world();
        let mut glyphize = GlyphizeSettings::default();
        let mut graphics = GraphicsSettings::default();
        let mut materials = BTreeMap::new();
        let mut dirty = BTreeSet::new();
        let mut stack = CommandStack::new();

        {
            let mut ctx = EditorCommandCtx {
                world: &mut world,
                glyphize_settings: &mut glyphize,
                graphics_settings: &mut graphics,
                materials: &mut materials,
                dirty_materials: &mut dirty,
            };

            stack.begin_transaction("Tune Look");
            let mut g_after = *ctx.glyphize_settings;
            g_after.hysteresis = 0.25;
            stack
                .execute(
                    Box::new(SetGlyphizeSettingsCmd {
                        before: *ctx.glyphize_settings,
                        after: g_after,
                        epoch: stack.epoch(),
                    }),
                    &mut ctx,
                )
                .expect("glyphize cmd");
            stack
                .execute(
                    Box::new(SetComponentFieldCmd::new(
                        id,
                        "Transform25",
                        "height",
                        ReflectValue::I32(0),
                        ReflectValue::I32(128),
                        stack.epoch(),
                    )),
                    &mut ctx,
                )
                .expect("height cmd");
            stack.commit_transaction();

            assert_eq!(stack.undo_len(), 1);
            assert_eq!(stack.undo_label(), Some("Tune Look"));

            stack.undo(&mut ctx).expect("undo tx");
            assert!((ctx.glyphize_settings.hysteresis - 0.15).abs() < 1e-6);

            stack.redo(&mut ctx).expect("redo tx");
            assert!((ctx.glyphize_settings.hysteresis - 0.25).abs() < 1e-6);
        }
    }

    #[test]
    fn entity_lifecycle_move_and_tile_paint_undo_cleanly() {
        let (mut world, id) = test_world();
        let layer_id = SimId::new(2);
        world.spawn((
            Identity(layer_id),
            TileLayer {
                tileset: gf_core::ids::AssetId::default(),
                tiles: vec![1, 1, 1, 1],
                columns: 2,
                height: 0,
            },
        ));
        let mut glyphize = GlyphizeSettings::default();
        let mut graphics = GraphicsSettings::default();
        let mut materials = BTreeMap::new();
        let mut dirty = BTreeSet::new();
        let mut stack = CommandStack::new();
        let hash_initial = gf_world::hash::state_hash(&mut world);

        {
            let mut ctx = EditorCommandCtx {
                world: &mut world,
                glyphize_settings: &mut glyphize,
                graphics_settings: &mut graphics,
                materials: &mut materials,
                dirty_materials: &mut dirty,
            };

            // Create & delete entity
            let new_id = allocate_next_sim_id(ctx.world);
            assert_eq!(new_id.as_u64(), 3);
            stack
                .execute(
                    Box::new(CreateEntityCmd {
                        cmd_label: "Create Entity".to_owned(),
                        blueprint: EntityBlueprint {
                            name: Some("prop".to_owned()),
                            sim_id: Some(new_id),
                            transform: Some(Transform25::at(Vec2Fx::new(256, 256))),
                            ..EntityBlueprint::default()
                        },
                    }),
                    &mut ctx,
                )
                .expect("create");
            assert!(find_entity_by_sim_id(ctx.world, new_id).is_some());

            stack
                .execute(
                    Box::new(DeleteEntityCmd {
                        sim_id: new_id,
                        captured: None,
                    }),
                    &mut ctx,
                )
                .expect("delete");
            assert!(find_entity_by_sim_id(ctx.world, new_id).is_none());

            // Coalesced move
            stack
                .execute(
                    Box::new(MoveEntityCmd {
                        sim_id: id,
                        before_pos: Vec2Fx::ZERO,
                        before_height: 0,
                        after_pos: Vec2Fx::new(128, 64),
                        after_height: 32,
                        epoch: stack.epoch(),
                    }),
                    &mut ctx,
                )
                .expect("move 1");
            stack
                .execute(
                    Box::new(MoveEntityCmd {
                        sim_id: id,
                        before_pos: Vec2Fx::new(128, 64),
                        before_height: 32,
                        after_pos: Vec2Fx::new(512, 256),
                        after_height: 64,
                        epoch: stack.epoch(),
                    }),
                    &mut ctx,
                )
                .expect("move 2");

            // Tile paint stroke
            stack
                .execute(
                    Box::new(PaintTilesCmd {
                        layer_id,
                        edits: vec![(0, 1, 5), (3, 1, 4)],
                    }),
                    &mut ctx,
                )
                .expect("paint");

            // Undo all 4 entries back to initial state hash.
            while stack.undo(&mut ctx).expect("undo") {}
        }

        assert_eq!(gf_world::hash::state_hash(&mut world), hash_initial);
    }
}
