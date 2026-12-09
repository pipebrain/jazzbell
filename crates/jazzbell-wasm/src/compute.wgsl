// WebGPU Compute-Shader Particle Simulation (2,048 GPU particles) for JazzBell v0.0.4.
// Updates particle physics on the GPU and emits GpuInstance quads directly into a
// STORAGE | VERTEX buffer for zero-copy instanced rendering.

struct ParticleState {
    pos_vel: vec4<f32>, // (x, y, vx, vy) in chamber grid units
    color: vec4<f32>,   // (r, g, b, life)
};

struct GpuInstance {
    rect: vec4<f32>,    // (ndc_x, ndc_y, ndc_w, ndc_h)
    color: vec4<f32>,   // (r, g, b, a)
    extra: vec4<f32>,   // (kind=5.0, 0, 0, 0)
};

struct ComputeParams {
    sim: vec4<f32>,     // (dt, cols, rows, vortex_active)
    burst: vec4<f32>,   // (burst_x, burst_y, time_seed, burst_power)
};

@group(0) @binding(0) var<uniform> params: ComputeParams;
@group(0) @binding(1) var<storage, read_write> states: array<ParticleState>;
@group(0) @binding(2) var<storage, read_write> instances: array<GpuInstance>;

fn pcg_hash(input: u32) -> u32 {
    let state = input * 747796405u + 2891336453u;
    let word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}

fn rand01(seed: u32) -> f32 {
    return f32(pcg_hash(seed) & 0x00FFFFFFu) / 16777216.0;
}

@compute @workgroup_size(64)
fn cs_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let idx = gid.x;
    if (idx >= arrayLength(&states)) {
        return;
    }

    let dt = params.sim.x;
    let cols = params.sim.y;
    let rows = params.sim.z;
    let vortex = params.sim.w;

    var st = states[idx];
    var x = st.pos_vel.x;
    var y = st.pos_vel.y;
    var vx = st.pos_vel.z;
    var vy = st.pos_vel.w;
    var life = st.color.w - dt;

    let seed_base = idx * 1973u + u32(params.burst.z * 1000.0);

    // Respawn expired particles (either at active burst epicenter or ambient chamber field)
    if (life <= 0.0) {
        let r1 = rand01(seed_base + 1u);
        let r2 = rand01(seed_base + 2u);
        let r3 = rand01(seed_base + 3u);
        let angle = r1 * 6.2831853;

        if (params.burst.w > 0.0 && (idx % 3u == 0u)) {
            x = params.burst.x;
            y = params.burst.y;
            let spd = (2.5 + r2 * 11.5) * params.burst.w;
            vx = cos(angle) * spd;
            vy = sin(angle) * spd;
            life = 0.45 + r3 * 0.55;
            st.color = vec4<f32>(1.0, 0.35 + r2 * 0.55, 0.2 + r3 * 0.8, life);
        } else {
            x = 0.5 + r1 * (cols - 1.0);
            y = 0.5 + r2 * (rows - 1.0);
            let spd = 0.6 + r3 * 2.2;
            vx = cos(angle) * spd;
            vy = sin(angle) * spd;
            life = 0.9 + r3 * 1.6;
            st.color = vec4<f32>(0.05, 0.78 + r2 * 0.22, 1.0, life);
        }
    }

    // Apply Quantum Vortex swirl field when active
    if (vortex > 0.5) {
        let cx = cols * 0.5;
        let cy = rows * 0.5;
        let dx = cx - x;
        let dy = cy - y;
        let dist = max(0.8, sqrt(dx * dx + dy * dy));
        let nx = dx / dist;
        let ny = dy / dist;
        let swirl = min(14.0, 18.0 / (dist + 0.6));
        let pull = min(6.0, 9.0 / (dist + 1.0));
        vx += (nx * pull - ny * swirl) * dt;
        vy += (ny * pull + nx * swirl) * dt;
    }

    x += vx * dt;
    y += vy * dt;
    vx *= (1.0 - 0.85 * dt);
    vy *= (1.0 - 0.85 * dt);

    // Reflect cleanly off chamber boundaries
    if (x < 0.15) { x = 0.15; vx = abs(vx); }
    if (x > cols - 0.15) { x = cols - 0.15; vx = -abs(vx); }
    if (y < 0.15) { y = 0.15; vy = abs(vy); }
    if (y > rows - 0.15) { y = rows - 0.15; vy = -abs(vy); }

    st.pos_vel = vec4<f32>(x, y, vx, vy);
    st.color.w = life;
    states[idx] = st;

    // Emit zero-copy GpuInstance quad in NDC [-1, 1]
    let cw = 2.0 / cols;
    let ch = 2.0 / rows;
    let alpha = clamp(life * 0.32, 0.0, 0.48) * (0.55 + 0.45 * vortex);
    let rad = 0.08 + 0.07 * clamp(life, 0.0, 1.0);
    instances[idx] = GpuInstance(
        vec4<f32>(-1.0 + (x - rad) * cw, 1.0 - (y - rad) * ch, rad * 2.0 * cw, rad * 2.0 * ch),
        vec4<f32>(st.color.rgb, alpha),
        vec4<f32>(5.0, 0.0, 0.0, 0.0),
    );
}
