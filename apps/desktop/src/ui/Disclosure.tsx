import { ChevronRight } from 'lucide-react';
import type { ReactNode } from 'react';
import {
  Disclosure as AriaDisclosure,
  type DisclosureProps as AriaDisclosureProps,
  Button,
  DisclosurePanel,
  Heading,
} from 'react-aria-components';
import { classNames } from './classNames';
import styles from './Disclosure.module.css';

export interface DisclosureProps extends Omit<AriaDisclosureProps, 'className' | 'children'> {
  title: ReactNode;
  children: ReactNode;
  className?: string;
  /** Heading level of the trigger, to keep the page outline right. */
  level?: 2 | 3 | 4;
}

/** Hides details until asked for: "進階", "詳細資訊". */
export function Disclosure({ title, children, className, level = 3, ...props }: DisclosureProps) {
  return (
    <AriaDisclosure {...props} className={classNames(styles.disclosure, className)}>
      <Heading level={level} className={styles.heading}>
        <Button slot="trigger" className={styles.trigger}>
          <ChevronRight aria-hidden="true" className={styles.chevron} />
          {title}
        </Button>
      </Heading>
      <DisclosurePanel className={styles.panel}>
        <div className={styles.content}>{children}</div>
      </DisclosurePanel>
    </AriaDisclosure>
  );
}
