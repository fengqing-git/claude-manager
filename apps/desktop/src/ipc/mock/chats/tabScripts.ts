// What Claude does with a chat tab's message in the preview, by the words in it: 「慢」 and
// 「很慢」 take long, 「工具」 runs a few tools, 「權限」, 「問我」 and 「計畫」 wait on a card, and
// 「程式碼」 answers in code. Anything else gets a short reply.
import type { Card, ItemBody, PermissionModeId } from '@/gen/proto';
import { CODE_REPLY } from '../scripts/chatCodeReply';

export type TabScript =
  | { kind: 'reply'; text: string; durationMs?: number }
  | { kind: 'tools' }
  | { kind: 'permission' }
  | { kind: 'question' }
  | { kind: 'plan' };

const SLOW_MS = 12_000;
const VERY_SLOW_MS = 90_000;

/** Whether `text` holds one of `words`: an English one as a whole word, so "explain" is no plan. */
const has = (text: string, ...words: string[]) =>
  words.some((word) =>
    /^[a-z ]+$/.test(word)
      ? new RegExp(`\\b${word}\\b`, 'i').test(text)
      : text.toLowerCase().includes(word),
  );

export function scriptFor(text: string): TabScript {
  if (has(text, '很慢', 'very slow')) {
    return { kind: 'reply', text: longReply('這一輪做了很久'), durationMs: VERY_SLOW_MS };
  }
  if (has(text, '慢', 'slow')) {
    return { kind: 'reply', text: longReply('這一輪花了一點時間'), durationMs: SLOW_MS };
  }
  if (has(text, '權限', 'permission')) return { kind: 'permission' };
  if (has(text, '問我', 'ask me', 'question')) return { kind: 'question' };
  if (has(text, '計畫', 'plan')) return { kind: 'plan' };
  if (has(text, '工具', 'tools')) return { kind: 'tools' };
  if (has(text, '程式碼', 'code')) return { kind: 'reply', text: CODE_REPLY };
  return { kind: 'reply', text: plainReply(text) };
}

function longReply(opening: string): string {
  return [
    `${opening}，結果如下：`,
    '',
    '1. 讀過 `src/auth.rs` 與 `src/session.rs`，token 到期前沒有先更新。',
    '2. 改成到期前 60 秒更新，失敗時照舊登出。',
    '3. 補了兩個測試，全部通過。',
  ].join('\n');
}

function plainReply(text: string): string {
  const quoted = text.length > 40 ? `${text.slice(0, 40)}…` : text;
  return [
    `收到：「${quoted}」。`,
    '',
    '我先看了專案的結構，接下來會：',
    '',
    '- 找出相關的檔案',
    '- 說明要改哪裡，再動手',
    '',
    '有想先看的部分就告訴我。',
  ].join('\n');
}

export const PERMISSION_CALL = 'mock-call-npm-test';

export function permissionCard(): Card {
  return {
    ask: {
      kind: 'permission',
      tool: 'Bash',
      subject: 'npm test',
      description: 'Run the test suite',
      options: [
        { index: 0, kind: 'rule', scope: 'local', subjects: ['Bash(npm test)'] },
        { index: 1, kind: 'mode', scope: 'session', subjects: ['acceptEdits'] },
      ],
      detail: 'npm test -- --run src/auth',
    },
    state: { state: 'pending' },
  };
}

export function questionCard(): Card {
  return {
    ask: {
      kind: 'question',
      questions: [
        {
          text: 'token 快到期時要怎麼處理？',
          header: 'token',
          options: [
            { label: '到期前更新', description: '到期前 60 秒先換一個新的' },
            { label: '到期後再登入', description: '照現在的做法，到期就登出' },
          ],
          isMulti: false,
        },
      ],
    },
    state: { state: 'pending' },
  };
}

export const PLAN = [
  '## 修正登入後被登出',
  '',
  '1. 在 `refresh_token` 加上到期前 60 秒更新',
  '2. 更新失敗時照舊登出，並記下原因',
  '3. 補兩個測試：快到期時會更新、更新失敗時登出',
].join('\n');

export function planCard(): Card {
  const then: PermissionModeId[] = ['default', 'acceptEdits', 'auto'];
  return { ask: { kind: 'planReview', plan: PLAN, then }, state: { state: 'pending' } };
}

/** The tools 「工具」 runs, as they end. */
export function toolCalls(folder: string): ItemBody[] {
  const call = (
    id: string,
    name: string,
    category: 'read' | 'search' | 'edit' | 'command',
    target: string,
    input: unknown,
    output: string,
  ): ItemBody => ({
    kind: 'tool',
    call: id,
    name,
    category,
    group: 'mock-tools',
    target,
    state: 'done',
    isBlocked: false,
    input,
    output,
  });
  return [
    call(
      'mock-read',
      'Read',
      'read',
      'src/auth.rs',
      { file_path: `${folder}/src/auth.rs` },
      '212 lines',
    ),
    call('mock-grep', 'Grep', 'search', 'refresh_token', { pattern: 'refresh_token' }, '4 matches'),
    {
      ...(call(
        'mock-edit',
        'Edit',
        'edit',
        'src/auth.rs',
        { file_path: `${folder}/src/auth.rs` },
        'Updated',
      ) as Extract<ItemBody, { kind: 'tool' }>),
      fileChange: { path: `${folder}/src/auth.rs`, added: 12, removed: 3, isCreated: false },
    },
    call(
      'mock-test',
      'Bash',
      'command',
      'cargo test auth',
      { command: 'cargo test auth' },
      'test result: ok. 14 passed',
    ),
  ];
}

export const AFTER_TOOLS = '看完也改好了：到期前 60 秒先更新 token，測試全部通過。';

export function afterPermission(isAllowed: boolean): string {
  return isAllowed ? '測試跑完了：**14 個全部通過**。' : '好，不跑測試。需要時再跟我說。';
}

export function afterQuestion(choice: string): string {
  return `好，就照「${choice}」做。改完我再跑一次測試。`;
}

export function afterPlan(isApproved: boolean, note: string): string {
  return isApproved
    ? '開始照計畫做，第一步先改 `refresh_token`。'
    : `好，再想想：${note || '還有哪裡要改？'}`;
}
