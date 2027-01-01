// Which sign-in members and leads work with, and the authorization one may wait for
// (docs/engines.md): on the card, in the task list and for a goal.
import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { MockConnection } from '@/ipc/mock';
import { goalIds } from '@/ipc/mock/crew';
import { crewIds } from '@/ipc/mock/crew/samples';
import type { MockEngineCase } from '@/ipc/mock/engines';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { needsYouIn } from './attention/useNeedsYouCount';
import { CrewPage } from './CrewPage';
import { crewMock, findRail, findTask, turnPersonal, unfoldRail } from './crewTestKit';
import { cardLabel, findCard, memberOf, resetCrew } from './lineup/testKit';

let dispose: (() => void) | null = null;

beforeEach(() => localStorage.removeItem('cm:crew-place'));
afterEach(() => {
  for (const toast of toastQueue.visibleToasts) toastQueue.close(toast.key);
  resetCrew();
  dispose?.();
  dispose = null;
});

function open(
  which: MockEngineCase,
  path: string,
  prepare?: (connection: MockConnection) => Promise<unknown>,
) {
  const { connection, crew } = crewMock();
  connection.scenarios.engines(2, which);
  const call = vi.spyOn(connection.client, 'call');
  const render = () => {
    const view = renderWithProviders(<CrewPage />, { path, route: '/team', connection });
    dispose = view.unmount;
    return { ...view, call, crew };
  };
  return prepare ? prepare(connection).then(render) : Promise.resolve(render());
}

const lineup = `/team?tab=lineup`;
const editor = () => screen.findByRole('dialog', { name: '「前端」的設定' });

async function authorize(user: Awaited<ReturnType<typeof open>>['user']) {
  const sheet = await screen.findByRole('dialog', { name: '授權桌面版的帳號' });
  await user.type(await within(sheet).findByRole('textbox', { name: '驗證碼' }), 'code{Enter}');
}

describe('a member that waits for an authorization', () => {
  it('says so on its card, with the way to it, and works once it is given', async () => {
    const { user, call } = await open('desktopOnly', lineup);
    await waitFor(() => expect(cardLabel('前端')).toContain('要授權一次'));
    const card = (await findCard('前端')).closest('li') as HTMLElement;
    await user.click(await within(card).findByRole('button', { name: '授權 Personal 的桌面版' }));
    expect(call).toHaveBeenCalledWith('engine.authorize', {
      instance: expect.any(String),
      engine: 'desktop',
    });
    await authorize(user);
    await waitFor(() => expect(cardLabel('前端')).not.toContain('要授權一次'));
    expect(within(card).queryByRole('button', { name: '授權 Personal 的桌面版' })).toBeNull();
  });

  it('does not, by the sign-in its account works with', async () => {
    await open('bothUnauthorized', lineup);
    await findCard('前端');
    await waitFor(() => expect(cardLabel('前端')).toContain('等你回答'));
    expect(cardLabel('前端')).not.toContain('要授權一次');
  });

  it('does by the engine of its own card, though the account works with the other', async () => {
    await open('bothUnauthorized', lineup, async ({ client }) => {
      const member = { name: '前端', seats: 2, engine: 'desktop' as const };
      const card = (await client.call('crew.projects', null))[0]?.members.find(
        (each) => each.id === crewIds.frontend,
      );
      if (!card) throw new Error('no 前端');
      await client.call('crew.updateMember', {
        project: crewIds.app,
        id: card.id,
        member: { ...member, worker: card.worker },
      });
    });
    await waitFor(() => expect(cardLabel('前端')).toContain('要授權一次'));
    expect(cardLabel('前端')).toContain('引擎：桌面版');
    expect(cardLabel('駕駛員')).not.toContain('要授權一次');
  });
});

describe('a card’s engine', () => {
  it('follows its account, says whose that is, and keeps another', async () => {
    const { user, connection } = await open('both', lineup);
    await user.click(await findCard('前端'));
    const box = await editor();
    const group = within(box).getByRole('radiogroup', { name: '引擎' });
    expect(within(group).getByRole('radio', { name: '跟隨帳號' })).toBeChecked();
    expect(within(box).getByText('CLI · hello@example.net')).toBeVisible();
    await user.click(within(group).getByRole('radio', { name: '桌面版' }));
    expect(await within(box).findByText('studio@example.com')).toBeVisible();
    await waitFor(async () =>
      expect((await memberOf(connection, crewIds.frontend))?.engine).toBe('desktop'),
    );
    await user.click(within(group).getByRole('radio', { name: '跟隨帳號' }));
    await waitFor(async () =>
      expect((await memberOf(connection, crewIds.frontend))?.engine).toBeUndefined(),
    );
  });

  it('is marked on the card only while it is not the account’s', async () => {
    const { user } = await open('both', lineup);
    await user.click(await findCard('前端'));
    const group = within(await editor()).getByRole('radiogroup', { name: '引擎' });
    await user.click(within(group).getByRole('radio', { name: 'CLI' }));
    await waitFor(() => expect(cardLabel('前端')).not.toContain('引擎：'));
    await user.click(within(group).getByRole('radio', { name: '桌面版' }));
    await waitFor(() => expect(cardLabel('前端')).toContain('引擎：桌面版'));
  });

  it('is an account’s only', async () => {
    const { user } = await open('both', lineup);
    await user.click(await findCard('後端'));
    const box = await screen.findByRole('dialog', { name: '「後端」的設定' });
    expect(within(box).queryByRole('radiogroup', { name: '引擎' })).toBeNull();
  });

  it('has nothing to choose where both are one sign-in', async () => {
    const { user } = await open('same', lineup);
    await user.click(await findCard('前端'));
    expect(within(await editor()).queryByRole('radiogroup', { name: '引擎' })).toBeNull();
  });
});

describe('a member whose account is signed in without an account', () => {
  const PAID = '用的是 API，沒有方案額度';

  it.each<MockEngineCase>(['cliApi', 'cliApiBefore'])(
    'works, with no usage limits to tell: %s',
    async (which) => {
      const { user } = await open(which, lineup);
      await waitFor(() => expect(cardLabel('前端')).toContain(PAID));
      expect(cardLabel('前端')).toContain('等你回答');
      expect(cardLabel('前端')).not.toMatch(/額度已用|要重新登入|讀取/);
      const card = (await findCard('前端')).closest('li') as HTMLElement;
      expect(within(card).queryByRole('meter')).toBeNull();
      await user.click(await findCard('前端'));
      const box = await editor();
      expect(within(box).getByText('CLI · 用 API 登入')).toBeVisible();
      expect(within(box).getByText(PAID)).toBeVisible();
      expect(box).not.toHaveTextContent('hello@example.net');
      expect(within(box).queryByRole('meter')).toBeNull();
      await user.click(within(box).getByRole('button', { name: '由誰做：Personal' }));
      const list = await within(box).findByRole('listbox', { name: '由誰做' });
      const option = await within(list).findByRole('option', { name: /^Personal，/ });
      expect(option).toHaveAccessibleName(new RegExp(PAID));
      expect(option).not.toHaveAccessibleDescription(/額度已用/);
    },
  );

  it.each<[MockEngineCase, string, string]>([
    ['cliTerminal', '只在終端機裡用 API 登入', '~/.claude/settings.json'],
    ['desktopApi', '只在桌面版用 API 登入', '要另外登入 Claude 帳號'],
  ])('says why it cannot work, and what helps: %s', async (which, why, helps) => {
    const { user } = await open(which, lineup);
    await waitFor(() => expect(cardLabel('前端')).toContain(why));
    expect(cardLabel('前端')).not.toMatch(/要重新登入|未登入/);
    await user.click(await findCard('前端'));
    const box = await editor();
    expect(await within(box).findByRole('button', { name: '登入 CLI' })).toBeInTheDocument();
    expect(box).toHaveTextContent(why);
    expect(box).toHaveTextContent(helps);
    expect(box).not.toHaveTextContent(/要重新登入|未登入/);
  });

  it.each<[MockEngineCase, string, string, string]>([
    [
      'cliApi',
      'Invalid API key · Fix external API key',
      '金鑰沒有被接受',
      '~/.claude/settings.json 或環境變數裡的金鑰',
    ],
    [
      'cliToken',
      'Please run /login · API Error: 401 made up',
      '長期權杖沒有被接受',
      '~/.claude/settings.json 或環境變數裡的權杖',
    ],
  ])('says that its key was refused, and where to change it: %s', async (which, ...words) => {
    const [detail, why, helps] = words;
    const { user, crew } = await open(which, lineup);
    await findCard('前端');
    const refused = { state: 'unavailable', problem: 'signed_out', detail } as const;
    act(() => crew.changeWorker(`account:${ids.personal}`, refused));
    await waitFor(() => expect(cardLabel('前端')).toContain(why));
    expect(cardLabel('前端')).not.toMatch(/要重新登入|登入沒通過/);
    await user.click(await findCard('前端'));
    const box = await editor();
    expect(within(box).getByText(why)).toBeVisible();
    expect(box).toHaveTextContent(helps);
    // What the service answered may say why.
    expect(within(box).getByText(detail)).toBeVisible();
  });

  it('asks for a sign-in where its own ended, though a terminal has a key', async () => {
    const { user } = await open('cliEndedTerminal', lineup);
    await waitFor(() => expect(cardLabel('前端')).toContain('要重新登入'));
    await user.click(await findCard('前端'));
    const box = await editor();
    expect(await within(box).findByRole('button', { name: '登入 CLI' })).toBeInTheDocument();
    expect(box).not.toHaveTextContent(/只在終端機|settings\.json/);
  });

  it.each<[MockEngineCase, string]>([
    ['cliKeyDeclined', 'CLI · 未登入'],
    ['cliEndedKeyDeclined', 'CLI · hello@example.net'],
  ])('asks for a sign-in, and says that they declined its key: %s', async (which, who) => {
    const { user } = await open(which, lineup);
    await waitFor(() => expect(cardLabel('前端')).toContain('要重新登入'));
    await user.click(await findCard('前端'));
    const box = await editor();
    expect(await within(box).findByRole('button', { name: '登入 CLI' })).toBeInTheDocument();
    expect(within(box).getByText('要重新登入')).toBeVisible();
    expect(within(box).getByText(/^這個帳號設了 API 金鑰（ANTHROPIC_API_KEY）/)).toBeVisible();
    expect(within(box).getByText(who)).toBeVisible();
  });

  it('asks for no sign-in again where its goal has things to decide', async () => {
    await open('desktopApi', `/team?goal=${goalIds.signIn}`);
    const tray = await within(await findRail()).findByRole('region', { name: /^等你決定，/ });
    await waitFor(() =>
      expect(tray).toHaveTextContent('Personal 的 Claude 在桌面版用 API 登入，協作用不了'),
    );
    expect(tray).toHaveTextContent('要另外登入 Claude 帳號');
    expect(tray).not.toHaveTextContent('重新登入');
  });

  it('says there that a key was declined, under the sign-in it asks for', async () => {
    await open('cliEndedKeyDeclined', `/team?goal=${goalIds.signIn}`);
    const tray = await within(await findRail()).findByRole('region', { name: /^等你決定，/ });
    await waitFor(() => expect(tray).toHaveTextContent('這個帳號設了 API 金鑰'));
    expect(tray).toHaveTextContent('Personal 的 Claude 要重新登入');
  });
});

describe('a member signed out in an account that is off', () => {
  const START_FIRST = '如果已經在 settings.json 裡設好金鑰，先啟動這個帳號，就會重新讀取。';

  it('says in its editor that a key set since is read as that starts', async () => {
    const { user, crew } = await open('cliEnded', lineup);
    await waitFor(() => expect(cardLabel('前端')).toContain('要重新登入'));
    await user.click(await findCard('前端'));
    const box = await editor();
    expect(await within(box).findByRole('button', { name: '登入 CLI' })).toBeInTheDocument();
    expect(box).not.toHaveTextContent('settings.json');
    turnPersonal(crew, 'stopped');
    expect(await within(box).findByText(START_FIRST)).toBeVisible();
    expect(within(box).getByText('要重新登入')).toBeVisible();
    expect(cardLabel('前端')).not.toContain('settings.json');
  });

  it('says so where its goal has things to decide', async () => {
    const { crew } = await open('cliEnded', `/team?goal=${goalIds.signIn}`);
    const tray = await within(await findRail()).findByRole('region', { name: /^等你決定，/ });
    await waitFor(() => expect(tray).toHaveTextContent('Personal 的 Claude 要重新登入'));
    expect(tray).not.toHaveTextContent('settings.json');
    turnPersonal(crew, 'stopped');
    await waitFor(() => expect(tray).toHaveTextContent(START_FIRST));
  });

  it('says so where that stopped its task', async () => {
    const { crew } = await open('cliEnded', '/team?task=t00002');
    const stop = { reason: 'error', cause: 'signed_out' } as const;
    act(() => crew.changeTask('t00002', { state: 'stopped', next: 'you', stop }));
    const view = await findTask('登入頁表單樣式');
    const name = 'Personal 的 Claude 要重新登入。登入後按「繼續」。';
    const note = await within(view).findByRole('region', { name });
    await within(note).findByRole('button', { name: '登入 CLI' });
    expect(note).not.toHaveTextContent('settings.json');
    turnPersonal(crew, 'stopped');
    expect(await within(note).findByText(START_FIRST)).toBeVisible();
    expect(note).toHaveAccessibleName(name);
  });
});

describe('what waits for an authorization', () => {
  it('is the person’s in the task list, with the way to it at the end of its line', async () => {
    const { user } = await open('desktopOnly', `/team?goal=${goalIds.signIn}`);
    const rail = await findRail();
    // The tray asks for the authorization once; the task is listed with the others that wait.
    const tray = await within(rail).findByRole('region', { name: /^等你決定，/ });
    expect(tray).toHaveTextContent('Personal 的 Claude 要授權一次才能做事');
    expect(tray).not.toHaveTextContent('要重新登入');
    await unfoldRail(rail, '等待中', user);
    const row = await within(rail).findByRole('button', { name: /^登入頁無障礙檢查.*要授權一次/ });
    const item = row.closest('li') as HTMLElement;
    await user.click(await within(item).findByRole('button', { name: '授權 Personal 的桌面版' }));
    await authorize(user);
    await waitFor(() => expect(within(rail).queryByText(/要授權一次/)).toBeNull());
  });

  it('counts as 「需要你」, a goal’s lead too', async () => {
    const { connection } = await open('desktopOnly', `/team?goal=${goalIds.release}`);
    const goals = await connection.client.call('crew.goals', { project: crewIds.app });
    const before = needsYouIn([goals]);
    expect(goals.find((goal) => goal.id === goalIds.release)?.counts.needsYou).toBe(1);
    act(() => connection.scenarios.engines(2, 'desktopReady'));
    const after = await connection.client.call('crew.goals', { project: crewIds.app });
    expect(needsYouIn([after])).toBe(before - 2);
  });

  it('is asked for in a goal’s place, which goes on once it is given', async () => {
    const { user, call } = await open('desktopOnly', `/team?goal=${goalIds.release}`);
    const panel = (await screen.findByRole('heading', { name: 'Personal 的 Claude 要授權一次' }))
      .parentElement as HTMLElement;
    await user.click(await within(panel).findByRole('button', { name: '授權 Personal 的桌面版' }));
    await authorize(user);
    await waitFor(() =>
      expect(call).toHaveBeenCalledWith('crew.openGoal', { goal: goalIds.release }),
    );
  });
});
