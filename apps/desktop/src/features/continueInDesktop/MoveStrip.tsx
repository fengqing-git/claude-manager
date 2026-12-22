import { Clock } from 'lucide-react';
import { useEffect, useSyncExternalStore } from 'react';
import { useTranslation } from 'react-i18next';
import { useShallow } from 'zustand/react/shallow';
import { desktopStatusesOf } from '@/features/accounts/desktop/desktopStatuses';
import { desktopStatusText } from '@/features/accounts/desktop/desktopText';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { focusMessageBox } from '@/features/claudeChat/kit/messageBox';
import { endedSession } from '@/features/claudeChat/ownSession';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { focusTerminal } from '@/features/terminal/terminalRegistry';
import type { TerminalTab } from '@/features/terminal/terminalStore';
import { useHost } from '@/ipc/DaemonProvider';
import { desktopAppFor } from '@/ipc/desktopApp';
import type { InstanceView } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { InlineError } from '@/ui/InlineError';
import { Spinner } from '@/ui/Spinner';
import styles from './MoveStrip.module.css';
import { dismissMove, moveNow } from './moveFlow';
import { type Move, type MoveProblem, type MoveStep, stripShown, useMoves } from './moves';
import { namedText, readProblem } from './problems';
import { useContinueInDesktop } from './useContinueInDesktop';
import { useIsSlow } from './useIsSlow';

export interface MoveStripProps {
  view: InstanceView;
  /** The tab on screen in the account. */
  tab: TerminalTab | null;
}

/**
 * Under the card: the account's conversations on their way to Claude Desktop, and why one did
 * not get there. One the tab on screen held says itself that it is being handed over.
 */
export function MoveStrip({ view, tab }: MoveStripProps) {
  const { id } = view.instance;
  const { start } = useContinueInDesktop(view);
  const [ended, session] = useOnScreen(tab);
  const moves = useMoves(
    useShallow((state) =>
      Object.values(state.moves).filter(
        ({ instance, step, session: moving }) =>
          instance === id &&
          step.kind !== 'asking' &&
          !(step.kind === 'handing' && moving === ended),
      ),
    ),
  );
  useEffect(() => stripShown(id), [id]);
  if (moves.length === 0) return null;
  /** The button that was pressed goes away: the keyboard goes back to the conversation. */
  const press = (act: () => void) => () => {
    act();
    if (tab) focusConversation(tab);
  };
  return (
    <div className={styles.strip}>
      {moves.map((move) => {
        const about = move.session === session ? null : move.title;
        const { step } = move;
        const onDismiss = press(() => dismissMove(move.key));
        return step.kind === 'failed' ? (
          <Failed
            key={move.key}
            view={view}
            problem={step.problem}
            about={about}
            onRetry={press(() => start(move.session, move.title))}
            onDismiss={onDismiss}
          />
        ) : (
          <UnderWay
            key={move.key}
            move={move}
            step={step}
            about={about}
            onNow={press(() => moveNow(move.key))}
            onCancel={onDismiss}
          />
        );
      })}
    </div>
  );
}

function focusConversation(tab: TerminalTab): void {
  const isChat = tab.phase === 'ready' && useChatStore.getState().chats[tab.id]?.pane === 'chat';
  if (isChat) focusMessageBox(tab.id);
  else focusTerminal(tab.id);
}

/** The conversation the tab's `claude` left as it ended, and the one the tab shows either way. */
function useOnScreen(tab: TerminalTab | null): [ended: string | null, shown: string | null] {
  const session = useChatStore((state) => (tab ? state.chats[tab.id]?.sessionId : null) ?? null);
  const ended = tab ? endedSession(tab) : null;
  return [ended, ended ?? session ?? (tab?.fork ? null : (tab?.resume ?? null))];
}

function UnderWay({
  move,
  step,
  about,
  onNow,
  onCancel,
}: {
  move: Move;
  step: Exclude<MoveStep, { kind: 'failed' }>;
  /** Which conversation, unless it is the one on screen. */
  about: string | null;
  onNow: () => void;
  onCancel: () => void;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const statuses = desktopStatusesOf(desktopAppFor(useHost()));
  const status = useSyncExternalStore(statuses.subscribe, () => statuses.get(move.instance));
  const isSlow = useIsSlow(step.kind === 'handing');
  const opening = step.kind === 'opening' ? desktopStatusText(status, t, format.bytes) : null;
  const label =
    step.kind === 'waiting'
      ? t(`continueInDesktop.waiting.${step.work}`)
      : step.kind === 'handing'
        ? t('continueInDesktop.handing')
        : (opening?.label ?? t('desktopApp.states.opening'));
  return (
    <div className={styles.row}>
      <span className={styles.icon} aria-hidden="true">
        {step.kind === 'waiting' ? <Clock /> : <Spinner />}
      </span>
      <div className={styles.words}>
        <p className={styles.label}>
          <span role="status">{label}</span>
          {opening?.amount && <span className={styles.amount}>{opening.amount}</span>}
        </p>
        {isSlow && <p className={styles.hint}>{t('continueInDesktop.slow')}</p>}
        {about && <p className={styles.about}>{about}</p>}
      </div>
      <div className={styles.actions}>
        {step.kind === 'waiting' && (
          <Button size="small" onPress={onNow}>
            {t('continueInDesktop.now')}
          </Button>
        )}
        {step.kind !== 'handing' && (
          <Button size="small" variant="plain" onPress={onCancel}>
            {t('common.cancel')}
          </Button>
        )}
      </div>
    </div>
  );
}

function Failed({
  view,
  problem,
  about,
  onRetry,
  onDismiss,
}: {
  view: InstanceView;
  problem: MoveProblem;
  about: string | null;
  onRetry: () => void;
  onDismiss: () => void;
}) {
  const { t } = useTranslation();
  const read = readProblem(problem);
  if (read.name === null) {
    return (
      <div role="alert" className={styles.failed}>
        {about && <p className={styles.about}>{about}</p>}
        <ErrorNotice
          error={read.error}
          instanceId={view.instance.id}
          title={t(`continueInDesktop.problem.${read.title}`)}
          extraActions={[
            { id: 'retryMove', label: t('common.retry'), onPress: onRetry },
            { id: 'dismissMove', label: t('common.dismiss'), onPress: onDismiss },
          ]}
        />
      </div>
    );
  }
  const text = namedText(read, t);
  return (
    <div role="alert" className={styles.failed}>
      {about && <p className={styles.about}>{about}</p>}
      <InlineError
        title={text.title}
        hint={text.hint}
        tone={read.isFault ? 'danger' : 'warn'}
        actions={
          <>
            <Button size="small" onPress={onDismiss}>
              {t('common.dismiss')}
            </Button>
            {read.canRetry && (
              <Button size="small" variant="primary" onPress={onRetry}>
                {t('common.retry')}
              </Button>
            )}
          </>
        }
      />
    </div>
  );
}
