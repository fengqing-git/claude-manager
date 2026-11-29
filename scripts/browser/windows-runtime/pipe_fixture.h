#pragma once

#include <filesystem>
#include <string>

namespace gate {

int PipeChild(int argc, wchar_t** argv);
unsigned RunPipeFixture(const std::filesystem::path& executable, const std::wstring& run);

}  // namespace gate
