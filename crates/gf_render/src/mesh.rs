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
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use gf_assets::{AssetError, AssetId, AssetLoader, FileSource, Versioned, read_versioned};
use gf_cellgrid::color::Rgba8;
use serde::{Deserialize, Serialize};
use wgpu::{Buffer, BufferUsages, Device, Queue};

use bytemuck::Zeroable;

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

/// A corner of a mesh, as the GPU holds it.
///
/// The layout is pinned by the tests (the way the instances of the scene
/// pass are): the vertex stage reads it, and the two sides have to agree.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct MeshVertexGpu {
    /// Where the corner is, in world units.
    pub position: [f32; 3],
    /// Which way the surface faces there, a unit vector.
    pub normal: [f32; 3],
    /// The colour of the corner, packed sRGB (red in the low byte).
    pub colour: u32,
    /// How much the corner glows, from zero to one.
    pub emissive: f32,
}

impl MeshVertexGpu {
    /// The corner as the GPU holds it.
    #[must_use]
    pub fn new(vertex: &MeshVertex) -> Self {
        Self {
            position: [vertex.position.x, vertex.position.y, vertex.position.z],
            normal: [vertex.normal.x, vertex.normal.y, vertex.normal.z],
            colour: vertex.colour.pack(),
            emissive: vertex.emissive,
        }
    }
}

/// The size of a corner of a mesh in the vertex buffer, in bytes.
pub const MESH_VERTEX_SIZE: u64 = 32;

/// Where one mesh is in the shared buffers of the meshes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MeshRange {
    /// The first index of the mesh in the index buffer.
    pub first_index: u32,
    /// How many indices the mesh has.
    pub index_count: u32,
    /// Half the length of the mesh along its body, in world units: the
    /// envelope of the wiggle, which is one at the tail and zero at the
    /// head. Zero means the mesh is a point, and the wiggle of it is
    /// nothing.
    pub body_half: f32,
}

/// The meshes the renderer knows, by the identity of their asset.
///
/// The store is what a game fills with the meshes it loaded, and what
/// [`MeshBuffers`] is built from. A model whose mesh is not in the buffers
/// is not drawn, with one warning for it, not one every frame (the
/// pattern of the tilesets and the sheets).
#[derive(Debug, Default)]
pub struct Meshes {
    by_id: BTreeMap<AssetId, MeshAsset>,
}

impl Meshes {
    /// A store with nothing in it.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Puts a mesh in the store.
    pub fn insert(&mut self, id: AssetId, mesh: MeshAsset) {
        self.by_id.insert(id, mesh);
    }

    /// The mesh of an identity.
    #[must_use]
    pub fn get(&self, id: AssetId) -> Option<&MeshAsset> {
        self.by_id.get(&id)
    }

    /// The meshes, in the order of their identities.
    pub fn iter(&self) -> impl Iterator<Item = (AssetId, &MeshAsset)> {
        self.by_id.iter().map(|(id, mesh)| (*id, mesh))
    }

    /// How many meshes there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.by_id.len()
    }

    /// Whether there are no meshes.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }
}

/// The meshes on the GPU: **one** vertex buffer and **one** index buffer
/// for all of them, and where each mesh is in them.
///
/// The meshes share the buffers the way the sheets share one texture: a
/// draw names a range of the one vertex buffer and a range of the one
/// index buffer, so a frame of models is a handful of draws and not a
/// bind group a model. The indices of a mesh are its own, from zero, and
/// the draw names the first corner of the mesh so that they land on the
/// right corners of the shared buffer.
pub struct MeshBuffers {
    vertices: Buffer,
    indices: Buffer,
    ranges: BTreeMap<AssetId, MeshRange>,
    warned: BTreeSet<AssetId>,
}

impl MeshBuffers {
    /// Builds the buffers of the meshes.
    ///
    /// A store with nothing in it still gets buffers, of one corner and
    /// one index: a buffer of no bytes is not a buffer.
    #[must_use]
    pub fn new(device: &Device, queue: &Queue, meshes: &Meshes) -> Self {
        let layout = build_layout(meshes);
        let corners = layout.corners;
        let triangles = layout.triangles;
        let ranges = layout.ranges;

        let vertices = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mesh vertices"),
            size: buffer_size(corners.len(), MESH_VERTEX_SIZE),
            usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&vertices, 0, bytemuck::cast_slice(&corners));

        let indices = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mesh indices"),
            size: buffer_size(triangles.len(), 4),
            usage: BufferUsages::INDEX | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&indices, 0, bytemuck::cast_slice(&triangles));

        Self {
            vertices,
            indices,
            ranges,
            warned: BTreeSet::new(),
        }
    }

    /// The vertex buffer of the meshes.
    #[must_use]
    pub const fn vertices(&self) -> &Buffer {
        &self.vertices
    }

    /// The index buffer of the meshes.
    #[must_use]
    pub const fn indices(&self) -> &Buffer {
        &self.indices
    }

    /// Where a mesh is in the buffers, when the store has it.
    #[must_use]
    pub fn range(&self, id: AssetId) -> Option<MeshRange> {
        self.ranges.get(&id).copied()
    }

    /// Where a mesh is in the buffers, and says once that it is not there.
    ///
    /// A model whose mesh is not loaded is not drawn: the store says so
    /// once, not every frame, the way the tilesets and the sheets do.
    pub fn range_or_warn(&mut self, id: AssetId) -> Option<MeshRange> {
        if let Some(range) = self.ranges.get(&id) {
            return Some(*range);
        }
        if self.warned.insert(id) {
            tracing::warn!(?id, "the mesh of a model is not loaded; it is not drawn");
        }
        None
    }

    /// How many meshes the buffers hold.
    #[must_use]
    pub fn len(&self) -> usize {
        self.ranges.len()
    }

    /// Whether the buffers hold no mesh.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.ranges.is_empty()
    }
}

/// Where every mesh of a store is in the shared buffers.
///
/// The layout is the part of [`MeshBuffers::new`] that is a pure function of
/// the store, and it is kept apart so that the tests can pin it without a
/// device: that the ranges are one after the other, and that the indices of a
/// mesh land on its own corners, is the whole reason the meshes can share one
/// pair of buffers.
#[derive(Clone, Debug, PartialEq)]
pub struct MeshLayout {
    /// The corners of every mesh, one after the other, in the order of the
    /// identities.
    pub corners: Vec<MeshVertexGpu>,
    /// The triangles of every mesh, each moved by the base corner of the
    /// mesh it belongs to.
    pub triangles: Vec<u32>,
    /// Where each mesh begins in the index buffer, by its identity.
    pub ranges: BTreeMap<AssetId, MeshRange>,
}

/// Lays the meshes of a store out into the shared buffers.
///
/// A store with nothing in it still gets one corner and one index: a buffer
/// of no bytes cannot be made, and the pass never draws the placeholder.
#[must_use]
pub fn build_layout(meshes: &Meshes) -> MeshLayout {
    let mut corners: Vec<MeshVertexGpu> = Vec::new();
    let mut triangles: Vec<u32> = Vec::new();
    let mut ranges = BTreeMap::new();
    for (id, mesh) in meshes.iter() {
        let first_index = u32::try_from(triangles.len()).unwrap_or(u32::MAX);
        let base_vertex = u32::try_from(corners.len()).unwrap_or(u32::MAX);
        for vertex in mesh.vertices() {
            corners.push(MeshVertexGpu::new(vertex));
        }
        // The indices of a mesh are its own, from zero, and the draw of it
        // has no base corner to name: the corners of the mesh are moved by
        // the place of the mesh in the shared buffer, so the indices land on
        // the right corners.
        for index in mesh.triangles() {
            triangles.push(index.saturating_add(base_vertex));
        }
        let index_count = u32::try_from(mesh.triangles().len()).unwrap_or(u32::MAX);
        ranges.insert(
            id,
            MeshRange {
                first_index,
                index_count,
                body_half: body_half(mesh),
            },
        );
    }

    // A buffer of no bytes cannot be made, so an empty store gets one
    // corner and one index that nothing draws.
    if corners.is_empty() {
        corners.push(MeshVertexGpu::zeroed());
    }
    if triangles.is_empty() {
        triangles.push(0);
    }

    MeshLayout {
        corners,
        triangles,
        ranges,
    }
}

/// Half the length of a mesh along its body, in world units.
///
/// The body of a model runs along its local x (the head at +x), and the
/// wiggle swings it along the local y with an envelope that is one at the
/// tail and zero at the head. The envelope is named in the length of the
/// model, so a fish of any size wiggles the same way.
fn body_half(mesh: &MeshAsset) -> f32 {
    mesh.vertices()
        .iter()
        .map(|vertex| vertex.position.x)
        .fold(0.0_f32, |half, x| half.max(x.abs()))
}

/// The bytes a buffer of `count` things of `stride` bytes needs, and not
/// less than one thing: a buffer of no bytes cannot be made.
fn buffer_size(count: usize, stride: u64) -> u64 {
    let count = u64::try_from(count).unwrap_or(u64::MAX);
    (count * stride).max(stride)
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

    #[test]
    fn the_corner_of_a_mesh_is_the_layout_the_gpu_reads() {
        // The layout is pinned the way the instances of the scene pass
        // are: the vertex stage reads the offsets, and the two sides have
        // to agree.
        assert_eq!(MESH_VERTEX_SIZE, 32);
        assert_eq!(
            std::mem::size_of::<MeshVertexGpu>(),
            usize::try_from(MESH_VERTEX_SIZE).unwrap_or(0)
        );
        assert_eq!(std::mem::offset_of!(MeshVertexGpu, position), 0);
        assert_eq!(std::mem::offset_of!(MeshVertexGpu, normal), 12);
        assert_eq!(std::mem::offset_of!(MeshVertexGpu, colour), 24);
        assert_eq!(std::mem::offset_of!(MeshVertexGpu, emissive), 28);
    }

    #[test]
    fn a_corner_of_a_mesh_packs_its_colour() {
        let corner = MeshVertexGpu::new(&MeshVertex {
            position: MeshVec3::new(1.0, 2.0, 3.0),
            normal: MeshVec3::new(0.0, 0.0, 1.0),
            colour: Rgba8::new(1, 2, 3, 4),
            emissive: 0.5,
        });

        assert_eq!(corner.position, [1.0, 2.0, 3.0]);
        assert_eq!(corner.colour, Rgba8::new(1, 2, 3, 4).pack());
        assert_eq!(corner.emissive, 0.5);
    }

    #[test]
    fn a_store_of_no_meshes_is_empty() {
        let meshes = Meshes::new();
        assert!(meshes.is_empty());
        assert_eq!(meshes.len(), 0);
    }

    #[test]
    fn the_ranges_of_the_meshes_are_one_after_the_other() {
        // The meshes share the buffers, so the range of a mesh is where it
        // starts in them, and the second mesh starts after the first. The
        // layout is a pure function of the store, so it is tested here and
        // not on a device.
        let one = triangle();
        let mut two = triangle();
        two.vertices.push(MeshVertex {
            position: MeshVec3::new(2.0, 0.0, 0.0),
            normal: MeshVec3::new(0.0, 0.0, 1.0),
            colour: Rgba8::WHITE,
            emissive: 0.0,
        });
        two.triangles = vec![0, 1, 3, 1, 2, 3];

        let first = gf_assets::AssetId::new();
        let second = gf_assets::AssetId::new();
        let mut meshes = Meshes::new();
        meshes.insert(
            first,
            MeshAsset {
                file: one,
                placeholder: false,
            },
        );
        meshes.insert(
            second,
            MeshAsset {
                file: two,
                placeholder: false,
            },
        );

        let layout = build_layout(&meshes);

        // Every mesh is in the layout, under its own identity.
        assert_eq!(layout.ranges.len(), 2);
        let range_of =
            |id: gf_assets::AssetId| *layout.ranges.get(&id).expect("the mesh is laid out");
        let mesh_of = |id: gf_assets::AssetId| meshes.get(id).expect("the mesh is there");

        // The corners are the corners of the two meshes, one after the
        // other: three of the one, then four of the other. The indices are
        // the triangles of the two, each moved by the base corner of its
        // mesh.
        assert_eq!(layout.corners.len(), 7);
        assert_eq!(layout.triangles.len(), 9);

        // The meshes are laid out in the order of their identities, so the
        // second one starts where the first ends, whatever that order is.
        let order = {
            let mut order = [first, second];
            order.sort();
            order
        };
        let (earlier, later) = (range_of(order[0]), range_of(order[1]));
        assert_eq!(earlier.first_index, 0);
        assert_eq!(later.first_index, earlier.first_index + earlier.index_count);
        assert_eq!(
            earlier.index_count + later.index_count,
            u32::try_from(layout.triangles.len()).expect("the triangles fit")
        );

        // The indices of a mesh are its own, from zero, moved by where its
        // corners stand in the shared buffer.
        let corners_before = |id: gf_assets::AssetId| {
            order
                .iter()
                .take_while(|other| **other != id)
                .map(|other| mesh_of(*other).vertices().len())
                .sum::<usize>()
        };
        for id in [first, second] {
            let range = range_of(id);
            let from = usize::try_from(range.first_index).expect("the index fits");
            let count = usize::try_from(range.index_count).expect("the count fits");
            let file = &mesh_of(id).file;
            let base = corners_before(id);
            let moved = &layout.triangles[from..from + count];
            for (offset, index) in moved.iter().enumerate() {
                let corner = usize::try_from(*index).expect("the corner fits");
                let file_index =
                    usize::try_from(file.triangles[offset]).expect("the file index fits");
                assert_eq!(
                    corner,
                    base + file_index,
                    "the corner {offset} of {id:?} lands on its own corner"
                );
                assert_eq!(
                    layout.corners[corner].position,
                    [
                        file.vertices[file_index].position.x,
                        file.vertices[file_index].position.y,
                        file.vertices[file_index].position.z,
                    ]
                );
            }
        }
    }

    #[test]
    fn the_body_of_a_mesh_is_half_its_length_along_the_body() {
        // The body runs along the local x, the head at +x, and the wiggle
        // is named in the length of the model, so a fish of any size
        // wiggles the same way.
        let mut fish = triangle();
        fish.vertices[0].position = MeshVec3::new(0.5, 0.0, 0.0);
        fish.vertices[1].position = MeshVec3::new(-0.5, 0.0, 0.0);
        fish.vertices[2].position = MeshVec3::new(0.25, 0.0, 0.0);

        assert_eq!(
            body_half(&MeshAsset {
                file: fish,
                placeholder: false
            }),
            0.5
        );
    }

    #[test]
    fn a_range_names_where_a_mesh_is_in_the_buffers() {
        let range = MeshRange {
            first_index: 3,
            index_count: 6,
            body_half: 0.5,
        };

        assert_eq!(range.first_index, 3);
        assert_eq!(range.index_count, 6);
        assert_eq!(range.body_half, 0.5);
    }
}
