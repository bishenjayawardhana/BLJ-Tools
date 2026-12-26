// BLJ_Win — Instanced GPU Textured Icon Quad Shader (WGSL)
// Samples a 2D texture array of 64x64 RGBA8 app icons with anti-aliased squircle SDF
// corner masking and subtle glass top-sheen polish.

struct Globals {
    resolution: vec2<f32>,
    _pad: vec2<f32>,
};

@group(0) @binding(0) var<uniform> u_globals: Globals;
@group(0) @binding(1) var icon_array: texture_2d_array<f32>;
@group(0) @binding(2) var icon_sampler: sampler;

struct InstanceIn {
    @location(0) rect: vec4<f32>,    // x, y, w, h in pixels (top-left origin)
    @location(1) params: vec4<f32>,  // x = corner_radius, y = layer_index, z = opacity, w = sheen
};

struct VertexOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) local_px: vec2<f32>,
    @location(2) half_size: vec2<f32>,
    @location(3) params: vec4<f32>,
};

@vertex
fn vs_icon_quad(
    @builtin(vertex_index) vid: u32,
    inst: InstanceIn,
) -> VertexOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 1.0),
    );
    let c = corners[vid];
    let px = inst.rect.xy + c * inst.rect.zw;
    let ndc = vec2<f32>(
        (px.x / u_globals.resolution.x) * 2.0 - 1.0,
        1.0 - (px.y / u_globals.resolution.y) * 2.0,
    );

    var out: VertexOut;
    out.pos = vec4<f32>(ndc, 0.0, 1.0);
    out.uv = c;
    out.half_size = inst.rect.zw * 0.5;
    out.local_px = (c - vec2<f32>(0.5, 0.5)) * inst.rect.zw;
    out.params = inst.params;
    return out;
}

fn sd_squircle(p: vec2<f32>, half_size: vec2<f32>, radius: f32) -> f32 {
    let r = min(radius, min(half_size.x, half_size.y));
    let q = abs(p) - (half_size - vec2<f32>(r, r));
    let outside = max(q, vec2<f32>(0.0, 0.0));
    let n = 3.2;
    let outside_dist = pow(pow(outside.x, n) + pow(outside.y, n), 1.0 / n);
    let inside_dist = min(max(q.x, q.y), 0.0);
    return outside_dist + inside_dist - r;
}

@fragment
fn fs_icon_quad(in: VertexOut) -> @location(0) vec4<f32> {
    let radius = in.params.x;
    let layer = i32(round(in.params.y));
    let opacity = in.params.z;
    let sheen_amt = in.params.w;

    let d = sd_squircle(in.local_px, in.half_size, radius);
    let mask = 1.0 - smoothstep(-0.75, 0.75, d);
    if (mask <= 0.001) {
        discard;
    }

    let tex = textureSample(icon_array, icon_sampler, in.uv, layer);
    var rgb = tex.rgb;

    // Subtle top specular sheen & crisp inner rim
    if (sheen_amt > 0.01 && tex.a > 0.1) {
        let top_t = clamp(1.0 - in.uv.y, 0.0, 1.0);
        let sheen = pow(top_t, 3.2) * 0.12 * sheen_amt;
        let inner_rim = smoothstep(2.0, 0.4, abs(d + 0.9)) * 0.16 * sheen_amt;
        rgb = clamp(rgb + vec3<f32>(sheen + inner_rim), vec3<f32>(0.0), vec3<f32>(1.0));
    }

    return vec4<f32>(rgb, tex.a * mask * opacity);
}
