// Post-final composite: world_color + glow + optional vignette/depth-fog + optional CRT.

struct PostFinalUniforms {
    glow_strength: f32,
    vignette_strength: f32,
    depth_fog_strength: f32,
    crt_enabled: u32,
    time: f32,
    effects_intensity: f32,
    resolution_px: vec2<f32>,
};

@group(0) @binding(0) var<uniform> P: PostFinalUniforms;
@group(0) @binding(1) var world_color: texture_2d<f32>;
@group(0) @binding(2) var glow_tex: texture_2d<f32>;
@group(0) @binding(3) var depth_tex: texture_2d<f32>;
@group(0) @binding(4) var linear_samp: sampler;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VsOut {
    let x = f32((vid << 1u) & 2u) * 2.0 - 1.0;
    let y = f32(vid & 2u) * 2.0 - 1.0;
    var out: VsOut;
    out.pos = vec4<f32>(x, -y, 0.0, 1.0);
    out.uv = vec2<f32>((x + 1.0) * 0.5, (y + 1.0) * 0.5);
    return out;
}

fn crt_curve(uv: vec2<f32>) -> vec2<f32> {
    let c = uv * 2.0 - 1.0;
    let r2 = dot(c, c);
    return (c * (1.0 + 0.04 * r2)) * 0.5 + 0.5;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    var uv = in.uv;
    if (P.crt_enabled != 0u) {
        uv = crt_curve(uv);
        if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0) {
            return vec4<f32>(0.0, 0.0, 0.0, 1.0);
        }
    }

    var world_rgb: vec3<f32>;
    if (P.crt_enabled != 0u) {
        let ca = 0.0015 * P.effects_intensity;
        let r = textureSampleLevel(world_color, linear_samp, uv + vec2<f32>(ca, 0.0), 0.0).r;
        let g = textureSampleLevel(world_color, linear_samp, uv, 0.0).g;
        let b = textureSampleLevel(world_color, linear_samp, uv - vec2<f32>(ca, 0.0), 0.0).b;
        world_rgb = vec3<f32>(r, g, b);
    } else {
        world_rgb = textureSampleLevel(world_color, linear_samp, uv, 0.0).rgb;
    }

    let glow_rgb = textureSampleLevel(glow_tex, linear_samp, uv, 0.0).rgb;
    var hdr = world_rgb + glow_rgb * P.glow_strength;

    if (P.depth_fog_strength > 0.0001) {
        let dim = textureDimensions(depth_tex);
        let d_coord = min(
            vec2<i32>(uv * vec2<f32>(dim)),
            vec2<i32>(dim) - vec2<i32>(1, 1),
        );
        let depth = textureLoad(depth_tex, d_coord, 0).r;
        let fog = clamp(depth * 0.02 * P.depth_fog_strength, 0.0, 0.65);
        hdr = mix(hdr, vec3<f32>(0.02, 0.03, 0.06), fog);
    }

    if (P.vignette_strength > 0.0001) {
        let d = distance(uv, vec2<f32>(0.5, 0.5));
        let vig = clamp(1.0 - d * d * P.vignette_strength * 1.4, 0.0, 1.0);
        hdr *= vig;
    }

    if (P.crt_enabled != 0u) {
        let scan = 0.88 + 0.12 * sin(uv.y * P.resolution_px.y * 3.14159265);
        hdr *= scan;
    }

    // Identity for [0, 1], smooth soft-knee compression for HDR > 1.0.
    let over = max(hdr - vec3<f32>(1.0), vec3<f32>(0.0));
    let mapped = hdr - over + over / (vec3<f32>(1.0) + over);
    return vec4<f32>(clamp(mapped, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
