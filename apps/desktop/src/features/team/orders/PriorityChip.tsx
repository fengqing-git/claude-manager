import { ChevronDown } from 'lucide-react';
import { Button, MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { TeamPriority } from '@/ipc/types';
import { Menu, MenuItem, MenuSection } from '@/ui/Menu';
import { PRIORITIES } from './orderModel';
import styles from './PriorityChip.module.css';

/**
 * A task's priority beside its title: 緊急 the one filled chip, 高 a warm outline, 低 a quiet
 * word, and nothing for 中, which most tasks are. Read with what it is.
 */
export function PriorityChip({ priority }: { priority: TeamPriority }) {
  const { t } = useTranslation();
  if (priority === 'normal') return null;
  const word = t(`teamOrders.priority.${priority}`);
  return (
    <span className={styles.chip} data-priority={priority}>
      <span aria-hidden="true">{word}</span>
      <span className="visually-hidden">{t('teamOrders.priority.spoken', { priority: word })}</span>
    </span>
  );
}

/** A level's dot, for menus that list the four. */
export function PrioritySwatch({ priority }: { priority: TeamPriority }) {
  return <span className={styles.swatch} data-priority={priority} aria-hidden="true" />;
}

/**
 * The priority chip that opens a menu of the four levels. Choosing one hands it to `onChange`,
 * which asks first before 緊急.
 */
export function PriorityPicker({
  priority,
  onChange,
  isDisabled,
}: {
  priority: TeamPriority;
  onChange: (priority: TeamPriority) => void;
  isDisabled?: boolean;
}) {
  const { t } = useTranslation();
  const word = t(`teamOrders.priority.${priority}`);
  return (
    <MenuTrigger>
      <Button
        className={`${styles.chip} ${styles.picker}`}
        data-priority={priority}
        isDisabled={isDisabled}
        aria-label={`${t('teamOrders.priority.change')}${t('common.listSeparator')}${t(
          'teamOrders.priority.spoken',
          { priority: word },
        )}`}
      >
        <span aria-hidden="true">{word}</span>
        {!isDisabled && <ChevronDown className={styles.caret} aria-hidden="true" />}
      </Button>
      <Menu placement="bottom start">
        <MenuSection
          title={t('teamOrders.priority.label')}
          selectionMode="single"
          selectedKeys={[priority]}
          onSelectionChange={(keys) => {
            if (keys === 'all') return;
            const [next] = keys;
            if (next && next !== priority) onChange(next as TeamPriority);
          }}
        >
          {PRIORITIES.map((level) => (
            <MenuItem key={level} id={level} icon={<PrioritySwatch priority={level} />}>
              {t(`teamOrders.priority.${level}`)}
            </MenuItem>
          ))}
        </MenuSection>
      </Menu>
    </MenuTrigger>
  );
}
