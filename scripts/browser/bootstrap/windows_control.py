"""Write control frames on the Windows named pipe so the daemon gets `ready`.

The shared control-session layer writes frames only on macOS. Windows has no
daemon spawn broker, so its ready event omits `spawn_broker`.
"""

IPC = "chrome/common/cm_browser_ipc.cc"
CONTROL = "chrome/browser/cm_browser_control.cc"
TEST = "chrome/common/cm_browser_debug_pipe_test.cc"
PATHS = (IPC, CONTROL, TEST)
READY = '{"v":1,"event":"ready"}'

WRITE = r'''#elif BUILDFLAG(IS_WIN)
  if (body.empty() || body.size() > 65536 || !timeout.is_positive()) {
    return false;
  }
  const auto length = static_cast<uint32_t>(body.size());
  std::string frame(4, '\0');
  frame[0] = static_cast<char>(length >> 24);
  frame[1] = static_cast<char>(length >> 16);
  frame[2] = static_cast<char>(length >> 8);
  frame[3] = static_cast<char>(length);
  frame.append(body);
  auto bytes = base::as_byte_span(frame);
  const auto deadline = base::TimeTicks::Now() + timeout;
  const HANDLE pipe = endpoint.GetHandle().get();
  while (!bytes.empty()) {
    const auto remaining = deadline - base::TimeTicks::Now();
    if (!remaining.is_positive()) {
      return false;
    }
    base::win::ScopedHandle event(CreateEventW(nullptr, TRUE, FALSE, nullptr));
    if (!event.is_valid()) {
      return false;
    }
    OVERLAPPED operation = {};
    operation.hEvent = event.get();
    DWORD written = 0;
    BOOL complete = WriteFile(pipe, bytes.data(), static_cast<DWORD>(bytes.size()),
                              &written, &operation);
    if (!complete && GetLastError() == ERROR_IO_PENDING) {
      if (WaitForSingleObject(event.get(), static_cast<DWORD>(
              remaining.InMillisecondsRoundedUp())) != WAIT_OBJECT_0) {
        CancelIoEx(pipe, &operation);
        GetOverlappedResult(pipe, &operation, &written, TRUE);
        return false;
      }
      complete = GetOverlappedResult(pipe, &operation, &written, FALSE);
    }
    if (!complete || written == 0) {
      return false;
    }
    bytes = bytes.subspan(written);
  }
  return true;
'''

ROUND_TRIP = r'''TEST(CmBrowserControlFrame, WritesFramesOnTheOverlappedControlPipe) {
  const std::wstring name = L"\\\\.\\pipe\\cm-browser-control-test-" +
                            std::to_wstring(GetCurrentProcessId()) + L"-" +
                            std::to_wstring(GetTickCount64());
  base::win::ScopedHandle server(CreateNamedPipeW(
      name.c_str(),
      PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED | FILE_FLAG_FIRST_PIPE_INSTANCE,
      PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
      1, 4096, 4096, 0, nullptr));
  ASSERT_TRUE(server.is_valid());
  base::win::ScopedHandle client(CreateFileW(name.c_str(), GENERIC_READ | GENERIC_WRITE,
                                             0, nullptr, OPEN_EXISTING,
                                             FILE_FLAG_OVERLAPPED, nullptr));
  ASSERT_TRUE(client.is_valid());
  OVERLAPPED connect = {};
  base::win::ScopedHandle connected(CreateEventW(nullptr, TRUE, FALSE, nullptr));
  connect.hEvent = connected.get();
  EXPECT_FALSE(ConnectNamedPipe(server.get(), &connect));
  EXPECT_EQ(GetLastError(), static_cast<DWORD>(ERROR_PIPE_CONNECTED));
  mojo::PlatformHandle browser{std::move(client)};
  mojo::PlatformHandle daemon{std::move(server)};
  ASSERT_TRUE(WriteControlFrame(browser, R"({"v":1,"event":"ready"})", base::Seconds(5)));
  const auto frame = ReadControlFrame(daemon, base::Seconds(5));
  ASSERT_TRUE(frame);
  EXPECT_EQ(*frame, R"({"v":1,"event":"ready"})");
  EXPECT_FALSE(WriteControlFrame(browser, "", base::Seconds(5)));
  EXPECT_FALSE(WriteControlFrame(browser, std::string(65537, 'x'), base::Seconds(5)));
  EXPECT_FALSE(WriteControlFrame(browser, "{}", base::TimeDelta()));
}

'''


def once(source, before, after):
    if source.count(before) != 1:
        raise ValueError("Missing or ambiguous Windows control anchor")
    return source.replace(before, after, 1)


def apply(path, source):
    if path == IPC:
        if "#elif BUILDFLAG(IS_WIN)\n  if (body.empty()" in source:
            raise ValueError("The Windows control writer is already present")
        return once(source, "#else\n  return false;\n#endif\n}\n\n"
                            "std::optional<std::string> ReadControlFrame(",
                    WRITE + "#else\n  return false;\n#endif\n}\n\n"
                            "std::optional<std::string> ReadControlFrame(")
    if path == CONTROL:
        return once(source, '''#if BUILDFLAG(IS_MAC)
    if (!WriteControlFrame(control_,
        R"({"v":1,"event":"ready","spawn_broker":1})", base::Seconds(5))) {''',
                    '''#if BUILDFLAG(IS_MAC) || BUILDFLAG(IS_WIN)
#if BUILDFLAG(IS_MAC)
    constexpr char kReady[] = R"({"v":1,"event":"ready","spawn_broker":1})";
#else
    // Windows keeps Chromium's own helper launching; no spawn broker exists.
    constexpr char kReady[] = R"(''' + READY + ''')";
#endif
    if (!WriteControlFrame(control_, kReady, base::Seconds(5))) {''')
    if path == TEST:
        return once(source, "}  // namespace\n}  // namespace cm_browser\n#endif",
                    ROUND_TRIP + "}  // namespace\n}  // namespace cm_browser\n#endif")
    raise ValueError("Unknown Windows control source: " + path)
