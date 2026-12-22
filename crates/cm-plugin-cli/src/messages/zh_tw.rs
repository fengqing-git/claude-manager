//! Traditional Chinese (Taiwan).

use super::{Args, Ui, open_scopes};
use crate::report::Finding;

pub(super) fn ui(key: Ui) -> &'static str {
    match key {
        Ui::Error => "錯誤",
        Ui::Warning => "警告",
        Ui::Ignored => "已忽略",
        Ui::Passed => "{plugin}：沒有發現問題。",
        Ui::Fetched => "{plugin}：相依套件已下載到 {file}。",
        Ui::Built => "{plugin}：編譯完成。",
        Ui::Packed => "{plugin}：打包完成。",
        Ui::Zipped => "{plugin}：原始碼已壓縮成 zip。",
        Ui::Problems => "有 {count} 個問題要先修正。",
        Ui::Stopped => "cm-plugin 沒能完成，原因見上方。",
        Ui::Log => "最後的輸出：",
        Ui::Component => "元件",
        Ui::Package => "套件",
        Ui::Source => "原始碼 zip",
        Ui::Dependencies => "相依套件",
        Ui::Made => "{size}, SHA-256 {sha256}",
        Ui::SdkHash => "SDK 內容雜湊 {hash}（cm-sdk/ 裡有 {files} 個檔案）",
        Ui::LeftOut => "不列入原始碼：{names}",
        Ui::AndMore => " 和其他 {count} 項",
        Ui::Tools => "使用的工具：{tools}",
    }
}

fn character(a: &Args<'_>) -> String {
    let what = match a.get("kind") {
        "line_break" => "換行字元",
        "control" => "控制字元",
        "zero_width" => "零寬字元",
        "bidirectional" => "會改變文字方向的字元",
        "byte_order_mark" => "位元組順序標記 BOM",
        "tag" => "看不見的標籤字元",
        _ => "看不見的字元",
    };
    format!(
        "第 {} 個字元是{what}（{}）",
        a.get("column"),
        a.get("character")
    )
}

fn folder_of(a: &Args<'_>) -> Option<&'static str> {
    let pointer = a.pointer();
    if pointer.starts_with("/icon") || pointer.starts_with("/screenshots") {
        Some("assets/")
    } else if pointer.starts_with("/ui/") {
        Some("ui/")
    } else if pointer.starts_with("/account/skills") {
        Some("skills/")
    } else if pointer.starts_with("/account/commands") {
        Some("commands/")
    } else if pointer.starts_with("/account/agents") {
        Some("agents/")
    } else {
        None
    }
}

fn file_types(a: &Args<'_>) -> &'static str {
    let pointer = a.pointer();
    if pointer.starts_with("/icon") {
        ".png 或 .svg 檔案"
    } else if pointer.starts_with("/screenshots") {
        ".png、.jpg、.jpeg 或 .webp 檔案"
    } else if pointer.starts_with("/description") {
        "Markdown（.md）檔案"
    } else if pointer.starts_with("/build") {
        ".ts、.mts、.js 或 .mjs 檔案"
    } else if pointer.starts_with("/ui/") {
        ".html 檔案"
    } else if pointer.starts_with("/account/skills") {
        "skills/<名稱>/SKILL.md 這樣的路徑"
    } else {
        "Markdown（.md）檔案"
    }
}

fn account_kind(kind: &str) -> &str {
    match kind {
        "skill" => "技能",
        "command" => "指令",
        "agent" => "子代理",
        other => other,
    }
}

fn svg(a: &Args<'_>) -> String {
    let name = a.get("name");
    let why = match a.get("rule") {
        "too_large" => "檔案超過 256 KiB".to_owned(),
        "too_deep" => "元素巢狀超過 64 層".to_owned(),
        "not_utf8" => "內容不是 UTF-8 文字".to_owned(),
        "malformed" => "不是格式正確的 XML".to_owned(),
        "declaration" => "裡面有 DOCTYPE、CDATA 或處理指令；檔案開頭只能有 <?xml version=\"1.0\" encoding=\"UTF-8\"?>".to_owned(),
        "reference" => "裡面有實體或字元參照（&…;）".to_owned(),
        "root" if name.is_empty() => "根元素不是 <svg xmlns=\"http://www.w3.org/2000/svg\">".to_owned(),
        "root" => format!("`{name}` 不能出現在這裡：根元素必須是 <svg xmlns=\"http://www.w3.org/2000/svg\">，命名空間也只能寫在它上面"),
        "element" => format!("不允許 <{name}>（script、style、image、text、連結和動畫都不行）"),
        "attribute" => format!("不允許屬性 `{name}`（style、class、事件處理器和編輯器加的屬性都不行）"),
        "value" => format!("`{name}` 的值不符規定：參照只能指向這個檔案裡的 #id，其他值只能用英文字母、數字、空格和 #.,+-_%()"),
        "text" => "<title> 和 <desc> 以外有文字，或有不允許的字元".to_owned(),
        other => other.to_owned(),
    };
    format!(
        "SVG 圖示只能是單純的圖形，這個檔案不符合：{why}。請用 SVGO 等工具最佳化，或改用 1024 × 1024 的 PNG。"
    )
}

pub(super) fn finding(f: &Finding) -> Option<String> {
    let a = Args(f);
    let at = a.at();
    let text = match f.code {
        "too_large" if a.has("found") => format!(
            "cm-plugin.json 有 {} 位元組，超過上限 {} 位元組（64 KiB）。",
            a.get("found"),
            a.get("max")
        ),
        "too_large" => format!(
            "打包後的 zip 會是 {}，商店最多只收 {}。請拿掉大檔案，或把它們縮小。",
            a.size("bytes"),
            a.size("max_bytes")
        ),
        "not_json" => "cm-plugin.json 不是有效的 JSON：整個檔案必須是一個 UTF-8 的 JSON 物件，不能有註解，也不能有多餘的結尾逗號。".to_owned(),
        "duplicate_key" => "cm-plugin.json 的同一個物件裡有重複的欄位。請只保留一個。".to_owned(),
        "wrong_type" if at.is_empty() => "cm-plugin.json 必須是一個 JSON 物件。".to_owned(),
        "wrong_type" if a.has("min") => format!(
            "`{at}` 必須是 {} 到 {} 之間的整數。",
            a.get("min"),
            a.get("max")
        ),
        "wrong_type" => format!("`{at}` 的型別不對。該用字串、數字、true/false、陣列還是物件，請看 docs/plugins.md 裡這個欄位的說明。"),
        "missing" if at.starts_with("summary/") => format!(
            "summary 四種語言都要寫：缺少 `{}`。",
            a.field()
        ),
        "missing" => format!("缺少必填欄位 `{at}`。"),
        "unknown_field" if a.floats_elsewhere() => format!(
            "`{at}` 不是放在視窗裡的頁面（\"where\": \"window\"），不能有 floating。"
        ),
        "unknown_field" => format!(
            "{} 裡有不認得的欄位：{}。請刪除，或檢查是不是拼錯了。",
            if at.is_empty() { "cm-plugin.json".to_owned() } else { format!("`{at}`") },
            a.get("names")
        ),
        "empty" => format!("`{at}` 是空的。請填入內容；如果這個欄位可以不填，就整個拿掉。"),
        "too_many" => format!(
            "`{at}` 有 {} 項，最多只能 {} 項。",
            a.get("found"),
            a.get("max")
        ),
        "too_long" if a.has("bytes") => format!(
            "{} 的大小是 {}，介紹最多只能 64 KiB。",
            a.file(),
            a.size("bytes")
        ),
        "too_long" => format!(
            "`{at}` 有 {} 個字元，最多只能 {} 個。",
            a.get("found"),
            a.get("max")
        ),
        "invalid_characters" if a.has("not_text") => format!("{} 不是 UTF-8 編碼的文字檔。請用 UTF-8 重新儲存。", a.file()),
        "invalid_characters" if f.file.as_deref() == Some(crate::manifest::FILE) => format!(
            "`{at}` 的{}。請刪除這個字元：這裡的文字只能寫成一行，不能有隱藏字元。",
            character(&a)
        ),
        "invalid_characters" => format!(
            "{} 這一行的{}。請刪除這個字元：介紹可以換行、可以有 Tab，但不能有隱藏字元或控制字元。",
            a.file(),
            character(&a)
        ),
        "duplicate" => format!("`{at}` 和前面的項目重複了。每一項只要列一次。"),
        "unsupported_schema" => "schema 必須是 1。".to_owned(),
        "unsupported_api" => "api 必須是字串 \"1\"。".to_owned(),
        "invalid_slug" => "slug 必須是 3–40 個字元，只用小寫英文字母和數字，分段時用單個連字號（-）連接，例如 weather-helper。".to_owned(),
        "invalid_version" => format!("`{at}` 必須是 MAJOR.MINOR.PATCH 格式，例如 1.0.0：每段都是數字，不能有前導 0（例如 01）。"),
        "invalid_kind" => "kind 必須是 \"app\" 或 \"account\"。".to_owned(),
        "invalid_language" => "language 必須是 \"rust\" 或 \"typescript\"。".to_owned(),
        "unknown_locale" => format!(
            "`{at}` 只能用 zh-TW、zh-CN、en 和 ja 這四種語言，請刪除其他的：{}。",
            a.get("names")
        ),
        "invalid_path" => format!(
            "`{at}` 不是商店接受的檔名：必須是不超過 200 位元組的相對路徑，每段名稱只能用英文字母、數字和 _ - . 這三種符號，開頭必須是字母、數字或 _，也不能以 . 結尾。"
        ),
        "wrong_folder" => match folder_of(&a) {
            Some(folder) => format!("`{at}` 必須是 {folder} 裡的檔案。"),
            None => format!("`{at}` 必須是所屬資料夾裡的檔案。"),
        },
        "wrong_file_type" => format!("`{at}` 必須是 {}。", file_types(&a)),
        "unknown_scope" => format!(
            "`{at}` 不是有效的能力。可以用的有：{}。",
            open_scopes()
        ),
        "invalid_host" => format!("`{at}` 不是商店接受的網域：請寫成 api.example.com 這樣的小寫網域，不要加通訊協定（https://）、連接埠、路徑或萬用字元，也不能用 IP 位址。"),
        "unknown_placement" if at.ends_with("/corner") => format!(
            "`{at}` 不是浮動視窗能放的位置。可以用的有：{}。",
            crate::manifest::CORNERS.join(", ")
        ),
        "unknown_placement" => format!(
            "`{at}` 不是頁面能放的位置。可以用的有：{}。",
            crate::manifest::PLACEMENTS.join(", ")
        ),
        "invalid_id" => format!("`{at}` 必須以小寫英文字母開頭，後面最多再接 31 個小寫字母、數字或連字號（-）。"),
        "unknown_category" => format!(
            "`{at}` 不是有效的分類。可以用的有：{}。",
            crate::manifest::CATEGORIES.join(", ")
        ),
        "invalid_package" => "build.rust.package 必須是 Cargo 套件名稱：以字母或 _ 開頭，後面只能用字母、數字、_ 和 -。".to_owned(),
        "build_mismatch" => "build 裡必須剛好有 rust 和 typescript 其中一個，而且要和 language 一致。".to_owned(),
        "not_account_kind" => "只有 kind 是 \"account\" 的插件才能有 account 欄位。".to_owned(),
        "native_needs_rust" => "原生插件必須用 Rust 撰寫。".to_owned(),
        "network_without_domains" => "宣告了 network 能力，network.domains 卻沒有任何網域：請把插件會連線的網域列進去。".to_owned(),
        "missing_file" => format!(
            "`{at}` 指定的 {} 不在插件的資料夾裡。隱藏檔案、編譯好的檔案，以及 target/、node_modules/ 裡的檔案都不算。",
            a.file()
        ),
        "native_not_allowed" => "只有商店官方的開發者才能發布原生插件。".to_owned(),
        "scope_not_allowed" => format!(
            "`{at}` 這項能力只給商店官方開發者的原生插件（清單裡寫了 \"native\": true）。"
        ),
        "min_app_too_low" => format!(
            "宣告了 {} 其中任何一項，`{at}` 就不能低於 {}：更早的 App 會直接安裝，不說明這些能力做什麼。",
            crate::manifest::OFFICIAL_SCOPES.join("、"),
            crate::manifest::OFFICIAL_SCOPES_MIN_APP
        ),
        "invalid_svg" => svg(&a),

        "no_manifest" if a.has("found") => format!(
            "這裡沒有 cm-plugin.json，但有 {}：請到那個資料夾執行 cm-plugin。",
            a.get("found")
        ),
        "no_manifest" => "這個資料夾裡沒有 cm-plugin.json：這是插件的資料夾嗎？".to_owned(),
        "unreadable_file" => format!("無法讀取 {}：{}", a.file(), a.get("error")),
        "folder_missing" => format!("{} 不是資料夾，或者不存在。", a.get("folder")),
        "sdk_missing" => format!("--sdk {}：這個資料夾不存在。", a.get("folder")),
        "not_sdk" => format!(
            "--sdk {}：這不是插件 SDK（裡面既沒有 rust/claude-manager-plugin，也沒有 ts/plugin）。",
            a.get("folder")
        ),
        "unreadable_folder" => format!("無法讀取插件的資料夾：{}", a.get("error")),
        "link" => format!("{} 是符號連結。原始碼裡不能有連結：請把實際的檔案複製進來。", a.file()),
        "unsendable_folder" => format!(
            "{} 是{}，不是插件的資料夾。請選擇放著插件 cm-plugin.json 的那個資料夾。",
            a.get("folder"),
            match a.get("reason") {
                "root" => "磁碟的根目錄",
                "home" => "你的家目錄或它上層的資料夾",
                _ => "系統的資料夾",
            }
        ),
        "secret_file" => format!(
            "{} 看起來存著秘密（金鑰、權杖或密碼），它在插件資料夾裡時什麼都不會送出。請把它移出資料夾，再送一次。",
            a.file()
        ),
        "special_file" => format!("{} 不是一般的檔案或資料夾。請刪除它。", a.file()),
        "bad_path" => format!(
            "{}：這個名稱不能放進 zip（不是 UTF-8、太長，或含有反斜線或控制字元）。請重新命名。",
            a.file()
        ),
        "icon_size" => format!(
            "圖示是 {} 像素，必須是 {size} × {size}。",
            a.get("found"),
            size = a.get("size")
        ),
        "icon_not_png" => "圖示的副檔名是 .png，但內容不是 PNG 圖片。".to_owned(),
        "native_not_supported" => "cm-plugin 還不能編譯原生插件。".to_owned(),
        "compiled_left_out" => format!(
            "{} 是編譯好的程式碼（.wasm、.cwasm、.so、.dylib、.dll 或 .exe），原始碼一律不收這類檔案。它會被排除在外，所以套件裡也不會有它。",
            a.file()
        ),
        "too_many_entries" => format!(
            "共有 {} 個檔案，一個 zip 最多只能放 {} 個。",
            a.get("found"),
            a.get("max")
        ),
        "too_big_uncompressed" => format!(
            "檔案加起來有 {}，解壓縮後最多只能 {}。",
            a.size("bytes"),
            a.size("max_bytes")
        ),

        "account_not_markdown" => format!(
            "{}：skills/、commands/ 和 agents/ 裡只能放 Markdown（.md）檔案。Hook、腳本、程式、.mcp.json 和設定檔一律不收。",
            a.file()
        ),
        "account_undeclared" => format!(
            "{} 沒有在 cm-plugin.json 裡宣告：請把它加進 account.skills（技能要加的是所屬技能的 SKILL.md）、account.commands 或 account.agents，不然就刪除它。",
            a.file()
        ),
        "account_bad_name" => format!(
            "{}：名稱只能用英文字母、數字和 _ - . 這三種符號，開頭必須是字母、數字或 _，每段名稱最多 64 個字元，account/ 底下的完整路徑最多 200 個字元。",
            a.file()
        ),
        "account_too_deep" => format!(
            "{} 的層級太深：account/ 底下最多只能有 {} 層資料夾。",
            a.file(),
            a.get("max")
        ),
        "account_too_many" => format!(
            "skills/、commands/ 和 agents/ 裡共有 {} 個檔案和資料夾，最多只能 {} 個。",
            a.get("found"),
            a.get("max")
        ),
        "account_too_large" => format!(
            "{} 的大小是 {}，每個檔案最多只能 {}。",
            a.file(),
            a.size("bytes"),
            a.size("max_bytes")
        ),
        "account_too_much" => format!(
            "技能、指令和子代理加起來有 {}，總共最多只能 {}。",
            a.size("bytes"),
            a.size("max_bytes")
        ),
        "account_not_text" => format!("{} 不是 UTF-8 編碼的文字檔。請用 UTF-8 重新儲存。", a.file()),
        "markdown_hidden" if a.get("kind") == "byte_order_mark" => "檔案開頭有位元組順序標記（BOM），有些 Windows 編輯器會自動加上。請改存成不含 BOM 的 UTF-8。".to_owned(),
        "markdown_hidden" => format!(
            "這一行的{}。請刪除這個字元：否則 Claude 會讀到沒有人看得見的文字。",
            character(&a)
        ),
        "markdown_shell" => "這一行有 ! 緊接在反引號前面：Claude Code 載入檔案時，會把後面的內容當成 shell 指令執行，就算在程式碼區塊裡也一樣。請換個寫法，例如在 ! 後面加一個空格。".to_owned(),
        "markdown_shell_block" => "這一行用 ```! 或 ~~~! 開始程式碼區塊：Claude Code 會在 shell 裡執行整個區塊。請拿掉 !。".to_owned(),
        "markdown_mention" => "這一行的名稱前面有 @：Claude Code 會把那個檔案讀進對話。請拿掉 @ 直接寫路徑，或在 @ 前面緊接一個字母或數字。".to_owned(),
        "markdown_unclosed" => "這一行用 --- 開始了 front matter，卻沒有結束：請在後面加一行 ---。".to_owned(),
        "markdown_unreadable" => "這一行 front matter 不是單純的 `name: value` 欄位。加引號的名稱、? 鍵、錨點和 {…} 都不接受。".to_owned(),
        "markdown_field" => format!(
            "{kind}的 front matter 不能有 `{name}` 欄位：它可能會開放工具權限或執行程式。可以用的有：{allowed}。",
            name = a.get("name"),
            kind = account_kind(a.get("kind")),
            allowed = a.get("allowed")
        ),

        "no_cargo_toml" => "Rust 插件的資料夾最上層必須有 Cargo.toml。".to_owned(),
        "cargo_workspace_missing" => "Cargo.toml 沒有 [workspace] 區段。請加一個空的 [workspace]，讓插件自己獨立編譯，不會被當成外層 workspace 的一部分。".to_owned(),
        "rust_package_missing" => format!(
            "build.rust.package 指定的套件 {}，在資料夾裡的 Cargo.toml 都找不到。",
            a.get("name")
        ),
        "not_cdylib" => format!(
            "套件 {} 不會編譯出元件：請在它的 [lib] 加上 crate-type = [\"cdylib\"]。",
            a.get("name")
        ),
        "unreadable_toml" => format!("{} 不是有效的 TOML。", a.file()),
        "git_dependency" => format!(
            "{} 來自 git（{}）。商店只用 crates.io 和 registry.npmjs.org 上的套件編譯：請改用已發布的版本。",
            a.get("name"),
            a.get("source")
        ),
        "other_source" => format!(
            "{} 來自 {}，不是 crates.io 或 registry.npmjs.org。請改用發布在那裡的版本。",
            a.get("name"),
            a.get("source")
        ),
        "path_missing" => format!(
            "{} 指向的 {} 不存在。",
            a.get("name"),
            a.get("path")
        ),
        "path_outside" if a.has("sdk") => format!(
            "{} 指向的 {} 在插件資料夾外面。如果那是插件 SDK，請用 --sdk 指定 SDK 的資料夾。",
            a.get("name"),
            a.get("path")
        ),
        "path_outside" => format!(
            "{} 指向的 {} 在插件資料夾外面（或在 target/、node_modules/ 或隱藏資料夾裡）。請把它搬進插件資料夾，或改用已發布的版本。",
            a.get("name"),
            a.get("path")
        ),
        "no_lockfile" => format!(
            "缺少 {}：商店只照它鎖定的版本編譯。請產生它（cargo generate-lockfile 或 npm install），並放進插件資料夾。",
            a.file()
        ),
        "shrinkwrap" => "npm-shrinkwrap.json 會取代 package-lock.json。請刪除它，保留 package-lock.json。".to_owned(),
        "unreadable_json" => format!("{} 不是有效的 JSON。", a.file()),
        "no_package_json" => "TypeScript 插件的資料夾最上層必須有 package.json。".to_owned(),
        "old_lockfile" => "package-lock.json 是 npm 6 或更舊的版本產生的。請用 npm 7 以上的版本重新產生（npm install）。".to_owned(),
        "no_integrity" => format!(
            "package-lock.json 裡的 {} 沒有 integrity 雜湊。請用 npm install 重新產生 package-lock.json。",
            a.get("name")
        ),
        "install_scripts_ignored" => format!(
            "package.json 有安裝腳本（{}）。cm-plugin 和商店都不會執行它們：不靠它們也必須能編譯成功。",
            a.get("names")
        ),
        "dependency_scripts_ignored" => format!(
            "這些相依套件有安裝腳本，但不會被執行：{}。",
            a.get("names")
        ),
        "tool_version" => format!(
            "cm-plugin 用 {} {} 編譯，但 package-lock.json 裡{}{}。請安裝這個確切的版本（npm install -D --save-exact {}@{}）。",
            a.get("name"),
            a.get("pinned"),
            if a.get("found").is_empty() { "沒有它" } else { "是 " },
            a.get("found"),
            a.get("name"),
            a.get("pinned")
        ),
        "cargo_config_ignored" => format!(
            "不會讀取 {}：編譯時不會用到插件或你自己的任何 Cargo 設定。",
            a.file()
        ),
        "npmrc_ignored" => format!(
            "不會讀取 {}：npm 只從 registry.npmjs.org 取得套件。",
            a.file()
        ),
        "rust_toolchain_file" => format!(
            "不會讀取 {}：插件一律用 Rust {rust} 編譯，而且商店會退回帶著這個檔案的插件。請刪除它。想讓編輯器和 cargo 也用同一個版本，請在插件資料夾裡執行：rustup override set {rust}",
            a.file(),
            rust = a.get("rust")
        ),

        "sdk_folder_taken" => format!(
            "插件裡已經有 {}，但 cm-sdk/ 是原始碼用來放 SDK 的位置。請把插件自己的 cm-sdk/ 重新命名。",
            a.file()
        ),
        "sdk_rewrite_failed" => format!("無法改寫 {} 裡指向 SDK 的路徑。", a.file()),
        "sdk_unreadable" => format!("無法讀取 SDK 的 {}：{}", a.file(), a.get("error")),
        "sdk_path_outside" => format!(
            "SDK 的 {} 依賴 SDK 外面的 {}。",
            a.file(),
            a.get("path")
        ),

        "unwritable_folder" => format!("無法寫入 {}：{}", a.get("folder"), a.get("error")),
        "cargo_fetch_failed" => "cargo fetch 失敗：請確認 Cargo.lock 是最新的（cargo generate-lockfile），而且網路連得上。".to_owned(),
        "cargo_vendor_failed" => "cargo vendor 失敗。".to_owned(),
        "npm_ci_failed" => "npm ci 失敗：請確認 package-lock.json 和 package.json 一致（npm install），而且下載相依套件時網路連得上。".to_owned(),
        "rust_missing" => format!(
            "沒有安裝 Rust。請先到 https://rustup.rs 安裝 rustup，再執行：rustup toolchain install {} --target {}",
            a.get("rust"),
            a.get("target")
        ),
        "rust_toolchain_missing" => format!(
            "沒有安裝 Rust {rust}，請執行：rustup toolchain install {rust} --target {}",
            a.get("target"),
            rust = a.get("rust")
        ),
        "rust_version" => format!(
            "插件要用 Rust {} 編譯，但 rustc 的版本是 {}。請用 rustup 安裝：rustup toolchain install {} --target {}",
            a.get("rust"),
            a.get("found"),
            a.get("rust"),
            a.get("target")
        ),
        "rust_target_missing" => format!(
            "Rust {rust} 沒有 {target} 編譯目標，請執行：rustup target add {target} --toolchain {rust}",
            rust = a.get("rust"),
            target = a.get("target")
        ),
        "node_missing" => format!(
            "沒有安裝 Node.js。請到 https://nodejs.org 安裝 Node.js {} 或更新的版本。",
            a.get("node")
        ),
        "node_version" => format!(
            "Node.js {} 太舊了，請安裝 {} 或更新的版本。",
            a.get("found"),
            a.get("node")
        ),
        "npm_missing" => "沒有安裝 npm，它會跟著 Node.js 一起安裝。".to_owned(),
        "npm_version" => format!(
            "npm {} 太舊了，請安裝 npm {} 或更新的版本。",
            a.get("found"),
            a.get("npm")
        ),
        "vendor_missing" => format!(
            "{} 裡沒有 cm-plugin fetch 下載的相依套件。請先執行：cm-plugin fetch --into {}",
            a.get("folder"),
            a.get("folder")
        ),
        "vendor_stale" => format!(
            "{} 裡的相依套件是照另一份鎖定檔下載的。請重新執行 cm-plugin fetch。",
            a.get("folder")
        ),
        "vendor_platform" => format!(
            "{} 裡的相依套件是在 {} 上下載的，這台電腦是 {}：npm 會依系統挑選部分套件。請在這台電腦上重新下載。",
            a.get("folder"),
            a.get("found"),
            a.get("platform")
        ),

        "build_failed" => "編譯失敗，請看編譯器的輸出。".to_owned(),
        "no_tsconfig" => "TypeScript 插件的資料夾最上層必須有 tsconfig.json，型別檢查要用到它。".to_owned(),
        "typecheck_failed" => "型別檢查發現錯誤，請看 tsc 的輸出。".to_owned(),
        "sdk_wit_missing" => format!(
            "已安裝的 {} 裡沒有 wit/ 資料夾。",
            a.get("package")
        ),
        "componentize_failed" => "jco 無法產生元件，請看它的輸出。".to_owned(),
        "component_too_large" => format!(
            "plugin.wasm 的大小是 {}，最多只能 {}。",
            a.size("bytes"),
            a.size("max_bytes")
        ),
        "not_component" => format!("plugin.wasm 不是 WebAssembly 元件：{}。", a.get("error")),
        "node_global" => {
            let mut text = format!("用到了 {}，插件裡沒有，", a.code_list("global", "、", " 或 "));
            if a.has("instead") {
                text.push_str(&format!("請改用 SDK 的 `{}`。", a.get("instead")));
            } else {
                text.push_str("請拿掉。");
            }
            if a.get("module") == "node:console" {
                text.push_str("`TextEncoder`、`TextDecoder`、`Buffer` 與 `process` 也會帶進 `console`。");
            }
            text.push_str(&format!("jco 會為它匯入 {}；用到它的也可能是插件依賴的套件。", a.get("import")));
            text
        }
        "wasi_random" => format!(
            "元件匯入了 {}，但 App 不提供給插件。Rust 的 HashMap 和 HashSet 會用到它：請改用 BTreeMap 和 BTreeSet，或替它們指定自己的 hasher。",
            a.get("import")
        ),
        "component_import" => format!(
            "元件匯入了 {}，但插件只能用插件 API、wasi:cli 和 wasi:clocks。",
            a.get("import")
        ),
        "private_path" if a.get("what") == "home" => format!(
            "{} 裡有你家目錄的路徑。請檢查是什麼把它寫進去的。",
            a.file()
        ),
        "private_path" => format!(
            "{} 裡有你的使用者名稱。請檢查是什麼把它寫進去的。",
            a.file()
        ),

        "package_bad_path" => format!(
            "{} 不能放進套件：名稱只能用英文字母、數字和 _ - . 這三種符號，開頭必須是字母、數字或 _，也不能以 . 結尾。",
            a.file()
        ),
        "package_duplicate" => format!(
            "{} 和 {} 在不分大小寫的電腦上會變成同一個檔案，或是其中一個是另一個所在的資料夾。請把其中一個重新命名。",
            a.file(),
            a.get("other")
        ),
        _ => return None,
    };
    Some(text)
}
