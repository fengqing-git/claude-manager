import { describe, expect, it } from 'vitest';
import type { ToolItem } from '../chatModel';
import {
  failuresOf,
  isJobGoing,
  type Stretch,
  type StretchPart,
  splitStretches,
  stretchEnd,
  type ThinkingEntry,
  timeFollowed,
  timeSpent,
} from './stretches';

function tool(
  id: string,
  name: string,
  input: unknown = {},
  overrides: Partial<ToolItem> = {},
): ToolItem {
  return { kind: 'tool', id, tool: name, input, state: 'done', output: '', ...overrides };
}

const bash = (id: string, command: string, overrides: Partial<ToolItem> = {}) =>
  tool(id, 'Bash', { command }, overrides);
const edit = (id: string, path: string) => tool(id, 'Edit', { file_path: path });
const host = (id: string, name: string, input: unknown, output = '') =>
  tool(id, `mcp__host__${name}`, input, { output });

function thinking(id: string): ThinkingEntry {
  return { kind: 'thinking', id, text: id, startedAt: 0, endedAt: 0 };
}

/** The first line of a run that does not begin with thinking. */
function firstLine(calls: readonly ToolItem[]): Stretch {
  const [line] = splitStretches(calls);
  if (line?.kind !== 'stretch') throw new Error('no line');
  return line;
}

/** `look:a,b` for a line and what is in it, `thinking:t`. */
const shape = (parts: readonly StretchPart[]) =>
  parts.map((part) =>
    part.kind === 'thinking'
      ? `thinking:${part.id}`
      : `${part.family}:${part.entries.map((entry) => entry.id).join(',')}`,
  );

describe('splitStretches', () => {
  it('lets the same kind of call share a line, and another kind start the next', () => {
    expect(
      shape(
        splitStretches([
          tool('r1', 'Read', { file_path: '/w/a.ts' }),
          bash('g1', 'git log --oneline'),
          bash('s1', 'grep -rn token src'),
          tool('w1', 'WebFetch', { url: 'https://example.com' }),
          edit('e1', '/w/a.ts'),
          edit('e2', '/w/b.ts'),
          bash('t1', 'pnpm vitest run a'),
          bash('t2', 'pnpm vitest run b'),
          bash('c1', 'pnpm typecheck'),
        ]),
      ),
    ).toEqual(['look:r1,g1,s1,w1', 'edit:e1,e2', 'command:t1,t2', 'command:c1']);
  });

  it('keeps what deletes, commits or decides on lines of their own', () => {
    expect(
      shape(
        splitStretches([
          bash('a', 'rm -rf dist'),
          bash('b', 'rm -rf out'),
          bash('c', 'git commit -m one'),
          bash('d', 'git push'),
          host('e', 'job_signal', { job: 'j1', signal: 'kill' }),
          tool('f', 'mcp__crew__stop', { task: 't00001' }),
        ]),
      ),
    ).toEqual(['alone:a', 'alone:b', 'alone:c', 'alone:d', 'alone:e', 'alone:f']);
  });

  it('keeps thinking between two of a kind in their line, and before a line outside it', () => {
    expect(
      shape(
        splitStretches([
          thinking('t0'),
          bash('a', 'pnpm vitest run a'),
          thinking('t1'),
          bash('b', 'pnpm vitest run b'),
          thinking('t2'),
          edit('c', '/w/a.ts'),
          thinking('t3'),
        ]),
      ),
    ).toEqual(['thinking:t0', 'command:a,t1,b', 'thinking:t2', 'edit:c,t3']);
  });

  it('tells a background command and every look at it as one line, named by what runs', () => {
    const parts = splitStretches([
      host('s', 'job_start', { command: 'cargo build --release' }, 'started job j7 (pid 1)'),
      host('q', 'build_queue', {}, 'Nothing waits.'),
      host('r1', 'job_read', { job: 'j7' }, 'job j7: running · next offset 10\nCompiling a'),
      host('r2', 'job_read', { job: 'j7' }, 'job j7: running · next offset 20\nCompiling b'),
      host('s2', 'job_start', { command: 'pnpm build' }, 'started job j8 (pid 2)'),
    ]);
    expect(shape(parts)).toEqual(['follow:s,q,r1,r2', 'follow:s2']);
    const [line] = parts as Stretch[];
    if (!line) throw new Error('no line');
    expect(line.jobs.get('j7')).toBe('cargo build');
    expect(isJobGoing(line)).toBe(true);
  });

  it('starts a line with a command the CLI moved to the background, and no look joins it', () => {
    const moved = (id: string, name: string) =>
      host(
        id,
        name,
        { command: 'pnpm vitest' },
        'MCP tool "host/x" is still running after 120s. It was moved to the background as task k1.',
      );
    const ran = (id: string) =>
      host(id, 'run', { command: 'pnpm vitest' }, 'exit code 0 · 9 s\nstdout:\nok');
    const look = host('r', 'job_read', { job: 'j7' }, 'job j7: exited with code 1 · next offset 9');
    const calls = [ran('a'), ran('b'), moved('c', 'run'), look, moved('d', 'job_start'), ran('e')];
    const parts = splitStretches(calls);
    expect(shape(parts)).toEqual(['command:a,b', 'follow:c', 'follow:r', 'follow:d', 'command:e']);
    const lines = parts.filter((part) => part.kind === 'stretch');
    expect(lines.map(isJobGoing)).toEqual([false, true, false, true, false]);
    expect(lines.map(stretchEnd)).toEqual(['done', null, 'failed', null, 'done']);
  });

  it('keeps the line of a command moved to the background once it is over, and says how it ended', () => {
    const ran = (id: string) =>
      host(id, 'run', { command: 'pnpm vitest' }, 'exit code 0 · 9 s\nstdout:\nok');
    const back = (id: string, output: string) => ({ ...ran(id), output, isBack: true as const });
    const calls = [ran('a'), back('b', 'exit code 1 · 130 s\nstderr:\nerror: no'), ran('c')];
    const parts = splitStretches(calls);
    expect(shape(parts)).toEqual(['command:a', 'follow:b', 'command:c']);
    const [, line] = parts as Stretch[];
    if (!line) throw new Error('no line');
    expect([isJobGoing(line), stretchEnd(line)]).toEqual([false, 'failed']);
    expect(failuresOf(line).map(({ id }) => id)).toEqual(['b']);
  });

  it('never puts one moved there in the account’s own Linux in a line with the computer’s', () => {
    const moved = (id: string) =>
      bash(id, 'pnpm build', {
        output:
          'Command did not complete within its 2m timeout and was moved to the background (ID: b1).',
      });
    const start = host('s', 'job_start', { command: 'pnpm build' }, 'started job j1 (pid 1)');
    const parts = splitStretches([bash('a', 'pnpm build'), moved('b'), start, moved('c')]);
    expect(shape(parts)).toEqual(['command:a', 'follow:b', 'follow:s', 'follow:c']);
    expect(parts.filter((part) => part.kind === 'stretch').map(stretchEnd)).toEqual([
      'done',
      null,
      'done',
      null,
    ]);
  });

  it('knows of each background command whether it still ran when it was last heard of', () => {
    const start = (id: string, job: string) =>
      host(id, 'job_start', { command: 'x' }, `started job ${job} (pid 1)`);
    const read = (id: string, job: string, state: string) =>
      host(id, 'job_read', { job }, `job ${job}: ${state} · next offset 1`);
    const isGoing = (calls: ToolItem[]) =>
      splitStretches(calls).some((part) => part.kind === 'stretch' && isJobGoing(part));
    const both = [start('a', 'j1'), start('b', 'j2'), read('c', 'j2', 'running')];
    expect(isGoing([start('a', 'j1')])).toBe(true);
    expect(isGoing([...both, read('d', 'j1', 'exited with code 0')])).toBe(true);
    const over = [read('d', 'j1', 'exited with code 0'), read('e', 'j2', 'killed by signal 15')];
    expect(isGoing([...both, ...over])).toBe(false);
    expect(isGoing([host('q', 'build_queue', {}, 'Nothing waits.')])).toBe(false);
  });

  it('keeps what cannot be told on a line of its own', () => {
    const cut = { truncated: 'x' };
    expect(
      shape(
        splitStretches([
          bash('a', './scripts/reset-db.sh'),
          bash('b', './scripts/reset-db.sh'),
          tool('c', 'Bash', cut),
          tool('d', 'Bash', cut),
          tool('e', 'mcp__files__delete_file', { path: '/w/a' }),
          tool('f', 'mcp__files__delete_file', { path: '/w/b' }),
          tool('g', 'mcp__db__query', { sql: '1' }),
          tool('h', 'mcp__db__query', { sql: '2' }),
        ]),
      ),
    ).toEqual(['alone:a', 'alone:b', 'alone:c', 'alone:d', 'alone:e', 'alone:f', 'tool:g,h']);
  });

  it('never tells of what was done on the computer as if it were done in the sandbox', () => {
    const run = (id: string, command: string) => host(id, 'run', { command }, 'exit code 0');
    expect(
      shape(
        splitStretches([
          tool('a', 'Read', { file_path: '/w/a.ts' }),
          run('b', 'cat ~/.zshrc'),
          run('c', 'git log --oneline'),
          edit('d', '/w/a.ts'),
          run('e', "sed -i '' 's/a/b/' ~/.zshrc"),
          run('f', 'echo a >> ~/.zprofile'),
          bash('g', 'pnpm build'),
          run('h', 'pnpm build'),
          run('i', 'ssh one.example.com uptime'),
          run('j', 'ssh one.example.com df -h'),
          run('k', 'ssh two.example.com uptime'),
        ]),
      ),
    ).toEqual([
      ...['look:a', 'look:b,c', 'edit:d', 'edit:e,f', 'command:g', 'command:h'],
      ...['command:i,j', 'command:k'],
    ]);
  });

  it('counts a file changed by a command among the edits', () => {
    const parts = splitStretches([
      edit('a', '/w/a.ts'),
      bash('b', "sed -i '' 's/a/b/' /w/b.ts"),
      bash('c', "sed -i '' 's/a/b/' $FILE"),
    ]);
    expect(shape(parts)).toEqual(['edit:a,b', 'alone:c']);
  });

  it('knows a background command that an earlier row started by its name', () => {
    const look = host('r', 'job_read', { job: 'j7' }, 'job j7: running · next offset 10');
    const [line] = splitStretches([look], new Map([['j7', 'pnpm build']])) as Stretch[];
    expect(line?.jobs.get('j7')).toBe('pnpm build');
  });

  it('lets one tool share a line with itself alone, and refused calls with refused ones', () => {
    const refused = { state: 'error', output: 'isolated', blocked: 'worktree' } as const;
    expect(
      shape(
        splitStretches([
          tool('a', 'mcp__db__query', { sql: '1' }),
          tool('b', 'mcp__db__query', { sql: '2' }),
          tool('c', 'mcp__db__schema'),
          bash('d', 'pnpm build', refused),
          edit('e', '/w/a.ts'),
        ]),
      ),
    ).toEqual(['tool:a,b', 'tool:c', 'refused:d', 'edit:e']);
  });

  it('never moves a call that has its line when the next one comes', () => {
    const calls = [
      tool('a', 'Read', { file_path: '/w/a.ts' }),
      thinking('t'),
      bash('b', 'pnpm vitest run a'),
      bash('c', 'pnpm vitest run b'),
      bash('d', 'rm -rf dist'),
      edit('e', '/w/a.ts'),
    ];
    for (let count = 1; count < calls.length; count += 1) {
      const before = splitStretches(calls.slice(0, count)).map((part) => part.id);
      const after = splitStretches(calls.slice(0, count + 1)).map((part) => part.id);
      expect(after.slice(0, before.length)).toEqual(before);
    }
  });
});

describe('a call that failed', () => {
  it('is told of once, however often the background command that failed is asked after', () => {
    const read = (id: string, state: string) =>
      host(id, 'job_read', { job: 'j1' }, `job j1: ${state} · next offset 1`);
    const start = host('a', 'job_start', { command: 'x' }, 'started job j1 (pid 1)');
    const failed = [read('b', 'running'), read('c', 'exited with code 1')];
    const line = firstLine([start, ...failed, read('d', 'exited with code 1')]);
    expect(failuresOf(line).map(({ id }) => id)).toEqual(['c']);
    const tries = [1, 2].map((at) => bash(`t${at}`, 'pnpm test', { state: 'error' }));
    expect(failuresOf(firstLine(tries))).toHaveLength(2);
  });

  it('says how the line ended: by what was last heard of a background command', () => {
    const read = (state: string) =>
      host('b', 'job_read', { job: 'j1' }, `job j1: ${state} · next offset 1`);
    const queue = host('c', 'build_queue', {}, 'Nothing waits.');
    expect(stretchEnd(firstLine([read('exited with code 1'), queue]))).toBe('failed');
    expect(stretchEnd(firstLine([read('killed by signal 15')]))).toBe('stopped');
    expect(stretchEnd(firstLine([read('exited with code 0')]))).toBe('done');
    expect(stretchEnd(firstLine([bash('a', 'pnpm test', { state: 'running' })]))).toBeNull();
  });
});

describe('how long a line took', () => {
  const at = (id: string, startedAt: number, endedAt?: number) =>
    bash(id, 'pnpm test', { startedAt, endedAt, ...(endedAt ? {} : { state: 'running' }) });

  it('counts calls side by side once, leaves out what lay between, and goes on while one runs', () => {
    expect(timeSpent([at('a', 0, 1000), at('b', 500, 2000), at('c', 5000, 6000)], 9000)).toBe(3000);
    expect(timeSpent([at('a', 1000, 2000), at('b', 5000)], 9000)).toBe(5000);
    expect(timeSpent([bash('a', 'pnpm test')], 9000)).toBeNull();
  });

  it('counts a background command from its start to the last word of it, or to now', () => {
    const line = firstLine([
      { ...host('s', 'job_start', { command: 'x' }, 'started job j1'), startedAt: 0, endedAt: 10 },
      { ...host('r', 'job_read', { job: 'j1' }, 'job j1: running'), startedAt: 90, endedAt: 100 },
    ]);
    expect(timeFollowed(line, 500, true)).toBe(500);
    expect(timeFollowed(line, 500, false)).toBe(100);
  });

  it('counts several moved side by side to the end of the last one over', () => {
    const back = (id: string, startedAt: number, endedAt: number): ToolItem => ({
      ...host(id, 'run', { command: id }, 'exit code 0 · 1 s'),
      isBack: true,
      startedAt,
      endedAt,
    });
    expect(timeFollowed(firstLine([back('a', 0, 900), back('b', 5, 300)]), 5000, false)).toBe(900);
  });

  it('gives no time for one moved there that nobody has heard of since', () => {
    const output = 'MCP tool "host/run" was moved to the background as task k1.';
    const moved = { ...host('a', 'run', { command: 'a' }, output), startedAt: 0, endedAt: 120 };
    expect(timeFollowed(firstLine([moved]), 5000, false)).toBeNull();
    expect(timeFollowed(firstLine([moved]), 5000, true)).toBe(5000);
    // So long it waited for its turn to start.
    const begun = { ...host('b', 'job_start', { command: 'b' }, 'started job j1'), isBack: true };
    const line = firstLine([{ ...begun, startedAt: 0, endedAt: 120 } as ToolItem]);
    expect(timeFollowed(line, 5000, false)).toBeNull();
  });
});
