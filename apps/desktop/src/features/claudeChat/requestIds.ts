// Ids for what the app asks a tab's bridge. A held bridge's log replays the answers an earlier
// launch of the app was given, so each id carries this launch's own mark: no answer in a replay
// can settle a request made now.

function launchMark(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(6));
  return Array.from(bytes, (byte) => (byte % 36).toString(36)).join('');
}

const LAUNCH = launchMark();

/** `<kind>-<launch>-<serial>`: lowercase letters, digits and dashes, as the bridge takes them. */
export function requestIdOf(kind: string, serial: number): string {
  return `${kind}-${LAUNCH}-${serial.toString(36)}`;
}
