import { CircleAlert, CirclePause, Hourglass } from 'lucide-react';
import { type ComponentType, useContext, useId } from 'react';
import { useTranslation } from 'react-i18next';
import { ServiceSays } from '@/features/agyAccount/AgyProblemNotice';
import { agyProblem, ownHost } from '@/features/agyAccount/agyModel';
import { appealPageFor } from '@/features/agyAccount/appealPage';
import { useAgyWaysOut } from '@/features/agyAccount/useAgyWaysOut';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { useInstanceBySlot } from '@/ipc/queries';
import type { InstanceView } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import type { ChatItem } from '../chatModel';
import { useHasReset } from '../limit/useLimit';
import { ReadOnlyContext } from '../stopped/readOnly';
import { useAgentName } from '../tabProvider';
import { useAgySignInAgain } from '../transcript/useAgySignInAgain';
import { useGoOn } from '../transcript/useGoOn';
import { FailureAction, FailureRow } from './FailureRow';
import type { NamedFailure, NamedFailureKind } from './namedFailure';

export interface NamedFailureRowProps {
  tabId?: string | undefined;
  item: Extract<ChatItem, { kind: 'notice' }>;
  failure: NamedFailure;
}

/** The account the tab is of, to look at; and to change, unless its conversation is only read. */
function useAccount(tabId: string | undefined) {
  const slot = useTerminalStore((state) => (tabId ? state.tabs[tabId]?.slot : undefined));
  const isReadOnly = useContext(ReadOnlyContext);
  const view = useInstanceBySlot(slot ?? -1);
  return { view, instance: isReadOnly ? undefined : view?.instance.id };
}

const hostOf = (view: InstanceView | undefined) => view && ownHost(view);

/** Going on from here, once nothing is in the way any more. */
function useGoOnLine(tabId: string | undefined, id: string) {
  const { t } = useTranslation();
  const line = useId();
  const going = useGoOn(tabId, id);
  return {
    ...going,
    hint: { id: line, words: t('chat.turnFailed.goOnHint') },
    action: (
      <FailureAction
        isMain
        isBusy={going.isAsked}
        describedBy={line}
        onPress={() => void going.goOn()}
      >
        {t('common.continue')}
      </FailureAction>
    ),
  };
}

/** Its key was refused, or its sign-in ended: another one right here, and then on from here. */
function SignInRow({ tabId, item, failure }: NamedFailureRowProps) {
  const { t } = useTranslation();
  const line = useId();
  const name = useAgentName(tabId);
  const onward = useGoOnLine(tabId, item.id);
  const again = useAgySignInAgain(tabId, onward.isLast);
  const host = hostOf(useAccount(tabId).view);
  const isReady = again?.isReady === true;
  const canGoOn = onward.isOffered && isReady;
  const asks = onward.isLast && again?.isNeeded === true;
  const isKey = failure.kind === 'key_refused';
  // The account may not know of it, or a relay may have refused only this once.
  const replaceKey = isKey && canGoOn ? again.replaceKey : null;
  const refused = host
    ? t('agy.chat.failed.keyRefusedBy', { host })
    : t('agy.chat.failed.keyRefused');
  const ofKey = isReady ? t('agy.chat.failed.keyWasRefused') : refused;
  const ofSignIn = t(isReady ? 'chat.turnFailed.signedIn' : 'chat.turnFailed.signIn', { name });
  const keyHint = isKey && !isReady ? { id: line, words: t('agy.account.problem.keyHint') } : null;
  return (
    <FailureRow
      itemId={item.id}
      tone="failed"
      glyph={CircleAlert}
      said={isKey ? ofKey : ofSignIn}
      hint={canGoOn ? onward.hint : keyHint}
      detail={item.detail}
    >
      {replaceKey && (
        <FailureAction onPress={replaceKey}>{t('agy.account.key.replace')}</FailureAction>
      )}
      {canGoOn && onward.action}
      {asks && (
        <FailureAction isMain onPress={() => again?.signIn()}>
          {t(isKey ? 'agy.account.key.replace' : 'chat.turnFailed.signInAgain')}
        </FailureAction>
      )}
    </FailureRow>
  );
}

/**
 * Whoever is signed in was switched off: in the service's own words, and how to object. Behind an
 * address of the account's own anybody may say so, which is neither Google's word nor its page.
 */
function SuspendedRow({ tabId, item, failure }: NamedFailureRowProps) {
  const { t } = useTranslation();
  const line = useId();
  const name = useAgentName(tabId);
  const { view, instance } = useAccount(tabId);
  const onward = useGoOnLine(tabId, item.id);
  const { tryAgain, isTrying, openAppeal } = useAgyWaysOut(instance);
  const isStill = view !== undefined && agyProblem(view)?.kind === 'suspended';
  const host = hostOf(view);
  const page = appealPageFor(host, failure.page);
  const account = view?.instance.name ?? '';
  const said = () => {
    if (!host) return t('agy.chat.failed.suspended', { name, account });
    return isStill
      ? t('agy.chat.failed.suspendedByHost', { host })
      : t('agy.chat.failed.wasSuspended', { name, account });
  };
  const isAsked = onward.isLast && isStill && instance !== undefined;
  return (
    <FailureRow
      itemId={item.id}
      tone="failed"
      glyph={CircleAlert}
      said={said()}
      hint={
        isStill || !onward.isOffered
          ? {
              id: line,
              words: (
                <>
                  <ServiceSays words={item.detail} by={host ? (isStill ? host : null) : 'google'} />
                  {!host && t('agy.account.problem.appealOnce')}
                  {host && isStill && t('agy.account.problem.untilBack')}
                </>
              ),
            }
          : onward.hint
      }
    >
      {isAsked && (
        <>
          <FailureAction isMain={page === null} isBusy={isTrying} onPress={tryAgain}>
            {t('agy.account.problem.back')}
          </FailureAction>
          {page !== null && (
            <FailureAction isMain describedBy={line} onPress={() => openAppeal(page)}>
              {t('agy.account.problem.appeal')}
            </FailureAction>
          )}
        </>
      )}
      {!isStill && onward.isOffered && onward.action}
    </FailureRow>
  );
}

/** Its quota is used up: whose, and when there is some again. That is all there is to do about it. */
function QuotaRow({ tabId, item, failure }: NamedFailureRowProps) {
  const { t } = useTranslation();
  const format = useFormat();
  const name = useAgentName(tabId);
  const onward = useGoOnLine(tabId, item.id);
  const limit = item.limit ?? null;
  const isBack = useHasReset(limit);
  const used = () => {
    if (failure.group === null) return t('chat.limit.named.other', { name });
    return failure.group === 'gemini'
      ? t('agy.chat.failed.quotaOf', { group: t('agy.account.usage.gemini') })
      : t('agy.chat.failed.quotaOfOthers');
  };
  const at = limit?.resetsAt ?? null;
  const when = () => {
    if (at === null) return t('agy.chat.failed.quotaUnknown', { used: used() });
    if (isBack) return t('agy.chat.failed.quotaBack', { used: used() });
    return t('chat.limit.until', { used: used(), time: format.clock(at) });
  };
  const canGoOn = onward.isOffered && (isBack || at === null);
  return (
    <FailureRow
      itemId={item.id}
      tone="limit"
      glyph={Hourglass}
      said={when()}
      hint={canGoOn ? onward.hint : null}
      detail={item.detail}
    >
      {canGoOn && onward.action}
    </FailureRow>
  );
}

/** The service's answers made no sense, and the turn was stopped for the person's sake. */
function UnreadableRow({ tabId, item }: NamedFailureRowProps) {
  const { t } = useTranslation();
  const line = useId();
  const onward = useGoOnLine(tabId, item.id);
  const host = hostOf(useAccount(tabId).view);
  return (
    <FailureRow
      itemId={item.id}
      tone="failed"
      glyph={CirclePause}
      said={t('agy.chat.failed.unreadable')}
      hint={{
        id: line,
        words: host
          ? t('agy.chat.failed.unreadableHintAt', { host })
          : t('agy.chat.failed.unreadableHint'),
      }}
    >
      {onward.isOffered && (
        <FailureAction
          isBusy={onward.isAsked}
          describedBy={line}
          onPress={() => void onward.goOn()}
        >
          {t('common.continue')}
        </FailureAction>
      )}
    </FailureRow>
  );
}

const ROWS: Readonly<Record<NamedFailureKind, ComponentType<NamedFailureRowProps>>> = {
  suspended: SuspendedRow,
  key_refused: SignInRow,
  signed_out: SignInRow,
  usage_limit: QuotaRow,
  kept_retrying: UnreadableRow,
};

/** A turn that failed for a cause its engine names: what it means, and the way on. */
export function NamedFailureRow(props: NamedFailureRowProps) {
  const Row = ROWS[props.failure.kind];
  return <Row {...props} />;
}
