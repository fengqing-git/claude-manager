// The mock's disks (docs/crew.md〈磁碟空間〉): this computer's volumes, the project's first, and
// those the status command reports of its machines, one of each nearly full.
import type { CrewDisk, CrewMachines } from '../../types';

const GB = 1_000_000_000;

const HERE: CrewDisk[] = [
  {
    name: 'Macintosh HD',
    path: '/System/Volumes/Data',
    freeBytes: 412 * GB,
    totalBytes: 994 * GB,
    hasProject: true,
  },
  {
    name: 'T7',
    path: '/Volumes/T7',
    freeBytes: 12_400_000_000,
    totalBytes: 1000 * GB,
    isLow: true,
  },
  {
    name: 'builds',
    path: '/Volumes/builds',
    freeBytes: 2140 * GB,
    totalBytes: 8000 * GB,
    isNetwork: true,
  },
];

const OF_MACHINES: Record<string, CrewDisk[]> = {
  'linux-box': [{ name: '/', freeBytes: 182 * GB, totalBytes: 512 * GB }],
  'mac-mini': [
    { name: 'Macintosh HD', freeBytes: 8_100_000_000, totalBytes: 256 * GB, isLow: true },
  ],
};

export function withDisks(view: CrewMachines): CrewMachines {
  return {
    ...view,
    disks: HERE.map((disk) => ({ ...disk })),
    machines: view.machines.map((machine) => {
      const disks = OF_MACHINES[machine.name];
      return disks ? { ...machine, disks: disks.map((disk) => ({ ...disk })) } : machine;
    }),
  };
}
