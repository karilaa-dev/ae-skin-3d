#version 450
layout(set=2,binding=0) uniform sampler2D atlas;
layout(set=3,binding=0) uniform Environment {
    vec4 base, dx, dy, eye, horizon, sky, sunset, sun;
};
layout(location=0) in vec3 uvz;
layout(location=1) in vec3 tint;
layout(location=2) flat in int flags;
layout(location=3) flat in vec2 origin;
layout(location=4) flat in vec4 tile;
layout(location=0) out vec4 pixel;

// Match sky_pixel in src/world/sky.blood, including the eight-sided horizon.
bool sparkle(vec2 p) {
    if (any(greaterThanEqual(abs(fract(p) - 0.5), vec2(0.115)))) return false;
    uvec2 q = uvec2(ivec2(floor(p)));
    uint n = (q.x * 1597334677u) ^ (q.y * 3812015801u);
    n = (n ^ (n >> 16)) * 2246822519u;
    return (n ^ (n >> 13)) >= 4123168603u;
}
vec3 skyColor(vec3 ray) {
    vec2 m = abs(ray.xz);
    float edge = max(m.x,m.y) + 0.41421356 * min(m.x,m.y);
    float haze = min(1.0, (16.0 + 496.25 * edge / (32.0 * max(0.00001,ray.y))) / 128.0);
    vec3 color = mix(sky.rgb, horizon.rgb, ray.y <= 0.0 ? 1.0 : haze);
    if (sunset.a >= 0.001) {
        float y = 3.0 * ray.y / sunset.a;
        float center = ((sun.x < 0.0 ? -ray.x : ray.x) - y) / 100.0;
        float a = max(abs(ray.z),abs(y)), b = min(abs(ray.z),abs(y));
        float rim = max(a + 0.19891237*b, 0.84775907*a + 0.5664545*b) / 120.0;
        if (center > 0.0) color = mix(color, sunset.rgb, sunset.a * center / (center + rim));
    }
    float forward = dot(ray,sun.xyz);
    float tangent = -sun.y*ray.x + sun.x*ray.y;
    float width = (forward > 0.0 ? 0.6 : 0.4) * max(0.001,abs(forward));
    vec2 uv = 0.5 + vec2(forward > 0.0 ? ray.z : -ray.z, tangent) / width;
    if (all(greaterThanEqual(uv, vec2(0))) && all(lessThan(uv, vec2(1)))) {
        vec4 c = texelFetch(atlas, ivec2(forward > 0.0 ? 0 : 32,256) + ivec2(uv * 32.0), 0);
        color += c.rgb * c.a;
    }
    if (sun.w > 0.0 && ray.y > 0.0 && sparkle(vec2(atan(ray.z,tangent),asin(clamp(forward,-1.0,1.0))) * 98.0))
        color += sun.w * smoothstep(0.0,0.15,ray.y);
    if (abs(ray.y) > 0.0001) {
        float d = (128.33 - eye.y) / ray.y;
        if (d > 0.0 && d < 620.0) {
            ivec2 coord = ivec2(floor((eye.xz + ray.xz*d + vec2(0,3.96)) / 12.0)) & 255;
            vec4 c = texelFetch(atlas,coord,0);
            vec3 cloud = c.rgb * mix(vec3(25,25,38)/255.0,vec3(1),sky.z);
            color = mix(color, cloud, 0.8*c.a*(1.0-smoothstep(450.0,620.0,d)));
        }
    }
    return color;
}
void main() {
    if ((flags & 64) != 0) {
        pixel = vec4(skyColor(normalize(base.xyz + dx.xyz*gl_FragCoord.x + dy.xyz*gl_FragCoord.y)), 1);
        return;
    }
    ivec2 size = textureSize(atlas,0);
    vec2 uv = uvz.xy / uvz.z;
    if ((flags & 16) != 0) {
        vec2 local = fract(uv / vec2(size));
        uv = (origin + tile.xy * local.x + tile.zw * local.y) * vec2(size);
    }
    if ((flags & 8) != 0) uv = mod(uv, vec2(size));
    vec4 c = texelFetch(atlas, clamp(ivec2(uv), ivec2(0), size-1), 0);
    if ((flags & 1) != 0) c.a = 1;
    if (c.a <= ((flags & 32) != 0 ? 2.0/255.0 : 0.0)) discard;
    if ((flags & 2) != 0) c.a = floor(c.a*255.0/4.0)/255.0;
    c.rgb = clamp(c.rgb * (tint / uvz.z), 0.0, 1.0);
    if ((flags & 32) != 0) c.rgb = mix(c.rgb, horizon.rgb, smoothstep(64.0,128.0,1.0/(16.0*uvz.z)));
    pixel = c;
}
