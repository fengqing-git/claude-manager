import * as clockModule from "claude-manager:plugin/clock@1.0.0";
import { own } from "./call";
import { stopping, unlessStopping } from "./stop";

const host = own(clockModule);

/** Milliseconds since 1970-01-01 00:00 UTC. `Date.now()` and `new Date()` tell the same time. */
export function now(): number {
  return Number(host.now());
}

/**
 * Resolves once `ms` milliseconds have passed, or at once when the plugin is stopping, so that a
 * loop that waits between rounds ends when the app stops the plugin.
 */
export async function sleep(ms: number): Promise<void> {
  if (stopping()) {
    return;
  }
  // When the plugin stops first, the app's sleep is left to run out: it cannot be cancelled
  // from `stop`, which is a call of its own.
  await unlessStopping(host.sleep(BigInt(Math.max(0, Math.ceil(ms)))));
}

/** A time as the API writes it, such as `2026-12-12T09:30:00Z`. */
export function timestamp(ms: number = now()): string {
  return new Date(ms).toISOString().replace(/\.\d{3}Z$/, "Z");
}

/** A time the API wrote, in milliseconds since 1970; `undefined` when it is not one. */
export function parseTimestamp(text: string): number | undefined {
  const ms = Date.parse(text);
  return Number.isNaN(ms) ? undefined : ms;
}
