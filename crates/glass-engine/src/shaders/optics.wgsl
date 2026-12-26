// BLJ_Win — True Optical Liquid Glass Shader (WGSL)
// Features:
//  1. Continuous-curvature Squircle SDF
//  2. 3D convex bevel height-field & surface normal
//  3. Snell's Law edge refraction + Cauchy RGB chromatic dispersion
//  4. Fresnel rim reflection modulated by live background luminance + cursor specular sweep
//  5. Vibrancy saturation boost + APCA adaptive legibility tint
//  6. Soft floating ambient contact shadow

struct VertexOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_fullscreen(@builtin(vertex_index) vid: u32) -> VertexOut {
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

struct GlassUniforms {
    resolution: vec2<f32>,      // viewport width, height in px
    cursor: vec2<f32>,          // cursor position in px
    // Glass pill 1 (e.g. Spotlight bar) — center.xy, half_size.zw in px
    panel1_rect: vec4<f32>,
    // Glass pill 2 (e.g. Floating Dock) — center.xy, half_size.zw in px (zw = 0 if disabled)
    panel2_rect: vec4<f32>,
    // Glass pill 3 (e.g. Top Menu Bar / Status Pill) — center.xy, half_size.zw in px (zw = 0 if disabled)
    panel3_rect: vec4<f32>,
    // Optical parameters
    ior: f32,
    dispersion: f32,
    blur_strength: f32,
    bevel_width: f32,
    corner_radius: f32,
    vibrancy: f32,
    specular_strength: f32,
    refraction_strength: f32,
    // APCA-solved adaptive tint (sRGB + alpha) and ink color
    tint_rgba: vec4<f32>,
    ink_rgb: vec4<f32>,
    // 1.0 = draw backdrop behind glass (for sandbox/snapshots), 0.0 = transparent outside glass (live overlay)
    show_backdrop: f32,
    time_secs: f32,
    _pad0: f32,
    _pad1: f32,
};

@group(0) @binding(0) var sharp_tex: texture_2d<f32>;
@group(0) @binding(1) var blur_tex: texture_2d<f32>;
@group(0) @binding(2) var linear_sampler: sampler;
@group(0) @binding(3) var<uniform> u: GlassUniforms;

// Continuous-curvature superellipse / squircle rounded-box SDF (smooth Apple-style corners)
fn sd_squircle(p: vec2<f32>, half_size: vec2<f32>, radius: f32) -> f32 {
    let r = min(radius, min(half_size.x, half_size.y));
    let q = abs(p) - (half_size - vec2<f32>(r, r));
    let outside = max(q, vec2<f32>(0.0, 0.0));
    // Exponent n = 3.2 gives continuous G2 curvature (squircle) instead of harsh circular arc
    let n = 3.2;
    let outside_dist = pow(pow(outside.x, n) + pow(outside.y, n), 1.0 / n);
    let inside_dist = min(max(q.x, q.y), 0.0);
    return outside_dist + inside_dist - r;
}

// Combined SDF of up to 3 glass panels (Spotlight + Dock + Top Status Pill)
fn scene_sdf(px: vec2<f32>) -> f32 {
    var d = 1e6;
    if (u.panel1_rect.z > 1.0 && u.panel1_rect.w > 1.0) {
        d = min(d, sd_squircle(px - u.panel1_rect.xy, u.panel1_rect.zw, u.corner_radius));
    }
    if (u.panel2_rect.z > 1.0 && u.panel2_rect.w > 1.0) {
        d = min(d, sd_squircle(px - u.panel2_rect.xy, u.panel2_rect.zw, min(u.panel2_rect.w * 0.72, 22.0)));
    }
    if (u.panel3_rect.z > 1.0 && u.panel3_rect.w > 1.0) {
        d = min(d, sd_squircle(px - u.panel3_rect.xy, u.panel3_rect.zw, min(u.panel3_rect.w, 15.0)));
    }
    return d;
}

// 3D convex lens height profile from SDF distance d (d <= 0 inside glass)
fn glass_height(d: f32, bevel: f32) -> f32 {
    if (d >= 0.0) {
        return 0.0;
    }
    let t = clamp(-d / max(bevel, 1.0), 0.0, 1.0);
    // Smooth convex dome profile along the bevel rim, flat plateau in the interior
    let inv = 1.0 - t;
    return sqrt(max(1.0 - inv * inv, 0.0));
}

// Boost vibrancy/saturation in perceptual space so refracted glass stays luminous
fn apply_vibrancy(rgb: vec3<f32>, amount: f32) -> vec3<f32> {
    let luma = dot(rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
    return clamp(mix(vec3<f32>(luma), rgb, amount), vec3<f32>(0.0), vec3<f32>(1.0));
}

// Sample sharp + blurred backdrop at refracted UV with refined Cauchy RGB dispersion
fn sample_refracted(base_uv: vec2<f32>, refract_uv_offset: vec2<f32>, edge_factor: f32, is_dark_on_light: f32) -> vec3<f32> {
    let disp = u.dispersion * edge_factor * mix(1.0, 0.45, is_dark_on_light);
    let uv_r = clamp(base_uv + refract_uv_offset * (1.0 - disp * 7.5), vec2<f32>(0.001), vec2<f32>(0.999));
    let uv_g = clamp(base_uv + refract_uv_offset, vec2<f32>(0.001), vec2<f32>(0.999));
    let uv_b = clamp(base_uv + refract_uv_offset * (1.0 + disp * 7.5), vec2<f32>(0.001), vec2<f32>(0.999));

    let sharp_col = vec3<f32>(
        textureSampleLevel(sharp_tex, linear_sampler, uv_r, 0.0).r,
        textureSampleLevel(sharp_tex, linear_sampler, uv_g, 0.0).g,
        textureSampleLevel(sharp_tex, linear_sampler, uv_b, 0.0).b,
    );
    let blur_col = vec3<f32>(
        textureSampleLevel(blur_tex, linear_sampler, uv_r, 0.0).r,
        textureSampleLevel(blur_tex, linear_sampler, uv_g, 0.0).g,
        textureSampleLevel(blur_tex, linear_sampler, uv_b, 0.0).b,
    );

    // Keep edges slightly crisper so optical refraction lensing pops like real glass!
    let local_blur = u.blur_strength * mix(1.0, 0.55, edge_factor);
    return mix(sharp_col, blur_col, clamp(local_blur, 0.0, 1.0));
}

@fragment
fn fs_liquid_glass(in: VertexOut) -> @location(0) vec4<f32> {
    let px = in.uv * u.resolution;
    let d = scene_sdf(px);

    let bg_sharp = textureSampleLevel(sharp_tex, linear_sampler, in.uv, 0.0).rgb;
    // 1.0 when DarkOnLight (dark ink over bright backdrop), 0.0 when LightOnDark
    let is_dark_on_light = step(u.ink_rgb.r, 0.5);

    // Soft floating drop shadow + delicate ambient contact halo (defines all 4 edges on pure white)
    let shadow_d = scene_sdf(px - vec2<f32>(0.0, 10.0));
    let drop_shadow = exp(-max(shadow_d, 0.0) * 0.055) * mix(0.34, 0.22, is_dark_on_light);
    let contact_halo = exp(-max(d, 0.0) * 0.16) * 0.11 * is_dark_on_light;
    let shadow_alpha_raw = clamp(drop_shadow + contact_halo, 0.0, 0.45);
    let shadow_alpha = select(0.0, shadow_alpha_raw, shadow_alpha_raw > 0.004);

    if (d > 1.5) {
        if (u.show_backdrop > 0.5) {
            let shadowed_bg = bg_sharp * (1.0 - shadow_alpha);
            return vec4<f32>(shadowed_bg, 1.0);
        } else {
            // Premultiplied shadow for live transparent desktop overlay
            return vec4<f32>(0.0, 0.0, 0.0, shadow_alpha);
        }
    }

    // Compute 2D gradient of SDF & 3D convex bevel normal via central differences
    let eps = 1.25;
    let h_l = glass_height(scene_sdf(px - vec2<f32>(eps, 0.0)), u.bevel_width);
    let h_r = glass_height(scene_sdf(px + vec2<f32>(eps, 0.0)), u.bevel_width);
    let h_u = glass_height(scene_sdf(px - vec2<f32>(0.0, eps)), u.bevel_width);
    let h_d = glass_height(scene_sdf(px + vec2<f32>(0.0, eps)), u.bevel_width);

    let grad = vec2<f32>(h_r - h_l, h_d - h_u) / (2.0 * eps);
    let normal = normalize(vec3<f32>(-grad.x * 16.0, -grad.y * 16.0, 1.0));

    // Edge factor: 1.0 right along curved 3D bevel, 0.0 in flat interior
    let edge_factor = 1.0 - smoothstep(0.0, u.bevel_width, -d);

    // Snell's Law refraction ray (incident view ray straight down -Z)
    let eta = 1.0 / max(u.ior, 1.01);
    let view_dir = vec3<f32>(0.0, 0.0, 1.0);
    let refract_ray = refract(-view_dir, normal, eta);
    let refract_px = refract_ray.xy * u.refraction_strength * (0.35 + 0.95 * edge_factor);
    let refract_uv = refract_px / u.resolution;

    // Sample optically bent + dispersed backdrop
    var glass_col = sample_refracted(in.uv, refract_uv, edge_factor, is_dark_on_light);
    glass_col = apply_vibrancy(glass_col, u.vibrancy);

    // Adaptive APCA legibility tint blended cleanly over refracted glass
    glass_col = mix(glass_col, u.tint_rgba.rgb, u.tint_rgba.a);

    // Fresnel glancing-angle rim reflection modulated by ambient backdrop brightness
    let ndotv = clamp(dot(normal, view_dir), 0.0, 1.0);
    let fresnel = pow(1.0 - ndotv, 2.6);

    // Cursor-reactive + overhead ambient specular highlight (shifts as mouse moves!)
    let cursor_vec = (u.cursor - px) / max(u.resolution.x * 0.5, 1.0);
    let light_dir_cursor = normalize(vec3<f32>(cursor_vec.x, cursor_vec.y, 0.85));
    let light_dir_top = normalize(vec3<f32>(-0.35, -0.75, 0.65));

    let half_cursor = normalize(light_dir_cursor + view_dir);
    let half_top = normalize(light_dir_top + view_dir);

    let spec_cursor = pow(max(dot(normal, half_cursor), 0.0), 36.0) * 0.55;
    let spec_top = pow(max(dot(normal, half_top), 0.0), 22.0) * 0.65;

    // Background-reactive rim color: picks up ambient color behind the edge + crisp white specular
    let rim_tint = mix(vec3<f32>(1.0), apply_vibrancy(bg_sharp, 1.4) + vec3<f32>(0.25), 0.35);
    let rim_band = smoothstep(3.5, 0.0, abs(d + 1.0)) * 0.45 + fresnel * 0.65;
    let specular = rim_tint * (rim_band * 0.55 + spec_top + spec_cursor) * u.specular_strength * mix(1.0, 0.45, is_dark_on_light);

    // Subtle inner bevel caustic glow along bottom/opposite edge
    let inner_glow = smoothstep(u.bevel_width, 0.0, -d) * 0.08 * max(-normal.y, 0.0) * mix(1.0, 0.35, is_dark_on_light);

    var final_glass = clamp(glass_col + specular + vec3<f32>(inner_glow), vec3<f32>(0.0), vec3<f32>(1.0));

    // Light-Mode Rim Definition (DarkOnLight): crisp dark-tinted 1px hairline inner rim stroke
    // + delicate cool-glass bevel edge contrast so glass pills never wash out on pure #FFFFFF
    if (is_dark_on_light > 0.5) {
        let bevel_tint = vec3<f32>(0.78, 0.82, 0.89);
        final_glass = mix(final_glass, bevel_tint, fresnel * 0.14);
        let hairline = smoothstep(1.8, 0.3, abs(d + 0.85));
        let rim_dark = vec3<f32>(0.16, 0.21, 0.30);
        final_glass = mix(final_glass, rim_dark, hairline * 0.24);
    }

    // Anti-aliased SDF edge mask
    let aa = 1.0 - smoothstep(-1.0, 1.0, d);

    if (u.show_backdrop > 0.5) {
        let shadowed_bg = bg_sharp * (1.0 - shadow_alpha);
        let out_rgb = mix(shadowed_bg, final_glass, aa);
        return vec4<f32>(out_rgb, 1.0);
    } else {
        // Exact premultiplied alpha composite for DirectComposition transparent overlay
        let out_a = clamp(aa + shadow_alpha * (1.0 - aa), 0.0, 1.0);
        let out_rgb = final_glass * aa;
        return vec4<f32>(out_rgb, out_a);
    }
}
