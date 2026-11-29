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

/** An answered plan, kept in the conversation: its outcome in one line, the plan itself on request. */
export function PlanRecord({
  head,
  input,
  onLink,
  onPath,
}: {
  head: string;
  input: unknown;
  onLink: (url: string) => void;
  onPath?: (target: FileTarget) => void;
}) {
  const [isOpen, setIsOpen] = useState(false);
  const panel = useId();
  useOpenOnFind(() => setIsOpen(true));
  const plan = planText(input);
  if (!plan) {
    return (
      <p className={styles.line}>
        <ListTodo {...ICON_SM} />
        {head}
      </p>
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
      {isOpen && (
        <div id={panel} className={styles.body}>
          <Markdown text={plan} onLink={onLink} onPath={onPath} />
        </div>
      )}
    </div>
  );
}
