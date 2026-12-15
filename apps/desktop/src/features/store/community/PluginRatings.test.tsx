import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { languageTag } from '@/i18n';
import { DaemonError } from '@/ipc/errors';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import type { ErrorCode } from '@/ipc/types';
import { formatDateTime } from '@/lib/format';
import { renderWithProviders } from '@/test/renderWithProviders';
import { PluginRatings } from './PluginRatings';
import ratingsCss from './PluginRatings.module.css?raw';

/** A mock daemon that refuses `method` the way the store would. */
function refusing(
  method: string,
  code: ErrorCode,
  params?: Record<string, string>,
): MockConnection {
  const connection = createMockConnection({ live: false, latency: 0 });
  const call = connection.client.call.bind(connection.client);
  connection.client.call = (async (name: string, value: unknown) => {
    if (name === method)
      throw new DaemonError({ code, message: code, ...(params ? { params } : {}) });
    return call(name as never, value as never);
  }) as typeof connection.client.call;
  return connection;
}

describe('PluginRatings', () => {
  it('shows the average, how the stars spread and how many rated', async () => {
    const { unmount } = renderWithProviders(<PluginRatings slug="quota-radar" name="額度雷達" />);
    expect(await screen.findByText('平均 4.8 顆星，滿分 5 顆')).toBeInTheDocument();
    expect(screen.getByText('4.8')).toBeVisible();
    expect(screen.getByText('滿分 5 分')).toBeVisible();
    expect(screen.getByText('1,204 則評分')).toBeVisible();

    const bars = within(screen.getByRole('list', { name: '各星數的比例' })).getAllByRole(
      'listitem',
    );
    expect(bars.map((bar) => bar.getAttribute('aria-label'))).toEqual([
      '5 顆星：84%',
      '4 顆星：12%',
      '3 顆星：2%',
      '2 顆星：1%',
      '1 顆星：1%',
    ]);
    expect(screen.getByRole('group', { name: '你的評分' })).toBeVisible();
    expect(screen.getByRole('button', { name: '查看所有評價' })).toBeVisible();
    unmount();
  });

  it('keeps the hidden average inside the block, so the window itself never scrolls', async () => {
    const { unmount } = renderWithProviders(<PluginRatings slug="quota-radar" name="額度雷達" />);
    const spoken = await screen.findByText('平均 4.8 顆星，滿分 5 顆');
    expect(spoken).toHaveClass('visually-hidden');
    expect(spoken.closest('section')).toHaveClass('block');
    expect(ratingsCss.replace(/\/\*[\s\S]*?\*\//g, '')).toMatch(
      /(^|\})\s*\.block\s*\{[^}]*\bposition:\s*relative;/,
    );
    unmount();
  });

  it('rates from the stars in the pane, and counts it at once', async () => {
    const { user, unmount } = renderWithProviders(
      <PluginRatings slug="quota-radar" name="額度雷達" />,
    );
    await user.click(await screen.findByRole('button', { name: '4 顆星' }));
    const editor = await screen.findByRole('dialog', { name: '評分「額度雷達」' });
    expect(within(editor).getByRole('radio', { name: '4 顆星' })).toBeChecked();
    await user.type(within(editor).getByRole('textbox', { name: '評價（選填）' }), '很好用');
    await user.click(within(editor).getByRole('button', { name: '送出' }));

    expect(await screen.findByRole('button', { name: '你的評分：4 顆星，修改' })).toBeVisible();
    expect(screen.getByText('1,205 則評分')).toBeVisible();
    unmount();
  });

  it('brings a refused rating back into the editor, saying why', async () => {
    const connection = refusing('store.setRating', 'rate_limited', { retryAfter: '42' });
    const { user, unmount } = renderWithProviders(
      <PluginRatings slug="quota-radar" name="額度雷達" />,
      { connection },
    );
    await user.click(await screen.findByRole('button', { name: '5 顆星' }));
    let editor = await screen.findByRole('dialog', { name: '評分「額度雷達」' });
    await user.type(within(editor).getByRole('textbox', { name: '評價（選填）' }), '再試一次');
    await user.click(within(editor).getByRole('button', { name: '送出' }));

    editor = await screen.findByRole('dialog', { name: '評分「額度雷達」' });
    expect(within(editor).getByText('太頻繁了，請 42 秒後再試。')).toBeVisible();
    expect(within(editor).getByRole('radio', { name: '5 顆星' })).toBeChecked();
    expect(within(editor).getByRole('textbox', { name: '評價（選填）' })).toHaveValue('再試一次');
    expect(screen.getByText('1,204 則評分')).toBeInTheDocument();
    unmount();
  });

  it('says until when a mute stops rating', async () => {
    const until = '2027-01-18T05:41:00Z';
    const connection = refusing('store.setRating', 'muted', { until });
    const { user, unmount } = renderWithProviders(
      <PluginRatings slug="quota-radar" name="額度雷達" />,
      { connection },
    );
    await user.click(await screen.findByRole('button', { name: '5 顆星' }));
    let editor = await screen.findByRole('dialog', { name: '評分「額度雷達」' });
    await user.click(within(editor).getByRole('button', { name: '送出' }));

    editor = await screen.findByRole('dialog', { name: '評分「額度雷達」' });
    const end = formatDateTime(until, languageTag('zh-TW'));
    expect(within(editor).getByText(`${end} 以前，你不能留言、評分或檢舉插件。`)).toBeVisible();
    unmount();
  });

  it('says rating needs the plugin installed', async () => {
    const { unmount } = renderWithProviders(<PluginRatings slug="usage-weekly" />);
    expect(await screen.findByText('安裝過才能評分')).toBeVisible();
    expect(screen.queryByRole('button', { name: '1 顆星' })).toBeNull();
    unmount();
  });

  it('changes the person’s own rating, or takes it back', async () => {
    const { user, unmount } = renderWithProviders(
      <PluginRatings slug="weather-helper" name="天氣小幫手" />,
    );
    expect(await screen.findByText('13 則評分')).toBeVisible();
    await user.click(screen.getByRole('button', { name: '你的評分：5 顆星，修改' }));
    const editor = await screen.findByRole('dialog', { name: '修改「天氣小幫手」的評分' });
    expect(within(editor).getByRole('textbox', { name: '評價（選填）' })).toHaveValue(
      '早上一打開就看得到天氣，很方便。',
    );
    expect(within(editor).getByRole('button', { name: '儲存' })).toBeDisabled();
    await user.click(within(editor).getByRole('button', { name: '刪除評分' }));

    expect(await screen.findByRole('group', { name: '你的評分' })).toBeVisible();
    expect(screen.getByText('12 則評分')).toBeVisible();
    unmount();
  });

  it('tells the person their rating is hidden, and that rewriting keeps it so', async () => {
    const { user, unmount } = renderWithProviders(
      <PluginRatings slug="translate-polish" name="翻譯潤稿" />,
    );
    const mine = await screen.findByRole('button', { name: '你的評分：5 顆星，已隱藏，修改' });
    expect(within(mine).getByText('已隱藏')).toBeVisible();
    expect(screen.getByText('12 則評分')).toBeVisible();
    await user.click(mine);
    const editor = await screen.findByRole('dialog', { name: '修改「翻譯潤稿」的評分' });
    expect(within(editor).getByText(/改寫後仍然隱藏/)).toBeVisible();
    unmount();
  });

  it('lists everyone’s written ratings, newest first, a page at a time', async () => {
    const { user, unmount } = renderWithProviders(<PluginRatings slug="quota-radar" />);
    await user.click(await screen.findByRole('button', { name: '查看所有評價' }));
    const sheet = await screen.findByRole('dialog', { name: '評價' });
    const list = await within(sheet).findByRole('list', { name: '評價' });
    expect(within(list).getAllByRole('listitem')).toHaveLength(20);
    expect(within(list).getAllByRole('listitem')[0]).toHaveTextContent(
      '側邊欄的額度條很直覺，四個帳號一眼看完。',
    );
    await user.click(within(sheet).getByRole('button', { name: '載入更多評價' }));
    await waitFor(() => expect(within(list).getAllByRole('listitem')).toHaveLength(26));
    expect(within(sheet).queryByRole('button', { name: '載入更多評價' })).toBeNull();
    unmount();
  });

  it('reports someone’s written rating', async () => {
    const { user, unmount } = renderWithProviders(<PluginRatings slug="quota-radar" />);
    await user.click(await screen.findByRole('button', { name: '查看所有評價' }));
    const sheet = await screen.findByRole('dialog', { name: '評價' });
    const [first] = await within(sheet).findAllByRole('button', { name: '小魚 的評價' });
    if (!first) throw new Error('no review by 小魚');
    await user.click(first);
    await user.click(await screen.findByRole('menuitem', { name: '檢舉…' }));
    const report = await screen.findByRole('dialog', { name: '檢舉這則評價' });
    const send = within(report).getByRole('button', { name: '送出檢舉' });
    expect(send).toBeDisabled();
    await user.click(within(report).getByRole('radio', { name: '垃圾訊息或廣告' }));
    await user.click(send);
    expect(await screen.findByText('已送出檢舉')).toBeVisible();
    unmount();
  });

  it('says when the store cannot be reached, and tries again', async () => {
    const connection = refusing('store.rating', 'server_unreachable');
    const { unmount } = renderWithProviders(<PluginRatings slug="quota-radar" />, { connection });
    expect(await screen.findByText('連不到商店，請檢查網路後再試。')).toBeVisible();
    expect(screen.getByRole('button', { name: '重試' })).toBeVisible();
    unmount();
  });

  it('asks to sign in while signed out', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    await connection.client.call('auth.logout', null);
    const { unmount } = renderWithProviders(<PluginRatings slug="quota-radar" />, { connection });
    expect(await screen.findByText('登入會員後才能使用評分與留言。')).toBeVisible();
    expect(screen.queryByRole('button', { name: '重試' })).toBeNull();
    unmount();
  });
});
