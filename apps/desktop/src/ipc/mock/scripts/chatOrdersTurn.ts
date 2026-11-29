// A scripted main-account turn with work orders, for the mock chat (a prompt with 「工單」): it
// splits a request into twelve tasks, reads the list, moves one, finds the factory paused,
// waits for two that come back (one to review, one failed), accepts one, sends the other back,
// and makes one call the daemon refuses. Every answer comes from the mock daemon's own queue.
import type { TeamNewTask } from '../../types';
import { HOME, ids } from '../fixtures';
import type { ProgramContext } from './program';

const STEP_MS = 650;

const TASKS: TeamNewTask[] = [
  {
    title: '修正結帳頁在 Safari 的崩潰',
    task: '結帳頁在 Safari 17 送出時崩潰，重現並修正，補回歸測試。',
    priority: 'urgent',
  },
  {
    title: '把 API 客戶端改成自動重試',
    task: '網路錯誤與 5xx 重試三次，指數退避；補單元測試。',
    priority: 'high',
  },
  {
    title: '補上 API 客戶端重試的整合測試',
    task: '針對重試寫整合測試：逾時、503、成功前失敗兩次。',
    dependsOn: ['#2'],
  },
  { title: '登入頁加上「記住我」', task: '勾選後 30 天內不必重新登入；token 存在鑰匙圈。' },
  {
    title: '設定頁拆成分頁',
    task: '一般、帳號、進階三個分頁，網址帶分頁。',
    priority: 'high',
    eligibility: { kinds: ['account', 'codex'] },
  },
  { title: '報表匯出改成串流', task: '大型報表分批寫出，不再一次讀進記憶體。' },
  { title: '整理 README 的安裝步驟', task: '改用 pnpm，補上 Windows 的步驟。', priority: 'low' },
  { title: '修正深色模式按鈕對比', task: '次要按鈕在深色模式對比不足 4.5:1。' },
  { title: '搜尋結果的鍵盤導覽', task: '上下鍵移動、Enter 開啟、Esc 關閉。' },
  { title: '錯誤訊息改成人話', task: 'API 錯誤碼對應到使用者看得懂的句子。', priority: 'low' },
  { title: '首頁載入速度', task: '首頁 LCP 降到 2 秒內；量測前後數字。' },
  { title: '移除舊的分析 SDK', task: '移除 legacy-analytics 與它的設定。', priority: 'low' },
];

const FEEDBACK =
  '`pnpm test` 還有 2 個失敗：\n\n- `retry.test.ts` 的「逾時後重試」逾時\n- 503 重試沒有等待退避時間\n\n修好後確認兩個都過再交回。';

interface Created {
  job: string;
  id: string;
}

/** Plays the turn; each step waits for the one before, as a real turn does. */
export function runOrdersTurn(
  context: ProgramContext,
  event: (value: unknown) => void,
  turn: string,
  /** The conversation the turn runs in: its tasks hang under it. */
  conversation: string,
): void {
  const { team } = context;
  const folder = `${HOME}/Developer/app`;
  let serial = 0;
  const steps: (() => void)[] = [];
  const next = () => {
    const step = steps.shift();
    if (step) context.schedule(STEP_MS, step);
  };
  const say = (block: string, text: string) => event({ kind: 'text', turn, block, text });
  const call = (
    tool: string,
    input: Record<string, unknown>,
    then?: (answer: Record<string, unknown>) => void,
  ) => {
    serial += 1;
    const id = `orders-${tool}-${turn}-${serial}`;
    event({ kind: 'tool_start', id, tool: `mcp__team__${tool}`, input, agent: null });
    context.schedule(STEP_MS / 2, () => {
      const answer = team?.order(tool, input, folder) ?? {
        isError: true,
        text: '{"error":"team tools are not available"}',
      };
      event({ kind: 'tool_end', id, agent: null, ...answer });
      if (!answer.isError) then?.(JSON.parse(answer.text) as Record<string, unknown>);
      next();
    });
  };

  let created: Created[] = [];
  const at = (index: number) => created[index] ?? { job: '', id: '' };

  event({ kind: 'turn_start', turn });
  event({ kind: 'step', model: 'claude-opus-5-5', effort: 'xhigh' });
  say('0.0', '我把這些需求拆成 12 個任務排進佇列，輪到的會自動開始。');
  steps.push(
    () =>
      call('create_tasks', { tasks: TASKS }, (answer) => {
        created = (answer.jobs as Created[]) ?? [];
        // The daemon adopts them for the calling conversation.
        for (const task of created) team?.settle(task.job, { conversation });
      }),
    () => call('list_tasks', {}),
    () => call('move_task', { job: at(5).id, priority: 'high', before: at(4).id }),
    () => {
      team?.setFactory(false);
      call('factory', {});
    },
    () => {
      // Two come back while it waits: one hands in its work, one fails.
      const now = new Date().toISOString();
      team?.settle(at(3).job, {
        state: 'review',
        helper: ids.personal,
        helperName: 'Personal',
        branch: `cm/personal/${at(3).job}`,
        worktree: `${folder}/.claude/worktrees/cm-personal-${at(3).job}`,
        session: `${at(3).job}-session`,
        summary: '「記住我」完成：token 存在鑰匙圈，30 天後失效；登出時一併清掉。測試 12 passed。',
        changedFiles: 5,
        waiting: undefined,
        runStartedAt: now,
        runEndedAt: now,
      });
      team?.settle(at(7).job, {
        state: 'failed',
        helper: ids.research,
        helperName: 'Research',
        branch: `cm/research/${at(7).job}`,
        worktree: `${folder}/.claude/worktrees/cm-research-${at(7).job}`,
        session: `${at(7).job}-session`,
        note: 'pnpm test 有 2 個失敗，沒辦法在時限內修好。',
        changedFiles: 2,
        waiting: undefined,
        runStartedAt: now,
        runEndedAt: now,
      });
      // One stops on a question for the person.
      team?.settle(at(8).job, {
        state: 'waiting_answer',
        helper: ids.research,
        helperName: 'Research',
        branch: `cm/research/${at(8).job}`,
        session: `${at(8).job}-session`,
        waiting: undefined,
        runStartedAt: now,
        question: {
          id: 'qk2m7x',
          to: 'owner',
          kind: 'decision',
          question: '搜尋結果按 Enter 時，要在目前的分頁開啟，還是開新分頁？',
          options: ['目前的分頁', '開新分頁', '依設定決定'],
          evidence: '現有的清單元件在 Enter 時都是目前分頁開啟；但搜尋頁的連結原本是新分頁。',
          askedAt: now,
        },
      });
      call('wait', { jobs: [at(3).id, at(7).id] });
    },
    () => call('accept', { job: at(3).id, note: '合併到 main，pnpm test 全過。' }),
    () => call('send_back', { job: at(7).id, feedback: FEEDBACK }),
    () => call('move_task', { job: at(3).id, priority: 'urgent' }),
    () => {
      say(
        '1.0',
        `${at(3).id} 驗收通過、已合併；${at(7).id} 送回修改，附上失敗的測試。派工目前暫停，開工後佇列裡的任務會依優先順序開始。`,
      );
      event({ kind: 'turn_end', turn, reason: 'answer', detail: '' });
    },
  );
  next();
}
