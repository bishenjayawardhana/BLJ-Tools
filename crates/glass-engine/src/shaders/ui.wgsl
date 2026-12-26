// BLJ_Win — Instanced GPU Rounded-Rect & Icon UI Shader (WGSL)
// Renders crisp anti-aliased rounded pills, Dock squircle tiles, selection highlights,
// and interactive optical slider tracks/knobs directly over the Liquid Glass surface.

struct Globals {
    resolution: vec2<f32>,
    _pad: vec2<f32>,
};

@group(0) @binding(0) var<uniform> u_globals: Globals;

struct InstanceIn {
    @location(0) rect: vec4<f32>,          // x, y, w, h in pixels (top-left origin)
    @location(1) fill_color: vec4<f32>,    // sRGB RGBA
    @location(2) border_color: vec4<f32>,  // sRGB RGBA
    @location(3) params: vec4<f32>,        // x = corner_radius, y = border_width, z = glow_amount, w = unused
};

struct VertexOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) local_px: vec2<f32>,      // centered in [-w/2, w/2]
    @location(1) half_size: vec2<f32>,
    @location(2) fill_color: vec4<f32>,
    @location(3) border_color: vec4<f32>,
    @location(4) params: vec4<f32>,
};

@vertex
fn vs_ui_quad(
    @builtin(vertex_index) vid: u32,
    inst: InstanceIn,
) -> VertexOut {
    // 2 triangles forming a quad [0..1]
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
    out.half_size = inst.rect.zw * 0.5;
    out.local_px = (c - vec2<f32>(0.5, 0.5)) * inst.rect.zw;
    out.fill_color = inst.fill_color;
    out.border_color = inst.border_color;
    out.params = inst.params;
    return out;
}

fn sd_rounded_box(p: vec2<f32>, b: vec2<f32>, r: f32) -> f32 {
    let rad = min(r, min(b.x, b.y));
    let q = abs(p) - (b - vec2<f32>(rad, rad));
    return length(max(q, vec2<f32>(0.0, 0.0))) + min(max(q.x, q.y), 0.0) - rad;
}

@fragment
fn fs_ui_quad(in: VertexOut) -> @location(0) vec4<f32> {
    let radius = in.params.x;
    let border_w = in.params.y;
    let d = sd_rounded_box(in.local_px, in.half_size, radius);

    // Smooth 1px anti-aliasing
    let fill_mask = 1.0 - smoothstep(-0.75, 0.75, d);
    if (fill_mask <= 0.001) {
        discard;
    }

    var col = in.fill_color;
    if (border_w > 0.01 && in.border_color.a > 0.001) {
        let inner_d = d + border_w;
        let border_mask = (1.0 - smoothstep(-0.75, 0.75, d)) * smoothstep(-0.75, 0.75, inner_d);
        let blended_rgb = mix(col.rgb, in.border_color.rgb, in.border_color.a * border_mask);
        let blended_a = max(col.a, in.border_color.a * border_mask);
        col = vec4<f32>(blended_rgb, blended_a);
    }

    // Subtle top specular sheen on elevated tiles/pills
    if (in.params.z > 0.01) {
        let top_t = clamp(1.0 - (in.local_px.y + in.half_size.y) / max(in.half_size.y * 2.0, 1.0), 0.0, 1.0);
        let sheen = pow(top_t, 3.0) * 0.14 * in.params.z;
        col = vec4<f32>(clamp(col.rgb + vec3<f32>(sheen), vec3<f32>(0.0), vec3<f32>(1.0)), col.a);
    }

    return vec4<f32>(col.rgb, col.a * fill_mask);
}
