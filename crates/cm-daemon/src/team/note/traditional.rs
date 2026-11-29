//! Notes in Traditional Chinese, as used in Taiwan.

use super::Note;

impl Note {
    pub(super) fn chinese(&self) -> String {
        match self {
            Self::Starting { base } => format!("從 {base} 開始；未 commit 的變更不包含在內。"),
            Self::WorktreeQueued {
                base,
                is_capacity: false,
                ahead,
            } => format!(
                "同一個儲存庫正在幫另一張任務建立工作樹，一次只建一個，免得互相拖慢；{}，輪到後從 {base} 開始。",
                line(*ahead)
            ),
            Self::WorktreeQueued {
                base,
                is_capacity: true,
                ahead,
            } => format!(
                "正在排隊建立工作樹：Claude Manager 所有儲存庫合計一次最多建 {} 個，免得互相拖慢；{}，輪到後從 {base} 開始。",
                crate::team::worktrees::MAX_MAKING,
                line(*ahead)
            ),
            Self::BranchTaken { taken, used } => {
                format!("{taken} 已經存在，改用 {used}。不需要處理，審查 {used} 即可。")
            }
            Self::FilesSetAside {
                folder,
                is_kept: true,
            } => format!("清理沒有完成，工作樹有些檔案因為名稱已被佔用而放不回去：它們在 {folder}。請先搬回去（或刪掉）再讓任務繼續。"),
            Self::FilesSetAside {
                folder,
                is_kept: false,
            } => format!("清理沒有完成；工作樹的檔案暫放在 {folder}，任務下次在那裡工作前，Claude Manager 會先放回去。"),
            Self::InvalidFolder => "任務的資料夾無效。".into(),
            Self::HelperDidNotStart { helper, problem } => format!(
                "{helper} 的沙箱無法啟動：{problem}。請在 Claude Manager 啟動 {helper} 一次查看原因，再繼續任務。"
            ),
            Self::BranchFailed { problem } => format!("無法準備分支：{problem}"),
            Self::FolderNotShared {
                helper,
                problem: None,
            } => format!(
                "儲存庫沒有共用給 {helper}。請在 Claude Manager 把資料夾共用給 {helper}，再按「再試一次」，任務會接著做，不必重新派工。"
            ),
            Self::FolderNotShared {
                helper,
                problem: Some(problem),
            } => format!(
                "Claude Manager 無法在 {helper} 開始前把儲存庫共用給它：{problem}。處理好再按「再試一次」，任務會接著做，不必重新派工。"
            ),
            Self::NoTeamAccount { agent, folder } => format!(
                "團隊裡沒有帳號可以修改 {folder}，而 {agent} 的 worktree 要在其中一個帳號的沙箱裡用 git 建立。請把這個資料夾共用給團隊的監工或其他帳號並允許修改，任務會自動開始。"
            ),
            Self::FolderReadOnly { helper } => format!(
                "{helper} 對儲存庫只能讀取。請在 Claude Manager 讓 {helper} 可以修改這個資料夾，再按「再試一次」，任務會接著做，不必重新派工。"
            ),
            Self::ClaudeDidNotStart { helper, problem } => format!(
                "Claude Code 無法在 {helper} 啟動：{problem}。請開啟 {helper} 確認 Claude Code，再繼續任務。"
            ),
            Self::ToolsMissing { helper, servers } => format!(
                "{helper} 的 Claude Code 啟動時沒有連上 {} 工具（MCP 伺服器沒有連上），Claude Manager 在它開始工作前就停下了。",
                servers.join(" 與 ")
            ),
            Self::BranchUnread { problem } => format!("無法讀取分支：{problem}"),
            Self::PausedBeforeStart => "在重新開始工作前就暫停了。".into(),
            Self::TimedOut { minutes } => {
                format!("執行超過 {minutes} 分鐘的上限，已經停止。可以用追問在同一段對話繼續。")
            }
            Self::StoppedWhileRunning => {
                "任務進行中 Claude Manager 停止了。繼續任務即可接著做。".into()
            }
            Self::StoppedBeforeStart => "任務開始前 Claude Manager 就停止了。".into(),
            Self::NoConversation => "Claude Code 在開始對話前就結束了。".into(),
            Self::Paused { step, host_jobs } => {
                let mut note = match step {
                    Some(step) => format!("在「{step}」完成前暫停；這一步可能沒做完。"),
                    None => "在一步完成後暫停。".to_owned(),
                };
                if !host_jobs.is_empty() {
                    note.push_str("它在這台電腦上開的背景工作也一起停止了：");
                    note.push_str(&host_jobs.join("；"));
                    note.push('。');
                }
                note
            }
            Self::SignedOut { helper } => format!(
                "{helper} 的 Claude Code 沒有登入。請開啟 {helper} 登入 Claude，再按「再試一次」，任務會接著做，不必重新派工。"
            ),
            Self::UsageLimit {
                helper,
                reset,
                window,
            } => {
                let limit = match window {
                    Some(cm_proto::TeamQuotaWindow::FiveHour) => "5 小時額度已用完",
                    Some(cm_proto::TeamQuotaWindow::Weekly) => "本週額度已用完",
                    None => "用量已達上限",
                };
                match reset {
                    Some(reset) => format!("{helper} 的 Claude {limit}，會在 {reset} 重置。Claude Manager 會自動等它恢復，或把任務交給其他帳號。"),
                    None => format!("{helper} 的 Claude {limit}。Claude Manager 會自動等它恢復，或把任務交給其他帳號。"),
                }
            }
            Self::ReportedError { line } => format!("Claude Code 回報錯誤：{line}"),
            Self::HelperStopped { helper } => {
                format!("{helper} 的沙箱在工作中停止了。繼續任務即可接著做。")
            }
            Self::NoReport { code, reason } => match reason {
                Some(reason) => {
                    format!("Claude Code 沒有留下報告就結束了（結束碼 {code}）：{reason}")
                }
                None => format!("Claude Code 沒有留下報告就結束了（結束碼 {code}）。"),
            },
            Self::AgentDidNotStart { agent, problem } => format!(
                "{agent} 無法在這台電腦上啟動：{problem}。請在 Claude Manager 的「協作對象」檢查 {agent}，再試一次。"
            ),
            Self::AgentSignedOut { agent } => {
                format!("{agent} 在這台電腦上沒有登入。請先在終端機登入一次，再繼續任務。")
            }
            Self::AgentUsageLimit { agent, reset } => match reset {
                Some(reset) => format!(
                    "{agent} 的用量已達上限，會在 {reset} 重置。之後再繼續任務，或改派給其他協作對象。"
                ),
                None => format!("{agent} 的用量已達上限。請稍後再繼續任務，或改派給其他協作對象。"),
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
                        "{agent} 無法使用模型 {model}：{reason}。Claude Manager 不會再為 {agent} 提供這個模型。回覆這個任務即可改用 {instead} 重試，也可以改選其他模型重新派工。"
                    ),
                    (None, true) => format!(
                        "{agent} 無法使用它預設的模型 {model}：{reason}。它目前的登入無法使用這個模型（例如方案已到期，或方案不包含這個模型）。請確認 {agent} 的訂閱與登入，或在 Claude Manager 的「協作對象」為 {agent} 選擇其他模型，再按「再試一次」。"
                    ),
                    (None, false) => format!(
                        "{agent} 無法使用模型 {model}：{reason}。Claude Manager 不會再為 {agent} 提供這個模型。回覆這個任務即可改用 {agent} 的預設模型重試，也可以改選其他模型重新派工。"
                    ),
                }
            }
            Self::AgentReportedError { agent, line } => format!("{agent} 回報錯誤：{line}"),
            Self::AgentNoReport {
                agent,
                code,
                reason,
            } => match reason {
                Some(reason) => format!("{agent} 沒有留下報告就結束了（結束碼 {code}）：{reason}"),
                None => format!("{agent} 沒有留下報告就結束了（結束碼 {code}）。"),
            },
            Self::AgentNoConversation { agent } => format!("{agent} 在開始對話前就結束了。"),
            Self::GitGuardMoved => "Git 防護把 worktree 的 .git 檔移到隔離區了，git 無法使用這個 worktree。請在「共用資料夾」打開「Git 防護」查看，確定沒問題就放回，再試一次。".into(),
            Self::Yielded { to } => {
                format!("為了讓緊急任務「{to}」先開始，在一個步驟結束時暫停了。有空位時會自動在同一段對話接著做。")
            }
            Self::HandingOver { from, cause } => format!("{from} 停止處理這個任務：{}。任務交給同一個角色的下一位成員，在同一個 worktree 與分支接著做。", traditional_cause(*cause)),
            Self::Requeued => {
                "任務進行中 Claude Manager 停止了。協作對象有空位時會自動在同一段對話接著做。".into()
            }
            Self::Retrying { attempt, of, reason } => format!(
                "一開始就失敗了：{reason}。Claude Manager 會自動再試（第 {attempt} 次，共 {of} 次）。"
            ),
            Self::Interrupted { reason } => format!(
                "協作對象還沒回報就中斷了：{reason}。會自動接著做，有對話時在同一段對話。"
            ),
            Self::GaveUp { attempts, reason } => format!(
                "連續失敗 {attempts} 次：{reason}。請檢查協作對象，再按「再試一次」或改派這個任務。"
            ),
            Self::Unresponsive {
                helper,
                minutes,
                step,
            } => {
                let place = match step {
                    Some(step) => format!("在「{step}」這一步"),
                    None => "在步驟之間".to_owned(),
                };
                format!(
                    "{helper} {place} {minutes} 分鐘沒有任何輸出，Claude Manager 已停止這次執行，並請它先檢查目前的狀況再繼續。"
                )
            }
            Self::NoProgress {
                helper,
                checks,
                minutes,
            } => format!(
                "Claude Manager 請 {helper} 檢查狀況並繼續 {checks} 次後，它仍然沒有進展：最後一次 {minutes} 分鐘沒有任何輸出，已停止這次執行。請檢查 {helper}，再按「再試一次」或改派這個任務。"
            ),
            Self::ErrorAfterReport { reason } => {
                format!("協作對象回報後，程式以錯誤結束：{reason}。報告仍然有效。")
            }
            Self::LimitWait {
                worker,
                until,
                window,
            } => {
                let until = super::local(*until);
                match window {
                    Some(cm_proto::TeamQuotaWindow::FiveHour) => format!("{worker} 的 5 小時額度已用完，{until} 前不接任務。任務會等它恢復，在同一段對話自動接著做。"),
                    Some(cm_proto::TeamQuotaWindow::Weekly) => format!("{worker} 的本週額度已用完，{until} 前不接任務。任務會交給其他有額度的帳號，在同一個工作資料夾與分支接著做；沒有帳號能接時，等最早恢復的帳號。"),
                    None => format!("{worker} 的用量已達上限，{until} 前不接任務。任務會等有空的協作對象，自動接著做。"),
                }
            }
            Self::ConversationMissing { helper } => format!("{helper} 無法接續這張工單的對話，改在同一個工作資料夾與分支、附上交接說明接著做；資料夾裡的工作都還在。"),
            Self::DiskFull { helper } => format!(
                "{helper} 的沙箱磁碟空間已滿（No space left on device）。請清出 {helper} 沙箱裡的空間，再按「再試一次」。"
            ),
            Self::AgentDiskFull { agent } => format!(
                "這台電腦的磁碟空間已滿（No space left on device），{agent} 沒辦法工作。請清出這台電腦的空間，再按「再試一次」。"
            ),
            Self::ClaudeVersionNotAllowed { helper, max: Some(max) } => format!(
                "{helper} 的組織允許的 Claude Code 最高只到 {max}，{helper} 沙箱裡裝的比較新，所以沒有啟動。請在 {helper} 的終端機執行 `claude install {max}`，再按「再試一次」。"
            ),
            Self::ClaudeVersionNotAllowed { helper, max: None } => format!(
                "{helper} 的組織只允許比 {helper} 沙箱裡裝的更舊的 Claude Code，所以沒有啟動。請在 {helper} 的終端機執行 `claude install <版本>`（填組織允許的最高版本），再按「再試一次」。"
            ),
            Self::Escalated {
                rejections,
                members: 1,
            } => format!(
                "唯一的成員沒能讓它通過驗收：又被退回 {rejections} 次，角色裡也沒有別人能做。監工會重新拆分或改寫它。"
            ),
            Self::Escalated {
                rejections,
                members: 0,
            } => format!("成員們都沒能讓它通過驗收：又被退回 {rejections} 次。監工會重新拆分或改寫它。"),
            Self::Escalated {
                rejections,
                members,
            } => format!(
                "{members} 位成員都沒能讓它通過驗收：換人之後又被退回 {rejections} 次。監工會重新拆分或改寫它。"
            ),
            Self::MergeConflict {
                files,
                check,
                integration,
            } => {
                let why = match check {
                    Some(check) => format!("合併後驗收 {check} 沒過"),
                    None => format!("有衝突：{}", super::merge_files(files)),
                };
                match integration {
                    Some(title) => format!("合併到目標的整合分支時停住了：{why}。「{title}」會處理它，通過驗收後就會繼續合併。"),
                    None => format!("合併到目標的整合分支時停住了：{why}。還沒有人能接處理它的任務，已經告訴監工。"),
                }
            }
        }
    }
}

/// 「下一個就輪到它」「前面還有 2 個」。
fn line(ahead: u32) -> String {
    match ahead {
        0 => "下一個就輪到它".to_owned(),
        ahead => format!("前面還有 {ahead} 個"),
    }
}

fn traditional_cause(cause: cm_proto::TeamHandoverCause) -> &'static str {
    use cm_proto::TeamHandoverCause as Cause;
    match cause {
        Cause::WeeklyLimit => "7 天額度用完了",
        Cause::FiveHourLimit => "5 小時額度用完了",
        Cause::Failures => "連續失敗了好幾次",
        Cause::SignInEnded => "Claude Code 的登入失效了",
        Cause::MemberHeld => "被暫停了",
        Cause::MemberRemoved => "已不在這個角色",
        Cause::Unavailable => "現在無法執行",
        Cause::Rerouted => "這個角色沒有人能接",
        Cause::Escalated => "被退回了兩次",
    }
}
