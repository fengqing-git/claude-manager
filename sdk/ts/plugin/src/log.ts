import * as logModule from "claude-manager:plugin/log@1.0.0";
import { own } from "./call";

const host = own(logModule);

export type Level = logModule.Level;

/** Writes a line to the plugin's log, which the person can read in the app. */
export function debug(...parts: unknown[]): void {
  write("debug", parts);
}

export function info(...parts: unknown[]): void {
  write("info", parts);
}

export function warn(...parts: unknown[]): void {
  write("warn", parts);
}

export function error(...parts: unknown[]): void {
  write("error", parts);
}

/** Parts are joined by spaces: text as it is, errors as their message, anything else as JSON. */
export function write(level: Level, parts: readonly unknown[]): void {
  host.write(level, format(parts));
}

export function format(parts: readonly unknown[]): string {
  return parts.map(text).join(" ");
}

function text(value: unknown): string {
  if (typeof value === "string") {
    return value;
  }
  if (value instanceof Error || typeof value !== "object" || value === null) {
    return String(value);
  }
  try {
    return JSON.stringify(value, (_, inner: unknown) =>
      typeof inner === "bigint" ? inner.toString() : inner instanceof Uint8Array ? `<${inner.length} bytes>` : inner,
    );
  } catch {
    return String(value);
  }
}
