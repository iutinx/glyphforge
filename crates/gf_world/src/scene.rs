//! Versioned RON scene and prefab assets and deterministic spawning.
//!
//! Scenes (`*.scene.ron`) and prefabs (`*.prefab.ron`) follow
//! `docs/formats/versioned_ron.md` (docs/architecture.md 11.2, 11.3).

use std::any::Any;
use std::path::{Path, PathBuf};

use gf_assets::{AssetError, AssetLoader, FileSource, Migration, Versioned, read_versioned};
use gf_core::fixed::Vec2Fx;
use gf_core::ids::SimId;
use gf_sim::ids::SimIdAllocator;
use serde::{Deserialize, Serialize};

use crate::camera::Camera25;
use crate::components::{
    Collider, Identity, Light25, Material, Name, PaintedLayer, Sprite, TileLayer, Transform25,
};
use crate::ecs::{Entity, World, sorted_by_identity, spawn};

/// Current format version for `*.scene.ron` files.
pub const SCENE_FILE_VERSION: u32 = 2;

/// Current format version for `*.prefab.ron` files.
pub const PREFAB_FILE_VERSION: u32 = 1;

/// Migration table for scene files.
///
/// Version 2 adds the painted layer of an entity, and nothing else: the
/// field has a default, so a file of version 1 is a file of version 2 that
/// does not say it, and the step only moves the version of the file. The
/// scene of the slice is written by hand and by the editor, so the step is
/// the textual one the glyph materials use, and not a round trip through
/// the value (a value of a scene does not survive: `kind: Point` is a unit
/// of an enum in the value, and the reader would lose it).
const SCENE_MIGRATIONS: &[Migration] = &[Migration {
    from: 1,
    migrate: |bytes| {
        let text = std::str::from_utf8(bytes).map_err(|error| AssetError::Parse {
            path: PathBuf::from("scene.ron"),
            message: error.to_string(),
        })?;
        let migrated = text.replacen("version: 1", "version: 2", 1);
        Ok(migrated.into_bytes())
    },
}];

/// Migration table for prefab files (empty at v1).
const PREFAB_MIGRATIONS: &[Migration] = &[];

/// Declarative description of a single entity in a scene or prefab.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EntityBlueprint {
    /// Optional human-readable label (not a simulation identity).
    pub name: Option<String>,
    /// Optional explicit simulation identity (allocated if `None`).
    pub sim_id: Option<SimId>,
    /// World transform.
    pub transform: Option<Transform25>,
    /// Sprite visual.
    pub sprite: Option<Sprite>,
    /// Tile layer grid.
    pub tile_layer: Option<TileLayer>,
    /// Painted layer: a picture with the maps of its own surface.
    pub painted_layer: Option<PaintedLayer>,
    /// Surface and glyph material.
    pub material: Option<Material>,
    /// 2.5D light source.
    pub light: Option<Light25>,
    /// Axis-aligned collision box.
    pub collider: Option<Collider>,
    /// 2.5D camera component.
    pub camera: Option<Camera25>,
}

impl EntityBlueprint {
    /// Spawns this blueprint into `world`, allocating a [`SimId`] if `sim_id` is `None`.
    pub fn spawn_into(&self, world: &mut World, allocator: &mut SimIdAllocator) -> Entity {
        let entity = match self.sim_id {
            Some(id) => world.spawn(Identity(id)).id(),
            None => spawn(world, allocator),
        };
        let mut entity_mut = world.entity_mut(entity);
        if let Some(name) = &self.name {
            entity_mut.insert(Name(name.clone()));
        }
        if let Some(transform) = self.transform {
            entity_mut.insert(transform);
        }
        if let Some(sprite) = &self.sprite {
            entity_mut.insert(sprite.clone());
        }
        if let Some(tile_layer) = &self.tile_layer {
            entity_mut.insert(tile_layer.clone());
        }
        if let Some(painted_layer) = &self.painted_layer {
            entity_mut.insert(painted_layer.clone());
        }
        if let Some(material) = &self.material {
            entity_mut.insert(material.clone());
        }
        if let Some(light) = self.light {
            entity_mut.insert(light);
        }
        if let Some(collider) = self.collider {
            entity_mut.insert(collider);
        }
        if let Some(camera) = self.camera {
            entity_mut.insert(camera);
        }
        entity
    }
}

/// Versioned scene asset (`*.scene.ron`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SceneFile {
    /// Format version (`SCENE_FILE_VERSION`).
    pub version: u32,
    /// Human-readable scene name.
    pub name: String,
    /// Entities belonging to the scene in canonical order.
    pub entities: Vec<EntityBlueprint>,
}

impl Default for SceneFile {
    fn default() -> Self {
        Self {
            version: SCENE_FILE_VERSION,
            name: String::new(),
            entities: Vec::new(),
        }
    }
}

impl Versioned for SceneFile {
    const VERSION: u32 = SCENE_FILE_VERSION;
}

impl SceneFile {
    /// Captures all entities with an [`Identity`] from `world` in deterministic `SimId` order.
    #[must_use]
    pub fn from_world(world: &mut World, name: impl Into<String>) -> Self {
        let pairs: Vec<(SimId, Entity)> = {
            let mut query = world.query::<(&Identity, Entity)>();
            query.iter(world).map(|(id, e)| (id.0, e)).collect()
        };
        let ordered = sorted_by_identity(pairs);
        let mut entities = Vec::with_capacity(ordered.len());
        for (sim_id, entity) in ordered {
            let entity_ref = world.entity(entity);
            entities.push(EntityBlueprint {
                name: entity_ref.get::<Name>().map(|n| n.0.clone()),
                sim_id: Some(sim_id),
                transform: entity_ref.get::<Transform25>().copied(),
                sprite: entity_ref.get::<Sprite>().cloned(),
                tile_layer: entity_ref.get::<TileLayer>().cloned(),
                painted_layer: entity_ref.get::<PaintedLayer>().cloned(),
                material: entity_ref.get::<Material>().cloned(),
                light: entity_ref.get::<Light25>().copied(),
                collider: entity_ref.get::<Collider>().copied(),
                camera: entity_ref.get::<Camera25>().copied(),
            });
        }
        Self {
            version: SCENE_FILE_VERSION,
            name: name.into(),
            entities,
        }
    }
}

/// Versioned prefab asset (`*.prefab.ron`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PrefabFile {
    /// Format version (`PREFAB_FILE_VERSION`).
    pub version: u32,
    /// Prefab name.
    pub name: String,
    /// Root entity blueprint.
    pub root: EntityBlueprint,
}

impl Default for PrefabFile {
    fn default() -> Self {
        Self {
            version: PREFAB_FILE_VERSION,
            name: String::new(),
            root: EntityBlueprint::default(),
        }
    }
}

impl Versioned for PrefabFile {
    const VERSION: u32 = PREFAB_FILE_VERSION;
}

/// Reads a prefab file (`*.prefab.ron`).
///
/// # Errors
///
/// Returns an error when the file is not a prefab, when its version is one
/// the engine does not know, or when it has fields the engine does not know
/// and `strict` is set.
pub fn read_prefab(bytes: &[u8], path: &Path, strict: bool) -> Result<PrefabFile, AssetError> {
    read_versioned(bytes, path, PREFAB_MIGRATIONS, strict, &["root"])
}

/// Spawns every entity in `scene` into `world` deterministically.
pub fn spawn_scene(
    world: &mut World,
    scene: &SceneFile,
    allocator: &mut SimIdAllocator,
) -> Vec<Entity> {
    scene
        .entities
        .iter()
        .map(|bp| bp.spawn_into(world, allocator))
        .collect()
}

/// Spawns `prefab` into `world` at `offset` (added to the prefab's `Transform25` if present).
pub fn spawn_prefab(
    world: &mut World,
    prefab: &PrefabFile,
    allocator: &mut SimIdAllocator,
    offset: Vec2Fx,
) -> Entity {
    let mut bp = prefab.root.clone();
    bp.sim_id = None;
    let mut transform = bp.transform.unwrap_or_default();
    transform.position = Vec2Fx::new(
        transform.position.x.saturating_add(offset.x),
        transform.position.y.saturating_add(offset.y),
    );
    bp.transform = Some(transform);
    bp.spawn_into(world, allocator)
}

/// Asset loader for `*.scene.ron` files.
#[derive(Debug, Default)]
pub struct SceneLoader;

impl AssetLoader for SceneLoader {
    fn extension(&self) -> &'static str {
        "ron"
    }

    fn load(
        &self,
        bytes: &[u8],
        path: &Path,
        files: &dyn FileSource,
    ) -> Result<Box<dyn Any>, AssetError> {
        let scene: SceneFile = read_versioned(
            bytes,
            path,
            SCENE_MIGRATIONS,
            files.is_strict(),
            &["entities"],
        )?;
        Ok(Box::new(scene))
    }
}

/// Asset loader for `*.prefab.ron` files.
#[derive(Debug, Default)]
pub struct PrefabLoader;

impl AssetLoader for PrefabLoader {
    fn extension(&self) -> &'static str {
        "ron"
    }

    fn load(
        &self,
        bytes: &[u8],
        path: &Path,
        files: &dyn FileSource,
    ) -> Result<Box<dyn Any>, AssetError> {
        let prefab: PrefabFile =
            read_versioned(bytes, path, PREFAB_MIGRATIONS, files.is_strict(), &["root"])?;
        Ok(Box::new(prefab))
    }
}

/// Helper to read all entities with [`Identity`] in canonical order without mutating.
#[must_use]
pub fn collect_identity_count(world: &mut World) -> usize {
    let mut query = world.query::<&Identity>();
    query.iter(world).count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gf_cellgrid::color::Rgba8;
    use gf_core::ids::AssetId;

    struct DummySource {
        strict: bool,
    }

    impl FileSource for DummySource {
        fn read(&self, path: &Path) -> Result<Vec<u8>, AssetError> {
            Err(AssetError::Io {
                path: path.to_path_buf(),
                message: "not used".to_string(),
            })
        }

        fn is_strict(&self) -> bool {
            self.strict
        }
    }

    #[test]
    fn a_scene_names_its_assets_by_their_paths() {
        // A hand writes the path of the file; the engine derives the id
        // of it, which is the id the asset server gives the same file
        // (docs/architecture.md 11.1).
        let text = r#"(
    version: 1,
    name: "paths",
    entities: [
        (
            name: Some("wanderer"),
            sprite: Some((sheet: "sprites/wanderer.ron", frame: 0, size: (x: 200, y: 300))),
        ),
        (
            name: Some("courtyard"),
            tile_layer: Some((tileset: "tilesets/ruins.ron", columns: 1, height: 0, tiles: [1])),
        ),
    ],
)"#;
        let scene: SceneFile = ron::de::from_str(text).expect("the scene is read");
        assert_eq!(
            scene.entities[0].sprite.as_ref().map(|sprite| sprite.sheet),
            Some(AssetId::from_path("sprites/wanderer.ron"))
        );
        assert_eq!(
            scene
                .entities
                .get(1)
                .and_then(|bp| bp.tile_layer.as_ref())
                .map(|layer| layer.tileset),
            Some(AssetId::from_path("tilesets/ruins.ron"))
        );
    }

    #[test]
    fn a_scene_of_the_old_form_still_reads() {
        // The files the engine wrote before an asset could be named by its
        // path carry the uuid in the newtype form, and they still load: a
        // project is not thrown away when the engine learns to read a path.
        let text = r#"(
    version: 1,
    name: "old",
    entities: [
        (
            name: Some("wanderer"),
            sprite: Some((sheet: ("00000000-0000-0000-0000-000000000000"), frame: 0, size: (x: 200, y: 300))),
        ),
    ],
)"#;
        let scene: SceneFile = ron::de::from_str(text).expect("the old scene is read");
        assert_eq!(
            scene.entities[0].sprite.as_ref().map(|sprite| sprite.sheet),
            Some(AssetId::nil()),
            "the placeholder of a reference that is not said"
        );
    }

    #[test]
    fn a_scene_carries_a_painted_layer() {
        let text = r#"(
    version: 2,
    name: "painted",
    entities: [
        (
            name: Some("waterfall"),
            transform: Some((position: (x: 512, y: 1024), height: 0)),
            painted_layer: Some((
                texture_set: "painted/waterfall.ron",
                size: (x: 1024, y: 768),
            )),
        ),
    ],
)"#;
        let scene: SceneFile = ron::de::from_str(text).expect("the scene is read");
        let layer = scene.entities[0]
            .painted_layer
            .as_ref()
            .expect("the painted layer is there");
        assert_eq!(
            layer.texture_set,
            AssetId::from_path("painted/waterfall.ron")
        );
        assert_eq!(layer.size, Vec2Fx::new(1024, 768));
    }

    #[test]
    fn a_scene_of_version_one_migrates_to_the_version_of_the_engine() {
        // Version 2 adds the painted layer, and a file of version 1 is a
        // file of version 2 that does not say it (docs/architecture.md
        // 11.3): the step moves the version, and the data is kept.
        let text = r#"(
    version: 1,
    name: "old",
    entities: [
        (name: Some("torch"), light: Some((kind: Point, radius: 512, intensity: 200, colour: (r: 255, g: 180, b: 90, a: 255)))),
    ],
)"#;
        let scene: SceneFile = read_versioned(
            text.as_bytes(),
            Path::new("scenes/old.scene.ron"),
            SCENE_MIGRATIONS,
            true,
            &["entities"],
        )
        .expect("the scene of version 1 is migrated");
        assert_eq!(scene.version, SCENE_FILE_VERSION);
        assert_eq!(scene.name, "old");
        assert!(scene.entities[0].painted_layer.is_none());
        assert_eq!(
            scene.entities[0].light.map(|light| light.kind),
            Some(crate::components::LightKind::Point),
            "the unit variant of the enum survives the migration"
        );
    }

    #[test]
    fn scene_ron_loads_and_spawns_deterministically() {
        let ron_text = r#"(
    version: 1,
    name: "test_ruins",
    entities: [
        (
            name: Some("player"),
            transform: Some((position: (x: 512, y: 256), height: 0)),
            collider: Some((half: (x: 128, y: 128))),
        ),
        (
            name: Some("torch"),
            transform: Some((position: (x: 1024, y: 512), height: 64)),
            light: Some((kind: Point, radius: 1024, intensity: 220, colour: (r: 255, g: 180, b: 90, a: 255))),
        ),
    ],
)"#;

        let loader = SceneLoader;
        let boxed = loader
            .load(
                ron_text.as_bytes(),
                Path::new("test.scene.ron"),
                &DummySource { strict: true },
            )
            .expect("load scene");
        let scene = boxed.downcast::<SceneFile>().expect("downcast SceneFile");
        assert_eq!(scene.name, "test_ruins");
        assert_eq!(scene.entities.len(), 2);

        let mut world = World::new();
        let mut alloc = SimIdAllocator::new();
        let spawned = spawn_scene(&mut world, &scene, &mut alloc);
        assert_eq!(spawned.len(), 2);

        let captured = SceneFile::from_world(&mut world, "test_ruins");
        assert_eq!(captured.entities.len(), 2);
        assert_eq!(captured.entities[0].name.as_deref(), Some("player"));
        assert_eq!(captured.entities[1].name.as_deref(), Some("torch"));
        assert_eq!(
            captured.entities[0].transform.expect("t0").position,
            Vec2Fx::new(512, 256)
        );
        assert_eq!(
            captured.entities[1].light.expect("l1").colour,
            Rgba8::new(255, 180, 90, 255)
        );
    }

    #[test]
    fn prefab_ron_loads_and_spawns_with_offset() {
        let sample = PrefabFile {
            version: PREFAB_FILE_VERSION,
            name: "crate_prop".to_string(),
            root: EntityBlueprint {
                transform: Some(Transform25::new()),
                sprite: Some(Sprite {
                    sheet: AssetId::default(),
                    frame: 0,
                    size: Vec2Fx::new(256, 256),
                }),
                ..EntityBlueprint::default()
            },
        };
        let ron_text = ron::to_string(&sample).expect("serialize prefab");

        let loader = PrefabLoader;
        let boxed = loader
            .load(
                ron_text.as_bytes(),
                Path::new("crate_prop.prefab.ron"),
                &DummySource { strict: true },
            )
            .expect("load prefab");
        let prefab = boxed.downcast::<PrefabFile>().expect("downcast PrefabFile");

        let mut world = World::new();
        let mut alloc = SimIdAllocator::new();
        let entity = spawn_prefab(&mut world, &prefab, &mut alloc, Vec2Fx::new(768, 1024));
        let t = world
            .entity(entity)
            .get::<Transform25>()
            .expect("transform");
        assert_eq!(t.position, Vec2Fx::new(768, 1024));
    }
}
