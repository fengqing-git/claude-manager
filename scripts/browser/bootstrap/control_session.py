"""Platform-neutral control-session edits layered on the bootstrap group."""

from bootstrap import control_close, diagnostic_build, geolocation, regional

SESSION_PATHS = (
    "chrome/common/BUILD.gn",
    "chrome/common/cm_browser_mode.cc",
    "chrome/common/cm_browser_ipc.h",
    "chrome/common/cm_browser_ipc.cc",
    "chrome/browser/cm_browser_control.cc",
)
# The bootstrap group already edits these; this layer only formats them.
FORMATTED_INPUTS = tuple(dict.fromkeys((*regional.INPUTS, *geolocation.INPUTS)))
PATHS = SESSION_PATHS + FORMATTED_INPUTS


def once(source: str, before: str, after: str) -> str:
    if source.count(before) != 1:
        raise ValueError(f"expected exactly one anchor: {before[:100]!r}")
    return source.replace(before, after, 1)


def apply(path: str, source: str) -> str:
    if path == "chrome/common/BUILD.gn":
        return regional.common(geolocation.common(diagnostic_build.common(source, once), once), once)
    if path == "chrome/common/cm_browser_mode.cc":
        return diagnostic_build.mode(geolocation.mode(regional.mode(source, once), once), once)
    if path == "chrome/common/cm_browser_ipc.h":
        return once(source, 'std::optional<std::string> ReadControlFrame(', '''bool WriteControlFrame(const mojo::PlatformHandle& endpoint,
                       std::string_view body, base::TimeDelta timeout);
std::optional<std::string> ReadControlFrame(''')
    if path == "chrome/common/cm_browser_ipc.cc":
        source = once(source, '''  return mojo::PlatformHandle(base::ScopedFD(fd));''', '''  int no_sigpipe = 1;
  if (setsockopt(fd, SOL_SOCKET, SO_NOSIGPIPE, &no_sigpipe, sizeof(no_sigpipe))) {
    return std::nullopt;
  }
  return mojo::PlatformHandle(base::ScopedFD(fd));''')
        return once(source, '''std::optional<std::string> ReadControlFrame(const mojo::PlatformHandle& endpoint,''', '''bool WriteControlFrame(const mojo::PlatformHandle& endpoint,
                       std::string_view body, base::TimeDelta timeout) {
#if BUILDFLAG(IS_MAC)
  if (body.empty() || body.size() > 65536 || !timeout.is_positive()) {
    return false;
  }
  const auto length = static_cast<uint32_t>(body.size());
  std::string frame(4, '\\0');
  frame[0] = static_cast<char>(length >> 24);
  frame[1] = static_cast<char>(length >> 16);
  frame[2] = static_cast<char>(length >> 8);
  frame[3] = static_cast<char>(length);
  frame.append(body);
  auto bytes = base::as_byte_span(frame);
  const auto deadline = base::TimeTicks::Now() + timeout;
  while (!bytes.empty()) {
    const auto remaining = deadline - base::TimeTicks::Now();
    if (!remaining.is_positive()) {
      return false;
    }
    pollfd descriptor{endpoint.GetFD().get(), POLLOUT, 0};
    if (HANDLE_EINTR(poll(&descriptor, 1, static_cast<int>(
        remaining.InMillisecondsRoundedUp()))) <= 0) {
      return false;
    }
    const ssize_t written = send(descriptor.fd, bytes.data(), bytes.size(), MSG_DONTWAIT);
    if (written < 0 && (errno == EINTR || errno == EAGAIN || errno == EWOULDBLOCK)) {
      continue;
    }
    if (written <= 0) {
      return false;
    }
    bytes = bytes.subspan(static_cast<size_t>(written));
  }
  return true;
#else
  return false;
#endif
}

std::optional<std::string> ReadControlFrame(const mojo::PlatformHandle& endpoint,''')
    if path == "chrome/browser/cm_browser_control.cc":
        source = control_close.apply(source, once)
        source = once(source, '#include "base/check.h"',
                      '#include "base/check.h"\n#include "build/build_config.h"')
        source = once(source, 'void OpenForProfile(const base::FilePath& path, const GURL& url) {',
                      'bool OpenForProfile(const base::FilePath& path, const GURL& url) {')
        source = once(source, '''      !g_browser_process->profile_manager()) {
    return;''', '''      !g_browser_process->profile_manager()) {
    return false;''')
        source = once(source, '''    chrome::ExitIgnoreUnloadHandlers();
    return;''', '''    chrome::ExitIgnoreUnloadHandlers();
    return false;''')
        source = once(source, '''        return true;
      });
}''', '''        return true;
      });
  return params.browser && params.browser->GetWindow();
}''')
        source = once(source, '''  void ReadNext() {''', '''  void Start() {
    base::ThreadPool::PostTask(
        FROM_HERE,
        {base::MayBlock(), base::TaskPriority::USER_VISIBLE,
         base::TaskShutdownBehavior::CONTINUE_ON_SHUTDOWN},
        base::BindOnce(&Session::Ready, base::WrapRefCounted(this)));
  }

  void ReadNext() {''')
        source = once(source, '''  void Read() {''', '''  void Ready() {
#if BUILDFLAG(IS_MAC)
    if (!WriteControlFrame(control_,
        R"({"v":1,"event":"ready","spawn_broker":1})", base::Seconds(5))) {
      ui_->PostTask(FROM_HERE, base::BindOnce(&Session::Handle,
          base::WrapRefCounted(this), std::nullopt));
      return;
    }
#endif
    ReadNext();
  }

  void Read() {''')
        source = once(source, '''  OpenForProfile(profile->GetPath(), InitialUrl());''', '''  if (!OpenForProfile(profile->GetPath(), InitialUrl())) {
    chrome::ExitIgnoreUnloadHandlers();
    return;
  }''')
        return once(source, '''  (*session)->ReadNext();''', '''  (*session)->Start();''')
    if path in FORMATTED_INPUTS:
        return source
    raise ValueError(f"no edit for {path}")
