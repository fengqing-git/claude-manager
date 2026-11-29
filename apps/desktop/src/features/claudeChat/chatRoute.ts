// The one door to a tab's conversation for what is not the conversation itself: sub-sessions,
// worktrees, rewinding and forking, history, mentions, titles, tasks. Each goes to the engine the
// tab runs on (`stage2.md`, 前端): the app's own bridge, or the daemon's `chat.ask` and
// `chat.desktopCommand`. The modules that call these need not know which one it is.
import type { Answers, Asked, Question } from './bridgeAnswers';
import { askBridge, detachBridge, requestAnswer, send as sendToBridge } from './bridgeSession';
import type { BridgeCommand } from './protocol';
import { requestIdOf } from './requestIds';
import { askFor, askOnTab, daemonPort, detachDaemonPort, isAskable } from './viewer/daemonAsk';
import { desktopCommand, stop } from './viewer/daemonCommands';
import { isDaemonTab } from './viewer/engineSwitch';
import {
  askWorktree,
  type BridgePort,
  type WorktreeAnswer,
  type WorktreeQuestion,
} from './worktree/worktreeRequests';

/** Hands the tab's bridge a command; what answers it reaches whoever waits for it. */
export function send(tabId: string, command: BridgeCommand): void {
  if (!isDaemonTab(tabId)) {
    sendToBridge(tabId, command);
    return;
  }
  if (command.type === 'abort') stop(tabId);
  else if (isAskable(command)) askOnTab(tabId, command);
}

const WORKTREE_QUESTIONS: ReadonlySet<string> = new Set([
  'repo_info',
  'list_worktrees',
  'worktree_status',
  'worktree_remove',
  'worktree_ignore',
  'worktree_release',
]);

function isWorktreeQuestion(question: { type: string }): question is WorktreeQuestion {
  return WORKTREE_QUESTIONS.has(question.type);
}

let nextQuestion = 1;

const ANSWER_TYPES: Partial<Record<Asked, readonly string[]>> = {
  list_files: ['files', 'files_failed'],
  notes_folder: ['notes_folder', 'notes_failed'],
};

/**
 * Asks the tab's bridge one question and resolves to its answer: about the repository, or one
 * the view itself asks (files, the notes folder). Null when it has no bridge or no answer came.
 */
export function ask<Q extends WorktreeQuestion>(
  tabId: string,
  question: Q,
  timeoutMs?: number,
): Promise<WorktreeAnswer<Q> | null>;
export function ask<T extends Asked>(
  tabId: string,
  question: Question<T> & { type: T },
  timeoutMs: number,
): Promise<Answers[T] | null>;
export function ask(
  tabId: string,
  question: { type: string },
  timeoutMs?: number,
): Promise<unknown> {
  if (isWorktreeQuestion(question)) {
    if (!isDaemonTab(tabId)) return askBridge(tabId, question, timeoutMs);
    const port = daemonPort(tabId);
    return port ? askWorktree(port, question, timeoutMs) : Promise.resolve(null);
  }
  const asked = question as Question<Asked> & { type: Asked };
  if (!isDaemonTab(tabId)) return requestAnswer(tabId, asked, timeoutMs ?? 0);
  const types = ANSWER_TYPES[asked.type];
  if (!types) return Promise.resolve(null);
  const requestId = requestIdOf('q', nextQuestion++);
  return askFor(tabId, { ...asked, requestId } as BridgeCommand, types as never, timeoutMs ?? 0);
}

/**
 * Takes the tab's way to its repository out of the tab's hands, so that a worktree can be removed
 * through it once the tab is gone. Whoever takes it closes it.
 */
export function detach(tabId: string): BridgePort | null {
  return isDaemonTab(tabId) ? detachDaemonPort(tabId) : detachBridge(tabId);
}

/** Answers what Claude asked the app itself (`app_request`, a sub-session's start). */
export function answerAppRequest(
  tabId: string,
  request: string,
  decision: 'allow' | 'deny',
  answers: Record<string, unknown>,
  message?: string,
): void {
  if (!isDaemonTab(tabId)) {
    sendToBridge(tabId, {
      type: 'answer',
      id: request,
      decision,
      answers,
      ...(message ? { message } : {}),
    });
    return;
  }
  void desktopCommand(tabId, 'app', {
    kind: 'answerAppRequest',
    request,
    decision,
    answers,
    ...(message ? { message } : {}),
  });
}
