#version 450
// World vertices are immutable. Only the camera and the 16x16 lightmap
// change during orbit, movement, and time-of-day edits.
layout(location=0) in vec4 x;
layout(location=1) in vec4 y;
layout(location=2) in vec4 z;
layout(location=3) in vec4 u;
layout(location=4) in vec4 v;
layout(location=5) in vec4 color;
layout(location=6) in vec4 normal;
layout(location=7) in uvec4 corners;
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

vec3 cornerLight(uint c) {
    int i = int(c & 240u);
    int j = int((c >> 12) & 15u);
    vec2 f = vec2((c >> 8) & 15u, c & 15u) / 16.0;
    int s = min(i + 16, 240), b = min(j + 1, 15);
    vec3 lo = mix(lightmap[i+j].xyz,lightmap[i+b].xyz,f.x);
    vec3 hi = mix(lightmap[s+j].xyz,lightmap[s+b].xyz,f.x);
    return mix(lo,hi,f.y) * (float(c >> 16) / 255.0);
}

void main() {
    // Each quad shares its plane. Clip all four corners before lighting.
    if (dot(normal.xyz,camera.xyz) < normal.w) {
        gl_Position = vec4(0,0,2,1);
        return;
    }
    // The strip's two triangles (1,2,0) and (0,2,3) keep the same
    // diagonal and winding as the software renderer and ray tests.
    int k = ivec4(1,2,0,3)[gl_VertexIndex];
    vec3 p = (view * vec4(x[k],y[k],z[k],1.0)).xyz;
    // Match the reciprocal depth used by the foreground, including its bias.
    gl_Position = vec4(p.xy * lens.xy, 0.125, -p.z);
    samplePoint = vec3(u[k],v[k],-p.z);
    uint c = corners[k];
    vec3 lighting = (camera.w > 0.0 && (c >> 16) != 0u)
        ? cornerLight(c) : lightmap[int(color.a)].xyz;
    tint = color.rgb * lighting;
}
