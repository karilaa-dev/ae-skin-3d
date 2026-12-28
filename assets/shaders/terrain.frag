#version 450
layout(set=2,binding=0) uniform sampler2D atlas;
layout(set=3,binding=0) uniform Environment {
    vec4 base, dx, dy, eye, horizon, sky, sunset, sun;
};
layout(location=0) in vec3 samplePoint;
layout(location=1) in vec3 tint;
layout(location=0) out vec4 pixel;

void main() {
    float z = samplePoint.z;
    if (z < base.w || z > dx.w) discard;
    ivec2 size = textureSize(atlas,0);
    ivec2 texel = clamp(ivec2(samplePoint.xy * size), ivec2(0), size - 1);
    vec4 c = texelFetch(atlas,texel,0);
    if (c.a <= 2.0/255.0) discard;
    c.rgb = clamp(c.rgb * tint, 0.0, 1.0);
    c.rgb = mix(c.rgb, horizon.rgb, smoothstep(64.0,128.0,z/16.0));
    pixel = c;
}
