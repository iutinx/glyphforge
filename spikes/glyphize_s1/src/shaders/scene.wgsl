// The scene of the spike: a small 2.5D world, written out by hand.
//
// The world is in design units: the picture is 2560 by 1440 of them, and
// the camera pans over it. The scene is rendered into the five G-buffer
// targets of architecture.md 8.3, so that the glyphize pass has the same
// inputs it will have in the engine.
//
// Nothing here is lit: the scene writes what the world is made of, and
// the shade pass turns that into light. That is the way the engine will
// do it, and it is the only way to see what the packing of a normal
// costs (architecture.md 8.3).

struct Camera {
    // Where the camera looks, in design units.
    offset: vec2<f32>,
    // The size of the picture, in pixels.
    size: vec2<f32>,
    // The time, for the water.
    time: f32,
    // How many bits the normal is written with.
    normal_bits: u32,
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

// The surface of the world at a point, before it is packed into the
// G-buffer.
struct World {
    // The colour of it, without any light on it.
    albedo: vec3<f32>,
    // The direction it faces.
    normal: vec3<f32>,
    // How far away it is.
    depth: f32,
    // What it is made of.
    material: u32,
    // What glows.
    emissive: vec3<f32>,
};

// The G-buffer, with the normal as three numbers.
struct Surface {
    @location(0) albedo: vec4<f32>,
    @location(1) normal: vec4<f32>,
    @location(2) depth: vec4<f32>,
    @location(3) material: vec4<u32>,
    @location(4) emissive: vec4<f32>,
};

// The G-buffer, with the normal packed into two numbers.
struct PackedSurface {
    @location(0) albedo: vec4<f32>,
    @location(1) normal: vec2<f32>,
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

// The world, as the G-buffer holds it with a normal of three numbers.
@fragment
fn fs_main(@builtin(position) frag: vec4<f32>) -> Surface {
    let world = scene(world_at(frag.xy));
    var out: Surface;
    out.albedo = vec4<f32>(world.albedo, 1.0);
    out.normal = vec4<f32>(quantise(world.normal * 0.5 + 0.5), 0.0);
    out.depth = vec4<f32>(world.depth, 0.0, 0.0, 0.0);
    out.material = vec4<u32>(world.material, 0u, 0u, 0u);
    out.emissive = vec4<f32>(world.emissive, 1.0);
    return out;
}

// The world, as the G-buffer holds it with a normal of two numbers.
@fragment
fn fs_main_packed(@builtin(position) frag: vec4<f32>) -> PackedSurface {
    let world = scene(world_at(frag.xy));
    var out: PackedSurface;
    out.albedo = vec4<f32>(world.albedo, 1.0);
    out.normal = encode_octahedral(world.normal);
    out.depth = vec4<f32>(world.depth, 0.0, 0.0, 0.0);
    out.material = vec4<u32>(world.material, 0u, 0u, 0u);
    out.emissive = vec4<f32>(world.emissive, 1.0);
    return out;
}

// The normal, with as many bits as the camera asks for.
//
// The camera asks for fewer bits than the format holds when the probe
// wants to know whether the banding is there at all.
fn quantise(value: vec3<f32>) -> vec3<f32> {
    let levels = f32((1u << cam.normal_bits) - 1u);
    return floor(value * levels + 0.5) / levels;
}

// The point of the world a pixel shows.
fn world_at(pixel: vec2<f32>) -> vec2<f32> {
    // The scene is written for a picture 1440 units tall; a picture of
    // another size scales it.
    let scale = cam.size.y / DESIGN_HEIGHT;
    return (pixel - cam.size * 0.5) / scale + cam.offset;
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

// A normal, packed into two numbers (architecture.md 8.3).
//
// The unit cube is folded onto the square: the lower half of it is
// turned over the upper half, and the two numbers are where the normal
// lands.
fn encode_octahedral(n: vec3<f32>) -> vec2<f32> {
    let p = n.xy / (abs(n.x) + abs(n.y) + abs(n.z));
    var r = p;
    if (n.z < 0.0) {
        r = (1.0 - abs(vec2<f32>(p.y, p.x))) * vec2<f32>(sign(p.x), sign(p.y));
    }
    return r * 0.5 + 0.5;
}

// The surface of the world at a point.
fn scene(p: vec2<f32>) -> World {
    var out: World;
    out.albedo = vec3<f32>(0.0);
    out.normal = vec3<f32>(0.0, 0.0, 1.0);
    out.depth = 10.0;
    out.material = SKY;
    out.emissive = vec3<f32>(0.0);

    if (p.y < HORIZON) {
        // The sky, with a little more light near the horizon. The sky is
        // its own light: nothing lights the sky.
        let t = clamp(p.y / HORIZON, 0.0, 1.0);
        let colour = vec3<f32>(0.26 + 0.26 * t, 0.34 + 0.28 * t, 0.46 + 0.24 * t);
        out.albedo = colour * 0.30;
        out.emissive = colour * 0.75;
        out.depth = 10.0;
        out.material = SKY;
        out.normal = vec3<f32>(0.0, 0.0, 1.0);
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
        out.albedo = grass;
        out.depth = ground_depth(p.y);
        out.material = GRASS;
        out.normal = vec3<f32>(0.0, 1.0, 0.0);
    }

    // The water: a pool on the ground, with a ripple on it.
    let water = inside(p, vec2<f32>(700.0, 1150.0), vec2<f32>(400.0, 115.0));
    if (water > 0.5) {
        let ripple = 0.5 + 0.5 * sin(p.x * 0.045 + cam.time * 2.0);
        out.albedo = mix(
            out.albedo,
            vec3<f32>(0.08, 0.22, 0.32 + 0.08 * ripple),
            water,
        );
        out.depth = ground_depth(1150.0);
        out.material = WATER;
        out.normal = vec3<f32>(0.0, 1.0, 0.0);
    }

    // A stone: round, so that it has a shape of its own inside a cell.
    let stone = inside(p, vec2<f32>(1520.0, 1080.0), vec2<f32>(210.0, 150.0));
    if (stone > 0.5) {
        let d = (p - vec2<f32>(1520.0, 1080.0)) / vec2<f32>(210.0, 150.0);
        let n = normalize(vec3<f32>(d.x, -d.y, sqrt(max(0.0, 1.0 - dot(d, d)))));
        out.normal = n;
        out.albedo = mix(out.albedo, vec3<f32>(0.34, 0.33, 0.31), stone);
        out.depth = ground_depth(1080.0);
        out.material = STONE;
    }

    // A wall with lit windows: the architecture of the reference.
    if (p.x > 250.0 && p.x < 820.0 && p.y > 400.0 && p.y < 1000.0) {
        out.albedo = vec3<f32>(0.20, 0.18, 0.17);
        // The wall stands in front of the sky, and nothing of the sky
        // glows through it.
        out.emissive = vec3<f32>(0.0);
        out.depth = ground_depth(1000.0);
        out.material = WALL;
        out.normal = vec3<f32>(0.0, 0.0, 1.0);

        // The windows of the wall.
        let cell = floor((p - vec2<f32>(250.0, 400.0)) / vec2<f32>(95.0, 78.0));
        let local = (p - vec2<f32>(250.0, 400.0)) - cell * vec2<f32>(95.0, 78.0);
        if (local.x > 24.0 && local.x < 70.0 && local.y > 18.0 && local.y < 52.0) {
            out.albedo = vec3<f32>(0.95, 0.78, 0.46);
            out.emissive = vec3<f32>(0.95, 0.76, 0.42);
            out.material = LIGHT;
        }
    }

    return out;
}
