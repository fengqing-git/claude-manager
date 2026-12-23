// More of the same, counted: 「讀取了 5 個檔案」, 「傳了 2 則訊息」, 「編輯了 3 個檔案」. What failed or
// was refused is neither named nor counted as done.
import type { TFunction } from 'i18next';
import { baseName } from '@/lib/paths';
import type { ToolItem } from '../chatModel';
import { boardCallOf } from '../crew/boardCall';
import { crewToolOf, leavesMessage, tasksOfCall } from '../crew/crewTools';
import { crewStepTitle, type TitleOfTask } from '../crew/crewWords';
import { pastTeamTitle, pastTeamTool } from '../crew/pastTeam';
import { isFailed, isRefused } from '../toolActivity';
import type { CallKind, LookKind } from './callKinds';
import type { Stretch } from './stretches';
import { unique } from './unique';

const MAX_PHRASES = 3;

export interface Phrase {
  text: string;
  /** The calls it speaks of. */
  count: number;
  /** The file it names: its letters stay as they are, wherever it stands. */
  name?: string;
}

/** 「讀取了 5 個檔案、搜尋了 2 次，以及其他 3 個動作」. */
export function phrased(phrases: readonly Phrase[], t: TFunction): string {
  const shown = phrases.slice(0, MAX_PHRASES).map(({ text }) => text);
  const rest = phrases.slice(MAX_PHRASES).reduce((sum, { count }) => sum + count, 0);
  const text = `${shown.join(t('chat.tools.join'))}${rest > 0 ? t('chat.tools.more', { count: rest }) : ''}`;
  const name = phrases[0]?.name;
  if (name && text.startsWith(name)) return text;
  return `${text.charAt(0).toUpperCase()}${text.slice(1)}`;
}

export type KindOf<F extends CallKind['family']> = Extract<CallKind, { family: F }>;

export function kindsOf<F extends CallKind['family']>(
  kinds: readonly CallKind[],
  family: F,
): KindOf<F>[] {
  return kinds.filter((kind): kind is KindOf<F> => kind.family === family);
}

interface Told<K extends CallKind> {
  kind: K;
  hasFailed: boolean;
}

/** The calls of a line that got through to somewhere, each with whether it failed there. */
function toldOf<F extends CallKind['family']>(
  { kinds, tools }: Pick<Stretch, 'kinds' | 'tools'>,
  family: F,
): Told<KindOf<F>>[] {
  return tools.flatMap((tool, at) => {
    const kind = kinds[at];
    if (kind?.family !== family || isRefused(tool)) return [];
    return [{ kind: kind as KindOf<F>, hasFailed: isFailed(tool) }];
  });
}

/** One file by its name, several by their number; what nothing came of only when all is that. */
function filePhrase(
  verb: 'read' | 'edit' | 'create',
  calls: readonly { files: readonly string[]; hasFailed: boolean }[],
  t: TFunction,
): Phrase {
  const count = calls.length;
  const done = unique(calls.flatMap(({ files, hasFailed }) => (hasFailed ? [] : files)));
  const files = done.length > 0 ? done : unique(calls.flatMap((call) => call.files));
  const [only] = files;
  if (files.length !== 1 || !only) {
    return { text: t(`chat.tools.${verb}`, { count: files.length || count }), count };
  }
  const name = baseName(only);
  const words = done.length > 0 ? (`${verb}Named` as const) : (`${verb}NamedFailed` as const);
  return { text: t(`chat.tools.${words}`, { name }), count, name };
}

type LookCalls = readonly Told<KindOf<'look'>>[];

function lookPhrase(look: LookKind, calls: LookCalls, t: TFunction): Phrase {
  const count = calls.length;
  switch (look) {
    case 'read': {
      const read = calls.map(({ kind, hasFailed }) => ({ files: kind.files, hasFailed }));
      return filePhrase('read', read, t);
    }
    case 'search':
      return { text: t('chat.tools.search', { count }), count };
    case 'web':
      return { text: t('chat.tools.web', { count }), count };
    case 'page':
      return { text: t('chat.runs.pages', { count }), count };
    case 'git':
      return { text: t('chat.runs.git', { count }), count };
    case 'other':
      return { text: t('chat.runs.looks', { count }), count };
  }
}

/** 讀取了 5 個檔案、搜尋了 2 次, in the order they first came. */
export function lookPhrases(line: Pick<Stretch, 'kinds' | 'tools'>, t: TFunction): Phrase[] {
  const groups = new Map<LookKind, Told<KindOf<'look'>>[]>();
  for (const told of toldOf(line, 'look')) {
    groups.set(told.kind.look, [...(groups.get(told.kind.look) ?? []), told]);
  }
  return [...groups].map(([look, calls]) => lookPhrase(look, calls, t));
}

/** 編輯了 2 個檔案、建立了 x.test.ts: a file made here and changed again was made. */
export function editPhrases(line: Pick<Stretch, 'kinds' | 'tools'>, t: TFunction): Phrase[] {
  const calls = toldOf(line, 'edit').map(({ kind, hasFailed }) => ({
    files: kind.paths,
    isNew: kind.isNew,
    hasFailed,
  }));
  const isAllFailed = calls.every(({ hasFailed }) => hasFailed);
  const counted = calls.filter(({ hasFailed }) => isAllFailed || !hasFailed);
  const made = new Set(counted.flatMap(({ files, isNew }) => (isNew ? files : [])));
  const isMade = ({ files }: { files: readonly string[] }) =>
    files.length > 0 && files.every((file) => made.has(file));
  const changed = counted.filter((call) => !isMade(call));
  const created = counted.filter(isMade);
  return [
    ...(changed.length > 0 ? [filePhrase('edit', changed, t)] : []),
    ...(created.length > 0 ? [filePhrase('create', created, t)] : []),
  ];
}

/** A crew call in plain words, one from before crews too. */
export function crewTitle(
  tool: ToolItem,
  isLive: boolean,
  t: TFunction,
  titleOf?: TitleOfTask,
): string {
  if (pastTeamTool(tool.tool) !== null) return pastTeamTitle(tool, t);
  return crewStepTitle(tool, isLive, t, titleOf);
}

type CrewSort = 'sent' | 'tasks' | 'look' | 'act';

/** Messages and looks at tasks are counted; whatever else it did is said as it stands. */
function crewSort(tool: ToolItem): CrewSort {
  switch (crewToolOf(tool.tool)) {
    case 'send':
      return tool.state === 'error' || leavesMessage(tool) ? 'act' : 'sent';
    case 'read':
    case 'tasks':
      return tool.state === 'error' ? 'act' : 'tasks';
    case 'members':
    case 'goals':
    case 'machines':
      return 'look';
    case 'board':
      return boardCallOf(tool).op === 'read' ? 'look' : 'act';
    default:
      return 'act';
  }
}

/** 傳了 2 則訊息、看了 3 個任務: what reached someone first, so it is never only 「其他」. */
export function crewPhrases(
  tools: readonly ToolItem[],
  t: TFunction,
  titleOf?: TitleOfTask,
): Phrase[] {
  const groups = new Map<string, { sort: CrewSort; title: string; tools: ToolItem[] }>();
  for (const tool of tools) {
    const sort = crewSort(tool);
    const title = crewTitle(tool, false, t, titleOf);
    const key = sort === 'sent' || sort === 'tasks' ? sort : title;
    const group = groups.get(key) ?? { sort, title, tools: [] };
    // One task read by name says more than that the list was looked at.
    if (tasksOfCall(tool).length > 0) group.title = title;
    group.tools.push(tool);
    groups.set(key, group);
  }
  const isLook = (sort: CrewSort) => sort === 'tasks' || sort === 'look';
  return [...groups.values()]
    .sort((one, other) => Number(isLook(one.sort)) - Number(isLook(other.sort)))
    .map(({ sort, title, tools: same }) => {
      const count = same.length;
      const tasks = unique(same.flatMap(tasksOfCall)).length;
      if (sort === 'sent' && count > 1) return { text: t('chat.runs.sent', { count }), count };
      if (sort === 'tasks' && tasks > 0) {
        return { text: tasks > 1 ? t('chat.runs.tasks', { count: tasks }) : title, count };
      }
      return { text: count > 1 ? t('crew.call.repeated', { text: title, count }) : title, count };
    });
}
