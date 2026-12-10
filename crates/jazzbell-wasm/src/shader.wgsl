// Instanced 2.5D Modern + 90-Degree Zero-Overlap Planar Vector Beams + Triangulated Polygon Fill WGSL shader (v0.0.7).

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

    // kind == 9 (captured fill) or kind == 14 (unified 2D CSG solid wall mesh):
    // Arbitrary Delaunay polygon triangle (A=rect.xy, B=rect.zw, C=extra.zw in NDC)
    if (kind == 9 || kind == 14) {
        var p_ndc = inst.rect.xy;
        if (vid == 1u) {
            p_ndc = inst.rect.zw;
        } else if (vid == 2u) {
            p_ndc = inst.extra.zw;
        }
        // vid 3..5 stay at A -> zero-area degenerate triangle discarded by hardware
        var out: VertexOutput;
        out.clip_pos = vec4<f32>(p_ndc.x, p_ndc.y, 0.0, 1.0);
        // Continuous chamber grid coordinates so panel/scanline fill is seamless across triangle edges
        out.uv = vec2<f32>(
            (p_ndc.x + 1.0) * 0.5 * inst.color.y,
            (1.0 - p_ndc.y) * 0.5 * inst.color.z,
        );
        out.color = inst.color;
        out.extra = inst.extra;
        return out;
    }

    // kind == 15: Mitered inward perimeter bevel/rim quad along unified 2D CSG wall contours
    // (a_outer=rect.xy, b_outer=rect.zw, b_inner=color.xy, a_inner=color.zw in grid coordinates)
    if (kind == 15) {
        var grid_p = inst.rect.xy;
        var v_coord = 0.0;
        if (vid == 1u) {
            grid_p = inst.rect.zw;
            v_coord = 0.0;
        } else if (vid == 2u || vid == 4u) {
            grid_p = inst.color.xy;
            v_coord = 1.0;
        } else if (vid == 5u) {
            grid_p = inst.color.zw;
            v_coord = 1.0;
        }
        let ndc_p = vec2<f32>(-1.0 + grid_p.x * (2.0 / 28.0), 1.0 - grid_p.y * (2.0 / 20.0));
        var out: VertexOutput;
        out.clip_pos = vec4<f32>(ndc_p.x, ndc_p.y, 0.0, 1.0);
        out.uv = vec2<f32>(0.0, v_coord);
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

    // kind == 8, 11, 12, 13: Zero-overlap 90-degree OBB / flush-trimmed sloped beam in chamber grid coordinates
    if (kind == 8 || (kind >= 11 && kind <= 13)) {
        let hw = max(1e-4, inst.extra.y);
        let da = inst.extra.z;
        let db = inst.extra.w;

        let s = inst.rect.xy;
        let e = inst.rect.zw;
        let delta = e - s;
        let mid_len = length(delta);
        let tangent = select(vec2<f32>(1.0, 0.0), delta / max(1e-5, mid_len), mid_len > 1e-5);
        let normal = vec2<f32>(-tangent.y, tangent.x);

        let side = c.y * 2.0 - 1.0;
        let along_start = side * da;
        let along_end = mid_len + side * db;
        let along = mix(along_start, along_end, c.x);
        let across = side * hw;

        let grid_p = s + tangent * along + normal * across;
        let ndc_p = vec2<f32>(-1.0 + grid_p.x * (2.0 / 28.0), 1.0 - grid_p.y * (2.0 / 20.0));

        let inv_start_scale = 1.0 / sqrt(1.0 + (da / hw) * (da / hw));
        let inv_end_scale = 1.0 / sqrt(1.0 + (db / hw) * (db / hw));

        var out: VertexOutput;
        out.clip_pos = vec4<f32>(ndc_p.x, ndc_p.y, 0.0, 1.0);
        out.uv = vec2<f32>(along, side);
        out.color = inst.color;
        out.extra = vec4<f32>(
            f32(kind),
            hw,
            (along - along_start) * inv_start_scale,
            (along_end - along) * inv_end_scale,
        );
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
    let atlas_uv = vec2<f32>(in.extra.z + in.uv.x * 0.0625, in.extra.w + in.uv.y * 0.25);
    let atlas_sample = textureSample(atlas_tex, atlas_sampler, atlas_uv);
    let side_fw = clamp(fwidth(in.uv.y), 1e-3, 0.18);

    let kind = i32(round(in.extra.x));
    let phase = in.extra.y;

    // 10: Pixel-art / Original extracted DIB sprite atlas tile
    if (kind == 10) {
        return atlas_sample * in.color;
    }

    // 14: Unified 2D CSG solid wall bulkhead mesh (zero overlap at any angle!)
    if (kind == 14) {
        let u_cell = in.uv.x - floor(in.uv.x);
        let v_cell = in.uv.y - floor(in.uv.y);
        if (in.color.x > 0.5) {
            var col = vec3<f32>(0.753, 0.753, 0.753);
            if (v_cell < 0.12 || u_cell < 0.12) {
                col = vec3<f32>(0.96, 0.96, 0.96);
            } else if (v_cell > 0.88 || u_cell > 0.88) {
                col = vec3<f32>(0.52, 0.52, 0.54);
            }
            return vec4<f32>(col, 1.0);
        }
        let bevel_tl = (1.0 - u_cell) * 0.35 + (1.0 - v_cell) * 0.35;
        let edge = min(min(u_cell, 1.0 - u_cell), min(v_cell, 1.0 - v_cell));
        let rim = 1.0 - smoothstep(0.0, 0.12, edge);
        let core = vec3<f32>(0.09, 0.28, 0.44) + vec3<f32>(0.08, 0.24, 0.34) * bevel_tl;
        let lit = mix(core, vec3<f32>(0.22, 0.78, 0.96), rim * 0.55);
        return vec4<f32>(lit, 1.0);
    }

    // 15: Anti-aliased mitered perimeter bevel/rim along unified 2D CSG wall contours
    if (kind == 15) {
        let outer_aa = smoothstep(0.0, side_fw, in.uv.y + side_fw * 0.5);
        let tl = in.extra.z;
        if (in.extra.y > 0.5) {
            let c_hi = vec3<f32>(0.99, 0.99, 0.99);
            let c_lo = vec3<f32>(0.45, 0.45, 0.48);
            let bevel_col = select(c_lo, c_hi, tl >= 0.48);
            return vec4<f32>(bevel_col, outer_aa * (1.0 - smoothstep(0.75, 1.0, in.uv.y)));
        }
        let fade = 1.0 - smoothstep(0.18, 1.0, in.uv.y);
        let rim_col = mix(vec3<f32>(0.18, 0.66, 0.90), vec3<f32>(0.48, 0.96, 1.0), tl);
        return vec4<f32>(rim_col, outer_aa * fade * 0.88);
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

    // 8: Modern 90-degree zero-overlap beveled sloped wall bulkhead (exact match to kind == 2)
    if (kind == 8) {
        let side_aa = 1.0 - smoothstep(1.0 - side_fw, 1.0, abs(in.uv.y));
        let u_panel = in.uv.x - floor(in.uv.x);
        let v_norm = clamp(in.uv.y * 0.5 + 0.5, 0.0, 1.0);
        let bevel_tl = (1.0 - u_panel) * 0.35 + (1.0 - v_norm) * 0.35;
        let edge_side = 0.5 * (1.0 - abs(in.uv.y));
        let edge_panel = min(u_panel, 1.0 - u_panel);
        let edge_ends = min(in.extra.z, in.extra.w);
        let edge = min(min(edge_side, edge_panel), edge_ends);
        let rim = 1.0 - smoothstep(0.0, 0.12, edge);
        let core = vec3<f32>(0.09, 0.28, 0.44) + vec3<f32>(0.08, 0.24, 0.34) * bevel_tl;
        let lit = mix(core, vec3<f32>(0.22, 0.78, 0.96), rim * 0.55);
        return vec4<f32>(lit, side_aa);
    }

    // 12: Classic / Original Win3.1 beveled #C0C0C0 silver bulkhead (90-degree corners, zero overlap)
    if (kind == 12) {
        let side_aa = 1.0 - smoothstep(1.0 - side_fw, 1.0, abs(in.uv.y));
        let u_panel = in.uv.x - floor(in.uv.x);
        let v_norm = clamp(in.uv.y * 0.5 + 0.5, 0.0, 1.0);
        var col = vec3<f32>(0.753, 0.753, 0.753);
        if (v_norm < 0.14 || u_panel < 0.10 || in.extra.z < 0.10) {
            col = vec3<f32>(0.98, 0.98, 0.98);
        } else if (v_norm > 0.84 || u_panel > 0.90 || in.extra.w < 0.10) {
            col = vec3<f32>(0.50, 0.50, 0.52);
        }
        return vec4<f32>(col, side_aa);
    }

    // 11: 90-degree flat-ended growing plasma beam core & aiming preview guide (exact match to kind == 3)
    if (kind == 11) {
        let norm_y = abs(in.uv.y);
        let side_aa = 1.0 - smoothstep(1.0 - side_fw, 1.0, norm_y);
        let hot_core = 1.0 - smoothstep(0.0, 0.36, norm_y);
        let neon = mix(in.color.rgb, vec3<f32>(0.95, 1.0, 1.0), hot_core * 0.85);
        return vec4<f32>(neon, in.color.a * side_aa);
    }

    // 13: 90-degree flat-ended outer plasma glow halo (zero overlap at dual-ray origin or target wall)
    if (kind == 13) {
        let falloff = pow(max(0.0, 1.0 - abs(in.uv.y)), 1.8);
        return vec4<f32>(in.color.rgb, in.color.a * falloff);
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
