// An account's Antigravity in words.
import type { TFunction } from 'i18next';
import { describeAccountError } from '@/features/accounts/hiddenProxy';
import { joinNames } from '@/features/accounts/settings/useNames';
import { providerName, providersOf } from '@/features/claudeChat/provider';
import { signInKindText } from '@/features/engines/engineText';
import { currentLanguage } from '@/i18n';
import type { ApiError, InstanceView, ProviderProblem, ProviderSignIn } from '@/ipc/types';
import type { StatusTone } from '@/ui/StatusDot';
import {
  AGY,
  type AgyStage,
  agyProblem,
  agyStage,
  agyStatusOf,
  isComingUp,
  isSignedIn,
  ownHost,
} from './agyModel';

/** Whose sign-in it is, or was; a key names nobody. Null where there is none. */
export function agyWho(t: TFunction, signIn: ProviderSignIn): string | null {
  switch (signIn.kind) {
    case 'apiKey':
      return signInKindText(t, 'api');
    case 'account':
    case 'ended':
      return signIn.email ?? t('agy.account.who.unnamed');
    default:
      return null;
  }
}

/** What else is known of the sign-in: the plan as Google names it, or whom a key goes to. */
export function agyWay(signIn: ProviderSignIn): string | undefined {
  if (signIn.kind === 'account') return signIn.plan;
  return signIn.kind === 'apiKey' ? signIn.host : undefined;
}

/** The names of the agents it has beside this one, whom nothing about it concerns. */
function besideAgy({ instance }: Pick<InstanceView, 'instance'>): readonly string[] {
  return providersOf(instance)
    .filter((provider) => provider !== AGY)
    .map(providerName);
}

/** That the others go on as they are, said by `key`; nothing in an account with this one alone. */
export function othersText(
  t: TFunction,
  view: InstanceView,
  key: 'agy.account.setup.meanwhile' | 'agy.account.notice.othersFine',
): string | undefined {
  const others = besideAgy(view);
  return others.length > 0 ? t(key, { others: joinNames(t, others) }) : undefined;
}

type Problem = Exclude<ProviderProblem, { kind: 'unknown' }>;

const PROBLEM_TONES: Record<Problem['kind'], StatusTone> = {
  suspended: 'danger',
  keyRefused: 'warn',
  settingsBroken: 'warn',
};

/** Google is named only for what Google said, not for whose address the key goes to instead. */
function saidOf(view: InstanceView, kind: Problem['kind']): Problem['kind'] | 'suspendedByHost' {
  return kind === 'suspended' && ownHost(view) ? 'suspendedByHost' : kind;
}

/** What keeps it from working, in two or three words. */
export function agyProblemState(
  t: TFunction,
  view: InstanceView,
): { text: string; tone: StatusTone } | null {
  const problem = agyProblem(view);
  return (
    problem && {
      text: t(`agy.account.state.${saidOf(view, problem.kind)}`),
      tone: PROBLEM_TONES[problem.kind],
    }
  );
}

export interface AgyStanding {
  title: string;
  detail?: string;
  /** Beside who it is, for a sign-in that names somebody. */
  state?: { text: string; tone: StatusTone };
}

/** How the account's Antigravity stands: what matters first, then what it runs on. */
export function agyStanding(t: TFunction, view: InstanceView, isUnderWay: boolean): AgyStanding {
  const stage: AgyStage = agyStage(view);
  const { version, signIn } = agyStatusOf(view);
  const versionText = version ? t('agy.account.version', { version }) : undefined;
  const wayAndVersion = [agyWay(signIn), versionText].filter(Boolean).join(' · ') || undefined;
  switch (stage) {
    case 'none':
    case 'failed':
      return { title: t('agy.account.setup.waiting') };
    case 'waiting':
      if (isComingUp(view)) {
        return {
          title: t('agy.account.setup.preparing'),
          detail: othersText(t, view, 'agy.account.setup.meanwhile'),
        };
      }
      return signIn.kind === 'leftBehind'
        ? {
            title: t('agy.account.state.leftBehind'),
            detail: t('agy.account.setup.thenSignIn'),
          }
        : { title: t('agy.account.setup.waiting'), detail: t('agy.account.setup.nextStart') };
    case 'installing':
      return {
        title: t('agy.account.setup.installing'),
        detail: othersText(t, view, 'agy.account.setup.meanwhile'),
      };
    case 'down':
      return {
        title: agyWho(t, signIn) ?? t('agy.account.setup.installed'),
        detail: wayAndVersion,
      };
    case 'signedOut':
    case 'unsure':
      return {
        title: t(`agy.account.state.${isUnderWay ? 'signingIn' : stage}`),
        detail: versionText,
      };
    case 'leftBehind':
      return {
        title: t(`agy.account.state.${isUnderWay ? 'signingIn' : stage}`),
        detail: [t('agy.account.leftBehind'), versionText].filter(Boolean).join(' · '),
      };
    case 'apiKey':
    case 'account':
    case 'ended':
      return {
        title: agyWho(t, signIn) ?? '',
        detail: wayAndVersion,
        state: signedInState(t, view, stage, isUnderWay),
      };
  }
}

function signedInState(
  t: TFunction,
  view: InstanceView,
  stage: AgyStage,
  isUnderWay: boolean,
): { text: string; tone: StatusTone } {
  if (isUnderWay) return { text: t('agy.account.state.signingIn'), tone: 'off' };
  if (!isSignedIn(stage)) return { text: t('agy.account.state.ended'), tone: 'warn' };
  return agyProblemState(t, view) ?? { text: t('agy.account.state.signedIn'), tone: 'ok' };
}

/** What the card says of an account whose Antigravity waits for the person; null: it does not. */
export function agyNoticeText(t: TFunction, view: InstanceView): string | null {
  const problem = agyProblem(view);
  const kind = agyStage(view) === 'ended' ? 'ended' : problem && saidOf(view, problem.kind);
  if (!kind) return null;
  const { name } = view.instance;
  const said = t(`agy.account.notice.${kind}`, { name, host: ownHost(view) ?? '' });
  const others = othersText(t, view, 'agy.account.notice.othersFine');
  return others ? `${said}${currentLanguage() === 'en' ? ' ' : ''}${others}` : said;
}

const GOOGLE_REASONS = ['code', 'slow', 'refused', 'browser'] as const;

/** Why signing in came to nothing, in a sentence; what is no fault of the sign-in's in its own. */
export function signInFailureText(t: TFunction, error: ApiError, view: InstanceView): string {
  const { code } = error;
  if (code === 'provider_sign_in_timed_out') return t('agy.account.signIn.why.timedOut');
  const reason = GOOGLE_REASONS.find((each) => each === error.params?.reason);
  if (code === 'provider_sign_in_failed' && reason) return t(`agy.account.signIn.why.${reason}`);
  const { title, hint } = describeAccountError(error, view, currentLanguage());
  return `${title}${currentLanguage() === 'en' ? '. ' : '。'}${hint}`;
}
