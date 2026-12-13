//! Hardware-accelerated Direct2D 3D viewport component for NSH on Windows.
//!
//! Because `nsh-platform-windows` v0.9.0 does not yet implement `MountItem::GpuView`,
//! [`KisekiStage`] projects the live `kiseki-render` `ExportBatch` (evaluated with
//! Corollary 1.4 SDF `t_wall` barrier clamping), 3D world grid, SDF voxel wall, and
//! `player_0` crosshair directly into `nsh_core`'s hardware Direct2D `Canvas` in native Rust.

use std::f32::consts::TAU;

use kiseki_core::AnalyticSolid;
use kiseki_render::CameraSnapshot;
use nsh_core::prelude::*;

use crate::session::SharedSession;
use crate::shared_session;

/// Props of [`KisekiStage`].
#[derive(Debug, Clone, PartialEq, Props)]
pub struct KisekiStageProps {
    /// Monotonic frame counter triggering a fresh deterministic 3D projection pass.
    pub tick: Prop<u32>,
}

/// Live 3D analytical danmaku viewport component backed by `kiseki-core` + `kiseki-render`.
#[component]
pub fn KisekiStage(props: KisekiStageProps) -> impl IntoElement {
    let viewport_size = signal((960.0_f32, 720.0_f32));
    let tick = props.tick;

    view()
        .flex_1()
        .on_layout(move |bounds: &Bounds<Points>| {
            let w = bounds.size.width.0.max(64.0);
            let h = bounds.size.height.0.max(64.0);
            let (prev_w, prev_h) = viewport_size.get_untracked();
            if (w - prev_w).abs() > 1.0 || (h - prev_h).abs() > 1.0 {
                viewport_size.set((w, h));
            }
        })
        .child(
            canvas(move || {
                let _frame = tick.get();
                let (w, h) = viewport_size.get();
                paint_kiseki_stage(&shared_session(), w, h)
            })
            .flex_1(),
        )
}

#[derive(Clone, Copy)]
struct Projected {
    sx: f32,
    sy: f32,
    depth: f32,
    scale: f32,
}

fn project_rel(cam: &CameraSnapshot, rel: [f64; 3], w: f32, h: f32) -> Option<Projected> {
    let depth = rel[0] * cam.forward.x + rel[1] * cam.forward.y + rel[2] * cam.forward.z;
    if depth <= cam.near {
        return None;
    }
    let rx = rel[0] * cam.right.x + rel[1] * cam.right.y + rel[2] * cam.right.z;
    let ry = rel[0] * cam.up.x + rel[1] * cam.up.y + rel[2] * cam.up.z;

    let fy = 1.0 / (cam.fov_y_rad * 0.5).tan().max(0.01);
    let fx = fy / cam.aspect.max(0.1);

    let ndc_x = (rx * fx) / depth;
    let ndc_y = (ry * fy) / depth;
    if ndc_x.abs() > 1.35 || ndc_y.abs() > 1.35 {
        return None;
    }

    let sx = (ndc_x as f32 * 0.5 + 0.5) * w;
    let sy = (0.5 - ndc_y as f32 * 0.5) * h;
    let scale = (fy as f32 * h * 0.5) / depth as f32;
    Some(Projected {
        sx,
        sy,
        depth: depth as f32,
        scale,
    })
}

fn project_world(cam: &CameraSnapshot, pos: [f64; 3], w: f32, h: f32) -> Option<Projected> {
    project_rel(
        cam,
        [
            pos[0] - cam.position.x,
            pos[1] - cam.position.y,
            pos[2] - cam.position.z,
        ],
        w,
        h,
    )
}

fn rgba_color(r: f32, g: f32, b: f32, a: f32) -> Rgba {
    Rgba {
        r: r.clamp(0.0, 1.0),
        g: g.clamp(0.0, 1.0),
        b: b.clamp(0.0, 1.0),
        a: a.clamp(0.0, 1.0),
    }
}

fn paint_kiseki_stage(session: &SharedSession, w: f32, h: f32) -> Painter {
    let mut p = Painter::new()
        .fill_color(rgba_color(0.035, 0.039, 0.047, 1.0))
        .fill_rect(px(0.0), px(0.0), px(w), px(h));

    let aspect = (w as f64 / h.max(1.0) as f64).max(0.1);
    let (
        cam,
        sim_time,
        batch,
        show_grid,
        show_target,
        entities,
        show_terrain,
        blocks,
        solids,
        emitter_origin,
    ) = {
        let Ok(mut guard) = session.lock() else {
            return p;
        };
        let cam = guard.camera(aspect);
        let batch = guard.extract_batch(&cam);
        (
            cam,
            guard.sim_time as f32,
            batch,
            guard.show_grid,
            guard.show_target,
            guard.evaluated_entities(),
            guard.show_terrain,
            guard.current_terrain_blocks(),
            guard.current_solids(),
            guard.emitter_origin(),
        )
    };

    // 1. Architectural 3D ground grid (y = 0)
    if show_grid {
        p = p.stroke_color(rgba_color(0.65, 0.72, 0.85, 0.09)).begin_path();
        for i in -8..=8 {
            let f = i as f64;
            if let (Some(a), Some(b)) = (
                project_world(&cam, [f, 0.0, -8.0], w, h),
                project_world(&cam, [f, 0.0, 8.0], w, h),
            ) {
                p = p.move_to(px(a.sx), px(a.sy)).line_to(px(b.sx), px(b.sy));
            }
            if let (Some(a), Some(b)) = (
                project_world(&cam, [-8.0, 0.0, f], w, h),
                project_world(&cam, [8.0, 0.0, f], w, h),
            ) {
                p = p.move_to(px(a.sx), px(a.sy)).line_to(px(b.sx), px(b.sy));
            }
        }
        p = p.stroke();
    }

    // 2. Active spell emitter origin core glow
    if let Some(o) = project_world(&cam, emitter_origin, w, h) {
        p = p
            .fill_color(rgba_color(0.66, 0.78, 0.98, 0.22))
            .begin_path()
            .arc(px(o.sx), px(o.sy), px(14.0), radians(0.0), radians(TAU))
            .fill()
            .fill_color(rgba_color(0.92, 0.96, 1.0, 0.85))
            .begin_path()
            .arc(px(o.sx), px(o.sy), px(3.5), radians(0.0), radians(TAU))
            .fill();
    }

    // 3. Universal SDF Colliders (Analytic Solids + optional Voxel Terrain)
    if show_terrain {
        // 3a. Analytic solids (Box, Sphere, Capsule, Plane)
        if !solids.is_empty() {
            p = p.stroke_color(rgba_color(0.45, 0.85, 0.98, 0.58)).begin_path();
            for (_, solid) in &solids {
                match *solid {
                    AnalyticSolid::Box { min, max } => {
                        p = stroke_box_wireframe(
                            p,
                            &cam,
                            [min.x, min.y, min.z],
                            [max.x, max.y, max.z],
                            w,
                            h,
                        );
                    }
                    AnalyticSolid::Sphere { center, radius } => {
                        p = stroke_sphere_wireframe(
                            p,
                            &cam,
                            [center.x, center.y, center.z],
                            radius,
                            w,
                            h,
                        );
                    }
                    AnalyticSolid::Capsule { a, b, radius } => {
                        p = stroke_capsule_wireframe(
                            p,
                            &cam,
                            [a.x, a.y, a.z],
                            [b.x, b.y, b.z],
                            radius,
                            w,
                            h,
                        );
                    }
                    AnalyticSolid::Plane { .. } => {}
                }
            }
            p = p.stroke();
        }

        // 3b. Optional voxel terrain cubes
        if !blocks.is_empty() {
            p = p.stroke_color(rgba_color(0.66, 0.78, 0.98, 0.48)).begin_path();
            for &[vx, vy, vz] in &blocks {
                let x0 = vx as f64;
                let y0 = vy as f64;
                let z0 = vz as f64;
                p = stroke_box_wireframe(p, &cam, [x0, y0, z0], [x0 + 1.0, y0 + 1.0, z0 + 1.0], w, h);
            }
            p = p.stroke();
        }
    }

    // 4. Programmable World Entities (`player_0`, etc.) 3D crosshair gizmos
    if show_target {
        for (_, target_pose) in &entities {
            if let Some(tp) = project_world(&cam, *target_pose, w, h) {
                if let Some(gp) = project_world(&cam, [target_pose[0], 0.0, target_pose[2]], w, h) {
                    p = p
                        .stroke_color(rgba_color(0.66, 0.78, 0.98, 0.28))
                        .begin_path()
                        .move_to(px(gp.sx), px(gp.sy))
                        .line_to(px(tp.sx), px(tp.sy))
                        .stroke();
                }
                p = p
                    .stroke_color(rgba_color(0.66, 0.78, 0.98, 0.92))
                    .begin_path()
                    .arc(px(tp.sx), px(tp.sy), px(9.0), radians(0.0), radians(TAU))
                    .move_to(px(tp.sx - 14.0), px(tp.sy))
                    .line_to(px(tp.sx - 5.0), px(tp.sy))
                    .move_to(px(tp.sx + 5.0), px(tp.sy))
                    .line_to(px(tp.sx + 14.0), px(tp.sy))
                    .move_to(px(tp.sx), px(tp.sy - 14.0))
                    .line_to(px(tp.sx), px(tp.sy - 5.0))
                    .move_to(px(tp.sx), px(tp.sy + 5.0))
                    .line_to(px(tp.sx), px(tp.sy + 14.0))
                    .stroke();
            }
        }
    }

    // 5. Real `kiseki-render` ExportBatch 3D danmaku billboards (depth-sorted back-to-front)
    let mut sprites: Vec<StageSprite> = Vec::with_capacity(batch.instances.len().min(4096));
    for inst in batch.instances.iter().take(4096) {
        let rel = [
            inst.pos_radius[0] as f64,
            inst.pos_radius[1] as f64,
            inst.pos_radius[2] as f64,
        ];
        if let Some(pr) = project_rel(&cam, rel, w, h) {
            let world_r = inst.pos_radius[3].max(0.14);
            let px_r = (world_r * pr.scale).clamp(2.0, 26.0);
            let atlas_id = (inst.material_meta[2] + 0.5).max(0.0) as u32;
            let fade = (1.0 - inst.material_meta[1]).clamp(0.0, 1.0);
            sprites.push(StageSprite {
                depth: pr.depth,
                sx: pr.sx,
                sy: pr.sy,
                r: px_r,
                color: inst.color_rgba,
                atlas_id,
                fade,
            });
        }
    }
    sprites.sort_by(|a, b| b.depth.total_cmp(&a.depth));

    for sp in &sprites {
        let (sx, sy, r, c) = (sp.sx, sp.sy, sp.r, sp.color);
        let a = c[3] * sp.fade;
        if a <= 0.004 {
            continue;
        }
        match sp.atlas_id {
            2 => {
                // Spinning 5-point star bullet (matches `billboard.wgsl` atlas 2)
                let rot = sim_time * 2.4;
                p = p
                    .fill_color(rgba_color(c[0], c[1], c[2], a * 0.22))
                    .begin_path()
                    .arc(px(sx), px(sy), px(r * 2.0), radians(0.0), radians(TAU))
                    .fill();
                p = fill_star_poly(
                    p,
                    [sx, sy],
                    [r * 1.45, r * 0.62],
                    5,
                    rot,
                    rgba_color(c[0], c[1], c[2], a * 0.95),
                );
                p = fill_star_poly(
                    p,
                    [sx, sy],
                    [r * 0.72, r * 0.30],
                    5,
                    rot,
                    rgba_color(1.0, 1.0, 1.0, a * 0.85),
                );
            }
            3 => {
                // Spinning diamond / ofuda crystal (matches `billboard.wgsl` atlas 3)
                let rot = sim_time * 1.1;
                p = p
                    .fill_color(rgba_color(c[0], c[1], c[2], a * 0.22))
                    .begin_path()
                    .arc(px(sx), px(sy), px(r * 1.85), radians(0.0), radians(TAU))
                    .fill();
                p = fill_diamond_poly(p, [sx, sy], [r * 0.95, r * 1.55], rot, rgba_color(c[0], c[1], c[2], a * 0.95));
                p = fill_diamond_poly(p, [sx, sy], [r * 0.42, r * 0.78], rot, rgba_color(1.0, 1.0, 1.0, a * 0.82));
            }
            4 => {
                // Energy ring / hollow halo (matches `billboard.wgsl` atlas 4)
                p = p
                    .stroke_color(rgba_color(c[0], c[1], c[2], a * 0.34))
                    .line_width(px((r * 0.65).max(2.0)))
                    .begin_path()
                    .arc(px(sx), px(sy), px(r * 1.15), radians(0.0), radians(TAU))
                    .stroke()
                    .stroke_color(rgba_color(1.0, 1.0, 1.0, a * 0.85))
                    .line_width(px((r * 0.24).max(1.0)))
                    .begin_path()
                    .arc(px(sx), px(sy), px(r * 1.15), radians(0.0), radians(TAU))
                    .stroke()
                    .line_width(px(1.0));
            }
            5 => {
                // Spinning 4-point sparkle (matches `billboard.wgsl` atlas 5)
                let rot = sim_time * 1.8;
                p = p
                    .fill_color(rgba_color(c[0], c[1], c[2], a * 0.24))
                    .begin_path()
                    .arc(px(sx), px(sy), px(r * 1.9), radians(0.0), radians(TAU))
                    .fill();
                p = fill_star_poly(
                    p,
                    [sx, sy],
                    [r * 1.55, r * 0.38],
                    4,
                    rot,
                    rgba_color(c[0], c[1], c[2], a * 0.95),
                );
                p = fill_star_poly(
                    p,
                    [sx, sy],
                    [r * 0.80, r * 0.20],
                    4,
                    rot,
                    rgba_color(1.0, 1.0, 1.0, a * 0.88),
                );
            }
            _ => {
                // Soft emissive halo
                p = p
                    .fill_color(rgba_color(c[0], c[1], c[2], a * 0.24))
                    .begin_path()
                    .arc(px(sx), px(sy), px(r * 2.15), radians(0.0), radians(TAU))
                    .fill();
                // Saturated orb core
                p = p
                    .fill_color(rgba_color(c[0], c[1], c[2], a * 0.94))
                    .begin_path()
                    .arc(px(sx), px(sy), px(r), radians(0.0), radians(TAU))
                    .fill();
                // White-hot center
                p = p
                    .fill_color(rgba_color(1.0, 1.0, 1.0, a * 0.78))
                    .begin_path()
                    .arc(px(sx), px(sy), px((r * 0.42).max(1.0)), radians(0.0), radians(TAU))
                    .fill();
            }
        }
    }

    p
}

#[derive(Clone, Copy)]
struct StageSprite {
    depth: f32,
    sx: f32,
    sy: f32,
    r: f32,
    color: [f32; 4],
    atlas_id: u32,
    fade: f32,
}

fn fill_star_poly(
    mut p: Painter,
    center: [f32; 2],
    radii: [f32; 2],
    points: usize,
    rot: f32,
    color: Rgba,
) -> Painter {
    let [cx, cy] = center;
    let [outer_r, inner_r] = radii;
    let verts = points * 2;
    p = p.fill_color(color).begin_path();
    for i in 0..verts {
        let angle = rot + (i as f32 / verts as f32) * TAU - std::f32::consts::FRAC_PI_2;
        let rad = if i % 2 == 0 { outer_r } else { inner_r };
        let x = cx + angle.cos() * rad;
        let y = cy + angle.sin() * rad;
        if i == 0 {
            p = p.move_to(px(x), px(y));
        } else {
            p = p.line_to(px(x), px(y));
        }
    }
    p.close_path().fill()
}

fn fill_diamond_poly(
    mut p: Painter,
    center: [f32; 2],
    radii: [f32; 2],
    rot: f32,
    color: Rgba,
) -> Painter {
    let [cx, cy] = center;
    let [rx, ry] = radii;
    let (sin_r, cos_r) = rot.sin_cos();
    let local = [(0.0, -ry), (rx, 0.0), (0.0, ry), (-rx, 0.0)];
    p = p.fill_color(color).begin_path();
    for (idx, &(lx, ly)) in local.iter().enumerate() {
        let x = cx + lx * cos_r - ly * sin_r;
        let y = cy + lx * sin_r + ly * cos_r;
        if idx == 0 {
            p = p.move_to(px(x), px(y));
        } else {
            p = p.line_to(px(x), px(y));
        }
    }
    p.close_path().fill()
}

fn stroke_segment(
    mut p: Painter,
    cam: &CameraSnapshot,
    a3: [f64; 3],
    b3: [f64; 3],
    w: f32,
    h: f32,
) -> Painter {
    if let (Some(a), Some(b)) = (project_world(cam, a3, w, h), project_world(cam, b3, w, h)) {
        p = p.move_to(px(a.sx), px(a.sy)).line_to(px(b.sx), px(b.sy));
    }
    p
}

fn stroke_box_wireframe(
    mut p: Painter,
    cam: &CameraSnapshot,
    min: [f64; 3],
    max: [f64; 3],
    w: f32,
    h: f32,
) -> Painter {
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
    for (a3, b3) in edges {
        p = stroke_segment(p, cam, a3, b3, w, h);
    }
    p
}

fn stroke_ring(
    mut p: Painter,
    cam: &CameraSnapshot,
    center: [f64; 3],
    u: [f64; 3],
    v: [f64; 3],
    radius: f64,
    size: [f32; 2],
) -> Painter {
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
        p = stroke_segment(p, cam, p0, p1, size[0], size[1]);
    }
    p
}

fn stroke_sphere_wireframe(
    mut p: Painter,
    cam: &CameraSnapshot,
    c: [f64; 3],
    r: f64,
    w: f32,
    h: f32,
) -> Painter {
    p = stroke_ring(p, cam, c, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], r, [w, h]);
    p = stroke_ring(p, cam, c, [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], r, [w, h]);
    p = stroke_ring(p, cam, c, [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], r, [w, h]);
    p
}

fn stroke_capsule_wireframe(
    mut p: Painter,
    cam: &CameraSnapshot,
    a: [f64; 3],
    b: [f64; 3],
    r: f64,
    w: f32,
    h: f32,
) -> Painter {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let dz = b[2] - a[2];
    let len = (dx * dx + dy * dy + dz * dz).sqrt();
    if len <= 1e-6 {
        return stroke_sphere_wireframe(p, cam, a, r, w, h);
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
    p = stroke_ring(p, cam, a, u, v, r, [w, h]);
    p = stroke_ring(p, cam, b, u, v, r, [w, h]);
    for dir in [u, [-u[0], -u[1], -u[2]], v, [-v[0], -v[1], -v[2]]] {
        let p0 = [a[0] + r * dir[0], a[1] + r * dir[1], a[2] + r * dir[2]];
        let p1 = [b[0] + r * dir[0], b[1] + r * dir[1], b[2] + r * dir[2]];
        p = stroke_segment(p, cam, p0, p1, w, h);
    }
    p
}
