// Gather instances in stable draw order. Billboards retain the original Export ABI.
struct MeshInstance {
    pos_radius: vec4<f32>,
    color_rgba: vec4<f32>,
    material_meta: vec4<f32>,
    params: vec4<f32>,
    shape_extent: vec4<f32>,
}

@group(0) @binding(1) var<storage, read_write> meshes: array<MeshInstance>;
@group(0) @binding(2) var<storage, read> source: array<MeshInstance>;
@group(0) @binding(3) var<storage, read> draw_order: array<u32>;

@compute @workgroup_size(64)
fn prepare_mesh_basis(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if (i >= draw_order[0]) {
        return;
    }
    var instance = source[draw_order[i + 1u]];
    if (i < u32(u_camera.cam_up.w)) {
        let basis = instance_basis(instance.pos_radius, instance.material_meta, instance.shape_extent);
        // Reuse mesh vertex attributes after consuming the flight tangent.
        instance.params = vec4<f32>(basis[0], basis[2].x);
        instance.shape_extent = vec4<f32>(basis[1], basis[2].y);
        instance.material_meta.w = basis[2].z;
    }
    meshes[i] = instance;
}
