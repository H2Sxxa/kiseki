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
    out.push(LineVertex { pos: pa, color });
    out.push(LineVertex { pos: pb, color });
}

fn push_ground_grid(out: &mut Vec<LineVertex>, cam: &CameraSnapshot) {
    for i in -8..=8 {
        let f = i as f64;
        let col = if i == 0 {
            [0.65, 0.72, 0.84, 0.22]
        } else {
            [0.55, 0.62, 0.74, 0.08]
        };
        push_line(out, cam, [f, 0.0, -8.0], [f, 0.0, 8.0], col);
        push_line(out, cam, [-8.0, 0.0, f], [8.0, 0.0, f], col);
    }
}

fn push_emitter_gizmo(out: &mut Vec<LineVertex>, cam: &CameraSnapshot, origin: [f64; 3]) {
    let [ox, oy, oz] = origin;
    let col = [0.76, 0.88, 1.0, 0.72];
    let s = 0.28;
    push_line(out, cam, [ox - s, oy, oz], [ox + s, oy, oz], col);
    push_line(out, cam, [ox, oy - s, oz], [ox, oy + s, oz], col);
    push_line(out, cam, [ox, oy, oz - s], [ox, oy, oz + s], col);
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
            AnalyticSolid::Plane { .. } => {}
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

fn push_entity_crosshairs(
    out: &mut Vec<LineVertex>,
    cam: &CameraSnapshot,
    entities: &[(String, [f64; 3])],
) {
    let col = [0.66, 0.78, 0.98, 0.92];
    let drop_col = [0.66, 0.78, 0.98, 0.28];
    let s = 0.55;
    for (_, target_pose) in entities {
        let [tx, ty, tz] = *target_pose;
        push_line(out, cam, [tx - s, ty, tz], [tx + s, ty, tz], col);
        push_line(out, cam, [tx, ty - s, tz], [tx, ty + s, tz], col);
        push_line(out, cam, [tx, ty, tz - s], [tx, ty, tz + s], col);
        push_line(out, cam, [tx, 0.0, tz], [tx, ty, tz], drop_col);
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
