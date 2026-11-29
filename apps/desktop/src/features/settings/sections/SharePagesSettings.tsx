import { Link2, LogIn } from 'lucide-react';
import { type ReactNode, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { actionsFor } from '@/features/errors/errorActions';
import { DeleteSharePageDialog } from '@/features/sharePages/DeleteSharePageDialog';
import { formatPageBytes, newestFirst } from '@/features/sharePages/pageText';
import { SharePageRow } from '@/features/sharePages/SharePageRow';
import { SharePageUsage } from '@/features/sharePages/SharePageUsage';
import { useSharePages } from '@/features/sharePages/useSharePages';
import { useHost } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import type { ApiError, SharePage, SharePages } from '@/ipc/types';
import { useListMotion } from '@/lib/motion/useListMotion';
import { useFormat, useNow } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { CopyButton } from '@/ui/CopyButton';
import { EmptyState } from '@/ui/EmptyState';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import styles from './SharePagesSettings.module.css';
import shared from './settings.module.css';

/** Placeholder rows while the list is read, as wide as titles and details tend to be. */
const PLACEHOLDERS = [
  { title: 44, details: 72 },
  { title: 30, details: 64 },
  { title: 52, details: 68 },
];

/** A retry button for an error whose own fixes don't include one. */
function retryActions(error: ApiError, retry: () => void, label: string) {
  return actionsFor(error.code).includes('retry')
    ? undefined
    : [{ id: 'retry', label, onPress: retry }];
}

function Loading({ lead }: { lead: ReactNode }) {
  const { t } = useTranslation();
  return (
    <div className={shared.stack} aria-busy="true">
      <SettingsGroup description={lead}>
        <SettingsRow>
          <span className={styles.usagePlaceholder} aria-hidden="true">
            <span className={styles.pill} style={{ width: '36%' }} />
            <span className={styles.bar} />
          </span>
        </SettingsRow>
      </SettingsGroup>
      <SettingsGroup title={t('sharePages.list.title')}>
        {PLACEHOLDERS.map((widths) => (
          <SettingsRow
            key={widths.title}
            aria-hidden="true"
            label={<span className={styles.pill} style={{ width: `${widths.title}%` }} />}
            description={
              <span
                className={styles.pill}
                data-size="small"
                style={{ width: `${widths.details}%` }}
              />
            }
          />
        ))}
      </SettingsGroup>
      <span className="visually-hidden" role="status">
        {t('sharePages.loading')}
      </span>
    </div>
  );
}

/** What to say to Claude, ready to copy, and how much room there is. */
function Empty({ lead, usage }: { lead: ReactNode; usage: SharePages['usage'] }) {
  const { t } = useTranslation();
  const host = useHost();
  const format = useFormat();
  const prompt = t('sharePages.empty.prompt');
  return (
    <SettingsGroup description={lead}>
      <SettingsRow>
        <EmptyState
          className={styles.empty}
          headingLevel={3}
          icon={<Link2 />}
          title={t('sharePages.empty.title')}
          description={
            <>
              {t('sharePages.empty.description')}
              <span className={styles.prompt}>{prompt}</span>
            </>
          }
          actions={
            <CopyButton
              showLabel
              size="small"
              label={t('sharePages.empty.copy')}
              onCopy={() => host.copyText(prompt)}
            />
          }
          footnote={t('sharePages.empty.footnote', {
            quota: formatPageBytes(usage.quotaBytes, format.locale),
          })}
        />
      </SettingsRow>
    </SettingsGroup>
  );
}

function SignedOut({ lead, onRetry }: { lead: ReactNode; onRetry: () => void }) {
  const { t } = useTranslation();
  return (
    <SettingsGroup description={lead}>
      <SettingsRow>
        <EmptyState
          className={styles.empty}
          headingLevel={3}
          icon={<LogIn />}
          title={t('sharePages.signedOut.title')}
          description={t('sharePages.signedOut.description')}
          actions={
            <Button size="small" onPress={onRetry}>
              {t('errorAction.retry')}
            </Button>
          }
        />
      </SettingsRow>
    </SettingsGroup>
  );
}

/**
 * 「分享連結」: the pages the accounts' Claude published with `cm-pages`, how much room they take,
 * and turning each link off, giving it an end, or deleting it.
 */
export function SharePagesSettings() {
  const { t } = useTranslation();
  const query = useSharePages();
  const now = useNow(30_000);
  const [deleting, setDeleting] = useState<SharePage | null>(null);
  const { data, refetch } = query;
  const error = query.error ? toApiError(query.error) : null;
  const retry = () => void refetch();
  const lead = t('sharePages.lead');
  const pages = data ? newestFirst(data.pages) : [];
  // Pages arriving later open into place; deleted ones fold away.
  const motion = useListMotion(data ? pages : undefined, (page) => page.id);

  let content: ReactNode;
  if (error?.code === 'auth_required') {
    content = <SignedOut lead={lead} onRetry={retry} />;
  } else if (!data) {
    content = error ? (
      <div className={styles.failed}>
        <p className={styles.lead}>{lead}</p>
        <ErrorNotice
          error={error}
          title={t('sharePages.loadFailed')}
          retry={retry}
          extraActions={retryActions(error, retry, t('errorAction.retry'))}
        />
      </div>
    ) : (
      <Loading lead={lead} />
    );
  } else if (motion.entries.length === 0) {
    content = <Empty lead={lead} usage={data.usage} />;
  } else {
    content = (
      <>
        <SharePageUsage usage={data.usage} lead={lead} />
        {error && (
          <ErrorNotice
            error={error}
            tone="warn"
            title={t('sharePages.refreshFailed')}
            retry={retry}
            extraActions={retryActions(error, retry, t('errorAction.retry'))}
          />
        )}
        <div {...motion.listProps}>
          <SettingsGroup title={t('sharePages.list.title')} asList>
            {motion.entries.map((entry) => (
              <SharePageRow
                key={entry.key}
                page={entry.item}
                now={now}
                onDelete={setDeleting}
                motion={motion.rowProps(entry)}
              />
            ))}
          </SettingsGroup>
        </div>
      </>
    );
  }

  return (
    <div className={shared.stack}>
      {content}
      {deleting && (
        <DeleteSharePageDialog
          isOpen
          page={deleting}
          onOpenChange={(isOpen) => {
            if (!isOpen) setDeleting(null);
          }}
        />
      )}
    </div>
  );
}
