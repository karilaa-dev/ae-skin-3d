struct Scene {
    clip_from_model: mat4x4<f32>,
    clip_from_floor: mat4x4<f32>,
    normal_to_world: mat4x4<f32>,
    // Daylight, surroundings multiplier, output BGRA, first-person classic floor.
    environment: vec4<f32>,
    skin_light: vec4<f32>,
}
@group(0) @binding(0) var<uniform> scene: Scene;
@group(1) @binding(0) var atlas: texture_2d<f32>;
@group(1) @binding(1) var nearest: sampler;

struct Vertex {
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) normal: vec3<f32>,
    // Shaded, force opaque, ghost opacity, surface kind (grass=1, raised=-1)
    @location(3) material: vec4<f32>,
}
struct Fragment {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) material: vec4<f32>,
    @location(2) @interpolate(flat) tint: vec3<f32>,
    @location(3) @interpolate(flat) back_shade: f32,
}
// Minecraft 26.3 Lighting.updateLevel(DEFAULT) and shaders/include/light.glsl.
fn entity_shade(dots: vec2<f32>) -> f32 {
    let lit = max(vec2<f32>(0.0), dots);
    return min(1.0, 0.4 + 0.6 * (lit.x + lit.y)) * scene.environment.x;
}
@vertex fn vs(input: Vertex) -> Fragment {
    var output: Fragment;
    output.pos = scene.clip_from_model * vec4<f32>(input.position, 1.0);
    if scene.environment.w > 0.5 && input.material.w > 0.5 {
        output.pos = scene.clip_from_floor * vec4<f32>(input.position, 1.0);
        // The hand is a HUD overlay and always draws in front of its backdrop.
        output.pos.z = output.pos.w;
    }
    output.uv = input.uv;
    output.tint = select(vec3<f32>(1.0), scene.skin_light.rgb, input.material.x > 0.5);
    // BufferBuilder stores the posed normal as three signed normalized bytes.
    let posed = (scene.normal_to_world * vec4<f32>(input.normal, 0.0)).xyz;
    let n = trunc(clamp(posed, vec3<f32>(-1.), vec3<f32>(1.)) * 127.) / 127.;
    let dots = vec2<f32>(dot(n, normalize(vec3<f32>(0.2, 1.0, -0.7))),
                         dot(n, normalize(vec3<f32>(-0.2, 1.0, 0.7))));
    let shaded = input.material.x > 0.5;
    let shade = select(1.0, entity_shade(dots), shaded);
    output.back_shade = select(1.0, entity_shade(-dots), shaded);
    output.material = vec4<f32>(select(shade, scene.environment.y, input.material.w > 0.5), input.material.yzw);
    return output;
}
@fragment fn fs(input: Fragment, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let color = textureSample(atlas, nearest, input.uv);
    let alpha = select(color.a, 1.0, input.material.y > 0.5) * input.material.z;
    if alpha <= 0.0 || (input.material.w < -0.5 && alpha < 0.1) { discard; }
    let rgb = color.rgb * select(input.back_shade, input.material.x, front) * input.tint;
    return vec4<f32>(select(rgb, rgb.bgr, scene.environment.z > 0.5), alpha);
}

// Match GL's linear framebuffer blit when scaling the viewport.
struct BlitFragment {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
}
@vertex fn blit_vs(@builtin(vertex_index) index:u32) -> BlitFragment {
    let uv = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    return BlitFragment(vec4<f32>(uv * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0,1.0), 0.0, 1.0), uv);
}
@fragment fn blit_fs(input: BlitFragment) -> @location(0) vec4<f32> {
    return textureSample(atlas, nearest, input.uv);
}
