import { describe, expect, it } from 'vitest';
import type { DesktopTask, ChatItem as WireItem } from '@/gen/proto';
import type { ChatItem, ToolItem } from '../chatModel';
import { callEnd } from '../runs/callKinds';
import type { TaskResultItem } from '../tasks/taskModel';
import { isFailed } from '../toolActivity';
import { toChatItems } from '../viewer/toChatItems';
import { groupRows, type Row } from './rows';

const MOVED = (task: string, name = 'run') =>
  `MCP tool "host/${name}" is still running after 120s. It was moved to the background as task ${task} and keeps running.`;

const host = (id: string, command: string, task: string, name = 'run'): ToolItem => ({
  kind: 'tool',
  id,
  tool: `mcp__host__${name}`,
  input: { command },
  state: 'done',
  output: MOVED(task, name),
  startedAt: 1000,
  endedAt: 121_000,
});

/** What the CLI says once it is over: it knows the task by its own id only, whatever it ran. */
const ended = (taskId: string, over: Partial<TaskResultItem> = {}): TaskResultItem => ({
  kind: 'task_result',
  id: `end-${taskId}`,
  taskId,
  taskKind: 'other',
  title: `MCP task ${taskId} (host/run) completed.`,
  state: 'done',
  summary: `MCP task ${taskId} (host/run) completed.`,
  durationMs: null,
  endedAt: 191_000,
  ...over,
});

/** What the CLI gives in place of an answer that costs too much to read. */
const NOT_GIVEN =
  'Error: result (48,038 characters across 1,511 lines) exceeds maximum allowed tokens. Output has been saved to /home/me/.claude/projects/-work/s1/tool-results/mcp-host-run-a.txt.\nFormat: Plain text\n- If you cannot read the file (file not found), STOP retrying.';

const words: ChatItem = { kind: 'assistant', id: 'a', text: 'Going on.' };
const callsOf = (rows: readonly Row[]) =>
  rows.flatMap((row) => (row.kind === 'tools' || row.kind === 'tasks' ? row.tools : []));
const endsOf = (rows: readonly Row[]) => rows.filter((row) => row.kind === 'task_result');

describe('a command on the computer that went on in the background', () => {
  it('says on its own line how it ended, and by name on the row where it did', () => {
    const output = 'exit code 101 · 190.00 s\nstderr:\nerror[E0308]: mismatched types';
    const rows = groupRows([
      host('c1', 'cargo build --release', 'k1'),
      host('c2', 'pnpm install', 'k2'),
      words,
      ended('k1', { output }),
    ]);
    const [build, install] = callsOf(rows);
    // Completed, says the CLI: only the command's own words tell that it failed.
    expect(build).toMatchObject({ output, state: 'done', endedAt: 191_000, isBack: true });
    expect(build && isFailed(build)).toBe(true);
    expect(install).toMatchObject({ output: MOVED('k2') });
    expect(install).not.toHaveProperty('isBack');
    expect(endsOf(rows)).toMatchObject([
      {
        title: 'cargo build',
        taskKind: 'shell',
        state: 'failed',
        exitCode: 101,
        durationMs: 190_000,
      },
    ]);
  });

  it.each([
    ['are not here', undefined],
    ['were too many to give', NOT_GIVEN],
  ])('is over, and nothing claims how, where the words that tell %s', (_, output) => {
    const end = ended('k1', output === undefined ? {} : { output });
    const rows = groupRows([host('c1', 'cargo build', 'k1'), words, end]);
    const [build] = callsOf(rows);
    expect(build).toMatchObject({
      output: output ?? MOVED('k1'),
      endedAt: 191_000,
      isBack: true,
    });
    // Completed is what the CLI calls a failed one too.
    expect(build && callEnd(build)).toBe('ended');
    expect(endsOf(rows)).toEqual([]);
    expect(endsOf(groupRows([words, end]))).toEqual([]);
  });

  it('was stopped, or never got going, as the CLI says', () => {
    const stopped = groupRows([
      host('c1', 'cargo build', 'k1'),
      ended('k1', { state: 'stopped', summary: '' }),
    ]);
    expect(callsOf(stopped)[0]).toMatchObject({ state: 'stopped', output: '' });
    expect(endsOf(stopped)).toMatchObject([{ title: 'cargo build', state: 'stopped' }]);
    const summary = 'MCP task k1 (host/run) failed: the server went away';
    const failed = groupRows([
      host('c1', 'cargo build', 'k1'),
      ended('k1', { state: 'failed', summary }),
    ]);
    expect(callsOf(failed)[0]).toMatchObject({ state: 'error', output: summary });
    expect(endsOf(failed)).toMatchObject([{ state: 'failed' }]);
  });

  it('that only waited its turn has begun, not ended: no row says it is over', () => {
    const output = 'started job j3 (pid 12); read its output with job_read';
    const look: ToolItem = {
      ...host('c2', '', ''),
      tool: 'mcp__host__job_read',
      input: { job: 'j3' },
      output: 'job j3: running · next offset 9',
    };
    const rows = groupRows([
      host('c1', 'cargo test', 'k1', 'job_start'),
      words,
      ended('k1', { output }),
      look,
    ]);
    expect(endsOf(rows)).toEqual([]);
    const looks = rows.findLast((row) => row.kind === 'tools');
    expect(looks?.kind === 'tools' && looks.jobs?.get('j3')).toBe('cargo test');
  });

  it('that only waited its turn stays begun where its own words are not here', () => {
    const start = host('c1', 'cargo clippy', 'k1', 'job_start');
    const title = 'MCP task k1 (host/job_start) completed.';
    const rows = groupRows([start, words, ended('k1', { title })]);
    expect(callsOf(rows)[0]).toBe(start);
    expect(endsOf(rows)).toEqual([]);
    const refused = ended('k1', { title, state: 'failed' });
    expect(callsOf(groupRows([start, words, refused]))[0]).toMatchObject({ state: 'error' });
  });

  it('is told by its tool where the command is not here, not by a sentence with an id in it', () => {
    const output = 'exit code 2 · 130.00 s';
    expect(endsOf(groupRows([ended('k1', { output })]))).toMatchObject([
      { title: 'host · run', state: 'failed', exitCode: 2 },
    ]);
    for (const cut of ['killed by signal 9 · 3.00 s', 'timed out after 600 s; it was stopped']) {
      const [row] = endsOf(groupRows([ended('k1', { output: cut })]));
      expect(row).toMatchObject({ title: 'host · run', state: 'failed' });
      expect(row).not.toHaveProperty('exitCode');
    }
    const scan = ended('k2', { title: 'MCP task k2 (files/scan) completed.' });
    expect(endsOf(groupRows([scan]))).toMatchObject([{ title: 'files · scan', state: 'done' }]);
    const agent = ended('k3', {
      title: '整理測試',
      summary: 'Agent "整理測試" completed',
      taskKind: 'agent',
    });
    expect(endsOf(groupRows([agent]))[0]).toBe(agent);
  });

  it('is told by what it ran, and as the computer judged it, where only that knows the command', () => {
    const command = (title: string, over: Partial<TaskResultItem> = {}) =>
      endsOf(groupRows([ended('k1', { title, ...over })]));
    expect(command('cargo build --release', { state: 'failed' })).toMatchObject([
      { title: 'cargo build', taskKind: 'shell', state: 'failed' },
    ]);
    // Found nothing: the computer read the whole command, and says it is done.
    const none = { output: 'exit code 1 · 130.00 s' };
    expect(command('grep -rn token src', none)).toMatchObject([{ state: 'done', exitCode: 1 }]);
    expect(command('grep -rn token src')).toMatchObject([{ taskKind: 'shell', state: 'done' }]);
    // Another computer's older version says done of one that failed.
    const failed = { output: 'exit code 2 · 130.00 s' };
    expect(command('cargo build', failed)).toMatchObject([{ state: 'failed', exitCode: 2 }]);
  });

  it('is told by no half of a word where only the start of what it ran is known', () => {
    const named = (title: string) => endsOf(groupRows([ended('k1', { title })]))[0]?.title;
    const cut = (command: string) => command.slice(0, 200);
    expect(named('cd /w/app && cargo test --workspace')).toBe('cargo test');
    const long = `-p ${'crate '.repeat(40)}`;
    expect(named(cut(`cd /w/app && cargo test ${long}`))).toBe('cargo test…');
    // Nothing yet of what it does, or no more than a look around before it.
    for (const start of ['export CI=1; L=', 'uptime; L=']) {
      const line = cut(`${start}/w/${'logs/'.repeat(60)}a.log; ./check.sh web`);
      expect(named(line)).toBe(`${line}…`);
    }
  });

  it('has no row where nobody can say how it ended', () => {
    expect(endsOf(groupRows([ended('k1', { title: 'cargo build', isUntold: true })]))).toEqual([]);
    const both = 'pnpm test && grep x log';
    const output = 'exit code 1 · 130.00 s';
    const rows = groupRows([host('c1', both, 'k1'), ended('k1', { output, isUntold: true })]);
    const [call] = callsOf(rows);
    expect(call && callEnd(call)).toBe('ended');
    expect(call).toMatchObject({ output });
    expect(endsOf(rows)).toEqual([]);
  });

  it('that only waited its turn has no row either where the call is not here', () => {
    const title = 'MCP task k1 (host/job_start) completed.';
    expect(endsOf(groupRows([ended('k1', { title })]))).toEqual([]);
    // It never began: that is worth a row.
    const refused = ended('k1', { title: title.replace('completed', 'failed'), state: 'failed' });
    expect(endsOf(groupRows([refused]))).toMatchObject([
      { title: 'host · job_start', state: 'failed' },
    ]);
  });

  it('stays the very same call and row while nothing new is said of it', () => {
    const items = [host('c1', 'cargo build', 'k1'), ended('k1', { output: 'exit code 0 · 1 s' })];
    const [first, again] = [groupRows(items), groupRows([...items, words])];
    expect(callsOf(again)[0]).toBe(callsOf(first)[0]);
    expect(endsOf(again)[0]).toBe(endsOf(first)[0]);
    // The desktop's frames make the row's item anew with the same words in it.
    const frame = groupRows(items.map((item) => (item.kind === 'tool' ? item : { ...item })));
    expect(callsOf(frame)[0]).toBe(callsOf(first)[0]);
  });
});

describe('a command on the computer, read from the record', () => {
  // The record's reader puts what a command gave back in the end in place of the CLI's first word.
  const call = (output: string, name = 'run'): ToolItem => ({
    ...host('c-t1', 'cargo build', 'k1', name),
    output,
    endedAt: undefined,
  });

  it('is told as it was while it was live', () => {
    const output = 'exit code 101 · 190.00 s\nstderr:\nerror: no';
    // The record's reader goes by the exit code too.
    const end = ended('t1', { title: 'cargo build', state: 'failed' });
    const rows = groupRows([call(output), words, end]);
    expect(callsOf(rows)[0]).toMatchObject({ output, endedAt: 191_000, isBack: true });
    expect(endsOf(rows)).toMatchObject([
      { title: 'cargo build', taskKind: 'shell', state: 'failed', exitCode: 101 },
    ]);
  });

  it('is told so with the line breaks the record has around its answer', () => {
    for (const [answer, end] of [
      ['exit code 0 · 190.00 s', 'done'],
      ['exit code 101 · 190.00 s\nstderr:\nerror: no', 'failed'],
      [NOT_GIVEN, 'ended'],
    ] as const) {
      const rows = groupRows([call(`\n${answer}\n\n`), words, ended('t1')]);
      const [build] = callsOf(rows);
      expect(build && callEnd(build)).toBe(end);
      expect(build?.output).toBe(answer);
      expect(endsOf(rows)).toHaveLength(end === 'ended' ? 0 : 1);
    }
  });

  it('that found nothing is no failure, whatever the record makes of it', () => {
    const search = { ...call('exit code 1 · 130.00 s'), input: { command: 'grep -rn token src' } };
    const rows = groupRows([search, words, ended('t1', { state: 'failed' })]);
    const [found] = callsOf(rows);
    expect(found && isFailed(found)).toBe(false);
    expect(endsOf(rows)).toMatchObject([{ state: 'done', exitCode: 1 }]);
  });

  it('is over, and nothing claims how, where its answer was too long to give', () => {
    const rows = groupRows([call(NOT_GIVEN), words, ended('t1')]);
    const [build] = callsOf(rows);
    expect(build).toMatchObject({ output: NOT_GIVEN, endedAt: 191_000, isBack: true });
    expect(build && callEnd(build)).toBe('ended');
    expect(endsOf(rows)).toEqual([]);
  });

  it('that only waited its turn has no row that says it is over', () => {
    const output = 'started job j3 (pid 12); read its output with job_read';
    const rows = groupRows([call(output, 'job_start'), words, ended('t1')]);
    expect(endsOf(rows)).toEqual([]);
  });
});

describe('a command in the account’s own Linux, read from the record', () => {
  const LEFT =
    'step 1\nCommand did not complete within its 5s timeout and was moved to the background (ID: b1). Output is being written to: /tmp/b1.output.';
  const call: ToolItem = { ...host('c-t1', 'pnpm test', ''), tool: 'Bash', output: LEFT };
  const over = (state: TaskResultItem['state'], summary = '') =>
    ended('t1', { state, summary, title: 'pnpm test' });

  it('keeps what it had written, without the CLI’s word that it was moved', () => {
    const [done] = callsOf(groupRows([call, over('done')]));
    expect(done).toMatchObject({ state: 'done', output: 'step 1', isBack: true });
    const summary = 'Background command "Run the tests" failed with exit code 5';
    const [failed] = callsOf(groupRows([call, over('failed', summary)]));
    expect(failed).toMatchObject({ state: 'error', output: `step 1\n${summary}` });
  });

  it('has a row that says what it was: a command, or a subagent', () => {
    const [row] = endsOf(groupRows([call, over('failed')]));
    expect(row).toEqual({ ...over('failed'), taskKind: 'shell' });
    const agent = { ...call, tool: 'Agent', input: { description: 'Look into it' }, output: '' };
    const rows = groupRows([agent, over('done')]);
    expect(endsOf(rows)).toEqual([{ ...over('done'), taskKind: 'agent' }]);
    expect(callsOf(rows)[0]).toBe(agent);
  });
});

describe('a command of a past session, which has the word on its end with the call', () => {
  const past = (tool: string, output: string, status: string, summary = ''): ToolItem => ({
    kind: 'tool',
    id: 'history-1',
    tool,
    input: { command: 'pnpm test' },
    state: 'done',
    output,
    ended: { status, summary },
  });
  const shown = (call: ToolItem) => callsOf(groupRows([call, words]))[0];

  it('says how it went, as the same conversation does once it is taken up', () => {
    const answered = past(
      'mcp__host__run',
      '\nexit code 101 · 3.00 s\nstdout:\nboom\n',
      'completed',
    );
    const failed = shown(answered);
    expect(failed).toMatchObject({ output: 'exit code 101 · 3.00 s\nstdout:\nboom', isBack: true });
    expect(failed && isFailed(failed)).toBe(true);
    const lost = shown(past('mcp__host__run', NOT_GIVEN, 'completed'));
    expect(lost && callEnd(lost)).toBe('ended');
    const summary = 'Background command "pnpm test" failed with exit code 2';
    const left =
      'Command running in background with ID: b1. Output is being written to: /tmp/b1.output';
    expect(shown(past('Bash', left, 'failed', summary))).toMatchObject({
      state: 'error',
      output: summary,
    });
    expect(shown(past('Bash', left, 'killed'))).toMatchObject({ state: 'stopped', output: '' });
    const begun = past('mcp__host__job_start', '\nstarted job j2 (pid 9)\n', 'completed');
    expect(shown(begun)).toMatchObject({ state: 'done', output: 'started job j2 (pid 9)' });
  });

  it('leaves any other call as it is', () => {
    const agent = past('Agent', 'the report', 'completed');
    expect(shown(agent)).toBe(agent);
  });
});

describe('what the desktop has of a task that ended', () => {
  const body = { kind: 'taskResult', task: 'k1', title: 'host/run', state: 'done', summary: '' };
  const at = '2026-03-02T10:00:00Z';
  const entry = {
    item: { id: 'r', order: 1, at, body } as WireItem,
    asOf: 1,
    endedAt: null,
    place: 1,
  };
  const items = (tasks: ReadonlyMap<string, DesktopTask>) =>
    toChatItems([entry], { words: {} as never, tasks, cards: new Map(), imageUrl: () => null });

  it('says apart that nobody can tell how it ended', () => {
    const untold = { ...entry, item: { ...entry.item, body: { ...body, state: 'unknown' } } };
    const context = {
      words: {} as never,
      tasks: new Map(),
      cards: new Map(),
      imageUrl: () => null,
    };
    const [item] = toChatItems([untold as typeof entry], context);
    expect(item).toMatchObject({ kind: 'task_result', state: 'done', isUntold: true });
    expect(items(new Map())[0]).not.toHaveProperty('isUntold');
  });

  it('comes with its row: what it gave back, and when it was over', () => {
    const task = { id: 'k1', state: 'done', result: 'exit code 3 · 1 s', endedAt: at };
    const tasks = new Map([['k1', task as unknown as DesktopTask]]);
    const ends = { kind: 'task_result', taskId: 'k1', endedAt: Date.parse(at) };
    expect(items(tasks)).toEqual([expect.objectContaining({ ...ends, output: task.result })]);
    expect(items(new Map())).toEqual([expect.objectContaining(ends)]);
    expect(items(new Map())[0]).not.toHaveProperty('output');
  });
});
