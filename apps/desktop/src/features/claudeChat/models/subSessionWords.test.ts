import { describe, expect, it } from 'vitest';
import type { SubSessionSwitch } from '@/gen/proto';
import { i18n } from '@/i18n';
import type { Language } from '@/ipc/types';
import type { ToastMessage } from '@/ui/Toast';
import { type RunsOn, refusedWords, switchWords, targetOf, unheardWords } from './subSessionWords';

const RUNS_ON: RunsOn = { model: 'Opus 5.6', effort: 'Extra' };

type Row = Partial<SubSessionSwitch> & Pick<SubSessionSwitch, 'outcome'>;

const many = (count: number, row: Row): Row[] => Array.from({ length: count }, () => row);

/** A name is written with spaces that don't break; here they are plain ones. */
function plain({ title, description, ...rest }: ToastMessage): ToastMessage {
  const spaced = (text: string) => text.replaceAll('\u00a0', ' ');
  return { ...rest, title: spaced(title), description: description && spaced(description) };
}

function words(language: Language, rows: Row[], runsOn = RUNS_ON) {
  const sessions = rows.map((row, index) => ({
    session: `sub-${index + 1}`,
    title: `Part ${index + 1}`,
    ...row,
  }));
  return plain(switchWords(sessions, runsOn, i18n.getFixedT(language)));
}

const switched: Row = { outcome: 'switched' };
const already: Row = { outcome: 'already' };
const waiting: Row = { outcome: 'waiting' };
const closed: Row = { outcome: 'closed' };
const noFast: Row = { outcome: 'failed', reason: 'noFast' };
const noEffort: Row = { outcome: 'modelOnly', reason: 'effortNotOffered' };

describe('what is said once the sub-sessions were switched', () => {
  it.each<[Language, ...string[]]>([
    [
      'zh-CN',
      '1 段子对话已换成 Opus 5.6 · Extra',
      '5 段子对话已换成 Opus 5.6 · Extra',
      '另外 1 段做完这一轮再换',
      '2 段子对话做完这一轮就换成 Opus 5.6 · Extra',
      '开着的子对话都已经是 Opus 5.6 · Extra',
      '没有开着的子对话了',
    ],
    [
      'zh-TW',
      '1 段子對話已換成 Opus 5.6 · Extra',
      '5 段子對話已換成 Opus 5.6 · Extra',
      '另外 1 段做完這一輪再換',
      '2 段子對話做完這一輪就換成 Opus 5.6 · Extra',
      '開著的子對話都已經是 Opus 5.6 · Extra',
      '沒有開著的子對話了',
    ],
    [
      'en',
      'Switched 1 sub-session to Opus 5.6 · Extra',
      'Switched 5 sub-sessions to Opus 5.6 · Extra',
      '1 more switches once its turn ends',
      '2 sub-sessions switch to Opus 5.6 · Extra once their turns end',
      'All open sub-sessions are on Opus 5.6 · Extra already',
      'No sub-sessions are open any more',
    ],
    [
      'ja',
      'サブセッション 1 件を Opus 5.6 · Extra に切り替えました',
      'サブセッション 5 件を Opus 5.6 · Extra に切り替えました',
      'ほかの 1 件は、ターンが終わると切り替わります',
      'サブセッション 2 件は、ターンが終わると Opus 5.6 · Extra に切り替わります',
      '開いているサブセッションは、すべて Opus 5.6 · Extra になっています',
      '開いているサブセッションはもうありません',
    ],
  ])('tells in %s how they came out', (language, one, five, more, two, same, none) => {
    expect(words(language, [switched, already, closed])).toEqual({ tone: 'success', title: one });
    expect(words(language, [...many(5, switched), waiting, already])).toEqual({
      tone: 'success',
      title: five,
      description: more,
    });
    expect(words(language, [waiting, waiting, already])).toEqual({ tone: 'neutral', title: two });
    expect(words(language, [already, already, closed])).toEqual({ tone: 'neutral', title: same });
    expect(words(language, [closed])).toEqual({ tone: 'neutral', title: none });
    expect(words(language, [])).toEqual({ tone: 'neutral', title: none });
  });

  it.each<[Language, ...string[]]>([
    [
      'zh-CN',
      '2 段子对话没换成 Opus 5.6 · Extra',
      '那边开着快速模式，这个模型没有',
      '1 段子对话没换成 Opus 5.6 · Extra',
      '“Part 1”：那边开着快速模式，这个模型没有。另外 2 段只有思考强度没换。另外 3 段做完这一轮再换',
      '2 段子对话的模型已是 Opus 5.6，思考强度没换',
      '这个模型没有这一档思考强度',
    ],
    [
      'zh-TW',
      '2 段子對話沒換成 Opus 5.6 · Extra',
      '那邊開著快速模式，這個模型沒有',
      '1 段子對話沒換成 Opus 5.6 · Extra',
      '「Part 1」：那邊開著快速模式，這個模型沒有。另外 2 段只有思考強度沒換。另外 3 段做完這一輪再換',
      '2 段子對話的模型已是 Opus 5.6，思考強度沒換',
      '這個模型沒有這一檔思考強度',
    ],
    [
      'en',
      'Couldn’t switch 2 sub-sessions to Opus 5.6 · Extra',
      'Fast mode is on there, and this model doesn’t have it',
      'Couldn’t switch 1 sub-session to Opus 5.6 · Extra',
      '“Part 1”: Fast mode is on there, and this model doesn’t have it. 2 more got the model but not the effort. 3 more switch once their turns end',
      '2 sub-sessions are on Opus 5.6, but their effort didn’t change',
      'This model doesn’t take that effort',
    ],
    [
      'ja',
      'サブセッション 2 件を Opus 5.6 · Extra に切り替えられませんでした',
      '高速モードがオンのため使えません（このモデルは非対応です）',
      'サブセッション 1 件を Opus 5.6 · Extra に切り替えられませんでした',
      '「Part 1」：高速モードがオンのため使えません（このモデルは非対応です）。ほかの 2 件は、思考レベルだけ変わっていません。ほかの 3 件は、ターンが終わると切り替わります',
      'サブセッション 2 件のモデルは Opus 5.6 になりましたが、思考レベルは変わっていません',
      'このモデルでは、この思考レベルを選べません',
    ],
  ])('leads in %s with what did not come out, and why', (language, ...expected) => {
    const [two, shared, one, all, modelOnly, noLevel] = expected;
    expect(words(language, [switched, noFast, noFast])).toEqual({
      tone: 'warn',
      title: two,
      description: shared,
    });
    const mixed = [noFast, ...many(2, noEffort), ...many(3, waiting), switched];
    expect(words(language, mixed)).toEqual({ tone: 'warn', title: one, description: all });
    expect(words(language, [noEffort, noEffort, switched])).toEqual({
      tone: 'warn',
      title: modelOnly,
      description: noLevel,
    });
  });

  it('names the first one, by its title, where the reasons differ', () => {
    const rows: Row[] = [
      { outcome: 'failed', reason: 'overridden', title: '補「登入」測試' },
      { outcome: 'failed', reason: 'unanswered' },
    ];
    expect(words('zh-TW', rows)).toMatchObject({
      title: '2 段子對話沒換成 Opus 5.6 · Extra',
      description: '「補『登入』測試」：那段對話裡後來另選了別的',
    });
  });

  it('gives Claude Code’s own words, on one line and not at any length', () => {
    const refused = (said: string): Row[] => [{ outcome: 'failed', reason: 'refused', said }];
    expect(words('zh-TW', [...refused('Not on\n  your plan.'), waiting]).description).toBe(
      '「Part 1」：Claude Code 說：Not on your plan。另外 1 段做完這一輪再換',
    );
    const { description = '' } = words('en', refused('long '.repeat(200)));
    expect(description.length).toBeLessThan(200);
    expect(description).toMatch(/…$/);
    expect(words('en', refused('  ')).description).toBe('“Part 1”: Claude Code turned it down');
  });

  it('cuts a long title short, and leaves out one that is empty', () => {
    const { description = '' } = words('zh-CN', [{ ...noFast, title: '很长的标题'.repeat(20) }]);
    expect(description).toMatch(/^“.{27}…”：那边开着快速模式/);
    expect(words('zh-CN', [{ ...noFast, title: '' }]).description).toBe(
      '那边开着快速模式，这个模型没有',
    );
  });

  it('counts what it does not know as not switched, without making up a reason', () => {
    expect(words('zh-CN', [{ outcome: 'unknown' }, switched])).toEqual({
      tone: 'warn',
      title: '1 段子对话没换成 Opus 5.6 · Extra',
    });
    expect(words('zh-CN', [{ outcome: 'failed', reason: 'unknown' }]).description).toBeUndefined();
  });

  it('names the model alone where it takes no effort', () => {
    expect(words('zh-CN', [switched], { model: 'Haiku 5.5', effort: null }).title).toBe(
      '1 段子对话已换成 Haiku 5.5',
    );
  });

  it.each<[Language, ...string[]]>([
    [
      'zh-CN',
      '没等到子对话切换的结果',
      '有几段可能已经换成 Opus 5.6 · Extra。再打开模型菜单，就看得到还差几段',
      '没能把子对话换成 Opus 5.6 · Extra',
    ],
    [
      'zh-TW',
      '沒等到子對話切換的結果',
      '有幾段可能已經換成 Opus 5.6 · Extra。再打開模型選單，就看得到還差幾段',
      '沒能把子對話換成 Opus 5.6 · Extra',
    ],
    [
      'en',
      'Couldn’t confirm whether the sub-sessions switched',
      'Some may be on Opus 5.6 · Extra already. Open the model menu again to see how many are left',
      'Couldn’t switch the sub-sessions to Opus 5.6 · Extra',
    ],
    [
      'ja',
      'サブセッションの切り替え結果を確認できませんでした',
      '一部はすでに Opus 5.6 · Extra に切り替わっている可能性があります。モデルメニューを開き直すと、残りの件数を確認できます',
      'サブセッションを Opus 5.6 · Extra に切り替えられませんでした',
    ],
  ])(
    'tells in %s a switch nobody heard the end of from one turned down',
    (language, ...expected) => {
      const [unheard, detail, refused] = expected;
      const t = i18n.getFixedT(language);
      expect(plain(unheardWords(RUNS_ON, t))).toEqual({
        tone: 'warn',
        title: unheard,
        description: detail,
      });
      expect(plain(refusedWords(RUNS_ON, t))).toEqual({ tone: 'warn', title: refused });
    },
  );

  it('keeps the name of a model and its effort on one line', () => {
    expect(targetOf(RUNS_ON)).toBe('Opus\u00a05.6\u00a0·\u00a0Extra');
  });
});
