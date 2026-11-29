import { useId, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useOpenOnFind } from '../find/findReveal';
import { AnsiText } from './AnsiText';
import { parseAnsi } from './ansi';
import { ExpandButton } from './ExpandButton';
import styles from './OutputBlock.module.css';
import { ScrollBox } from './ScrollBox';

export const PREVIEW_LINES = 6;

/** What a call wrote, its first lines at a glance and the whole of it a press away. */
export function OutputBlock({ text, labelledBy }: { text: string; labelledBy?: string }) {
  const { t } = useTranslation();
  const [isWhole, setIsWhole] = useState(false);
  const box = useId();
  useOpenOnFind(() => setIsWhole(true));
  const lines = useMemo(() => parseAnsi(text), [text]);
  const isLong = lines.length > PREVIEW_LINES;
  const shown = useMemo(
    () => (isLong && !isWhole ? lines.slice(0, PREVIEW_LINES) : lines),
    [lines, isLong, isWhole],
  );
  return (
    <div className={styles.block}>
      <ScrollBox id={box} labelledBy={labelledBy} content={shown}>
        <pre className={styles.text}>
          <AnsiText lines={shown} />
        </pre>
      </ScrollBox>
      {isLong && (
        <ExpandButton
          label={isWhole ? t('chat.showLess') : t('chat.toolView.showAll', { count: lines.length })}
          isExpanded={isWhole}
          controls={box}
          onPress={() => setIsWhole((whole) => !whole)}
        />
      )}
    </div>
  );
}
