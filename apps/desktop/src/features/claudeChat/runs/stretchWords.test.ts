import { afterEach, beforeAll, beforeEach, describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import type { ToolItem } from '../chatModel';
import { unsaidCommand } from './commandWords';
import { type Stretch, splitStretches } from './stretches';
import {
  callTitle,
  innerTitle,
  singleDetail,
  stretchCount,
  stretchDetail,
  stretchStats,
  stretchTitle,
} from './stretchWords';

const t = i18n.t.bind(i18n);
const TITLES: Readonly<Record<string, string>> = { t00001: '登入頁', t00002: '付款頁' };
const titleOf = (task: string) => TITLES[task];

let serial = 0;
function tool(name: string, input: unknown, overrides: Partial<ToolItem> = {}): ToolItem {
  serial += 1;
  const id = `c${serial}`;
  return { kind: 'tool', id, tool: name, input, state: 'done', output: '', ...overrides };
}
const bash = (command: string, overrides: Partial<ToolItem> = {}) =>
  tool('Bash', { command }, overrides);
const read = (path: string, overrides: Partial<ToolItem> = {}) =>
  tool('Read', { file_path: path }, overrides);
const host = (name: string, input: unknown, output = '', overrides: Partial<ToolItem> = {}) =>
  tool(`mcp__host__${name}`, input, { output, ...overrides });
const crew = (name: string, input: unknown = {}, overrides: Partial<ToolItem> = {}) =>
  tool(`mcp__crew__${name}`, input, overrides);

/** The one line all of these share. */
function line(...tools: ToolItem[]): Stretch {
  const parts = splitStretches(tools);
  const [first] = parts;
  if (parts.length !== 1 || first?.kind !== 'stretch') throw new Error('not one line');
  return first;
}
const title = (...tools: ToolItem[]) => stretchTitle(line(...tools), t, titleOf);
const detail = (...tools: ToolItem[]) => stretchDetail(line(...tools), t, titleOf);

const FAILED = { state: 'error', output: 'boom' } as const;
const REFUSED = { state: 'error', output: 'isolated', blocked: 'worktree' } as const;

beforeAll(async () => {
  await i18n.changeLanguage('zh-TW');
});

describe('what a line of more of the same is called', () => {
  it('counts looks by their sort, in the order they came', () => {
    expect(title(read('/w/a.ts'), read('/w/b.ts'), bash('grep -rn x src'), bash('git log'))).toBe(
      '讀取了 2 個檔案、搜尋了 1 次、看了 1 次 git 記錄',
    );
    const many = [read('/w/a.ts'), bash('ls'), bash('git log'), bash('date'), bash('pwd')];
    expect(title(...many)).toBe('讀取了 a.ts、搜尋了 1 次、看了 1 次 git 記錄，以及其他 2 個動作');
  });

  it('counts no files where a command does not tell which it read', () => {
    const loops = 'for f in a b; do cat $f; done; for f in c d; do cat $f; done; cat e';
    expect(title(bash(loops), bash('ls'))).toBe('查看了 1 次、搜尋了 1 次');
    expect(detail(bash(loops), bash('ls')).text).toBe('e');
    expect(title(bash(loops), read('/w/a.ts'), bash('cat b.ts'))).toBe(
      '查看了 1 次、讀取了 2 個檔案',
    );
    expect(title(bash('cat *.ts'), bash('cat *.ts'))).toBe('查看了 2 次');
    expect(stretchCount(line(bash('cat *.ts'), bash('cat *.ts')), t)).toBeNull();
    // Nothing of a shell's own names is told to who reads the line.
    const each = 'while read -r f; do cat "$f"; done < list.txt';
    expect(detail(bash(each), read('/w/a.ts')).text).toBe('');
    expect(detail(bash(each), read('/w/a.ts'), read('/w/b.ts')).text).toBe('a.ts、b.ts');
    // Told by the line itself, or by the tool that reads: these are counted as ever.
    expect(title(bash('cat a.ts'), bash('F=b.ts; cat $F'))).toBe('讀取了 2 個檔案');
    expect(title(bash('for f in a.ts b.ts; do cat $f; done'), bash('ls'))).toBe(
      '讀取了 2 個檔案、搜尋了 1 次',
    );
    expect(title(read('/w/routes/$id.tsx'), read('/w/a.ts'))).toBe('讀取了 2 個檔案');
  });

  it('does not say a file was read or changed when it was not', () => {
    const both = line(read('/w/a.ts'), read('/w/b.ts', FAILED));
    expect(stretchTitle(both, t)).toBe('讀取了 a.ts');
    expect(title(read('/w/b.ts', FAILED), read('/w/b.ts', FAILED))).toBe('沒有讀取 b.ts');
    expect(title(read('/w/a.ts'), read('/main/b.ts', REFUSED))).toBe('讀取了 a.ts');
    const edit = (path: string, overrides?: Partial<ToolItem>) =>
      tool('Edit', { file_path: path }, overrides);
    expect(title(edit('/w/a.ts'), edit('/w/b.ts', FAILED))).toBe('編輯了 a.ts');
    expect(title(edit('/w/a.ts', FAILED), edit('/w/a.ts', FAILED))).toBe('沒有編輯 a.ts');
    // Tried again and done: the file was changed.
    expect(title(edit('/w/a.ts', FAILED), edit('/w/a.ts'))).toBe('編輯了 a.ts');
  });

  it('says a file made and then changed was made', () => {
    const made = tool('Write', { file_path: '/w/new.ts', content: 'x' });
    const changed = tool('Edit', { file_path: '/w/new.ts', old_string: 'x', new_string: 'y' });
    expect(title(made, changed)).toBe('建立了 new.ts');
    expect(title(tool('Edit', { file_path: '/w/a.ts' }), made, changed)).toBe(
      '編輯了 a.ts、建立了 new.ts',
    );
  });

  it('names the command they share, and where it ran', () => {
    expect(title(bash('pnpm vitest run a'), bash('pnpm vitest run b'))).toBe('執行了 pnpm vitest');
    const run = (command: string) => host('run', { command }, 'exit code 0 · 1 s');
    expect(title(run('cargo test -p a'), run('cargo test -p b'))).toBe('在電腦上執行了 cargo test');
    expect(title(run('cat ~/.zshrc'), run('git log'))).toBe(
      '在電腦上讀取了 .zshrc、看了 1 次 git 記錄',
    );
    expect(title(run('echo a >> ~/.zshrc'), run('echo b >> ~/.zprofile'))).toBe(
      '在電腦上編輯了 2 個檔案',
    );
    const away = ['uptime', 'df -h'].map((command) => bash(`ssh me@example.com ${command}`));
    expect(title(...away)).toBe('執行了 ssh me@example.com');
  });

  it('counts messages and tasks looked at, and keeps what else was done in words', () => {
    const send = (task: string, text: string) => crew('send', { task, text });
    const calls = [crew('read', { task: 't00001' }), send('t00001', '好'), send('t00002', '好')];
    expect(title(...calls, crew('read', { task: 't00002' }))).toBe('傳了 2 則訊息、看了 2 個任務');
    expect(detail(...calls).text).toBe('登入頁、付款頁');
    expect(title(crew('tasks'), crew('tasks'))).toBe('看了任務（2 次）');
  });
});

describe('a background command', () => {
  const start = (id: string, overrides?: Partial<ToolItem>) =>
    host('job_start', { command: 'pnpm build' }, `started job ${id} (pid 1)`, overrides);
  const look = (id: string, state: string, output = '') =>
    host('job_read', { job: id }, `job ${id}: ${state} · next offset 9\n${output}`);

  it('is told from its start to its end, with the last thing it said', () => {
    const going = line(start('j1'), look('j1', 'running', 'Building 12/40'));
    expect(stretchTitle(going, t, titleOf, true)).toBe('正在電腦上執行 pnpm build');
    expect(stretchTitle(going, t)).toBe('在電腦上開始執行 pnpm build');
    expect(stretchDetail(going, t)).toMatchObject({ text: 'Building 12/40', isBad: false });
    expect(stretchCount(going, t)).toBe('看了 1 次進度');
    const over = line(start('j1'), look('j1', 'exited with code 1', 'error: no such file\n'));
    expect(stretchTitle(over, t)).toBe('在電腦上執行了 pnpm build');
    expect(stretchDetail(over, t)).toMatchObject({ text: 'error: no such file', isBad: true });
  });

  it('is one that began, not one that ran, when the CLI moved it there', () => {
    const moved =
      'MCP tool "host/run" is still running after 120s. It was moved to the background as task k1.';
    for (const name of ['run', 'job_start']) {
      const call = host(name, { command: 'pnpm install --frozen-lockfile' }, moved);
      expect(title(call)).toBe('在電腦上開始執行 pnpm install');
      expect(detail(call).text).toBe('');
      expect(stretchCount(line(call), t)).toBeNull();
    }
    const push = host('run', { command: 'git push' }, moved);
    expect(title(push)).toBe('在電腦上開始執行 git push');
  });

  it('is one that ran once what came of it is back, with its last words', () => {
    const back = (output: string, command = 'cargo build --release') =>
      host('run', { command }, output, { isBack: true });
    const failed = back('exit code 101 · 190.00 s\nstderr:\nerror[E0308]: mismatched types');
    expect(title(failed)).toBe('在電腦上執行了 cargo build');
    expect(detail(failed)).toMatchObject({ text: 'error[E0308]: mismatched types', isBad: true });
    const done = back('exit code 0 · 190.00 s\nstdout:\nFinished in 3m');
    expect(detail(done)).toMatchObject({ text: 'Finished in 3m', isBad: false });
    // Of two side by side, the words of the one that failed are not told as the other's.
    const both = line(failed, back('exit code 0 · 1.00 s', 'pnpm build'));
    expect(stretchTitle(both, t)).toBe('在電腦上執行了 2 個背景指令');
    expect(stretchDetail(both, t)).toMatchObject({ isBad: true });
    expect([0, 1].map((at) => innerTitle(both, at, t))).toEqual([
      '執行了 cargo build --release',
      '執行了 pnpm build',
    ]);
  });

  it('is told without the computer when it went on in the account’s own Linux', () => {
    const output =
      'Command running in background with ID: b1. Output is being written to: /tmp/b1.';
    const server = tool('Bash', { command: 'pnpm dev', description: 'Serve it' }, { output });
    expect(title(server)).toBe('開始執行 pnpm dev');
    expect(detail(server)).toMatchObject({ text: 'Serve it', isBad: false });
    expect(title({ ...server, output: 'Ready', isBack: true })).toBe('執行了 pnpm dev');
    const push = bash('git push', { output });
    const [kind] = line(push).kinds;
    expect(kind && callTitle(push, kind, t)).toBe('開始執行 git push');
  });

  it('is what is waited for when an earlier row started it, by name where that is known', () => {
    const looks = [look('j1', 'running'), look('j1', 'exited with code 0')];
    expect(title(...looks)).toBe('等背景指令跑完');
    const [named] = splitStretches(looks, new Map([['j1', 'pnpm build']])) as Stretch[];
    expect(named && stretchTitle(named, t)).toBe('等 pnpm build 跑完');
    expect(title(host('build_queue', {}))).toBe('看了編譯排隊');
    expect(title(host('build_queue', {}), host('job_list', {}))).toBe('看了背景指令');
  });

  it('stands under an open line by what each look heard', () => {
    const calls = line(start('j1'), look('j1', 'running', 'Building 12/40'), look('j1', 'running'));
    expect([0, 1, 2].map((at) => innerTitle(calls, at, t))).toEqual([
      '開始執行 pnpm build',
      'Building 12/40',
      '看了 1 次進度',
    ]);
  });
});

describe('beside the words', () => {
  it('stands what the running call is at, then what came of the last one', () => {
    const first = bash('pnpm vitest run a.test.ts', { output: 'Tests  3 passed (3)' });
    const next = bash('pnpm vitest run b.test.ts', { state: 'running' });
    expect(detail(first, next)).toMatchObject({ text: 'b.test.ts', isCode: true });
    expect(detail(first, { ...next, ...FAILED, output: 'AssertionError: no' })).toMatchObject({
      text: 'AssertionError: no',
      isBad: true,
    });
    // One that says nothing is told by what it was given.
    expect(detail(first, { ...next, state: 'done' }).text).toBe('b.test.ts');
  });

  it('stand the files looked at or changed that the words do not name', () => {
    expect(detail(read('/w/a.ts'), read('/w/b.ts')).text).toBe('a.ts、b.ts');
    expect(detail(read('/w/a.ts'), read('/w/a.ts')).text).toBe('');
    // 「讀取了 a.ts、搜尋了 1 次」: what was searched for is news, the file is not.
    expect(detail(read('/w/a.ts'), tool('Grep', { pattern: 'token' })).text).toBe('token');
    expect(detail(read('/w/a.ts'), bash('git log')).text).toBe('');
    const [one, other] = ['/w/a.ts', '/w/new.ts'].map((path) => tool('Edit', { file_path: path }));
    if (!one || !other) throw new Error('two edits');
    expect(detail(one, other).text).toBe('a.ts、new.ts');
  });

  it('stands what a call of its own deletes, however Claude calls it', () => {
    const clean = tool('Bash', { command: 'cd app && rm -rf dist', description: 'Clean up' });
    expect(singleDetail(line(clean), 'Clean up', t).text).toBe('rm -rf dist');
    expect(singleDetail(line(bash('rm -rf dist')), '執行了 rm -rf dist', t).text).toBe('');
    const drop = tool('mcp__files__delete_file', { path: '/w/a.ts' });
    expect(singleDetail(line(drop), '使用了 files · delete_file', t).text).toBe('a.ts');
    // Of a script that it wrote and ran, the sentence that deletes: the words tell only what ran.
    const script = bash("cat > a.sh <<'E'\nls\nrm -rf dist\nE\nbash a.sh");
    expect(singleDetail(line(script), 'Tidy up', t).text).toBe('rm -rf dist');
    const said = bash("rm -rf 'a b' && ls; rm c");
    expect(singleDetail(line(said), "執行了 rm -rf 'a b' && ls; rm c", t).text).toBe('');
    // What a script says it is for is no word on what it runs, not even where it names that.
    const pushes = bash("bash <<'E'\n# Look around before git push\ngit push origin main\nE");
    const [kind] = line(pushes).kinds;
    const title = kind ? callTitle(pushes, kind, t) : '';
    expect(title).toBe('執行了 bash（Look around before git push）');
    expect(singleDetail(line(pushes), title, t).text).toBe('git push origin main');
  });

  it('stands a forced push whole, where a plain one is told by the words', () => {
    const push = (given: string) => {
      const [title, command] = ['git push to origin', `git push ${given}`];
      return singleDetail(line(tool('Bash', { command, description: title })), title, t).text;
    };
    expect(push('origin main')).toBe('');
    for (const given of ['--force origin main', 'origin main -f', 'origin +main']) {
      expect(push(given)).toBe(`git push ${given}`);
    }
    expect(push('--force-with-lease=main origin')).toBe('git push --force-with-lease=main origin');
  });
});

describe('a command nobody described', () => {
  const COMMAND = 'export PATH="/opt/bin:$PATH"; cd /w/app && pnpm vitest run a.test.ts';
  const single = (call: ToolItem) => {
    const [kind] = line(call).kinds;
    return kind && callTitle(call, kind, t);
  };

  it('is said from where its work begins, wherever it ran', () => {
    expect(single(bash(COMMAND))).toBe('執行了 pnpm vitest run a.test.ts');
    const output = 'exit code 0 · 1 s';
    expect(single(host('run', { command: COMMAND }, output))).toBe(
      '在電腦上執行了 pnpm vitest run a.test.ts',
    );
    expect(single(host('run', { command: 'cd /w/app && rm -rf dist' }, output))).toBe(
      '在電腦上執行了 rm -rf dist',
    );
    const looks = line(bash('cd /w && date'), bash('cd /w && uname -a'));
    expect(stretchDetail(looks, t).text).toBe('date · uname -a');
  });

  it('is said by what its script says it is for', () => {
    const script = (words: string, ran = 1) => `python3 - <<'E'\n${words}\nprint(${ran})\nE`;
    const command = script('# Count the lines');
    expect(single(bash(command))).toBe('執行了 python3（Count the lines）');
    const [run, output] = [
      (given: string) => host('run', { command: given }, output),
      'exit code 0',
    ];
    expect(single(run(command))).toBe('在電腦上執行了 python3（Count the lines）');
    expect(single(run(script('import os')))).toBe("在電腦上執行了 python3 - <<'E'");
    expect(title(host('job_start', { command }, 'started job j1 (pid 1)'))).toBe(
      '在電腦上開始執行 python3（Count the lines）',
    );
    // Several of them share what ran, and each is known by what it is for.
    const both = line(run(command), run(script('# List the names')), run(script('import os')));
    expect(stretchTitle(both, t)).toBe('在電腦上執行了 python3');
    expect([0, 1, 2].map((at) => innerTitle(both, at, t))).toEqual([
      'Count the lines',
      'List the names',
      'python3',
    ]);
  });

  it('is told whole beside the line where the words leave a part of it out', () => {
    expect(unsaidCommand(bash(COMMAND))).toBe(COMMAND);
    expect(unsaidCommand(bash('pnpm build\n'))).toBeNull();
    expect(unsaidCommand(bash('pnpm lint\npnpm build'))).toBe('pnpm lint\npnpm build');
    // Told in Claude's own words, and no command at all.
    expect(unsaidCommand(tool('Bash', { command: COMMAND, description: 'Test' }))).toBeNull();
    expect(unsaidCommand(read('/w/a.ts'))).toBeNull();
  });
});

describe('how often', () => {
  it('is said where the words do not count already', () => {
    const count = (...tools: ToolItem[]) => stretchCount(line(...tools), t);
    expect(count(bash('pnpm lint'), bash('pnpm lint'))).toBe('2 次');
    expect(count(bash('pnpm lint'))).toBeNull();
    expect(count(read('/w/a.ts'), read('/w/b.ts'))).toBeNull();
    expect(count(read('/w/a.ts'), read('/w/a.ts'))).toBe('2 次');
    const edit = tool('Edit', { file_path: '/w/a.ts' });
    expect(count(edit, edit)).toBe('2 次');
  });
});

describe('what a line changed', () => {
  it('adds up its edits, but for those that did not happen', () => {
    const edit = (overrides?: Partial<ToolItem>) =>
      tool('Edit', { file_path: '/w/a.ts', old_string: 'a', new_string: 'b\nc' }, overrides);
    expect(stretchStats(line(edit(), edit(), edit(FAILED)))).toEqual({ added: 4, removed: 2 });
    expect(stretchStats(line(bash('pnpm lint')))).toBeNull();
  });

  const edit = tool('Edit', { file_path: '/w/a.ts', old_string: 'a', new_string: 'b\nc' });
  const EDITED = { added: 2, removed: 1 };

  it.each([
    ['sed -i', bash("sed -i 's/a/b/' b.ts")],
    ['cat >', bash("cat > b.ts <<'E'\na\nE")],
    ['tee', bash('echo a | tee b.ts')],
    ['a command that was stopped', bash("sed -i 's/a/b/' b.ts", { state: 'stopped' })],
    ['a notebook', tool('NotebookEdit', { notebook_path: '/w/b.ipynb', new_source: 'a' })],
    ['an edit too long to be kept', tool('Edit', { truncated: '{"file_path":"/w/b.ts"' })],
    [
      'an edit of each place in a file',
      tool('Edit', { file_path: '/w/b.ts', old_string: 'a', new_string: 'b', replace_all: true }),
    ],
    ['a long new file', tool('Write', { file_path: '/w/b.ts', content: 'a\n'.repeat(8192) })],
  ])('gives no number where %s is among it, whose lines are not known', (_, call) => {
    expect(stretchStats(line(edit, call))).toBeNull();
  });

  it('gives no number for a patch that was cut', () => {
    const hunk = { oldStart: 1, oldLines: 1, newStart: 1, newLines: 2, lines: ['-a', '+b', '+c'] };
    const patch = { kind: 'patch', path: '/w/b.ts', hunks: [hunk], isNewFile: false } as const;
    expect(stretchStats(line(edit, { ...edit, detail: { ...patch, cutLines: 0 } }))).toEqual({
      added: 4,
      removed: 2,
    });
    expect(stretchStats(line(edit, { ...edit, detail: { ...patch, cutLines: 9 } }))).toBeNull();
  });

  it('counts new files, and leaves out what did not come about', () => {
    const made = tool('Write', { file_path: '/w/b.ts', content: 'a\nb\n' });
    expect(stretchStats(line(edit, made))).toEqual({ added: 4, removed: 1 });
    expect(stretchStats(line(edit, bash("sed -i 's/a/b/' b.ts", FAILED)))).toEqual(EDITED);
    expect(stretchStats(line(edit, { ...edit, state: 'stopped' }))).toEqual(EDITED);
    const run = (output: string) => host('run', { command: "sed -i '' 's/a/b/' b.ts" }, output);
    expect(stretchStats(line(run('exit code 0 · 1 s'), run('exit code 1 · 1 s')))).toBeNull();
  });
});

describe('in English', () => {
  beforeEach(() => i18n.changeLanguage('en'));
  afterEach(() => i18n.changeLanguage('zh-TW'));

  it('starts the line with a capital, but leaves the letters of a file name alone', () => {
    expect(title(read('/w/a.ts'), read('/w/b.ts'), bash('git log'))).toBe(
      'Read 2 files, looked through git once',
    );
    expect(title(bash('git log'), read('/w/a.ts'))).toBe('Looked through git once, read a.ts');
  });
});
