import { Building2 } from 'lucide-react';
import { EmptyState } from '@/ui/EmptyState';
import { useCopyRestrictionText } from '../copyRestriction';
import styles from './AccountArchiveSheets.module.css';

/**
 * Why this copy can't be made or brought in: the company's rule, in the catalog's words. It
 * is not a fault and trying again won't change it, so it comes without a retry.
 */
export function CopyRestrictedNotice() {
  const text = useCopyRestrictionText();
  return (
    <div className={styles.restricted} role="alert">
      <EmptyState
        headingLevel={3}
        icon={<Building2 />}
        title={text.title}
        description={text.hint}
        className={styles.restrictedBody}
      />
    </div>
  );
}
