import { BadgeCheck, Hourglass, MessageSquareText } from 'lucide-react';
import { type ReactNode, type Ref, useEffect, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import type { DeveloperApplication } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { SettingsRow } from '@/ui/SettingsGroup';
import { Spinner } from '@/ui/Spinner';
import styles from './Apply.module.css';
import { APPLICATION_FIELDS, APPLICATIONS_PER_DAY } from './applicationDraft';

/** Focus for whoever just did what brought this here, so it isn't lost with the button. */
function useFocusOnMount<T extends HTMLElement>(isWanted: boolean) {
  const target = useRef<T>(null);
  useEffect(() => {
    if (isWanted) target.current?.focus();
  }, [isWanted]);
  return target;
}

interface StatusRowProps {
  icon: ReactNode;
  tone: 'info' | 'warn' | 'ok';
  title: string;
  detail: ReactNode;
  children?: ReactNode;
  titleRef?: Ref<HTMLHeadingElement>;
}

/** Where the application stands: a tinted mark, what happened, and when. */
function StatusRow({ icon, tone, title, detail, children, titleRef }: StatusRowProps) {
  return (
    <SettingsRow className={styles.statusRow}>
      <div className={styles.status}>
        <span className={styles.mark} data-tone={tone} aria-hidden="true">
          {icon}
        </span>
        <div className={styles.statusText}>
          <h3 ref={titleRef} className={styles.statusTitle} tabIndex={-1}>
            {title}
          </h3>
          <p className={styles.statusDetail}>{detail}</p>
          {children}
        </div>
      </div>
    </SettingsRow>
  );
}

/** What was sent, as the review reads it; the reason keeps its lines. */
function ApplicationSummary({ application }: { application: DeveloperApplication }) {
  const { t } = useTranslation();
  return (
    <SettingsRow className={styles.summaryRow}>
      <dl className={styles.summary} aria-label={t('developer.apply.summary')}>
        {APPLICATION_FIELDS.map((field) => {
          const value = application[field];
          if (value === null || value === '') return null;
          return (
            <div key={field} className={styles.summaryItem} data-field={field}>
              <dt>{t(`developer.apply.field.${field}.label`)}</dt>
              <dd className="selectable">{value}</dd>
            </div>
          );
        })}
      </dl>
    </SettingsRow>
  );
}

export function PendingStatus({
  application,
  takesFocus = false,
}: {
  application: DeveloperApplication;
  takesFocus?: boolean;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const title = useFocusOnMount<HTMLHeadingElement>(takesFocus);
  return (
    <>
      <StatusRow
        icon={<Hourglass />}
        tone="info"
        title={t('developer.apply.pending.title')}
        detail={t('developer.apply.pending.detail', {
          time: format.dateTime(application.createdAt),
        })}
        titleRef={title}
      />
      <ApplicationSummary application={application} />
    </>
  );
}

export function RejectedStatus({
  application,
  isApplying,
  onApplyAgain,
  takesFocus = false,
}: {
  application: DeveloperApplication;
  /** The form is open under it, so the button that opens it isn't there. */
  isApplying: boolean;
  onApplyAgain: () => void;
  takesFocus?: boolean;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const button = useFocusOnMount<HTMLButtonElement>(takesFocus && !isApplying);
  const decided = application.decidedAt ?? application.createdAt;
  return (
    <StatusRow
      icon={<MessageSquareText />}
      tone="warn"
      title={t('developer.apply.rejected.title')}
      detail={t('developer.apply.rejected.detail', { time: format.dateTime(decided) })}
    >
      {application.note ? (
        <figure className={styles.note}>
          <figcaption>{t('developer.apply.rejected.note')}</figcaption>
          <blockquote className="selectable">{application.note}</blockquote>
        </figure>
      ) : (
        <p className={styles.noNote}>{t('developer.apply.rejected.noNote')}</p>
      )}
      <div className={styles.again}>
        <p>{t('developer.apply.rejected.again', { count: APPLICATIONS_PER_DAY })}</p>
        {!isApplying && (
          <Button ref={button} size="small" variant="primary" onPress={onApplyAgain}>
            {t('developer.apply.rejected.applyAgain')}
          </Button>
        )}
      </div>
    </StatusRow>
  );
}

/** The store said yes; developer mode shows its page once the daemon has asked again. */
export function ApprovedStatus() {
  const { t } = useTranslation();
  return (
    <StatusRow
      icon={<BadgeCheck />}
      tone="ok"
      title={t('developer.apply.approved.title')}
      detail={
        <span className={styles.updating}>
          <Spinner size="small" />
          {t('developer.apply.approved.detail')}
        </span>
      }
    />
  );
}
