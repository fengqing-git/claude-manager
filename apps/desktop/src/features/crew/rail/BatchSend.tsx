import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Button } from '@/ui/Button';
import { KeyHint } from '@/ui/KeyHint';
import { TextArea } from '@/ui/TextArea';
import { MAX_MESSAGE_BYTES, utf8Length } from '../task/steerImages';
import styles from './BatchSend.module.css';

/** A few words to every picked task. The draft is the caller's, so closing keeps it. */
export function BatchSend({
  count,
  draft,
  onDraft,
  onSend,
}: {
  count: number;
  draft: string;
  onDraft: (draft: string) => void;
  onSend: (text: string) => void;
}) {
  const { t } = useTranslation();
  const [wasTried, setWasTried] = useState(false);
  const text = draft.trim();
  const isTooLong = utf8Length(text) > MAX_MESSAGE_BYTES;
  const send = () => {
    if (text === '' || isTooLong) {
      setWasTried(true);
      return;
    }
    onSend(text);
  };
  return (
    <div className={styles.send}>
      <TextArea
        label={t('crewRail.batch.sendTitle', { count })}
        placeholder={t('crewRail.batch.sendPlaceholder')}
        errorMessage={
          isTooLong
            ? t('crewRail.batch.tooLong')
            : wasTried && text === ''
              ? t('crewRail.batch.sendEmpty')
              : undefined
        }
        rows={4}
        autoFocus
        value={draft}
        onChange={onDraft}
        onKeyDown={(event) => {
          const isSend = event.key === 'Enter' && (event.metaKey || event.ctrlKey);
          if (!isSend || event.nativeEvent.isComposing) {
            // Escape goes on to close the popover.
            event.continuePropagation();
            return;
          }
          event.preventDefault();
          send();
        }}
      />
      <div className={styles.foot}>
        <KeyHint keys="⌘↩" />
        <Button variant="primary" size="small" onPress={send}>
          {t('crewRail.batch.sendButton')}
        </Button>
      </div>
    </div>
  );
}
