import { ChevronDown, ChevronRight, ListTodo } from 'lucide-react';
import { useId, useState } from 'react';
import type { FileTarget } from '../fileLinks';
import { useOpenOnFind } from '../find/findReveal';
import { ICON_SM } from '../kit/icons';
import { Markdown } from '../Markdown';
import styles from './PlanRecord.module.css';

export function planText(input: unknown): string | null {
  const plan = (input as { plan?: unknown } | null)?.plan;
  return typeof plan === 'string' && plan.trim() ? plan : null;
}

/**
 * An answered plan, kept in the conversation: its outcome in one line, with what the person wants
 * changed under it, and the plan itself on request.
 */
export function PlanRecord({
  head,
  note,
  input,
  onLink,
  onPath,
}: {
  head: string;
  note?: string;
  input: unknown;
  onLink: (url: string) => void;
  onPath?: (target: FileTarget) => void;
}) {
  const [isOpen, setIsOpen] = useState(false);
  const panel = useId();
  useOpenOnFind(() => setIsOpen(true));
  const plan = planText(input);
  const words = note ? <p className={styles.note}>{note}</p> : null;
  if (!plan) {
    return (
      <div className={styles.record}>
        <p className={styles.line}>
          <ListTodo {...ICON_SM} />
          {head}
        </p>
        {words}
      </div>
    );
  }
  return (
    <div className={styles.record}>
      <button
        type="button"
        className={styles.head}
        aria-expanded={isOpen}
        aria-controls={isOpen ? panel : undefined}
        onClick={() => setIsOpen((open) => !open)}
      >
        <ListTodo {...ICON_SM} />
        <span className={styles.label}>{head}</span>
        {isOpen ? <ChevronDown {...ICON_SM} /> : <ChevronRight {...ICON_SM} />}
      </button>
      {words}
      {isOpen && (
        <div id={panel} className={styles.body}>
          <Markdown text={plan} onLink={onLink} onPath={onPath} />
        </div>
      )}
    </div>
  );
}
