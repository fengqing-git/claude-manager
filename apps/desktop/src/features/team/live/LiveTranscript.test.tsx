import { act, fireEvent, screen, within } from '@testing-library/react';
import { useState } from 'react';
import { describe, expect, it, vi } from 'vitest';
import type { TeamJob, TeamJobEvent, TeamJobItem } from '@/ipc/types';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { LiveTranscript } from './LiveTranscript';
import type { TranscriptState } from './transcriptStore';

const JOB: TeamJob = {
  id: 't7k2',
  leader: ids.work,
  number: 1,
  priority: 'normal',
  rank: 0,
  folder: '/Users/me/app',
  helper: ids.personal,
  helperName: 'Lucky',
  title: 'Fix the login form',
  state: 'working',
  branch: 'cm/lucky/t7k2',
  worktree: '/repo/.claude/worktrees/cm-lucky-t7k2',
  createdAt: '2026-11-17T08:00:00Z',
  updatedAt: '2026-11-17T08:00:00Z',
};

function events(items: TeamJobItem[], from = 1): TeamJobEvent[] {
  return items.map((item, index) => ({
    seq: from + index,
    at: new Date(Date.UTC(2026, 10, 17, 8, 0, from + index)).toISOString(),
    item,
  }));
}

function stateOf(list: TeamJobEvent[], patch: Partial<TranscriptState> = {}): TranscriptState {
  return {
    events: list,
    next: (list[list.length - 1]?.seq ?? 0) + 1,
    first: 1,
    hasEarlier: false,
    isLoadingEarlier: false,
    input: { isLive: true, canContinue: true },
    status: 'ready',
    ...patch,
  };
}

let show: (list: TeamJobEvent[]) => void = () => {};

/** The transcript as a viewer holds it, swapped by `show` the way new events would arrive. */
function Harness({
  job,
  initial,
  patch,
  loadEarlier = () => {},
  isCompact = false,
}: {
  job: TeamJob;
  initial: TeamJobEvent[];
  patch?: Partial<TranscriptState>;
  loadEarlier?: () => void;
  isCompact?: boolean;
}) {
  const [list, setList] = useState(initial);
  show = setList;
  return (
    <div style={{ height: 400, display: 'flex' }}>
      <LiveTranscript
        job={job}
        transcript={{
          state: stateOf(list, patch),
          input: null,
          loadEarlier,
          retry: () => {},
        }}
        isCompact={isCompact}
      />
    </div>
  );
}

/** Gives the transcript's scroller a size jsdom does not lay out. */
function measure(scroller: HTMLElement, content: { height: number }) {
  let top = 0;
  Object.defineProperties(scroller, {
    scrollHeight: { configurable: true, get: () => content.height },
    clientHeight: { configurable: true, get: () => 400 },
    scrollTop: {
      configurable: true,
      get: () => top,
      set: (value: number) => {
        top = Math.max(0, Math.min(value, content.height - 400));
      },
    },
  });
  return { top: () => top };
}

const TASK: TeamJobItem = {
  kind: 'message',
  from: 'leader',
  text: 'Fix the login form.',
  images: [],
};

describe('a task’s live transcript', () => {
  it('shows a finished task’s history as the chat would, who said what included', async () => {
    const history = events([
      TASK,
      { kind: 'started', model: 'claude-sonnet' },
      {
        kind: 'tool',
        id: 't1',
        name: 'Edit',
        input: { file_path: '/repo/src/form.ts', old_string: 'a', new_string: 'b' },
      },
      { kind: 'toolResult', id: 't1', output: 'ok', isError: false },
      { kind: 'text', text: 'The form **validates** now.', group: 'g1' },
      { kind: 'finished', isError: false, text: 'The form **validates** now.', durationMs: 75_000 },
      { kind: 'message', from: 'user', text: 'Also the footer', images: [], id: 'm1' },
      { kind: 'delivery', id: 'm1', state: 'delivered' },
    ]);
    renderWithProviders(<Harness job={{ ...JOB, state: 'done' }} initial={history} />);
    const log = await screen.findByRole('log', { name: 'Lucky 的工作過程' });
    expect(await within(log).findByText('Work（主帳號）')).toBeVisible();
    expect(within(log).getByText('Fix the login form.')).toBeVisible();
    expect(within(log).getByText('你')).toBeVisible();
    expect(within(log).getByText('已送達')).toBeVisible();
    expect(within(log).getByText('開始工作')).toBeVisible();
    expect(within(log).getByText('claude-sonnet')).toBeVisible();
    expect(within(log).getByRole('button', { name: /編輯了 form\.ts/ })).toBeVisible();
    expect(within(log).getAllByText('validates')).toHaveLength(1);
    expect(within(log).getByText(/1m 15s/)).toBeVisible();
    expect(screen.queryByText('跳到最新')).toBeNull();
  });

  it('says a message the helper finished before reading goes with the next reply', async () => {
    const history = events([
      TASK,
      { kind: 'started', model: 'gpt-5.5' },
      { kind: 'message', from: 'user', text: 'Also the footer', images: [], id: 'm1' },
      { kind: 'delivery', id: 'm1', state: 'queued' },
      { kind: 'finished', isError: false, text: 'The form validates now.', durationMs: 75_000 },
      {
        kind: 'delivery',
        id: 'm1',
        state: 'queued',
        reason: 'the helper finished before reading it; it goes with the next reply or fix',
      },
    ]);
    renderWithProviders(<Harness job={{ ...JOB, state: 'review' }} initial={history} />);
    const log = await screen.findByRole('log', { name: 'Lucky 的工作過程' });
    expect(
      // The helper is named as the accounts list has it once loaded, Lucky until then.
      await within(log).findByText(
        /^(Lucky|Personal) 讀到之前就完成了任務，會隨你下次回覆一起送出$/,
      ),
    ).toBeVisible();
    expect(within(log).queryByText('等待送達')).toBeNull();
  });

  it('draws the helper writing to the main account on the helper’s side, under its own name', async () => {
    const history = events([
      TASK,
      { kind: 'started', model: 'claude-sonnet' },
      { kind: 'text', text: 'Looking at the form.', group: 'g1' },
      {
        kind: 'message',
        from: 'helper',
        text: '要不要順便補上密碼強度提示？要的話請再派一個任務給我。',
        images: [],
      },
      { kind: 'message', from: 'user', text: 'Keep going', images: [], id: 'm1' },
    ]);
    renderWithProviders(<Harness job={JOB} initial={history} />);
    const log = await screen.findByRole('log', { name: 'Lucky 的工作過程' });
    const question = await within(log).findByText(/要不要順便補上密碼強度提示/);
    const message = question.closest('[data-from]');
    expect(message).toHaveAttribute('data-from', 'helper');
    expect(await within(log).findByText('Personal 寫給主帳號')).toBeInTheDocument();
    expect(message).toHaveTextContent(/Personal.*主帳號/);
    // Nothing to follow: the helper's own words are not "sent" or "delivered".
    expect(within(message as HTMLElement).queryByText(/送/)).toBeNull();
    expect(within(log).getByText('Work（主帳號）').closest('[data-from]')).toHaveAttribute(
      'data-from',
      'leader',
    );
    expect(within(log).getByText('你').closest('[data-from]')).toHaveAttribute('data-from', 'user');
  });

  it('draws a plain program’s output as one log, its errors marked', async () => {
    renderWithProviders(
      <Harness
        job={JOB}
        initial={events([
          { kind: 'started' },
          { kind: 'output', stream: 'stdout', text: 'compiling…\n\u001b[32mok\u001b[0m' },
          { kind: 'output', stream: 'stderr', text: 'warning: unused' },
        ])}
      />,
    );
    const output = await screen.findByRole('region', { name: '程式輸出' });
    expect(output).toHaveTextContent('compiling…');
    expect(within(output).getByText('ok')).toHaveAttribute('data-fg', '2');
    expect(within(output).getByText('warning: unused').closest('[data-stream]')).toHaveAttribute(
      'data-stream',
      'stderr',
    );
    expect(screen.getAllByRole('region', { name: '程式輸出' })).toHaveLength(1);
  });

  it('follows the newest row, and offers the way back once the person scrolled up', async () => {
    const start = events([TASK, { kind: 'text', text: 'Looking.' }]);
    renderWithProviders(<Harness job={JOB} initial={start} />);
    const log = await screen.findByRole('log');
    const scroller = log.parentElement?.parentElement as HTMLElement;
    const content = { height: 1200 };
    const scroll = measure(scroller, content);

    content.height = 1600;
    act(() => show([...start, ...events([{ kind: 'text', text: 'More.' }], 3)]));
    expect(scroll.top()).toBe(1200);
    expect(screen.queryByRole('button', { name: '跳到最新' })).toBeNull();

    scroller.scrollTop = 200;
    fireEvent.scroll(scroller);
    content.height = 2000;
    act(() =>
      show([
        ...start,
        ...events(
          [
            { kind: 'text', text: 'More.' },
            { kind: 'text', text: 'Yet.' },
          ],
          3,
        ),
      ]),
    );
    expect(scroll.top()).toBe(200);
    const jump = screen.getByRole('button', { name: '跳到最新' });
    fireEvent.click(jump);
    expect(scroll.top()).toBe(1600);
    expect(screen.queryByRole('button', { name: '跳到最新' })).toBeNull();
  });

  it('says older activity was trimmed, or asks the daemon for it', async () => {
    const later = events([{ kind: 'text', text: 'Late words' }], 900);
    const loadEarlier = vi.fn();
    const trimmed = renderWithProviders(<Harness job={JOB} initial={later} />);
    expect(await screen.findByText('更早的過程已刪除，以免佔用太多空間')).toBeVisible();
    expect(screen.queryByRole('button', { name: '顯示更早的內容' })).toBeNull();
    trimmed.unmount();

    renderWithProviders(
      <Harness job={JOB} initial={later} patch={{ hasEarlier: true }} loadEarlier={loadEarlier} />,
    );
    expect(screen.queryByText('更早的過程已刪除，以免佔用太多空間')).toBeNull();
    fireEvent.click(await screen.findByRole('button', { name: '顯示更早的內容' }));
    expect(loadEarlier).toHaveBeenCalledOnce();
  });

  it('keeps a subagent’s steps under its own line', async () => {
    renderWithProviders(
      <Harness
        job={JOB}
        initial={events([
          { kind: 'tool', id: 'a1', name: 'Task', input: { description: 'Explore the repo' } },
          { kind: 'tool', id: 's1', name: 'Grep', input: { pattern: 'login' }, parent: 'a1' },
          { kind: 'toolResult', id: 's1', output: 'src/form.ts', isError: false },
        ])}
      />,
    );
    const line = await screen.findByRole('button', { name: /子代理：Explore the repo/ });
    expect(line).toHaveTextContent('1 個步驟');
    expect(screen.queryByText(/login/)).toBeNull();
    fireEvent.click(line);
    expect(await screen.findByText(/login/)).toBeVisible();
  });

  it('says it works, and thinks only while thinking is the latest thing it did', async () => {
    const working = renderWithProviders(
      <Harness
        job={JOB}
        initial={events([
          { kind: 'started' },
          { kind: 'output', stream: 'stdout', text: 'goose is running' },
        ])}
      />,
    );
    expect((await screen.findAllByText(/工作中/))[0]).toBeInTheDocument();
    expect(screen.queryByText(/思考中/)).toBeNull();
    working.unmount();
    renderWithProviders(
      <Harness job={JOB} initial={events([{ kind: 'thinking', text: 'Hmm' }])} />,
    );
    expect((await screen.findAllByText(/思考中/))[0]).toBeInTheDocument();
  });

  it('keeps the plan to one line in a card, and whole but foldable on the board', async () => {
    const plan = events([
      {
        kind: 'todos',
        items: [
          { content: 'Read the form', status: 'completed' },
          { content: 'Check email', status: 'in_progress', activeForm: '正在檢查 email 格式' },
          { content: 'Write tests', status: 'pending' },
        ],
      },
      { kind: 'text', text: 'Working on it.' },
    ]);
    const card = renderWithProviders(<Harness job={JOB} initial={plan} isCompact />);
    const line = await screen.findByRole('button', { name: /計畫 1\/3/ });
    expect(line).toHaveTextContent('計畫 1/3 · 正在檢查 email 格式');
    expect(line).toHaveAttribute('aria-expanded', 'false');
    expect(screen.getByText('Write tests')).not.toBeVisible();
    fireEvent.click(line);
    expect(line).toHaveAttribute('aria-expanded', 'true');
    expect(screen.getByText('Write tests')).toBeVisible();
    card.unmount();

    renderWithProviders(<Harness job={JOB} initial={plan} />);
    const open = await screen.findByRole('button', { name: /計畫 1\/3/ });
    expect(open).toHaveAttribute('aria-expanded', 'true');
    expect(screen.getByText('Write tests')).toBeVisible();
    fireEvent.click(open);
    expect(screen.getByText('Write tests')).not.toBeVisible();
  });
});
