// A few decisions the person made before the preview opened (`crew.decisions`).
import type { CrewDecision } from '../../types';
import { goalIds } from './samples';

const MINUTE = 60_000;

export function sampleDecisions(now: number): CrewDecision[] {
  const at = (minutesAgo: number) => new Date(now - minutesAgo * MINUTE).toISOString();
  const decided = (
    id: string,
    goal: string,
    text: string,
    minutesAgo: number,
    patch: Partial<CrewDecision>,
  ): CrewDecision => ({
    id,
    goal,
    title: '',
    kind: 'question',
    text,
    by: 'you',
    askedAt: at(minutesAgo + 12),
    at: at(minutesAgo),
    ...patch,
  });
  return [
    decided('kd0003', goalIds.signIn, '錯誤訊息要不要寫出是帳號還是密碼錯？', 40, {
      options: ['寫清楚', '只說登入失敗'],
      recommended: '只說登入失敗',
      answer: '只說登入失敗',
      urgency: 'high',
    }),
    decided('kd0002', goalIds.scroll, '捲動時要不要先停掉預覽圖的動畫？', 3 * 60, {
      options: ['停掉', '保留'],
      answer: '停掉，捲完再播',
    }),
    decided('kd0001', goalIds.signIn, '舊的登入程式還有兩個地方在用，先留著，下週再清。', 26 * 60, {
      kind: 'report',
      task: 't00008',
    }),
    decided('kd0000', goalIds.release, '發布說明要不要列出內部重構？', 3 * 24 * 60, {
      options: ['列出', '不列'],
      urgency: 'low',
    }),
  ];
}
