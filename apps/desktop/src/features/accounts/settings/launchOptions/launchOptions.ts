/**
 * The account's launch options with one turned on or off, as the daemon keeps them: sorted and
 * without duplicates. Ids this version does not know stay, since a newer one may have set them.
 */
export function withOption(current: readonly string[], id: string, isOn: boolean): string[] {
  const next = new Set(current);
  if (isOn) next.add(id);
  else next.delete(id);
  return [...next].sort();
}
