import { screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { T7, unplugged } from '@/features/accounts/disk/missingDiskTestKit';
import type { InstanceView } from '@/ipc/types';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { SidebarAccountItem } from './SidebarAccountItem';

describe('an account in the sidebar', () => {
  it('shows a pulled plug while its disk is missing, and says why', async () => {
    const { unmount } = renderWithProviders(
      <SidebarAccountItem view={unplugged()} isCurrent={false} />,
    );
    expect(
      await screen.findByRole('link', { name: 'Research，claude4，磁碟未連接' }),
    ).toBeVisible();
    expect(screen.getByTitle('磁碟未連接').querySelector('.lucide-unplug')).not.toBeNull();
    unmount();
  });

  it('keeps its dot while its sandbox is being moved', async () => {
    const work = sampleInstance('work');
    const view = {
      ...work,
      status: {
        ...work.status,
        state: { kind: 'moving', to: T7, stage: 'copying', stages: ['copying'] },
      },
    } satisfies InstanceView;
    const { container, unmount } = renderWithProviders(
      <SidebarAccountItem view={view} isCurrent={false} />,
    );
    expect(await screen.findByRole('link', { name: /^Work，claude1，正在搬移，/ })).toBeVisible();
    expect(container.querySelector('.lucide-lock, .lucide-unplug')).toBeNull();
    unmount();
  });
});
