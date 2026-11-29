// Sub-sessions as the app runs them: Claude asks through the plugin (sessions.ts) to start one, to
// message one, or to list them; the app opens a new tab nested under the conversation, asks the
// person first unless their own message asked for it (startConsent.ts), hands the brief in once
// the new session can take it (taskBrief.ts), with the group's shared notes folder named
// (sessionNotes.ts), and tells the parent each time a sub-session ends a turn.
import { chooseTitle } from '@/features/terminal/conversationLabel';
import { depthOf } from '@/features/terminal/conversationTree';
import { type TerminalTab, useTerminalStore } from '@/features/terminal/terminalStore';
import { type ChatState, isBusy } from '../chatModel';
import { answerAppRequest } from '../chatRoute';
import { useChatStore } from '../chatStore';
import { guestFolder } from '../fileLinks';
import type { AppRequestKind, ChatEvent } from '../protocol';
import { tabActivityOf } from '../tabActivity';
import { carryLaunchChoice } from '../worktree/worktreeLaunch';
import type { WorktreeLaunch } from '../worktree/worktreeModel';
import { useWorktreeStore } from '../worktree/worktreeStore';
import { accountTasksOf } from './accountTasks';
import { canTake, forgetOutbox, post, waitingFor } from './courier';
import { forgetGroup, groupOf, joinGroup, notesFor } from './sessionNotes';
import { forgetConsent, notePrompt, noteTurnEnd, takeConsent } from './startConsent';
import { folderFor } from './startFolder';
import { mayAskStart } from './startLimits';
import { subSessionIdOf, tabNamed } from './subSessionIds';
import {
  MAX_DEPTH,
  parentMessage,
  parseMessageRequest,
  parseStartRequest,
  type Refusal,
  type SessionStatus,
  START_WINDOW_MS,
  type StartRequest,
  type SubSessionCaps,
  subSessionCaps,
  type TurnOutcome,
} from './subSessionModel';
import {
  forgetSubSessionTab,
  isSubSessionTab,
  keepRecord,
  nameSubSession,
  useSubSessionStore,
} from './subSessionStore';
import { taskMessage } from './taskBrief';

/** Messages one sub-session may be sent by its parent in a window, so two Claudes can't loop on. */
const MAX_MESSAGES = 10;
const MESSAGE_WINDOW_MS = 10 * 60_000;
const MAX_LISTED = 32;

interface Asked {
  /** The bridge's id for the request, which the answer names. */
  bridgeId: string;
  request: StartRequest;
}

/** Start cards waiting for the person, by `<parent tab>/<item id>`. */
const asked = new Map<string, Asked>();
const sentTimes = new Map<string, number[]>();

const terminal = () => useTerminalStore.getState();
const chats = () => useChatStore.getState().chats;
const itemIdOf = (bridgeId: string) => `request-${bridgeId}`;
const askedKey = (tabId: string, itemId: string) => `${tabId}/${itemId}`;

/**
 * What a conversation goes by when Claude is told of it: the titles of `chooseTitle` but the
 * person's own (which only the list shows), else its folder.
 */
export function conversationTitle(tabId: string): string {
  const chat = chats()[tabId];
  const cli = chat?.cliTitle?.session === chat?.sessionId ? (chat?.cliTitle ?? null) : null;
  const title = chooseTitle(
    {
      custom: null,
      cli,
      given: useSubSessionStore.getState().titles[tabId] ?? null,
      said: chat?.title ?? null,
      wasPasted: chat?.isTitlePasted === true,
    },
    'Pasted content',
  );
  return title ?? terminal().tabs[tabId]?.title ?? '';
}

function answer(
  tabId: string,
  bridgeId: string,
  decision: 'allow' | 'deny',
  answers: Record<string, unknown>,
  message?: string,
): void {
  answerAppRequest(tabId, bridgeId, decision, answers, message);
}

const REFUSAL_WORDS: Readonly<Record<Refusal, string>> = {
  invalid: 'The request was out of bounds: a title and a task of at most 20 000 characters.',
  folder: 'That folder is not shared with this account.',
  limit:
    'This conversation already has as many sub-sessions open as it may; the person can close some.',
  account:
    'This account already has as many sub-sessions open as it may; the person can close some.',
  busy:
    "This account already runs as much of Claude's own work at once as the person set. Wait " +
    'for some to finish before starting another, or ask the person.',
  rate:
    'Too many sub-sessions were asked for in this account in the last few minutes. Do not ask ' +
    'again now; work on here, or ask the person.',
  depth: 'Sub-sessions cannot be nested any deeper.',
  repo: "The folder has no git repository with a commit, so it can't have a worktree.",
  closed: 'The conversation is no longer open.',
};

const subSessionCount = (count: number) =>
  `${count} ${count === 1 ? 'sub-session' : 'sub-sessions'}`;

const busyWords = ({ limit, load }: TaskLoad) =>
  `This account runs at most ${limit} of Claude's own sub-sessions and delegated tasks at once, ` +
  `as the person set it, and ${load} ${load === 1 ? 'is' : 'are'} running now. Wait for one to ` +
  'finish before starting another, or ask the person.';

/**
 * Too many open where `where` names: how many, the most it may have, and whose number that is. The
 * number the person set counts only sub-sessions that have not ended; the automatic caps count
 * every tab still open.
 */
const openWords = (where: string, count: number, max: number, isSet: boolean) =>
  isSet
    ? `${where} already has ${subSessionCount(count)} running and may have at most ${max} at ` +
      'once, as the person set it; wait for one to end, or the person can close some.'
    : `${where} already has ${subSessionCount(count)} open, ended ones included, and may have at ` +
      `most ${max}; the person can close some.`;

const rateWords = (max: number) =>
  `Too many sub-sessions were asked for in this account in the last few minutes: at most ${max} ` +
  `may be asked for in ${START_WINDOW_MS / 60_000} minutes. Do not ask again now; work on here, ` +
  'or ask the person.';

/** What Claude is told of a refusal; a cap's words carry the numbers the account goes by. */
function refusalWords(tabId: string, refusal: Refusal): string {
  const slot = terminal().tabs[tabId]?.slot;
  if (slot === undefined) return REFUSAL_WORDS[refusal];
  const isSet = accountTasksOf(slot).limit !== null;
  const caps = capsOf(slot);
  if (refusal === 'limit') {
    return openWords('This conversation', counted(childrenOf(tabId), isSet), caps.children, isSet);
  }
  if (refusal === 'account') {
    return openWords('This account', counted(accountSubSessions(slot), isSet), caps.account, isSet);
  }
  if (refusal === 'rate') return rateWords(caps.starts);
  const load = refusal === 'busy' ? taskLoadOf(slot) : null;
  return load ? busyWords(load) : REFUSAL_WORDS[refusal];
}

function refuse(tabId: string, bridgeId: string, refusal: Refusal): void {
  keepRecord(tabId, itemIdOf(bridgeId), { child: null, refusal });
  useChatStore.getState().setRequest(tabId, itemIdOf(bridgeId), 'denied');
  answer(tabId, bridgeId, 'deny', { outcome: 'refused' }, refusalWords(tabId, refusal));
}

function childrenOf(tabId: string): TerminalTab[] {
  const { tabs, order } = terminal();
  const slot = tabs[tabId]?.slot;
  if (slot === undefined) return [];
  return (order[slot] ?? []).flatMap((id) => {
    const tab = tabs[id];
    return tab?.parent === tabId ? [tab] : [];
  });
}

/** Sub-session tabs open in the account, however they nest, ended ones included. */
function accountSubSessions(slot: number): TerminalTab[] {
  const { tabs, order } = terminal();
  return (order[slot] ?? []).flatMap((id) => {
    const tab = tabs[id];
    return tab && isSubSessionTab(tab) ? [tab] : [];
  });
}

/** Whether a sub-session has not ended: its tab is open and its program has not exited. */
const isRunning = (tab: TerminalTab) => tab.phase !== 'exited' && tab.phase !== 'failed';

/**
 * How many of `tabs` count toward a cap: with a number the person set, only those that have not
 * ended, as the daemon counts them; the automatic caps count every tab still open.
 */
function counted(tabs: readonly TerminalTab[], isSet: boolean): number {
  return isSet ? tabs.filter(isRunning).length : tabs.length;
}

/** The caps the account's 「同時進行的任務」 setting gives its sub-sessions. */
function capsOf(slot: number): SubSessionCaps {
  return subSessionCaps(accountTasksOf(slot).limit);
}

interface TaskLoad {
  limit: number;
  /** Sub-sessions still running and delegated tasks running, together. */
  load: number;
}

/**
 * The limit the person set for Claude's own work at once in the account, and what holds a place
 * in it now; null while it is automatic. Tabs the person opened never count.
 */
function taskLoadOf(slot: number): TaskLoad | null {
  const { limit, delegated } = accountTasksOf(slot);
  if (limit === null) return null;
  const running = accountSubSessions(slot).filter(isRunning);
  return { limit, load: running.length + delegated };
}

/** Why a start cannot go ahead now, or null. Checked as the card shows and again on Start. */
function problemOf(tabId: string, request: StartRequest): Refusal | null {
  const parent = terminal().tabs[tabId];
  if (!parent || chats()[tabId]?.phase !== 'active') return 'closed';
  const folder = folderFor(parent, request);
  if (folder === null) return 'folder';
  const caps = capsOf(parent.slot);
  const isSet = accountTasksOf(parent.slot).limit !== null;
  if (counted(childrenOf(tabId), isSet) >= caps.children) return 'limit';
  if (counted(accountSubSessions(parent.slot), isSet) >= caps.account) return 'account';
  const tasks = taskLoadOf(parent.slot);
  if (tasks && tasks.load >= tasks.limit) return 'busy';
  const slotTabs = (terminal().order[parent.slot] ?? []).flatMap((id) => terminal().tabs[id] ?? []);
  if (depthOf(slotTabs, tabId) + 1 > MAX_DEPTH) return 'depth';
  if (request.worktree && (request.folder === null || folder === parent.cwd)) {
    const repo = useWorktreeStore.getState().tabs[tabId]?.repo;
    if (repo && repo.state !== 'ready') return 'repo';
  }
  return null;
}

/**
 * Opens the sub-session's tab, out of sight; its brief follows. It starts in the parent's
 * permission mode, never in one its folder remembers: a start Claude asked for gets no more
 * leeway than the conversation that asked.
 */
function openChild(tabId: string, request: StartRequest): { child: string; folder: string } | null {
  const parent = terminal().tabs[tabId];
  const folder = parent ? folderFor(parent, request) : null;
  if (!parent || folder === null) return null;
  const worktree: WorktreeLaunch | undefined = request.worktree
    ? {
        name: null,
        base: chats()[tabId]?.baseRef ?? 'fresh',
        setsBase: false,
        isExisting: false,
      }
    : undefined;
  const child = terminal().openTab(parent.slot, 'claude', folder, {
    chat: true,
    parent: tabId,
    isBackground: true,
    mode: chats()[tabId]?.mode ?? 'default',
    ...(worktree ? { worktree } : {}),
  });
  nameSubSession(child, request.title);
  // It thinks on what the parent was set to think on.
  carryLaunchChoice(tabId, child);
  terminal().setCollapsed(tabId, false);
  return { child, folder };
}

/**
 * The brief goes in with the group's notes folder named, made first, and Claude hears where the
 * sub-session and the folder are. Without the folder in time, both go without it.
 */
async function handOver(
  tabId: string,
  bridgeId: string,
  request: StartRequest,
  opened: { child: string; folder: string },
): Promise<void> {
  const { child, folder } = opened;
  const parentTitle = conversationTitle(tabId);
  const group = groupOf(tabId);
  if (group) joinGroup(child, group);
  const notes = await notesFor(tabId);
  if (terminal().tabs[child]) {
    post(child, { kind: 'message', text: taskMessage(request, parentTitle, notes?.path ?? null) });
  }
  answer(tabId, bridgeId, 'allow', {
    outcome: 'started',
    id: subSessionIdOf(child),
    title: request.title,
    folder: request.folder ?? guestFolder(folder) ?? '',
    worktree: request.worktree,
    ...(notes ? { notes: notes.path } : {}),
  });
}

function start(tabId: string, bridgeId: string, request: StartRequest): boolean {
  const problem = problemOf(tabId, request);
  if (problem) {
    refuse(tabId, bridgeId, problem);
    return false;
  }
  const opened = openChild(tabId, request);
  if (!opened) {
    refuse(tabId, bridgeId, 'folder');
    return false;
  }
  keepRecord(tabId, itemIdOf(bridgeId), { child: opened.child, refusal: null });
  useChatStore.getState().setRequest(tabId, itemIdOf(bridgeId), 'allowed');
  void handOver(tabId, bridgeId, request, opened);
  return true;
}

/**
 * Claude asked to start a sub-session; the store already shows the card. One Claude says the
 * person asked for starts now, if this is a conversation of the person's own (no parent's) and
 * the message they sent for this turn has not started one yet; any other waits for Start or Skip.
 */
export function takeStartRequest(tabId: string, bridgeId: string, input: unknown): void {
  const request = parseStartRequest(input);
  if (!request) {
    refuse(tabId, bridgeId, 'invalid');
    return;
  }
  const problem = problemOf(tabId, request);
  if (problem) {
    refuse(tabId, bridgeId, problem);
    return;
  }
  const parent = terminal().tabs[tabId];
  if (!parent || !mayAskStart(parent.slot, capsOf(parent.slot).starts)) {
    refuse(tabId, bridgeId, 'rate');
    return;
  }
  if (request.isAsked && !parent.parent && takeConsent(tabId)) {
    start(tabId, bridgeId, request);
    return;
  }
  asked.set(askedKey(tabId, itemIdOf(bridgeId)), { bridgeId, request });
}

/**
 * A card the app had taken in before it quit, put back after a rejoin: it waits for Start or Skip
 * again. Its request was checked when it came, so it is not checked, nor counted, again.
 */
export function restoreAsked(tabId: string, itemId: string, input: unknown): void {
  const request = parseStartRequest(input);
  if (!request) return;
  asked.set(askedKey(tabId, itemId), { bridgeId: itemId.replace(/^request-/, ''), request });
}

/** What a waiting card asks: null once it was answered, stopped or never was. */
export function askedRequest(tabId: string, itemId: string): StartRequest | null {
  return asked.get(askedKey(tabId, itemId))?.request ?? null;
}

/** The person pressed Start on the card. */
export function startAsked(tabId: string, itemId: string): void {
  const waiting = asked.get(askedKey(tabId, itemId));
  if (!waiting) return;
  asked.delete(askedKey(tabId, itemId));
  start(tabId, waiting.bridgeId, waiting.request);
}

/** The person pressed Skip on the card. */
export function skipAsked(tabId: string, itemId: string): void {
  const waiting = asked.get(askedKey(tabId, itemId));
  if (!waiting) return;
  asked.delete(askedKey(tabId, itemId));
  keepRecord(tabId, itemId, { child: null, refusal: null });
  useChatStore.getState().setRequest(tabId, itemId, 'denied');
  answer(tabId, waiting.bridgeId, 'deny', { outcome: 'skipped' });
}

/** A card's request was cancelled (the turn stopped): it is nobody's to answer any more. */
export function dropAsked(tabId: string, bridgeId: string): void {
  asked.delete(askedKey(tabId, itemIdOf(bridgeId)));
}

/** How a sub-session is doing, as `list_sessions` says it. */
export function statusOf(tab: TerminalTab, chat: ChatState | undefined): SessionStatus {
  if (tab.phase === 'exited') return 'ended';
  if (tab.phase === 'failed') return 'failed';
  if (chat?.phase === 'unavailable') return 'plain terminal';
  if (tab.phase !== 'ready' || chat?.phase !== 'active') return 'starting';
  const activity = tabActivityOf(chat);
  if (activity === 'waiting') return 'waiting for the person';
  if (activity === 'working') return 'working';
  if (activity === 'unseen') return 'finished, not seen yet';
  return 'idle';
}

function listChildren(tabId: string): Record<string, unknown>[] {
  return childrenOf(tabId)
    .slice(0, MAX_LISTED)
    .map((tab) => {
      const waiting = waitingFor(tab.id);
      const status = statusOf(tab, chats()[tab.id]);
      const worktree = chats()[tab.id]?.worktree?.name;
      return {
        id: subSessionIdOf(tab.id),
        title: conversationTitle(tab.id),
        status: waiting > 0 ? `${status}, ${waiting} queued` : status,
        folder: guestFolder(tab.cwd) ?? '',
        ...(worktree ? { worktree } : {}),
      };
    });
}

function mayMessage(child: string, now = Date.now()): boolean {
  const recent = (sentTimes.get(child) ?? []).filter((at) => now - at < MESSAGE_WINDOW_MS);
  if (recent.length >= MAX_MESSAGES) return false;
  sentTimes.set(child, [...recent, now]);
  return true;
}

function message(tabId: string, bridgeId: string, input: unknown): void {
  const request = parseMessageRequest(input);
  const target = request ? tabNamed(childrenOf(tabId), request.session) : undefined;
  if (!request || !target) {
    answer(
      tabId,
      bridgeId,
      'deny',
      {},
      'No open sub-session of this conversation has that id. A closed one keeps its id: once the ' +
        'person opens it again from the list, it goes on with the same conversation.',
    );
    return;
  }
  if (target.phase === 'exited' || target.phase === 'failed') {
    answer(
      tabId,
      bridgeId,
      'deny',
      {},
      'That sub-session has ended; the person can reopen it, and it goes on with the same ' +
        'conversation and id.',
    );
    return;
  }
  if (chats()[target.id]?.phase === 'unavailable') {
    answer(
      tabId,
      bridgeId,
      'deny',
      {},
      'That sub-session fell back to a plain terminal and takes no messages from here.',
    );
    return;
  }
  if (!mayMessage(target.id)) {
    answer(
      tabId,
      bridgeId,
      'deny',
      {},
      'That sub-session has had many messages lately; ask the person before sending more.',
    );
    return;
  }
  const isNow = canTake(target.id);
  const text = parentMessage(conversationTitle(tabId), request.message);
  if (!post(target.id, { kind: 'message', text })) {
    answer(tabId, bridgeId, 'deny', {}, 'Too many messages wait for that sub-session already.');
    return;
  }
  answer(tabId, bridgeId, 'allow', {
    outcome: isNow ? 'delivered' : 'queued',
    id: subSessionIdOf(target.id),
    title: conversationTitle(target.id),
  });
}

/** The sub-sessions, and the group's notes folder when the conversation is in a group. */
async function answerList(tabId: string, bridgeId: string): Promise<void> {
  const tab = terminal().tabs[tabId];
  const isInGroup = childrenOf(tabId).length > 0 || (tab !== undefined && isSubSessionTab(tab));
  const notes = isInGroup ? await notesFor(tabId) : null;
  answer(tabId, bridgeId, 'allow', {
    sessions: listChildren(tabId),
    ...(notes ? { notes: notes.path } : {}),
  });
}

/** Claude asked the app something about its sub-sessions: answered at once, with no card. */
export function takeAppRequest(
  tabId: string,
  bridgeId: string,
  kind: AppRequestKind,
  input: unknown,
): void {
  if (kind === 'sessions') {
    void answerList(tabId, bridgeId);
  } else {
    message(tabId, bridgeId, input);
  }
}

function outcomeOf(reason: string): TurnOutcome {
  return reason === 'answer' || reason === 'aborted' || reason === 'error' ? reason : 'other';
}

/** What the sub-session said last in its latest turn. */
function lastReply(chat: ChatState | undefined): string {
  const items = chat?.items ?? [];
  for (let index = items.length - 1; index >= 0; index -= 1) {
    const item = items[index];
    if (item?.kind === 'user') return '';
    if (item?.kind === 'assistant' && item.text.trim() !== '') return item.text;
  }
  return '';
}

/** A sub-session's turn ended: its parent hears of it, once it can take a message. */
function reportTurnEnd(tabId: string, event: Extract<ChatEvent, { kind: 'turn_end' }>): void {
  const tab = terminal().tabs[tabId];
  if (!tab?.parent || !terminal().tabs[tab.parent]) return;
  post(tab.parent, {
    kind: 'report',
    report: {
      id: subSessionIdOf(tabId),
      title: conversationTitle(tabId),
      outcome: outcomeOf(event.reason),
      reply: lastReply(chats()[tabId]),
    },
  });
}

/** What a conversation's events mean for sub-sessions: each message in it, and each turn's end. */
export function followSubSessionEvent(tabId: string, event: ChatEvent): void {
  if (event.kind === 'user') {
    notePrompt(tabId, event.text, event.origin);
  } else if (event.kind === 'turn_end') {
    noteTurnEnd(tabId);
    reportTurnEnd(tabId, event);
  }
}

/** Whether the conversation is busy with its own work, for a card's wording. */
export function isWorking(tabId: string): boolean {
  return isBusy(chats()[tabId]);
}

/** The tab closed: what waited for it, or on its cards, goes with it. */
export function forgetSubSessions(tabId: string): void {
  for (const key of asked.keys()) if (key.startsWith(`${tabId}/`)) asked.delete(key);
  sentTimes.delete(tabId);
  forgetConsent(tabId);
  forgetOutbox(tabId);
  forgetSubSessionTab(tabId);
  forgetGroup(tabId);
}
