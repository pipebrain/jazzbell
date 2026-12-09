// Instanced 2.5D Modern + Nearest-Neighbor Pixel-Art Atlas WGSL shader for JazzBell v0.0.2.
// Compatible with both WebGPU and WebGL2 via wgpu.

@group(0) @binding(0) var atlas_tex: texture_2d<f32>;
@group(0) @binding(1) var atlas_sampler: sampler;

struct InstanceInput {
    @location(0) rect: vec4<f32>,   // (x, y, w, h) in NDC [-1.0, 1.0]
    @location(1) color: vec4<f32>,  // RGBA tint
    @location(2) extra: vec4<f32>,  // (kind, phase, atlas_u0, atlas_v0)
};

struct VertexOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) extra: vec4<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32, inst: InstanceInput) -> VertexOutput {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 1.0),
    );
    let c = corners[vid];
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
    // Sample sprite atlas in uniform control flow (8 cols x 4 rows => tile UV span 0.125 x 0.25)
    let atlas_uv = vec2<f32>(in.extra.z + in.uv.x * 0.125, in.extra.w + in.uv.y * 0.25);
    let atlas_sample = textureSample(atlas_tex, atlas_sampler, atlas_uv);

    let kind = i32(round(in.extra.x));
    let phase = in.extra.y;

    // 10: Pixel-art / Original extracted DIB sprite atlas tile
    if (kind == 10) {
        return atlas_sample * in.color;
    }

    // 0: Modern active chamber grid cell
    if (kind == 0) {
        let edge = min(min(in.uv.x, 1.0 - in.uv.x), min(in.uv.y, 1.0 - in.uv.y));
        let border = 1.0 - smoothstep(0.0, 0.06, edge);
        let base = vec3<f32>(0.055, 0.095, 0.205);
        let grid_line = vec3<f32>(0.14, 0.24, 0.46);
        return vec4<f32>(mix(base, grid_line, border * 0.65), 1.0);
    }

    // 1: Modern captured chamber cell (dark obsidian-teal diagonal scanline)
    if (kind == 1) {
        let diag = abs(fract((in.uv.x + in.uv.y) * 2.0) - 0.5);
        let stripe = smoothstep(0.35, 0.48, diag);
        let c0 = vec3<f32>(0.018, 0.038, 0.078);
        let c1 = vec3<f32>(0.035, 0.095, 0.165);
        return vec4<f32>(mix(c0, c1, stripe), 1.0);
    }

    // 2: Modern anchored solid wall block (beveled metallic cyan)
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

    // 4: Modern procedural 3D rotating Red & White Striped Jezz-Atom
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

        let crimson = vec3<f32>(0.92, 0.04, 0.18);
        let pearl = vec3<f32>(0.95, 0.97, 1.0);
        let albedo = mix(pearl, crimson, band);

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

    // 5: Soft radial neon spark / aim guide
    let p = in.uv * 2.0 - vec2<f32>(1.0, 1.0);
    let dist = length(p);
    let falloff = pow(max(0.0, 1.0 - dist), 1.8);
    return vec4<f32>(in.color.rgb, in.color.a * falloff);
}
