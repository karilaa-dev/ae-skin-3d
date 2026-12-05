struct World {
    clip_from_world: mat4x4<f32>,
    ray_from_clip: mat4x4<f32>,
    eye: vec4<f32>, // w selects BGRA readback
    sun: vec4<f32>, // w is star brightness
    sky: vec4<f32>,
    horizon: vec4<f32>,
    sunset: vec4<f32>,
    lightmap: array<vec4<f32>, 256>,
}
@group(0) @binding(0) var<uniform> world: World;
@group(1) @binding(0) var atlas: texture_2d<f32>;
@group(1) @binding(1) var nearest: sampler;

fn output_rgb(color: vec3<f32>) -> vec3<f32> {
    return select(color, color.bgr, world.eye.w > 0.5);
}

struct SkyVertex {
    @builtin(position) pos: vec4<f32>,
    @location(0) direction: vec3<f32>,
}

@vertex fn sky_vs(@builtin(vertex_index) index: u32) -> SkyVertex {
    let corner = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u)) * 2.0 - 1.0;
    let direction = (world.ray_from_clip * vec4<f32>(corner, 0.5, 1.0)).xyz;
    return SkyVertex(vec4<f32>(corner, 1.0, 1.0), direction);
}

// Keep the star pattern fixed in celestial coordinates.
fn noise(cell: vec2<i32>) -> f32 {
    var n = bitcast<u32>(cell.x) * 1597334677u ^ bitcast<u32>(cell.y) * 3812015801u;
    n = (n ^ (n >> 16)) * 2246822519u;
    return f32(n ^ (n >> 13)) / 4294967295.0;
}

@fragment fn sky_fs(input: SkyVertex) -> @location(0) vec4<f32> {
    let ray = normalize(input.direction);
    let up = max(0.0, ray.y);
    let sun = world.sun.xyz;
    let glow = pow(max(ray.x * sign(sun.x), 0.0), 1.4) * (1.0-smoothstep(0.0,0.55,abs(ray.y)));
    var sky = mix(world.horizon.rgb, world.sky.rgb, smoothstep(0.0,0.45,up));
    sky = mix(sky, world.sunset.rgb, world.sunset.a * glow);

    // Java's sky quads sit 100 units away with half widths of 30 and 20.
    // Rotating first around Y by -90° maps the local U axis to world +Z.
    let forward = dot(ray, sun);
    let tangent = vec3<f32>(-sun.y, sun.x, 0.0);
    let toward_sun = forward > 0.0;
    let half_width = select(0.2, 0.3, toward_sun);
    let local = vec2<f32>(select(-ray.z, ray.z, toward_sun), dot(ray, tangent));
    let uv = 0.5 + local / (2.0 * half_width * max(abs(forward), 0.001));
    if ray.y > -0.03 && all(uv >= vec2<f32>(0.0)) && all(uv < vec2<f32>(1.0)) {
        // The sprites below the 256² cloud mask are the sun and day-zero full moon.
        let origin = vec2<i32>(select(32, 0, toward_sun), 256);
        let sprite = textureLoad(atlas, origin + vec2<i32>(uv * 32.0), 0);
        // Vanilla's OVERLAY blend adds source RGB times alpha to the existing sky.
        sky += sprite.rgb * sprite.a;
    }
    if world.sun.w > 0.0 && ray.y > 0.0 {
        let celestial = vec3<f32>(dot(ray,tangent), ray.z, forward);
        let star_grid = vec2<f32>(atan2(celestial.y, celestial.x), asin(clamp(celestial.z,-1.0,1.0))) * 98.0;
        let seed = noise(vec2<i32>(floor(star_grid)));
        let center = abs(fract(star_grid)-0.5);
        let star = step(0.96, seed) * (1.0 - step(0.115, max(center.x,center.y)));
        sky += vec3<f32>(star * world.sun.w * smoothstep(0.0,0.15,ray.y));
    }

    // Vanilla fast clouds repeat a 256x256 mask in 12-block cells. The
    // editor's ground is at zero, 64 blocks below the equivalent Overworld Y.
    let layer = 192.33 - 64.0;
    if abs(ray.y) > 0.0001 {
        let distance = (layer - world.eye.y) / ray.y;
        if distance > 0.0 && distance < 620.0 {
            let point = world.eye.xz + distance * ray.xz + vec2<f32>(0.0, 3.96);
            let cell = vec2<i32>(floor(point / 12.0)) & vec2<i32>(255);
            let cloud = textureLoad(atlas, cell, 0);
            let color = mix(vec3<f32>(25.0, 25.0, 38.0) / 255.0, vec3<f32>(1.0), world.sky.b);
            let alpha = 0.8 * cloud.a * (1.0 - smoothstep(450.0, 620.0, distance));
            sky = mix(sky, cloud.rgb * color, alpha);
        }
    }
    return vec4<f32>(output_rgb(sky), 1.0);
}

struct Face {
    @location(0) p0: vec3<f32>,
    @location(1) p1: vec3<f32>,
    @location(2) p2: vec3<f32>,
    @location(3) p3: vec3<f32>,
    @location(4) uv01: vec4<f32>,
    @location(5) uv23: vec4<f32>,
    @location(6) tint_shade: vec4<f32>,
    @location(7) light: u32,
}
struct BlockVertex {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) color: vec3<f32>,
    @location(2) offset: vec3<f32>,
    @location(3) tile_uv: vec2<f32>,

}
@vertex fn block_vs(face: Face, @builtin(vertex_index) idx: u32) -> BlockVertex {
    let corner = array<u32,6>(0,1,2,2,3,0)[idx];
    let p = array<vec3<f32>,4>(face.p0,face.p1,face.p2,face.p3)[corner];
    let uv = array<vec2<f32>,4>(face.uv01.xy,face.uv01.zw,face.uv23.xy,face.uv23.zw)[corner];
    let color = face.tint_shade.rgb * face.tint_shade.a * world.lightmap[face.light & 255u].rgb;
    var tile_uv = vec2<f32>(-1.0);
    if (face.light & 256u) != 0u {
        let size = vec2<f32>(length(face.p3-face.p0), length(face.p1-face.p0));
        tile_uv = size * array<vec2<f32>,4>(vec2<f32>(0,0), vec2<f32>(0,1),
                                           vec2<f32>(1,1), vec2<f32>(1,0))[corner];
    }
    return BlockVertex(world.clip_from_world * vec4<f32>(p,1.0),uv,color,p-world.eye.xyz,tile_uv);
}
@fragment fn block_fs(input: BlockVertex) -> @location(0) vec4<f32> {
    var uv = input.uv;
    if input.tile_uv.x >= 0.0 {
        // Repeat inside a single 16px atlas tile across a merged terrain face.
        let tiles = vec2<f32>(textureDimensions(atlas)) / 16.0;
        uv = (floor(uv * tiles) + fract(input.tile_uv)) / tiles;
    }
    let texel = textureSample(atlas, nearest, uv);
    if texel.a < 0.01 { discard; }
    let fog = smoothstep(64.0,128.0,length(input.offset));
    let rgb = mix(texel.rgb * input.color,world.horizon.rgb,fog);
    return vec4<f32>(output_rgb(rgb),texel.a);
}
