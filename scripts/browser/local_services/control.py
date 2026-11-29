"""Acknowledge policy updates after the network and every live renderer apply."""

PATHS = ("chrome/browser/cm_browser_control.cc",)


def apply(path, source, once):
    if path not in PATHS:
        raise ValueError("Unknown local-service control source: " + path)
    source = once(source, '#include "chrome/browser/cm_browser_control.h"',
                  '#include "chrome/browser/cm_browser_control.h"\n'
                  '#include "chrome/browser/cm_browser_local_services.h"\n'
                  '#include "chrome/common/cm_browser_local_service_wire.h"')
    source = source.replace('"devtools":1}', '"devtools":1,"local_services":1}')
    source = once(source, "    if (frame && devtools_->Handle(*frame)) {\n",
                  "    if (frame) {\n"
                  "      auto local = ParseLocalServiceCommand(*frame);\n"
                  "      if (local) {\n"
                  "        UpdateLocalServices(std::move(*local));\n"
                  "        return;\n"
                  "      }\n"
                  "    }\n"
                  "    if (frame && devtools_->Handle(*frame)) {\n")
    source = once(source, "  void Handle(std::optional<ControlCommand> command) {\n",
                  '''  void UpdateLocalServices(LocalServiceCommand command) {
    if (command.id <= local_policy_id_ ||
        command.snapshot.revision <=
            net::cm_local_services::CurrentPolicy().Read().revision) {
      Handle(std::nullopt);
      return;
    }
    local_policy_id_ = command.id;
    auto* manager = g_browser_process ? g_browser_process->profile_manager() : nullptr;
    auto* profile = manager ? manager->GetProfileByPath(profile_) : nullptr;
    if (!profile) { Handle(std::nullopt); return; }
    const auto revision = command.snapshot.revision;
    ApplyLocalServicesPolicy(
        profile, std::move(command.snapshot),
        base::BindOnce(&Session::LocalServicesApplied, base::WrapRefCounted(this),
                       command.id, revision));
  }

  void LocalServicesApplied(uint32_t id, uint32_t revision, bool applied) {
    if (closing_) { return; }
    if (!writer_->PostTask(
            FROM_HERE, base::BindOnce(&Session::WriteLocalServicesReply,
                                      base::WrapRefCounted(this),
                                      LocalServiceReply(id, revision, applied), applied))) {
      Handle(std::nullopt);
    }
  }

  void WriteLocalServicesReply(std::string frame, bool applied) {
    const bool written = !devtools_writer_failed_.IsSet() &&
        WriteControlFrame(control_, frame, base::Seconds(5));
    if (!written) { devtools_writer_failed_.Set(); }
    ui_->PostTask(FROM_HERE, base::BindOnce(&Session::LocalServicesReplied,
                                           base::WrapRefCounted(this),
                                           written && applied));
  }

  void LocalServicesReplied(bool applied) {
    if (applied) { ReadNext(); }
    else { Handle(std::nullopt); }
  }

  void Handle(std::optional<ControlCommand> command) {
''')
    source = once(source, "    if (!command) {\n      devtools_->Reset();\n",
                  "    if (!command) {\n"
                  "      net::cm_local_services::CurrentPolicy().Revoke();\n"
                  "      devtools_->Reset();\n")
    return once(source, "  bool closing_ = false;\n",
                "  uint32_t local_policy_id_ = 0;\n  bool closing_ = false;\n")
