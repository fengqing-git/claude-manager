/** What `--model` and `/model` take: an alias or a full id, never anything read as more. */
const MODEL_NAME = /^[A-Za-z0-9][A-Za-z0-9._:[\]-]{0,99}$/;

export function isModelName(value: string): boolean {
  return MODEL_NAME.test(value);
}
