import type { FeedbackItem, FeedbackKind, InstanceId } from '@/ipc/types';

/** How the attachments list is grouped, in the order it shows them. */
export type AttachmentGroupId = 'diagnostics' | 'logs' | 'account' | 'crashes' | 'dumps';

export interface AttachmentGroup {
  /** Unique: account groups add the account's id. */
  key: string;
  id: AttachmentGroupId;
  instance?: InstanceId;
  items: FeedbackItem[];
}

function groupOf(item: FeedbackItem): AttachmentGroupId {
  switch (item.kind) {
    case 'summary':
    case 'system':
    case 'systemFiles':
    case 'doctor':
      return 'diagnostics';
    case 'daemonLog':
    case 'appLog':
      return 'logs';
    case 'linuxConsole':
    case 'linuxHelper':
    case 'browserLog':
      return 'account';
    case 'crashReport':
      return 'crashes';
    case 'crashDump':
      return 'dumps';
  }
}

const ORDER: readonly AttachmentGroupId[] = ['diagnostics', 'logs', 'account', 'crashes', 'dumps'];

/** Items by group; each account's files get a group of their own. */
export function groupItems(items: readonly FeedbackItem[]): AttachmentGroup[] {
  const groups = new Map<string, AttachmentGroup>();
  for (const item of items) {
    const id = groupOf(item);
    const instance = id === 'account' ? item.instance : undefined;
    const key = instance ? `account:${instance}` : id;
    const group = groups.get(key) ?? { key, id, instance, items: [] };
    group.items.push(item);
    groups.set(key, group);
  }
  return [...groups.values()].sort(
    (left, right) => ORDER.indexOf(left.id) - ORDER.indexOf(right.id),
  );
}

/**
 * What a report attaches before the person changes anything: for a bug everything but raw
 * crash dumps (only the chosen account's own logs when one is chosen); for a suggestion nothing.
 */
export function defaultSelection(
  items: readonly FeedbackItem[],
  kind: FeedbackKind,
  instance: InstanceId | null,
): Set<string> {
  if (kind === 'suggestion') return new Set();
  return new Set(
    items
      .filter((item) => item.kind !== 'crashDump')
      .filter((item) => !instance || !item.instance || item.instance === instance)
      .map((item) => item.name),
  );
}

/** Bytes of the chosen files, before compression. */
export function selectedBytes(
  items: readonly FeedbackItem[],
  selection: ReadonlySet<string>,
): number {
  return items.reduce((sum, item) => sum + (selection.has(item.name) ? item.size : 0), 0);
}

/** The names to send: raw dumps only with consent, in the draft's order. */
export function chosenNames(
  items: readonly FeedbackItem[],
  selection: ReadonlySet<string>,
  includeDumps: boolean,
): string[] {
  return items
    .filter((item) => selection.has(item.name))
    .filter((item) => includeDumps || item.kind !== 'crashDump')
    .map((item) => item.name);
}

/** An older copy a log rotated out: `console.1.log`, `gui_<time>.log`. */
export function isOlderCopy(item: FeedbackItem): boolean {
  const file = item.name.slice(item.name.lastIndexOf('/') + 1);
  return /\.1\.log$/.test(file) || /^gui_.+\.log$/.test(file);
}
