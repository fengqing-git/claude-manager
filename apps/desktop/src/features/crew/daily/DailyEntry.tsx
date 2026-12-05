import { CalendarCheck } from 'lucide-react';
import { useState } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { CrewProject } from '@/ipc/types';
import { Tooltip } from '@/ui/Tooltip';
import styles from './DailyEntry.module.css';
import { DailySheet } from './DailySheet';

/** The header's way to 今日摘要; only the mark where the header is narrow. */
export function DailyEntry({ project }: { project: CrewProject }) {
  const { t } = useTranslation();
  const [isOpen, setOpen] = useState(false);
  return (
    <>
      <Tooltip content={t('crewPanels.entry.dailyLabel')}>
        <Button
          className={styles.entry}
          aria-label={t('crewPanels.entry.dailyLabel')}
          aria-haspopup="dialog"
          aria-expanded={isOpen}
          onPress={() => setOpen(true)}
        >
          <CalendarCheck aria-hidden="true" />
          <span className={styles.text}>{t('crewPanels.entry.daily')}</span>
        </Button>
      </Tooltip>
      {isOpen && <DailySheet project={project} isOpen onOpenChange={setOpen} />}
    </>
  );
}
