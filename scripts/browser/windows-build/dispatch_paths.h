#ifndef CM_BROWSER_WINDOWS_BUILD_DISPATCH_PATHS_H_
#define CM_BROWSER_WINDOWS_BUILD_DISPATCH_PATHS_H_

#include <windows.h>

#include <string>
#include <string_view>

namespace cm_build {

std::wstring AbsolutePath(std::wstring_view path);
HANDLE OpenCanonicalFile(std::wstring_view path, std::wstring* canonical);
std::wstring CanonicalDirectory(std::wstring_view path);
std::wstring CanonicalFile(std::wstring_view path);
bool IsWithin(std::wstring_view path, std::wstring_view root);
bool HasSha256(std::wstring_view path, std::string_view expected);
bool HandleHasSha256(HANDLE file, std::string_view expected);
std::string PathSha256(std::wstring_view path);
std::wstring QuoteArgument(std::wstring_view value);

}  // namespace cm_build

#endif
