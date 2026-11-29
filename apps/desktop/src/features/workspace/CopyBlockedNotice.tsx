import { Building2 } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { isCopyBlocked, useCopyRestrictionText } from '@/features/accounts/copyRestriction';
import type { InstanceView } from '@/ipc/types';
import { classNames } from '@/ui/classNames';
import styles from './CopyBlockedNotice.module.css';
import notice from './WorkspaceNotice.module.css';

/**
 * A copy of a company seat the company keeps stopped here: why, in the catalog's words, and
 * nothing to press, since only the company can change it.
 */
export function CopyBlockedNotice({ view }: { view: InstanceView }) {
  const { i18n } = useTranslation();
  const text = useCopyRestrictionText();
  if (!isCopyBlocked(view.status)) return null;
  const stop = i18n.language === 'en' ? '. ' : '。';
  return (
    <div className={classNames(notice.notice, styles.notice)} role="status">
      <span className={classNames(notice.icon, styles.icon)} aria-hidden="true">
        <Building2 />
      </span>
      <p className={notice.message}>
        <strong>
          {text.title}
          {stop}
        </strong>
        {text.hint}
      </p>
    </div>
  );
}
