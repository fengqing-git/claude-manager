import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { DaemonError } from '@/ipc/errors';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import type { ErrorCode } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { PluginCommunity } from './PluginCommunity';
import communityCss from './PluginCommunity.module.css?raw';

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

async function commentBy(name: string, text?: string) {
  const all = await screen.findAllByRole('article', { name: `${name} 的留言` });
  const found = text ? all.find((article) => article.textContent?.includes(text)) : all[0];
  if (!found) throw new Error(`no comment by ${name}`);
  return found;
}

describe('PluginCommunity', () => {
  it('puts the developer’s pinned post first, marked as the author’s', async () => {
    const { unmount } = renderWithProviders(<PluginCommunity slug="quota-radar" count={42} />);
    const [first] = await screen.findAllByRole('article');
    expect(first).toHaveAccessibleName('Claude Manager 團隊 的留言');
    expect(first).toHaveAttribute('data-pinned');
    expect(within(first as HTMLElement).getByText('置頂')).toBeVisible();
    expect(within(first as HTMLElement).getByText('作者')).toBeVisible();
    expect(screen.getByRole('heading', { name: /留言/ })).toHaveTextContent('42');
    expect(screen.getByRole('radio', { name: '熱門' })).toBeChecked();
    unmount();
  });

  it('keeps the hidden count inside the block, so the window itself never scrolls', async () => {
    const { unmount } = renderWithProviders(<PluginCommunity slug="quota-radar" count={83} />);
    const spoken = await screen.findByText('共 83 則');
    expect(spoken).toHaveClass('visually-hidden');
    expect(spoken.closest('section')).toHaveClass('block');
    expect(communityCss.replace(/\/\*[\s\S]*?\*\//g, '')).toMatch(
      /(^|\})\s*\.block\s*\{[^}]*\bposition:\s*relative;/,
    );
    unmount();
  });

  it('shows what members wrote as plain text: no links, no markup', async () => {
    const { user, unmount } = renderWithProviders(<PluginCommunity slug="quota-radar" />);
    await user.click(await screen.findByRole('radio', { name: '最新' }));
    const plain = await commentBy('阿哲', 'example.com');
    expect(within(plain).getByText(/<b>標籤<\/b>/)).toBeVisible();
    expect(within(plain).getByText(/https:\/\/example\.com\/quota-radar/)).toBeVisible();
    expect(within(plain).queryByRole('link')).toBeNull();
    expect(plain.querySelector('b')).toBeNull();
    unmount();
  });

  it('folds replies under their comment, and says whom a reply to a reply answers', async () => {
    const { user, unmount } = renderWithProviders(<PluginCommunity slug="quota-radar" />);
    const owl = await commentBy('夜貓工程師');
    const unfold = within(owl).getByRole('button', { name: '展開 5 則回覆，作者已回覆' });
    expect(within(unfold).getByText('作者已回覆')).toBeVisible();
    await user.click(unfold);

    const replies = await within(owl).findByRole('list', { name: '夜貓工程師 的留言的回覆' });
    const answer = within(replies)
      .getAllByRole('article')
      .find((article) => article.textContent?.includes('重開一次就好了'));
    expect(answer).toBeDefined();
    expect(within(answer as HTMLElement).getByText('@小魚')).toBeVisible();
    await user.click(within(owl).getByRole('button', { name: '收起' }));
    expect(within(owl).queryByRole('list', { name: '夜貓工程師 的留言的回覆' })).toBeNull();
    unmount();
  });

  it('keeps a deleted comment’s replies, and shows the person’s hidden comment only as hidden', async () => {
    const { user, unmount } = renderWithProviders(<PluginCommunity slug="quota-radar" />);
    await user.click(await screen.findByRole('radio', { name: '最新' }));
    expect(await screen.findByText('這則留言已刪除', { selector: 'p' })).toBeVisible();
    const hidden = await commentBy('Zoe', '團購');
    expect(within(hidden).getByText('已隱藏')).toBeVisible();
    expect(within(hidden).getByText('Claude Manager 隱藏了這則留言，只有你看得到。')).toBeVisible();
    expect(within(hidden).queryByRole('button', { name: /^喜歡/ })).toBeNull();
    unmount();
  });

  it('likes and unlikes at once', async () => {
    const { user, unmount } = renderWithProviders(<PluginCommunity slug="quota-radar" />);
    const owl = await commentBy('夜貓工程師');
    const like = within(owl).getByRole('button', { name: '喜歡，共 17 個' });
    expect(like).toHaveAttribute('aria-pressed', 'false');
    await user.click(like);
    expect(within(owl).getByRole('button', { name: '喜歡，共 18 個' })).toHaveAttribute(
      'aria-pressed',
      'true',
    );

    const fish = await commentBy('小魚');
    const liked = within(fish).getByRole('button', { name: '喜歡，共 87 個' });
    expect(liked).toHaveAttribute('aria-pressed', 'true');
    await user.click(liked);
    expect(within(fish).getByRole('button', { name: '喜歡，共 86 個' })).toHaveAttribute(
      'aria-pressed',
      'false',
    );
    unmount();
  });

  it('takes a like back when the store refuses it, and says why', async () => {
    const connection = refusing('store.likeComment', 'rate_limited', { retryAfter: '42' });
    const { user, unmount } = renderWithProviders(<PluginCommunity slug="quota-radar" />, {
      connection,
    });
    const owl = await commentBy('夜貓工程師');
    await user.click(within(owl).getByRole('button', { name: '喜歡，共 17 個' }));
    expect(await screen.findByText('太頻繁了，請 42 秒後再試。')).toBeVisible();
    await waitFor(() =>
      expect(within(owl).getByRole('button', { name: '喜歡，共 17 個' })).toHaveAttribute(
        'aria-pressed',
        'false',
      ),
    );
    unmount();
  });

  it('posts a comment with Return, right under the pinned post', async () => {
    const { user, unmount } = renderWithProviders(<PluginCommunity slug="quota-radar" />);
    const box = await screen.findByRole('textbox', { name: '留言' });
    await user.type(box, '第一次留言{Enter}');
    expect(box).toHaveValue('');
    const posted = await commentBy('Zoe', '第一次留言');
    const articles = screen.getAllByRole('article');
    expect(articles.indexOf(posted)).toBe(1);
    unmount();
  });

  it('keeps a new line with Shift-Return rather than sending', async () => {
    const { user, unmount } = renderWithProviders(<PluginCommunity slug="quota-radar" />);
    const box = await screen.findByRole('textbox', { name: '留言' });
    await user.type(box, '第一行{Shift>}{Enter}{/Shift}第二行');
    expect(box).toHaveValue('第一行\n第二行');
    expect(screen.getByRole('button', { name: '送出' })).toBeEnabled();
    unmount();
  });

  it.each([
    ['rate_limited', { retryAfter: '42' }, '太頻繁了，請 42 秒後再試。'],
    ['server_unreachable', undefined, '連不到商店，請檢查網路後再試。'],
    ['plugin_unavailable', { reason: 'delisted' }, '這個插件已下架，評分與留言都關閉了。'],
  ] as const)(
    'brings a comment refused for %s back to the composer, saying why',
    async (code, params, message) => {
      const connection = refusing('store.addComment', code, params);
      const { user, unmount } = renderWithProviders(<PluginCommunity slug="quota-radar" />, {
        connection,
      });
      const box = await screen.findByRole('textbox', { name: '留言' });
      await user.type(box, '送不出去的留言{Enter}');
      expect(await screen.findByText(message, { selector: 'p[role="alert"]' })).toBeVisible();
      expect(box).toHaveValue('送不出去的留言');
      expect(screen.queryByText('送不出去的留言', { selector: 'p' })).toBeNull();
      unmount();
    },
  );

  it('replies to a reply, naming whom it answers', async () => {
    const { user, unmount } = renderWithProviders(<PluginCommunity slug="quota-radar" />);
    const owl = await commentBy('夜貓工程師');
    await user.click(within(owl).getByRole('button', { name: /^展開 5 則回覆/ }));
    const replies = await within(owl).findByRole('list', { name: '夜貓工程師 的留言的回覆' });
    const [toFish] = within(replies).getAllByRole('button', { name: '回覆 小魚' });
    await user.click(toFish as HTMLElement);

    const box = screen.getByRole('textbox', { name: '回覆 小魚' });
    expect(box).toHaveFocus();
    expect(screen.getByRole('button', { name: '不回覆了' })).toBeVisible();
    await user.type(box, '我也是重開就好了{Enter}');

    const mine = await within(replies).findByText(/我也是重開就好了/);
    expect(within(mine).getByText('@小魚')).toBeVisible();
    expect(screen.getByRole('textbox', { name: '留言' })).toHaveValue('');
    unmount();
  });

  it('stops replying with Escape', async () => {
    const { user, unmount } = renderWithProviders(<PluginCommunity slug="quota-radar" />);
    const fish = await commentBy('小魚');
    await user.click(within(fish).getByRole('button', { name: '回覆 小魚' }));
    expect(screen.getByRole('textbox', { name: '回覆 小魚' })).toHaveFocus();
    await user.keyboard('{Escape}');
    expect(screen.getByRole('textbox', { name: '留言' })).toBeVisible();
    unmount();
  });

  it('deletes the person’s own comment after asking', async () => {
    const { user, unmount } = renderWithProviders(<PluginCommunity slug="quota-radar" />);
    await user.click(await screen.findByRole('radio', { name: '最新' }));
    const mine = await commentBy('Zoe', '週報如果能選擇哪天寄出');
    await user.click(within(mine).getByRole('button', { name: 'Zoe 的留言的動作' }));
    await user.click(await screen.findByRole('menuitem', { name: '刪除' }));
    const dialog = await screen.findByRole('alertdialog', { name: '刪除這則留言？' });
    await user.click(within(dialog).getByRole('button', { name: '刪除' }));
    await waitFor(() => expect(screen.queryByText('週報如果能選擇哪天寄出就更好了。')).toBeNull());
    unmount();
  });

  it('reports someone else’s comment, with a reason', async () => {
    const { user, unmount } = renderWithProviders(<PluginCommunity slug="quota-radar" />);
    const fish = await commentBy('小魚');
    await user.click(within(fish).getByRole('button', { name: '小魚 的留言的動作' }));
    expect(screen.queryByRole('menuitem', { name: '刪除' })).toBeNull();
    await user.click(await screen.findByRole('menuitem', { name: '檢舉…' }));
    const report = await screen.findByRole('dialog', { name: '檢舉這則留言' });
    await user.click(within(report).getByRole('radio', { name: '其他' }));
    const send = within(report).getByRole('button', { name: '送出檢舉' });
    expect(send).toBeDisabled();
    await user.type(within(report).getByRole('textbox', { name: '說明原因' }), '洗版');
    await user.click(send);
    expect(await screen.findByText('已送出檢舉')).toBeVisible();
    unmount();
  });

  it('sorts newest first on request', async () => {
    const { user, unmount } = renderWithProviders(<PluginCommunity slug="quota-radar" />);
    await commentBy('小魚');
    expect(screen.getAllByRole('article')[1]).toHaveAccessibleName('小魚 的留言');
    await user.click(screen.getByRole('radio', { name: '最新' }));
    await waitFor(() =>
      expect(screen.getAllByRole('article')[1]).toHaveTextContent(
        '週報如果能選擇哪天寄出就更好了。',
      ),
    );
    unmount();
  });

  it('loads more comments a page at a time', async () => {
    const { user, unmount } = renderWithProviders(<PluginCommunity slug="quota-radar" />);
    await commentBy('小魚');
    const before = screen.getAllByRole('article').length;
    await user.click(screen.getByRole('button', { name: '顯示更多留言' }));
    await waitFor(() => expect(screen.getAllByRole('article').length).toBeGreaterThan(before));
    unmount();
  });

  it('closes the community of a plugin taken off the store', async () => {
    const { unmount } = renderWithProviders(<PluginCommunity slug="retired-tool" />);
    expect(await screen.findByText('這個插件已下架，評分與留言都關閉了。')).toBeVisible();
    expect(screen.queryByRole('textbox')).toBeNull();
    expect(screen.queryByRole('button', { name: '重試' })).toBeNull();
    expect(screen.queryByRole('radiogroup')).toBeNull();
    unmount();
  });

  it('says when the store cannot be reached, and lets the person try again', async () => {
    const connection = refusing('store.comments', 'server_unreachable');
    const { unmount } = renderWithProviders(<PluginCommunity slug="quota-radar" />, {
      connection,
    });
    expect(await screen.findByText('連不到商店，請檢查網路後再試。')).toBeVisible();
    expect(screen.getByRole('button', { name: '重試' })).toBeVisible();
    unmount();
  });

  it('invites the first comment', async () => {
    const { unmount } = renderWithProviders(<PluginCommunity slug="brand-new" />);
    expect(await screen.findByText('還沒有留言')).toBeVisible();
    expect(screen.getByRole('textbox', { name: '留言' })).toBeVisible();
    expect(screen.getByRole('button', { name: '送出' })).toBeDisabled();
    unmount();
  });

  it('asks to sign in, with nowhere to write, while signed out', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    await connection.client.call('auth.logout', null);
    const { unmount } = renderWithProviders(<PluginCommunity slug="quota-radar" />, {
      connection,
    });
    expect(await screen.findByText('登入會員後才能使用評分與留言。')).toBeVisible();
    expect(screen.queryByRole('textbox')).toBeNull();
    expect(screen.queryByRole('button', { name: '重試' })).toBeNull();
    unmount();
  });
});
