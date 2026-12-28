#include <metal_stdlib>
#include <simd/simd.h>

using namespace metal;

struct _20
{
    float4 _m0;
    float4 _m1;
    float4 _m2;
    float4 _m3;
    float4 _m4;
    float4 _m5;
    float4 _m6;
    float4 _m7;
};

struct main0_out
{
    float4 m_118 [[color(0)]];
};

struct main0_in
{
    float3 m_11 [[user(locn0)]];
    float3 m_80 [[user(locn1)]];
};

fragment main0_out main0(main0_in in [[stage_in]], constant _20& _22 [[buffer(0)]], texture2d<float> _48 [[texture(0)]], sampler _48Smplr [[sampler(0)]])
{
    main0_out out = {};
    bool _29 = in.m_11.z < _22._m0.w;
    bool _38;
    if (!_29)
    {
        _38 = in.m_11.z > _22._m1.w;
    }
    else
    {
        _38 = _29;
    }
    if (_38)
    {
        discard_fragment();
    }
    int2 _51 = int2(_48.get_width(), _48.get_height());
    float4 _70 = _48.read(uint2(clamp(int2(in.m_11.xy * float2(_51)), int2(0), _51 - int2(1))), 0);
    if (_70.w <= 0.007843137718737125396728515625)
    {
        discard_fragment();
    }
    float3 _87 = fast::clamp(_70.xyz * in.m_80, float3(0.0), float3(1.0));
    float4 _122 = _70;
    _122.x = _87.x;
    _122.y = _87.y;
    _122.z = _87.z;
    float3 _110 = mix(_122.xyz, _22._m4.xyz, float3(smoothstep(64.0, 128.0, in.m_11.z * 0.0625)));
    float4 _128 = _122;
    _128.x = _110.x;
    _128.y = _110.y;
    _128.z = _110.z;
    out.m_118 = _128;
    return out;
}
