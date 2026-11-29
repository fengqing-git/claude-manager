import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { TeamsPage } from '../TeamsPage';
import { teamsMock } from '../teamsTestKit';

let dispose: (() => void) | null = null;
afterEach(() => {
  dispose?.();
  dispose = null;
});

function open(path = '/team') {
  const { connection, teams } = teamsMock();
  dispose = connection.dispose;
  const rendered = renderWithProviders(<TeamsPage />, { path, route: '/team', connection });
  return { ...rendered, connection, teams };
}

const scene = () => screen.findByRole('complementary', { name: '現場' });

async function roleRow(name: string) {
  return within(await scene()).findByRole('listitem', { name });
}

/** The member chips of a role's row, by their names, in order. */
function chips(row: HTMLElement): string[] {
  const faces = within(row).getAllByRole('list')[0] as HTMLElement;
  return within(faces)
    .getAllByRole('button')
    .map((chip) => chip.getAttribute('aria-label') ?? '');
}

describe('現場 beside the conversation', () => {
  it('lists accounts and agents in 現場, those at work first', async () => {
    open();
    const coding = await roleRow('程式設計');
    await waitFor(() => expect(chips(coding)[0]).toBe('Research，工作中'));
    const names = chips(coding);
    expect(names).toHaveLength(4);
    expect(names[1]).toMatch(/^Work，休息中，.+ 恢復$/);
    expect(names[2]).toMatch(/^Client A，休息中，.+ 恢復$/);
    // An agent on this computer stands as an account does.
    expect(names[3]).toBe('Claude Code（本機），閒置');
    expect(within(coding).getByText('1 進行中 · 1 排隊')).toBeInTheDocument();
    const lead = await roleRow('監工');
    expect(within(lead).getByText('主持 2 個目標')).toBeInTheDocument();
    expect(chips(lead)).toEqual(['Personal，工作中', 'Research，閒置']);
  });

  it('shows each running task with its member and minutes, and the hand-overs under way', async () => {
    open();
    const coding = await roleRow('程式設計');
    const task = await within(coding).findByRole('button', {
      name: /^依角色派工與換人續接，Research，\d+ 分$/,
    });
    expect(task).toHaveTextContent(/^Research · 依角色派工與換人續接\d+ 分$/);
    expect(within(coding).getByText('Client A 休息中，Research 接手')).toBeInTheDocument();
  });

  it('grows as the team’s work comes, and shows what a member wrote as written', async () => {
    const { teams } = open();
    const testing = await roleRow('測試');
    expect(await within(testing).findByText('1 進行中 · 1 排隊')).toBeInTheDocument();
    act(() =>
      teams.changeJob('tts02', {
        state: 'working',
        agent: 'a4gs',
        helperName: 'Goose',
        runStartedAt: new Date().toISOString(),
        waiting: undefined,
      }),
    );
    expect(await within(testing).findByText('2 進行中')).toBeInTheDocument();
    expect(within(testing).getByText('Goose · 換人與續接的整合測試')).toBeInTheDocument();
    act(() =>
      teams.changeJob('tts01', { title: '</b><img src=x onerror=alert(1)> & <0>done</0>' }),
    );
    expect(
      await within(testing).findByText('Goose · </b><img src=x onerror=alert(1)> & <0>done</0>'),
    ).toBeInTheDocument();
    expect(testing.querySelector('img[src="x"]')).toBeNull();
  });

  it('says a member is paused', async () => {
    const { connection } = open();
    const research = await roleRow('調研');
    await act(async () => {
      await connection.client.call('teams.holdWorker', { worker: { agent: 'a1cx' }, isHeld: true });
    });
    const chip = await within(research).findByRole('button', { name: 'Codex，已暫停' });
    expect(chip).toHaveTextContent('Codex·已暫停');
  });

  it('opens a member’s live view from its chip', async () => {
    const { user, router } = open();
    const lead = await roleRow('監工');
    await user.click(await within(lead).findByRole('button', { name: 'Personal，工作中' }));
    await waitFor(() =>
      expect(router.state.location.search).toMatchObject({ who: `account:${ids.personal}` }),
    );
  });

  it('leads a role with no one in it to 陣容 to add members', async () => {
    const { user, router } = open();
    const product = await roleRow('產品規劃');
    expect(within(product).getByText('還沒有成員')).toBeInTheDocument();
    await user.click(within(product).getByRole('button', { name: '為產品規劃加入成員' }));
    await waitFor(() =>
      expect(router.state.location.search).toMatchObject({ tab: 'lineup', role: 'product' }),
    );
  });

  it('opens 陣容 to adjust the lineup', async () => {
    const { user, router } = open();
    await user.click(within(await scene()).getByRole('button', { name: '調整陣容' }));
    await waitFor(() => expect(router.state.location.search).toMatchObject({ tab: 'lineup' }));
  });
});
