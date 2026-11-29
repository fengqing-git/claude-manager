// More work orders for the browser preview: a long queue of mixed priorities and the rounds of
// tasks sent back, reviewed, reassigned, handed over and accepted, so every part of the board has
// something.
import type { TeamHistoryEntry, TeamJob } from '../types';
import { HOME, ids } from './fixtures';
import { SAMPLE_CONVERSATIONS } from './teamNoticeSamples';
import { personalReset } from './teamQuota';

const MINUTE = 60_000;
const FOLDER = `${HOME}/Developer/app`;
const BASE = '3f9c2a1b7d4e';

export interface OrderSamples {
  jobs: TeamJob[];
  specs: Map<string, { task: string; criteria?: string }>;
  history: Map<string, TeamHistoryEntry[]>;
}

export function orderSamples(now: number): OrderSamples {
  const at = (minutesAgo: number) => new Date(now - minutesAgo * MINUTE).toISOString();
  const order = (
    id: string,
    minutesAgo: number,
    patch: Partial<TeamJob> & Pick<TeamJob, 'title' | 'state' | 'priority'>,
  ): TeamJob => ({
    id,
    leader: ids.work,
    number: 0,
    rank: Date.parse(at(minutesAgo)) * 1024,
    folder: FOLDER,
    helperName: '',
    branch: '',
    worktree: '',
    createdAt: at(minutesAgo),
    updatedAt: at(minutesAgo),
    ...patch,
  });
  const worked = (account: string, name: string, id: string) => ({
    helper: account,
    helperName: name,
    branch: `cm/${name.toLowerCase()}/${id}`,
    worktree: `${FOLDER}/.claude/worktrees/cm-${name.toLowerCase()}-${id}`,
    session: `0192f7a0-0005-7000-8000-${id.padEnd(12, '0')}`,
    base: BASE,
  });
  const research = { helper: ids.research, name: 'Research' };
  const personal = { helper: ids.personal, name: 'Personal' };

  const jobs: TeamJob[] = [
    order('tq1a7', 12, {
      title: 'API 錯誤訊息改成人話',
      state: 'queued',
      conversation: SAMPLE_CONVERSATIONS.signIn,
      priority: 'high',
      eligibility: { accounts: [ids.personal] },
      // Only Personal may take it, and its 5-hour window is nearly full (`sampleQuota`).
      waiting: {
        reason: 'worker_resting',
        rest: 'quota',
        window: 'five_hour',
        until: personalReset(now),
      },
    }),
    order('tq2b3', 20, {
      title: '通知中心加上「全部已讀」',
      state: 'queued',
      priority: 'normal',
      eligibility: { agents: ['a1cx'] },
      waiting: { reason: 'workers_busy' },
    }),
    order('tq3c9', 26, {
      title: '深色模式的圖表配色',
      state: 'queued',
      priority: 'normal',
      eligibility: { kinds: ['codex', 'claude_code'] },
      waiting: { reason: 'workers_busy' },
    }),
    order('tq4d1', 50, {
      title: '匯出報表改成串流寫出',
      state: 'queued',
      priority: 'normal',
      dependsOn: ['to5r8'],
      waiting: { reason: 'dependencies', jobs: ['to5r8'] },
    }),
    order('tq5e6', 70, {
      title: '移除舊的 analytics SDK',
      state: 'queued',
      priority: 'low',
      eligibility: { kinds: ['gemini'] },
      waiting: { reason: 'no_eligible_worker' },
    }),
    order('tr1f2', 180, {
      title: '登入頁加上「記住我」',
      state: 'review',
      conversation: SAMPLE_CONVERSATIONS.signIn,
      priority: 'high',
      round: 1,
      reviewing: true,
      ...worked(ids.research, 'Research', 'tr1f2'),
      summary: '勾選「記住我」時 token 存進鑰匙圈，30 天內免登入。補上 2 個測試。',
      changedFiles: 5,
      runStartedAt: at(40),
      runEndedAt: at(6),
    }),
    order('tw1g4', 240, {
      title: '付款 webhook 驗證簽章',
      state: 'working',
      priority: 'urgent',
      round: 2,
      ...worked(ids.personal, 'Personal', 'tw1g4'),
      step: 'Bash pnpm test webhook',
      model: 'claude-sonnet-5-5',
      changedFiles: 3,
      runStartedAt: at(9),
    }),
    // Research reached its weekly limit mid-run: Personal goes on in its worktree and conversation.
    order('th3v6', 150, {
      title: '通知設定搬到新的設定頁',
      state: 'working',
      priority: 'normal',
      ...worked(ids.research, 'Research', 'th3v6'),
      helper: ids.personal,
      helperName: 'Personal',
      step: 'Edit src/settings/NotificationsPane.tsx',
      model: 'claude-sonnet-5-5',
      changedFiles: 4,
      runStartedAt: at(24),
    }),
    order('tc1h8', 300, {
      title: '改寫同步引擎的重試邏輯',
      state: 'changes_requested',
      priority: 'normal',
      round: 1,
      eligibility: { kinds: ['account'] },
      waiting: { reason: 'workers_busy' },
      branch: 'cm/research/tc1h8',
      worktree: `${FOLDER}/.claude/worktrees/cm-research-tc1h8`,
      base: BASE,
    }),
    order('tc2i5', 140, {
      title: '搜尋結果的鍵盤導覽',
      state: 'changes_requested',
      conversation: SAMPLE_CONVERSATIONS.signIn,
      priority: 'high',
      round: 1,
      waiting: { reason: 'worker_unavailable' },
      ...worked(ids.personal, 'Personal', 'tc2i5'),
    }),
    order('ta4m2', 60, {
      title: '商品頁加上快取',
      state: 'waiting_answer',
      priority: 'normal',
      ...worked(ids.research, 'Research', 'ta4m2'),
      runStartedAt: at(40),
      runEndedAt: at(8),
      question: {
        id: 'qm4c2a',
        to: 'main',
        kind: 'decision',
        question: '快取要多久失效？商品頁的價格隨時會變。',
        options: ['5 分鐘', '30 分鐘', '價格變動時主動清掉'],
        askedAt: at(8),
      },
    }),
    order('tk7c4', 200, {
      title: '結帳頁的優惠碼',
      state: 'review',
      priority: 'high',
      round: 2,
      ...worked(ids.research, 'Research', 'tk7c4'),
      summary: '優惠碼套用後重新計算總額，金額以伺服器為準。',
      changedFiles: 6,
      runStartedAt: at(60),
      runEndedAt: at(32),
    }),
    order('td1j2', 600, {
      title: '設定頁的語言切換',
      state: 'done',
      priority: 'normal',
      round: 1,
      ...worked(ids.research, 'Research', 'td1j2'),
      summary: '語言切換即時生效，四種語言的設定頁截圖都檢查過。',
      changedFiles: 7,
      runStartedAt: at(470),
      runEndedAt: at(430),
    }),
  ];

  const attempt = (
    worker: { helper: string; name: string },
    id: string,
    startedAgo: number,
    endedAgo: number,
    patch: Partial<Extract<TeamHistoryEntry, { kind: 'attempt' }>> = {},
  ): TeamHistoryEntry => ({
    kind: 'attempt',
    worker,
    cause: 'task',
    session: `0192f7a0-0005-7000-8000-${id.padEnd(12, '0')}`,
    branch: `cm/${worker.name.toLowerCase()}/${id}`,
    base: BASE,
    startedAt: at(startedAgo),
    endedAt: at(endedAgo),
    outcome: 'review',
    workedSeconds: (startedAgo - endedAgo) * 60,
    ...patch,
  });
  const check = (
    minutesAgo: number,
    patch: Partial<Extract<TeamHistoryEntry, { kind: 'check' }>>,
  ): TeamHistoryEntry => ({
    kind: 'check',
    command: 'pnpm test e2e/checkout',
    outcome: 'failed',
    exitCode: 1,
    output:
      '  ✗ applies the coupon to the total\n    Expected 90, received 100\n\n1 failed, 23 passed',
    streak: 1,
    action: 'sent_back',
    startedAt: at(minutesAgo + 2),
    endedAt: at(minutesAgo),
    ...patch,
  });
  const byCheck = (round: number, minutesAgo: number): TeamHistoryEntry => ({
    kind: 'review',
    round,
    by: 'check',
    verdict: 'sent_back',
    text: 'The check failed: pnpm test e2e/checkout',
    at: at(minutesAgo),
  });
  const review = (
    round: number,
    verdict: 'accepted' | 'sent_back',
    text: string,
    minutesAgo: number,
    commit: string,
  ): TeamHistoryEntry => ({
    kind: 'review',
    round,
    by: 'leader',
    verdict,
    text,
    commit,
    at: at(minutesAgo),
  });

  const history = new Map<string, TeamHistoryEntry[]>([
    [
      'th3v6',
      [
        { kind: 'created', by: 'leader', priority: 'normal', at: at(150) },
        attempt(research, 'th3v6', 140, 25, {
          outcome: 'queued',
          note: 'Research reached its weekly usage limit; the task goes on with someone who has room.',
          changedFiles: 3,
          commits: ['4b5c6d7 Move the notification switches to the settings page'],
        }),
        {
          kind: 'reassigned',
          by: 'leader',
          cause: 'weekly_limit',
          from: research,
          to: personal,
          contextLost: false,
          at: at(25),
        },
      ],
    ],
    [
      'tr1f2',
      [
        { kind: 'created', by: 'leader', priority: 'high', at: at(180) },
        attempt(research, 'tr1f2', 170, 120, {
          head: 'b71c0e2a9f31',
          report:
            '## 做了什麼\n加上「記住我」核取方塊，勾選後 token 存 30 天。\n\n## 驗證\n`pnpm test auth`：通過。',
          changedFiles: 3,
          commits: ['b71c0e2 Remember the sign-in for 30 days'],
          tokens: { input: 61_400, output: 8_200 },
        }),
        review(
          1,
          'sent_back',
          '- token 不能存在 localStorage，請改用鑰匙圈\n- 登出時要一併清掉記住的 token',
          100,
          'b71c0e2a9f31',
        ),
        attempt(research, 'tr1f2', 40, 6, {
          cause: 'fix',
          answers: 1,
          head: 'e44d91f07a2c',
          report:
            '## 做了什麼\n- token 改存鑰匙圈\n- 登出時刪除記住的 token\n\n## 驗證\n`pnpm test auth`：14 passed，新增 2 個測試。',
          changedFiles: 5,
          commits: [
            'c90a1d3 Keep the remembered token in the keychain',
            'e44d91f Forget the remembered token on sign-out',
          ],
          tokens: { input: 38_900, output: 5_600 },
        }),
        {
          kind: 'check',
          command: 'pnpm test auth',
          outcome: 'passed',
          exitCode: 0,
          output: 'Test Files  3 passed (3)\n     Tests  14 passed (14)',
          streak: 0,
          action: 'review',
          startedAt: at(6),
          endedAt: at(5),
        },
      ],
    ],
    [
      'tw1g4',
      [
        { kind: 'created', by: 'user', priority: 'urgent', at: at(240) },
        attempt(personal, 'tw1g4', 230, 190, {
          head: '5a0b7c1d2e3f',
          report: '加上 HMAC 驗證，簽章錯誤回 401。',
          commits: ['5a0b7c1 Verify the webhook signature'],
          changedFiles: 2,
        }),
        review(1, 'sent_back', '沒有防重放：同一筆通知要拒絕第二次入帳。', 170, '5a0b7c1d2e3f'),
        attempt(personal, 'tw1g4', 120, 60, {
          cause: 'fix',
          answers: 1,
          head: '9d8c7b6a5f4e',
          report: '用通知 id 去重，重複的直接回 200 不入帳。',
          commits: ['9d8c7b6 Refuse a notification seen before'],
          changedFiles: 3,
        }),
        review(
          2,
          'sent_back',
          '金額要以伺服器端的訂單為準，不能信任通知裡的金額。',
          30,
          '9d8c7b6a5f4e',
        ),
      ],
    ],
    [
      'tc1h8',
      [
        { kind: 'created', by: 'leader', priority: 'normal', at: at(300) },
        attempt(research, 'tc1h8', 290, 220, {
          head: '1f2e3d4c5b6a',
          report: '重試改成指數退避，最多 5 次。',
          commits: ['1f2e3d4 Back off exponentially between retries'],
          changedFiles: 2,
        }),
        review(1, 'sent_back', '網路恢復時要立刻重試，不要等退避時間到。', 200, '1f2e3d4c5b6a'),
        {
          kind: 'reassigned',
          by: 'leader',
          from: { helper: ids.research, name: 'Research' },
          contextLost: true,
          at: at(150),
        },
      ],
    ],
    [
      'tc2i5',
      [
        { kind: 'created', by: 'leader', priority: 'high', at: at(140) },
        attempt(personal, 'tc2i5', 130, 95, {
          head: '7e6d5c4b3a29',
          report: '方向鍵在結果之間移動，Return 開啟。',
          commits: ['7e6d5c4 Move through results with the arrow keys'],
          changedFiles: 2,
        }),
        check(92, {
          command: 'pnpm test search',
          outcome: 'timed_out',
          exitCode: undefined,
          output: 'RUN  v5.0.2\n  ✓ moves through results with the arrow keys',
          action: 'review',
          streak: 1,
        }),
        review(1, 'sent_back', 'Esc 要回到搜尋框，焦點框在深色模式看不清楚。', 80, '7e6d5c4b3a29'),
      ],
    ],
    [
      'ta4m2',
      [
        { kind: 'created', by: 'leader', priority: 'normal', at: at(60) },
        attempt(research, 'ta4m2', 40, 8, { outcome: 'waiting_answer' }),
        {
          kind: 'question',
          question: {
            id: 'qm4c2a',
            to: 'main',
            kind: 'decision',
            question: '快取要多久失效？商品頁的價格隨時會變。',
            options: ['5 分鐘', '30 分鐘', '價格變動時主動清掉'],
            askedAt: at(8),
          },
        },
      ],
    ],
    [
      'to7q1',
      [
        { kind: 'created', by: 'leader', priority: 'high', at: at(50) },
        attempt(personal, 'to7q1', 45, 12, { outcome: 'waiting_answer' }),
        {
          kind: 'question',
          question: {
            id: 'qk2m7x',
            to: 'owner',
            kind: 'material',
            question: '測試環境的付款回呼簽章金鑰放在哪裡？',
            options: ['用 .env.test 裡的 PAY_SIGNING_KEY', '先用假金鑰，之後再換'],
            evidence: '找不到 PAY_SIGNING_KEY；README 只寫了正式環境的設定。',
            askedAt: at(12),
          },
        },
      ],
    ],
    [
      'tk7c4',
      [
        { kind: 'created', by: 'leader', priority: 'high', at: at(200) },
        attempt(research, 'tk7c4', 190, 150, { commits: ['3c4d5e6 Apply the coupon'] }),
        check(148, {}),
        byCheck(1, 148),
        attempt(research, 'tk7c4', 140, 100, { cause: 'fix', answers: 1 }),
        check(98, { streak: 2 }),
        byCheck(2, 98),
        attempt(research, 'tk7c4', 60, 32, { cause: 'fix', answers: 2 }),
        check(30, { streak: 3, action: 'needs_you' }),
      ],
    ],
    [
      'td1j2',
      [
        { kind: 'created', by: 'leader', priority: 'normal', at: at(600) },
        attempt(research, 'td1j2', 590, 520, {
          head: 'aa11bb22cc33',
          report: '設定頁加上語言選單，重新啟動後生效。',
          commits: ['aa11bb2 Add a language menu to settings'],
          changedFiles: 4,
        }),
        check(518, {
          command: 'pnpm test settings',
          outcome: 'did_not_run',
          exitCode: undefined,
          output: 'pnpm: command not found',
          action: 'review',
          streak: 0,
        }),
        review(1, 'sent_back', '要即時生效，不能要求重新啟動。', 500, 'aa11bb22cc33'),
        attempt(research, 'td1j2', 470, 430, {
          cause: 'fix',
          answers: 1,
          head: 'dd44ee55ff66',
          report: '切換語言即時生效，四種語言的設定頁都檢查過。',
          commits: ['dd44ee5 Switch the language without a restart'],
          changedFiles: 7,
        }),
        review(2, 'accepted', '合併進 main，測試全過。', 410, 'dd44ee55ff66'),
      ],
    ],
    [
      'to5r8',
      [
        { kind: 'created', by: 'leader', priority: 'normal', at: at(45) },
        attempt(personal, 'to5r8', 44, 40, {
          outcome: 'failed',
          note: "The worker's run ended before it reported: Claude Manager stopped unexpectedly while it ran. It goes on by itself, in the same conversation when there is one.",
          noteKind: 'interrupted',
        }),
        attempt(personal, 'to5r8', 39, 36, {
          cause: 'retry',
          outcome: 'failed',
          note: 'Personal did not answer for 3 minutes.',
        }),
        attempt(personal, 'to5r8', 20, 3, {
          cause: 'retry',
          by: 'user',
          head: '0c1d2e3f4a5b',
          report: '在報表頁加上「匯出 CSV」，大型報表分批寫出。測試 8 passed。',
          commits: ['0c1d2e3 Export reports as CSV'],
          changedFiles: 4,
        }),
      ],
    ],
  ]);

  const specs = new Map<string, { task: string; criteria?: string }>([
    [
      'tr1f2',
      {
        task: '登入頁加上「記住我」核取方塊。勾選後 30 天內開啟 App 不必重新登入。',
        criteria: '- token 存在系統鑰匙圈\n- 登出時清掉\n- 有對應的測試',
      },
    ],
    [
      'tw1g4',
      {
        task: '付款服務的 webhook 要驗證簽章，拒絕偽造的通知。',
        criteria: '- 簽章錯誤回 401\n- 同一筆通知不重複入帳\n- 金額以伺服器端訂單為準',
      },
    ],
    ['tq1a7', { task: 'API 回傳的錯誤訊息改成使用者看得懂的說明，附上可以怎麼做。' }],
  ]);
  return { jobs, specs, history };
}
