// Words people and members wrote go into sentences that bold a name (<b>). Escaped first, they
// can never read as a tag; `<Trans shouldUnescape>` shows them as written.
const ENTITIES: Readonly<Record<string, string>> = {
  '&': '&amp;',
  '<': '&lt;',
  '>': '&gt;',
  '"': '&quot;',
  "'": '&#39;',
};

export function escapedValues(
  values: Readonly<Record<string, string | number>>,
): Record<string, string | number> {
  const escaped: Record<string, string | number> = {};
  for (const [key, value] of Object.entries(values)) {
    escaped[key] =
      typeof value === 'string' ? value.replace(/[&<>"']/g, (one) => ENTITIES[one] ?? one) : value;
  }
  return escaped;
}
