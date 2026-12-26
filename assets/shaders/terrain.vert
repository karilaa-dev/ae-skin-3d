#version 450
// World vertices are immutable. Only the camera and the 16x16 lightmap
// change during orbit, movement, and time-of-day edits.
layout(location=0) in vec4 position;
layout(location=1) in vec4 uvLight;
layout(location=2) in vec4 color;
layout(location=3) in vec4 normal;
layout(set=1,binding=0) uniform World {
    mat4 view;
    vec4 lens;
    vec4 camera;
};
layout(set=1,binding=1) uniform Lighting {
    vec4 lightmap[256];
};
layout(location=0) out vec3 samplePoint;
layout(location=1) out vec3 tint;

vec3 cornerLight() {
    int i = int(uvLight.z / 16.0) * 16;
    int j = int(uvLight.w / 16.0);
    vec2 f = fract(uvLight.wz / 16.0);
    int s = min(i + 16, 240), b = min(j + 1, 15);
    vec3 lo = mix(lightmap[i+j].xyz,lightmap[i+b].xyz,f.x);
    vec3 hi = mix(lightmap[s+j].xyz,lightmap[s+b].xyz,f.x);
    return mix(lo,hi,f.y) * color.a;
}

void main() {
    // Each quad shares its plane. Clip all four corners before lighting.
    if (dot(normal.xyz,camera.xyz) < normal.w) {
        gl_Position = vec4(0,0,2,1);
        return;
    }
    vec3 p = (view * vec4(position.xyz,1.0)).xyz;
    // Match the reciprocal depth used by the foreground, including its bias.
    gl_Position = vec4(p.xy * lens.xy, 0.125, -p.z);
    samplePoint = vec3(uvLight.xy, -p.z);
    vec3 lighting = (camera.w > 0.0 && color.a > 0.0)
        ? cornerLight() : lightmap[int(position.w)].xyz;
    tint = color.rgb * lighting;
}
