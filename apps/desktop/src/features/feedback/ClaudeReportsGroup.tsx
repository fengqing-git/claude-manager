import { BotMessageSquare, Bug, Lightbulb } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useDialogs } from '@/app/dialogs';
import type { ClaudeFeedbackSummary } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import styles from './ClaudeReportsGroup.module.css';
import { useClaudeReports } from './useClaudeReports';

/** Rows shown before 「顯示全部」. */
const FIRST = 5;

/** In Diagnostics: the reports the accounts' Claude sent by itself, newest first. */
export function ClaudeReportsGroup() {
  const { t } = useTranslation();
  const { data: reports = [] } = useClaudeReports();
  const [showsAll, setShowsAll] = useState(false);
  if (reports.length === 0) return null;
  const shown = showsAll ? reports : reports.slice(0, FIRST);
  return (
    <SettingsGroup
      title={
        <span className={styles.title}>
          <BotMessageSquare aria-hidden="true" />
          {t('feedback.claude.list.title')}
        </span>
      }
      description={t('feedback.claude.list.description')}
    >
      {shown.map((report) => (
        <ReportRow key={report.id} report={report} />
      ))}
      {reports.length > FIRST && (
        <SettingsRow>
          <Button
            size="small"
            variant="plain"
            className={styles.more}
            onPress={() => setShowsAll((current) => !current)}
          >
            {showsAll
              ? t('feedback.claude.list.fewer')
              : t('feedback.claude.list.all', { count: reports.length })}
          </Button>
        </SettingsRow>
      )}
    </SettingsGroup>
  );
}

function ReportRow({ report }: { report: ClaudeFeedbackSummary }) {
  const { t } = useTranslation();
  const dialogs = useDialogs();
  const format = useFormat();
  return (
    <SettingsRow
      label={
        <span className={styles.summary}>
          {report.kind === 'bug' ? (
            <Bug aria-label={t('feedback.kind.bug')} data-kind="bug" />
          ) : (
            <Lightbulb aria-label={t('feedback.kind.suggestion')} data-kind="suggestion" />
          )}
          <span className={styles.text}>{report.title}</span>
        </span>
      }
      description={t('feedback.claude.list.detail', {
        account: report.account,
        time: format.dateTime(report.sentAt),
        reference: report.reference,
      })}
    >
      <Button
        size="small"
        aria-label={t('feedback.claude.list.viewNamed', { summary: report.title })}
        onPress={() => dialogs.open({ kind: 'claudeReport', id: report.id })}
      >
        {t('feedback.claude.list.view')}
      </Button>
    </SettingsRow>
  );
}
