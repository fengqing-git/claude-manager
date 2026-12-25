import type { TFunction } from 'i18next';
import type { FixProxy } from '@/features/errors/useProxyFix';
import type { ClaudeEngine, EngineAuthorizationState, InstanceView } from '@/ipc/types';
import type { ToastMessage } from '@/ui/Toast';
import { enginesOf, resolveEngine } from '../engineModel';
import { failureText, wrongAccountText } from '../engineText';

/** Its conversations go on with the CLI all the same, where another account is signed in. */
function staysWithCli({ instance, status }: InstanceView, engine: ClaudeEngine): boolean {
  const engines = enginesOf(status);
  if (engine === 'cli' || engines.isOneSignIn) return false;
  return resolveEngine(engines, undefined, instance.engine) === 'cli';
}

/**
 * How authorizing an account's `engine` ended, for where nothing else on screen says it: whoever
 * really agreed is named, or else the account. Null for one that was given up or ran out of time,
 * as nobody agreed.
 */
export function outcomeToast(
  t: TFunction,
  view: InstanceView,
  engine: ClaudeEngine,
  state: EngineAuthorizationState,
  onAgain: () => void,
  fixOf: FixProxy,
): ToastMessage | null {
  const action = { label: t('engine.auth.again'), onAction: onAgain };
  switch (state.kind) {
    case 'done': {
      const { email } = state;
      const { name } = view.instance;
      const words = staysWithCli(view, engine) ? 'engine.offer.doneAside' : 'engine.offer.done';
      return {
        title: t('engine.auth.done'),
        description: email && t(words, { name, email }),
        tone: 'success',
      };
    }
    case 'wrong_account':
      return {
        title: t('engine.auth.wrong'),
        description: wrongAccountText(t, state),
        tone: 'warn',
        action,
      };
    case 'failed':
      return {
        title: t('engine.offer.failed', { name: view.instance.name }),
        description: failureText(t, engine, state.error, view),
        tone: 'error',
        action: fixOf(state.error, view.instance.id) ?? action,
      };
    default:
      return null;
  }
}
