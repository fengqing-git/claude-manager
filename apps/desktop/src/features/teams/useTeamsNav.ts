import { type AnyRouter, useNavigate, useRouter } from '@tanstack/react-router';
import { useCallback } from 'react';
import { parseTeamsSearch, type TeamsSearchInput } from './teamsSearch';

/** The sheets that open over a mode, by their address key. */
const SHEETS = ['who', 'job', 'file', 'terminal'] as const;

/** History entries a sheet opened with a step of its own, which closing it steps back over. */
const sheetEntries = new Set<string>();

function entryOf(router: AnyRouter): string | undefined {
  const state = router.state.location.state as { key?: string; __TSR_key?: string };
  return state.__TSR_key ?? state.key;
}

/**
 * The address after `patch`: what is given replaces what was there, and the mode, task view and
 * team file that showed stay as they showed, written plainly, so an address from before v3
 * (no tab, or `tab=members`) never moves the page to another mode when a sheet opens or closes.
 */
export function nextTeamsSearch(
  previous: Record<string, unknown>,
  patch: TeamsSearchInput,
): Record<string, unknown> {
  const shown = parseTeamsSearch(previous);
  const next: Record<string, unknown> = { ...previous, ...patch };
  if (!('tab' in patch)) next.tab = shown.tab;
  if (!('view' in patch) && shown.view) next.view = shown.view;
  if (!('file' in patch) && shown.file) next.file = shown.file;
  return next;
}

/**
 * Moves within the 協作 page: what is given replaces what the address had. Opening a sheet or a
 * task is a step back can undo; switching modes and picks within one replace where the page is.
 */
export function useTeamsNav() {
  const navigate = useNavigate();
  const router = useRouter();
  return useCallback(
    (patch: TeamsSearchInput, options: { push?: boolean } = {}) => {
      const isPush = options.push === true;
      const opensSheet = SHEETS.some((key) => patch[key] !== undefined);
      void navigate({
        to: '/team',
        search: (previous) => nextTeamsSearch(previous as Record<string, unknown>, patch),
        replace: !isPush,
      }).then(() => {
        const entry = entryOf(router);
        if (isPush && opensSheet && entry) sheetEntries.add(entry);
      });
    },
    [navigate, router],
  );
}

/**
 * Closes a sheet: back over the step that opened it, so no dead step is left behind, else (it
 * came with the address) the address without it. `then` moves on from where that lands, in place.
 */
export function useCloseSheet() {
  const router = useRouter();
  const go = useTeamsNav();
  return useCallback(
    (patch: TeamsSearchInput, then?: TeamsSearchInput) => {
      const entry = entryOf(router);
      if (entry && sheetEntries.has(entry)) {
        sheetEntries.delete(entry);
        if (then) {
          const off = router.subscribe('onResolved', () => {
            off();
            go(then);
          });
        }
        router.history.back();
        return;
      }
      go({ ...patch, ...then });
    },
    [router, go],
  );
}
