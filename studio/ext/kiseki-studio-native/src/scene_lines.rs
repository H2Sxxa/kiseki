//! Camera-relative 3D wireframe builders for the viewport ground grid, SDF colliders,
//! emitter origin gizmo, and programmable world entity crosshairs.

use bytemuck::{Pod, Zeroable};
use kiseki_core::AnalyticSolid;
use kiseki_render::CameraSnapshot;

pub(crate) const MAX_LINE_VERTICES: usize = 16_384;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct LineVertex {
    pub(crate) pos: [f32; 3],
    pub(crate) color: [f32; 4],
}

pub(crate) struct SceneOverlays<'a> {
    pub(crate) show_grid: bool,
    pub(crate) show_emitter: bool,
    pub(crate) show_target: bool,
    pub(crate) entities: &'a [(String, [f64; 3])],
    pub(crate) show_terrain: bool,
    pub(crate) blocks: &'a [[i32; 3]],
    pub(crate) solids: &'a [(String, AnalyticSolid)],
    pub(crate) emitter_origin: [f64; 3],
}

pub(crate) fn build_scene_lines(
    out: &mut Vec<LineVertex>,
    cam: &CameraSnapshot,
    overlays: &SceneOverlays<'_>,
) {
    if overlays.show_grid {
        push_ground_grid(out, cam);
    }
    if overlays.show_emitter {
        push_emitter_gizmo(out, cam, overlays.emitter_origin);
    }
    if overlays.show_terrain {
        push_terrain_wireframes(out, cam, overlays.solids, overlays.blocks);
    }
    if overlays.show_target {
        push_entity_crosshairs(out, cam, overlays.entities);
    }
}

fn push_line(
    out: &mut Vec<LineVertex>,
    cam: &CameraSnapshot,
    a: [f64; 3],
    b: [f64; 3],
    color: [f32; 4],
) {
    push_line_gradient(out, cam, a, b, color, color);
}

fn push_line_gradient(
    out: &mut Vec<LineVertex>,
    cam: &CameraSnapshot,
    a: [f64; 3],
    b: [f64; 3],
    color_a: [f32; 4],
    color_b: [f32; 4],
) {
    if out.len() + 2 > MAX_LINE_VERTICES {
        return;
    }
    let pa = [
        (a[0] - cam.position.x) as f32,
        (a[1] - cam.position.y) as f32,
        (a[2] - cam.position.z) as f32,
    ];
    let pb = [
        (b[0] - cam.position.x) as f32,
        (b[1] - cam.position.y) as f32,
        (b[2] - cam.position.z) as f32,
    ];
    out.push(LineVertex { pos: pa, color: color_a });
    out.push(LineVertex { pos: pb, color: color_b });
}

fn radial_fade(x: f64, z: f64, max_r: f64) -> f32 {
    let r2 = x * x + z * z;
    let norm = (r2 / (max_r * max_r)).min(1.0);
    (1.0 - norm).powf(1.6) as f32
}

fn push_ground_grid(out: &mut Vec<LineVertex>, cam: &CameraSnapshot) {
    const EXTENT: i32 = 25;
    const STEP: i32 = 5;
    const MAX_R: f64 = 26.0;

    // 1. Major (every 5u) & minor (1u) grid lines with smooth radial edge fade.
    for i in -EXTENT..=EXTENT {
        if i == 0 {
            continue;
        }
        let f = i as f64;
        let is_major = i % STEP == 0;
        let (rgb, base_a) = if is_major {
            ([0.60, 0.68, 0.82], 0.15_f32)
        } else {
            ([0.52, 0.58, 0.70], 0.055_f32)
        };

        let mut s = -EXTENT;
        while s < EXTENT {
            let s0 = s as f64;
            let s1 = (s + STEP) as f64;

            // Parallel to Z axis (x = f)
            let az0 = base_a * radial_fade(f, s0, MAX_R);
            let az1 = base_a * radial_fade(f, s1, MAX_R);
            if az0 > 0.002 || az1 > 0.002 {
                push_line_gradient(
                    out,
                    cam,
                    [f, 0.0, s0],
                    [f, 0.0, s1],
                    [rgb[0], rgb[1], rgb[2], az0],
                    [rgb[0], rgb[1], rgb[2], az1],
                );
            }

            // Parallel to X axis (z = f)
            let ax0 = base_a * radial_fade(s0, f, MAX_R);
            let ax1 = base_a * radial_fade(s1, f, MAX_R);
            if ax0 > 0.002 || ax1 > 0.002 {
                push_line_gradient(
                    out,
                    cam,
                    [s0, 0.0, f],
                    [s1, 0.0, f],
                    [rgb[0], rgb[1], rgb[2], ax0],
                    [rgb[0], rgb[1], rgb[2], ax1],
                );
            }
            s += STEP;
        }
    }

    // 2. Semantic RGB ground axes: +X (spell forward, soft red) and +Z (right, soft blue).
    let x_rgb = [0.92_f32, 0.36, 0.38];
    let z_rgb = [0.36_f32, 0.64, 0.96];
    let mut s = -EXTENT;
    while s < EXTENT {
        let s0 = s as f64;
        let s1 = (s + STEP) as f64;
        let x_base = if s >= 0 { 0.44_f32 } else { 0.14_f32 };
        let z_base = if s >= 0 { 0.40_f32 } else { 0.13_f32 };
        push_line_gradient(
            out,
            cam,
            [s0, 0.0, 0.0],
            [s1, 0.0, 0.0],
            [x_rgb[0], x_rgb[1], x_rgb[2], x_base * radial_fade(s0, 0.0, MAX_R)],
            [x_rgb[0], x_rgb[1], x_rgb[2], x_base * radial_fade(s1, 0.0, MAX_R)],
        );
        push_line_gradient(
            out,
            cam,
            [0.0, 0.0, s0],
            [0.0, 0.0, s1],
            [z_rgb[0], z_rgb[1], z_rgb[2], z_base * radial_fade(0.0, s0, MAX_R)],
            [z_rgb[0], z_rgb[1], z_rgb[2], z_base * radial_fade(0.0, s1, MAX_R)],
        );
        s += STEP;
    }

    // Subtle +X forward chevron at x = 5.0 to show spell firing direction at a glance.
    let arrow_col = [x_rgb[0], x_rgb[1], x_rgb[2], 0.55];
    push_line(out, cam, [5.0, 0.0, 0.0], [4.55, 0.0, 0.28], arrow_col);
    push_line(out, cam, [5.0, 0.0, 0.0], [4.55, 0.0, -0.28], arrow_col);

    // 3. Concentric danmaku distance rings at r = 5, 10, 15, 20 units.
    const RING_SEGS: usize = 64;
    for &(radius, alpha) in &[(5.0_f64, 0.16_f32), (10.0, 0.12), (15.0, 0.08), (20.0, 0.045)] {
        let col = [0.64, 0.74, 0.90, alpha];
        for seg in 0..RING_SEGS {
            let a0 = (seg as f64 / RING_SEGS as f64) * std::f64::consts::TAU;
            let a1 = ((seg + 1) as f64 / RING_SEGS as f64) * std::f64::consts::TAU;
            push_line(
                out,
                cam,
                [radius * a0.cos(), 0.0, radius * a0.sin()],
                [radius * a1.cos(), 0.0, radius * a1.sin()],
                col,
            );
        }
    }
}

fn push_emitter_gizmo(out: &mut Vec<LineVertex>, cam: &CameraSnapshot, origin: [f64; 3]) {
    let [ox, oy, oz] = origin;
    let s = 0.38;
    // Positive RGB triad (+X red, +Y green, +Z blue) with subtle negative stubs.
    push_line(out, cam, [ox, oy, oz], [ox + s, oy, oz], [0.95, 0.40, 0.42, 0.85]);
    push_line(out, cam, [ox, oy, oz], [ox, oy + s, oz], [0.38, 0.88, 0.52, 0.85]);
    push_line(out, cam, [ox, oy, oz], [ox, oy, oz + s], [0.40, 0.68, 0.98, 0.85]);
    let neg = [0.76, 0.84, 0.96, 0.25];
    push_line(out, cam, [ox, oy, oz], [ox - s * 0.45, oy, oz], neg);
    push_line(out, cam, [ox, oy, oz], [ox, oy - s * 0.45, oz], neg);
    push_line(out, cam, [ox, oy, oz], [ox, oy, oz - s * 0.45], neg);
}

fn push_terrain_wireframes(
    out: &mut Vec<LineVertex>,
    cam: &CameraSnapshot,
    solids: &[(String, AnalyticSolid)],
    blocks: &[[i32; 3]],
) {
    let solid_col = [0.45, 0.85, 0.98, 0.58];
    for (_, solid) in solids {
        match *solid {
            AnalyticSolid::Box { min, max } => {
                push_box_wireframe(
                    out,
                    cam,
                    [min.x, min.y, min.z],
                    [max.x, max.y, max.z],
                    solid_col,
                );
            }
            AnalyticSolid::Sphere { center, radius } => {
                let c = [center.x, center.y, center.z];
                push_ring_wireframe(out, cam, c, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], radius, solid_col);
                push_ring_wireframe(out, cam, c, [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], radius, solid_col);
                push_ring_wireframe(out, cam, c, [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], radius, solid_col);
                // Subtle +/- 45 deg latitude rings for unmistakable 3D sphere volume.
                let lat_col = [solid_col[0], solid_col[1], solid_col[2], solid_col[3] * 0.45];
                let lat_r = radius * std::f64::consts::FRAC_1_SQRT_2;
                let lat_y = radius * std::f64::consts::FRAC_1_SQRT_2;
                push_ring_wireframe(out, cam, [c[0], c[1] + lat_y, c[2]], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], lat_r, lat_col);
                push_ring_wireframe(out, cam, [c[0], c[1] - lat_y, c[2]], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], lat_r, lat_col);
            }
            AnalyticSolid::Capsule { a, b, radius } => {
                push_capsule_wireframe(
                    out,
                    cam,
                    [a.x, a.y, a.z],
                    [b.x, b.y, b.z],
                    radius,
                    solid_col,
                );
            }
            AnalyticSolid::Plane { normal, offset } => {
                push_plane_wireframe(
                    out,
                    cam,
                    [normal.x, normal.y, normal.z],
                    offset,
                    solid_col,
                );
            }
        }
    }

    let vox_col = [0.66, 0.78, 0.98, 0.45];
    for &[vx, vy, vz] in blocks {
        let x0 = vx as f64;
        let y0 = vy as f64;
        let z0 = vz as f64;
        push_box_wireframe(
            out,
            cam,
            [x0, y0, z0],
            [x0 + 1.0, y0 + 1.0, z0 + 1.0],
            vox_col,
        );
    }
}

fn push_capsule_wireframe(
    out: &mut Vec<LineVertex>,
    cam: &CameraSnapshot,
    pa: [f64; 3],
    pb: [f64; 3],
    radius: f64,
    col: [f32; 4],
) {
    let dx = pb[0] - pa[0];
    let dy = pb[1] - pa[1];
    let dz = pb[2] - pa[2];
    let len = (dx * dx + dy * dy + dz * dz).sqrt();
    if len <= 1e-6 {
        push_ring_wireframe(out, cam, pa, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], radius, col);
        return;
    }
    let axis = [dx / len, dy / len, dz / len];
    let up = if axis[1].abs() < 0.9 {
        [0.0, 1.0, 0.0]
    } else {
        [1.0, 0.0, 0.0]
    };
    let ux = axis[1] * up[2] - axis[2] * up[1];
    let uy = axis[2] * up[0] - axis[0] * up[2];
    let uz = axis[0] * up[1] - axis[1] * up[0];
    let u_len = (ux * ux + uy * uy + uz * uz).sqrt().max(1e-6);
    let u = [ux / u_len, uy / u_len, uz / u_len];
    let v = [
        axis[1] * u[2] - axis[2] * u[1],
        axis[2] * u[0] - axis[0] * u[2],
        axis[0] * u[1] - axis[1] * u[0],
    ];
    push_ring_wireframe(out, cam, pa, u, v, radius, col);
    push_ring_wireframe(out, cam, pb, u, v, radius, col);
    // Hemispherical end-cap arcs along u and v so capsule endpoints read as rounded domes.
    let cap_col = [col[0], col[1], col[2], col[3] * 0.65];
    let neg_axis = [-axis[0], -axis[1], -axis[2]];
    push_semicircle_wireframe(out, cam, pa, u, neg_axis, radius, cap_col);
    push_semicircle_wireframe(out, cam, pa, v, neg_axis, radius, cap_col);
    push_semicircle_wireframe(out, cam, pb, u, axis, radius, cap_col);
    push_semicircle_wireframe(out, cam, pb, v, axis, radius, cap_col);
    for dir in [u, [-u[0], -u[1], -u[2]], v, [-v[0], -v[1], -v[2]]] {
        let p0 = [
            pa[0] + radius * dir[0],
            pa[1] + radius * dir[1],
            pa[2] + radius * dir[2],
        ];
        let p1 = [
            pb[0] + radius * dir[0],
            pb[1] + radius * dir[1],
            pb[2] + radius * dir[2],
        ];
        push_line(out, cam, p0, p1, col);
    }
}

fn push_plane_wireframe(
    out: &mut Vec<LineVertex>,
    cam: &CameraSnapshot,
    normal: [f64; 3],
    offset: f64,
    col: [f32; 4],
) {
    let n_len = (normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2]).sqrt();
    if n_len <= 1e-6 {
        return;
    }
    let n = [normal[0] / n_len, normal[1] / n_len, normal[2] / n_len];
    let up = if n[1].abs() < 0.9 {
        [0.0, 1.0, 0.0]
    } else {
        [1.0, 0.0, 0.0]
    };
    let ux = n[1] * up[2] - n[2] * up[1];
    let uy = n[2] * up[0] - n[0] * up[2];
    let uz = n[0] * up[1] - n[1] * up[0];
    let u_len = (ux * ux + uy * uy + uz * uz).sqrt().max(1e-6);
    let u = [ux / u_len, uy / u_len, uz / u_len];
    let v = [
        n[1] * u[2] - n[2] * u[1],
        n[2] * u[0] - n[0] * u[2],
        n[0] * u[1] - n[1] * u[0],
    ];
    let origin = [n[0] * offset, n[1] * offset, n[2] * offset];

    // 45-degree diagonal hatch basis (d = line direction, p = spacing direction).
    let inv_sqrt2 = std::f64::consts::FRAC_1_SQRT_2;
    let d = [
        (u[0] + v[0]) * inv_sqrt2,
        (u[1] + v[1]) * inv_sqrt2,
        (u[2] + v[2]) * inv_sqrt2,
    ];
    let p = [
        (u[0] - v[0]) * inv_sqrt2,
        (u[1] - v[1]) * inv_sqrt2,
        (u[2] - v[2]) * inv_sqrt2,
    ];

    // Infinite half-space indicator: parallel diagonal hatch lines with radial fade (no box border).
    const RADIUS: f64 = 16.0;
    const SPACING: f64 = 1.5;
    const SEGS: usize = 6;
    let base_a = col[3] * 0.55;
    let max_idx = (RADIUS / SPACING).floor() as i32;

    for idx in -max_idx..=max_idx {
        let k = (idx as f64) * SPACING;
        let rem = RADIUS * RADIUS - k * k;
        if rem <= 1e-4 {
            continue;
        }
        let half_chord = rem.sqrt();
        for seg in 0..SEGS {
            let t0 = -half_chord + (2.0 * half_chord) * (seg as f64 / SEGS as f64);
            let t1 = -half_chord + (2.0 * half_chord) * ((seg + 1) as f64 / SEGS as f64);
            let a0 = base_a * radial_fade(k, t0, RADIUS);
            let a1 = base_a * radial_fade(k, t1, RADIUS);
            if a0 <= 0.002 && a1 <= 0.002 {
                continue;
            }
            let pt0 = [
                origin[0] + p[0] * k + d[0] * t0,
                origin[1] + p[1] * k + d[1] * t0,
                origin[2] + p[2] * k + d[2] * t0,
            ];
            let pt1 = [
                origin[0] + p[0] * k + d[0] * t1,
                origin[1] + p[1] * k + d[1] * t1,
                origin[2] + p[2] * k + d[2] * t1,
            ];
            push_line_gradient(
                out,
                cam,
                pt0,
                pt1,
                [col[0], col[1], col[2], a0],
                [col[0], col[1], col[2], a1],
            );
        }
    }

    // Outward normal indicator arrow at plane center.
    let tip = [
        origin[0] + n[0] * 1.4,
        origin[1] + n[1] * 1.4,
        origin[2] + n[2] * 1.4,
    ];
    push_line(out, cam, origin, tip, [col[0], col[1], col[2], 0.90]);
    for side in [-1.0_f64, 1.0_f64] {
        let barb = [
            origin[0] + n[0] * 1.05 + u[0] * (0.22 * side),
            origin[1] + n[1] * 1.05 + u[1] * (0.22 * side),
            origin[2] + n[2] * 1.05 + u[2] * (0.22 * side),
        ];
        push_line(out, cam, tip, barb, [col[0], col[1], col[2], 0.90]);
    }
}

fn push_semicircle_wireframe(
    out: &mut Vec<LineVertex>,
    cam: &CameraSnapshot,
    center: [f64; 3],
    u: [f64; 3],
    pole: [f64; 3],
    radius: f64,
    col: [f32; 4],
) {
    const SEGS: usize = 12;
    for i in 0..SEGS {
        let a0 = (i as f64 / SEGS as f64) * std::f64::consts::PI;
        let a1 = ((i + 1) as f64 / SEGS as f64) * std::f64::consts::PI;
        let p0 = [
            center[0] + radius * (a0.cos() * u[0] + a0.sin() * pole[0]),
            center[1] + radius * (a0.cos() * u[1] + a0.sin() * pole[1]),
            center[2] + radius * (a0.cos() * u[2] + a0.sin() * pole[2]),
        ];
        let p1 = [
            center[0] + radius * (a1.cos() * u[0] + a1.sin() * pole[0]),
            center[1] + radius * (a1.cos() * u[1] + a1.sin() * pole[1]),
            center[2] + radius * (a1.cos() * u[2] + a1.sin() * pole[2]),
        ];
        push_line(out, cam, p0, p1, col);
    }
}

fn push_entity_crosshairs(
    out: &mut Vec<LineVertex>,
    cam: &CameraSnapshot,
    entities: &[(String, [f64; 3])],
) {
    let col = [0.46, 0.92, 0.72, 0.92];
    let body_col = [0.46, 0.92, 0.72, 0.42];
    let drop_col = [0.46, 0.92, 0.72, 0.24];
    let s = 0.35;
    let body_r = 0.32;
    let half_h = 0.55;
    for (_, target_pose) in entities {
        let [tx, ty, tz] = *target_pose;
        // Center crosshair
        push_line(out, cam, [tx - s, ty, tz], [tx + s, ty, tz], col);
        push_line(out, cam, [tx, ty - s, tz], [tx, ty + s, tz], col);
        push_line(out, cam, [tx, ty, tz - s], [tx, ty, tz + s], col);
        // 3D entity body silhouette (vertical cylinder rings + 4 ribs)
        let top_c = [tx, ty + half_h, tz];
        let bot_c = [tx, (ty - half_h).max(0.02), tz];
        push_ring_wireframe(out, cam, top_c, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], body_r, body_col);
        push_ring_wireframe(out, cam, bot_c, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], body_r, body_col);
        for &(dx, dz) in &[(body_r, 0.0), (-body_r, 0.0), (0.0, body_r), (0.0, -body_r)] {
            push_line(out, cam, [tx + dx, bot_c[1], tz + dz], [tx + dx, top_c[1], tz + dz], body_col);
        }
        // Ground drop line + footprint ring at y = 0
        push_line(out, cam, [tx, 0.0, tz], [tx, ty, tz], drop_col);
        push_ring_wireframe(out, cam, [tx, 0.0, tz], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], body_r * 1.15, drop_col);
    }
}

fn push_box_wireframe(
    out: &mut Vec<LineVertex>,
    cam: &CameraSnapshot,
    min: [f64; 3],
    max: [f64; 3],
    col: [f32; 4],
) {
    let [x0, y0, z0] = min;
    let [x1, y1, z1] = max;
    let edges = [
        ([x0, y0, z0], [x1, y0, z0]),
        ([x1, y0, z0], [x1, y0, z1]),
        ([x1, y0, z1], [x0, y0, z1]),
        ([x0, y0, z1], [x0, y0, z0]),
        ([x0, y1, z0], [x1, y1, z0]),
        ([x1, y1, z0], [x1, y1, z1]),
        ([x1, y1, z1], [x0, y1, z1]),
        ([x0, y1, z1], [x0, y1, z0]),
        ([x0, y0, z0], [x0, y1, z0]),
        ([x1, y0, z0], [x1, y1, z0]),
        ([x1, y0, z1], [x1, y1, z1]),
        ([x0, y0, z1], [x0, y1, z1]),
    ];
    for (a, b) in edges {
        push_line(out, cam, a, b, col);
    }
}

fn push_ring_wireframe(
    out: &mut Vec<LineVertex>,
    cam: &CameraSnapshot,
    center: [f64; 3],
    u: [f64; 3],
    v: [f64; 3],
    radius: f64,
    col: [f32; 4],
) {
    const SEGS: usize = 20;
    for i in 0..SEGS {
        let a0 = (i as f64 / SEGS as f64) * std::f64::consts::TAU;
        let a1 = ((i + 1) as f64 / SEGS as f64) * std::f64::consts::TAU;
        let p0 = [
            center[0] + radius * (a0.cos() * u[0] + a0.sin() * v[0]),
            center[1] + radius * (a0.cos() * u[1] + a0.sin() * v[1]),
            center[2] + radius * (a0.cos() * u[2] + a0.sin() * v[2]),
        ];
        let p1 = [
            center[0] + radius * (a1.cos() * u[0] + a1.sin() * v[0]),
            center[1] + radius * (a1.cos() * u[1] + a1.sin() * v[1]),
            center[2] + radius * (a1.cos() * u[2] + a1.sin() * v[2]),
        ];
        push_line(out, cam, p0, p1, col);
    }
}
