"""UI dispatch and a bounded, sequenced writer for private DevTools messages."""

METHODS = r'''  bool QueueDevToolsPacket(DevToolsPacket packet) {
    DCHECK_CURRENTLY_ON(content::BrowserThread::UI);
    const size_t cost = packet.data.size() + 256;
    if (devtools_writer_failed_.IsSet() ||
        packet.data.size() > kDevToolsOutputBytes ||
        cost > kDevToolsOutputBudget - devtools_bytes_ ||
        devtools_packets_ >= kDevToolsOutputPackets) {
      return false;
    }
    devtools_bytes_ += cost;
    ++devtools_packets_;
    if (!writer_->PostTask(
        FROM_HERE, base::BindOnce(&Session::WriteDevTools,
                                  base::WrapRefCounted(this),
                                  std::move(packet), cost))) {
      devtools_bytes_ -= cost;
      --devtools_packets_;
      return false;
    }
    return true;
  }

  void WriteDevTools(DevToolsPacket packet, size_t cost) {
    const auto deadline = base::TimeTicks::Now() + base::Seconds(5);
    auto cancelled = [&packet] {
      return packet.cancelled && packet.cancelled->data.IsSet();
    };
    bool success = !devtools_writer_failed_.IsSet();
    if (success && packet.event == "devtools") {
      int index = 0;
      for (size_t offset = 0; offset < packet.data.size();
           offset += kDevToolsChunkBytes, ++index) {
        if (cancelled()) {
          break;
        }
        const auto data = std::string_view(packet.data).substr(
            offset, kDevToolsChunkBytes);
        const auto frame = DevToolsDataFrame(packet.generation, index,
            offset + data.size() == packet.data.size(), data);
        if (!WriteControlFrame(control_, frame, deadline - base::TimeTicks::Now())) {
          success = false;
          break;
        }
      }
    } else if (success && !cancelled()) {
      success = WriteControlFrame(control_, DevToolsNotice(
          packet.generation, packet.event, packet.data),
          deadline - base::TimeTicks::Now());
    }
    if (!success) {
      devtools_writer_failed_.Set();
    }
    ui_->PostTask(FROM_HERE, base::BindOnce(&Session::WroteDevTools,
        base::WrapRefCounted(this), cost, success));
  }

  void WroteDevTools(size_t cost, bool success) {
    DCHECK_CURRENTLY_ON(content::BrowserThread::UI);
    devtools_bytes_ -= cost;
    --devtools_packets_;
    if (!success) {
      devtools_->Reset();
    }
  }

  void HandleFrame(std::optional<std::string> frame) {
    DCHECK_CURRENTLY_ON(content::BrowserThread::UI);
    if (closing_ || browser_shutdown::HasShutdownStarted()) {
      return;
    }
    if (frame && devtools_->Handle(*frame)) {
      ReadNext();
      return;
    }
    Handle(frame ? ParseControlCommand(*frame) : std::nullopt);
  }

'''


def ui_lifetime(source, once):
    source = once(source, '#include "base/memory/ref_counted.h"',
                  '#include "base/memory/ref_counted.h"\n'
                  '#include "base/memory/ref_counted_delete_on_sequence.h"')
    source = once(source, 'class Session : public base::RefCountedThreadSafe<Session> {',
                  'class Session : public base::RefCountedDeleteOnSequence<Session> {')
    source = once(source, '      : control_(std::move(control)),',
                  '      : base::RefCountedDeleteOnSequence<Session>(\n'
                  '            base::SingleThreadTaskRunner::GetCurrentDefault()),\n'
                  '        control_(std::move(control)),')
    return once(source, '  friend class base::RefCountedThreadSafe<Session>;',
                '  friend class base::RefCountedDeleteOnSequence<Session>;\n'
                '  friend class base::DeleteHelper<Session>;')


def apply(source, once):
    source = once(source, '#include <optional>',
                  '#include <memory>\n#include <optional>')
    source = once(source, '#include "chrome/browser/browser_process.h"',
                  '#include "chrome/browser/browser_process.h"\n'
                  '#include "chrome/browser/cm_browser_devtools.h"')
    source = once(source, '#include "base/task/single_thread_task_runner.h"',
                  '#include "base/task/sequenced_task_runner.h"\n'
                  '#include "base/task/single_thread_task_runner.h"')
    source = once(source, '''        ui_(base::SingleThreadTaskRunner::GetCurrentDefault()) {}''',
                  '''        ui_(base::SingleThreadTaskRunner::GetCurrentDefault()),
        writer_(base::ThreadPool::CreateSequencedTaskRunner(
            {base::MayBlock(), base::TaskPriority::USER_VISIBLE,
             base::TaskShutdownBehavior::CONTINUE_ON_SHUTDOWN})) {
    devtools_ = std::make_unique<DevToolsBridge>(profile_, base::BindRepeating(
        &Session::QueueDevToolsPacket, base::Unretained(this)));
  }''')
    source = once(source, '''    auto command = frame ? ParseControlCommand(*frame) : std::nullopt;
    ui_->PostTask(FROM_HERE, base::BindOnce(&Session::Handle,
                                         base::WrapRefCounted(this),
                                         std::move(command)));''',
                  '''    ui_->PostTask(FROM_HERE, base::BindOnce(&Session::HandleFrame,
                                         base::WrapRefCounted(this),
                                         std::move(frame)));''')
    source = once(source, '  void Handle(std::optional<ControlCommand> command) {',
                  METHODS + '  void Handle(std::optional<ControlCommand> command) {')
    source = once(source, '''    if (!command) {
      chrome::ExitIgnoreUnloadHandlers();''',
                  '''    if (!command) {
      devtools_->Reset();
      chrome::ExitIgnoreUnloadHandlers();''')
    source = once(source, '    closing_ = true;',
                  '    closing_ = true;\n    devtools_->Reset();')
    source = once(source, '''  const scoped_refptr<base::SingleThreadTaskRunner> ui_;''',
                '''  const scoped_refptr<base::SingleThreadTaskRunner> ui_;
  const scoped_refptr<base::SequencedTaskRunner> writer_;
  std::unique_ptr<DevToolsBridge> devtools_;
  size_t devtools_bytes_ = 0;
  size_t devtools_packets_ = 0;
  base::AtomicFlag devtools_writer_failed_;''')
    return ui_lifetime(source, once)
