//! Notes in Japanese.

use super::Note;

impl Note {
    pub(super) fn japanese(&self) -> String {
        match self {
            Self::Starting { base } => {
                format!("{base} から始めます。コミットしていない変更は含まれません。")
            }
            Self::WorktreeQueued {
                base,
                is_capacity: false,
                ahead,
            } => format!(
                "同じリポジトリで別のタスクのワークツリーを作成中です。互いに遅くならないよう一つずつ作ります。{}。順番が来たら {base} から始めます。",
                line(*ahead)
            ),
            Self::WorktreeQueued {
                base,
                is_capacity: true,
                ahead,
            } => format!(
                "ワークツリーの作成を待っています。互いに遅くならないよう、Claude Manager はすべてのリポジトリを合わせて一度に {} 個まで作ります。{}。順番が来たら {base} から始めます。",
                crate::team::worktrees::MAX_MAKING,
                line(*ahead)
            ),
            Self::BranchTaken { taken, used } => format!(
                "{taken} はすでにあるため、{used} を使います。対応は不要です。{used} をレビューしてください。"
            ),
            Self::FilesSetAside {
                folder,
                is_kept: true,
            } => format!("クリーンアップが完了せず、ワークツリーの一部のファイルは同じ名前がすでにあるため戻せませんでした。{folder} にあります。タスクを続ける前に戻すか削除してください。"),
            Self::FilesSetAside {
                folder,
                is_kept: false,
            } => format!("クリーンアップが完了しませんでした。ワークツリーのファイルは {folder} に退避してあり、タスクが次にそこで作業する前に Claude Manager が戻します。"),
            Self::InvalidFolder => "タスクのフォルダが無効です。".into(),
            Self::HelperDidNotStart { helper, problem } => format!(
                "{helper} のサンドボックスを起動できませんでした：{problem}。Claude Manager で {helper} を一度起動して原因を確認してから、タスクを再開してください。"
            ),
            Self::BranchFailed { problem } => format!("ブランチを準備できませんでした：{problem}"),
            Self::FolderNotShared {
                helper,
                problem: None,
            } => format!(
                "リポジトリが {helper} と共有されていません。Claude Manager でフォルダを {helper} と共有してから「もう一度試す」を押してください。タスクは続きから進み、渡し直す必要はありません。"
            ),
            Self::FolderNotShared {
                helper,
                problem: Some(problem),
            } => format!(
                "{helper} が始める前に、Claude Manager はリポジトリを {helper} と共有できませんでした：{problem}。対処してから「もう一度試す」を押してください。タスクは続きから進み、渡し直す必要はありません。"
            ),
            Self::NoTeamAccount { agent, folder } => format!(
                "チームのどのアカウントも {folder} を変更できません。{agent} の worktree は、いずれかのアカウントのサンドボックスで git が作ります。チームの監工かほかのアカウントに、変更できる形でこのフォルダを共有してください。タスクは自動で始まります。"
            ),
            Self::FolderReadOnly { helper } => format!(
                "{helper} はリポジトリを読み取ることしかできません。Claude Manager で {helper} がこのフォルダを変更できるようにしてから「もう一度試す」を押してください。タスクは続きから進み、渡し直す必要はありません。"
            ),
            Self::ClaudeDidNotStart { helper, problem } => format!(
                "{helper} で Claude Code を起動できませんでした：{problem}。{helper} を開いて Claude Code を確認してから、タスクを再開してください。"
            ),
            Self::ToolsMissing { helper, servers } => format!(
                "{helper} の Claude Code は {} のツールに接続できないまま起動しました（MCP サーバーに接続できませんでした）。作業を始める前に Claude Manager が実行を止めました。",
                servers.join("・")
            ),
            Self::BranchUnread { problem } => format!("ブランチを読み取れませんでした：{problem}"),
            Self::PausedBeforeStart => "作業を再開する前に一時停止しました。".into(),
            Self::TimedOut { minutes } => format!(
                "上限の {minutes} 分を超えたため停止しました。返信すると同じ会話で続けられます。"
            ),
            Self::StoppedWhileRunning => {
                "タスクの実行中に Claude Manager が停止しました。再開すると続きから作業します。"
                    .into()
            }
            Self::StoppedBeforeStart => "タスクの開始前に Claude Manager が停止しました。".into(),
            Self::NoConversation => "Claude Code は会話を始める前に終了しました。".into(),
            Self::Paused { step, host_jobs } => {
                let mut note = match step {
                    Some(step) => format!(
                        "「{step}」が終わる前に一時停止しました。このステップは完了していない可能性があります。"
                    ),
                    None => "ステップの完了後に一時停止しました。".to_owned(),
                };
                if !host_jobs.is_empty() {
                    note.push_str("このコンピュータで始めたバックグラウンドジョブも一緒に停止しました：");
                    note.push_str(&host_jobs.join("、"));
                    note.push('。');
                }
                note
            }
            Self::SignedOut { helper } => format!(
                "{helper} の Claude Code がサインインしていません。{helper} を開いて Claude にサインインしてから「もう一度試す」を押してください。タスクは続きから進み、渡し直す必要はありません。"
            ),
            Self::UsageLimit {
                helper,
                reset,
                window,
            } => {
                let limit = match window {
                    Some(cm_proto::TeamQuotaWindow::FiveHour) => "5 時間の利用上限に達しました",
                    Some(cm_proto::TeamQuotaWindow::Weekly) => "週の利用上限に達しました",
                    None => "使用量の上限に達しました",
                };
                match reset {
                    Some(reset) => format!("{helper} は Claude の{limit}。上限は {reset} にリセットされます。Claude Manager が回復を待つか、別のアカウントに自動で引き継ぎます。"),
                    None => format!("{helper} は Claude の{limit}。Claude Manager が回復を待つか、別のアカウントに自動で引き継ぎます。"),
                }
            }
            Self::ReportedError { line } => format!("Claude Code がエラーを報告しました：{line}"),
            Self::HelperStopped { helper } => format!(
                "作業中に {helper} のサンドボックスが停止しました。タスクを再開すると続きから作業します。"
            ),
            Self::NoReport { code, reason } => match reason {
                Some(reason) => format!(
                    "Claude Code はレポートを残さずに終了しました（終了コード {code}）：{reason}"
                ),
                None => format!("Claude Code はレポートを残さずに終了しました（終了コード {code}）。"),
            },
            Self::AgentDidNotStart { agent, problem } => format!(
                "このコンピュータで {agent} を起動できませんでした：{problem}。Claude Manager の「協力者」で {agent} を確認してから、もう一度お試しください。"
            ),
            Self::AgentSignedOut { agent } => format!(
                "このコンピュータで {agent} がサインインしていません。ターミナルで一度サインインしてから、タスクを再開してください。"
            ),
            Self::AgentUsageLimit { agent, reset } => match reset {
                Some(reset) => format!(
                    "{agent} は使用量の上限に達しました。上限は {reset} にリセットされます。その後でタスクを再開するか、ほかの協力者に渡してください。"
                ),
                None => format!(
                    "{agent} は使用量の上限に達しました。あとでタスクを再開するか、ほかの協力者に渡してください。"
                ),
            },
            Self::AgentModelRefused {
                agent,
                model,
                reason,
                instead,
                was_default,
            } => {
                let reason = reason.trim_end_matches('.');
                match (instead, was_default) {
                    (Some(instead), _) => format!(
                        "{agent} はモデル {model} を使えません：{reason}。Claude Manager は今後 {agent} にこのモデルを提示しません。タスクに返信すると {instead} でやり直します。ほかのモデルを選んで渡し直すこともできます。"
                    ),
                    (None, true) => format!(
                        "{agent} は既定のモデル {model} を使えません：{reason}。現在のサインインではこのモデルを使えません（プランの期限が切れた、またはプランに含まれていないなど）。{agent} のサブスクリプションとサインインを確認するか、Claude Manager の「協力者」で {agent} に別のモデルを選んでから「もう一度試す」を押してください。"
                    ),
                    (None, false) => format!(
                        "{agent} はモデル {model} を使えません：{reason}。Claude Manager は今後 {agent} にこのモデルを提示しません。タスクに返信すると {agent} の既定のモデルでやり直します。ほかのモデルを選んで渡し直すこともできます。"
                    ),
                }
            }
            Self::AgentReportedError { agent, line } => {
                format!("{agent} がエラーを報告しました：{line}")
            }
            Self::AgentNoReport {
                agent,
                code,
                reason,
            } => match reason {
                Some(reason) => format!(
                    "{agent} はレポートを残さずに終了しました（終了コード {code}）：{reason}"
                ),
                None => format!("{agent} はレポートを残さずに終了しました（終了コード {code}）。"),
            },
            Self::AgentNoConversation { agent } => {
                format!("{agent} は会話を始める前に終了しました。")
            }
            Self::GitGuardMoved => "Git 保護が worktree の .git ファイルを隔離したため、git はこの worktree を使えません。「共有フォルダ」で「Git 保護」を開いて確認し、問題がなければ元に戻してから、もう一度お試しください。".into(),
            Self::Yielded { to } => format!(
                "緊急タスク「{to}」を先に始めるため、ステップの区切りで一時停止しました。空きができると同じ会話で自動的に続きを行います。"
            ),
            Self::HandingOver { from, cause } => format!("{from} はこのタスクの作業をやめました：{}。同じロールの次のメンバーが、同じ worktree とブランチで続きを行います。", japanese_cause(*cause)),
            Self::Requeued => "タスクの実行中に Claude Manager が停止しました。担当先に空きができると同じ会話で自動的に続きを行います。".into(),
            Self::Retrying { attempt, of, reason } => format!(
                "開始直後に失敗しました：{reason}。Claude Manager が自動的にもう一度試します（{of} 回中 {attempt} 回目）。"
            ),
            Self::Interrupted { reason } => format!(
                "担当先の実行が報告前に終了しました：{reason}。自動的に続きを行います（会話があれば同じ会話で）。"
            ),
            Self::GaveUp { attempts, reason } => format!(
                "{attempts} 回続けて失敗しました：{reason}。担当先を確認してから「もう一度試す」を押すか、別の担当先に割り当ててください。"
            ),
            Self::Unresponsive {
                helper,
                minutes,
                step,
            } => {
                let place = match step {
                    Some(step) => format!("「{step}」の実行中に"),
                    None => "ステップの合間に".to_owned(),
                };
                format!(
                    "{helper} は{place} {minutes} 分間出力がなかったため、Claude Manager はこの実行を停止し、状況を確認してから続けるよう依頼しました。"
                )
            }
            Self::NoProgress {
                helper,
                checks,
                minutes,
            } => format!(
                "Claude Manager が {helper} に状況の確認と続行を {checks} 回依頼しましたが、進捗は戻りませんでした。最後の実行は {minutes} 分間出力がなかったため停止しました。{helper} を確認してから「もう一度試す」を押すか、別の担当先に割り当ててください。"
            ),
            Self::ErrorAfterReport { reason } => format!(
                "担当先は報告した後、エラーで終了しました：{reason}。報告は有効です。"
            ),
            Self::LimitWait {
                worker,
                until,
                window,
            } => {
                let until = super::local(*until);
                match window {
                    Some(cm_proto::TeamQuotaWindow::FiveHour) => format!("{worker} は 5 時間の利用上限に達したため、{until} までタスクを受けません。タスクは回復を待ち、同じ会話で自動的に続きを行います。"),
                    Some(cm_proto::TeamQuotaWindow::Weekly) => format!("{worker} は週の利用上限に達したため、{until} までタスクを受けません。タスクは余裕のある別のアカウントに渡り、同じ作業フォルダーとブランチで続きを行います。受けられるアカウントがないときは、最初に回復するアカウントを待ちます。"),
                    None => format!("{worker} は利用上限に達したため、{until} までタスクを受けません。タスクは空いている担当先を待ち、自動的に続きを行います。"),
                }
            }
            Self::ConversationMissing { helper } => format!("{helper} はこのタスクの会話を再開できなかったため、同じ作業フォルダーとブランチで引き継ぎメモを付けて続けます。フォルダー内の作業はそのまま残っています。"),
            Self::DiskFull { helper } => format!(
                "{helper} のサンドボックスのディスクに空きがありません（No space left on device）。{helper} のサンドボックスの空き容量を増やしてから「もう一度試す」を押してください。"
            ),
            Self::AgentDiskFull { agent } => format!(
                "このコンピュータのディスクに空きがありません（No space left on device）。{agent} は作業できませんでした。空き容量を増やしてから「もう一度試す」を押してください。"
            ),
            Self::ClaudeVersionNotAllowed { helper, max: Some(max) } => format!(
                "{helper} の組織が許可している Claude Code はバージョン {max} までで、{helper} のサンドボックスに入っているものはそれより新しいため起動しませんでした。{helper} のターミナルで `claude install {max}` を実行してから「もう一度試す」を押してください。"
            ),
            Self::ClaudeVersionNotAllowed { helper, max: None } => format!(
                "{helper} の組織は、{helper} のサンドボックスに入っているものより古い Claude Code しか許可していないため起動しませんでした。{helper} のターミナルで `claude install <バージョン>`（組織が許可する最新のバージョン）を実行してから「もう一度試す」を押してください。"
            ),
            Self::Escalated {
                rejections,
                members: 1,
            } => format!(
                "ただ 1 人のメンバーが受け入れてもらえませんでした。さらに {rejections} 回差し戻され、役割にはほかに担当できる人がいません。監工が分け直すか書き直します。"
            ),
            Self::Escalated {
                rejections,
                members: 0,
            } => format!(
                "メンバーが受け入れてもらえませんでした。さらに {rejections} 回差し戻されました。監工が分け直すか書き直します。"
            ),
            Self::Escalated {
                rejections,
                members,
            } => format!(
                "{members} 人のメンバーが受け入れてもらえませんでした。担当を替えた後も {rejections} 回差し戻されました。監工が分け直すか書き直します。"
            ),
            Self::MergeConflict {
                files,
                check,
                integration,
            } => {
                let why = match check {
                    Some(check) => format!("マージ後のチェック {check} が通りませんでした"),
                    None => format!("競合しています：{}", super::merge_files(files)),
                };
                match integration {
                    Some(title) => format!("ゴールの統合ブランチへのマージが止まりました：{why}。「{title}」が解決し、受け入れられるとマージが続きます。"),
                    None => format!("ゴールの統合ブランチへのマージが止まりました：{why}。解決するタスクを引き受けられるメンバーがまだいないため、監工に知らせました。"),
                }
            }
        }
    }
}

/// 「次が順番です」「前に 2 個あります」。
fn line(ahead: u32) -> String {
    match ahead {
        0 => "次が順番です".to_owned(),
        ahead => format!("前に {ahead} 個あります"),
    }
}

fn japanese_cause(cause: cm_proto::TeamHandoverCause) -> &'static str {
    use cm_proto::TeamHandoverCause as Cause;
    match cause {
        Cause::WeeklyLimit => "7 日間の使用上限に達しました",
        Cause::FiveHourLimit => "5 時間の使用上限に達しました",
        Cause::Failures => "何度も続けて失敗しました",
        Cause::SignInEnded => "Claude Code のサインインが切れました",
        Cause::MemberHeld => "一時停止されました",
        Cause::MemberRemoved => "このロールから外れました",
        Cause::Unavailable => "今は実行できません",
        Cause::Rerouted => "このロールに担当できるメンバーがいませんでした",
        Cause::Escalated => "2 回差し戻されました",
    }
}
