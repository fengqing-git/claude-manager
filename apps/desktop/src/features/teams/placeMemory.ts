import { TASK_VIEWS, type TaskView, TEAMS_TABS, type TeamsTab } from './teamsSearch';

const KEY = 'cm:teams-place';
const MAX_TEAMS = 50;

/** Where the person left a team: its mode, the task view, and the goal 對話 showed. */
export interface TeamPlace {
  tab?: TeamsTab;
  view?: TaskView;
  goal?: string;
}

const GOAL = /^[a-z0-9]{1,16}$/;

/** What was kept, as far as it still reads as a place; anything else is dropped. */
function read(): Record<string, TeamPlace> {
  let parsed: unknown;
  try {
    parsed = JSON.parse(localStorage.getItem(KEY) ?? '{}');
  } catch {
    return {};
  }
  if (typeof parsed !== 'object' || parsed === null) return {};
  const places: Record<string, TeamPlace> = {};
  for (const [team, value] of Object.entries(parsed)) {
    if (typeof value !== 'object' || value === null) continue;
    const { tab, view, goal } = value as Record<string, unknown>;
    places[team] = {
      ...((TEAMS_TABS as readonly unknown[]).includes(tab) ? { tab: tab as TeamsTab } : {}),
      ...((TASK_VIEWS as readonly unknown[]).includes(view) ? { view: view as TaskView } : {}),
      ...(typeof goal === 'string' && GOAL.test(goal) ? { goal } : {}),
    };
  }
  return places;
}

/** Each team's place, kept across launches in this window's storage. */
export function placeOf(team: string): TeamPlace | undefined {
  return read()[team];
}

/** Keeps where the person is in `team`; the team looked at last comes last, the oldest go. */
export function rememberPlace(team: string, patch: TeamPlace): void {
  const places = read();
  const { [team]: known, ...others } = places;
  const next = { ...known, ...patch };
  if (
    known &&
    Object.entries(next).every(([key, value]) => known[key as keyof TeamPlace] === value)
  ) {
    return;
  }
  const entries = [...Object.entries(others), [team, next] as const].slice(-MAX_TEAMS);
  try {
    localStorage.setItem(KEY, JSON.stringify(Object.fromEntries(entries)));
  } catch {
    // A full or blocked storage only costs the remembered place.
  }
}
