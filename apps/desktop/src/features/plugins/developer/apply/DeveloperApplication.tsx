import { type ReactNode, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { actionsFor } from '@/features/errors/errorActions';
import shared from '@/features/settings/sections/settings.module.css';
import { toApiError } from '@/ipc/errors';
import { useAuthStatus } from '@/ipc/queries';
import { Collapse } from '@/lib/motion/Collapse';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { ApplicationForm } from './ApplicationForm';
import { ApprovedStatus, PendingStatus, RejectedStatus } from './ApplicationStatus';
import styles from './Apply.module.css';
import { draftFrom, EMPTY_DRAFT } from './applicationDraft';
import { useDeveloperApplication } from './useDeveloperApplication';

function Loading() {
  const { t } = useTranslation();
  return (
    <SettingsRow className={styles.statusRow} aria-busy="true">
      <div className={styles.status}>
        <span className={styles.mark} data-placeholder aria-hidden="true" />
        <div className={styles.statusText} aria-hidden="true">
          <span className={shared.placeholder} style={{ width: '32%' }} />
          <span className={shared.placeholder} data-size="small" style={{ width: '56%' }} />
        </div>
      </div>
      <span className="visually-hidden" role="status">
        {t('developer.apply.loading')}
      </span>
    </SettingsRow>
  );
}

/**
 * 「申請成為開發者」 for a member who is not one: the form, or where the application stands. A
 * pending one is read again while the page shows it; once the store says yes, developer mode is
 * asked again and the page becomes a developer's.
 */
export function DeveloperApplication() {
  const { t } = useTranslation();
  const member = useAuthStatus().data?.user?.id;
  const query = useDeveloperApplication(member);
  const state = query.data;
  const application = state?.application ?? null;
  const [isApplying, setApplying] = useState(false);
  /** What was just done here, so focus follows it to what the page shows now. */
  const [done, setDone] = useState<'sent' | 'cancelled' | null>(null);

  let content: ReactNode;
  let standing = '';
  if (!state || member === undefined) {
    const error = query.error ? toApiError(query.error) : null;
    content = error ? (
      <SettingsRow>
        <ErrorNotice
          error={error}
          title={t('developer.apply.loadFailed')}
          extraActions={
            actionsFor(error.code).includes('retry')
              ? undefined
              : [{ id: 'retry', label: t('common.retry'), onPress: () => void query.refetch() }]
          }
        />
      </SettingsRow>
    ) : (
      <Loading />
    );
  } else if (state.developer !== null || application?.state === 'approved') {
    standing = t('developer.apply.approved.title');
    content = <ApprovedStatus />;
  } else if (application?.state === 'pending') {
    standing = t('developer.apply.pending.title');
    content = <PendingStatus application={application} takesFocus={done === 'sent'} />;
  } else if (application?.state === 'rejected') {
    standing = t('developer.apply.rejected.title');
    content = (
      <>
        <RejectedStatus
          application={application}
          isApplying={isApplying}
          takesFocus={done === 'cancelled'}
          onApplyAgain={() => {
            setDone(null);
            setApplying(true);
          }}
        />
        <Collapse isOpen={isApplying} className={shared.revealed}>
          {isApplying && (
            <SettingsRow className={styles.formRow}>
              <ApplicationForm
                member={member}
                initial={draftFrom(application)}
                autoFocus
                onCancel={() => {
                  setApplying(false);
                  setDone('cancelled');
                }}
                onSent={() => {
                  setApplying(false);
                  setDone('sent');
                }}
              />
            </SettingsRow>
          )}
        </Collapse>
      </>
    );
  } else {
    content = (
      <SettingsRow className={styles.formRow}>
        <ApplicationForm member={member} initial={EMPTY_DRAFT} onSent={() => setDone('sent')} />
      </SettingsRow>
    );
  }

  return (
    <>
      <SettingsGroup
        title={t('developer.apply.title')}
        description={t('developer.apply.description')}
      >
        {content}
      </SettingsGroup>
      {/* Says it when the store's answer changes while the page is open. */}
      <span className="visually-hidden" role="status">
        {standing}
      </span>
    </>
  );
}
