import type { HTMLAttributes, ReactNode } from 'react';
import styles from './Card.module.css';
import { classNames } from './classNames';

export interface CardProps extends HTMLAttributes<HTMLElement> {
  /** Glass floats over the window; opaque is for reading and typing. */
  material?: 'glass' | 'opaque';
  as?: 'div' | 'section' | 'article' | 'li';
  padding?: 'none' | 'regular' | 'roomy';
  children: ReactNode;
}

export function Card({
  material = 'glass',
  as: Element = 'div',
  padding = 'regular',
  className,
  children,
  ...props
}: CardProps) {
  return (
    <Element
      {...props}
      className={classNames(styles.card, className)}
      data-material={material}
      data-padding={padding}
    >
      {children}
    </Element>
  );
}
