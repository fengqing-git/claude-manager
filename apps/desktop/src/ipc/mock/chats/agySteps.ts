// What Antigravity does with a chat tab's message in the preview, step by step, by the words in it:
// 「權限」 waits on the card of a command, 「伺服器」 on that of one that stays, 「改檔」, 「覆蓋」 and
// 「別處」 on those of a file, 「連接器」 on that of a tool and 「子代理」 on one a subagent asks for; a no
// ends the turn, but for the subagent's. 「工具」 runs what needs no asking, 「背景」 leaves two commands
// running once the turn is over, and 「建置」 runs one that takes long and shows nothing until it is
// over; with 「反問」 it asks something nobody can answer here. 「清單」 keeps a list of what there is to
// do. A turn fails with 「密鑰」, 「登出」, 「額度」 or 「別組」 (the other models'), 「停用」, 「一直重試」 and
// 「失敗」. Once 「倒回過」 was said, somebody went back in it elsewhere, and once 「外面開著」 was, a
// terminal has it open: no copy of it is made. The rest gets a reply, as Claude gives it.
import type { ApiError, DesktopPlanStatus, ItemBody } from '@/gen/proto';
import { apiError } from '../../errors';
import {
  agyEdited,
  agyIssue,
  agyOverwritten,
  agyReadElsewhere,
  agyServer,
  agySubagentAsks,
  agyTest,
} from './agyCards';
import { ran, toolCalls } from './codexCards';
import type { Step } from './codexSteps';
import { hoursAhead } from './desktopFrame';
import { scriptFor } from './tabScripts';

const THINK: Step = { kind: 'think', text: '先看 `src/auth.rs` 怎麼更新 token，再決定改哪裡。' };
const BUILD_MS = 45_000;
const TO_DO = ['讀登入頁的樣式', '改按鈕高度', '重新拍圖', '跑登入頁的測試'];

const fails = (detail: string, kind?: string, more: Record<string, string> = {}): Step => ({
  kind: 'fail',
  detail,
  ...(kind ? { cause: { kind, ...more } } : {}),
});

/** The last one is the only one that names no cause. */
const FAILURES: readonly [RegExp, () => Step][] = [
  [/密鑰|\bkey refused\b/i, () => fails('Error 400: API key not valid.', 'key_refused')],
  [/登出|\bsigned out\b/i, () => fails('authentication required', 'signed_out')],
  [
    /別組|\bother quota\b/i,
    () =>
      fails('Error 429: RESOURCE_EXHAUSTED', 'usage_limit', {
        group: 'other',
        resetsAt: hoursAhead(50),
      }),
  ],
  [
    /額度|\busage limit\b/i,
    () =>
      fails('Error 429: RESOURCE_EXHAUSTED', 'usage_limit', {
        group: 'gemini',
        resetsAt: hoursAhead(3),
      }),
  ],
  [
    /停用|\bsuspended\b/i,
    () =>
      fails(
        'This service has been disabled in this account for violation of Terms of Service. Please submit an appeal to continue using this product.',
        'suspended',
      ),
  ],
  [
    /一直重試|\bkept retrying\b/i,
    () => fails('failed to decode the reply: illegal base64 data', 'kept_retrying'),
  ],
  [/失敗|\bfail\b/i, () => fails('API Error: 503 · The model is overloaded.')],
];

const asks = (...calls: Extract<Step, { kind: 'ask' }>['calls']): Step[] => [
  THINK,
  { kind: 'ask', calls },
];

const REPLY: Step = { kind: 'say', text: '收到。我先看過專案，再說明要改哪裡。' };

const listOf = (...statuses: DesktopPlanStatus[]): Step => ({
  kind: 'list',
  items: TO_DO.map((content, at) => ({ content, status: statuses[at] ?? 'pending' })),
});

export function agyStepsFor(text: string, folder: string): Step[] {
  const failure = FAILURES.find(([words]) => words.test(text));
  if (failure) return [THINK, failure[1]()];
  if (/子代理|\bsubagent\b/i.test(text)) return asks(agySubagentAsks);
  if (/伺服器|\bserver\b/i.test(text)) return asks(agyServer);
  if (/改檔|\bedit\b/i.test(text)) return asks(agyEdited(folder));
  if (/覆蓋|\boverwrite\b/i.test(text)) return asks(agyOverwritten(folder));
  if (/別處|\belsewhere\b/i.test(text)) return asks(agyReadElsewhere(folder));
  if (/連接器|\bconnector\b/i.test(text)) return asks(agyIssue);
  if (/建置|\bbuild\b/i.test(text)) {
    const call = ran('npm run build', '✓ built in 44.18s\n');
    return [THINK, { kind: 'run', call, durationMs: BUILD_MS }];
  }
  if (/背景|\bbackground\b/i.test(text)) {
    return [
      { kind: 'leave', call: ran('npm run dev', '') },
      { kind: 'leave', call: ran('npm run test:watch', '') },
      { kind: 'say', text: '開發伺服器和測試都在背景跑著，你可以接著說下一件事。' },
    ];
  }
  if (/清單|\bto-do\b/i.test(text)) {
    const call = ran('npm run test:login', '✓ 12 passed\n');
    return [
      THINK,
      listOf('completed', 'failed', 'skipped', 'inProgress'),
      { kind: 'run', call, durationMs: BUILD_MS },
      listOf('completed', 'failed', 'skipped', 'completed'),
    ];
  }
  if (/反問|\bask me\b/i.test(text)) {
    return [
      { kind: 'tell', code: 'agy_question_declined' },
      { kind: 'say', text: '我需要先知道：token 快到期時，要提前更新，還是到期後再登入？' },
    ];
  }
  if (/插件|\bplugin\b/i.test(text)) return [{ kind: 'tell', code: 'agy_plugin_off' }, REPLY];
  if (/終端機|\bterminal\b/i.test(text)) {
    return [{ kind: 'tell', code: 'agy_written_beside' }, REPLY];
  }
  const script = scriptFor(text);
  if (script.kind === 'permission') return asks(agyTest);
  if (script.kind === 'tools') {
    return [THINK, ...toolCalls(folder).map((call): Step => ({ kind: 'run', call }))];
  }
  if (script.kind === 'reply') return [{ ...script, kind: 'say' }];
  return [REPLY];
}

/** Why no copy is made of a conversation in which this was said; null: one is. */
export function agyNotCopied(items: readonly { body: ItemBody }[]): ApiError | null {
  const was = (words: RegExp) =>
    items.some(({ body }) => body.kind === 'user' && words.test(body.text));
  if (was(/倒回過|\bwas rewound\b/i)) {
    return apiError('conflict', 'somebody went back in it', { reason: 'conversationChanged' });
  }
  if (was(/外面開著|\bopen outside\b/i)) {
    return apiError('conversation_in_use', 'a terminal has it open', { place: 'terminal' });
  }
  return null;
}
