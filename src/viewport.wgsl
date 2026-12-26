struct Workbench {
    engine: vec4f, // EEVEE exposure multiplier (zero for Workbench), sun, sky, SSAO
    lights: array<vec4f, 4>,
    studio: vec4f, // ambient, highlights, flat, vertex paint
    background: vec4f,
    outline: vec4f,
    detail: vec4f, // ridge, valley, cull, use material
    sun: vec4f, // direction to light, shadow strength
    light_matrix: mat4x4f,
}

struct Uniforms {
    view_proj: mat4x4f,
    inverse: mat4x4f,
    eye: vec4f, // camera position or orthographic view direction, surface opacity
    settings: vec4f, // grid, wire, NDC units per UI point
    shading: vec4f, // MatCap layer, horizontal sign, deviation range, reference pass
    tint: vec4f,
    workbench: Workbench,
    image: vec4f, // single tile origin, map kind (0 = no texture), UDIM set
}

struct Part {
    model: mat4x4f,
    clip_from_local: mat4x4f,
    normal: mat4x4f,
    color: vec4f,    // RGB, metallic
    settings: vec4f, // roughness, primitive, selection mode, signed object ID
}
@group(0) @binding(0) var<uniform> scene: Uniforms;
@group(0) @binding(1) var<storage, read> parts: array<Part>;
@group(0) @binding(2) var captures: texture_2d_array<f32>;
@group(0) @binding(3) var capture_filter: sampler;
@group(1) @binding(0) var surfaces: texture_2d<u32>;
@group(1) @binding(1) var surface_depth: texture_depth_2d;
@group(1) @binding(2) var shadows: texture_depth_2d;
@group(1) @binding(3) var shadow_filter: sampler_comparison;
@group(2) @binding(0) var image_map: texture_2d_array<f32>;
@group(2) @binding(1) var image_filter: sampler;
@group(2) @binding(2) var<storage, read> tile_layers: array<u32>;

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
    if scene.settings.x < 0. { return vec4f(0.); }
    let ndc = input.ndc;
    let glow = max(0.0, 1.0 - 0.48 * dot(ndc, ndc) - ndc.y * 0.3);
    var color = vec3f(0.124, 0.134, 0.162) + vec3f(0.066, 0.072, 0.09) * glow;
    color = mix(color, scene.workbench.background.rgb, scene.workbench.background.a);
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
    @location(8) @interpolate(flat) object: f32,
    @location(9) projected: vec4f,
    @location(10) @interpolate(flat) slot: u32,
    @location(11) local_pos: vec3f,
    @location(12) bary: vec3f,
    @location(13) @interpolate(flat) vertex_id:u32,
}

@vertex
fn mesh_vs(@location(0) position: vec3f, @location(1) normal: vec3f, @location(2) ao: f32, @location(3) part_index: u32, @location(4) selection: u32, @location(5) weight: f32, @location(6) preview: vec4f, @builtin(vertex_index) vertex:u32) -> Surface {
    let part = parts[part_index];
    let world = part.model * vec4f(position, 1);
    let n = normalize((part.normal * vec4f(normal, 0)).xyz);
    let clip = part.clip_from_local * vec4f(position, 1);
    var bary=vec3f(0.);
    bary[vertex%3u]=1.;
    return Surface(clip, world.xyz, n, ao, part.color, part.settings.xyz, weight, preview, bitcast<f32>(selection), part.settings.w, clip, part_index, position,bary,vertex);
}

@vertex
fn shadow_vs(@location(0) position: vec3f, @location(3) index: u32) -> @builtin(position) vec4f {
    return scene.workbench.light_matrix * (parts[index].model * vec4f(position, 1));
}

fn surface_normal(input: Surface, front: bool) -> vec3f {
    let face = cross(dpdy(input.position), dpdx(input.position));
    let interpolated = select(-input.normal, input.normal, front == (input.object > 0.));
    return normalize(select(face, interpolated, input.settings.y > 0.5 && dot(interpolated, interpolated) > 1e-10));
}

@fragment
fn surface_fs(input: Surface, @builtin(front_facing) front: bool) -> @location(0) vec2u {
    let n = surface_normal(input, front);
    if scene.workbench.detail.z > 0. && front != (input.object > 0.) { discard; }
    return vec2u(pack4x8snorm(vec4f(n, 0.)), u32(abs(input.object)));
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

// Four softboxes in either view or world space. Uniform colors ignore
// material roughness and metallic so object comparisons stay consistent.
fn studio_color(base: vec3f, n: vec3f, v: vec3f, roughness: f32, metallic: f32) -> vec3f {
    let rig = scene.workbench;
    let rough = mix(0.52, roughness, rig.detail.w);
    let reflected = reflect(-v, n);
    let exponent = 2. + 126. * pow(1. - rough, 3.);
    let specular = mix(vec3f(0.33), base, metallic) * (1. - 0.82 * rough) * rig.studio.y;
    let diffuse = base * (1. - 0.50 * metallic * rig.studio.y);
    var color = diffuse * rig.studio.x;
    let tint = array(vec3f(1., 0.975, 0.95), vec3f(0.84, 0.91, 1.),
                     vec3f(0.89, 0.96, 1.), vec3f(1., 0.87, 0.83));
    for (var i = 0u; i < 4u; i++) {
        let light = rig.lights[i];
        let facing = dot(n, light.xyz);
        let wrap = saturate((facing + 0.19) / 1.19);
        let gloss = pow(saturate(dot(reflected, light.xyz)), exponent) * smoothstep(0., 0.25, facing);
        color += tint[i] * light.w * (diffuse * wrap + specular * gloss);
    }
    return color;
}

fn shadow_factor(position: vec3f, n: vec3f) -> f32 {
    let light = scene.workbench.sun;
    if light.w == 0. { return 1.; }
    let texel = 1. / f32(textureDimensions(shadows).x);
    let p = scene.workbench.light_matrix * vec4f(position, 1.);
    let light_normal = normalize((scene.workbench.light_matrix * vec4f(n, 0.)).xy + vec2f(1e-10));
    let facing = dot(light.xyz, n);
    let uv = p.xy * vec2f(0.5, -0.5) + 0.5 + light_normal * vec2f(1.,-1.) * (1. - saturate(facing)) * texel;
    let z = p.z - 0.7 * texel;
    // Four bilinear depth comparisons soften the edge of a cast shadow.
    var visibility = 0.;
    for (var i = 0u; i < 4u; i++) {
        let offset = vec2f(f32(i & 1u), f32(i >> 1u)) - 0.5;
        visibility += textureSampleCompareLevel(shadows, shadow_filter, uv + offset * texel, z);
    }
    return mix(1. - light.w, 1., 0.25 * visibility * smoothstep(0., 0.26, facing));
}

// Use panel-local projected positions. The main render target can contain
// many viewports, each with its own single-sample surface buffer.
fn surface_detail(input: Surface, n: vec3f, color: vec3f) -> vec3f {
    let rig = scene.workbench;
    let cavity = any(rig.detail.xy > vec2f(0.));
    if !cavity && rig.outline.a == 0. { return color; }
    let dim = vec2i(textureDimensions(surfaces));
    let uv = input.projected.xy / input.projected.w * vec2f(0.5, -0.5) + 0.5;
    let pixel = clamp(vec2i(uv * vec2f(dim)), vec2i(0), dim - 1);
    let id = u32(abs(input.object));
    let axes = transpose(scene.view_proj);
    let right = normalize(axes[0].xyz);
    let up = normalize(axes[1].xyz);
    let scale = 2. * input.projected.w / (f32(dim.y) * length(axes[1].xyz));
    let directions = array(vec2i(1,0), vec2i(-1,0), vec2i(0,1), vec2i(0,-1));
    var curvature = 0.;
    var occlusion = 0.;
    for (var i = 0u; i < 4u; i++) {
        let step = directions[i];
        if rig.outline.a > 0. {
            let q = clamp(pixel + step, vec2i(0), dim - 1);
            if textureLoad(surfaces, q, 0).y != id && textureLoad(surface_depth, q, 0) >= input.clip.z {
                return rig.outline.rgb;
            }
        }
        if !cavity { continue; }
        let q = clamp(pixel + step * 2, vec2i(0), dim - 1);
        let adjacent = textureLoad(surfaces, q, 0);
        // A fold can project two distant parts of the same object next
        // to each other. Do not treat the occlusion edge as a crease.
        let ndc_near = ((vec2f(q) + 0.5) / vec2f(dim) - 0.5) * vec2f(2., -2.);
        let adjacent_pos = unproject(ndc_near, textureLoad(surface_depth, q, 0));
        if adjacent.y == id && distance(input.position, adjacent_pos) < scale * 12. {
            let normal = unpack4x8snorm(adjacent.x).xyz;
            let axis = right * f32(step.x) - up * f32(step.y);
            curvature += dot(normal - n, axis);
        }
        // A wider depth tap catches nearby surfaces in recesses. Reject
        // distant geometry and empty pixels to prevent silhouette halos.
        let far = clamp(pixel + step * 7, vec2i(0), dim - 1);
        let depth = textureLoad(surface_depth, far, 0);
        if depth < 1. {
            let ndc = ((vec2f(far) + 0.5) / vec2f(dim) - 0.5) * vec2f(2., -2.);
            let delta = unproject(ndc, depth) - input.position;
            let distance = max(length(delta), scale);
            occlusion += saturate(dot(delta, n) / distance - 0.09) * (1. - smoothstep(8., 28., distance / scale));
        }
    }
    let ridge = min(max(curvature, 0.), 1.) * rig.detail.x;
    let valley = (min(max(-curvature, 0.), 1.) + occlusion * 0.38) * rig.detail.y;
    return color * max(0.25, 1. - 0.32 * valley) + vec3f(0.19 * ridge);
}

fn linear_rgb(color: vec3f) -> vec3f {
    let c = max(color,vec3f(0.));
    return select(c / 12.92, pow((c + 0.055) / 1.055,vec3f(2.4)), c > vec3f(0.04045));
}

fn display_rgb(color: vec3f) -> vec3f {
    let c = max(color,vec3f(0.));
    return select(c * 12.92, 1.055 * pow(c,vec3f(1./2.4)) - 0.055, c > vec3f(0.0031308));
}

fn display_surface(linear: vec3f) -> vec3f {
    if scene.workbench.engine.x == 0. {return display_rgb(linear);}
    let x = min(max(linear,vec3f(0.))*scene.workbench.engine.x,vec3f(1e4));
    // Filmic shoulder to keep the highlights of metallic surfaces readable.
    return display_rgb(saturate((x*(2.51*x+0.03))/(x*(2.43*x+0.59)+0.14)));
}

fn ambient_visibility(input: Surface, n: vec3f) -> f32 {
    let strength=scene.workbench.engine.w;
    if strength == 0. {return 1.;}
    let dims = vec2f(textureDimensions(surface_depth));
    let center = (input.projected.xy/input.projected.w*vec2f(0.5,-0.5)+0.5)*dims;
    let scale = 2.*input.projected.w/(dims.y*length(transpose(scene.view_proj)[1].xyz));
    let radius = clamp(dims.y*0.045,5.,62.);
    var occlusion=0.;
    for (var i=0u;i<12u;i++){
        let phi=f32(i)*2.399963;
        let pixel=floor(center+vec2f(cos(phi),sin(phi))*(2.+radius*(f32(i)+0.5)/12.));
        if any(pixel<vec2f(0.)) || any(pixel>=dims) {continue;}
        let depth=textureLoad(surface_depth,vec2i(pixel),0);
        if depth>=1. {continue;}
        let world=unproject(((pixel+0.5)/dims-0.5)*vec2f(2.,-2.),depth);
        let d=world-input.position;
        let dist=max(length(d),scale);
        occlusion+=saturate(dot(n,d)/dist-0.065)*(1.-smoothstep(radius,3.*radius,dist/scale));
    }
    return 1.-strength*saturate(occlusion/6.);
}

fn sky(direction: vec3f,rough:f32)->vec3f{
    let t=smoothstep(-0.45,0.65,direction.z);
    let diffuse=mix(vec3f(0.092,0.084,0.081),vec3f(0.44,0.54,0.71),t);
    let reflection=pow(saturate(dot(direction,normalize(vec3f(0.8,0.35,0.58)))),mix(90.,2.,rough));
    let horizon=pow(1.-abs(clamp(direction.z,-1.,1.)),mix(24.,2.,rough));
    return (diffuse+(0.42*horizon+2.6*reflection)*(1.-rough))*scene.workbench.engine.z;
}

// Linear-light forward shading with a GGX distribution, height-correlated
// Smith visibility and Schlick Fresnel. Only direct light receives sun shadows.
fn eevee_surface(input: Surface, base:vec3f,n:vec3f,v:vec3f,roughness:f32,metalness:f32,specular:vec3f,visibility:f32)->vec3f {
    let light=scene.workbench.sun.xyz;
    let h=normalize(v+light+vec3f(1e-8));
    let nv=max(dot(n,v),0.0001);
    let nl=saturate(dot(n,light));
    let nh=saturate(dot(n,h));
    let lh=saturate(dot(light,h));
    let metal=saturate(metalness);
    let rough=clamp(roughness,0.065,1.);
    let f0=mix(saturate(specular),base,metal);
    let f=f0+(1.-f0)*pow(1.-lh,5.);
    let a2=rough*rough*rough*rough;
    let denom=nh*nh*(a2-1.)+1.;
    let distribution=a2/(3.14159265*denom*denom);
    let smith=0.5/max(nl*sqrt(nv*nv*(1.-a2)+a2)+nv*sqrt(nl*nl*(1.-a2)+a2),1e-5);
    let albedo=(1.-metal)*base;
    let direct=albedo*(1.-f)/3.14159265+distribution*smith*f;
    let sun=vec3f(1.,0.952,0.887)*scene.workbench.engine.y*nl*shadow_factor(input.position,n);
    let indirect=sky(n,1.)*albedo*(1.-f0);
    let grazing=max(f0,vec3f(1.-rough));
    let spec=(f0+(grazing-f0)*pow(saturate(1.-nv),5.))*(1.-0.5*rough);
    return direct*sun + visibility*(indirect+sky(reflect(-v,n),rough)*spec);
}

@fragment
fn solid_fs(input: Surface, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    var n = surface_normal(input, front);
    let v = toward_eye(input.position);
    let l = normalize(vec3f(-0.55,-0.60,0.86));
    let fill = normalize(vec3f(0.85,0.35,0.45));
    let roughness = input.settings.x;
    let metal = input.color.a;
    let diffuse = max(dot(n,l), 0.0);
    let bounce = max(dot(n,fill), 0.0);
    let rim = pow(1.0 - saturate(dot(n,v)), 3.0);
    // Both the checker and textured mesh carry UVs in the two scalar
    // channels. The baker rasterizes with a downward image Y axis.
    let coord = vec2f(input.ao, input.weight);
    let tile = coord * 16.0;
    let footprint = fwidth(tile);
    let tiled = scene.image.w > 0.;
    let origin = select(scene.image.xy, floor(coord), tiled);
    let local = coord - origin;
    let image_uv = vec2f(local.x, 1. - local.y);
    // Take derivatives before wrapping. Adjacent tiles need independent
    // filtering even if the boundary cuts across one triangle.
    let dx = dpdx(coord) * vec2f(1., -1.);
    let dy = dpdy(coord) * vec2f(1., -1.);
    let px = dpdx(input.position);
    let py = dpdy(input.position);
    let textured = scene.image.z > 0.;
    var layer = 0i;
    if tiled {
        layer = -1;
        if all(origin >= vec2f(0.)) && origin.x < 10. && origin.y < 900. {
            let index = u32(origin.x + 10. * origin.y);
            if index < arrayLength(&tile_layers) {
                layer = i32(tile_layers[index]) - 1;
            }
        }
    }
    let covered = textured && layer >= 0 && all(local >= vec2f(0.)) && all(local <= vec2f(1.));
    if scene.workbench.detail.z > 0. && front != (input.object > 0.) { discard; }
    if scene.shading.w > 0. {
        let edge = pow(1.0 - saturate(abs(dot(n,v))), 2.0);
        return vec4f(scene.tint.rgb * (0.50 + 0.44 * abs(dot(n,l)) + 0.26 * edge),scene.tint.a);
    }
    if input.settings.z < 0. && !covered {
        let parity = abs(fract((floor(tile.x) + floor(tile.y)) * 0.5) * 2.0);
        let value = mix(parity, 0.5, smoothstep(0.35, 1.2, max(footprint.x, footprint.y)));
        let checker = mix(vec3f(0.26,0.31,0.39),vec3f(0.82,0.87,0.94),value);
        let tint = mix(checker,vec3f(1.0,0.61,0.19),0.72*saturate(input.preview.r));
        return vec4f(tint * (0.63 + 0.4*diffuse + 0.16*bounce),1.);
    }
    // MSAA can extrapolate slightly beyond a triangle at its boundary.
    // Only the -1 sentinel should fall back to material shading.
    if scene.image.z == 0. && input.weight > -0.5 {
        let light = (0.62 + 0.34 * diffuse + 0.16 * bounce) * input.ao;
        return vec4f(field_color(input.weight,input.preview) * light + vec3f(0.13 * rim), scene.eye.w);
    }
    let paint = saturate(input.preview.a) * scene.workbench.studio.w;
    var base = mix(input.color.rgb, input.preview.rgb, paint);
    let ao = select(input.ao, 1., scene.image.z != 0.);
    if covered {
        let texel = textureSampleGrad(image_map, image_filter, image_uv, layer, dx, dy);
        if scene.image.z == 2. && scene.workbench.studio.z == 0. {
            // Reconstruct the baker's tangent and handed bitangent per triangle,
            // including mirrored islands, nonuniform scaling and UV seams.
            let det = dx.x * dy.y - dy.x * dx.y;
            if abs(det) > 1e-16 {
                let raw_t = (px * dy.y - py * dx.y) / det;
                let raw_b = (py * dx.x - px * dy.x) / det;
                let tangent = raw_t - n * dot(raw_t, n);
                if dot(tangent, tangent) > 1e-18 {
                    let t = normalize(tangent);
                    let b = cross(n, t) * sign(dot(cross(n,t), raw_b));
                    let sample_n = texel.rgb * 2. - 1.;
                    let detail = t * sample_n.x + b * sample_n.y + n * sample_n.z;
                    if dot(detail, detail) > 1e-10 {
                        n = normalize(mix(n, normalize(detail), texel.a));
                    }
                }
            }
        } else if scene.image.z >= 3. {
            // AO and height are scalar maps. The baker writes equal channels.
            let occlusion = scene.image.z == 3. && scene.workbench.studio.z == 0.;
            base = mix(base, select(vec3f(texel.r), base * texel.r, occlusion), texel.a);
        } else {
            base = mix(base, texel.rgb, texel.a);
        }
    }
    // NODE_SURFACE
    var color = base;
    // Sculpt stores protection below the unpainted weight sentinel.
    let protection = select(saturate(-1.0 - input.weight), 0., scene.image.z != 0.);
    if scene.workbench.engine.x>0. {
        color=display_surface(eevee_surface(input,linear_rgb(base),n,v,roughness,metal,vec3f(0.04),ambient_visibility(input,n))*ao);
    } else if scene.shading.x > 0. {
        let camera = transpose(scene.view_proj);
        let right = normalize(camera[0].xyz);
        let up = normalize(camera[1].xyz);
        let uv = vec2f(dot(n,right)*scene.shading.y,-dot(n,up))*0.497 + vec2f(0.5);
        let lighting = textureSampleLevel(captures,capture_filter,uv,i32(scene.shading.x),0.0).rgb;
        let tint = mix(input.color.rgb, vec3f(1.), scene.workbench.detail.w);
        color = mix(lighting * tint, input.preview.rgb * (0.39+0.57*diffuse+0.15*bounce), paint) * ao;
        if covered && scene.image.z != 2. { color = lighting * base; }
    } else if scene.workbench.studio.z == 0. {
        color = studio_color(base, n, v, roughness, metal) * ao;
    }
    if scene.shading.z > 0. {
        let t = clamp(input.deviation/scene.shading.z,-1.0,1.0);
        let pole = select(vec3f(0.15,0.42,1.0),vec3f(1.,0.28,0.13),t>0.);
        color = mix(vec3f(0.32,0.90,0.63),pole,abs(t))*(0.64+0.32*diffuse+0.10*bounce);
    }
    if scene.workbench.engine.x==0. {color*=shadow_factor(input.position,n);}
    color = surface_detail(input, n, color);
    if input.settings.z < 0. {
        color = mix(color, vec3f(1., 0.61, 0.19), 0.72 * saturate(input.preview.r));
    }
    return vec4f(color * (1.0 - protection * 0.76), scene.eye.w);
}

struct Wire {
    @builtin(position) clip: vec4f,
    @location(0) @interpolate(flat) mode: f32,
    @location(1) color: vec3f,
}

@vertex
fn wire_vs(@location(0) position: vec3f, @location(3) index: u32, @location(5) weight: f32, @location(6) preview: vec4f) -> Wire {
    let mode = parts[index].settings.z;
    if mode < 1.5 && scene.settings.y < 0.5 { return Wire(vec4f(0.,0.,-1.,1.), mode, vec3f(0.)); }
    let base = mix(parts[index].color.rgb, preview.rgb, preview.a * scene.workbench.studio.w);
    let color = select(base, field_color(weight, preview), weight > -0.5 && scene.image.z == 0.);
    return Wire(parts[index].clip_from_local * vec4f(position, 1), mode, color);
}

@fragment
fn wire_fs(input: Wire) -> @location(0) vec4f {
    if (scene.eye.w < 1. || scene.settings.y > 1.5) && input.mode == 1. { return vec4f(1.,0.66,0.27,1.); }
    if scene.settings.y > 1.5 { return vec4f(input.color, 1.); }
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
    if scene.image.z == 0. && input.weight > -0.5 {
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
