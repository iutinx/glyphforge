//! The meshes: the geometry of a fixed-angle model.
//!
//! A mesh is a triangle soup in the space of the world: every vertex says
//! where it is, which way it faces, what colour it is and how much it glows
//! (ADR 0009). The mesh is drawn by the `MeshPass` with depth testing against
//! the G-buffer, so it sorts against the tiles and the painted layers by the
//! same depth value they use.
//!
//! The file is a versioned RON (`docs/formats/mesh.md`), read through the
//! asset layer and watched like the other files are. The positions are in
//! **world units**: one unit is the `SUB` sub-units of a `Transform25`, the
//! way the mockup thinks of a fish two and a half units long.
//!
//! A mesh that does not validate is not a reason to stop the game: the loader
//! logs one warning and hands back the placeholder cube, which is what the
//! fail-soft rule asks for (docs/architecture.md 1.4, 1.5).
//!
//! The builders of shapes (a box, a beam, a sphere, a cone, the body of a
//! fish) are a game-side helper and not part of this format: the runtime
//! format stays as small as the pass needs, and the procedural shapes of a
//! game live beside the game (ADR 0009, D3).

use std::any::Any;
use std::path::Path;

use gf_assets::{AssetError, AssetLoader, FileSource, Versioned, read_versioned};
use gf_cellgrid::color::Rgba8;
use serde::{Deserialize, Serialize};

/// The version of the format of the mesh file.
pub const MESH_FILE_VERSION: u32 = 1;

/// A vector of three `f32`, as the file writes it.
///
/// The engine's own vector type is not used here on purpose: the file is
/// read as text by a person, and the shape of it is part of the format
/// (`docs/formats/mesh.md`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MeshVec3 {
    /// How far to the right.
    pub x: f32,
    /// How far forward.
    pub y: f32,
    /// How high.
    pub z: f32,
}

impl MeshVec3 {
    /// A vector of three numbers.
    #[must_use]
    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }

    /// Whether all three numbers are numbers that mean anything.
    #[must_use]
    pub fn is_finite(&self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite()
    }
}

/// One corner of a triangle.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct MeshVertex {
    /// Where the corner is, in world units.
    pub position: MeshVec3,
    /// Which way the surface faces there, a unit vector.
    pub normal: MeshVec3,
    /// What colour the corner is, in sRGB.
    pub colour: Rgba8,
    /// How much the corner glows, from zero to one. Zero is the common
    /// case, and a file may leave it out.
    #[serde(default)]
    pub emissive: f32,
}

/// A mesh as it is written to disk.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MeshFile {
    /// The version of the format.
    pub version: u32,
    /// What the mesh is called, for the editor and the warnings.
    pub name: String,
    /// Which material the mesh is, as the G-buffer holds it: the number the
    /// glyph material table is indexed by.
    pub material: u32,
    /// The corners of the triangles.
    pub vertices: Vec<MeshVertex>,
    /// The triangles, three indices a triangle, in the order of the
    /// vertices.
    pub triangles: Vec<u32>,
}

impl Default for MeshFile {
    /// An empty mesh of the current version.
    fn default() -> Self {
        Self {
            version: MESH_FILE_VERSION,
            name: String::new(),
            material: 0,
            vertices: Vec::new(),
            triangles: Vec::new(),
        }
    }
}

impl Versioned for MeshFile {
    const VERSION: u32 = MESH_FILE_VERSION;
}

/// A mesh as the renderer holds it.
#[derive(Clone, Debug, PartialEq)]
pub struct MeshAsset {
    /// What the file says.
    pub file: MeshFile,
    /// Whether this is the placeholder cube rather than the file's mesh.
    pub placeholder: bool,
}

impl MeshAsset {
    /// The placeholder: a cube of a side of one unit, centred on the
    /// origin, of the placeholder material. A mesh that does not validate
    /// is drawn as this, with one warning (ADR 0009, the fail-soft rule).
    #[must_use]
    pub fn placeholder() -> Self {
        Self {
            file: unit_cube(),
            placeholder: true,
        }
    }

    /// The corners of the triangles.
    #[must_use]
    pub fn vertices(&self) -> &[MeshVertex] {
        &self.file.vertices
    }

    /// The triangles, three indices a triangle.
    #[must_use]
    pub fn triangles(&self) -> &[u32] {
        &self.file.triangles
    }

    /// Which material the mesh is.
    #[must_use]
    pub fn material(&self) -> u32 {
        self.file.material
    }

    /// Whether this is the placeholder cube.
    #[must_use]
    pub fn is_placeholder(&self) -> bool {
        self.placeholder
    }
}

/// The placeholder cube: six faces of four corners, a normal a face, of the
/// placeholder material.
#[must_use]
pub fn unit_cube() -> MeshFile {
    let mut file = MeshFile {
        name: String::from("placeholder_cube"),
        ..MeshFile::default()
    };
    let half = 0.5;
    let faces = [
        (
            MeshVec3::new(1.0, 0.0, 0.0),
            [
                MeshVec3::new(half, -half, -half),
                MeshVec3::new(half, half, -half),
                MeshVec3::new(half, half, half),
                MeshVec3::new(half, -half, half),
            ],
        ),
        (
            MeshVec3::new(-1.0, 0.0, 0.0),
            [
                MeshVec3::new(-half, -half, half),
                MeshVec3::new(-half, half, half),
                MeshVec3::new(-half, half, -half),
                MeshVec3::new(-half, -half, -half),
            ],
        ),
        (
            MeshVec3::new(0.0, 1.0, 0.0),
            [
                MeshVec3::new(-half, half, -half),
                MeshVec3::new(-half, half, half),
                MeshVec3::new(half, half, half),
                MeshVec3::new(half, half, -half),
            ],
        ),
        (
            MeshVec3::new(0.0, -1.0, 0.0),
            [
                MeshVec3::new(-half, -half, half),
                MeshVec3::new(-half, -half, -half),
                MeshVec3::new(half, -half, -half),
                MeshVec3::new(half, -half, half),
            ],
        ),
        (
            MeshVec3::new(0.0, 0.0, 1.0),
            [
                MeshVec3::new(-half, -half, half),
                MeshVec3::new(half, -half, half),
                MeshVec3::new(half, half, half),
                MeshVec3::new(-half, half, half),
            ],
        ),
        (
            MeshVec3::new(0.0, 0.0, -1.0),
            [
                MeshVec3::new(half, -half, -half),
                MeshVec3::new(-half, -half, -half),
                MeshVec3::new(-half, half, -half),
                MeshVec3::new(half, half, -half),
            ],
        ),
    ];
    for (normal, corners) in faces {
        let base = u32::try_from(file.vertices.len()).unwrap_or(0);
        for position in corners {
            file.vertices.push(MeshVertex {
                position,
                normal,
                colour: Rgba8::WHITE,
                emissive: 0.0,
            });
        }
        file.triangles
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    file
}

/// Says whether a mesh is one the pass can draw.
///
/// The checks are the ones that would otherwise come out as a picture of
/// nothing or a GPU error: the indices name a corner that is there, the
/// triangles are whole, and the numbers are numbers.
///
/// # Errors
///
/// Returns a message saying what is wrong with the mesh.
pub fn validate(file: &MeshFile) -> Result<(), String> {
    if file.vertices.is_empty() {
        return Err("a mesh has no vertices".to_owned());
    }
    if file.triangles.is_empty() {
        return Err("a mesh has no triangles".to_owned());
    }
    if !file.triangles.len().is_multiple_of(3) {
        return Err(format!(
            "a mesh has {} indices, which is not a whole number of triangles",
            file.triangles.len()
        ));
    }
    let corners = file.vertices.len();
    for (index, corner) in file.triangles.iter().enumerate() {
        if usize::try_from(*corner).unwrap_or(usize::MAX) >= corners {
            return Err(format!(
                "the triangle {} names the corner {}, and the mesh has {}",
                index / 3,
                corner,
                corners
            ));
        }
    }
    for (index, vertex) in file.vertices.iter().enumerate() {
        if !vertex.position.is_finite()
            || !vertex.normal.is_finite()
            || !vertex.emissive.is_finite()
        {
            return Err(format!(
                "the corner {index} is not a number that means anything"
            ));
        }
    }
    Ok(())
}

/// The loader of a mesh.
#[derive(Clone, Copy, Debug, Default)]
pub struct MeshLoader;

impl AssetLoader for MeshLoader {
    fn extension(&self) -> &'static str {
        "ron"
    }

    fn load(
        &self,
        bytes: &[u8],
        path: &Path,
        files: &dyn FileSource,
    ) -> Result<Box<dyn Any>, AssetError> {
        let file: MeshFile = read_versioned(
            bytes,
            path,
            &[],
            files.is_strict(),
            &["vertices", "triangles"],
        )?;
        if let Err(message) = validate(&file) {
            tracing::warn!(
                path = %path.display(),
                %message,
                "a mesh is not valid; the placeholder cube is drawn instead"
            );
            return Ok(Box::new(MeshAsset::placeholder()));
        }
        Ok(Box::new(MeshAsset {
            file,
            placeholder: false,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::collections::BTreeMap;
    use std::path::PathBuf;

    /// A source of files in the memory, for the loader.
    struct Memory {
        files: BTreeMap<PathBuf, Vec<u8>>,
    }

    impl FileSource for Memory {
        fn read(&self, path: &Path) -> Result<Vec<u8>, AssetError> {
            self.files.get(path).cloned().ok_or_else(|| AssetError::Io {
                path: path.to_path_buf(),
                message: "nothing here".to_owned(),
            })
        }
    }

    /// A mesh of one triangle, in the form the file holds it.
    fn triangle() -> MeshFile {
        MeshFile {
            version: MESH_FILE_VERSION,
            name: "triangle".to_owned(),
            material: 3,
            vertices: vec![
                MeshVertex {
                    position: MeshVec3::new(0.0, 0.0, 0.0),
                    normal: MeshVec3::new(0.0, 0.0, 1.0),
                    colour: Rgba8::WHITE,
                    emissive: 0.0,
                },
                MeshVertex {
                    position: MeshVec3::new(1.0, 0.0, 0.0),
                    normal: MeshVec3::new(0.0, 0.0, 1.0),
                    colour: Rgba8::WHITE,
                    emissive: 0.0,
                },
                MeshVertex {
                    position: MeshVec3::new(0.0, 1.0, 0.0),
                    normal: MeshVec3::new(0.0, 0.0, 1.0),
                    colour: Rgba8::WHITE,
                    emissive: 0.5,
                },
            ],
            triangles: vec![0, 1, 2],
        }
    }

    fn load(text: &[u8], files: &Memory) -> MeshAsset {
        let value = MeshLoader
            .load(text, Path::new("meshes/thing.ron"), files)
            .expect("the mesh is read");
        value
            .downcast_ref::<MeshAsset>()
            .expect("the loader gives a mesh")
            .clone()
    }

    #[test]
    fn a_mesh_round_trips_through_the_file() {
        let files = Memory {
            files: BTreeMap::new(),
        };
        let text = ron::to_string(&triangle()).expect("the mesh is written");

        let asset = load(text.as_bytes(), &files);

        assert!(!asset.is_placeholder());
        assert_eq!(asset.file, triangle());
        assert_eq!(asset.material(), 3);
        assert_eq!(asset.vertices().len(), 3);
        assert_eq!(asset.triangles(), &[0, 1, 2]);
    }

    #[test]
    fn a_mesh_with_an_index_out_of_range_becomes_the_placeholder_cube() {
        let files = Memory {
            files: BTreeMap::new(),
        };
        let mut broken = triangle();
        broken.triangles = vec![0, 1, 7];
        let text = ron::to_string(&broken).expect("the mesh is written");

        let asset = load(text.as_bytes(), &files);

        assert!(asset.is_placeholder());
        assert_eq!(asset.vertices().len(), 24);
    }

    #[test]
    fn a_mesh_of_an_unwhole_number_of_triangles_becomes_the_placeholder_cube() {
        let files = Memory {
            files: BTreeMap::new(),
        };
        let mut broken = triangle();
        broken.triangles = vec![0, 1];
        let text = ron::to_string(&broken).expect("the mesh is written");

        let asset = load(text.as_bytes(), &files);

        assert!(asset.is_placeholder());
    }

    #[test]
    fn a_file_that_is_not_a_mesh_is_refused() {
        let files = Memory {
            files: BTreeMap::new(),
        };
        let error = MeshLoader
            .load(
                b"(version: 1, name: \"nothing\")",
                Path::new("meshes/nothing.ron"),
                &files,
            )
            .expect_err("the file is not a mesh");
        assert!(error.to_string().contains("not of this kind"));
    }

    #[test]
    fn a_file_of_a_newer_version_is_refused() {
        let files = Memory {
            files: BTreeMap::new(),
        };
        let error = MeshLoader
            .load(
                b"(version: 2, vertices: [], triangles: [])",
                Path::new("meshes/new.ron"),
                &files,
            )
            .expect_err("the version is too new");
        assert!(matches!(error, AssetError::Version { found: 2, .. }));
    }

    #[test]
    fn a_file_may_leave_out_what_the_engine_has_a_default_for() {
        let files = Memory {
            files: BTreeMap::new(),
        };
        let text = b"(version: 1, vertices: [(position: (x: 0.0, y: 0.0, z: 0.0), normal: (x: 0.0, y: 0.0, z: 1.0), colour: (r: 255, g: 255, b: 255, a: 255))], triangles: [0, 0, 0])";

        let asset = load(text, &files);

        assert!(!asset.is_placeholder());
        assert_eq!(asset.material(), 0);
        assert_eq!(asset.file.name, "");
        assert_eq!(asset.vertices()[0].emissive, 0.0);
    }

    #[test]
    fn the_placeholder_cube_is_a_mesh_that_validates() {
        let cube = unit_cube();

        assert!(validate(&cube).is_ok());
        assert_eq!(cube.vertices.len(), 24);
        assert_eq!(cube.triangles.len(), 36);
        assert_eq!(cube.material, 0);
    }

    #[test]
    fn a_mesh_of_corners_that_are_not_numbers_does_not_validate() {
        let mut broken = triangle();
        broken.vertices[1].position.x = f32::NAN;

        let error = validate(&broken).expect_err("the corner is not a number");

        assert!(error.contains("the corner 1"));
    }

    #[test]
    fn an_empty_mesh_does_not_validate() {
        let error = validate(&MeshFile::default()).expect_err("there is nothing");

        assert!(error.contains("no vertices"));
    }

    #[test]
    fn the_default_file_is_of_the_current_version() {
        assert_eq!(MeshFile::default().version, MESH_FILE_VERSION);
    }
}
