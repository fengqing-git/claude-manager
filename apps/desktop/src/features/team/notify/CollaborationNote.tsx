import { Handshake } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { ICON_SM } from '@/features/claudeChat/kit/icons';
import styles from './CollaborationNote.module.css';
import { parseNotifyMessage } from './notifyMessage';

/** The message quiets `@` for the box; read, it is the helper's own. */
const shown = (text: string) => text.replace(/＠/g, '@');

/**
 * A collaboration update in an account's own conversation, kept from before teams: what each
 * task said, as a quiet record. The tasks themselves live on the 協作 page.
 */
export function CollaborationNote({ text }: { text: string }) {
  const { t } = useTranslation();
  // The message's own order never changes, so where an entry stands is what tells it apart.
  const entries = (parseNotifyMessage(text) ?? []).map((entry, at) => ({ ...entry, at }));
  return (
    <section
      className={styles.note}
      aria-label={t('teamNotify.card.title', { count: entries.length })}
    >
      <p className={styles.head}>
        <Handshake {...ICON_SM} />
        {t('teamNotify.card.title', { count: entries.length })}
      </p>
      <ul className={styles.entries}>
        {entries.map((entry) => (
          <li key={`${entry.job}-${entry.at}`} className={styles.entry}>
            <span className={styles.title}>
              {shown(entry.title) || t('teamNotify.card.untitled')}
            </span>
            <span className={styles.detail}>
              {[shown(entry.helper), t(`teamNotify.card.kind.${entry.kind}`)]
                .filter(Boolean)
                .join(t('common.listSeparator'))}
            </span>
          </li>
        ))}
      </ul>
    </section>
  );
}
