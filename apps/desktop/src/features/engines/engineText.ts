// How an engine stands, and how signing in to it goes, in words.
import type { TFunction } from 'i18next';
import { describeAccountError } from '@/features/accounts/hiddenProxy';
import { currentLanguage } from '@/i18n';
import type {
  ApiError,
  ClaudeEngine,
  ClaudeEngineState,
  ClaudeEngines,
  InstanceView,
} from '@/ipc/types';
import type { StatusTone } from '@/ui/StatusDot';
import { refusedBlock } from './engineRefusal';

export interface EngineStateText {
  text: string;
  tone: StatusTone;
}

export function engineStateText(
  t: TFunction,
  engines: ClaudeEngines,
  engine: ClaudeEngine,
): EngineStateText {
  const { state } = engines[engine];
  switch (state) {
    case 'ready':
      if (engine === 'cli') return { text: t('engine.state.ready'), tone: 'ok' };
      return {
        text: t(engines.isOneSignIn ? 'engine.state.sameAsCli' : 'engine.state.authorized'),
        tone: 'ok',
      };
    case 'needs_authorization':
      return { text: t('engine.state.needsAuthorization'), tone: 'warn' };
    case 'ended':
      return { text: t('engine.state.ended'), tone: 'warn' };
    case 'signed_out':
      return { text: t('engine.state.signedOut'), tone: 'off' };
  }
}

/**
 * What signing in is called while it runs. `isUnnamed`: an account's conversations are to use
 * what somebody just signed in to Claude Desktop with, and only the official page knows whom.
 */
export function signInTitle(
  t: TFunction,
  engine: ClaudeEngine,
  name: string,
  isUnnamed: boolean,
): string {
  if (engine === 'desktop') return t('engine.auth.titleDesktop');
  return isUnnamed ? t('engine.auth.titleUnnamed', { name }) : t('engine.auth.titleCli');
}

/** Why signing in to an account's engine failed, and what helps. */
export function failureText(
  t: TFunction,
  engine: ClaudeEngine,
  error: ApiError,
  view: InstanceView | undefined,
): string {
  const block = engine === 'desktop' ? refusedBlock(error) : null;
  const { title, hint } = block
    ? {
        title: t(`engine.need.blocked.${block}.title`),
        hint: t(`engine.need.blocked.${block}.body`),
      }
    : describeAccountError(error, view, currentLanguage());
  const stop = currentLanguage() === 'en' ? '. ' : '。';
  return `${title}${stop}${hint}`;
}

/** Who agreed instead of Claude Desktop's account; that sign-in is gone again. */
export function wrongAccountText(
  t: TFunction,
  { got, expected }: { got?: string; expected: string },
): string {
  return got
    ? t('engine.auth.wrongBody', { got, expected })
    : t('engine.auth.wrongBodyUnknown', { expected });
}

/** Whose sign-in it is; a key or a token names nobody. */
export function engineWho(t: TFunction, { state, email }: ClaudeEngineState): string | null {
  if (state === 'signed_out') return null;
  return email ?? t('engine.noEmail');
}
