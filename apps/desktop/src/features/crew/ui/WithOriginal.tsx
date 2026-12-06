import { type ReactNode, useState } from 'react';
import { OriginalToggle } from './OriginalToggle';
import styles from './WithOriginal.module.css';

const asIs = (text: string): ReactNode => text;

/**
 * Words Claude Manager wrote in English, in the person's language, with the English a press away
 * where the two differ. `children` puts either into its sentence.
 */
export function WithOriginal({
  words,
  original,
  children = asIs,
}: {
  words: string;
  original: string;
  children?: (text: string) => ReactNode;
}) {
  const [isOriginal, setIsOriginal] = useState(false);
  if (words === original) return <>{children(words)}</>;
  return (
    <>
      {children(isOriginal ? original : words)}
      <span className={styles.toggle}>
        <OriginalToggle isOriginal={isOriginal} onChange={setIsOriginal} />
      </span>
    </>
  );
}
