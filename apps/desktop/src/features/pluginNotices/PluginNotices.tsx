import { ChevronRight, X } from 'lucide-react';
import { type CSSProperties, useId } from 'react';
import {
  UNSTABLE_Toast as AriaToast,
  UNSTABLE_ToastRegion as AriaToastRegion,
  Button as PlainButton,
  type QueuedToast,
  Text,
  UNSTABLE_ToastContent as ToastContent,
} from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { PluginIcon } from '@/features/plugins/installed/PluginIcon';
import iconStyles from '@/features/plugins/installed/PluginIcon.module.css';
import { useInstalledPlugins } from '@/features/plugins/installed/usePlugins';
import type { InstalledPlugin } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { initialOf } from '@/ui/Avatar';
import { Button } from '@/ui/Button';
import { Chip } from '@/ui/Chip';
import { classNames } from '@/ui/classNames';
import { Settling } from '@/ui/Toast';
import {
  type NoticeGroup,
  type NoticeToast,
  pluginNoticeQueue,
  type ShownNotice,
  useIsShowingNotices,
  useNoticeGroup,
} from './noticeBoard';
import styles from './PluginNotices.module.css';
import { MAX_NAME_CHARS, plainLine } from './plainText';
import { noticePlacement, usePluginPageOpener } from './pluginPages';
import { usePageTop } from './usePageTop';
import { usePluginNotices } from './usePluginNotices';

/** The plugin's own icon once the app knows it, its initial on a quiet tile until then. */
function SourceIcon({ group, installed }: { group: NoticeGroup; installed?: InstalledPlugin }) {
  if (installed) return <PluginIcon plugin={installed} className={styles.icon} />;
  return (
    <span className={classNames(iconStyles.icon, styles.icon)} aria-hidden="true">
      <span className={iconStyles.initial}>{initialOf(group.name)}</span>
    </span>
  );
}

function NoticeRow({
  notice,
  now,
  isLatest,
  onOpen,
}: {
  notice: ShownNotice;
  /** What its time is told from. */
  now: number;
  isLatest: boolean;
  onOpen: (() => void) | null;
}) {
  const format = useFormat();
  const titleId = useId();
  const bodyId = useId();
  const content = (
    <>
      <span className={styles.heading}>
        <span id={titleId} className={styles.title}>
          {notice.title}
        </span>
        <time className={styles.time} dateTime={notice.at}>
          {format.relative(notice.at, now)}
        </time>
      </span>
      {notice.body && (
        <span id={bodyId} className={styles.body}>
          {notice.body}
        </span>
      )}
    </>
  );
  if (!onOpen) {
    return (
      <div className={styles.row} data-latest={isLatest || undefined}>
        {content}
      </div>
    );
  }
  return (
    <PlainButton
      className={styles.row}
      data-latest={isLatest || undefined}
      aria-labelledby={titleId}
      aria-describedby={notice.body ? bodyId : undefined}
      onPress={onOpen}
    >
      {content}
      <ChevronRight className={styles.chevron} aria-hidden="true" />
    </PlainButton>
  );
}

function PluginNoticeToast({ toast }: { toast: QueuedToast<NoticeToast> }) {
  const { t } = useTranslation();
  const group = useNoticeGroup(toast.content.plugin);
  const opener = usePluginPageOpener();
  const { data } = useInstalledPlugins();
  const installed = data?.plugins.find((plugin) => plugin.id === toast.content.plugin);
  if (!group) return null;
  // The app's list follows its language; the notification kept the name it came with.
  const name = (installed && plainLine(installed.name, MAX_NAME_CHARS)) || group.name;
  const placement = noticePlacement(installed, group.page);
  const open =
    opener && installed && placement
      ? () => {
          opener(installed, placement);
          pluginNoticeQueue.close(toast.key);
        }
      : null;
  return (
    <AriaToast toast={toast} className={styles.toast}>
      <ToastContent className={styles.content}>
        {/* Who is speaking comes first, always: these are the plugin's words, not the app's. */}
        <Text slot="title" className={styles.source}>
          <SourceIcon group={group} installed={installed} />
          <span className={styles.name}>{name}</span>{' '}
          <Chip className={styles.kind}>{t('pluginNotices.kind')}</Chip>
        </Text>
        <Text slot="description" elementType="div" className={styles.rows}>
          {group.notices.map((notice, index) => (
            <NoticeRow
              key={notice.key}
              notice={notice}
              now={group.shownAt}
              isLatest={index === 0}
              onOpen={open}
            />
          ))}
        </Text>
        {group.more > 0 && (
          <p className={styles.more}>{t('pluginNotices.more', { count: group.more })}</p>
        )}
      </ToastContent>
      <Button
        slot="close"
        variant="plain"
        size="small"
        icon={<X />}
        aria-label={t('common.dismiss')}
        className={styles.close}
      />
    </AriaToast>
  );
}

/**
 * Plugins' notifications in the window's top-right corner, apart from the app's own toasts at
 * the bottom: each under its plugin's icon and name, the newest three of a plugin together.
 */
export function PluginNotices() {
  const { t } = useTranslation();
  usePluginNotices();
  const isShowing = useIsShowingNotices();
  const pageTop = usePageTop(isShowing);
  return (
    <AriaToastRegion
      data-toast-region
      data-plugin-notices
      queue={pluginNoticeQueue}
      className={styles.region}
      style={{ '--_page-top': `${pageTop}px` } as CSSProperties}
      // React Aria puts a region in F6's round only when its label changes once it is on screen.
      aria-label={isShowing ? t('pluginNotices.region') : undefined}
    >
      {({ toast }) => (
        <Settling id={toast.key} from="top">
          <PluginNoticeToast toast={toast} />
        </Settling>
      )}
    </AriaToastRegion>
  );
}
