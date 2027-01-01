// `chat.start` of a conversation with an agent the daemon is linked with, in the preview: whom a
// start is with, as the daemon settles it (`chat/provider.rs`), and the link, which is all that
// runs in the tab's host. There is no terminal, ever.
import {
  type ProvidersOfAccount,
  providerName,
  providerOf,
  providersOf,
} from '@/features/claudeChat/provider';
import type { ApiError, Provider, StartChat } from '@/gen/proto';
import type { ChatWatchHandlers } from '../../client';
import { agyOffer } from '../agy/models';
import type { MockRuntime } from '../runtime';
import { agyControls } from './agyModels';
import { CODEX_MODES, codexControls } from './codexModels';
import type { TabChat } from './tabChat';
import type { StartDeps } from './tabStart';

/** Refuses what is asked with whom the account does not have. */
export function requireProvider(
  runtime: MockRuntime,
  account: ProvidersOfAccount,
  provider: Provider,
): void {
  if (providersOf(account).includes(provider)) return;
  const name = providerName(provider);
  runtime.fail('provider_missing', `the account does not have ${name}`, { provider: name });
}

/** Refuses a start that says another provider than its host's, or takes up another's conversation. */
export function checkProvider(
  { runtime, hosts, savedProvider }: StartDeps,
  start: StartChat,
): void {
  const own = hosts.providerOf(start.host as string);
  const named = start.provider ? providerOf(start.provider) : null;
  const saved = start.resume ? savedProvider(start.resume.session) : null;
  if (named && saved && named !== saved) {
    const name = providerName(saved);
    runtime.fail('invalid_request', `the conversation is with ${name}, and stays with it`, {
      reason: 'other_provider',
      field: 'provider',
    });
  }
  if ((saved ?? named ?? own) !== own) {
    const name = providerName(own);
    runtime.fail('conflict', `the chat host was made for a conversation with ${name}`);
  }
  requireProvider(runtime, runtime.findInstance(start.instance).instance, own);
  if (own === 'codex' && start.mode && !CODEX_MODES.includes(start.mode)) {
    runtime.fail('invalid_request', 'the session does not offer that', { reason: 'notOffered' });
  }
}

/** Goes on once the account's agent is not being installed any more, however long that takes. */
function onceInstalled(
  runtime: MockRuntime,
  { provider, chat: { instance } }: TabChat,
  then: () => void,
): void {
  const isComing = () => {
    const { codex, providers } = runtime.findInstance(instance).status;
    const status =
      provider === 'codex' ? codex : providers?.find((one) => one.provider === provider);
    const setup = status?.setup.kind;
    return setup === 'waiting' || setup === 'installing';
  };
  if (!isComing()) {
    then();
    return;
  }
  const stop = runtime.subscribe(() => {
    if (isComing()) return;
    stop();
    then();
  });
}

/** Links the tab's host with its agent once the account has both; `ready` once messages go in. */
export function startLinked(
  { runtime, hosts, startAccount, agentRefusal, openCodex, claudeStarted }: StartDeps,
  tab: TabChat,
  start: StartChat,
  ready: (tab: TabChat) => void,
): void {
  const { instance } = tab.chat;
  const refuse = (error: ApiError) => hosts.endUnstarted(tab.host, error);
  const link = () => {
    if (tab.isOver) return;
    const isCodex = tab.provider === 'codex';
    const refusal = agentRefusal?.(tab.provider, instance) ?? (isCodex ? openCodex(start) : null);
    if (refusal) {
      refuse(refusal);
      return;
    }
    tab.claude = { type: () => {}, endWithAccount: () => hosts.endWithAccount(tab.host) };
    hosts.linking(tab.host);
    claudeStarted(tab);
    const { live } = runtime.options;
    runtime.schedule(live ? 600 : 100, () => hosts.linked(tab.host));
    runtime.schedule(live ? 1800 : 300, () => {
      if (!tab.isOver) ready(tab);
    });
  };
  if (tab.provider === 'antigravity') {
    const status = runtime.findInstance(instance).status.providers?.[0];
    tab.controls = agyControls(start, agyOffer(status?.signIn));
  } else tab.controls = codexControls(start);
  void startAccount(instance).then((failure) => {
    if (tab.isOver) return;
    if (failure) refuse(failure);
    else onceInstalled(runtime, tab, link);
  });
}

/** Every snapshot of a conversation says whom it is with; one of Claude's says nothing. */
export function sayingProvider(provider: Provider, handlers: ChatWatchHandlers): ChatWatchHandlers {
  if (provider === 'claude') return handlers;
  return {
    ...handlers,
    onOpened: (opened) =>
      handlers.onOpened(opened.kind === 'snapshot' ? { ...opened, provider } : opened),
  };
}
