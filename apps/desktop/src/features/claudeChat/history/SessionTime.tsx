import { type Format, useFormat } from '@/lib/useFormat';
import { sessionAge } from './historyGroups';

/** How long ago in words, today and yesterday; the date before that. */
export function sessionTimeLabel(
  format: Pick<Format, 'locale' | 'relative'>,
  updatedAt: number,
  now: number,
): string {
  const age = sessionAge(updatedAt, now);
  if (age === 'today' || age === 'yesterday') return format.relative(updatedAt, now);
  const isThisYear = new Date(updatedAt).getFullYear() === new Date(now).getFullYear();
  return new Intl.DateTimeFormat(format.locale, {
    ...(isThisYear ? {} : { year: 'numeric' as const }),
    month: 'numeric',
    day: 'numeric',
  }).format(updatedAt);
}

export function SessionTime({
  className,
  updatedAt,
  now,
}: {
  className?: string;
  updatedAt: number;
  now: number;
}) {
  const format = useFormat();
  return (
    <time
      className={className}
      dateTime={new Date(updatedAt).toISOString()}
      title={format.dateTime(updatedAt)}
    >
      {sessionTimeLabel(format, updatedAt, now)}
    </time>
  );
}
