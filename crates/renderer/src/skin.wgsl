struct Scene {
    clip_from_model: mat4x4<f32>,
    light0: vec4<f32>,
    light1: vec4<f32>,
    // Daylight, Y-up conversion, surroundings multiplier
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
}
@vertex fn vs(input: Vertex) -> Fragment {
    var output: Fragment;
    output.pos = scene.clip_from_model * vec4<f32>(input.position, 1.0);
    output.uv = input.uv;
    output.tint = select(vec3<f32>(1.0), scene.skin_light.rgb, input.material.x > 0.5);
    let n = input.normal * vec3<f32>(1.0, scene.environment.y, 1.0);
    let diffuse = max(0.0, dot(n, scene.light0.xyz)) + max(0.0, dot(n, scene.light1.xyz));
    let lit = min(1.0, 0.4 + 0.6 * diffuse) * scene.environment.x;
    let shade = select(1.0, lit, input.material.x > 0.5);
    output.material = vec4<f32>(select(shade, scene.environment.z, input.material.w > 0.5), input.material.yzw);
    return output;
}
@fragment fn fs(input: Fragment) -> @location(0) vec4<f32> {
    let color = textureSample(atlas, nearest, input.uv);
    let alpha = select(color.a, 1.0, input.material.y > 0.5) * input.material.z;
    if alpha <= 0.0 || (input.material.w < -0.5 && alpha < 0.1) { discard; }
    let rgb = color.rgb * input.material.x * input.tint;
    return vec4<f32>(select(rgb, rgb.bgr, scene.environment.w > 0.5), alpha);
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
