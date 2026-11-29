import { type ReactNode, type RefObject, useRef } from 'react';
import styles from './ScrollBox.module.css';
import { useScrollable } from './useScrollable';

export interface ScrollBoxProps {
  id?: string;
  /** What the box is named after, for when the keyboard lands in it. */
  labelledBy?: string | undefined;
  /** What makes it grow, so it is measured again. */
  content: unknown;
  /** Text in a box of its own; `bare` when what is inside draws its own frame. */
  look?: 'inset' | 'bare';
  /** For whoever hands focus to the box. */
  boxRef?: RefObject<HTMLDivElement | null>;
  children: ReactNode;
}

/**
 * What a call wrote, at most 320px high. It joins the tab order only when there is more than it
 * shows, and can always take focus from code: a fold that opens hands focus here.
 */
export function ScrollBox({
  id,
  labelledBy,
  content,
  look = 'inset',
  boxRef,
  children,
}: ScrollBoxProps) {
  const own = useRef<HTMLDivElement>(null);
  const box = boxRef ?? own;
  const isScrollable = useScrollable(box, content);
  const reach = isScrollable
    ? { role: 'group', 'aria-labelledby': labelledBy, tabIndex: 0 }
    : { tabIndex: -1 };
  return (
    <div ref={box} id={id} className={styles.box} data-look={look} {...reach}>
      {children}
    </div>
  );
}
