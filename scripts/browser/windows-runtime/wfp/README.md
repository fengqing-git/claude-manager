# Core 專用 WFP 診斷

只準備這次 Chromium Core 的隔離驗證，不修改產品、舊的 WFP fixture 或現有 provider／規則。沒有真實 Core runtime export 時不建立安裝計畫，也不安裝指向假 Core 的規則。

`../core_wfp_plan.py` 要求實體 staging manifest、逐檔驗證及真正來源 compile/test/export 收據，僅選 `core/` 的全部 `.exe`；Rust broker、Python、控制器與既有 App 都不在範圍。每個執行檔使用六條 exact AppID block filter，涵蓋 IPv4／IPv6 的 connect、receive/accept、listen；不加入協定、目的地或連接埠例外。

每次計畫有新的 sublayer 與全部 filter GUID，不掛產品 provider。非 dynamic engine session 加 persistent 物件，使控制器結束不撤銷隔離；新增後在同 transaction 內逐條讀回，全部正確才 commit，另以新程序驗證。這依循 [Microsoft WFP 物件生命週期與 transaction 契約](https://learn.microsoft.com/en-us/windows/win32/fwp/object-management)，實際 Core 的封包結果仍待驗證。

原生控制器獨立驗證 owner-protected manifest、精確 managed root、完整 `.exe` inventory、路徑與名稱排除、全域唯一非零 GUID、固定來源 receipt 與 staging hash，以及每個檔案同一個唯讀 handle 的 file ID／size／SHA-256。AppID 會重新呼叫 [FwpmGetAppIdFromFileName0](https://learn.microsoft.com/en-us/windows/win32/api/fwpmu/nf-fwpmu-fwpmgetappidfromfilename0) 比對；status/remove 不接受其他規則、物件種類碰撞或不同 filter 欄位。

移除只刪這份計畫的 GUID，且先驗全部 scope；若同一 Core image path 仍有程序或同名候選無法安全查詢，便保留規則並回報。只使用持有的 query process handle，不推測 ParentPID、不送程序訊號、不更改服務。請保留 Core、計畫與來源證據，直到 remove 與 status-clear 均成功。

啟動前的 `core_protection.py` 會比對完整實體 Core、來源收據與每個可執行檔，再呼叫實際原生 inspector 讀取這些固定 GUID。v2 計畫固定 console SID；只有新建的 filter／sublayer 加入該 SID 的 `FWPM_ACTRL_READ`，不授予修改或刪除權，不變更全域 BFE engine ACL。Limited token 的 inspector 只讀這組物件，不開啟需要額外全域權限的 read transaction；安裝、移除及管理員查核仍使用 transaction。這個權限區分依據 [Microsoft WFP Access Control](https://learn.microsoft.com/en-us/windows/win32/fwp/access-control)。

`run_protected_runtime.py` 在互動任務前安裝規則，將只能讀取的 admission 與 inspector 寫入 SSH owner 保護的 runtime 根目錄；每次 `NativeRuntime.spawn` 都必須通過即時查核。外層即使準備逾時也嘗試清理；若 native remove 無法確認 Core 已退出，就保留拒絕規則並回報失敗。此路徑仍等待真實 Core build 完成後的 Windows 執行驗證。

## 可執行檢查

```sh
python3 -m unittest discover -s scripts/browser/windows-runtime -p 'test_core_wfp_plan.py' -v
```

`build_probe.py` 只能在既有 owned Rust root 的新 `state/wfp-<uuid>/` 執行，使用固定 Clang／SDK，Cargo 以外的這次編譯為一個低優先序 compiler job；受同一 aggregate guard 與 64 MiB fixture 上限。它只編譯並執行 `wfp-controller.exe self-test`，不呼叫 install：驗證實際 AppID／檔案身分、manifest／filter 正反例、非 dynamic BFE session 及唯讀 transaction，建立 WFP 物件數必須為 0。

2026-10-26 的第三輪已真正完成 `/W4 /WX` 編譯與唯讀 self-test：7 個 plan／7 個 filter 正反例、實際 AppID、同一執行檔的 hash／size／FILE_ID_INFO 與 Python 一致；WFP 物件新增 0。來源 manifest SHA-256 為 `0551a54a578c790a7f6d98eb1bf0c1140e4032cbe8cc14924cef58451e74b13d`，使用既有已驗 private Kernel Job 包住 600 秒上限的單 job 編譯；前兩輪 signed HRESULT 比較拒絕及 180 秒 deadline 均保留，三個專用目錄的程序已自然歸零。

真正 Core 的正常 HTTPS、Rust IPC、代理／IPC 中斷恢復、UDP／IPv6／WebRTC／委派 DNS 與出口封包證據，皆不由這些離線或唯讀檢查代替。目前仍為 `core_runtime_gate=not_run`、`packet_containment=not_verified`。
