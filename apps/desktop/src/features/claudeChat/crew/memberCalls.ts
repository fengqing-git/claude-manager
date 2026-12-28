// What a member did with its own tools (docs/crew.md, docs/crew-board.md〈成員〉) in plain words,
// as 駕駛員's calls are told: 「看了討論板」, 「記了一筆：…」. No tool's own name is ever shown.
import type { TFunction } from 'i18next';
import { conditionWords } from '@/features/crew/model/waitDetails';
import { clockText } from '@/features/crew/model/when';
import { currentLanguage, languageTag } from '@/i18n';
import type { CrewCondition } from '@/ipc/types';
import { tightenPunctuation } from '@/lib/quotes';
import type { ChatItem, ToolChild } from '../chatModel';
import { commandTitle, field } from '../runs/commandWords';
import { answerOf } from './answer';
import { boardCallOf } from './boardCall';
import { refusalIn } from './crewTools';
import { boardTitle } from './crewWords';

const PREFIX = 'mcp__task__';
const MEMBER_TOOLS = ['report', 'ask', 'board', 'wait', 'job', 'note', 'machines'] as const;

type MemberTool = (typeof MEMBER_TOOLS)[number];

const memberToolOf = (tool: string): MemberTool | undefined =>
  MEMBER_TOOLS.find((name) => tool === `${PREFIX}${name}`);

/** A call a member made of its own tools. */
export function isMemberCall(tool: string): boolean {
  return memberToolOf(tool) !== undefined;
}

/** The commands a member asked to be let run before the item `id` of its conversation. */
export function askedBefore(items: readonly ChatItem[], id: string): string[] {
  const commands: string[] = [];
  for (const item of items) {
    if (item.id === id) break;
    if (item.kind !== 'tool' || memberToolOf(item.tool) !== 'ask') continue;
    const command = field(item.input, 'command');
    if (command) commands.push(command);
  }
  return commands;
}

/** `brief`: one of several that share a line, without the note or the command it carries. */
type Telling = 'live' | 'done' | 'brief';

const moodOf = (telling: Telling) => (telling === 'live' ? 'live' : 'done');

/** Whom it asked, and whether for words or to be let run a command. */
function askTitle(item: ToolChild, telling: Telling, t: TFunction): string {
  // The command was approved before, so the question went to nobody.
  if (telling !== 'live' && answerOf(item.output)?.asked === false) {
    return t('chat.member.approvedAlready');
  }
  const what = field(item.input, 'command').trim() ? 'approve' : 'ask';
  const who = field(item.input, 'to') === 'you' ? 'You' : 'Lead';
  return t(`chat.member.${moodOf(telling)}.${what}${who}`);
}

const textOf = (value: unknown) => (typeof value === 'string' ? value.trim() : '');

/** The one thing a `wait` call named; an empty field names nothing, as the daemon reads it. */
function conditionOf({ input, output }: ToolChild): CrewCondition | undefined {
  const given = typeof input === 'object' && input !== null ? input : {};
  const { after_minutes: minutes, files, pid, ...named } = given as Record<string, unknown>;
  const at = textOf(named.at);
  if (at || typeof minutes === 'number') {
    // The answer has the moment itself, however it was asked for.
    const until = textOf(answerOf(output)?.until) || at;
    return Number.isNaN(Date.parse(until)) ? undefined : { kind: 'time', at: until };
  }
  const paths = [named.file, ...(Array.isArray(files) ? files : [])].map(textOf).filter(Boolean);
  if (paths.length > 0) return { kind: 'files', paths };
  const [log, job, thread] = [named.log, named.job, named.answer].map(textOf);
  if (log) return { kind: 'log', path: log, contains: textOf(named.contains) };
  if (typeof pid === 'number') return { kind: 'process', pid };
  if (job) return { kind: 'job', job };
  return thread ? { kind: 'answer', thread } : undefined;
}

/** What it waits for, as its task's own row says it: 「等到 15:20」, 「等 report.md 出現」. */
function waitTitle(item: ToolChild, t: TFunction): string {
  const answer = answerOf(item.output);
  if (answer?.met === true || answer?.answered === true) return t('chat.member.nothingToWait');
  const condition = conditionOf(item);
  if (!condition) return t('chat.member.done.wait');
  const clock = (at: string) => clockText(at, Date.now(), languageTag(currentLanguage()));
  return conditionWords(condition, clock, t);
}

/** A job it starts is told as any command left to the background is: 「開始執行 pnpm test」. */
function jobTitle(item: ToolChild, telling: Telling, t: TFunction): string {
  const mood = moodOf(telling);
  const op = field(item.input, 'op') || (field(item.input, 'command') ? 'start' : 'list');
  if (op === 'stop') return t(`chat.member.${mood}.jobStop`);
  if (op !== 'start') return t(`chat.member.${mood}.jobList`);
  const stage = telling === 'live' ? 'running' : 'started';
  const command = telling === 'brief' ? '' : commandTitle(item, stage, false, t);
  return command || t(`chat.member.${mood}.jobStart`);
}

function wordsOf(item: ToolChild, tool: MemberTool, telling: Telling, t: TFunction): string {
  const mood = moodOf(telling);
  if (telling !== 'live' && refusalIn(item) !== null) {
    const what = tool === 'board' ? t('crew.board.call.what') : t(`chat.member.what.${tool}`);
    return t('crew.call.refused', { what });
  }
  switch (tool) {
    case 'board':
      return tightenPunctuation(boardTitle(item, telling === 'live', t));
    case 'ask':
      return askTitle(item, telling, t);
    case 'wait':
      return telling === 'live' ? t('chat.member.live.wait') : waitTitle(item, t);
    case 'job':
      return jobTitle(item, telling, t);
    case 'note': {
      // One line, as the daemon keeps it.
      const text = tightenPunctuation(field(item.input, 'text').replace(/\s+/g, ' '));
      const isWhole = telling === 'done' && text !== '';
      return isWhole ? t('chat.member.noted', { text }) : t(`chat.member.${mood}.note`);
    }
    case 'report':
    case 'machines':
      return t(`chat.member.${mood}.${tool}`);
  }
}

/** 「問了駕駛員」, 「在討論板問了「前端」」; null for a call of another tool. */
export function memberCallTitle(item: ToolChild, isLive: boolean, t: TFunction): string | null {
  const tool = memberToolOf(item.tool);
  return tool ? wordsOf(item, tool, isLive ? 'live' : 'done', t) : null;
}

/** First what a teammate got, last what did not go through: that says so of all that follows it. */
function placeOf(item: ToolChild): number {
  if (refusalIn(item) !== null) return 2;
  return boardCallOf(item).op === 'post' ? 0 : 1;
}

/** What several in one line did, each said once; null for calls of another tool. */
export function memberCallPhrases(
  items: readonly ToolChild[],
  t: TFunction,
): { text: string; count: number }[] | null {
  const counts = new Map<string, number>();
  for (const item of items.toSorted((one, other) => placeOf(one) - placeOf(other))) {
    const tool = memberToolOf(item.tool);
    if (!tool) return null;
    const words = wordsOf(item, tool, 'brief', t);
    counts.set(words, (counts.get(words) ?? 0) + 1);
  }
  return [...counts].map(([text, count]) => ({ text, count }));
}
