// Paints a blurred copy of what was drawn underneath, so a widget can sit on a
// blurred version of whatever is behind it.

struct Uniforms {
    // Where the area sits in the window, in pixels. xy is the origin, zw the size
    rect: vec4<f32>,
    // Corner radii in pixels: top_left, top_right, bottom_right, bottom_left
    corner_radii: vec4<f32>,
}

@group(0) @binding(0)
var<uniform> u: Uniforms;

@group(0) @binding(1)
var backdrop: texture_2d<f32>;

@group(0) @binding(2)
var s: sampler;

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32) -> @builtin(position) vec4<f32> {
    // One triangle big enough to cover the whole window. The scissor rectangle
    // of the draw decides which part of it ends up on screen.
    let x = f32(i32(vertex_index) / 2) * 4.0 - 1.0;
    let y = f32(i32(vertex_index) % 2) * 4.0 - 1.0;

    return vec4<f32>(x, y, 0.0, 1.0);
}

// Distance to a box with a radius per corner, negative inside it.
// corner_radii is (top_left, top_right, bottom_right, bottom_left); `point`
// is relative to the box's center, with y growing downward.
fn rounded_box_sdf(point: vec2<f32>, half_size: vec2<f32>, corner_radii: vec4<f32>) -> f32 {
    let left = vec2<f32>(corner_radii.x, corner_radii.w);
    let right = vec2<f32>(corner_radii.y, corner_radii.z);
    let side = select(right, left, point.x < 0.0);
    let radius = select(side.y, side.x, point.y < 0.0);

    let q = abs(point) - half_size + vec2<f32>(radius, radius);
    return length(max(q, vec2<f32>(0.0, 0.0))) + min(max(q.x, q.y), 0.0) - radius;
}

@fragment
fn fs_main(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let half_size = u.rect.zw * 0.5;
    let local = position.xy - u.rect.xy - half_size;
    let dist = rounded_box_sdf(local, half_size, u.corner_radii);

    // Fades over one pixel so the rounded edge does not look jagged
    let aa = max(fwidth(dist) * 0.5, 0.0001);
    let shape_alpha = 1.0 - smoothstep(-aa, aa, dist);

    if shape_alpha <= 0.0 {
        discard;
    }

    let uv = (position.xy - u.rect.xy) / u.rect.zw;
    let color = textureSampleLevel(backdrop, s, uv, 0.0);

    return vec4<f32>(color.rgb * shape_alpha, color.a * shape_alpha);
}
