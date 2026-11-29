import { screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { goalIds } from '@/ipc/mock/teams/samples';
import { renderWithProviders } from '@/test/renderWithProviders';
import { TeamsPage } from '../TeamsPage';
import { teamsMock } from '../teamsTestKit';

let dispose: (() => void) | null = null;
afterEach(() => {
  dispose?.();
  dispose = null;
});

function open(path: string) {
  const { connection } = teamsMock();
  dispose = connection.dispose;
  const call = vi.spyOn(connection.client, 'call');
  const rendered = renderWithProviders(<TeamsPage />, { path, route: '/team', connection });
  return { ...rendered, call };
}

const list = () => screen.findByRole('listbox', { name: '檔案' });
const group = (listbox: HTMLElement, name: string) =>
  within(listbox).queryByRole('group', { name });
const names = (element: HTMLElement) =>
  within(element)
    .getAllByRole('option')
    .map((option) => option.textContent?.replaceAll('‎', '').trim());

describe('監工’s box: what @ names', () => {
  it('lists the team’s roles and members above the conversation’s files', async () => {
    const { user } = open(`/team?goal=${goalIds.scroll}`);
    const box = await screen.findByRole('textbox', { name: '跟監工說話' });
    await user.clear(box);
    await user.type(box, '@');
    const listbox = await list();
    const team = group(listbox, '角色・成員') as HTMLElement;
    expect(names(team).slice(0, 2)).toEqual(['調研 角色', '產品規劃 角色']);
    expect(names(team)).toContainEqual(expect.stringMatching(/Personal 監工、UI 設計$/));
    // 監工 reads the box: it is not offered as a role to name.
    expect(names(team).some((name) => name?.startsWith('監工'))).toBe(false);
    const files = (await waitFor(() => group(listbox, '檔案'))) as HTMLElement;
    expect(names(files)).toContain('README.md');
  });

  it('filters both lists by what follows the @, and leaves out a list with no match', async () => {
    const { user } = open(`/team?goal=${goalIds.scroll}`);
    const box = await screen.findByRole('textbox', { name: '跟監工說話' });
    await user.clear(box);
    await user.type(box, '@Rese');
    const listbox = await list();
    await waitFor(() => expect(names(group(listbox, '角色・成員') as HTMLElement)).toHaveLength(1));
    expect(names(group(listbox, '角色・成員') as HTMLElement)[0]).toMatch(/Research 監工/);
    await waitFor(() => expect(group(listbox, '檔案')).toBeNull());

    await user.type(box, '{Backspace}{Backspace}{Backspace}{Backspace}auth');
    await waitFor(() => expect(group(listbox, '角色・成員')).toBeNull());
    await waitFor(() =>
      expect(names(group(listbox, '檔案') as HTMLElement)).toContain('auth.rs src'),
    );
  });

  it('puts in a member, a role or a file the way the account chat puts in a file', async () => {
    const { user } = open(`/team?goal=${goalIds.scroll}`);
    const box = await screen.findByRole('textbox', { name: '跟監工說話' });
    await user.clear(box);
    await user.type(box, '請 @Rese');
    await list();
    await user.keyboard('{Enter}');
    await waitFor(() => expect(box).toHaveValue('請 @Research '));

    await user.type(box, '和 @測');
    await waitFor(async () =>
      expect(names(group(await list(), '角色・成員') as HTMLElement)[0]).toBe('測試 角色'),
    );
    await user.keyboard('{Enter}');
    await waitFor(() => expect(box).toHaveValue('請 @Research 和 @測試 '));

    await user.type(box, '看 @session');
    const listbox = await list();
    const files = (await waitFor(() => group(listbox, '檔案'))) as HTMLElement;
    const row = await waitFor(() =>
      within(files)
        .getAllByRole('option')
        .find((option) => option.textContent?.startsWith('session.rs')),
    );
    await user.click(row as HTMLElement);
    await waitFor(() => expect(box).toHaveValue('請 @Research 和 @測試 看 @src/session.rs '));
  });

  it('moves through both lists with the arrows, from the team into the files and around', async () => {
    const { user } = open(`/team?goal=${goalIds.scroll}`);
    const box = await screen.findByRole('textbox', { name: '跟監工說話' });
    await user.clear(box);
    await user.type(box, '@s');
    const listbox = await list();
    const team = group(listbox, '角色・成員') as HTMLElement;
    await waitFor(() => expect(group(listbox, '檔案')).not.toBeNull());
    const inGroup = () =>
      document
        .getElementById(box.getAttribute('aria-activedescendant') ?? '')
        ?.closest('[role="group"]')
        ?.getAttribute('aria-label');
    expect(inGroup()).toBe('角色・成員');
    const members = within(team).getAllByRole('option').length;
    for (let step = 0; step < members; step += 1) await user.keyboard('{ArrowDown}');
    expect(inGroup()).toBe('檔案');
    await user.keyboard('{ArrowUp}');
    expect(inGroup()).toBe('角色・成員');
  });

  it('names only the team for a goal still to start: there is no conversation to list', async () => {
    const { user, call } = open('/team?goal=new');
    const box = await screen.findByRole('textbox', { name: '跟監工說新目標' });
    await user.clear(box);
    await user.type(box, '@');
    const listbox = await list();
    expect(group(listbox, '角色・成員')).not.toBeNull();
    expect(group(listbox, '檔案')).toBeNull();
    await user.type(box, 'zzz');
    expect(await screen.findByText('沒有符合的角色或成員')).toBeInTheDocument();
    expect(call.mock.calls.some(([method]) => method === 'chat.ask')).toBe(false);
  });

  it('has no line naming who answers, no key hints, and no @ button of its own', async () => {
    open(`/team?goal=${goalIds.scroll}`);
    const box = await screen.findByRole('textbox', { name: '跟監工說話' });
    const frame = box.closest('[data-field-row]')?.parentElement?.parentElement as HTMLElement;
    expect(within(frame).queryByText(/^監工 /)).toBeNull();
    expect(within(frame).queryByText(/送出 · .*換行/)).toBeNull();
    expect(within(frame).queryByRole('button', { name: '指定角色' })).toBeNull();
    expect(within(frame).getByRole('button', { name: '新增內容' })).toBeInTheDocument();
    expect(within(frame).getByRole('button', { name: '傳送' })).toBeInTheDocument();
  });
});
