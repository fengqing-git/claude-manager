import { describe, expect, it } from 'vitest';
import { i18n, LANGUAGES } from '@/i18n';
import type { Language } from '@/ipc/types';
import type { ToolItem } from '../chatModel';
import { TEST_MODELS } from '../chatTestKit';
import { isFailed, isStopped } from '../toolActivity';
import { readSwitchLine, SWITCH_TOOL } from './switchCall';
import { outcomeWords, reasonWords, switchNote, switchSentence, switchTitle } from './switchWords';

const t = i18n.getFixedT('zh-CN');
const ASKED = { model: 'opus', effort: 'xhigh', person_asked: true };

/** How a sub-session came out, as the answer says it. */
const SWITCHED = 'model Opus 5.6: switched; effort xhigh: switched';
const ALREADY = 'model Opus 5.6: already so; effort xhigh: already so';
const WAITS = 'working; model Opus 5.6: waits; effort xhigh: waits';
const NO_EFFORT =
  'model Opus 5.6: switched; effort xhigh: not switched, this model does not take it';
const ONLY_SAME_MODEL =
  'model Opus 5.6: already so; effort xhigh: not switched, this model does not take it';
const NO_FAST =
  'model Opus 5.6: not switched, fast mode is on there and this model has none; ' +
  'effort xhigh: not switched, as the model was not';
const NOT_OFFERED =
  'model Opus 5.6: not switched, its model menu does not have it; ' +
  'effort xhigh: not switched, as the model was not';
const CLOSED = 'not open';

type Came = readonly [count: number, said: string];

const lineOf = (said: string) => `- 1f4e2c1a: "Docs" — ${said}`;
const answer = (...came: Came[]) =>
  `${came.flatMap(([count, said]) => Array(count).fill(lineOf(said))).join('\n')}\n\nFor Claude.`;

function call(patch: Partial<ToolItem> = {}): ToolItem {
  const base = {
    kind: 'tool',
    id: 'switch',
    tool: SWITCH_TOOL,
    state: 'done',
    output: '',
  } as const;
  return { ...base, input: ASKED, ...patch };
}
const done = (...came: Came[]) => call({ output: answer(...came) });
const row = (said: string) => {
  const read = readSwitchLine(lineOf(said));
  if (!read) throw new Error(said);
  return read;
};

const THREE = { ...ASKED, sessions: ['a', 'b', 'c'] };
const REFUSED = 'Not switched: this conversation has no open sub-sessions.';

/** The whole line in every language, the names from the answer or, before it, by the list. */
const SENTENCES: readonly [name: string, item: ToolItem, said: Record<Language, string>][] = [
  [
    'under way, all that are open',
    call({ state: 'running' }),
    {
      'zh-CN': '正在把子对话换成 Opus · Extra',
      'zh-TW': '正在把子對話換成 Opus · Extra',
      en: 'Switching the sub-sessions to Opus · Extra',
      ja: 'サブセッションを Opus · Extra に切り替え中',
    },
  ],
  [
    'under way, three it names',
    call({ state: 'running', input: THREE }),
    {
      'zh-CN': '正在把 3 段子对话换成 Opus · Extra',
      'zh-TW': '正在把 3 段子對話換成 Opus · Extra',
      en: 'Switching 3 sub-sessions to Opus · Extra',
      ja: 'サブセッション 3 件を Opus · Extra に切り替え中',
    },
  ],
  [
    'every one switched',
    done([9, SWITCHED]),
    {
      'zh-CN': '把 9 段子对话换成 Opus 5.6 · Extra',
      'zh-TW': '把 9 段子對話換成 Opus 5.6 · Extra',
      en: 'Switched 9 sub-sessions to Opus 5.6 · Extra',
      ja: 'サブセッション 9 件を Opus 5.6 · Extra に切り替え',
    },
  ],
  [
    'some wait and some failed',
    done([4, SWITCHED], [2, ALREADY], [2, WAITS], [1, NO_FAST]),
    {
      'zh-CN': '把 9 段子对话中的 6 段换成 Opus 5.6 · Extra，2 段等这一轮做完，1 段没换成',
      'zh-TW': '把 9 段子對話中的 6 段換成 Opus 5.6 · Extra，2 段等這一輪做完，1 段沒換成',
      en: 'Switched 6 of 9 sub-sessions to Opus 5.6 · Extra, 2 to follow once their turns end, 1 not switched',
      ja: 'サブセッション 9 件中 6 件を Opus 5.6 · Extra に切り替え、2 件はターンの終了後、1 件は切り替えできず',
    },
  ],
  [
    'every one waits',
    done([2, WAITS]),
    {
      'zh-CN': '2 段子对话等这一轮做完再换成 Opus 5.6 · Extra',
      'zh-TW': '2 段子對話等這一輪做完再換成 Opus 5.6 · Extra',
      en: '2 sub-sessions will switch to Opus 5.6 · Extra once their turns end',
      ja: 'サブセッション 2 件は、ターンの終了後に Opus 5.6 · Extra へ切り替え',
    },
  ],
  [
    'one waits, the rest were so before',
    done([1, WAITS], [8, ALREADY]),
    {
      'zh-CN': '1 段子对话等这一轮做完再换成 Opus 5.6 · Extra，8 段本来就是',
      'zh-TW': '1 段子對話等這一輪做完再換成 Opus 5.6 · Extra，8 段本來就是',
      en: '1 sub-session will switch to Opus 5.6 · Extra once its turn ends, 8 already on it',
      ja: 'サブセッション 1 件は、ターンの終了後に Opus 5.6 · Extra へ切り替え、8 件はすでに設定済み',
    },
  ],
  [
    'every one was so before',
    done([3, ALREADY]),
    {
      'zh-CN': '3 段子对话本来就是 Opus 5.6 · Extra',
      'zh-TW': '3 段子對話本來就是 Opus 5.6 · Extra',
      en: '3 sub-sessions were already on Opus 5.6 · Extra',
      ja: 'サブセッション 3 件は、すでに Opus 5.6 · Extra です',
    },
  ],
  [
    'some kept their effort',
    done([7, SWITCHED], [2, NO_EFFORT]),
    {
      'zh-CN': '把 9 段子对话中的 7 段换成 Opus 5.6 · Extra，2 段的思考强度没换',
      'zh-TW': '把 9 段子對話中的 7 段換成 Opus 5.6 · Extra，2 段的思考強度沒換',
      en: 'Switched 7 of 9 sub-sessions to Opus 5.6 · Extra, 2 kept their effort',
      ja: 'サブセッション 9 件中 7 件を Opus 5.6 · Extra に切り替え、2 件は思考レベルを変更できず',
    },
  ],
  [
    'every one kept its effort',
    done([9, NO_EFFORT]),
    {
      'zh-CN': '把 9 段子对话换成 Opus 5.6，思考强度没换',
      'zh-TW': '把 9 段子對話換成 Opus 5.6，思考強度沒換',
      en: 'Switched 9 sub-sessions to Opus 5.6, effort unchanged',
      ja: 'サブセッション 9 件を Opus 5.6 に切り替え、思考レベルは変更なし',
    },
  ],
  [
    'none switched',
    done([2, NO_FAST], [1, CLOSED]),
    {
      'zh-CN': '3 段子对话没换成 Opus 5.6 · Extra',
      'zh-TW': '3 段子對話沒換成 Opus 5.6 · Extra',
      en: 'Didn’t switch 3 sub-sessions to Opus 5.6 · Extra',
      ja: 'サブセッション 3 件を Opus 5.6 · Extra に切り替えられませんでした',
    },
  ],
  [
    'turned down as a whole',
    call({ state: 'error', output: REFUSED }),
    {
      'zh-CN': '子对话没换成 Opus · Extra',
      'zh-TW': '子對話沒換成 Opus · Extra',
      en: 'Didn’t switch the sub-sessions to Opus · Extra',
      ja: 'サブセッションを Opus · Extra に切り替えられませんでした',
    },
  ],
  [
    'cut short',
    call({ state: 'stopped', input: THREE }),
    {
      'zh-CN': '要求把 3 段子对话换成 Opus · Extra',
      'zh-TW': '要求把 3 段子對話換成 Opus · Extra',
      en: 'Asked to switch 3 sub-sessions to Opus · Extra',
      ja: 'サブセッション 3 件を Opus · Extra に切り替えるよう依頼',
    },
  ],
  [
    'an effort alone',
    call({ input: { effort: 'max' }, output: answer([2, 'effort max: switched']) }),
    {
      'zh-CN': '把 2 段子对话换成 Max 思考强度',
      'zh-TW': '把 2 段子對話換成 Max 思考強度',
      en: 'Switched 2 sub-sessions to Max effort',
      ja: 'サブセッション 2 件を思考レベル Max に切り替え',
    },
  ],
  [
    'nothing to switch to',
    call({ state: 'error', input: {}, output: 'Not switched: name a model, an effort or both.' }),
    {
      'zh-CN': '换子对话的模型',
      'zh-TW': '換子對話的模型',
      en: 'Switch the sub-sessions’ model',
      ja: 'サブセッションのモデルを切り替え',
    },
  ],
];

describe('the line of a switch', () => {
  it.each(SENTENCES)('says it plainly in every language: %s', (_, item, said) => {
    for (const language of LANGUAGES) {
      const words = switchSentence(item, item.state === 'running', i18n.getFixedT(language));
      expect(words).toBe(said[language]);
    }
  });

  it('never says more than was done', () => {
    const tail = (...came: Came[]) => switchTitle(done(...came), false, t).tail;
    const part = (text: string, isBad: boolean) => ({ join: '，', text, isBad });
    expect(tail([7, SWITCHED], [2, WAITS])).toEqual([part('2 段等这一轮做完', false)]);
    expect(tail([7, SWITCHED], [2, CLOSED])).toEqual([part('2 段没换成', true)]);
    expect(tail([1, ALREADY], [1, NO_FAST], [1, ONLY_SAME_MODEL])).toEqual([
      part('1 段的思考强度没换', false),
      part('1 段没换成', true),
    ]);
    expect(tail([3, SWITCHED], [3, ALREADY])).toEqual([]);
    // An answer that does not read leaves open what came of it.
    const unread = call({ input: THREE, output: 'All done.' });
    expect(switchSentence(unread, false, t)).toBe('要求把 3 段子对话换成 Opus · Extra');
    const broken = call({ input: THREE, state: 'error', output: 'The connection was lost.' });
    expect(switchSentence(broken, false, t)).toBe('要求把 3 段子对话换成 Opus · Extra');
  });

  it('names the model alone where none of them took the effort', () => {
    const said = (...came: Came[]) => switchSentence(done(...came), false, t);
    expect(said([2, NO_EFFORT], [1, NO_FAST])).toBe(
      '把 3 段子对话中的 2 段换成 Opus 5.6，思考强度没换，1 段没换成',
    );
    expect(said([2, ONLY_SAME_MODEL])).toBe('2 段子对话本来就是 Opus 5.6，思考强度没换');
  });

  it('names a model as the answer does, and by the conversation’s own list before that', () => {
    const title = (item: ToolItem) => switchTitle(item, false, t, TEST_MODELS).title;
    const running = (model: string) => title(call({ state: 'running', input: { model } }));
    expect(running('opus')).toBe('正在把子对话换成 Opus 5.5');
    expect(running('claude-haiku-5-5')).toBe('正在把子对话换成 Haiku 5.5');
    expect(running('claude-nova-7')).toBe('正在把子对话换成 Nova 7');
    expect(title(done([1, SWITCHED]))).toBe('把 1 段子对话换成 Opus 5.6 · Extra');
    const long = answer([1, 'model Opus 5.6 (1M context): switched']);
    expect(title(call({ input: { model: 'opus[1m]' }, output: long }))).toBe(
      '把 1 段子对话换成 Opus 5.6',
    );
  });

  it('tells what this call asked for, not what an earlier one did', () => {
    const effort = call({ input: { effort: 'Extra' }, output: answer([2, WAITS]) });
    expect(switchSentence(effort, false, t)).toBe('2 段子对话等这一轮做完再换成 Extra 思考强度');
    const model = call({ input: { model: 'opus' }, output: answer([2, WAITS]) });
    expect(switchSentence(model, false, t)).toBe('2 段子对话等这一轮做完再换成 Opus 5.6');
  });
});

describe('what came of one sub-session', () => {
  const said = (words: string) =>
    [outcomeWords(row(words), t), reasonWords(row(words), t)].filter(Boolean).join(' · ');

  it.each([
    [SWITCHED, '换好了'],
    [ALREADY, '本来就是'],
    [WAITS, '这一轮做完再换'],
    [NO_EFFORT, '模型换好了，思考强度没换 · 这个模型没有这一档思考强度'],
    [ONLY_SAME_MODEL, '模型本来就是，思考强度没换 · 这个模型没有这一档思考强度'],
    [NO_FAST, '没换成 · 那边开着快速模式，这个模型没有'],
    [CLOSED, '没开着'],
    [
      'effort max: not switched, Claude Code said "no: not now"',
      '没换成 · Claude Code 说：no: not now',
    ],
    ['effort max: not switched, Claude Code turned it down', '没换成 · Claude Code 没有接受'],
  ])('%s', (words, expected) => {
    expect(said(words)).toBe(expected);
  });
});

describe('what the line leaves to say', () => {
  const note = (item: ToolItem, language: Language = 'zh-CN') =>
    switchNote(item, i18n.getFixedT(language));
  const failed = (output: string) => call({ state: 'error', output });
  const CUT_SHORT =
    'The turn was stopped before every sub-session had answered: those that were asked switch ' +
    'all the same. list_sessions shows how it went.';

  it.each([
    [
      'the person did not ask for it in the message',
      '你发消息说要换时才会换。想换的话，跟 Claude 说一声就行',
    ],
    ['only the main conversation can switch its sub-sessions.', '只有主对话能换它的子对话'],
    ['this conversation has no open sub-sessions.', '这段对话没有开着的子对话'],
    ['the chat view could not reach the sub-sessions.', '连不上子对话'],
    ['the model menu here has no "gpt". It has "opus".', '模型菜单里没有“gpt”'],
    ['"huge" is no effort the models here take.', '没有“huge”这一档思考强度'],
    ['name a model, an effort or both, and the', '没有说清楚要换哪些子对话、换成什么'],
  ])('is why it was refused, in the person’s language: %s', (why, expected) => {
    const refused = failed(`Not switched: ${why}`);
    expect(note(refused)).toEqual({ text: expected, isBad: true });
    const words = LANGUAGES.map((language) => note(refused, language)?.text ?? '');
    expect(new Set(words).size).toBe(LANGUAGES.length);
    for (const each of words) expect(each).not.toContain('Not switched');
  });

  it('is a refusal as it was said where the page has no words for it', () => {
    const said = (output: string) => note(failed(output))?.text;
    expect(said('Not switched: the moon is full.')).toBe('Not switched: the moon is full.');
    expect(said(' Claude Manager is not running.\n')).toBe('Claude Manager is not running.');
  });

  it('is that those asked still switch where the turn was stopped over it, and no failure', () => {
    for (const state of ['error', 'stopped'] as const) {
      const item = call({ state, input: THREE, output: CUT_SHORT });
      expect(switchSentence(item, false, t)).toBe('要求把 3 段子对话换成 Opus · Extra');
      const words = LANGUAGES.map((language) => note(item, language));
      expect(words[LANGUAGES.indexOf('zh-CN')]).toEqual({
        text: '这一轮停下时还没等到全部回答，已经问到的会照样换',
        isBad: false,
      });
      expect(new Set(words.map((each) => each?.text)).size).toBe(LANGUAGES.length);
      expect([isFailed(item), isStopped(item)]).toEqual([false, true]);
    }
  });

  it('is that nobody can tell where no answer came', () => {
    const unknown = { text: '没等到结果，有几段可能已经换了', isBad: false };
    expect(note(call({ state: 'stopped' }))).toEqual(unknown);
    expect(note(call({ state: 'stopped', output: 'Interrupted' }))).toEqual(unknown);
    expect(note(call())).toEqual(unknown);
    expect(note(failed(''))).toEqual(unknown);
    expect(note(failed('The Claude Manager chat view could not be reached.'))).toEqual(unknown);
  });

  it('is the reason they share, once, and nothing where they differ', () => {
    expect(note(done([3, NO_FAST]))).toEqual({
      text: '那边开着快速模式，这个模型没有',
      isBad: true,
    });
    expect(note(done([2, CLOSED]))?.text).toBe('没开着');
    expect(note(done([1, NO_FAST], [1, NOT_OFFERED]))).toBeNull();
  });

  it('is nothing where the line says it all, or an answer does not read', () => {
    expect(note(done([1, SWITCHED], [1, NO_FAST]))).toBeNull();
    expect(note(call({ state: 'running' }))).toBeNull();
    expect(note(call({ output: 'All done.' }))).toBeNull();
  });
});
