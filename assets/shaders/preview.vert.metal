#include <metal_stdlib>
#include <simd/simd.h>

using namespace metal;

struct _44
{
    float4 _m0;
};

struct main0_out
{
    float3 m_64 [[user(locn0)]];
    float3 m_73 [[user(locn1)]];
    int m_8 [[user(locn2)]];
    float2 m_78 [[user(locn3)]];
    float4 m_81 [[user(locn4)]];
    float4 gl_Position [[position]];
};

struct main0_in
{
    float4 m_12 [[attribute(0)]];
    float4 m_65 [[attribute(1)]];
    float4 m_74 [[attribute(2)]];
    float4 m_82 [[attribute(3)]];
};

vertex main0_out main0(main0_in in [[stage_in]], constant _44& _46 [[buffer(0)]])
{
    main0_out out = {};
    out.m_8 = int(in.m_12.w);
    out.gl_Position = float4((in.m_12.xy * _46._m0.xy) + float2(-1.0, 1.0), (in.m_12.z * 0.125) + (((out.m_8 & 4) != 0) ? 0.5 : 0.0), 1.0);
    out.m_64 = float3(in.m_65.xy, in.m_12.z);
    out.m_73 = in.m_74.xyz;
    out.m_78 = in.m_65.zw;
    out.m_81 = in.m_82;
    return out;
}
