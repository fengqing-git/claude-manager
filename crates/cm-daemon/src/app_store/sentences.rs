//! What the app says a plugin may do, word for word in its four languages. The install panel and
//! the plugins page say these, made from the signed package; the store's own words are never used
//! for it. The Traditional Chinese ones are also the 「安裝時的說明」 of the capability table in
//! `docs/plugins.md`, which a test holds them to.

use cm_model::Language;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Group {
    /// What it can see.
    Sees,
    /// What it can do.
    Does,
}

pub(crate) struct Sentence {
    pub(crate) scope: &'static str,
    pub(crate) group: Group,
    zh_tw: &'static str,
    zh_cn: &'static str,
    en: &'static str,
    ja: &'static str,
}

impl Sentence {
    pub(crate) fn text(&self, language: Language) -> &'static str {
        match language {
            Language::ZhTw => self.zh_tw,
            Language::ZhCn => self.zh_cn,
            Language::En => self.en,
            Language::Ja => self.ja,
        }
    }
}

/// In the order the app shows them, whatever order a plugin lists its scopes in.
pub(crate) const SENTENCES: [Sentence; 18] = [
    Sentence {
        scope: "accounts.read",
        group: Group::Sees,
        zh_tw: "讀取你的帳號、狀態、額度與 Claude 說明檔",
        zh_cn: "读取你的账号、状态、额度与 Claude 说明文件",
        en: "Read your accounts, their status and usage, and their Claude instructions",
        ja: "アカウントとその状態、使用量、Claude への指示を読み取る",
    },
    Sentence {
        scope: "chat.read",
        group: Group::Sees,
        zh_tw: "讀取你的對話內容、把對話標為已讀",
        zh_cn: "读取你的对话内容、把对话标为已读",
        en: "Read your conversations and mark them as read",
        ja: "会話の内容を読み取り、既読にする",
    },
    Sentence {
        scope: "crew.read",
        group: Group::Sees,
        zh_tw: "讀取你的協作專案與任務",
        zh_cn: "读取你的协作项目与任务",
        en: "Read your collaboration projects and tasks",
        ja: "コラボレーションのプロジェクトとタスクを読み取る",
    },
    Sentence {
        scope: "sessions.host",
        group: Group::Does,
        zh_tw: "每次經你同意後，讓另一台電腦操作這台電腦上的 Claude Manager",
        zh_cn: "每次经你同意后，让另一台电脑操作这台电脑上的 Claude Manager",
        en: "Let another computer control Claude Manager on this one, only after you agree each time",
        ja: "あなたが毎回許可したうえで、別のコンピュータからこのコンピュータの Claude Manager を操作できるようにする",
    },
    Sentence {
        scope: "windows.linked",
        group: Group::Does,
        zh_tw: "開一個視窗，操作另一台電腦上的 Claude Manager",
        zh_cn: "打开一个窗口，操作另一台电脑上的 Claude Manager",
        en: "Open a window that controls Claude Manager on another computer",
        ja: "別のコンピュータの Claude Manager を操作するウィンドウを開く",
    },
    Sentence {
        scope: "ui.floating",
        group: Group::Does,
        zh_tw: "在螢幕角落顯示浮在最上層的小視窗，App 沒開時也會出現",
        zh_cn: "在屏幕角落显示浮在最上层的小窗口，App 没开时也会出现",
        en: "Show a small window above all others in a corner of your screen, even when the app is closed",
        ja: "画面の隅に、ほかのウィンドウより手前に小さなウィンドウを表示する。アプリを開いていないときも表示される",
    },
    Sentence {
        scope: "backend.token",
        group: Group::Does,
        zh_tw: "以你的會員身分連到 Claude Manager 的伺服器，只能使用這個插件自己的服務",
        zh_cn: "以你的会员身份连到 Claude Manager 的服务器，只能使用这个插件自己的服务",
        en: "Connect to Claude Manager’s server as you, only for this plugin’s own service",
        ja: "あなたの会員アカウントで Claude Manager のサーバーに接続する。使えるのはこのプラグイン専用のサービスだけ",
    },
    Sentence {
        scope: "accounts.control",
        group: Group::Does,
        zh_tw: "新增、啟動、停止與調整你的帳號",
        zh_cn: "新增、启动、停止与调整你的账号",
        en: "Add, start, stop and change your accounts",
        ja: "アカウントを追加、起動、停止、変更する",
    },
    Sentence {
        scope: "chat.send",
        group: Group::Does,
        zh_tw: "用你的帳號開 Claude 對話並傳訊息、整理對話；它開的對話只能讀你挑的資料夾",
        zh_cn: "用你的账号开 Claude 对话并发消息、整理对话；它开的对话只能读你挑的文件夹",
        en: "Use your accounts to open Claude conversations, message them and organize \
             conversations; the ones it opens can only read the folders you pick",
        ja: "あなたのアカウントで Claude との会話を開いてメッセージを送り、会話を整理する。\
             開いた会話が読めるのは、あなたが選んだフォルダだけ",
    },
    Sentence {
        scope: "crew.write",
        group: Group::Does,
        zh_tw: "管理你的協作：派工、討論、停止任務；能透過協作成員在你的電腦上執行程式",
        zh_cn: "管理你的协作：派工、讨论、停止任务；能通过协作成员在你的电脑上执行程序",
        en: "Manage your collaborations: assign work, join discussions and stop tasks; can run programs on your computer through collaboration members",
        ja: "コラボレーションを管理する：作業の割り当て、話し合い、タスクの停止。メンバーを通じてあなたのコンピュータでプログラムを実行できる",
    },
    Sentence {
        scope: "proxies",
        group: Group::Does,
        zh_tw: "管理代理伺服器",
        zh_cn: "管理代理服务器",
        en: "Manage your proxies",
        ja: "プロキシを管理する",
    },
    Sentence {
        scope: "folders",
        group: Group::Does,
        zh_tw: "管理共用資料夾",
        zh_cn: "管理共享文件夹",
        en: "Manage your shared folders",
        ja: "共有フォルダを管理する",
    },
    Sentence {
        scope: "mcp",
        group: Group::Does,
        zh_tw: "移除 MCP 伺服器",
        zh_cn: "移除 MCP 服务器",
        en: "Remove MCP servers",
        ja: "MCP サーバを削除する",
    },
    Sentence {
        scope: "ssh",
        group: Group::Does,
        zh_tw: "管理 SSH 伺服器與連接埠",
        zh_cn: "管理 SSH 服务器与端口",
        en: "Manage your SSH servers and ports",
        ja: "SSH サーバーとポートを管理する",
    },
    Sentence {
        scope: "browser",
        group: Group::Does,
        zh_tw: "使用帳號的瀏覽器，並設定它能開啟哪些本機連接埠",
        zh_cn: "使用账号的浏览器，并设置它能打开哪些本机端口",
        en: "Use your accounts’ browsers and choose which local ports they can open",
        ja: "アカウントのブラウザを使い、開けるローカルポートを設定する",
    },
    Sentence {
        scope: "sharePages",
        group: Group::Does,
        zh_tw: "管理分享連結",
        zh_cn: "管理分享链接",
        en: "Manage your share links",
        ja: "共有リンクを管理する",
    },
    Sentence {
        scope: "settings",
        group: Group::Does,
        zh_tw: "讀取與修改 App 設定、查看系統狀態與磁碟用量",
        zh_cn: "读取与修改 App 设置、查看系统状态与磁盘用量",
        en: "Read and change the app’s settings, and see system status and disk usage",
        ja: "アプリの設定を読み取り、変更し、システムの状態とディスク使用量を確認する",
    },
    Sentence {
        scope: "notify",
        group: Group::Does,
        zh_tw: "傳送通知給你",
        zh_cn: "向你发送通知",
        en: "Send you notifications",
        ja: "あなたに通知を送る",
    },
];

/// Scopes every plugin has or that come with something else it declares, never said: its own
/// storage, its pages (`ui`), and `network`, which is said one host at a time.
const UNSAID: [&str; 3] = ["storage", "ui", "network"];

/// Whether this version of the app knows `scope`.
pub(crate) fn is_known(scope: &str) -> bool {
    UNSAID.contains(&scope) || sentence(scope).is_some()
}

pub(crate) fn sentence(scope: &str) -> Option<&'static Sentence> {
    SENTENCES.iter().find(|sentence| sentence.scope == scope)
}

/// The sentence for connecting to `host`.
pub(crate) fn connect(host: &str, language: Language) -> String {
    match language {
        Language::ZhTw => format!("連線到：{host}"),
        Language::ZhCn => format!("连接到：{host}"),
        Language::En => format!("Connect to {host}"),
        Language::Ja => format!("{host} に接続する"),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    /// The 「安裝時的說明」 of each row of the capability table in `docs/plugins.md`.
    fn documented() -> BTreeMap<String, String> {
        let text = include_str!("../../../../docs/plugins.md");
        let table = text
            .split("| 能力 | 涵蓋（公開名稱） | 安裝時的說明 |")
            .nth(1)
            .expect("docs/plugins.md has the capability table");
        table
            .lines()
            .skip(2)
            .take_while(|line| line.starts_with('|'))
            .map(|line| {
                let cells: Vec<&str> = line.trim_matches('|').split(" | ").collect();
                let scope = cells[0].trim().trim_matches('`').to_owned();
                (scope, cells[cells.len() - 1].trim().to_owned())
            })
            .collect()
    }

    #[test]
    fn says_what_the_documentation_says() {
        let documented = documented();
        assert!(documented.len() >= 17, "{documented:?}");
        for (scope, text) in &documented {
            let sentence = sentence(scope).unwrap_or_else(|| panic!("no sentence for {scope}"));
            assert_eq!(sentence.text(Language::ZhTw), text, "{scope}");
        }
        // Notifications come from the plugin host, not from a method the table lists.
        let said: Vec<&str> = SENTENCES
            .iter()
            .map(|sentence| sentence.scope)
            .filter(|scope| *scope != "notify")
            .collect();
        let mut listed: Vec<&str> = documented.keys().map(String::as_str).collect();
        let mut sorted = said.clone();
        sorted.sort_unstable();
        listed.sort_unstable();
        assert_eq!(sorted, listed);
    }

    #[test]
    fn knows_every_scope_a_manifest_may_list() {
        let manifest = [
            "accounts.read",
            "accounts.control",
            "chat.read",
            "chat.send",
            "crew.read",
            "crew.write",
            "proxies",
            "folders",
            "mcp",
            "ssh",
            "browser",
            "sharePages",
            "settings",
            "notify",
            "network",
            "storage",
            "ui",
            "sessions.host",
            "windows.linked",
            "ui.floating",
            "backend.token",
        ];
        for scope in manifest {
            assert!(is_known(scope), "{scope}");
        }
        for scope in cm_plugin_channel::RESERVED_PERMISSIONS {
            assert!(manifest.contains(scope), "{scope}");
        }
        assert!(!is_known("clipboard"));
        for language in Language::ALL.iter().copied() {
            for sentence in &SENTENCES {
                assert!(!sentence.text(language).is_empty());
            }
        }
        assert_eq!(
            connect("api.open-meteo.com", Language::ZhTw),
            "連線到：api.open-meteo.com"
        );
        assert_eq!(
            connect("api.open-meteo.com", Language::Ja),
            "api.open-meteo.com に接続する"
        );
    }
}
