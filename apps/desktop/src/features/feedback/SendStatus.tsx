import { CircleCheck, CloudOff, Send } from 'lucide-react';
import { useEffect, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { currentLanguage } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import { useHost } from '@/ipc/DaemonProvider';
import type { ApiError, FeedbackKind, FeedbackPhase, FeedbackReceipt } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { CopyButton } from '@/ui/CopyButton';
import { InlineError } from '@/ui/InlineError';
import { announce } from '@/ui/LiveRegion';
import { ProgressBar } from '@/ui/ProgressBar';
import { showToast } from '@/ui/Toast';
import styles from './SendStatus.module.css';

export function Sending({
  phase,
  sent,
  total,
}: {
  phase: FeedbackPhase;
  sent: number;
  total: number;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const phaseText = t(`feedback.sending.${phase}`);
  useEffect(() => announce(phaseText), [phaseText]);
  const isMeasured = phase === 'uploading' && total > 0;
  return (
    <div className={styles.panel}>
      <span className={styles.badge} data-tone="accent" aria-hidden="true">
        <Send />
      </span>
      <h3 className={styles.title}>{t('feedback.sending.title')}</h3>
      <ProgressBar
        className={styles.progress}
        label={phaseText}
        detail={
          isMeasured
            ? t('feedback.sending.progress', {
                sent: format.bytes(sent),
                total: format.bytes(total),
              })
            : undefined
        }
        isIndeterminate={!isMeasured}
        value={isMeasured ? sent : undefined}
        maxValue={isMeasured ? total : undefined}
      />
    </div>
  );
}

export function Sent({ receipt, kind }: { receipt: FeedbackReceipt; kind: FeedbackKind }) {
  const { t } = useTranslation();
  const host = useHost();
  const title = useRef<HTMLHeadingElement>(null);
  useEffect(() => {
    announce(t('feedback.sent.title'));
    title.current?.focus();
  }, [t]);
  const grouped = `${receipt.reference.slice(0, 4)} ${receipt.reference.slice(4)}`;
  return (
    <div className={styles.panel}>
      <span className={styles.badge} data-tone="ok" aria-hidden="true">
        <CircleCheck />
      </span>
      <h3 ref={title} className={styles.title} tabIndex={-1}>
        {t('feedback.sent.title')}
      </h3>
      <p className={styles.body}>
        {t(kind === 'bug' ? 'feedback.sent.bodyBug' : 'feedback.sent.bodySuggestion')}
      </p>
      <div className={styles.reference}>
        <span className={styles.referenceLabel}>{t('feedback.sent.reference')}</span>
        <span className={`${styles.referenceValue} selectable`}>
          <span aria-hidden="true">{grouped}</span>
          <span className="visually-hidden">{receipt.reference.split('').join(' ')}</span>
        </span>
        <CopyButton
          size="small"
          variant="plain"
          label={t('feedback.sent.copy')}
          onCopy={async () => {
            await host.copyText(receipt.reference);
            showToast({ title: t('feedback.sent.copied'), tone: 'success' });
          }}
        />
      </div>
    </div>
  );
}

/** Why sending stopped; a daily limit reads as such, with the time it lifts. */
export function Failed({ error }: { error: ApiError }) {
  const { t } = useTranslation();
  const format = useFormat();
  const isRateLimited = error.code === 'rate_limited';
  const text = describeError(error, currentLanguage());
  const retryAfter = Number(error.params?.retryAfter ?? Number.NaN);
  const until = Number.isFinite(retryAfter) ? Date.now() + retryAfter * 1000 : null;
  const resumable = error.code === 'server_unreachable' || error.code === 'internal';
  return (
    <div className={styles.panel}>
      <span className={styles.badge} data-tone="warn" aria-hidden="true">
        <CloudOff />
      </span>
      <h3 className={styles.title}>{t('feedback.failed.title')}</h3>
      <InlineError
        className={styles.error}
        tone="warn"
        title={isRateLimited ? t('feedback.failed.rateTitle') : text.title}
        hint={
          isRateLimited
            ? t('feedback.failed.rateHint', {
                time: until ? format.dateTime(until) : '—',
              })
            : [text.hint, resumable ? t('feedback.failed.resumes') : null]
                .filter(Boolean)
                .join(currentLanguage() === 'en' ? ' ' : '')
        }
        details={{ code: error.code, message: error.message }}
      />
    </div>
  );
}
