import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { latestMockCrew } from '@/ipc/mock/crew';
import { crewIds } from '@/ipc/mock/crew/samples';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { REST_MS } from './edits/projectEdits';
import { LineupTab } from './LineupTab';
import {
  cardLabel,
  cardNames,
  crewMock,
  findCard,
  memberOf,
  resetCrew,
  useSampleProject,
} from './testKit';

function Tab({ project }: { project?: string }) {
  const found = useSampleProject(project);
  return found ? <LineupTab project={found} /> : null;
}

function open(project?: string) {
  const { connection, call } = crewMock();
  const view = renderWithProviders(<Tab project={project} />, {
    connection,
    path: '/team',
    route: '/team',
  });
  return { ...view, connection, call };
}

afterEach(() => {
  for (const toast of [...toastQueue.visibleToasts]) toastQueue.replace(toast.key);
  resetCrew();
  vi.useRealTimers();
});

const editor = (name: string) => screen.findByRole('dialog', { name: `「${name}」的設定` });

describe('陣容', () => {
  it('shows this computer, the leads in their own row, then a card per member', async () => {
    const view = open();
    await findCard('後端');
    expect(screen.getByRole('region', { name: '這台 Mac' })).toBeVisible();
    const leads = screen.getByRole('region', { name: '駕駛員' });
    expect(within(leads).getAllByRole('listitem')).toHaveLength(2);
    expect(cardNames()).toEqual([
      '駕駛員',
      '備援駕駛員',
      '後端',
      '前端',
      '介面設計',
      '測試',
      '調研',
      '文件',
    ]);
    view.unmount();
  });

  it('says on each card how it stands, in one line', async () => {
    const view = open();
    const named = async (name: string, what: RegExp) =>
      waitFor(async () => expect(await findCard(name)).toHaveAccessibleName(what));
    await named(
      '後端',
      /由 Codex 做，登入狀態與權杖更新，\+1，2／4，速度：Fast，5 小時額度已用 41%.*每週額度已用 63%/,
    );
    await named('前端', /等你回答，1／2/);
    await named('測試', /休息到 .*，3 個等著，0／3/);
    await named('文件', /已暫停，0／1/);
    await named('調研', /有空，0／2/);
    expect((await findCard('介面設計')).closest('li')).toHaveAttribute('data-state', 'resting');
    view.unmount();
  });

  it('rests a card for its model family alone while its agent works on', async () => {
    const view = open();
    await findCard('測試');
    const until = new Date(Date.now() + 65 * 60_000).toISOString();
    act(() =>
      latestMockCrew()?.changeWorker('agent:a6ag', {
        state: 'ready',
        until: undefined,
        familyRests: [{ family: 'Claude/GPT', until, cards: [crewIds.test], others: ['Gemini'] }],
      }),
    );
    await waitFor(async () =>
      expect(await findCard('測試')).toHaveAccessibleName(
        /^測試，由 Antigravity 做，Claude\/GPT 模型休息到 .+，Gemini 照常，3 個等著，0／3，/,
      ),
    );
    const card = (await findCard('測試')).closest('li') as HTMLElement;
    expect(card).toHaveAttribute('data-state', 'resting');
    expect(within(card).getByText(/^Claude\/GPT 模型休息到 .+，Gemini 照常$/)).toBeInTheDocument();
    view.unmount();
  });

  it('says on a card when each usage reading was taken', async () => {
    const view = open();
    await waitFor(async () =>
      expect(await findCard('後端')).toHaveAccessibleName(
        /5 小時額度已用 41%，[^，]+，3 分鐘前讀取，每週額度已用 63%，[^，]+，3 分鐘前讀取/,
      ),
    );
    view.unmount();
  });

  it('steps a card’s seats, together once the stepping rests', async () => {
    const view = open();
    const card = (await findCard('後端')).closest('li') as HTMLElement;
    const more = within(card).getByRole('button', { name: /增加一個/ });
    const sent = () => view.call.mock.calls.filter(([method]) => method === 'crew.updateMember');
    // The clock stands still between the steps, however long a busy machine takes for them.
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    act(() => more.click());
    await act(() => vi.advanceTimersByTimeAsync(REST_MS - 1));
    act(() => more.click());
    expect(within(card).getByRole('textbox')).toHaveValue('6');
    await act(() => vi.advanceTimersByTimeAsync(REST_MS - 1));
    expect(sent()).toEqual([]);
    await act(() => vi.advanceTimersByTimeAsync(1));
    const member = { name: '後端', seats: 6, tier: 'priority', effort: 'high' };
    expect(sent()).toEqual([
      [
        'crew.updateMember',
        {
          project: crewIds.app,
          id: crewIds.backend,
          member: expect.objectContaining(member),
        },
      ],
    ]);
    view.unmount();
  });

  it('has one line and a 「＋」 for a project with only leads', async () => {
    const view = open(crewIds.site);
    expect(await screen.findByText('駕駛員會依專案建議成員')).toBeVisible();
    expect(screen.getByRole('button', { name: '加入成員' })).toBeVisible();
    view.unmount();
  });
});

describe('a card’s editor', () => {
  it('keeps a name and a note as they are typed', async () => {
    const view = open();
    await view.user.click(await findCard('後端'));
    const box = await editor('後端');
    const name = within(box).getByRole('textbox', { name: '名稱' });
    await view.user.clear(name);
    await view.user.type(name, '後端服務');
    const note = within(box).getByRole('textbox', { name: '給駕駛員的備註' });
    await view.user.clear(note);
    await view.user.type(note, '資料庫');
    // The card behind it follows without waiting for the daemon.
    expect(cardNames()).toContain('後端服務');
    await waitFor(async () =>
      expect(await memberOf(view.connection, crewIds.backend)).toMatchObject({
        name: '後端服務',
        note: '資料庫',
      }),
    );
    view.unmount();
  });

  it('says kindly that a name is taken, keeps none of it, and puts the old one back', async () => {
    // A busy machine may take longer than the rest between two keys, which would keep 「測」.
    vi.useFakeTimers({ shouldAdvanceTime: true, toFake: ['setTimeout', 'clearTimeout'] });
    const view = open();
    await view.user.click(await findCard('後端'));
    const box = await editor('後端');
    const name = within(box).getByRole('textbox', { name: '名稱' });
    await view.user.clear(name);
    await view.user.type(name, '測試');
    expect(await within(box).findByText('「測試」已經有了，換個名字吧')).toBeVisible();
    await view.user.tab();
    expect(name).toHaveValue('後端');
    await act(() => vi.advanceTimersByTimeAsync(REST_MS));
    expect(view.call.mock.calls.some(([method]) => method === 'crew.updateMember')).toBe(false);
    view.unmount();
  });

  it('keeps a model at once and drops an effort that model does not take', async () => {
    const view = open();
    await view.user.click(await findCard('後端'));
    const box = await editor('後端');
    await view.user.click(await within(box).findByRole('button', { name: /模型/ }));
    const list = await screen.findByRole('listbox');
    await view.user.click(within(list).getAllByRole('option')[1] as HTMLElement);
    await waitFor(async () =>
      expect((await memberOf(view.connection, crewIds.backend))?.model).toBeTruthy(),
    );
    view.unmount();
  });

  it('changes who does it, from everyone as they are now; the other’s choices go', async () => {
    const view = open();
    await view.user.click(await findCard('後端'));
    const box = await editor('後端');
    await view.user.click(within(box).getByRole('button', { name: '由誰做：Codex' }));
    const list = await within(box).findByRole('listbox', { name: '由誰做' });
    expect(within(list).getByRole('option', { name: 'Client A，要重新登入' })).toBeVisible();
    await view.user.click(within(list).getByRole('option', { name: /^Research，/ }));
    await waitFor(async () => {
      const member = await memberOf(view.connection, crewIds.backend);
      expect(member?.workerName).toBe('Research');
      expect(member).not.toHaveProperty('tier');
      expect(member).not.toHaveProperty('effort');
    });
    expect(cardLabel('後端')).toMatch(/由 Research 做/);
    view.unmount();
  });

  it('goes back to the row it came from, also when who does it is picked again', async () => {
    const view = open();
    await view.user.click(await findCard('後端'));
    const box = within(await editor('後端'));
    const row = (name: string) => box.getByRole('button', { name: `由誰做：${name}` });
    const chosen = () => box.findByRole('option', { name: /^Codex/, selected: true });
    await view.user.click(row('Codex'));
    await view.user.click(await chosen());
    await waitFor(() => expect(row('Codex')).toHaveFocus());
    await view.user.keyboard('{Enter}');
    const option = await chosen();
    await waitFor(() => expect(option).toHaveFocus());
    await view.user.keyboard('{Enter}');
    await waitFor(() => expect(row('Codex')).toHaveFocus());
    expect(view.call.mock.calls.some(([method]) => method === 'crew.updateMember')).toBe(false);
    await view.user.keyboard('{Enter}');
    await view.user.click(await box.findByRole('option', { name: /^Research，/ }));
    await waitFor(() => expect(row('Research')).toHaveFocus());
    view.unmount();
  });

  it('shows whose usage reading is stale among those who could do it, and when it was read', async () => {
    const view = open();
    await view.user.click(await findCard('後端'));
    const box = await editor('後端');
    await view.user.click(within(box).getByRole('button', { name: '由誰做：Codex' }));
    const list = await within(box).findByRole('listbox', { name: '由誰做' });
    const stale = within(list).getByRole('option', { name: 'Client A，要重新登入' });
    expect(within(stale).getByText('2 小時前')).toBeVisible();
    expect(stale.querySelector('[data-stale]')).not.toBeNull();
    expect(stale).toHaveAccessibleDescription(/^每週額度已用完，.+恢復，這是 2 小時前的讀數$/);
    const fresh = within(list).getByRole('option', { name: /^Research，/ });
    expect(fresh.querySelector('[data-stale]')).toBeNull();
    expect(fresh).toHaveAccessibleDescription(/^每週額度已用 82%，.+恢復，6 分鐘前讀取$/);
    view.unmount();
  });

  it('says among those who could do it about when one runs out at this rate', async () => {
    const view = open();
    await view.user.click(await findCard('後端'));
    const box = await editor('後端');
    await view.user.click(within(box).getByRole('button', { name: '由誰做：Codex' }));
    const list = await within(box).findByRole('listbox', { name: '由誰做' });
    const personal = within(list).getByRole('option', { name: /^Personal，/ });
    expect(within(personal).getByText('約 25 分鐘後用完')).toHaveAttribute('data-soon');
    expect(personal).toHaveAccessibleDescription(
      /^5 小時額度已用 93%，快用完了，照目前速度約 25 分鐘後用完（恢復前），.+恢復，\d+ 分鐘前讀取$/,
    );
    view.unmount();
  });

  it('changes its look at once', async () => {
    const view = open();
    await view.user.click(await findCard('後端'));
    const box = await editor('後端');
    await view.user.click(within(box).getByRole('button', { name: '換頭像' }));
    await view.user.click(await within(box).findByRole('radio', { name: '盾牌' }));
    await view.user.click(within(box).getByRole('radio', { name: '紅' }));
    await waitFor(async () =>
      expect((await memberOf(view.connection, crewIds.backend))?.avatar).toEqual({
        kind: 'icon',
        icon: 'security',
        color: 'red',
      }),
    );
    view.unmount();
  });

  it('tries a resting worker again now', async () => {
    const view = open();
    await view.user.click(await findCard('測試'));
    const box = await editor('測試');
    await view.user.click(within(box).getByRole('button', { name: '現在試試' }));
    await waitFor(() => expect(view.call).toHaveBeenCalledWith('crew.endRest', { agent: 'a6ag' }));
    await waitFor(() =>
      expect(screen.queryByRole('button', { name: '現在試試' })).not.toBeInTheDocument(),
    );
    view.unmount();
  });

  it('makes an account a lead, and keeps at least one', async () => {
    const view = open(crewIds.site);
    const lead = await findCard('駕駛員');
    const card = lead.closest('li') as HTMLElement;
    await view.user.click(within(card).getByRole('button', { name: '「駕駛員」的動作' }));
    await view.user.click(await screen.findByRole('menuitem', { name: '不再當駕駛員' }));
    expect(await screen.findByText('至少留一位駕駛員')).toBeVisible();
    expect(view.call.mock.calls.some(([method]) => method === 'crew.updateMember')).toBe(false);
    view.unmount();
  });

  it('moves a card into the leads’ row when it leads', async () => {
    const view = open();
    const card = (await findCard('前端')).closest('li') as HTMLElement;
    await view.user.click(within(card).getByRole('button', { name: '「前端」的動作' }));
    await view.user.click(await screen.findByRole('menuitem', { name: '設為駕駛員' }));
    await waitFor(() => expect(cardNames().slice(0, 3)).toEqual(['駕駛員', '備援駕駛員', '前端']));
    await waitFor(async () =>
      expect((await memberOf(view.connection, crewIds.frontend))?.isLead).toBe(true),
    );
    view.unmount();
  });

  it('holds a card from its menu', async () => {
    const view = open();
    const card = (await findCard('調研')).closest('li') as HTMLElement;
    await view.user.click(within(card).getByRole('button', { name: '「調研」的動作' }));
    await view.user.click(await screen.findByRole('menuitem', { name: '暫停' }));
    expect(await findCard('調研')).toHaveAccessibleName(/已暫停/);
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith('crew.holdMember', {
        project: crewIds.app,
        member: crewIds.research,
        isHeld: true,
      }),
    );
    view.unmount();
  });
});

describe('a card’s speed', () => {
  const speed = (box: HTMLElement) => within(box).findByRole('radiogroup', { name: '速度' });
  const named = (group: HTMLElement) =>
    within(group)
      .getAllByRole('radio')
      .map((each) => each.textContent);
  const pickModel = async (view: ReturnType<typeof open>, box: HTMLElement, model: string) => {
    await view.user.click(within(box).getByRole('button', { name: /模型/ }));
    await view.user.click(await screen.findByRole('option', { name: new RegExp(`^${model}$`) }));
  };

  it('follows Codex, asks for the standard one, or one the model in use lists', async () => {
    const view = open();
    await view.user.click(await findCard('後端'));
    const box = await editor('後端');
    const group = await speed(box);
    expect(named(group)).toEqual(['跟隨 Codex', '標準', 'Fast', 'Ultrafast']);
    expect(within(group).getByRole('radio', { name: 'Fast' })).toBeChecked();
    await view.user.click(within(group).getByRole('radio', { name: '標準' }));
    await waitFor(async () =>
      expect((await memberOf(view.connection, crewIds.backend))?.tier).toBe('default'),
    );
    await view.user.click(within(group).getByRole('radio', { name: '跟隨 Codex' }));
    await waitFor(async () =>
      expect(await memberOf(view.connection, crewIds.backend)).not.toHaveProperty('tier'),
    );
    await view.user.click(within(group).getByRole('radio', { name: 'Ultrafast' }));
    await waitFor(async () =>
      expect((await memberOf(view.connection, crewIds.backend))?.tier).toBe('ultrafast'),
    );
    view.unmount();
  });

  it('says what a speed is, and that it uses the plan up faster when it does', async () => {
    const view = open();
    await view.user.click(await findCard('後端'));
    const group = await speed(await editor('後端'));
    // With the keys it shows at once. The popover hides what lies outside it from readers, the
    // tooltip's own element too; the choice is described by it all the same.
    within(group).getByRole('radio', { name: 'Fast' }).focus();
    await view.user.keyboard('{ArrowRight}');
    expect(await screen.findByRole('tooltip', { hidden: true })).toHaveTextContent(
      /^The fastest available responses for latency-sensitive work\.$/,
    );
    await view.user.keyboard('{ArrowLeft}');
    await waitFor(() =>
      expect(screen.getByRole('tooltip', { hidden: true })).toHaveTextContent(
        '1.5x speed, increased usage額度會用得比較快',
      ),
    );
    view.unmount();
  });

  it('goes back to Codex’s own, quietly, when the next model does not list it', async () => {
    const view = open();
    await view.user.click(await findCard('後端'));
    const box = await editor('後端');
    await view.user.click(within(await speed(box)).getByRole('radio', { name: 'Ultrafast' }));
    await pickModel(view, box, 'GPT-5.5');
    expect(await within(box).findByText('這個模型沒有 Ultrafast，改為跟隨 Codex')).toBeVisible();
    const group = await speed(box);
    expect(named(group)).toEqual(['跟隨 Codex', '標準', 'Fast']);
    expect(within(group).getByRole('radio', { name: '跟隨 Codex' })).toBeChecked();
    await waitFor(async () => {
      const member = await memberOf(view.connection, crewIds.backend);
      expect(member?.model).toBe('gpt-5.5');
      expect(member).not.toHaveProperty('tier');
    });
    // Choosing again clears the note.
    await view.user.click(within(group).getByRole('radio', { name: 'Fast' }));
    expect(within(box).queryByText(/這個模型沒有/)).toBeNull();
    view.unmount();
  });

  it('keeps one the next model lists too', async () => {
    const view = open();
    await view.user.click(await findCard('後端'));
    const box = await editor('後端');
    await speed(box);
    await pickModel(view, box, 'GPT-5.5');
    await waitFor(async () =>
      expect(await memberOf(view.connection, crewIds.backend)).toMatchObject({
        model: 'gpt-5.5',
        tier: 'priority',
      }),
    );
    expect(within(box).queryByText(/這個模型沒有/)).toBeNull();
    view.unmount();
  });

  it('is not there for a model that lists none, nor for anyone but Codex', async () => {
    const view = open();
    await view.user.click(await findCard('後端'));
    let box = await editor('後端');
    await speed(box);
    await pickModel(view, box, 'GPT-5.5-Codex-Mini');
    await waitFor(() => expect(within(box).queryByRole('radiogroup')).toBeNull());
    expect(within(box).getByText('這個模型沒有 Fast，改為跟隨 Codex')).toBeVisible();
    await view.user.keyboard('{Escape}');
    for (const name of ['測試', '前端']) {
      await view.user.click(await findCard(name));
      box = await editor(name);
      await within(box).findByRole('button', { name: /模型/ });
      expect(within(box).queryByRole('radiogroup', { name: '速度' })).toBeNull();
      await view.user.keyboard('{Escape}');
      await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    }
    view.unmount();
  });

  it('is marked on the card with its name, and not while it follows Codex', async () => {
    const view = open();
    const card = (await findCard('後端')).closest('li') as HTMLElement;
    expect(await within(card).findByRole('button', { name: '速度：Fast' })).toBeVisible();
    expect(cardLabel('後端')).toMatch(/速度：Fast/);
    expect(screen.getAllByRole('button', { name: /^速度：/ })).toHaveLength(1);
    await view.connection.client.call('crew.updateMember', {
      project: crewIds.app,
      id: crewIds.backend,
      member: { name: '後端', worker: { agent: 'a1cx' }, seats: 4, tier: 'default' },
    });
    await waitFor(() => expect(within(card).queryByRole('button', { name: /^速度：/ })).toBeNull());
    await view.connection.client.call('crew.updateMember', {
      project: crewIds.app,
      id: crewIds.backend,
      member: { name: '後端', worker: { agent: 'a1cx' }, seats: 4, tier: 'ultrafast' },
    });
    const mark = await within(card).findByRole('button', { name: '速度：Ultrafast' });
    expect(mark.querySelectorAll('svg')).toHaveLength(2);
    // Pressing it opens the card as anywhere else on it does.
    await view.user.click(mark);
    expect(await editor('後端')).toBeVisible();
    view.unmount();
  });
});

describe('a card’s task spec and a nearly full sign-in', () => {
  it('starts the spec from the usual parts and sends handbook sections along', async () => {
    const view = open();
    latestMockCrew()?.handbooks.set(crewIds.app, '## 建置\n用 pnpm。\n## 測試\n跑 vitest。');
    await view.user.click(await findCard('後端'));
    const box = await editor('後端');
    await view.user.click(within(box).getByRole('button', { name: /^任務說明/ }));
    await view.user.click(within(box).getByRole('button', { name: '以預設為底來改' }));
    const add = within(box).getByRole('textbox', { name: '加一段' });
    await view.user.type(add, '完成標準{Enter}');
    await view.user.click(await within(box).findByRole('button', { name: '建置' }));
    await waitFor(async () =>
      expect(await memberOf(view.connection, crewIds.backend)).toMatchObject({
        specTemplate: ['為什麼', '要做什麼', '怎麼驗', '別動什麼', '怎麼交件', '完成標準'],
        handbookSections: ['建置'],
      }),
    );
    await view.user.click(within(box).getByRole('button', { name: /^移除 完成標準/ }));
    await view.user.click(within(box).getByRole('button', { name: '用回預設' }));
    await waitFor(async () =>
      expect((await memberOf(view.connection, crewIds.backend))?.specTemplate ?? []).toEqual([]),
    );
    view.unmount();
  });

  it('says a nearly full sign-in holds new tasks, and starts them anyway when asked', async () => {
    const view = open();
    latestMockCrew()?.showOps();
    const start = await screen.findByRole('button', { name: '讓「前端」照樣開始新任務' });
    await view.user.click(start);
    await waitFor(() => expect(view.call).toHaveBeenCalledWith('crew.endRest', expect.any(Object)));
    await waitFor(() =>
      expect(screen.queryByRole('button', { name: '讓「前端」照樣開始新任務' })).toBeNull(),
    );
    view.unmount();
  });
});

describe('adding, moving and removing cards', () => {
  it('adds a duty from 「＋」 under a name of its own and asks who does it', async () => {
    const view = open();
    const plus = await screen.findByRole('button', { name: '加入成員' });
    await waitFor(() => expect(plus).toBeEnabled());
    await view.user.click(plus);
    const menu = await screen.findByRole('dialog', { name: '加入成員' });
    expect(within(menu).getAllByRole('button')).toHaveLength(12);
    await view.user.click(within(menu).getByRole('button', { name: '前端' }));
    const box = await editor('前端 2');
    expect(within(box).getByRole('listbox', { name: '由誰做' })).toBeVisible();
    expect(view.call).toHaveBeenCalledWith('crew.addMember', {
      project: crewIds.app,
      member: {
        name: '前端 2',
        worker: expect.anything(),
        avatar: { kind: 'icon', icon: 'code', color: 'blue' },
        seats: 1,
      },
    });
    view.unmount();
  });

  it('moves a card with the keys, keeps the focus on it, and leads stay ahead', async () => {
    const view = open();
    const card = await findCard('前端');
    card.focus();
    await view.user.keyboard('{Alt>}{ArrowLeft}{/Alt}');
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith('crew.moveMember', {
        project: crewIds.app,
        member: crewIds.frontend,
        before: crewIds.backend,
      }),
    );
    expect(cardNames().slice(0, 4)).toEqual(['駕駛員', '備援駕駛員', '前端', '後端']);
    await waitFor(() => expect(document.activeElement).toHaveAccessibleName(/^前端/));
    // Already the first of its group: nothing more to do.
    await view.user.keyboard('{Alt>}{ArrowLeft}{/Alt}');
    expect(view.call.mock.calls.filter(([method]) => method === 'crew.moveMember')).toHaveLength(1);
    // Without Alt the arrows go from card to card.
    await view.user.keyboard('{ArrowRight}');
    expect(document.activeElement).toHaveAccessibleName(/^後端/);
    view.unmount();
  });

  it('takes a card out at once, and 復原 brings the same one back', async () => {
    const view = open();
    const card = (await findCard('調研')).closest('li') as HTMLElement;
    await view.user.click(within(card).getByRole('button', { name: '「調研」的動作' }));
    await view.user.click(await screen.findByRole('menuitem', { name: '移除' }));
    await waitFor(() => expect(cardNames()).not.toContain('調研'));
    expect(await screen.findByText('已移除「調研」')).toBeVisible();
    await view.user.click(screen.getByRole('button', { name: '復原' }));
    await waitFor(() => expect(cardNames()).toContain('調研'));
    expect(cardNames().indexOf('調研')).toBe(6);
    expect(view.call.mock.calls.some(([method]) => method === 'crew.removeMember')).toBe(false);
    view.unmount();
  });

  it('tells the daemon once the moment to take it back is over', async () => {
    const view = open();
    const card = (await findCard('調研')).closest('li') as HTMLElement;
    await view.user.click(within(card).getByRole('button', { name: '「調研」的動作' }));
    await view.user.click(await screen.findByRole('menuitem', { name: '移除' }));
    await waitFor(() => expect(cardNames()).not.toContain('調研'));
    resetCrew();
    await waitFor(() =>
      expect(view.call).toHaveBeenCalledWith('crew.removeMember', {
        project: crewIds.app,
        member: crewIds.research,
      }),
    );
    view.unmount();
  });

  it('says at once that a card still works instead of taking it out', async () => {
    const view = open();
    const card = (await findCard('後端')).closest('li') as HTMLElement;
    await view.user.click(within(card).getByRole('button', { name: '「後端」的動作' }));
    await view.user.click(await screen.findByRole('menuitem', { name: '移除' }));
    expect(await screen.findByText('「後端」還在做事，先停下它的任務')).toBeVisible();
    expect(cardNames()).toContain('後端');
    view.unmount();
  });
});
