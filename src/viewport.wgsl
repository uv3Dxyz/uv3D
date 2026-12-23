struct Uniforms {
    view_proj: mat4x4f,
    inverse: mat4x4f,
    eye: vec4f, // camera position or orthographic view direction, surface opacity
    settings: vec4f, // grid, wire, NDC units per UI point
    shading: vec4f, // MatCap layer, horizontal sign, deviation range, reference pass
    tint: vec4f,
}

struct Part {
    model: mat4x4f,
    clip_from_local: mat4x4f,
    normal: mat4x4f,
    color: vec4f,    // RGB, metallic
    settings: vec4f, // roughness, primitive (flat/smooth/curve/points), selection mode, orientation
}
@group(0) @binding(0) var<uniform> scene: Uniforms;
@group(0) @binding(1) var<storage, read> parts: array<Part>;
@group(0) @binding(2) var captures: texture_2d_array<f32>;
@group(0) @binding(3) var capture_filter: sampler;

struct Screen {
    @builtin(position) clip: vec4f,
    @location(0) ndc: vec2f,
}

@vertex
fn screen_vs(@builtin(vertex_index) index: u32) -> Screen {
    let uv = array(vec2f(-1, -1), vec2f(3, -1), vec2f(-1, 3));
    return Screen(vec4f(uv[index], 1, 1), uv[index]);
}

fn unproject(ndc: vec2f, depth: f32) -> vec3f {
    let p = scene.inverse * vec4f(ndc, depth, 1);
    return p.xyz / p.w;
}

// Orthographic projection leaves homogeneous w constant for all positions.
fn orthographic() -> bool {
    return all(vec3f(scene.view_proj[0].w, scene.view_proj[1].w, scene.view_proj[2].w) == vec3f(0.));
}

fn toward_eye(position: vec3f) -> vec3f {
    if orthographic() { return scene.eye.xyz; }
    return normalize(scene.eye.xyz - position);
}

fn grid(xy: vec2f, pixel: vec2f) -> f32 {
    let cell = abs(fract(xy + 0.5) - 0.5) / pixel;
    let fade = 1 - smoothstep(0.10, 0.44, max(pixel.x, pixel.y));
    return fade * (1 - smoothstep(0.0, 1.0, min(cell.x, cell.y)));
}

@fragment
fn background_fs(input: Screen) -> @location(0) vec4f {
    let ndc = input.ndc;
    let glow = max(0.0, 1.0 - 0.48 * dot(ndc, ndc) - ndc.y * 0.3);
    var color = vec3f(0.124, 0.134, 0.162) + vec3f(0.066, 0.072, 0.09) * glow;
    if scene.settings.x == 0. { return vec4f(color, 1); }
    let ortho = orthographic();
    let near = unproject(ndc, select(0., 0.5, ortho));
    let ray = select(normalize(unproject(ndc, 0.95) - near), -scene.eye.xyz, ortho);
    let d = -near.z / select(ray.z, 0.00001, abs(ray.z) < 0.00001);
    let xy = near.xy + d * ray.xy;
    let px = max(fwidth(xy), vec2f(0.00001));
    let minor = grid(xy * 2, px * 2);
    let major = grid(xy * 0.5, px * 0.5);
    let axes = 1 - smoothstep(vec2f(0.1), vec2f(1.25), abs(xy) / px);
    let fade = (1 - smoothstep(6.0, 35.0, abs(d))) * select(step(0.0, d), 1., ortho) * smoothstep(0.0, 0.02, abs(ray.z));
    color += (minor * 0.063 + major * 0.052) * fade;
    color = mix(color, vec3f(0.70,0.27,0.32), axes.y * fade * 0.69);
    color = mix(color, vec3f(0.28,0.61,0.44), axes.x * fade * 0.69);
    return vec4f(color, 1);
}

struct Surface {
    @builtin(position) clip: vec4f,
    @location(0) position: vec3f,
    @location(1) normal: vec3f,
    @location(2) ao: f32,
    @location(3) @interpolate(flat) color: vec4f,
    @location(4) @interpolate(flat) settings: vec3f,
    @location(5) weight: f32,
    @location(6) preview: vec4f,
    @location(7) deviation: f32,
}

@vertex
fn mesh_vs(@location(0) position: vec3f, @location(1) normal: vec3f, @location(2) ao: f32, @location(3) part_index: u32, @location(4) selection: u32, @location(5) weight: f32, @location(6) preview: vec4f) -> Surface {
    let part = parts[part_index];
    let world = part.model * vec4f(position, 1);
    let n = normalize((part.normal * vec4f(normal, 0)).xyz);
    return Surface(part.clip_from_local * vec4f(position, 1), world.xyz, n, ao, part.color, part.settings.xyz, weight, preview,bitcast<f32>(selection));
}

// Share the exact clip transform with the color pass. No lighting or
// material interpolation is needed to find the nearest X-ray surface.
@vertex
fn depth_vs(@location(0) position: vec3f, @location(3) index: u32) -> @builtin(position) vec4f {
    return parts[index].clip_from_local * vec4f(position, 1);
}

@fragment
fn depth_fs() -> @location(0) vec4f {
    return vec4f(0.);
}

fn weight_color(w: f32) -> vec3f {
    // Four intervals match the blue, cyan, green, yellow and red legend.
    let t = saturate(w) * 4.0;
    let rgb = saturate(vec3f(t - 2.0, 2.0 - abs(t - 2.0), 2.0 - t));
    return mix(vec3f(0.04, 0.07, 0.04), vec3f(1.0), rgb);
}

fn field_color(weight:f32, preview:vec4f) -> vec3f {
    return select(weight_color(weight),preview.rgb,preview.a > 0.5);
}

@fragment
fn solid_fs(input: Surface) -> @location(0) vec4f {
    let face = normalize(cross(dpdy(input.position), dpdx(input.position)));
    let n = select(face, normalize(input.normal), input.settings.y > 0.5);
    let v = toward_eye(input.position);
    let l = normalize(vec3f(-0.55,-0.60,0.86));
    let fill = normalize(vec3f(0.85,0.35,0.45));
    let roughness = input.settings.x;
    let metal = input.color.a;
    let diffuse = max(dot(n,l), 0.0);
    let bounce = max(dot(n,fill), 0.0);
    let rim = pow(1.0 - saturate(dot(n,v)), 3.0);
    // In the UV editor the two scalar channels carry per-corner UVs.
    // Fade distant checks toward their average to suppress moiré.
    let tile = vec2f(input.ao, input.weight) * 16.0;
    let footprint = fwidth(tile);
    if scene.shading.w > 0. {
        let edge = pow(1.0 - saturate(abs(dot(n,v))), 2.0);
        return vec4f(scene.tint.rgb * (0.50 + 0.44 * abs(dot(n,l)) + 0.26 * edge),scene.tint.a);
    }
    if input.settings.z < 0. {
        let parity = abs(fract((floor(tile.x) + floor(tile.y)) * 0.5) * 2.0);
        let value = mix(parity, 0.5, smoothstep(0.35, 1.2, max(footprint.x, footprint.y)));
        let checker = mix(vec3f(0.26,0.31,0.39),vec3f(0.82,0.87,0.94),value);
        let tint = mix(checker,vec3f(1.0,0.61,0.19),0.72*saturate(input.preview.r));
        return vec4f(tint * (0.63 + 0.4*diffuse + 0.16*bounce),1.);
    }
    // MSAA can extrapolate slightly beyond a triangle at its boundary.
    // Only the -1 sentinel should fall back to material shading.
    if input.weight > -0.5 {
        let light = (0.62 + 0.34 * diffuse + 0.16 * bounce) * input.ao;
        return vec4f(field_color(input.weight,input.preview) * light + vec3f(0.13 * rim), scene.eye.w);
    }
    let reflected = reflect(-v,n);
    let shine = pow(saturate(dot(reflected,l)), mix(110.,4.,sqrt(roughness)));
    let softbox = pow(saturate(dot(reflected,fill)), 10.);
    let sky = 0.32 + 0.12 * n.z;
    let base = mix(input.color.rgb, input.preview.rgb, saturate(input.preview.a));
    let tint = mix(vec3f(1), base, metal);
    var color = base * (sky + 0.65 * diffuse + 0.30 * bounce) * (1 - 0.36 * metal);
    color += tint * (0.50 * shine + 0.39 * softbox) * (1 - 0.85 * roughness + metal);
    color += vec3f(0.60,0.72,1.0) * (0.25 * rim + 0.35 * pow(bounce, 5.0));
    color += vec3f(0.11,0.065,0.16) * max(0.0, -n.z);
    // Sculpt stores protection below the unpainted weight sentinel.
    let protection = saturate(-1.0 - input.weight);
    if scene.shading.x > 0. {
        let camera = transpose(scene.view_proj);
        let right = normalize(camera[0].xyz);
        let up = normalize(camera[1].xyz);
        let uv = vec2f(dot(n,right)*scene.shading.y,-dot(n,up))*0.497 + vec2f(0.5);
        let lighting = textureSampleLevel(captures,capture_filter,uv,i32(scene.shading.x),0.0).rgb;
        color = mix(lighting,input.preview.rgb*(0.39+0.57*diffuse+0.15*bounce),saturate(input.preview.a));
    }
    if scene.shading.z > 0. {
        let t = clamp(input.deviation/scene.shading.z,-1.0,1.0);
        let pole = select(vec3f(0.15,0.42,1.0),vec3f(1.,0.28,0.13),t>0.);
        color = mix(vec3f(0.32,0.90,0.63),pole,abs(t))*(0.64+0.32*diffuse+0.10*bounce);
    }
    return vec4f(color * input.ao * (1.0 - protection * 0.76), scene.eye.w);
}

struct Wire {
    @builtin(position) clip: vec4f,
    @location(0) @interpolate(flat) mode: f32,
}

@vertex
fn wire_vs(@location(0) position: vec3f, @location(3) index: u32) -> Wire {
    let mode = parts[index].settings.z;
    if mode < 1.5 && scene.settings.y < 0.5 { return Wire(vec4f(0.,0.,-1.,1.), mode); }
    return Wire(parts[index].clip_from_local * vec4f(position, 1), mode);
}

@fragment
fn wire_fs(input: Wire) -> @location(0) vec4f {
    if scene.eye.w < 1. && input.mode == 1. { return vec4f(1.,0.66,0.27,1.); }
    return vec4f(0.10, 0.09, 0.16, 1);
}

// Mirroring reverses the winding of the selected object's outline.
struct Outline {
    @builtin(position) clip: vec4f,
    @location(0) @interpolate(flat) orientation: f32,
}
@vertex
fn outline_vs(@location(0) position:vec3f, @location(1) normal:vec3f, @location(3) index:u32) -> Outline {
    let part = parts[index];
    if part.settings.z != 1. { return Outline(vec4f(0.,0.,-1.,1.),1.); }
    let clip = part.clip_from_local * vec4f(position,1);
    let direction = scene.view_proj * vec4f((part.normal * vec4f(normal,0)).xyz,0);
    let outward = (direction.xy * clip.w - clip.xy * direction.w) / scene.settings.zw;
    let offset = outward / max(length(outward), 0.00001) * scene.settings.zw * 2. * clip.w;
    return Outline(vec4f(clip.xy + offset, clip.zw), part.settings.w);
}

@fragment
fn outline_fs(input:Outline, @builtin(front_facing) front:bool) -> @location(0) vec4f {
    if front == (input.orientation > 0.) { discard; }
    return vec4f(1.,0.66,0.27,1.);
}

struct Handle {
    @builtin(position) clip: vec4f,
    @location(0) uv: vec2f,
    @location(1) @interpolate(flat) selected: u32,
    @location(2) @interpolate(flat) weight: f32,
    @location(3) @interpolate(flat) preview: vec4f,
}

@vertex
fn handle_vs(@builtin(vertex_index) corner:u32, @location(0) position:vec3f, @location(3) index:u32, @location(4) selected:u32, @location(5) weight:f32, @location(6) preview:vec4f) -> Handle {
    let part = parts[index];
    let uv = array(vec2f(-1,-1),vec2f(1,-1),vec2f(-1,1),vec2f(1,1))[corner];
    let points = part.settings.y == 3.;
    if part.settings.z < 1.5 && !points { return Handle(vec4f(0.,0.,-1.,1.),uv,selected,-1.,preview); }
    let clip = part.clip_from_local * vec4f(position,1);
    let curve = part.settings.y == 2.;
    let marked = select(selected & 1u, 1u, points && part.settings.z == 1.);
    let size = select(2.6,4.0,marked != 0u) + select(0.,2.,curve);
    let xy = clip.xy + uv * scene.settings.zw * size * clip.w;
    return Handle(vec4f(xy, clip.z - 0.000001 * clip.w, clip.w),uv,marked,select(-1.,weight,curve || points),preview);
}

@fragment
fn handle_fs(input:Handle) -> @location(0) vec4f {
    let distance = length(input.uv);
    if distance > 1. { discard; }
    if input.weight >= 0. {
        let border = select(vec3f(0.07,0.06,0.11),vec3f(1.,0.62,0.15),input.selected != 0u);
        return vec4f(select(field_color(input.weight,input.preview),border,distance>0.72),1.);
    }
    let fill = select(vec3f(0.89,0.86,1.),vec3f(1.,0.62,0.15),input.selected != 0u);
    return vec4f(select(fill,vec3f(0.07,0.06,0.11),distance>0.74),1.);
}


@fragment
fn selection_fs(input: Surface) -> @location(0) vec4f {
    let face = normalize(cross(dpdy(input.position),dpdx(input.position)));
    let normal = select(face, normalize(input.normal), input.settings.y > 0.5);
    let light = 0.85 + 0.15 * abs(dot(normal, toward_eye(input.position)));
    var color = vec3f(1.,0.61,0.17);
    if input.weight > -0.5 {
        color = mix(field_color(input.weight,input.preview), color, 0.64);
    }
    return vec4f(color * light, max(0.56, scene.eye.w));
}

struct Edge {
    @builtin(position) clip: vec4f,
    @location(0) weight: f32,
    @location(1) @interpolate(flat) tint: vec3f,
    @location(2) preview:vec4f,
}

@fragment
fn edge_fs(input: Edge) -> @location(0) vec4f {
    return vec4f(select(input.tint, field_color(input.weight,input.preview), input.weight >= 0.), 1.);
}

// Draw a screen-space strip so the selection remains visible at any zoom.
@vertex
fn edge_vs(@builtin(vertex_index) corner:u32, @location(0) start:vec3f, @location(1) end:vec3f, @location(3) index:u32, @location(5) weights:vec2f, @location(6) color_a:vec4f, @location(7) color_b:vec4f) -> Edge {
    let mvp = parts[index].clip_from_local;
    let a = mvp * vec4f(start, 1.);
    let b = mvp * vec4f(end, 1.);
    let d = (b.xy * a.w - a.xy * b.w) / scene.settings.zw;
    let normal = vec2f(-d.y,d.x) / max(length(d),0.00001);
    let uv = array(vec2f(0,-1),vec2f(1,-1),vec2f(0,1),vec2f(1,1))[corner];
    let p = mix(a,b,uv.x);
    let weight = mix(weights.x, weights.y, uv.x);
    // -4 is a handle, -3 an unweighted path, -2 an outline, -1 a selected edge.
    let tint = select(vec3f(1.,0.57,0.16),parts[index].color.rgb,weight == -3. && parts[index].settings.z != 1.);
    let size = select(select(1.7, 2.8, weight == -2.), 0.9, weight == -4.);
    return Edge(vec4f(p.xy + normal * uv.y * scene.settings.zw * size * p.w, p.z - 0.000001 * p.w, p.w),weight,tint,mix(color_a,color_b,uv.x));
}
