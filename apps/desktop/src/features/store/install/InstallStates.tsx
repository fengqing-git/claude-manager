import { CircleCheck, CircleSlash, MonitorUp, ShieldCheck } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { ProgressBar } from '@/ui/ProgressBar';
import { Spinner } from '@/ui/Spinner';
import { progressShare } from '../data/installProgress';
import { useStoreFormat } from '../parts/useStoreFormat';
import type { PluginBlock, PluginProgress, PluginSupport } from '../types';
import styles from './InstallSheet.module.css';

/** While the background service fetches the signed document and checks it. */
export function Preparing() {
  const { t } = useTranslation();
  return (
    <div className={styles.preparing} role="status">
      <Spinner size="small" />
      <span>{t('store.install.preparing')}</span>
    </div>
  );
}

export function Progress({ progress }: { progress: PluginProgress | undefined }) {
  const { t } = useTranslation();
  const format = useStoreFormat();
  const share = progressShare(progress);
  const phase = progress?.phase ?? 'downloading';
  const detail =
    progress && phase === 'downloading' && progress.totalBytes > 0
      ? t('store.install.bytes', {
          received: format.bytes(progress.receivedBytes),
          total: format.bytes(progress.totalBytes),
        })
      : undefined;
  return (
    <div className={styles.progress}>
      <ProgressBar
        label={t(`store.install.phase.${phase}`)}
        detail={detail}
        value={share === undefined ? undefined : Math.round(share * 100)}
        isIndeterminate={share === undefined}
      />
    </div>
  );
}

export function Done({ name, accounts }: { name: string; accounts: number | null }) {
  const { t } = useTranslation();
  return (
    <div className={styles.done} role="status">
      <span className={styles.doneMark} aria-hidden="true">
        <CircleCheck />
      </span>
      <p className={styles.doneTitle}>{t('store.install.doneTitle', { name })}</p>
      <p className={styles.doneText}>
        {accounts === null
          ? t('store.install.doneApp')
          : t('store.install.doneAccounts', { count: accounts })}
      </p>
    </div>
  );
}

export type Unable =
  | { kind: 'blocked'; block: PluginBlock }
  | { kind: 'support'; support: Exclude<PluginSupport, 'supported'>; minApp: string }
  | { kind: 'notInstallable' };

/** It can't be installed here; say why, calmly, and what would change that. */
export function UnableNote({ unable }: { unable: Unable }) {
  const { t } = useTranslation();
  const Icon =
    unable.kind === 'support' && unable.support === 'needsNewerApp' ? MonitorUp : CircleSlash;
  const [title, text] =
    unable.kind === 'blocked'
      ? [t('store.install.blocked'), unable.block.reason]
      : unable.kind === 'support'
        ? unable.support === 'needsNewerApp'
          ? [
              t('store.pause.needsNewerApp'),
              t('store.pause.needsNewerAppNote', { version: unable.minApp }),
            ]
          : [t('store.pause.unsupported'), t('store.pause.unsupportedNote')]
        : [t('store.install.notInstallable'), t('store.install.notInstallableNote')];
  return (
    <div className={styles.unable}>
      <span className={styles.unableMark} aria-hidden="true">
        <Icon />
      </span>
      <div className={styles.unableText}>
        <p className={styles.unableTitle}>{title}</p>
        <p className={styles.unableNote}>{text}</p>
      </div>
    </div>
  );
}

/** Where every store plugin comes from, with its download size. */
export function Trust({ size }: { size: number }) {
  const { t } = useTranslation();
  const format = useStoreFormat();
  return (
    <p className={styles.trust}>
      <ShieldCheck aria-hidden="true" />
      <span>{t('store.install.trust')}</span>
      <span className={styles.trustSize}>· {format.bytes(size)}</span>
    </p>
  );
}
