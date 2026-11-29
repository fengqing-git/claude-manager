import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { setUiPreferences } from '@/app/uiPreferences';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { TerminalArea } from '@/features/terminal/TerminalArea';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { createMockConnection } from '@/ipc/mock';
import { sampleJobs } from '@/ipc/mock/teamSamples';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { useSidebarStore } from './sidebarStore';

vi.mock('@/features/terminal/TabContent', () => ({
  TabContent: () => <div data-testid="content" />,
}));

const work = sampleInstance('work');

afterEach(() => {
  setUiPreferences({ conversationsCollapsed: false, conversationsWidth: null });
  useSidebarStore.setState({ projects: {}, folded: {}, seen: {}, more: {}, query: {} });
  useChatStore.setState({ chats: {} });
  useTerminalStore.getState().closeAll();
  toastQueue.clear();
});

describe('collaboration in the account sidebar', () => {
  it('lists none of the tasks the account handed out or works on, only its conversations', async () => {
    const connection = createMockConnection({ live: false, latency: 0, sampleConversations: true });
    const { unmount } = renderWithProviders(<TerminalArea view={work} />, { connection });
    const tree = await screen.findByRole('treegrid', { name: '對話列表' });
    await waitFor(() => expect(within(tree).getAllByRole('row').length).toBeGreaterThan(1));

    const titles = sampleJobs(Date.now())
      .filter((job) => job.leader === work.instance.id || job.helper === work.instance.id)
      .map((job) => job.title);
    expect(titles.length).toBeGreaterThan(0);
    const names = within(tree)
      .getAllByRole('row')
      .map((row) => row.getAttribute('aria-label') ?? '');
    for (const title of titles) {
      expect(names.some((name) => name.includes(title))).toBe(false);
    }
    expect(names.some((name) => name.includes('協作頁'))).toBe(false);
    unmount();
  });
});
