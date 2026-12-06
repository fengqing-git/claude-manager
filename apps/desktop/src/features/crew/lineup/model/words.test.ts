import { beforeAll, describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import type { CrewMember } from '@/ipc/types';
import type { CardLine, CardLook } from './cards';
import { cardSentence, lineWords } from './words';

const t = i18n.t.bind(i18n);
const clock = () => '14:30';
const AT = '2026-12-01T06:30:00.000Z';

const look = (line: CardLine, running = 0): CardLook => ({
  state: running > 0 ? 'working' : 'ready',
  running,
  seats: 2,
  line,
  waiting: 0,
});

const member: CrewMember = {
  id: 'm3back',
  name: '後端',
  avatar: { kind: 'icon', icon: 'code', color: 'blue' },
  worker: { agent: 'a1cx' },
  workerName: 'Codex',
  seats: 2,
};

beforeAll(async () => {
  await i18n.changeLanguage('zh-TW');
});

describe('a card’s one line', () => {
  it('puts the first task’s place in the build queue before how many more', () => {
    const doing = (more: number, buildQueue?: number): CardLine => ({
      kind: 'doing',
      title: '登入頁',
      more,
      ...(buildQueue === undefined ? {} : { buildQueue }),
    });
    expect(lineWords(t, look(doing(1, 2), 2), clock)).toEqual({
      text: '登入頁',
      extra: '編譯排第 2 · +1',
      tone: 'live',
    });
    expect(lineWords(t, look(doing(0, 1), 1), clock)).toMatchObject({ extra: '編譯排第 1' });
    expect(lineWords(t, look(doing(1), 2), clock)).toMatchObject({ extra: '+1' });
    expect(lineWords(t, look(doing(0), 1), clock).extra).toBeUndefined();
  });

  it('says what holds it up while nothing is at work', () => {
    expect(lineWords(t, look({ kind: 'approval' }), clock)).toEqual({
      text: '要執行指令，等監工決定',
      tone: 'quiet',
    });
    const files: CardLine = {
      kind: 'condition',
      condition: { kind: 'files', paths: ['/a/a.done', '/a/b.done'] },
      more: 2,
    };
    expect(lineWords(t, look(files), clock)).toEqual({
      text: '等 a.done 或另外 1 個檔案出現',
      extra: '+2',
      tone: 'quiet',
    });
    const time: CardLine = { kind: 'condition', condition: { kind: 'time', at: AT }, more: 0 };
    expect(lineWords(t, look(time), clock)).toEqual({ text: '等到 14:30', tone: 'quiet' });
    expect(lineWords(t, look({ kind: 'condition', more: 0 }), clock).text).toBe('等條件成立');
  });

  it('says it all to a screen reader', () => {
    const card = look({ kind: 'approval' });
    expect(cardSentence(t, member, card, lineWords(t, card, clock), [])).toBe(
      '後端，由 Codex 做，要執行指令，等監工決定，0／2',
    );
  });
});
