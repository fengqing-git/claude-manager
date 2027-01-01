// Which agents of an account are paid by use: with an API there is no plan, and so no quota.
import { agyStatusOf } from '@/features/agyAccount/agyModel';
import { codexStatusOf } from '@/features/codexAccount/codexModel';
import { cliSignInKind, enginesOf, resolveEngine } from '@/features/engines/engineModel';
import type { InstanceView, Provider } from '@/ipc/types';

const PAID_BY_USE: Record<Provider, (view: InstanceView) => boolean> = {
  claude: ({ instance, status }) => {
    const engines = enginesOf(status);
    const worksWithCli =
      engines.isOneSignIn === true || resolveEngine(engines, undefined, instance.engine) === 'cli';
    return worksWithCli && cliSignInKind(engines) === 'api';
  },
  codex: (view) => {
    const { signIn } = codexStatusOf(view);
    return signIn.kind === 'signedIn' && signIn.isKey;
  },
  antigravity: (view) => agyStatusOf(view).signIn.kind === 'apiKey',
};

/**
 * Whether what `provider` does in the account is paid by use. What was read of its quota before is
 * then of an account that was signed in earlier. A long-lived token is a plan's.
 */
export function isPaidByUse(view: InstanceView, provider: Provider): boolean {
  return PAID_BY_USE[provider](view);
}
