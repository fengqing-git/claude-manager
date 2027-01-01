import type { TFunction } from 'i18next';
import type { SignOut } from '@/features/accounts/settings/providers/SignOutDialog';
import type { ClaudeEngine, InstanceView } from '@/ipc/types';
import { cliSignInKind, enginesOf } from './engineModel';
import { engineWho } from './engineText';

/** Leaving one of the two sign-ins Claude's conversations work with; the other one stays. */
export function engineSignOut(t: TFunction, view: InstanceView, engine: ClaudeEngine): SignOut {
  const { id: instance } = view.instance;
  const engines = enginesOf(view.status);
  const email = engineWho(t, engines[engine]) ?? '';
  const isCli = engine === 'cli';
  if (isCli && cliSignInKind(engines)) {
    return {
      label: t('engine.action.signOutCli'),
      title: t('engine.revoke.titleCliKind'),
      body: t('engine.revoke.bodyCliKind'),
      send: (client) => client.call('engine.signOut', { instance, engine }),
    };
  }
  return {
    label: t(isCli ? 'engine.action.signOutCli' : 'engine.action.revoke'),
    title: t(isCli ? 'engine.revoke.titleCli' : 'engine.revoke.titleDesktop', { email }),
    body: t(isCli ? 'engine.revoke.bodyCli' : 'engine.revoke.bodyDesktop'),
    send: (client) => client.call('engine.signOut', { instance, engine }),
  };
}
