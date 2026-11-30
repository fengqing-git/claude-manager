// The 協作 page's address (v3「泳道」):
// `/team?team=<id>&tab=chat|lineup|tasks&view=board|map&file=dispatch|rules|checks|memory|folders&goal=&job=&who=&role=&terminal=`.
// Three modes; the team file, a member's live view (`who`), a task (`job`) and a goal's 監工
// terminal (`terminal`) open as sheets over whichever mode shows. Every address from before v3 still lands where it meant.
import { isUuid } from '@/lib/validation';
import { parseWorkerKey, type WorkerKey } from './model/workers';

export const TEAMS_TABS = ['chat', 'lineup', 'tasks'] as const;
export type TeamsTab = (typeof TEAMS_TABS)[number];

/** How 任務 shows the tasks. */
export const TASK_VIEWS = ['board', 'map'] as const;
export type TaskView = (typeof TASK_VIEWS)[number];

/** The sections of the 團隊檔案 sheet. */
export const TEAM_FILE_SECTIONS = ['dispatch', 'rules', 'checks', 'memory', 'folders'] as const;
export type TeamFileSection = (typeof TEAM_FILE_SECTIONS)[number];

/** Tab names from before v3, which callers and saved links still use. */
type OldTab = 'board' | 'map' | 'members' | 'settings' | 'collaborators';

export interface TeamsSearch {
  team?: string;
  tab: TeamsTab;
  /** 任務's view; the board when left out. */
  view?: TaskView;
  /** The 團隊檔案 sheet, open at this section. */
  file?: TeamFileSection;
  goal?: string;
  /** A task, in its sheet over the mode. */
  job?: string;
  /** The board shows only this goal's tasks. */
  only?: string;
  /** A member's live view, in its sheet over the mode. */
  who?: WorkerKey;
  /** The goal whose 監工 terminal shows, in its sheet over the mode. */
  terminal?: string;
  /** 陣容's role to show, and the old settings' section. */
  section?: string;
  role?: string;
  /** The old page's filter: the conversation that handed tasks out, as a goal's session. */
  conversation?: string;
}

/** What may be given: the old tab names too, which callers from before v3 still use. */
export type TeamsSearchInput = Partial<Omit<TeamsSearch, 'tab' | 'who'>> & {
  tab?: TeamsTab | OldTab;
  who?: string;
};

const ID = /^[a-z0-9]{1,16}$/;
const NAME = /^[A-Za-z0-9_-]{1,64}$/;

const idOf = (value: unknown) => (typeof value === 'string' && ID.test(value) ? value : undefined);

const nameOf = (value: unknown) =>
  typeof value === 'string' && NAME.test(value) ? value : undefined;

function oneOf<T extends string>(list: readonly T[], value: unknown): T | undefined {
  return (list as readonly unknown[]).includes(value) ? (value as T) : undefined;
}

/** The old settings' sections that live in the team file now. */
const FILE_OF_SECTION: Readonly<Record<string, TeamFileSection>> = {
  rules: 'rules',
  memory: 'memory',
  projects: 'folders',
};

/** Where an address's tab lands, and the task view or team file it opens with it. */
function placeOf(
  tab: unknown,
  section: string | undefined,
  hasJob: boolean,
  hasWho: boolean,
): { tab: TeamsTab; view?: TaskView; file?: TeamFileSection } {
  switch (tab) {
    case 'chat':
    case 'lineup':
    case 'tasks':
      return { tab };
    case 'board':
    case 'map':
      return { tab: 'tasks', view: tab };
    case 'settings': {
      const file = section ? FILE_OF_SECTION[section] : undefined;
      return file ? { tab: 'lineup', file } : { tab: 'lineup' };
    }
    case 'members':
      return { tab: hasWho ? 'chat' : 'lineup' };
    case 'collaborators':
      return { tab: 'lineup' };
    default:
      // The old page opened a task over its board.
      return { tab: hasJob ? 'tasks' : 'chat' };
  }
}

export function parseTeamsSearch(search: Record<string, unknown>): TeamsSearch {
  const job = idOf(search.job);
  const who = parseWorkerKey(search.who) ?? undefined;
  const section = nameOf(search.section);
  const place = placeOf(search.tab, section, job !== undefined, who !== undefined);
  const view = oneOf(TASK_VIEWS, search.view) ?? place.view;
  const file = oneOf(TEAM_FILE_SECTIONS, search.file) ?? place.file;
  return {
    tab: place.tab,
    ...(view && place.tab === 'tasks' ? { view } : {}),
    ...(file ? { file } : {}),
    ...(idOf(search.team) ? { team: idOf(search.team) } : {}),
    ...(idOf(search.goal) ? { goal: idOf(search.goal) } : {}),
    ...(job ? { job } : {}),
    ...(idOf(search.only) ? { only: idOf(search.only) } : {}),
    ...(who ? { who } : {}),
    ...(idOf(search.terminal) ? { terminal: idOf(search.terminal) } : {}),
    ...(section ? { section } : {}),
    ...(nameOf(search.role) ? { role: nameOf(search.role) } : {}),
    ...(isUuid(search.conversation) ? { conversation: search.conversation.toLowerCase() } : {}),
  };
}
