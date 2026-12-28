import { beforeAll, describe, expect, it } from 'vitest';
import { i18n, LANGUAGES } from '@/i18n';
import type { ChatItem, ToolItem } from '../chatModel';
import { splitStretches } from '../runs/stretches';
import { innerTitle, stretchCount, stretchDetail, stretchTitle } from '../runs/stretchWords';
import { toolTitle } from '../toolActivity';
import { askedBefore } from './memberCalls';

const t = i18n.t.bind(i18n);
let calls = 0;

function call(name: string, input: object, patch: Partial<ToolItem> = {}): ToolItem {
  calls += 1;
  return {
    kind: 'tool',
    id: `call-${calls}`,
    tool: `mcp__task__${name}`,
    input,
    output: '',
    state: 'done',
    ...patch,
  };
}

const board = (input: object, patch?: Partial<ToolItem>) => call('board', input, patch);
/** What the daemon answered a call with, and how it refuses one. */
const answered = (answer: object) => ({ output: JSON.stringify(answer) });
const refused = { ...answered({ error: 'the note is empty' }), state: 'error' } as const;
const running = { state: 'running' } as const;
const title = (tool: ToolItem) => toolTitle(tool, tool.state === 'running', t);

const reached = (...names: string[]) =>
  answered({ posted: 'p1', reached: names.map((to) => ({ to })) });
const read = board({ op: 'read' });
const asked = board({ op: 'post', kind: 'question', to: ['t00003'], text: 'x' }, reached('後端'));

function line(...tools: ToolItem[]) {
  const [first, ...others] = splitStretches(tools);
  if (first?.kind !== 'stretch' || others.length > 0) throw new Error('not one line');
  return first;
}

describe('a member on the board', () => {
  beforeAll(async () => {
    await i18n.changeLanguage('zh-TW');
  });

  it('says whether it read the board or wrote on it, and to whom', () => {
    expect(title(read)).toBe('看了討論板');
    expect(title(board({ op: 'peers' }))).toBe('看了討論板');
    expect(title(asked)).toBe('在討論板問了「後端」');
    expect(title(board({ op: 'post', kind: 'answer', thread: 'h1abc', text: 'x' }))).toBe(
      '在討論板回覆了',
    );
    expect(title(board({ op: 'post', kind: 'warning', text: 'x' }, reached('前端')))).toBe(
      '在討論板提醒了 1 個任務',
    );
    expect(title(board({ op: 'post', kind: 'claim', paths: ['src'] }))).toBe(
      '在討論板認領了要改的檔案',
    );
  });

  it('knows 駕駛員 among those a post reached, who is no task', () => {
    const post = (kind: string, to: string[], ...names: string[]) =>
      title(board({ op: 'post', kind, to, text: 'x' }, reached(...names)));
    expect(post('question', ['lead'], 'pilot')).toBe('在討論板問了「駕駛員」');
    // The one asked has stopped: the daemon names it too, and the question went to 駕駛員.
    expect(post('question', ['t00003'], '後端', 'pilot')).toBe('在討論板問了「駕駛員」');
    expect(post('warning', ['lead', 't00003'], '後端', 'pilot')).toBe('在討論板提醒了 1 個任務');
    expect(post('warning', ['lead'], 'pilot')).toBe('在討論板發了警示');
  });

  it('says so of one under way, and never that one that sent nothing did', () => {
    const claiming = board({ op: 'post', kind: 'claim', paths: ['src'] }, running);
    expect(title(claiming)).toBe('正在討論板認領檔案');
    const failed = board({ op: 'post', kind: 'answer', text: 'x' }, refused);
    expect(title(failed)).toBe('沒有成功：討論板的操作');
    const again = board({ op: 'post', kind: 'warning', text: 'x' }, answered({ posted: false }));
    expect(title(again)).toBe('同樣的話 30 分鐘內貼過，沒有再送');
  });

  it('shares one line that tells both, what a teammate got first', () => {
    const both = line(read, asked, board({ op: 'read' }));
    expect(stretchTitle(both, t)).toBe('在討論板問了「後端」、看了討論板');
    expect(stretchCount(both, t)).toBe('3 次');
    expect([0, 1].map((at) => innerTitle(both, at, t))).toEqual([
      '看了討論板',
      '在討論板問了「後端」',
    ]);
    expect(stretchDetail(line(asked, board({ op: 'read' }, running)), t).text).toBe('正在看討論板');
  });
});

describe('a member with its other tools', () => {
  const OTHERS = ['report', 'ask', 'wait', 'job', 'note', 'machines'];
  /** 15:20 today, on this computer's clock. */
  const until = new Date(new Date().setHours(15, 20, 0, 0)).toISOString();

  beforeAll(async () => {
    await i18n.changeLanguage('zh-TW');
  });

  it('says what it did', () => {
    const report = { standing: 'done', conclusion: 'The form is fixed' };
    expect(title(call('report', report, answered({ received: true })))).toBe('回報了');
    expect(title(call('note', { text: '登入頁改好了，\n接著跑測試' }))).toBe(
      '記了一筆：登入頁改好了，接著跑測試',
    );
    expect(title(call('job', { op: 'start', command: 'pnpm test' }))).toBe('開始執行 pnpm test');
    expect(title(call('job', {}, answered({ jobs: [] })))).toBe('看了背景作業');
    expect(title(call('job', { op: 'stop', id: 'j1' }))).toBe('停下了背景作業');
    expect(title(call('machines', {}))).toBe('看了建置名額和機器');
  });

  it('says whom it asked, and whether for words or for a command', () => {
    const question = 'Which one first?';
    const command = 'pnpm publish';
    expect(title(call('ask', { question }))).toBe('問了駕駛員');
    expect(title(call('ask', { question, to: 'you' }))).toBe('問了你');
    expect(title(call('ask', { question, command, to: 'lead' }))).toBe('請駕駛員核准一條指令');
    expect(title(call('ask', { question, command, to: 'you' }))).toBe('請你核准一條指令');
    const before = answered({ asked: false, approved: command });
    expect(title(call('ask', { question, command }, before))).toBe('這條指令先前就核准過了');
  });

  it('says what it waits for, a file by its name alone', () => {
    expect(title(call('wait', { at: until }))).toBe('等到 15:20');
    expect(title(call('wait', { after_minutes: 20 }, answered({ until })))).toBe('等到 15:20');
    expect(title(call('wait', { file: '/Users/me/app/report.md' }))).toBe('等 report.md 出現');
    const files = ['/Users/me/app/a.md', '/Users/me/app/b.md', '/Users/me/app/c.md'];
    expect(title(call('wait', { files }))).toBe('等 a.md 或另外 2 個檔案出現');
    const log = { log: '/Users/me/app/build.log', contains: 'built in' };
    expect(title(call('wait', log))).toBe('等 build.log 出現「built in」');
    expect(title(call('wait', { pid: 4242 }))).toBe('等一個程式跑完');
    expect(title(call('wait', { job: 'j1' }))).toBe('等背景作業跑完');
    expect(title(call('wait', { answer: 'h1abc' }))).toBe('等回覆');
  });

  it('waits for nothing that is there already, and for no time that cannot be read', () => {
    const file = { file: '/Users/me/app/report.md' };
    expect(title(call('wait', file, answered({ met: true })))).toBe('要等的事已經發生了');
    const reply = call('wait', { answer: 'h1abc' }, answered({ answered: true }));
    expect(title(reply)).toBe('要等的事已經發生了');
    expect(title(call('wait', { at: 'tomorrow' }))).toBe('設好了要等的事');
    expect(title(call('wait', { after_minutes: 20 }))).toBe('設好了要等的事');
  });

  it('says so of each under way, and of each the daemon refused', () => {
    const told = OTHERS.map((name) => [running, refused].map((how) => title(call(name, {}, how))));
    expect(told).toEqual([
      ['正在回報', '沒有成功：回報'],
      ['正在問駕駛員', '沒有成功：提問'],
      ['正在設定要等的事', '沒有成功：設定要等的事'],
      ['正在看背景作業', '沒有成功：背景作業的操作'],
      ['正在記一筆', '沒有成功：記一筆'],
      ['正在看建置名額和機器', '沒有成功：查看建置名額和機器'],
    ]);
  });

  it('shares one line that keeps its words as more join, and each says its own inside', () => {
    const notes = line(call('note', { text: '改好了' }), call('note', { text: '跑測試' }));
    expect(stretchTitle(notes, t)).toBe('記了一筆');
    expect(stretchCount(notes, t)).toBe('2 次');
    expect(innerTitle(notes, 1, t)).toBe('記了一筆：跑測試');
    const jobs = ['pnpm test', 'pnpm build'].map((command) => call('job', { command }));
    expect(stretchTitle(line(...jobs, call('job', {})), t)).toBe('啟動了背景作業、看了背景作業');
    const next = line(call('note', { text: '改好了' }), call('note', { text: 'x' }, running));
    expect(stretchDetail(next, t).text).toBe('正在記一筆');
  });

  it('tells what did not go through last, not as if all after it had failed too', () => {
    const notes = line(call('note', { text: '' }, refused), call('note', { text: '改好了' }));
    expect(stretchTitle(notes, t)).toBe('記了一筆、沒有成功：記一筆');
  });

  it('has words of its own for each in every language, never the tool’s name', () => {
    const states = ['running', 'done', 'error', 'stopped'] as const;
    const each = OTHERS.flatMap((name) => states.map((state) => call(name, {}, { state })));
    for (const language of LANGUAGES) {
      for (const item of each) {
        const words = toolTitle(item, item.state === 'running', i18n.getFixedT(language));
        // A word that is missing would be told by its key.
        expect(words, `${language} ${item.tool}`).not.toMatch(/task|_|chat\.|crew\./);
      }
    }
  });
});

it('gives the commands a member asked to run, up to where it is asked', () => {
  const command = 'cd web\n\npnpm publish';
  const said: ChatItem = { kind: 'user', id: 'yes', text: '好', images: [] };
  const items: ChatItem[] = [
    call('ask', { question: 'Which one first?' }),
    call('ask', { question: 'May I?', command }),
    call('job', { op: 'start', command: 'pnpm test' }),
    call('ask', { question: 'And this?', command: 'git push' }, refused),
    { ...call('ask', { command: 'rm -rf build' }), tool: 'mcp__other__ask' },
    said,
    call('ask', { question: 'Later', command: 'git fetch' }),
  ];
  expect(askedBefore(items, 'yes')).toEqual([command, 'git push']);
  expect(askedBefore(items, items[0]?.id ?? '')).toEqual([]);
});
