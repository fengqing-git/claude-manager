// A crew call as one line of plain words, naming tasks by title: 「看了 3 個任務」, 「停下了「登入頁」」.
// A tool this version does not know is 「安排了協作」; no tool's own name is ever shown.
import type { TFunction } from 'i18next';
import { spacedName, tightenPunctuation } from '@/lib/quotes';
import type { ToolChild } from '../chatModel';
import {
  answerWent,
  type CrewTool,
  crewToolOf,
  leavesMessage,
  lineupSize,
  memberOfCall,
  mergedTasks,
  refusalIn,
  startedTasks,
  tasksOfCall,
} from './crewTools';

export type TitleOfTask = (task: string) => string | undefined;

export function crewStepTitle(
  item: ToolChild,
  isLive: boolean,
  t: TFunction,
  titleOf: TitleOfTask = () => undefined,
): string {
  return tightenPunctuation(stepTitle(item, isLive, t, titleOf));
}

function stepTitle(item: ToolChild, isLive: boolean, t: TFunction, titleOf: TitleOfTask): string {
  const tool = crewToolOf(item.tool);
  if (tool === null) return item.tool;
  const mood = isLive ? 'live' : 'done';
  const ids = tasksOfCall(item);
  const [first] = ids;
  const known = first ? titleOf(first) : undefined;
  const task = known ? t('crew.call.task', { title: known }) : t('crew.call.someTask');
  if (!isLive && refusalIn(item) !== null)
    return t('crew.call.refused', { what: refused(tool, t) });
  switch (tool) {
    case 'start':
      return t(`crew.call.${mood}.start`, { count: startedTasks(item).length });
    case 'merge': {
      const merged = mergedTasks(item).filter(
        (one) => one.result === 'merged' || one.result === 'nothing',
      ).length;
      if (!isLive && merged === 0) return t('crew.call.what.merge');
      return t(`crew.call.${mood}.merge`, { count: isLive ? ids.length : merged });
    }
    case 'move':
      return t(`crew.call.${mood}.move`, { task, member: spacedName(memberOfCall(item)) });
    case 'propose_lineup':
    case 'apply_lineup':
      return t(`crew.call.${mood}.${tool}`, { count: lineupSize(item) });
    case 'answer': {
      // With no question open, its words went as a message, or nothing was decided.
      const went = isLive ? 'answered' : answerWent(item);
      if (went === 'message') return t('crew.call.done.send', { task });
      if (went === 'nothing') return t('crew.call.noQuestion', { task });
      return t(`crew.call.${mood}.answer`, { task });
    }
    case 'send':
      if (leavesMessage(item)) return t(isLive ? 'crew.call.leaving' : 'crew.call.left', { task });
      return t(`crew.call.${mood}.send`, { task });
    case 'stop':
    case 'close':
    case 'update':
    case 'read':
      return t(`crew.call.${mood}.${tool}`, { task });
    case 'members':
    case 'tasks':
    case 'land':
    case 'notes':
      return t(`crew.call.${mood}.${tool}`);
    case 'unknown':
      return t(`crew.call.${mood}.unknown`);
  }
}

/** What did not happen, as a noun for 「沒有成功：…」. */
function refused(tool: CrewTool | 'unknown', t: TFunction): string {
  return t(`crew.call.what.${tool}`);
}
