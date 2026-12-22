import { Check } from 'lucide-react';
import type { DeskNoticeSource } from '@/ipc/types';
import type { Pictures } from '../shell/pictures';
import type { Tone } from '../words/who';
import { Face } from './Face';
import styles from './SourceMark.module.css';

export interface SourceMarkProps {
  source: DeskNoticeSource;
  name: string;
  tone: Tone;
  pictures: Pictures;
}

/** Whose it is, by their own picture or initial, with what kind of notice on its corner. */
export function SourceMark({ tone, ...face }: SourceMarkProps) {
  return (
    <span className={styles.mark} aria-hidden="true">
      <Face {...face} size={28} />
      {tone !== 'quiet' && (
        <span className={styles.badge} data-tone={tone}>
          {tone === 'ok' && <Check size={8} strokeWidth={4} />}
          {tone === 'ask' && <Question />}
          {(tone === 'danger' || tone === 'warn') && <Exclamation />}
        </span>
      )}
    </span>
  );
}

function Question() {
  return (
    <svg width="8" height="8" viewBox="0 0 16 16" fill="none" aria-hidden="true">
      <path
        d="M4.6 5.2A3.4 3.4 0 0 1 8 2.4c2 0 3.4 1.2 3.4 2.9 0 2.4-3.3 2.4-3.3 4.7"
        stroke="currentColor"
        strokeWidth="2.6"
        strokeLinecap="round"
      />
      <circle cx="8.1" cy="13.6" r="1.7" fill="currentColor" />
    </svg>
  );
}

function Exclamation() {
  return (
    <svg width="8" height="8" viewBox="0 0 16 16" fill="none" aria-hidden="true">
      <path d="M8 2.2v7" stroke="currentColor" strokeWidth="3" strokeLinecap="round" />
      <circle cx="8" cy="13.4" r="1.8" fill="currentColor" />
    </svg>
  );
}
