// The checks the bridge makes on a command's fields before it acts on one or hands it on to the
// plugin (guest/claude-gui/bridge.py): a command that fails them is dropped.

const REQUEST_ID = /^[0-9a-z-]{1,40}$/;
// biome-ignore lint/suspicious/noControlCharactersInRegex: control characters are what it finds
const CONTROL = /[\u0000-\u001f\u007f]/;

export function isRequestId(value: unknown): value is string {
  return typeof value === 'string' && REQUEST_ID.test(value);
}

/** A string of 1 to `max` characters without a control character. */
export function isPlainName(value: unknown, max: number): value is string {
  return (
    typeof value === 'string' && value.length > 0 && value.length <= max && !CONTROL.test(value)
  );
}

/** Whether a prompt mentions a file, as the CLI reads `@` in one. */
export function hasMention(text: string): boolean {
  return /(^|\s)@\S/.test(text);
}
