import { FolderLock } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useDaemonMutation } from '@/ipc/mutations';
import type { CrewWiderFolder } from '@/ipc/types';
import { spacedName, tightenPunctuation } from '@/lib/quotes';
import { TalkButton } from '../ui/TalkButton';
import { useRefusal } from '../useRefusal';
import styles from './GiveFolder.module.css';

/**
 * A member's account may not use the project's folder, and the shared folder around it is wider:
 * what it would get, whole, and the one press that gives it.
 */
export function GiveFolder({ project, wider }: { project: string; wider: CrewWiderFolder }) {
  const { t } = useTranslation();
  const refuse = useRefusal();
  const give = useDaemonMutation('crew.giveFolder', { onError: refuse });
  const folder = wider.path.split(/[/\\]/).filter(Boolean).at(-1) ?? wider.path;
  const who = spacedName(wider.name);
  return (
    <section className={styles.give} data-give-folder>
      <p className={styles.about}>
        <FolderLock size={15} strokeWidth={1.9} aria-hidden="true" />
        <span>{tightenPunctuation(t('crew.folder.about', { name: who, path: wider.path }))}</span>
      </p>
      <TalkButton
        variant="primary"
        isPending={give.isPending}
        onPress={() => give.mutate({ project, folder: wider.folder, account: wider.account })}
      >
        {tightenPunctuation(t('crew.folder.give', { name: who, folder }))}
      </TalkButton>
    </section>
  );
}
