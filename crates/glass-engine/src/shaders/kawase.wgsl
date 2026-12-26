// Dual Kawase Blur (Fast GPU Blur Pass)

struct VertexOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_fullscreen(@builtin(vertex_index) vid: u32) -> VertexOut {
    // Fullscreen triangle covering [-1, 1]
    var positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -3.0),
        vec2<f32>(-1.0,  1.0),
        vec2<f32>( 3.0,  1.0),
    );
    let p = positions[vid];
    var out: VertexOut;
    out.pos = vec4<f32>(p, 0.0, 1.0);
    out.uv = vec2<f32>((p.x + 1.0) * 0.5, (1.0 - p.y) * 0.5);
    return out;
}

struct BlurUniforms {
    texel_size: vec2<f32>,
    offset: f32,
    _pad: f32,
};

@group(0) @binding(0) var src_tex: texture_2d<f32>;
@group(0) @binding(1) var src_sampler: sampler;
@group(0) @binding(2) var<uniform> u_blur: BlurUniforms;

@fragment
fn fs_kawase_blur(in: VertexOut) -> @location(0) vec4<f32> {
    let halfpixel = u_blur.texel_size * u_blur.offset;
    let uv = in.uv;

    // 9-tap Dual-Kawase-style smooth filter (zero ringing, fast on iGPU)
    var sum = textureSample(src_tex, src_sampler, uv) * 4.0;
    sum += textureSample(src_tex, src_sampler, uv + vec2<f32>(-halfpixel.x, -halfpixel.y)) * 2.0;
    sum += textureSample(src_tex, src_sampler, uv + vec2<f32>( halfpixel.x, -halfpixel.y)) * 2.0;
    sum += textureSample(src_tex, src_sampler, uv + vec2<f32>(-halfpixel.x,  halfpixel.y)) * 2.0;
    sum += textureSample(src_tex, src_sampler, uv + vec2<f32>( halfpixel.x,  halfpixel.y)) * 2.0;
    sum += textureSample(src_tex, src_sampler, uv + vec2<f32>(-halfpixel.x * 2.0, 0.0));
    sum += textureSample(src_tex, src_sampler, uv + vec2<f32>( halfpixel.x * 2.0, 0.0));
    sum += textureSample(src_tex, src_sampler, uv + vec2<f32>(0.0, -halfpixel.y * 2.0));
    sum += textureSample(src_tex, src_sampler, uv + vec2<f32>(0.0,  halfpixel.y * 2.0));

    return sum / 16.0;
}
