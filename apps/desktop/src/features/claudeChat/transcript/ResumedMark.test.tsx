import { screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { groupRows, TranscriptFrame } from '../ChatTranscript';
import type { ChatItem } from '../chatModel';
import { NoticeRow } from './SystemRows';

type Notice = Extract<ChatItem, { kind: 'notice' }>;

/** Today at 17:35, so the tooltip gives the time alone. */
const AT = new Date().setHours(17, 35, 0, 0);

/** Hovers as a mouse does: it moves on the way there, so the view knows a pointer is in use. */
async function hover(user: ReturnType<typeof userEvent.setup>, element: Element) {
  await user.pointer({ target: document.body });
  await user.hover(element);
}

const ended = (detail: string, at?: number): Notice => ({
  kind: 'notice',
  id: 'n1',
  code: 'host_ended',
  detail,
  ...(at === undefined ? {} : { at }),
});

describe('where a conversation went on after it stopped', () => {
  it.each([
    [
      'daemon_restarted',
      'App 更新後，在這裡重新接上',
      '對話已中斷：App 更新或背景服務重新啟動了。',
    ],
    ['instance_stopping', '帳號停止後，在這裡重新接上', '對話已中斷：帳號停止了。'],
    ['idle', '閒置暫停後，在這裡重新接上', '對話已暫停：閒置太久。'],
    ['exited', '對話結束後，在這裡重新接上', '對話在 App 沒開時結束了。'],
    ['unknown', '對話結束後，在這裡重新接上', '對話在 App 沒開時結束了。'],
  ])(
    'marks %s with a quiet line that says where, and tells why to a screen reader',
    async (detail, words, reason) => {
      renderWithProviders(<NoticeRow item={ended(detail)} onShowTerminal={() => {}} />);
      const mark = await screen.findByRole('separator', { name: `${words}。${reason}` });
      expect(mark).toHaveTextContent(words);
      expect(mark).toHaveAttribute('data-item-id', 'n1');
      expect(mark).toHaveAttribute('data-resumed');
      // Not a notice or an alert: no box of words, no icon, nothing to act on.
      expect(screen.queryByRole('alert')).toBeNull();
      expect(mark.querySelector('svg')).toBeNull();
      expect(screen.queryByRole('button')).toBeNull();
    },
  );

  it('says when it went on to a screen reader, and is no stop for the keyboard', async () => {
    const user = userEvent.setup();
    renderWithProviders(
      <NoticeRow item={ended('daemon_restarted', AT)} onShowTerminal={() => {}} />,
    );
    const mark = await screen.findByRole('separator');
    expect(mark).toHaveAccessibleName(
      'App 更新後，在這裡重新接上（下午5:35）。對話已中斷：App 更新或背景服務重新啟動了。',
    );
    await user.tab();
    expect(document.activeElement).toBe(document.body);
  });

  it('tells when it went on and the whole reason on hover', async () => {
    const user = userEvent.setup();
    renderWithProviders(
      <NoticeRow item={ended('daemon_restarted', AT)} onShowTerminal={() => {}} />,
    );
    await hover(user, await screen.findByText('App 更新後，在這裡重新接上'));
    const tooltip = await screen.findByRole('tooltip');
    expect(tooltip).toHaveTextContent('下午5:35 重新接上');
    expect(tooltip).toHaveTextContent('對話已中斷：App 更新或背景服務重新啟動了。');
  });

  it('gives only the reason on hover when it does not know when', async () => {
    const user = userEvent.setup();
    renderWithProviders(<NoticeRow item={ended('idle')} onShowTerminal={() => {}} />);
    await hover(user, await screen.findByText('閒置暫停後，在這裡重新接上'));
    const tooltip = await screen.findByRole('tooltip');
    expect(tooltip).toHaveTextContent(/^對話已暫停：閒置太久。$/);
  });

  it('stands in the conversation between turns, once for stops nothing was said between', async () => {
    const items: ChatItem[] = [
      { kind: 'user', id: 'p1', text: '登入失敗', images: [] },
      { kind: 'assistant', id: 'a1', text: '找到了' },
      { ...ended('idle'), id: 'n1' },
      { ...ended('daemon_restarted'), id: 'n2' },
      { kind: 'user', id: 'p2', text: '那就修吧', images: [] },
      { kind: 'assistant', id: 'a2', text: '改好了' },
    ];
    renderWithProviders(
      <TranscriptFrame
        tabId="tab"
        rows={groupRows(items)}
        isRunning={false}
        isLive
        onShowTerminal={() => {}}
      />,
    );
    const mark = await screen.findByRole('separator');
    expect(screen.getAllByRole('separator')).toHaveLength(1);
    expect(mark).toHaveAttribute('data-item-id', 'n2');
    expect(mark.parentElement).toBe(screen.getByRole('log'));
    // The reply before it keeps its own line of actions, above the mark.
    const before = mark.previousElementSibling;
    expect(before).toHaveAttribute('data-turn');
    expect(before).toHaveAttribute('data-line');
    expect(before).toHaveTextContent('找到了');
  });

  it.each([
    ['en', 'Resumed here after an app update'],
    ['ja', 'アプリの更新後、ここから再開'],
    ['zh-CN', 'App 更新后，从这里继续'],
  ] as const)('is worded in %s', async (language, words) => {
    renderWithProviders(<NoticeRow item={ended('daemon_restarted')} onShowTerminal={() => {}} />, {
      language,
    });
    expect(await screen.findByRole('separator')).toHaveTextContent(words);
  });
});
