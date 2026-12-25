//! Procedural 3D bullet meshes for DanmakuCore-style instanced 3D rendering.
//!
//! All meshes are generated once at GPU initialization into a single combined vertex/index buffer.
//! Directional meshes point nose-first along `+Z` (with `+Y` up and `+X` right).

use bytemuck::{Pod, Zeroable};

/// Default WGSL source for the dual-shell 3D instanced bullet renderer.
pub const DEFAULT_MESH3D_WGSL: &str = include_str!("../shaders/mesh3d.wgsl");

/// Single 3D mesh vertex (`position` + unit `normal`).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct MeshVertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
}

/// Index range of one procedural mesh inside the combined [`MeshLibrary`] buffer.
#[derive(Clone, Copy, Debug)]
pub struct MeshRange {
    pub first_index: u32,
    pub index_count: u32,
}

/// Catalog of procedural 3D bullet meshes mapped by `atlas_id`.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum BulletMeshKind {
    Sphere = 0,
    Star5 = 1,
    Diamond = 2,
    Rice = 3,
    Amulet = 4,
    Butterfly = 5,
    Heart = 6,
    Crescent = 7,
    Torus = 8,
    Capsule = 9,
}

impl BulletMeshKind {
    pub const COUNT: usize = 10;

    /// Maps an `atlas_id` to its procedural 3D mesh (point bullets & rings; capsules route separately).
    pub const fn from_atlas(atlas_id: u32) -> Option<Self> {
        match atlas_id {
            0 | 1 => Some(Self::Sphere),
            2 => Some(Self::Star5),
            3 | 5 => Some(Self::Diamond),
            4 => Some(Self::Torus),
            9 => Some(Self::Rice),
            10 => Some(Self::Amulet),
            11 => Some(Self::Butterfly),
            12 => Some(Self::Heart),
            13 => Some(Self::Crescent),
            _ => None,
        }
    }

    pub const fn all() -> [Self; Self::COUNT] {
        [
            Self::Sphere,
            Self::Star5,
            Self::Diamond,
            Self::Rice,
            Self::Amulet,
            Self::Butterfly,
            Self::Heart,
            Self::Crescent,
            Self::Torus,
            Self::Capsule,
        ]
    }
}

/// Combined CPU geometry uploaded once into a static GPU vertex + index buffer.
pub struct MeshLibraryData {
    pub vertices: Vec<MeshVertex>,
    pub indices: Vec<u32>,
    pub ranges: [MeshRange; BulletMeshKind::COUNT],
}

/// Generates all 8 DanmakuCore-style procedural 3D bullet meshes.
pub fn build_mesh_library() -> MeshLibraryData {
    let mut vertices = Vec::with_capacity(1024);
    let mut indices = Vec::with_capacity(2048);
    let mut ranges = [MeshRange {
        first_index: 0,
        index_count: 0,
    }; BulletMeshKind::COUNT];

    ranges[BulletMeshKind::Sphere as usize] = record_mesh(&mut indices, |idx| {
        push_uv_sphere(&mut vertices, idx, 24, 16);
    });
    ranges[BulletMeshKind::Star5 as usize] = record_mesh(&mut indices, |idx| {
        push_star5_3d(&mut vertices, idx);
    });
    ranges[BulletMeshKind::Diamond as usize] = record_mesh(&mut indices, |idx| {
        push_bipyramid(&mut vertices, idx, 4, 0.72, 1.35, 1.35);
    });
    ranges[BulletMeshKind::Rice as usize] = record_mesh(&mut indices, |idx| {
        push_smooth_spindle(&mut vertices, idx, 14, 8, 0.46, 1.48, 1.05);
    });
    ranges[BulletMeshKind::Amulet as usize] = record_mesh(&mut indices, |idx| {
        push_box(&mut vertices, idx, 0.56, 0.08, 0.96);
    });
    ranges[BulletMeshKind::Butterfly as usize] = record_mesh(&mut indices, |idx| {
        push_butterfly_3d(&mut vertices, idx);
    });
    ranges[BulletMeshKind::Heart as usize] = record_mesh(&mut indices, |idx| {
        push_heart_3d(&mut vertices, idx);
    });
    ranges[BulletMeshKind::Crescent as usize] = record_mesh(&mut indices, |idx| {
        push_crescent_3d(&mut vertices, idx);
    });
    ranges[BulletMeshKind::Torus as usize] = record_mesh(&mut indices, |idx| {
        push_torus_3d(&mut vertices, idx, 32, 12, 1.0, 0.055);
    });
    ranges[BulletMeshKind::Capsule as usize] = record_mesh(&mut indices, |idx| {
        push_capsule_3d(&mut vertices, idx, 14, 4, 8);
    });

    MeshLibraryData {
        vertices,
        indices,
        ranges,
    }
}

fn record_mesh<F: FnOnce(&mut Vec<u32>)>(indices: &mut Vec<u32>, build: F) -> MeshRange {
    let first_index = indices.len() as u32;
    build(indices);
    let index_count = (indices.len() as u32) - first_index;
    MeshRange {
        first_index,
        index_count,
    }
}

fn normalize3(v: [f32; 3]) -> [f32; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len > 1e-6 {
        [v[0] / len, v[1] / len, v[2] / len]
    } else {
        [0.0, 1.0, 0.0]
    }
}

fn push_flat_tri(verts: &mut Vec<MeshVertex>, indices: &mut Vec<u32>, a: [f32; 3], b: [f32; 3], c: [f32; 3]) {
    let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let ac = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    let n = normalize3([
        ab[1] * ac[2] - ab[2] * ac[1],
        ab[2] * ac[0] - ab[0] * ac[2],
        ab[0] * ac[1] - ab[1] * ac[0],
    ]);
    let base = verts.len() as u32;
    verts.push(MeshVertex { pos: a, normal: n });
    verts.push(MeshVertex { pos: b, normal: n });
    verts.push(MeshVertex { pos: c, normal: n });
    indices.extend_from_slice(&[base, base + 1, base + 2]);
}

fn push_flat_quad(
    verts: &mut Vec<MeshVertex>,
    indices: &mut Vec<u32>,
    a: [f32; 3],
    b: [f32; 3],
    c: [f32; 3],
    d: [f32; 3],
) {
    push_flat_tri(verts, indices, a, b, c);
    push_flat_tri(verts, indices, a, c, d);
}

fn push_uv_sphere(verts: &mut Vec<MeshVertex>, indices: &mut Vec<u32>, slices: u32, stacks: u32) {
    let base = verts.len() as u32;
    for st in 0..=stacks {
        let v = st as f32 / stacks as f32;
        let phi = std::f32::consts::PI * v;
        let (sp, cp) = phi.sin_cos();
        for sl in 0..=slices {
            let u = sl as f32 / slices as f32;
            let theta = std::f32::consts::TAU * u;
            let (st_a, ct_a) = theta.sin_cos();
            let p = [sp * ct_a, cp, sp * st_a];
            verts.push(MeshVertex { pos: p, normal: p });
        }
    }
    let stride = slices + 1;
    for st in 0..stacks {
        for sl in 0..slices {
            let i0 = base + st * stride + sl;
            let i1 = i0 + 1;
            let i2 = i0 + stride;
            let i3 = i2 + 1;
            indices.extend_from_slice(&[i0, i2, i1, i1, i2, i3]);
        }
    }
}

/// Smooth-shaded 3D teardrop / rice bullet (米弾) oriented along `+Z`.
fn push_smooth_spindle(
    verts: &mut Vec<MeshVertex>,
    indices: &mut Vec<u32>,
    radial_segs: u32,
    length_segs: u32,
    max_radius: f32,
    front_len: f32,
    back_len: f32,
) {
    let base = verts.len() as u32;
    let stride = radial_segs + 1;
    for l in 0..=length_segs {
        let u = l as f32 / length_segs as f32;
        let phi = std::f32::consts::PI * u;
        let z = if u < 0.5 {
            -back_len * phi.cos()
        } else {
            -front_len * phi.cos()
        };
        let r = max_radius * phi.sin() * (0.88 + 0.24 * u);
        let nz = -phi.cos();
        let nr = phi.sin();
        for s in 0..=radial_segs {
            let theta = std::f32::consts::TAU * (s as f32 / radial_segs as f32);
            let (st, ct) = theta.sin_cos();
            verts.push(MeshVertex {
                pos: [r * ct, r * st, z],
                normal: normalize3([nr * ct, nr * st, nz]),
            });
        }
    }
    for l in 0..length_segs {
        for s in 0..radial_segs {
            let i0 = base + l * stride + s;
            let i1 = i0 + 1;
            let i2 = i0 + stride;
            let i3 = i2 + 1;
            indices.extend_from_slice(&[i0, i2, i1, i1, i2, i3]);
        }
    }
}

/// Faceted 3D bipyramid oriented along `+Z` (used for Diamond crystals).
fn push_bipyramid(
    verts: &mut Vec<MeshVertex>,
    indices: &mut Vec<u32>,
    sides: u32,
    radius: f32,
    front_len: f32,
    back_len: f32,
) {
    let tip_f = [0.0, 0.0, front_len];
    let tip_b = [0.0, 0.0, -back_len];
    for i in 0..sides {
        let a0 = std::f32::consts::TAU * (i as f32) / (sides as f32);
        let a1 = std::f32::consts::TAU * ((i + 1) as f32) / (sides as f32);
        let p0 = [radius * a0.cos(), radius * a0.sin(), 0.0];
        let p1 = [radius * a1.cos(), radius * a1.sin(), 0.0];
        push_flat_tri(verts, indices, tip_f, p0, p1);
        push_flat_tri(verts, indices, tip_b, p1, p0);
    }
}

/// Faceted 3D 5-point star bipyramid (20 crisp crystal facets).
fn push_star5_3d(verts: &mut Vec<MeshVertex>, indices: &mut Vec<u32>) {
    let apex_f = [0.0, 0.0, 0.42];
    let apex_b = [0.0, 0.0, -0.42];
    let outer_r = 1.05_f32;
    let inner_r = 0.46_f32;
    let pts = 10;
    for i in 0..pts {
        let a0 = std::f32::consts::TAU * (i as f32) / (pts as f32);
        let a1 = std::f32::consts::TAU * ((i + 1) as f32) / (pts as f32);
        let r0 = if i % 2 == 0 { outer_r } else { inner_r };
        let r1 = if (i + 1) % 2 == 0 { outer_r } else { inner_r };
        let p0 = [r0 * a0.cos(), r0 * a0.sin(), 0.0];
        let p1 = [r1 * a1.cos(), r1 * a1.sin(), 0.0];
        push_flat_tri(verts, indices, apex_f, p0, p1);
        push_flat_tri(verts, indices, apex_b, p1, p0);
    }
}

/// 3D box centered at origin with half-extents `(hx, hy, hz)` (used for Ofuda/Amulet cards).
fn push_box(verts: &mut Vec<MeshVertex>, indices: &mut Vec<u32>, hx: f32, hy: f32, hz: f32) {
    let v000 = [-hx, -hy, -hz];
    let v100 = [hx, -hy, -hz];
    let v110 = [hx, hy, -hz];
    let v010 = [-hx, hy, -hz];
    let v001 = [-hx, -hy, hz];
    let v101 = [hx, -hy, hz];
    let v111 = [hx, hy, hz];
    let v011 = [-hx, hy, hz];
    push_flat_quad(verts, indices, v010, v110, v111, v011); // +Y top
    push_flat_quad(verts, indices, v001, v101, v100, v000); // -Y bottom
    push_flat_quad(verts, indices, v001, v011, v111, v101); // +Z front
    push_flat_quad(verts, indices, v100, v110, v010, v000); // -Z back
    push_flat_quad(verts, indices, v101, v111, v110, v100); // +X right
    push_flat_quad(verts, indices, v000, v010, v011, v001); // -X left
}

/// 3D angled twin-wing butterfly pointing along `+Z`.
fn push_butterfly_3d(verts: &mut Vec<MeshVertex>, indices: &mut Vec<u32>) {
    // Central sleek body
    push_bipyramid(verts, indices, 6, 0.16, 0.85, 0.75);
    // Symmetric angled 3D wings (slight dihedral lift +Y for unmistakable 3D silhouette)
    for &sign in &[-1.0_f32, 1.0_f32] {
        let root_f = [sign * 0.10, 0.0, 0.45];
        let root_m = [sign * 0.10, 0.0, -0.05];
        let root_b = [sign * 0.08, 0.0, -0.58];
        let tip_up = [sign * 1.15, 0.34, 0.58];
        let tip_mid = [sign * 0.92, 0.24, -0.08];
        let tip_lo = [sign * 0.72, 0.18, -0.68];
        // Upper wing (both faces for clean lighting from above & below)
        push_flat_tri(verts, indices, root_f, tip_up, tip_mid);
        push_flat_tri(verts, indices, root_f, tip_mid, root_m);
        push_flat_tri(verts, indices, root_f, tip_mid, tip_up);
        push_flat_tri(verts, indices, root_f, root_m, tip_mid);
        // Lower wing
        push_flat_tri(verts, indices, root_m, tip_mid, tip_lo);
        push_flat_tri(verts, indices, root_m, tip_lo, root_b);
        push_flat_tri(verts, indices, root_m, tip_lo, tip_mid);
        push_flat_tri(verts, indices, root_m, root_b, tip_lo);
    }
}

/// 3D faceted puffed heart pointing nose-first along `+Z`.
fn push_heart_3d(verts: &mut Vec<MeshVertex>, indices: &mut Vec<u32>) {
    let top = [0.0, 0.40, 0.05];
    let bot = [0.0, -0.40, 0.05];
    let steps = 16;
    let mut ring = Vec::with_capacity(steps);
    for i in 0..steps {
        let t = std::f32::consts::TAU * (i as f32) / (steps as f32);
        // Classic parametric heart mapped onto XZ plane (tip pointing along +Z)
        let hx = 16.0 * t.sin().powi(3);
        let hz = -(13.0 * t.cos() - 5.0 * (2.0 * t).cos() - 2.0 * (3.0 * t).cos() - (4.0 * t).cos());
        ring.push([hx / 15.5, 0.0, hz / 15.5]);
    }
    for i in 0..steps {
        let p0 = ring[i];
        let p1 = ring[(i + 1) % steps];
        push_flat_tri(verts, indices, top, p0, p1);
        push_flat_tri(verts, indices, bot, p1, p0);
    }
}

/// 3D curved beveled crescent moon-blade with leading edge facing `+Z`.
fn push_crescent_3d(verts: &mut Vec<MeshVertex>, indices: &mut Vec<u32>) {
    let segs = 12;
    let half_h = 0.14_f32;
    for i in 0..segs {
        let t0 = -1.15 + 2.30 * (i as f32) / (segs as f32);
        let t1 = -1.15 + 2.30 * ((i + 1) as f32) / (segs as f32);
        let w0 = (1.0 - (t0 / 1.15).powi(2)).max(0.05) * 0.42;
        let w1 = (1.0 - (t1 / 1.15).powi(2)).max(0.05) * 0.42;
        let r_out = 1.05_f32;
        let o0 = [r_out * t0.sin(), 0.0, r_out * t0.cos() - 0.35];
        let o1 = [r_out * t1.sin(), 0.0, r_out * t1.cos() - 0.35];
        let i0 = [(r_out - w0) * t0.sin(), 0.0, (r_out - w0) * t0.cos() - 0.35];
        let i1 = [(r_out - w1) * t1.sin(), 0.0, (r_out - w1) * t1.cos() - 0.35];
        let ridge0 = [
            0.5 * (o0[0] + i0[0]),
            half_h,
            0.5 * (o0[2] + i0[2]),
        ];
        let ridge1 = [
            0.5 * (o1[0] + i1[0]),
            half_h,
            0.5 * (o1[2] + i1[2]),
        ];
        let under0 = [ridge0[0], -half_h, ridge0[2]];
        let under1 = [ridge1[0], -half_h, ridge1[2]];
        // Top beveled blade
        push_flat_quad(verts, indices, o0, o1, ridge1, ridge0);
        push_flat_quad(verts, indices, ridge0, ridge1, i1, i0);
        // Bottom beveled blade
        push_flat_quad(verts, indices, o1, o0, under0, under1);
        push_flat_quad(verts, indices, under1, under0, i0, i1);
    }
}

/// Smooth 3D torus ring lying in the XY plane (normal along `+Z`) for `energy_ring` (`atlas 4`).
fn push_torus_3d(
    verts: &mut Vec<MeshVertex>,
    indices: &mut Vec<u32>,
    major_segs: u32,
    minor_segs: u32,
    major_r: f32,
    minor_r: f32,
) {
    let base = verts.len() as u32;
    let stride = minor_segs + 1;
    for i in 0..=major_segs {
        let u = std::f32::consts::TAU * (i as f32) / (major_segs as f32);
        let (su, cu) = u.sin_cos();
        for j in 0..=minor_segs {
            let v = std::f32::consts::TAU * (j as f32) / (minor_segs as f32);
            let (sv, cv) = v.sin_cos();
            let radial = major_r + minor_r * cv;
            let pos = [radial * cu, radial * su, minor_r * sv];
            let normal = [cv * cu, cv * su, sv];
            verts.push(MeshVertex { pos, normal });
        }
    }
    for i in 0..major_segs {
        for j in 0..minor_segs {
            let i0 = base + i * stride + j;
            let i1 = i0 + 1;
            let i2 = i0 + stride;
            let i3 = i2 + 1;
            indices.extend_from_slice(&[i0, i2, i1, i1, i2, i3]);
        }
    }
}

/// Parametric 3D capsule mesh oriented along `+Z` for true volumetric 3D lasers.
///
/// Encoding in `local_pos.z`:
/// - `[-2.0, -1.0)`: start hemisphere (`spine_z = -1.0`, `cap_z = local_pos.z + 1.0`)
/// - `[-1.0, +1.0]`: subdivided cylinder spine (`cap_z = 0.0`)
/// - `(+1.0, +2.0]`: end hemisphere (`spine_z = +1.0`, `cap_z = local_pos.z - 1.0`)
///
/// This lets the vertex shader stretch arbitrary laser lengths (`half_len`) independently
/// from tube radius (`tube_r`) with zero hemisphere distortion.
fn push_capsule_3d(
    verts: &mut Vec<MeshVertex>,
    indices: &mut Vec<u32>,
    radial_segs: u32,
    cap_rings: u32,
    body_rings: u32,
) {
    let base = verts.len() as u32;
    let stride = radial_segs + 1;
    let mut ring_specs: Vec<(f32, f32, f32)> = Vec::new(); // (radial_scale, z_encoded, normal_z)

    // Start hemisphere (-PI/2 .. 0)
    for r in 0..=cap_rings {
        let phi = -std::f32::consts::FRAC_PI_2
            + std::f32::consts::FRAC_PI_2 * (r as f32 / cap_rings as f32);
        let (sp, cp) = phi.sin_cos();
        ring_specs.push((cp, -1.0 + sp, sp));
    }
    // Subdivided cylinder spine (-1 .. +1, skip duplicate endpoints)
    for b in 1..body_rings {
        let z = -1.0 + 2.0 * (b as f32 / body_rings as f32);
        ring_specs.push((1.0, z, 0.0));
    }
    // End hemisphere (0 .. +PI/2)
    for r in 0..=cap_rings {
        let phi = std::f32::consts::FRAC_PI_2 * (r as f32 / cap_rings as f32);
        let (sp, cp) = phi.sin_cos();
        ring_specs.push((cp, 1.0 + sp, sp));
    }

    for &(rad, z_enc, nz) in &ring_specs {
        for s in 0..=radial_segs {
            let theta = std::f32::consts::TAU * (s as f32 / radial_segs as f32);
            let (st, ct) = theta.sin_cos();
            let pos = [rad * ct, rad * st, z_enc];
            let normal = normalize3([rad * ct, rad * st, nz]);
            verts.push(MeshVertex { pos, normal });
        }
    }

    let total_rings = ring_specs.len() as u32;
    for r in 0..(total_rings - 1) {
        for s in 0..radial_segs {
            let i0 = base + r * stride + s;
            let i1 = i0 + 1;
            let i2 = i0 + stride;
            let i3 = i2 + 1;
            indices.extend_from_slice(&[i0, i2, i1, i1, i2, i3]);
        }
    }
}
