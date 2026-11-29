//! Notes in Simplified Chinese.

use super::Note;

impl Note {
    pub(super) fn simplified_chinese(&self) -> String {
        match self {
            Self::Starting { base } => format!("从 {base} 开始；未 commit 的更改不包含在内。"),
            Self::WorktreeQueued {
                base,
                is_capacity: false,
                ahead,
            } => format!(
                "同一个仓库正在为另一个任务创建工作树，一次只建一个，以免互相拖慢；{}，轮到后从 {base} 开始。",
                line(*ahead)
            ),
            Self::WorktreeQueued {
                base,
                is_capacity: true,
                ahead,
            } => format!(
                "正在排队创建工作树：Claude Manager 所有仓库合计一次最多建 {} 个，以免互相拖慢；{}，轮到后从 {base} 开始。",
                crate::team::worktrees::MAX_MAKING,
                line(*ahead)
            ),
            Self::BranchTaken { taken, used } => {
                format!("{taken} 已存在，改用 {used}。无需处理，审查 {used} 即可。")
            }
            Self::FilesSetAside {
                folder,
                is_kept: true,
            } => format!("清理没有完成，工作树有些文件因为名称已被占用而放不回去：它们在 {folder}。请先移回去（或删掉）再让任务继续。"),
            Self::FilesSetAside {
                folder,
                is_kept: false,
            } => format!("清理没有完成；工作树的文件暂放在 {folder}，任务下次在那里工作前，Claude Manager 会先放回去。"),
            Self::InvalidFolder => "任务的文件夹无效。".into(),
            Self::HelperDidNotStart { helper, problem } => format!(
                "{helper} 的沙箱无法启动：{problem}。请在 Claude Manager 中启动一次 {helper} 查看原因，然后继续任务。"
            ),
            Self::BranchFailed { problem } => format!("无法准备分支：{problem}"),
            Self::FolderNotShared {
                helper,
                problem: None,
            } => format!(
                "仓库没有共享给 {helper}。请在 Claude Manager 中把文件夹共享给 {helper}，然后点“再试一次”，任务会接着做，不必重新分派。"
            ),
            Self::FolderNotShared {
                helper,
                problem: Some(problem),
            } => format!(
                "Claude Manager 无法在 {helper} 开始前把仓库共享给它：{problem}。处理好后点“再试一次”，任务会接着做，不必重新分派。"
            ),
            Self::NoTeamAccount { agent, folder } => format!(
                "团队里没有账号可以修改 {folder}，而 {agent} 的 worktree 要在其中一个账号的沙箱里用 git 创建。请把这个文件夹共享给团队的监工或其他账号并允许修改，任务会自动开始。"
            ),
            Self::FolderReadOnly { helper } => format!(
                "{helper} 对仓库只有读取权限。请在 Claude Manager 中允许 {helper} 修改这个文件夹，然后点“再试一次”，任务会接着做，不必重新分派。"
            ),
            Self::ClaudeDidNotStart { helper, problem } => format!(
                "Claude Code 无法在 {helper} 中启动：{problem}。请打开 {helper} 检查 Claude Code，然后继续任务。"
            ),
            Self::ToolsMissing { helper, servers } => format!(
                "{helper} 的 Claude Code 启动时没有连上 {} 工具（MCP 服务器没有连上），Claude Manager 在它开始工作前就停下了。",
                servers.join(" 和 ")
            ),
            Self::BranchUnread { problem } => format!("无法读取分支：{problem}"),
            Self::PausedBeforeStart => "在重新开始工作前已暂停。".into(),
            Self::TimedOut { minutes } => format!(
                "运行超过了 {minutes} 分钟的上限，已停止。可以通过追问在同一个对话中继续。"
            ),
            Self::StoppedWhileRunning => {
                "任务运行时 Claude Manager 停止了。继续任务即可接着做。".into()
            }
            Self::StoppedBeforeStart => "任务开始前 Claude Manager 就停止了。".into(),
            Self::NoConversation => "Claude Code 在开始对话前就结束了。".into(),
            Self::Paused { step, host_jobs } => {
                let mut note = match step {
                    Some(step) => format!("在“{step}”完成前暂停；这一步可能没有做完。"),
                    None => "在一个步骤完成后暂停。".to_owned(),
                };
                if !host_jobs.is_empty() {
                    note.push_str("它在这台电脑上启动的后台任务也一起停止了：");
                    note.push_str(&host_jobs.join("；"));
                    note.push('。');
                }
                note
            }
            Self::SignedOut { helper } => format!(
                "{helper} 的 Claude Code 未登录。请打开 {helper} 登录 Claude，然后点“再试一次”，任务会接着做，不必重新分派。"
            ),
            Self::UsageLimit {
                helper,
                reset,
                window,
            } => {
                let limit = match window {
                    Some(cm_proto::TeamQuotaWindow::FiveHour) => "5 小时额度已用完",
                    Some(cm_proto::TeamQuotaWindow::Weekly) => "本周额度已用完",
                    None => "用量已达上限",
                };
                match reset {
                    Some(reset) => format!("{helper} 的 Claude {limit}，将在 {reset} 重置。Claude Manager 会自动等它恢复，或把任务交给其他账号。"),
                    None => format!("{helper} 的 Claude {limit}。Claude Manager 会自动等它恢复，或把任务交给其他账号。"),
                }
            }
            Self::ReportedError { line } => format!("Claude Code 报告了错误：{line}"),
            Self::HelperStopped { helper } => {
                format!("{helper} 的沙箱在工作中停止了。继续任务即可接着做。")
            }
            Self::NoReport { code, reason } => match reason {
                Some(reason) => {
                    format!("Claude Code 没有留下报告就结束了（退出代码 {code}）：{reason}")
                }
                None => format!("Claude Code 没有留下报告就结束了（退出代码 {code}）。"),
            },
            Self::AgentDidNotStart { agent, problem } => format!(
                "{agent} 无法在这台电脑上启动：{problem}。请在 Claude Manager 的“协作对象”中检查 {agent}，然后重试。"
            ),
            Self::AgentSignedOut { agent } => {
                format!("{agent} 在这台电脑上未登录。请先在终端中登录一次，然后继续任务。")
            }
            Self::AgentUsageLimit { agent, reset } => match reset {
                Some(reset) => format!(
                    "{agent} 的用量已达上限，将在 {reset} 重置。届时再继续任务，或改派给其他协作对象。"
                ),
                None => format!(
                    "{agent} 的用量已达上限。请稍后继续任务，或改派给其他协作对象。"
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
                        "{agent} 无法使用模型 {model}：{reason}。Claude Manager 不会再为 {agent} 提供这个模型。回复这个任务即可改用 {instead} 重试，也可以改选其他模型重新分派任务。"
                    ),
                    (None, true) => format!(
                        "{agent} 无法使用它默认的模型 {model}：{reason}。它当前的登录无法使用这个模型（例如套餐已到期，或套餐不包含这个模型）。请检查 {agent} 的订阅与登录，或在 Claude Manager 的“协作对象”中为 {agent} 选择其他模型，然后点“再试一次”。"
                    ),
                    (None, false) => format!(
                        "{agent} 无法使用模型 {model}：{reason}。Claude Manager 不会再为 {agent} 提供这个模型。回复这个任务即可改用 {agent} 的默认模型重试，也可以改选其他模型重新分派任务。"
                    ),
                }
            }
            Self::AgentReportedError { agent, line } => format!("{agent} 报告了错误：{line}"),
            Self::AgentNoReport {
                agent,
                code,
                reason,
            } => match reason {
                Some(reason) => format!("{agent} 没有留下报告就结束了（退出代码 {code}）：{reason}"),
                None => format!("{agent} 没有留下报告就结束了（退出代码 {code}）。"),
            },
            Self::AgentNoConversation { agent } => format!("{agent} 在开始对话前就结束了。"),
            Self::GitGuardMoved => "Git 防护把 worktree 的 .git 文件移到了隔离区，git 无法使用这个 worktree。请在“共享文件夹”中打开“Git 防护”查看，确认没有问题后放回，然后重试。".into(),
            Self::Yielded { to } => {
                format!("为了让紧急任务“{to}”先开始，在一个步骤结束时暂停了。有空位时会自动在同一段对话中接着做。")
            }
            Self::HandingOver { from, cause } => format!("{from} 停止处理这个任务：{}。任务交给同一个角色的下一位成员，在同一个 worktree 和分支中接着做。", simplified_cause(*cause)),
            Self::Requeued => {
                "任务运行时 Claude Manager 停止了。协作对象有空位时会自动在同一段对话中接着做。".into()
            }
            Self::Retrying { attempt, of, reason } => format!(
                "一开始就失败了：{reason}。Claude Manager 会自动重试（第 {attempt} 次，共 {of} 次）。"
            ),
            Self::Interrupted { reason } => format!(
                "协作对象还没汇报就中断了：{reason}。会自动接着做，有对话时在同一段对话中。"
            ),
            Self::GaveUp { attempts, reason } => format!(
                "连续失败 {attempts} 次：{reason}。请检查协作对象，然后点“再试一次”或改派这个任务。"
            ),
            Self::Unresponsive {
                helper,
                minutes,
                step,
            } => {
                let place = match step {
                    Some(step) => format!("在“{step}”这一步"),
                    None => "在步骤之间".to_owned(),
                };
                format!(
                    "{helper} {place} {minutes} 分钟没有任何输出，Claude Manager 已停止这次运行，并请它先检查当前的状况再继续。"
                )
            }
            Self::NoProgress {
                helper,
                checks,
                minutes,
            } => format!(
                "Claude Manager 请 {helper} 检查状况并继续 {checks} 次后，它仍然没有进展：最后一次 {minutes} 分钟没有任何输出，已停止这次运行。请检查 {helper}，然后点“再试一次”或改派这个任务。"
            ),
            Self::ErrorAfterReport { reason } => {
                format!("协作对象汇报后，程序以错误结束：{reason}。报告仍然有效。")
            }
            Self::LimitWait {
                worker,
                until,
                window,
            } => {
                let until = super::local(*until);
                match window {
                    Some(cm_proto::TeamQuotaWindow::FiveHour) => format!("{worker} 的 5 小时额度已用完，{until} 前不接任务。任务会等它恢复，在同一段对话中自动接着做。"),
                    Some(cm_proto::TeamQuotaWindow::Weekly) => format!("{worker} 的本周额度已用完，{until} 前不接任务。任务会交给其他有额度的账号，在同一个工作目录和分支接着做；没有账号能接时，等待最早恢复的账号。"),
                    None => format!("{worker} 的用量已达上限，{until} 前不接任务。任务会等待有空的协作对象，自动接着做。"),
                }
            }
            Self::ConversationMissing { helper } => format!("{helper} 无法接续这个任务的对话，改在同一个工作目录和分支、附上交接说明接着做；目录里的工作都还在。"),
            Self::DiskFull { helper } => format!(
                "{helper} 的沙箱磁盘空间已满（No space left on device）。请清理 {helper} 沙箱中的空间，然后点“再试一次”。"
            ),
            Self::AgentDiskFull { agent } => format!(
                "这台电脑的磁盘空间已满（No space left on device），{agent} 无法工作。请清理这台电脑的空间，然后点“再试一次”。"
            ),
            Self::ClaudeVersionNotAllowed { helper, max: Some(max) } => format!(
                "{helper} 的组织允许的 Claude Code 最高只到 {max}，{helper} 沙箱里装的版本更新，所以没有启动。请在 {helper} 的终端里运行 `claude install {max}`，然后点“再试一次”。"
            ),
            Self::ClaudeVersionNotAllowed { helper, max: None } => format!(
                "{helper} 的组织只允许比 {helper} 沙箱里装的更旧的 Claude Code，所以没有启动。请在 {helper} 的终端里运行 `claude install <版本>`（填组织允许的最高版本），然后点“再试一次”。"
            ),
            Self::Escalated {
                rejections,
                members: 1,
            } => format!(
                "唯一的成员没能让它通过验收：又被退回 {rejections} 次，角色里也没有别人能做。监工会重新拆分或改写它。"
            ),
            Self::Escalated {
                rejections,
                members: 0,
            } => format!("成员们都没能让它通过验收：又被退回 {rejections} 次。监工会重新拆分或改写它。"),
            Self::Escalated {
                rejections,
                members,
            } => format!(
                "{members} 位成员都没能让它通过验收：换人之后又被退回 {rejections} 次。监工会重新拆分或改写它。"
            ),
            Self::MergeConflict {
                files,
                check,
                integration,
            } => {
                let why = match check {
                    Some(check) => format!("合并后验收 {check} 没通过"),
                    None => format!("有冲突：{}", super::merge_files(files)),
                };
                match integration {
                    Some(title) => format!("合并到目标的集成分支时停住了：{why}。“{title}”会处理它，通过验收后就会继续合并。"),
                    None => format!("合并到目标的集成分支时停住了：{why}。还没有人能接处理它的任务，已经告诉监工。"),
                }
            }
        }
    }
}

/// 「下一个就轮到它」「前面还有 2 个」。
fn line(ahead: u32) -> String {
    match ahead {
        0 => "下一个就轮到它".to_owned(),
        ahead => format!("前面还有 {ahead} 个"),
    }
}

fn simplified_cause(cause: cm_proto::TeamHandoverCause) -> &'static str {
    use cm_proto::TeamHandoverCause as Cause;
    match cause {
        Cause::WeeklyLimit => "7 天额度用完了",
        Cause::FiveHourLimit => "5 小时额度用完了",
        Cause::Failures => "连续失败了好几次",
        Cause::SignInEnded => "Claude Code 的登录失效了",
        Cause::MemberHeld => "被暂停了",
        Cause::MemberRemoved => "已不在这个角色",
        Cause::Unavailable => "现在无法运行",
        Cause::Rerouted => "这个角色没有人能接",
        Cause::Escalated => "被退回了两次",
    }
}
