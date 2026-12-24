// Opening a row: a tab that runs the conversation comes on screen; one that is not running is
// taken up again with `--resume` (an ended tab where it was, else a new tab in its project folder,
// Claude Code going back to a worktree by itself). The click, the menu's 「接續對話」 and its
// 「複製成新對話」 all go the same way: an account that is stopped starts with it, as with 「＋」,
// and, for taking it up, the person is asked when it is open somewhere else.
import { useNavigate } from '@tanstack/react-router';
import { useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useBothSides } from '@/features/accounts/startChoice/useBothSides';
import { useCantStart } from '@/features/accounts/useAccountStatus';
import { accountTabHolding } from '@/features/claudeChat/history/historyActions';
import { endedSession } from '@/features/claudeChat/ownSession';
import { recordRefusalOf } from '@/features/claudeChat/recovery/goneRecords';
import { hasGoneToDesktop, openPlacesFor } from '@/features/continueInDesktop/goneToDesktop';
import { moveOf } from '@/features/continueInDesktop/moves';
import { duplicateConversation, resumeConversation } from '@/features/terminal/conversationActions';
import { isInListField } from '@/features/terminal/listFocus';
import { requestTerminalFocus } from '@/features/terminal/terminalFocus';
import { type TerminalTab, useTerminalStore } from '@/features/terminal/terminalStore';
import { useDaemon, useHost } from '@/ipc/DaemonProvider';
import type { InstanceView, OpenConversation } from '@/ipc/types';
import { showToast } from '@/ui/Toast';
import { useAwayFolder } from './awayFolder';
import { revealTask, revealWhenHeld } from './pendingTaskReveal';
import {
  type ChatTaskNode,
  type ChatTasksMoreNode,
  type ConversationNode,
  isLiveTab,
  type SidebarNode,
} from './sidebarTree';

export interface SidebarOpen {
  /** Done once a tab has it on screen, or the person was asked or told something first. */
  open(node: SidebarNode): Promise<void>;
  /** Takes the conversation up again, also from a tab that ended or failed. */
  resume(node: ConversationNode): void;
  /** Takes the conversation up in a new conversation of its own (`--fork-session`). */
  fork(node: ConversationNode): void;
  /** One was chosen in an account that can't start; its dialog says why. */
  isBlocked: boolean;
  dismissBlocked(): void;
  /** Where the conversation is open elsewhere, while the person decides. */
  places: readonly OpenConversation[] | null;
  takeOver(): void;
  forkInstead(): void;
  dismissPlaces(): void;
  /** Sessions whose check of where they are open is under way. */
  checking: ReadonlySet<string>;
}

/** `takeOver`: taking it up though it is open elsewhere. */
type Intent = 'continue' | 'takeOver' | 'fork';

const SESSION_ID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;

/**
 * What to paste in the account's Linux terminal to take a Linux-only conversation up: its folder
 * quoted for the shell (the path comes from Linux, so it may hold anything), and the session id
 * only when it is one.
 */
export function linuxResumeCommand(node: Pick<ConversationNode, 'session' | 'projectPath'>) {
  if (!node.session || !SESSION_ID.test(node.session)) return null;
  // biome-ignore lint/suspicious/noControlCharactersInRegex: a pasted line break would run early
  if (/[\u0000-\u001f\u007f]/.test(node.projectPath)) return null;
  return `cd '${node.projectPath.replaceAll("'", `'\\''`)}' && claude --resume ${node.session}`;
}

/** The account cannot take a conversation up until it starts. */
export function needsStart(view: InstanceView): boolean {
  const { kind } = view.status.state;
  return kind !== 'running' && kind !== 'starting';
}

/**
 * A tab that runs, or failed and says why with its own Retry, is shown as it is; so is one that
 * says that its conversation went on in Claude Desktop, has no record any more, or is in a folder
 * not connected yet, each with what can be done about it.
 */
function isShownAsIs(tab: TerminalTab): boolean {
  return tab.phase !== 'exited' || hasGoneToDesktop(tab) || recordRefusalOf(tab) !== null;
}

export function useSidebarOpen(view: InstanceView): SidebarOpen {
  const { t } = useTranslation();
  const client = useDaemon();
  const host = useHost();
  const sides = useBothSides(view);
  const awayOf = useAwayFolder(view.instance.id);
  const navigate = useNavigate();
  const { slot } = view.instance;
  const cantStart = useCantStart(view) !== undefined;
  const [isBlocked, setBlocked] = useState(false);
  // It can by now, as with its disk back: there is nothing left to say.
  if (isBlocked && !cantStart) setBlocked(false);
  const [asking, setAsking] = useState<{
    node: ConversationNode;
    places: readonly OpenConversation[];
  } | null>(null);
  const [checking, setChecking] = useState<ReadonlySet<string>>(() => new Set());
  // Each session is checked once at a time; others go on meanwhile.
  const inFlight = useRef(new Set<string>());
  // The conversation chosen last, whose check may be under way, and the tab on screen then.
  const chosen = useRef<{ session: string | null; screen: string | null }>({
    session: null,
    screen: null,
  });

  const onScreen = () => useTerminalStore.getState().active[slot] ?? null;
  const choose = (session: string | null) => {
    chosen.current = { session, screen: onScreen() };
  };

  const activate = (tabId: string) => {
    useTerminalStore.getState().activateTab(slot, tabId);
    choose(null);
  };

  /** While `session` was checked, the person went on to something else, which stays on screen. */
  const hasMovedOn = (session: string) => {
    const { session: last, screen } = chosen.current;
    if (last !== session) return true;
    // A tab closed meanwhile gave its place to another by itself.
    const isClosed = screen !== null && !useTerminalStore.getState().tabs[screen];
    return onScreen() !== screen && !isClosed;
  };

  /** The session taking the conversation up writes on in. */
  const sessionOf = (node: ConversationNode) =>
    (node.tab ? endedSession(node.tab) : null) ?? node.session;

  /** `isBehind`: out of sight, behind what the person went on to. */
  const begin = (node: ConversationNode, intent: Intent, isBehind = false) => {
    const session = sessionOf(node);
    if (!session) return;
    const origin = document.activeElement;
    if (intent === 'fork' && node.tab) {
      duplicateConversation(node.tab.id, session);
      return;
    }
    const takesOver = intent === 'takeOver';
    // An ended tab is taken up again where it was.
    if (intent !== 'fork' && node.tab && !isLiveTab(node.tab)) {
      resumeConversation(node.tab.id, session, { takesOver, isBackground: isBehind });
      return;
    }
    const wasEmpty = onScreen() === null;
    const id = useTerminalStore.getState().openTab(slot, 'claude', node.projectPath, {
      chat: true,
      resume: session,
      ...(intent === 'fork' ? { fork: true } : {}),
      ...(takesOver ? { takesOver } : {}),
      ...(isBehind ? { isBackground: true } : {}),
    });
    // With nothing on screen it shows all the same, until the one chosen after it is checked.
    if (isBehind) {
      if (wasEmpty) chosen.current.screen = id;
    } else if (!isInListField()) requestTerminalFocus(id, origin);
  };

  const mark = (session: string, isChecking: boolean) => {
    if (isChecking) inFlight.current.add(session);
    else inFlight.current.delete(session);
    setChecking(new Set(inFlight.current));
  };

  /** Taking it up: not while it is open somewhere else, unless the person says so. */
  const proceed = async (node: ConversationNode, intent: Intent) => {
    if (intent === 'fork') {
      begin(node, intent);
      return;
    }
    const session = sessionOf(node);
    if (!session) return;
    choose(session);
    if (inFlight.current.has(session)) return;
    mark(session, true);
    const places = await openPlacesFor(client, view.instance.id, session, node.tab);
    mark(session, false);
    const isBehind = hasMovedOn(session);
    // A tab may have taken it up meanwhile.
    const held = accountTabHolding(slot, session);
    if (held) {
      if (!isBehind) activate(held);
    } else if (places.length === 0) begin(node, intent, isBehind);
    // Asked over another conversation, the question would seem to be about that one.
    else if (!isBehind) setAsking({ node, places });
  };

  const sayLinuxOnly = (node: ConversationNode) => {
    const away = awayOf(node.projectPath);
    if (away) {
      showToast({
        title: away.title,
        description: away.hint,
        action: {
          label: t('errorAction.openFolders'),
          onAction: () => void navigate({ to: '/folders' }),
        },
      });
      return;
    }
    const command = linuxResumeCommand(node);
    showToast({
      title: t('sidebar.linuxOnly.title'),
      description: t('sidebar.linuxOnly.body'),
      ...(command
        ? {
            action: {
              label: t('sidebar.linuxOnly.copy'),
              onAction: () => void host.copyText(command),
            },
          }
        : {}),
    });
  };

  const request = async (node: ConversationNode, intent: Intent) => {
    const session = sessionOf(node);
    if (!session) {
      if (node.tab) activate(node.tab.id);
      return;
    }
    // The same conversation never runs in two tabs: one that runs it comes on screen.
    const held = intent === 'continue' ? accountTabHolding(slot, session) : null;
    if (held) {
      activate(held);
      return;
    }
    // Claude Desktop is being handed it: nothing here writes in it until that answered.
    if (intent === 'continue' && moveOf(view.instance.id, session)?.step.kind === 'handing') {
      if (node.tab) activate(node.tab.id);
      return;
    }
    if (node.isLinuxOnly) {
      sayLinuxOnly(node);
      return;
    }
    if (cantStart && needsStart(view)) {
      setBlocked(true);
      return;
    }
    // Taking it up opens a tab, which starts the account: beside an open 桌面版, the person hears
    // about that first.
    let taken = Promise.resolve();
    sides.beforeTab(() => {
      taken = proceed(node, intent);
    });
    await taken;
  };

  /** The task in its conversation's tasks panel; a conversation no tab holds is taken up first. */
  const showChatTask = (node: ChatTaskNode | ChatTasksMoreNode) => {
    const task = node.kind === 'chatTask' ? node.task.id : null;
    const session = node.source.kind === 'daemon' ? node.source.session : node.holder.session;
    const tab =
      node.source.kind === 'tab'
        ? node.source.tab
        : session
          ? accountTabHolding(slot, session)
          : null;
    if (tab) {
      activate(tab);
      revealTask(tab, task);
      return;
    }
    if (!session) return;
    revealWhenHeld(slot, session, task);
    void request(node.holder, 'continue');
  };

  return {
    open: async (node) => {
      if (node.kind === 'chatTask' || node.kind === 'chatTasksMore') showChatTask(node);
      else if (node.tab && (node.kind === 'shell' || isShownAsIs(node.tab))) {
        activate(node.tab.id);
      } else if (node.tab && needsStart(view) && node.tab.id !== onScreen()) {
        // Where it stopped is there to read, with its own 「繼續」, before the account starts.
        activate(node.tab.id);
      } else if (node.kind === 'conversation') await request(node, 'continue');
    },
    resume: (node) => void request(node, 'continue'),
    fork: (node) => void request(node, 'fork'),
    isBlocked,
    dismissBlocked: () => setBlocked(false),
    places: asking?.places ?? null,
    takeOver: () => {
      if (asking) begin(asking.node, 'takeOver');
      setAsking(null);
    },
    forkInstead: () => {
      if (asking) begin(asking.node, 'fork');
      setAsking(null);
    },
    dismissPlaces: () => setAsking(null),
    checking,
  };
}
