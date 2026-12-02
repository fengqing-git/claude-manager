import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import { renderWithProviders } from '@/test/renderWithProviders';
import { AccountRow } from './AccountRow';

async function work(isEnded: boolean) {
  const connection = createMockConnection({ live: false, latency: 0 });
  connection.scenarios.signInEnded(1, isEnded);
  const views = await connection.client.call('instance.list', null);
  const view = views.find((each) => each.instance.slot === 1);
  if (!view) throw new Error('no Work');
  return { connection, view };
}

describe('an account signed in from Claude Desktop', () => {
  it('names the account and says where its sign-in is', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    connection.scenarios.seatFromDesktop(1);
    const views = await connection.client.call('instance.list', null);
    const view = views.find((each) => each.instance.slot === 1);
    if (!view) throw new Error('no Work');
    const { unmount } = renderWithProviders(<AccountRow view={view} />, { connection });
    const login = (await screen.findByText('me@example.com')).closest('p');
    expect(login).toHaveAttribute('title', '從桌面版登入');
    expect(login).toHaveTextContent('me@example.com從桌面版登入');
    unmount();
  });

  it('says nothing of it for a sign-in of Claude Code’s own', async () => {
    const { connection, view } = await work(false);
    const { unmount } = renderWithProviders(<AccountRow view={view} />, { connection });
    const login = (await screen.findByText('me@example.com')).closest('p');
    expect(login).not.toHaveAttribute('title');
    expect(login).toHaveTextContent(/^me@example\.com$/);
    unmount();
  });
});

describe('an account whose Claude Code sign-in ended', () => {
  it('still names the account, says it needs to sign in again, and signs in right there', async () => {
    const { connection, view } = await work(true);
    expect(view.status.signInEnded).toBe(true);
    const email = view.status.signedInAs;
    if (!email) throw new Error('Work names no account');
    const { user, unmount } = renderWithProviders(<AccountRow view={view} />, { connection });
    const notice = await screen.findByRole('status');
    expect(
      within(notice).getByText('Work 的 CLI 登入已結束。重新登入之前，不會派協作任務給它。'),
    ).toBeVisible();
    const signIn = within(notice).getByRole('button', { name: '登入 CLI' });
    const login = screen.getByText(email).closest('p');
    expect(login).toHaveAttribute('data-sign-in-ended');
    expect(login).toHaveAttribute('title', '需要重新登入');
    await user.click(signIn);
    expect(await screen.findByRole('dialog', { name: '登入 CLI' })).toBeVisible();
    unmount();
  });

  it('says nothing of it once signed in again', async () => {
    const { connection, view } = await work(false);
    expect(view.status.signInEnded).toBeUndefined();
    const { unmount } = renderWithProviders(<AccountRow view={view} />, { connection });
    await waitFor(() => expect(screen.getByText(view.instance.name)).toBeVisible());
    expect(screen.queryByText(/登入已結束/)).toBeNull();
    expect(screen.queryByRole('button', { name: '登入 CLI' })).toBeNull();
    unmount();
  });

  it('says nothing of it while the account works with 桌面版', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    connection.scenarios.engines(1, 'both');
    const views = await connection.client.call('instance.list', null);
    const view = views.find((each) => each.instance.slot === 1);
    if (!view?.status.engines) throw new Error('no Work');
    const { cli, desktop } = view.status.engines;
    view.status.signInEnded = true;
    view.status.engines = { cli: { ...cli, state: 'ended' }, desktop, auto: 'desktop' };
    const { unmount } = renderWithProviders(<AccountRow view={view} />, { connection });
    await waitFor(() => expect(screen.getByText(view.instance.name)).toBeVisible());
    expect(screen.queryByRole('button', { name: '登入 CLI' })).toBeNull();
    unmount();
  });
});

describe('an account signed in as two people', () => {
  async function row(which: 'both' | 'same' | 'bothUnauthorized') {
    const connection = createMockConnection({ live: false, latency: 0 });
    connection.scenarios.engines(2, which);
    const views = await connection.client.call('instance.list', null);
    const view = views.find((each) => each.instance.slot === 2);
    if (!view) throw new Error('no Personal');
    return renderWithProviders(<AccountRow view={view} />, { connection });
  }

  it('names both, and says which is 桌面版’s', async () => {
    const { unmount } = await row('both');
    expect(await screen.findByText('CLI：hello@example.net')).toBeInTheDocument();
    expect(screen.getByText('桌面版：studio@example.com')).toBeInTheDocument();
    unmount();
  });

  it('says of 桌面版’s that it needs an authorization', async () => {
    const { unmount } = await row('bothUnauthorized');
    const line = (await screen.findByText('studio@example.com')).closest('p');
    expect(line).toHaveAttribute('title', '桌面版：studio@example.com，要授權一次');
    unmount();
  });

  it('names one sign-in once', async () => {
    const { unmount } = await row('same');
    expect(await screen.findByText('hello@example.net')).toBeVisible();
    expect(screen.queryByText(/^桌面版：/)).toBeNull();
    unmount();
  });
});
