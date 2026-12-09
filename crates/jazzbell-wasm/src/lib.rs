//! WebAssembly + `wgpu` (WebGPU with automatic WebGL2 fallback) frontend for JazzBell v0.0.2.
//! Supports three distinct presentation & physics modes:
//! - `"classic"`: Freeware clean-room 1992 VGA/Win3.1 pixel-art & classic rules
//! - `"modern"`: WebGPU procedural 3D shaders, shockwaves, bug fixes & continuous vector physics
//! - `"original"`: Uses bitmaps & WAV audio extracted live from user-supplied `JEZZBALL.EXE`

pub mod atlas;

use atlas::SpriteAtlas;
#[cfg(target_arch = "wasm32")]
use atlas::{ATLAS_H, ATLAS_W};
use bytemuck::{Pod, Zeroable};
use jazzbell_extract::{BinaryFormat, DecodedBitmap, ExtractedWave, extract_from_bytes};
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VisualEdition {
    Classic,
    Modern,
    Original,
}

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
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    is_ring: bool,
}

#[cfg(target_arch = "wasm32")]
struct GpuState {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    pipeline: wgpu::RenderPipeline,
    atlas_texture: wgpu::Texture,
    atlas_bind_group: wgpu::BindGroup,
    instance_buffer: wgpu::Buffer,
    backend_label: String,
}

#[wasm_bindgen]
pub struct JazzBellEngine {
    chamber: Chamber,
    edition: VisualEdition,
    atlas: SpriteAtlas,
    has_original_data: bool,
    extracted_bitmaps: Vec<DecodedBitmap>,
    extracted_waves: Vec<ExtractedWave>,
    audio_events: Vec<String>,
    sparks: Vec<Spark>,
    aim_cell: Option<(usize, usize)>,
    imported_summary: String,
    #[cfg(target_arch = "wasm32")]
    gpu: GpuState,
}

#[cfg(target_arch = "wasm32")]
fn upload_atlas_pixels(queue: &wgpu::Queue, texture: &wgpu::Texture, rgba: &[u8]) {
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        rgba,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some((ATLAS_W * 4) as u32),
            rows_per_image: Some(ATLAS_H as u32),
        },
        wgpu::Extent3d {
            width: ATLAS_W as u32,
            height: ATLAS_H as u32,
            depth_or_array_layers: 1,
        },
    );
}

#[cfg(target_arch = "wasm32")]
async fn try_init_backend(
    canvas: web_sys::HtmlCanvasElement,
    backends: wgpu::Backends,
    use_downlevel_limits: bool,
    initial_atlas: &[u8],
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

    // Create nearest-neighbor sprite atlas texture for Classic (clean-room) & Original (JEZZBALL.EXE)
    let atlas_texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("jazzbell-sprite-atlas"),
        size: wgpu::Extent3d {
            width: ATLAS_W as u32,
            height: ATLAS_H as u32,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    upload_atlas_pixels(&queue, &atlas_texture, initial_atlas);

    let atlas_view = atlas_texture.create_view(&wgpu::TextureViewDescriptor::default());
    let atlas_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("jazzbell-nearest-sampler"),
        address_mode_u: wgpu::AddressMode::ClampToEdge,
        address_mode_v: wgpu::AddressMode::ClampToEdge,
        address_mode_w: wgpu::AddressMode::ClampToEdge,
        mag_filter: wgpu::FilterMode::Nearest,
        min_filter: wgpu::FilterMode::Nearest,
        mipmap_filter: wgpu::MipmapFilterMode::Nearest,
        ..Default::default()
    });

    let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("jazzbell-atlas-bgl"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    multisampled: false,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ],
    });

    let atlas_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("jazzbell-atlas-bg"),
        layout: &bind_group_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&atlas_view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(&atlas_sampler),
            },
        ],
    });

    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("jazzbell-wgsl"),
        source: wgpu::ShaderSource::Wgsl(include_str!("shader.wgsl").into()),
    });

    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("jazzbell-pipeline-layout"),
        bind_group_layouts: &[Some(&bind_group_layout)],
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
        atlas_texture,
        atlas_bind_group,
        instance_buffer,
        backend_label,
    })
}

#[wasm_bindgen]
impl JazzBellEngine {
    /// Initializes JazzBell v0.0.2 on an HTML `<canvas>` (defaulting to Modern mode,
    /// with instant 1-click switching to freeware Classic or Bring-Your-Own Original).
    #[cfg(target_arch = "wasm32")]
    pub async fn create(canvas: web_sys::HtmlCanvasElement) -> Result<JazzBellEngine, JsValue> {
        console_error_panic_hook::set_once();

        let atlas = SpriteAtlas::new_cleanroom();
        let gpu = match try_init_backend(
            canvas.clone(),
            wgpu::Backends::BROWSER_WEBGPU,
            false,
            &atlas.rgba,
        )
        .await
        {
            Ok(state) => state,
            Err(_webgpu_err) => try_init_backend(canvas, wgpu::Backends::GL, true, &atlas.rgba)
                .await
                .map_err(|gl_err| JsValue::from_str(&format!("GPU init failed: {gl_err}")))?,
        };

        Ok(Self {
            chamber: Chamber::new(1, PhysicsMode::ModernArcade),
            edition: VisualEdition::Modern,
            atlas,
            has_original_data: false,
            extracted_bitmaps: Vec::new(),
            extracted_waves: Vec::new(),
            audio_events: Vec::with_capacity(32),
            sparks: Vec::with_capacity(256),
            aim_cell: None,
            imported_summary:
                "Freeware clean-room & modern assets ready (drop JEZZBALL.EXE for Original mode)"
                    .into(),
            gpu,
        })
    }

    pub fn version(&self) -> String {
        env!("CARGO_PKG_VERSION").to_string()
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

    /// Switches between `"classic"` (freeware clean-room 1992), `"modern"` (WebGPU overhaul + fixes),
    /// and `"original"` (user-supplied `JEZZBALL.EXE` data).
    pub fn set_game_mode(&mut self, mode: &str) {
        let new_edition = match mode {
            "classic" => VisualEdition::Classic,
            "original" => VisualEdition::Original,
            _ => VisualEdition::Modern,
        };
        let prev_physics = self.chamber.physics_mode;
        self.edition = new_edition;

        let target_physics = match new_edition {
            VisualEdition::Classic | VisualEdition::Original => PhysicsMode::Classic1992 {
                corner_bounce_fix: false,
                atom_collisions: false,
            },
            VisualEdition::Modern => PhysicsMode::ModernArcade,
        };

        if prev_physics != target_physics {
            self.chamber.physics_mode = target_physics;
            self.chamber.start_level(self.chamber.level);
            self.sparks.clear();
        }
    }

    pub fn game_mode(&self) -> String {
        match self.edition {
            VisualEdition::Classic => "classic".to_string(),
            VisualEdition::Modern => "modern".to_string(),
            VisualEdition::Original => "original".to_string(),
        }
    }

    pub fn has_original_assets(&self) -> bool {
        self.has_original_data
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

    /// Fine-grained physics override inside Settings dialog.
    pub fn set_physics_override(&mut self, mode: &str, corner_fix: bool, atom_collisions: bool) {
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

    /// Parses a user-dropped `JEZZBALL.EXE`, `WEP4UTIL.DLL`, or `.WAV` file in WebAssembly,
    /// packs extracted bitmaps into the GPU `Original` mode sprite atlas, and exposes WAV audio.
    pub fn import_asset_bytes(&mut self, filename: &str, bytes: &[u8]) -> Result<String, JsValue> {
        let bundle = extract_from_bytes(bytes)
            .map_err(|e| JsValue::from_str(&format!("{filename}: {e}")))?;

        let fmt_label = match bundle.format {
            BinaryFormat::Win16Ne => "Win16 NE (16-bit Windows 3.x)",
            BinaryFormat::Win32Pe => "Win32 PE (32-bit Windows 95/NT)",
            BinaryFormat::RiffWave => "RIFF WAVE Audio",
        };

        if !bundle.bitmaps.is_empty() {
            self.extracted_bitmaps = bundle.bitmaps.clone();
            self.atlas.pack_original_bitmaps(&self.extracted_bitmaps);
            #[cfg(target_arch = "wasm32")]
            upload_atlas_pixels(&self.gpu.queue, &self.gpu.atlas_texture, &self.atlas.rgba);
        }

        if !bundle.waves.is_empty() {
            if bundle.format == BinaryFormat::RiffWave {
                self.extracted_waves.push(jazzbell_extract::ExtractedWave {
                    id: filename.to_string(),
                    wav_bytes: bytes.to_vec(),
                });
            } else {
                self.extracted_waves = bundle.waves.clone();
            }
        }

        if !self.extracted_bitmaps.is_empty() || !self.extracted_waves.is_empty() {
            self.has_original_data = true;
        }

        let summary = format!(
            "{} — {} ({} resources, {} DIB bitmaps, {} WAV sounds)",
            filename,
            fmt_label,
            bundle.resources.len(),
            self.extracted_bitmaps.len(),
            self.extracted_waves.len()
        );
        self.imported_summary = summary.clone();
        Ok(summary)
    }

    pub fn extracted_bitmap_count(&self) -> usize {
        self.extracted_bitmaps.len()
    }

    pub fn extracted_bitmap_meta(&self, idx: usize) -> String {
        match self.extracted_bitmaps.get(idx) {
            Some(b) => format!(
                "{} ({}x{}, {}bpp)",
                b.id, b.width, b.height, b.bits_per_pixel
            ),
            None => String::new(),
        }
    }

    pub fn extracted_bitmap_width(&self, idx: usize) -> u32 {
        self.extracted_bitmaps.get(idx).map_or(0, |b| b.width)
    }

    pub fn extracted_bitmap_height(&self, idx: usize) -> u32 {
        self.extracted_bitmaps.get(idx).map_or(0, |b| b.height)
    }

    pub fn extracted_bitmap_rgba(&self, idx: usize) -> Vec<u8> {
        self.extracted_bitmaps
            .get(idx)
            .map_or_else(Vec::new, |b| b.rgba.clone())
    }

    pub fn extracted_wave_count(&self) -> usize {
        self.extracted_waves.len()
    }

    pub fn extracted_wave_name(&self, idx: usize) -> String {
        self.extracted_waves
            .get(idx)
            .map_or_else(String::new, |w| w.id.clone())
    }

    pub fn extracted_wave_bytes(&self, idx: usize) -> Vec<u8> {
        self.extracted_waves
            .get(idx)
            .map_or_else(Vec::new, |w| w.wav_bytes.clone())
    }

    /// Returns newline-separated `"kind|pan_nx|param"` audio cues generated during the last tick.
    pub fn drain_audio_events(&mut self) -> String {
        if self.audio_events.is_empty() {
            return String::new();
        }
        let joined = self.audio_events.join("\n");
        self.audio_events.clear();
        joined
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

    pub fn time_remaining_sec(&self) -> u32 {
        self.chamber.time_remaining.ceil() as u32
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

    pub fn is_paused(&self) -> bool {
        self.chamber.paused
    }

    pub fn set_paused(&mut self, paused: bool) {
        if !self.chamber.game_over && !self.chamber.level_cleared {
            self.chamber.paused = paused;
        }
    }

    pub fn toggle_pause(&mut self) -> bool {
        if !self.chamber.game_over && !self.chamber.level_cleared {
            self.chamber.paused = !self.chamber.paused;
        }
        self.chamber.paused
    }

    pub fn tick_and_render(&mut self, dt_sec: f32) {
        if !self.chamber.paused {
            let events = self.chamber.step(dt_sec);
            self.process_events(&events);
            self.step_sparks(dt_sec);
        }

        #[cfg(target_arch = "wasm32")]
        self.render_frame();
    }

    fn push_audio(&mut self, cue: &str, nx: f32, param: f32) {
        if self.audio_events.len() < 24 {
            self.audio_events
                .push(format!("{cue}|{:.3}|{:.3}", nx.clamp(0.0, 1.0), param));
        }
    }

    fn process_events(&mut self, events: &[SimEvent]) {
        let cols_f = self.chamber.cols as f32;
        for ev in events {
            match *ev {
                SimEvent::AtomBounced { x, y } => {
                    self.push_audio("bounce", x / cols_f, 1.0);
                    if self.edition == VisualEdition::Modern {
                        self.spawn_burst(x, y, 5, [0.25, 0.94, 1.0, 0.9], 4.5);
                        self.spawn_ring(x, y, [0.25, 0.94, 1.0, 0.55]);
                    }
                }
                SimEvent::WallStarted { col, row, .. } => {
                    let cx = col as f32 + 0.5;
                    let cy = row as f32 + 0.5;
                    self.push_audio("wall_start", cx / cols_f, 1.0);
                    if self.edition == VisualEdition::Modern {
                        self.spawn_burst(cx, cy, 10, [1.0, 0.75, 0.1, 0.95], 6.0);
                    }
                }
                SimEvent::WallAnchored { cells_sealed } => {
                    self.push_audio("wall_lock", 0.5, cells_sealed as f32);
                }
                SimEvent::WallShattered { x, y } => {
                    self.push_audio("shatter", x / cols_f, 1.0);
                    let count = if self.edition == VisualEdition::Modern {
                        28
                    } else {
                        10
                    };
                    self.spawn_burst(x, y, count, [1.0, 0.22, 0.34, 1.0], 11.0);
                    if self.edition == VisualEdition::Modern {
                        self.spawn_ring(x, y, [1.0, 0.22, 0.34, 0.9]);
                    }
                }
                SimEvent::AreaCaptured {
                    newly_captured,
                    cleared_ratio,
                } => {
                    self.push_audio(
                        "capture",
                        0.5,
                        cleared_ratio + newly_captured as f32 * 0.002,
                    );
                }
                SimEvent::LevelCleared { level, .. } => {
                    self.push_audio("level_clear", 0.5, level as f32);
                }
                SimEvent::TimeExpired { .. } => {
                    self.push_audio("timeout", 0.5, 1.0);
                    let cx = self.chamber.cols as f32 * 0.5;
                    let cy = self.chamber.rows as f32 * 0.5;
                    self.spawn_ring(cx, cy, [1.0, 0.25, 0.15, 0.95]);
                }
                SimEvent::GameOver => {
                    self.push_audio("game_over", 0.5, 1.0);
                }
            }
        }
    }

    fn spawn_ring(&mut self, x: f32, y: f32, color: [f32; 4]) {
        if self.sparks.len() < 384 {
            self.sparks.push(Spark {
                x,
                y,
                vx: 0.0,
                vy: 0.0,
                life: 0.28,
                max_life: 0.28,
                color,
                is_ring: true,
            });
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
                is_ring: false,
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

        let clear_color = match self.edition {
            VisualEdition::Modern => wgpu::Color {
                r: 0.018,
                g: 0.032,
                b: 0.075,
                a: 1.0,
            },
            VisualEdition::Classic | VisualEdition::Original => wgpu::Color {
                r: 0.08,
                g: 0.09,
                b: 0.11,
                a: 1.0,
            },
        };

        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("jazzbell-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear_color),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });

            pass.set_pipeline(&self.gpu.pipeline);
            pass.set_bind_group(0, &self.gpu.atlas_bind_group, &[]);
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

        let mut out = Vec::with_capacity(self.chamber.cols * self.chamber.rows + 160);
        let tile_row_base = match self.edition {
            VisualEdition::Classic => 0usize,
            VisualEdition::Original => 2usize,
            VisualEdition::Modern => 0usize,
        };

        // 1. Chamber grid cells
        for r in 0..self.chamber.rows {
            for c in 0..self.chamber.cols {
                match self.edition {
                    VisualEdition::Modern => {
                        let kind = match self.chamber.cell(c, r) {
                            Cell::Active => 0.0,
                            Cell::Captured => 1.0,
                            Cell::Wall => 2.0,
                        };
                        out.push(GpuInstance {
                            rect: to_ndc(c as f32, r as f32, 1.0, 1.0),
                            color: [1.0, 1.0, 1.0, 1.0],
                            extra: [kind, 0.0, 0.0, 0.0],
                        });
                    }
                    VisualEdition::Classic | VisualEdition::Original => {
                        let tile_col = match self.chamber.cell(c, r) {
                            Cell::Active => 0,
                            Cell::Captured => 1,
                            Cell::Wall => 2,
                        };
                        let (u0, v0) = SpriteAtlas::tile_uv(tile_col, tile_row_base);
                        out.push(GpuInstance {
                            rect: to_ndc(c as f32, r as f32, 1.0, 1.0),
                            color: [1.0, 1.0, 1.0, 1.0],
                            extra: [10.0, 0.0, u0, v0],
                        });
                    }
                }
            }
        }

        // 2. Aiming reticle / laser guide
        if self.chamber.rays.is_empty()
            && !self.chamber.level_cleared
            && !self.chamber.game_over
            && let Some((ac, ar)) = self.aim_cell
            && self.chamber.cell(ac, ar) == Cell::Active
        {
            match self.edition {
                VisualEdition::Modern => {
                    match self.chamber.orientation {
                        Orientation::Horizontal => {
                            out.push(GpuInstance {
                                rect: to_ndc(0.0, ar as f32 + 0.36, cols, 0.28),
                                color: [0.0, 0.94, 1.0, 0.22],
                                extra: [3.0, 0.0, 0.0, 0.0],
                            });
                        }
                        Orientation::Vertical => {
                            out.push(GpuInstance {
                                rect: to_ndc(ac as f32 + 0.36, 0.0, 0.28, rows),
                                color: [0.0, 0.94, 1.0, 0.22],
                                extra: [3.0, 0.0, 0.0, 0.0],
                            });
                        }
                    }
                    out.push(GpuInstance {
                        rect: to_ndc(ac as f32 + 0.15, ar as f32 + 0.15, 0.7, 0.7),
                        color: [1.0, 0.76, 0.05, 0.85],
                        extra: [5.0, 0.0, 0.0, 0.0],
                    });
                }
                VisualEdition::Classic | VisualEdition::Original => {
                    // Subtle 1992 Red/Blue directional guide + crisp pixel crosshair
                    match self.chamber.orientation {
                        Orientation::Horizontal => {
                            out.push(GpuInstance {
                                rect: to_ndc(0.0, ar as f32 + 0.42, ac as f32 + 0.5, 0.16),
                                color: [0.95, 0.15, 0.22, 0.28],
                                extra: [3.0, 0.0, 0.0, 0.0],
                            });
                            out.push(GpuInstance {
                                rect: to_ndc(
                                    ac as f32 + 0.5,
                                    ar as f32 + 0.42,
                                    cols - (ac as f32 + 0.5),
                                    0.16,
                                ),
                                color: [0.20, 0.45, 1.0, 0.28],
                                extra: [3.0, 0.0, 0.0, 0.0],
                            });
                        }
                        Orientation::Vertical => {
                            out.push(GpuInstance {
                                rect: to_ndc(ac as f32 + 0.42, 0.0, 0.16, ar as f32 + 0.5),
                                color: [0.95, 0.15, 0.22, 0.28],
                                extra: [3.0, 0.0, 0.0, 0.0],
                            });
                            out.push(GpuInstance {
                                rect: to_ndc(
                                    ac as f32 + 0.42,
                                    ar as f32 + 0.5,
                                    0.16,
                                    rows - (ar as f32 + 0.5),
                                ),
                                color: [0.20, 0.45, 1.0, 0.28],
                                extra: [3.0, 0.0, 0.0, 0.0],
                            });
                        }
                    }
                    let (u0, v0) = SpriteAtlas::tile_uv(5, 0);
                    out.push(GpuInstance {
                        rect: to_ndc(ac as f32, ar as f32, 1.0, 1.0),
                        color: [1.0, 1.0, 1.0, 1.0],
                        extra: [10.0, 0.0, u0, v0],
                    });
                }
            }
        }

        // 3. Active growing wall-splitter rays
        for ray in &self.chamber.rays {
            for (rc, rr) in ray.occupied_cells(self.chamber.cols, self.chamber.rows) {
                match self.edition {
                    VisualEdition::Modern => {
                        let beam_color = if ray.side == 0 {
                            [0.10, 0.94, 1.0, 0.96]
                        } else {
                            [1.0, 0.72, 0.12, 0.96]
                        };
                        out.push(GpuInstance {
                            rect: to_ndc(rc as f32 - 0.18, rr as f32 - 0.18, 1.36, 1.36),
                            color: [beam_color[0], beam_color[1], beam_color[2], 0.24],
                            extra: [5.0, 0.0, 0.0, 0.0],
                        });
                        out.push(GpuInstance {
                            rect: to_ndc(rc as f32 + 0.08, rr as f32 + 0.08, 0.84, 0.84),
                            color: beam_color,
                            extra: [3.0, 0.0, 0.0, 0.0],
                        });
                    }
                    VisualEdition::Classic | VisualEdition::Original => {
                        // Authentic 1992 Red (side 0) & Blue (side 1) pixel builder tiles!
                        let tile_col = if ray.side == 0 { 3 } else { 4 };
                        let (u0, v0) = SpriteAtlas::tile_uv(tile_col, tile_row_base);
                        out.push(GpuInstance {
                            rect: to_ndc(rc as f32, rr as f32, 1.0, 1.0),
                            color: [1.0, 1.0, 1.0, 1.0],
                            extra: [10.0, 0.0, u0, v0],
                        });
                    }
                }
            }
        }

        // 4. Bouncing Jezz-Atoms
        let aspect_y =
            (self.gpu.config.width as f32 / cols) / (self.gpu.config.height.max(1) as f32 / rows);
        for atom in &self.chamber.atoms {
            let rx = atom.radius * 1.04;
            let ry = rx * aspect_y.clamp(0.75, 1.35);

            match self.edition {
                VisualEdition::Modern => {
                    out.push(GpuInstance {
                        rect: to_ndc(atom.x - rx + 0.08, atom.y - ry + 0.10, rx * 2.0, ry * 2.0),
                        color: [0.01, 0.02, 0.05, 0.6],
                        extra: [5.0, 0.0, 0.0, 0.0],
                    });
                    out.push(GpuInstance {
                        rect: to_ndc(atom.x - rx, atom.y - ry, rx * 2.0, ry * 2.0),
                        color: [1.0, 1.0, 1.0, 1.0],
                        extra: [4.0, atom.phase, 0.0, 0.0],
                    });
                }
                VisualEdition::Classic | VisualEdition::Original => {
                    // Quantize rotation into 8 crisp pixel-art sprite frames
                    let norm_phase =
                        atom.phase.rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU;
                    let frame = ((norm_phase * 8.0).floor() as usize) & 7;
                    let (u0, v0) = SpriteAtlas::tile_uv(frame, tile_row_base + 1);
                    out.push(GpuInstance {
                        rect: to_ndc(atom.x - rx, atom.y - ry, rx * 2.0, ry * 2.0),
                        color: [1.0, 1.0, 1.0, 1.0],
                        extra: [10.0, 0.0, u0, v0],
                    });
                }
            }
        }

        // 5. Kinetic sparks & expanding shockwave rings
        for s in &self.sparks {
            let t = (s.life / s.max_life).clamp(0.0, 1.0);
            if s.is_ring {
                let r = 0.25 + (1.0 - t) * 1.45;
                out.push(GpuInstance {
                    rect: to_ndc(s.x - r, s.y - r, r * 2.0, r * 2.0),
                    color: [s.color[0], s.color[1], s.color[2], s.color[3] * t],
                    extra: [6.0, 0.0, 0.0, 0.0],
                });
            } else {
                let r = 0.24 * t + 0.06;
                out.push(GpuInstance {
                    rect: to_ndc(s.x - r, s.y - r, r * 2.0, r * 2.0),
                    color: [s.color[0], s.color[1], s.color[2], s.color[3] * t],
                    extra: [5.0, 0.0, 0.0, 0.0],
                });
            }
        }

        out
    }
}
