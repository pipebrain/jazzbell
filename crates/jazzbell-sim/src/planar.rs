//! True 2D Thick-Polygon Boolean CSG Arena for JazzBell v0.0.10 (`45° ╱` & `Free ∠`).
//!
//! Eliminates the 1D centerline vs. 2D thick-wall representation mismatch by maintaining
//! the active playfield directly as exact 2D polygons (`active_shapes`) via integer-robust
//! polygon boolean operations (`i_overlay`) and Delaunay triangulation (`i_triangle`):
//!
//! 1. `Active = connected components of (Active \ NewThickBeamRect) containing >= 1 atom`
//! 2. `Wall   = (Arena \ Active) ∩ Offset(Active, +1.0 cell)`
//! 3. `Captured = (Arena \ Active) \ Wall`
//!
//! Guarantees zero overlapping walls at any angle (`0°..360°`), zero centerline pinhole
//! leaks at stub tips, automatic dissolution of buried walls/tails, and native floating islands.

use i_overlay::core::fill_rule::FillRule;
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::float::single::SingleFloatOverlay;
use i_overlay::mesh::float::outline::offset::OutlineOffset;
use i_overlay::mesh::float::style::{LineJoin, OutlineStyle};
use i_triangle::float::triangulatable::Triangulatable;

/// Exact half-thickness (`0.50` cells => `1.00` full cell width) matching orthogonal 2-Way/Quad/Chaos walls.
pub const VECTOR_WALL_HALF_THICK: f32 = 0.50;
const WALL_FULL_THICK: f32 = VECTOR_WALL_HALF_THICK * 2.0;

pub type Pt = [f32; 2];
pub type PolyContour = Vec<Pt>;
pub type PolyShape = Vec<PolyContour>;

#[derive(Debug, Clone, Copy)]
pub struct WallSeg {
    pub a: Pt,
    pub b: Pt,
}

/// Exact 4-corner flush-trimmed planar beam in isotropic chamber grid coordinates
/// (used for active growing plasma beams and the aiming preview laser sight).
#[derive(Debug, Clone, Copy)]
pub struct TrimmedBeam {
    pub start_mid: Pt,
    pub end_mid: Pt,
    pub half_width: f32,
    pub da: f32,
    pub db: f32,
}

/// Mitered inward perimeter bevel quad along a boundary contour edge of `wall_shapes`.
#[derive(Debug, Clone, Copy)]
pub struct WallRimQuad {
    pub a_outer: Pt,
    pub b_outer: Pt,
    pub b_inner: Pt,
    pub a_inner: Pt,
    /// Directional top-left 3D lighting factor in `[0.0, 1.0]`.
    pub top_left_light: f32,
}

#[derive(Debug, Clone)]
pub struct VectorRay {
    pub origin: Pt,
    pub dir: Pt,
    pub side: u8,
    pub current_len: f32,
    /// Distance from `origin` along `dir` to the nearest `active_shapes` boundary edge.
    pub hit_dist: f32,
    /// Distance where the full `1.0`-cell beam width finishes meeting `hit_edge`.
    pub anchor_len: f32,
    pub target_hit: Pt,
    pub hit_edge: WallSeg,
}

impl VectorRay {
    #[inline]
    pub fn tip(&self) -> Pt {
        [
            self.origin[0] + self.dir[0] * self.current_len,
            self.origin[1] + self.dir[1] * self.current_len,
        ]
    }
}

pub struct PlanarArena {
    pub width: f32,
    pub height: f32,
    pub arena_contour: PolyContour,
    /// Disjoint 2D active playfield shapes (`shape[0]` outer contour, `shape[1..]` interior holes).
    pub active_shapes: Vec<PolyShape>,
    /// Unified zero-overlap 2D `1.0`-cell wall polygons bordering `active_shapes`.
    pub wall_shapes: Vec<PolyShape>,
    /// Unified 2D captured void polygons (`Arena \ (Active ∪ Wall)`).
    pub captured_shapes: Vec<PolyShape>,
    /// Delaunay-triangulated GPU meshes for walls and captured voids.
    pub wall_tris: Vec<[Pt; 3]>,
    pub wall_rim_quads: Vec<WallRimQuad>,
    pub captured_tris: Vec<[Pt; 3]>,
    /// Active growing plasma rays currently in flight.
    pub active_rays: Vec<VectorRay>,
    /// Area strictly inside `captured_shapes` (excludes active space and wall border area).
    pub captured_void_area: f32,
    /// Cleared ratio `1.0 - (active_area / total_area)` matching grid modes (`Wall + Captured`).
    pub cleared_ratio: f32,
}

impl PlanarArena {
    pub fn new(width: f32, height: f32) -> Self {
        let arena_contour = vec![[0.0, 0.0], [width, 0.0], [width, height], [0.0, height]];
        Self {
            width,
            height,
            active_shapes: vec![vec![arena_contour.clone()]],
            arena_contour,
            wall_shapes: Vec::new(),
            captured_shapes: Vec::new(),
            wall_tris: Vec::new(),
            wall_rim_quads: Vec::new(),
            captured_tris: Vec::new(),
            active_rays: Vec::new(),
            captured_void_area: 0.0,
            cleared_ratio: 0.0,
        }
    }

    pub fn reset(&mut self) {
        self.active_shapes = vec![vec![self.arena_contour.clone()]];
        self.wall_shapes.clear();
        self.captured_shapes.clear();
        self.wall_tris.clear();
        self.wall_rim_quads.clear();
        self.captured_tris.clear();
        self.active_rays.clear();
        self.captured_void_area = 0.0;
        self.cleared_ratio = 0.0;
    }

    /// Returns `true` if `p` lies strictly inside an active playfield polygon.
    pub fn is_point_in_active_space(&self, p: Pt) -> bool {
        if p[0] <= 0.05 || p[1] <= 0.05 || p[0] >= self.width - 0.05 || p[1] >= self.height - 0.05 {
            return false;
        }
        self.active_shapes
            .iter()
            .any(|shape| point_in_shape(p, shape))
    }

    /// Returns `true` if `p` lies inside a captured void polygon.
    pub fn is_point_in_captured_space(&self, p: Pt) -> bool {
        self.captured_shapes
            .iter()
            .any(|shape| point_in_shape(p, shape))
    }

    /// Option A Auto-Flush & Collinear Stub-Continuation Launch Origin Resolver on 2D `active_shapes`:
    /// 1. **Collinear Partial-Stub Snap:** Clicking on or in front of a `1.0`-cell broken partial wall's
    ///    90-degree butt-cap (at matching beam angle) snaps dead-center onto the stub's centerline so
    ///    continuing a half-shattered wall never produces a stair-step jog.
    /// 2. **Bidirectional Parallel Flush-Snap:** Clicking within `0.78` cells of a parallel active wall
    ///    snaps to `0.498` cells so adjacent parallel walls fuse edge-to-edge without `1px` dark cracks.
    pub fn resolve_launch_origin(&self, raw: Pt, angle_rad: f32) -> Option<Pt> {
        let dir = [angle_rad.cos(), angle_rad.sin()];
        // Kiss 0.002 cells (0.08 px) into parallel active faces so 2D CSG seals watertight with zero sliver gap!
        let parallel_clearance = VECTOR_WALL_HALF_THICK - 2e-3;
        let parallel_pull_band = VECTOR_WALL_HALF_THICK + 0.28; // 0.78 cells
        let angled_clearance = 0.08f32;

        // First check if `raw` (even if clicked up to 0.25 cells onto the broken tip itself!) continues a partial stub
        if let Some((stub_shape_idx, stub_pt)) = self.find_collinear_stub_continuation(raw, dir) {
            let host_shape = &self.active_shapes[stub_shape_idx];
            if self.passes_clearance_postcheck(stub_pt, dir, host_shape) {
                return Some(stub_pt);
            }
        }

        let shape_idx = self
            .active_shapes
            .iter()
            .position(|shape| point_in_shape(raw, shape))?;
        let host_shape = &self.active_shapes[shape_idx];

        let mut p = raw;

        // Pull near-parallel clicks in `(0.498 ..= 0.78)` flush against the nearest parallel wall
        // so double walls fuse cleanly instead of leaving a 1-pixel dark captured hairline seam.
        let mut best_pull: Option<(f32, Pt)> = None;
        for contour in host_shape {
            let n = contour.len();
            if n < 3 {
                continue;
            }
            for i in 0..n {
                let a = contour[i];
                let b = contour[(i + 1) % n];
                let edx = b[0] - a[0];
                let edy = b[1] - a[1];
                let elen = edx.hypot(edy);
                if elen <= WALL_FULL_THICK + 0.05 {
                    continue;
                }
                let tw = [edx / elen, edy / elen];
                let inward_n = [-tw[1], tw[0]];
                let sin_phi = cross2(dir, tw).abs();
                if sin_phi < 0.20 {
                    let (dist, closest) = dist_and_closest_on_seg(p, a, b);
                    if dist > parallel_clearance && dist <= parallel_pull_band {
                        let dx = (p[0] - closest[0]) / dist;
                        let dy = (p[1] - closest[1]) / dist;
                        if dx * inward_n[0] + dy * inward_n[1] > 0.92 {
                            let pulled = [
                                closest[0] + inward_n[0] * parallel_clearance,
                                closest[1] + inward_n[1] * parallel_clearance,
                            ];
                            if best_pull.is_none_or(|(bd, _)| dist < bd)
                                && point_in_shape(pulled, host_shape)
                            {
                                best_pull = Some((dist, pulled));
                            }
                        }
                    }
                }
            }
        }
        if let Some((_, pulled_pt)) = best_pull {
            p = pulled_pt;
        }

        for _ in 0..3 {
            for contour in host_shape {
                let n = contour.len();
                if n < 3 {
                    continue;
                }
                for i in 0..n {
                    let a = contour[i];
                    let b = contour[(i + 1) % n];
                    let edx = b[0] - a[0];
                    let edy = b[1] - a[1];
                    let elen = edx.hypot(edy);
                    if elen <= 1e-5 {
                        continue;
                    }
                    let tw = [edx / elen, edy / elen];
                    let inward_n = [-tw[1], tw[0]];
                    let sin_phi = cross2(dir, tw).abs();
                    // Only treat edges longer than a 1.0-cell peninsula butt-cap as parallel walls
                    let is_parallel_wall = sin_phi < 0.35 && elen > WALL_FULL_THICK + 0.05;
                    let req = if is_parallel_wall {
                        parallel_clearance
                    } else {
                        angled_clearance
                    };

                    let (dist, closest) = dist_and_closest_on_seg(p, a, b);
                    if dist < req {
                        let away = if dist > 1e-5 {
                            let dx = (p[0] - closest[0]) / dist;
                            let dy = (p[1] - closest[1]) / dist;
                            if dx * inward_n[0] + dy * inward_n[1] >= 0.0 {
                                [dx, dy]
                            } else {
                                inward_n
                            }
                        } else {
                            inward_n
                        };
                        p = [closest[0] + away[0] * req, closest[1] + away[1] * req];
                    }
                }
            }
        }

        if !self.passes_clearance_postcheck(p, dir, host_shape) {
            return None;
        }

        Some(p)
    }

    fn passes_clearance_postcheck(&self, p: Pt, dir: Pt, host_shape: &PolyShape) -> bool {
        if !point_in_shape(p, host_shape) {
            return false;
        }
        for contour in host_shape {
            let n = contour.len();
            for i in 0..n {
                let a = contour[i];
                let b = contour[(i + 1) % n];
                let edx = b[0] - a[0];
                let edy = b[1] - a[1];
                let elen = edx.hypot(edy);
                if elen <= 1e-5 {
                    continue;
                }
                let tw = [edx / elen, edy / elen];
                let sin_phi = cross2(dir, tw).abs();
                let is_parallel_wall = sin_phi < 0.35 && elen > WALL_FULL_THICK + 0.05;
                let req = if is_parallel_wall {
                    VECTOR_WALL_HALF_THICK - 5e-3
                } else {
                    0.04
                };
                let (dist, _) = dist_and_closest_on_seg(p, a, b);
                if dist < req {
                    return false;
                }
            }
        }
        true
    }

    /// Detects `1.0`-cell flat peninsula butt-caps aligned with `dir` and snaps `raw` onto the
    /// stub's exact centerline when `raw` lies on or in unobstructed view of the broken tip.
    fn find_collinear_stub_continuation(&self, raw: Pt, dir: Pt) -> Option<(usize, Pt)> {
        let mut best: Option<(f32, usize, Pt)> = None;

        for (shape_idx, shape) in self.active_shapes.iter().enumerate() {
            for contour in shape {
                let n = contour.len();
                if n < 4 {
                    continue;
                }
                for i in 0..n {
                    let a = contour[i];
                    let b = contour[(i + 1) % n];
                    let edx = b[0] - a[0];
                    let edy = b[1] - a[1];
                    let elen = edx.hypot(edy);
                    if !(0.82..=1.18).contains(&elen) {
                        continue;
                    }
                    let tw = [edx / elen, edy / elen];
                    let inward_n = [-tw[1], tw[0]];

                    // Aiming direction must be collinear with the partial stub's axis (within ~3.6 deg)
                    let align = (dir[0] * inward_n[0] + dir[1] * inward_n[1]).abs();
                    if align < 0.998 {
                        continue;
                    }

                    // Adjacent peninsula side walls must turn ~90 degrees back along `±inward_n`
                    let prev = contour[(i + n - 1) % n];
                    let next = contour[(i + 2) % n];
                    let p_dx = a[0] - prev[0];
                    let p_dy = a[1] - prev[1];
                    let p_len = p_dx.hypot(p_dy);
                    let n_dx = next[0] - b[0];
                    let n_dy = next[1] - b[1];
                    let n_len = n_dx.hypot(n_dy);
                    if p_len < 0.15 || n_len < 0.15 {
                        continue;
                    }
                    let p_par = ((p_dx * inward_n[0] + p_dy * inward_n[1]) / p_len).abs();
                    let n_par = ((n_dx * inward_n[0] + n_dy * inward_n[1]) / n_len).abs();
                    if p_par < 0.94 || n_par < 0.94 {
                        continue;
                    }

                    let cap_mid = [0.5 * (a[0] + b[0]), 0.5 * (a[1] + b[1])];
                    let rel = [raw[0] - cap_mid[0], raw[1] - cap_mid[1]];
                    let along = rel[0] * inward_n[0] + rel[1] * inward_n[1];
                    let lateral = rel[0] * tw[0] + rel[1] * tw[1];

                    if along < -0.25 || lateral.abs() > VECTOR_WALL_HALF_THICK + 0.14 {
                        continue;
                    }

                    let clamped_along = along.max(0.10);
                    let cand = [
                        cap_mid[0] + inward_n[0] * clamped_along,
                        cap_mid[1] + inward_n[1] * clamped_along,
                    ];
                    if !point_in_shape(cand, shape) {
                        continue;
                    }

                    // Confirm unobstructed line-of-sight straight back from `cand` into this butt-cap
                    if let Some((hit_t, _, _)) =
                        self.cast_to_active_boundary(cand, [-inward_n[0], -inward_n[1]])
                        && (hit_t - clamped_along).abs() <= 0.05
                        && best.is_none_or(|(best_d, _, _)| clamped_along < best_d)
                    {
                        best = Some((clamped_along, shape_idx, cand));
                    }
                }
            }
        }

        best.map(|(_, idx, pt)| (idx, pt))
    }

    /// Casts a ray from `origin` along `dir` to the nearest boundary contour edge of `active_shapes`.
    fn cast_to_active_boundary(&self, origin: Pt, dir: Pt) -> Option<(f32, Pt, WallSeg)> {
        let mut best_t = f32::INFINITY;
        let mut best_pt = origin;
        let mut best_edge = WallSeg {
            a: origin,
            b: origin,
        };

        for shape in &self.active_shapes {
            for contour in shape {
                let n = contour.len();
                for i in 0..n {
                    let a = contour[i];
                    let b = contour[(i + 1) % n];
                    if let Some((t, hit)) = ray_segment_hit(origin, dir, a, b)
                        && t > 1e-3
                        && t < best_t
                    {
                        best_t = t;
                        best_pt = hit;
                        best_edge = WallSeg { a, b };
                    }
                }
            }
        }

        if best_t.is_finite() {
            Some((best_t, best_pt, best_edge))
        } else {
            None
        }
    }

    /// Spawns two opposite continuous rays at `angle_rad` from auto-flush-snapped `origin`.
    pub fn fire_sloped_wall(&mut self, raw_origin: Pt, angle_rad: f32) -> bool {
        if !self.active_rays.is_empty() {
            return false;
        }
        let Some(origin) = self.resolve_launch_origin(raw_origin, angle_rad) else {
            return false;
        };

        let dir_pos = [angle_rad.cos(), angle_rad.sin()];
        let dir_neg = [-dir_pos[0], -dir_pos[1]];

        for (side, dir) in [(0u8, dir_pos), (1u8, dir_neg)] {
            if let Some((hit_dist, hit_pt, hit_edge)) = self.cast_to_active_boundary(origin, dir)
                && hit_dist > 0.04
            {
                let normal = [-dir[1], dir[0]];
                let (u_pos, u_neg) = pullback_against_edge(
                    [-dir[0], -dir[1]],
                    normal,
                    VECTOR_WALL_HALF_THICK,
                    hit_edge,
                );
                let b_pos = (hit_dist - u_pos).max(0.0);
                let b_neg = (hit_dist - u_neg).max(0.0);
                let anchor_len = b_pos.max(b_neg);
                if anchor_len > 0.02 {
                    self.active_rays.push(VectorRay {
                        origin,
                        dir,
                        side,
                        current_len: 0.04f32.min(anchor_len),
                        hit_dist,
                        anchor_len,
                        target_hit: hit_pt,
                        hit_edge,
                    });
                }
            }
        }

        !self.active_rays.is_empty()
    }

    /// Carves an anchored ray segment `[origin .. anchor_len]` of width `1.0` cell out of
    /// `active_shapes`, drops any newly severed 2D regions containing zero atoms, and
    /// rebuilds unified zero-overlap `wall_shapes`, `captured_shapes`, and GPU triangle meshes.
    ///
    /// Returns the newly increased cleared area (in grid-cell-squared units).
    pub fn anchor_ray_and_recompute(&mut self, ray: &VectorRay, atom_positions: &[Pt]) -> f32 {
        let prev_ratio = self.cleared_ratio;

        // If the twin opposite ray from `ray.origin` already anchored into `wall_shapes`,
        // overlap backward by 0.06 cells into that wall so fixed-point CSG leaves zero 1-ULP seam.
        let back_probe = [
            ray.origin[0] - ray.dir[0] * 0.06,
            ray.origin[1] - ray.dir[1] * 0.06,
        ];
        let twin_already_walled = self
            .wall_shapes
            .iter()
            .any(|s| point_in_shape(back_probe, s));
        let t_start = if twin_already_walled { -0.06 } else { 0.0 };
        let t_end = ray.anchor_len + 0.06;

        let nx = -ray.dir[1];
        let ny = ray.dir[0];
        let hw = VECTOR_WALL_HALF_THICK;

        let p_start = [
            ray.origin[0] + ray.dir[0] * t_start,
            ray.origin[1] + ray.dir[1] * t_start,
        ];
        let p_end = [
            ray.origin[0] + ray.dir[0] * t_end,
            ray.origin[1] + ray.dir[1] * t_end,
        ];

        // Orient beam rectangle with positive signed area (`CCW` in math coords)
        let beam_rect: PolyContour = vec![
            [p_start[0] - hw * nx, p_start[1] - hw * ny],
            [p_end[0] - hw * nx, p_end[1] - hw * ny],
            [p_end[0] + hw * nx, p_end[1] + hw * ny],
            [p_start[0] + hw * nx, p_start[1] + hw * ny],
        ];

        // 1. Subtract the real `1.0`-cell thick beam rectangle from `active_shapes`!
        let candidate_active =
            self.active_shapes
                .overlay(&beam_rect, OverlayRule::Difference, FillRule::EvenOdd);

        // 2. Keep only connected 2D active components that contain at least one atom
        //    (safety fallback: if all atoms lay momentarily inside numerical boundary tolerance,
        //    keep components closest to each atom so active space never vanishes empty).
        let mut next_active: Vec<PolyShape> = Vec::new();
        for shape in &candidate_active {
            if shape_net_area(shape) < 0.02 {
                continue;
            }
            let has_atom = atom_positions
                .iter()
                .any(|&ap| point_in_shape(ap, shape) || dist_to_shape_boundary(ap, shape) <= 0.05);
            if has_atom {
                next_active.push(shape.clone());
            }
        }
        if next_active.is_empty() && !candidate_active.is_empty() && !atom_positions.is_empty() {
            for &ap in atom_positions {
                if let Some(best) = candidate_active.iter().min_by(|a, b| {
                    dist_to_shape_boundary(ap, a)
                        .partial_cmp(&dist_to_shape_boundary(ap, b))
                        .unwrap_or(std::cmp::Ordering::Equal)
                }) && !next_active.contains(best)
                {
                    next_active.push(best.clone());
                }
            }
        }

        self.active_shapes = next_active;
        simplify_shapes(&mut self.active_shapes, 2.5e-3);
        self.rebuild_derived_wall_and_captured_meshes();

        let total_area = (self.width * self.height).max(1.0);
        ((self.cleared_ratio - prev_ratio).max(0.0)) * total_area
    }

    /// Recomputes `wall_shapes`, `captured_shapes`, Delaunay triangles, perimeter bevel quads,
    /// and `cleared_ratio` purely from `self.active_shapes` (single source of truth).
    pub fn rebuild_derived_wall_and_captured_meshes(&mut self) {
        let total_area = (self.width * self.height).max(1.0);
        let active_area: f32 = self.active_shapes.iter().map(|s| shape_net_area(s)).sum();

        // `non_active = Arena \ Active`
        let non_active = self.arena_contour.overlay(
            &self.active_shapes,
            OverlayRule::Difference,
            FillRule::EvenOdd,
        );

        if non_active.is_empty() {
            self.wall_shapes.clear();
            self.captured_shapes.clear();
            self.wall_tris.clear();
            self.wall_rim_quads.clear();
            self.captured_tris.clear();
            self.captured_void_area = 0.0;
            self.cleared_ratio = 0.0;
            return;
        }

        // `active_halo = Offset(Active, +1.00 cell)` with sharp mitered corners (beveling only extreme < ~14 deg spikes)
        let style = OutlineStyle::new(WALL_FULL_THICK).line_join(LineJoin::Miter(0.24));
        let active_halo = self.active_shapes.outline(&style);

        // `Wall = non_active ∩ active_halo` (automatically dissolves all buried walls > 1.0 cell from active space!)
        self.wall_shapes =
            non_active.overlay(&active_halo, OverlayRule::Intersect, FillRule::EvenOdd);
        simplify_shapes(&mut self.wall_shapes, 2.5e-3);

        // `Captured = non_active \ active_halo`
        self.captured_shapes =
            non_active.overlay(&active_halo, OverlayRule::Difference, FillRule::EvenOdd);
        simplify_shapes(&mut self.captured_shapes, 2.5e-3);

        self.captured_void_area = self.captured_shapes.iter().map(|s| shape_net_area(s)).sum();
        self.cleared_ratio = (1.0 - (active_area / total_area)).clamp(0.0, 1.0);

        self.wall_tris = triangulate_shapes(&self.wall_shapes);
        self.wall_rim_quads = build_wall_rim_quads(&self.wall_shapes, 0.11);
        self.captured_tris = triangulate_shapes(&self.captured_shapes);
    }

    /// Computes a zero-overlap beam for an active growing ray:
    /// exact 90-degree butt cut at `origin` (`da == 0`), exact 90-degree front edge while
    /// growing in open space (`db == 0`), and flush-clipped against `ray.hit_edge`.
    pub fn trimmed_active_ray_beam(&self, ray: &VectorRay, half_width: f32) -> Option<TrimmedBeam> {
        let tangent = ray.dir;
        let normal = [-tangent[1], tangent[0]];
        let (u_pos, u_neg) =
            pullback_against_edge([-tangent[0], -tangent[1]], normal, half_width, ray.hit_edge);
        let max_b_pos = (ray.hit_dist - u_pos).max(0.0);
        let max_b_neg = (ray.hit_dist - u_neg).max(0.0);
        let b_pos = ray.current_len.min(max_b_pos).max(0.0);
        let b_neg = ray.current_len.min(max_b_neg).max(0.0);

        build_trimmed_beam(ray.origin, tangent, half_width, 0.0, 0.0, b_pos, b_neg)
    }

    /// Computes a zero-overlap aiming preview guide and snapped reticle origin spanning
    /// strictly inside `active_shapes` from wall-face to wall-face.
    pub fn preview_trimmed_beam(
        &self,
        raw_origin: Pt,
        angle_rad: f32,
        half_width: f32,
    ) -> Option<(Pt, TrimmedBeam)> {
        let origin = self.resolve_launch_origin(raw_origin, angle_rad)?;
        let dir_pos = [angle_rad.cos(), angle_rad.sin()];
        let dir_neg = [-dir_pos[0], -dir_pos[1]];
        let (dist_a, hit_a, edge_a) = self.cast_to_active_boundary(origin, dir_pos)?;
        let (dist_b, hit_b, edge_b) = self.cast_to_active_boundary(origin, dir_neg)?;
        let _ = (dist_a, dist_b);

        let dx = hit_a[0] - hit_b[0];
        let dy = hit_a[1] - hit_b[1];
        let len = dx.hypot(dy);
        if len <= 1e-4 {
            return None;
        }
        let tangent = [dx / len, dy / len];
        let normal = [-tangent[1], tangent[0]];

        let (a_pos, a_neg) = pullback_against_edge(tangent, normal, half_width, edge_b);
        let (u_b_pos, u_b_neg) =
            pullback_against_edge([-tangent[0], -tangent[1]], normal, half_width, edge_a);
        let b_pos = (len - u_b_pos).max(a_pos);
        let b_neg = (len - u_b_neg).max(a_neg);

        let tb = build_trimmed_beam(hit_b, tangent, half_width, a_pos, a_neg, b_pos, b_neg)?;
        Some((origin, tb))
    }

    /// Exact circle reflection against all closed 2D boundary contour edges of `active_shapes`.
    pub fn reflect_atom(&self, pos: &mut Pt, vel: &mut Pt, radius: f32) -> bool {
        let mut bounced = false;

        for shape in &self.active_shapes {
            for contour in shape {
                let n = contour.len();
                for i in 0..n {
                    let a = contour[i];
                    let b = contour[(i + 1) % n];
                    let (dist, closest) = dist_and_closest_on_seg(*pos, a, b);
                    if dist >= radius {
                        continue;
                    }

                    let edx = b[0] - a[0];
                    let edy = b[1] - a[1];
                    let elen = edx.hypot(edy).max(1e-5);
                    // Inward normal pointing strictly into `active_shapes`
                    let in_nx = -edy / elen;
                    let in_ny = edx / elen;

                    let (nx, ny) = if dist > 1e-5 {
                        let rx = (pos[0] - closest[0]) / dist;
                        let ry = (pos[1] - closest[1]) / dist;
                        if rx * in_nx + ry * in_ny >= 0.0 {
                            (rx, ry)
                        } else {
                            (in_nx, in_ny)
                        }
                    } else {
                        (in_nx, in_ny)
                    };

                    pos[0] = closest[0] + nx * (radius + 1e-3);
                    pos[1] = closest[1] + ny * (radius + 1e-3);

                    let v_dot_n = vel[0] * nx + vel[1] * ny;
                    if v_dot_n < 0.0 {
                        vel[0] -= 2.0 * v_dot_n * nx;
                        vel[1] -= 2.0 * v_dot_n * ny;
                        bounced = true;
                    }
                }
            }
        }

        // If an atom center ever slipped slightly across a concave vertex corner, project it back inside
        if !self.active_shapes.is_empty()
            && !self.active_shapes.iter().any(|s| point_in_shape(*pos, s))
        {
            let mut best_d = f32::INFINITY;
            let mut best_push = *pos;
            for shape in &self.active_shapes {
                for contour in shape {
                    let n = contour.len();
                    for i in 0..n {
                        let a = contour[i];
                        let b = contour[(i + 1) % n];
                        let (d, q) = dist_and_closest_on_seg(*pos, a, b);
                        if d < best_d {
                            best_d = d;
                            let edx = b[0] - a[0];
                            let edy = b[1] - a[1];
                            let elen = edx.hypot(edy).max(1e-5);
                            let in_nx = -edy / elen;
                            let in_ny = edx / elen;
                            best_push = [
                                q[0] + in_nx * (radius + 2e-3),
                                q[1] + in_ny * (radius + 2e-3),
                            ];
                        }
                    }
                }
            }
            *pos = best_push;
        }

        bounced
    }
}

fn pullback_against_edge(in_dir: Pt, normal: Pt, half_width: f32, edge: WallSeg) -> (f32, f32) {
    let edx = edge.b[0] - edge.a[0];
    let edy = edge.b[1] - edge.a[1];
    let elen = edx.hypot(edy);
    if elen <= 1e-5 {
        return (0.0, 0.0);
    }
    let bt = [edx / elen, edy / elen];
    let mut m = [-bt[1], bt[0]];
    let mut sin_phi = in_dir[0] * m[0] + in_dir[1] * m[1];
    if sin_phi < 0.0 {
        m = [-m[0], -m[1]];
        sin_phi = -sin_phi;
    }
    if sin_phi < 0.18 {
        return (0.0, 0.0);
    }
    let denom = sin_phi.max(0.28);
    let cos_phi = normal[0] * m[0] + normal[1] * m[1];
    // `edge` is already the outer face of the wall/border (`bar_hw = 0.0`)
    let t_pos = (-half_width * cos_phi) / denom;
    let t_neg = (half_width * cos_phi) / denom;
    (t_pos, t_neg)
}

fn build_trimmed_beam(
    origin: Pt,
    tangent: Pt,
    half_width: f32,
    a_pos: f32,
    a_neg: f32,
    b_pos: f32,
    b_neg: f32,
) -> Option<TrimmedBeam> {
    if (b_pos - a_pos) + (b_neg - a_neg) <= 1e-3 {
        return None;
    }
    let mid_a = 0.5 * (a_pos + a_neg);
    let mid_b = 0.5 * (b_pos + b_neg);
    let da = 0.5 * (a_pos - a_neg);
    let db = 0.5 * (b_pos - b_neg);

    let start_mid = [
        origin[0] + mid_a * tangent[0],
        origin[1] + mid_a * tangent[1],
    ];
    let end_mid = [
        origin[0] + mid_b * tangent[0],
        origin[1] + mid_b * tangent[1],
    ];
    Some(TrimmedBeam {
        start_mid,
        end_mid,
        half_width,
        da,
        db,
    })
}

fn simplify_shapes(shapes: &mut Vec<PolyShape>, eps: f32) {
    for shape in shapes.iter_mut() {
        for contour in shape.iter_mut() {
            simplify_contour(contour, eps);
        }
        shape.retain(|c| c.len() >= 3);
    }
    shapes.retain(|s| !s.is_empty() && shape_net_area(s) >= 0.01);
}

fn simplify_contour(contour: &mut PolyContour, eps: f32) {
    loop {
        if contour.len() <= 3 {
            break;
        }
        let mut changed = false;
        let mut i = 0;
        while i < contour.len() && contour.len() > 3 {
            let n = contour.len();
            let prev = contour[(i + n - 1) % n];
            let curr = contour[i];
            let next = contour[(i + 1) % n];

            let d_prev = (curr[0] - prev[0]).hypot(curr[1] - prev[1]);
            let d_next = (next[0] - curr[0]).hypot(next[1] - curr[1]);
            if d_prev < eps || d_next < eps {
                contour.remove(i);
                changed = true;
                continue;
            }

            let cx = next[0] - prev[0];
            let cy = next[1] - prev[1];
            let chord_len = cx.hypot(cy);
            if chord_len > eps {
                let v1 = [curr[0] - prev[0], curr[1] - prev[1]];
                let v2 = [next[0] - curr[0], next[1] - curr[1]];
                let forward = v1[0] * v2[0] + v1[1] * v2[1] > 0.0;
                let perp_dist = (v1[0] * cy - v1[1] * cx).abs() / chord_len;
                if forward && perp_dist < eps {
                    contour.remove(i);
                    changed = true;
                    continue;
                }
            }
            i += 1;
        }
        if !changed {
            break;
        }
    }
}

fn triangulate_shapes(shapes: &[PolyShape]) -> Vec<[Pt; 3]> {
    if shapes.is_empty() {
        return Vec::new();
    }
    let flat = shapes.triangulate().to_triangulation::<usize>();
    let mut tris = Vec::with_capacity(flat.indices.len() / 3);
    for tri_idx in flat.indices.chunks_exact(3) {
        let a = flat.points[tri_idx[0]];
        let b = flat.points[tri_idx[1]];
        let c = flat.points[tri_idx[2]];
        tris.push([a, b, c]);
    }
    tris
}

fn build_wall_rim_quads(wall_shapes: &[PolyShape], rim_width: f32) -> Vec<WallRimQuad> {
    let mut quads = Vec::new();
    let inv_sqrt2 = std::f32::consts::FRAC_1_SQRT_2;

    for shape in wall_shapes {
        for contour in shape {
            let n = contour.len();
            if n < 3 {
                continue;
            }
            let mut edge_in_normals = Vec::with_capacity(n);
            for i in 0..n {
                let a = contour[i];
                let b = contour[(i + 1) % n];
                let dx = b[0] - a[0];
                let dy = b[1] - a[1];
                let len = dx.hypot(dy).max(1e-5);
                edge_in_normals.push([-dy / len, dx / len]);
            }

            let mut inner_verts = Vec::with_capacity(n);
            for i in 0..n {
                let v = contour[i];
                let n_prev = edge_in_normals[(i + n - 1) % n];
                let n_curr = edge_in_normals[i];
                let bx = n_prev[0] + n_curr[0];
                let by = n_prev[1] + n_curr[1];
                let blen = bx.hypot(by);
                let offset_vec = if blen > 1e-4 {
                    let ux = bx / blen;
                    let uy = by / blen;
                    let proj = (ux * n_curr[0] + uy * n_curr[1]).max(0.42);
                    let scale = (1.0 / proj).min(2.35);
                    [ux * rim_width * scale, uy * rim_width * scale]
                } else {
                    [n_curr[0] * rim_width, n_curr[1] * rim_width]
                };
                inner_verts.push([v[0] + offset_vec[0], v[1] + offset_vec[1]]);
            }

            for i in 0..n {
                let a_outer = contour[i];
                let b_outer = contour[(i + 1) % n];
                if (b_outer[0] - a_outer[0]).hypot(b_outer[1] - a_outer[1]) <= 1e-4 {
                    continue;
                }
                let a_inner = inner_verts[i];
                let b_inner = inner_verts[(i + 1) % n];
                let n_in = edge_in_normals[i];
                let n_out = [-n_in[0], -n_in[1]];
                let ndotl = n_out[0] * (-inv_sqrt2) + n_out[1] * (-inv_sqrt2);
                let top_left_light = (ndotl * 0.5 + 0.5).clamp(0.0, 1.0);

                quads.push(WallRimQuad {
                    a_outer,
                    b_outer,
                    b_inner,
                    a_inner,
                    top_left_light,
                });
            }
        }
    }

    quads
}

pub fn shape_net_area(shape: &PolyShape) -> f32 {
    let Some(outer) = shape.first() else {
        return 0.0;
    };
    let mut area = polygon_signed_area(outer).abs();
    for hole in shape.iter().skip(1) {
        area -= polygon_signed_area(hole).abs();
    }
    area.max(0.0)
}

pub fn point_in_shape(p: Pt, shape: &PolyShape) -> bool {
    let Some(outer) = shape.first() else {
        return false;
    };
    if !point_in_polygon(p, outer) {
        return false;
    }
    !shape.iter().skip(1).any(|hole| point_in_polygon(p, hole))
}

fn dist_to_shape_boundary(p: Pt, shape: &PolyShape) -> f32 {
    let mut best = f32::INFINITY;
    for contour in shape {
        let n = contour.len();
        for i in 0..n {
            let (d, _) = dist_and_closest_on_seg(p, contour[i], contour[(i + 1) % n]);
            if d < best {
                best = d;
            }
        }
    }
    best
}

/// Distance, closest surface/box point, and outward unit normal from `p` to the
/// 90-degree oriented bounding box `[0, |b - a|] x [-half_width, +half_width]`.
pub fn dist_and_closest_on_obb(p: Pt, a: Pt, b: Pt, half_width: f32) -> (f32, Pt, Pt) {
    if half_width <= 1e-6 {
        let (dist, closest) = dist_and_closest_on_seg(p, a, b);
        let normal = if dist > 1e-5 {
            [(p[0] - closest[0]) / dist, (p[1] - closest[1]) / dist]
        } else {
            let dx = b[0] - a[0];
            let dy = b[1] - a[1];
            let len = dx.hypot(dy).max(1e-5);
            [-dy / len, dx / len]
        };
        return (dist, closest, normal);
    }

    let abx = b[0] - a[0];
    let aby = b[1] - a[1];
    let len = abx.hypot(aby);
    if len < 1e-6 {
        let dx = p[0] - a[0];
        let dy = p[1] - a[1];
        let d = dx.hypot(dy);
        let n = if d > 1e-5 {
            [dx / d, dy / d]
        } else {
            [0.0, -1.0]
        };
        return (d, a, n);
    }

    let tx = abx / len;
    let ty = aby / len;
    let nx = -ty;
    let ny = tx;

    let rel_x = p[0] - a[0];
    let rel_y = p[1] - a[1];
    let lx = rel_x * tx + rel_y * ty;
    let ly = rel_x * nx + rel_y * ny;

    let cx = lx.clamp(0.0, len);
    let cy = ly.clamp(-half_width, half_width);
    let closest = [a[0] + cx * tx + cy * nx, a[1] + cx * ty + cy * ny];

    let dx = p[0] - closest[0];
    let dy = p[1] - closest[1];
    let dist = dx.hypot(dy);
    if dist > 1e-5 {
        return (dist, closest, [dx / dist, dy / dist]);
    }

    let d_start = lx;
    let d_end = len - lx;
    let d_neg = ly + half_width;
    let d_pos = half_width - ly;
    let min_d = d_start.min(d_end).min(d_neg).min(d_pos);
    if (min_d - d_pos).abs() <= 1e-5 {
        (
            0.0,
            [
                a[0] + cx * tx + half_width * nx,
                a[1] + cx * ty + half_width * ny,
            ],
            [nx, ny],
        )
    } else if (min_d - d_neg).abs() <= 1e-5 {
        (
            0.0,
            [
                a[0] + cx * tx - half_width * nx,
                a[1] + cx * ty - half_width * ny,
            ],
            [-nx, -ny],
        )
    } else if (min_d - d_start).abs() <= 1e-5 {
        (0.0, [a[0] + cy * nx, a[1] + cy * ny], [-tx, -ty])
    } else {
        (
            0.0,
            [a[0] + len * tx + cy * nx, a[1] + len * ty + cy * ny],
            [tx, ty],
        )
    }
}

pub fn dist_and_closest_on_seg(p: Pt, a: Pt, b: Pt) -> (f32, Pt) {
    let abx = b[0] - a[0];
    let aby = b[1] - a[1];
    let len_sq = abx * abx + aby * aby;
    if len_sq < 1e-8 {
        let dx = p[0] - a[0];
        let dy = p[1] - a[1];
        return ((dx * dx + dy * dy).sqrt(), a);
    }
    let t = (((p[0] - a[0]) * abx + (p[1] - a[1]) * aby) / len_sq).clamp(0.0, 1.0);
    let q = [a[0] + t * abx, a[1] + t * aby];
    let dx = p[0] - q[0];
    let dy = p[1] - q[1];
    ((dx * dx + dy * dy).sqrt(), q)
}

fn cross2(a: Pt, b: Pt) -> f32 {
    a[0] * b[1] - a[1] * b[0]
}

fn ray_segment_hit(origin: Pt, dir: Pt, a: Pt, b: Pt) -> Option<(f32, Pt)> {
    let s = [b[0] - a[0], b[1] - a[1]];
    let denom = cross2(dir, s);
    if denom.abs() < 1e-7 {
        return None;
    }
    let diff = [a[0] - origin[0], a[1] - origin[1]];
    let t = cross2(diff, s) / denom;
    let u = cross2(diff, dir) / denom;
    if t >= 0.0 && (-1e-4..=1.0001).contains(&u) {
        let uc = u.clamp(0.0, 1.0);
        Some((t, [a[0] + uc * s[0], a[1] + uc * s[1]]))
    } else {
        None
    }
}

pub fn polygon_signed_area(poly: &[Pt]) -> f32 {
    let n = poly.len();
    if n < 3 {
        return 0.0;
    }
    let mut sum = 0.0f32;
    for i in 0..n {
        let p = poly[i];
        let q = poly[(i + 1) % n];
        sum += p[0] * q[1] - q[0] * p[1];
    }
    0.5 * sum
}

pub fn point_in_polygon(p: Pt, poly: &[Pt]) -> bool {
    let mut inside = false;
    let n = poly.len();
    let mut j = n.saturating_sub(1);
    for i in 0..n {
        let pi = poly[i];
        let pj = poly[j];
        let intersects = ((pi[1] > p[1]) != (pj[1] > p[1]))
            && (p[0] < (pj[0] - pi[0]) * (p[1] - pi[1]) / (pj[1] - pi[1]) + pi[0]);
        if intersects {
            inside = !inside;
        }
        j = i;
    }
    inside
}

#[cfg(test)]
mod tests {
    use super::*;

    fn instant_fire_and_anchor(arena: &mut PlanarArena, pt: Pt, angle_rad: f32, atoms: &[Pt]) {
        assert!(
            arena.fire_sloped_wall(pt, angle_rad),
            "Expected sloped wall fire at {pt:?} angle={} deg to succeed",
            angle_rad.to_degrees()
        );
        let rays: Vec<VectorRay> = arena.active_rays.drain(..).collect();
        for ray in &rays {
            arena.anchor_ray_and_recompute(ray, atoms);
        }
    }

    #[test]
    fn half_broken_peninsula_stub_seals_even_when_second_wall_only_overlaps_thick_tip() {
        // Reproduces the exact v0.0.9 debug trace failure mode (`t=3619 -> t=3984`):
        // 1. A vertical ray from (7.99, 10.07) shatters on top and anchors ONLY downward to y = 20.0.
        // 2. A horizontal wall fires at y = 9.71 (`y in [9.21 .. 10.21]`).
        // Even though the 1D centerlines (y = 10.07 vs y = 9.71) miss by 0.36 cells, their 1.0-cell
        // 2D thick bodies overlap on y in [10.07 .. 10.21] and MUST seal and capture the empty pocket!
        let mut arena = PlanarArena::new(28.0, 20.0);
        let atoms = [[17.86f32, 15.52], [6.99, 7.02]];

        // Vertical shot at (7.99, 10.07); simulate top ray shattering and only downward ray (+Y = pi/2) anchoring!
        assert!(arena.fire_sloped_wall([7.99, 10.07], std::f32::consts::FRAC_PI_2));
        let rays: Vec<VectorRay> = arena.active_rays.drain(..).collect();
        let down_ray = rays
            .iter()
            .find(|r| r.dir[1] > 0.5)
            .expect("Downward ray should exist");
        arena.anchor_ray_and_recompute(down_ray, &atoms);
        assert_eq!(
            arena.captured_shapes.len(),
            0,
            "Dangling peninsula stub alone must not capture void area"
        );

        // Horizontal shot (`0 deg`) at (8.40, 9.71): its 1.0-cell body `y in [9.21, 10.21]` overlaps
        // the stub's top face at `y = 10.07`, sealing off the atom-free bottom-left pocket (`x < 7.49, y > 10.21`)!
        instant_fire_and_anchor(&mut arena, [8.40, 9.71], 0.0, &atoms);

        assert!(
            arena.is_point_in_captured_space([3.5, 15.0]),
            "Bottom-left empty pocket sealed by thick-tip overlap must immediately capture!"
        );
        assert!(
            arena.captured_void_area > 65.0,
            "Expected ~73+ cells^2 captured void, got {}",
            arena.captured_void_area
        );
    }

    #[test]
    fn auto_flush_parallel_snap_and_buried_wall_dissolution_keep_unified_zero_overlap_walls() {
        let mut arena = PlanarArena::new(28.0, 20.0);
        let atoms = [[3.0f32, 17.0], [23.0, 2.5]];
        let angle_135 = std::f32::consts::FRAC_PI_4;
        let normal_step = [
            std::f32::consts::FRAC_1_SQRT_2,
            -std::f32::consts::FRAC_1_SQRT_2,
        ];

        instant_fire_and_anchor(&mut arena, [8.0, 10.0], angle_135, &atoms);

        let mut ref_pt = [8.0f32, 10.0f32];
        for _ in 0..4 {
            // Click just 0.62 cells from previous centerline (= 0.12 cells outside the 1.0-cell wall face!)
            let near_click = [
                ref_pt[0] + 0.62 * normal_step[0],
                ref_pt[1] + 0.62 * normal_step[1],
            ];
            let snapped = arena
                .resolve_launch_origin(near_click, angle_135)
                .expect("Click just outside parallel wall face should auto-flush snap");
            instant_fire_and_anchor(&mut arena, near_click, angle_135, &atoms);
            ref_pt = snapped;
        }

        // Only 2 disjoint 1.0-cell wall bands remain (one framing bottom-left atom, one framing top-right atom),
        // with 1 unified captured canyon between them and zero overlapping triangles!
        assert_eq!(arena.active_shapes.len(), 2);
        assert_eq!(arena.wall_shapes.len(), 2);
        assert_eq!(arena.captured_shapes.len(), 1);

        let wall_poly_area: f32 = arena.wall_shapes.iter().map(shape_net_area).sum();
        let wall_tri_area: f32 = arena
            .wall_tris
            .iter()
            .map(|t| polygon_signed_area(t).abs())
            .sum();
        assert!(
            (wall_poly_area - wall_tri_area).abs() < 0.05,
            "Triangulated wall mesh must have zero overlapping triangles ({wall_poly_area} vs {wall_tri_area})"
        );
    }

    #[test]
    fn floating_active_island_surrounded_by_captured_void_clears_level_with_zero_hacks() {
        let mut arena = PlanarArena::new(28.0, 20.0);
        // Single atom at center (14.0, 10.0); carve 4 angled cuts completely detaching a floating diamond island!
        let atoms = [[14.0f32, 10.0]];
        let deg = |d: f32| d.to_radians();

        instant_fire_and_anchor(&mut arena, [14.0, 5.0], deg(15.0), &atoms);
        instant_fire_and_anchor(&mut arena, [19.0, 10.0], deg(105.0), &atoms);
        instant_fire_and_anchor(&mut arena, [14.0, 15.0], deg(15.0), &atoms);
        instant_fire_and_anchor(&mut arena, [9.0, 10.0], deg(105.0), &atoms);

        assert_eq!(
            arena.active_shapes.len(),
            1,
            "Detached floating island should be the sole active polygon"
        );
        assert!(
            arena.is_point_in_active_space([14.0, 10.0]),
            "Interior of floating island must remain active"
        );
        assert!(
            arena.is_point_in_captured_space([2.0, 2.0])
                && arena.is_point_in_captured_space([26.0, 18.0]),
            "Outer board surrounding floating island must stay captured!"
        );
        assert!(
            arena.cleared_ratio > 0.75,
            "Surrounding a compact floating island must exceed 75% cleared (got {:.4})",
            arena.cleared_ratio
        );
    }

    #[test]
    fn partial_stub_continuation_lines_up_collinearly_and_parallel_shot_has_zero_hairline_gap() {
        let mut arena = PlanarArena::new(28.0, 20.0);
        let atoms = [[4.0f32, 16.0], [22.0, 4.0]];
        let angle_45 = std::f32::consts::FRAC_PI_4; // 45 deg (`\`)

        // Replicate user's v0.0.11 trace t=20314: fire at (13.74, 6.13), shatter bottom-right ray, anchor top-left stub!
        assert!(arena.fire_sloped_wall([13.74, 6.13], angle_45));
        arena.active_rays.retain(|r| r.target_hit[1] < 1.0); // keep only top-left ray hitting y=0
        let top_stub_ray = arena.active_rays.remove(0);
        arena.anchor_ray_and_recompute(&top_stub_ray, &atoms);

        // User's t=20417 click at (14.20, 6.80) (0.15 cells off-axis in front of the broken stub tip)
        // must snap collinearly onto the stub's y - x = -7.61 axis with zero stair-step jog!
        let snapped_cont = arena
            .resolve_launch_origin([14.20, 6.80], angle_45)
            .expect("Continuation click near partial stub tip must resolve");
        assert!(
            ((snapped_cont[1] - snapped_cont[0]) - (6.13 - 13.74)).abs() < 1e-3,
            "Continuation origin {snapped_cont:?} must align exactly with partial stub axis y-x=-7.61"
        );
        instant_fire_and_anchor(&mut arena, [14.20, 6.80], angle_45, &atoms);

        // Resulting wall must be a single clean straight diagonal beam clipping `(28, 20)` (5 border corners,
        // ZERO interior stair-step or 1-ULP seam vertices anywhere in the chamber!)
        assert_eq!(arena.wall_shapes.len(), 1);
        assert_eq!(
            arena.wall_shapes[0][0].len(),
            5,
            "Continued partial wall must fuse with zero interior seam vertices, got {:?}",
            arena.wall_shapes[0][0]
        );
        for v in &arena.wall_shapes[0][0] {
            let on_arena_border = v[0] < 1e-3
                || (v[0] - 28.0).abs() < 1e-3
                || v[1] < 1e-3
                || (v[1] - 20.0).abs() < 1e-3;
            assert!(
                on_arena_border,
                "Every vertex of the continued straight wall must lie on the outer arena border, found interior jog {v:?}"
            );
        }

        // User's t=20725 parallel click at (14.78, 5.91) (~0.54 cells from wall face) must pull flush (0.498)
        // leaving zero dark captured hairline seam down the middle of the double wall!
        instant_fire_and_anchor(&mut arena, [14.78, 5.91], angle_45, &atoms);
        assert!(
            arena.captured_shapes.is_empty(),
            "Adjacent parallel wall must fuse flush without a captured hairline crack: {:?}",
            arena.captured_shapes
        );
    }
}
