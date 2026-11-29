#include <sdkddkver.h>
#include <windows.h>

#include <cstdio>

#ifndef NTDDI_WIN11_BR
#error The selected Windows SDK does not provide NTDDI_WIN11_BR.
#endif

int main() {
  std::printf("{\"pointer_bits\":%zu,\"ntddi_win11_br\":%lu,\"pid\":%lu}\n",
              sizeof(void*) * 8, static_cast<unsigned long>(NTDDI_WIN11_BR),
              static_cast<unsigned long>(GetCurrentProcessId()));
  return sizeof(void*) == 8 ? 0 : 1;
}
