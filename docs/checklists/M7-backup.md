# M7 設定備份與還原檢查清單

用模擬執行環境走過 `cm backup create`、`inspect`、`restore`：建立備份、以 age 解密、重設資料後還原、重複還原、帳號執行中拒絕還原、互動式輸入密碼。

- 所有步驟都在**暫時的家目錄**與**暫時的資料夾**（`CM_HOME`）裡進行，不會動到你真正的設定。
- `CM_SECRETS=memory` 讓背景服務把代理伺服器帳密放在記憶體，**完全不碰鑰匙圈**；背景服務停止後帳密就消失，正好模擬「重設後只剩備份」。這個設定只在開發版且含模擬執行環境時有效，其他情況一律使用鑰匙圈。
- debug build 沒有最佳化 scrypt，每次加密或解密約需 10–15 秒（`restore` 會先檢視再還原，所以約 25 秒）；release build 約 0.3 秒。
- 指令都在 repo 根目錄執行。
- 2026-10-14 已用 debug build 跑過第 1–9 節，結果都符合下列描述；其中第 3 節改用 age crate 解密（見該節），第 7 節以虛擬終端機（pty）腳本代替手動輸入。

## 準備

在原本的終端機執行：

```sh
cargo build -p cm-daemon -p cm-cli --features cm-daemon/fake
export REPO="$PWD" BIN="${CARGO_TARGET_DIR:-$PWD/target}/debug"
export M7_HOME=$(mktemp -d -t m7home) CM_HOME=$(mktemp -d -t m7data) M7_FILES=$(mktemp -d -t m7files)
export M7_PROJECT="$REPO/target/m7-project"
mkdir -p "$M7_PROJECT/app" "$M7_PROJECT/docs"
```

接著開一個只用暫時家目錄的 shell，第 1–9 節都在這個 shell 裡執行：

```sh
env HOME="$M7_HOME" PATH="$BIN:/usr/bin:/bin:/usr/sbin:/sbin" CM_HOME="$CM_HOME" CM_PROFILE=dev \
  CM_RUNTIME=fake CM_SECRETS=memory M7_FILES="$M7_FILES" M7_PROJECT="$M7_PROJECT" REPO="$REPO" zsh -f
```

## 1. 建立要備份的設定

```sh
printf 'proxy-pass-7731\n' | cm proxy add tokyo 127.0.0.1:1080 --user alice
cm proxy add osaka 127.0.0.1:1081
cm create Work --proxy tokyo && cm create Home --proxy osaka && cm create Temp --proxy osaka
cm delete Temp --confirm claude3
cm folder add "$M7_PROJECT/app" --account Work --account Home
cm folder add "$M7_PROJECT/docs" --account Home
cm config set idle-stop-minutes 45
cm list; cm proxy list; cm folder list
grep -h 'kept in memory' "$CM_HOME"/logs/*.log
```

- [ ] 帳號只有 `claude1`（Work）與 `claude2`（Home）；`claude3` 已刪除，所以下一個 slot 是 4。
- [ ] tokyo 的「密碼」欄是「有」，osaka 是「無」；兩個共用資料夾都是「正常」。
- [ ] log 有一行 `proxy credentials are kept in memory only (CM_SECRETS=memory)`。

## 2. 建立備份

```sh
printf 'm7 backup passphrase\nm7 backup passphrase\n' | cm backup create "$M7_FILES/settings.cmbackup"
stat -f '%Sp' "$M7_FILES/settings.cmbackup"; head -c 60 "$M7_FILES/settings.cmbackup" | strings
printf 'm7 backup passphrase\n' | cm backup inspect "$M7_FILES/settings.cmbackup"
printf 'not the passphrase\n' | cm backup inspect "$M7_FILES/settings.cmbackup"; echo $?
cm backup create "$M7_FILES/settings.cmbackup" </dev/null; echo $?
printf 'short\nshort\n' | cm backup create "$M7_FILES/short.cmbackup"; echo $?
```

- [ ] 建立後顯示「已將備份儲存到 …/settings.cmbackup。」，以及備份時間、`claude1 Work tokyo`、`claude2 Home osaka`、「代理伺服器：2 個，含使用者名稱與密碼」、「共用資料夾：2 個」。
- [ ] 權限是 `-rw-------`；檔頭是 `age-encryption.org/v1` 與 `-> scrypt <salt> 18`。
- [ ] `inspect` 顯示同樣的摘要；密碼錯誤時顯示「錯誤：備份密碼不正確」，離開碼 `125`。
- [ ] 檔案已存在時，不會先問密碼，直接顯示「「…/settings.cmbackup」已經存在」與「若要取代它，請加上 --overwrite。」，離開碼 `125`。
- [ ] 太短的密碼顯示「備份密碼太短」與「請至少使用 12 個字元。」，離開碼 `125`，也沒有產生 `short.cmbackup`。

## 3. 用 age 解密

需要 [age](https://age-encryption.org) 命令列工具（例如 `brew install age`）：

```sh
age --decrypt "$M7_FILES/settings.cmbackup" | python3 -m json.tool | head -40
```

- [ ] 輸入 `m7 backup passphrase` 後，看到 `"format": "cm-backup"`、`"version": 1`、`"nextSlot": 4`，tokyo 的 `credentials` 是 `alice` 與 `proxy-pass-7731`，`preferences` 裡沒有 `shortcuts`。
- 2026-10-14 那次執行時這台 Mac 沒有安裝 age CLI，改用只依賴 age crate 0.11.5 的小程式（`age::Decryptor` 加 `age::scrypt::Identity`）解開，結果同上；自動化測試 `backups_are_age_files_holding_the_settings` 也是這樣驗證。

## 4. 重設後還原

```sh
cm daemon stop --force
rm -rf "$CM_HOME" && mkdir "$CM_HOME"
cm list
printf 'm7 backup passphrase\n' | cm backup restore "$M7_FILES/settings.cmbackup"; echo $?
printf 'm7 backup passphrase\n' | cm backup restore "$M7_FILES/settings.cmbackup" --yes
cm list; cm proxy list; cm folder list; cm config get idle-stop-minutes
cm create Later --proxy osaka
```

- [ ] 重設後「還沒有帳號」。
- [ ] 沒有終端機又沒加 `--yes` 時，顯示「若要不經詢問直接還原，請加上 --yes。」，離開碼 `125`。
- [ ] 加上 `--yes` 後先顯示摘要，再顯示「已從備份還原設定。」，Work 與 Home 都標示「新帳號」，最後提示新帳號第一次啟動時會自動設定 Linux。
- [ ] `claude1`、`claude2` 回來了，tokyo 的密碼欄是「有」，兩個資料夾都是「正常」，`idle-stop-minutes` 是 `45`。
- [ ] 新建的帳號是 `claude4`：還原後 slot 3 不會被重複使用。

## 5. 再還原一次

```sh
cm list --json > "$M7_FILES/before.json"
printf 'm7 backup passphrase\n' | cm backup restore "$M7_FILES/settings.cmbackup" --yes
cm list --json > "$M7_FILES/after.json"
python3 -c 'import json,sys; a,b=(json.load(open(p)) for p in sys.argv[1:]); print([v["instance"] for v in a]==[v["instance"] for v in b])' "$M7_FILES/before.json" "$M7_FILES/after.json"
```

- [ ] 這次所有帳號的說明都是「—」（不是新帳號），也沒有改名或換 slot。
- [ ] 印出 `True`：帳號設定完全沒變。

## 6. 帳號執行中時拒絕還原

```sh
cm start Work
printf 'm7 backup passphrase\n' | cm backup restore "$M7_FILES/settings.cmbackup" --yes; echo $?
cm stop Work
```

- [ ] 顯示「Claude Manager 正在忙」與「請先用 `cm stop --all` 停止所有帳號，再重新還原。」，離開碼 `125`，設定沒有改變。

## 7. 在終端機裡互動

這一節要在真正的終端機裡手動輸入（密碼不會顯示在畫面上）：

```sh
cm backup create "$M7_FILES/second.cmbackup"
cm backup restore "$M7_FILES/settings.cmbackup"
cm backup restore "$M7_FILES/settings.cmbackup"
```

- [ ] 建立時先輸入 `short`：顯示「備份密碼太短」後重新詢問；接著兩次輸入不同的密碼：顯示「兩次輸入的密碼不一樣。」後重新詢問；第三次正確輸入後完成。三次都打錯會以離開碼 `125` 結束。
- [ ] 第一次還原先輸入錯誤的密碼：顯示「備份密碼不正確」後重新詢問；輸入正確密碼後顯示摘要並問「要還原這些設定嗎？…[y/N]」，回答 `n`，離開碼 `125`。
- [ ] 第二次還原回答 `y`，顯示「已從備份還原設定。」。
- [ ] 整個過程中，畫面上沒有出現任何一個密碼。

## 8. 不存在的共用資料夾

```sh
rmdir "$M7_PROJECT/docs"
printf 'm7 backup passphrase\n' | cm backup restore "$M7_FILES/settings.cmbackup" --yes
cm folder list
mkdir "$M7_PROJECT/docs"
```

- [ ] 還原結果列出「這些共用資料夾目前還不能使用：」，`…/m7-project/docs` 是「不存在」。
- [ ] `cm folder list` 中 `docs` 是「不存在」，`app` 仍是「正常」。

## 9. log 裡沒有密碼

```sh
grep -c -e 'proxy-pass-7731' -e 'm7 backup passphrase' -e 'not the passphrase' "$CM_HOME"/logs/*.log
grep -h 'backup' "$CM_HOME"/logs/*.log
```

- [ ] 第一行印出 `0`。
- [ ] 看得到 `restored a backup` 的紀錄（含帳號、代理伺服器與資料夾的數量），沒有任何密碼。

## 清除

```sh
cm daemon stop --force
exit        # 離開暫時的 shell
rm -rf "$M7_HOME" "$CM_HOME" "$M7_FILES" "$M7_PROJECT"
```

## 自動化檢查

```sh
cargo fmt -p cm-model -p cm-proto -p cm-store -p cm-platform -p cm-client -p cm-daemon -p cm-cli -- --check
cargo clippy -p cm-model -p cm-proto -p cm-store -p cm-platform -p cm-client -p cm-daemon -p cm-cli --all-targets --features cm-daemon/fake -- -D warnings
cargo test -p cm-model -p cm-proto -p cm-store -p cm-platform -p cm-client -p cm-daemon -p cm-cli --features cm-daemon/fake
```

- [ ] 三個指令都通過。備份相關的測試在 `crates/cm-daemon/tests/{backup,restore,backup_secrets}.rs`、`crates/cm-store/tests/restore.rs`、`crates/cm-cli/tests/backup.rs`，以及 `crates/cm-daemon/src/backup/` 的單元測試。
- [ ] `backup_secrets` 會擷取背景服務所有層級的 log，確認備份密碼與代理伺服器帳密不會出現在 log 或任何錯誤訊息裡。
