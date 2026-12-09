import { ChevronRight } from 'lucide-react';
import { type ReactNode, useId, useState } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { Collapse } from '@/lib/motion/Collapse';
import styles from './Approval.module.css';

/** A command in full, one press away; open from the start where it hides characters. */
export function CommandReveal({
  isOpenAtFirst,
  children,
}: {
  isOpenAtFirst: boolean;
  children: ReactNode;
}) {
  const { t } = useTranslation();
  const panel = useId();
  const [isOpen, setIsOpen] = useState(isOpenAtFirst);
  return (
    <div className={styles.reveal}>
      <Button
        className={styles.revealPress}
        aria-expanded={isOpen}
        aria-controls={panel}
        onPress={() => setIsOpen(!isOpen)}
      >
        <ChevronRight aria-hidden="true" />
        {t(isOpen ? 'crewTask.approval.hideCommand' : 'crewTask.approval.showCommand')}
      </Button>
      <div id={panel}>
        <Collapse isOpen={isOpen}>
          <div className={styles.revealBody}>{children}</div>
        </Collapse>
      </div>
    </div>
  );
}
