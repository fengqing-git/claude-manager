import { expect, it } from 'vitest';
import type { TabActivity } from '@/features/claudeChat/tabActivity';
import { foldedRows } from './foldedRows';
import { conversation, shell, tabOf, terminalTab } from './projectBulk/bulkTestKit';

const runs = new Map<string, { activity: TabActivity | null }>([
  ['phone', { activity: 'waiting' }],
  ['taken', { activity: 'working' }],
  ['ended', { activity: null }],
]);

it('counts what is open among them, a phone’s conversation without a tab too', () => {
  const nodes = [
    conversation('phone'),
    // Open in a tab here: the tab tells what it does.
    conversation('taken', { tab: tabOf('t1') }),
    // The tab ended, and the background service runs it again.
    conversation('ended', { tab: tabOf('t2', 'exited') }),
    conversation('asleep'),
    shell('sh'),
  ];
  expect(foldedRows(nodes, runs)).toEqual({
    count: 4,
    tabs: ['t1', 't2', 'sh'],
    runs: ['waiting', null],
  });
});

it('counts one that goes on in a terminal once, by whichever of its tabs is left', () => {
  const nodes = [
    conversation('both', { tab: tabOf('chat'), terminal: terminalTab('beside', 'both') }),
    conversation('left', { terminal: terminalTab('alone', 'left') }),
    conversation('phone', { terminal: terminalTab('here', 'phone') }),
  ];
  expect(foldedRows(nodes, runs)).toEqual({
    count: 3,
    tabs: ['chat', 'beside', 'alone', 'here'],
    runs: ['waiting'],
  });
});
