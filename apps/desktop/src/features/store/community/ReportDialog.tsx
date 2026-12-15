import { useMutation } from '@tanstack/react-query';
import { useState } from 'react';
import { Label, Radio, RadioGroup } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useDaemon } from '@/ipc/DaemonProvider';
import type { StoreReportReason, StoreReportTarget } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { InlineError } from '@/ui/InlineError';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import { TextArea } from '@/ui/TextArea';
import { showToast } from '@/ui/Toast';
import { communityErrorText } from './communityErrors';
import { LIMITS, textLength, tidyText } from './memberText';
import styles from './ReportDialog.module.css';

const REASONS: readonly StoreReportReason[] = [
  'spam',
  'abuse',
  'misleading',
  'malicious',
  'infringement',
  'other',
];

/** Tells Claude Manager about a comment or rating: a reason, and words when it is 「其他」. */
export function ReportDialog({ target, ...props }: ModalProps & { target: StoreReportTarget }) {
  const { t, i18n } = useTranslation();
  const client = useDaemon();
  const [reason, setReason] = useState<StoreReportReason | null>(null);
  const [text, setText] = useState('');
  const length = textLength(text);
  const tooLong = length > LIMITS.report;
  const needsText = reason === 'other' && length === 0;
  const report = useMutation({
    mutationFn: () => {
      const words = tidyText(text);
      return client.call('store.report', {
        target,
        reason: reason ?? 'other',
        ...(words ? { text: words } : {}),
      });
    },
  });
  const what = target.kind === 'rating' ? 'rating' : 'comment';

  return (
    <Sheet
      {...props}
      size="small"
      title={t(`storeCommunity.report.title.${what}`)}
      description={t('storeCommunity.report.description')}
      isDismissable={!report.isPending}
      footer={(close) => (
        <>
          <Button isDisabled={report.isPending} onPress={close}>
            {t('common.cancel')}
          </Button>
          <Button
            variant="primary"
            isPending={report.isPending}
            isDisabled={reason === null || needsText || tooLong}
            onPress={() =>
              report.mutate(undefined, {
                onSuccess: () => {
                  close();
                  showToast({ title: t('storeCommunity.report.sent'), tone: 'success' });
                },
              })
            }
          >
            {t('storeCommunity.report.send')}
          </Button>
        </>
      )}
    >
      <div className={styles.body}>
        {report.isError && (
          <InlineError title={communityErrorText(report.error, t, i18n.language)} />
        )}
        <RadioGroup
          value={reason}
          onChange={(value) => setReason(value as StoreReportReason)}
          className={styles.reasons}
        >
          <Label className={styles.label}>{t('storeCommunity.report.reason')}</Label>
          <div className={styles.list}>
            {REASONS.map((value) => (
              <Radio key={value} value={value} className={styles.reason}>
                <span className={styles.dot} aria-hidden="true" />
                {t(`storeCommunity.report.reasons.${value}`)}
              </Radio>
            ))}
          </div>
        </RadioGroup>
        <TextArea
          label={
            reason === 'other'
              ? t('storeCommunity.report.textRequired')
              : t('storeCommunity.report.textOptional')
          }
          rows={3}
          value={text}
          onChange={setText}
          isInvalid={tooLong}
          description={t('storeCommunity.count', { count: length, limit: LIMITS.report })}
          errorMessage={
            tooLong ? t('storeCommunity.report.tooLong', { limit: LIMITS.report }) : undefined
          }
        />
      </div>
    </Sheet>
  );
}
