"""Compile only pure color/capability helpers; never launch or build Chromium."""

import ast
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import unittest

HERE = Path(__file__).resolve().parent
SOURCE = HERE.parents[3] / "target/browser-engine/macos-arm64/src"

PROGRAM = r'''
#include "account_gpu_color_format.h"
#include "account_webgpu_policy.h"
#include <cassert>
#include <iostream>
#include <vector>
using namespace blink;
struct Account {
  uint32_t word;
  bool UsesNativeReadbacks() const { return false; }
  uint32_t ProfileWord(uint32_t, uint32_t index) const {
    return word ^ (index * 0x9e3779b9u);
  }
};
struct Limits {
#define X(name, baseline) uint64_t name = std::numeric_limits<uint64_t>::max();
  CM_ACCOUNT_WEBGPU_MAX_LIMITS(X)
  CM_ACCOUNT_WEBGPU_ALIGNMENT_LIMITS(X)
#undef X
};
struct Published {
  Limits limits;
#define X(name, baseline) uint64_t name() const { return limits.name; }
  CM_ACCOUNT_WEBGPU_MAX_LIMITS(X)
  CM_ACCOUNT_WEBGPU_ALIGNMENT_LIMITS(X)
#undef X
};
int main() {
  for (uint32_t format : {0x8d94u, 0x8228u, 0x8d98u, 0x8d99u, 0x1902u, 0x1906u}) {
    assert(!AccountGpuReadbackColorFormat(format, 0x1405));
  }
  for (uint32_t type : {0x8363u, 0x8033u, 0x8034u, 0x8c3bu}) {
    assert(!AccountGpuReadbackColorFormat(0x1907, type));
    assert(!AccountGpuReadbackColorFormat(0x1908, type));
  }
  for (const auto type : {0x8368u, 0x8c3eu}) {
    const uint32_t format = type == 0x8c3e ? 0x1907 : 0x1908;
    const auto layout = AccountGpuReadbackColorFormat(format, type);
    assert(layout);
    std::vector<uint8_t> a(layout.pixel_bytes * 32, 0x5a), b = a, c = a;
    assert(ApplyAccountGpuColorReadback(Account{0x55555555u}, a, 16, 2,
                                      layout.pixel_bytes * 16, 0, 3, 5, layout));
    assert(ApplyAccountGpuColorReadback(Account{0x55555555u}, b, 16, 2,
                                      layout.pixel_bytes * 16, 0, 3, 5, layout));
    assert(ApplyAccountGpuColorReadback(Account{0xaaaaaaaau}, c, 16, 2,
                                      layout.pixel_bytes * 16, 0, 3, 5, layout));
    assert(a == b && a != c);
    assert(ApplyAccountGpuColorReadback(Account{0x55555555u}, b, 16, 2,
                                      layout.pixel_bytes * 16, 0, 3, 5, layout));
    assert(a == b);
    const uint32_t alpha_mask = type == 0x8368 ? 0xc0000000u : 0xf8000000u;
    for (size_t offset = 0; offset < a.size(); offset += layout.pixel_bytes) {
      const auto pixel = std::span(a).subspan(offset);
      const uint32_t value = AccountGpuReadComponent<uint32_t>(pixel);
      assert((value & alpha_mask) == (0x5a5a5a5au & alpha_mask));
    }
  }
  for (uint32_t format : {0x1903u, 0x8227u, 0x1907u, 0x1908u, 0x1909u, 0x190au}) {
    for (uint32_t type : {0x1401u, 0x1400u, 0x1403u, 0x1402u, 0x1405u, 0x1404u}) {
      const auto layout = AccountGpuReadbackColorFormat(format, type);
      assert(layout);
      std::vector<uint8_t> input(layout.pixel_bytes * 8, 0x5a), output = input;
      assert(ApplyAccountGpuColorReadback(Account{0xffffffffu}, output, 8, 1,
                                        output.size(), 0, 0, 0, layout));
      for (size_t offset = 0; offset < output.size(); offset += layout.component_bytes) {
        const unsigned channel = (offset / layout.component_bytes) % layout.channels;
        const auto before = std::span(input).subspan(offset);
        const auto after = std::span(output).subspan(offset);
        const uint32_t difference = layout.component_bytes == 1 ?
            static_cast<uint32_t>(after[0] ^ before[0]) : layout.component_bytes == 2 ?
            static_cast<uint32_t>(AccountGpuReadComponent<uint16_t>(after) ^
                                  AccountGpuReadComponent<uint16_t>(before)) :
            AccountGpuReadComponent<uint32_t>(after) ^ AccountGpuReadComponent<uint32_t>(before);
        assert((difference & ~uint32_t{1}) == 0);
        if (channel >= layout.color_channels) assert(difference == 0);
      }
    }
  }
  uint32_t packed = 0x88020000;
  auto packed_bytes = std::bit_cast<std::array<uint8_t, 4>>(packed);
  assert(ApplyAccountGpuColorReadback(Account{0xffffffffu}, packed_bytes, 1, 1,
                                    4, 0, 0, 0, AccountGpuReadbackColorFormat(0x1907, 0x8c3e)));
  assert((std::bit_cast<uint32_t>(packed_bytes) & 0x1ffu) == 0);
  assert((std::bit_cast<uint32_t>(packed_bytes) & 0xf8000000u) == (packed & 0xf8000000u));
  const auto half = AccountGpuReadbackColorFormat(0x1908, 0x140b);
  std::array<uint16_t, 8> samples = {0x3400, 0x3800, 0x3a00, 0x3800, 0, 0x7c00, 0x7e01, 0x3c00};
  auto bytes = std::bit_cast<std::array<uint8_t, 16>>(samples);
  assert(ApplyAccountGpuColorReadback(Account{0xffffffffu}, bytes, 2, 1, 16, 0, 0, 0, half));
  const auto actual = std::bit_cast<std::array<uint16_t, 8>>(bytes);
  for (size_t index = 0; index < 3; ++index) assert((actual[index] & ~3u) == samples[index]);
  for (size_t index = 3; index < 8; ++index) assert(actual[index] == samples[index]);
  const auto once = bytes;
  assert(ApplyAccountGpuColorReadback(Account{0xffffffffu}, bytes, 2, 1, 16, 0, 0, 0, half));
  assert(bytes == once);
  std::vector<uint8_t> full(128, 0x38), crop(80, 0xa5);
  std::fill_n(crop.begin() + 8, 24, 0x38);
  std::fill_n(crop.begin() + 48, 24, 0x38);
  assert(ApplyAccountGpuColorReadback(Account{0x55555555u}, full, 8, 2, 64, 0, 0, 0, half));
  assert(ApplyAccountGpuColorReadback(Account{0x55555555u}, crop, 3, 2, 40, 8, 2, 0, half));
  for (size_t index = 0; index < crop.size(); ++index) {
    if (index >= 8 && index < 32) assert(crop[index] == full[index + 8]);
    else if (index >= 48 && index < 72) assert(crop[index] == full[index + 32]);
    else assert(crop[index] == 0xa5);
  }
  const auto before = crop;
  assert(!ApplyAccountGpuColorReadback(Account{1}, crop, 3, 2, 23, 8, 0, 0, half));
  assert(!ApplyAccountGpuColorReadback(Account{1}, crop, 3, 2, SIZE_MAX, 8, 0, 0, half));
  assert(!ApplyAccountGpuColorReadback(Account{1}, crop, 3, 2, 40, 81, 0, 0, half));
  assert(crop == before);
  assert(ApplyAccountGpuColorReadback(Account{1}, crop, 3, 2, 40, 8, INT64_MAX, INT64_MAX, half));
  assert(crop == before);
  Limits limits;
#define X(name, baseline) limits.name = uint64_t{baseline} * 2;
  CM_ACCOUNT_WEBGPU_MAX_LIMITS(X)
#undef X
#define X(name, baseline) limits.name = 16;
  CM_ACCOUNT_WEBGPU_ALIGNMENT_LIMITS(X)
#undef X
  ApplyAccountWebGpuLimits(limits);
#define X(name, baseline) assert(limits.name == uint64_t{baseline});
  CM_ACCOUNT_WEBGPU_MAX_LIMITS(X)
  CM_ACCOUNT_WEBGPU_ALIGNMENT_LIMITS(X)
#undef X
  limits.maxTextureDimension2D = 4096;
  limits.minStorageBufferOffsetAlignment = 512;
  ApplyAccountWebGpuLimits(limits);
  assert(limits.maxTextureDimension2D == 4096);
  assert(limits.minStorageBufferOffsetAlignment == 512);
  Limits undefined;
  ApplyAccountWebGpuLimits(undefined);
  assert(undefined.maxBufferSize == UINT64_MAX);
  Published published{limits};
  Limits requested;
  assert(AccountWebGpuRequestWithinLimits(requested, published));
  requested.maxBufferSize = limits.maxBufferSize;
  assert(AccountWebGpuRequestWithinLimits(requested, published));
  ++requested.maxBufferSize;
  assert(!AccountWebGpuRequestWithinLimits(requested, published));
  --requested.maxBufferSize;
  requested.minStorageBufferOffsetAlignment = 256;
  assert(!AccountWebGpuRequestWithinLimits(requested, published));
  assert(AccountWebGpuFeatureAllowed("shader-f16"));
  assert(AccountWebGpuFeatureAllowed("subgroups"));
  assert(AccountWebGpuFeatureAllowed("timestamp-query"));
  assert(!AccountWebGpuFeatureAllowed("chromium-experimental-subgroup-matrix"));
  assert(!AccountWebGpuFeatureAllowed("texture-compression-unaligned"));
  assert(AccountWebGlDimensionMaximum(16384, 8192) == 8192);
  assert(AccountWebGlDimensionMaximum(4096, 8192) == 4096);
  std::cout << "pure_color_and_capability_helpers_passed\n";
}
'''


def number(value):
    tree = ast.parse(value, mode="eval").body

    def evaluate(node):
        if isinstance(node, ast.Constant) and type(node.value) is int:
            return node.value
        if isinstance(node, ast.Name):
            return {"MiB": 1048576, "GiB": 1073741824, "kMaxImmediateDataBytes": 64}[node.id]
        if isinstance(node, ast.BinOp):
            left, right = evaluate(node.left), evaluate(node.right)
            if isinstance(node.op, ast.Mult): return left * right
            if isinstance(node.op, ast.Add): return left + right
            if isinstance(node.op, ast.Sub): return left - right
        raise ValueError("Unsupported pinned limit literal")

    return evaluate(tree)


class GpuHelperTests(unittest.TestCase):
    def test_actual_pure_headers_compile_and_execute_without_chromium(self):
        compiler = shutil.which("clang++")
        self.assertIsNotNone(compiler)
        with tempfile.TemporaryDirectory(prefix="cm-gpu-helper-") as directory:
            root = Path(directory)
            source = root / "test.cc"
            source.write_text(PROGRAM)
            command = [compiler, "-std=c++20", "-Wall", "-Wextra", "-Werror", "-pedantic",
                       "-I", str(HERE), str(source), "-o", str(root / "test")]
            built = subprocess.run(command, capture_output=True, text=True, timeout=30)
            self.assertEqual(built.returncode, 0, built.stderr[-5000:])
            ran = subprocess.run([str(root / "test")], capture_output=True, text=True, timeout=10)
            self.assertEqual(ran.returncode, 0, ran.stderr[-2000:])
            self.assertEqual(ran.stdout, "pure_color_and_capability_helpers_passed\n")

    def test_baseline_table_matches_every_pinned_dawn_default(self):
        dawn = (SOURCE / "third_party/dawn/src/dawn/native/Limits.cpp").read_text()
        defaults = {name: number(value.strip()) for _, name, value in re.findall(
            r"X\((?:v1|compat),\s*(Maximum|Alignment),\s*(\w+),\s*[^,]+,\s*([^,)]+)", dawn)}
        policy = (HERE / "account_webgpu_policy.h").read_text()
        actual = {name: int(value) for name, value in re.findall(r"X\((\w+),\s*(\d+)\)", policy)}
        self.assertEqual(actual, defaults)

    def test_gl_enumerants_are_the_pinned_khronos_values(self):
        headers = "\n".join((SOURCE / "third_party/angle/include" / path).read_text()
                            for path in ("GLES2/gl2.h", "GLES2/gl2ext.h", "GLES3/gl3.h"))
        for name, value in {"GL_RGBA": 0x1908, "GL_RGB": 0x1907, "GL_HALF_FLOAT": 0x140b,
                            "GL_HALF_FLOAT_OES": 0x8d61, "GL_UNSIGNED_SHORT_5_6_5": 0x8363,
                            "GL_UNSIGNED_INT_2_10_10_10_REV": 0x8368,
                            "GL_UNSIGNED_INT_10F_11F_11F_REV": 0x8c3b,
                            "GL_UNSIGNED_INT_5_9_9_9_REV": 0x8c3e}.items():
            found = re.search(r"#define\s+" + name + r"\s+(0x[0-9a-fA-F]+)", headers)
            self.assertIsNotNone(found, name)
            self.assertEqual(int(found.group(1), 16), value, name)


if __name__ == "__main__":
    unittest.main()
