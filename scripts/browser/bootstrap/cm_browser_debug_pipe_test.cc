// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "chrome/common/cm_browser_ipc.h"

#include "build/build_config.h"
#include "testing/gtest/include/gtest/gtest.h"

#if BUILDFLAG(IS_WIN)
#include <windows.h>
#include <array>
#include <cstdint>
#include <string>
#include <utility>

#include "base/win/scoped_handle.h"

namespace cm_browser {
namespace {

struct Pipe {
  base::win::ScopedHandle read;
  base::win::ScopedHandle write;
};

Pipe NewPipe() {
  HANDLE read = nullptr;
  HANDLE write = nullptr;
  SECURITY_ATTRIBUTES security = {sizeof(security), nullptr, TRUE};
  if (!CreatePipe(&read, &write, &security, 0)) {
    return {};
  }
  return {base::win::ScopedHandle(read), base::win::ScopedHandle(write)};
}

std::string Pair(HANDLE read, HANDLE write) {
  return std::to_string(reinterpret_cast<uintptr_t>(read)) + "," +
         std::to_string(reinterpret_cast<uintptr_t>(write));
}

class CmBrowserDebugPipe : public testing::Test {
 public:
  ~CmBrowserDebugPipe() override;

 protected:
  Pipe input_ = NewPipe();
  Pipe output_ = NewPipe();
  Pipe control_peer_ = NewPipe();
  Pipe network_peer_ = NewPipe();
  mojo::PlatformHandle control_{std::move(control_peer_.read)};
  mojo::PlatformHandle network_{std::move(network_peer_.read)};

  void SetUp() override {
    ASSERT_TRUE(input_.read.is_valid());
    ASSERT_TRUE(output_.write.is_valid());
    ASSERT_TRUE(control_.is_valid());
    ASSERT_TRUE(network_.is_valid());
  }
};

CmBrowserDebugPipe::~CmBrowserDebugPipe() = default;

TEST_F(CmBrowserDebugPipe, AcceptsDistinctPipesAndRemovesInheritance) {
  ASSERT_TRUE(ValidatePrivateDebugPipes(
      Pair(input_.read.get(), output_.write.get()), control_, network_));
  DWORD flags = 0;
  ASSERT_TRUE(GetHandleInformation(input_.read.get(), &flags));
  EXPECT_EQ(flags & HANDLE_FLAG_INHERIT, 0u);
  ASSERT_TRUE(GetHandleInformation(output_.write.get(), &flags));
  EXPECT_EQ(flags & HANDLE_FLAG_INHERIT, 0u);
}

TEST_F(CmBrowserDebugPipe, RejectsZeroNoncanonicalOverflowAndNonPipeHandles) {
  const auto valid = Pair(input_.read.get(), output_.write.get());
  for (const std::string& text : std::array<std::string, 9>{
           "0,1", "1,0", "01,2", "+1,2", "4294967296,2",
           "1,2,3", "1,", " 1,2", "0" + valid}) {
    EXPECT_FALSE(ValidatePrivateDebugPipes(text, control_, network_));
  }
  base::win::ScopedHandle event(CreateEventW(nullptr, TRUE, FALSE, nullptr));
  ASSERT_TRUE(event.is_valid());
  EXPECT_FALSE(ValidatePrivateDebugPipes(
      Pair(event.get(), output_.write.get()), control_, network_));
}

TEST_F(CmBrowserDebugPipe, RejectsRepeatedControlNetworkAndDuplicatedObjects) {
  for (HANDLE other : {input_.read.get(), control_.GetHandle().get(),
                        network_.GetHandle().get()}) {
    EXPECT_FALSE(ValidatePrivateDebugPipes(
        Pair(input_.read.get(), other), control_, network_));
  }
  HANDLE duplicate = nullptr;
  ASSERT_TRUE(DuplicateHandle(GetCurrentProcess(), input_.read.get(),
      GetCurrentProcess(), &duplicate, 0, FALSE, DUPLICATE_SAME_ACCESS));
  base::win::ScopedHandle alias(duplicate);
  EXPECT_FALSE(ValidatePrivateDebugPipes(
      Pair(input_.read.get(), alias.get()), control_, network_));
}

}  // namespace
}  // namespace cm_browser
#endif
