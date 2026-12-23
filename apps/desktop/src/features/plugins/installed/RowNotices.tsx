import type { TFunction } from 'i18next';
import { CircleAlert, CircleArrowDown, ShieldAlert, TriangleAlert, Wrench, X } from 'lucide-react';
import { type ReactNode, type RefObject, useState } from 'react';
import { Link } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useReleaseNotes } from '@/features/store/data/useReleaseNotes';
import { UpdateNotesSheet } from '@/features/store/install/UpdateNotesSheet';
import { toLanguage } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import { toApiError } from '@/ipc/errors';
import type { InstalledPlugin, PluginFailedUpdate, PluginProgress } from '@/ipc/types';
import { useFormat, useNow } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { IconButton } from '@/ui/IconButton';
import { Spinner } from '@/ui/Spinner';
import { EndsSessionDialog } from './EndsSessionDialog';
import styles from './RowNotices.module.css';
import { canTryAgain, failureOf } from './updateFailure';
import { useNoteFocus } from './useNoteFocus';
import type { usePluginUpdate } from './usePlugins';
import { useUpdateGate } from './useUpdateGate';

type Tone = 'info' | 'warn' | 'danger';

function Notice({
  tone,
  icon,
  children,
  aside,
  actions,
}: {
  tone: Tone;
  icon: ReactNode;
  /** The news: a screen reader says all of it when it comes and whenever any of it changes. */
  children: ReactNode;
  /** Shown after the news and never said by itself, such as what changes as time passes. */
  aside?: ReactNode;
  actions?: ReactNode;
}) {
  return (
    <div className={styles.notice} data-tone={tone}>
      <span className={styles.icon} aria-hidden="true">
        {icon}
      </span>
      <span className={styles.text}>
        <span role="status">{children}</span>
        {aside}
      </span>
      {actions && <span className={styles.actions}>{actions}</span>}
    </div>
  );
}

/** When it happened, kept current as time passes, with the exact time on hover. */
function When({ at }: { at: string }) {
  const format = useFormat();
  const now = useNow(60_000);
  return (
    <time className={styles.when} dateTime={at} title={format.dateTime(at)}>
      {format.relative(at, now)}
    </time>
  );
}

/** A newer version that could not be installed, as the daemon keeps it until one is. */
function FailedUpdateNotice({
  plugin,
  failed,
  onTryAgain,
  onShowLogs,
}: {
  plugin: InstalledPlugin;
  failed: PluginFailedUpdate;
  onTryAgain: () => void;
  onShowLogs: () => void;
}) {
  const { t } = useTranslation();
  const reason = failureOf(failed.reason);
  const showsLogs = reason === 'other';
  const triesAgain = canTryAgain(reason) && plugin.update !== null;
  return (
    <Notice
      tone="warn"
      icon={<TriangleAlert />}
      aside={
        <>
          <span className={styles.gap} />
          <When at={failed.at} />
        </>
      }
      actions={
        (showsLogs || triesAgain) && (
          <>
            {showsLogs && (
              <Button size="small" variant={triesAgain ? 'plain' : undefined} onPress={onShowLogs}>
                {t('plugins.logs.show')}
              </Button>
            )}
            {triesAgain && (
              <Button size="small" onPress={onTryAgain}>
                {t('plugins.update.tryAgain')}
              </Button>
            )}
          </>
        )
      }
    >
      {t('plugins.update.failed', { version: failed.version, current: plugin.version })}
      <span className={styles.gap} />
      <span className={styles.reason}>{t(`plugins.update.failure.${reason}`)}</span>
    </Notice>
  );
}

/** Where an update stands, as one short phrase with the share downloaded. */
function progressText(
  progress: PluginProgress | null,
  t: TFunction,
  percent: (share: number) => string,
): string {
  if (!progress) return t('plugins.update.preparing');
  if (progress.phase === 'downloading' && progress.totalBytes > 0) {
    return t('plugins.update.downloading', {
      percent: percent(progress.receivedBytes / progress.totalBytes),
    });
  }
  return t(`plugins.update.phase.${progress.phase}`);
}

/** The row's notes: what needs the person, right under the plugin it is about. */
export function RowNotices({
  plugin,
  autoUpdate,
  update,
  menu,
  onShowLogs,
}: {
  plugin: InstalledPlugin;
  autoUpdate: boolean;
  update: ReturnType<typeof usePluginUpdate>;
  /** The row's menu button, which gets the keyboard of a note that goes. */
  menu: RefObject<HTMLButtonElement | null>;
  onShowLogs: () => void;
}) {
  const { t, i18n } = useTranslation();
  const format = useFormat();
  const [isNotesOpen, setIsNotesOpen] = useState(false);
  const offered = plugin.update && !plugin.blocked ? plugin.update : null;
  // Only an update its publisher wrote notes for offers 「更新內容」.
  const releaseNotes = useReleaseNotes(plugin.slug, offered?.version ?? null);
  const updateLabel = autoUpdate ? t('plugins.update.now') : t('plugins.update.install');
  const gate = useUpdateGate();
  const startUpdate = () => gate.update(plugin, update.start);
  const noteFocus = useNoteFocus(menu);
  const notices: ReactNode[] = [];
  let updateNote: ReactNode = null;

  if (plugin.blocked) {
    notices.push(
      <Notice key="blocked" tone="danger" icon={<ShieldAlert />}>
        <strong>
          {plugin.blocked.action === 'uninstall'
            ? t('plugins.blocked.uninstall')
            : t('plugins.blocked.disable')}
        </strong>
        <span className={styles.gap} />
        {plugin.blocked.reason}
      </Notice>,
    );
  } else if (plugin.enabled && plugin.state === 'failed') {
    notices.push(
      <Notice
        key="failed"
        tone="danger"
        icon={<CircleAlert />}
        actions={
          <Button size="small" onPress={onShowLogs}>
            {t('plugins.logs.show')}
          </Button>
        }
      >
        {t('plugins.failed')}
      </Notice>,
    );
  }

  // Kept by the daemon, so it outlasts the app; this session's own error comes second.
  const sessionError = update.error ? toApiError(update.error) : null;
  const failed = plugin.blocked ? undefined : plugin.failedUpdate;
  if (update.isUpdating && plugin.update) {
    const { progress } = update;
    const share =
      progress?.phase === 'downloading' && progress.totalBytes > 0
        ? progress.receivedBytes / progress.totalBytes
        : null;
    const phase = progressText(progress, t, format.percent);
    const running = t('plugins.update.running', { version: plugin.update.version });
    updateNote = (
      <Notice
        key="updating"
        tone="info"
        icon={<Spinner size="small" />}
        aside={
          <>
            <span aria-hidden="true">
              <span className={styles.separator}>·</span>
              <span className={styles.phase}>{phase}</span>
            </span>
            <span
              className={styles.progress}
              role="progressbar"
              aria-label={running}
              aria-valuemin={0}
              aria-valuemax={100}
              aria-valuenow={share === null ? undefined : Math.round(share * 100)}
              aria-valuetext={phase}
              data-indeterminate={share === null || undefined}
              style={share === null ? undefined : { width: `${Math.max(share * 100, 4)}%` }}
            />
          </>
        }
        actions={
          <Button size="small" onPress={update.cancel}>
            {t('common.cancel')}
          </Button>
        }
      >
        {running}
      </Notice>
    );
  } else if (failed) {
    updateNote = (
      <FailedUpdateNotice
        key="update-failed"
        plugin={plugin}
        failed={failed}
        onTryAgain={startUpdate}
        onShowLogs={onShowLogs}
      />
    );
  } else if (sessionError && sessionError.code !== 'cancelled') {
    // Stopping it on purpose needs no word.
    const reason = describeError(sessionError, toLanguage(i18n.language)).title;
    updateNote = (
      <Notice
        key="update-failed"
        tone="warn"
        icon={<TriangleAlert />}
        actions={
          <>
            {plugin.update && (
              <Button size="small" onPress={startUpdate}>
                {t('plugins.update.tryAgain')}
              </Button>
            )}
            <IconButton
              size="small"
              variant="plain"
              label={t('common.dismiss')}
              icon={<X />}
              onPress={update.dismissError}
            />
          </>
        }
      >
        {t('plugins.update.failed', {
          version: update.failedVersion ?? plugin.update?.version ?? '',
          current: plugin.version,
        })}
        {reason && (
          <>
            <span className={styles.gap} />
            <span className={styles.reason}>{reason}</span>
          </>
        )}
      </Notice>
    );
  } else if (offered) {
    updateNote = (
      <Notice
        key="update"
        tone="info"
        icon={<CircleArrowDown />}
        aside={
          releaseNotes.notes && (
            <>
              <span className={styles.separator} aria-hidden="true">
                ·
              </span>
              <Link className={styles.link} onPress={() => setIsNotesOpen(true)}>
                {t('plugins.update.notes')}
              </Link>
            </>
          )
        }
        actions={
          <Button size="small" onPress={startUpdate}>
            {updateLabel}
          </Button>
        }
      >
        {autoUpdate
          ? t('plugins.update.auto', { version: offered.version })
          : t('plugins.update.available', { version: offered.version })}
      </Notice>
    );
  }
  if (updateNote) {
    notices.push(
      <div key="update" className={styles.update} {...noteFocus}>
        {updateNote}
      </div>,
    );
  }

  if (plugin.maintenance && !plugin.blocked) {
    notices.push(
      <Notice key="maintenance" tone="warn" icon={<Wrench />}>
        <strong>{t('plugins.maintenance.title')}</strong>
        <span className={styles.gap} />
        {t('plugins.maintenance.text')}
      </Notice>,
    );
  }

  const notesSheet = offered && releaseNotes.notes && (
    <UpdateNotesSheet
      isOpen={isNotesOpen}
      onOpenChange={setIsNotesOpen}
      name={plugin.name}
      from={plugin.version}
      to={offered.version}
      notes={releaseNotes.notes}
      onUpdate={update.isUpdating ? undefined : startUpdate}
      updateLabel={updateLabel}
    />
  );
  return (
    <>
      {notices.length > 0 && <div className={styles.notices}>{notices}</div>}
      {notesSheet}
      <EndsSessionDialog {...gate.dialog} />
    </>
  );
}
