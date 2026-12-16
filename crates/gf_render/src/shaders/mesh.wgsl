// The mesh pass: the fixed-angle models of the world drawn into the
// G-buffer, with depth testing against the tiles and the painted layers
// (ADR 0009, docs/architecture.md 7.3, 8.3).
//
// A model is a triangle soup in the space of the world. The vertex stage
// puts every corner where the tiles and the sprites would put it — the
// projection of `Projection25`, the same map `scene.wgsl` uses — so a
// model lines up with the world, and it writes the sort key of the corner
// as the depth the G-buffer holds (`dy·depth_a + dz·depth_b`, larger is
// farther) and the same key over the far plane as the clip z, which is
// what the depth-seed of the G-buffer's depth writes too.
//
// The way a model faces is the yaw of its entity and then its own pitch.
// The body of a model runs along its local x, the head at +x, and the
// wiggle swings it along the local y: the wave travels from the head to
// the tail and the amplitude grows toward the tail, the way the mockup
// (`docs/fisch_ascii_preview.html`) poses its fish. A rigid model has a
// wiggle of zero and does not move.
//
// The instance data is a vertex buffer of its own, one instance a draw,
// so the draw names where the instance is and no two draws have to agree
// about an index.

struct Frame {
    // How many pixels the picture is, wide and tall.
    size: vec2<f32>,
    // Where the camera is, in the units of the world.
    camera: vec2<f32>,
    // How many pixels a unit of the world is, with the zoom of the camera.
    scale: f32,
    // How much a step forward is on the screen, and how much a step up.
    k_depth: f32,
    k_height: f32,
    // How much a step forward counts in the sort key, and a step up.
    depth_a: f32,
    depth_b: f32,
    // How high the camera is.
    camera_height: f32,
    // The far plane of the hardware depth, in the units of the sort key:
    // a pixel of the depth is the key over this.
    far: f32,
    // How long the world has been drawn, in seconds. The wiggle is a
    // cosmetic thing: it does not have to be the same on every machine.
    time: f32,
    padding: vec4<f32>,
};

@group(0) @binding(0) var<uniform> frame: Frame;

struct Varying {
    @builtin(position) position: vec4<f32>,
    // The sort key of the corner: the depth the G-buffer holds.
    @location(0) key: f32,
    // Which way the surface faces there.
    @location(1) normal: vec3<f32>,
    // The colour of the corner, in linear light, with the tint of the
    // model in it.
    @location(2) colour: vec4<f32>,
    // How much the corner glows, with the scale of the model in it.
    @location(3) emissive: f32,
    // Which material the model is.
    @location(4) @interpolate(flat) material: u32,
};

/// A packed colour, as the engine stores it: sRGB in four bytes, red in
/// the low byte. The same unpack the scene pass does.
fn unpack_rgba8(colour: u32) -> vec4<f32> {
    return vec4<f32>(
        f32((colour >>  0u) & 255u),
        f32((colour >>  8u) & 255u),
        f32((colour >> 16u) & 255u),
        f32((colour >> 24u) & 255u)) / 255.0;
}

/// An sRGB colour as linear light.
///
/// The transfer function is the one of `gf_core::dmath`, so that the
/// shader and the reference agree (docs/architecture.md 8.9).
fn srgb_to_linear(value: vec3<f32>) -> vec3<f32> {
    let low = value / 12.92;
    let high = pow((value + 0.055) / 1.055, vec3<f32>(2.4));
    return select(low, high, value > vec3<f32>(0.04045));
}

@vertex
fn vs_main(
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) colour: u32,
    @location(3) emissive: f32,
    @location(4) place: vec2<f32>,
    @location(5) height: f32,
    @location(6) yaw: f32,
    @location(7) pitch: f32,
    @location(8) tint: u32,
    @location(9) emissive_scale: f32,
    @location(10) material: u32,
    @location(11) wiggle: f32,
    @location(12) body_half: f32,
) -> Varying {
    // The wiggle: the wave travels from the head to the tail, and the
    // amplitude grows toward the tail. `body_half` is half the length of
    // the model along its body, so the envelope is one at the tail and
    // zero at the head whatever the model is. A rigid model has a wiggle
    // of zero.
    let tail = clamp((body_half - position.x) / (2.0 * max(body_half, 0.0001)), 0.0, 1.0);
    let swing = wiggle * tail * tail * sin(frame.time * 7.0 - tail * 6.0);
    let bent = vec3<f32>(position.x, position.y + swing, position.z);

    // Which way the model faces: the pitch of the model in its own x-z
    // plane first, then the yaw of the entity around the up axis.
    let cp = cos(pitch);
    let sp = sin(pitch);
    let tipped = vec3<f32>(cp * bent.x - sp * bent.z, bent.y, sp * bent.x + cp * bent.z);
    let tipped_normal = vec3<f32>(
        cp * normal.x - sp * normal.z,
        normal.y,
        sp * normal.x + cp * normal.z,
    );
    let cy = cos(yaw);
    let sy = sin(yaw);
    let turned = vec3<f32>(cy * tipped.x - sy * tipped.y, sy * tipped.x + cy * tipped.y, tipped.z);
    let turned_normal = vec3<f32>(
        cy * tipped_normal.x - sy * tipped_normal.y,
        sy * tipped_normal.x + cy * tipped_normal.y,
        tipped_normal.z,
    );

    // The place of the corner in the world, and from the camera.
    let world = vec3<f32>(place.x, place.y, height) + turned;
    let relative = world - vec3<f32>(frame.camera.x, frame.camera.y, frame.camera_height);

    // The projection, the map the tiles and the sprites use: a step to
    // the right is `scale` pixels, a step forward is `k_depth` of that up
    // the screen, a step up is `k_height` of it, and the sort key of a
    // corner is the forward and the up weighted the way the depth says.
    let screen_x = relative.x * frame.scale;
    let screen_y = -(relative.y * frame.k_depth + relative.z * frame.k_height) * frame.scale;
    let key = relative.y * frame.depth_a + relative.z * frame.depth_b;

    let colour_srgb = unpack_rgba8(colour);
    let tint_srgb = unpack_rgba8(tint);

    var out: Varying;
    // The picture in pixels: the camera's own ground point is its bottom
    // left corner, so a projection x is so many pixels from the left, and
    // a projection y, which is negative going up, is so many pixels above
    // the bottom. The driver wants the corners of the window at the
    // corners of the clip box.
    out.position = vec4<f32>(
        screen_x / frame.size.x * 2.0 - 1.0,
        -screen_y / frame.size.y * 2.0 - 1.0,
        clamp(key / frame.far, 0.0, 1.0),
        1.0,
    );
    out.key = key;
    out.normal = turned_normal;
    out.colour = vec4<f32>(
        srgb_to_linear(colour_srgb.rgb) * srgb_to_linear(tint_srgb.rgb),
        colour_srgb.a * tint_srgb.a,
    );
    out.emissive = emissive * emissive_scale;
    out.material = material;
    return out;
}

struct FragmentOut {
    @location(0) albedo: vec4<f32>,
    @location(1) normal: vec4<f32>,
    @location(2) depth: f32,
    @location(3) material: u32,
    @location(4) emissive: vec4<f32>,
    // How much of the light reaches the pixel: a model says nothing
    // about its own shadow, so it is fully lit (ADR 0009, the shadows of
    // the plan are none for F1 to F6).
    @location(5) shadow: f32,
};

@fragment
fn fs_main(surface: Varying) -> FragmentOut {
    var out: FragmentOut;
    out.albedo = vec4<f32>(surface.colour.rgb, 1.0);
    // The way the surface faces is stored the way the G-buffer holds it:
    // the three numbers carried from minus one to one into zero to one.
    let faced = normalize(surface.normal);
    out.normal = vec4<f32>((faced + vec3<f32>(1.0)) * 0.5, 1.0);
    // The depth the G-buffer holds is the sort key of the corner, in the
    // units of the world: the hardware depth of the pixel is the same key
    // over the far plane, which is what the vertex stage wrote to the
    // clip z.
    out.depth = surface.key;
    out.material = surface.material;
    // The glow of a corner is its colour, as bright as the corner says
    // and the model scales it.
    out.emissive = vec4<f32>(surface.emissive * surface.colour.rgb, 1.0);
    out.shadow = 1.0;
    return out;
}
