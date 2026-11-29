import { useId } from 'react';
import { useTranslation } from 'react-i18next';
import type { InstanceView, TaskLimitChange } from '@/ipc/types';
import { Select, SelectItem } from '@/ui/Select';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { usePendingInstancePatch } from '../usePendingInstancePatch';
import styles from './taskLimit.module.css';
import {
  type TaskLimitChoice,
  taskLimitChange,
  taskLimitChoice,
  taskLimitNumbers,
} from './taskLimitChoices';

/**
 * How much of Claude's own work the account runs at once: the sub-sessions it opens and the
 * tasks delegated to or from the account, together. An account setting, so it works whether or
 * not Linux runs; it applies at once and never stops what already runs.
 */
export function TaskLimitGroup({
  view,
  onChange,
}: {
  view: InstanceView;
  onChange: (taskLimit: TaskLimitChange) => void;
}) {
  const { t } = useTranslation();
  const descriptionId = useId();
  const pending = usePendingInstancePatch()(view.instance.id);
  const choice = taskLimitChoice(pending.taskLimit, view.instance.taskLimit);
  const label = t('accountSettings.taskLimit.label');
  return (
    <SettingsGroup
      title={t('accountSettings.taskLimit.title')}
      description={t('accountSettings.taskLimit.description')}
    >
      <SettingsRow
        label={label}
        description={
          <span className={styles.note}>{t('accountSettings.taskLimit.autoMeaning')}</span>
        }
        descriptionId={descriptionId}
      >
        <Select<TaskLimitChoice>
          aria-label={label}
          aria-describedby={descriptionId}
          value={choice}
          onChange={(next) => {
            if (next !== choice) onChange(taskLimitChange(next));
          }}
          width="auto"
          className={styles.select}
        >
          <SelectItem id="auto">{t('accountSettings.taskLimit.auto')}</SelectItem>
          {taskLimitNumbers(choice).map((limit) => (
            <SelectItem key={limit} id={limit} textValue={String(limit)}>
              {String(limit)}
            </SelectItem>
          ))}
        </Select>
      </SettingsRow>
    </SettingsGroup>
  );
}
