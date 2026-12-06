import { screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { latestMockCrew } from '@/ipc/mock/crew';
import type { CrewMachines } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { crewMock, resetCrew, useSampleProject } from '../lineup/testKit';
import { Disks } from './Disks';
import { MachinesEntry } from './MachinesEntry';

function Live() {
  const project = useSampleProject();
  return project ? <MachinesEntry project={project} /> : null;
}

afterEach(() => resetCrew());

describe('磁碟空間', () => {
  it('lists this computer’s disks, the project’s first, then each machine’s', async () => {
    const { connection } = crewMock();
    latestMockCrew()?.showOps();
    const view = renderWithProviders(<Live />, { connection, path: '/team', route: '/team' });
    await view.user.click(await screen.findByRole('button', { name: /^機器與作業/ }));
    const sheet = await screen.findByRole('dialog', { name: '機器與作業' });
    const disks = await within(sheet).findByRole('region', { name: '磁碟空間' });
    expect(disks).toHaveTextContent('2 個快滿了');

    const here = within(disks).getByRole('list', { name: '這台電腦' });
    const rows = within(here).getAllByRole('listitem');
    expect(rows.map((row) => row.querySelector('.visually-hidden')?.textContent)).toEqual([
      'Macintosh HD：可用 412 GB，共 994 GB，專案',
      'T7：可用 12.4 GB，共 1 TB，快滿了',
      'builds：可用 2.1 TB，共 8 TB，網路',
    ]);
    expect(rows[1]).toHaveAttribute('data-low');
    expect(rows[0]).not.toHaveAttribute('data-low');

    const mini = within(disks).getByRole('list', { name: 'mac-mini' });
    expect(mini).toHaveTextContent('可用 8.1 GB');
    expect(within(mini).getByRole('listitem')).toHaveAttribute('data-low');
    view.unmount();
  });

  it('shows a disk whose size is not known by what is free alone', async () => {
    const data: CrewMachines = {
      project: 'p',
      buildSlots: { slots: 2, running: [], queued: [] },
      machines: [
        {
          name: 'win',
          running: [],
          queued: [],
          disks: [{ name: 'C:', freeBytes: 9_000_000_000, isLow: true }],
        },
      ],
      hasCommand: true,
    };
    const view = renderWithProviders(<Disks data={data} />);
    const row = within(await screen.findByRole('list', { name: 'win' })).getByRole('listitem');
    expect(row).toHaveTextContent('可用 9 GB');
    expect(row).not.toHaveTextContent('共');
    expect(row.querySelector('[data-unknown]')).not.toBeNull();
    expect(screen.queryByRole('list', { name: '這台電腦' })).toBeNull();
    view.unmount();
  });

  it('shows nothing when no disk is known', async () => {
    const data: CrewMachines = {
      project: 'p',
      buildSlots: { slots: 2, running: [], queued: [] },
      machines: [],
      hasCommand: false,
    };
    const view = renderWithProviders(
      <>
        <p>ready</p>
        <Disks data={data} />
      </>,
    );
    await screen.findByText('ready');
    expect(screen.queryByRole('region', { name: '磁碟空間' })).toBeNull();
    view.unmount();
  });
});
