//! Grid-free continuous 2D planar vector slicing engine for JazzBell v0.0.5.
//!
//! Replaces blocky grid-cell stair-stepping with true continuous line segments,
//! exact ray-segment intersection, planar half-edge polygon face extraction,
//! Shoelace exact area calculation, ear-clipping triangulation, and true
//! surface-normal ball reflections at any angle (0..360 degrees).

/// Half-thickness (`0.48` cells => `~1.0` full cell width) matching orthogonal 2-Way/Quad/Chaos walls.
pub const VECTOR_WALL_HALF_THICK: f32 = 0.48;
const SNAP_EPS: f32 = 1e-3;

pub type Pt = [f32; 2];

#[derive(Debug, Clone, Copy)]
pub struct WallSeg {
    pub a: Pt,
    pub b: Pt,
}

#[derive(Debug, Clone)]
pub struct VectorRay {
    pub origin: Pt,
    pub dir: Pt,
    pub side: u8,
    pub current_len: f32,
    pub max_len: f32,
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
                self.active_rays.push(VectorRay {
                    origin,
                    dir,
                    side,
                    current_len: 0.06,
                    max_len: dist,
                    target_hit: hit_pt,
                });
            }
        }

        !self.active_rays.is_empty()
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

/// Exact circle-vs-capsule reflection against all anchored planar segments.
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
        if resolve_single_segment(pos, vel, radius, seg.a, seg.b) {
            bounced = true;
        }
    }

    // 2. Player-anchored sloped wall bulkheads (capsule half-thickness VECTOR_WALL_HALF_THICK)
    let combined_r = radius + VECTOR_WALL_HALF_THICK;
    for seg in walls {
        if resolve_single_segment(pos, vel, combined_r, seg.a, seg.b) {
            bounced = true;
        }
    }

    bounced
}

fn resolve_single_segment(pos: &mut Pt, vel: &mut Pt, min_dist: f32, a: Pt, b: Pt) -> bool {
    let (dist, closest) = dist_and_closest_on_seg(*pos, a, b);
    if dist >= min_dist {
        return false;
    }

    let (nx, ny) = if dist > 1e-5 {
        ((pos[0] - closest[0]) / dist, (pos[1] - closest[1]) / dist)
    } else {
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        let len = (dx * dx + dy * dy).sqrt().max(1e-5);
        (-dy / len, dx / len)
    };

    // Push circle out of capsule overlap
    pos[0] = closest[0] + nx * (min_dist + 1e-3);
    pos[1] = closest[1] + ny * (min_dist + 1e-3);

    let v_dot_n = vel[0] * nx + vel[1] * ny;
    if v_dot_n < 0.0 {
        vel[0] -= 2.0 * v_dot_n * nx;
        vel[1] -= 2.0 * v_dot_n * ny;
        return true;
    }
    false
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
}
