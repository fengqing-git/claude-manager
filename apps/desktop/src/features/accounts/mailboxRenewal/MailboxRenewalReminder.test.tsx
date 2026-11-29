import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { useSyncExternalStore } from 'react';
import { I18nProvider } from 'react-aria-components';
import { I18nextProvider } from 'react-i18next';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { i18n } from '@/i18n';
import type { InstanceView, MailboxRenewal } from '@/ipc/types';
import { sampleInstance } from '@/test/fixtures';
import { MailboxRenewalReminder } from './MailboxRenewalReminder';
import { fillPlaceholders } from './renewalText';

vi.mock('@/ipc/DaemonProvider', () => ({
  useDaemon: () => ({ call: () => new Promise(() => {}) }),
}));

// The accounts as the daemon's status events would leave them.
let current: InstanceView[] = [];
const listeners = new Set<() => void>();
vi.mock('@/ipc/queries', () => ({
  useInstances: () => ({
    data: useSyncExternalStore(
      (listener) => {
        listeners.add(listener);
        return () => listeners.delete(listener);
      },
      () => current,
    ),
  }),
}));

function show(views: InstanceView[]) {
  act(() => {
    current = views;
    for (const listener of listeners) listener();
  });
}

const MINUTE = 60_000;
const SEAT = 'seat@example.com';

function renewal(patch: Partial<MailboxRenewal> = {}): MailboxRenewal {
  return {
    email: SEAT,
    expiresAt: '2026-11-21T12:00:00Z',
    expired: false,
    daysLeft: 2,
    intervalMinutes: 30,
    title: '帳號即將到期',
    body: '{email} 將於 {date} 到期（剩 {days} 天）。請聯絡公司財務續期，以免影響使用。',
    ...patch,
  };
}

function account(
  name: 'work' | 'personal',
  state: 'running' | 'stopped',
  due: MailboxRenewal | null = renewal(),
): InstanceView {
  const view = sampleInstance(name);
  return {
    ...view,
    instance: { ...view.instance, avatar: null },
    status: { ...view.status, state: { kind: state }, renewal: due ?? undefined },
  };
}

const advance = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));

// Testing Library's user events wait on a timer of their own, which fake timers never fire;
// these are the events a click and the Escape key end in.
function press(button: HTMLElement) {
  act(() => {
    fireEvent.click(button);
  });
}

function pressEscape() {
  act(() => {
    fireEvent.keyDown(document.activeElement ?? document.body, { key: 'Escape' });
  });
}

function renderReminder() {
  render(
    <I18nextProvider i18n={i18n}>
      <QueryClientProvider client={new QueryClient()}>
        <I18nProvider locale="zh-TW">
          <MailboxRenewalReminder />
        </I18nProvider>
      </QueryClientProvider>
    </I18nextProvider>,
  );
}

const reminder = () => screen.queryByRole('alertdialog');

describe('the mailbox renewal reminder', () => {
  beforeEach(async () => {
    await i18n.changeLanguage('zh-TW');
    vi.useFakeTimers({ now: Date.parse('2026-11-19T09:00:00Z') });
    current = [];
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it('shows when the account starts running, with the company’s words filled in', async () => {
    renderReminder();
    show([account('work', 'stopped')]);
    await advance(0);
    expect(reminder()).not.toBeInTheDocument();

    show([account('work', 'running')]);
    await advance(0);
    const dialog = screen.getByRole('alertdialog', { name: '帳號即將到期' });
    expect(within(dialog).getByText('Work')).toBeVisible();
    expect(within(dialog).getByText(SEAT)).toBeVisible();
    expect(within(dialog).getByText('剩 2 天')).toBeVisible();
    expect(
      within(dialog).getByText(
        'seat@example.com 將於 2026年11月21日 到期（剩 2 天）。請聯絡公司財務續期，以免影響使用。',
      ),
    ).toBeVisible();
    expect(within(dialog).getByText('關閉後，30 分鐘後會再次提醒。')).toBeVisible();
    expect(within(dialog).getByRole('list', { name: '需要續期的帳號' })).toBeVisible();
    expect(within(dialog).getByRole('button', { name: '我知道了' })).toHaveFocus();
    expect(within(dialog).getAllByRole('button')).toHaveLength(1);
  });

  it('comes back after the interval once closed, and at once whenever the account starts', async () => {
    renderReminder();
    show([account('work', 'running', renewal({ intervalMinutes: 45 }))]);
    await advance(0);
    press(screen.getByRole('button', { name: '我知道了' }));
    await advance(0);
    expect(reminder()).not.toBeInTheDocument();

    await advance(45 * MINUTE - 1000);
    expect(reminder()).not.toBeInTheDocument();
    await advance(1000);
    expect(screen.getByRole('alertdialog', { name: '帳號即將到期' })).toBeVisible();

    // Escape closes it the same way, once focus has moved in (a frame after a virtual click).
    await advance(100);
    expect(screen.getByRole('button', { name: '我知道了' })).toHaveFocus();
    pressEscape();
    await advance(0);
    expect(reminder()).not.toBeInTheDocument();

    // Snoozed, but the account stops and starts again: it shows at once.
    show([account('work', 'stopped')]);
    await advance(MINUTE);
    expect(reminder()).not.toBeInTheDocument();
    show([account('work', 'running', renewal({ intervalMinutes: 45 }))]);
    await advance(0);
    expect(screen.getByRole('alertdialog')).toBeVisible();
  });

  it('shows when the renewal first appears while the account runs, and never while stopped', async () => {
    renderReminder();
    show([account('work', 'running', null), account('personal', 'stopped')]);
    await advance(10 * MINUTE);
    expect(reminder()).not.toBeInTheDocument();
    show([account('work', 'running'), account('personal', 'stopped')]);
    await advance(0);
    const dialog = screen.getByRole('alertdialog', { name: '帳號即將到期' });
    expect(within(dialog).queryByText('Personal')).not.toBeInTheDocument();
  });

  it('waits while another dialog is open, and never closes it', async () => {
    renderReminder();
    const other = document.createElement('div');
    other.setAttribute('data-modal-overlay', '');
    other.setAttribute('role', 'dialog');
    document.body.append(other);
    show([account('work', 'running')]);
    await advance(5 * MINUTE);
    expect(reminder()).not.toBeInTheDocument();
    expect(other).toBeInTheDocument();

    act(() => other.remove());
    await advance(0);
    expect(screen.getByRole('alertdialog', { name: '帳號即將到期' })).toBeVisible();
  });

  it('puts several accounts in one dialog, the expired one first', async () => {
    renderReminder();
    show([
      account('work', 'running'),
      account(
        'personal',
        'running',
        renewal({
          email: 'old@example.com',
          expired: true,
          daysLeft: -1,
          expiresAt: '2026-11-18T12:00:00Z',
          title: '帳號已到期',
          body: '{email} 已於 {date} 到期。請盡快聯絡公司財務續期。',
          intervalMinutes: 60,
        }),
      ),
    ]);
    await advance(0);
    const dialog = screen.getByRole('alertdialog', { name: '2 個帳號需要續期' });
    expect(screen.getAllByRole('alertdialog')).toHaveLength(1);
    const rows = within(dialog).getAllByRole('listitem');
    expect(rows.map((row) => row.textContent)).toEqual([
      'P' +
        'Personal' +
        'old@example.com' +
        '已到期' +
        'old@example.com 已於 2026年11月18日 到期。請盡快聯絡公司財務續期。',
      'W' +
        'Work' +
        SEAT +
        '剩 2 天' +
        'seat@example.com 將於 2026年11月21日 到期（剩 2 天）。請聯絡公司財務續期，以免影響使用。',
    ]);

    // Closing snoozes each seat for its own interval.
    press(within(dialog).getByRole('button', { name: '我知道了' }));
    await advance(30 * MINUTE);
    const again = screen.getByRole('alertdialog', { name: '2 個帳號需要續期' });
    expect(within(again).getAllByRole('listitem')).toHaveLength(2);
  });

  it('goes away once the mailbox is renewed', async () => {
    renderReminder();
    show([account('work', 'running')]);
    await advance(0);
    expect(screen.getByRole('alertdialog')).toBeVisible();
    show([account('work', 'running', null)]);
    await advance(1000);
    expect(reminder()).not.toBeInTheDocument();
    await advance(60 * MINUTE);
    expect(reminder()).not.toBeInTheDocument();
  });

  it('says it in the app’s own words when the company has none', async () => {
    renderReminder();
    show([
      account(
        'work',
        'running',
        renewal({ title: undefined, body: undefined, expired: true, daysLeft: 0 }),
      ),
    ]);
    await advance(0);
    const dialog = screen.getByRole('alertdialog', { name: '帳號已到期' });
    expect(
      within(dialog).getByText(
        'seat@example.com 已於 2026年11月21日 到期。請盡快聯絡公司財務續期。',
      ),
    ).toBeVisible();
    expect(within(dialog).getByText('已到期')).toBeVisible();
  });
});

describe('the company’s placeholders', () => {
  const values = { email: 'a{date}@example.com', date: '2026年11月21日', days: '2' };

  it('are filled in one pass, leaving other braces alone', () => {
    expect(fillPlaceholders('{email} 於 {date} 到期，剩 {days} 天 {name}', values)).toBe(
      'a{date}@example.com 於 2026年11月21日 到期，剩 2 天 {name}',
    );
    expect(fillPlaceholders('{days}{days}', values)).toBe('22');
  });
});
