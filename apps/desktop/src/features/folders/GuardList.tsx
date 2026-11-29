import { useQueryClient } from '@tanstack/react-query';
import { FileCog, Link2, Undo2, Webhook } from 'lucide-react';
import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useDaemonMutation } from '@/ipc/mutations';
import { useGuardItems } from '@/ipc/queries';
import { queryKeys } from '@/ipc/queryKeys';
import type { GuardItem, GuardItemKind } from '@/ipc/types';
import { baseName, tildePath } from '@/lib/paths';
import { useFormat, useNow } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { ListGroup, ListRow } from '@/ui/List';
import { showToast } from '@/ui/Toast';
import styles from './GuardList.module.css';
import { guardItemDetail, guardItemText } from './guardText';

const ICONS: Record<GuardItemKind, ReactNode> = {
  config: <FileCog />,
  hook: <Webhook />,
  link: <Link2 />,
};

/** Puts a reverted change back, and keeps the list in step with the answer. */
function useRestore() {
  const { t } = useTranslation();
  const queries = useQueryClient();
  const showError = useErrorToast();
  return useDaemonMutation('guard.restore', {
    onSuccess(item) {
      queries.setQueryData<GuardItem[]>(queryKeys.guard, (list) =>
        (list ?? []).map((entry) => (entry.id === item.id ? item : entry)),
      );
      showToast({ title: t('guard.restored', { repo: baseName(item.repo) }), tone: 'success' });
    },
    onError: (error) => showError(error),
  });
}

function GuardRow({ item, restore }: { item: GuardItem; restore: ReturnType<typeof useRestore> }) {
  const { t } = useTranslation();
  const format = useFormat();
  const now = useNow();
  const { title } = guardItemText(item, t, format.list);
  const detail = [guardItemDetail(item, t, format.list), tildePath(item.repo)].join(' · ');
  const isRestoring = restore.isPending && restore.variables?.id === item.id;
  return (
    <ListRow className={styles.row}>
      <span className={styles.icon} aria-hidden="true">
        {ICONS[item.kind]}
      </span>
      <div className={styles.text}>
        <p className={styles.title}>{title}</p>
        <p className={`${styles.detail} selectable`} title={detail}>
          {detail}
        </p>
      </div>
      <time className={styles.time} dateTime={item.time}>
        {format.relative(item.time, now)}
      </time>
      <div className={styles.end}>
        {item.restorable ? (
          <Button
            size="small"
            icon={<Undo2 />}
            isPending={isRestoring}
            onPress={() => restore.mutate({ id: item.id })}
          >
            {t('guard.restore')}
          </Button>
        ) : (
          <span className={styles.state}>{t(`guard.states.${item.state}`)}</span>
        )}
      </div>
    </ListRow>
  );
}

/**
 * What the git guard took out of shared repositories: settings, hooks, and links an account
 * wrote that could have made the Mac run programs. Shown only once there is something.
 */
export function GuardList() {
  const { t } = useTranslation();
  const { data: items } = useGuardItems();
  const restore = useRestore();
  if (!items || items.length === 0) return null;
  return (
    <section className={styles.guard} aria-labelledby="guard-title" id="guard">
      <h2 id="guard-title" className={styles.heading}>
        {t('guard.listTitle')}
      </h2>
      <ListGroup>
        {items.map((item) => (
          <GuardRow key={item.id} item={item} restore={restore} />
        ))}
      </ListGroup>
    </section>
  );
}
