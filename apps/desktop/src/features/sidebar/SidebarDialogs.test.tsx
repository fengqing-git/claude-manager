import { screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { StartAccountDialog } from './SidebarDialogs';

describe('the start dialog', () => {
  it('offers to start a stopped account and continue', async () => {
    const onStart = vi.fn();
    const { user } = renderWithProviders(
      <StartAccountDialog
        view={sampleInstance('work')}
        title="Fix the build"
        isOpen
        onStart={onStart}
        onCancel={() => {}}
      />,
    );
    const view = sampleInstance('work');
    expect(
      await screen.findByRole('alertdialog', {
        name: `要啟動「${view.instance.name}」嗎？`,
      }),
    ).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '啟動並接續' }));
    expect(onStart).toHaveBeenCalledOnce();
  });

  it('says why a blocked company copy cannot start, with nothing to start', async () => {
    const base = sampleInstance('work');
    const view = { ...base, status: { ...base.status, copyRestricted: true, copyBlocked: true } };
    const onStart = vi.fn();
    const onCancel = vi.fn();
    const { user } = renderWithProviders(
      <StartAccountDialog
        view={view}
        title="Fix the build"
        isOpen
        onStart={onStart}
        onCancel={onCancel}
      />,
    );
    const dialog = await screen.findByRole('alertdialog', {
      name: `無法啟動「${view.instance.name}」`,
    });
    expect(dialog).toHaveTextContent('公司');
    expect(screen.queryByRole('button', { name: '啟動並接續' })).not.toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '關閉' }));
    expect(onCancel).toHaveBeenCalled();
    expect(onStart).not.toHaveBeenCalled();
  });
});
