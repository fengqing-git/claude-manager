// Which folder was picked while the settings said what an account's Antigravity starts there: only
// that press is the person's word for it, so nothing else may be sent as one.
import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { latestMockCrew } from '@/ipc/mock/crew';
import { crewIds } from '@/ipc/mock/crew/samples';
import { HOME } from '@/ipc/mock/fixtures';
import type { CrewProject } from '@/ipc/types';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { crewMock, resetCrew, useSampleProject } from '../lineup/testKit';
import { ProjectSheet } from './ProjectSheet';

const SITE = `${HOME}/Developer/company-site`;
const STARTS = /MCP 工具就會直接啟動/;

function Settings() {
  const project = useSampleProject();
  return project ? <ProjectSheet project={project} isOpen onOpenChange={() => {}} /> : null;
}

const app = () => latestMockCrew()?.project(crewIds.app) as CrewProject;
const toAntigravity = (project: CrewProject) => {
  const [card] = project.members;
  if (card) card.worker = { antigravity: ids.personal };
};

/** As a phone changes the project meanwhile. */
function elsewhere(change: (project: CrewProject) => void) {
  act(() => {
    change(app());
    latestMockCrew()?.changedProject(app());
  });
}

async function open(before: (project: CrewProject) => void = () => {}) {
  const { connection, call } = crewMock();
  before(app());
  const view = renderWithProviders(<Settings />, { connection, path: '/team', route: '/team' });
  const part = within(await screen.findByRole('region', { name: '資料夾' }));
  let choose: (path: string | null) => void = () => {};
  vi.spyOn(connection.host, 'pickFolder').mockImplementation(
    () => new Promise((resolve) => (choose = resolve)),
  );
  const press = async (name: string) => view.user.click(part.getByRole('button', { name }));
  const sent = () =>
    call.mock.calls
      .filter(([method]) => method === 'crew.updateProject')
      .map(([, params]) => params);
  return { ...view, part, press, sent, choose: async (path: string) => act(() => choose(path)) };
}

afterEach(() => {
  for (const toast of [...toastQueue.visibleToasts]) toastQueue.replace(toast.key);
  resetCrew();
  vi.restoreAllMocks();
});

describe('a folder more for a project an account’s Antigravity works for', () => {
  it('goes with the word that it was picked by what the settings said', async () => {
    const view = await open(toAntigravity);
    const [first] = app().folders;
    expect(await view.part.findByText(STARTS)).toBeVisible();
    await view.press('加入資料夾…');
    await view.choose(SITE);
    const both = [first, SITE];
    await waitFor(() =>
      expect(view.sent()).toEqual([{ project: crewIds.app, folders: both, toldOf: [SITE] }]),
    );

    // Another order, taken out and put back: none of these is about what starts there.
    await view.press('把「company-site」設為主要');
    await waitFor(() => expect(view.sent()).toHaveLength(2));
    await view.press('移出「company-site」');
    await view.user.click(await screen.findByRole('button', { name: '復原' }));
    await waitFor(() => expect(view.sent()).toHaveLength(4));
    for (const params of view.sent().slice(1)) expect(params).not.toHaveProperty('toldOf');
    expect(app().folders).toContain(SITE);
  });

  it('goes to the folders the project has once it is picked', async () => {
    const view = await open((project) => {
      toAntigravity(project);
      project.folders.push(`${HOME}/Developer/gone`);
    });
    const [first] = app().folders;
    await view.press('加入資料夾…');
    elsewhere((project) => {
      project.folders = project.folders.slice(0, 1);
    });
    await view.choose(SITE);
    const now = { project: crewIds.app, folders: [first, SITE], toldOf: [SITE] };
    await waitFor(() => expect(view.sent()).toEqual([now]));
  });

  it('is no word where Antigravity came while they picked', async () => {
    const view = await open();
    expect(view.part.queryByText(STARTS)).toBeNull();
    await view.press('加入資料夾…');
    elsewhere(toAntigravity);
    expect(await view.part.findByText(STARTS)).toBeVisible();
    await view.choose(SITE);
    await waitFor(() => expect(view.sent()).toHaveLength(1));
    expect(view.sent()[0]).not.toHaveProperty('toldOf');
  });
});
