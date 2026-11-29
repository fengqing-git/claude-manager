import type { InstanceView } from '@/ipc/types';

/**
 * The account a tool call names, read the way the daemon reads it: id, slot, `claudeN`, then
 * name regardless of case. Undefined when no account answers to it.
 */
export function findAccount(
  views: readonly InstanceView[],
  reference: string,
): InstanceView | undefined {
  const text = reference.trim();
  if (!text) return undefined;
  const byId = views.find((view) => view.instance.id === text);
  if (byId) return byId;
  const slot = /^[0-9]+$/.test(text) ? text : /^claude([0-9]+)$/i.exec(text)?.[1];
  if (slot !== undefined) return views.find((view) => view.instance.slot === Number(slot));
  const lower = text.toLocaleLowerCase();
  return views.find((view) => view.instance.name.toLocaleLowerCase() === lower);
}
