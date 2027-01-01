import type { TFunction } from 'i18next';
import { describe, expect, it } from 'vitest';
import { i18n, LANGUAGES } from '@/i18n';
import { AGY_RULES, AGY_TELLING, agyLine } from './agyLines';
import { type CardLine, ruleWords, saidLines } from './cardLines';

const t: TFunction = i18n.getFixedT('zh-TW');
const line = (code: string, params: Record<string, string> = {}): CardLine => ({
  code,
  params,
  text: `（${code}）`,
  place: 'said',
});

describe('what the daemon says on a card of Antigravity’s', () => {
  it.each([
    [
      'agy_card_outside_sandbox',
      {},
      '這條指令要跳出 Antigravity 自己的限制執行：能改這個帳號能改的任何檔案，也能連網。',
    ],
    ['agy_card_subagent', { agent: 'Ada' }, '子代理「Ada」要做這件事。'],
    ['agy_card_subagent', {}, '子代理要做這件事。'],
    ['agy_card_overwrites', {}, '會蓋掉這個檔案原來的內容。'],
    ['agy_card_appends', {}, '會接在這個檔案原來的內容後面。'],
    ['agy_card_daemon', {}, '會一直在背景執行。'],
    ['agy_card_session_command', {}, '選「這段對話都允許」以後，一模一樣的指令不再詢問。'],
    [
      'agy_card_session_edits',
      { folder: '/Users/me/app' },
      '選「這段對話都允許」以後，修改 /Users/me/app 裡的檔案不再詢問。',
    ],
    [
      'agy_card_session_reads',
      { folder: '/etc' },
      '選「這段對話都允許」以後，讀取 /etc 裡的檔案不再詢問。',
    ],
    [
      'agy_card_session_tool',
      { tool: 'mcp__notes__add' },
      '選「這段對話都允許」以後，使用 notes · add 不再詢問。',
    ],
  ])('is said in the person’s language: %s %j', (code, params, words) => {
    expect(agyLine(code, params, t)).toBe(words);
  });

  it('never calls Antigravity’s own limits a sandbox, which is the account’s Linux here', () => {
    for (const language of LANGUAGES) {
      const words = agyLine('agy_card_outside_sandbox', {}, i18n.getFixedT(language));
      expect(words, language).toContain('Antigravity');
      expect(words, language).not.toMatch(/沙箱|沙盒|sandbox|サンドボックス|[{}]/i);
    }
  });

  it('has a command that leaves those limits stand out from who asks for it', () => {
    const said = saidLines([line('agy_card_outside_sandbox'), line('agy_card_subagent')], t);
    expect(said.map(({ isTelling }) => isTelling)).toEqual([true, false]);
  });

  it.each(['agy_card_session_edits', 'agy_card_session_reads', 'agy_card_session_tool'])(
    'is shown as it came without what it is about: %s',
    (code) => {
      expect(agyLine(code, {}, t)).toBeNull();
      expect(ruleWords([line(code)], t)).toBe(`（${code}）`);
    },
  );

  it('keeps a code this version does not know in the daemon’s own words', () => {
    expect(saidLines([line('agy_card_of_tomorrow')], t)).toEqual([
      expect.objectContaining({ text: '（agy_card_of_tomorrow）', isTelling: false }),
    ]);
  });

  it.each(AGY_RULES)('says how far a lasting yes goes beside its button alone: %s', (code) => {
    const said = line(code, { folder: '/work', tool: 'Bash' });
    expect(saidLines([said], t)).toEqual([]);
    expect(ruleWords([said], t)).toMatch(/^選「這段對話都允許」以後/);
  });

  it.each(AGY_TELLING)('has what must be known before a yes stand out: %s', (code) => {
    expect(saidLines([line(code)], t)).toEqual([expect.objectContaining({ isTelling: true })]);
  });
});
