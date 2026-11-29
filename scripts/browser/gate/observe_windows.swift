// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

import CoreGraphics
import Foundation

let allowed = Set(CommandLine.arguments.dropFirst().compactMap(Int.init))
let all = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements],
                                    kCGNullWindowID) as? [[String: Any]] ?? []
let own = all.compactMap { row -> [String: Any]? in
  guard let pid = row[kCGWindowOwnerPID as String] as? Int,
        allowed.contains(pid),
        let identifier = row[kCGWindowNumber as String] as? Int else { return nil }
  return ["pid": pid, "id": identifier,
          "layer": row[kCGWindowLayer as String] ?? -1,
          "bounds": row[kCGWindowBounds as String] ?? [:]]
}
let data = try JSONSerialization.data(withJSONObject: own, options: [.sortedKeys])
print(String(decoding: data, as: UTF8.self))
