// How an engine stands, in words.
import type { TFunction } from 'i18next';
import type { ClaudeEngine, ClaudeEngineState, ClaudeEngines } from '@/ipc/types';
import type { StatusTone } from '@/ui/StatusDot';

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

/** Whose sign-in it is; a key or a token names nobody. */
export function engineWho(t: TFunction, { state, email }: ClaudeEngineState): string | null {
  if (state === 'signed_out') return null;
  return email ?? t('engine.noEmail');
}
