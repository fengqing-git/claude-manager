import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import { sampleTeams, teamIds } from '@/ipc/mock/teams/samples';
import type { Team } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { RoleEditorSheet } from './RoleEditorSheet';

const team = sampleTeams(Date.parse('2026-11-27T10:00:00Z')).find(
  (one) => one.id === teamIds.app,
) as Team;

function setup(role?: string, shown: Team = team) {
  const connection = createMockConnection({ live: false, latency: 0 });
  const call = vi.spyOn(connection.client, 'call');
  const onCreated = vi.fn();
  const onOpenChange = vi.fn();
  const view = renderWithProviders(
    <RoleEditorSheet
      team={shown}
      role={role ? team.roles.find((one) => one.id === role) : undefined}
      isOpen
      onOpenChange={onOpenChange}
      onCreated={onCreated}
    />,
    { connection },
  );
  return { ...view, call, onCreated, onOpenChange };
}

describe('the role editor', () => {
  it('starts a role from a template: its words, picture, model and effort', async () => {
    const view = setup();
    const sheet = await screen.findByRole('dialog', { name: '新增角色' });
    await view.user.click(within(sheet).getByRole('button', { name: '效能調校' }));
    expect(within(sheet).getByRole('textbox', { name: '名稱' })).toHaveValue('效能調校');
    expect(within(sheet).getByRole('radio', { name: '儀表' })).toBeChecked();
    expect(within(sheet).getByRole('radio', { name: '橘' })).toBeChecked();
    await view.user.click(within(sheet).getByRole('button', { name: '建立角色' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith(
        'teams.addRole',
        expect.objectContaining({
          team: teamIds.app,
          name: '效能調校',
          avatar: { kind: 'icon', icon: 'performance', color: 'orange' },
          model: 'opus',
          effort: 'high',
        }),
      ),
    );
    await waitFor(() => expect(view.onCreated).toHaveBeenCalledWith(expect.stringMatching(/^r/)));
    view.unmount();
  });

  it('makes a text avatar of one or two characters, and says when it is too long', async () => {
    const view = setup();
    const sheet = await screen.findByRole('dialog', { name: '新增角色' });
    await view.user.type(within(sheet).getByRole('textbox', { name: '名稱' }), '法務');
    await view.user.click(within(sheet).getByRole('radio', { name: '文字' }));
    const text = within(sheet).getByRole('textbox', { name: '文字' });
    await view.user.type(text, '法務審');
    await view.user.click(within(sheet).getByRole('button', { name: '建立角色' }));
    expect(await within(sheet).findByText('最多 2 個字')).toBeVisible();
    expect(view.call).not.toHaveBeenCalledWith('teams.addRole', expect.anything());
    await view.user.clear(text);
    await view.user.type(text, '法');
    await view.user.click(within(sheet).getByRole('radio', { name: '綠' }));
    await view.user.click(within(sheet).getByRole('button', { name: '建立角色' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith(
        'teams.addRole',
        expect.objectContaining({
          name: '法務',
          avatar: { kind: 'text', text: '法', color: 'green' },
        }),
      ),
    );
    view.unmount();
  });

  it('says plainly why a file can’t be a picture', async () => {
    const view = setup();
    const sheet = await screen.findByRole('dialog', { name: '新增角色' });
    await view.user.click(within(sheet).getByRole('radio', { name: '上傳圖片' }));
    const input = sheet.querySelector('input[type="file"]') as HTMLInputElement;
    await view.user.upload(input, new File(['hello'], 'notes.png', { type: 'image/png' }));
    expect(await within(sheet).findByRole('alert')).toHaveTextContent(
      '這不是支援的圖片。請用 PNG、JPEG、WebP 或 GIF。',
    );
    const big = new Uint8Array(10 * 1024 * 1024 + 1);
    big.set([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
    await view.user.upload(input, new File([big], 'big.png', { type: 'image/png' }));
    expect(await within(sheet).findByRole('alert')).toHaveTextContent('圖片超過 10 MB');
    await view.user.upload(input, new File([], 'empty.png', { type: 'image/png' }));
    expect(await within(sheet).findByRole('alert')).toHaveTextContent('這個檔案是空的');
    view.unmount();
  });

  it('asks for a picture before keeping an image avatar', async () => {
    const view = setup();
    const sheet = await screen.findByRole('dialog', { name: '新增角色' });
    await view.user.type(within(sheet).getByRole('textbox', { name: '名稱' }), '設計稿');
    await view.user.click(within(sheet).getByRole('radio', { name: '上傳圖片' }));
    await view.user.click(within(sheet).getByRole('button', { name: '建立角色' }));
    expect(await within(sheet).findByRole('alert')).toHaveTextContent('請先選一張圖片');
    expect(view.call).not.toHaveBeenCalledWith('teams.addRole', expect.anything());
    view.unmount();
  });

  it('keeps a preset’s own words while they are unchanged, and the person’s once changed', async () => {
    const view = setup('testing');
    const sheet = await screen.findByRole('dialog', { name: '編輯「測試」' });
    await view.user.click(within(sheet).getByRole('button', { name: '儲存' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith(
        'teams.updateRole',
        expect.objectContaining({ role: 'testing', name: undefined, duty: undefined }),
      ),
    );
    view.unmount();
    const again = setup('testing');
    const next = await screen.findByRole('dialog', { name: '編輯「測試」' });
    const name = within(next).getByRole('textbox', { name: '名稱' });
    await again.user.clear(name);
    await again.user.type(name, '整合測試');
    expect(within(next).getByText('預設名稱是「測試」；改名後就照你的名字顯示。')).toBeVisible();
    await again.user.click(within(next).getByRole('button', { name: '儲存' }));
    await waitFor(() =>
      expect(again.call).toHaveBeenCalledWith(
        'teams.updateRole',
        expect.objectContaining({ role: 'testing', name: '整合測試', duty: undefined }),
      ),
    );
    again.unmount();
  });

  it('names the duty’s line that looks like a secret and keeps nothing', async () => {
    const view = setup();
    const sheet = await screen.findByRole('dialog', { name: '新增角色' });
    await view.user.type(within(sheet).getByRole('textbox', { name: '名稱' }), '法務');
    const duty = within(sheet).getByRole('textbox', { name: /^職責說明/ });
    await view.user.type(duty, '看合約{Enter}password = hunter2');
    expect(
      await within(sheet).findByText('第 2 行看起來像密碼或金鑰。職責會交給每位成員，請拿掉這一行'),
    ).toBeVisible();
    await view.user.click(within(sheet).getByRole('button', { name: '建立角色' }));
    expect(view.call).not.toHaveBeenCalledWith('teams.addRole', expect.anything());
    view.unmount();
  });

  it('sets the role’s default model and effort from its choices', async () => {
    const view = setup('testing');
    const sheet = await screen.findByRole('dialog', { name: '編輯「測試」' });
    expect(within(sheet).getByRole('radio', { name: '成員自己的預設' })).toBeChecked();
    await view.user.click(within(sheet).getByRole('radio', { name: 'Sonnet 5.5' }));
    await view.user.click(within(sheet).getByRole('radio', { name: '中' }));
    await view.user.click(within(sheet).getByRole('button', { name: '儲存' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith(
        'teams.updateRole',
        expect.objectContaining({ role: 'testing', model: 'sonnet', effort: 'medium' }),
      ),
    );
    view.unmount();
  });

  it('lets a role hand over its own way, or go back to the team’s', async () => {
    const view = setup('operations');
    const sheet = await screen.findByRole('dialog', { name: '編輯「運維」' });
    const fiveHour = within(sheet).getByRole('radiogroup', { name: '成員用完 5 小時額度時' });
    expect(within(fiveHour).getByRole('radio', { name: '立刻交給下一位' })).toBeChecked();
    await view.user.click(within(fiveHour).getByRole('radio', { name: '跟團隊（等它恢復）' }));
    const failures = within(sheet).getByRole('radiogroup', { name: '同一位成員連續失敗 3 次時' });
    await view.user.click(within(failures).getByRole('radio', { name: '留在原成員重試' }));
    await view.user.click(within(sheet).getByRole('button', { name: '儲存' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith(
        'teams.updateRole',
        expect.objectContaining({ role: 'operations', rules: { failuresSwitch: false } }),
      ),
    );
    view.unmount();
  });

  it('says 監工’s hand-over is fixed', async () => {
    const view = setup('lead');
    const sheet = await screen.findByRole('dialog', { name: '編輯「監工」' });
    expect(within(sheet).getByText(/這些是固定的。$/)).toBeVisible();
    expect(within(sheet).queryByRole('radiogroup', { name: '成員用完 5 小時額度時' })).toBeNull();
    view.unmount();
  });

  it('refuses a name longer than the daemon keeps', async () => {
    const view = setup();
    const sheet = await screen.findByRole('dialog', { name: '新增角色' });
    await view.user.type(within(sheet).getByRole('textbox', { name: '名稱' }), 'x'.repeat(33));
    await view.user.click(within(sheet).getByRole('button', { name: '建立角色' }));
    expect(await within(sheet).findByText('名稱最多 32 個字')).toBeVisible();
    view.unmount();
  });

  it('sets the work a role covers, its main one first, through its own call', async () => {
    const view = setup('coding');
    const sheet = await screen.findByRole('dialog', { name: '編輯「程式設計」' });
    const kinds = within(sheet).getByRole('group', { name: '這個角色負責的工作' });
    expect(within(kinds).getByRole('button', { name: '演算法，主要' })).toBeVisible();
    expect(within(sheet).queryByRole('button', { name: '回到預設' })).toBeNull();
    await view.user.click(within(kinds).getByRole('button', { name: /^後端，第 3 個/ }));
    await view.user.click(await screen.findByRole('menuitem', { name: '設為主要' }));
    expect(within(kinds).getByRole('button', { name: '後端，主要' })).toBeVisible();
    await view.user.click(within(kinds).getByRole('button', { name: /^雜務，/ }));
    await view.user.click(await screen.findByRole('menuitem', { name: '拿掉' }));
    await view.user.click(within(sheet).getByRole('button', { name: '儲存' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith('teams.setRoleKinds', {
        team: teamIds.app,
        role: 'coding',
        kinds: ['backend', 'algorithm', 'performance', 'systems', 'frontend', 'bulk'],
      }),
    );
    view.unmount();
  });

  it('puts a preset role’s kinds back, and sends nothing when they are unchanged', async () => {
    const view = setup('testing');
    const sheet = await screen.findByRole('dialog', { name: '編輯「測試」' });
    const kinds = within(sheet).getByRole('group', { name: '這個角色負責的工作' });
    await view.user.click(within(kinds).getByRole('button', { name: '這個角色負責的工作：加入' }));
    await view.user.click(await screen.findByRole('menuitemcheckbox', { name: /^驗收/ }));
    // The list stays open for more; closing it shows the new one last.
    await view.user.keyboard('{Escape}');
    expect(await within(kinds).findByRole('button', { name: /^驗收，第 2 個/ })).toBeVisible();
    await view.user.click(within(sheet).getByRole('button', { name: '回到預設' }));
    expect(within(kinds).queryByRole('button', { name: /^驗收/ })).toBeNull();
    await view.user.click(within(sheet).getByRole('button', { name: '儲存' }));
    await waitFor(() => expect(view.onOpenChange).toHaveBeenCalledWith(false));
    expect(view.call.mock.calls.some(([method]) => method === 'teams.setRoleKinds')).toBe(false);
    view.unmount();
  });

  it('gives a role made from a template the template’s kinds', async () => {
    const view = setup();
    const sheet = await screen.findByRole('dialog', { name: '新增角色' });
    await view.user.click(within(sheet).getByRole('button', { name: '資安審查' }));
    await view.user.click(within(sheet).getByRole('button', { name: '建立角色' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith(
        'teams.addRole',
        expect.objectContaining({ name: '資安審查', kinds: ['review'] }),
      ),
    );
    view.unmount();
  });

  it('says 監工 covers no kind of work', async () => {
    setup('lead');
    const sheet = await screen.findByRole('dialog', { name: '編輯「監工」' });
    expect(within(sheet).getByText(/監工不負責任何一類工作/)).toBeVisible();
    expect(within(sheet).queryByRole('group', { name: '這個角色負責的工作' })).toBeNull();
  });

  it('leaves kinds out for a daemon older than dispatch', async () => {
    const { dispatch: _, ...older } = team;
    const view = setup(undefined, older);
    const sheet = await screen.findByRole('dialog', { name: '新增角色' });
    expect(within(sheet).queryByText('負責的工作')).toBeNull();
    await view.user.click(within(sheet).getByRole('button', { name: '資安審查' }));
    await view.user.click(within(sheet).getByRole('button', { name: '建立角色' }));
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith(
        'teams.addRole',
        expect.not.objectContaining({ kinds: expect.anything() }),
      ),
    );
    view.unmount();
  });
});
