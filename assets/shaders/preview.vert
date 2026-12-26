#version 450
// Shared CPU projection clips the same triangles used for paint picking.
// UV and tint arrive divided by eye distance. Keep them linear in screen
// space and recover perspective in the fragment shader.
layout(location=0) in vec4 projected;
layout(location=1) in vec4 sampleUV;
layout(location=2) in vec4 light;
layout(location=3) in vec4 basis;
layout(set=1,binding=0) uniform Window { vec4 scale; };
layout(location=0) out vec3 uvz;
layout(location=1) out vec3 tint;
layout(location=2) flat out int flags;
layout(location=3) flat out vec2 origin;
layout(location=4) flat out vec4 tile;
void main() {
    flags = int(projected.w);
    float depth = projected.z * 0.125 + ((flags & 4) != 0 ? 0.5 : 0.0);
    gl_Position = vec4(projected.xy * scale.xy + vec2(-1,1), depth, 1);
    uvz = vec3(sampleUV.xy, projected.z);
    tint = light.xyz;
    origin = sampleUV.zw;
    tile = basis;
}
