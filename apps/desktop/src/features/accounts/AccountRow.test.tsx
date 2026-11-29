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

describe('an account whose Claude Code sign-in ended', () => {
  it('still names the account, says it needs to sign in again, and offers a terminal', async () => {
    const { connection, view } = await work(true);
    expect(view.status.signInEnded).toBe(true);
    const email = view.status.signedInAs;
    if (!email) throw new Error('Work names no account');
    const { unmount } = renderWithProviders(<AccountRow view={view} />, { connection });
    const notice = await screen.findByRole('status');
    expect(
      within(notice).getByText(
        'Work 裡的 Claude Code 已登出：登入已失效。請打開終端機，用 /login 重新登入；在那之前不會派協作任務給它。',
      ),
    ).toBeVisible();
    expect(within(notice).getByRole('button', { name: '打開終端機' })).toBeVisible();
    const login = screen.getByText(email).closest('p');
    expect(login).toHaveAttribute('data-sign-in-ended');
    expect(login).toHaveAttribute('title', '需要重新登入');
    unmount();
  });

  it('says nothing of it once signed in again', async () => {
    const { connection, view } = await work(false);
    expect(view.status.signInEnded).toBeUndefined();
    const { unmount } = renderWithProviders(<AccountRow view={view} />, { connection });
    await waitFor(() => expect(screen.getByText(view.instance.name)).toBeVisible());
    expect(screen.queryByText(/已登出：登入已失效/)).toBeNull();
    expect(screen.queryByRole('button', { name: '打開終端機' })).toBeNull();
    unmount();
  });
});
