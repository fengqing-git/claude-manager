import { Monitor } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { TaskPlatform } from '@/ipc/types';
import { classNames } from '@/ui/classNames';
import styles from './PlatformMark.module.css';
import { taskPlatformName, taskPlatformWords } from './platforms';

/**
 * Where a task's result must work, as a small mark: 「Linux」「Mac」「Windows」「Linux＋Mac」.
 * Nothing for a task that may run anywhere. `id` lets a card's button point its description here.
 */
export function PlatformMark({
  platform,
  id,
  className,
}: {
  platform: TaskPlatform | undefined;
  id?: string;
  className?: string;
}) {
  const { t } = useTranslation();
  const name = taskPlatformName(platform, t);
  const words = taskPlatformWords(platform, t);
  if (!name || !words) return null;
  return (
    <span
      id={id}
      className={classNames(styles.mark, className)}
      data-platform={platform}
      title={words}
    >
      <Monitor aria-hidden="true" />
      <span aria-hidden="true">{name}</span>
      <span className="visually-hidden">{words}</span>
    </span>
  );
}
