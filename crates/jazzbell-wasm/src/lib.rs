//! WebAssembly + `wgpu` (WebGPU + Compute Shader particles + Grid-Free Vector Slicing)
//! frontend for JazzBell v0.0.5.

pub mod atlas;

use atlas::SpriteAtlas;
#[cfg(target_arch = "wasm32")]
use atlas::{ATLAS_H, ATLAS_W};
use bytemuck::{Pod, Zeroable};
use jazzbell_extract::{BinaryFormat, DecodedBitmap, ExtractedWave, extract_from_bytes};
#[cfg(target_arch = "wasm32")]
use jazzbell_sim::Cell;
#[cfg(target_arch = "wasm32")]
use jazzbell_sim::planar::TrimmedBeam;
use jazzbell_sim::{Chamber, Orientation, PhysicsMode, SimEvent, SplitterMode};
use wasm_bindgen::prelude::*;
#[cfg(target_arch = "wasm32")]
use wgpu::util::DeviceExt;

pub use jazzbell_extract as extract;
pub use jazzbell_sim as sim;

#[cfg(target_arch = "wasm32")]
const MAX_INSTANCES: usize = 4096;
#[cfg(target_arch = "wasm32")]
const COMPUTE_PARTICLE_COUNT: u32 = 2048;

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

#[cfg(target_arch = "wasm32")]
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ComputeParams {
    sim: [f32; 4],
    burst: [f32; 4],
}

#[cfg(target_arch = "wasm32")]
struct GpuComputeParticles {
    pipeline: wgpu::ComputePipeline,
    bind_group: wgpu::BindGroup,
    params_buf: wgpu::Buffer,
    instance_buf: wgpu::Buffer,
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
    compute_particles: Option<GpuComputeParticles>,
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
    aim_pos: Option<[f32; 2]>,
    elapsed_time: f32,
    pending_burst: [f32; 3],
    compute_enabled: bool,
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
fn build_compute_particles(device: &wgpu::Device) -> GpuComputeParticles {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("jazzbell-compute-wgsl"),
        source: wgpu::ShaderSource::Wgsl(include_str!("compute.wgsl").into()),
    });

    let params_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("jazzbell-compute-params"),
        contents: bytemuck::bytes_of(&ComputeParams::zeroed()),
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
    });

    let state_bytes = vec![0u8; (COMPUTE_PARTICLE_COUNT as usize) * 32];
    let state_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("jazzbell-compute-states"),
        contents: &state_bytes,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
    });

    let inst_zeros = vec![GpuInstance::zeroed(); COMPUTE_PARTICLE_COUNT as usize];
    let instance_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("jazzbell-compute-instances"),
        contents: bytemuck::cast_slice(&inst_zeros),
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::VERTEX,
    });

    let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("jazzbell-compute-bgl"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: false },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: false },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
        ],
    });

    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("jazzbell-compute-bg"),
        layout: &bgl,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: params_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: state_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: instance_buf.as_entire_binding(),
            },
        ],
    });

    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("jazzbell-compute-layout"),
        bind_group_layouts: &[Some(&bgl)],
        immediate_size: 0,
    });

    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("jazzbell-compute-pipeline"),
        layout: Some(&layout),
        module: &shader,
        entry_point: Some("cs_main"),
        compilation_options: wgpu::PipelineCompilationOptions::default(),
        cache: None,
    });

    GpuComputeParticles {
        pipeline,
        bind_group,
        params_buf,
        instance_buf,
    }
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
    let is_webgpu = info.backend == wgpu::Backend::BrowserWebGpu && !use_downlevel_limits;
    let backend_label = match info.backend {
        wgpu::Backend::BrowserWebGpu => "WebGPU + Compute".to_string(),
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

    let compute_particles = if is_webgpu {
        Some(build_compute_particles(&device))
    } else {
        None
    };

    Ok(GpuState {
        surface,
        device,
        queue,
        config,
        pipeline,
        atlas_texture,
        atlas_bind_group,
        instance_buffer,
        compute_particles,
        backend_label,
    })
}

#[wasm_bindgen]
impl JazzBellEngine {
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
            aim_pos: None,
            elapsed_time: 0.0,
            pending_burst: [0.0, 0.0, 0.0],
            compute_enabled: true,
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

    pub fn has_compute_particles(&self) -> bool {
        #[cfg(target_arch = "wasm32")]
        {
            self.gpu.compute_particles.is_some()
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            false
        }
    }

    pub fn set_compute_particles_enabled(&mut self, enabled: bool) {
        self.compute_enabled = enabled;
    }

    pub fn set_game_mode(&mut self, mode: &str) {
        let new_edition = match mode {
            "classic" => VisualEdition::Classic,
            "original" => VisualEdition::Original,
            _ => VisualEdition::Modern,
        };
        let prev_physics = self.chamber.physics_mode;
        self.edition = new_edition;

        let target_physics = match new_edition {
            VisualEdition::Classic | VisualEdition::Original => {
                self.chamber.set_splitter_mode(SplitterMode::Standard);
                self.chamber.vortex_enabled = false;
                PhysicsMode::Classic1992 {
                    corner_bounce_fix: false,
                    atom_collisions: false,
                }
            }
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

    /// Configures v0.0.5 splitter mode (`"standard"`, `"quad"`, `"diagonal"`, or `"free"`).
    pub fn set_splitter_mode(&mut self, splitter: &str) {
        let target = match splitter {
            "quad" => SplitterMode::QuadCross,
            "diagonal" => SplitterMode::DiagonalSlash,
            "free" => SplitterMode::FreeAngle,
            _ => SplitterMode::Standard,
        };
        self.chamber.set_splitter_mode(target);
        self.sparks.clear();
    }

    pub fn splitter_mode(&self) -> String {
        match self.chamber.splitter_mode {
            SplitterMode::Standard => "standard".to_string(),
            SplitterMode::QuadCross => "quad".to_string(),
            SplitterMode::DiagonalSlash => "diagonal".to_string(),
            SplitterMode::FreeAngle => "free".to_string(),
        }
    }

    pub fn set_aim_angle_rad(&mut self, angle_rad: f32) {
        self.chamber.aim_angle_rad = angle_rad.rem_euclid(std::f32::consts::PI);
    }

    pub fn rotate_aim_angle_deg(&mut self, delta_deg: f32) -> String {
        let rad = self.chamber.aim_angle_rad + delta_deg.to_radians();
        self.chamber.aim_angle_rad = rad.rem_euclid(std::f32::consts::PI);
        self.orientation_badge()
    }

    pub fn set_vortex_enabled(&mut self, enabled: bool) {
        self.chamber.vortex_enabled = enabled;
    }

    pub fn is_vortex_enabled(&self) -> bool {
        self.chamber.vortex_enabled
    }

    pub fn orientation_badge(&self) -> String {
        match (self.chamber.splitter_mode, self.chamber.orientation) {
            (SplitterMode::Standard, Orientation::Horizontal) => "Horizontal ↔".to_string(),
            (SplitterMode::Standard, Orientation::Vertical) => "Vertical ↕".to_string(),
            (SplitterMode::QuadCross, _) => "Quad-Cross ✚".to_string(),
            (SplitterMode::DiagonalSlash, Orientation::Vertical) => "Slope 45° ╱".to_string(),
            (SplitterMode::DiagonalSlash, Orientation::Horizontal) => "Slope 135° ╲".to_string(),
            (SplitterMode::FreeAngle, _) => {
                let deg = self
                    .chamber
                    .aim_angle_rad
                    .to_degrees()
                    .rem_euclid(180.0)
                    .round() as i32;
                format!("Angle {deg}° ∠")
            }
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
        if self.chamber.splitter_mode == SplitterMode::FreeAngle {
            // Rotate by +30 degrees on toggle click / right-click / Space in FreeAngle mode
            return self.rotate_aim_angle_deg(30.0);
        }
        self.chamber.orientation = self.chamber.orientation.toggle();
        self.orientation_badge()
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

    pub fn set_physics_override(&mut self, mode: &str, corner_fix: bool, atom_collisions: bool) {
        self.chamber.physics_mode = match mode {
            "rapier" => {
                self.chamber.vortex_enabled = true;
                PhysicsMode::RapierChaos
            }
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
            self.aim_pos = None;
            return;
        }
        let gx = (nx * self.chamber.cols as f32).clamp(0.01, self.chamber.cols as f32 - 0.01);
        let gy = (ny * self.chamber.rows as f32).clamp(0.01, self.chamber.rows as f32 - 0.01);
        self.aim_pos = Some([gx, gy]);
    }

    pub fn fire_at_norm(&mut self, nx: f32, ny: f32) -> bool {
        if !(0.0..=1.0).contains(&nx) || !(0.0..=1.0).contains(&ny) {
            return false;
        }
        let gx = (nx * self.chamber.cols as f32).clamp(0.05, self.chamber.cols as f32 - 0.05);
        let gy = (ny * self.chamber.rows as f32).clamp(0.05, self.chamber.rows as f32 - 0.05);
        let events = self.chamber.fire_wall_at(gx, gy);
        let started = !events.is_empty();
        self.process_events(&events);
        started
    }

    pub fn restart_game(&mut self) {
        self.chamber.score = 0;
        self.chamber.start_level(1);
        self.sparks.clear();
        self.push_audio("new_level", 0.5, 1.0);
    }

    pub fn next_level(&mut self) {
        let target = if self.chamber.level_cleared {
            self.chamber.level + 1
        } else {
            self.chamber.level
        };
        self.chamber.start_level(target);
        self.sparks.clear();
        self.push_audio("new_level", 0.5, target as f32);
    }

    pub fn clear_imported_assets(&mut self) {
        self.extracted_bitmaps.clear();
        self.extracted_waves.clear();
        self.has_original_data = false;
        self.atlas.pack_original_bitmaps(&[]);
        #[cfg(target_arch = "wasm32")]
        upload_atlas_pixels(&self.gpu.queue, &self.gpu.atlas_texture, &self.atlas.rgba);
        self.imported_summary =
            "Freeware clean-room & modern assets ready (drop JEZZBALL.EXE + WAVs for Original mode)"
                .into();
    }

    pub fn import_asset_bytes(&mut self, filename: &str, bytes: &[u8]) -> Result<String, JsValue> {
        let short_name = filename
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(filename)
            .trim();
        let bundle = extract_from_bytes(bytes)
            .map_err(|e| JsValue::from_str(&format!("{short_name}: {e}")))?;

        let fmt_label = match bundle.format {
            BinaryFormat::Win16Ne => "Win16 NE",
            BinaryFormat::Win32Pe => "Win32 PE",
            BinaryFormat::RiffWave => "RIFF WAVE",
        };

        if !bundle.bitmaps.is_empty() {
            for mut bmp in bundle.bitmaps {
                bmp.id = format!("{short_name}: {}", bmp.id);
                if let Some(existing) = self
                    .extracted_bitmaps
                    .iter_mut()
                    .find(|b| b.id.eq_ignore_ascii_case(&bmp.id))
                {
                    *existing = bmp;
                } else {
                    self.extracted_bitmaps.push(bmp);
                }
            }
            self.atlas.pack_original_bitmaps(&self.extracted_bitmaps);
            #[cfg(target_arch = "wasm32")]
            upload_atlas_pixels(&self.gpu.queue, &self.gpu.atlas_texture, &self.atlas.rgba);
        }

        if !bundle.waves.is_empty() {
            if bundle.format == BinaryFormat::RiffWave {
                let wav = jazzbell_extract::ExtractedWave {
                    id: short_name.to_string(),
                    wav_bytes: bytes.to_vec(),
                };
                if let Some(existing) = self
                    .extracted_waves
                    .iter_mut()
                    .find(|w| w.id.eq_ignore_ascii_case(&wav.id))
                {
                    *existing = wav;
                } else {
                    self.extracted_waves.push(wav);
                }
            } else {
                for mut wav in bundle.waves {
                    wav.id = format!("{short_name}: {}", wav.id);
                    if let Some(existing) = self
                        .extracted_waves
                        .iter_mut()
                        .find(|w| w.id.eq_ignore_ascii_case(&wav.id))
                    {
                        *existing = wav;
                    } else {
                        self.extracted_waves.push(wav);
                    }
                }
            }
        }

        if !self.extracted_bitmaps.is_empty() || !self.extracted_waves.is_empty() {
            self.has_original_data = true;
        }

        let summary = format!(
            "{} ({}) — Total Original bundle: {} bitmaps/icons, {} WAV sounds",
            short_name,
            fmt_label,
            self.extracted_bitmaps.len(),
            self.extracted_waves.len()
        );
        self.imported_summary = format!(
            "{} original bitmaps/icons ({}-frame atom) & {} WAV sounds active",
            self.extracted_bitmaps.len(),
            self.atlas.original_atom_frames,
            self.extracted_waves.len()
        );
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

    /// Exports a full deterministic JSON memory snapshot and recent simulation trace log.
    pub fn export_debug_trace_json(&self) -> String {
        let edition = self.game_mode();
        let backend = self.backend_name();
        self.chamber.export_debug_trace_json(&edition, &backend)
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
        self.pending_burst[2] *= 0.82;
        if self.pending_burst[2] < 0.05 {
            self.pending_burst[2] = 0.0;
        }

        if !self.chamber.paused {
            self.elapsed_time += dt_sec.clamp(0.0, 0.05);
            let events = self.chamber.step(dt_sec);
            self.process_events(&events);
            self.step_sparks(dt_sec);
        }

        #[cfg(target_arch = "wasm32")]
        self.render_frame(if self.chamber.paused { 0.0 } else { dt_sec });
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
                        self.pending_burst = [x, y, 0.65];
                    }
                }
                SimEvent::WallStarted { col, row, .. } => {
                    let cx = col as f32 + 0.5;
                    let cy = row as f32 + 0.5;
                    self.push_audio("wall_start", cx / cols_f, 1.0);
                    if self.edition == VisualEdition::Modern {
                        self.spawn_burst(cx, cy, 10, [1.0, 0.75, 0.1, 0.95], 6.0);
                        self.pending_burst = [cx, cy, 1.0];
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
                        self.pending_burst = [x, y, 1.85];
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
                    self.pending_burst = [cx, cy, 1.6];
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
    fn render_frame(&mut self, dt_sec: f32) {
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

        let (tile_instances, fg_instances) = self.build_layered_instances();
        let total_cpu = (tile_instances.len() + fg_instances.len()).min(MAX_INSTANCES);
        let tile_count = tile_instances.len().min(MAX_INSTANCES);
        let fg_count = total_cpu.saturating_sub(tile_count);

        let mut combined = Vec::with_capacity(total_cpu);
        combined.extend_from_slice(&tile_instances[..tile_count]);
        combined.extend_from_slice(&fg_instances[..fg_count]);

        if !combined.is_empty() {
            self.gpu.queue.write_buffer(
                &self.gpu.instance_buffer,
                0,
                bytemuck::cast_slice(&combined),
            );
        }

        let run_compute = self.edition == VisualEdition::Modern
            && self.compute_enabled
            && self.gpu.compute_particles.is_some();

        if run_compute && let Some(ref comp) = self.gpu.compute_particles {
            let params = ComputeParams {
                sim: [
                    dt_sec.clamp(0.0, 0.05),
                    self.chamber.cols as f32,
                    self.chamber.rows as f32,
                    if self.chamber.vortex_enabled {
                        1.0
                    } else {
                        0.0
                    },
                ],
                burst: [
                    self.pending_burst[0],
                    self.pending_burst[1],
                    self.elapsed_time,
                    self.pending_burst[2],
                ],
            };
            self.gpu
                .queue
                .write_buffer(&comp.params_buf, 0, bytemuck::bytes_of(&params));
        }

        let mut encoder = self
            .gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("jazzbell-encoder"),
            });

        if run_compute && let Some(ref comp) = self.gpu.compute_particles {
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("jazzbell-particle-compute"),
                timestamp_writes: None,
            });
            cpass.set_pipeline(&comp.pipeline);
            cpass.set_bind_group(0, &comp.bind_group, &[]);
            cpass.dispatch_workgroups(COMPUTE_PARTICLE_COUNT.div_ceil(64), 1, 1);
        }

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

            if tile_count > 0 {
                pass.set_vertex_buffer(0, self.gpu.instance_buffer.slice(..));
                pass.draw(0..6, 0..(tile_count as u32));
            }

            if run_compute && let Some(ref comp) = self.gpu.compute_particles {
                pass.set_vertex_buffer(0, comp.instance_buf.slice(..));
                pass.draw(0..6, 0..COMPUTE_PARTICLE_COUNT);
            }

            if fg_count > 0 {
                pass.set_vertex_buffer(0, self.gpu.instance_buffer.slice(..));
                pass.draw(0..6, (tile_count as u32)..(total_cpu as u32));
            }
        }

        self.gpu.queue.submit(std::iter::once(encoder.finish()));
        self.gpu.queue.present(frame);
    }

    #[cfg(target_arch = "wasm32")]
    fn build_layered_instances(&self) -> (Vec<GpuInstance>, Vec<GpuInstance>) {
        let cols = self.chamber.cols as f32;
        let rows = self.chamber.rows as f32;
        let cw = 2.0 / cols;
        let ch = 2.0 / rows;
        let use_planar = self.chamber.splitter_mode.uses_planar_vector();

        let to_ndc = |gx: f32, gy: f32, gw: f32, gh: f32| -> [f32; 4] {
            [-1.0 + gx * cw, 1.0 - gy * ch, gw * cw, gh * ch]
        };
        let pt_ndc = |p: [f32; 2]| -> [f32; 2] { [-1.0 + p[0] * cw, 1.0 - p[1] * ch] };
        let push_trimmed =
            |out: &mut Vec<GpuInstance>, tb: TrimmedBeam, kind: f32, color: [f32; 4]| {
                out.push(GpuInstance {
                    rect: [
                        tb.start_mid[0],
                        tb.start_mid[1],
                        tb.end_mid[0],
                        tb.end_mid[1],
                    ],
                    color,
                    extra: [kind, tb.half_width, tb.da, tb.db],
                });
            };

        let mut tiles = Vec::with_capacity(self.chamber.cols * self.chamber.rows + 64);
        let mut fg = Vec::with_capacity(256);

        let tile_row_base = match self.edition {
            VisualEdition::Classic => 0usize,
            VisualEdition::Original => 2usize,
            VisualEdition::Modern => 0usize,
        };

        // 1. Background grid cells (pure active wallpaper in planar vector mode; stateful in grid mode)
        for r in 0..self.chamber.rows {
            for c in 0..self.chamber.cols {
                let cell_state = if use_planar {
                    Cell::Active
                } else {
                    self.chamber.cell(c, r)
                };
                match self.edition {
                    VisualEdition::Modern => {
                        let kind = match cell_state {
                            Cell::Active => 0.0,
                            Cell::Captured => 1.0,
                            Cell::Wall => 2.0,
                        };
                        tiles.push(GpuInstance {
                            rect: to_ndc(c as f32, r as f32, 1.0, 1.0),
                            color: [1.0, 1.0, 1.0, 1.0],
                            extra: [kind, 0.0, 0.0, 0.0],
                        });
                    }
                    VisualEdition::Classic | VisualEdition::Original => {
                        let tile_col = match cell_state {
                            Cell::Active => 0,
                            Cell::Captured => 1,
                            Cell::Wall => 2,
                        };
                        let (u0, v0) = SpriteAtlas::tile_uv(tile_col, tile_row_base);
                        tiles.push(GpuInstance {
                            rect: to_ndc(c as f32, r as f32, 1.0, 1.0),
                            color: [1.0, 1.0, 1.0, 1.0],
                            extra: [10.0, 0.0, u0, v0],
                        });
                    }
                }
            }
        }

        // 1b. In planar vector mode, draw seamless ear-clipped captured polygon triangles right over captured zones
        // (placed in `fg` so GPU compute particles stay masked behind captured regions!)
        if use_planar {
            let classic_fill = if self.edition == VisualEdition::Modern {
                0.0
            } else {
                1.0
            };
            for tri in &self.chamber.planar.captured_tris {
                let a = pt_ndc(tri[0]);
                let b = pt_ndc(tri[1]);
                let c = pt_ndc(tri[2]);
                fg.push(GpuInstance {
                    rect: [a[0], a[1], b[0], b[1]],
                    color: [classic_fill, cols, rows, 1.0],
                    extra: [9.0, 0.0, c[0], c[1]],
                });
            }

            // Unified zero-overlap 2D CSG solid wall bulkhead mesh + anti-aliased mitered perimeter bevel
            for tri in &self.chamber.planar.wall_tris {
                let a = pt_ndc(tri[0]);
                let b = pt_ndc(tri[1]);
                let c = pt_ndc(tri[2]);
                fg.push(GpuInstance {
                    rect: [a[0], a[1], b[0], b[1]],
                    color: [classic_fill, cols, rows, 1.0],
                    extra: [14.0, 0.0, c[0], c[1]],
                });
            }
            for rq in &self.chamber.planar.wall_rim_quads {
                fg.push(GpuInstance {
                    rect: [rq.a_outer[0], rq.a_outer[1], rq.b_outer[0], rq.b_outer[1]],
                    color: [rq.b_inner[0], rq.b_inner[1], rq.a_inner[0], rq.a_inner[1]],
                    extra: [15.0, classic_fill, rq.top_left_light, 0.0],
                });
            }
        }

        // 2. Quantum Vortex Anomaly
        if self.chamber.vortex_enabled {
            let vr = 3.4;
            fg.push(GpuInstance {
                rect: to_ndc(cols * 0.5 - vr, rows * 0.5 - vr, vr * 2.0, vr * 2.0),
                color: [1.0, 1.0, 1.0, 1.0],
                extra: [7.0, self.elapsed_time, 0.0, 0.0],
            });
        }

        // 3. Aiming reticle / smooth vector laser sight
        if !self.chamber.has_active_rays()
            && !self.chamber.level_cleared
            && !self.chamber.game_over
            && let Some([gx, gy]) = self.aim_pos
        {
            if use_planar {
                let angle = self.chamber.active_vector_angle_rad();
                if let Some((snapped_origin, tb)) =
                    self.chamber
                        .planar
                        .preview_trimmed_beam([gx, gy], angle, 0.12)
                {
                    // Exact 0.24-cell wide zero-overlap cyan guide + 0.70x0.70 amber reticle on snapped origin
                    push_trimmed(&mut fg, tb, 11.0, [0.0, 0.94, 1.0, 0.24]);
                    fg.push(GpuInstance {
                        rect: to_ndc(
                            snapped_origin[0] - 0.35,
                            snapped_origin[1] - 0.35,
                            0.70,
                            0.70,
                        ),
                        color: [1.0, 0.76, 0.05, 0.85],
                        extra: [5.0, 0.0, 0.0, 0.0],
                    });
                }
            } else {
                let ac = (gx.floor().max(0.0) as usize).min(self.chamber.cols - 1);
                let ar = (gy.floor().max(0.0) as usize).min(self.chamber.rows - 1);
                if self.chamber.cell(ac, ar) == Cell::Active {
                    match self.chamber.splitter_mode {
                        SplitterMode::Standard => match self.chamber.orientation {
                            Orientation::Horizontal => {
                                fg.push(GpuInstance {
                                    rect: to_ndc(0.0, ar as f32 + 0.38, cols, 0.24),
                                    color: [0.0, 0.94, 1.0, 0.24],
                                    extra: [3.0, 0.0, 0.0, 0.0],
                                });
                            }
                            Orientation::Vertical => {
                                fg.push(GpuInstance {
                                    rect: to_ndc(ac as f32 + 0.38, 0.0, 0.24, rows),
                                    color: [0.0, 0.94, 1.0, 0.24],
                                    extra: [3.0, 0.0, 0.0, 0.0],
                                });
                            }
                        },
                        SplitterMode::QuadCross => {
                            fg.push(GpuInstance {
                                rect: to_ndc(0.0, ar as f32 + 0.38, cols, 0.24),
                                color: [0.0, 0.94, 1.0, 0.22],
                                extra: [3.0, 0.0, 0.0, 0.0],
                            });
                            fg.push(GpuInstance {
                                rect: to_ndc(ac as f32 + 0.38, 0.0, 0.24, rows),
                                color: [1.0, 0.72, 0.12, 0.22],
                                extra: [3.0, 0.0, 0.0, 0.0],
                            });
                        }
                        SplitterMode::DiagonalSlash | SplitterMode::FreeAngle => {}
                    }

                    if self.edition == VisualEdition::Modern {
                        fg.push(GpuInstance {
                            rect: to_ndc(ac as f32 + 0.15, ar as f32 + 0.15, 0.7, 0.7),
                            color: [1.0, 0.76, 0.05, 0.85],
                            extra: [5.0, 0.0, 0.0, 0.0],
                        });
                    } else {
                        let (u0, v0) = SpriteAtlas::tile_uv(5, 0);
                        fg.push(GpuInstance {
                            rect: to_ndc(ac as f32, ar as f32, 1.0, 1.0),
                            color: [1.0, 1.0, 1.0, 1.0],
                            extra: [10.0, 0.0, u0, v0],
                        });
                    }
                }
            }
        }

        // 4. Active growing wall-splitter rays (90-degree flat ends, zero overlap at origin or target walls)
        if use_planar {
            for vray in &self.chamber.planar.active_rays {
                let col = match (self.edition, vray.side) {
                    (VisualEdition::Modern, 0) => [0.10, 0.94, 1.0, 0.96],
                    (VisualEdition::Modern, _) => [1.0, 0.72, 0.12, 0.96],
                    (_, 0) => [0.88, 0.04, 0.14, 0.98],
                    (_, _) => [0.08, 0.28, 0.88, 0.98],
                };
                if self.edition == VisualEdition::Modern
                    && let Some(halo_tb) = self.chamber.planar.trimmed_active_ray_beam(vray, 0.68)
                {
                    push_trimmed(&mut fg, halo_tb, 13.0, [col[0], col[1], col[2], 0.24]);
                }
                let core_hw = if self.edition == VisualEdition::Modern {
                    0.42
                } else {
                    0.50
                };
                if let Some(core_tb) = self.chamber.planar.trimmed_active_ray_beam(vray, core_hw) {
                    push_trimmed(&mut fg, core_tb, 11.0, col);
                }
            }
        } else {
            for ray in &self.chamber.rays {
                for (rc, rr) in ray.occupied_cells(self.chamber.cols, self.chamber.rows) {
                    match self.edition {
                        VisualEdition::Modern => {
                            let beam_color = if ray.side == 0 {
                                [0.10, 0.94, 1.0, 0.96]
                            } else {
                                [1.0, 0.72, 0.12, 0.96]
                            };
                            fg.push(GpuInstance {
                                rect: to_ndc(rc as f32 - 0.18, rr as f32 - 0.18, 1.36, 1.36),
                                color: [beam_color[0], beam_color[1], beam_color[2], 0.24],
                                extra: [5.0, 0.0, 0.0, 0.0],
                            });
                            fg.push(GpuInstance {
                                rect: to_ndc(rc as f32 + 0.08, rr as f32 + 0.08, 0.84, 0.84),
                                color: beam_color,
                                extra: [3.0, 0.0, 0.0, 0.0],
                            });
                        }
                        VisualEdition::Classic | VisualEdition::Original => {
                            let tile_col = if ray.side == 0 { 3 } else { 4 };
                            let (u0, v0) = SpriteAtlas::tile_uv(tile_col, tile_row_base);
                            fg.push(GpuInstance {
                                rect: to_ndc(rc as f32, rr as f32, 1.0, 1.0),
                                color: [1.0, 1.0, 1.0, 1.0],
                                extra: [10.0, 0.0, u0, v0],
                            });
                        }
                    }
                }
            }
        }

        // 5. Bouncing Jezz-Atoms
        let aspect_y =
            (self.gpu.config.width as f32 / cols) / (self.gpu.config.height.max(1) as f32 / rows);
        for atom in &self.chamber.atoms {
            let rx = atom.radius * 1.04;
            let ry = rx * aspect_y.clamp(0.75, 1.35);

            match self.edition {
                VisualEdition::Modern => {
                    let stripe_tint = if atom.mass_scale > 1.5 {
                        [1.0, 0.42, 0.06, 1.0]
                    } else if atom.mass_scale < 0.8 {
                        [0.08, 0.78, 1.0, 1.0]
                    } else {
                        [0.92, 0.04, 0.18, 1.0]
                    };
                    fg.push(GpuInstance {
                        rect: to_ndc(atom.x - rx + 0.08, atom.y - ry + 0.10, rx * 2.0, ry * 2.0),
                        color: [0.01, 0.02, 0.05, 0.6],
                        extra: [5.0, 0.0, 0.0, 0.0],
                    });
                    fg.push(GpuInstance {
                        rect: to_ndc(atom.x - rx, atom.y - ry, rx * 2.0, ry * 2.0),
                        color: stripe_tint,
                        extra: [4.0, atom.phase, 0.0, 0.0],
                    });
                }
                VisualEdition::Classic | VisualEdition::Original => {
                    let norm_phase =
                        atom.phase.rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU;
                    let frame_count = if self.edition == VisualEdition::Original {
                        self.atlas.original_atom_frames.max(1)
                    } else {
                        8
                    };
                    let frame = ((norm_phase * frame_count as f32).floor() as usize) % frame_count;
                    let (u0, v0) = SpriteAtlas::tile_uv(frame, tile_row_base + 1);
                    fg.push(GpuInstance {
                        rect: to_ndc(atom.x - rx, atom.y - ry, rx * 2.0, ry * 2.0),
                        color: [1.0, 1.0, 1.0, 1.0],
                        extra: [10.0, 0.0, u0, v0],
                    });
                }
            }
        }

        // 6. Kinetic sparks & shockwave rings
        for s in &self.sparks {
            let t = (s.life / s.max_life).clamp(0.0, 1.0);
            if s.is_ring {
                let r = 0.25 + (1.0 - t) * 1.45;
                fg.push(GpuInstance {
                    rect: to_ndc(s.x - r, s.y - r, r * 2.0, r * 2.0),
                    color: [s.color[0], s.color[1], s.color[2], s.color[3] * t],
                    extra: [6.0, 0.0, 0.0, 0.0],
                });
            } else {
                let r = 0.24 * t + 0.06;
                fg.push(GpuInstance {
                    rect: to_ndc(s.x - r, s.y - r, r * 2.0, r * 2.0),
                    color: [s.color[0], s.color[1], s.color[2], s.color[3] * t],
                    extra: [5.0, 0.0, 0.0, 0.0],
                });
            }
        }

        (tiles, fg)
    }
}
