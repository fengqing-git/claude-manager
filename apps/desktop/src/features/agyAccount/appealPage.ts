/** Where Google takes appeals. What it says to whom it switched off asks for one, and names no page. */
const GOOGLES_PAGE = 'https://antigravity.google.com/appeal';

/**
 * Where to object to being switched off, when that is a secure page of Google's own: the address
 * comes in somebody else's words, and nothing else gets a button.
 */
export function appealPageIn(address: string | null | undefined): string | null {
  if (!address || !URL.canParse(address)) return null;
  const { protocol, hostname, href } = new URL(address);
  const isGoogle = hostname === 'google.com' || hostname.endsWith('.google.com');
  return protocol === 'https:' && isGoogle ? href : null;
}

/**
 * Where to object, as the button for it goes: the page Google named, else the one it has for that.
 * Null where somebody at `host`, an address of the account's own, said it: that is none of Google's.
 */
export function appealPageFor(
  host: string | null | undefined,
  named: string | null | undefined,
): string | null {
  return host ? null : (appealPageIn(named) ?? GOOGLES_PAGE);
}
