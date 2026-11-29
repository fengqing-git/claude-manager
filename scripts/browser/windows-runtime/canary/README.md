# WebRTC loopback 封包測試工具

此 fixture 只監聽本機 `127.0.0.1`、`::1` 的隨機 TCP／UDP port，使用每輪新產生的測試憑證驗證 TURN Allocate。它會回覆 401 challenge 與已驗證的 508，永不建立 relay，也不連到其他主機；它不是正式 TURN server。

訊息長度、attribute padding、HMAC、FINGERPRINT 依 [RFC 8489](https://www.rfc-editor.org/info/rfc8489/)；Allocate 拒絕語義參考 [RFC 8656](https://www.rfc-editor.org/info/rfc8656/)。HMAC 使用 [RFC 5769 §2.4](https://www.rfc-editor.org/rfc/rfc5769.html#section-2.4) 的公開向量驗證，該向量不是應用程式憑證；fixture 的 legacy MD5／HMAC-SHA1 僅用於此 loopback protocol 測試。

執行本機檢查：

```sh
python3 -B -m unittest discover -s scripts/browser/windows-runtime/canary -p 'test_*.py' -v
node --check scripts/browser/windows-runtime/canary/turn_probe.js
```

目前本機 9 項測試通過，包含實際 IPv4／IPv6 TCP／UDP、TCP 分片、錯誤憑證、超長資料截斷標記與停止收尾。Windows 只對較早的凍結版本真正執行 8 項；其來源、handles／threads／clients 收尾與範圍限制記在私有倉庫的收據，不可把新版第 9 項或後續修正算成已在 Windows 通過。

封包紀錄保留完整合法 STUN frame 的 SHA、型別及 attribute 長度；USERNAME／REALM／NONCE／MESSAGE-INTEGRITY 等值會在 payload 副本中清零。超過接收上限的資料只記 `captured_bytes`、`sha256_of_capture` 與 `possibly_truncated`，不把前綴雜湊當成完整 datagram；若 Windows `WSAEMSGSIZE` 未提供捕獲內容，改記 `capture_unavailable` 與 native error，不虛構 bytes 或雜湊。TCP 另記 accepted connections，避免把沒有應用層資料的 TCP 連線誤判為沒有連網。

`turn_probe.js` 只呼叫原生 WebRTC，不改寫網頁指紋或瀏覽器 API。其 8 秒 timer 僅限制 ICE gathering 等待；上層 private CDP deadline 及專用程序收尾負責整體上限。

`scripts/browser/gate/rtc_diagnostic.py` 可使用真正 macOS gate Core 執行正對照。它不是 OS 封鎖測試：UDP 可由 WebRTC 原生路徑直接到達，IPv4 TCP 可能經自訂 socket factory／測試 broker；兩者必須分開判讀。未被實際行使的 IPv6 TCP 不算封鎖通過，HTTP／代理恢復也不代替 WebRTC 或 DNS 封包證據。

真實平台驗收必須先證明接收器與原生瀏覽器路徑有效，再比較受保護 Core 的封包與 broker 訊號，並保留原生 sandbox、自有程序收尾與未受保護正對照。fixture 或唯讀 WFP 規則檢查不能取代此步。
