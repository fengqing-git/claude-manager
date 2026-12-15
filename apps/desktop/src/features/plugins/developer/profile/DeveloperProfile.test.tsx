import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { MethodName } from '@/ipc/methods';
import { createMockConnection } from '@/ipc/mock';
import { renderWithProviders } from '@/test/renderWithProviders';
import { DeveloperSettings } from '../DeveloperSettings';

const mocks = vi.hoisted(() => ({ announce: vi.fn() }));
vi.mock('@/ui/LiveRegion', () => ({ announce: mocks.announce }));

type Call = (method: MethodName, params: unknown) => Promise<unknown>;

/** A developer and their profile, as the address says: `?dev=` and `?devProfile=`. */
function setup(query = '?dev=off') {
  window.history.replaceState(null, '', `/${query}`);
  const connection = createMockConnection({ live: false, latency: 0 });
  const original = connection.client.call.bind(connection.client) as Call;
  const calls: { method: MethodName; params: unknown }[] = [];
  vi.spyOn(connection.client, 'call').mockImplementation((async (method, params) => {
    calls.push({ method, params });
    return original(method, params);
  }) as typeof connection.client.call);
  const sent = (method: MethodName) =>
    calls.filter((entry) => entry.method === method).map((entry) => entry.params);
  const pick = vi.spyOn(connection.host, 'pickAvatarImage');
  return { ...renderWithProviders(<DeveloperSettings />, { connection }), sent, pick };
}

/** The group once the store's answer is in, past the placeholders that stand in for it. */
async function profileGroup() {
  const group = await screen.findByRole('region', { name: '開發者資料' });
  await within(group).findByText('Zoe Lin');
  return group;
}

/** The row of one link, by its name. */
function linkRow(group: HTMLElement, label: string) {
  const name = within(group).getByText(label, { selector: 'span' });
  const row = name.closest<HTMLElement>('[data-layout]');
  if (!row) throw new Error(`no row for ${label}`);
  return row;
}

beforeEach(() => mocks.announce.mockClear());

afterEach(() => {
  window.history.replaceState(null, '', '/');
});

describe('開發者資料', () => {
  it('shows the picture, the name and each link as the store keeps them', async () => {
    const { unmount } = setup();
    const group = await profileGroup();
    expect(within(group).getByRole('button', { name: '更換頭像' })).toBeVisible();
    expect(
      within(linkRow(group, '網站')).getByRole('link', {
        name: '在瀏覽器開啟網站：zoe-lin.example.com',
      }),
    ).toBeVisible();
    expect(
      within(linkRow(group, '支援')).getByText('zoe-lin.example.com/plugins/help'),
    ).toBeVisible();
    const privacy = linkRow(group, '隱私權政策');
    expect(within(privacy).getByText('未設定')).toBeVisible();
    expect(within(privacy).getByRole('button', { name: '新增隱私權政策' })).toBeVisible();
    expect(screen.getByText('連結只接受以 https:// 開頭、使用網域名稱的網址。')).toBeVisible();
    unmount();
  });

  it('refuses a link that is not https on a domain name, and sends nothing', async () => {
    const { user, sent, unmount } = setup();
    const group = await profileGroup();
    await user.click(within(group).getByRole('button', { name: '新增隱私權政策' }));
    const field = within(group).getByRole('textbox', { name: '隱私權政策' });
    expect(field).toHaveFocus();

    for (const [typed, problem] of [
      ['http://zoe-lin.example.com/privacy', '只能使用以 https:// 開頭的連結'],
      ['https://192.168.1.20/privacy', '請使用網域名稱，不能是 IP 位址或 localhost'],
      ['https://me:secret@zoe-lin.example.com/', '連結裡不能有使用者名稱或密碼'],
      ['https://zoe lin.example.com/', '這不是有效的網址'],
    ] as const) {
      await user.clear(field);
      await user.type(field, `${typed}{Enter}`);
      expect(await within(group).findByText(problem)).toBeVisible();
      expect(field).toHaveAttribute('aria-invalid', 'true');
    }
    expect(sent('developer.updateProfile')).toEqual([]);

    await user.keyboard('{Escape}');
    expect(within(linkRow(group, '隱私權政策')).getByText('未設定')).toBeVisible();
    await waitFor(() =>
      expect(within(group).getByRole('button', { name: '新增隱私權政策' })).toHaveFocus(),
    );
    unmount();
  });

  it('saves a link as the store writes it, and takes one off', async () => {
    const { user, sent, unmount } = setup();
    const group = await profileGroup();
    await user.click(within(group).getByRole('button', { name: '新增隱私權政策' }));
    await user.type(
      within(group).getByRole('textbox', { name: '隱私權政策' }),
      'Zoe-Lin.example.com/privacy{Enter}',
    );
    const privacy = await within(group).findByRole('link', {
      name: '在瀏覽器開啟隱私權政策：zoe-lin.example.com/privacy',
    });
    expect(privacy).toBeVisible();
    expect(sent('developer.updateProfile')).toEqual([
      { privacy: 'https://zoe-lin.example.com/privacy' },
    ]);
    expect(mocks.announce).toHaveBeenCalledWith('隱私權政策已更新');

    await user.click(within(linkRow(group, '支援')).getByRole('button', { name: '編輯支援' }));
    await user.click(within(group).getByRole('button', { name: '移除支援' }));
    await waitFor(() => expect(within(linkRow(group, '支援')).getByText('未設定')).toBeVisible());
    expect(sent('developer.updateProfile')).toEqual([
      { privacy: 'https://zoe-lin.example.com/privacy' },
      { support: '' },
    ]);
    unmount();
  });

  it('hands over only the chosen picture’s path, and shows the store’s new picture', async () => {
    const { user, sent, pick, unmount } = setup('?dev=off&devProfile=empty');
    const group = await profileGroup();
    pick.mockResolvedValueOnce(null);
    await user.click(within(group).getByRole('button', { name: '更換頭像' }));
    expect(screen.getByRole('menuitem', { name: '移除頭像' })).toHaveAttribute(
      'aria-disabled',
      'true',
    );
    await user.click(screen.getByRole('menuitem', { name: '選擇圖片…' }));
    await waitFor(() => expect(pick).toHaveBeenCalledTimes(1));
    expect(sent('developer.setAvatar')).toEqual([]);

    pick.mockResolvedValueOnce('/Users/me/Pictures/zoe.png');
    await user.click(within(group).getByRole('button', { name: '更換頭像' }));
    await user.click(screen.getByRole('menuitem', { name: '選擇圖片…' }));
    await waitFor(() =>
      expect(sent('developer.setAvatar')).toEqual([{ file: '/Users/me/Pictures/zoe.png' }]),
    );
    await waitFor(() => expect(group.querySelector('img')).not.toBeNull());
    expect(sent('store.image')).toContainEqual({ path: expect.stringMatching(/^avatars\//) });
    expect(mocks.announce).toHaveBeenCalledWith('頭像已更新');
    unmount();
  });

  it('says why a picture can’t be used', async () => {
    const { user, pick, unmount } = setup();
    const group = await profileGroup();
    for (const [file, hint] of [
      ['/Users/me/Pictures/moving.gif', '這個檔案不是 PNG、JPEG 或 WebP 圖片。'],
      ['/Users/me/Pictures/huge.png', '這張圖片超過 5 MB，請換一張小一點的。'],
      ['/Users/me/Pictures/wide.png', '圖片的寬或高超過 8,192 像素，請換一張小一點的。'],
    ] as const) {
      pick.mockResolvedValueOnce(file);
      await user.click(within(group).getByRole('button', { name: '更換頭像' }));
      await user.click(screen.getByRole('menuitem', { name: '選擇圖片…' }));
      expect(await screen.findByText(hint)).toBeVisible();
    }
    unmount();
  });

  it('a suspended developer sees the profile but changes nothing', async () => {
    const { unmount } = setup('?dev=suspended');
    const group = await profileGroup();
    expect(within(group).queryByRole('button', { name: '更換頭像' })).toBeNull();
    expect(within(group).queryByRole('button', { name: /^(編輯|新增)/ })).toBeNull();
    expect(
      within(linkRow(group, '網站')).getByRole('link', { name: /zoe-lin\.example\.com/ }),
    ).toBeVisible();
    expect(screen.getByText('開發者身分停權期間，資料只能查看，不能修改。')).toBeVisible();
    unmount();
  });

  it('is only for developers', async () => {
    const { unmount } = setup('?dev=none');
    expect(await screen.findByRole('region', { name: '申請成為開發者' })).toBeVisible();
    expect(screen.queryByRole('region', { name: '開發者資料' })).toBeNull();
    unmount();
  });
});
