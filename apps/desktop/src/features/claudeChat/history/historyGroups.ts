export type SessionAge = 'today' | 'yesterday' | 'earlier';

function startOfDay(time: number, daysBack = 0): number {
  const day = new Date(time);
  day.setHours(0, 0, 0, 0);
  day.setDate(day.getDate() - daysBack);
  return day.getTime();
}

export function sessionAge(updatedAt: number, now: number): SessionAge {
  if (updatedAt >= startOfDay(now)) return 'today';
  return updatedAt >= startOfDay(now, 1) ? 'yesterday' : 'earlier';
}
