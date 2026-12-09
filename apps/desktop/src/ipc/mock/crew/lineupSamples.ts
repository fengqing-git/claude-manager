// 駕駛員's lineup proposals in the preview: one waiting in 「登入頁改版並補測試」 that changes a card,
// and in 「桌面版捲動卡頓」 one a newer one replaced and that newer one, applied.
import type { CrewLineup, CrewLineupCard, CrewWorker, NewCrewMember } from '../../types';
import { ids } from '../fixtures';
import { goalIds } from './samples';

const MINUTE = 60_000;
const PROJECT = 'g1cmdv';

export const lineupIds = {
  pending: 'lpend1',
  superseded: 'lsups1',
  applied: 'lappl1',
} as const;

const card = (
  member: NewCrewMember,
  reason: string,
  patch: Partial<CrewLineupCard> = {},
): CrewLineupCard => ({ member, reason, ...patch });

export function sampleLineups(now: number, workers: readonly CrewWorker[]): CrewLineup[] {
  const at = (minutesAgo: number) => new Date(now - minutesAgo * MINUTE).toISOString();
  const base = { project: PROJECT, workers: structuredClone([...workers]) };
  const scroll: NewCrewMember = {
    name: '效能',
    worker: { agent: 'a1cx' },
    avatar: { kind: 'icon', icon: 'performance', color: 'orange' },
    seats: 2,
  };
  return [
    {
      ...base,
      id: lineupIds.pending,
      goal: goalIds.signIn,
      conversation: '0192f7a0-0006-7000-8000-00000000a001',
      intro: '登入改版要動畫面、權杖與測試。我想多一位資安把關，並讓測試多跑幾個。',
      cards: [
        card(
          {
            name: '資安',
            worker: { account: ids.research },
            avatar: { kind: 'icon', icon: 'security', color: 'red' },
            effort: 'xhigh',
            seats: 1,
          },
          '權杖與重設密碼牽涉登入安全，需要有人專門看。',
        ),
        card(
          { name: '測試', worker: { agent: 'a1cx' }, seats: 5 },
          '測試項目多，原本那位在休息，先換 Codex。',
          { exists: true },
        ),
        card(
          {
            name: '翻譯',
            worker: { agent: 'a5gm' },
            avatar: { kind: 'icon', icon: 'translate', color: 'teal' },
            seats: 2,
          },
          '四種語言的文案一起改，省得來回。',
        ),
      ],
      state: 'pending',
      createdAt: at(3),
    },
    {
      ...base,
      id: lineupIds.applied,
      goal: goalIds.scroll,
      conversation: '0192f7a0-0006-7000-8000-00000000a002',
      intro: '照你說的，效能只留一位。',
      cards: [card(scroll, '量測與修捲動。')],
      state: 'applied',
      createdAt: at(280),
      decidedAt: at(278),
      decidedBy: 'user',
      applied: [scroll],
    },
    {
      ...base,
      id: lineupIds.superseded,
      goal: goalIds.scroll,
      conversation: '0192f7a0-0006-7000-8000-00000000a002',
      intro: '捲動要有人量、有人修。',
      cards: [
        card(scroll, '量測捲動。'),
        card({ name: '除錯', worker: { account: ids.work }, seats: 1 }, '找出卡頓的原因。'),
      ],
      state: 'superseded',
      createdAt: at(290),
      decidedAt: at(280),
    },
  ];
}
