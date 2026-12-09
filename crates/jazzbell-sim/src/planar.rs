//! Grid-free continuous 2D planar vector slicing engine for JazzBell v0.0.7.
//!
//! Replaces blocky grid-cell stair-stepping with true continuous line segments,
//! exact ray-segment intersection, collinear dual-ray merging, zero-overlap
//! flush T-junction/border trimming, 90-degree OBB bulkhead physics, planar
//! half-edge polygon face extraction, Shoelace exact area calculation, and
//! ear-clipping triangulation.

/// Exact half-thickness (`0.50` cells => `1.0` full cell width) matching orthogonal 2-Way/Quad/Chaos walls.
pub const VECTOR_WALL_HALF_THICK: f32 = 0.50;
const SNAP_EPS: f32 = 1e-3;

pub type Pt = [f32; 2];

#[derive(Debug, Clone, Copy)]
pub struct WallSeg {
    pub a: Pt,
    pub b: Pt,
}

/// Exact 4-corner flush-trimmed planar beam in isotropic chamber grid coordinates.
///
/// `da == 0.0` / `db == 0.0` produce crisp 90-degree perpendicular flat edges;
/// non-zero `da` / `db` flush-miter angled T-junctions and outer borders so
/// segments never overlap existing walls or leave corner gaps.
#[derive(Debug, Clone, Copy)]
pub struct TrimmedBeam {
    pub start_mid: Pt,
    pub end_mid: Pt,
    pub half_width: f32,
    pub da: f32,
    pub db: f32,
}

#[derive(Debug, Clone)]
pub struct VectorRay {
    pub origin: Pt,
    pub dir: Pt,
    pub side: u8,
    pub current_len: f32,
    pub max_len: f32,
    /// Visual/physical stopping distance where the beam finishes meeting the target wall's outer face.
    pub anchor_len: f32,
    pub target_hit: Pt,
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
    pub border_walls: [WallSeg; 4],
    pub player_walls: Vec<WallSeg>,
    pub active_rays: Vec<VectorRay>,
    pub captured_polys: Vec<Vec<Pt>>,
    pub captured_tris: Vec<[Pt; 3]>,
    pub cleared_ratio: f32,
}

impl PlanarArena {
    pub fn new(width: f32, height: f32) -> Self {
        let border_walls = [
            WallSeg {
                a: [0.0, 0.0],
                b: [width, 0.0],
            },
            WallSeg {
                a: [width, 0.0],
                b: [width, height],
            },
            WallSeg {
                a: [width, height],
                b: [0.0, height],
            },
            WallSeg {
                a: [0.0, height],
                b: [0.0, 0.0],
            },
        ];
        Self {
            width,
            height,
            border_walls,
            player_walls: Vec::new(),
            active_rays: Vec::new(),
            captured_polys: Vec::new(),
            captured_tris: Vec::new(),
            cleared_ratio: 0.0,
        }
    }

    pub fn reset(&mut self) {
        self.player_walls.clear();
        self.active_rays.clear();
        self.captured_polys.clear();
        self.captured_tris.clear();
        self.cleared_ratio = 0.0;
    }

    pub fn all_segments(&self) -> impl Iterator<Item = WallSeg> + '_ {
        self.border_walls
            .iter()
            .copied()
            .chain(self.player_walls.iter().copied())
    }

    pub fn is_point_in_active_space(&self, p: Pt) -> bool {
        let border_margin = 0.35;
        let wall_margin = VECTOR_WALL_HALF_THICK + 0.04;
        if p[0] <= border_margin
            || p[1] <= border_margin
            || p[0] >= self.width - border_margin
            || p[1] >= self.height - border_margin
        {
            return false;
        }
        for poly in &self.captured_polys {
            if point_in_polygon(p, poly) {
                return false;
            }
        }
        for seg in &self.player_walls {
            let (dist, _) = dist_and_closest_on_seg(p, seg.a, seg.b);
            if dist <= wall_margin {
                return false;
            }
        }
        true
    }

    /// Computes preview ray endpoints `(hit_pos_dir, hit_pos_neg_dir)` for the aiming laser sight.
    pub fn preview_chord(&self, origin: Pt, angle_rad: f32) -> Option<(Pt, Pt)> {
        if !self.is_point_in_active_space(origin) {
            return None;
        }
        let dir_pos = [angle_rad.cos(), angle_rad.sin()];
        let dir_neg = [-dir_pos[0], -dir_pos[1]];
        let (_, hit_a) = self.cast_to_nearest_wall(origin, dir_pos)?;
        let (_, hit_b) = self.cast_to_nearest_wall(origin, dir_neg)?;
        Some((hit_a, hit_b))
    }

    /// Spawns two opposite continuous rays at `angle_rad` from `origin`.
    pub fn fire_sloped_wall(&mut self, origin: Pt, angle_rad: f32) -> bool {
        if !self.active_rays.is_empty() || !self.is_point_in_active_space(origin) {
            return false;
        }

        let dir_pos = [angle_rad.cos(), angle_rad.sin()];
        let dir_neg = [-dir_pos[0], -dir_pos[1]];

        for (side, dir) in [(0u8, dir_pos), (1u8, dir_neg)] {
            if let Some((dist, hit_pt)) = self.cast_to_nearest_wall(origin, dir)
                && dist > 0.08
            {
                let normal = [-dir[1], dir[0]];
                let (u_pos, u_neg) = self.compute_pullback_at_point(
                    hit_pt,
                    [-dir[0], -dir[1]],
                    normal,
                    VECTOR_WALL_HALF_THICK,
                    None,
                );
                let b_pos = (dist - u_pos).max(0.0);
                let b_neg = (dist - u_neg).max(0.0);
                let anchor_len = b_pos.max(b_neg);
                if anchor_len > 0.03 {
                    self.active_rays.push(VectorRay {
                        origin,
                        dir,
                        side,
                        current_len: 0.04f32.min(anchor_len),
                        max_len: dist,
                        anchor_len,
                        target_hit: hit_pt,
                    });
                }
            }
        }

        !self.active_rays.is_empty()
    }

    /// Anchors a completed ray segment `[origin, target_hit]`, merging collinear twin
    /// dual-ray halves at `origin` into a single unbroken `WallSeg` so there is zero
    /// mid-wall overlap or bevel seam.
    pub fn insert_or_merge_wall(&mut self, origin: Pt, target_hit: Pt) {
        let dx = target_hit[0] - origin[0];
        let dy = target_hit[1] - origin[1];
        let len = dx.hypot(dy);
        if len <= 1e-4 {
            return;
        }
        let dir_new = [dx / len, dy / len];

        // Ensure `origin` does not lie on an unrelated third wall before merging across it
        let origin_touches_border = self.border_walls.iter().any(|b| {
            let (d, _) = dist_and_closest_on_seg(origin, b.a, b.b);
            d <= SNAP_EPS * 4.0
        });

        if !origin_touches_border {
            let mut merge_candidate: Option<(usize, Pt)> = None;
            let mut other_touch = false;

            for (idx, seg) in self.player_walls.iter().enumerate() {
                let da = (seg.a[0] - origin[0]).hypot(seg.a[1] - origin[1]);
                let db = (seg.b[0] - origin[0]).hypot(seg.b[1] - origin[1]);

                if da <= SNAP_EPS * 4.0 || db <= SNAP_EPS * 4.0 {
                    let other_ep = if da <= db { seg.b } else { seg.a };
                    let ox = other_ep[0] - origin[0];
                    let oy = other_ep[1] - origin[1];
                    let olen = ox.hypot(oy);
                    if olen > 1e-4 {
                        let dir_existing = [ox / olen, oy / olen];
                        let dot = dir_existing[0] * dir_new[0] + dir_existing[1] * dir_new[1];
                        if dot < -0.999 && merge_candidate.is_none() {
                            merge_candidate = Some((idx, other_ep));
                            continue;
                        }
                    }
                    other_touch = true;
                } else {
                    let (d, _) = dist_and_closest_on_seg(origin, seg.a, seg.b);
                    if d <= SNAP_EPS * 4.0 {
                        other_touch = true;
                    }
                }
            }

            if !other_touch && let Some((idx, other_ep)) = merge_candidate {
                self.player_walls[idx] = canonical_wall_seg(other_ep, target_hit);
                return;
            }
        }

        self.player_walls
            .push(canonical_wall_seg(origin, target_hit));
    }

    /// Computes a zero-overlap flush-trimmed beam for anchored wall `wall_idx`.
    /// Free ends (such as half-shattered peninsula stubs) and 90-degree T-junctions
    /// receive exact 90-degree perpendicular edges (`da == 0` / `db == 0`).
    pub fn trimmed_wall_beam(&self, wall_idx: usize, half_width: f32) -> Option<TrimmedBeam> {
        let seg = *self.player_walls.get(wall_idx)?;
        let dx = seg.b[0] - seg.a[0];
        let dy = seg.b[1] - seg.a[1];
        let len = dx.hypot(dy);
        if len <= 1e-4 {
            return None;
        }
        let tangent = [dx / len, dy / len];
        let normal = [-tangent[1], tangent[0]];

        let (a_pos, a_neg) =
            self.compute_pullback_at_point(seg.a, tangent, normal, half_width, Some(wall_idx));
        let (u_b_pos, u_b_neg) = self.compute_pullback_at_point(
            seg.b,
            [-tangent[0], -tangent[1]],
            normal,
            half_width,
            Some(wall_idx),
        );
        let b_pos = (len - u_b_pos).max(a_pos);
        let b_neg = (len - u_b_neg).max(a_neg);

        build_trimmed_beam(seg.a, tangent, half_width, a_pos, a_neg, b_pos, b_neg)
    }

    /// Computes a zero-overlap beam for an active growing ray:
    /// exact 90-degree butt cut at `origin` (`da == 0`), exact 90-degree front edge while
    /// growing in open space (`db == 0`), and flush-clipped against the target wall's outer face.
    pub fn trimmed_active_ray_beam(&self, ray: &VectorRay, half_width: f32) -> Option<TrimmedBeam> {
        let tangent = ray.dir;
        let normal = [-tangent[1], tangent[0]];
        let (u_b_pos, u_b_neg) = self.compute_pullback_at_point(
            ray.target_hit,
            [-tangent[0], -tangent[1]],
            normal,
            half_width,
            None,
        );
        let max_b_pos = (ray.max_len - u_b_pos).max(0.0);
        let max_b_neg = (ray.max_len - u_b_neg).max(0.0);
        let b_pos = ray.current_len.min(max_b_pos).max(0.0);
        let b_neg = ray.current_len.min(max_b_neg).max(0.0);

        build_trimmed_beam(ray.origin, tangent, half_width, 0.0, 0.0, b_pos, b_neg)
    }

    /// Computes a zero-overlap aiming preview guide spanning cleanly from outer-wall-face to outer-wall-face.
    pub fn preview_trimmed_beam(
        &self,
        origin: Pt,
        angle_rad: f32,
        half_width: f32,
    ) -> Option<TrimmedBeam> {
        let (hit_a, hit_b) = self.preview_chord(origin, angle_rad)?;
        let seg = canonical_wall_seg(hit_b, hit_a);
        let dx = seg.b[0] - seg.a[0];
        let dy = seg.b[1] - seg.a[1];
        let len = dx.hypot(dy);
        if len <= 1e-4 {
            return None;
        }
        let tangent = [dx / len, dy / len];
        let normal = [-tangent[1], tangent[0]];

        let (a_pos, a_neg) =
            self.compute_pullback_at_point(seg.a, tangent, normal, half_width, None);
        let (u_b_pos, u_b_neg) = self.compute_pullback_at_point(
            seg.b,
            [-tangent[0], -tangent[1]],
            normal,
            half_width,
            None,
        );
        let b_pos = (len - u_b_pos).max(a_pos);
        let b_neg = (len - u_b_neg).max(a_neg);

        build_trimmed_beam(seg.a, tangent, half_width, a_pos, a_neg, b_pos, b_neg)
    }

    /// Computes how far along `in_dir` the `+normal` and `-normal` side edges (`±half_width`)
    /// must be pulled back from endpoint `ep` so they sit flush against any border (`hw = 0`)
    /// or parent player wall (`hw = VECTOR_WALL_HALF_THICK`) without overlap.
    /// If `ep` is a free end in open space, returns `(0.0, 0.0)` (an exact 90-degree flat edge).
    fn compute_pullback_at_point(
        &self,
        ep: Pt,
        in_dir: Pt,
        normal: Pt,
        half_width: f32,
        self_wall_idx: Option<usize>,
    ) -> (f32, f32) {
        let mut pull_pos = f32::NEG_INFINITY;
        let mut pull_neg = f32::NEG_INFINITY;
        let mut touched_any = false;

        let mut apply_barrier = |bar: WallSeg, bar_hw: f32| {
            let bdx = bar.b[0] - bar.a[0];
            let bdy = bar.b[1] - bar.a[1];
            let blen = bdx.hypot(bdy);
            if blen <= 1e-5 {
                return;
            }
            let bt = [bdx / blen, bdy / blen];
            let mut m = [-bt[1], bt[0]];
            let mut sin_phi = in_dir[0] * m[0] + in_dir[1] * m[1];
            if sin_phi < 0.0 {
                m = [-m[0], -m[1]];
                sin_phi = -sin_phi;
            }
            // Ignore nearly-collinear segments (< ~12 deg)
            if sin_phi < 0.20 {
                return;
            }
            let denom = sin_phi.max(0.28);
            let cos_phi = normal[0] * m[0] + normal[1] * m[1];

            let t_pos = (bar_hw - half_width * cos_phi) / denom;
            let t_neg = (bar_hw + half_width * cos_phi) / denom;
            pull_pos = pull_pos.max(t_pos);
            pull_neg = pull_neg.max(t_neg);
            touched_any = true;
        };

        for &bseg in &self.border_walls {
            let (d, _) = dist_and_closest_on_seg(ep, bseg.a, bseg.b);
            if d <= 0.04 {
                apply_barrier(bseg, 0.0);
            }
        }

        for (j, &wseg) in self.player_walls.iter().enumerate() {
            if Some(j) == self_wall_idx {
                continue;
            }
            let (d, _) = dist_and_closest_on_seg(ep, wseg.a, wseg.b);
            if d > 0.04 {
                continue;
            }
            let d_ep_a = (ep[0] - wseg.a[0]).hypot(ep[1] - wseg.a[1]);
            let d_ep_b = (ep[0] - wseg.b[0]).hypot(ep[1] - wseg.b[1]);
            let at_other_tip = d_ep_a <= 0.05 || d_ep_b <= 0.05;

            // Trim if `ep` hits the interior of `wseg`, or shares a tip with an earlier wall (`j < self_wall_idx`)
            if !at_other_tip || self_wall_idx.is_none_or(|i| j < i) {
                apply_barrier(wseg, VECTOR_WALL_HALF_THICK);
            }
        }

        if touched_any {
            (pull_pos, pull_neg)
        } else {
            (0.0, 0.0)
        }
    }

    fn cast_to_nearest_wall(&self, origin: Pt, dir: Pt) -> Option<(f32, Pt)> {
        let mut best_t = f32::INFINITY;
        let mut best_pt = origin;

        for seg in self.all_segments() {
            if let Some((t, hit)) = ray_segment_hit(origin, dir, seg.a, seg.b)
                && t > 1e-3
                && t < best_t
            {
                best_t = t;
                best_pt = hit;
            }
        }

        if best_t.is_finite() {
            Some((best_t, best_pt))
        } else {
            None
        }
    }

    /// Recomputes enclosed polygon faces after one or more sloped rays anchor,
    /// capturing all faces that contain zero atoms and updating ear-clipped triangles.
    /// Returns the newly increased captured area (in grid-cell-squared units).
    pub fn recompute_captured_regions(&mut self, atom_positions: &[Pt]) -> f32 {
        let prev_ratio = self.cleared_ratio;
        let faces = extract_interior_faces(&self.border_walls, &self.player_walls);
        if faces.is_empty() {
            return 0.0;
        }

        let total_area = (self.width * self.height).max(1.0);
        let mut active_area = 0.0f32;
        let mut new_captured_polys = Vec::new();
        let mut new_captured_tris = Vec::new();

        for poly in faces {
            let area = polygon_signed_area(&poly).abs();
            if area < 0.02 {
                continue;
            }

            let centroid = polygon_centroid(&poly);
            let was_already_captured = self
                .captured_polys
                .iter()
                .any(|old| point_in_polygon(centroid, old));

            let has_atom = !was_already_captured
                && atom_positions.iter().any(|&ap| point_in_polygon(ap, &poly));

            if has_atom {
                active_area += area;
            } else {
                let tris = triangulate_polygon(&poly);
                new_captured_tris.extend(tris);
                new_captured_polys.push(poly);
            }
        }

        self.captured_polys = new_captured_polys;
        self.captured_tris = new_captured_tris;
        self.cleared_ratio = (1.0 - (active_area / total_area)).clamp(0.0, 1.0);
        ((self.cleared_ratio - prev_ratio).max(0.0)) * total_area
    }
}

/// Canonicalizes a wall segment's direction so `-normal` (`v_norm == 0`) always faces
/// top-left in chamber coordinates (`+x` right, `+y` down), keeping 3D bevel highlights consistent.
pub fn canonical_wall_seg(a: Pt, b: Pt) -> WallSeg {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let nx = -dy;
    let ny = dx;
    let sum = nx + ny;
    if sum < -1e-6 || (sum.abs() <= 1e-6 && dx < 0.0) {
        WallSeg { a: b, b: a }
    } else {
        WallSeg { a, b }
    }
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

/// Exact circle-vs-90-degree-OBB reflection against all anchored planar segments.
/// Returns `true` if the atom bounced off at least one sloped or boundary wall.
pub fn reflect_circle_against_segments(
    pos: &mut Pt,
    vel: &mut Pt,
    radius: f32,
    border: &[WallSeg; 4],
    walls: &[WallSeg],
) -> bool {
    let mut bounced = false;

    // 1. Outer border walls (half-thickness 0 so full [0..W, 0..H] interior is usable)
    for seg in border {
        if resolve_obb_segment(pos, vel, radius, seg.a, seg.b, 0.0) {
            bounced = true;
        }
    }

    // 2. Player-anchored sloped wall bulkheads (exact 90-degree OBB with half-width VECTOR_WALL_HALF_THICK)
    for seg in walls {
        if resolve_obb_segment(pos, vel, radius, seg.a, seg.b, VECTOR_WALL_HALF_THICK) {
            bounced = true;
        }
    }

    bounced
}

fn resolve_obb_segment(
    pos: &mut Pt,
    vel: &mut Pt,
    radius: f32,
    a: Pt,
    b: Pt,
    half_width: f32,
) -> bool {
    let (dist, closest, normal) = dist_and_closest_on_obb(*pos, a, b, half_width);
    if dist >= radius {
        return false;
    }

    pos[0] = closest[0] + normal[0] * (radius + 1e-3);
    pos[1] = closest[1] + normal[1] * (radius + 1e-3);

    let v_dot_n = vel[0] * normal[0] + vel[1] * normal[1];
    if v_dot_n < 0.0 {
        vel[0] -= 2.0 * v_dot_n * normal[0];
        vel[1] -= 2.0 * v_dot_n * normal[1];
        return true;
    }
    false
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

    // `p` is strictly inside the OBB: push out through nearest of the 4 perpendicular faces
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

/// Ray `origin + t * dir` (`t >= 0`) vs segment `[a, b]` (`u in [0, 1]`).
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

/// Segment `[a1, a2]` vs `[b1, b2]` intersection parameter `t in [0, 1]` along `[a1, a2]`.
fn segment_intersection_params(a1: Pt, a2: Pt, b1: Pt, b2: Pt) -> Option<(f32, f32)> {
    let r = [a2[0] - a1[0], a2[1] - a1[1]];
    let s = [b2[0] - b1[0], b2[1] - b1[1]];
    let denom = cross2(r, s);
    if denom.abs() < 1e-7 {
        return None;
    }
    let diff = [b1[0] - a1[0], b1[1] - a1[1]];
    let t = cross2(diff, s) / denom;
    let u = cross2(diff, r) / denom;
    if (-1e-4..=1.0001).contains(&t) && (-1e-4..=1.0001).contains(&u) {
        Some((t.clamp(0.0, 1.0), u.clamp(0.0, 1.0)))
    } else {
        None
    }
}

/// Extracts all bounded interior polygon faces from the planar straight-line graph
/// formed by `border` + `player_walls`, pruning dangling degree-1 peninsula stubs first.
fn extract_interior_faces(border: &[WallSeg; 4], player_walls: &[WallSeg]) -> Vec<Vec<Pt>> {
    let mut raw_segs: Vec<WallSeg> = Vec::with_capacity(4 + player_walls.len());
    raw_segs.extend_from_slice(border);
    raw_segs.extend_from_slice(player_walls);

    // 1. Collect all split parameters `t in [0, 1]` along each segment (proper crossings + T-junctions)
    let n = raw_segs.len();
    let mut splits: Vec<Vec<f32>> = vec![vec![0.0, 1.0]; n];

    for i in 0..n {
        let si = raw_segs[i];
        let len_i_sq = (si.b[0] - si.a[0]).powi(2) + (si.b[1] - si.a[1]).powi(2);
        if len_i_sq < 1e-7 {
            continue;
        }
        for j in (i + 1)..n {
            let sj = raw_segs[j];
            if let Some((ti, tj)) = segment_intersection_params(si.a, si.b, sj.a, sj.b) {
                splits[i].push(ti);
                splits[j].push(tj);
            }
        }
        // Also project every endpoint onto segment `i` to catch nearly-collinear T-junction touches
        for (j, sj) in raw_segs.iter().enumerate() {
            if i == j {
                continue;
            }
            for ep in [sj.a, sj.b] {
                let (d, q) = dist_and_closest_on_seg(ep, si.a, si.b);
                if d <= SNAP_EPS * 2.5 {
                    let dx = q[0] - si.a[0];
                    let dy = q[1] - si.a[1];
                    let t = ((dx * (si.b[0] - si.a[0]) + dy * (si.b[1] - si.a[1])) / len_i_sq)
                        .clamp(0.0, 1.0);
                    splits[i].push(t);
                }
            }
        }
    }

    // 2. Build merged vertex table & deduplicated undirected atomic edges
    let mut verts: Vec<Pt> = Vec::new();
    let mut find_or_insert_vert = |p: Pt| -> usize {
        for (idx, &v) in verts.iter().enumerate() {
            if (v[0] - p[0]).hypot(v[1] - p[1]) <= SNAP_EPS * 2.5 {
                return idx;
            }
        }
        verts.push(p);
        verts.len() - 1
    };

    let mut edges: Vec<(usize, usize)> = Vec::new();
    for (i, seg) in raw_segs.iter().enumerate() {
        let ts = &mut splits[i];
        ts.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let mut prev_t = ts[0];
        for &t in ts.iter().skip(1) {
            if t - prev_t > 1e-4 {
                let p0 = [
                    seg.a[0] + prev_t * (seg.b[0] - seg.a[0]),
                    seg.a[1] + prev_t * (seg.b[1] - seg.a[1]),
                ];
                let p1 = [
                    seg.a[0] + t * (seg.b[0] - seg.a[0]),
                    seg.a[1] + t * (seg.b[1] - seg.a[1]),
                ];
                let u = find_or_insert_vert(p0);
                let v = find_or_insert_vert(p1);
                if u != v {
                    let pair = if u < v { (u, v) } else { (v, u) };
                    if !edges.contains(&pair) {
                        edges.push(pair);
                    }
                }
                prev_t = t;
            }
        }
    }

    // 3. Iteratively prune degree-1 peninsula vertices so dangling half-walls don't corrupt face cycles
    loop {
        let mut deg = vec![0usize; verts.len()];
        for &(u, v) in &edges {
            deg[u] += 1;
            deg[v] += 1;
        }
        let before = edges.len();
        edges.retain(|&(u, v)| deg[u] >= 2 && deg[v] >= 2);
        if edges.len() == before {
            break;
        }
    }

    if edges.is_empty() {
        return Vec::new();
    }

    // 4. Construct directed half-edges `2*e` (u->v) and `2*e + 1` (v->u)
    let mut half_edges: Vec<(usize, usize)> = Vec::with_capacity(edges.len() * 2);
    let mut outgoing: Vec<Vec<usize>> = vec![Vec::new(); verts.len()];
    for &(u, v) in &edges {
        let he_uv = half_edges.len();
        half_edges.push((u, v));
        outgoing[u].push(he_uv);

        let he_vu = half_edges.len();
        half_edges.push((v, u));
        outgoing[v].push(he_vu);
    }

    // Sort outgoing half-edges around each vertex by ascending `atan2(dy, dx)`
    for (v_idx, list) in outgoing.iter_mut().enumerate() {
        let vp = verts[v_idx];
        list.sort_by(|&he_a, &he_b| {
            let ta = verts[half_edges[he_a].1];
            let tb = verts[half_edges[he_b].1];
            let ang_a = (ta[1] - vp[1]).atan2(ta[0] - vp[0]);
            let ang_b = (tb[1] - vp[1]).atan2(tb[0] - vp[0]);
            ang_a
                .partial_cmp(&ang_b)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
    }

    // 5. Walk minimal planar cycles; bounded interior faces have `signed_area > 0`
    let mut visited = vec![false; half_edges.len()];
    let mut faces = Vec::new();

    for start_he in 0..half_edges.len() {
        if visited[start_he] {
            continue;
        }
        let mut poly = Vec::new();
        let mut curr = start_he;
        let mut valid = true;

        for _ in 0..=half_edges.len() {
            visited[curr] = true;
            let (u, v) = half_edges[curr];
            poly.push(verts[u]);

            let twin = curr ^ 1;
            let list = &outgoing[v];
            let Some(pos) = list.iter().position(|&h| h == twin) else {
                valid = false;
                break;
            };
            let next_he = list[(pos + list.len() - 1) % list.len()];
            curr = next_he;
            if curr == start_he {
                break;
            }
            if visited[curr] {
                valid = false;
                break;
            }
        }

        if valid && curr == start_he && poly.len() >= 3 {
            let area = polygon_signed_area(&poly);
            if area > 1e-2 {
                faces.push(poly);
            }
        }
    }

    faces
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

fn polygon_centroid(poly: &[Pt]) -> Pt {
    let n = poly.len();
    let mut a2 = 0.0f32;
    let mut cx = 0.0f32;
    let mut cy = 0.0f32;
    for i in 0..n {
        let p = poly[i];
        let q = poly[(i + 1) % n];
        let cross = p[0] * q[1] - q[0] * p[1];
        a2 += cross;
        cx += (p[0] + q[0]) * cross;
        cy += (p[1] + q[1]) * cross;
    }
    if a2.abs() > 1e-5 {
        [cx / (3.0 * a2), cy / (3.0 * a2)]
    } else {
        let sx: f32 = poly.iter().map(|p| p[0]).sum();
        let sy: f32 = poly.iter().map(|p| p[1]).sum();
        [sx / n as f32, sy / n as f32]
    }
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

/// Ear-clipping triangulation for a simple polygon with `signed_area > 0`.
pub fn triangulate_polygon(poly: &[Pt]) -> Vec<[Pt; 3]> {
    let mut idxs: Vec<usize> = Vec::with_capacity(poly.len());
    for i in 0..poly.len() {
        if idxs.is_empty()
            || (poly[i][0] - poly[*idxs.last().unwrap()][0])
                .hypot(poly[i][1] - poly[*idxs.last().unwrap()][1])
                > 1e-3
        {
            idxs.push(i);
        }
    }
    if idxs.len() >= 2
        && (poly[idxs[0]][0] - poly[*idxs.last().unwrap()][0])
            .hypot(poly[idxs[0]][1] - poly[*idxs.last().unwrap()][1])
            <= 1e-3
    {
        idxs.pop();
    }

    // Simplify 180-degree collinear midpoints (e.g. dual-ray launch origin along a straight chord)
    let mut simplified = true;
    while simplified && idxs.len() > 3 {
        simplified = false;
        let m = idxs.len();
        for i in 0..m {
            let a = poly[idxs[(i + m - 1) % m]];
            let b = poly[idxs[i]];
            let c = poly[idxs[(i + 1) % m]];
            let cross = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
            let dot = (b[0] - a[0]) * (c[0] - b[0]) + (b[1] - a[1]) * (c[1] - b[1]);
            if cross.abs() <= 1e-3 && dot >= 0.0 {
                idxs.remove(i);
                simplified = true;
                break;
            }
        }
    }

    let mut tris = Vec::with_capacity(idxs.len().saturating_sub(2));
    let mut guard = 0usize;

    while idxs.len() > 3 && guard < 256 {
        guard += 1;
        let m = idxs.len();
        let mut clipped = false;

        for i in 0..m {
            let a = poly[idxs[(i + m - 1) % m]];
            let b = poly[idxs[i]];
            let c = poly[idxs[(i + 1) % m]];

            let turn = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
            if turn <= 1e-5 {
                continue;
            }

            let any_inside = (0..m).any(|k| {
                if k == (i + m - 1) % m || k == i || k == (i + 1) % m {
                    return false;
                }
                point_in_triangle(poly[idxs[k]], a, b, c)
            });

            if !any_inside {
                tris.push([a, b, c]);
                idxs.remove(i);
                clipped = true;
                break;
            }
        }

        if !clipped {
            // Fallback fan from first remaining vertex for nearly-collinear vertices
            let a = poly[idxs[0]];
            for i in 1..(idxs.len() - 1) {
                tris.push([a, poly[idxs[i]], poly[idxs[i + 1]]]);
            }
            return tris;
        }
    }

    if idxs.len() == 3 {
        tris.push([poly[idxs[0]], poly[idxs[1]], poly[idxs[2]]]);
    }
    tris
}

fn point_in_triangle(p: Pt, a: Pt, b: Pt, c: Pt) -> bool {
    let c1 = (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
    let c2 = (c[0] - b[0]) * (p[1] - b[1]) - (c[1] - b[1]) * (p[0] - b[0]);
    let c3 = (a[0] - c[0]) * (p[1] - c[1]) - (a[1] - c[1]) * (p[0] - c[0]);
    c1 >= -1e-4 && c2 >= -1e-4 && c3 >= -1e-4
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_broken_peninsula_stub_closes_cleanly_when_intersected_by_second_sloped_cut() {
        let mut arena = PlanarArena::new(28.0, 20.0);
        let atoms = [[22.0f32, 16.0]];

        // 1. Simulate a half-shattered ray: only one arm anchored from (8.0, 6.0) up to top border (8.0, 0.0)
        arena.player_walls.push(WallSeg {
            a: [8.0, 6.0],
            b: [8.0, 0.0],
        });
        let captured_after_stub = arena.recompute_captured_regions(&atoms);
        assert!(
            captured_after_stub.abs() < 1e-3,
            "Dangling peninsula stub alone must not capture area"
        );

        // 2. Second sloped wall cuts from left border (0.0, 10.0) to hit the peninsula tip (8.0, 6.0),
        // closing the top-left trapezoid [(0,0), (8,0), (8,6), (0,10)] with exact area = 8 * (6 + 10) / 2 = 64.0!
        arena.player_walls.push(WallSeg {
            a: [0.0, 10.0],
            b: [8.0, 6.0],
        });
        let newly_captured = arena.recompute_captured_regions(&atoms);
        assert!(
            (newly_captured - 64.0).abs() < 0.1,
            "Expected trapezoid area 64.0, got {newly_captured}"
        );
        assert_eq!(
            arena.captured_tris.len(),
            2,
            "4-vertex trapezoid should ear-clip into 2 triangles"
        );
    }

    #[test]
    fn collinear_merge_and_flush_90_degree_trims_eliminate_overlap() {
        let mut arena = PlanarArena::new(28.0, 20.0);

        // 1. Dual rays fired from (10.0, 10.0) at 45 deg (`╱`) merge into 1 unbroken WallSeg (zero mid-wall overlap)
        arena.insert_or_merge_wall([10.0, 10.0], [20.0, 0.0]);
        arena.insert_or_merge_wall([10.0, 10.0], [0.0, 20.0]);
        assert_eq!(
            arena.player_walls.len(),
            1,
            "Collinear opposite dual-ray halves must merge into a single unbroken WallSeg"
        );

        // 2. Perpendicular 135-deg (`╲`) wall hitting the 45-deg wall at (10.0, 10.0) from (15.0, 15.0)
        // must trim back by exact 0.50 cells with a 90-degree flat edge (`da == 0.0`, `db == 0.0`)!
        arena.insert_or_merge_wall([15.0, 15.0], [10.0, 10.0]);
        assert_eq!(arena.player_walls.len(), 2);

        let beam = arena
            .trimmed_wall_beam(1, VECTOR_WALL_HALF_THICK)
            .expect("Trimmed perpendicular T-junction stub should exist");
        assert!(
            beam.da.abs() < 1e-4 && beam.db.abs() < 1e-4,
            "Both free origin end and 90-deg T-junction end must have exact 90-deg corners (da={}, db={})",
            beam.da,
            beam.db
        );

        // Verify the trimmed end midpoint sits at perpendicular distance 0.50 from Wall 0's centerline (zero overlap!)
        let w0 = arena.player_walls[0];
        let (d_start, _) = dist_and_closest_on_seg(beam.start_mid, w0.a, w0.b);
        let (d_end, _) = dist_and_closest_on_seg(beam.end_mid, w0.a, w0.b);
        let min_end_dist = d_start.min(d_end);
        assert!(
            (min_end_dist - VECTOR_WALL_HALF_THICK).abs() < 1e-3,
            "Expected T-junction end flush at outer wall face ({VECTOR_WALL_HALF_THICK}), got {min_end_dist}"
        );

        // 3. Free-angle (horizontal) wall hitting the 45-deg wall cleanly at (12.0, 8.0) from (18.0, 8.0):
        // BOTH trimmed corners at the junction must lie strictly on Wall 0's outer face (dist == 0.50)!
        arena.insert_or_merge_wall([18.0, 8.0], [12.0, 8.0]);
        let angled = arena
            .trimmed_wall_beam(2, VECTOR_WALL_HALF_THICK)
            .expect("Angled T-junction beam should exist");
        let dx = angled.end_mid[0] - angled.start_mid[0];
        let dy = angled.end_mid[1] - angled.start_mid[1];
        let len = dx.hypot(dy);
        let t = [dx / len, dy / len];
        let n = [-t[1], t[0]];

        let (corner_pos, corner_neg) = if (angled.start_mid[0] - 12.0).abs() < 2.0 {
            (
                [
                    angled.start_mid[0] + angled.da * t[0] + angled.half_width * n[0],
                    angled.start_mid[1] + angled.da * t[1] + angled.half_width * n[1],
                ],
                [
                    angled.start_mid[0] - angled.da * t[0] - angled.half_width * n[0],
                    angled.start_mid[1] - angled.da * t[1] - angled.half_width * n[1],
                ],
            )
        } else {
            (
                [
                    angled.end_mid[0] + angled.db * t[0] + angled.half_width * n[0],
                    angled.end_mid[1] + angled.db * t[1] + angled.half_width * n[1],
                ],
                [
                    angled.end_mid[0] - angled.db * t[0] - angled.half_width * n[0],
                    angled.end_mid[1] - angled.db * t[1] - angled.half_width * n[1],
                ],
            )
        };
        let (dc_pos, _) = dist_and_closest_on_seg(corner_pos, w0.a, w0.b);
        let (dc_neg, _) = dist_and_closest_on_seg(corner_neg, w0.a, w0.b);
        assert!(
            (dc_pos - VECTOR_WALL_HALF_THICK).abs() < 1e-3
                && (dc_neg - VECTOR_WALL_HALF_THICK).abs() < 1e-3,
            "Both angled junction corners must touch Wall 0 outer face without overlap: ({dc_pos}, {dc_neg})"
        );
    }
}
