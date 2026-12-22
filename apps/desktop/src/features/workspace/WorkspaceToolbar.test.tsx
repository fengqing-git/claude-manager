import { screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { unplugged } from '@/features/accounts/disk/missingDiskTestKit';
import { useAccountActions } from '@/features/accounts/useAccountActions';
import type { InstanceView } from '@/ipc/types';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { useOpenTab } from './useOpenTab';
import { WorkspaceToolbar } from './WorkspaceToolbar';

function Toolbar({ view }: { view: InstanceView }) {
  const actions = useAccountActions(view);
  const tabs = useOpenTab(view);
  return <WorkspaceToolbar view={view} actions={actions} tabs={tabs} />;
}

describe('the workspace header', () => {
  it('leaves out the running state, the session count and the email while it runs as usual', async () => {
    const view = sampleInstance('work');
    expect(view.status.signedInAs).toBe('me@example.com');
    const { unmount } = renderWithProviders(<Toolbar view={view} />);

    expect(await screen.findByRole('toolbar', { name: '效能' })).toBeVisible();
    expect(screen.queryByText('執行中')).toBeNull();
    expect(screen.queryByText(/個工作階段/)).toBeNull();
    expect(document.body.textContent).not.toContain('me@example.com');
    unmount();
  });

  it('does not repeat “not signed in” either', async () => {
    const work = sampleInstance('work');
    const view = { ...work, status: { ...work.status, signedInAs: null } } satisfies InstanceView;
    const { unmount } = renderWithProviders(<Toolbar view={view} />);

    await screen.findByRole('toolbar', { name: '效能' });
    expect(screen.queryByText(/尚未登入/)).toBeNull();
    unmount();
  });

  it('still says what is going on when the account is not running, without meters', async () => {
    const work = sampleInstance('work');
    const view = {
      ...work,
      status: { ...work.status, state: { kind: 'stopped' } },
    } satisfies InstanceView;
    const { unmount } = renderWithProviders(<Toolbar view={view} />);

    expect(await screen.findByText('已停止')).toBeVisible();
    expect(screen.queryByRole('toolbar', { name: '效能' })).toBeNull();
    unmount();
  });

  it('says when the disk is missing, and starts or opens nothing on it', async () => {
    const { user, unmount } = renderWithProviders(<Toolbar view={unplugged()} />);

    expect(await screen.findByText('磁碟未連接')).toBeVisible();
    expect(screen.queryByText('已停止')).toBeNull();
    expect(screen.getByRole('button', { name: '啟動' })).toBeDisabled();
    await user.click(screen.getByRole('button', { name: '更多動作' }));
    const items = await screen.findAllByRole('menuitem');
    const off = items.filter((item) => item.getAttribute('aria-disabled') === 'true');
    // Restart, a new conversation and a new terminal; it can still be shared with or deleted.
    expect(off).toHaveLength(3);
    unmount();
  });
});
