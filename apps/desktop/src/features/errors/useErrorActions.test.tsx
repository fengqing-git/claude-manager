import { screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import type { ErrorCode } from '@/ipc/types';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ErrorNotice } from './ErrorNotice';

describe('the proxy an account’s error offers to edit', () => {
  it.each<[ErrorCode, string | null, string]>([
    ['proxy_front_unreachable', 'Seoul Backup', 'Seoul Backup'],
    ['proxy_exit_unreachable', 'Seoul Backup', 'Taipei'],
    ['proxy_exit_no_internet', null, 'Taipei'],
    // A front node pasted with a proxy has no name, and is part of that proxy's link.
    ['proxy_front_unreachable', null, 'Taipei'],
  ])('is the one that does not work: %s, with %s before it', async (code, front, name) => {
    const params = { account: 'Research', proxy: 'Taipei', ...(front ? { front } : {}) };
    const { user, unmount } = renderWithProviders(
      <ErrorNotice error={{ code, message: 'no answer', params }} instanceId={ids.research} />,
    );
    await user.click(await screen.findByRole('button', { name: '編輯代理伺服器' }));
    expect(await screen.findByRole('dialog', { name: `編輯「${name}」` })).toBeVisible();
    unmount();
  });
});
