// The scene of the spike: a small 2.5D world, written out by hand.
//
// The world is in design units: the picture is 2560 by 1440 of them, and
// the camera pans over it. The scene is rendered into the five G-buffer
// targets of architecture.md 8.3, so that the glyphize pass has the same
// inputs it will have in the engine.

struct Camera {
    // Where the camera looks, in design units.
    offset: vec2<f32>,
    // The size of the picture, in pixels.
    size: vec2<f32>,
    // The time, for the water.
    time: f32,
    _padding: f32,
};

@group(0) @binding(0) var<uniform> cam: Camera;

// The materials of the scene. The numbers are the material ids of the
// G-buffer, and they are the keys of the material table of the glyphize.
const SKY: u32 = 0u;
const GRASS: u32 = 1u;
const STONE: u32 = 2u;
const WATER: u32 = 3u;
const WALL: u32 = 4u;
const LIGHT: u32 = 5u;

// The surface at a point of the world.
struct Surface {
    @location(0) albedo: vec4<f32>,
    @location(1) normal: vec4<f32>,
    @location(2) depth: vec4<f32>,
    @location(3) material: vec4<u32>,
    @location(4) emissive: vec4<f32>,
};

// Where the ground meets the sky, in design units from the top.
const HORIZON: f32 = 560.0;

// The height of the design picture.
const DESIGN_HEIGHT: f32 = 1440.0;

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    // One oversized triangle: three vertices cover the picture.
    let x = f32(i32(index) / 2) * 4.0 - 1.0;
    let y = f32(i32(index) & 1) * 4.0 - 1.0;
    return vec4<f32>(x, y, 0.0, 1.0);
}

@fragment
fn fs_main(@builtin(position) frag: vec4<f32>) -> Surface {
    // The scene is written for a picture 1440 units tall; a picture of
    // another size scales it.
    let scale = cam.size.y / DESIGN_HEIGHT;
    let world = (frag.xy - cam.size * 0.5) / scale + cam.offset;
    return scene(world);
}

// How much of an ellipse a point is inside: one in the middle, zero
// outside, and a soft edge in between.
fn inside(p: vec2<f32>, centre: vec2<f32>, radii: vec2<f32>) -> f32 {
    let d = (p - centre) / radii;
    return 1.0 - smoothstep(0.92, 1.0, length(d));
}

// How far away a row of the ground is: one at the bottom of the picture,
// ten at the horizon.
fn ground_depth(y: f32) -> f32 {
    let row = clamp((DESIGN_HEIGHT - y) / (DESIGN_HEIGHT - HORIZON), 0.0, 1.0);
    return 1.0 + 9.0 * row * row;
}

// The surface of the world at a point.
fn scene(p: vec2<f32>) -> Surface {
    var out: Surface;
    out.albedo = vec4<f32>(0.0);
    out.normal = vec4<f32>(0.0, 0.0, 1.0, 0.0);
    out.depth = vec4<f32>(10.0, 0.0, 0.0, 0.0);
    out.material = vec4<u32>(SKY, 0u, 0u, 0u);
    out.emissive = vec4<f32>(0.0);

    if (p.y < HORIZON) {
        // The sky, with a little more light near the horizon.
        let t = clamp(p.y / HORIZON, 0.0, 1.0);
        out.albedo = vec4<f32>(0.26 + 0.26 * t, 0.34 + 0.28 * t, 0.46 + 0.24 * t, 1.0);
        out.depth = vec4<f32>(10.0, 0.0, 0.0, 0.0);
        out.material = vec4<u32>(SKY, 0u, 0u, 0u);
        out.normal = vec4<f32>(0.0, 0.0, 1.0, 0.0);
    } else {
        // The ground: grass, in tiles, going pale towards the horizon.
        let row = (DESIGN_HEIGHT - p.y) / (DESIGN_HEIGHT - HORIZON);
        let world_z = 1.0 / (row + 0.12);
        let tile = floor(vec2<f32>(p.x, world_z * 260.0) / 96.0);
        let checker = select(0.0, 1.0, (i32(tile.x) + i32(tile.y)) % 2 == 0);
        let mist = clamp(row * 0.85, 0.0, 1.0);
        let grass = mix(
            vec3<f32>(0.11, 0.22, 0.10) + vec3<f32>(0.03) * checker,
            vec3<f32>(0.34, 0.40, 0.38),
            mist,
        );
        out.albedo = vec4<f32>(grass, 1.0);
        out.depth = vec4<f32>(ground_depth(p.y), 0.0, 0.0, 0.0);
        out.material = vec4<u32>(GRASS, 0u, 0u, 0u);
        out.normal = vec4<f32>(0.0, 1.0, 0.0, 0.0);
    }

    // The water: a pool on the ground, with a ripple on it.
    let water = inside(p, vec2<f32>(700.0, 1150.0), vec2<f32>(400.0, 115.0));
    if (water > 0.5) {
        let ripple = 0.5 + 0.5 * sin(p.x * 0.045 + cam.time * 2.0);
        out.albedo = mix(
            out.albedo,
            vec4<f32>(0.08, 0.22, 0.32 + 0.08 * ripple, 1.0),
            water,
        );
        out.depth = vec4<f32>(ground_depth(1150.0), 0.0, 0.0, 0.0);
        out.material = vec4<u32>(WATER, 0u, 0u, 0u);
        out.normal = vec4<f32>(0.0, 1.0, 0.0, 0.0);
    }

    // A stone: round, so that it has a shape of its own inside a cell.
    let stone = inside(p, vec2<f32>(1520.0, 1080.0), vec2<f32>(210.0, 150.0));
    if (stone > 0.5) {
        let d = (p - vec2<f32>(1520.0, 1080.0)) / vec2<f32>(210.0, 150.0);
        let n = normalize(vec3<f32>(d.x, -d.y, sqrt(max(0.0, 1.0 - dot(d, d)))));
        out.normal = vec4<f32>(n, 0.0);
        let light = clamp(dot(n, normalize(vec3<f32>(-0.4, 0.7, 0.6))), 0.0, 1.0);
        let colour = vec3<f32>(0.34, 0.33, 0.31) * (0.30 + 0.80 * light);
        out.albedo = mix(out.albedo, vec4<f32>(colour, 1.0), stone);
        out.depth = vec4<f32>(ground_depth(1080.0), 0.0, 0.0, 0.0);
        out.material = vec4<u32>(STONE, 0u, 0u, 0u);
    }

    // A wall with lit windows: the architecture of the reference.
    if (p.x > 250.0 && p.x < 820.0 && p.y > 400.0 && p.y < 1000.0) {
        out.albedo = vec4<f32>(0.20, 0.18, 0.17, 1.0);
        out.depth = vec4<f32>(ground_depth(1000.0), 0.0, 0.0, 0.0);
        out.material = vec4<u32>(WALL, 0u, 0u, 0u);
        out.normal = vec4<f32>(0.0, 0.0, 1.0, 0.0);

        // The windows of the wall.
        let cell = floor((p - vec2<f32>(250.0, 400.0)) / vec2<f32>(95.0, 78.0));
        let local = (p - vec2<f32>(250.0, 400.0)) - cell * vec2<f32>(95.0, 78.0);
        if (local.x > 24.0 && local.x < 70.0 && local.y > 18.0 && local.y < 52.0) {
            out.albedo = vec4<f32>(0.95, 0.78, 0.46, 1.0);
            out.emissive = vec4<f32>(0.95, 0.76, 0.42, 1.0);
            out.material = vec4<u32>(LIGHT, 0u, 0u, 0u);
        }
    }

    return out;
}
