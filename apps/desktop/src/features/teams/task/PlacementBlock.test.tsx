import { screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { sampleRoleJobs, sampleTeams, teamIds } from '@/ipc/mock/teams/samples';
import type { Team, TeamJob } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { teamsMock } from '../teamsTestKit';
import { PlacementBlock } from './PlacementBlock';

let dispose: (() => void) | null = null;
afterEach(() => {
  dispose?.();
  dispose = null;
});

const NOW = Date.now();
const team = sampleTeams(NOW).find((one) => one.id === teamIds.app) as Team;
const template = sampleRoleJobs(NOW).find((one) => one.id === 'tts02') as TeamJob;

function render(job: TeamJob) {
  const { connection } = teamsMock();
  dispose = connection.dispose;
  return renderWithProviders(<PlacementBlock job={job} team={team} />, {
    path: '/team',
    route: '/team',
    connection,
  });
}

const held = (jobs: string[]): TeamJob => ({
  ...template,
  id: 'tlock1',
  dependsOn: undefined,
  waiting: { reason: 'area_locked', jobs },
  place: {
    ...template.place,
    team: team.id,
    placement: { step: 'role', role: 'testing', at: new Date(NOW).toISOString() },
  },
});

describe('a task held by an area lock', () => {
  it('names the task it waits for as a link that opens it', async () => {
    const { user, router } = render(held(['tgone', 'tcd01', 'tcd03']));
    const link = await screen.findByRole('button', { name: '打開任務「依角色派工與換人續接」' });
    expect(screen.getByRole('status')).toHaveTextContent(
      '等「依角色派工與換人續接」等 3 個任務合併：改到同樣的資料夾',
    );
    expect(link).toHaveTextContent(/^依角色派工與換人續接$/);
    link.focus();
    await user.keyboard('{Enter}');
    await waitFor(() => expect(router.state.location.search).toMatchObject({ job: 'tcd01' }));
  });

  it('says another task holds it when none can be named, with nothing to open', async () => {
    render(held(['tgone']));
    await waitFor(() =>
      expect(screen.getByRole('status')).toHaveTextContent('等另一個任務合併：改到同樣的資料夾'),
    );
    expect(screen.queryByRole('button', { name: /^打開任務/ })).toBeNull();
  });
});
