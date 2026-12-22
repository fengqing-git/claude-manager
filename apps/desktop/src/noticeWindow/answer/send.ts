import type { CardAnswer, ChatAction, CrewMerge } from '@/gen/proto';
import { toApiError } from '@/ipc/errors';
import type { DeskNotice, DeskNoticeAnswer, DeskNoticeBody } from '@/ipc/types';
import type { Outcome, Problem, Reply } from '../model/entry';
import type { NoticeShell } from '../shell/shell';

// An answer goes the way the app's own pages send theirs (chat.command, crew.*): there is no
// other. Which way a notice takes, its `answer` says.

/** As the daemon refuses longer ones: cm-chat-proto's limits, cm-proto's crew limits. */
const MAX_CHAT_WORDS = 2000;
const MAX_CREW_POST = 2000;
/** Bytes, for whatever else is said to the crew. */
const MAX_CREW_BYTES = 16 * 1024;
const MAX_MESSAGE = 200_000;

/** The daemon took the call and still did not do it. */
export class Declined extends Error {
  readonly problem: Problem;

  constructor(problem: Problem) {
    super(`declined: ${problem}`);
    this.name = 'Declined';
    this.problem = problem;
  }
}

/** Somebody answered first. */
export class Beaten extends Error {
  constructor() {
    super('answered elsewhere');
    this.name = 'Beaten';
  }
}

const OUTCOMES: Record<Reply['kind'], Outcome> = {
  allow: 'allowed',
  deny: 'denied',
  answers: 'answered',
  say: 'sent',
  startPlan: 'started',
  keepPlanning: 'kept',
  startSession: 'starting',
  skipSession: 'skipped',
  gotIt: 'seen',
  merge: 'merging',
  handIn: 'handedIn',
};

/** Whether words given with a yes reach whoever asked. A conversation's card drops them. */
export function carriesNote(answer: DeskNoticeAnswer | undefined): boolean {
  return answer?.kind === 'crewApproval';
}

function cardAnswer(reply: Reply, body: DeskNoticeBody): CardAnswer {
  switch (reply.kind) {
    case 'allow':
      return { kind: 'permission', decision: 'allow' };
    case 'deny':
      checkLength(reply.note, MAX_CHAT_WORDS);
      return { kind: 'permission', decision: 'deny', ...noted(reply.note) };
    case 'answers':
      for (const { other } of reply.answers) checkLength(other ?? '', MAX_CHAT_WORDS);
      return { kind: 'question', answers: reply.answers };
    case 'startPlan':
      if (body.kind !== 'plan') throw new Declined('other');
      // biome-ignore lint/suspicious/noThenProperty: the contract's field, never awaited.
      return { kind: 'plan', decision: { kind: 'approve', then: body.then } };
    case 'keepPlanning':
      checkLength(reply.note, MAX_CHAT_WORDS);
      return { kind: 'plan', decision: { kind: 'keepPlanning', note: reply.note } };
    case 'startSession':
      return { kind: 'subSession', isStarted: true };
    case 'skipSession':
      return { kind: 'subSession', isStarted: false };
    default:
      throw new Declined('other');
  }
}

function checkLength(text: string, max: number): void {
  if (Array.from(text).length > max) throw new Declined('tooLong');
}

function checkBytes(text: string): void {
  if (new TextEncoder().encode(text).length > MAX_CREW_BYTES) throw new Declined('tooLong');
}

const noted = (note: string) => (note === '' ? {} : { note });

/** One text, as a member's question and a goal's ask take it. */
function plainAnswer(reply: Reply): string {
  const text =
    reply.kind === 'answers'
      ? reply.answers
          .map(({ labels, other }) => [...labels, ...(other ? [other] : [])].join(', '))
          .join('\n')
      : reply.kind === 'say'
        ? reply.text
        : '';
  if (text === '') throw new Declined('other');
  checkBytes(text);
  return text;
}

/** The daemon's own words for it (`mergeNotes.json`): this answer has no code for why. */
const PAUSED = 'all work is paused; nothing merges until it is resumed';

function checkHandedIn(merges: readonly CrewMerge[]): void {
  const isIn = merges.some(({ result }) => ['handed_in', 'merged', 'nothing'].includes(result));
  if (isIn) return;
  const [merge] = merges;
  if (merge?.reason === PAUSED) throw new Declined('paused');
  throw new Declined(merge?.result === 'conflict' ? 'conflict' : 'handIn');
}

/**
 * Sends the person's reply; it resolves once the daemon has it. `key` is the same when the same
 * reply goes once more: a conversation's daemon then does it only once.
 */
export async function sendReply(
  shell: NoticeShell,
  { answer, body }: DeskNotice,
  reply: Reply,
  key: string,
): Promise<Outcome> {
  const outcome = OUTCOMES[reply.kind];
  switch (answer?.kind) {
    case 'chatCard': {
      const { chat, card } = answer;
      const action: ChatAction = { kind: 'answer', card, answer: cardAnswer(reply, body) };
      const result = await shell.call('chat.command', { chat, key, action });
      if (result.outcome === 'alreadyAnswered') throw new Beaten();
      return outcome;
    }
    case 'chat': {
      const text = plainAnswer(reply);
      checkLength(text, MAX_MESSAGE);
      const action: ChatAction = { kind: 'send', text, images: [], when: 'queue' };
      await shell.call('chat.command', { chat: answer.chat, key, action });
      return outcome;
    }
    case 'crewQuestion': {
      const { task, question } = answer;
      await shell.call('crew.answer', { task, question, answer: plainAnswer(reply) });
      return outcome;
    }
    case 'crewApproval': {
      if (reply.kind !== 'allow' && reply.kind !== 'deny') throw new Declined('other');
      checkBytes(reply.note);
      const { task, question } = answer;
      const approve = reply.kind === 'allow';
      await shell.call('crew.approve', { task, question, approve, ...noted(reply.note) });
      return outcome;
    }
    case 'crewAsk': {
      const { goal, ask } = answer;
      if (reply.kind === 'gotIt') await shell.call('crew.dismissAsk', { goal, ask });
      else await shell.call('crew.answerAsk', { goal, ask, answer: plainAnswer(reply) });
      return outcome;
    }
    case 'crewThread': {
      const text = plainAnswer(reply);
      checkLength(text, MAX_CREW_POST);
      const { goal, thread } = answer;
      const posted = await shell.call('crew.boardPost', { goal, thread, kind: 'answer', text });
      // It still waits for the person: the answer was not passed on, as one said a moment ago.
      if (posted.isForYou) throw new Declined('other');
      return outcome;
    }
    case 'crewHandIn': {
      if (reply.kind !== 'handIn') throw new Declined('other');
      checkHandedIn(await shell.call('crew.mergeTasks', { tasks: [answer.task] }));
      return outcome;
    }
    case 'crewMerge': {
      if (reply.kind !== 'merge') throw new Declined('other');
      const { landing } = await shell.call('crew.landGoal', { goal: answer.goal });
      if (landing?.state === 'blocked') {
        const { problem } = landing;
        throw new Declined(problem === undefined || problem === 'ask_first' ? 'other' : problem);
      }
      return outcome;
    }
    case 'crewGoal': {
      await shell.call('crew.sendGoal', { goal: answer.goal, key, text: plainAnswer(reply) });
      return outcome;
    }
    default:
      throw new Declined('appOnly');
  }
}

/** What a failed reply comes to: somebody was first, it came too early, or a problem to tell. */
export type Failure =
  | { kind: 'beaten' }
  | { kind: 'early' }
  | { kind: 'problem'; problem: Problem };

export function failureOf(error: unknown): Failure {
  if (error instanceof Beaten) return { kind: 'beaten' };
  if (error instanceof Declined) return { kind: 'problem', problem: error.problem };
  const { code, params } = toApiError(error);
  const problem = (kind: Problem): Failure => ({ kind: 'problem', problem: kind });
  switch (params?.reason) {
    case 'notice_gone':
    case 'answered':
    case 'ended':
      return { kind: 'beaten' };
    case 'too_soon':
      return { kind: 'early' };
    case 'operated':
      return problem('operated');
    case 'open_the_app':
    case 'desktopOnly':
      return problem('appOnly');
    case 'expired':
    case 'inTerminal':
      return problem('expired');
    case 'queueFull':
      return problem('queueFull');
    case 'git':
    case 'paused':
      return problem(params.reason);
  }
  switch (code) {
    case 'disconnected':
      return problem('offline');
    case 'not_found':
      return { kind: 'beaten' };
    case 'busy':
      return problem('busy');
    default:
      return problem('other');
  }
}

/** Whether pressing again may help; otherwise the app is where to go on. */
export function mayRetry(problem: Problem): boolean {
  return ['offline', 'busy', 'queueFull', 'other'].includes(problem);
}

/** 1–64 of `[A-Za-z0-9_-]`, one for each reply of the person's. */
export function newKey(): string {
  return `notice-${crypto.randomUUID()}`;
}
