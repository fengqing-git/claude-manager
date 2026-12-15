import type { PluginUpdateFailure } from '@/ipc/types';

const KNOWN: readonly PluginUpdateFailure[] = [
  'download',
  'package',
  'needsNewerApp',
  'prepare',
  'start',
  'crashed',
  'blocked',
  'other',
];

/** Why an update failed; a reason a newer daemon added reads as `other`. */
export function failureOf(reason: string): PluginUpdateFailure {
  return KNOWN.find((known) => known === reason) ?? 'other';
}

/** Trying again cannot help while the version is blocked or needs a newer app. */
export function canTryAgain(reason: PluginUpdateFailure): boolean {
  return reason !== 'blocked' && reason !== 'needsNewerApp';
}
