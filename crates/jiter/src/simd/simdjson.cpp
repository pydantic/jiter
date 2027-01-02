// simdjson's UTF-8 check as one C function, for one vector kernel: `arm64`, or `haswell` on x86-64.
// Nothing else of simdjson is compiled, and nothing of the C++ runtime is needed.
#include <base.h>
#if SIMDJSON_IS_ARM64
#include <simdjson/arm64/begin.h>
#else
#include <simdjson/haswell/begin.h>
#endif
#include <generic/stage1/utf8_validator.h>

namespace simdjson { namespace SIMDJSON_IMPLEMENTATION {
namespace {
// Helpers that simdjson defines in src/arm64.cpp and src/haswell.cpp, written once for both: those files would bring the
// whole parser with them. The `is_ascii` of two blocks is only in src/arm64.cpp, and only used there.
simdjson_inline bool is_ascii(const simd8x64<uint8_t>& a) { return a.reduce_or().is_ascii(); }
simdjson_inline bool is_ascii(const simd8x64<uint8_t>& a, const simd8x64<uint8_t>& b) {
  return (a.reduce_or() | b.reduce_or()).is_ascii();
}
simdjson_inline simd8<uint8_t> must_be_2_3_continuation(const simd8<uint8_t> prev2, const simd8<uint8_t> prev3) {
  return prev2.saturating_sub(0xe0u - 0x80) | prev3.saturating_sub(0xf0u - 0x80);
}
}
extern "C" bool jiter_simdjson_validate_utf8(const char *data, size_t len) {
  return stage1::generic_validate_utf8(data, len);
}
} }

#if !SIMDJSON_IS_ARM64
#include <simdjson/haswell/end.h> // closes the region compiled for AVX2 that begin.h opens
#endif
