//! English.

use super::{Args, Ui, open_scopes};
use crate::report::Finding;

pub(super) fn ui(key: Ui) -> &'static str {
    match key {
        Ui::Error => "error",
        Ui::Warning => "warning",
        Ui::Ignored => "ignored",
        Ui::Passed => "{plugin}: no problems found.",
        Ui::Fetched => "{plugin}: the dependencies are in {file}.",
        Ui::Built => "{plugin}: built.",
        Ui::Packed => "{plugin}: packed.",
        Ui::Zipped => "{plugin}: the source is zipped.",
        Ui::Problems => "{count} problem(s) to fix first.",
        Ui::Stopped => "cm-plugin could not finish; see above.",
        Ui::Log => "What it wrote last:",
        Ui::Component => "Component",
        Ui::Package => "Package",
        Ui::Source => "Source",
        Ui::Dependencies => "Dependencies",
        Ui::Made => "{size}, SHA-256 {sha256}",
        Ui::SdkHash => "SDK content hash {hash} ({files} files in cm-sdk/)",
        Ui::LeftOut => "Not part of the source: {names}",
        Ui::AndMore => " and {count} more",
        Ui::Tools => "With {tools}",
    }
}

pub(super) fn character(a: &Args<'_>) -> String {
    let what = match a.get("kind") {
        "line_break" => "a line break",
        "control" => "a control character",
        "zero_width" => "a zero-width character",
        "bidirectional" => "a character that reverses text direction",
        "byte_order_mark" => "a byte order mark (BOM)",
        "tag" => "an invisible tag character",
        _ => "an invisible character",
    };
    format!(
        "{what} ({}) at column {}",
        a.get("character"),
        a.get("column")
    )
}

fn folder_of(a: &Args<'_>) -> &'static str {
    let pointer = a.pointer();
    if pointer.starts_with("/icon") || pointer.starts_with("/screenshots") {
        "assets/"
    } else if pointer.starts_with("/ui/") {
        "ui/"
    } else if pointer.starts_with("/account/skills") {
        "skills/"
    } else if pointer.starts_with("/account/commands") {
        "commands/"
    } else if pointer.starts_with("/account/agents") {
        "agents/"
    } else {
        "its folder"
    }
}

fn file_types(a: &Args<'_>) -> &'static str {
    let pointer = a.pointer();
    if pointer.starts_with("/icon") {
        "a .png or .svg file"
    } else if pointer.starts_with("/screenshots") {
        "a .png, .jpg, .jpeg or .webp file"
    } else if pointer.starts_with("/description") {
        "a Markdown (.md) file"
    } else if pointer.starts_with("/build") {
        "a .ts, .mts, .js or .mjs file"
    } else if pointer.starts_with("/ui/") {
        "an .html file"
    } else if pointer.starts_with("/account/skills") {
        "skills/<name>/SKILL.md"
    } else {
        "a Markdown (.md) file"
    }
}

fn svg(a: &Args<'_>) -> String {
    let name = a.get("name");
    let why = match a.get("rule") {
        "too_large" => "it is larger than 256 KiB".to_owned(),
        "too_deep" => "elements are nested more than 64 deep".to_owned(),
        "not_utf8" => "it is not UTF-8 text".to_owned(),
        "malformed" => "it is not well-formed XML".to_owned(),
        "declaration" => "it has a DOCTYPE, CDATA or a processing instruction; only <?xml version=\"1.0\" encoding=\"UTF-8\"?> may open the file".to_owned(),
        "reference" => "it has an entity or character reference (&…;)".to_owned(),
        "root" if name.is_empty() => "the root element is not <svg xmlns=\"http://www.w3.org/2000/svg\">".to_owned(),
        "root" => format!("`{name}` is wrong here: the root must be <svg xmlns=\"http://www.w3.org/2000/svg\">, and namespaces only go on it"),
        "element" => format!("<{name}> is not allowed (no script, style, image, text, links or animation)"),
        "attribute" => format!("the attribute `{name}` is not allowed (no style, class, event handlers or editor attributes)"),
        "value" => format!("the value of `{name}` is not allowed: references must be #id in this file, and values only letters, digits, spaces and #.,+-_%()"),
        "text" => "there is text outside <title> and <desc>, or a character that is not allowed".to_owned(),
        other => other.to_owned(),
    };
    format!(
        "The icon is not only a drawing: {why}. Optimize it (for example with SVGO) or use a 1024 × 1024 PNG."
    )
}

pub(super) fn finding(f: &Finding) -> Option<String> {
    let a = Args(f);
    let at = a.at();
    let text = match f.code {
        // The manifest, as the store checks it.
        "too_large" if a.has("found") => format!(
            "cm-plugin.json is {} bytes; it may be at most {} (64 KiB).",
            a.get("found"),
            a.get("max")
        ),
        "too_large" => format!(
            "The zip would be {}; the store takes at most {}. Leave large files out or make them smaller.",
            a.size("bytes"),
            a.size("max_bytes")
        ),
        "not_json" => "cm-plugin.json is not valid JSON: one UTF-8 object, no comments or trailing commas.".to_owned(),
        "duplicate_key" => "cm-plugin.json has the same key twice in one object. Keep one.".to_owned(),
        "wrong_type" if at.is_empty() => "cm-plugin.json must be one JSON object.".to_owned(),
        "wrong_type" if a.has("min") => format!(
            "`{at}` must be a whole number from {} to {}.",
            a.get("min"),
            a.get("max")
        ),
        "wrong_type" => format!("`{at}` has the wrong type (text, number, true/false, list or object). See the field in docs/plugins.md."),
        "missing" if at.starts_with("summary/") => format!(
            "summary needs all four languages: `{}` is missing.",
            a.field()
        ),
        "missing" => format!("`{at}` is required."),
        "unknown_field" if a.floats_elsewhere() => format!(
            "`{at}` is not placed in a window (\"where\": \"window\"), and only such a page can have floating."
        ),
        "unknown_field" => format!(
            "{} has fields the manifest does not have: {}. Remove them or check the spelling.",
            if at.is_empty() { "The manifest".to_owned() } else { format!("`{at}`") },
            a.get("names")
        ),
        "empty" => format!("`{at}` is empty; write something or leave the field out where it is optional."),
        "too_many" => format!(
            "`{at}` has {} items; at most {}.",
            a.get("found"),
            a.get("max")
        ),
        "too_long" if a.has("bytes") => format!(
            "{} is {}; a description may be at most 64 KiB.",
            a.file(),
            a.size("bytes")
        ),
        "too_long" => format!(
            "`{at}` is {} characters long; at most {}.",
            a.get("found"),
            a.get("max")
        ),
        "invalid_characters" if a.has("not_text") => format!("{} is not UTF-8 text. Save it as UTF-8.", a.file()),
        "invalid_characters" if f.file.as_deref() == Some(crate::manifest::FILE) => format!(
            "`{at}` has {}. Remove it: texts are one line, without hidden characters.",
            character(&a)
        ),
        "invalid_characters" => format!(
            "{} has {}. Remove it: descriptions keep line breaks and tabs, but no hidden or control characters.",
            a.file(),
            character(&a)
        ),
        "duplicate" => format!("`{at}` repeats an earlier entry. List each one once."),
        "unsupported_schema" => "schema must be 1.".to_owned(),
        "unsupported_api" => "api must be \"1\".".to_owned(),
        "invalid_slug" => "slug must be 3–40 lowercase letters and digits, in groups joined by single hyphens, such as weather-helper.".to_owned(),
        "invalid_version" => format!("`{at}` must be MAJOR.MINOR.PATCH, such as 1.0.0: numbers without leading zeros."),
        "invalid_kind" => "kind must be \"app\" or \"account\".".to_owned(),
        "invalid_language" => "language must be \"rust\" or \"typescript\".".to_owned(),
        "unknown_locale" => format!(
            "`{at}` has languages other than zh-TW, zh-CN, en and ja: {}.",
            a.get("names")
        ),
        "invalid_path" => format!(
            "`{at}` is not a file name the store takes: a relative path of at most 200 bytes whose names use A–Z, a–z, 0–9, _, - and ., start with a letter, digit or _, and do not end with a dot."
        ),
        "wrong_folder" => format!("`{at}` must be a file under {}.", folder_of(&a)),
        "wrong_file_type" => format!("`{at}` must be {}.", file_types(&a)),
        "unknown_scope" => format!(
            "`{at}` is not a capability. Use one of: {}.",
            open_scopes()
        ),
        "invalid_host" => format!("`{at}` is not a domain the store takes: a lowercase name such as api.example.com, without scheme, port, path, wildcard or IP address."),
        "unknown_placement" if at.ends_with("/corner") => format!(
            "`{at}` is not a place for a floating window. Use one of: {}.",
            crate::manifest::CORNERS.join(", ")
        ),
        "unknown_placement" => format!(
            "`{at}` is not a place for a page. Use one of: {}.",
            crate::manifest::PLACEMENTS.join(", ")
        ),
        "invalid_id" => format!("`{at}` must be a lowercase letter followed by up to 31 lowercase letters, digits and hyphens."),
        "unknown_category" => format!(
            "`{at}` is not a category. Use one of: {}.",
            crate::manifest::CATEGORIES.join(", ")
        ),
        "invalid_package" => "build.rust.package must be a Cargo package name: a letter or _, then letters, digits, _ and -.".to_owned(),
        "build_mismatch" => "build must have exactly one of rust or typescript, the same as language.".to_owned(),
        "not_account_kind" => "account is only for plugins whose kind is \"account\".".to_owned(),
        "native_needs_rust" => "A native plugin must be written in Rust.".to_owned(),
        "network_without_domains" => "network is listed, but network.domains names no domain: list the domains the plugin connects to.".to_owned(),
        "missing_file" => format!(
            "`{at}` names {}, which is not in the plugin's folder. Hidden files, compiled files and target/ or node_modules/ do not count.",
            a.file()
        ),
        "native_not_allowed" => "Only the store's own developers may publish native plugins.".to_owned(),
        "scope_not_allowed" => format!(
            "`{at}` is a capability only for native plugins (`\"native\": true`) of the store's own developers."
        ),
        "min_app_too_low" => format!(
            "`{at}` must be {} or later for a plugin with any of {}: earlier apps would install it without saying what those do.",
            crate::manifest::OFFICIAL_SCOPES_MIN_APP,
            crate::manifest::OFFICIAL_SCOPES.join(", ")
        ),
        "invalid_svg" => svg(&a),

        // The plugin's folder and the files the manifest names.
        "no_manifest" if a.has("found") => format!(
            "There is no cm-plugin.json here, but there is {}: run cm-plugin in that folder.",
            a.get("found")
        ),
        "no_manifest" => "There is no cm-plugin.json in this folder: is it the plugin's folder?".to_owned(),
        "unreadable_file" => format!("Could not read {}: {}", a.file(), a.get("error")),
        "folder_missing" => format!("{} is not a folder.", a.get("folder")),
        "sdk_missing" => format!("--sdk {}: the folder does not exist.", a.get("folder")),
        "not_sdk" => format!(
            "--sdk {}: this is not the plugin SDK (it has neither rust/claude-manager-plugin nor ts/plugin).",
            a.get("folder")
        ),
        "unreadable_folder" => format!("Could not read the plugin's folder: {}", a.get("error")),
        "link" => format!("{} is a link. A source cannot hold links: copy the file in instead.", a.file()),
        "unsendable_folder" => format!(
            "{} is {}, not a plugin's folder. Choose the folder that holds the plugin's cm-plugin.json.",
            a.get("folder"),
            match a.get("reason") {
                "root" => "the root of the disk",
                "home" => "your home folder or a folder above it",
                _ => "one of the system's folders",
            }
        ),
        "secret_file" => format!(
            "{} looks like it holds a secret (a key, a token or a password), so nothing is sent while it is in the plugin's folder. Move it out of the folder, then send the plugin again.",
            a.file()
        ),
        "special_file" => format!("{} is not a regular file or folder. Remove it.", a.file()),
        "bad_path" => format!(
            "{}: this name cannot go into a zip (not UTF-8, too long, or with a backslash or a control character). Rename it.",
            a.file()
        ),
        "icon_size" => format!(
            "The icon is {} pixels; it must be {size} × {size}.",
            a.get("found"),
            size = a.get("size")
        ),
        "icon_not_png" => "The icon is named .png but is not a PNG image.".to_owned(),
        "native_not_supported" => "cm-plugin cannot build native plugins yet.".to_owned(),
        "compiled_left_out" => format!(
            "{} is compiled code (.wasm, .cwasm, .so, .dylib, .dll or .exe), which a source never holds: it is left out, so the package will not have it either.",
            a.file()
        ),
        "too_many_entries" => format!(
            "There are {} files; a zip may hold at most {}.",
            a.get("found"),
            a.get("max")
        ),
        "too_big_uncompressed" => format!(
            "The files come to {}; at most {} unpacked.",
            a.size("bytes"),
            a.size("max_bytes")
        ),

        // An account plugin's skills, commands and agents.
        "account_not_markdown" => format!(
            "{}: only Markdown (.md) files may be in skills/, commands/ and agents/. Hooks, scripts, programs, .mcp.json and settings files are refused.",
            a.file()
        ),
        "account_undeclared" => format!(
            "{} is not declared in cm-plugin.json: add it to account.skills (the SKILL.md of its skill), account.commands or account.agents, or remove it.",
            a.file()
        ),
        "account_bad_name" => format!(
            "{}: names use only letters, digits, _, - and ., start with a letter, digit or _, have at most 64 characters, and the path under account/ at most 200.",
            a.file()
        ),
        "account_too_deep" => format!(
            "{} is too deep: at most {} folders under account/.",
            a.file(),
            a.get("max")
        ),
        "account_too_many" => format!(
            "skills/, commands/ and agents/ hold {} files and folders; at most {}.",
            a.get("found"),
            a.get("max")
        ),
        "account_too_large" => format!(
            "{} is {}; each file may be at most {}.",
            a.file(),
            a.size("bytes"),
            a.size("max_bytes")
        ),
        "account_too_much" => format!(
            "The skills, commands and agents come to {}; at most {} together.",
            a.size("bytes"),
            a.size("max_bytes")
        ),
        "account_not_text" => format!("{} is not UTF-8 text. Save it as UTF-8.", a.file()),
        "markdown_hidden" if a.get("kind") == "byte_order_mark" => "The file starts with a byte order mark (BOM), which some Windows editors add. Save it as UTF-8 without BOM.".to_owned(),
        "markdown_hidden" => format!(
            "This line has {}. Remove it: Claude would read words nobody sees.",
            character(&a)
        ),
        "markdown_shell" => "This line has ! right before a backtick: Claude Code would run what follows as a shell command when it loads the file, even inside a code block. Write it another way, for example with a space after the !.".to_owned(),
        "markdown_shell_block" => "This line opens a code block with ```! or ~~~!: Claude Code would run the whole block in the shell. Remove the !.".to_owned(),
        "markdown_mention" => "This line has @ before a name: Claude Code would read that file into the conversation. Write the path without @, or put a letter or digit right before the @.".to_owned(),
        "markdown_unclosed" => "The front matter that opens with --- on this line is never closed: end it with a line of ---.".to_owned(),
        "markdown_unreadable" => "This front matter line is not a plain `name: value` field. Quoted names, ? keys, anchors and {…} are refused.".to_owned(),
        "markdown_field" => format!(
            "The front matter field `{}` is not allowed in a {}: it could grant tools or run programs. Allowed: {}.",
            a.get("name"),
            a.get("kind"),
            a.get("allowed")
        ),

        // Dependencies.
        "no_cargo_toml" => "A Rust plugin needs a Cargo.toml at the root of its folder.".to_owned(),
        "cargo_workspace_missing" => "Cargo.toml has no [workspace] table. Add an empty [workspace] so the plugin builds on its own, not as part of a workspace around it.".to_owned(),
        "rust_package_missing" => format!(
            "No Cargo.toml in the folder has a package named {}, which build.rust.package names.",
            a.get("name")
        ),
        "not_cdylib" => format!(
            "The package {} builds no component: add crate-type = [\"cdylib\"] to its [lib].",
            a.get("name")
        ),
        "unreadable_toml" => format!("{} is not valid TOML.", a.file()),
        "git_dependency" => format!(
            "{} comes from git ({}). The store builds only from crates.io and registry.npmjs.org: depend on a published version.",
            a.get("name"),
            a.get("source")
        ),
        "other_source" => format!(
            "{} comes from {}, not from crates.io or registry.npmjs.org. Depend on a version published there.",
            a.get("name"),
            a.get("source")
        ),
        "path_missing" => format!(
            "{} points to {}, which does not exist.",
            a.get("name"),
            a.get("path")
        ),
        "path_outside" if a.has("sdk") => format!(
            "{} points to {}, outside the plugin's folder. If that is the plugin SDK, pass --sdk with the SDK's folder.",
            a.get("name"),
            a.get("path")
        ),
        "path_outside" => format!(
            "{} points to {}, outside the plugin's folder (or into target/, node_modules/ or a hidden folder). Move it into the folder or depend on a published version.",
            a.get("name"),
            a.get("path")
        ),
        "no_lockfile" => format!(
            "{} is missing: the store builds exactly the versions it locks. Create it (cargo generate-lockfile, npm install) and add it.",
            a.file()
        ),
        "shrinkwrap" => "npm-shrinkwrap.json would take the place of package-lock.json. Remove it; keep package-lock.json.".to_owned(),
        "unreadable_json" => format!("{} is not valid JSON.", a.file()),
        "no_package_json" => "A TypeScript plugin needs a package.json at the root of its folder.".to_owned(),
        "old_lockfile" => "package-lock.json is from npm 6 or older. Recreate it with npm 7 or later (npm install).".to_owned(),
        "no_integrity" => format!(
            "{} has no integrity hash in package-lock.json. Recreate the lockfile with npm install.",
            a.get("name")
        ),
        "install_scripts_ignored" => format!(
            "package.json has install scripts ({}). cm-plugin and the store never run them: the build must work without them.",
            a.get("names")
        ),
        "dependency_scripts_ignored" => format!(
            "These dependencies have install scripts, which are never run: {}.",
            a.get("names")
        ),
        "tool_version" => format!(
            "cm-plugin builds with {} {}; the lockfile has {}. Install exactly that version (npm install -D --save-exact {}@{}).",
            a.get("name"),
            a.get("pinned"),
            if a.get("found").is_empty() { "none" } else { a.get("found") },
            a.get("name"),
            a.get("pinned")
        ),
        "cargo_config_ignored" => format!(
            "{} is not read: the build uses no Cargo settings of the plugin's or yours.",
            a.file()
        ),
        "npmrc_ignored" => format!(
            "{} is not read: npm takes packages only from registry.npmjs.org.",
            a.file()
        ),
        "rust_toolchain_file" => format!(
            "{} is not read: plugins always build with Rust {rust}, and the store refuses a plugin that has this file. Remove it. For your editor and cargo to use the same version, run this in the plugin's folder: rustup override set {rust}",
            a.file(),
            rust = a.get("rust")
        ),

        // The SDK reached by a path.
        "sdk_folder_taken" => format!(
            "The plugin has its own {}: cm-sdk/ is where the source carries the SDK. Rename that folder.",
            a.file()
        ),
        "sdk_rewrite_failed" => format!("Could not move the SDK's paths in {}.", a.file()),
        "sdk_unreadable" => format!("Could not read {} of the SDK: {}", a.file(), a.get("error")),
        "sdk_path_outside" => format!(
            "{} of the SDK depends on {}, outside the SDK.",
            a.file(),
            a.get("path")
        ),

        // Tools and folders.
        "unwritable_folder" => format!("Could not write {}: {}", a.get("folder"), a.get("error")),
        "cargo_fetch_failed" => "cargo fetch failed: is Cargo.lock up to date (cargo generate-lockfile) and the network reachable?".to_owned(),
        "cargo_vendor_failed" => "cargo vendor failed.".to_owned(),
        "npm_ci_failed" => "npm ci failed: does package-lock.json match package.json (npm install), and is the network reachable when fetching?".to_owned(),
        "rust_missing" => format!(
            "Rust is not installed. Install rustup (https://rustup.rs), then: rustup toolchain install {} --target {}",
            a.get("rust"),
            a.get("target")
        ),
        "rust_toolchain_missing" => format!(
            "Rust {rust} is not installed: rustup toolchain install {rust} --target {}",
            a.get("target"),
            rust = a.get("rust")
        ),
        "rust_version" => format!(
            "Plugins build with Rust {}, but rustc says {}. Install it with rustup: rustup toolchain install {} --target {}",
            a.get("rust"),
            a.get("found"),
            a.get("rust"),
            a.get("target")
        ),
        "rust_target_missing" => format!(
            "Rust {rust} has no {target}: rustup target add {target} --toolchain {rust}",
            rust = a.get("rust"),
            target = a.get("target")
        ),
        "node_missing" => format!(
            "Node.js is not installed. Install Node.js {} or later (https://nodejs.org).",
            a.get("node")
        ),
        "node_version" => format!(
            "Node.js {} is too old; install {} or later.",
            a.get("found"),
            a.get("node")
        ),
        "npm_missing" => "npm is not installed; it comes with Node.js.".to_owned(),
        "npm_version" => format!(
            "npm {} is too old; install npm {} or later.",
            a.get("found"),
            a.get("npm")
        ),
        "vendor_missing" => format!(
            "{} holds no dependencies from cm-plugin fetch. Run cm-plugin fetch --into {} first.",
            a.get("folder"),
            a.get("folder")
        ),
        "vendor_stale" => format!(
            "The dependencies in {} were fetched for another lockfile. Fetch them again.",
            a.get("folder")
        ),
        "vendor_platform" => format!(
            "The dependencies in {} were fetched on {}, this is {}: npm picks some packages by system. Fetch them here.",
            a.get("folder"),
            a.get("found"),
            a.get("platform")
        ),

        // Building.
        "build_failed" => "The build failed; see what the compiler wrote.".to_owned(),
        "no_tsconfig" => "A TypeScript plugin needs a tsconfig.json at the root of its folder for the type check.".to_owned(),
        "typecheck_failed" => "The type check found errors; see what tsc wrote.".to_owned(),
        "sdk_wit_missing" => format!(
            "The installed {} has no wit/ folder.",
            a.get("package")
        ),
        "componentize_failed" => "jco could not build the component; see what it wrote.".to_owned(),
        "component_too_large" => format!(
            "plugin.wasm is {}; at most {}.",
            a.size("bytes"),
            a.size("max_bytes")
        ),
        "not_component" => format!("plugin.wasm is not a WebAssembly component: {}.", a.get("error")),
        "node_global" => {
            let mut text = format!(
                "The plugin uses {}, which plugins do not have: ",
                a.code_list("global", ", ", " or ")
            );
            if a.has("instead") {
                text.push_str(&format!("use the SDK's `{}` instead.", a.get("instead")));
            } else {
                text.push_str("leave it out.");
            }
            if a.get("module") == "node:console" {
                text.push_str(" `TextEncoder`, `TextDecoder`, `Buffer` and `process` bring in `console` too.");
            }
            text.push_str(&format!(
                " jco imports {} for it; it may be a package the plugin depends on that uses it.",
                a.get("import")
            ));
            text
        }
        "wasi_random" => format!(
            "The component imports {}, which the app does not give plugins. In Rust, HashMap and HashSet need it: use BTreeMap and BTreeSet, or give them a hasher of your own.",
            a.get("import")
        ),
        "component_import" => format!(
            "The component imports {}; plugins get only the plugin API, wasi:cli and wasi:clocks.",
            a.get("import")
        ),
        "private_path" if a.get("what") == "home" => format!(
            "{} holds the path of your home folder. Check what writes it there.",
            a.file()
        ),
        "private_path" => format!(
            "{} holds your user name. Check what writes it there.",
            a.file()
        ),

        // The package.
        "package_bad_path" => format!(
            "{} cannot go into a package: names use A–Z, a–z, 0–9, _, - and ., start with a letter, digit or _, and do not end with a dot.",
            a.file()
        ),
        "package_duplicate" => format!(
            "{} and {} would be the same file on computers that ignore case, or one is the other's folder. Rename one.",
            a.file(),
            a.get("other")
        ),
        _ => return None,
    };
    Some(text)
}
