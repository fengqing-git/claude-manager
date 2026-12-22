import { useLayoutEffect, useRef, useState } from 'react';
import styles from './Ending.module.css';
import { isShort } from './short';

/**
 * The end of a reply: its last lines say how it went and what it asks. Of one that is longer than
 * its room the start fades out, never the end.
 */
export function Ending({ text }: { text: string }) {
  const box = useRef<HTMLDivElement>(null);
  const [isCut, setCut] = useState(false);
  // biome-ignore lint/correctness/useExhaustiveDependencies: another text is another height.
  useLayoutEffect(() => {
    if (box.current) setCut(box.current.scrollHeight > box.current.clientHeight + 1);
  }, [text]);
  return (
    <div ref={box} className={styles.ending} data-cut={isCut || undefined}>
      <p className={styles.text} data-short={isShort(text) || undefined}>
        {text}
      </p>
    </div>
  );
}
