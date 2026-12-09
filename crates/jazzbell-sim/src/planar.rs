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

/// A bounded 2D planar face whose outer boundary (`signed_area > 0`) may enclose
/// zero or more disconnected floating island hole rings (`signed_area < 0`).
#[derive(Debug, Clone)]
pub struct PlanarFace {
    pub outer: Vec<Pt>,
    pub holes: Vec<Vec<Pt>>,
    pub net_area: f32,
}

impl PlanarFace {
    #[inline]
    pub fn contains_point(&self, p: Pt) -> bool {
        point_in_polygon(p, &self.outer) && !self.holes.iter().any(|h| point_in_polygon(p, h))
    }
}

pub struct PlanarArena {
    pub width: f32,
    pub height: f32,
    pub border_walls: [WallSeg; 4],
    pub player_walls: Vec<WallSeg>,
    pub active_rays: Vec<VectorRay>,
    pub captured_faces: Vec<PlanarFace>,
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
            captured_faces: Vec::new(),
            captured_tris: Vec::new(),
            cleared_ratio: 0.0,
        }
    }

    pub fn reset(&mut self) {
        self.player_walls.clear();
        self.active_rays.clear();
        self.captured_faces.clear();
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
        let wall_margin = VECTOR_WALL_HALF_THICK + 0.02;
        if p[0] <= border_margin
            || p[1] <= border_margin
            || p[0] >= self.width - border_margin
            || p[1] >= self.height - border_margin
        {
            return false;
        }
        for face in &self.captured_faces {
            if face.contains_point(p) {
                return false;
            }
        }
        for seg in &self.player_walls {
            let (dist, _, _) = dist_and_closest_on_obb(p, seg.a, seg.b, wall_margin);
            if dist <= 1e-4 {
                return false;
            }
        }
        true
    }

    /// Option A Auto-Flush Launch Origin Resolver:
    /// Rejects clicks inside captured regions or directly on solid wall bricks (`dist <= 0.52`),
    /// and nudges active-space clicks within `(0.52 .. 1.003)` cells of a parallel/near-parallel
    /// wall out to `1.003` cells so the new `1.0`-cell wall runs flush edge-to-edge with zero overlap.
    pub fn resolve_launch_origin(&self, raw: Pt, angle_rad: f32) -> Option<Pt> {
        let click_border = 0.18;
        if raw[0] <= click_border
            || raw[1] <= click_border
            || raw[0] >= self.width - click_border
            || raw[1] >= self.height - click_border
        {
            return None;
        }
        for face in &self.captured_faces {
            if face.contains_point(raw) {
                return None;
            }
        }
        let solid_brick_hw = VECTOR_WALL_HALF_THICK + 0.02;
        for seg in &self.player_walls {
            let (dist, _, _) = dist_and_closest_on_obb(raw, seg.a, seg.b, solid_brick_hw);
            if dist <= 1e-4 {
                return None;
            }
        }

        let dir = [angle_rad.cos(), angle_rad.sin()];
        let parallel_clearance = 2.0 * VECTOR_WALL_HALF_THICK + 3e-3;
        let angled_clearance = VECTOR_WALL_HALF_THICK + 0.05;

        let min_x = if dir[0].abs() < 0.35 {
            VECTOR_WALL_HALF_THICK + 2e-3
        } else {
            0.35
        };
        let min_y = if dir[1].abs() < 0.35 {
            VECTOR_WALL_HALF_THICK + 2e-3
        } else {
            0.35
        };

        let mut p = [
            raw[0].clamp(min_x, self.width - min_x),
            raw[1].clamp(min_y, self.height - min_y),
        ];

        for _ in 0..3 {
            for seg in &self.player_walls {
                let sdx = seg.b[0] - seg.a[0];
                let sdy = seg.b[1] - seg.a[1];
                let slen = sdx.hypot(sdy);
                if slen <= 1e-5 {
                    continue;
                }
                let tw = [sdx / slen, sdy / slen];
                let sin_phi = cross2(dir, tw).abs();
                let req = if sin_phi < 0.35 {
                    parallel_clearance
                } else {
                    angled_clearance
                };

                let (dist, closest) = dist_and_closest_on_seg(p, seg.a, seg.b);
                if dist < req {
                    let away = if dist > 1e-5 {
                        [(p[0] - closest[0]) / dist, (p[1] - closest[1]) / dist]
                    } else {
                        [-tw[1], tw[0]]
                    };
                    p = [closest[0] + away[0] * req, closest[1] + away[1] * req];
                }
            }
            p[0] = p[0].clamp(min_x, self.width - min_x);
            p[1] = p[1].clamp(min_y, self.height - min_y);
        }

        // Final verification: reject if squeezed into an impossible < 2-cell parallel pinch or captured region
        if p[0] < min_x - 1e-3
            || p[1] < min_y - 1e-3
            || p[0] > self.width - min_x + 1e-3
            || p[1] > self.height - min_y + 1e-3
        {
            return None;
        }
        for face in &self.captured_faces {
            if face.contains_point(p) {
                return None;
            }
        }
        for seg in &self.player_walls {
            let sdx = seg.b[0] - seg.a[0];
            let sdy = seg.b[1] - seg.a[1];
            let slen = sdx.hypot(sdy);
            if slen <= 1e-5 {
                continue;
            }
            let tw = [sdx / slen, sdy / slen];
            let sin_phi = cross2(dir, tw).abs();
            let req = if sin_phi < 0.35 {
                2.0 * VECTOR_WALL_HALF_THICK
            } else {
                VECTOR_WALL_HALF_THICK + 0.03
            };
            let (dist, _) = dist_and_closest_on_seg(p, seg.a, seg.b);
            if dist < req - 1e-3 {
                return None;
            }
        }

        Some(p)
    }

    /// Computes preview ray endpoints `(snapped_origin, hit_pos_dir, hit_pos_neg_dir)` for the aiming laser sight.
    pub fn preview_chord(&self, raw_origin: Pt, angle_rad: f32) -> Option<(Pt, Pt, Pt)> {
        let origin = self.resolve_launch_origin(raw_origin, angle_rad)?;
        let dir_pos = [angle_rad.cos(), angle_rad.sin()];
        let dir_neg = [-dir_pos[0], -dir_pos[1]];
        let (_, hit_a) = self.cast_to_nearest_wall(origin, dir_pos)?;
        let (_, hit_b) = self.cast_to_nearest_wall(origin, dir_neg)?;
        Some((origin, hit_a, hit_b))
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

    /// Computes a zero-overlap aiming preview guide and snapped reticle origin spanning cleanly
    /// from outer-wall-face to outer-wall-face.
    pub fn preview_trimmed_beam(
        &self,
        raw_origin: Pt,
        angle_rad: f32,
        half_width: f32,
    ) -> Option<(Pt, TrimmedBeam)> {
        let (origin, hit_a, hit_b) = self.preview_chord(raw_origin, angle_rad)?;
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

        let tb = build_trimmed_beam(seg.a, tangent, half_width, a_pos, a_neg, b_pos, b_neg)?;
        Some((origin, tb))
    }

    /// Computes how far along `in_dir` the `+normal` and `-normal` side edges (`±half_width`)
    /// must be pulled back from endpoint `ep` so they sit flush against any border (`hw = 0`)
    /// or parent player wall (`hw = VECTOR_WALL_HALF_THICK`) without overlap.
    /// At degree-2 L-corners where two surviving wall segments meet endpoint-to-endpoint,
    /// the earlier wall (`i < j`) extends by `-half_width` while the later wall (`j > i`)
    /// pulls back by `+half_width`, forming a closed 90-degree lap joint with zero overlap or corner gap.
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
        let mut touched_border_or_interior = false;
        let mut earlier_tip_count = 0usize;
        let mut later_tips: Vec<WallSeg> = Vec::new();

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
                touched_border_or_interior = true;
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

            if !at_other_tip {
                touched_border_or_interior = true;
                apply_barrier(wseg, VECTOR_WALL_HALF_THICK);
            } else if self_wall_idx.is_none_or(|i| j < i) {
                earlier_tip_count += 1;
                apply_barrier(wseg, VECTOR_WALL_HALF_THICK);
            } else {
                later_tips.push(wseg);
            }
        }

        // Degree-2 L-corner primary owner: extend cleanly across the corner box (`-VECTOR_WALL_HALF_THICK`)
        if !touched_border_or_interior
            && earlier_tip_count == 0
            && later_tips.len() == 1
            && self_wall_idx.is_some()
        {
            apply_barrier(later_tips[0], -VECTOR_WALL_HALF_THICK);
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
    /// capturing all faces that contain zero atoms, dissolving any interior wall
    /// sub-segments buried between two captured regions so adjacent pockets merge
    /// into one continuous void, and updating ear-clipped triangles.
    /// Returns the newly increased captured area (in grid-cell-squared units).
    pub fn recompute_captured_regions(&mut self, atom_positions: &[Pt]) -> f32 {
        let prev_ratio = self.cleared_ratio;
        let mut faces = extract_interior_faces(&self.border_walls, &self.player_walls);
        if faces.is_empty() {
            return 0.0;
        }

        let partition_faces =
            |face_list: Vec<PlanarFace>| -> (f32, Vec<PlanarFace>, Vec<PlanarFace>) {
                let mut active_area = 0.0f32;
                let mut active_faces = Vec::new();
                let mut captured_faces = Vec::new();
                for face in face_list {
                    if face.net_area < 0.01 {
                        continue;
                    }
                    let has_atom = atom_positions.iter().any(|&ap| face.contains_point(ap));
                    if has_atom {
                        active_area += face.net_area;
                        active_faces.push(face);
                    } else {
                        captured_faces.push(face);
                    }
                }
                (active_area, active_faces, captured_faces)
            };

        let (mut active_area, active_faces, mut new_captured_faces) = partition_faces(faces);

        // Dissolve any player-wall sub-segment that no longer borders an active face
        // (i.e. captured void on both sides), then re-extract faces (with any detached island holes!)
        if !active_faces.is_empty() && self.prune_buried_player_walls(&active_faces) {
            faces = extract_interior_faces(&self.border_walls, &self.player_walls);
            if !faces.is_empty() {
                let (re_area, _, re_captured) = partition_faces(faces);
                active_area = re_area;
                new_captured_faces = re_captured;
            }
        }

        let mut new_captured_tris = Vec::new();
        for face in &new_captured_faces {
            new_captured_tris.extend(triangulate_face(face));
        }

        let total_area = (self.width * self.height).max(1.0);
        self.captured_faces = new_captured_faces;
        self.captured_tris = new_captured_tris;
        self.cleared_ratio = (1.0 - (active_area / total_area)).clamp(0.0, 1.0);
        ((self.cleared_ratio - prev_ratio).max(0.0)) * total_area
    }

    /// Splits `player_walls` at all intersections/T-junctions, drops every sub-segment
    /// whose both sides lie outside `active_faces` (buried inside captured void), and
    /// re-merges collinear contiguous surviving pieces. Returns `true` if any sub-segment dissolved.
    fn prune_buried_player_walls(&mut self, active_faces: &[PlanarFace]) -> bool {
        if self.player_walls.is_empty() || active_faces.is_empty() {
            return false;
        }

        let mut raw_segs: Vec<WallSeg> = Vec::with_capacity(4 + self.player_walls.len());
        raw_segs.extend_from_slice(&self.border_walls);
        raw_segs.extend_from_slice(&self.player_walls);

        let n = raw_segs.len();
        let mut splits: Vec<Vec<f32>> = vec![vec![0.0, 1.0]; n];

        for i in 4..n {
            let si = raw_segs[i];
            let len_i_sq = (si.b[0] - si.a[0]).powi(2) + (si.b[1] - si.a[1]).powi(2);
            if len_i_sq < 1e-7 {
                continue;
            }
            for (j, sj) in raw_segs.iter().enumerate() {
                if i == j {
                    continue;
                }
                if let Some((ti, _)) = segment_intersection_params(si.a, si.b, sj.a, sj.b) {
                    splits[i].push(ti);
                }
                for ep in [sj.a, sj.b] {
                    let (d, q) = dist_and_closest_on_seg(ep, si.a, si.b);
                    if d <= SNAP_EPS * 3.0 {
                        let dx = q[0] - si.a[0];
                        let dy = q[1] - si.a[1];
                        let t = ((dx * (si.b[0] - si.a[0]) + dy * (si.b[1] - si.a[1])) / len_i_sq)
                            .clamp(0.0, 1.0);
                        splits[i].push(t);
                    }
                }
            }
        }

        let mut surviving: Vec<WallSeg> = Vec::new();
        let mut dissolved_any = false;
        let probe_eps = 0.015f32;

        for i in 4..n {
            let seg = raw_segs[i];
            let ts = &mut splits[i];
            ts.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            let mut prev_t = ts[0];
            for &t in ts.iter().skip(1) {
                if t - prev_t <= 1e-4 {
                    continue;
                }
                let p0 = [
                    seg.a[0] + prev_t * (seg.b[0] - seg.a[0]),
                    seg.a[1] + prev_t * (seg.b[1] - seg.a[1]),
                ];
                let p1 = [
                    seg.a[0] + t * (seg.b[0] - seg.a[0]),
                    seg.a[1] + t * (seg.b[1] - seg.a[1]),
                ];
                prev_t = t;

                let dx = p1[0] - p0[0];
                let dy = p1[1] - p0[1];
                let len = dx.hypot(dy);
                if len <= 1e-3 {
                    dissolved_any = true;
                    continue;
                }
                let mid = [0.5 * (p0[0] + p1[0]), 0.5 * (p0[1] + p1[1])];
                let nx = -dy / len;
                let ny = dx / len;
                let p_plus = [mid[0] + probe_eps * nx, mid[1] + probe_eps * ny];
                let p_minus = [mid[0] - probe_eps * nx, mid[1] - probe_eps * ny];

                let touches_active = active_faces
                    .iter()
                    .any(|face| face.contains_point(p_plus) || face.contains_point(p_minus));

                if touches_active {
                    let cseg = canonical_wall_seg(p0, p1);
                    let dup = surviving.iter().any(|s| {
                        (s.a[0] - cseg.a[0]).hypot(s.a[1] - cseg.a[1]) <= SNAP_EPS * 3.0
                            && (s.b[0] - cseg.b[0]).hypot(s.b[1] - cseg.b[1]) <= SNAP_EPS * 3.0
                    });
                    if !dup {
                        surviving.push(cseg);
                    }
                } else {
                    dissolved_any = true;
                }
            }
        }

        if dissolved_any {
            merge_collinear_wall_chains(&mut surviving);
            self.player_walls = surviving;
        }
        dissolved_any
    }
}

fn merge_collinear_wall_chains(segs: &mut Vec<WallSeg>) {
    loop {
        let mut merged_pair: Option<(usize, usize, WallSeg)> = None;
        'outer: for i in 0..segs.len() {
            for j in (i + 1)..segs.len() {
                let si = segs[i];
                let sj = segs[j];
                for (shared, other_i, other_j) in [
                    (
                        (si.a[0] - sj.a[0]).hypot(si.a[1] - sj.a[1]) <= SNAP_EPS * 3.5,
                        si.b,
                        sj.b,
                    ),
                    (
                        (si.a[0] - sj.b[0]).hypot(si.a[1] - sj.b[1]) <= SNAP_EPS * 3.5,
                        si.b,
                        sj.a,
                    ),
                    (
                        (si.b[0] - sj.a[0]).hypot(si.b[1] - sj.a[1]) <= SNAP_EPS * 3.5,
                        si.a,
                        sj.b,
                    ),
                    (
                        (si.b[0] - sj.b[0]).hypot(si.b[1] - sj.b[1]) <= SNAP_EPS * 3.5,
                        si.a,
                        sj.a,
                    ),
                ] {
                    if !shared {
                        continue;
                    }
                    let pivot = if (other_i[0] - si.a[0]).hypot(other_i[1] - si.a[1]) > 1e-4 {
                        si.a
                    } else {
                        si.b
                    };
                    let v1 = [other_i[0] - pivot[0], other_i[1] - pivot[1]];
                    let v2 = [other_j[0] - pivot[0], other_j[1] - pivot[1]];
                    let l1 = v1[0].hypot(v1[1]);
                    let l2 = v2[0].hypot(v2[1]);
                    if l1 > 1e-4 && l2 > 1e-4 {
                        let dot = (v1[0] * v2[0] + v1[1] * v2[1]) / (l1 * l2);
                        if dot < -0.9995 {
                            merged_pair = Some((i, j, canonical_wall_seg(other_i, other_j)));
                            break 'outer;
                        }
                    }
                }
            }
        }

        if let Some((i, j, combined)) = merged_pair {
            segs[i] = combined;
            segs.remove(j);
        } else {
            break;
        }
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

/// Extracts all bounded interior planar faces (including disconnected floating island holes!)
/// from `border` + `player_walls`, pruning dangling degree-1 peninsula stubs first.
fn extract_interior_faces(border: &[WallSeg; 4], player_walls: &[WallSeg]) -> Vec<PlanarFace> {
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

    // 5. Walk minimal planar cycles:
    //    - `signed_area > 0` => outer boundary of a bounded interior face
    //    - `signed_area < 0` => either the unbounded exterior of `border`, or the outer
    //      silhouette of a disconnected floating island (a hole inside an enclosing face!)
    let mut visited = vec![false; half_edges.len()];
    let mut faces: Vec<PlanarFace> = Vec::new();
    let mut hole_candidates: Vec<(Vec<Pt>, f32)> = Vec::new();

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
                faces.push(PlanarFace {
                    outer: poly,
                    holes: Vec::new(),
                    net_area: area,
                });
            } else if area < -1e-2 {
                hole_candidates.push((poly, -area));
            }
        }
    }

    // 6. Attach every disconnected interior island hole to its minimal enclosing positive face!
    //    (The unbounded outer cycle of `border` has area == W*H, so no positive face has larger
    //    area and it is automatically ignored.)
    let outer_areas: Vec<f32> = faces.iter().map(|f| f.net_area).collect();
    for (hole_ring, hole_area) in hole_candidates {
        let sample = hole_ring[0];
        let mut best_parent: Option<usize> = None;
        let mut best_parent_area = f32::INFINITY;

        for (f_idx, face) in faces.iter().enumerate() {
            let f_outer_area = outer_areas[f_idx];
            if f_outer_area > hole_area + 1e-2
                && f_outer_area < best_parent_area
                && point_in_polygon(sample, &face.outer)
            {
                best_parent = Some(f_idx);
                best_parent_area = f_outer_area;
            }
        }

        if let Some(p_idx) = best_parent {
            faces[p_idx].net_area = (faces[p_idx].net_area - hole_area).max(0.0);
            faces[p_idx].holes.push(hole_ring);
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

/// Triangulates a planar face that may contain zero or more disconnected island holes
/// using Eberly / Earcut horizontal-ray bridge-edge merging followed by ear clipping.
pub fn triangulate_face(face: &PlanarFace) -> Vec<[Pt; 3]> {
    if face.holes.is_empty() {
        return triangulate_polygon(&face.outer);
    }
    let bridged = bridge_holes_into_outer(&face.outer, &face.holes);
    triangulate_ring_impl(&bridged, false)
}

/// Ear-clipping triangulation for a simple polygon with `signed_area > 0`.
pub fn triangulate_polygon(poly: &[Pt]) -> Vec<[Pt; 3]> {
    triangulate_ring_impl(poly, true)
}

fn clean_ring(poly: &[Pt]) -> Vec<Pt> {
    let mut out: Vec<Pt> = Vec::with_capacity(poly.len());
    for &p in poly {
        if out
            .last()
            .is_none_or(|&prev| (p[0] - prev[0]).hypot(p[1] - prev[1]) > 1e-3)
        {
            out.push(p);
        }
    }
    if out.len() >= 2
        && (out[0][0] - out[out.len() - 1][0]).hypot(out[0][1] - out[out.len() - 1][1]) <= 1e-3
    {
        out.pop();
    }
    out
}

fn bridge_holes_into_outer(outer: &[Pt], holes: &[Vec<Pt>]) -> Vec<Pt> {
    let mut ring = clean_ring(outer);
    if ring.len() < 3 {
        return ring;
    }

    let mut cleaned_holes: Vec<(f32, usize, Vec<Pt>)> = Vec::with_capacity(holes.len());
    for raw_h in holes {
        let mut h = clean_ring(raw_h);
        if h.len() < 3 {
            continue;
        }
        // Hole winding must oppose outer winding (`signed_area < 0`)
        if polygon_signed_area(&h) > 0.0 {
            h.reverse();
        }
        let mut rightmost_idx = 0usize;
        let mut max_x = h[0][0];
        for (i, &p) in h.iter().enumerate().skip(1) {
            if p[0] > max_x {
                max_x = p[0];
                rightmost_idx = i;
            }
        }
        cleaned_holes.push((max_x, rightmost_idx, h));
    }

    // Process holes from rightmost (`max_x` descending) to leftmost so eastward rays never cross unmerged holes
    cleaned_holes.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));

    for (_, m_idx, hole) in cleaned_holes {
        let m_pt = hole[m_idx];
        let mx = m_pt[0];
        let my = m_pt[1];
        let rlen = ring.len();

        let mut best_ix = f32::INFINITY;
        let mut cand_idx: Option<usize> = None;

        for i in 0..rlen {
            let a = ring[i];
            let b = ring[(i + 1) % rlen];
            if (a[1] > my) != (b[1] > my) {
                let ix = a[0] + (my - a[1]) * (b[0] - a[0]) / (b[1] - a[1]);
                if ix >= mx - 1e-4 && ix < best_ix {
                    best_ix = ix;
                    cand_idx = Some(if a[0] >= b[0] { i } else { (i + 1) % rlen });
                }
            }
        }

        let Some(mut bridge_idx) = cand_idx else {
            continue;
        };

        let p_cand = ring[bridge_idx];
        if (p_cand[1] - my).abs() > 1e-4 {
            let hit_pt = [best_ix, my];
            let (t0, t1, t2) = {
                let cross =
                    (hit_pt[0] - mx) * (p_cand[1] - my) - (hit_pt[1] - my) * (p_cand[0] - mx);
                if cross >= 0.0 {
                    (m_pt, hit_pt, p_cand)
                } else {
                    (m_pt, p_cand, hit_pt)
                }
            };

            let mut best_tan =
                (p_cand[1] - my).abs() / (p_cand[0] - mx).max(1e-5).hypot(p_cand[1] - my);
            let mut best_dist_sq = (p_cand[0] - mx).powi(2) + (p_cand[1] - my).powi(2);

            for k in 0..rlen {
                let curr = ring[k];
                if (curr[0] - mx).hypot(curr[1] - my) <= 1e-4
                    || (curr[0] - p_cand[0]).hypot(curr[1] - p_cand[1]) <= 1e-4
                {
                    continue;
                }
                let prev = ring[(k + rlen - 1) % rlen];
                let next = ring[(k + 1) % rlen];
                let turn = (curr[0] - prev[0]) * (next[1] - prev[1])
                    - (curr[1] - prev[1]) * (next[0] - prev[0]);
                // Reflex vertex inside visibility triangle `(m_pt, hit_pt, p_cand)`
                if turn <= 1e-5 && point_in_triangle(curr, t0, t1, t2) {
                    let dx = (curr[0] - mx).max(0.0);
                    let dy = (curr[1] - my).abs();
                    let hyp = dx.hypot(dy).max(1e-5);
                    let tan_score = dy / hyp;
                    let dist_sq = dx * dx + dy * dy;
                    if tan_score < best_tan - 1e-5
                        || ((tan_score - best_tan).abs() <= 1e-5 && dist_sq < best_dist_sq)
                    {
                        best_tan = tan_score;
                        best_dist_sq = dist_sq;
                        bridge_idx = k;
                    }
                }
            }
        }

        let mut next_ring = Vec::with_capacity(ring.len() + hole.len() + 2);
        next_ring.extend_from_slice(&ring[..=bridge_idx]);
        for offset in 0..hole.len() {
            next_ring.push(hole[(m_idx + offset) % hole.len()]);
        }
        next_ring.push(hole[m_idx]);
        next_ring.push(ring[bridge_idx]);
        if bridge_idx + 1 < ring.len() {
            next_ring.extend_from_slice(&ring[(bridge_idx + 1)..]);
        }
        ring = next_ring;
    }

    ring
}

fn same_pt(a: Pt, b: Pt) -> bool {
    (a[0] - b[0]).hypot(a[1] - b[1]) <= 1e-4
}

fn triangulate_ring_impl(poly: &[Pt], simplify_collinear: bool) -> Vec<[Pt; 3]> {
    let cleaned = clean_ring(poly);
    let mut idxs: Vec<usize> = (0..cleaned.len()).collect();

    if simplify_collinear {
        let mut simplified = true;
        while simplified && idxs.len() > 3 {
            simplified = false;
            let m = idxs.len();
            for i in 0..m {
                let a = cleaned[idxs[(i + m - 1) % m]];
                let b = cleaned[idxs[i]];
                let c = cleaned[idxs[(i + 1) % m]];
                let cross = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
                let dot = (b[0] - a[0]) * (c[0] - b[0]) + (b[1] - a[1]) * (c[1] - b[1]);
                if cross.abs() <= 1e-3 && dot >= 0.0 {
                    idxs.remove(i);
                    simplified = true;
                    break;
                }
            }
        }
    }

    let mut tris = Vec::with_capacity(idxs.len().saturating_sub(2));
    let max_iters = idxs.len() * idxs.len() + 64;
    let mut guard = 0usize;

    while idxs.len() > 3 && guard < max_iters {
        guard += 1;
        let m = idxs.len();
        let mut clipped = false;

        for i in 0..m {
            let a = cleaned[idxs[(i + m - 1) % m]];
            let b = cleaned[idxs[i]];
            let c = cleaned[idxs[(i + 1) % m]];

            let turn = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
            if turn <= 1e-5 {
                continue;
            }

            let any_inside = (0..m).any(|k| {
                let pk = cleaned[idxs[k]];
                if same_pt(pk, a) || same_pt(pk, b) || same_pt(pk, c) {
                    return false;
                }
                point_in_triangle(pk, a, b, c)
            });

            if !any_inside {
                tris.push([a, b, c]);
                idxs.remove(i);
                clipped = true;
                break;
            }
        }

        if !clipped {
            // 1. Prune any degenerate collinear/collapsed bridge vertex (`|turn| <= 1e-3`)
            let mut pruned_degenerate = false;
            for i in 0..m {
                let a = cleaned[idxs[(i + m - 1) % m]];
                let b = cleaned[idxs[i]];
                let c = cleaned[idxs[(i + 1) % m]];
                let turn = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
                if turn.abs() <= 1e-3 || same_pt(a, c) {
                    idxs.remove(i);
                    pruned_degenerate = true;
                    break;
                }
            }
            if pruned_degenerate {
                continue;
            }

            // 2. Relaxed strict-interior ear pass so numerical boundary grazes on bridges still clip cleanly
            for i in 0..m {
                let a = cleaned[idxs[(i + m - 1) % m]];
                let b = cleaned[idxs[i]];
                let c = cleaned[idxs[(i + 1) % m]];
                let turn = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
                if turn <= 1e-6 {
                    continue;
                }
                let any_strict = (0..m).any(|k| {
                    let pk = cleaned[idxs[k]];
                    if same_pt(pk, a) || same_pt(pk, b) || same_pt(pk, c) {
                        return false;
                    }
                    point_in_triangle_strict(pk, a, b, c)
                });
                if !any_strict {
                    tris.push([a, b, c]);
                    idxs.remove(i);
                    clipped = true;
                    break;
                }
            }

            if !clipped {
                break;
            }
        }
    }

    if idxs.len() == 3 {
        let a = cleaned[idxs[0]];
        let b = cleaned[idxs[1]];
        let c = cleaned[idxs[2]];
        let turn = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
        if turn.abs() > 1e-5 {
            tris.push([a, b, c]);
        }
    }
    tris
}

fn point_in_triangle(p: Pt, a: Pt, b: Pt, c: Pt) -> bool {
    let c1 = (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
    let c2 = (c[0] - b[0]) * (p[1] - b[1]) - (c[1] - b[1]) * (p[0] - b[0]);
    let c3 = (a[0] - c[0]) * (p[1] - c[1]) - (a[1] - c[1]) * (p[0] - c[0]);
    c1 >= -1e-4 && c2 >= -1e-4 && c3 >= -1e-4
}

fn point_in_triangle_strict(p: Pt, a: Pt, b: Pt, c: Pt) -> bool {
    let c1 = (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
    let c2 = (c[0] - b[0]) * (p[1] - b[1]) - (c[1] - b[1]) * (p[0] - b[0]);
    let c3 = (a[0] - c[0]) * (p[1] - c[1]) - (a[1] - c[1]) * (p[0] - c[0]);
    c1 > 1e-4 && c2 > 1e-4 && c3 > 1e-4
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

    #[test]
    fn auto_flush_parallel_snap_and_buried_planar_wall_dissolution_merge_pockets() {
        let mut arena = PlanarArena::new(28.0, 20.0);
        // Atom 1 in bottom-left, Atom 2 in top-right (reproducing the user's 45-degree screenshot!)
        let atoms = [[3.0f32, 17.0], [23.0, 2.5]];
        let angle_135 = std::f32::consts::FRAC_PI_4; // `╲` (dx = +1/√2, dy = +1/√2)
        let normal_step = [
            std::f32::consts::FRAC_1_SQRT_2,
            -std::f32::consts::FRAC_1_SQRT_2,
        ];

        // 1. Fire first `135° ╲` divider through (8.0, 10.0)
        assert!(arena.fire_sloped_wall([8.0, 10.0], angle_135));
        for ray in arena.active_rays.drain(..).collect::<Vec<_>>() {
            arena.insert_or_merge_wall(ray.origin, ray.target_hit);
        }
        arena.recompute_captured_regions(&atoms);
        assert_eq!(arena.player_walls.len(), 1);

        // 2. Click 4 times in a row just `0.62` cells (< 1.0 cell!) outside the latest parallel wall.
        // Option A auto-flush snap must nudge each launch out to `1.003` cells (zero overlap),
        // capture the strip between walls, and dissolve all buried interior walls so ONLY 2 boundary
        // walls remain with one continuous merged captured polygon between them!
        let mut ref_pt = [8.0f32, 10.0f32];
        for _ in 0..4 {
            let near_click = [
                ref_pt[0] + 0.62 * normal_step[0],
                ref_pt[1] + 0.62 * normal_step[1],
            ];
            let snapped = arena
                .resolve_launch_origin(near_click, angle_135)
                .expect("Click just outside parallel wall should auto-flush snap");
            assert!(arena.fire_sloped_wall(near_click, angle_135));
            for ray in arena.active_rays.drain(..).collect::<Vec<_>>() {
                arena.insert_or_merge_wall(ray.origin, ray.target_hit);
            }
            arena.recompute_captured_regions(&atoms);
            ref_pt = snapped;
        }

        assert_eq!(
            arena.player_walls.len(),
            2,
            "All 3 buried interior parallel walls must dissolve, leaving only the 2 outer boundary walls"
        );
        assert_eq!(
            arena.captured_faces.len(),
            1,
            "Adjacent captured strips must fuse into 1 continuous captured face"
        );
        assert!(
            arena.cleared_ratio > 0.12,
            "Merged diagonal captured canyon must advance cleared_ratio (got {})",
            arena.cleared_ratio
        );
    }

    #[test]
    fn floating_active_island_detached_from_border_preserves_hole_and_clears_level() {
        let mut arena = PlanarArena::new(28.0, 20.0);
        // Exact reproduction of the user's Level 3 Free-Angle screenshot:
        // - Atom 0 at (6.0, 14.0) enclosed inside a floating 4-wall diamond island
        // - Atoms 1 & 2 at (16.5, 5.5) inside a top U-pocket
        // - Atom 3 at (23.0, 10.0) inside a right V-pocket
        let atoms = [[6.0f32, 14.0], [16.5, 5.0], [16.5, 6.0], [23.0, 10.0]];

        // Floating diamond island around (6.0, 14.0): vertices (6,10) -> (10,14) -> (6,18) -> (2,14) (area = 32.0)
        arena
            .player_walls
            .push(canonical_wall_seg([6.0, 10.0], [10.0, 14.0]));
        arena
            .player_walls
            .push(canonical_wall_seg([10.0, 14.0], [6.0, 18.0]));
        arena
            .player_walls
            .push(canonical_wall_seg([6.0, 18.0], [2.0, 14.0]));
        arena
            .player_walls
            .push(canonical_wall_seg([2.0, 14.0], [6.0, 10.0]));

        // Top U-pocket around (16.5, 5.5): (12,0) -> (13,8) -> (19,8) -> (20,0) (trapezoid area = 8 * (8 + 6) / 2 = 56.0)
        arena
            .player_walls
            .push(canonical_wall_seg([12.0, 0.0], [13.0, 8.0]));
        arena
            .player_walls
            .push(canonical_wall_seg([13.0, 8.0], [19.0, 8.0]));
        arena
            .player_walls
            .push(canonical_wall_seg([19.0, 8.0], [20.0, 0.0]));

        // Right V-pocket around (23.0, 10.0): (28,7) -> (20,10) -> (28,13) (triangle area = 0.5 * 6 * 8 = 24.0)
        arena
            .player_walls
            .push(canonical_wall_seg([28.0, 7.0], [20.0, 10.0]));
        arena
            .player_walls
            .push(canonical_wall_seg([20.0, 10.0], [28.0, 13.0]));

        arena.recompute_captured_regions(&atoms);

        // Total active area = 32 + 56 + 24 = 112.0 => captured area = 560 - 112 = 448.0 (80.0% >= 75%!)
        let expected_ratio = 448.0 / 560.0;
        assert!(
            (arena.cleared_ratio - expected_ratio).abs() < 0.005,
            "Floating diamond island must punch a hole out of the captured void (expected ratio {expected_ratio:.4}, got {:.4})",
            arena.cleared_ratio
        );
        assert_eq!(arena.captured_faces.len(), 1);
        assert_eq!(
            arena.captured_faces[0].holes.len(),
            1,
            "Captured outer void must record 1 interior island hole"
        );

        // Inside the floating diamond island is STILL active; outside in the void is CAPTURED!
        assert!(
            arena.is_point_in_active_space([6.0, 14.0]),
            "Interior of floating diamond island must remain active"
        );
        assert!(
            !arena.is_point_in_active_space([14.0, 14.0]),
            "Outer captured void must reject aiming/firing"
        );

        // Verify triangulated GPU fill covers exact net captured area (448.0) and ZERO triangles overlap the island interior!
        let tri_area_sum: f32 = arena
            .captured_tris
            .iter()
            .map(|t| polygon_signed_area(t).abs())
            .sum();
        assert!(
            (tri_area_sum - 448.0).abs() < 0.25,
            "Bridged ear-clipped triangles must sum to exact net captured area 448.0, got {tri_area_sum}"
        );
        assert!(
            !arena.captured_tris.iter().any(|t| point_in_triangle_strict(
                [6.0, 14.0],
                t[0],
                t[1],
                t[2]
            )),
            "No captured fill triangle may cross over the floating active island!"
        );
    }
}
