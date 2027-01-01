// What the person reads before an account's Antigravity goes on a card: their press is taken for
// their word that it may work in the project's folders (`crew/consent.rs`), so the sentence has to
// be there first, wherever there is such a press.
import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { useCrewLineups } from '@/ipc/crewQueries';
import type { MockAgyCase } from '@/ipc/mock/agy/cases';
import { goalIds, latestMockCrew } from '@/ipc/mock/crew';
import { lineupIds } from '@/ipc/mock/crew/lineupSamples';
import { crewIds } from '@/ipc/mock/crew/samples';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { LineupTab } from '../lineup/LineupTab';
import { crewMock, findCard, resetCrew, useSampleProject } from '../lineup/testKit';
import { LineupCard } from '../lineupCard/LineupCard';
import { LineupPin } from '../lineupCard/LineupPin';
import { NewProjectSheet } from '../project/NewProjectSheet';
import { ProjectSheet } from '../project/ProjectSheet';

const STARTS = /專案資料夾裡別人寫好的 hook（會自動執行的指令）和 MCP 工具就會直接啟動/;
const UNATTENDED = /沒有人看著時，它也會接著做。/;

function Tab() {
  const project = useSampleProject();
  return project ? <LineupTab project={project} /> : null;
}

function Settings() {
  const project = useSampleProject();
  return project ? <ProjectSheet project={project} isOpen onOpenChange={() => {}} /> : null;
}

const Pinned = () => <LineupPin project={crewIds.app} goal={goalIds.signIn} />;

function Proposal({ isReadOnly }: { isReadOnly?: boolean }) {
  const { data } = useCrewLineups(crewIds.app);
  const lineup = data?.find((each) => each.id === lineupIds.pending);
  return lineup ? <LineupCard lineup={lineup} isReadOnly={isReadOnly} /> : null;
}

let dispose = () => {};
afterEach(() => {
  resetCrew();
  dispose();
  dispose = () => {};
  vi.restoreAllMocks();
});

/** Personal has an Antigravity too, but for null; `before` the page shows. */
function open(page: React.ReactElement, which: MockAgyCase | null, before = () => {}) {
  const { connection, call } = crewMock();
  if (which) connection.scenarios.agy.play(2, which);
  before();
  const view = renderWithProviders(page, { connection, path: '/team', route: '/team' });
  dispose = view.unmount;
  return { ...view, connection, call };
}

async function openChooser(view: ReturnType<typeof open>, card: string) {
  await view.user.click(await findCard(card));
  const box = within(await screen.findByRole('dialog', { name: `「${card}」的設定` }));
  await view.user.click(box.getByRole('button', { name: /^由誰做：/ }));
  return { box, list: await box.findByRole('listbox', { name: '由誰做' }) };
}

describe('before Antigravity goes on a card', () => {
  it.each(['後端', '駕駛員'])(
    'says what starts with it where 「%s」 is given to someone',
    async (card) => {
      const view = open(<Tab />, 'account');
      const { box, list } = await openChooser(view, card);
      expect(box.getByText(STARTS)).toBeVisible();
      expect(list).toHaveAccessibleDescription(STARTS);
      // Of the one it is given to only: nobody chose it yet.
      expect(box.queryByText(UNATTENDED)).toBeNull();
      await view.user.click(within(list).getByRole('option', { name: /^Personal · Antigravity/ }));
      expect(await box.findByText(UNATTENDED)).toBeVisible();
      expect(view.call).toHaveBeenCalledWith(
        'crew.updateMember',
        expect.objectContaining({
          member: expect.objectContaining({ worker: { antigravity: ids.personal } }),
        }),
      );
    },
  );

  it('says nothing of a Google account where it goes by a key', async () => {
    const view = open(<Tab />, 'apiKey');
    const { box, list } = await openChooser(view, '後端');
    expect(box.getByText(STARTS)).toBeVisible();
    await view.user.click(within(list).getByRole('option', { name: /^Personal · Antigravity/ }));
    await box.findByRole('button', { name: /^由誰做：Personal · Antigravity/ });
    expect(box.queryByText(UNATTENDED)).toBeNull();
    expect(box.queryByText(STARTS)).toBeNull();
  });

  it('says nothing where no account has it', async () => {
    const { box, list } = await openChooser(open(<Tab />, null), '後端');
    expect(box.queryByText(STARTS)).toBeNull();
    expect(list).not.toHaveAttribute('aria-describedby');
  });

  it('says it with the duties where a new card would be its at once', async () => {
    const view = open(<Tab />, 'account');
    await findCard('後端');
    const adds = async () => {
      await view.user.click(await screen.findByRole('button', { name: '加入成員' }));
      return within(await screen.findByRole('dialog', { name: '加入成員' }));
    };
    // Somebody else is free: a new card is theirs.
    expect((await adds()).queryByText(STARTS)).toBeNull();
    await view.user.keyboard('{Escape}');
    const crew = latestMockCrew();
    act(() => {
      for (const worker of crew?.workers ?? []) {
        if (!('antigravity' in worker.worker)) worker.state = 'unavailable';
      }
      crew?.runtime.emit({ event: 'crew.workers', data: structuredClone(crew.workers) });
    });
    const menu = await adds();
    expect(await menu.findByText(STARTS)).toBeVisible();
    expect(menu.getByText(UNATTENDED)).toBeVisible();
  });

  it('says it by the lead of a new project, before that is made', async () => {
    const page = <NewProjectSheet isOpen onOpenChange={() => {}} onCreated={() => {}} />;
    const view = open(page, 'account');
    const sheet = within(await screen.findByRole('dialog', { name: '新專案' }));
    const lead = await sheet.findByRole('radio', { name: /^Personal · Antigravity/ });
    expect(sheet.queryByText(STARTS)).toBeNull();
    const row = lead.closest('label') as HTMLElement;
    const comesIntoSight = vi.fn();
    row.scrollIntoView = comesIntoSight;
    await view.user.click(lead);
    expect(comesIntoSight).toHaveBeenCalledWith({ block: 'nearest' });
    const said = await sheet.findByText(STARTS);
    expect(said.closest('[role="status"]')).toHaveTextContent(UNATTENDED);
  });

  it('says it by what adds a folder to a project it works for', async () => {
    const folders = async () => within(await screen.findByRole('region', { name: '資料夾' }));
    const adds = { name: '加入資料夾…' };
    const without = open(<Settings />, 'account');
    const plain = (await folders()).getByRole('button', adds);
    expect((await folders()).queryByText(STARTS)).toBeNull();
    expect(plain).not.toHaveAttribute('aria-describedby');
    without.unmount();

    open(<Settings />, 'account', () => {
      const [card] = latestMockCrew()?.project(crewIds.app)?.members ?? [];
      if (card) card.worker = { antigravity: ids.personal };
    });
    expect(await (await folders()).findByText(STARTS)).toBeVisible();
    expect((await folders()).queryByText(UNATTENDED)).toBeNull();
    expect((await folders()).getByRole('button', adds)).toHaveAccessibleDescription(STARTS);
  });

  it('says it on a lineup that has it, before that is applied', async () => {
    const view = open(<Proposal />, 'account');
    const box = within(await screen.findByRole('region', { name: '陣容建議' }));
    expect(box.queryByText(STARTS)).toBeNull();
    await view.user.click(box.getByRole('button', { name: '資安由誰做：Research' }));
    await view.user.click(await screen.findByRole('menuitem', { name: /^Personal · Antigravity/ }));
    await waitFor(() => expect(box.getByText(STARTS)).toBeVisible());
    expect(box.getByText(UNATTENDED)).toBeVisible();
    expect(box.getByRole('button', { name: '套用' })).toBeEnabled();
  });

  it('says it by the pinned line’s own 套用, once, and nothing on a lineup only read', async () => {
    const view = open(<Pinned />, 'account', () => {
      const lineup = latestMockCrew()?.lineups.find(({ id }) => id === lineupIds.pending);
      const [card] = lineup?.cards ?? [];
      if (card) card.member.worker = { antigravity: ids.personal };
    });
    const pin = within(await screen.findByRole('region', { name: '陣容建議' }));
    expect(await pin.findByText(STARTS)).toBeVisible();
    expect(pin.getByText(UNATTENDED)).toBeVisible();
    await view.user.click(pin.getByRole('button', { name: '查看' }));
    await waitFor(() => expect(pin.getAllByRole('listitem')).toHaveLength(3));
    // Beside the 套用 that is always in sight, not down in the card that scrolls.
    expect(pin.getAllByText(STARTS)).toHaveLength(1);
    view.unmount();

    const again = renderWithProviders(<Proposal isReadOnly />, {
      connection: view.connection,
      path: '/team',
      route: '/team',
    });
    dispose = again.unmount;
    const read = within(await screen.findByRole('region', { name: '陣容建議' }));
    expect(read.getAllByRole('listitem')).toHaveLength(3);
    expect(read.queryByText(STARTS)).toBeNull();
  });
});
