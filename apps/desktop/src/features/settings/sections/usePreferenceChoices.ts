import { startTransition, useOptimistic } from 'react';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useUpdatePreferences } from '@/ipc/mutations';
import { usePreferences } from '@/ipc/queries';
import type { Preferences, PreferencesPatch } from '@/ipc/types';

function isGroup(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function merged(
  base: Record<string, unknown>,
  patch: Record<string, unknown>,
): Record<string, unknown> {
  const next = { ...base };
  for (const [key, value] of Object.entries(patch)) {
    if (value === undefined || value === null) continue;
    const current = next[key];
    next[key] = isGroup(value) && isGroup(current) ? merged(current, value) : value;
  }
  return next;
}

/** The preferences with a change laid over them, as the background service will store it. */
export function withChange(preferences: Preferences, patch: PreferencesPatch): Preferences {
  return merged(
    preferences as unknown as Record<string, unknown>,
    patch as Record<string, unknown>,
  ) as unknown as Preferences;
}

/**
 * Preferences as the person just chose them: a choice shows at once while it is saved in the
 * background. Once saving ends, what shows is what was kept; a refused change goes back and
 * says why. Several changes in a row each lay over the last.
 */
export function usePreferenceChoices() {
  const showError = useErrorToast();
  const { data: saved } = usePreferences();
  const update = useUpdatePreferences();
  const [preferences, choose] = useOptimistic(
    saved,
    (current: Preferences | undefined, patch: PreferencesPatch) =>
      current && withChange(current, patch),
  );
  const change = (patch: PreferencesPatch) =>
    startTransition(async () => {
      choose(patch);
      try {
        await update.mutateAsync(patch);
      } catch (error) {
        showError(error);
      }
    });
  return { preferences, change };
}
