// What these tests share: a quiet mock with the sample projects.
import { screen } from '@testing-library/react';
import { vi } from 'vitest';
import { useCrewProjects } from '@/ipc/crewQueries';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { crewIds } from '@/ipc/mock/crew/samples';
import type { CrewMember, CrewProject } from '@/ipc/types';
import { resetLineupDrafts } from '../lineupCard/store';
import { resetOverlays } from './edits/overlays';
import { commitRemovals } from './edits/removals';

export function crewMock() {
  const connection: MockConnection = createMockConnection({ live: false, latency: 0 });
  return { connection, call: vi.spyOn(connection.client, 'call') };
}

/** The project as the cache has it, as the page hands it on. */
export function useSampleProject(id: string = crewIds.app): CrewProject | undefined {
  const { data } = useCrewProjects();
  return data?.find((each) => each.id === id);
}

export function resetCrew(): void {
  commitRemovals();
  resetOverlays();
  resetLineupDrafts();
}

/** A card's whole-card button, by the name it starts with. */
export const findCard = (name: string) =>
  screen.findByRole('button', { name: new RegExp(`^${name}，(駕駛員，)?由`) });

const cardLabels = () =>
  [...document.querySelectorAll('[data-card]')].map(
    (card) => card.querySelector('button')?.getAttribute('aria-label') ?? '',
  );

/** The cards' names in order, whether or not an editor lies over them. */
export const cardNames = () => cardLabels().map((label) => label.split('，')[0] ?? '');

export const cardLabel = (name: string) =>
  cardLabels().find((label) => label.startsWith(`${name}，`)) ?? '';

export async function memberOf(
  connection: MockConnection,
  id: string,
  project: string = crewIds.app,
): Promise<CrewMember | undefined> {
  const projects = await connection.client.call('crew.projects', null);
  return projects.find((each) => each.id === project)?.members.find((each) => each.id === id);
}
