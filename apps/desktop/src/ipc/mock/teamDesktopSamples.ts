// Tasks Work handed out from its 桌面版, for the browser preview: one done whose news waits for
// Claude's next use of the collaboration tools there, one in review whose background acceptance
// holds while 桌面版 is open.
import type { TeamAcceptance, TeamJob } from '../types';
import { HOME, ids } from './fixtures';
import type { KeptNotice } from './teamNotices';

const MINUTE = 60_000;
const FOLDER = `${HOME}/Developer/app`;
const BASE = '3f9c2a1b7d4e';

/** The conversation in the Code tab of Work's 桌面版, which the app never holds in a tab. */
export const DESKTOP_CONVERSATION = '0192f7a1-de5c-7a00-8000-0000000000d1';

const MEASURED = '首頁 LCP 從 3.4 秒降到 1.9 秒：輪播圖延後載入，字型改用 swap。';
const FORMS = '設定頁的 6 個表單改用共用的 Field 元件，錯誤訊息的位置一致了。測試 14 passed。';

export interface DesktopSamples {
  jobs: TeamJob[];
  notices: KeptNotice[];
  acceptance: TeamAcceptance;
}

export function desktopSamples(now: number): DesktopSamples {
  const at = (minutesAgo: number) => new Date(now - minutesAgo * MINUTE).toISOString();
  const task = (
    id: string,
    helper: { id: string; name: string },
    minutesAgo: number,
    patch: Partial<TeamJob> & Pick<TeamJob, 'title' | 'state'>,
  ): TeamJob => ({
    id,
    leader: ids.work,
    number: 0,
    priority: 'normal',
    rank: Date.parse(at(minutesAgo)) * 1024,
    folder: FOLDER,
    helper: helper.id,
    helperName: helper.name,
    branch: `cm/${helper.name.toLowerCase()}/${id}`,
    worktree: `${FOLDER}/.claude/worktrees/cm-${helper.name.toLowerCase()}-${id}`,
    session: `0192f7a0-0005-7000-8000-${id.padEnd(12, '0')}`,
    base: BASE,
    conversation: DESKTOP_CONVERSATION,
    fromDesktop: true,
    createdAt: at(minutesAgo),
    updatedAt: at(minutesAgo),
    ...patch,
  });
  const jobs = [
    task('td1k8', { id: ids.research, name: 'Research' }, 55, {
      title: '量測首頁的載入時間',
      state: 'done',
      model: 'claude-opus-5-5',
      effort: 'high',
      summary: MEASURED,
      changedFiles: 3,
      runStartedAt: at(54),
      runEndedAt: at(16),
      updatedAt: at(15),
    }),
    task('td2r5', { id: ids.personal, name: 'Personal' }, 38, {
      title: '設定頁的表單改用共用元件',
      state: 'review',
      model: 'claude-sonnet-5-5',
      effort: 'medium',
      summary: FORMS,
      changedFiles: 7,
      runStartedAt: at(37),
      runEndedAt: at(9),
      updatedAt: at(9),
    }),
  ];
  return {
    jobs,
    notices: [
      {
        job: 'td1k8',
        leader: ids.work,
        kind: 'message',
        text: '手機版也量了：LCP 4.1 秒，主要卡在輪播圖。兩邊都先用同一個修法。',
        createdAt: at(24),
      },
      { job: 'td1k8', leader: ids.work, kind: 'finished', text: MEASURED, createdAt: at(16) },
      { job: 'td2r5', leader: ids.work, kind: 'finished', text: FORMS, createdAt: at(9) },
    ],
    acceptance: {
      leader: ids.work,
      conversation: DESKTOP_CONVERSATION,
      state: 'held',
      jobs: ['td2r5'],
      reason: 'conversation_in_desktop',
      note: 'the conversation is open in Claude Desktop',
    },
  };
}
