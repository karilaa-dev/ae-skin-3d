#include <metal_stdlib>
#include <simd/simd.h>

using namespace metal;

struct _56
{
    float4 _m0[256];
};

struct _113
{
    float4x4 _m0;
    float4 _m1;
    float4 _m2;
};

struct main0_out
{
    float3 m_166 [[user(locn0)]];
    float3 m_198 [[user(locn1)]];
    float4 gl_Position [[position]];
};

struct main0_in
{
    float4 m_142 [[attribute(0)]];
    float4 m_16 [[attribute(1)]];
    float4 m_103 [[attribute(2)]];
    float4 m_109 [[attribute(3)]];
};

vertex main0_out main0(main0_in in [[stage_in]], constant _56& _58 [[buffer(0)]], constant _113& _115 [[buffer(1)]])
{
    main0_out out = {};
    do
    {
        if (dot(in.m_109.xyz, _115._m2.xyz) < in.m_109.w)
        {
            out.gl_Position = float4(0.0, 0.0, 2.0, 1.0);
            break;
        }
        float4 _149 = _115._m0 * float4(in.m_142.xyz, 1.0);
        float _160 = -_149.z;
        out.gl_Position = float4(_149.xy * _115._m1.xy, 0.125, _160);
        out.m_166 = float3(in.m_16.xy, _160);
        bool _179 = _115._m2.w > 0.0;
        bool _185;
        if (_179)
        {
            _185 = in.m_103.w > 0.0;
        }
        else
        {
            _185 = _179;
        }
        float3 _284;
        if (_185)
        {
            int _222 = int(in.m_16.z * 0.0625) * 16;
            int _226 = int(in.m_16.w * 0.0625);
            float2 _231 = fract(in.m_16.wz * float2(0.0625));
            int _234 = min((_222 + 16), 240);
            int _237 = min((_226 + 1), 15);
            float3 _252 = float3(_231.x);
            _284 = mix(mix(_58._m0[_222 + _226].xyz, _58._m0[_222 + _237].xyz, _252), mix(_58._m0[_234 + _226].xyz, _58._m0[_234 + _237].xyz, _252), float3(_231.y)) * in.m_103.w;
        }
        else
        {
            _284 = _58._m0[int(in.m_142.w)].xyz;
        }
        out.m_198 = in.m_103.xyz * _284;
        break;
    } while(false);
    return out;
}
