struct Settings {
    matrix: mat4x4<f32>,
    // XYZ axis flags and operation (0 = smooth, 1 = transform).
    flags: vec4<u32>,
}
@group(0) @binding(0) var<storage, read> src: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read_write> dst: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> offsets: array<u32>;
@group(0) @binding(3) var<storage, read> neighbors: array<u32>;
@group(0) @binding(4) var<uniform> settings: Settings;

@compute @workgroup_size(128)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if (i >= arrayLength(&src)) {return;}
    let v = src[i];
    var p = v.xyz;
    if (settings.flags.w != 0u) {
        let q = settings.matrix * vec4<f32>(p, 1.0);
        p = mix(p, q.xyz, v.w);
    } else if (v.w != 0.0) {
        var delta = vec3<f32>(0.0);
        for (var j = offsets[i]; j < offsets[i+1u]; j += 1u) {
            delta += src[neighbors[j]].xyz - p;
        }
        p = select(p, p + delta * v.w, settings.flags.xyz != vec3<u32>(0u));
    }
    dst[i] = vec4<f32>(p, v.w);
}
