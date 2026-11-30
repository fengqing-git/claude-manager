import type { PendingImage } from './composerFiles';
import type { McpServerState } from './mcp/mcpProtocol';
import type { ModelChoice } from './modelCatalog';
import { type CompanyAnnouncements, nextAnnouncements } from './org/companyAnnouncements';
import { type Attention, EMPTY_ORG_STATUS, type OrgStatus, type Settled } from './org/orgStatus';
import type { PermissionSuggestion } from './permission/suggestions';
import type { PlanFollowMode } from './plan/planFollowUp';
import { promptTitle } from './promptTitle';
import type {
  BridgeMessage,
  ChatEvent,
  ChatUsage,
  ContextCategory,
  PlanItem,
  RequestKind,
  SlashCommand,
} from './protocol';
import type { RewindPoint } from './rewind/rewindActions';
import {
  type AgentRun,
  addStep,
  type BackgroundTask,
  endAgent,
  endCall,
  endStep,
  endTask,
  keepRunning,
  markStopped,
  matchInFlight,
  setAgentRun,
  setBranch,
  setOutput,
  settleAll,
  settleForeground,
  startAgent,
  startCall,
  type TaskKind,
  taskKindOf,
  taskResultOf,
  tasksFromSaved,
} from './tasks/taskModel';
import { mergeRefs, noteDelegation, refsFromSaved, type TeamRef } from './team/teamRefs';
import type { ToolDetail } from './toolDetail';
import { summarizeTurn, type TurnTokens } from './turnSummary';
import {
  isInWorktree,
  isIsolationRefusal,
  type SessionWorktree,
  type WorktreeBase,
  type WorktreeChange,
  worktreeMoveOf,
  worktreeNameOf,
} from './worktree/worktreeModel';

const MAX_ITEMS = 2000;
const MAX_ASSISTANT_CHARS = 2 * 1024 * 1024;
/** Details are large: only the newest calls keep theirs, and fewer images keep their bytes. */
const MAX_DETAILED_TOOLS = 200;
const MAX_IMAGE_DATA = 20;

export type PermissionState = 'pending' | 'allowed' | 'denied' | 'moved' | 'cancelled';
export type ToolState = 'running' | 'done' | 'error' | 'stopped';

/** Native permission modes of the CLI, plus the view's own bypass. */
export type ChatMode = 'default' | 'acceptEdits' | 'plan' | 'auto' | 'bypass';

export interface ToolChild {
  id: string;
  tool: string;
  input: unknown;
  state: ToolState;
  output: string;
  /** When the call started, for the time beside its line. */
  startedAt?: number;
  /** When it ended, for the time it took. */
  endedAt?: number;
  /** What it gave back, as the CLI typed it; only the running session's own calls have one. */
  detail?: ToolDetail;
  /** The CLI's worktree isolation refused it: something to explain, not a failure. */
  blocked?: 'worktree';
}

export interface ToolItem extends ToolChild {
  kind: 'tool';
  /** It lives in the tasks panel: the conversation shows one line that leads there. */
  isTask?: true;
  /** A saved session's word on how the background task it started ended. */
  ended?: { status: string; summary: string };
  /** What the subagent it started last ran on, as its saved session says. */
  agentRun?: AgentRun;
}

export type NoticeCode =
  | 'history_failed'
  | 'history_partial'
  | 'turn_error'
  | 'turn_stopped'
  | 'events_lost'
  | 'submit_failed'
  /** The terminal's box would not take a message: `detail` is `draft` (unsent words are there) or `dialog` (a question or menu is open). */
  | 'submit_blocked'
  | 'image_failed'
  /** A plan was approved and the mode it was to go on in could not be set; `detail` is that mode. */
  | 'plan_mode_failed'
  /**
   * The view switched the model, or the effort, at a cost the CLI would have asked about: the next
   * request reads the whole conversation again. `detail` is the model's or the level's name.
   */
  | 'model_reread'
  | 'effort_reread'
  /** Rejoined after a while away, the bridge had kept only the latest part: what came before is the session file's. */
  | 'replay_truncated'
  /** The conversation stopped while the app was away; `detail` says why (`ChatHostEndedBy`). */
  | 'host_ended'
  /** An answer reached a card that had waited too long and moved to the terminal: it was not sent. */
  | 'answer_expired';

/** A message written while Claude was busy, waiting for the turn to end. */
export interface QueuedPrompt {
  id: string;
  text: string;
  images: readonly PendingImage[];
  /** Its photos could not be attached: it stays first, and nothing after it goes, until retried. */
  state: 'waiting' | 'failed';
}

/** Images of a saved message, which stay in Linux until shown. */
export interface SavedImages {
  session: string;
  /** The message's own id in the session file. */
  ref: string;
  count: number;
}

export type ChatItem =
  | {
      kind: 'user';
      id: string;
      text: string;
      images: readonly string[];
      savedImages?: SavedImages;
      /** Its id in the session file, once it is there: what going back to it names. */
      ref?: string;
      /** It waited in the list until a turn ended. */
      fromQueue?: true;
    }
  | { kind: 'assistant'; id: string; text: string }
  | { kind: 'thinking'; id: string; text: string; startedAt: number; endedAt: number }
  | { kind: 'command'; id: string; name: string; text: string }
  | ToolItem
  | {
      kind: 'request';
      id: string;
      request: RequestKind;
      tool: string;
      input: unknown;
      canRemember: boolean;
      state: PermissionState;
      /** What the person answered, in their words. */
      summary: string;
      /** The CLI's suggestions to remember the answer, a bad one null where it stood. */
      suggestions: readonly (PermissionSuggestion | null)[];
      /** The mode a plan was approved to go on in. */
      planMode?: PlanFollowMode;
      /** The person allowed it here, and the hooks beneath the plugin decided otherwise. */
      settled?: Settled;
      /** Nobody answered it while the plugin's hook could wait: it moved to the terminal by itself. */
      isExpired?: true;
    }
  | {
      kind: 'notice';
      id: string;
      code: NoticeCode;
      detail: string;
      /** When it happened, for the notices that tell it (epoch milliseconds). */
      at?: number;
    }
  | WorktreeItem
  /** Closes a main turn of the running session: its numbers, each null when not known. */
  | {
      kind: 'turn_summary';
      id: string;
      files: number;
      durationMs: number | null;
      tokens: TurnTokens | null;
      costUsd: number | null;
    }
  /** A background task ended, in the CLI's own word: one row per task, updated in place. */
  | {
      kind: 'task_result';
      id: string;
      taskId: string;
      taskKind: TaskKind;
      title: string;
      state: 'done' | 'failed' | 'stopped';
      summary: string;
      durationMs: number | null;
    };

/** The session started in a worktree, or Claude went into one or came back out of it. */
export interface WorktreeItem {
  kind: 'worktree';
  id: string;
  change: WorktreeChange;
  /** Empty when nobody said which worktree it was. */
  name: string;
  branch: string | null;
  /** What a created worktree started from; null for every other change. */
  base: WorktreeBase | null;
  defaultBranch: string | null;
}

/** Why a tab that asked for the chat view shows only the terminal. */
export type UnavailableReason =
  | 'bridge_failed'
  | 'bridge_ended'
  | 'cli_unsupported'
  | 'plugin_mismatch';

/** What fills the context, as `/context` counts it. */
export interface ChatContext {
  total: number;
  max: number;
  percent: number;
  categories: readonly ContextCategory[];
}

/** The latest word of `/effort ultracode`. It says a command finished, not what became of it. */
export interface UltracodeReply {
  serial: number;
  /** Which way it was asked to go; null when that was not reported. */
  isOn: boolean | null;
  text: string;
  /** A switch was waiting for it. Anything else is for `followUltracode` to take up. */
  isAwaited: boolean;
}

/** Fast mode and the output style, as the CLI last said. */
export interface SessionModes {
  /** Null until the CLI has said. */
  isFast: boolean | null;
  isSwitchingFast: boolean;
  /** The style in force; null for the CLI's default. */
  outputStyle: string | null;
  outputStyles: readonly string[];
  /** The CLI listed its styles; otherwise these are the documented ones and `/config` has more. */
  isStyleListComplete: boolean;
  isStyleLocked: boolean;
  isSwitchingStyle: boolean;
}

/** The styles every CLI has, as documented; what is offered until the CLI lists its own. */
export const DOCUMENTED_STYLES: readonly string[] = [
  'default',
  'Proactive',
  'Concise',
  'Explanatory',
  'Learning',
];

export const NO_MODES: SessionModes = {
  isFast: null,
  isSwitchingFast: false,
  outputStyle: null,
  outputStyles: DOCUMENTED_STYLES,
  isStyleListComplete: false,
  isStyleLocked: false,
  isSwitchingStyle: false,
};

export type ChatPhase = 'starting' | 'waiting' | 'active' | 'unavailable';
export type ChatPane = 'chat' | 'terminal';

export interface ChatState {
  phase: ChatPhase;
  reason: UnavailableReason | null;
  pane: ChatPane;
  cli: string | null;
  /** Which of the CLI's sessions this tab holds; null until it has said. */
  sessionId: string | null;
  /** A resumed session's past is on its way. */
  isLoadingHistory: boolean;
  /** Something is written in the box and not yet sent. */
  hasDraft: boolean;
  items: readonly ChatItem[];
  isRunning: boolean;
  /** When the running turn started, for the elapsed time beside it. */
  turnStartedAt: number | null;
  /** Output tokens of the turn's finished requests, and what the current one has streamed. */
  turnTokens: number;
  streamChars: number;
  nextId: number;
  mode: ChatMode;
  /** The session's model and effort as the CLI last said: at launch, on a switch, at each request. */
  model: string | null;
  effort: string | null;
  /** A model the person picked that the CLI has not yet confirmed; null when none is on its way. */
  switchingModel: string | null;
  /** An effort the person picked that the CLI has not yet confirmed; null when none is on its way. */
  switchingEffort: string | null;
  /**
   * The session's model as this app named it to the CLI (`--model`, or the menu's `/model`), in
   * that very spelling: the CLI reports its own (`claude-opus-5-5` for `opus[1m]`). Null when the
   * CLI picked it, or moved it some other way since. A tab started from this one starts on it.
   */
  pickedModel: string | null;
  usage: ChatUsage | null;
  /** Good until the next turn changes what the context holds. */
  context: ChatContext | null;
  /** How the session's MCP servers last stood; null until the plugin has said. */
  mcpServers: readonly McpServerState[] | null;
  plan: readonly PlanItem[];
  tasks: readonly BackgroundTask[];
  /** Tasks this conversation handed to other accounts; they outlive `/clear` as tasks do. */
  teamJobs: readonly TeamRef[];
  commands: readonly SlashCommand[];
  /** What the CLI's own model menu lists for this account; empty until it has said. */
  modelOptions: readonly string[];
  /** The rows of `/model`, read once for this session. */
  modelChoices: readonly ModelChoice[];
  modelRead: 'none' | 'reading' | 'done';
  /** Lasts as long as the CLI's session; set only once the CLI's own words confirm it. */
  isUltracode: boolean;
  isSwitchingUltracode: boolean;
  /** Switches the CLI has yet to answer: it runs them once idle, even after a switch gave up. */
  ultracodeUnanswered: number;
  ultracodeReply: UltracodeReply | null;
  /** Previews of images on their way, claimed by the prompt that carries them. */
  sentImages: readonly string[];
  /** Where the plugin sits in this session, and whether an organization's hooks pass it by. */
  org: OrgStatus;
  /** Claude Code waits in the terminal for something this view was not given. */
  attention: Attention | null;
  /**
   * A menu of Claude Code's own that this view cannot show (`/mcp`'s, `/config`'s) holds the
   * terminal's keys: its box turned a message away while no card, question or confirmation
   * waited there. Closing it with Esc chooses nothing (`terminalMenu.ts`).
   */
  terminalMenu: boolean;
  /** What the terminal shows under its logo from the settings' `companyAnnouncements`; null for none. */
  companyAnnouncements: CompanyAnnouncements | null;
  /** The linked worktree the session's directory is in; null in none and in the folder's own checkout. */
  worktree: SessionWorktree | null;
  /** Where the session's settings start a new worktree from; null when they do not say. */
  baseRef: WorktreeBase | null;
  /** The row that says this conversation started in a worktree has been added. */
  hasAnnouncedWorktree: boolean;
  /** Messages written while busy, oldest first; handed over when the turn ends. */
  waiting: readonly QueuedPrompt[];
  /** A prompt was handed to the CLI and its turn has not started yet. */
  awaitingTurn: boolean;
  /** That prompt came from the waiting list: the row the CLI reports for it says so. */
  isQueuedHandover: boolean;
  /** The mode the tab was in before it went into plan mode; null if it started there. */
  modeBeforePlan: ChatMode | null;
  /** Files were handed to the terminal's `/rewind`; the conversation can follow back to here. */
  pendingRewind: RewindPoint | null;
  /** The session's directory in Linux as the plugin last reported it; null until it has. */
  sessionCwd: string | null;
  /** A turn ended and the tab has not been seen since. */
  hasUnseenEnd: boolean;
  /** What the conversation is about: its first message, until `/clear` starts another. */
  title: string | null;
  /** The first message was only pasted text with no line of words to name it by. */
  isTitlePasted: boolean;
  /** The title Claude Code itself keeps for a session (`/rename`, or one it made up). */
  cliTitle: CliTitle | null;
  modes: SessionModes;
  /** Claude Code's guess at the next prompt, offered dim in the empty box until used or dismissed. */
  suggestion: string | null;
}

/** The title Claude Code keeps in a session's file, for the session it names. */
export interface CliTitle {
  session: string;
  title: string;
  /** Given with `/rename`, rather than made up by Claude Code. */
  isCustom: boolean;
}

export const INITIAL_CHAT: ChatState = {
  title: null,
  isTitlePasted: false,
  cliTitle: null,
  phase: 'starting',
  reason: null,
  pane: 'terminal',
  cli: null,
  sessionId: null,
  isLoadingHistory: false,
  hasDraft: false,
  items: [],
  isRunning: false,
  turnStartedAt: null,
  turnTokens: 0,
  streamChars: 0,
  nextId: 1,
  mode: 'default',
  model: null,
  effort: null,
  switchingModel: null,
  switchingEffort: null,
  pickedModel: null,
  usage: null,
  context: null,
  mcpServers: null,
  plan: [],
  tasks: [],
  teamJobs: [],
  commands: [],
  modelOptions: [],
  modelChoices: [],
  modelRead: 'none',
  isUltracode: false,
  isSwitchingUltracode: false,
  ultracodeUnanswered: 0,
  ultracodeReply: null,
  sentImages: [],
  org: EMPTY_ORG_STATUS,
  attention: null,
  terminalMenu: false,
  companyAnnouncements: null,
  worktree: null,
  baseRef: null,
  hasAnnouncedWorktree: false,
  waiting: [],
  awaitingTurn: false,
  isQueuedHandover: false,
  modeBeforePlan: null,
  pendingRewind: null,
  sessionCwd: null,
  hasUnseenEnd: false,
  modes: NO_MODES,
  suggestion: null,
};

/** A turn runs, or a prompt was handed to the CLI and its turn has not started. */
export function isBusy(chat: ChatState | undefined): boolean {
  return chat !== undefined && (chat.isRunning || chat.awaitingTurn);
}

function append(state: ChatState, item: ChatItem): ChatState {
  const items = [...state.items, item];
  return { ...state, items: items.length > MAX_ITEMS ? items.slice(-MAX_ITEMS) : items };
}

function mapItems(state: ChatState, change: (item: ChatItem) => ChatItem): ChatState {
  return { ...state, items: state.items.map(change) };
}

/** Notices that say a hand-over reached no turn. */
const ENDS_HANDOVER: readonly NoticeCode[] = ['submit_failed', 'submit_blocked', 'image_failed'];

export function addNotice(
  state: ChatState,
  code: NoticeCode,
  detail: string,
  at?: number,
): ChatState {
  const isHandoverOver = ENDS_HANDOVER.includes(code);
  return append(
    {
      ...state,
      nextId: state.nextId + 1,
      awaitingTurn: isHandoverOver ? false : state.awaitingTurn,
      isQueuedHandover: isHandoverOver ? false : state.isQueuedHandover,
    },
    {
      kind: 'notice',
      id: `notice-${state.nextId}`,
      code,
      detail,
      ...(at === undefined ? {} : { at }),
    },
  );
}

/** Drops the details of all but the newest tool calls, and the bytes of all but the newest images. */
function trimDetails(items: readonly ChatItem[]): readonly ChatItem[] {
  let tools = 0;
  let images = 0;
  let isChanged = false;
  const trimmed = [...items];
  for (let index = trimmed.length - 1; index >= 0; index -= 1) {
    const item = trimmed[index];
    if (item?.kind !== 'tool') continue;
    tools += 1;
    if (!item.detail) continue;
    if (tools > MAX_DETAILED_TOOLS) {
      const { detail: _dropped, ...rest } = item;
      trimmed[index] = rest;
      isChanged = true;
    } else if (item.detail.kind === 'image' && item.detail.data !== null) {
      images += 1;
      if (images > MAX_IMAGE_DATA) {
        trimmed[index] = { ...item, detail: { ...item.detail, data: null } };
        isChanged = true;
      }
    }
  }
  return isChanged ? trimmed : items;
}

/** What is still open when a turn ends: nobody will answer it now, or finish it. */
function settleOpenItems(state: ChatState, tool: ToolState, request: PermissionState): ChatState {
  return mapItems(state, (item) => {
    if (item.kind === 'tool' && item.state === 'running') return { ...item, state: tool };
    if (item.kind === 'request' && item.state === 'pending') return { ...item, state: request };
    return item;
  });
}

/** A finished plan belongs to the turn that finished it; one with steps left carries on. */
function carriedPlan(plan: readonly PlanItem[]): readonly PlanItem[] {
  return plan.length === 0 || plan.some((item) => item.status !== 'completed') ? plan : [];
}

function appendAssistant(state: ChatState, id: string, text: string): ChatState {
  const last = state.items[state.items.length - 1];
  if (last?.kind === 'assistant' && last.id === id) {
    const joined = `${last.text}${text}`.slice(0, MAX_ASSISTANT_CHARS);
    return { ...state, items: [...state.items.slice(0, -1), { ...last, text: joined }] };
  }
  return append(state, { kind: 'assistant', id, text });
}

function appendThinking(state: ChatState, id: string, text: string, now: number): ChatState {
  const last = state.items[state.items.length - 1];
  if (last?.kind === 'thinking' && last.id === id) {
    const joined = `${last.text}${text}`.slice(0, MAX_ASSISTANT_CHARS);
    return {
      ...state,
      items: [...state.items.slice(0, -1), { ...last, text: joined, endedAt: now }],
    };
  }
  return append(state, { kind: 'thinking', id, text, startedAt: now, endedAt: now });
}

function findCall(state: ChatState, id: string, agent: string | null): ToolChild | null {
  const calls: readonly ChatItem[] | readonly ToolChild[] =
    agent === null ? state.items : (state.tasks.find((task) => task.cliId === agent)?.steps ?? []);
  for (const call of calls) {
    if (call.id === id && (!('kind' in call) || call.kind === 'tool')) return call as ToolChild;
  }
  return null;
}

/** The quiet row that takes the place of Claude's own finished call to enter or leave a worktree. */
function worktreeMove(
  state: ChatState,
  item: ToolItem,
  event: Extract<ChatEvent, { kind: 'tool_end' }>,
): WorktreeItem | null {
  const move = event.isError
    ? null
    : worktreeMoveOf(item.tool, item.input, event.worktree, state.worktree);
  return move && { kind: 'worktree', id: item.id, ...move, base: null, defaultBranch: null };
}

function promptKey(text: string): string {
  return text
    .replace(/\[Image #\d+\]/g, '')
    .replace(/\s+/g, ' ')
    .trim()
    .slice(0, 120);
}

/**
 * Gives the oldest prompt still waiting for its id the one the file now has. Prompts reach the file
 * in the order they were sent; the words must agree too, so a row never names the wrong message.
 */
function attachRef(state: ChatState, ref: string, text: string): ChatState {
  if (state.items.some((item) => item.kind === 'user' && item.ref === ref)) return state;
  const key = promptKey(text);
  const index = state.items.findIndex(
    (item) => item.kind === 'user' && !item.ref && promptKey(item.text).startsWith(key),
  );
  if (index < 0) return state;
  return {
    ...state,
    items: state.items.map((item, at) => (at === index ? { ...item, ref } : item)),
  };
}

/** What a message names a conversation: its typed words, never the wrappers around them. */
export function titleOf(text: string): string | null {
  return promptTitle(text).title;
}

function firstTitle(items: readonly ChatItem[]): string | null {
  for (const item of items) {
    if (item.kind !== 'user') continue;
    const title = titleOf(item.text);
    if (title) return title;
  }
  return null;
}

function applyUser(state: ChatState, event: Extract<ChatEvent, { kind: 'user' }>): ChatState {
  const images = state.sentImages.slice(0, event.images);
  // The CLI writes attachments as markers; the thumbnails say the same thing.
  const text = images.length > 0 ? event.text.replace(/\[Image #\d+\]\s*/g, '') : event.text;
  const named = state.title === null ? promptTitle(text) : null;
  return append(
    {
      ...state,
      title: state.title ?? named?.title ?? null,
      isTitlePasted: state.isTitlePasted || named?.isPasteOnly === true,
      nextId: state.nextId + 1,
      sentImages: state.sentImages.slice(images.length),
      isQueuedHandover: false,
      suggestion: null,
    },
    {
      kind: 'user',
      id: `user-${state.nextId}`,
      text,
      images,
      ...(state.isQueuedHandover ? { fromQueue: true as const } : {}),
    },
  );
}

function hearUltracode(state: ChatState, isOn: boolean | null, text: string): ChatState {
  return {
    ...state,
    ultracodeReply: {
      serial: (state.ultracodeReply?.serial ?? 0) + 1,
      isOn,
      text,
      isAwaited: state.isSwitchingUltracode,
    },
  };
}

function appendCommand(
  state: ChatState,
  event: Extract<ChatEvent, { kind: 'command_output' }>,
): ChatState {
  return append(
    { ...state, nextId: state.nextId + 1 },
    { kind: 'command', id: `command-${state.nextId}`, name: event.name, text: event.text },
  );
}

function applyEffort(
  state: ChatState,
  event: Extract<ChatEvent, { kind: 'command_output' }>,
): ChatState {
  const args = event.args.trim();
  // A plugin that doesn't report the arguments may have been switching Ultracode too.
  if (args !== '' && !/^ultracode\b/i.test(args)) return appendCommand(state, event);
  // The `/effort` a switch runs is reported by the picker, not as something the person typed.
  if (state.ultracodeUnanswered > 0) return state;
  const way = /^ultracode\s+(on|off)\b/i.exec(args)?.[1]?.toLowerCase();
  return appendCommand(hearUltracode(state, way ? way === 'on' : null, ''), event);
}

/**
 * The conversation's one row for a background task that has ended: a later word about the same
 * task replaces it where it stands.
 */
function upsertTaskResult(
  state: ChatState,
  matches: (task: BackgroundTask) => boolean,
  now: number,
): ChatState {
  const task = state.tasks.find(matches);
  const row = task ? taskResultOf(task, now) : null;
  if (!row) return state;
  const index = state.items.findIndex(
    (item) => item.kind === 'task_result' && item.taskId === row.taskId,
  );
  if (index < 0) return append(state, row);
  return { ...state, items: state.items.map((item, at) => (at === index ? row : item)) };
}

const FAST_WORD = /\bFast mode (ON|OFF)\b/g;

/** Each "Fast mode ON" (true) and "Fast mode OFF" (false) in what the CLI wrote, in order. */
export function fastWords(text: string): boolean[] {
  return Array.from(text.replace(/\s+/g, ' ').matchAll(FAST_WORD), (match) => match[1] === 'ON');
}

/** The CLI's last "Fast mode ON|OFF" in the text; null when it says neither. */
export function fastWordIn(text: string): boolean | null {
  return fastWords(text).at(-1) ?? null;
}

/** What the plugin says of fast mode and the styles. Fast mode is the CLI's last word, once known. */
function applyModes(state: ChatState, event: Extract<ChatEvent, { kind: 'modes' }>): ChatState {
  const { modes } = state;
  return {
    ...state,
    modes: {
      ...modes,
      isFast: modes.isFast ?? event.fast,
      outputStyle: event.outputStyle,
      outputStyles: event.outputStyles.length > 0 ? event.outputStyles : DOCUMENTED_STYLES,
      isStyleListComplete: event.isStyleListComplete && event.outputStyles.length > 0,
      isStyleLocked: event.isStyleLocked,
    },
  };
}

/** A `/fast` the person ran in the terminal, or one whose switch gave up before it answered. */
function applyTypedFast(state: ChatState, event: Extract<ChatEvent, { kind: 'fast' }>): ChatState {
  if (event.requestId !== null) return state;
  const isFast = fastWordIn(event.text) ?? event.setting;
  return isFast === null || isFast === state.modes.isFast
    ? state
    : { ...state, modes: { ...state.modes, isFast } };
}

function endTurn(
  state: ChatState,
  event: Extract<ChatEvent, { kind: 'turn_end' }>,
  now: number,
): ChatState {
  const settled = settleOpenItems(
    {
      ...state,
      isRunning: false,
      awaitingTurn: false,
      isQueuedHandover: false,
      turnStartedAt: null,
      tasks: settleForeground(state.tasks, event.reason === 'aborted' ? 'stopped' : 'failed', now),
    },
    event.reason === 'aborted' ? 'stopped' : 'error',
    'cancelled',
  );
  const noticed =
    event.reason === 'error'
      ? addNotice(settled, 'turn_error', event.detail)
      : event.reason === 'aborted'
        ? addNotice(settled, 'turn_stopped', '')
        : settled;
  // From the turn as it ran: when it started, and what the status line counted.
  const summary = summarizeTurn(state, event, `summary-${noticed.nextId}`, now);
  return append({ ...noticed, nextId: noticed.nextId + 1, hasUnseenEnd: true }, summary);
}

function applyEvent(state: ChatState, event: ChatEvent, now: number): ChatState {
  switch (event.kind) {
    case 'user':
      return applyUser(state, event);
    case 'turn_start':
      return {
        ...state,
        terminalMenu: false,
        sessionId: event.session ?? state.sessionId,
        isRunning: true,
        awaitingTurn: false,
        isQueuedHandover: false,
        // A new turn moves on from the point the files were rewound to.
        pendingRewind: null,
        turnStartedAt: now,
        turnTokens: 0,
        streamChars: 0,
        context: null,
        plan: carriedPlan(state.plan),
        hasUnseenEnd: false,
        suggestion: null,
      };
    case 'text':
      return appendAssistant(
        { ...state, streamChars: state.streamChars + event.text.length },
        `text-${event.turn}-${event.block}`,
        event.text,
      );
    case 'thinking':
      return appendThinking(
        { ...state, streamChars: state.streamChars + event.text.length },
        `think-${event.turn}-${event.block}`,
        event.text,
        now,
      );
    case 'tokens':
      return { ...state, turnTokens: state.turnTokens + event.output, streamChars: 0 };
    case 'step':
      return { ...state, model: event.model, effort: event.effort };
    case 'model':
      if (event.model === null) return state;
      // A switch the view did not ask for (typed, fast mode, a fallback) leaves the CLI's choice.
      return {
        ...state,
        model: event.model,
        ...(event.requestId === null ? { pickedModel: null } : {}),
      };
    case 'effort':
      // `auto` leaves the level to the model: the next request says which.
      if (event.level === null) return state;
      return { ...state, effort: event.level === 'auto' ? null : event.level };
    case 'usage':
      return { ...state, usage: event.usage };
    case 'plan':
      return { ...state, plan: event.items };
    case 'commands':
      return { ...state, commands: event.list };
    case 'models':
      return { ...state, modelOptions: event.options };
    case 'tool_start': {
      const { agent } = event;
      const child: ToolChild = {
        id: event.id,
        tool: event.tool,
        input: event.input,
        state: 'running',
        output: '',
        startedAt: now,
      };
      const kind = taskKindOf(event.tool, event.input);
      const tasks = kind
        ? startCall(state.tasks, event.id, kind, event.tool, event.input, now, agent)
        : state.tasks;
      if (agent !== null) return { ...state, tasks: addStep(tasks, agent, child) };
      return append(
        { ...state, tasks },
        { ...child, kind: 'tool', ...(kind ? { isTask: true as const } : {}) },
      );
    }
    case 'tool_end': {
      const settled = {
        state: event.isError ? ('error' as const) : ('done' as const),
        output: event.text,
        endedAt: now,
        ...(event.isError && isIsolationRefusal(event.text)
          ? { blocked: 'worktree' as const }
          : {}),
      };
      const launched = event.task;
      const found = findCall(state, event.id, event.agent);
      const ended = endCall(
        state.tasks,
        event.id,
        found,
        { isError: event.isError, text: event.text, launched },
        now,
      );
      // A subagent's call came back naming the worktree it worked in: one of its own.
      const tasks =
        event.worktree && !isInWorktree(event.worktree.path, state.worktree)
          ? setBranch(
              ended,
              { call: event.id },
              event.worktree.branch ?? worktreeNameOf(event.worktree.path),
            )
          : ended;
      if (event.agent !== null) {
        // A subagent's delegate call hands the task out for this conversation all the same.
        const teamJobs =
          found && !event.isError
            ? noteDelegation(state.teamJobs, found, event.text)
            : state.teamJobs;
        return { ...state, tasks: endStep(tasks, event.agent, event.id, settled), teamJobs };
      }
      const { detail } = event;
      const call = event.isError
        ? undefined
        : state.items.find((item) => item.kind === 'tool' && item.id === event.id);
      const teamJobs =
        call?.kind === 'tool' ? noteDelegation(state.teamJobs, call, event.text) : state.teamJobs;
      const closed = mapItems({ ...state, tasks, teamJobs }, (item) =>
        item.kind === 'tool' && item.id === event.id
          ? (worktreeMove(state, item, event) ?? {
              ...item,
              ...settled,
              ...(launched ? { isTask: true as const } : {}),
              ...(detail && !event.isError ? { detail } : {}),
            })
          : item,
      );
      return detail ? { ...closed, items: trimDetails(closed.items) } : closed;
    }
    case 'agent_start':
      return { ...state, tasks: startAgent(state.tasks, event, now) };
    case 'agent_end':
      return upsertTaskResult(
        { ...state, tasks: endAgent(state.tasks, event, now) },
        (task) => task.cliId === event.agent,
        now,
      );
    case 'agent_step': {
      const tasks = setAgentRun(state.tasks, event.agent, event);
      return tasks === state.tasks ? state : { ...state, tasks };
    }
    case 'task_end':
      return upsertTaskResult(
        { ...state, tasks: endTask(state.tasks, event, now) },
        (task) =>
          (event.task !== null && task.cliId === event.task) ||
          (event.tool !== null && task.id === event.tool),
        now,
      );
    case 'task_stop':
      // Stopped as the CLI says it is, without waiting for its notification.
      return event.ok
        ? upsertTaskResult(
            { ...state, tasks: markStopped(state.tasks, event.task, now) },
            (task) => task.cliId === event.task,
            now,
          )
        : state;
    case 'user_ref':
      return attachRef(state, event.ref, event.text);
    case 'task_output':
      return { ...state, tasks: setOutput(state.tasks, event.task, event.text) };
    case 'tasks_inflight':
      return { ...state, tasks: matchInFlight(state.tasks, event.tasks, now) };
    case 'command_output':
      // Cancelling the `/model` this view opened to read it is not something the person did.
      if (event.name === 'model' && state.modelRead === 'reading') {
        return { ...state, modelRead: 'done' };
      }
      if (event.name === 'effort') return applyEffort(state, event);
      // The conversation starts over, so what it showed goes with it.
      if (event.name === 'clear') {
        return {
          ...state,
          title: null,
          isTitlePasted: false,
          cliTitle: null,
          items: [],
          plan: [],
          tasks: keepRunning(state.tasks),
          context: null,
          isRunning: false,
          suggestion: null,
        };
      }
      return appendCommand(state, event);
    case 'ultracode':
      return hearUltracode(
        { ...state, ultracodeUnanswered: Math.max(0, state.ultracodeUnanswered - 1) },
        event.isOn,
        event.text,
      );
    case 'context':
      return {
        ...state,
        context: {
          total: event.total,
          max: event.max,
          percent: event.percent,
          categories: event.categories,
        },
      };
    case 'turn_end':
      return endTurn(state, event, now);
    case 'permission_settled':
      return mapItems(state, (item) =>
        item.kind === 'request' && item.id === `request-${event.id}` && item.state === 'allowed'
          ? { ...item, settled: { outcome: event.outcome, reason: event.reason } }
          : item,
      );
    case 'attention':
      return {
        ...state,
        terminalMenu: false,
        // The dialog a card that expired moved to is the one the plugin now tells of.
        attention: state.attention?.isExpired
          ? state.attention
          : { reason: event.reason, message: event.message },
        org:
          event.skipped && !state.org.hasSkippedPrompt
            ? { ...state.org, hasSkippedPrompt: true }
            : state.org,
      };
    case 'notice':
      return event.code === 'submit_failed'
        ? addNotice(state, 'submit_failed', event.detail)
        : state;
    case 'company_announcements': {
      const announcements = nextAnnouncements(state.companyAnnouncements, event);
      return announcements === state.companyAnnouncements
        ? state
        : { ...state, companyAnnouncements: announcements };
    }
    case 'cwd':
      // Which worktree that is takes a question to the bridge: `worktreeSession` asks it.
      return state.sessionCwd === event.cwd ? state : { ...state, sessionCwd: event.cwd };
    case 'modes':
      return applyModes(state, event);
    case 'fast':
      return applyTypedFast(state, event);
    case 'mcp':
      return { ...state, mcpServers: event.servers };
    case 'prompt_filled':
    case 'output_style':
    case 'mcp_reconnect':
      // Answers to the view's own requests: whoever asked settles them.
      return state;
    case 'agent_worktree':
      // Inside the conversation's own worktree a subagent has none of its own.
      return event.branch === null || isInWorktree(event.path, state.worktree)
        ? state
        : { ...state, tasks: setBranch(state.tasks, { agent: event.agent }, event.branch) };
    case 'suggestion':
      // One that arrives after the next prompt went out belongs to the turn before it.
      return isBusy(state) ? state : { ...state, suggestion: event.text };
    case 'gap':
      // An answer may be among what was lost, and so may the start of a turn.
      return addNotice(
        { ...state, ultracodeUnanswered: 0, awaitingTurn: false, isQueuedHandover: false },
        'events_lost',
        String(event.lost),
      );
  }
}

/** The session has moved on from whatever it was waiting for in the terminal. */
function endsAttention(message: BridgeMessage): boolean {
  if (message.type === 'permission') return true;
  if (message.type !== 'event') return false;
  const { kind } = message.event;
  return kind === 'tool_end' || kind === 'turn_end' || kind === 'text';
}

/** What one message from the bridge does to a tab's chat. */
export function applyBridgeMessage(
  state: ChatState,
  message: BridgeMessage,
  now = Date.now(),
): ChatState {
  const next = applyMessage(state, message, now);
  return next.attention !== null && endsAttention(message) ? { ...next, attention: null } : next;
}

function applyMessage(state: ChatState, message: BridgeMessage, now: number): ChatState {
  switch (message.type) {
    case 'ready':
      return {
        ...state,
        org: {
          ...state.org,
          marketplace: message.marketplace,
          usesPluginDir: message.pluginDir !== null,
        },
      };
    case 'hello':
      return {
        ...state,
        org: {
          ...state.org,
          pluginVersion: message.plugin,
          tier: message.tier,
          isManaged: message.managed,
        },
        baseRef: message.baseRef,
      };
    case 'event':
      return applyEvent(state, message.event, now);
    case 'permission':
      return append(state, {
        kind: 'request',
        id: `request-${message.id}`,
        request: message.kind,
        tool: message.tool,
        input: message.input,
        canRemember: message.canRemember,
        state: 'pending',
        summary: '',
        suggestions: message.suggestions ?? [],
      });
    case 'permission_cancel':
      if (message.reason === 'expired') return expire(state, message.id);
      return mapItems(state, (item) =>
        item.kind === 'request' && item.id === `request-${message.id}` && item.state === 'pending'
          ? { ...item, state: message.reason === 'aborted' ? 'cancelled' : 'moved' }
          : item,
      );
    case 'answer_refused':
      // The card moved with its request's `permission_cancel`, which came first: this makes sure.
      return expire(state, message.id);
    case 'answered':
      return markAnswered(state, message);
    default:
      return state;
  }
}

type RequestItem = Extract<ChatItem, { kind: 'request' }>;

const ATTENTION_OF: Readonly<Record<RequestKind, Attention['reason'] | null>> = {
  permission: 'permission',
  question: 'question',
  plan: 'plan',
  session: null,
};

/** A question card's first question, as the terminal's own dialog asks it. */
function firstQuestion(input: unknown): string {
  const raw = (input as { questions?: unknown } | null)?.questions;
  if (!Array.isArray(raw)) return '';
  const first = raw.find(
    (entry) => typeof entry?.question === 'string' && Array.isArray(entry?.options),
  );
  return first?.question ?? '';
}

/** Open to an expiry: waiting, or answered here and never taken (the bridge took nothing of it). */
function isOpenToExpiry(item: RequestItem): boolean {
  if (item.state === 'pending') return true;
  return (item.state === 'allowed' || item.state === 'denied') && item.settled === undefined;
}

/**
 * Nobody answered request `id` while the plugin's hook could wait: it moved to the CLI's own
 * dialog by itself, and the terminal waits on it there. The bridge withdraws only what it took no
 * answer for, so an answer given here to it never reached the hook: that card moves too.
 */
function expire(state: ChatState, id: string): ChatState {
  const itemId = `request-${id}`;
  const item = state.items.find((entry) => entry.kind === 'request' && entry.id === itemId);
  if (item?.kind !== 'request' || !isOpenToExpiry(item)) return state;
  // What was answered here never reached the hook, so the card keeps none of it.
  const { planMode: _untaken, ...asked } = item;
  const moved = mapItems(state, (entry) =>
    entry === item ? { ...asked, state: 'moved', summary: '', isExpired: true } : entry,
  );
  const reason = ATTENTION_OF[item.request];
  if (reason === null) return moved;
  const message = item.request === 'question' ? firstQuestion(item.input) : '';
  return { ...moved, attention: { reason, message, isExpired: true } };
}

/**
 * The bridge took an answer: the card is answered, as its own words say when the app gave any.
 * What this view already wrote on it stays.
 */
function markAnswered(
  state: ChatState,
  message: Extract<BridgeMessage, { type: 'answered' }>,
): ChatState {
  const id = `request-${message.id}`;
  const index = state.items.findIndex((item) => item.kind === 'request' && item.id === id);
  const item = state.items[index];
  if (item?.kind !== 'request') return state;
  const summary = item.summary || (message.label ?? '');
  const next: PermissionState =
    item.state !== 'pending'
      ? item.state
      : message.decision === 'deny'
        ? 'denied'
        : message.decision === 'terminal'
          ? 'moved'
          : 'allowed';
  if (next === item.state && summary === item.summary) return state;
  const items = [...state.items];
  items[index] = { ...item, state: next, summary };
  return { ...state, items };
}

/** The person's own words as a row, without waiting for the CLI to report them. */
export function addOwnPrompt(state: ChatState, text: string): ChatState {
  return append(
    { ...state, nextId: state.nextId + 1 },
    { kind: 'user', id: `user-${state.nextId}`, text, images: [] },
  );
}

/** The tab's permission mode; going into plan mode remembers the mode it came from. */
export function setMode(state: ChatState, mode: ChatMode): ChatState {
  if (state.mode === mode) return state;
  return {
    ...state,
    mode,
    modeBeforePlan: mode === 'plan' ? state.mode : state.modeBeforePlan,
  };
}

/** The first row of a conversation that started in a worktree. It is added once. */
export function announceWorktree(
  state: ChatState,
  row: Pick<WorktreeItem, 'change' | 'name' | 'branch' | 'base' | 'defaultBranch'>,
): ChatState {
  if (state.hasAnnouncedWorktree) return state;
  const item: WorktreeItem = { kind: 'worktree', id: 'worktree-start', ...row };
  return {
    ...state,
    hasAnnouncedWorktree: true,
    items: [item, ...state.items].slice(0, MAX_ITEMS),
  };
}

/** A resumed session's past, ahead of anything said since the tab opened; `from` is that session. */
export function seedHistory(
  state: ChatState,
  past: readonly ChatItem[],
  isPartial: boolean,
  didFail: boolean,
  from?: string,
): ChatState {
  const note: NoticeCode | null = didFail ? 'history_failed' : isPartial ? 'history_partial' : null;
  const seeded = past.map((item) =>
    item.kind === 'tool' && taskKindOf(item.tool, item.input)
      ? { ...item, isTask: true as const }
      : item,
  );
  const head: readonly ChatItem[] = note
    ? [{ kind: 'notice', id: 'history-note', code: note, detail: '' }, ...seeded]
    : seeded;
  const saved = tasksFromSaved(
    seeded.filter((item): item is ToolItem => item.kind === 'tool' && item.isTask === true),
  );
  return {
    ...state,
    // The past starts the conversation, so its first message names it.
    title: firstTitle(seeded) ?? state.title,
    isLoadingHistory: false,
    items: [...head, ...state.items].slice(-MAX_ITEMS),
    tasks: [...saved, ...state.tasks],
    teamJobs: mergeRefs(refsFromSaved(seeded, from), state.teamJobs),
  };
}

export function markRequest(
  state: ChatState,
  id: string,
  next: PermissionState,
  summary = '',
): ChatState {
  return mapItems(state, (item) =>
    item.kind === 'request' && item.id === id ? { ...item, state: next, summary } : item,
  );
}

/** Chat or terminal. In the terminal, whatever waited there is in front of the person. */
export function showPane(state: ChatState, pane: ChatPane): ChatState {
  return { ...state, pane, attention: pane === 'terminal' ? null : state.attention };
}

/** Nothing is drawn any more: the waiting list goes back to the box before this (see the store). */
export function fallBack(state: ChatState, reason: UnavailableReason, now = Date.now()): ChatState {
  return {
    ...settleOpenItems(
      { ...state, isRunning: false, tasks: settleAll(state.tasks, now) },
      'error',
      'moved',
    ),
    phase: 'unavailable',
    reason,
    pane: 'terminal',
    attention: null,
    waiting: [],
    awaitingTurn: false,
    isQueuedHandover: false,
    pendingRewind: null,
    hasUnseenEnd: false,
  };
}
