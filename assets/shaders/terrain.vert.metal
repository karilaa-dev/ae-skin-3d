#include <metal_stdlib>
#include <simd/simd.h>

using namespace metal;

struct _60
{
    float4 _m0[256];
};

struct _120
{
    float4x4 _m0;
    float4 _m1;
    float4 _m2;
};

struct main0_out
{
    float3 m_190 [[user(locn0)]];
    float3 m_237 [[user(locn1)]];
    float4 gl_Position [[position]];
};

struct main0_in
{
    float4 m_159 [[attribute(0)]];
    float4 m_163 [[attribute(1)]];
    float4 m_167 [[attribute(2)]];
    float4 m_191 [[attribute(3)]];
    float4 m_195 [[attribute(4)]];
    float4 m_229 [[attribute(5)]];
    float4 m_116 [[attribute(6)]];
    uint4 m_206 [[attribute(7)]];
};

vertex main0_out main0(main0_in in [[stage_in]], constant _120& _122 [[buffer(0)]], constant _60& _62 [[buffer(1)]], uint gl_VertexIndex [[vertex_id]])
{
    main0_out out = {};
    do
    {
        if (dot(in.m_116.xyz, _122._m2.xyz) < in.m_116.w)
        {
            out.gl_Position = float4(0.0, 0.0, 2.0, 1.0);
            break;
        }
        int _154 = int4(1, 2, 0, 3)[int(gl_VertexIndex)];
        float4 _172 = _122._m0 * float4(in.m_159[_154], in.m_163[_154], in.m_167[_154], 1.0);
        float _184 = -_172.z;
        out.gl_Position = float4(_172.xy * _122._m1.xy, 0.125, _184);
        out.m_190 = float3(in.m_191[_154], in.m_195[_154], _184);
        bool _215 = _122._m2.w > 0.0;
        bool _221;
        if (_215)
        {
            _221 = (in.m_206[_154] >> uint(16)) != 0u;
        }
        else
        {
            _221 = _215;
        }
        float3 _328;
        if (_221)
        {
            int _259 = int(in.m_206[_154] & 240u);
            int _263 = int((in.m_206[_154] >> uint(12)) & 15u);
            float2 _273 = float2(float((in.m_206[_154] >> uint(8)) & 15u), float(in.m_206[_154] & 15u)) * float2(0.0625);
            int _276 = min((_259 + 16), 240);
            int _279 = min((_263 + 1), 15);
            float3 _294 = float3(_273.x);
            _328 = mix(mix(_62._m0[_259 + _263].xyz, _62._m0[_259 + _279].xyz, _294), mix(_62._m0[_276 + _263].xyz, _62._m0[_276 + _279].xyz, _294), float3(_273.y)) * (float(in.m_206[_154] >> uint(16)) * 0.0039215688593685626983642578125);
        }
        else
        {
            _328 = _62._m0[int(in.m_229.w)].xyz;
        }
        out.m_237 = in.m_229.xyz * _328;
        break;
    } while(false);
    return out;
}
