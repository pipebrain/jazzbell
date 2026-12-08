//! WebAssembly + `wgpu` (WebGPU with automatic WebGL2 fallback) frontend for JazzBell.

use bytemuck::{Pod, Zeroable};
use jazzbell_extract::{BinaryFormat, extract_from_bytes};
#[cfg(target_arch = "wasm32")]
use jazzbell_sim::Cell;
use jazzbell_sim::{Chamber, Orientation, PhysicsMode, SimEvent};
use wasm_bindgen::prelude::*;
#[cfg(target_arch = "wasm32")]
use wgpu::util::DeviceExt;

pub use jazzbell_extract as extract;
pub use jazzbell_sim as sim;

#[cfg(target_arch = "wasm32")]
const MAX_INSTANCES: usize = 4096;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuInstance {
    rect: [f32; 4],
    color: [f32; 4],
    extra: [f32; 4],
}

#[derive(Clone)]
struct Spark {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    life: f32,
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    max_life: f32,
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    color: [f32; 4],
}

#[cfg(target_arch = "wasm32")]
struct GpuState {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    pipeline: wgpu::RenderPipeline,
    instance_buffer: wgpu::Buffer,
    backend_label: String,
}

#[wasm_bindgen]
pub struct JazzBellEngine {
    chamber: Chamber,
    sparks: Vec<Spark>,
    aim_cell: Option<(usize, usize)>,
    imported_summary: String,
    #[cfg(target_arch = "wasm32")]
    gpu: GpuState,
}

#[cfg(target_arch = "wasm32")]
async fn try_init_backend(
    canvas: web_sys::HtmlCanvasElement,
    backends: wgpu::Backends,
    use_downlevel_limits: bool,
) -> Result<GpuState, String> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });

    let surface = instance
        .create_surface(wgpu::SurfaceTarget::Canvas(canvas.clone()))
        .map_err(|e| format!("create_surface failed: {e}"))?;

    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
            ..Default::default()
        })
        .await
        .map_err(|e| format!("request_adapter failed: {e}"))?;

    let info = adapter.get_info();
    let backend_label = match info.backend {
        wgpu::Backend::BrowserWebGpu => "WebGPU".to_string(),
        wgpu::Backend::Gl => "WebGL2".to_string(),
        other => format!("{other:?}"),
    };

    let required_limits = if use_downlevel_limits {
        wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits())
    } else {
        wgpu::Limits::default().using_resolution(adapter.limits())
    };

    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            label: Some("jazzbell-device"),
            required_features: wgpu::Features::empty(),
            required_limits,
            ..Default::default()
        })
        .await
        .map_err(|e| format!("request_device failed: {e}"))?;

    let width = canvas.width().max(1);
    let height = canvas.height().max(1);
    let config = surface
        .get_default_config(&adapter, width, height)
        .ok_or_else(|| "surface incompatible with selected adapter".to_string())?;
    let format = config.format;
    surface.configure(&device, &config);

    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("jazzbell-wgsl"),
        source: wgpu::ShaderSource::Wgsl(include_str!("shader.wgsl").into()),
    });

    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("jazzbell-pipeline-layout"),
        bind_group_layouts: &[],
        immediate_size: 0,
    });

    let instance_buffer_layout = wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<GpuInstance>() as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &[
            wgpu::VertexAttribute {
                offset: 0,
                shader_location: 0,
                format: wgpu::VertexFormat::Float32x4,
            },
            wgpu::VertexAttribute {
                offset: 16,
                shader_location: 1,
                format: wgpu::VertexFormat::Float32x4,
            },
            wgpu::VertexAttribute {
                offset: 32,
                shader_location: 2,
                format: wgpu::VertexFormat::Float32x4,
            },
        ],
    };

    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("jazzbell-render-pipeline"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[Some(instance_buffer_layout)],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    });

    let zero_instances = vec![GpuInstance::zeroed(); MAX_INSTANCES];
    let instance_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("jazzbell-instances"),
        contents: bytemuck::cast_slice(&zero_instances),
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
    });

    Ok(GpuState {
        surface,
        device,
        queue,
        config,
        pipeline,
        instance_buffer,
        backend_label,
    })
}

#[wasm_bindgen]
impl JazzBellEngine {
    /// Initializes JazzBell on an HTML `<canvas>`, trying WebGPU first and
    /// gracefully falling back to WebGL2 on older or blocklisted mobile devices.
    #[cfg(target_arch = "wasm32")]
    pub async fn create(canvas: web_sys::HtmlCanvasElement) -> Result<JazzBellEngine, JsValue> {
        console_error_panic_hook::set_once();

        let gpu =
            match try_init_backend(canvas.clone(), wgpu::Backends::BROWSER_WEBGPU, false).await {
                Ok(state) => state,
                Err(_webgpu_err) => try_init_backend(canvas, wgpu::Backends::GL, true)
                    .await
                    .map_err(|gl_err| JsValue::from_str(&format!("GPU init failed: {gl_err}")))?,
            };

        Ok(Self {
            chamber: Chamber::new(1, PhysicsMode::default()),
            sparks: Vec::with_capacity(256),
            aim_cell: None,
            imported_summary: "Procedural Neo-1992 pack active (drop JEZZBALL.EXE anytime)".into(),
            gpu,
        })
    }

    pub fn backend_name(&self) -> String {
        #[cfg(target_arch = "wasm32")]
        {
            self.gpu.backend_label.clone()
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            "NativeHeadless".to_string()
        }
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        #[cfg(target_arch = "wasm32")]
        {
            let max_dim = self.gpu.device.limits().max_texture_dimension_2d;
            let w = width.clamp(1, max_dim);
            let h = height.clamp(1, max_dim);
            if self.gpu.config.width != w || self.gpu.config.height != h {
                self.gpu.config.width = w;
                self.gpu.config.height = h;
                self.gpu
                    .surface
                    .configure(&self.gpu.device, &self.gpu.config);
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = (width, height);
    }

    pub fn toggle_orientation(&mut self) -> String {
        self.chamber.orientation = self.chamber.orientation.toggle();
        self.orientation_name()
    }

    pub fn set_orientation_horizontal(&mut self, horizontal: bool) {
        self.chamber.orientation = if horizontal {
            Orientation::Horizontal
        } else {
            Orientation::Vertical
        };
    }

    pub fn orientation_name(&self) -> String {
        match self.chamber.orientation {
            Orientation::Horizontal => "horizontal".to_string(),
            Orientation::Vertical => "vertical".to_string(),
        }
    }

    pub fn set_physics_mode(&mut self, mode: &str, corner_fix: bool, atom_collisions: bool) {
        self.chamber.physics_mode = match mode {
            "modern" => PhysicsMode::ModernArcade,
            _ => PhysicsMode::Classic1992 {
                corner_bounce_fix: corner_fix,
                atom_collisions,
            },
        };
        self.chamber.start_level(self.chamber.level);
        self.sparks.clear();
    }

    pub fn set_aim_norm(&mut self, nx: f32, ny: f32, active: bool) {
        if !active || !(0.0..1.0).contains(&nx) || !(0.0..1.0).contains(&ny) {
            self.aim_cell = None;
            return;
        }
        let col = ((nx * self.chamber.cols as f32).floor() as usize).min(self.chamber.cols - 1);
        let row = ((ny * self.chamber.rows as f32).floor() as usize).min(self.chamber.rows - 1);
        self.aim_cell = Some((col, row));
    }

    pub fn fire_at_norm(&mut self, nx: f32, ny: f32) -> bool {
        if !(0.0..=1.0).contains(&nx) || !(0.0..=1.0).contains(&ny) {
            return false;
        }
        let col = ((nx * self.chamber.cols as f32).floor() as usize).min(self.chamber.cols - 1);
        let row = ((ny * self.chamber.rows as f32).floor() as usize).min(self.chamber.rows - 1);
        let events = self.chamber.fire_wall(col, row);
        let started = !events.is_empty();
        self.process_events(&events);
        started
    }

    pub fn restart_game(&mut self) {
        self.chamber.score = 0;
        self.chamber.start_level(1);
        self.sparks.clear();
    }

    pub fn next_level(&mut self) {
        let target = if self.chamber.level_cleared {
            self.chamber.level + 1
        } else {
            self.chamber.level
        };
        self.chamber.start_level(target);
        self.sparks.clear();
    }

    /// Parses a user-dropped `JEZZBALL.EXE`, `WEP4UTIL.DLL`, or `.WAV` file in WebAssembly.
    pub fn import_asset_bytes(&mut self, filename: &str, bytes: &[u8]) -> Result<String, JsValue> {
        let bundle = extract_from_bytes(bytes)
            .map_err(|e| JsValue::from_str(&format!("{filename}: {e}")))?;

        let fmt_label = match bundle.format {
            BinaryFormat::Win16Ne => "Win16 NE (16-bit Windows 3.x)",
            BinaryFormat::Win32Pe => "Win32 PE (32-bit Windows 95/NT)",
            BinaryFormat::RiffWave => "RIFF WAVE Audio",
        };

        let summary = format!(
            "{} — {} ({} total resources, {} decoded DIB bitmaps, {} WAV sounds)",
            filename,
            fmt_label,
            bundle.resources.len(),
            bundle.bitmaps.len(),
            bundle.waves.len()
        );
        self.imported_summary = summary.clone();
        Ok(summary)
    }

    pub fn asset_summary(&self) -> String {
        self.imported_summary.clone()
    }

    pub fn level(&self) -> u32 {
        self.chamber.level
    }

    pub fn lives(&self) -> u32 {
        self.chamber.lives
    }

    pub fn score(&self) -> u32 {
        self.chamber.score
    }

    pub fn cleared_percent(&self) -> u32 {
        (self.chamber.cleared_ratio() * 100.0).floor() as u32
    }

    pub fn is_level_cleared(&self) -> bool {
        self.chamber.level_cleared
    }

    pub fn is_game_over(&self) -> bool {
        self.chamber.game_over
    }

    pub fn tick_and_render(&mut self, dt_sec: f32) {
        let events = self.chamber.step(dt_sec);
        self.process_events(&events);
        self.step_sparks(dt_sec);

        #[cfg(target_arch = "wasm32")]
        self.render_frame();
    }

    fn process_events(&mut self, events: &[SimEvent]) {
        for ev in events {
            match *ev {
                SimEvent::AtomBounced { x, y } => {
                    self.spawn_burst(x, y, 5, [0.25, 0.94, 1.0, 0.9], 4.5);
                }
                SimEvent::WallStarted { col, row, .. } => {
                    self.spawn_burst(
                        col as f32 + 0.5,
                        row as f32 + 0.5,
                        10,
                        [1.0, 0.75, 0.1, 0.95],
                        6.0,
                    );
                }
                SimEvent::WallAnchored { .. } => {}
                SimEvent::WallShattered { x, y } => {
                    self.spawn_burst(x, y, 28, [1.0, 0.22, 0.34, 1.0], 11.0);
                }
                SimEvent::AreaCaptured { .. }
                | SimEvent::LevelCleared { .. }
                | SimEvent::GameOver => {}
            }
        }
    }

    fn spawn_burst(&mut self, x: f32, y: f32, count: usize, color: [f32; 4], speed: f32) {
        for i in 0..count {
            if self.sparks.len() >= 384 {
                break;
            }
            let angle = (i as f32 / count.max(1) as f32) * std::f32::consts::TAU + (x + y);
            let mag = speed * (0.45 + ((i * 7) % 11) as f32 / 14.0);
            self.sparks.push(Spark {
                x,
                y,
                vx: angle.cos() * mag,
                vy: angle.sin() * mag,
                life: 0.38,
                max_life: 0.38,
                color,
            });
        }
    }

    fn step_sparks(&mut self, dt: f32) {
        let clamped = dt.clamp(0.0, 0.05);
        self.sparks.retain_mut(|s| {
            s.x += s.vx * clamped;
            s.y += s.vy * clamped;
            s.vx *= 0.92;
            s.vy *= 0.92;
            s.life -= clamped;
            s.life > 0.0
        });
    }

    #[cfg(target_arch = "wasm32")]
    fn render_frame(&mut self) {
        let frame = match self.gpu.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(tex) => tex,
            wgpu::CurrentSurfaceTexture::Suboptimal(tex) => {
                self.gpu
                    .surface
                    .configure(&self.gpu.device, &self.gpu.config);
                tex
            }
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.gpu
                    .surface
                    .configure(&self.gpu.device, &self.gpu.config);
                return;
            }
            _ => return,
        };
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());

        let instances = self.build_instances();
        let count = instances.len().min(MAX_INSTANCES);
        if count > 0 {
            self.gpu.queue.write_buffer(
                &self.gpu.instance_buffer,
                0,
                bytemuck::cast_slice(&instances[..count]),
            );
        }

        let mut encoder = self
            .gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("jazzbell-encoder"),
            });

        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("jazzbell-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.018,
                            g: 0.032,
                            b: 0.075,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });

            pass.set_pipeline(&self.gpu.pipeline);
            pass.set_vertex_buffer(0, self.gpu.instance_buffer.slice(..));
            pass.draw(0..6, 0..(count as u32));
        }

        self.gpu.queue.submit(std::iter::once(encoder.finish()));
        self.gpu.queue.present(frame);
    }

    #[cfg(target_arch = "wasm32")]
    fn build_instances(&self) -> Vec<GpuInstance> {
        let cols = self.chamber.cols as f32;
        let rows = self.chamber.rows as f32;
        let cw = 2.0 / cols;
        let ch = 2.0 / rows;

        let to_ndc = |gx: f32, gy: f32, gw: f32, gh: f32| -> [f32; 4] {
            [-1.0 + gx * cw, 1.0 - gy * ch, gw * cw, gh * ch]
        };

        let mut out = Vec::with_capacity(self.chamber.cols * self.chamber.rows + 128);

        // 1. Chamber grid cells
        for r in 0..self.chamber.rows {
            for c in 0..self.chamber.cols {
                let kind = match self.chamber.cell(c, r) {
                    Cell::Active => 0.0,
                    Cell::Captured => 1.0,
                    Cell::Wall => 2.0,
                };
                out.push(GpuInstance {
                    rect: to_ndc(c as f32, r as f32, 1.0, 1.0),
                    color: [1.0, 1.0, 1.0, 1.0],
                    extra: [kind, 0.0, 1.0, 1.0],
                });
            }
        }

        // 2. Ghost aim guide line (essential for touchscreens so finger never hides aim!)
        if self.chamber.rays.is_empty()
            && !self.chamber.level_cleared
            && !self.chamber.game_over
            && let Some((ac, ar)) = self.aim_cell
            && self.chamber.cell(ac, ar) == Cell::Active
        {
            match self.chamber.orientation {
                Orientation::Horizontal => {
                    out.push(GpuInstance {
                        rect: to_ndc(0.0, ar as f32 + 0.36, cols, 0.28),
                        color: [0.0, 0.94, 1.0, 0.22],
                        extra: [3.0, 0.0, 1.0, 1.0],
                    });
                }
                Orientation::Vertical => {
                    out.push(GpuInstance {
                        rect: to_ndc(ac as f32 + 0.36, 0.0, 0.28, rows),
                        color: [0.0, 0.94, 1.0, 0.22],
                        extra: [3.0, 0.0, 1.0, 1.0],
                    });
                }
            }
            // Emitter reticle
            out.push(GpuInstance {
                rect: to_ndc(ac as f32 + 0.15, ar as f32 + 0.15, 0.7, 0.7),
                color: [1.0, 0.76, 0.05, 0.85],
                extra: [5.0, 0.0, 1.0, 1.0],
            });
        }

        // 3. Active growing wall-splitter plasma rays
        for ray in &self.chamber.rays {
            for (rc, rr) in ray.occupied_cells(self.chamber.cols, self.chamber.rows) {
                // Outer neon halo
                out.push(GpuInstance {
                    rect: to_ndc(rc as f32 - 0.18, rr as f32 - 0.18, 1.36, 1.36),
                    color: [0.0, 0.88, 1.0, 0.26],
                    extra: [5.0, 0.0, 1.0, 1.0],
                });
                // Plasma core cell
                out.push(GpuInstance {
                    rect: to_ndc(rc as f32 + 0.08, rr as f32 + 0.08, 0.84, 0.84),
                    color: [0.15, 0.94, 1.0, 0.96],
                    extra: [3.0, 0.0, 1.0, 1.0],
                });
            }
        }

        // 4. Bouncing 3D Red-and-White Striped Jezz-Atoms
        let aspect_y =
            (self.gpu.config.width as f32 / cols) / (self.gpu.config.height.max(1) as f32 / rows);
        for atom in &self.chamber.atoms {
            let rx = atom.radius * 1.04;
            let ry = rx * aspect_y.clamp(0.75, 1.35);
            // Drop shadow
            out.push(GpuInstance {
                rect: to_ndc(atom.x - rx + 0.08, atom.y - ry + 0.10, rx * 2.0, ry * 2.0),
                color: [0.01, 0.02, 0.05, 0.6],
                extra: [5.0, 0.0, 1.0, 1.0],
            });
            // 3D sphere
            out.push(GpuInstance {
                rect: to_ndc(atom.x - rx, atom.y - ry, rx * 2.0, ry * 2.0),
                color: [1.0, 1.0, 1.0, 1.0],
                extra: [4.0, atom.phase, 1.0, 1.0],
            });
        }

        // 5. Kinetic neon sparks
        for s in &self.sparks {
            let t = (s.life / s.max_life).clamp(0.0, 1.0);
            let r = 0.24 * t + 0.06;
            out.push(GpuInstance {
                rect: to_ndc(s.x - r, s.y - r, r * 2.0, r * 2.0),
                color: [s.color[0], s.color[1], s.color[2], s.color[3] * t],
                extra: [5.0, 0.0, 1.0, 1.0],
            });
        }

        out
    }
}
