import { useContext } from 'react';
import { useTranslation } from 'react-i18next';
import { Spinner } from '@/ui/Spinner';
import type { AwaitedProblem } from '../history/useAwaitedPast';
import { useRetry } from '../history/useRetry';
import { EndedPast, ReadTab } from '../stopped/EndedPast';
import type { PastProblem } from '../viewer/viewerTypes';
import styles from './EarlierRow.module.css';

const NOTES = {
  waiting: 'chat.history.past.waitingDetail',
  unread: 'chat.history.resumeFailed',
  nothing: 'chat.history.past.nothing',
} as const satisfies Record<AwaitedProblem, string>;

interface EarlierRowProps<Problem> {
  problem: Problem | null;
  isLoading: boolean;
  onShow: () => void;
}

/** Above the first row drawn, the way to what came before it; when that did not come, why. */
export function EarlierRow({ problem, ...rest }: EarlierRowProps<PastProblem>) {
  const tabId = useContext(ReadTab);
  // Nothing to press: only the conversation going on brings it.
  if (problem === 'ended') {
    return (
      <p className={styles.note}>
        <EndedPast tabId={tabId} />
      </p>
    );
  }
  return <EarlierButton {...rest} problem={problem} />;
}

function EarlierButton({ problem, isLoading, onShow }: EarlierRowProps<AwaitedProblem>) {
  const { t } = useTranslation();
  const { isSlow, isPending, retry } = useRetry(isLoading, onShow);
  const isBusy = problem ? isPending : isSlow;
  const idle = problem ? 'chat.history.past.retry' : 'chat.history.showEarlier';
  return (
    <>
      {problem && (
        <div className={styles.note} role="status">
          {t(NOTES[problem])}
        </div>
      )}
      <button
        type="button"
        className={styles.earlier}
        aria-busy={isBusy || undefined}
        onClick={problem ? retry : onShow}
      >
        {isBusy && <Spinner size="small" />}
        {t(isSlow && !problem ? 'chat.history.past.loading' : idle)}
      </button>
    </>
  );
}

/** Above the first row held when there are older ones than the view has room for. */
export function EarlierCut() {
  const { t } = useTranslation();
  return <p className={styles.note}>{t('chat.history.past.cut')}</p>;
}
