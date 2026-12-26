// Blood UI's desktop_win.c needs wcslen and wmemchr. On x64 the Windows
// SDK implements wmemchr with SSE2, but <intrin.h> also pulls in unrelated
// inline assembly which Blood 0.0.23 disallows in external packages.
#pragma once
#include <emmintrin.h>
#pragma push_macro("__INTRIN_H")
#define __INTRIN_H
#include_next <wchar.h>
#pragma pop_macro("__INTRIN_H")
