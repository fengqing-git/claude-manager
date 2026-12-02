import { Info } from 'lucide-react';
import type { ReactNode } from 'react';
import { Button, Dialog, DialogTrigger } from 'react-aria-components';
import { classNames } from './classNames';
import styles from './InfoTip.module.css';
import { PopoverSurface } from './Popover';

/** The one place an explanation lives: a quiet ⓘ that opens it. */
export function InfoTip({
  label,
  children,
  className,
}: {
  label: string;
  children: ReactNode;
  className?: string;
}) {
  return (
    <DialogTrigger>
      <Button className={classNames(styles.info, className)} aria-label={label}>
        <Info aria-hidden="true" />
      </Button>
      <PopoverSurface className={styles.popover} placement="bottom">
        <Dialog className={styles.body} aria-label={label}>
          {children}
        </Dialog>
      </PopoverSurface>
    </DialogTrigger>
  );
}
