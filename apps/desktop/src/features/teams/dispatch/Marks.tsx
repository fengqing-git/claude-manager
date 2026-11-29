import { AgentGlyph } from '@/features/team/AgentGlyph';
import type { CostTier, HostAgentKind, WorkerEngine } from '@/ipc/types';
import { classNames } from '@/ui/classNames';
import styles from './Marks.module.css';

const GLYPHS: Readonly<Record<WorkerEngine, HostAgentKind>> = {
  claude: 'claude_code',
  codex: 'codex',
  gemini: 'gemini',
  antigravity: 'antigravity',
  other: 'custom',
};

const LEVEL: Readonly<Record<CostTier, number>> = { low: 1, medium: 2, high: 3 };

/** The AI behind a worker, as its app's icon. Decorative. */
export function EngineMark({ engine, className }: { engine: WorkerEngine; className?: string }) {
  return <AgentGlyph kind={GLYPHS[engine]} size="tiny" className={className} />;
}

/** Cost as three dots, as many lit as its tier. Decorative. */
export function CostDots({ cost, className }: { cost: CostTier; className?: string }) {
  return (
    <span className={classNames(styles.dots, className)} data-cost={cost} aria-hidden="true">
      {[1, 2, 3].map((dot) => (
        <i key={dot} data-on={dot <= LEVEL[cost] ? '' : undefined} />
      ))}
    </span>
  );
}

/** The person changed this from its default. Decorative: the label says so. */
export function CustomMark({ className }: { className?: string }) {
  return <span className={classNames(styles.custom, className)} aria-hidden="true" />;
}
