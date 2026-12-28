import { screen, within } from '@testing-library/react';
import { useState } from 'react';
import { describe, expect, it } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import type { ToolItem } from './chatModel';
import { ToolGroup, ToolRow } from './ToolGroup';
import type { ToolDetail } from './toolDetail';

const ESC = '\u001b';

function tool(
  id: string,
  name: string,
  input: unknown,
  overrides: Partial<ToolItem> = {},
): ToolItem {
  return {
    kind: 'tool',
    id,
    tool: name,
    input,
    state: 'done',
    output: '',
    ...overrides,
  };
}

function bash(stdout: string, extra: Partial<Extract<ToolDetail, { kind: 'bash' }>> = {}) {
  return {
    kind: 'bash' as const,
    stdout,
    stderr: '',
    isInterrupted: false,
    note: '',
    cutChars: 0,
    ...extra,
  };
}

const group = (tools: ToolItem[]) => <ToolGroup entries={tools} tools={tools} />;

describe('a run of tool calls', () => {
  it('marks a command that failed on the computer as failed, and counts it', async () => {
    const run = (id: string, output: string) =>
      tool(id, 'mcp__host__run', { command: 'pnpm test' }, { output });
    renderWithProviders(group([run('a', 'exit code 1 · 9.10 s\nstdout:\n1 failed')]));
    expect(await screen.findByRole('button', { name: /失敗/ })).toBeInTheDocument();
    expect(screen.queryByText('成功')).toBeNull();
  });

  it('never ticks a job on the computer that a signal ended', async () => {
    const job = (id: string, state: string) =>
      tool(
        id,
        'mcp__host__job_read',
        { job: id },
        { output: `job ${id}: ${state} · next offset 9` },
      );
    const { user } = renderWithProviders(
      group([job('j1', 'killed by signal 15'), job('j2', 'killed by signal 11')]),
    );
    // Both are waited for in one line, which says that one failed; under it, how each ended.
    await user.click(await screen.findByRole('button', { name: /^等 2 個背景指令跑完.*失敗$/ }));
    expect(screen.getByRole('button', { name: /已停止$/ })).toBeInTheDocument();
    expect(screen.queryByText('成功')).toBeNull();
  });

  it('gives each call that does something a line, and lets those that only look share one', async () => {
    const tools = [
      tool('a', 'Read', { file_path: '/w/a.rs' }, { output: 'fn main() {}' }),
      tool('b', 'Grep', { pattern: 'token' }, { output: '/w/a.rs:1:token' }),
      tool('c', 'Bash', { command: 'make' }, { detail: bash('built') }),
      tool('d', 'Edit', { file_path: '/w/b.rs', old_string: 'one', new_string: 'two' }),
    ];
    const { user } = renderWithProviders(group(tools));
    const looks = await screen.findByRole('button', { name: /^讀取了 a\.rs、搜尋了 1 次/ });
    expect(looks).toHaveAttribute('aria-expanded', 'false');
    expect(screen.queryByText('fn main() {}')).toBeNull();
    // A command and an edit wait closed too: nothing under them is drawn until asked.
    const command = screen.getByRole('button', { name: /^執行了 make/ });
    const edit = screen.getByRole('button', { name: /^編輯了 b\.rs/ });
    expect(command).toHaveAttribute('aria-expanded', 'false');
    expect(edit).toHaveAttribute('aria-expanded', 'false');
    expect(screen.queryByText('built')).toBeNull();
    expect(screen.queryByText('one')).toBeNull();
    await user.click(command);
    expect(screen.getByText('built')).toBeInTheDocument();
    await user.click(edit);
    expect(screen.getByText('one')).toBeInTheDocument();

    // Opened, the shared line lists its calls, and each opens to what it gave back.
    await user.click(looks);
    await user.click(screen.getByRole('button', { name: /^讀取了 a\.rs\s*成功$/ }));
    expect(screen.getByText('fn main() {}')).toBeInTheDocument();
  });

  it('opens a lone look straight to what it gave back', async () => {
    const { user } = renderWithProviders(
      group([tool('a', 'Read', { file_path: '/w/a.rs' }, { output: 'fn main() {}' })]),
    );
    const line = await screen.findByRole('button', { name: /^讀取了 a\.rs/ });
    expect(screen.queryByText('fn main() {}')).toBeNull();
    await user.click(line);
    expect(screen.getByText('fn main() {}')).toBeInTheDocument();
    expect(screen.getAllByRole('button', { name: /讀取了/ })).toHaveLength(1);
  });

  it('names the step that runs now and times it', async () => {
    renderWithProviders(
      group([
        tool('a', 'Read', { file_path: '/w/done.rs' }),
        tool('b', 'Read', { file_path: '/w/now.rs' }, { state: 'running', startedAt: Date.now() }),
      ]),
    );
    const line = await screen.findByRole('button', { name: /^執行中\s*讀取了 2 個檔案\s*0s$/ });
    expect(line).toHaveAccessibleDescription('now.rs');
  });

  it('says how each call ended, in words for screen readers, and how long it took', async () => {
    const started = Date.now() - 10_000;
    renderWithProviders(
      group([
        tool('a', 'Bash', { command: 'make' }, { startedAt: started, endedAt: started + 4200 }),
        tool('b', 'Bash', { command: 'make test' }, { state: 'error', output: 'boom' }),
        tool('c', 'Bash', { command: 'sleep 9' }, { detail: bash('', { isInterrupted: true }) }),
        tool('d', 'Bash', { command: 'quick' }, { startedAt: started, endedAt: started + 300 }),
        tool('e', 'Bash', { command: 'serve' }, { state: 'running', startedAt: Date.now() }),
      ]),
    );
    expect(await screen.findByRole('button', { name: /^執行了 make\s*4s\s*成功$/ })).toBeVisible();
    expect(screen.getByRole('button', { name: /^執行了 make test\s*失敗$/ })).toBeVisible();
    expect(screen.getByRole('button', { name: /^執行了 sleep 9\s*已中斷$/ })).toBeVisible();
    // Under a second, the check says it all.
    expect(screen.getByRole('button', { name: /^執行了 quick\s*成功$/ })).toBeVisible();
    expect(screen.getByRole('button', { name: /^執行中\s*正在執行 serve\s*0s$/ })).toBeVisible();
  });

  it('keeps a command’s line closed once it has printed, and open if it was opened by hand', async () => {
    const running = tool('a', 'Bash', { command: 'make' }, { state: 'running' });
    const ended = { ...running, state: 'done' as const, detail: bash('built') };
    function Run() {
      const [item, setItem] = useState<ToolItem>(running);
      return (
        <>
          <button type="button" onClick={() => setItem(ended)}>
            end
          </button>
          {group([item])}
        </>
      );
    }
    const first = renderWithProviders(<Run />);
    const line = await screen.findByRole('button', { name: /正在執行 make/ });
    expect(line).toHaveAttribute('aria-expanded', 'false');
    await first.user.click(screen.getByRole('button', { name: 'end' }));
    expect(screen.getByRole('button', { name: /^執行了 make/ })).toHaveAttribute(
      'aria-expanded',
      'false',
    );
    expect(screen.queryByText('built')).toBeNull();
    first.unmount();

    const second = renderWithProviders(<Run />);
    await second.user.click(await screen.findByRole('button', { name: /正在執行 make/ }));
    await second.user.click(screen.getByRole('button', { name: 'end' }));
    expect(screen.getByRole('button', { name: /^執行了 make/ })).toHaveAttribute(
      'aria-expanded',
      'true',
    );
    expect(screen.getByText('built')).toBeInTheDocument();
  });

  it('keeps a failure closed like any other call, and says what it said once opened', async () => {
    const { user } = renderWithProviders(
      group([tool('a', 'Bash', { command: 'make' }, { state: 'error', output: 'boom' })]),
    );
    const line = await screen.findByRole('button', { name: /^執行了 make\s*失敗$/ });
    expect(line).toHaveAttribute('aria-expanded', 'false');
    expect(screen.queryByRole('alert')).toBeNull();
    await user.click(line);
    expect(screen.getByRole('alert')).toHaveTextContent('boom');
  });

  it('shows a command’s output in its colours, six lines first, the rest on request', async () => {
    const lines = Array.from({ length: 10 }, (_, index) => `line ${index + 1}`);
    lines[0] = `${ESC}[31mred ${ESC}[1mbold${ESC}[0m <b>not markup</b>`;
    const { user } = renderWithProviders(
      group([tool('a', 'Bash', { command: 'cargo test' }, { detail: bash(lines.join('\n')) })]),
    );
    await user.click(await screen.findByRole('button', { name: /^執行了 cargo test/ }));
    const red = await screen.findByText('red', { exact: false });
    expect(red).toHaveAttribute('data-fg', '1');
    expect(screen.getByText('bold')).toHaveAttribute('data-bold', 'true');
    expect(screen.getByText(/<b>not markup<\/b>/)).toBeInTheDocument();
    expect(document.querySelector('b')).toBeNull();
    expect(screen.getByText(/line 6/)).toBeInTheDocument();
    expect(screen.queryByText(/line 7/)).toBeNull();

    const more = screen.getByRole('button', { name: '展開全文（10 行）' });
    expect(more).toHaveAttribute('aria-expanded', 'false');
    await user.click(more);
    expect(screen.getByText(/line 10/)).toBeInTheDocument();
    expect(more).toHaveAttribute('aria-expanded', 'true');
    expect(more).toHaveAccessibleName('收合');
  });

  it('puts the error output under its name, and says what the plugin had to leave out', async () => {
    const { user } = renderWithProviders(
      group([
        tool(
          'a',
          'Bash',
          { command: 'npm run build', description: '建置' },
          { detail: bash('built', { stderr: 'warning: slow', cutChars: 1200, note: 'Done' }) },
        ),
      ]),
    );
    await user.click(await screen.findByRole('button', { name: /^建置/ }));
    expect(screen.getByText('錯誤輸出')).toBeInTheDocument();
    expect(screen.getByText('warning: slow')).toBeInTheDocument();
    expect(screen.getByText(/後面還有 1,?200 個字元/)).toBeInTheDocument();
    expect(screen.getByText('Done')).toBeInTheDocument();
    // Named by its description above, the command itself is shown under it.
    expect(screen.getByText('npm run build')).toBeInTheDocument();
  });

  it('counts what an edit changed from the CLI’s patch, with the file’s own line numbers', async () => {
    const edit = tool(
      'a',
      'Edit',
      { file_path: '/w/a.rs', old_string: 'one', new_string: 'two' },
      {
        output: 'The file has been updated.',
        detail: {
          kind: 'patch',
          path: '/w/a.rs',
          isNewFile: false,
          cutLines: 0,
          hunks: [
            { oldStart: 41, oldLines: 2, newStart: 41, newLines: 2, lines: [' x', '-one', '+two'] },
          ],
        },
      },
    );
    const { user } = renderWithProviders(group([edit]));
    const line = await screen.findByRole('button', { name: /^編輯了 a\.rs/ });
    // Closed, the line still counts what changed, and the diff itself is not drawn.
    expect(line).toHaveAccessibleName(/\+1\s*−1/);
    expect(screen.queryByRole('cell')).toBeNull();
    await user.click(line);
    // The removed line keeps its old number, the added one its new one.
    expect(screen.getAllByRole('cell', { name: '41' })).toHaveLength(2);
    expect(screen.getAllByRole('cell', { name: '42' })).toHaveLength(2);
    expect(screen.queryByText('The file has been updated.')).toBeNull();
  });

  it('says that an edit is of each place in the file where no patch shows them', async () => {
    const input = { file_path: '/w/a.rs', old_string: 'one', new_string: 'two' };
    const { user, unmount } = renderWithProviders(
      group([tool('a', 'Edit', { ...input, replace_all: true })]),
    );
    const line = await screen.findByRole('button', { name: /^編輯了 a\.rs/ });
    expect(line).not.toHaveAccessibleName(/\+1/);
    await user.click(line);
    expect(screen.getByText('one')).toBeInTheDocument();
    expect(screen.getByText('全部取代')).toBeInTheDocument();
    unmount();

    const once = renderWithProviders(group([tool('a', 'Edit', input)]));
    await once.user.click(await screen.findByRole('button', { name: /^編輯了 a\.rs.*\+1/ }));
    expect(screen.getByText('one')).toBeInTheDocument();
    expect(screen.queryByText('全部取代')).toBeNull();
  });

  it('opens a new file by its head, and folds it away the same way', async () => {
    const { user } = renderWithProviders(
      group([tool('a', 'Write', { file_path: '/w/new.rs', content: 'fn x() {}\n' })]),
    );
    const line = await screen.findByRole('button', { name: /^建立了 new\.rs/ });
    expect(line).toHaveAttribute('aria-expanded', 'false');
    expect(screen.queryByText('fn x() {}')).toBeNull();
    await user.click(line);
    expect(line).toHaveAttribute('aria-expanded', 'true');
    expect(screen.getByText('fn x() {}')).toBeInTheDocument();
    await user.click(line);
    expect(line).toHaveAttribute('aria-expanded', 'false');
    expect(screen.queryByText('fn x() {}')).toBeNull();
  });

  it('lists a web search’s sources and shows a Read’s image', async () => {
    const { user } = renderWithProviders(
      group([
        tool(
          'a',
          'WebSearch',
          { query: 'tokio' },
          {
            detail: {
              kind: 'sources',
              query: 'tokio',
              sources: [{ title: 'Tokio', url: 'https://tokio.rs/' }],
            },
          },
        ),
        tool(
          'b',
          'Read',
          { file_path: '/w/big.png' },
          { detail: { kind: 'image', mediaType: 'image/png', data: null, bytes: 900_000 } },
        ),
      ]),
    );
    await user.click(
      await screen.findByRole('button', { name: /^查詢了 1 次網路、讀取了 big\.png/ }),
    );
    await user.click(screen.getByRole('button', { name: /^查詢了 tokio/ }));
    expect(screen.getByRole('link', { name: /Tokio/ })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: /^讀取了 big\.png/ }));
    expect(screen.getByText('圖片太大，沒有顯示縮圖')).toBeInTheDocument();
  });
});

describe('a call the worktree’s isolation refused', () => {
  const REASON = '這段對話在 worktree 裡，不能改主要資料夾的檔案';
  const WORDS = 'Edit blocked: /Users/me/Developer/app/src/a.rs is isolated in the worktree.';
  const refused = (id: string) =>
    tool(
      id,
      'Edit',
      { file_path: '/Users/me/Developer/app/src/a.rs', old_string: 'one', new_string: 'two' },
      { state: 'error', output: WORDS, blocked: 'worktree' },
    );

  it('reads as an explanation on its own line, with the CLI’s words under it once opened', async () => {
    const { user } = renderWithProviders(group([refused('a')]));
    const line = await screen.findByRole('button', { name: REASON });
    expect(line).toHaveAttribute('data-explained', 'true');
    // Nothing was edited, so nothing is counted, and nothing is called a failure.
    expect(screen.queryByText('+1')).toBeNull();
    expect(screen.queryByText(/失敗/)).toBeNull();

    await user.click(line);
    expect(screen.getByText(WORDS)).toBeInTheDocument();
    expect(screen.queryByRole('alert')).toBeNull();
    // The line above already gave the reason: the call under it does not repeat it.
    expect(screen.getAllByText(REASON)).toHaveLength(1);
    // What Claude meant to change is still there to read.
    expect(screen.getByText('one')).toBeInTheDocument();
  });

  it('is its own line of reasons beside the calls that got through, and is not counted', async () => {
    const tools = [
      tool('a', 'Bash', { command: 'pnpm lint' }),
      refused('b'),
      refused('c'),
      tool('d', 'Bash', { command: 'make' }, { state: 'error', output: 'boom' }),
    ];
    const { user } = renderWithProviders(group(tools));
    const line = await screen.findByRole('button', { name: REASON });
    expect(line).toHaveAttribute('data-explained', 'true');
    // The edits that never happened are not told as done, nor counted.
    expect(screen.queryByRole('button', { name: /編輯了/ })).toBeNull();
    expect(screen.queryByText('+1')).toBeNull();
    // Only the call that really failed is an alert.
    await user.click(screen.getByRole('button', { name: /^執行了 make\s*失敗$/ }));
    expect(screen.getAllByRole('alert')).toHaveLength(1);
    expect(screen.getByRole('alert')).toHaveTextContent('boom');

    await user.click(line);
    const calls = screen.getAllByRole('button', { name: /^編輯了 a\.rs/ });
    expect(calls).toHaveLength(2);
    // Closed until pressed, then saying the CLI's words, and no failure among them.
    for (const call of calls) {
      expect(call).toHaveAttribute('aria-expanded', 'false');
      expect(within(call).queryByText('失敗')).toBeNull();
      await user.click(call);
    }
    expect(screen.getAllByText(WORDS)).toHaveLength(2);
    expect(screen.getAllByText(REASON)).toHaveLength(1);
  });

  it('is marked on a line that tells what the other looks did, and is not counted as failed', async () => {
    const looked = (id: string, file: string, overrides: Partial<ToolItem> = {}) =>
      tool(id, 'Read', { file_path: file }, overrides);
    const tools = [
      looked('a', '/w/a.rs'),
      looked('b', '/main/b.rs', { state: 'error', output: WORDS, blocked: 'worktree' }),
      tool('c', 'Grep', { pattern: 'x' }, { state: 'error', output: 'boom' }),
    ];
    const { user } = renderWithProviders(group(tools));
    const line = await screen.findByRole('button', {
      name: /^讀取了 a\.rs、搜尋了 1 次\s*1 次失敗/,
    });
    expect(line).not.toHaveAccessibleName(/b\.rs/);
    expect(line).toHaveAccessibleName(new RegExp(REASON));
    expect(screen.getByTitle(REASON)).toBeInTheDocument();
    expect(line).not.toHaveAttribute('data-explained');

    await user.click(line);
    // Closed like the rest, its head still marked, and saying why right there once opened.
    const call = screen.getByRole('button', { name: /^讀取了 b\.rs/ });
    expect(call).toHaveAttribute('aria-expanded', 'false');
    expect(call).toHaveAccessibleName(new RegExp(`^讀取了 b\\.rs\\s*${REASON}$`));
    expect(screen.queryByText(WORDS)).toBeNull();
    await user.click(call);
    expect(within(call).queryByText('失敗')).toBeNull();
    expect(screen.getByText(REASON, { selector: 'p span' })).toBeInTheDocument();
    expect(screen.getByText(WORDS)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: /^搜尋了 x/ }));
    expect(screen.getAllByRole('alert')).toHaveLength(1);
    expect(screen.getByRole('alert')).toHaveTextContent('boom');

    // Folded away, its head still says there is something to explain.
    await user.click(call);
    expect(call).toHaveAccessibleName(new RegExp(`^讀取了 b\\.rs\\s*${REASON}$`));
    expect(screen.queryByText(WORDS)).toBeNull();
  });
});

describe('ToolRow in the tasks panel', () => {
  it('keeps its plain look: named by its title alone, opening to the parameters', async () => {
    const step = tool('s', 'Grep', { pattern: 'token', path: '/w' }, { output: '3 matches' });
    const { user } = renderWithProviders(<ToolRow item={step} title="搜尋了 token" isCompact />);
    const line = await screen.findByRole('button', { name: '搜尋了 token' });
    expect(line).toHaveAttribute('aria-expanded', 'false');
    await user.click(line);
    expect(screen.getByText('pattern:')).toBeInTheDocument();
    expect(screen.getByText('3 matches')).toBeInTheDocument();
  });

  it('says a step failed in words, and opens it when pressed', async () => {
    const step = tool('s', 'Bash', { command: 'make' }, { state: 'error', output: 'boom' });
    const { user } = renderWithProviders(<ToolRow item={step} title="執行了 make" isCompact />);
    const line = await screen.findByRole('button', { name: /執行了 make\s*失敗/ });
    expect(line).toHaveAttribute('aria-expanded', 'false');
    expect(screen.queryByRole('alert')).toBeNull();
    await user.click(line);
    expect(screen.getByRole('alert')).toHaveTextContent('boom');
  });
});
