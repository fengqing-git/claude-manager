#include "context.h"
#include "handles.h"
#include "pipe_fixture.h"
#include "python_host.h"

#include <dwmapi.h>
#include <shellapi.h>

#include <array>
#include <string>

namespace {

LRESULT CALLBACK WindowProcedure(HWND window, UINT message, WPARAM wparam, LPARAM lparam) {
  if (message == WM_TIMER || message == WM_CLOSE) {
    DestroyWindow(window);
    return 0;
  }
  if (message == WM_DESTROY) {
    PostQuitMessage(0);
    return 0;
  }
  if (message == WM_PAINT) {
    PAINTSTRUCT paint{};
    HDC device = BeginPaint(window, &paint);
    RECT rectangle{};
    GetClientRect(window, &rectangle);
    const wchar_t text[] = L"Private native GUI and pipe fixture\nNo account data is loaded.";
    DrawTextW(device, text, -1, &rectangle, DT_CENTER | DT_VCENTER | DT_WORDBREAK);
    EndPaint(window, &paint);
    return 0;
  }
  return DefWindowProcW(window, message, wparam, lparam);
}

void Window(const gate::Context& context) {
  const HINSTANCE instance = GetModuleHandleW(nullptr);
  WNDCLASSW window_class{};
  window_class.lpfnWndProc = WindowProcedure;
  window_class.hInstance = instance;
  window_class.lpszClassName = L"ClaudeManagerBrowserGateFixture";
  window_class.hbrBackground = reinterpret_cast<HBRUSH>(COLOR_WINDOW + 1);
  gate::Check(RegisterClassW(&window_class) != 0, "window_class");
  const HWND foreground = GetForegroundWindow();
  HWND window = CreateWindowExW(WS_EX_NOACTIVATE, window_class.lpszClassName,
      L"Claude Manager native browser gate fixture", WS_OVERLAPPEDWINDOW,
      CW_USEDEFAULT, CW_USEDEFAULT, 640, 360, nullptr, nullptr, instance, nullptr);
  gate::Check(window != nullptr, "create_window");
  struct Cleanup {
    HWND window;
    ~Cleanup() { if (IsWindow(window)) DestroyWindow(window); }
  } cleanup{window};
  ShowWindow(window, SW_SHOWNOACTIVATE);
  gate::Check(UpdateWindow(window), "paint_window");
  DWORD pid = 0;
  GetWindowThreadProcessId(window, &pid);
  RECT rectangle{};
  gate::Check(GetWindowRect(window, &rectangle), "window_rectangle");
  DWORD cloaked = 1;
  gate::Require(SUCCEEDED(DwmGetWindowAttribute(window, DWMWA_CLOAKED, &cloaked, sizeof(cloaked))), "window_cloaked");
  gate::Require(IsWindowVisible(window) && !cloaked && pid == GetCurrentProcessId() &&
      rectangle.right - rectangle.left > 100 && rectangle.bottom - rectangle.top > 100, "visible_owned_window");
  const bool unchanged = GetForegroundWindow() == foreground;
  gate::Require(SetTimer(window, 1, 5000, nullptr) != 0, "window_timer");
  MSG message{};
  int received = 0;
  while ((received = static_cast<int>(GetMessageW(&message, nullptr, 0, 0))) > 0) {
    TranslateMessage(&message);
    DispatchMessageW(&message);
  }
  gate::Require(received == 0 && !IsWindow(window), "window_closed");
  gate::WriteReport(context, L"gui-result.json",
      "{\"kind\":\"native_gui_handle_fixture\",\"passed\":true,\"browser_runtime_gate\":\"not_run\","
      "\"console_identity_matched\":true,\"session\":" + std::to_string(context.session) +
      ",\"limited_token\":true,\"desktop\":\"WinSta0/Default\",\"unlocked\":true,"
      "\"pipe_cases_passed\":5,\"visible_owned_window\":true,\"window_closed\":true,"
      "\"foreground_unchanged_on_show\":" + (unchanged ? "true" : "false") +
      ",\"pid\":" + std::to_string(GetCurrentProcessId()) + "}\n");
}

}  // namespace

int WINAPI wWinMain(HINSTANCE, HINSTANCE, PWSTR, int) {
  int argc = 0;
  LPWSTR* argv = CommandLineToArgvW(GetCommandLineW(), &argc);
  if (!argv) return 64;
  struct Arguments { LPWSTR* value; ~Arguments() { LocalFree(value); } } arguments{argv};
  if (argc > 1 && std::wstring(argv[1]) == L"--pipe-child") {
    try { return gate::PipeChild(argc, argv); }
    catch (...) { return 70; }
  }
  bool pipe_only = false;
  try {
    pipe_only = argc == 2 && std::wstring(argv[1]) == L"--pipe-self-test";
    const bool prerequisites = argc == 2 && std::wstring(argv[1]) == L"--runtime-prerequisites";
    const bool runtime = argc == 2 && std::wstring(argv[1]) == L"--browser-runtime";
    gate::Require(argc == 1 || pipe_only || prerequisites || runtime, "fixture_arguments");
    const auto context = gate::LoadContext();
    if (!pipe_only) gate::RequireInteractive(context);
    else gate::Require(gate::CurrentSid() == context.ssh_sid, "ssh_identity");
    if (prerequisites || runtime) return static_cast<int>(gate::RunPython(context, prerequisites));
    gate::Require(gate::RunPipeFixture(context.executable, context.run) == 5, "pipe_cases");
    if (pipe_only) {
      gate::WriteReport(context, L"pipe-result.json",
          "{\"kind\":\"native_windows_pipe_fixture\",\"passed\":true,\"cases\":5,"
          "\"browser_runtime_gate\":\"not_run\",\"remaining_children\":0}\n");
    } else {
      Window(context);
    }
    return 0;
  } catch (const gate::Error& error) {
    try {
      const auto context = gate::LoadContext();
      gate::WriteReport(context, pipe_only ? L"pipe-result.json" : L"gui-result.json",
          "{\"passed\":false,\"browser_runtime_gate\":\"not_run\",\"operation\":\"" +
          std::string(error.operation) + "\",\"win32_error\":" + std::to_string(error.code) + "}\n");
    } catch (...) {}
    return 1;
  } catch (...) {
    return 2;
  }
}
