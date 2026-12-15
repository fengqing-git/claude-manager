import { EyeOff } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { StoreOwnRating } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { InlineError } from '@/ui/InlineError';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import { TextArea } from '@/ui/TextArea';
import { Clipped } from './Clipped';
import { LIMITS, textLength, tidyText } from './memberText';
import styles from './RatingEditor.module.css';
import { StarPicker } from './StarPicker';
import type { RatingDraft } from './useRatings';

/**
 * Writes or rewrites the person's rating: stars and, if they like, a few words. Saving replaces
 * the whole rating, so the text is always sent again.
 */
export function RatingEditor({
  name,
  mine,
  initial,
  error,
  onSave,
  onRemove,
  ...props
}: ModalProps & {
  name: string | undefined;
  mine: StoreOwnRating | null;
  initial: RatingDraft;
  /** Why the last save failed; the draft is back for another try. */
  error: string | null;
  onSave: (draft: RatingDraft) => void;
  onRemove: () => void;
}) {
  const { t } = useTranslation();
  const [stars, setStars] = useState(initial.stars);
  const [text, setText] = useState(initial.text);
  const [opened, setOpened] = useState(initial);
  // Each opening starts from what it is given.
  if (opened !== initial) {
    setOpened(initial);
    setStars(initial.stars);
    setText(initial.text);
  }
  const length = textLength(text);
  const tooLong = length > LIMITS.review;
  const tidied = tidyText(text);
  const isChanged = !mine || mine.stars !== stars || (mine.text ?? '') !== tidied;

  return (
    <Sheet
      {...props}
      size="small"
      title={
        name ? (
          <Clipped>
            {t(mine ? 'storeCommunity.rate.editTitle' : 'storeCommunity.rate.title', { name })}
          </Clipped>
        ) : (
          t('storeCommunity.rate.titlePlain')
        )
      }
      isDismissable={!isChanged}
      footer={(close) => (
        <>
          {mine && (
            <Button
              variant="plain"
              tone="danger"
              className={styles.remove}
              onPress={() => {
                onRemove();
                close();
              }}
            >
              {t('storeCommunity.rate.remove')}
            </Button>
          )}
          <Button onPress={close}>{t('common.cancel')}</Button>
          <Button
            variant="primary"
            isDisabled={stars === 0 || tooLong || !isChanged}
            onPress={() => {
              onSave({ stars, text: tidied });
              close();
            }}
          >
            {mine ? t('common.save') : t('storeCommunity.rate.submit')}
          </Button>
        </>
      )}
    >
      <div className={styles.body}>
        {error && <InlineError title={error} />}
        {mine?.hidden && (
          <p className={styles.hidden}>
            <EyeOff aria-hidden="true" />
            {t('storeCommunity.rate.hidden')}
          </p>
        )}
        <StarPicker value={stars} onChange={setStars} autoFocus />
        <TextArea
          label={t('storeCommunity.rate.textLabel')}
          placeholder={t('storeCommunity.rate.textPlaceholder')}
          rows={4}
          value={text}
          onChange={setText}
          isInvalid={tooLong}
          description={t('storeCommunity.count', { count: length, limit: LIMITS.review })}
          errorMessage={
            tooLong ? t('storeCommunity.rate.tooLong', { limit: LIMITS.review }) : undefined
          }
        />
      </div>
    </Sheet>
  );
}
