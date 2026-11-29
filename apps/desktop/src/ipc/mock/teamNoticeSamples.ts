// Where the sample tasks were handed out, and what still waits for those conversations.
import { ids } from './fixtures';
import { mockSessionId } from './scripts/chatHistory';
import type { KeptNotice } from './teamNotices';

const MINUTE = 60_000;

/**
 * The past conversations (chatHistory.ts) that handed sample tasks out: 1 is Work's sign-in fix,
 * where two tasks are still at work (one asks the main account a question part-way); 2 had its
 * dark-mode try cancelled; 4 got the API docs back and has not heard of them yet. Client A's
 * own session 1 handed out its deploy-script errors: the same id under another account.
 */
export const SAMPLE_CONVERSATIONS = {
  signIn: mockSessionId(1),
  darkMode: mockSessionId(2),
  docs: mockSessionId(4),
} as const;

/**
 * What waits for the sample conversations: the API docs task (t3q9b) asked a question and
 * finished while session 4 was closed; the chart upgrade (t9m4c) paused with no conversation
 * to tell, so its news stays on the 協作 page.
 */
export function sampleNotices(now: number): KeptNotice[] {
  const at = (minutesAgo: number) => new Date(now - minutesAgo * MINUTE).toISOString();
  return [
    {
      job: 't3q9b',
      leader: ids.work,
      kind: 'message',
      text: '文件裡的範例要用正式環境的網址嗎？我先用了 staging，要換的話跟我說。',
      createdAt: at(30),
    },
    {
      job: 't3q9b',
      leader: ids.work,
      kind: 'finished',
      text: '把 `docs/api.md` 依資源重新分段，補上三個缺少的錯誤碼說明。',
      createdAt: at(22),
    },
    {
      job: 't9m4c',
      leader: ids.work,
      kind: 'paused',
      text: '暫停時正在執行 pnpm build，這一步沒有做完；它在這台電腦上開的背景工作也已停止。',
      createdAt: at(118),
    },
  ];
}
