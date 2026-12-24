import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { amendToast, showToast, type ToastMessage, toastQueue } from './Toast';
import { keepsToastsAbove } from './toastFoot';

let dispose = () => {};
afterEach(() => {
  dispose();
  dispose = () => {};
  toastQueue.clear();
  vi.useRealTimers();
});

describe('showToast', () => {
  it('shows the same words once, however often they come', () => {
    const error = { title: '要求的內容不正確', description: '請檢查輸入的內容後再試一次。' };
    showToast({ ...error, tone: 'error' });
    showToast({ ...error, tone: 'error' });
    const last = showToast({ ...error, tone: 'error' });
    expect(toastQueue.visibleToasts.map((toast) => toast.key)).toEqual([last]);
  });

  it('keeps different notifications side by side', () => {
    showToast({ title: '已複製' });
    showToast({ title: '已複製', tone: 'success' });
    showToast({ title: '已刪除等待中的訊息' });
    expect(toastQueue.visibleToasts).toHaveLength(3);
  });
});

describe('a toast that waits for somebody', () => {
  const MINUTE = 60_000;
  const isThere = () => screen.queryByRole('alertdialog', { name: '搬好了' }) !== null;
  const pass = (ms: number) => act(() => vi.advanceTimersByTime(ms));

  async function show(message: Partial<ToastMessage> = {}) {
    vi.spyOn(document, 'hasFocus').mockReturnValue(true);
    const { unmount } = renderWithProviders(<div data-testid="page" />);
    dispose = () => {
      unmount();
      vi.useRealTimers();
      vi.restoreAllMocks();
    };
    await screen.findByTestId('page');
    vi.useFakeTimers();
    act(() => {
      showToast({ title: '搬好了', waitsForSomebody: true, ...message }, { timeout: 15_000 });
    });
  }

  it('is there however late the person comes, and then for its time', async () => {
    await show();
    pass(60 * MINUTE);
    expect(isThere()).toBe(true);
    fireEvent.keyDown(document.body, { key: 'a' });
    pass(14_000);
    expect(isThere()).toBe(true);
    pass(2_000);
    expect(isThere()).toBe(false);
  });

  it('counts coming back to the window as being there', async () => {
    vi.spyOn(document, 'hasFocus').mockReturnValue(true);
    await show();
    vi.spyOn(document, 'hasFocus').mockReturnValue(false);
    fireEvent(window, new Event('blur'));
    fireEvent.keyDown(document.body, { key: 'a' });
    pass(MINUTE);
    expect(isThere()).toBe(true);
    vi.spyOn(document, 'hasFocus').mockReturnValue(true);
    fireEvent(window, new Event('focus'));
    pass(16_000);
    expect(isThere()).toBe(false);
  });

  it('is only one that says so', async () => {
    await show({ waitsForSomebody: undefined });
    pass(16_000);
    expect(isThere()).toBe(false);
  });
});

describe('where toasts stand', () => {
  /** A message box across the foot of the window, 128 high; jsdom lays nothing out. */
  function MessageBox() {
    const ref = (box: HTMLElement | null) => {
      if (box) {
        Object.defineProperties(box, {
          offsetTop: { configurable: true, value: window.innerHeight - 128 },
          offsetWidth: { configurable: true, value: window.innerWidth },
        });
      }
      return keepsToastsAbove(box);
    };
    return <div ref={ref} data-testid="box" />;
  }

  const foot = () => screen.getByRole('region', { name: /通知/ }).style.getPropertyValue('--_foot');
  const show = (message: ToastMessage) => {
    let key = '';
    act(() => {
      key = showToast(message);
    });
    return key;
  };

  it('is the corner, but above the message box while one of them leaves it free', async () => {
    const { unmount } = renderWithProviders(<MessageBox />);
    dispose = unmount;
    await screen.findByTestId('box');
    show({ title: '已複製', tone: 'success' });
    expect(foot()).toBe('');
    const key = show({ title: '已倒回', leavesBoxFree: true });
    expect(foot()).toBe('138px');
    act(() => toastQueue.close(key));
    expect(foot()).toBe('');
  });
});

describe('a toast that asks something', () => {
  /** One that comes up while somebody types. */
  async function ask() {
    const heard = { later: vi.fn(), yes: vi.fn(), close: vi.fn() };
    const { user, unmount } = renderWithProviders(
      <>
        <input aria-label="訊息" />
        <div className="xterm">
          <textarea aria-label="終端機" />
        </div>
      </>,
    );
    dispose = unmount;
    const field = await screen.findByRole('textbox', { name: '訊息' });
    await user.click(field);
    let key = '';
    act(() => {
      key = showToast(
        {
          title: '要用這個帳號嗎？',
          description: 'studio@example.com',
          decline: { label: '以後再說', onAction: heard.later },
          action: { label: '好', onAction: heard.yes },
        },
        { onClose: heard.close },
      );
    });
    const toast = screen.getByRole('alertdialog', { name: '要用這個帳號嗎？' });
    const button = (name: string) => within(toast).getByRole('button', { name });
    return { user, field, heard, key, toast, button };
  }

  it('waits for one of its two answers, with no cross and no time to run out', async () => {
    const { toast } = await ask();
    const buttons = within(toast).getAllByRole('button');
    expect(buttons.map((button) => button.textContent)).toEqual(['以後再說', '好']);
    expect(toastQueue.visibleToasts[0]?.timer).toBeUndefined();
    // Read out when a screen reader is done with what it says.
    expect(within(toast).getByRole('alert')).toHaveAttribute('aria-live', 'polite');
  });

  describe('while others come', () => {
    const isShown = (name: string) => screen.queryByRole('alertdialog', { name }) !== null;
    const tell = (...titles: string[]) => {
      for (const title of titles) {
        act(() => {
          showToast({ title });
        });
      }
    };

    it('stays in sight, beside the two newest', async () => {
      const { user, heard, toast, button } = await ask();
      tell('已複製', '已改名', '已移除');
      expect(toast).toBeInTheDocument();
      expect(isShown('已改名')).toBe(true);
      expect(isShown('已移除')).toBe(true);
      await user.click(button('好'));
      expect(heard.yes).toHaveBeenCalledTimes(1);
    });

    it('leaves each of them its time', async () => {
      const { toast } = await ask();
      vi.useFakeTimers();
      const pass = (ms: number) => act(() => vi.advanceTimersByTime(ms));
      tell('已複製', '已改名', '已移除');
      expect(isShown('已複製')).toBe(false);
      // The two newer ones are gone, and it is back for as long as any other.
      pass(5000);
      expect(isShown('已移除')).toBe(false);
      expect(isShown('已複製')).toBe(true);
      pass(4900);
      expect(isShown('已複製')).toBe(true);
      pass(200);
      expect(isShown('已複製')).toBe(false);
      expect(toast).toBeInTheDocument();
    });
  });

  it.each([
    ['以後再說', 'later', 'yes'],
    ['好', 'yes', 'later'],
  ] as const)('goes with 「%s」, and only that is heard', async (name, given, other) => {
    const { user, heard, button } = await ask();
    await user.click(button(name));
    expect(heard[given]).toHaveBeenCalledTimes(1);
    expect(heard[other]).not.toHaveBeenCalled();
    expect(heard.close).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole('alertdialog')).toBeNull();
  });

  it('asks something else where it stands', async () => {
    const { user, heard, key, toast, button } = await ask();
    const yes = vi.fn();
    act(() =>
      amendToast(key, {
        title: '要用另一個帳號嗎？',
        decline: { label: '以後再說', onAction: heard.later },
        action: { label: '好', onAction: yes },
      }),
    );
    expect(screen.getByRole('alertdialog', { name: '要用另一個帳號嗎？' })).toBe(toast);
    expect(within(toast).queryByText('studio@example.com')).toBeNull();
    await user.click(button('好'));
    expect(yes).toHaveBeenCalledTimes(1);
    expect(heard.yes).not.toHaveBeenCalled();
    expect(heard.close).toHaveBeenCalledTimes(1);
  });

  it('goes out of sight where it stands, and comes back as it was', async () => {
    const { heard, key, toast } = await ask();
    const question = {
      title: '要用這個帳號嗎？',
      decline: { label: '以後再說', onAction: heard.later },
    };
    act(() => amendToast(key, { ...question, isAside: true }));
    expect(toast).toHaveAttribute('data-aside');
    act(() => amendToast(key, question));
    expect(toast).not.toHaveAttribute('data-aside');
    expect(heard.close).not.toHaveBeenCalled();
  });

  it.each(['以後再說', '好'])('gives the focus back before 「%s」 is heard', async (name) => {
    const { user, field, heard, button } = await ask();
    const had: (Element | null)[] = [];
    for (const answer of [heard.later, heard.yes]) {
      answer.mockImplementation(() => had.push(document.activeElement));
    }
    await user.click(button(name));
    expect(had).toEqual([field]);
    expect(field).toHaveFocus();
  });

  it('gives it back to where F6 came from as well', async () => {
    const { user, field, button } = await ask();
    await user.keyboard('{F6}');
    await waitFor(() => expect(screen.getByRole('region', { name: '通知' })).toHaveFocus());
    await user.tab();
    await user.tab();
    await user.tab();
    expect(button('好')).toHaveFocus();
    await user.keyboard('{Enter}');
    expect(field).toHaveFocus();
    // With nothing there any more, the key is everybody's again.
    await waitFor(() => expect(screen.queryByRole('region', { name: '通知' })).toBeNull());
    expect(fireEvent.keyDown(field, { key: 'F6' })).toBe(true);
  });

  it('leaves F6 to a program in the terminal', async () => {
    await ask();
    const terminal = screen.getByRole('textbox', { name: '終端機' });
    act(() => terminal.focus());
    expect(fireEvent.keyDown(terminal, { key: 'F6' })).toBe(true);
    expect(terminal).toHaveFocus();
  });

  it('is not where F6 leads while it is out of sight', async () => {
    const { field, heard, key } = await ask();
    const question = {
      title: '要用這個帳號嗎？',
      decline: { label: '以後再說', onAction: heard.later },
    };
    act(() => amendToast(key, { ...question, isAside: true }));
    expect(fireEvent.keyDown(field, { key: 'F6' })).toBe(true);
    expect(field).toHaveFocus();
    act(() => amendToast(key, question));
    expect(fireEvent.keyDown(field, { key: 'F6' })).toBe(false);
    expect(screen.getByRole('region', { name: '通知' })).toHaveFocus();
  });

  it('leaves the focus where somebody types, and is reached with F6 and then Tab', async () => {
    const { user, field, toast, button } = await ask();
    expect(field).toHaveFocus();
    await user.keyboard('{F6}');
    await waitFor(() => expect(screen.getByRole('region', { name: '通知' })).toHaveFocus());
    await user.tab();
    expect(toast).toHaveFocus();
    await user.tab();
    expect(button('以後再說')).toHaveFocus();
    await user.tab();
    expect(button('好')).toHaveFocus();
  });
});
