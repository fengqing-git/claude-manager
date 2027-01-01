// What stands where an account somebody signed in to would: what a conversation works with all the
// same, and what an account has that none of its conversations can work with.
import type { DialogRequest } from '@/app/dialogs';
import { agyStatusOf } from '@/features/agyAccount/agyModel';
import { codexStatusOf } from '@/features/codexAccount/codexModel';
import {
  cliSignInKind,
  desktopSignInOf,
  enginesOf,
  isKeyDeclined,
  isSignedIn,
  resolveEngine,
  terminalSignInOf,
} from '@/features/engines/engineModel';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { ClaudeEngine, ClaudeEngines, InstanceId, InstanceView, Provider } from '@/ipc/types';
import { useChatStore } from '../chatStore';
import { useTabAccount } from '../tabAccount';
import { useTabProvider } from '../tabProvider';

/**
 * What the person set themselves, before which no sign-in goes: a key or a gateway, a long-lived
 * token, or a service the agent's own settings name.
 */
export type OwnKey = 'api' | 'token' | 'service';
/** Or a key it was signed in with, as an account would be: signing in again replaces it. */
export type KeyInUse = OwnKey | 'signedInKey';

const KEYS: Record<Provider, (view: InstanceView, choice?: ClaudeEngine) => KeyInUse | null> = {
  claude: ({ instance, status }, choice) => {
    const engines = enginesOf(status);
    if (resolveEngine(engines, choice, instance.engine) !== 'cli') return null;
    const kind = cliSignInKind(engines);
    return kind === undefined || kind === 'unsure' ? null : kind;
  },
  codex: (view) => {
    const { signIn } = codexStatusOf(view);
    if (signIn.kind !== 'signedIn' || !signIn.isKey) return null;
    return signIn.isOwnService ? 'service' : 'signedInKey';
  },
  antigravity: (view) => (agyStatusOf(view).signIn.kind === 'apiKey' ? 'signedInKey' : null),
};

/** The engine the tab's conversation runs with, else the one chosen for it. */
function useTabEngine(tabId: string | undefined): ClaudeEngine | undefined {
  const running = useChatStore((state) => (tabId ? state.chats[tabId]?.engine?.inUse : undefined));
  const chosen = useTerminalStore((state) => (tabId ? state.tabs[tabId]?.engine : undefined));
  return running ?? chosen;
}

/** What the tab's conversation works with in place of an account; null with one, or unknown. */
function useKeyInUse(tabId: string | undefined): KeyInUse | null {
  const provider = useTabProvider(tabId);
  const view = useTabAccount(tabId);
  const choice = useTabEngine(tabId);
  return view ? KEYS[provider](view, choice) : null;
}

export function useOwnKey(tabId: string | undefined): OwnKey | null {
  const key = useKeyInUse(tabId);
  return key === 'signedInKey' ? null : key;
}

/**
 * How the sign-in of the tab's Claude stands beside a key that the person declined; null where
 * there is no such key, or the conversation could not work with it.
 */
export function useDeclinedKey(tabId: string | undefined): 'ended' | 'signed_out' | null {
  const view = useTabAccount(tabId);
  const choice = useTabEngine(tabId);
  if (!view) return null;
  const engines = enginesOf(view.status);
  const isCli = resolveEngine(engines, choice, view.instance.engine) === 'cli';
  if (!isCli || !isKeyDeclined(engines)) return null;
  return isSignedIn(engines.cli) ? 'ended' : 'signed_out';
}

/** Paid for as it is used: there is no plan, and so no quota. A long-lived token is a plan's. */
export function usePaidByUse(tabId: string): boolean {
  const key = useKeyInUse(tabId);
  return key !== null && key !== 'token';
}

/**
 * Where nobody is signed in to `engine`: what the account has all the same and no conversation can
 * work with, an API of Claude Desktop's or what only a terminal's shell reads.
 */
export function outOfReach(
  engines: ClaudeEngines,
  engine: ClaudeEngine,
): 'api' | 'terminal' | null {
  if (isSignedIn(engines[engine])) return null;
  if (engine === 'cli' && terminalSignInOf(engines)) return 'terminal';
  return desktopSignInOf(engines) === 'api' ? 'api' : null;
}

/**
 * Where the person signs in to `engine`. While nobody is signed in to Claude Desktop there is
 * nothing to authorize: the account's settings have both sign-ins, and which one it works with.
 */
export function signInRequest(
  engines: ClaudeEngines,
  engine: ClaudeEngine,
  instanceId: InstanceId,
): DialogRequest {
  return engine === 'desktop' && !isSignedIn(engines.desktop)
    ? { kind: 'accountSettings', instanceId, section: 'general', field: 'claude' }
    : { kind: 'engineSignIn', instanceId, engine };
}
