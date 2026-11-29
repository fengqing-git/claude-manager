import { describe, expect, it } from 'vitest';
import type { FeedbackItem } from '@/ipc/types';
import {
  chosenNames,
  defaultSelection,
  groupItems,
  isOlderCopy,
  selectedBytes,
} from './attachments';

const WORK = 'a1b2c3d4-0000-4000-8000-000000000001';
const HOME = 'a1b2c3d4-0000-4000-8000-000000000002';

function item(name: string, kind: FeedbackItem['kind'], extra: Partial<FeedbackItem> = {}) {
  return { name, kind, size: 100, truncated: false, redactions: 0, ...extra } as FeedbackItem;
}

const items: FeedbackItem[] = [
  item('diagnostics.txt', 'summary'),
  item('system.json', 'system', { size: 300 }),
  item('logs/daemon/daemon.2026-11-16.log', 'daemonLog', { size: 5000 }),
  item('accounts/claude1/linux/console.log', 'linuxConsole', { instance: WORK }),
  item('accounts/claude1/linux/console.1.log', 'linuxConsole', { instance: WORK }),
  item('accounts/claude2/browser/stderr.log', 'browserLog', { instance: HOME }),
  item('crash/reports/cm-daemon-1.ips', 'crashReport'),
  item('crash/dumps/claude1-x.dmp', 'crashDump', { instance: WORK, size: 9000 }),
  item('logs/app/gui_2026-11-15.log', 'appLog'),
];

describe('attachments', () => {
  it('group by what they are, each account apart, in a fixed order', () => {
    const groups = groupItems(items);
    expect(groups.map((group) => group.key)).toEqual([
      'diagnostics',
      'logs',
      `account:${WORK}`,
      `account:${HOME}`,
      'crashes',
      'dumps',
    ]);
    expect(groups[1]?.items.map((entry) => entry.kind)).toEqual(['daemonLog', 'appLog']);
  });

  it('attach everything but raw dumps to a bug, and nothing to a suggestion', () => {
    const bug = defaultSelection(items, 'bug', null);
    expect(bug.has('crash/dumps/claude1-x.dmp')).toBe(false);
    expect(bug.size).toBe(items.length - 1);
    expect(defaultSelection(items, 'suggestion', null).size).toBe(0);
  });

  it('keep other accounts’ logs out when the report names one account', () => {
    const bug = defaultSelection(items, 'bug', WORK);
    expect(bug.has('accounts/claude1/linux/console.log')).toBe(true);
    expect(bug.has('accounts/claude2/browser/stderr.log')).toBe(false);
    expect(bug.has('logs/daemon/daemon.2026-11-16.log')).toBe(true);
  });

  it('send raw dumps only with consent, and count the chosen bytes', () => {
    const all = new Set(items.map((entry) => entry.name));
    expect(chosenNames(items, all, false)).not.toContain('crash/dumps/claude1-x.dmp');
    expect(chosenNames(items, all, true)).toContain('crash/dumps/claude1-x.dmp');
    expect(selectedBytes(items, new Set(['system.json', 'diagnostics.txt']))).toBe(400);
  });

  it('keep this Mac’s open files with the diagnostics', () => {
    const groups = groupItems([
      item('logs/daemon/daemon.2026-11-16.log', 'daemonLog'),
      item('system-files.json', 'systemFiles'),
      item('system.json', 'system'),
    ]);
    expect(groups.map((group) => group.key)).toEqual(['diagnostics', 'logs']);
    expect(groups[0]?.items.map((entry) => entry.name)).toEqual([
      'system-files.json',
      'system.json',
    ]);
  });

  it('tell rotated copies apart', () => {
    expect(isOlderCopy(items[4] as FeedbackItem)).toBe(true);
    expect(isOlderCopy(items[8] as FeedbackItem)).toBe(true);
    expect(isOlderCopy(items[3] as FeedbackItem)).toBe(false);
  });
});
