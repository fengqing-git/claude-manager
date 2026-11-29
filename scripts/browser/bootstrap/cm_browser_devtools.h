// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#ifndef CHROME_BROWSER_CM_BROWSER_DEVTOOLS_H_
#define CHROME_BROWSER_CM_BROWSER_DEVTOOLS_H_

#include <map>
#include <memory>
#include <set>
#include <string>
#include <string_view>

#include "base/files/file_path.h"
#include "base/functional/callback.h"
#include "base/memory/weak_ptr.h"
#include "chrome/common/cm_browser_devtools_wire.h"

namespace cm_browser {

class DevToolsBridge {
 public:
  using Output = base::RepeatingCallback<bool(DevToolsPacket)>;
  DevToolsBridge(base::FilePath profile, Output output);
  ~DevToolsBridge();
  bool Handle(std::string_view frame);
  void Reset();

 private:
  class Client;
  void Attach(const std::string& generation);
  void Detach(const std::string& generation, std::string_view reason);
  void ScheduleDetach(const std::string& generation, std::string reason);
  void Reply(const std::string& generation, std::string_view reason);
  void Message(const std::string& generation, std::string_view message);
  size_t Buffered() const;

  const base::FilePath profile_;
  const Output output_;
  std::map<std::string, std::unique_ptr<Client>> clients_;
  std::set<std::string> generations_;
  base::WeakPtrFactory<DevToolsBridge> weak_factory_{this};
};

}  // namespace cm_browser

#endif
