//! Why an agent cannot run now, in plain words in the user's language; the main account's
//! Claude Code reads English.

use cm_model::Language;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::team) enum Problem {
    NotFound,
    NotExecutable,
    /// `--version` failed; what it said, or why it could not run.
    VersionFailed(String),
    SignedOut,
    /// It did not answer in time when asked for its models.
    TimedOut,
    /// What it answered could not be read.
    Unreadable,
    /// Gemini CLI and custom programs give no list of models.
    NoModelList,
}

impl Problem {
    pub(in crate::team) fn text(&self, language: Language) -> String {
        match (self, language) {
            (Self::NotFound, Language::En) => {
                "The program was not found. It may have been moved or uninstalled; choose it again."
                    .into()
            }
            (Self::NotFound, Language::ZhTw) => {
                "找不到程式，可能已經移動或解除安裝；請重新選擇程式。".into()
            }
            (Self::NotFound, Language::ZhCn) => {
                "找不到程序，可能已被移动或卸载；请重新选择程序。".into()
            }
            (Self::NotFound, Language::Ja) => {
                "プログラムが見つかりません。移動またはアンインストールされた可能性があります。もう一度選択してください。".into()
            }
            (Self::NotExecutable, Language::En) => {
                "The file is not a program this computer can run.".into()
            }
            (Self::NotExecutable, Language::ZhTw) => "這個檔案不是這台電腦能執行的程式。".into(),
            (Self::NotExecutable, Language::ZhCn) => "这个文件不是这台电脑能运行的程序。".into(),
            (Self::NotExecutable, Language::Ja) => {
                "このファイルは、このコンピュータで実行できるプログラムではありません。".into()
            }
            (Self::VersionFailed(reason), Language::En) => {
                format!("Running it with --version failed: {reason}")
            }
            (Self::VersionFailed(reason), Language::ZhTw) => {
                format!("以 --version 執行失敗：{reason}")
            }
            (Self::VersionFailed(reason), Language::ZhCn) => {
                format!("使用 --version 运行失败：{reason}")
            }
            (Self::VersionFailed(reason), Language::Ja) => {
                format!("--version を付けた実行に失敗しました：{reason}")
            }
            (Self::SignedOut, Language::En) => {
                "It is not signed in. Sign it in once in a terminal, then check again.".into()
            }
            (Self::SignedOut, Language::ZhTw) => {
                "尚未登入。請先在終端機登入一次，再重新檢查。".into()
            }
            (Self::SignedOut, Language::ZhCn) => "尚未登录。请先在终端中登录一次，然后重新检查。".into(),
            (Self::SignedOut, Language::Ja) => {
                "サインインしていません。ターミナルで一度サインインしてから、もう一度確認してください。".into()
            }
            (Self::TimedOut, Language::En) => {
                "It did not answer within 15 seconds. Try again in a moment.".into()
            }
            (Self::TimedOut, Language::ZhTw) => "15 秒內沒有回應，請稍後再試。".into(),
            (Self::TimedOut, Language::ZhCn) => "15 秒内没有响应，请稍后重试。".into(),
            (Self::TimedOut, Language::Ja) => {
                "15 秒以内に応答がありませんでした。しばらくしてからもう一度お試しください。".into()
            }
            (Self::Unreadable, Language::En) => {
                "Its list of models could not be read. Check that it starts in a terminal, then try again.".into()
            }
            (Self::Unreadable, Language::ZhTw) => {
                "無法讀取它的模型清單。請確認它能在終端機啟動，再試一次。".into()
            }
            (Self::Unreadable, Language::ZhCn) => {
                "无法读取它的模型列表。请确认它能在终端中启动，然后重试。".into()
            }
            (Self::Unreadable, Language::Ja) => {
                "モデルの一覧を読み取れませんでした。ターミナルで起動できることを確認してから、もう一度お試しください。".into()
            }
            (Self::NoModelList, Language::En) => {
                "It does not offer a list of models; it uses its own setting.".into()
            }
            (Self::NoModelList, Language::ZhTw) => "它沒有提供模型清單，會使用它自己的設定。".into(),
            (Self::NoModelList, Language::ZhCn) => "它没有提供模型列表，将使用它自己的设置。".into(),
            (Self::NoModelList, Language::Ja) => {
                "モデルの一覧がないため、プログラム自身の設定を使います。".into()
            }
        }
    }

    /// A task can still start; the agent may say why it fails then.
    pub(in crate::team) fn is_blocking(&self) -> bool {
        matches!(self, Self::NotFound | Self::NotExecutable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn problems_read_in_the_users_language() {
        assert!(
            Problem::NotFound
                .text(Language::En)
                .starts_with("The program was not found")
        );
        assert_eq!(
            Problem::VersionFailed("exit code 1".into()).text(Language::ZhTw),
            "以 --version 執行失敗：exit code 1"
        );
        assert!(Problem::SignedOut.text(Language::ZhCn).contains("登录"));
        assert!(
            Problem::VersionFailed("exit code 1".into())
                .text(Language::Ja)
                .ends_with("：exit code 1")
        );
        assert!(Problem::NotExecutable.is_blocking());
        assert!(!Problem::SignedOut.is_blocking());
    }
}
