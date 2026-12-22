// Why a conversation did not go to Claude Desktop, in words of its own where the way on is not
// the error catalog's.
import type { TFunction } from 'i18next';
import type { ErrorText } from '@/i18n/errorText';
import type { ApiError, DesktopAnswer } from '@/ipc/types';
import type { MoveProblem } from './moves';

export type ProblemName =
  | Exclude<DesktopAnswer, 'opened'>
  | 'thisComputer'
  | 'account'
  | 'running'
  | 'unsure'
  | 'starting'
  | 'crew'
  | 'plugin';

/** `isFault`: something broke, rather than something the person does or waits for first. */
const TRAITS: Record<ProblemName, { canRetry: boolean; isFault: boolean }> = {
  notSignedIn: { canRetry: true, isFault: false },
  signInExpired: { canRetry: true, isFault: false },
  refused: { canRetry: true, isFault: false },
  noRecord: { canRetry: false, isFault: true },
  atWork: { canRetry: true, isFault: false },
  declined: { canRetry: false, isFault: false },
  failed: { canRetry: true, isFault: true },
  closed: { canRetry: true, isFault: false },
  // It may well have opened: handing it over again would only add to what is asked there.
  silent: { canRetry: false, isFault: false },
  thisComputer: { canRetry: true, isFault: false },
  account: { canRetry: true, isFault: false },
  running: { canRetry: true, isFault: false },
  unsure: { canRetry: true, isFault: false },
  starting: { canRetry: true, isFault: false },
  crew: { canRetry: false, isFault: false },
  plugin: { canRetry: true, isFault: false },
};

export interface NamedProblem {
  name: ProblemName;
  /** The other account that has it open. */
  account: string;
  canRetry: boolean;
  isFault: boolean;
}

/** An error in the catalog's words, under a title that says what it kept from happening. */
export interface OtherProblem {
  name: null;
  title: 'opening' | 'other';
  error: ApiError;
}

const named = (name: ProblemName, account = ''): NamedProblem => ({
  name,
  account,
  ...TRAITS[name],
});

/** The daemon's refusals that have words of their own. */
function refusedAs(error: ApiError): ProblemName | null {
  const { place, reason } = error.params ?? {};
  if (error.code === 'conversation_in_use') {
    return place === 'thisComputer' || place === 'account' ? place : 'running';
  }
  if (error.code === 'guest_unreachable' && place !== undefined) return 'unsure';
  // Just up, it does not know yet which conversations are the crew's.
  if (error.code === 'busy') return 'starting';
  if (error.code !== 'invalid_request') return null;
  return reason === 'crew' || reason === 'plugin' ? reason : null;
}

export function readProblem(problem: MoveProblem): NamedProblem | OtherProblem {
  switch (problem.kind) {
    case 'answer':
      return named(problem.answer);
    case 'opening':
      return { name: null, title: 'opening', error: problem.error };
    case 'refused': {
      const name = refusedAs(problem.error);
      return name
        ? named(name, problem.error.params?.name)
        : { name: null, title: 'other', error: problem.error };
    }
  }
}

export function namedText({ name, account }: NamedProblem, t: TFunction): ErrorText {
  return {
    title: t(`continueInDesktop.problem.${name}.title`, { name: account }),
    hint: t(`continueInDesktop.problem.${name}.hint`),
  };
}

/** The whole of it as a toast has room for; `describe` words an error of the catalog's. */
export function problemText(
  problem: MoveProblem,
  t: TFunction,
  describe: (error: ApiError) => ErrorText,
): ErrorText {
  const read = readProblem(problem);
  if (read.name !== null) return namedText(read, t);
  const { title, hint } = describe(read.error);
  return {
    title: t(`continueInDesktop.problem.${read.title}`),
    hint: hint ? t('continueInDesktop.problem.reason', { title, hint }) : title,
  };
}
