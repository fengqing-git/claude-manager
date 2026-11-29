export function formatElapsed(ms: number): string {
  const total = Math.max(0, Math.floor(ms / 1000));
  const hours = Math.floor(total / 3600);
  const minutes = Math.floor((total % 3600) / 60);
  const seconds = total % 60;
  if (hours > 0) return `${hours}h ${minutes}m`;
  if (minutes > 0) return `${minutes}m ${seconds}s`;
  return `${seconds}s`;
}

function compact(value: number, unit: string): string {
  return `${value.toFixed(1).replace(/\.0$/, '')}${unit}`;
}

export function formatTokens(count: number): string {
  if (count >= 1_000_000) return compact(count / 1_000_000, 'M');
  if (count >= 1_000) return compact(count / 1_000, 'k');
  return String(Math.round(count));
}
