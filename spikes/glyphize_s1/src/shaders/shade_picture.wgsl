// The picture of the world, before the glyphize has had its say in it.
//
// The banding of a normal is in the light of the world and nowhere
// else: the cells are twelve by twenty-four pixels, and they do not
// show it. So the spike can look at the world itself.

@group(0) @binding(0) var lit: texture_2d<f32>;

@vertex
fn vs_picture(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    // One oversized triangle: three vertices cover the picture.
    let x = f32(i32(index) / 2) * 4.0 - 1.0;
    let y = f32(i32(index) & 1) * 4.0 - 1.0;
    return vec4<f32>(x, y, 0.0, 1.0);
}

@fragment
fn fs_picture(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let texel = vec2<i32>(frag.xy);
    // The target is sRGB, so the value is encoded on its way out.
    return vec4<f32>(textureLoad(lit, texel, 0).rgb, 1.0);
}
