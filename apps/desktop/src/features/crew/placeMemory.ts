import { CREW_TABS, type CrewTab } from './crewSearch';

const KEY = 'cm:crew-place';
const MAX_PROJECTS = 50;

/** Where the person left a project: its mode, the goal 對話 showed, whose tasks the rail showed. */
export interface CrewPlace {
  tab?: CrewTab;
  goal?: string;
  /** The rail showed every goal's tasks, not only the open goal's. */
  scope?: 'all';
}

const GOAL = /^[a-z0-9]{1,16}$/;

function read(): Record<string, CrewPlace> {
  let parsed: unknown;
  try {
    parsed = JSON.parse(localStorage.getItem(KEY) ?? '{}');
  } catch {
    return {};
  }
  if (typeof parsed !== 'object' || parsed === null) return {};
  const places: Record<string, CrewPlace> = {};
  for (const [project, value] of Object.entries(parsed)) {
    if (typeof value !== 'object' || value === null) continue;
    const { tab, goal, scope } = value as Record<string, unknown>;
    places[project] = {
      ...((CREW_TABS as readonly unknown[]).includes(tab) ? { tab: tab as CrewTab } : {}),
      ...(typeof goal === 'string' && GOAL.test(goal) ? { goal } : {}),
      ...(scope === 'all' ? { scope } : {}),
    };
  }
  return places;
}

/** Each project's place, kept across launches in this window's storage. */
export function placeOf(project: string): CrewPlace | undefined {
  return read()[project];
}

/** The project looked at last. */
export function lastProject(): string | undefined {
  return Object.keys(read()).at(-1);
}

/** Keeps where the person is in `project`, which becomes the one looked at last. */
export function rememberPlace(project: string, patch: CrewPlace): void {
  const { [project]: known, ...others } = read();
  const entries = [...Object.entries(others), [project, { ...known, ...patch }] as const];
  try {
    localStorage.setItem(KEY, JSON.stringify(Object.fromEntries(entries.slice(-MAX_PROJECTS))));
  } catch {
    // A full or blocked storage only costs the remembered place.
  }
}
