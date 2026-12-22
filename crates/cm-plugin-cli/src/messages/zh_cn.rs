//! Simplified Chinese.

use super::{Args, Ui, open_scopes};
use crate::report::Finding;

pub(super) fn ui(key: Ui) -> &'static str {
    match key {
        Ui::Error => "错误",
        Ui::Warning => "警告",
        Ui::Ignored => "已忽略",
        Ui::Passed => "{plugin}：没有发现问题。",
        Ui::Fetched => "{plugin}：依赖已下载到 {file}。",
        Ui::Built => "{plugin}：构建完成。",
        Ui::Packed => "{plugin}：打包完成。",
        Ui::Zipped => "{plugin}：源代码已压缩成 zip。",
        Ui::Problems => "有 {count} 个问题需要先修复。",
        Ui::Stopped => "cm-plugin 没能完成，原因见上方。",
        Ui::Log => "最后的输出：",
        Ui::Component => "组件",
        Ui::Package => "套件",
        Ui::Source => "源代码 zip",
        Ui::Dependencies => "依赖",
        Ui::Made => "{size}, SHA-256 {sha256}",
        Ui::SdkHash => "SDK 内容哈希 {hash}（cm-sdk/ 中有 {files} 个文件）",
        Ui::LeftOut => "不计入源代码：{names}",
        Ui::AndMore => " 和其他 {count} 项",
        Ui::Tools => "使用的工具：{tools}",
    }
}

fn character(a: &Args<'_>) -> String {
    let what = match a.get("kind") {
        "line_break" => "换行符",
        "control" => "控制字符",
        "zero_width" => "零宽字符",
        "bidirectional" => "会改变文字方向的字符",
        "byte_order_mark" => "字节顺序标记 BOM",
        "tag" => "看不见的标签字符",
        _ => "看不见的字符",
    };
    format!(
        "第 {} 个字符是{what}（{}）",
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
        ".png 或 .svg 文件"
    } else if pointer.starts_with("/screenshots") {
        ".png、.jpg、.jpeg 或 .webp 文件"
    } else if pointer.starts_with("/description") {
        "Markdown（.md）文件"
    } else if pointer.starts_with("/build") {
        ".ts、.mts、.js 或 .mjs 文件"
    } else if pointer.starts_with("/ui/") {
        ".html 文件"
    } else if pointer.starts_with("/account/skills") {
        "skills/<名称>/SKILL.md 这样的路径"
    } else {
        "Markdown（.md）文件"
    }
}

fn account_kind(kind: &str) -> &str {
    match kind {
        "skill" => "技能",
        "command" => "命令",
        "agent" => "子代理",
        other => other,
    }
}

fn svg(a: &Args<'_>) -> String {
    let name = a.get("name");
    let why = match a.get("rule") {
        "too_large" => "文件超过 256 KiB".to_owned(),
        "too_deep" => "元素嵌套超过 64 层".to_owned(),
        "not_utf8" => "内容不是 UTF-8 文本".to_owned(),
        "malformed" => "不是格式正确的 XML".to_owned(),
        "declaration" => "里面有 DOCTYPE、CDATA 或处理指令；文件开头只能有 <?xml version=\"1.0\" encoding=\"UTF-8\"?>".to_owned(),
        "reference" => "里面有实体引用或字符引用（&…;）".to_owned(),
        "root" if name.is_empty() => "根元素不是 <svg xmlns=\"http://www.w3.org/2000/svg\">".to_owned(),
        "root" => format!("`{name}` 不能出现在这里：根元素必须是 <svg xmlns=\"http://www.w3.org/2000/svg\">，命名空间也只能写在它上面"),
        "element" => format!("不允许 <{name}>（script、style、image、text、链接和动画都不行）"),
        "attribute" => format!("不允许属性 `{name}`（style、class、事件处理程序和编辑器加的属性都不行）"),
        "value" => format!("`{name}` 的值不符合规定：引用只能指向本文件里的 #id，其他值只能用英文字母、数字、空格和 #.,+-_%()"),
        "text" => "<title> 和 <desc> 之外有文字，或有不允许的字符".to_owned(),
        other => other.to_owned(),
    };
    format!(
        "SVG 图标只能是单纯的图形，这个文件不符合：{why}。请用 SVGO 等工具优化，或改用 1024 × 1024 的 PNG。"
    )
}

pub(super) fn finding(f: &Finding) -> Option<String> {
    let a = Args(f);
    let at = a.at();
    let text = match f.code {
        "too_large" if a.has("found") => format!(
            "cm-plugin.json 有 {} 字节，超过上限 {} 字节（64 KiB）。",
            a.get("found"),
            a.get("max")
        ),
        "too_large" => format!(
            "打包后的 zip 会是 {}，商店最多只收 {}。请去掉大文件，或把它们缩小。",
            a.size("bytes"),
            a.size("max_bytes")
        ),
        "not_json" => "cm-plugin.json 不是有效的 JSON：整个文件必须是一个 UTF-8 的 JSON 对象，不能有注释，也不能有多余的末尾逗号。".to_owned(),
        "duplicate_key" => "cm-plugin.json 的同一个对象里有重复的字段。请只保留一个。".to_owned(),
        "wrong_type" if at.is_empty() => "cm-plugin.json 必须是一个 JSON 对象。".to_owned(),
        "wrong_type" if a.has("min") => format!(
            "`{at}` 必须是 {} 到 {} 之间的整数。",
            a.get("min"),
            a.get("max")
        ),
        "wrong_type" => format!("`{at}` 的类型不对。该用字符串、数字、true/false、数组还是对象，请看 docs/plugins.md 里这个字段的说明。"),
        "missing" if at.starts_with("summary/") => format!(
            "summary 四种语言都要写：缺少 `{}`。",
            a.field()
        ),
        "missing" => format!("缺少必填字段 `{at}`。"),
        "unknown_field" if a.floats_elsewhere() => format!(
            "`{at}` 不是放在窗口里的页面（\"where\": \"window\"），不能有 floating。"
        ),
        "unknown_field" => format!(
            "{} 里有无法识别的字段：{}。请删除，或检查是否拼错了。",
            if at.is_empty() { "cm-plugin.json".to_owned() } else { format!("`{at}`") },
            a.get("names")
        ),
        "empty" => format!("`{at}` 是空的。请填写内容；如果这个字段可以不填，就整个删掉。"),
        "too_many" => format!(
            "`{at}` 有 {} 项，最多只能 {} 项。",
            a.get("found"),
            a.get("max")
        ),
        "too_long" if a.has("bytes") => format!(
            "{} 的大小是 {}，介绍最多只能 64 KiB。",
            a.file(),
            a.size("bytes")
        ),
        "too_long" => format!(
            "`{at}` 有 {} 个字符，最多只能 {} 个。",
            a.get("found"),
            a.get("max")
        ),
        "invalid_characters" if a.has("not_text") => format!("{} 不是 UTF-8 编码的文本文件。请用 UTF-8 重新保存。", a.file()),
        "invalid_characters" if f.file.as_deref() == Some(crate::manifest::FILE) => format!(
            "`{at}` 的{}。请删除这个字符：这里的文字只能写成一行，不能有隐藏字符。",
            character(&a)
        ),
        "invalid_characters" => format!(
            "{} 这一行的{}。请删除这个字符：介绍可以换行、可以有 Tab，但不能有隐藏字符或控制字符。",
            a.file(),
            character(&a)
        ),
        "duplicate" => format!("`{at}` 和前面的项重复了。每一项只需列一次。"),
        "unsupported_schema" => "schema 必须是 1。".to_owned(),
        "unsupported_api" => "api 必须是字符串 \"1\"。".to_owned(),
        "invalid_slug" => "slug 必须是 3–40 个字符，只用小写英文字母和数字，分段时用单个连字符（-）连接，例如 weather-helper。".to_owned(),
        "invalid_version" => format!("`{at}` 必须是 MAJOR.MINOR.PATCH 格式，例如 1.0.0：每段都是数字，不能有前导 0（例如 01）。"),
        "invalid_kind" => "kind 必须是 \"app\" 或 \"account\"。".to_owned(),
        "invalid_language" => "language 必须是 \"rust\" 或 \"typescript\"。".to_owned(),
        "unknown_locale" => format!(
            "`{at}` 只能用 zh-TW、zh-CN、en 和 ja 这四种语言，请删除其他的：{}。",
            a.get("names")
        ),
        "invalid_path" => format!(
            "`{at}` 不是商店接受的文件名：必须是不超过 200 字节的相对路径，每段名称只能用英文字母、数字和 _ - . 这三种符号，开头必须是字母、数字或 _，也不能以 . 结尾。"
        ),
        "wrong_folder" => match folder_of(&a) {
            Some(folder) => format!("`{at}` 必须是 {folder} 里的文件。"),
            None => format!("`{at}` 必须是所属文件夹里的文件。"),
        },
        "wrong_file_type" => format!("`{at}` 必须是 {}。", file_types(&a)),
        "unknown_scope" => format!(
            "`{at}` 不是有效的能力。可以用的有：{}。",
            open_scopes()
        ),
        "invalid_host" => format!("`{at}` 不是商店接受的域名：请写成 api.example.com 这样的小写域名，不要加协议（https://）、端口、路径或通配符，也不能用 IP 地址。"),
        "unknown_placement" if at.ends_with("/corner") => format!(
            "`{at}` 不是浮动窗口能放的位置。可以用的有：{}。",
            crate::manifest::CORNERS.join(", ")
        ),
        "unknown_placement" => format!(
            "`{at}` 不是页面能放的位置。可以用的有：{}。",
            crate::manifest::PLACEMENTS.join(", ")
        ),
        "invalid_id" => format!("`{at}` 必须以小写英文字母开头，后面最多再接 31 个小写字母、数字或连字符（-）。"),
        "unknown_category" => format!(
            "`{at}` 不是有效的分类。可以用的有：{}。",
            crate::manifest::CATEGORIES.join(", ")
        ),
        "invalid_package" => "build.rust.package 必须是 Cargo 包名：以字母或 _ 开头，后面只能用字母、数字、_ 和 -。".to_owned(),
        "build_mismatch" => "build 里必须正好有 rust 和 typescript 其中一个，并且要和 language 一致。".to_owned(),
        "not_account_kind" => "只有 kind 是 \"account\" 的插件才能有 account 字段。".to_owned(),
        "native_needs_rust" => "原生插件必须用 Rust 编写。".to_owned(),
        "network_without_domains" => "声明了 network 能力，network.domains 却没有任何域名：请把插件会连接的域名列进去。".to_owned(),
        "missing_file" => format!(
            "`{at}` 指定的 {} 不在插件的文件夹里。隐藏文件、编译好的文件，以及 target/、node_modules/ 里的文件都不算。",
            a.file()
        ),
        "native_not_allowed" => "只有商店官方的开发者才能发布原生插件。".to_owned(),
        "scope_not_allowed" => format!(
            "`{at}` 这项能力只给商店官方开发者的原生插件（清单里写了 \"native\": true）。"
        ),
        "min_app_too_low" => format!(
            "声明了 {} 其中任何一项，`{at}` 就不能低于 {}：更早的 App 会直接安装，不说明这些能力做什么。",
            crate::manifest::OFFICIAL_SCOPES.join("、"),
            crate::manifest::OFFICIAL_SCOPES_MIN_APP
        ),
        "invalid_svg" => svg(&a),

        "no_manifest" if a.has("found") => format!(
            "这里没有 cm-plugin.json，但有 {}：请到那个文件夹里运行 cm-plugin。",
            a.get("found")
        ),
        "no_manifest" => "这个文件夹里没有 cm-plugin.json：这是插件的文件夹吗？".to_owned(),
        "unreadable_file" => format!("无法读取 {}：{}", a.file(), a.get("error")),
        "folder_missing" => format!("{} 不是文件夹，或者不存在。", a.get("folder")),
        "sdk_missing" => format!("--sdk {}：这个文件夹不存在。", a.get("folder")),
        "not_sdk" => format!(
            "--sdk {}：这不是插件 SDK（里面既没有 rust/claude-manager-plugin，也没有 ts/plugin）。",
            a.get("folder")
        ),
        "unreadable_folder" => format!("无法读取插件的文件夹：{}", a.get("error")),
        "link" => format!("{} 是符号链接。源代码里不能有链接：请把实际的文件复制进来。", a.file()),
        "unsendable_folder" => format!(
            "{} 是{}，不是插件的文件夹。请选择放着插件 cm-plugin.json 的那个文件夹。",
            a.get("folder"),
            match a.get("reason") {
                "root" => "磁盘的根目录",
                "home" => "你的主文件夹或它上层的文件夹",
                _ => "系统的文件夹",
            }
        ),
        "secret_file" => format!(
            "{} 看起来存着秘密（密钥、令牌或密码），它在插件文件夹里时什么都不会送出。请把它移出文件夹，再送一次。",
            a.file()
        ),
        "special_file" => format!("{} 不是普通的文件或文件夹。请删除它。", a.file()),
        "bad_path" => format!(
            "{}：这个名称不能放进 zip（不是 UTF-8、太长，或含有反斜杠或控制字符）。请重命名。",
            a.file()
        ),
        "icon_size" => format!(
            "图标是 {} 像素，必须是 {size} × {size}。",
            a.get("found"),
            size = a.get("size")
        ),
        "icon_not_png" => "图标的扩展名是 .png，但内容不是 PNG 图片。".to_owned(),
        "native_not_supported" => "cm-plugin 还不能构建原生插件。".to_owned(),
        "compiled_left_out" => format!(
            "{} 是编译好的代码（.wasm、.cwasm、.so、.dylib、.dll 或 .exe），源代码一律不收这类文件。它会被排除在外，所以套件里也不会有它。",
            a.file()
        ),
        "too_many_entries" => format!(
            "共有 {} 个文件，一个 zip 最多只能放 {} 个。",
            a.get("found"),
            a.get("max")
        ),
        "too_big_uncompressed" => format!(
            "文件加起来有 {}，解压后最多只能 {}。",
            a.size("bytes"),
            a.size("max_bytes")
        ),

        "account_not_markdown" => format!(
            "{}：skills/、commands/ 和 agents/ 里只能放 Markdown（.md）文件。Hook、脚本、程序、.mcp.json 和设置文件一律不收。",
            a.file()
        ),
        "account_undeclared" => format!(
            "{} 没有在 cm-plugin.json 里声明：请把它加到 account.skills（技能要加的是所属技能的 SKILL.md）、account.commands 或 account.agents，不然就删除它。",
            a.file()
        ),
        "account_bad_name" => format!(
            "{}：名称只能用英文字母、数字和 _ - . 这三种符号，开头必须是字母、数字或 _，每段名称最多 64 个字符，account/ 下的完整路径最多 200 个字符。",
            a.file()
        ),
        "account_too_deep" => format!(
            "{} 的层级太深：account/ 下最多只能有 {} 层文件夹。",
            a.file(),
            a.get("max")
        ),
        "account_too_many" => format!(
            "skills/、commands/ 和 agents/ 里共有 {} 个文件和文件夹，最多只能 {} 个。",
            a.get("found"),
            a.get("max")
        ),
        "account_too_large" => format!(
            "{} 的大小是 {}，每个文件最多只能 {}。",
            a.file(),
            a.size("bytes"),
            a.size("max_bytes")
        ),
        "account_too_much" => format!(
            "技能、命令和子代理加起来有 {}，总共最多只能 {}。",
            a.size("bytes"),
            a.size("max_bytes")
        ),
        "account_not_text" => format!("{} 不是 UTF-8 编码的文本文件。请用 UTF-8 重新保存。", a.file()),
        "markdown_hidden" if a.get("kind") == "byte_order_mark" => "文件开头有字节顺序标记（BOM），一些 Windows 编辑器会自动加上。请改存为不带 BOM 的 UTF-8。".to_owned(),
        "markdown_hidden" => format!(
            "这一行的{}。请删除这个字符：否则 Claude 会读到没人看得见的文字。",
            character(&a)
        ),
        "markdown_shell" => "这一行有 ! 紧挨在反引号前面：Claude Code 加载文件时，会把后面的内容当作 shell 命令执行，即使在代码块里也一样。请换个写法，比如在 ! 后面加一个空格。".to_owned(),
        "markdown_shell_block" => "这一行用 ```! 或 ~~~! 开始代码块：Claude Code 会在 shell 里执行整个代码块。请去掉 !。".to_owned(),
        "markdown_mention" => "这一行的名称前面有 @：Claude Code 会把那个文件读进对话。请去掉 @ 直接写路径，或者在 @ 前面紧挨一个字母或数字。".to_owned(),
        "markdown_unclosed" => "这一行用 --- 开始了 front matter，却没有结束：请在后面加一行 ---。".to_owned(),
        "markdown_unreadable" => "这一行 front matter 不是简单的 `name: value` 字段。带引号的名称、? 键、锚点和 {…} 都不接受。".to_owned(),
        "markdown_field" => format!(
            "{kind}的 front matter 不能有 `{name}` 字段：它可能会开放工具权限或运行程序。可以用的有：{allowed}。",
            name = a.get("name"),
            kind = account_kind(a.get("kind")),
            allowed = a.get("allowed")
        ),

        "no_cargo_toml" => "Rust 插件的文件夹根目录必须有 Cargo.toml。".to_owned(),
        "cargo_workspace_missing" => "Cargo.toml 没有 [workspace] 表。请加一个空的 [workspace]，让插件独立构建，而不会被当作外层 workspace 的一部分。".to_owned(),
        "rust_package_missing" => format!(
            "build.rust.package 指定的包 {}，在文件夹里的 Cargo.toml 中都找不到。",
            a.get("name")
        ),
        "not_cdylib" => format!(
            "包 {} 不会构建出组件：请在它的 [lib] 里加上 crate-type = [\"cdylib\"]。",
            a.get("name")
        ),
        "unreadable_toml" => format!("{} 不是有效的 TOML。", a.file()),
        "git_dependency" => format!(
            "{} 来自 git（{}）。商店只用 crates.io 和 registry.npmjs.org 上的包构建：请改用已发布的版本。",
            a.get("name"),
            a.get("source")
        ),
        "other_source" => format!(
            "{} 来自 {}，而不是 crates.io 或 registry.npmjs.org。请改用在那里发布的版本。",
            a.get("name"),
            a.get("source")
        ),
        "path_missing" => format!(
            "{} 指向的 {} 不存在。",
            a.get("name"),
            a.get("path")
        ),
        "path_outside" if a.has("sdk") => format!(
            "{} 指向的 {} 在插件文件夹外面。如果那是插件 SDK，请用 --sdk 指定 SDK 的文件夹。",
            a.get("name"),
            a.get("path")
        ),
        "path_outside" => format!(
            "{} 指向的 {} 在插件文件夹外面（或在 target/、node_modules/ 或隐藏文件夹里）。请把它移到插件文件夹里，或改用已发布的版本。",
            a.get("name"),
            a.get("path")
        ),
        "no_lockfile" => format!(
            "缺少 {}：商店严格按它锁定的版本构建。请生成它（cargo generate-lockfile 或 npm install），并放进插件文件夹。",
            a.file()
        ),
        "shrinkwrap" => "npm-shrinkwrap.json 会取代 package-lock.json。请删除它，保留 package-lock.json。".to_owned(),
        "unreadable_json" => format!("{} 不是有效的 JSON。", a.file()),
        "no_package_json" => "TypeScript 插件的文件夹根目录必须有 package.json。".to_owned(),
        "old_lockfile" => "package-lock.json 是 npm 6 或更早的版本生成的。请用 npm 7 及以上版本重新生成（npm install）。".to_owned(),
        "no_integrity" => format!(
            "package-lock.json 里的 {} 没有 integrity 哈希。请用 npm install 重新生成 package-lock.json。",
            a.get("name")
        ),
        "install_scripts_ignored" => format!(
            "package.json 里有安装脚本（{}）。cm-plugin 和商店都不会运行它们：不靠它们也必须能构建成功。",
            a.get("names")
        ),
        "dependency_scripts_ignored" => format!(
            "这些依赖有安装脚本，但不会被运行：{}。",
            a.get("names")
        ),
        "tool_version" => format!(
            "cm-plugin 用 {} {} 构建，但 package-lock.json 里{}{}。请安装这个确切的版本（npm install -D --save-exact {}@{}）。",
            a.get("name"),
            a.get("pinned"),
            if a.get("found").is_empty() { "没有它" } else { "是 " },
            a.get("found"),
            a.get("name"),
            a.get("pinned")
        ),
        "cargo_config_ignored" => format!(
            "不会读取 {}：构建时不会用到插件或你自己的任何 Cargo 配置。",
            a.file()
        ),
        "npmrc_ignored" => format!(
            "不会读取 {}：npm 只从 registry.npmjs.org 获取包。",
            a.file()
        ),
        "rust_toolchain_file" => format!(
            "不会读取 {}：插件一律用 Rust {rust} 构建，而且商店会退回带有这个文件的插件。请删除它。想让编辑器和 cargo 也用同一个版本，请在插件文件夹里运行：rustup override set {rust}",
            a.file(),
            rust = a.get("rust")
        ),

        "sdk_folder_taken" => format!(
            "插件里已经有 {}，但 cm-sdk/ 是源代码用来放 SDK 的位置。请把插件自己的 cm-sdk/ 重命名。",
            a.file()
        ),
        "sdk_rewrite_failed" => format!("无法改写 {} 里指向 SDK 的路径。", a.file()),
        "sdk_unreadable" => format!("无法读取 SDK 的 {}：{}", a.file(), a.get("error")),
        "sdk_path_outside" => format!(
            "SDK 的 {} 依赖了 SDK 外面的 {}。",
            a.file(),
            a.get("path")
        ),

        "unwritable_folder" => format!("无法写入 {}：{}", a.get("folder"), a.get("error")),
        "cargo_fetch_failed" => "cargo fetch 失败：请确认 Cargo.lock 是最新的（cargo generate-lockfile），并且网络能连上。".to_owned(),
        "cargo_vendor_failed" => "cargo vendor 失败。".to_owned(),
        "npm_ci_failed" => "npm ci 失败：请确认 package-lock.json 与 package.json 一致（npm install），并且下载依赖时网络能连上。".to_owned(),
        "rust_missing" => format!(
            "没有安装 Rust。请先到 https://rustup.rs 安装 rustup，再运行：rustup toolchain install {} --target {}",
            a.get("rust"),
            a.get("target")
        ),
        "rust_toolchain_missing" => format!(
            "没有安装 Rust {rust}，请运行：rustup toolchain install {rust} --target {}",
            a.get("target"),
            rust = a.get("rust")
        ),
        "rust_version" => format!(
            "插件要用 Rust {} 构建，但 rustc 的版本是 {}。请用 rustup 安装：rustup toolchain install {} --target {}",
            a.get("rust"),
            a.get("found"),
            a.get("rust"),
            a.get("target")
        ),
        "rust_target_missing" => format!(
            "Rust {rust} 没有 {target} 编译目标，请运行：rustup target add {target} --toolchain {rust}",
            rust = a.get("rust"),
            target = a.get("target")
        ),
        "node_missing" => format!(
            "没有安装 Node.js。请到 https://nodejs.org 安装 Node.js {} 或更高版本。",
            a.get("node")
        ),
        "node_version" => format!(
            "Node.js {} 版本太旧，请安装 {} 或更高版本。",
            a.get("found"),
            a.get("node")
        ),
        "npm_missing" => "没有安装 npm，它会随 Node.js 一起安装。".to_owned(),
        "npm_version" => format!(
            "npm {} 版本太旧，请安装 npm {} 或更高版本。",
            a.get("found"),
            a.get("npm")
        ),
        "vendor_missing" => format!(
            "{} 里没有 cm-plugin fetch 下载的依赖。请先运行：cm-plugin fetch --into {}",
            a.get("folder"),
            a.get("folder")
        ),
        "vendor_stale" => format!(
            "{} 里的依赖是按另一份锁文件下载的。请重新运行 cm-plugin fetch。",
            a.get("folder")
        ),
        "vendor_platform" => format!(
            "{} 里的依赖是在 {} 上下载的，而这台电脑是 {}：npm 会按系统挑选部分包。请在这台电脑上重新下载。",
            a.get("folder"),
            a.get("found"),
            a.get("platform")
        ),

        "build_failed" => "构建失败，请查看编译器的输出。".to_owned(),
        "no_tsconfig" => "TypeScript 插件的文件夹根目录必须有 tsconfig.json，类型检查要用到它。".to_owned(),
        "typecheck_failed" => "类型检查发现错误，请查看 tsc 的输出。".to_owned(),
        "sdk_wit_missing" => format!(
            "已安装的 {} 里没有 wit/ 文件夹。",
            a.get("package")
        ),
        "componentize_failed" => "jco 无法生成组件，请查看它的输出。".to_owned(),
        "component_too_large" => format!(
            "plugin.wasm 的大小是 {}，最多只能 {}。",
            a.size("bytes"),
            a.size("max_bytes")
        ),
        "not_component" => format!("plugin.wasm 不是 WebAssembly 组件：{}。", a.get("error")),
        "node_global" => {
            let mut text = format!("用到了 {}，插件里没有，", a.code_list("global", "、", " 或 "));
            if a.has("instead") {
                text.push_str(&format!("请改用 SDK 的 `{}`。", a.get("instead")));
            } else {
                text.push_str("请去掉。");
            }
            if a.get("module") == "node:console" {
                text.push_str("`TextEncoder`、`TextDecoder`、`Buffer` 和 `process` 也会带进 `console`。");
            }
            text.push_str(&format!("jco 会为它导入 {}；用到它的也可能是插件依赖的包。", a.get("import")));
            text
        }
        "wasi_random" => format!(
            "组件导入了 {}，但 App 不向插件提供它。Rust 的 HashMap 和 HashSet 会用到它：请改用 BTreeMap 和 BTreeSet，或者给它们指定自己的 hasher。",
            a.get("import")
        ),
        "component_import" => format!(
            "组件导入了 {}，但插件只能用插件 API、wasi:cli 和 wasi:clocks。",
            a.get("import")
        ),
        "private_path" if a.get("what") == "home" => format!(
            "{} 里有你主目录的路径。请检查是什么把它写进去的。",
            a.file()
        ),
        "private_path" => format!(
            "{} 里有你的用户名。请检查是什么把它写进去的。",
            a.file()
        ),

        "package_bad_path" => format!(
            "{} 不能放进套件：名称只能用英文字母、数字和 _ - . 这三种符号，开头必须是字母、数字或 _，也不能以 . 结尾。",
            a.file()
        ),
        "package_duplicate" => format!(
            "{} 和 {} 在不区分大小写的电脑上会变成同一个文件，或者其中一个是另一个所在的文件夹。请把其中一个重命名。",
            a.file(),
            a.get("other")
        ),
        _ => return None,
    };
    Some(text)
}
