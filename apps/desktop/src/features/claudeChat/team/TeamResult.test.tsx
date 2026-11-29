import { screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import type { ToolItem } from '../chatModel';
import { TeamResult, teamResultOf } from './TeamResult';

function answered(tool: string, input: unknown, output: unknown): ToolItem {
  return {
    kind: 'tool',
    id: `call-${tool}`,
    tool: `mcp__team__${tool}`,
    input,
    state: 'done',
    output: JSON.stringify(output),
  };
}

function renderResult(item: ToolItem) {
  return renderWithProviders(<TeamResult>{teamResultOf(item)}</TeamResult>);
}

describe('what a work-order call answered', () => {
  it('shows an accept of several: those accepted, and why the others were not', async () => {
    const { unmount } = renderResult(
      answered(
        'accept',
        { jobs: ['t7k2a', 'T-0098'], note: '合併到 main' },
        {
          results: [
            {
              id: 'T-0001',
              job: 't7k2a',
              title: '修正登入頁的表單驗證',
              state: 'done',
              priority: 'normal',
              accepted: true,
            },
            { job: 'T-0098', accepted: false, error: 'cannot accept a task that is working' },
          ],
          accepted: 1,
          refused: 1,
        },
      ),
    );
    const accepted = await screen.findByRole('list', { name: '驗收通過的任務' });
    expect(within(accepted).getByText('修正登入頁的表單驗證')).toBeVisible();
    const refused = screen.getByRole('list', { name: '沒有驗收通過的任務' });
    expect(within(refused).getByText('一個任務現在是「進行中」，這一步沒有執行')).toBeVisible();
    expect(screen.getByText('合併到 main')).toBeVisible();
    expect(document.body).not.toHaveTextContent(/T-\d{4}/);
    unmount();
  });

  it('says a task tried again goes on with its helper, without a review round', async () => {
    const { unmount } = renderResult(
      answered(
        'retry',
        { job: 't7k2a' },
        {
          id: 'T-0001',
          job: 't7k2a',
          title: '修正登入頁的表單驗證',
          state: 'queued',
          priority: 'normal',
          helper: 'Personal',
          next: 'It goes back to Personal in the same conversation and branch…',
        },
      ),
    );
    expect(await screen.findByText('Personal 會在同一段對話接著做，不算一輪驗收')).toBeVisible();
    expect(screen.queryByText(/It goes back/)).toBeNull();
    unmount();
  });

  it('shows what the user told a helper apart from what the helpers wrote, in order', async () => {
    const { unmount } = renderResult(
      answered(
        'wait',
        {},
        {
          jobs: [],
          helperMessages: [
            {
              id: 'T-0001',
              job: 't7k2a',
              helper: 'Personal',
              text: '表單驗證改好了',
              sentAt: '2026-11-25T03:52:10Z',
            },
          ],
          userMessages: [
            {
              id: 'T-0001',
              job: 't7k2a',
              helper: 'Personal',
              text: '密碼至少 12 個字',
              sentAt: '2026-11-25T03:50:00Z',
            },
          ],
        },
      ),
    );
    // Named by the task's title once the task list is in.
    await screen.findByText('「修正登入頁的表單驗證」 · 你對 Personal 說');
    const told = screen.getByText('密碼至少 12 個字');
    const wrote = screen.getByText('表單驗證改好了');
    expect(told.closest('figure')).toHaveTextContent('「修正登入頁的表單驗證」 · 你對 Personal 說');
    expect(wrote.closest('figure')).toHaveTextContent('Personal 的訊息');
    // The user's words came first.
    expect(told.compareDocumentPosition(wrote) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(document.body).not.toHaveTextContent(/T-\d{4}/);
    unmount();
  });
});
