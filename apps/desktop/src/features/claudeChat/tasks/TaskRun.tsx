import type { TaskRunWords } from './useTaskRun';

/** A subagent's model and effort as quiet words that give way first; whole on hover and when read. */
export function TaskRun({ run, className }: { run: TaskRunWords; className?: string }) {
  return (
    <span className={className} title={run.full}>
      <span aria-hidden="true">{run.short}</span>
      <span className="visually-hidden">{run.full}</span>
    </span>
  );
}
