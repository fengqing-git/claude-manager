"""Keep the control channel alive through an asynchronous browser close."""

CLOSE_METHODS = '''  void BeginClose() {
    DCHECK_CURRENTLY_ON(content::BrowserThread::UI);
    closing_ = true;
    auto* manager = g_browser_process ? g_browser_process->profile_manager() : nullptr;
    auto* profile = manager ? manager->GetProfileByPath(profile_) : nullptr;
    if (!profile) {
      FinishClose();
      return;
    }
    std::vector<content::StoragePartition*> partitions;
    profile->ForEachLoadedStoragePartition(
        [&partitions](content::StoragePartition* partition) {
          partitions.push_back(partition);
        });
    auto flushed = base::BarrierClosure(
        partitions.size(),
        base::BindOnce(&Session::FinishClose, base::WrapRefCounted(this)));
    for (auto* partition : partitions) {
      partition->Flush();
      partition->GetCookieManagerForBrowserProcess()->FlushCookieStore(
          base::BindOnce(flushed));
    }
  }

  void FinishClose() {
    DCHECK_CURRENTLY_ON(content::BrowserThread::UI);
    if (!browser_shutdown::HasShutdownStarted()) {
      chrome::ExitIgnoreUnloadHandlers();
    }
  }

'''


def add_barrier(source, replace):
    if '  void BeginClose() {' in source:
        if (source.count('  void BeginClose() {') != 1 or
                source.count('  void FinishClose() {') != 1 or
                source.count('FlushCookieStore(') != 1 or
                'if (!command || command->close)' in source):
            raise ValueError('Invalid browser persistence barrier')
        return source
    source = replace(source, '#include <utility>', '#include <utility>\n#include <vector>')
    source = replace(source, '#include "base/check.h"',
                     '#include "base/barrier_closure.h"\n#include "base/check.h"')
    source = replace(source, '#include "content/public/browser/browser_thread.h"',
                     '#include "content/public/browser/browser_thread.h"\n'
                     '#include "content/public/browser/storage_partition.h"\n'
                     '#include "services/network/public/mojom/cookie_manager.mojom.h"')
    source = replace(source, '''    if (!command || command->close) {
      chrome::ExitIgnoreUnloadHandlers();
      return;
    }
    OpenForProfile''', '''    if (!command) {
      chrome::ExitIgnoreUnloadHandlers();
      return;
    }
    if (closing_) {
      return;
    }
    if (command->close) {
      BeginClose();
      return;
    }
    OpenForProfile''')
    source = replace(source, '  mojo::PlatformHandle control_;',
                     CLOSE_METHODS + '  bool closing_ = false;\n  mojo::PlatformHandle control_;')
    return source


def retain_session(source, replace):
    declaration = '  static base::NoDestructor<scoped_refptr<Session>> session;'
    if declaration in source:
        if (source.count(declaration) != 1 or
                source.count('#include "base/no_destructor.h"') != 1 or
                source.count('  CHECK(!*session);') != 1 or
                source.count('  (*session)->ReadNext();') != 1 or
                '  auto session = base::MakeRefCounted<Session>' in source):
            raise ValueError('Invalid browser control session lifetime')
        return source
    source = replace(source, '#include "base/memory/ref_counted.h"',
                     '#include "base/memory/ref_counted.h"\n'
                     '#include "base/memory/scoped_refptr.h"\n'
                     '#include "base/no_destructor.h"')
    return replace(source, '''  auto session = base::MakeRefCounted<Session>(TakeControlEndpoint(), profile->GetPath());
  session->ReadNext();''', '''  // Keep the control channel open until the browser process exits.
  static base::NoDestructor<scoped_refptr<Session>> session;
  CHECK(!*session);
  *session = base::MakeRefCounted<Session>(TakeControlEndpoint(), profile->GetPath());
  (*session)->ReadNext();''')


def apply(source, replace):
    return retain_session(add_barrier(source, replace), replace)
