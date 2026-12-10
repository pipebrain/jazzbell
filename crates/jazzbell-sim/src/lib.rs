//! Core JazzBell chamber logic, grid-free planar vector polygon slicing,
//! expanded splitter game modes, and pluggable physics engines
//! (`Classic1992`, `ModernArcade`, and `RapierChaos` powered by `rapier2d`).

pub mod planar;

use std::collections::VecDeque;

use planar::{PlanarArena, Pt, dist_and_closest_on_obb, shape_net_area};
use rapier2d::dynamics::{CoefficientCombineRule, RigidBodyBuilder, RigidBodyHandle};
use rapier2d::geometry::{ColliderBuilder, ColliderHandle};
use rapier2d::math::Vector;
use rapier2d::pipeline::PhysicsWorld;

pub const DEFAULT_COLS: usize = 28;
pub const DEFAULT_ROWS: usize = 20;
pub const CLEAR_TARGET_RATIO: f32 = 0.75;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cell {
    Active,
    Wall,
    Captured,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Orientation {
    Horizontal,
    Vertical,
}

impl Orientation {
    pub fn toggle(self) -> Self {
        match self {
            Self::Horizontal => Self::Vertical,
            Self::Vertical => Self::Horizontal,
        }
    }
}

/// Wall-builder rulesets (grid-aligned orthogonal modes + grid-free continuous vector modes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SplitterMode {
    /// Classic 2-way orthogonal (`↔` Horizontal or `↕` Vertical) on the `28x20` grid.
    #[default]
    Standard,
    /// 4-way simultaneous orthogonal cross splitter (`✚`: Left + Right + Up + Down).
    QuadCross,
    /// Smooth grid-free continuous `45°` / `135°` vector polygon slicer (`╱` or `╲`).
    DiagonalSlash,
    /// Smooth grid-free continuous `360°` arbitrary-angle vector polygon slicer (`0..2π`).
    FreeAngle,
}

impl SplitterMode {
    #[inline]
    pub fn uses_planar_vector(self) -> bool {
        matches!(self, Self::DiagonalSlash | Self::FreeAngle)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RayDir {
    Left,
    Right,
    Up,
    Down,
}

impl RayDir {
    pub fn step(self) -> (isize, isize) {
        match self {
            Self::Left => (-1, 0),
            Self::Right => (1, 0),
            Self::Up => (0, -1),
            Self::Down => (0, 1),
        }
    }
}

#[derive(Debug, Clone)]
pub struct WallRay {
    pub origin_col: usize,
    pub origin_row: usize,
    pub dir: RayDir,
    pub side: u8,
    pub extent_cells: f32,
}

impl WallRay {
    pub fn occupied_cells(&self, cols: usize, rows: usize) -> Vec<(usize, usize)> {
        let steps = self.extent_cells.floor().max(0.0) as usize;
        let (dx, dy) = self.dir.step();
        let mut cells = Vec::with_capacity(steps + 1);

        for i in 0..=steps {
            let cx = self.origin_col as isize + dx * i as isize;
            let cy = self.origin_row as isize + dy * i as isize;
            if cx < 0 || cy < 0 || (cx as usize) >= cols || (cy as usize) >= rows {
                break;
            }
            cells.push((cx as usize, cy as usize));
        }
        cells
    }
}

#[derive(Debug, Clone)]
pub struct Atom {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub radius: f32,
    pub mass_scale: f32,
    pub phase: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicsMode {
    Classic1992 {
        corner_bounce_fix: bool,
        atom_collisions: bool,
    },
    ModernArcade,
    RapierChaos,
}

impl Default for PhysicsMode {
    fn default() -> Self {
        Self::Classic1992 {
            corner_bounce_fix: true,
            atom_collisions: true,
        }
    }
}

#[derive(Debug, Clone)]
pub enum SimEvent {
    AtomBounced {
        x: f32,
        y: f32,
    },
    WallStarted {
        col: usize,
        row: usize,
        orientation: Orientation,
    },
    WallAnchored {
        cells_sealed: usize,
    },
    WallShattered {
        x: f32,
        y: f32,
    },
    AreaCaptured {
        newly_captured: usize,
        cleared_ratio: f32,
    },
    LevelCleared {
        level: u32,
        score_bonus: u32,
    },
    TimeExpired {
        lives_left: u32,
        spawned_hazard: bool,
    },
    GameOver,
}

struct RapierState {
    world: PhysicsWorld,
    atom_bodies: Vec<RigidBodyHandle>,
    wall_colliders: Vec<ColliderHandle>,
    wall_body: RigidBodyHandle,
}

const MAX_TRACE_ENTRIES: usize = 96;

pub struct Chamber {
    pub cols: usize,
    pub rows: usize,
    pub cells: Vec<Cell>,
    pub atoms: Vec<Atom>,
    pub rays: Vec<WallRay>,
    pub planar: PlanarArena,
    pub orientation: Orientation,
    pub splitter_mode: SplitterMode,
    /// Continuous aiming angle in radians for `SplitterMode::FreeAngle`.
    pub aim_angle_rad: f32,
    pub physics_mode: PhysicsMode,
    pub vortex_enabled: bool,
    pub level: u32,
    pub lives: u32,
    pub score: u32,
    pub time_remaining: f32,
    pub paused: bool,
    pub level_cleared: bool,
    pub game_over: bool,
    pub sim_tick: u64,
    pub trace_log: VecDeque<String>,
    rng_state: u64,
    rapier: Option<RapierState>,
}

impl Chamber {
    pub fn new(level: u32, physics_mode: PhysicsMode) -> Self {
        let mut chamber = Self {
            cols: DEFAULT_COLS,
            rows: DEFAULT_ROWS,
            cells: vec![Cell::Active; DEFAULT_COLS * DEFAULT_ROWS],
            atoms: Vec::new(),
            rays: Vec::new(),
            planar: PlanarArena::new(DEFAULT_COLS as f32, DEFAULT_ROWS as f32),
            orientation: Orientation::Vertical,
            splitter_mode: SplitterMode::Standard,
            aim_angle_rad: -std::f32::consts::FRAC_PI_6, // -30 deg initial free-angle
            physics_mode,
            vortex_enabled: physics_mode == PhysicsMode::RapierChaos,
            level: level.max(1),
            lives: 2,
            score: 0,
            time_remaining: 120.0,
            paused: false,
            level_cleared: false,
            game_over: false,
            sim_tick: 0,
            trace_log: VecDeque::with_capacity(MAX_TRACE_ENTRIES),
            rng_state: 0x9E37_79B9_7F4A_7C15 ^ (level as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9),
            rapier: None,
        };
        chamber.start_level(level.max(1));
        chamber
    }

    pub fn push_trace(&mut self, msg: String) {
        if self.trace_log.len() >= MAX_TRACE_ENTRIES {
            self.trace_log.pop_front();
        }
        self.trace_log
            .push_back(format!("t={} {}", self.sim_tick, msg));
    }

    fn next_rand_f32(&mut self) -> f32 {
        self.rng_state = self.rng_state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.rng_state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        ((z >> 40) as u32) as f32 / ((1u32 << 24) as f32)
    }

    pub fn active_vector_angle_rad(&self) -> f32 {
        match self.splitter_mode {
            SplitterMode::DiagonalSlash => match self.orientation {
                Orientation::Vertical => -std::f32::consts::FRAC_PI_4, // `╱` (-45 deg in +Y-down)
                Orientation::Horizontal => std::f32::consts::FRAC_PI_4, // `╲` (+45 deg in +Y-down)
            },
            SplitterMode::FreeAngle => self.aim_angle_rad,
            SplitterMode::Standard => match self.orientation {
                Orientation::Horizontal => 0.0,
                Orientation::Vertical => std::f32::consts::FRAC_PI_2,
            },
            SplitterMode::QuadCross => 0.0,
        }
    }

    pub fn set_splitter_mode(&mut self, mode: SplitterMode) {
        let was_planar = self.splitter_mode.uses_planar_vector();
        let now_planar = mode.uses_planar_vector();
        self.splitter_mode = mode;
        self.push_trace(format!("set_splitter mode={mode:?}"));
        if was_planar != now_planar {
            // Reset board geometry cleanly when switching between grid tiles and continuous vector polygons
            self.start_level(self.level);
        }
    }

    pub fn start_level(&mut self, level: u32) {
        self.level = level.clamp(1, 50);
        self.cells.fill(Cell::Active);
        self.rays.clear();
        self.planar.reset();
        self.atoms.clear();
        self.paused = false;
        self.level_cleared = false;
        self.game_over = false;

        let atom_count = (self.level as usize + 1).min(50);
        self.lives = atom_count as u32;
        self.time_remaining = 95.0 + (self.level as f32) * 25.0;
        self.push_trace(format!(
            "start_level level={} splitter={:?} physics={:?} atoms={}",
            self.level, self.splitter_mode, self.physics_mode, atom_count
        ));

        let base_speed = 9.2;
        for i in 0..atom_count {
            let x = 2.5 + self.next_rand_f32() * (self.cols as f32 - 5.0);
            let y = 2.5 + self.next_rand_f32() * (self.rows as f32 - 5.0);

            let (radius, mass_scale) = if self.physics_mode == PhysicsMode::RapierChaos {
                match i % 3 {
                    0 => (0.60, 2.8),
                    1 => (0.34, 0.6),
                    _ => (0.44, 1.0),
                }
            } else {
                (0.44, 1.0)
            };

            let (vx, vy) = match self.physics_mode {
                PhysicsMode::Classic1992 { .. } if !self.splitter_mode.uses_planar_vector() => {
                    let sx = if self.next_rand_f32() < 0.5 {
                        -1.0
                    } else {
                        1.0
                    };
                    let sy = if self.next_rand_f32() < 0.5 {
                        -1.0
                    } else {
                        1.0
                    };
                    (sx * base_speed, sy * base_speed)
                }
                _ => {
                    let base_angle = (0.35 + self.next_rand_f32() * 0.85)
                        + (i % 4) as f32 * std::f32::consts::FRAC_PI_2;
                    let speed = if mass_scale > 1.5 {
                        base_speed * 1.05
                    } else if mass_scale < 0.8 {
                        base_speed * 1.52
                    } else {
                        base_speed * 1.32
                    };
                    (base_angle.cos() * speed, base_angle.sin() * speed)
                }
            };

            self.atoms.push(Atom {
                x,
                y,
                vx,
                vy,
                radius,
                mass_scale,
                phase: i as f32 * 1.1,
            });
        }

        if self.physics_mode == PhysicsMode::RapierChaos {
            self.rebuild_rapier_world();
        } else {
            self.rapier = None;
        }
    }

    fn rebuild_rapier_world(&mut self) {
        let mut world = PhysicsWorld::default();
        world.gravity = Vector::ZERO;

        let wall_body = world.bodies.insert(RigidBodyBuilder::fixed());
        let cols_f = self.cols as f32;
        let rows_f = self.rows as f32;
        let thick = 2.0;

        for (cx, cy, hx, hy) in [
            (cols_f * 0.5, -thick, cols_f * 0.5 + thick * 2.0, thick),
            (
                cols_f * 0.5,
                rows_f + thick,
                cols_f * 0.5 + thick * 2.0,
                thick,
            ),
            (-thick, rows_f * 0.5, thick, rows_f * 0.5 + thick * 2.0),
            (
                cols_f + thick,
                rows_f * 0.5,
                thick,
                rows_f * 0.5 + thick * 2.0,
            ),
        ] {
            let col = ColliderBuilder::cuboid(hx, hy)
                .translation(Vector::new(cx, cy))
                .restitution(1.0)
                .friction(0.0)
                .restitution_combine_rule(CoefficientCombineRule::Max)
                .friction_combine_rule(CoefficientCombineRule::Min);
            world
                .colliders
                .insert_with_parent(col, wall_body, &mut world.bodies);
        }

        let mut atom_bodies = Vec::with_capacity(self.atoms.len());
        for atom in &self.atoms {
            let rb = RigidBodyBuilder::dynamic()
                .translation(Vector::new(atom.x, atom.y))
                .linvel(Vector::new(atom.vx, atom.vy))
                .linear_damping(0.0)
                .angular_damping(0.0)
                .ccd_enabled(true)
                .can_sleep(false);
            let col = ColliderBuilder::ball(atom.radius)
                .density(atom.mass_scale)
                .restitution(1.0)
                .friction(0.0)
                .restitution_combine_rule(CoefficientCombineRule::Max)
                .friction_combine_rule(CoefficientCombineRule::Min);
            let (bh, _) = world.insert(rb, col);
            atom_bodies.push(bh);
        }

        self.rapier = Some(RapierState {
            world,
            atom_bodies,
            wall_colliders: Vec::new(),
            wall_body,
        });
        self.sync_rapier_wall_colliders();
    }

    fn sync_rapier_wall_colliders(&mut self) {
        let use_planar = self.splitter_mode.uses_planar_vector();
        let Some(ref mut rs) = self.rapier else {
            return;
        };

        for ch in rs.wall_colliders.drain(..) {
            rs.world.colliders.remove(
                ch,
                &mut rs.world.islands,
                &mut rs.world.bodies,
                &mut rs.world.soft_bodies,
                true,
            );
        }

        if use_planar {
            // Closed watertight 2D polygon boundary polylines for every active CSG chamber & floating island!
            if !self.planar.wall_shapes.is_empty() {
                for shape in &self.planar.active_shapes {
                    for contour in shape {
                        let n = contour.len();
                        if n < 3 {
                            continue;
                        }
                        let verts: Vec<Vector> =
                            contour.iter().map(|p| Vector::new(p[0], p[1])).collect();
                        let indices: Vec<[u32; 2]> =
                            (0..n).map(|i| [i as u32, ((i + 1) % n) as u32]).collect();
                        let col = ColliderBuilder::polyline(verts, Some(indices))
                            .restitution(1.0)
                            .friction(0.0)
                            .restitution_combine_rule(CoefficientCombineRule::Max)
                            .friction_combine_rule(CoefficientCombineRule::Min);
                        let handle = rs.world.colliders.insert_with_parent(
                            col,
                            rs.wall_body,
                            &mut rs.world.bodies,
                        );
                        rs.wall_colliders.push(handle);
                    }
                }
            }
            return;
        }

        for r in 0..self.rows {
            let mut c = 0;
            while c < self.cols {
                if matches!(self.cells[r * self.cols + c], Cell::Wall | Cell::Captured) {
                    let start_c = c;
                    while c < self.cols
                        && matches!(self.cells[r * self.cols + c], Cell::Wall | Cell::Captured)
                    {
                        c += 1;
                    }
                    let span = (c - start_c) as f32;
                    let cx = start_c as f32 + span * 0.5;
                    let cy = r as f32 + 0.5;
                    let col = ColliderBuilder::cuboid(span * 0.5, 0.5)
                        .translation(Vector::new(cx, cy))
                        .restitution(1.0)
                        .friction(0.0)
                        .restitution_combine_rule(CoefficientCombineRule::Max)
                        .friction_combine_rule(CoefficientCombineRule::Min);
                    let handle = rs.world.colliders.insert_with_parent(
                        col,
                        rs.wall_body,
                        &mut rs.world.bodies,
                    );
                    rs.wall_colliders.push(handle);
                } else {
                    c += 1;
                }
            }
        }
    }

    #[inline]
    pub fn cell(&self, col: usize, row: usize) -> Cell {
        self.cells[row * self.cols + col]
    }

    #[inline]
    pub fn set_cell(&mut self, col: usize, row: usize, val: Cell) {
        self.cells[row * self.cols + col] = val;
    }

    pub fn is_solid(&self, col: isize, row: isize) -> bool {
        if col < 0 || row < 0 || col >= self.cols as isize || row >= self.rows as isize {
            return true;
        }
        matches!(
            self.cell(col as usize, row as usize),
            Cell::Wall | Cell::Captured
        )
    }

    pub fn cleared_ratio(&self) -> f32 {
        if self.splitter_mode.uses_planar_vector() {
            return self.planar.cleared_ratio;
        }
        let cleared = self
            .cells
            .iter()
            .filter(|&&c| matches!(c, Cell::Wall | Cell::Captured))
            .count();
        cleared as f32 / (self.cols * self.rows) as f32
    }

    pub fn has_active_rays(&self) -> bool {
        if self.splitter_mode.uses_planar_vector() {
            !self.planar.active_rays.is_empty()
        } else {
            !self.rays.is_empty()
        }
    }

    /// Fires wall splitter rays at continuous chamber coordinates `(gx, gy)`.
    pub fn fire_wall_at(&mut self, gx: f32, gy: f32) -> Vec<SimEvent> {
        let mut events = Vec::new();
        if self.paused || self.game_over || self.level_cleared || self.has_active_rays() {
            return events;
        }

        if self.splitter_mode.uses_planar_vector() {
            let angle = self.active_vector_angle_rad();
            let snapped = self.planar.resolve_launch_origin([gx, gy], angle);
            if self.planar.fire_sloped_wall([gx, gy], angle) {
                if let Some(sp) = snapped {
                    self.push_trace(format!(
                        "fire_planar raw=({gx:.2},{gy:.2}) snapped=({:.2},{:.2}) deg={:.1} rays={}",
                        sp[0],
                        sp[1],
                        angle.to_degrees(),
                        self.planar.active_rays.len()
                    ));
                }
                let col = (gx.floor().max(0.0) as usize).min(self.cols - 1);
                let row = (gy.floor().max(0.0) as usize).min(self.rows - 1);
                events.push(SimEvent::WallStarted {
                    col,
                    row,
                    orientation: self.orientation,
                });
            }
            return events;
        }

        let col = (gx.floor().max(0.0) as usize).min(self.cols - 1);
        let row = (gy.floor().max(0.0) as usize).min(self.rows - 1);
        self.fire_wall(col, row)
    }

    /// Fires orthogonal grid wall splitter rays from `(col, row)` (or centers on cell in vector mode).
    pub fn fire_wall(&mut self, col: usize, row: usize) -> Vec<SimEvent> {
        if self.splitter_mode.uses_planar_vector() {
            return self.fire_wall_at(col as f32 + 0.5, row as f32 + 0.5);
        }

        let mut events = Vec::new();
        if self.paused || self.game_over || self.level_cleared || !self.rays.is_empty() {
            return events;
        }
        if col >= self.cols || row >= self.rows || self.cell(col, row) != Cell::Active {
            return events;
        }

        let specs: &[(RayDir, u8, bool)] = match (self.splitter_mode, self.orientation) {
            (SplitterMode::Standard, Orientation::Horizontal) => {
                &[(RayDir::Left, 0, true), (RayDir::Right, 1, false)]
            }
            (SplitterMode::Standard, Orientation::Vertical) => {
                &[(RayDir::Up, 0, true), (RayDir::Down, 1, false)]
            }
            (SplitterMode::QuadCross, _) => &[
                (RayDir::Up, 0, true),
                (RayDir::Down, 1, false),
                (RayDir::Left, 0, false),
                (RayDir::Right, 1, false),
            ],
            (SplitterMode::DiagonalSlash | SplitterMode::FreeAngle, _) => &[],
        };

        for &(dir, side, include_origin) in specs {
            let (sc, sr) = if include_origin {
                (col as isize, row as isize)
            } else {
                let (dx, dy) = dir.step();
                (col as isize + dx, row as isize + dy)
            };
            if !self.is_solid(sc, sr) {
                self.rays.push(WallRay {
                    origin_col: sc as usize,
                    origin_row: sr as usize,
                    dir,
                    side,
                    extent_cells: 0.25,
                });
            }
        }

        if !self.rays.is_empty() {
            self.push_trace(format!(
                "fire_grid cell=({col},{row}) orient={:?} mode={:?} rays={}",
                self.orientation,
                self.splitter_mode,
                self.rays.len()
            ));
            events.push(SimEvent::WallStarted {
                col,
                row,
                orientation: self.orientation,
            });
        }
        events
    }

    pub fn step(&mut self, dt: f32) -> Vec<SimEvent> {
        let mut events = Vec::new();
        if self.paused || self.game_over || self.level_cleared {
            return events;
        }
        self.sim_tick += 1;

        let clamped_dt = dt.clamp(0.0, 0.05);
        let prev_time = self.time_remaining;
        self.time_remaining = (self.time_remaining - clamped_dt).max(0.0);
        if prev_time > 0.0 && self.time_remaining <= 0.0 {
            self.handle_timeout(&mut events);
            if self.game_over {
                return events;
            }
        }

        let substeps = 4;
        let sub_dt = clamped_dt / substeps as f32;
        let use_planar = self.splitter_mode.uses_planar_vector();

        for _ in 0..substeps {
            if self.physics_mode == PhysicsMode::RapierChaos {
                self.step_rapier_atoms(sub_dt, &mut events);
            } else if use_planar {
                self.step_planar_atoms(sub_dt, &mut events);
            } else {
                self.step_atoms(sub_dt, &mut events);
            }

            if use_planar {
                self.step_planar_rays(sub_dt, &mut events);
            } else {
                self.step_rays(sub_dt, &mut events);
            }

            if self.game_over || self.level_cleared {
                break;
            }
        }
        events
    }

    fn step_planar_atoms(&mut self, dt: f32, events: &mut Vec<SimEvent>) {
        for atom in &mut self.atoms {
            atom.phase += dt * 7.5;
            let mut pos = [atom.x + atom.vx * dt, atom.y + atom.vy * dt];
            let mut vel = [atom.vx, atom.vy];

            let bounced = self.planar.reflect_atom(&mut pos, &mut vel, atom.radius);
            atom.x = pos[0].clamp(atom.radius, self.cols as f32 - atom.radius);
            atom.y = pos[1].clamp(atom.radius, self.rows as f32 - atom.radius);
            atom.vx = vel[0];
            atom.vy = vel[1];

            if bounced {
                events.push(SimEvent::AtomBounced {
                    x: atom.x,
                    y: atom.y,
                });
            }
        }

        // Elastic atom-to-atom collisions in ModernArcade / vector modes
        let collide_atoms = !matches!(
            self.physics_mode,
            PhysicsMode::Classic1992 {
                atom_collisions: false,
                ..
            }
        );
        if collide_atoms {
            self.resolve_atom_pair_collisions(events);
        }
    }

    fn step_planar_rays(&mut self, dt: f32, events: &mut Vec<SimEvent>) {
        if self.planar.active_rays.is_empty() {
            return;
        }

        let ray_speed = 24.0;
        let mut anchored_any = false;
        let mut newly_captured_area = 0.0f32;
        let atom_pts: Vec<Pt> = self.atoms.iter().map(|a| [a.x, a.y]).collect();
        let mut idx = 0;

        while idx < self.planar.active_rays.len() {
            let origin = self.planar.active_rays[idx].origin;
            let tip = self.planar.active_rays[idx].tip();

            // Continuous circle-vs-90-degree-OBB growing beam collision test (0.84-cell width => 0.42 half-width)
            let mut hit_pos = None;
            for atom in &self.atoms {
                let (dist, _, _) = dist_and_closest_on_obb([atom.x, atom.y], origin, tip, 0.42);
                if dist < atom.radius * 0.92 {
                    hit_pos = Some((atom.x, atom.y));
                    break;
                }
            }

            if let Some((hx, hy)) = hit_pos {
                self.planar.active_rays.remove(idx);
                if self.lives > 0 {
                    self.lives -= 1;
                }
                self.push_trace(format!(
                    "planar_shatter at=({hx:.2},{hy:.2}) lives_left={}",
                    self.lives
                ));
                events.push(SimEvent::WallShattered { x: hx, y: hy });
                if self.lives == 0 {
                    self.planar.active_rays.clear();
                    self.game_over = true;
                    self.push_trace(format!("game_over score={}", self.score));
                    events.push(SimEvent::GameOver);
                    return;
                }
                continue;
            }

            self.planar.active_rays[idx].current_len += ray_speed * dt;
            if self.planar.active_rays[idx].current_len >= self.planar.active_rays[idx].anchor_len {
                let ray = self.planar.active_rays.remove(idx);
                let seg_len = ray.anchor_len.round().max(1.0) as usize;
                newly_captured_area += self.planar.anchor_ray_and_recompute(&ray, &atom_pts);
                self.score += (seg_len as u32) * 15;
                self.push_trace(format!(
                    "csg_anchor origin=({:.2},{:.2}) hit=({:.2},{:.2}) active_shapes={} wall_shapes={} cap_shapes={}",
                    ray.origin[0],
                    ray.origin[1],
                    ray.target_hit[0],
                    ray.target_hit[1],
                    self.planar.active_shapes.len(),
                    self.planar.wall_shapes.len(),
                    self.planar.captured_shapes.len()
                ));
                events.push(SimEvent::WallAnchored {
                    cells_sealed: seg_len,
                });
                anchored_any = true;
                continue;
            }

            idx += 1;
        }

        if anchored_any {
            if self.physics_mode == PhysicsMode::RapierChaos {
                self.sync_rapier_wall_colliders();
            }

            let ratio = self.planar.cleared_ratio;
            self.push_trace(format!(
                "csg_recompute newly_area={newly_captured_area:.2} ratio={ratio:.4} active={} walls={} cap={} wall_tris={} cap_tris={}",
                self.planar.active_shapes.len(),
                self.planar.wall_shapes.len(),
                self.planar.captured_shapes.len(),
                self.planar.wall_tris.len(),
                self.planar.captured_tris.len()
            ));
            let newly_cells_equiv = newly_captured_area.round() as usize;
            if newly_cells_equiv > 0 {
                self.score += (newly_cells_equiv as u32) * 50;
                events.push(SimEvent::AreaCaptured {
                    newly_captured: newly_cells_equiv,
                    cleared_ratio: ratio,
                });
            }

            if ratio >= CLEAR_TARGET_RATIO {
                self.planar.active_rays.clear();
                self.level_cleared = true;
                let time_bonus = (self.time_remaining.floor() as u32) * 10;
                let bonus = ((ratio - CLEAR_TARGET_RATIO) * 5000.0).round() as u32
                    + self.lives * 500
                    + time_bonus;
                self.score += bonus;
                self.push_trace(format!(
                    "level_cleared level={} ratio={ratio:.4} score={}",
                    self.level, self.score
                ));
                events.push(SimEvent::LevelCleared {
                    level: self.level,
                    score_bonus: bonus,
                });
            }
        }
    }

    fn step_rapier_atoms(&mut self, dt: f32, events: &mut Vec<SimEvent>) {
        if self.rapier.is_none() {
            self.rebuild_rapier_world();
        }
        let cols_f = self.cols as f32;
        let rows_f = self.rows as f32;
        let vortex_on = self.vortex_enabled;
        let vx_center = cols_f * 0.5;
        let vy_center = rows_f * 0.5;

        let Some(ref mut rs) = self.rapier else {
            return;
        };

        rs.world.integration_parameters.dt = dt;

        if vortex_on {
            for &bh in &rs.atom_bodies {
                if let Some(rb) = rs.world.bodies.get_mut(bh) {
                    let pos = rb.translation();
                    let dx = vx_center - pos.x;
                    let dy = vy_center - pos.y;
                    let dist = (dx * dx + dy * dy).sqrt().max(1.2);
                    let nx = dx / dist;
                    let ny = dy / dist;
                    let pull = (16.0 / (dist + 1.5)).min(7.5);
                    let swirl = (22.0 / (dist + 1.2)).min(11.0);
                    let ax = nx * pull - ny * swirl;
                    let ay = ny * pull + nx * swirl;
                    let vel = rb.linvel();
                    rb.set_linvel(Vector::new(vel.x + ax * dt, vel.y + ay * dt), true);
                }
            }
        }

        rs.world.step();

        for (i, &bh) in rs.atom_bodies.iter().enumerate() {
            if let Some(rb) = rs.world.bodies.get_mut(bh)
                && let Some(atom) = self.atoms.get_mut(i)
            {
                let pos = rb.translation();
                let mut vel = rb.linvel();

                let spd = (vel.x * vel.x + vel.y * vel.y).sqrt();
                if spd > 1e-4 && !(6.8..=17.5).contains(&spd) {
                    let target = spd.clamp(6.8, 17.5);
                    vel = vel * (target / spd);
                    rb.set_linvel(vel, true);
                }

                let dot = atom.vx * vel.x + atom.vy * vel.y;
                let mag_prod = ((atom.vx * atom.vx + atom.vy * atom.vy)
                    * (vel.x * vel.x + vel.y * vel.y))
                    .sqrt();
                if mag_prod > 1.0 && (dot / mag_prod) < 0.80 {
                    events.push(SimEvent::AtomBounced { x: pos.x, y: pos.y });
                }

                let r = atom.radius;
                atom.x = pos.x.clamp(r, cols_f - r);
                atom.y = pos.y.clamp(r, rows_f - r);
                atom.vx = vel.x;
                atom.vy = vel.y;
                atom.phase += dt * (6.0 + spd * 0.25);
            }
        }
    }

    fn resolve_atom_pair_collisions(&mut self, events: &mut Vec<SimEvent>) {
        let classic_grid_45 = matches!(self.physics_mode, PhysicsMode::Classic1992 { .. })
            && !self.splitter_mode.uses_planar_vector();
        let len = self.atoms.len();
        for i in 0..len {
            for j in (i + 1)..len {
                let dx = self.atoms[j].x - self.atoms[i].x;
                let dy = self.atoms[j].y - self.atoms[i].y;
                let min_dist = self.atoms[i].radius + self.atoms[j].radius;
                let dist_sq = dx * dx + dy * dy;
                if dist_sq > 1e-6 && dist_sq < min_dist * min_dist {
                    let dist = dist_sq.sqrt();
                    let nx = dx / dist;
                    let ny = dy / dist;

                    let overlap = 0.5 * (min_dist - dist);
                    let cand_ix = self.atoms[i].x - nx * overlap;
                    let cand_iy = self.atoms[i].y - ny * overlap;
                    let cand_jx = self.atoms[j].x + nx * overlap;
                    let cand_jy = self.atoms[j].y + ny * overlap;

                    if self.splitter_mode.uses_planar_vector()
                        || !self.circle_hits_solid(cand_ix, cand_iy, self.atoms[i].radius)
                    {
                        self.atoms[i].x = cand_ix.clamp(
                            self.atoms[i].radius,
                            self.cols as f32 - self.atoms[i].radius,
                        );
                        self.atoms[i].y = cand_iy.clamp(
                            self.atoms[i].radius,
                            self.rows as f32 - self.atoms[i].radius,
                        );
                    }
                    if self.splitter_mode.uses_planar_vector()
                        || !self.circle_hits_solid(cand_jx, cand_jy, self.atoms[j].radius)
                    {
                        self.atoms[j].x = cand_jx.clamp(
                            self.atoms[j].radius,
                            self.cols as f32 - self.atoms[j].radius,
                        );
                        self.atoms[j].y = cand_jy.clamp(
                            self.atoms[j].radius,
                            self.rows as f32 - self.atoms[j].radius,
                        );
                    }

                    let dvx = self.atoms[i].vx - self.atoms[j].vx;
                    let dvy = self.atoms[i].vy - self.atoms[j].vy;
                    let rel_norm = dvx * nx + dvy * ny;
                    if rel_norm > 0.0 {
                        if classic_grid_45 {
                            // Authentic 1992 45-degree axis-swapping bounce (preserves exact ±S diagonal velocities!)
                            if (dx.abs() - dy.abs()).abs() <= 0.10 {
                                let (ivx, ivy) = (self.atoms[i].vx, self.atoms[i].vy);
                                self.atoms[i].vx = self.atoms[j].vx;
                                self.atoms[i].vy = self.atoms[j].vy;
                                self.atoms[j].vx = ivx;
                                self.atoms[j].vy = ivy;
                            } else if dx.abs() > dy.abs() {
                                if (self.atoms[i].vx - self.atoms[j].vx) * dx > 0.0 {
                                    let tmp = self.atoms[i].vx;
                                    self.atoms[i].vx = self.atoms[j].vx;
                                    self.atoms[j].vx = tmp;
                                } else {
                                    self.atoms[i].vx = -self.atoms[i].vx;
                                    self.atoms[j].vx = -self.atoms[j].vx;
                                }
                            } else if (self.atoms[i].vy - self.atoms[j].vy) * dy > 0.0 {
                                let tmp = self.atoms[i].vy;
                                self.atoms[i].vy = self.atoms[j].vy;
                                self.atoms[j].vy = tmp;
                            } else {
                                self.atoms[i].vy = -self.atoms[i].vy;
                                self.atoms[j].vy = -self.atoms[j].vy;
                            }
                        } else {
                            self.atoms[i].vx -= rel_norm * nx;
                            self.atoms[i].vy -= rel_norm * ny;
                            self.atoms[j].vx += rel_norm * nx;
                            self.atoms[j].vy += rel_norm * ny;
                        }
                        events.push(SimEvent::AtomBounced {
                            x: (self.atoms[i].x + self.atoms[j].x) * 0.5,
                            y: (self.atoms[i].y + self.atoms[j].y) * 0.5,
                        });
                    }
                }
            }
        }
    }

    fn step_atoms(&mut self, dt: f32, events: &mut Vec<SimEvent>) {
        let corner_fix = match self.physics_mode {
            PhysicsMode::Classic1992 {
                corner_bounce_fix, ..
            } => corner_bounce_fix,
            PhysicsMode::ModernArcade | PhysicsMode::RapierChaos => true,
        };
        let collide_atoms = match self.physics_mode {
            PhysicsMode::Classic1992 {
                atom_collisions, ..
            } => atom_collisions,
            PhysicsMode::ModernArcade | PhysicsMode::RapierChaos => true,
        };

        for idx in 0..self.atoms.len() {
            let mut a = self.atoms[idx].clone();
            a.phase += dt * 7.5;

            let next_x = a.x + a.vx * dt;
            let next_y = a.y + a.vy * dt;

            let hit_x = self.circle_hits_solid(next_x, a.y, a.radius);
            let hit_y = self.circle_hits_solid(a.x, next_y, a.radius);

            let mut bounced = false;
            if hit_x && hit_y {
                a.vx = -a.vx;
                a.vy = -a.vy;
                bounced = true;
            } else if hit_x {
                a.vx = -a.vx;
                a.y = next_y;
                bounced = true;
            } else if hit_y {
                a.vy = -a.vy;
                a.x = next_x;
                bounced = true;
            } else if self.circle_hits_solid(next_x, next_y, a.radius) {
                if corner_fix {
                    a.vx = -a.vx;
                    a.vy = -a.vy;
                } else {
                    a.vx = -a.vx;
                }
                bounced = true;
            } else {
                a.x = next_x;
                a.y = next_y;
            }

            if bounced {
                events.push(SimEvent::AtomBounced { x: a.x, y: a.y });
            }
            self.atoms[idx] = a;
        }

        if collide_atoms {
            self.resolve_atom_pair_collisions(events);
        }
    }

    fn circle_hits_solid(&self, cx: f32, cy: f32, r: f32) -> bool {
        if cx - r < 0.0 || cy - r < 0.0 || cx + r > self.cols as f32 || cy + r > self.rows as f32 {
            return true;
        }
        let min_c = (cx - r).floor().max(0.0) as isize;
        let max_c = (cx + r).floor().min(self.cols as f32 - 1.0) as isize;
        let min_r = (cy - r).floor().max(0.0) as isize;
        let max_r = (cy + r).floor().min(self.rows as f32 - 1.0) as isize;

        for row in min_r..=max_r {
            for col in min_c..=max_c {
                if self.is_solid(col, row)
                    && circle_intersects_cell(cx, cy, r, col as usize, row as usize)
                {
                    return true;
                }
            }
        }
        false
    }

    fn step_rays(&mut self, dt: f32, events: &mut Vec<SimEvent>) {
        if self.rays.is_empty() {
            return;
        }

        let ray_speed = 24.0;
        let mut anchored_any = false;
        let mut idx = 0;

        while idx < self.rays.len() {
            let occupied = self.rays[idx].occupied_cells(self.cols, self.rows);
            let mut hit_pos = None;
            'outer: for &(c, r) in &occupied {
                for atom in &self.atoms {
                    if circle_intersects_cell(atom.x, atom.y, atom.radius * 0.90, c, r) {
                        hit_pos = Some((atom.x, atom.y));
                        break 'outer;
                    }
                }
            }

            if let Some((hx, hy)) = hit_pos {
                self.rays.remove(idx);
                if self.lives > 0 {
                    self.lives -= 1;
                }
                events.push(SimEvent::WallShattered { x: hx, y: hy });
                if self.lives == 0 {
                    self.rays.clear();
                    self.game_over = true;
                    events.push(SimEvent::GameOver);
                    return;
                }
                continue;
            }

            self.rays[idx].extent_cells += ray_speed * dt;
            let steps = self.rays[idx].extent_cells.floor() as isize;
            let (dx, dy) = self.rays[idx].dir.step();
            let tip_c = self.rays[idx].origin_col as isize + dx * steps;
            let tip_r = self.rays[idx].origin_row as isize + dy * steps;

            if self.is_solid(tip_c, tip_r) {
                let ray = self.rays.remove(idx);
                let mut sealed = 0usize;
                for (c, r) in ray.occupied_cells(self.cols, self.rows) {
                    if self.cell(c, r) == Cell::Active {
                        self.set_cell(c, r, Cell::Wall);
                        sealed += 1;
                    }
                }
                self.score += (sealed as u32) * 15;
                events.push(SimEvent::WallAnchored {
                    cells_sealed: sealed,
                });
                anchored_any = true;
                continue;
            }

            idx += 1;
        }

        if anchored_any {
            let newly_captured = self.capture_atom_free_regions();
            if self.physics_mode == PhysicsMode::RapierChaos {
                self.sync_rapier_wall_colliders();
            }
            let ratio = self.cleared_ratio();
            self.push_trace(format!(
                "grid_recompute newly={newly_captured} ratio={ratio:.4}"
            ));
            if newly_captured > 0 {
                self.score += (newly_captured as u32) * 50;
                events.push(SimEvent::AreaCaptured {
                    newly_captured,
                    cleared_ratio: ratio,
                });
            }
            if ratio >= CLEAR_TARGET_RATIO {
                self.rays.clear();
                self.level_cleared = true;
                let time_bonus = (self.time_remaining.floor() as u32) * 10;
                let bonus = ((ratio - CLEAR_TARGET_RATIO) * 5000.0).round() as u32
                    + self.lives * 500
                    + time_bonus;
                self.score += bonus;
                events.push(SimEvent::LevelCleared {
                    level: self.level,
                    score_bonus: bonus,
                });
            }
        }
    }

    pub fn capture_atom_free_regions(&mut self) -> usize {
        let total = self.cols * self.rows;
        let mut visited = vec![false; total];
        let mut atom_grid = vec![false; total];
        for atom in &self.atoms {
            let ac = (atom.x.floor() as isize).clamp(0, self.cols as isize - 1) as usize;
            let ar = (atom.y.floor() as isize).clamp(0, self.rows as isize - 1) as usize;
            atom_grid[ar * self.cols + ac] = true;
        }

        let mut newly_captured = 0usize;
        let mut queue = VecDeque::new();
        let mut component = Vec::new();

        for r in 0..self.rows {
            for c in 0..self.cols {
                let start = r * self.cols + c;
                if visited[start] || self.cells[start] != Cell::Active {
                    continue;
                }

                visited[start] = true;
                queue.push_back((c, r));
                component.clear();
                let mut has_atom = false;

                while let Some((cx, cy)) = queue.pop_front() {
                    let flat = cy * self.cols + cx;
                    component.push(flat);
                    if atom_grid[flat] {
                        has_atom = true;
                    }
                    for (nx, ny) in [
                        (cx.wrapping_sub(1), cy),
                        (cx + 1, cy),
                        (cx, cy.wrapping_sub(1)),
                        (cx, cy + 1),
                    ] {
                        if nx < self.cols && ny < self.rows {
                            let nflat = ny * self.cols + nx;
                            if !visited[nflat] && self.cells[nflat] == Cell::Active {
                                visited[nflat] = true;
                                queue.push_back((nx, ny));
                            }
                        }
                    }
                }

                if !has_atom {
                    for &flat in &component {
                        self.cells[flat] = Cell::Captured;
                        newly_captured += 1;
                    }
                }
            }
        }

        // Authentic 1992 JezzBall rule: dissolve any interior `Cell::Wall` tile that no longer
        // borders any `Cell::Active` cell in its 8-neighbor Moore neighborhood so adjacent
        // captured pockets fuse into one continuous void while active rooms keep 90-deg corners.
        let mut to_dissolve = Vec::new();
        for r in 0..self.rows {
            for c in 0..self.cols {
                let idx = r * self.cols + c;
                if self.cells[idx] != Cell::Wall {
                    continue;
                }
                let mut touches_active = false;
                'neighbors: for dr in -1isize..=1 {
                    for dc in -1isize..=1 {
                        if dr == 0 && dc == 0 {
                            continue;
                        }
                        let nc = c as isize + dc;
                        let nr = r as isize + dr;
                        if nc >= 0
                            && nr >= 0
                            && (nc as usize) < self.cols
                            && (nr as usize) < self.rows
                            && self.cells[nr as usize * self.cols + nc as usize] == Cell::Active
                        {
                            touches_active = true;
                            break 'neighbors;
                        }
                    }
                }
                if !touches_active {
                    to_dissolve.push(idx);
                }
            }
        }
        for idx in to_dissolve {
            self.cells[idx] = Cell::Captured;
        }

        newly_captured
    }

    fn handle_timeout(&mut self, events: &mut Vec<SimEvent>) {
        if self.lives > 0 {
            self.lives -= 1;
        }
        if self.lives == 0 {
            self.rays.clear();
            self.planar.active_rays.clear();
            self.game_over = true;
            events.push(SimEvent::TimeExpired {
                lives_left: 0,
                spawned_hazard: false,
            });
            events.push(SimEvent::GameOver);
            return;
        }

        self.time_remaining = 45.0;
        let mut spawned_hazard = false;
        let use_planar = self.splitter_mode.uses_planar_vector();
        if matches!(
            self.physics_mode,
            PhysicsMode::ModernArcade | PhysicsMode::RapierChaos
        ) && self.atoms.len() < 64
        {
            for _ in 0..32 {
                let gx = 1.5 + self.next_rand_f32() * (self.cols as f32 - 3.0);
                let gy = 1.5 + self.next_rand_f32() * (self.rows as f32 - 3.0);
                let valid = if use_planar {
                    self.planar.is_point_in_active_space([gx, gy])
                } else {
                    self.cell(gx as usize, gy as usize) == Cell::Active
                };
                if valid {
                    let ang = 0.4 + self.next_rand_f32() * 0.8;
                    let spd = 13.5;
                    let new_atom = Atom {
                        x: gx,
                        y: gy,
                        vx: ang.cos() * spd,
                        vy: ang.sin() * spd,
                        radius: 0.44,
                        mass_scale: 1.0,
                        phase: 0.0,
                    };
                    if let Some(ref mut rs) = self.rapier {
                        let rb = RigidBodyBuilder::dynamic()
                            .translation(Vector::new(new_atom.x, new_atom.y))
                            .linvel(Vector::new(new_atom.vx, new_atom.vy))
                            .linear_damping(0.0)
                            .ccd_enabled(true)
                            .can_sleep(false);
                        let col = ColliderBuilder::ball(new_atom.radius)
                            .restitution(1.0)
                            .friction(0.0)
                            .restitution_combine_rule(CoefficientCombineRule::Max)
                            .friction_combine_rule(CoefficientCombineRule::Min);
                        let (bh, _) = rs.world.insert(rb, col);
                        rs.atom_bodies.push(bh);
                    }
                    self.atoms.push(new_atom);
                    spawned_hazard = true;
                    break;
                }
            }
        }

        events.push(SimEvent::TimeExpired {
            lives_left: self.lives,
            spawned_hazard,
        });
    }

    pub fn is_point_captured_planar(&self, x: f32, y: f32) -> bool {
        self.planar.is_point_in_captured_space([x, y])
    }

    /// Exports a self-contained JSON diagnostic memory dump & simulation trace ring buffer
    /// for reproducing exact board states in unit tests.
    pub fn export_debug_trace_json(&self, edition: &str, gpu_backend: &str) -> String {
        fn esc(s: &str) -> String {
            s.replace('\\', "\\\\").replace('"', "\\\"")
        }
        fn fmt_pt(p: Pt) -> String {
            format!("[{:.4}, {:.4}]", p[0], p[1])
        }
        fn fmt_ring(ring: &[Pt]) -> String {
            let pts: Vec<String> = ring.iter().map(|&p| fmt_pt(p)).collect();
            format!("[{}]", pts.join(", "))
        }
        fn fmt_shapes(shapes: &[planar::PolyShape]) -> String {
            let list: Vec<String> = shapes
                .iter()
                .map(|shape| {
                    let outer = shape.first().map_or("[]".to_string(), |r| fmt_ring(r));
                    let holes: Vec<String> = shape.iter().skip(1).map(|h| fmt_ring(h)).collect();
                    format!(
                        "      {{\"net_area\": {:.4}, \"hole_count\": {}, \"outer\": {}, \"holes\": [{}]}}",
                        shape_net_area(shape),
                        holes.len(),
                        outer,
                        holes.join(", ")
                    )
                })
                .collect();
            list.join(",\n")
        }

        let ratio = self.cleared_ratio();
        let pct = (ratio * 100.0).floor() as u32;

        let atoms_json: Vec<String> = self
            .atoms
            .iter()
            .map(|a| {
                format!(
                    "    {{\"x\": {:.4}, \"y\": {:.4}, \"vx\": {:.4}, \"vy\": {:.4}, \"radius\": {:.3}, \"mass_scale\": {:.2}}}",
                    a.x, a.y, a.vx, a.vy, a.radius, a.mass_scale
                )
            })
            .collect();

        let rays_json: Vec<String> = self
            .planar
            .active_rays
            .iter()
            .map(|r| {
                format!(
                    "      {{\"origin\": {}, \"dir\": {}, \"side\": {}, \"current_len\": {:.4}, \"anchor_len\": {:.4}, \"hit_dist\": {:.4}, \"target_hit\": {}}}",
                    fmt_pt(r.origin),
                    fmt_pt(r.dir),
                    r.side,
                    r.current_len,
                    r.anchor_len,
                    r.hit_dist,
                    fmt_pt(r.target_hit)
                )
            })
            .collect();

        let mut grid_rows = Vec::with_capacity(self.rows);
        for r in 0..self.rows {
            let mut line = String::with_capacity(self.cols);
            for c in 0..self.cols {
                let ch = match self.cell(c, r) {
                    Cell::Active => '.',
                    Cell::Wall => '#',
                    Cell::Captured => 'X',
                };
                line.push(ch);
            }
            grid_rows.push(format!("    \"{}\"", line));
        }

        let trace_json: Vec<String> = self
            .trace_log
            .iter()
            .map(|entry| format!("    \"{}\"", esc(entry)))
            .collect();

        format!(
            "{{\n  \"engine_version\": \"{}\",\n  \"edition\": \"{}\",\n  \"gpu_backend\": \"{}\",\n  \"sim_tick\": {},\n  \"chamber\": {{\n    \"cols\": {},\n    \"rows\": {},\n    \"level\": {},\n    \"lives\": {},\n    \"score\": {},\n    \"time_remaining\": {:.3},\n    \"paused\": {},\n    \"level_cleared\": {},\n    \"game_over\": {},\n    \"splitter_mode\": \"{:?}\",\n    \"orientation\": \"{:?}\",\n    \"aim_angle_deg\": {:.2},\n    \"physics_mode\": \"{:?}\",\n    \"vortex_enabled\": {},\n    \"cleared_ratio\": {:.6},\n    \"cleared_percent\": {}\n  }},\n  \"atoms\": [\n{}\n  ],\n  \"planar_csg\": {{\n    \"active_shape_count\": {},\n    \"wall_shape_count\": {},\n    \"captured_shape_count\": {},\n    \"wall_triangle_count\": {},\n    \"captured_triangle_count\": {},\n    \"active_shapes\": [\n{}\n    ],\n    \"wall_shapes\": [\n{}\n    ],\n    \"captured_shapes\": [\n{}\n    ],\n    \"active_rays\": [\n{}\n    ]\n  }},\n  \"grid_ascii\": [\n{}\n  ],\n  \"trace_events\": [\n{}\n  ]\n}}",
            env!("CARGO_PKG_VERSION"),
            esc(edition),
            esc(gpu_backend),
            self.sim_tick,
            self.cols,
            self.rows,
            self.level,
            self.lives,
            self.score,
            self.time_remaining,
            self.paused,
            self.level_cleared,
            self.game_over,
            self.splitter_mode,
            self.orientation,
            self.active_vector_angle_rad().to_degrees(),
            self.physics_mode,
            self.vortex_enabled,
            ratio,
            pct,
            atoms_json.join(",\n"),
            self.planar.active_shapes.len(),
            self.planar.wall_shapes.len(),
            self.planar.captured_shapes.len(),
            self.planar.wall_tris.len(),
            self.planar.captured_tris.len(),
            fmt_shapes(&self.planar.active_shapes),
            fmt_shapes(&self.planar.wall_shapes),
            fmt_shapes(&self.planar.captured_shapes),
            rays_json.join(",\n"),
            grid_rows.join(",\n"),
            trace_json.join(",\n"),
        )
    }
}

fn circle_intersects_cell(cx: f32, cy: f32, r: f32, col: usize, row: usize) -> bool {
    let closest_x = cx.clamp(col as f32, (col + 1) as f32);
    let closest_y = cy.clamp(row as f32, (row + 1) as f32);
    let dx = cx - closest_x;
    let dy = cy - closest_y;
    (dx * dx + dy * dy) < (r * r)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vertical_wall_captures_empty_chamber_and_clears_at_75_percent() {
        let mut chamber = Chamber::new(1, PhysicsMode::default());
        chamber.atoms = vec![
            Atom {
                x: 2.0,
                y: 5.0,
                vx: 0.0,
                vy: 0.0,
                radius: 0.4,
                mass_scale: 1.0,
                phase: 0.0,
            },
            Atom {
                x: 3.0,
                y: 14.0,
                vx: 0.0,
                vy: 0.0,
                radius: 0.4,
                mass_scale: 1.0,
                phase: 0.0,
            },
        ];
        chamber.orientation = Orientation::Vertical;
        chamber.fire_wall(6, 10);

        for _ in 0..30 {
            chamber.step(0.03);
        }

        assert!(chamber.level_cleared);
        assert!(chamber.cleared_ratio() >= CLEAR_TARGET_RATIO);
    }

    #[test]
    fn independent_dual_rays_allow_unhit_side_to_anchor() {
        let mut chamber = Chamber::new(2, PhysicsMode::default());
        chamber.atoms = vec![Atom {
            x: 10.5,
            y: 6.5,
            vx: 0.0,
            vy: 0.0,
            radius: 0.45,
            mass_scale: 1.0,
            phase: 0.0,
        }];
        chamber.lives = 3;
        chamber.orientation = Orientation::Vertical;
        chamber.fire_wall(10, 10);

        for _ in 0..30 {
            chamber.step(0.02);
        }

        assert_eq!(chamber.lives, 2);
        assert_eq!(chamber.cell(10, 19), Cell::Wall);
        assert_eq!(chamber.cell(10, 2), Cell::Active);
    }

    #[test]
    fn pause_freezes_simulation_and_timeout_penalizes_lives() {
        let mut chamber = Chamber::new(1, PhysicsMode::ModernArcade);
        let initial_atoms = chamber.atoms.len();
        chamber.time_remaining = 0.02;
        chamber.lives = 2;

        chamber.paused = true;
        assert!(chamber.step(0.05).is_empty());
        assert!((chamber.time_remaining - 0.02).abs() < 1e-6);

        chamber.paused = false;
        let events = chamber.step(0.05);
        assert_eq!(chamber.lives, 1);
        assert!((chamber.time_remaining - 45.0).abs() < 0.1);
        assert_eq!(chamber.atoms.len(), initial_atoms + 1);
        assert!(
            events
                .iter()
                .any(|e| matches!(e, SimEvent::TimeExpired { lives_left: 1, .. }))
        );

        chamber.time_remaining = 0.01;
        let end_events = chamber.step(0.05);
        assert_eq!(chamber.lives, 0);
        assert!(chamber.game_over);
        assert!(end_events.iter().any(|e| matches!(e, SimEvent::GameOver)));
    }

    #[test]
    fn grid_free_planar_sloped_walls_capture_exact_triangle_and_reflect_normals() {
        // 1. Smooth 45-degree `╱` cut through (5.0, 5.0) hits (10.0, 0.0) and (0.0, 10.0),
        // enclosing an exact 10x10 right triangle (area = 50.0 / 560.0 = 8.928%)!
        let mut diag = Chamber::new(1, PhysicsMode::ModernArcade);
        diag.set_splitter_mode(SplitterMode::DiagonalSlash);
        diag.orientation = Orientation::Vertical;
        diag.atoms = vec![Atom {
            x: 20.0,
            y: 14.0,
            vx: 0.0,
            vy: 0.0,
            radius: 0.44,
            mass_scale: 1.0,
            phase: 0.0,
        }];
        diag.fire_wall_at(5.0, 5.0);
        for _ in 0..35 {
            diag.step(0.03);
        }

        assert!(
            diag.is_point_captured_planar(2.0, 2.0),
            "Top-left smooth triangle should be captured"
        );
        assert!(
            !diag.is_point_captured_planar(20.0, 14.0),
            "Bottom-right active polygon should remain open"
        );
        // In True 2D Thick-Polygon CSG, a 1.0-cell `╱` wall centered on `x + y = 10.0` carves out
        // `x + y <= 10.0 + 1/√2` from active space (`0.5 * 10.7071^2 = 57.3223` cells^2 of Wall + Captured)!
        let expected_ratio = 0.5 * (10.0 + std::f32::consts::FRAC_1_SQRT_2).powi(2) / 560.0;
        assert!(
            (diag.cleared_ratio() - expected_ratio).abs() < 0.005,
            "Expected exact 2D CSG cleared ratio ~{expected_ratio:.4}, got {:.4}",
            diag.cleared_ratio()
        );
        assert!(
            !diag.planar.captured_tris.is_empty() && !diag.planar.wall_tris.is_empty(),
            "Captured triangle and unified 2D wall mesh should both be triangulated"
        );

        // 2. True mirror reflection off the 45-deg sloped CSG active boundary (`x + y = 10.7071`):
        // An atom moving due West (-10, 0) hitting the `╱` inner face reflects due South (0, +10)!
        let mut pos = [5.60f32, 5.60f32];
        let mut vel = [-10.0f32, 0.0f32];
        let bounced = diag.planar.reflect_atom(&mut pos, &mut vel, 0.44);
        assert!(
            bounced,
            "Atom should collide with 45-degree 2D CSG active boundary"
        );
        assert!(
            vel[0].abs() < 0.2 && (vel[1] - 10.0).abs() < 0.2,
            "Westward velocity (-10, 0) off 45-deg `╱` wall should reflect Southward (0, +10), got {:?}",
            vel
        );

        // 3. RapierChaos with smooth vector capsule colliders runs cleanly
        let mut chaos = Chamber::new(2, PhysicsMode::RapierChaos);
        chaos.set_splitter_mode(SplitterMode::FreeAngle);
        chaos.aim_angle_rad = 0.47; // ~26.9 degrees!
        chaos.fire_wall_at(14.0, 10.0);
        for _ in 0..35 {
            chaos.step(0.025);
        }
        for a in &chaos.atoms {
            assert!(a.x >= 0.0 && a.x <= chaos.cols as f32);
            assert!(a.y >= 0.0 && a.y <= chaos.rows as f32);
        }
    }

    #[test]
    fn buried_interior_grid_walls_dissolve_into_continuous_captured_void() {
        let mut chamber = Chamber::new(1, PhysicsMode::default());
        chamber.atoms = vec![Atom {
            x: 22.5,
            y: 14.5,
            vx: 0.0,
            vy: 0.0,
            radius: 0.45,
            mass_scale: 1.0,
            phase: 0.0,
        }];
        chamber.orientation = Orientation::Vertical;

        // 1. First vertical wall at col 4 captures cols 0..3
        chamber.fire_wall(4, 10);
        for _ in 0..30 {
            chamber.step(0.03);
        }
        assert_eq!(chamber.cell(4, 10), Cell::Wall);
        assert_eq!(chamber.cell(2, 10), Cell::Captured);

        // 2. Second vertical wall at col 8 captures cols 5..7; col 4 is now buried between
        // two captured pockets and must dissolve into `Cell::Captured`, leaving only col 8 as `Cell::Wall`!
        chamber.fire_wall(8, 10);
        for _ in 0..30 {
            chamber.step(0.03);
        }
        assert_eq!(
            chamber.cell(4, 10),
            Cell::Captured,
            "Interior wall between two captured pockets must dissolve into continuous void"
        );
        assert_eq!(
            chamber.cell(8, 10),
            Cell::Wall,
            "Outer boundary wall bordering active space must remain intact"
        );
    }

    #[test]
    fn classic_and_planar_atoms_bounce_off_each_other_by_default() {
        let mut chamber = Chamber::new(1, PhysicsMode::default());
        chamber.atoms = vec![
            Atom {
                x: 10.0,
                y: 10.0,
                vx: 9.2,
                vy: 9.2,
                radius: 0.44,
                mass_scale: 1.0,
                phase: 0.0,
            },
            Atom {
                x: 10.75,
                y: 10.1,
                vx: -9.2,
                vy: 9.2,
                radius: 0.44,
                mass_scale: 1.0,
                phase: 0.0,
            },
        ];

        let events = chamber.step(0.02);
        assert!(
            events
                .iter()
                .any(|e| matches!(e, SimEvent::AtomBounced { .. })),
            "Colliding atoms must emit AtomBounced by default"
        );
        assert!(
            chamber.atoms[0].vx < 0.0 && chamber.atoms[1].vx > 0.0,
            "Atoms colliding horizontally must reverse vx: {:?}",
            chamber.atoms
        );
        assert_eq!(
            (chamber.atoms[0].vx.abs(), chamber.atoms[0].vy.abs()),
            (9.2, 9.2),
            "Classic 1992 grid collision must preserve exact 45-degree speed components"
        );
    }
}
