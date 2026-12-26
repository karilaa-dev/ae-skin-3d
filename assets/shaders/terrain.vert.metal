#include <metal_stdlib>
#include <simd/simd.h>

using namespace metal;

struct _56
{
    float4 _m0[256];
};

struct _111
{
    float4x4 _m0;
    float4 _m1;
    float4 _m2;
};

struct main0_out
{
    float3 m_165 [[user(locn0)]];
    float3 m_197 [[user(locn1)]];
    float4 gl_Position [[position]];
};

struct main0_in
{
    float4 m_117 [[attribute(0)]];
    float4 m_16 [[attribute(1)]];
    float4 m_103 [[attribute(2)]];
    float4 m_146 [[attribute(3)]];
};

vertex main0_out main0(main0_in in [[stage_in]], constant _56& _58 [[buffer(0)]], constant _111& _113 [[buffer(1)]])
{
    main0_out out = {};
    float4 _125 = _113._m0 * float4(in.m_117.xyz, 1.0);
    float _140 = -_125.z;
    out.gl_Position = float4(_125.xy * _113._m1.xy, 0.125, _140);
    if (dot(in.m_146.xyz, _113._m2.xyz) < in.m_146.w)
    {
        out.gl_Position = float4(0.0, 0.0, 2.0, 1.0);
    }
    out.m_165 = float3(in.m_16.xy, _140);
    bool _178 = _113._m2.w > 0.0;
    bool _184;
    if (_178)
    {
        _184 = in.m_103.w > 0.0;
    }
    else
    {
        _184 = _178;
    }
    float3 _277;
    if (_184)
    {
        int _215 = int(in.m_16.z * 0.0625) * 16;
        int _219 = int(in.m_16.w * 0.0625);
        float2 _224 = fract(in.m_16.wz * float2(0.0625));
        int _227 = min((_215 + 16), 240);
        int _230 = min((_219 + 1), 15);
        float3 _245 = float3(_224.x);
        _277 = mix(mix(_58._m0[_215 + _219].xyz, _58._m0[_215 + _230].xyz, _245), mix(_58._m0[_227 + _219].xyz, _58._m0[_227 + _230].xyz, _245), float3(_224.y)) * in.m_103.w;
    }
    else
    {
        _277 = _58._m0[int(in.m_117.w)].xyz;
    }
    out.m_197 = in.m_103.xyz * _277;
    return out;
}
