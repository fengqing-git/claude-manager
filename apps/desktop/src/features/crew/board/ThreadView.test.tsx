import { act, screen, waitFor, within } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { apiError, DaemonError } from '@/ipc/errors';
import type { CrewBoardMode, CrewGoal, CrewProject } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { crewMock } from '../crewTestKit';
import { resetReplies } from '../rail/inbox/useReplies';
import { ThreadView } from './ThreadView';
import { GOAL, last, PROJECT, sampleBoard, sampleThreads, withBoard } from './testKit';

let dispose: (() => void) | null = null;
afterEach(() => {
  dispose?.();
  dispose = null;
  resetReplies();
});

/** A thread of the sample board; `turn` changes the project's board as its settings do. */
function open(thread: string, board: CrewBoardMode = 'on') {
  const { connection, crew } = crewMock();
  dispose = connection.dispose;
  const { calls } = withBoard(connection);
  const handlers = crew.handlers();
  const project = (handlers['crew.projects'](null as never) as CrewProject[]).find(
    (one) => one.id === PROJECT,
  ) as CrewProject;
  const goal = (handlers['crew.goals']({ project: PROJECT } as never) as CrewGoal[]).find(
    (one) => one.id === GOAL,
  );
  const onOpenTask = vi.fn();
  let turnTo: (board: CrewBoardMode) => void = () => {};
  function Side() {
    const [mode, setMode] = useState(board);
    turnTo = setMode;
    return (
      <ThreadView
        project={{ ...project, board: mode }}
        goal={goal}
        thread={thread}
        backTo="討論"
        onBack={() => {}}
        onOpenTask={onOpenTask}
      />
    );
  }
  const rendered = renderWithProviders(<Side />, { connection });
  const turn = (to: CrewBoardMode) => act(() => turnTo(to));
  return { ...rendered, connection, calls, onOpenTask, turn };
}

const view = () => screen.findByRole('region', { name: /^討論：/ });

describe('a thread at the side', () => {
  it('shows every post as a card with who wrote it, its kind, its task and its paths', async () => {
    const { user, onOpenTask } = open('h6done');
    const thread = await view();
    const posts = await within(thread).findAllByRole('article');
    expect(posts.map((post) => post.getAttribute('aria-label')?.split('，').slice(0, 2))).toEqual([
      ['前端', '問'],
      ['後端', '答'],
    ]);
    const [, answer] = posts as [HTMLElement, HTMLElement];
    expect(within(answer).getByText('30 分鐘，寫在 src/auth/reset.rs:18。')).toBeInTheDocument();
    expect(
      within(answer).getByRole('button', { name: '打開 src/auth/reset.rs:18' }),
    ).toBeInTheDocument();
    expect(within(answer).getByText('前端')).toBeInTheDocument();
    await user.click(within(answer).getByRole('button', { name: /登入狀態與權杖更新/ }));
    expect(onOpenTask).toHaveBeenCalledWith('t00003');
    expect(within(thread).getByText('已答')).toBeInTheDocument();
  });

  it('offers to wake a done task only for a question it was asked', async () => {
    open('h3wake');
    const thread = await view();
    expect(await within(thread).findByRole('button', { name: '叫醒它回答' })).toBeInTheDocument();
    expect(within(thread).getByText('被問的任務現在答不了')).toBeInTheDocument();
  });

  it('does not offer it for a question to a task at work', async () => {
    open('h1ask');
    const thread = await view();
    await within(thread).findAllByRole('article');
    expect(within(thread).queryByRole('button', { name: '叫醒它回答' })).toBeNull();
  });

  it('wakes it on request', async () => {
    const { user, calls } = open('h3wake');
    const thread = await view();
    await user.click(await within(thread).findByRole('button', { name: '叫醒它回答' }));
    await waitFor(() =>
      expect(last(calls, 'crew.boardWake')).toEqual({
        method: 'crew.boardWake',
        params: { thread: 'h3wake' },
      }),
    );
  });

  it('replies with Return, breaks lines with Shift-Return, and keeps the words on Escape', async () => {
    const { user, calls } = open('h1ask');
    const thread = await view();
    const box = await within(thread).findByRole('textbox', { name: '回答這串的問題' });
    await user.click(box);
    await user.keyboard('沿用 401{Shift>}{Enter}{/Shift}理由見規格');
    expect(box).toHaveValue('沿用 401\n理由見規格');
    await user.keyboard('{Escape}');
    expect(box).not.toHaveFocus();
    expect(box).toHaveValue('沿用 401\n理由見規格');
    await user.click(box);
    await user.keyboard('{Enter}');
    await waitFor(() =>
      expect(last(calls, 'crew.boardPost')).toEqual({
        method: 'crew.boardPost',
        params: { goal: GOAL, thread: 'h1ask', kind: 'answer', text: '沿用 401\n理由見規格' },
      }),
    );
    await waitFor(() => expect(box).toHaveValue(''));
  });

  it('decides in the person’s words, and goes back to a reply on Escape', async () => {
    const { user, calls } = open('h1ask');
    const thread = await view();
    await user.click(await within(thread).findByRole('button', { name: '我來決定' }));
    const box = within(thread).getByRole('textbox', { name: '寫下決定，會釘在目標最上面' });
    expect(box).toHaveFocus();
    await user.keyboard('改 403');
    await user.keyboard('{Escape}');
    expect(within(thread).getByRole('textbox', { name: '回答這串的問題' })).toHaveValue('改 403');
    await user.click(within(thread).getByRole('button', { name: '我來決定' }));
    await user.keyboard('{Enter}');
    await waitFor(() =>
      expect(last(calls, 'crew.boardSettle')).toEqual({
        method: 'crew.boardSettle',
        params: { thread: 'h1ask', to: 'decided', text: '改 403' },
      }),
    );
  });

  it('asks in a thread that holds no question, never answering it', async () => {
    const { user, calls } = open('h2warn');
    const thread = await view();
    // A warning asks nothing: the box asks whoever wrote it.
    const box = await within(thread).findByRole('textbox', { name: '問後端' });
    expect(within(thread).queryByRole('textbox', { name: '回答這串的問題' })).toBeNull();
    await user.click(box);
    await user.keyboard('改名後前端要改哪些檔？{Enter}');
    await waitFor(() =>
      expect(last(calls, 'crew.boardPost')).toEqual({
        method: 'crew.boardPost',
        params: {
          goal: GOAL,
          thread: 'h2warn',
          kind: 'question',
          to: ['t00003'],
          text: '改名後前端要改哪些檔？',
        },
      }),
    );
    expect(calls.some((call) => call.params.kind === 'answer')).toBe(false);
  });

  it('asks nobody until someone is chosen where the thread names nobody to ask', async () => {
    const { user, calls } = open('h5sys');
    const thread = await view();
    const box = await within(thread).findByRole('textbox', { name: '先按 @ 選要問誰' });
    await user.click(box);
    await user.keyboard('這兩個誰先合？{Enter}');
    expect(calls.some((call) => call.method === 'crew.boardPost')).toBe(false);
    await user.click(within(thread).getByRole('button', { name: '問成員或駕駛員' }));
    await user.click(await screen.findByRole('menuitem', { name: '駕駛員' }));
    await user.click(within(thread).getByRole('textbox', { name: '問駕駛員' }));
    await user.keyboard('{Enter}');
    await waitFor(() =>
      expect(last(calls, 'crew.boardPost')?.params).toMatchObject({
        kind: 'question',
        isToLead: true,
        text: '這兩個誰先合？',
      }),
    );
  });

  it('never says 「待送」 of 駕駛員, whose reading is not followed', async () => {
    open('h3wake');
    const thread = await view();
    const [question] = await within(thread).findAllByRole('article');
    const reached = within(question as HTMLElement).getByRole('list', { name: '送給' });
    expect(reached).toHaveTextContent('駕駛員');
    expect(reached).not.toHaveTextContent('待送');
  });

  it('gives it to 駕駛員', async () => {
    const { user, calls } = open('h1ask');
    const thread = await view();
    await user.click(await within(thread).findByRole('button', { name: '交給駕駛員' }));
    await waitFor(() =>
      expect(last(calls, 'crew.boardSettle')).toEqual({
        method: 'crew.boardSettle',
        params: { thread: 'h1ask', to: 'lead' },
      }),
    );
  });

  it('takes no more words once put away, and opens again', async () => {
    open('h7closed');
    const closed = await view();
    expect(await within(closed).findByText('這串已收起')).toBeInTheDocument();
    expect(within(closed).queryByRole('textbox')).toBeNull();
    expect(within(closed).getByRole('button', { name: '重開' })).toBeInTheDocument();
  });
});

describe('a thread while the project’s board is off', () => {
  const OFF = '討論板已關，不能回覆。到「專案設定」把「討論板」改成「開」就能回覆。';
  const REPLY = { name: '回答這串的問題' };
  const DECIDE = { name: '我來決定' };

  it('says where it is turned on instead of taking words, and keeps what still works', async () => {
    const { user, calls } = open('h1ask', 'off');
    const thread = await view();
    const line = await within(thread).findByText(OFF);
    expect(within(thread).getAllByRole('status')).toContain(line);
    expect(within(thread).queryByRole('textbox')).toBeNull();
    expect(within(thread).queryByRole('button', DECIDE)).toBeNull();
    expect(within(thread).getByRole('button', { name: '收起' })).toBeInTheDocument();
    await user.click(within(thread).getByRole('button', { name: '交給駕駛員' }));
    await waitFor(() =>
      expect(last(calls, 'crew.boardSettle')?.params).toEqual({ thread: 'h1ask', to: 'lead' }),
    );
  });

  it('still wakes a done task to answer', async () => {
    const { user, calls } = open('h3wake', 'off');
    const thread = await view();
    await user.click(await within(thread).findByRole('button', { name: '叫醒它回答' }));
    await waitFor(() =>
      expect(last(calls, 'crew.boardWake')?.params).toEqual({ thread: 'h3wake' }),
    );
    expect(within(thread).getByText(OFF)).toBeInTheDocument();
  });

  it('leaves a thread put away its own line', async () => {
    open('h7closed', 'off');
    const thread = await view();
    expect(await within(thread).findByText('這串已收起')).toBeInTheDocument();
    expect(within(thread).queryByText(OFF)).toBeNull();
    expect(within(thread).getByRole('button', { name: '重開' })).toBeInTheDocument();
  });

  it('takes the person’s words where members reach 駕駛員 only', async () => {
    open('h1ask', 'lead_only');
    const thread = await view();
    expect(await within(thread).findByRole('textbox', REPLY)).toBeInTheDocument();
    expect(within(thread).getByRole('button', DECIDE)).toBeInTheDocument();
    expect(within(thread).queryByText(OFF)).toBeNull();
  });

  it('gives the box back once it is on, with the words and the keyboard it had', async () => {
    const { user, turn } = open('h1ask');
    const thread = await view();
    await user.click(await within(thread).findByRole('textbox', REPLY));
    await user.keyboard('沿用 401');
    turn('off');
    expect(within(thread).queryByRole('textbox')).toBeNull();
    expect(within(thread).getByText(OFF)).toHaveFocus();
    turn('on');
    const box = within(thread).getByRole('textbox', REPLY);
    expect(box).toHaveValue('沿用 401');
    expect(box).toHaveFocus();
  });

  it('takes the keyboard from a button that goes, and from nothing else', async () => {
    const { turn } = open('h1ask');
    const thread = await view();
    const close = await within(thread).findByRole('button', { name: '收起' });
    act(() => close.focus());
    turn('off');
    expect(close).toHaveFocus();
    turn('on');
    expect(close).toHaveFocus();
    act(() => within(thread).getByRole('button', DECIDE).focus());
    turn('off');
    expect(within(thread).getByText(OFF)).toHaveFocus();
  });

  it('keeps words that were on their way as it was turned off', async () => {
    const { user, connection, turn } = open('h1ask');
    const thread = await view();
    const call = connection.client.call.bind(connection.client);
    let refuse = () => {};
    const asked = vi.spyOn(connection.client, 'call');
    asked.mockImplementation((method, ...params) => {
      if (method !== 'crew.boardPost') return call(method, ...params);
      return new Promise<never>((_answer, reject) => {
        const error = apiError('invalid_request', 'the board is off', { reason: 'not_now' });
        refuse = () => reject(new DaemonError(error));
      });
    });
    await user.click(await within(thread).findByRole('textbox', REPLY));
    await user.keyboard('沿用 401{Enter}');
    await waitFor(() => expect(asked).toHaveBeenCalledWith('crew.boardPost', expect.anything()));
    turn('off');
    expect(within(thread).getByText(OFF)).toBeInTheDocument();
    await act(async () => refuse());
    turn('on');
    const box = within(thread).getByRole('textbox', REPLY);
    expect(box).toHaveValue('沿用 401');
    await waitFor(() => expect(box).not.toHaveAttribute('readonly'));
  });
});

it('says quietly that a post was read from a member’s text', async () => {
  const { connection, crew } = crewMock();
  dispose = connection.dispose;
  const threads = sampleThreads();
  const asked = threads.find((one) => one.id === 'h1ask');
  if (asked?.posts[0]) Object.assign(asked.posts[0], { isFromText: true });
  withBoard(connection, sampleBoard(threads));
  const project = (crew.handlers()['crew.projects'](null as never) as CrewProject[]).find(
    (one) => one.id === PROJECT,
  ) as CrewProject;
  renderWithProviders(
    <ThreadView
      project={project}
      goal={undefined}
      thread="h1ask"
      backTo="討論"
      onBack={() => {}}
      onOpenTask={() => {}}
    />,
    { connection },
  );
  const [post] = await within(await view()).findAllByRole('article');
  expect(within(post as HTMLElement).getByText('從文字讀出')).toHaveAttribute(
    'title',
    '它沒有討論板工具：這則是從它最後一則訊息的文字讀出來的',
  );
  expect(post).toHaveAccessibleName(/^前端，問，從文字讀出，/);
});
