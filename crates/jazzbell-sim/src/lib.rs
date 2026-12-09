//! Core JazzBell chamber logic and pluggable physics modes.
//!
//! Coordinates live in cell units `(0.0..cols as f32, 0.0..rows as f32)` where
//! original 1992 JezzBall uses a `28 x 20` interior playfield.

use std::collections::VecDeque;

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
    /// `0` for primary ray (Red in 1992 Classic), `1` for opposite ray (Blue in 1992 Classic).
    pub side: u8,
    /// Continuous progress in cells from `(origin_col, origin_row)` inclusive (`>= 0.25`).
    pub extent_cells: f32,
}

impl WallRay {
    /// Returns the list of discrete grid cells currently occupied by this growing ray.
    pub fn occupied_cells(&self, cols: usize, rows: usize) -> Vec<(usize, usize)> {
        let steps = self.extent_cells.floor().max(0.0) as usize;
        let (dx, dy) = self.dir.step();
        let mut cells = Vec::with_capacity(steps + 1);
        for i in 0..=steps {
            let cx = self.origin_col as isize + dx * i as isize;
            let cy = self.origin_row as isize + dy * i as isize;
            if cx >= 0 && cy >= 0 && (cx as usize) < cols && (cy as usize) < rows {
                cells.push((cx as usize, cy as usize));
            } else {
                break;
            }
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
    pub phase: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicsMode {
    /// Authentic 1992 constant-speed 45-degree motion with toggleable engine bug fixes.
    Classic1992 {
        corner_bounce_fix: bool,
        atom_collisions: bool,
    },
    /// Modern continuous vector reflections with elastic atom-to-atom momentum transfer.
    ModernArcade,
}

impl Default for PhysicsMode {
    fn default() -> Self {
        Self::Classic1992 {
            corner_bounce_fix: true,
            atom_collisions: false,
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

pub struct Chamber {
    pub cols: usize,
    pub rows: usize,
    pub cells: Vec<Cell>,
    pub atoms: Vec<Atom>,
    pub rays: Vec<WallRay>,
    pub orientation: Orientation,
    pub physics_mode: PhysicsMode,
    pub level: u32,
    pub lives: u32,
    pub score: u32,
    pub time_remaining: f32,
    pub paused: bool,
    pub level_cleared: bool,
    pub game_over: bool,
    rng_state: u64,
}

impl Chamber {
    pub fn new(level: u32, physics_mode: PhysicsMode) -> Self {
        let mut chamber = Self {
            cols: DEFAULT_COLS,
            rows: DEFAULT_ROWS,
            cells: vec![Cell::Active; DEFAULT_COLS * DEFAULT_ROWS],
            atoms: Vec::new(),
            rays: Vec::new(),
            orientation: Orientation::Vertical,
            physics_mode,
            level: level.max(1),
            lives: 2,
            score: 0,
            time_remaining: 120.0,
            paused: false,
            level_cleared: false,
            game_over: false,
            rng_state: 0x9E37_79B9_7F4A_7C15 ^ (level as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9),
        };
        chamber.start_level(level.max(1));
        chamber
    }

    fn next_rand_f32(&mut self) -> f32 {
        // SplitMix64 deterministic PRNG (Wasm & test reproducible)
        self.rng_state = self.rng_state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.rng_state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        ((z >> 40) as u32) as f32 / ((1u32 << 24) as f32)
    }

    pub fn start_level(&mut self, level: u32) {
        self.level = level.clamp(1, 50);
        self.cells.fill(Cell::Active);
        self.rays.clear();
        self.atoms.clear();
        self.paused = false;
        self.level_cleared = false;
        self.game_over = false;
        // Classic progression: Level 1 has 2 atoms, +1 atom per level, lives match atom count
        let atom_count = (self.level as usize + 1).min(50);
        self.lives = atom_count as u32;
        self.time_remaining = 95.0 + (self.level as f32) * 25.0;

        let base_speed = 9.2; // cells per second
        for i in 0..atom_count {
            let x = 2.5 + self.next_rand_f32() * (self.cols as f32 - 5.0);
            let y = 2.5 + self.next_rand_f32() * (self.rows as f32 - 5.0);
            let (vx, vy) = match self.physics_mode {
                PhysicsMode::Classic1992 { .. } => {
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
                PhysicsMode::ModernArcade => {
                    // Varied non-45-degree arcade angles while avoiding near-axis stalls
                    let base_angle = (0.35 + self.next_rand_f32() * 0.85)
                        + (i % 4) as f32 * std::f32::consts::FRAC_PI_2;
                    let speed = base_speed * 1.32;
                    (base_angle.cos() * speed, base_angle.sin() * speed)
                }
            };
            self.atoms.push(Atom {
                x,
                y,
                vx,
                vy,
                radius: 0.44,
                phase: i as f32 * 1.1,
            });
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
        let cleared = self
            .cells
            .iter()
            .filter(|&&c| matches!(c, Cell::Wall | Cell::Captured))
            .count();
        cleared as f32 / (self.cols * self.rows) as f32
    }

    /// Fires up to two opposite growing rays from `(col, row)` if no rays are currently active.
    pub fn fire_wall(&mut self, col: usize, row: usize) -> Vec<SimEvent> {
        let mut events = Vec::new();
        if self.paused || self.game_over || self.level_cleared || !self.rays.is_empty() {
            return events;
        }
        if col >= self.cols || row >= self.rows || self.cell(col, row) != Cell::Active {
            return events;
        }

        let dirs = match self.orientation {
            Orientation::Horizontal => [RayDir::Left, RayDir::Right],
            Orientation::Vertical => [RayDir::Up, RayDir::Down],
        };

        // First dir starts at `(col, row)`, opposite dir starts 1 cell adjacent if open
        self.rays.push(WallRay {
            origin_col: col,
            origin_row: row,
            dir: dirs[0],
            side: 0,
            extent_cells: 0.25,
        });

        let (dx, dy) = dirs[1].step();
        let adj_c = col as isize + dx;
        let adj_r = row as isize + dy;
        if !self.is_solid(adj_c, adj_r) {
            self.rays.push(WallRay {
                origin_col: adj_c as usize,
                origin_row: adj_r as usize,
                dir: dirs[1],
                side: 1,
                extent_cells: 0.25,
            });
        }

        events.push(SimEvent::WallStarted {
            col,
            row,
            orientation: self.orientation,
        });
        events
    }

    /// Steps simulation forward by `dt` seconds with internal sub-stepping for CCD precision.
    pub fn step(&mut self, dt: f32) -> Vec<SimEvent> {
        let mut events = Vec::new();
        if self.paused || self.game_over || self.level_cleared {
            return events;
        }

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

        for _ in 0..substeps {
            self.step_atoms(sub_dt, &mut events);
            self.step_rays(sub_dt, &mut events);
            if self.game_over || self.level_cleared {
                break;
            }
        }
        events
    }

    fn step_atoms(&mut self, dt: f32, events: &mut Vec<SimEvent>) {
        let corner_fix = match self.physics_mode {
            PhysicsMode::Classic1992 {
                corner_bounce_fix, ..
            } => corner_bounce_fix,
            PhysicsMode::ModernArcade => true,
        };
        let collide_atoms = match self.physics_mode {
            PhysicsMode::Classic1992 {
                atom_collisions, ..
            } => atom_collisions,
            PhysicsMode::ModernArcade => true,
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
                // True diagonal vertex corner hit!
                if corner_fix {
                    a.vx = -a.vx;
                    a.vy = -a.vy;
                } else {
                    // Historic sequential-axis quirk: flips only X, causing corner skimming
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

                        // Separate overlap symmetrically
                        let overlap = 0.5 * (min_dist - dist);
                        self.atoms[i].x -= nx * overlap;
                        self.atoms[i].y -= ny * overlap;
                        self.atoms[j].x += nx * overlap;
                        self.atoms[j].y += ny * overlap;

                        // Elastic equal-mass velocity impulse along normal
                        let dvx = self.atoms[i].vx - self.atoms[j].vx;
                        let dvy = self.atoms[i].vy - self.atoms[j].vy;
                        let rel_norm = dvx * nx + dvy * ny;
                        if rel_norm > 0.0 {
                            self.atoms[i].vx -= rel_norm * nx;
                            self.atoms[i].vy -= rel_norm * ny;
                            self.atoms[j].vx += rel_norm * nx;
                            self.atoms[j].vy += rel_norm * ny;
                            events.push(SimEvent::AtomBounced {
                                x: (self.atoms[i].x + self.atoms[j].x) * 0.5,
                                y: (self.atoms[i].y + self.atoms[j].y) * 0.5,
                            });
                        }
                    }
                }
            }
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

        let ray_speed = 24.0; // cells per second
        let mut anchored_any = false;
        let mut idx = 0;

        while idx < self.rays.len() {
            // Check if any atom intersects this growing ray
            let occupied = self.rays[idx].occupied_cells(self.cols, self.rows);
            let mut hit_pos = None;
            'outer: for &(c, r) in &occupied {
                for atom in &self.atoms {
                    if circle_intersects_cell(atom.x, atom.y, atom.radius * 0.92, c, r) {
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

            // Advance ray
            self.rays[idx].extent_cells += ray_speed * dt;
            let steps = self.rays[idx].extent_cells.floor() as isize;
            let (dx, dy) = self.rays[idx].dir.step();
            let tip_c = self.rays[idx].origin_col as isize + dx * steps;
            let tip_r = self.rays[idx].origin_row as isize + dy * steps;

            if self.is_solid(tip_c, tip_r) {
                // Ray anchored against boundary or existing wall!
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
            let ratio = self.cleared_ratio();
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

    /// Connected-component flood fill across all `Cell::Active` regions; any region containing
    /// zero atoms is converted to `Cell::Captured`.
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

        newly_captured
    }

    fn handle_timeout(&mut self, events: &mut Vec<SimEvent>) {
        if self.lives > 0 {
            self.lives -= 1;
        }
        if self.lives == 0 {
            self.rays.clear();
            self.game_over = true;
            events.push(SimEvent::TimeExpired {
                lives_left: 0,
                spawned_hazard: false,
            });
            events.push(SimEvent::GameOver);
            return;
        }

        // Grant +45s emergency overtime; in ModernArcade also spawn a high-speed rogue hazard atom
        self.time_remaining = 45.0;
        let mut spawned_hazard = false;
        if self.physics_mode == PhysicsMode::ModernArcade && self.atoms.len() < 64 {
            for _ in 0..32 {
                let c = (self.next_rand_f32() * self.cols as f32).floor() as usize;
                let r = (self.next_rand_f32() * self.rows as f32).floor() as usize;
                if c < self.cols && r < self.rows && self.cell(c, r) == Cell::Active {
                    let ang = 0.4 + self.next_rand_f32() * 0.8;
                    let spd = 13.5;
                    self.atoms.push(Atom {
                        x: c as f32 + 0.5,
                        y: r as f32 + 0.5,
                        vx: ang.cos() * spd,
                        vy: ang.sin() * spd,
                        radius: 0.44,
                        phase: 0.0,
                    });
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
        // Place both atoms near the far-left column so slicing at col=6 captures columns 7..28 (>75%)
        chamber.atoms = vec![
            Atom {
                x: 2.0,
                y: 5.0,
                vx: 0.0,
                vy: 0.0,
                radius: 0.4,
                phase: 0.0,
            },
            Atom {
                x: 3.0,
                y: 14.0,
                vx: 0.0,
                vy: 0.0,
                radius: 0.4,
                phase: 0.0,
            },
        ];
        chamber.orientation = Orientation::Vertical;
        chamber.fire_wall(6, 10);

        for _ in 0..30 {
            chamber.step(0.03);
        }

        assert!(
            chamber.level_cleared,
            "expected >=75% chamber capture to clear level"
        );
        assert!(chamber.cleared_ratio() >= CLEAR_TARGET_RATIO);
    }

    #[test]
    fn independent_dual_rays_allow_unhit_side_to_anchor() {
        let mut chamber = Chamber::new(2, PhysicsMode::default());
        // Atom sits directly above (10, 10) at (10.5, 6.5) to shatter the Up ray while Down ray anchors
        chamber.atoms = vec![Atom {
            x: 10.5,
            y: 6.5,
            vx: 0.0,
            vy: 0.0,
            radius: 0.45,
            phase: 0.0,
        }];
        chamber.lives = 3;
        chamber.orientation = Orientation::Vertical;
        chamber.fire_wall(10, 10);

        for _ in 0..30 {
            chamber.step(0.02);
        }

        assert_eq!(chamber.lives, 2, "Up ray collision should cost 1 life");
        assert_eq!(
            chamber.cell(10, 19),
            Cell::Wall,
            "Down ray should independently finish anchoring to bottom wall"
        );
        assert_eq!(
            chamber.cell(10, 2),
            Cell::Active,
            "Shattered Up ray cells should remain Active"
        );
    }

    #[test]
    fn pause_freezes_simulation_and_timeout_penalizes_lives() {
        let mut chamber = Chamber::new(1, PhysicsMode::ModernArcade);
        let initial_atoms = chamber.atoms.len();
        chamber.time_remaining = 0.02;
        chamber.lives = 2;

        // Paused step must not advance clock or atoms
        chamber.paused = true;
        assert!(chamber.step(0.05).is_empty());
        assert!((chamber.time_remaining - 0.02).abs() < 1e-6);

        // Unpaused step crosses 0s -> loses 1 life, enters 45s overtime, spawns hazard atom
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

        // Final timeout with 1 life triggers GameOver
        chamber.time_remaining = 0.01;
        let end_events = chamber.step(0.05);
        assert_eq!(chamber.lives, 0);
        assert!(chamber.game_over);
        assert!(end_events.iter().any(|e| matches!(e, SimEvent::GameOver)));
    }
}
