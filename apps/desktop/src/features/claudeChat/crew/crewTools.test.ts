import { beforeAll, describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import type { ChatItem, ToolItem } from '../chatModel';
import { groupRows } from '../transcript/rows';
import {
  answerWent,
  crewToolOf,
  landedAs,
  lineupOfCall,
  mergedTasks,
  refusalIn,
  startedTasks,
  titleInAnswer,
  updatedTask,
} from './crewTools';
import { crewStepTitle } from './crewWords';

function tool(name: string, patch: Partial<ToolItem> = {}): ToolItem {
  return {
    kind: 'tool',
    id: `call-${name}`,
    tool: `mcp__crew__${name}`,
    input: {},
    output: '',
    state: 'done',
    ...patch,
  } as ToolItem;
}

const t = i18n.t.bind(i18n);

beforeAll(async () => {
  await i18n.changeLanguage('zh-TW');
});

describe('a crew call', () => {
  it('is known by its name, whichever way its conversation reached the tools', () => {
    expect(crewToolOf('mcp__crew__start')).toBe('start');
    expect(crewToolOf('mcp__plugin_cm-desktop_crew__merge')).toBe('merge');
    expect(crewToolOf('mcp__crew__brand_new')).toBe('unknown');
    expect(crewToolOf('mcp__team__delegate')).toBeNull();
    expect(crewToolOf('Bash')).toBeNull();
  });

  it('reads the tasks it handed out, and the ones it did not', () => {
    const input = {
      tasks: [
        { title: '登入頁', member: '前端' },
        { title: '權杖', member: '後端' },
      ],
    };
    expect(startedTasks(tool('start', { input, state: 'running' }))).toEqual([
      { id: null, title: '登入頁', member: '前端', problem: null },
      { id: null, title: '權杖', member: '後端', problem: null },
    ]);
    const output = JSON.stringify({ tasks: [{ id: 't00001' }, { error: '沒有這位成員' }] });
    expect(startedTasks(tool('start', { input, output }))).toEqual([
      { id: 't00001', title: '登入頁', member: '前端', problem: null },
      { id: null, title: '權杖', member: '後端', problem: '沒有這位成員' },
    ]);
  });

  it('reads what a merge did to each task', () => {
    const output = JSON.stringify({
      results: [
        { task: { id: 't00001', title: '登入頁' }, result: 'merged' },
        { task: 't00002', result: 'conflict', files: ['a.rs', 7] },
        { task: 't00003', result: 'made up' },
      ],
    });
    expect(mergedTasks(tool('merge', { output }))).toEqual([
      { id: 't00001', title: '登入頁', result: 'merged', files: [], reason: '' },
      { id: 't00002', title: '', result: 'conflict', files: ['a.rs'], reason: '' },
    ]);
    expect(mergedTasks(tool('merge', { output: 'not JSON' }))).toEqual([]);
  });

  it('keeps what its own answer called a task', () => {
    const task = { id: 't00001', title: '登入「新」頁', state: 'closed' };
    const named = (output: string, patch: Partial<ToolItem> = {}) =>
      titleInAnswer(tool('send', { output, ...patch }), 't00001');
    const whole = JSON.stringify({ next: 'x', sent: 'resumes', task });
    expect(named(whole)).toBe('登入「新」頁');
    expect(named(JSON.stringify({ results: [{ task, result: 'merged' }] }))).toBe('登入「新」頁');
    expect(named(JSON.stringify({ tasks: [{ id: 't00002', title: 'x' }, task] }))).toBe(
      '登入「新」頁',
    );
    // Cut short by the conversation.
    expect(
      named(`{"last_words":"…","task":{"id":"t00001","state":"done","title":"登入 \\"新\\" 頁"`),
    ).toBe('登入 "新" 頁');
    expect(named(whole, { state: 'error' })).toBeUndefined();
    expect(titleInAnswer(tool('send', { output: whole }), 't00009')).toBeUndefined();
    expect(titleInAnswer(tool('send', { output: whole }), '(t[')).toBeUndefined();
  });

  it('reads what an update changes, and leaves the rest', () => {
    const input = { task: 't00001', depends_on: ['t00002', 7], first: true };
    expect(updatedTask(tool('update', { input }))).toEqual({
      dependsOn: ['t00002'],
      uses: null,
      isFirst: true,
    });
    expect(updatedTask(tool('update', { input: 'no object' }))).toEqual({
      dependsOn: null,
      uses: null,
      isFirst: null,
    });
  });

  it('reads a landing and a lineup, or nothing', () => {
    const landed = tool('land', { output: '{"state":"landed","into":"main"}' });
    expect(landedAs(landed)).toEqual({ isLanded: true, into: 'main', problem: '' });
    expect(landedAs(tool('land', { output: 'ok' }))).toBeNull();
    const lineup = tool('propose_lineup', { output: '{"lineup":"l4k2az"}' });
    expect(lineupOfCall(lineup)).toBe('l4k2az');
    expect(lineupOfCall(tool('propose_lineup', { output: '{"lineup":"../x"}' }))).toBeNull();
  });

  it('that was turned down says why in its first line', () => {
    const refused = tool('start', { state: 'error', output: '{"error":"每分鐘 60 次\\n再試"}' });
    expect(refusalIn(refused)).toBe('每分鐘 60 次');
    expect(crewStepTitle(refused, false, t)).toBe('沒有成功：派出任務');
  });
});

describe('a crew call in words', () => {
  const titleOf = (id: string) => (id === 't00001' ? '登入頁' : undefined);

  it('names tasks by title, never by id, and never its own tool', () => {
    const words = (name: string, input: unknown) =>
      crewStepTitle(tool(name, { input }), false, t, titleOf);
    expect(words('stop', { task: 't00001' })).toBe('停下了「登入頁」');
    expect(words('send', { task: 't99999', text: 'hi' })).toBe('傳話給一個任務');
    expect(words('move', { task: 't00001', member: '前端' })).toBe('把「登入頁」交給前端');
    expect(words('update', { task: 't00001', first: true })).toBe('調整了「登入頁」要等什麼');
    expect(words('members', {})).toBe('看了成員');
    expect(words('notes', {})).toBe('看了專案手冊');
    expect(words('brand_new', { task: 't00001' })).toBe('安排了協作');
  });

  it('says an answer with no question open went as a message, or decided nothing', () => {
    const answered = (output: unknown) =>
      tool('answer', { input: { task: 't00001', answer: '8080' }, output: JSON.stringify(output) });
    const asMessage = answered({ answered: false, as: 'message', sent: 'next_step' });
    const nothing = answered({ answered: false, why: '…' });
    const plain = answered({ task: { id: 't00001' } });
    expect([asMessage, nothing, plain].map(answerWent)).toEqual(['message', 'nothing', 'answered']);
    expect(answerWent(tool('answer', { state: 'running' }))).toBe('answered');
    expect(crewStepTitle(asMessage, false, t, titleOf)).toBe('傳話給「登入頁」');
    expect(crewStepTitle(nothing, false, t, titleOf)).toBe('「登入頁」沒有待回答的問題');
    expect(crewStepTitle(plain, false, t, titleOf)).toBe('回答了「登入頁」');
    expect(refusalIn(asMessage)).toBeNull();
  });

  it('tells words left without waking a task from a message that wakes it', () => {
    const left = tool('send', { input: { task: 't00001', text: 'later', wake: false } });
    expect(crewStepTitle(left, false, t, titleOf)).toBe('留言給「登入頁」');
    expect(crewStepTitle(left, true, t, titleOf)).toBe('正在留言給「登入頁」');
    const sent = tool('send', { input: { task: 't00001', text: 'now', wake: true } });
    expect(crewStepTitle(sent, false, t, titleOf)).toBe('傳話給「登入頁」');
  });
});

describe('crew calls among the rows', () => {
  const items = [tool('members'), tool('tasks'), tool('start'), tool('read')] as ChatItem[];

  it('stand as cards or share a quiet line on the 協作 page', () => {
    expect(groupRows(items, true).map((row) => row.kind)).toEqual([
      'crewSteps',
      'crewCard',
      'crewSteps',
    ]);
  });

  it('are tools like any other elsewhere', () => {
    expect(groupRows(items).map((row) => row.kind)).toEqual(['tools']);
  });
});
