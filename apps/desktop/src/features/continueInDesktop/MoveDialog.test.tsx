import { act, screen, waitFor, within } from '@testing-library/react';
import { useEffect } from 'react';
import { describe, expect, it, vi } from 'vitest';
import { useDialogs } from '@/app/dialogs';
import type { Language } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import type { Work } from './work';

let closeFromOutside = () => {};

function Ask({ work, answer }: { work: Work; answer: (choice: unknown) => void }) {
  const dialogs = useDialogs();
  // biome-ignore lint/correctness/useExhaustiveDependencies: once, when shown
  useEffect(() => {
    closeFromOutside = () => dialogs.close();
    dialogs.open({ kind: 'continueInDesktop', work, answer });
  }, []);
  return null;
}

function ask(work: Partial<Work> = {}, language: Language = 'zh-CN') {
  const answer = vi.fn();
  const rendered = renderWithProviders(
    <Ask work={{ kind: 'working', tasks: 0, queued: 0, button: null, ...work }} answer={answer} />,
    { language },
  );
  return { ...rendered, answer };
}

describe('taking a conversation still at work to Claude Desktop', () => {
  it('suggests waiting for the turn, and says what stopping it cuts off', async () => {
    const { answer, unmount } = ask();
    const dialog = await screen.findByRole('alertdialog', { name: 'Claude 正在回复这段对话' });
    expect(dialog).toHaveTextContent('同一段对话不能两边同时写');
    expect(dialog).toHaveTextContent('没写完的回复会断在这里');
    const buttons = within(dialog).getAllByRole('button');
    expect(buttons.map((button) => button.textContent)).toEqual([
      '等它做完再过去',
      '现在停下，马上过去',
      '取消',
    ]);
    expect(buttons[0]).toHaveAttribute('data-variant', 'primary');
    expect(buttons[0]).toHaveFocus();
    expect(answer).not.toHaveBeenCalled();
    unmount();
  });

  it.each([
    ['等它做完再过去', 'wait'],
    ['现在停下，马上过去', 'stop'],
    ['取消', null],
  ])('%s', async (button, choice) => {
    const { user, answer, unmount } = ask();
    await user.click(await screen.findByRole('button', { name: button }));
    await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
    expect(answer.mock.calls[0]).toEqual([choice]);
    unmount();
  });

  it('leaves the conversation here when the person presses Esc', async () => {
    const { user, answer, unmount } = ask();
    await screen.findByRole('alertdialog');
    await user.keyboard('{Escape}');
    await waitFor(() => expect(answer).toHaveBeenCalled());
    expect(answer.mock.calls[0]).toEqual([null]);
    unmount();
  });

  it('leaves it here when something else closes the question, as the sign-in screen does', async () => {
    const { answer, unmount } = ask();
    await screen.findByRole('alertdialog');
    expect(answer).not.toHaveBeenCalled();
    act(() => closeFromOutside());
    expect(answer).toHaveBeenCalledExactlyOnceWith(null);
    unmount();
  });

  it('counts the tasks and the messages that go with it', async () => {
    const { unmount } = ask({ tasks: 2, queued: 1 });
    const dialog = await screen.findByRole('alertdialog');
    expect(dialog).toHaveTextContent('还在跑的 2 个后台任务也会停掉。');
    expect(dialog).toHaveTextContent('排队的 1 条消息会留在这里，等你回到这里继续时再发送。');
    unmount();
  });

  it.each([
    ['sendNow', '立即发送'],
    ['retry', '重新发送'],
  ] as const)('says which button sends what waits for the person: %s', async (button, name) => {
    const { unmount } = ask({ kind: 'tasks', tasks: 1, queued: 2, button });
    const dialog = await screen.findByRole('alertdialog');
    expect(dialog).toHaveTextContent(`先留着的 2 条消息还在这里，等你回到这里按“${name}”再发送。`);
    expect(dialog).not.toHaveTextContent('继续时再发送');
    unmount();
  });

  it('says the tasks once when they are all that runs', async () => {
    const { unmount } = ask({ kind: 'tasks', tasks: 3 });
    const dialog = await screen.findByRole('alertdialog', { name: '这段对话还有后台任务在跑' });
    expect(dialog.textContent?.match(/后台任务会停掉|后台任务也会停掉/g)).toHaveLength(1);
    unmount();
  });

  it('puts a space between the sentences where the language has one', async () => {
    const { unmount } = ask({ tasks: 1 }, 'en');
    const dialog = await screen.findByRole('alertdialog', {
      name: 'Claude is replying in this conversation',
    });
    expect(dialog).toHaveTextContent('ends here. Its background task stops too.');
    unmount();
  });
});
