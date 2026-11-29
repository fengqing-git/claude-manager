# Windows Rust harness

只驗證 `spikes/browser` 的 Windows 私有設定、既有 Rust 測試與 CLI 通道；不接入產品，不啟動 Chromium，也不作為 WFP、Claude 或完整瀏覽器驗收。

## 完成條件

- 使用官方 stable Rust 1.99.0 的實際 Windows binary，逐檔核對官方元件與 SHA-256；不使用 rustup shim 或 Chromium 的 nightly Rust。
- 真正執行 3 個 Windows config 測試及完整 26 個測試，格式、Clippy 與 doc 各自保留 exit code、原始 log 及零項測試摘要。
- CLI 經同步匿名 stdin/stdout 執行；測試 parent 將 Windows 私有 overlapped NPFS endpoint 轉送至這兩條管道，收到回應後送 EOF，確認正常退出與本次 Job 程序歸零。
- 只有生成的 loopback SOCKS mock，驗證帳密認證、DNS、CONNECT、二進位 read/write/close；mock 不連外，也不使用真實帳號或代理資料。
- 設定檔、來源 manifest、Rust binary 的 hash 與 ACL 在執行前後一致；保留失敗，不改寫為成功。

## 範圍與來源

遠端工作只位於既有 owner-only build root 的 `rust-harness/<uuid>/`；計入來源建置與 runtime roots 的同一個 fresh-stat 容量限制。來源明列 root Cargo、harness 與 `cm-netstack`、`cm-platform`、`cm-model` 的必要檔案；`cargo vendor --offline --locked` 產生專用副本，不包含 profiles、秘密或整個 repository。

`snapshot.py`、`source_unpack.py` 拒絕連結、路徑穿越、Windows 裝置名稱、大小寫別名及超量輸入。工具鏈只抽取官方 archive 的 `bin/`、`lib/`，不執行安裝器；工作環境只在 child 設定精確工具路徑，清除繼承的 wrapper、runner、linker、Rust flags 與 registry override，不變更全域環境。

`harness_job.cc` 使用明確三個標準 I/O HANDLE 白名單，child suspended 後放入本次 kill-on-close Job，再以 BelowNormal 執行。Cargo 限 1 job、target 限 2 GiB、log 限 64 MiB；每階段檢查 RAM、CPU 與同一 aggregate guard。timeout 結果與正常完成分開，沒有使用 PID 樹終止。

## 檔案

| 檔案 | 用途 |
| --- | --- |
| `snapshot.py` / `source_unpack.py` | 嚴格來源與 offline vendor 副本 |
| `prepare.py` / `transport.py` | 本次專用根、既有 SSH 連線與 hash 檢查 |
| `rust_toolchain.py` | 官方 manifest、元件與實際版本 |
| `harness_context.py` / `harness_environment.py` | owner marker、容量與私有 child 環境 |
| `harness_run.py` / `harness_job.cc` | 真正 Cargo 檢查與 kernel Job 收尾 |
| `private_config.py` | 只建立新的 owner-protected 設定檔 |
| `stdio_bridge.py` / `stdio_probe.py` | 私有 NPFS 與同步 Rust stdio 往返 |
| `mock_socks.py` | 僅 loopback 的 authenticated SOCKS/DNS fixture |

Windows NPFS 與 ACL 讀取沿用本任務 `windows-runtime/win_api.py`、`win_file.py` 的 hash 固定副本。`stdio_bridge` 仍是診斷 parent，不是產品 daemon。

本機單元檢查：

```sh
python3 -m unittest discover -s scripts/browser/windows-harness -p 'test_*.py'
```

真機 raw receipt、log、來源與工具歷史保留在 `.build/<uuid>/` 及對應遠端 owner-only 根。摘要留在私有倉庫，完整失敗歷史與未執行項目不省略。
