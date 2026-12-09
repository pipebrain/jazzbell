// Instanced 2.5D Modern + Grid-Free SDF Capsule Walls + Triangulated Polygon Fill WGSL shader (v0.0.5).

@group(0) @binding(0) var atlas_tex: texture_2d<f32>;
@group(0) @binding(1) var atlas_sampler: sampler;

struct InstanceInput {
    @location(0) rect: vec4<f32>,   // Standard: (x, y, w, h) NDC | kind 8: (ax, ay, bx, by) NDC | kind 9: (ax, ay, bx, by) NDC
    @location(1) color: vec4<f32>,  // RGBA tint (or kind 9 params)
    @location(2) extra: vec4<f32>,  // (kind, param1, param2, param3)
};

struct VertexOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) extra: vec4<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32, inst: InstanceInput) -> VertexOutput {
    let kind = i32(round(inst.extra.x));

    // kind == 9: Arbitrary ear-clipped captured polygon triangle (A=rect.xy, B=rect.zw, C=extra.zw)
    if (kind == 9) {
        var p_ndc = inst.rect.xy;
        if (vid == 1u) {
            p_ndc = inst.rect.zw;
        } else if (vid == 2u) {
            p_ndc = inst.extra.zw;
        }
        // vid 3..5 stay at A -> zero-area degenerate triangle discarded by hardware
        var out: VertexOutput;
        out.clip_pos = vec4<f32>(p_ndc.x, p_ndc.y, 0.0, 1.0);
        // Continuous chamber grid coordinates so scanline fill is seamless across triangle edges
        out.uv = vec2<f32>(
            (p_ndc.x + 1.0) * 0.5 * inst.color.y,
            (1.0 - p_ndc.y) * 0.5 * inst.color.z,
        );
        out.color = inst.color;
        out.extra = inst.extra;
        return out;
    }

    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 1.0),
    );
    let c = corners[vid];

    // kind == 8: Arbitrary-angle isotropic SDF capsule wall / laser segment from NDC rect.xy to rect.zw
    if (kind == 8) {
        let style = inst.extra.y;
        let hw = inst.extra.z;
        let aspect = max(0.1, inst.extra.w);

        let pa = vec2<f32>(inst.rect.x * aspect, inst.rect.y);
        let pb = vec2<f32>(inst.rect.z * aspect, inst.rect.w);
        let delta = pb - pa;
        let seg_len = max(1e-4, length(delta));
        let tangent = delta / seg_len;
        let normal = vec2<f32>(-tangent.y, tangent.x);

        let along = mix(-hw, seg_len + hw, c.x);
        let across = mix(-hw, hw, c.y);
        let iso = pa + tangent * along + normal * across;

        var out: VertexOutput;
        out.clip_pos = vec4<f32>(iso.x / aspect, iso.y, 0.0, 1.0);
        out.uv = vec2<f32>(along, across);
        out.color = inst.color;
        out.extra = vec4<f32>(8.0, style, hw, seg_len);
        return out;
    }

    let ndc_x = inst.rect.x + c.x * inst.rect.z;
    let ndc_y = inst.rect.y - c.y * inst.rect.w;

    var out: VertexOutput;
    out.clip_pos = vec4<f32>(ndc_x, ndc_y, 0.0, 1.0);
    out.uv = c;
    out.color = inst.color;
    out.extra = inst.extra;
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let atlas_uv = vec2<f32>(in.extra.z + in.uv.x * 0.125, in.extra.w + in.uv.y * 0.25);
    let atlas_sample = textureSample(atlas_tex, atlas_sampler, atlas_uv);

    let kind = i32(round(in.extra.x));
    let phase = in.extra.y;

    // 10: Pixel-art / Original extracted DIB sprite atlas tile
    if (kind == 10) {
        return atlas_sample * in.color;
    }

    // 9: Seamless triangulated captured polygon fill
    if (kind == 9) {
        if (in.color.x > 0.5) {
            return vec4<f32>(0.015, 0.015, 0.024, 1.0);
        }
        let diag = abs(fract((in.uv.x + in.uv.y) * 2.0) - 0.5);
        let stripe = smoothstep(0.35, 0.48, diag);
        let c0 = vec3<f32>(0.018, 0.038, 0.078);
        let c1 = vec3<f32>(0.035, 0.095, 0.165);
        return vec4<f32>(mix(c0, c1, stripe), 1.0);
    }

    // 8: Sub-pixel anti-aliased SDF capsule wall / growing sloped beam / halo / ghost guide
    // Matches the exact 1.0-cell width and beveled metallic-cyan / plasma style of 2-Way, Quad & Chaos.
    if (kind == 8) {
        let style = in.extra.y;
        let hw = max(1e-5, in.extra.z);
        let seg_len = in.extra.w;
        let clamped_x = clamp(in.uv.x, 0.0, seg_len);
        let dist = length(vec2<f32>(in.uv.x - clamped_x, in.uv.y));
        let norm_d = dist / hw;
        if (norm_d > 1.0) {
            discard;
        }
        let edge_aa = 1.0 - smoothstep(0.93, 1.0, norm_d);

        // style == 0.0: Modern anchored solid sloped wall (exact rotated match to kind == 2!)
        if (style < 0.5) {
            let u_panel = fract(max(0.0, in.uv.x) / (2.0 * hw));
            let v_norm = clamp(in.uv.y / hw * 0.5 + 0.5, 0.0, 1.0);
            let bevel_tl = (1.0 - u_panel) * 0.35 + (1.0 - v_norm) * 0.35;
            let edge_across = 0.5 * (1.0 - norm_d);
            let edge_panel = min(u_panel, 1.0 - u_panel);
            let edge = min(edge_across, edge_panel);
            let rim = 1.0 - smoothstep(0.0, 0.12, edge);
            let core = vec3<f32>(0.09, 0.28, 0.44) + vec3<f32>(0.08, 0.24, 0.34) * bevel_tl;
            let lit = mix(core, vec3<f32>(0.22, 0.78, 0.96), rim * 0.55);
            return vec4<f32>(lit, edge_aa);
        }

        // style == 2.0: Classic/Original Win3.1 beveled #C0C0C0 silver bulkhead (1.0-cell width)
        if (style > 1.5 && style < 2.5) {
            let u_panel = fract(max(0.0, in.uv.x) / (2.0 * hw));
            let v_norm = clamp(in.uv.y / hw * 0.5 + 0.5, 0.0, 1.0);
            var col = vec3<f32>(0.753, 0.753, 0.753);
            if (v_norm < 0.14 || u_panel < 0.10) {
                col = vec3<f32>(0.98, 0.98, 0.98);
            } else if (v_norm > 0.84 || u_panel > 0.90) {
                col = vec3<f32>(0.50, 0.50, 0.52);
            }
            return vec4<f32>(col, edge_aa);
        }

        // style == 3.0: Outer soft neon glow halo around growing beam (exact match to kind == 5 halo)
        if (style >= 2.5) {
            let falloff = pow(max(0.0, 1.0 - norm_d), 1.8);
            return vec4<f32>(in.color.rgb, in.color.a * falloff);
        }

        // style == 1.0: Solid growing plasma core & uniform preview guide (exact match to kind == 3!)
        let hot_core = 1.0 - smoothstep(0.0, 0.36, norm_d);
        let neon = mix(in.color.rgb, vec3<f32>(0.95, 1.0, 1.0), hot_core * 0.85);
        return vec4<f32>(neon, in.color.a * edge_aa);
    }

    // 0: Modern active chamber grid cell
    if (kind == 0) {
        let edge = min(min(in.uv.x, 1.0 - in.uv.x), min(in.uv.y, 1.0 - in.uv.y));
        let border = 1.0 - smoothstep(0.0, 0.06, edge);
        let base = vec3<f32>(0.055, 0.095, 0.205);
        let grid_line = vec3<f32>(0.14, 0.24, 0.46);
        return vec4<f32>(mix(base, grid_line, border * 0.65), 1.0);
    }

    // 1: Modern captured chamber cell
    if (kind == 1) {
        let diag = abs(fract((in.uv.x + in.uv.y) * 2.0) - 0.5);
        let stripe = smoothstep(0.35, 0.48, diag);
        let c0 = vec3<f32>(0.018, 0.038, 0.078);
        let c1 = vec3<f32>(0.035, 0.095, 0.165);
        return vec4<f32>(mix(c0, c1, stripe), 1.0);
    }

    // 2: Modern anchored solid wall block
    if (kind == 2) {
        let bevel_tl = (1.0 - in.uv.x) * 0.35 + (1.0 - in.uv.y) * 0.35;
        let edge = min(min(in.uv.x, 1.0 - in.uv.x), min(in.uv.y, 1.0 - in.uv.y));
        let rim = 1.0 - smoothstep(0.0, 0.12, edge);
        let core = vec3<f32>(0.09, 0.28, 0.44) + vec3<f32>(0.08, 0.24, 0.34) * bevel_tl;
        let lit = mix(core, vec3<f32>(0.22, 0.78, 0.96), rim * 0.55);
        return vec4<f32>(lit, 1.0);
    }

    // 3: Modern growing neon wall-splitter plasma beam
    if (kind == 3) {
        let cx = abs(in.uv.x - 0.5) * 2.0;
        let cy = abs(in.uv.y - 0.5) * 2.0;
        let d = min(cx, cy);
        let hot_core = 1.0 - smoothstep(0.0, 0.36, d);
        let neon = mix(in.color.rgb, vec3<f32>(0.95, 1.0, 1.0), hot_core * 0.85);
        return vec4<f32>(neon, in.color.a);
    }

    // 4: Modern procedural 3D rotating Striped Jezz-Atom
    if (kind == 4) {
        let p = in.uv * 2.0 - vec2<f32>(1.0, 1.0);
        let r2 = dot(p, p);
        if (r2 > 1.0) {
            discard;
        }
        let z = sqrt(max(0.0, 1.0 - r2));
        let normal = normalize(vec3<f32>(p.x, -p.y, z));

        let cos_a = 0.8988;
        let sin_a = -0.4384;
        let tilted_y = p.x * sin_a + p.y * cos_a - (1.0 - z) * 0.22;
        let wave = sin(tilted_y * 7.4 + phase);
        let band = smoothstep(-0.08, 0.08, wave);

        let stripe_col = in.color.rgb;
        let pearl = vec3<f32>(0.95, 0.97, 1.0);
        let albedo = mix(pearl, stripe_col, band);

        let light_dir = normalize(vec3<f32>(-0.48, 0.55, 0.68));
        let ndotl = max(0.0, dot(normal, light_dir));
        let diffuse = 0.28 + 0.78 * ndotl;

        let half_vec = normalize(light_dir + vec3<f32>(0.0, 0.0, 1.0));
        let spec = pow(max(0.0, dot(normal, half_vec)), 42.0);
        let rim = pow(1.0 - z, 2.6);

        let shaded = albedo * diffuse
            + vec3<f32>(1.0, 1.0, 1.0) * spec * 0.85
            + vec3<f32>(0.18, 0.92, 1.0) * rim * 0.42;

        let alpha = 1.0 - smoothstep(0.92, 1.0, sqrt(r2));
        return vec4<f32>(shaded, alpha);
    }

    // 6: Modern expanding neon shockwave ring
    if (kind == 6) {
        let p = in.uv * 2.0 - vec2<f32>(1.0, 1.0);
        let dist = length(p);
        let ring = 1.0 - smoothstep(0.0, 0.16, abs(dist - 0.82));
        return vec4<f32>(in.color.rgb, in.color.a * ring);
    }

    // 7: Swirling Quantum Vortex Anomaly
    if (kind == 7) {
        let p = in.uv * 2.0 - vec2<f32>(1.0, 1.0);
        let dist = length(p);
        if (dist > 1.0) {
            discard;
        }
        let ang = atan2(p.y, p.x);
        let arms = 0.5 + 0.5 * sin(ang * 3.0 + dist * 10.5 - phase * 4.2);
        let core = pow(max(0.0, 1.0 - dist), 1.7);
        let col = mix(vec3<f32>(0.42, 0.15, 0.98), vec3<f32>(0.05, 0.95, 1.0), arms);
        return vec4<f32>(col, core * (0.28 + 0.36 * arms));
    }

    // 5: Soft radial neon spark / aim guide / GPU compute particle
    let p = in.uv * 2.0 - vec2<f32>(1.0, 1.0);
    let dist = length(p);
    let falloff = pow(max(0.0, 1.0 - dist), 1.8);
    return vec4<f32>(in.color.rgb, in.color.a * falloff);
}
