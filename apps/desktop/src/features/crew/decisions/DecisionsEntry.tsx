import { ScrollText } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { CrewProject } from '@/ipc/types';
import { IconButton } from '@/ui/IconButton';
import styles from './DecisionsEntry.module.css';
import { DecisionsSheet } from './DecisionsSheet';

/** The header's way to the project's 決定紀錄. */
export function DecisionsEntry({ project }: { project: CrewProject }) {
  const { t } = useTranslation();
  const [isOpen, setOpen] = useState(false);
  return (
    <>
      <IconButton
        label={t('crewPanels.entry.decisions')}
        icon={<ScrollText />}
        aria-haspopup="dialog"
        aria-expanded={isOpen}
        className={styles.entry}
        onPress={() => setOpen(true)}
      />
      {isOpen && <DecisionsSheet project={project.id} isOpen onOpenChange={setOpen} />}
    </>
  );
}
