// One chat tab's conversation as the preview's daemon runs it: its log, its controls, its
// `claude` in the tab's host, and what its turn or a relaunch is doing.
import type {
  ChatControls,
  ChatListEntry,
  ChatRef,
  DesktopEngine,
  PermissionModeId,
} from '@/gen/proto';
import type { MockCliMode, MockCliSession } from '../cli';
import type { MockLaunch } from '../worktrees';
import { type LoggedChat, loggedChat } from './chatLog';
import type { Reply } from './chatReply';
import type { ClaudeOpener } from './claudeTerminal';
import { freshSettings, type TabSettings } from './desktopFrame';

export const MODES: PermissionModeId[] = ['default', 'acceptEdits', 'plan', 'auto', 'bypass'];
export const EFFORTS = ['low', 'medium', 'high', 'xhigh', 'max'];
export const MODELS = [
  { id: 'opus', label: 'Opus 5.5', description: 'Most capable for complex work' },
  { id: 'sonnet', label: 'Sonnet 5.5', description: 'Best for everyday tasks' },
  { id: 'haiku', label: 'Haiku 5', description: 'Fastest for quick answers' },
];
/** What each model id runs as, in the CLI's own spelling. */
export const MODEL_NAMES: Readonly<Record<string, string>> = {
  opus: 'claude-opus-5-5',
  sonnet: 'claude-sonnet-5-5',
  haiku: 'claude-haiku-5',
};

/** The turn Claude is on: going for as long as it is the conversation's. */
export interface Turn {
  reply: Reply | null;
}

/** `claude` is being started again in another mode. */
export interface Relaunch {
  mode: PermissionModeId;
  /** The mode it ran in before, which a failed relaunch goes back to. */
  from: PermissionModeId;
  /** It goes back to `from` after the one to `mode` failed. */
  isFallback: boolean;
  /** Not for a mode: the same one, with another sign-in. */
  onReady?: () => void;
}

export interface TabChat extends LoggedChat {
  /** As viewers name it: a fork's stand-in until it is named. */
  chat: ChatRef;
  /** A fork's stand-in, still found by once the fork was named; null for any other. */
  standIn: ChatRef | null;
  /** The fork waits to be named: it is once its `claude` said hello. */
  isUnnamedFork: boolean;
  host: string;
  folder: string;
  title: string;
  controls: ChatControls;
  settings: TabSettings;
  /** Whose sign-in it works with. */
  engine: DesktopEngine;
  /** Its `claude` said hello: messages go in. */
  isReady: boolean;
  /** It ended: only its record is left to read. */
  isOver: boolean;
  /** Where its past starts in `chat.items`, when it took a saved conversation up. */
  earlier: string | null;
  turn: Turn | null;
  /** The card its turn waits on. */
  asking: string | null;
  relaunch: Relaunch | null;
  /** The `claude` it runs: its footer's mode, the prompts typed there. */
  cli: MockCliSession;
  /** What types into that `claude`; null until it started. */
  claude: ClaudeOpener | null;
  /** Its `claude` as the mock's git sees it: the worktree it runs in. */
  launch: MockLaunch;
  parent: string | null;
  /** The worktree it started in, and whether it made it or opened one that was there. */
  worktree: { name: string; change: 'created' | 'opened' } | null;
  updatedAt: string;
}

export interface NewTabChat {
  chat: ChatRef;
  isFork: boolean;
  host: string;
  folder: string;
  mode: PermissionModeId;
  model: string | null;
  effort: string | null;
  earlier: string | null;
  cli: MockCliSession;
  launch: MockLaunch;
  parent: string | null;
  engine: DesktopEngine;
  worktree: TabChat['worktree'];
  now: string;
}

export function madeTabChat(made: NewTabChat): TabChat {
  return {
    ...loggedChat(`mock-tab-${made.chat.session.slice(0, 8)}-${Date.now().toString(36)}`),
    chat: made.chat,
    standIn: made.isFork ? made.chat : null,
    isUnnamedFork: made.isFork,
    host: made.host,
    folder: made.folder,
    title: '',
    controls: {
      mode: made.mode,
      modes: [...MODES],
      model: MODEL_NAMES[made.model ?? 'opus'] ?? made.model ?? MODEL_NAMES.opus,
      ...(made.model ? { pickedModel: made.model } : {}),
      models: MODELS,
      effort: made.effort ?? 'xhigh',
      efforts: [...EFFORTS],
    },
    settings: freshSettings(),
    engine: made.engine,
    isReady: false,
    isOver: false,
    earlier: made.earlier,
    turn: null,
    asking: null,
    relaunch: null,
    cli: made.cli,
    claude: null,
    launch: made.launch,
    parent: made.parent,
    worktree: made.worktree,
    updatedAt: made.now,
  };
}

/** The CLI's own word for a mode, as its footer and command line have it. */
export function cliModeOf(mode: PermissionModeId): MockCliMode {
  return mode === 'bypass' ? 'bypassPermissions' : mode === 'unknown' ? 'default' : mode;
}

/** The conversation's entry in `chat.list`. */
export function listEntryOf(tab: TabChat): ChatListEntry {
  return {
    chat: tab.chat,
    title: tab.title,
    project: tab.folder,
    ...(tab.worktree ? { worktree: tab.worktree.name } : {}),
    updatedAt: tab.updatedAt,
    state: tab.status.state,
    ...(tab.status.need ? { need: tab.status.need } : {}),
    isUnseen: tab.status.isUnseen === true,
    isLinuxOnly: false,
    ...(tab.parent ? { parent: tab.parent } : {}),
    isHeadless: false,
  };
}
