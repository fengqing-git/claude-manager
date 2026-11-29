import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { TeamCardsScope } from '@/features/claudeChat/team/teamCardsScope';
import { RowView } from '@/features/claudeChat/transcript/RowView';
import { renderWithProviders } from '@/test/renderWithProviders';
import { NotifyCard } from './NotifyCard';
import { notifyMessage } from './notifyMessage';

const TEXT = notifyMessage([
  {
    job: 't7k2a',
    kind: 'finished',
    helper: 'Demo1',
    title: 'Fix login',
    text: 'All tests pass.\n\nThe branch `cm/fix-login` is ready.',
  },
  { job: 'tb3c4', kind: 'message', helper: 'Codex', title: 'Docs', text: 'Which API version?' },
  { job: 'tq9zz', kind: 'failed', helper: 'Demo1', title: 'Deploy', text: 'x\n'.repeat(20) },
  {
    job: 'tu5u5',
    kind: 'user_message',
    helper: 'Codex',
    title: 'Release notes',
    text: 'Use the v2 API.',
    state: 'working',
    branch: 'cm/codex/tu5u5',
    createdAt: '2026-11-25T03:52:10Z',
  },
]);

describe('the collaboration update card', () => {
  it('shows each task’s helper, title, how it went and the helper’s words', async () => {
    renderWithProviders(<NotifyCard itemId="user-4" text={TEXT} onLink={vi.fn()} />);
    const card = await screen.findByRole('article', { name: '協作更新' });
    const entries = within(card).getAllByRole('listitem');
    expect(entries).toHaveLength(4);
    const [finished, message, failed, told] = entries as [
      HTMLElement,
      HTMLElement,
      HTMLElement,
      HTMLElement,
    ];
    expect(within(finished).getByText('Demo1')).toBeInTheDocument();
    expect(within(finished).getByText('Fix login')).toBeInTheDocument();
    // Not in the task list: how it went, in the words of the message; a handing-in is no acceptance.
    expect(within(finished).getByText('交回結果')).toBeInTheDocument();
    expect(within(finished).getByText('報告開頭')).toBeInTheDocument();
    expect(within(finished).getByText('All tests pass.')).toBeInTheDocument();
    expect(within(message).getByText('傳來訊息')).toBeInTheDocument();
    expect(within(message).getByText('Which API version?')).toBeInTheDocument();
    expect(within(failed).getByText('失敗')).toBeInTheDocument();
    // The person's own words to a helper, said as theirs.
    expect(within(told).getByText('你傳的訊息')).toBeInTheDocument();
    expect(within(told).getByText('你對 Codex 說')).toBeInTheDocument();
    expect(within(told).getByText('Use the v2 API.')).toBeInTheDocument();
    // The app's closing note and the facts written for Claude are not for the person, nor
    // are task numbers.
    expect(card).not.toHaveTextContent('Claude Manager:');
    expect(card).not.toHaveTextContent('task-updates');
    expect(card).not.toHaveTextContent('"job"');
    expect(card).not.toHaveTextContent(/T-\d{4}/);
  });

  it('never shows a task number from a notice stored before tasks were named by title', async () => {
    const old = notifyMessage([
      {
        job: 'tz0zz',
        kind: 'paused',
        helper: 'Demo1',
        title: 'Checkout',
        text: 'It cannot start: it depends on T-0098 (cancelled), which will not be accepted as it stands.',
      },
      { job: 'tz1zz', kind: 'message', helper: 'Codex', title: 'Docs', text: 'Same as T-0098?' },
    ]);
    renderWithProviders(<NotifyCard itemId="user-9" text={old} onLink={vi.fn()} />);
    const card = await screen.findByRole('article', { name: '協作更新' });
    const [paused, message] = within(card).getAllByRole('listitem') as [HTMLElement, HTMLElement];
    expect(paused).toHaveTextContent('it depends on a task (cancelled)');
    expect(paused).not.toHaveTextContent(/T-\d{4}/);
    // A helper's own words stay as it wrote them.
    expect(within(message).getByText('Same as T-0098?')).toBeInTheDocument();
  });

  it('folds long words until asked', async () => {
    const { user } = renderWithProviders(
      <NotifyCard itemId="user-4" text={TEXT} onLink={vi.fn()} />,
    );
    const show = await screen.findByRole('button', { name: '顯示全部' });
    expect(show).toHaveAttribute('aria-expanded', 'false');
    await user.click(show);
    expect(screen.getByRole('button', { name: '收合' })).toHaveAttribute('aria-expanded', 'true');
  });

  it('opens the task on the collaboration page', async () => {
    const { user, router } = renderWithProviders(
      <NotifyCard itemId="user-4" text={TEXT} onLink={vi.fn()} />,
    );
    await user.click(await screen.findByRole('button', { name: '查看任務「Docs」' }));
    await waitFor(() => expect(router.state.location.pathname).toBe('/team'));
    expect(router.state.location.search).toMatchObject({ tab: 'board', job: 'tb3c4' });
  });

  it('stands in the transcript in place of the person’s bubble and its actions', async () => {
    const row = (text: string) => (
      <RowView
        tabId="tab-1"
        row={{ kind: 'user', id: 'user-4', text, images: [] }}
        isStreaming={false}
        openLink={vi.fn()}
        openPath={vi.fn()}
        copy={vi.fn()}
        onShowTerminal={vi.fn()}
      />
    );
    // The person's own message has its actions; the update, as the CLI hands it back, has none.
    const own = renderWithProviders(row('Please fix the login.'));
    expect(await screen.findByRole('button', { name: '複製' })).toBeInTheDocument();
    own.unmount();
    const card = renderWithProviders(<TeamCardsScope>{row(`${TEXT} `)}</TeamCardsScope>);
    expect(await screen.findByRole('article', { name: '協作更新' })).toHaveAttribute(
      'data-item-id',
      'user-4',
    );
    for (const name of ['編輯後重送', '複製', '從這裡分出新對話']) {
      expect(screen.queryByRole('button', { name })).not.toBeInTheDocument();
    }
    expect(screen.queryByText(/Collaboration update/)).not.toBeInTheDocument();
    card.unmount();
  });

  it('is only a quiet record in an account’s own conversation, with nothing to act on', async () => {
    renderWithProviders(
      <RowView
        tabId="tab-1"
        row={{ kind: 'user', id: 'user-4', text: TEXT, images: [] }}
        isStreaming={false}
        openLink={vi.fn()}
        openPath={vi.fn()}
        copy={vi.fn()}
        onShowTerminal={vi.fn()}
      />,
    );
    const note = await screen.findByRole('region', { name: '協作更新' });
    expect(note.closest('[data-item-id]')).toHaveAttribute('data-item-id', 'user-4');
    expect(within(note).getAllByRole('listitem')).toHaveLength(4);
    expect(screen.queryByRole('article', { name: '協作更新' })).toBeNull();
    expect(within(note).queryByRole('button')).toBeNull();
    expect(screen.queryByText(/Collaboration update/)).not.toBeInTheDocument();
  });
});
