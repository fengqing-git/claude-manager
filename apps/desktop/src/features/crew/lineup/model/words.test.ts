import { beforeAll, describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import type { CrewMember } from '@/ipc/types';
import { formatList } from '@/lib/format';
import type { CardLine, CardLook } from './cards';
import { cardSentence, familyRestWords, lineWords } from './words';

const t = i18n.t.bind(i18n);
const clock = () => '14:30';
const restClock = () => '15:30';
const AT = '2026-12-01T06:30:00.000Z';
const UNTIL = '2026-12-01T07:30:00Z';
const list = (items: readonly string[]) => formatList(items, 'zh-Hant-TW');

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
    expect(lineWords(t, look(doing(1, 2), 2), clock, list)).toEqual({
      text: '登入頁',
      extra: '編譯排第 2 · +1',
      tone: 'live',
    });
    expect(lineWords(t, look(doing(0, 1), 1), clock, list)).toMatchObject({ extra: '編譯排第 1' });
    expect(lineWords(t, look(doing(1), 2), clock, list)).toMatchObject({ extra: '+1' });
    expect(lineWords(t, look(doing(0), 1), clock, list).extra).toBeUndefined();
  });

  it('says what holds it up while nothing is at work', () => {
    expect(lineWords(t, look({ kind: 'approval' }), clock, list)).toEqual({
      text: '要執行指令，等駕駛員決定',
      tone: 'quiet',
    });
    const files: CardLine = {
      kind: 'condition',
      condition: { kind: 'files', paths: ['/a/a.done', '/a/b.done'] },
      more: 2,
    };
    expect(lineWords(t, look(files), clock, list)).toEqual({
      text: '等 a.done 或另外 1 個檔案出現',
      extra: '+2',
      tone: 'quiet',
    });
    const time: CardLine = { kind: 'condition', condition: { kind: 'time', at: AT }, more: 0 };
    expect(lineWords(t, look(time), clock, list)).toEqual({ text: '等到 14:30', tone: 'quiet' });
    expect(lineWords(t, look({ kind: 'condition', more: 0 }), clock, list).text).toBe('等條件成立');
  });

  it('says what its sign-in lacks where that has not ended', () => {
    const out: CardLine = { kind: 'problem', problem: 'signed_out' };
    expect(lineWords(t, look(out), clock, list).text).toBe('要重新登入');
    expect(lineWords(t, look({ ...out, trouble: 'desktop_api' }), clock, list).text).toBe(
      '只在桌面版用 API 登入',
    );
  });

  it('says it all to a screen reader', () => {
    const card = look({ kind: 'approval' });
    expect(cardSentence(t, member, card, lineWords(t, card, clock, list), [])).toBe(
      '後端，由 Codex 做，要執行指令，等駕駛員決定，0／2',
    );
  });

  it('says who holds it: the person, or a plugin by its name', () => {
    expect(lineWords(t, look({ kind: 'held', running: 0 }), clock, list).text).toBe('已暫停');
    const plugin = { id: 'p1', slug: 'tidy', name: 'Tidy' };
    const held = look({ kind: 'held', running: 1, by: plugin }, 1);
    expect(lineWords(t, held, clock, list)).toEqual({
      text: '已被插件「Tidy」暫停',
      extra: '做完手上 1 個',
      tone: 'quiet',
    });
  });
});

function resting(
  line: Omit<Extract<CardLine, { kind: 'resting' }>, 'kind'>,
  waiting = 0,
): CardLook {
  return { state: 'resting', running: 0, seats: 3, waiting, line: { kind: 'resting', ...line } };
}

describe('a card’s line while it rests', () => {
  it('says which model family rests and until when, and that the others go on', () => {
    const family = { name: 'Claude/GPT', others: ['Gemini'] };
    expect(lineWords(t, resting({ family, until: UNTIL }, 3), restClock, list)).toEqual({
      text: 'Claude/GPT 模型休息到 15:30，Gemini 照常',
      extra: '3 個等著',
      tone: 'rest',
    });
    expect(lineWords(t, resting({ family }), restClock, list).text).toBe(
      'Claude/GPT 模型休息中，Gemini 照常',
    );
    expect(
      lineWords(
        t,
        resting({ family: { name: 'Claude/GPT', others: [] }, until: UNTIL }),
        restClock,
        list,
      ).text,
    ).toBe('Claude/GPT 模型休息到 15:30，其他模型照常');
  });

  it('says its whole worker’s rest as before', () => {
    expect(lineWords(t, resting({ until: UNTIL }), restClock, list).text).toBe('休息到 15:30');
    expect(lineWords(t, resting({}), restClock, list).text).toBe('休息中');
  });

  it('lists the families that go on as each language does', () => {
    const family = { name: 'Claude/GPT', others: ['Gemini', 'Flash'] };
    expect(familyRestWords(t, family, undefined, restClock, list)).toBe(
      'Claude/GPT 模型休息中，Gemini、Flash 照常',
    );
    expect(
      familyRestWords(i18n.getFixedT('en'), family, UNTIL, restClock, (items) =>
        formatList(items, 'en-US'),
      ),
    ).toBe('Claude/GPT models resting until 15:30, Gemini and Flash as usual');
    expect(
      familyRestWords(i18n.getFixedT('ja'), family, UNTIL, restClock, (items) =>
        formatList(items, 'ja-JP'),
      ),
    ).toBe('Claude/GPT モデルは 15:30 まで休憩、Gemini、Flash は通常どおり');
    expect(
      familyRestWords(
        i18n.getFixedT('zh-CN'),
        { name: 'Claude/GPT', others: [] },
        UNTIL,
        restClock,
        list,
      ),
    ).toBe('Claude/GPT 模型休息到 15:30，其他模型照常');
  });
});
