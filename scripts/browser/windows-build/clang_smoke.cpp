#include <windows.h>
#include <sdkddkver.h>

#include <cstdio>
#include <span>
#include <vector>

#ifndef NTDDI_WIN11_BR
#error SDK 28000 or newer is required.
#endif

int main() {
  std::vector<int> values(3, static_cast<int>(GetCurrentProcessId() % 17));
  std::span<const int> view(values);
  std::printf("{\"pointer_bits\":%zu,\"clang_major\":%d,\"ntddi_win11_br\":%u,\"stdlib_count\":%zu}\n",
              sizeof(void*) * 8, __clang_major__, NTDDI_WIN11_BR, view.size());
  return 0;
}
