// Draws one picture of a shared screen in a call: the brightness and colour
// planes of a video frame, turned into pixels and clipped to a rounded card.

struct Uniforms {
    // xy: size of the drawn card in pixels, z: corner radius in pixels
    size: vec4<f32>,
}

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    // Where in the card this pixel sits, from 0 to 1
    @location(0) uv: vec2<f32>,
}

@group(0) @binding(0)
var luma: texture_2d<f32>;

@group(0) @binding(1)
var chroma: texture_2d<f32>;

@group(0) @binding(2)
var s: sampler;

@group(0) @binding(3)
var<uniform> uniforms: Uniforms;

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> VertexOutput {
    // One quad covering the card, as two triangles. The top of the card is
    // also the top of the picture, so the first row is not mirrored.
    var corners = array<vec4<f32>, 6>(
        vec4<f32>(-1.0, -1.0, 0.0, 1.0),
        vec4<f32>(1.0, -1.0, 1.0, 1.0),
        vec4<f32>(-1.0, 1.0, 0.0, 0.0),
        vec4<f32>(1.0, -1.0, 1.0, 1.0),
        vec4<f32>(1.0, 1.0, 1.0, 0.0),
        vec4<f32>(-1.0, 1.0, 0.0, 0.0),
    );

    var out: VertexOutput;
    out.uv = corners[index].zw;
    out.position = vec4<f32>(corners[index].xy, 0.0, 1.0);
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let card = uniforms.size.xy;
    let pixel = in.uv * card;

    // Keep the picture's shape: fit it into the card and leave the rest to
    // whatever the card was drawn on
    let picture = vec2<f32>(textureDimensions(luma));
    let fit = min(card.x / picture.x, card.y / picture.y);
    let drawn = picture * fit;
    let corner = (card - drawn) / 2.0;

    let radius = min(uniforms.size.z, min(drawn.x, drawn.y) / 2.0);
    let from_center = abs(pixel - card / 2.0);
    let rounded = from_center - (drawn / 2.0 - vec2<f32>(radius));
    let outside = length(max(rounded, vec2<f32>(0.0))) + min(max(rounded.x, rounded.y), 0.0);
    // One pixel of fade at the edge, so the corners are not jagged
    let alpha = 1.0 - smoothstep(0.0, 1.0, outside - radius);

    let uv = (pixel - corner) / drawn;
    let y = (textureSample(luma, s, uv).r - 0.0625) / 0.8588;
    let cb = (textureSample(chroma, s, uv).r - 0.5) / 0.8784;
    let cr = (textureSample(chroma, s, uv).g - 0.5) / 0.8784;

    // The colour maths every hd video call uses, so shades come out the way
    // they were sent
    let yuv2rgb = mat3x3<f32>(
        1.0, 0.0, 1.5748,
        1.0, -0.1873, -0.4681,
        1.0, 1.8556, 0.0,
    );

    let rgb = clamp(vec3<f32>(y, cb, cr) * yuv2rgb, vec3<f32>(0.0), vec3<f32>(1.0));

    return vec4<f32>(rgb * alpha, alpha);
}
