// The team file as the 協作 page holds it: open over the page, on the team as the cache has it.
import { screen } from '@testing-library/react';
import { vi } from 'vitest';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { teamIds } from '@/ipc/mock/teams/samples';
import { useTeam } from '@/ipc/teamsQueries';
import { renderWithProviders } from '@/test/renderWithProviders';
import type { TeamFileSection } from '../teamsSearch';
import { TeamFileSheet } from './TeamFileSheet';

function Live({
  team,
  section,
  onOpenChange,
}: {
  team: string;
  section?: TeamFileSection;
  onOpenChange: (open: boolean) => void;
}) {
  const { data } = useTeam(team);
  return data ? (
    <TeamFileSheet team={data} section={section} isOpen onOpenChange={onOpenChange} />
  ) : null;
}

export async function openTeamFile(
  options: {
    team?: string;
    section?: TeamFileSection;
    prepare?: (connection: MockConnection) => Promise<void>;
  } = {},
) {
  const connection = createMockConnection({ live: false, latency: 0 });
  await options.prepare?.(connection);
  const original = connection.client.call.bind(connection.client);
  const call = vi.spyOn(connection.client, 'call');
  /** What the sheet asked of the page: stays open in these tests, whatever it asks. */
  const closed = vi.fn();
  const view = renderWithProviders(
    <Live team={options.team ?? teamIds.app} section={options.section} onOpenChange={closed} />,
    { connection },
  );
  const sheet = await screen.findByRole('dialog', { name: '團隊檔案' });
  return { ...view, call, original, sheet, closed };
}
