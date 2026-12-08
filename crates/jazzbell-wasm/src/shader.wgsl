// Instanced 2.5D Retro-Modern WGSL shader for JazzBell (compatible with WebGPU & WebGL2).

struct InstanceInput {
    @location(0) rect: vec4<f32>,   // (x, y, w, h) in NDC [-1.0, 1.0]
    @location(1) color: vec4<f32>,  // RGBA tint
    @location(2) extra: vec4<f32>,  // (kind, phase, aspect, intensity)
};

struct VertexOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) extra: vec4<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32, inst: InstanceInput) -> VertexOutput {
    // 2 triangles (6 vertices) forming unit quad [0, 1] x [0, 1]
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
    let kind = i32(round(in.extra.x));
    let phase = in.extra.y;

    // 0: Active chamber grid cell
    if (kind == 0) {
        let edge = min(min(in.uv.x, 1.0 - in.uv.x), min(in.uv.y, 1.0 - in.uv.y));
        let border = 1.0 - smoothstep(0.0, 0.06, edge);
        let base = vec3<f32>(0.055, 0.095, 0.205);
        let grid_line = vec3<f32>(0.14, 0.24, 0.46);
        return vec4<f32>(mix(base, grid_line, border * 0.65), 1.0);
    }

    // 1: Captured chamber cell (dark obsidian-teal diagonal scanline)
    if (kind == 1) {
        let diag = abs(fract((in.uv.x + in.uv.y) * 2.0) - 0.5);
        let stripe = smoothstep(0.35, 0.48, diag);
        let c0 = vec3<f32>(0.018, 0.038, 0.078);
        let c1 = vec3<f32>(0.035, 0.095, 0.165);
        return vec4<f32>(mix(c0, c1, stripe), 1.0);
    }

    // 2: Anchored solid wall block (beveled metallic cyan)
    if (kind == 2) {
        let bevel_tl = (1.0 - in.uv.x) * 0.35 + (1.0 - in.uv.y) * 0.35;
        let edge = min(min(in.uv.x, 1.0 - in.uv.x), min(in.uv.y, 1.0 - in.uv.y));
        let rim = 1.0 - smoothstep(0.0, 0.12, edge);
        let core = vec3<f32>(0.09, 0.28, 0.44) + vec3<f32>(0.08, 0.24, 0.34) * bevel_tl;
        let lit = mix(core, vec3<f32>(0.22, 0.78, 0.96), rim * 0.55);
        return vec4<f32>(lit, 1.0);
    }

    // 3: Growing neon wall-splitter plasma beam
    if (kind == 3) {
        let cx = abs(in.uv.x - 0.5) * 2.0;
        let cy = abs(in.uv.y - 0.5) * 2.0;
        let d = min(cx, cy);
        let hot_core = 1.0 - smoothstep(0.0, 0.36, d);
        let neon = mix(in.color.rgb, vec3<f32>(0.95, 1.0, 1.0), hot_core * 0.85);
        return vec4<f32>(neon, in.color.a);
    }

    // 4: Procedural 3D rotating Red & White Striped Jezz-Atom
    if (kind == 4) {
        let p = in.uv * 2.0 - vec2<f32>(1.0, 1.0);
        let r2 = dot(p, p);
        if (r2 > 1.0) {
            discard;
        }
        let z = sqrt(max(0.0, 1.0 - r2));
        let normal = normalize(vec3<f32>(p.x, -p.y, z));

        // Tilted (-26 deg) rotating barber-pole latitude bands wrapped over 3D sphere
        let cos_a = 0.8988;
        let sin_a = -0.4384;
        let tilted_y = p.x * sin_a + p.y * cos_a - (1.0 - z) * 0.22;
        let wave = sin(tilted_y * 7.4 + phase);
        let band = smoothstep(-0.08, 0.08, wave);

        let crimson = vec3<f32>(0.92, 0.04, 0.18);
        let pearl = vec3<f32>(0.95, 0.97, 1.0);
        var albedo = mix(pearl, crimson, band);

        // Directional studio lighting + cyan neon rim bounce
        let light_dir = normalize(vec3<f32>(-0.48, 0.55, 0.68));
        let ndotl = max(0.0, dot(normal, light_dir));
        let diffuse = 0.28 + 0.78 * ndotl;

        let half_vec = normalize(light_dir + vec3<f32>(0.0, 0.0, 1.0));
        let spec = pow(max(0.0, dot(normal, half_vec)), 42.0);
        let rim = pow(1.0 - z, 2.6);

        var shaded = albedo * diffuse
            + vec3<f32>(1.0, 1.0, 1.0) * spec * 0.85
            + vec3<f32>(0.18, 0.92, 1.0) * rim * 0.42;

        let alpha = 1.0 - smoothstep(0.92, 1.0, sqrt(r2));
        return vec4<f32>(shaded, alpha);
    }

    // 5: Soft radial neon spark / aim guide
    let p = in.uv * 2.0 - vec2<f32>(1.0, 1.0);
    let dist = length(p);
    let falloff = pow(max(0.0, 1.0 - dist), 1.8);
    return vec4<f32>(in.color.rgb, in.color.a * falloff);
}
