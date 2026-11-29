#pragma once

#include <filesystem>

namespace gate {

std::filesystem::path BridgeRoot();
void RequireOrdinaryPath(const std::filesystem::path& path);

}  // namespace gate
