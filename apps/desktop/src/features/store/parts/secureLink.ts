/** Whether an address someone else wrote may open: https only. */
export function isSecureLink(address: string): boolean {
  try {
    return new URL(address).protocol === 'https:';
  } catch {
    return false;
  }
}
