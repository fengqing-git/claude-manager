import { describe, expect, it } from 'vitest';
import { parseBridgeLine } from '../protocol';
import { nextDelivery, type Parcel } from './courier';
import {
  excerptOf,
  parentMessage,
  parseMessageRequest,
  parseStartRequest,
  REPORT_HEAD,
  reportMessage,
  titleLine,
} from './subSessionModel';
import { taskMessage } from './taskBrief';

const START = {
  title: 'Fix login',
  prompt: 'Fix it.',
  context: 'Read CLAUDE.md first.',
  worktree: false,
  folder: null,
};

describe('a start request from the guest', () => {
  it('is taken when it is in bounds', () => {
    expect(parseStartRequest({ ...START, isAsked: true })).toEqual({ ...START, isAsked: true });
    expect(parseStartRequest({ ...START, folder: '/work/app', worktree: true })).toEqual({
      ...START,
      folder: '/work/app',
      worktree: true,
      isAsked: false,
    });
    // A guest that gave no background starts it without one.
    const { context: _none, ...bare } = START;
    expect(parseStartRequest(bare)).toEqual({ ...START, context: '', isAsked: false });
  });

  it('is refused when anything is out of bounds', () => {
    for (const bad of [
      null,
      'Fix login',
      { ...START, title: '   ' },
      { ...START, title: 7 },
      { ...START, prompt: '' },
      { ...START, prompt: 'x'.repeat(20_001) },
      { ...START, context: 'x'.repeat(20_001) },
      { ...START, context: ['x'] },
      { ...START, folder: 'relative' },
      { ...START, folder: '/work/../etc' },
      { ...START, folder: '/work/\u0007' },
      { ...START, folder: `/${'d'.repeat(4096)}` },
    ]) {
      expect(parseStartRequest(bad), JSON.stringify(bad)?.slice(0, 80)).toBeNull();
    }
  });

  it('has a one-line title the box would never act on', () => {
    expect(titleLine('/clear\nnow')).toBe('clear now');
    expect(titleLine('  !! # @src/a.rs fix ')).toBe('src/a.rs fix');
    expect(titleLine('x'.repeat(200))).toHaveLength(80);
    expect(titleLine('///')).toBeNull();
  });

  it('names one of the conversation’s tabs in a message request', () => {
    expect(parseMessageRequest({ session: 'tab-a1', message: 'Hi' })).toEqual({
      session: 'tab-a1',
      message: 'Hi',
    });
    expect(parseMessageRequest({ session: '../x', message: 'Hi' })).toBeNull();
    expect(parseMessageRequest({ session: 'tab-a1', message: ' ' })).toBeNull();
  });
});

describe('what the app writes into a conversation', () => {
  it('opens a sub-session with its title, so the conversation goes by it', () => {
    const text = taskMessage(
      { title: 'Fix login', prompt: 'Read @src/auth.rs.', context: '' },
      'Main',
    );
    expect(text.split('\n')[0]).toBe('Fix login');
    expect(text).toContain('Read ＠src/auth.rs.');
    expect(text).toContain('started from the conversation "Main"');
  });

  it('reports each sub-session’s last reply, quoted, and the start and end of a long one', () => {
    const text = reportMessage([
      { id: 'tab-1', title: 'A', outcome: 'answer', reply: 'Done.\n\nSee @notes.md' },
      { id: 'tab-2', title: 'B', outcome: 'error', reply: '' },
    ]);
    expect(text).toBe(
      `${REPORT_HEAD}\n\n"A" (id tab-1) finished a turn. Its last reply:\n> Done.\n>\n> See ＠notes.md` +
        '\n\n"B" (id tab-2) stopped with an error.',
    );
    const long = `${'a'.repeat(700)}${'b'.repeat(700)}`;
    expect(excerptOf(long)).toBe(`${'a'.repeat(300)}\n…\n${'b'.repeat(600)}`);
  });

  it('says a parent’s message is from the parent', () => {
    expect(parentMessage('Main', ' Also @x ')).toBe(
      '[Message from the conversation that started this one, "Main"]\n\nAlso ＠x',
    );
  });

  it('never opens with what the box would act on', () => {
    const texts = [
      taskMessage({ title: titleLine('/login') ?? '', prompt: '/logout', context: '/c' }, '/x'),
      reportMessage([{ id: 't', title: '/x', outcome: 'other', reply: '/y' }]),
      parentMessage('/x', '/y'),
    ];
    for (const text of texts) expect(text).not.toMatch(/^\s*[/!#]/);
  });
});

describe('the courier', () => {
  const report = (id: string): Parcel => ({
    kind: 'report',
    report: { id, title: id, outcome: 'answer', reply: `from ${id}` },
  });

  it('sends the reports that wait together as one message, and a message alone', () => {
    const parcels: Parcel[] = [report('a'), report('b'), { kind: 'message', text: 'hi' }];
    const first = nextDelivery(parcels);
    expect(first?.count).toBe(2);
    expect(first?.text).toContain('(id a)');
    expect(first?.text).toContain('(id b)');
    expect(nextDelivery(parcels.slice(2))).toEqual({ text: 'hi', count: 1 });
    expect(nextDelivery([])).toBeNull();
  });
});

describe('the wire', () => {
  it('takes the app’s own requests apart from the cards', () => {
    const line = (kind: string) =>
      parseBridgeLine(JSON.stringify({ type: 'permission', id: '3', kind, tool: 't', input: {} }));
    expect(line('sessions')).toEqual({ type: 'app_request', id: '3', kind: 'sessions', input: {} });
    expect(line('session_message')).toMatchObject({ type: 'app_request' });
    expect(line('session')).toMatchObject({ type: 'permission', kind: 'session' });
    expect(line('anything')).toMatchObject({ type: 'permission', kind: 'permission' });
  });
});
