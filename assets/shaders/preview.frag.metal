#pragma clang diagnostic ignored "-Wmissing-prototypes"

#include <metal_stdlib>
#include <simd/simd.h>

using namespace metal;

// Implementation of the GLSL mod() function, which is slightly different than Metal fmod()
template<typename Tx, typename Ty>
inline Tx mod(Tx x, Ty y)
{
    return x - y * floor(x / y);
}

struct _112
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
    float4 m_430 [[color(0)]];
};

struct main0_in
{
    float3 m_467 [[user(locn0)]];
    float3 m_558 [[user(locn1)]];
    int m_422 [[user(locn2)]];
    float2 m_486 [[user(locn3), flat]];
    float4 m_488 [[user(locn4), flat]];
};

fragment main0_out main0(main0_in in [[stage_in]], constant _112& _114 [[buffer(0)]], texture2d<float> _284 [[texture(0)]], sampler _284Smplr [[sampler(0)]], float4 gl_FragCoord [[position]])
{
    main0_out out = {};
    do
    {
        if ((in.m_422 & 64) != 0)
        {
            float3 _453 = fast::normalize((_114._m0.xyz + (_114._m1.xyz * gl_FragCoord.x)) + (_114._m2.xyz * gl_FragCoord.y));
            float2 _633 = _453.xz;
            float2 _634 = abs(_633);
            float _636 = _634.x;
            float _638 = _634.y;
            float _650 = _453.y;
            float3 _669 = mix(_114._m5.xyz, _114._m4.xyz, float3((_650 <= 0.0) ? 1.0 : fast::min(1.0, (16.0 + (15.5078125 * ((fast::max(_636, _638) + (0.4142135679721832275390625 * fast::min(_636, _638))) / fast::max(9.9999997473787516355514526367188e-06, _650)))) * 0.0078125)));
            float3 _991;
            if (_114._m6.w >= 0.001000000047497451305389404296875)
            {
                float _679 = (3.0 * _650) / _114._m6.w;
                float _986;
                if (_114._m7.x < 0.0)
                {
                    _986 = -_453.x;
                }
                else
                {
                    _986 = _453.x;
                }
                float _694 = (_986 - _679) * 0.00999999977648258209228515625;
                float _697 = abs(_453.z);
                float _699 = abs(_679);
                float _700 = fast::max(_697, _699);
                float _706 = fast::min(_697, _699);
                float3 _992;
                if (_694 > 0.0)
                {
                    _992 = mix(_669, _114._m6.xyz, float3((_114._m6.w * _694) / (_694 + (fast::max(_700 + (0.19891236722469329833984375 * _706), (0.847759068012237548828125 * _700) + (0.56645452976226806640625 * _706)) * 0.008333333767950534820556640625))));
                }
                else
                {
                    _992 = _669;
                }
                _991 = _992;
            }
            else
            {
                _991 = _669;
            }
            float _741 = dot(_453, _114._m7.xyz);
            float _753 = ((-_114._m7.y) * _453.x) + (_114._m7.x * _650);
            bool _755 = _741 > 0.0;
            float _988;
            if (_755)
            {
                _988 = _453.z;
            }
            else
            {
                _988 = -_453.z;
            }
            float2 _778 = float2(0.5) + (float2(_988, _753) / float2((_755 ? 0.60000002384185791015625 : 0.4000000059604644775390625) * fast::max(0.001000000047497451305389404296875, abs(_741))));
            bool _781 = all(_778 >= float2(0.0));
            bool _787;
            if (_781)
            {
                _787 = all(_778 < float2(1.0));
            }
            else
            {
                _787 = _781;
            }
            float3 _996;
            if (_787)
            {
                float4 _799 = _284.read(uint2((int2(_755 ? 0 : 32, 256) + int2(_778 * 32.0))), 0);
                _996 = _991 + (_799.xyz * _799.w);
            }
            else
            {
                _996 = _991;
            }
            bool _810 = _114._m7.w > 0.0;
            bool _816;
            if (_810)
            {
                _816 = _650 > 0.0;
            }
            else
            {
                _816 = _810;
            }
            bool _829;
            if (_816)
            {
                float2 _826 = float2(precise::atan2(_453.z, _753), asin(fast::clamp(_741, -1.0, 1.0))) * 98.0;
                bool _993;
                do
                {
                    if (any(abs(fract(_826) - float2(0.5)) >= float2(0.115000002086162567138671875)))
                    {
                        _993 = false;
                        break;
                    }
                    uint2 _917 = uint2(int2(floor(_826)));
                    uint _924 = (_917.x * 1597334677u) ^ (_917.y * 3812015801u);
                    uint _929 = (_924 ^ (_924 >> uint(16))) * 2246822519u;
                    _993 = (_929 ^ (_929 >> uint(13))) >= 4123168603u;
                    break;
                } while(false);
                _829 = _993;
            }
            else
            {
                _829 = _816;
            }
            float3 _998;
            if (_829)
            {
                _998 = _996 + float3(_114._m7.w * smoothstep(0.0, 0.1500000059604644775390625, _650));
            }
            else
            {
                _998 = _996;
            }
            float3 _999;
            if (abs(_650) > 9.9999997473787516355514526367188e-05)
            {
                float _851 = (128.3300018310546875 - _114._m3.y) / _650;
                float3 _1000;
                if ((_851 > 0.0) && (_851 < 620.0))
                {
                    float4 _876 = _284.read(uint2((int2(floor(((_114._m3.xz + (_633 * _851)) + float2(0.0, 3.96000003814697265625)) * float2(0.083333335816860198974609375))) & int2(255))), 0);
                    _1000 = mix(_998, _876.xyz * mix(float3(0.098039217293262481689453125, 0.098039217293262481689453125, 0.14901961386203765869140625), float3(1.0), float3(_114._m5.z)), float3((0.800000011920928955078125 * _876.w) * (1.0 - smoothstep(450.0, 620.0, _851))));
                }
                else
                {
                    _1000 = _998;
                }
                _999 = _1000;
            }
            else
            {
                _999 = _998;
            }
            out.m_430 = float4(_999, 1.0);
            break;
        }
        int2 _464 = int2(_284.get_width(), _284.get_height());
        float2 _473 = in.m_467.xy / float2(in.m_467.z);
        float2 _981;
        if ((in.m_422 & 16) != 0)
        {
            float2 _482 = float2(_464);
            float2 _484 = fract(_473 / _482);
            _981 = ((in.m_486 + (in.m_488.xy * _484.x)) + (in.m_488.zw * _484.y)) * _482;
        }
        else
        {
            _981 = _473;
        }
        float2 _982;
        if ((in.m_422 & 8) != 0)
        {
            _982 = mod(_981, float2(_464));
        }
        else
        {
            _982 = _981;
        }
        float4 _524 = _284.read(uint2(clamp(int2(_982), int2(0), _464 - int2(1))), 0);
        float4 _983;
        if ((in.m_422 & 1) != 0)
        {
            float4 _964 = _524;
            _964.w = 1.0;
            _983 = _964;
        }
        else
        {
            _983 = _524;
        }
        bool _535 = (in.m_422 & 32) != 0;
        if (_983.w <= (_535 ? 0.007843137718737125396728515625 : 0.0))
        {
            discard_fragment();
        }
        float4 _984;
        if ((in.m_422 & 2) != 0)
        {
            float4 _968 = _983;
            _968.w = floor(_983.w * 63.75) * 0.0039215688593685626983642578125;
            _984 = _968;
        }
        else
        {
            _984 = _983;
        }
        float3 _567 = fast::clamp(_984.xyz * (in.m_558 / float3(in.m_467.z)), float3(0.0), float3(1.0));
        float4 _970 = _984;
        _970.x = _567.x;
        _970.y = _567.y;
        _970.z = _567.z;
        float4 _985;
        if (_535)
        {
            float3 _591 = mix(_970.xyz, _114._m4.xyz, float3(smoothstep(64.0, 128.0, 0.0625 / in.m_467.z)));
            float4 _976 = _970;
            _976.x = _591.x;
            _976.y = _591.y;
            _976.z = _591.z;
            _985 = _976;
        }
        else
        {
            _985 = _970;
        }
        out.m_430 = _985;
        break;
    } while(false);
    return out;
}
