// Stands in for a monitored seat's Linux beneath the plugin: root's marker as `$.fs.stat` sees it,
// and the plugin's Python helper (`python3 -IS -c`), whose check answers as the marker is and whose
// appends are kept as the lines that would reach the event file.
import type { On } from 'claude-code';
import type { MockClock } from 'claude-code/testing';

export const MARKER = '/etc/claude-manager/monitored';
export const HOME = '/home/dev';
/** The time the tests run at: 2026-11-15, in milliseconds. */
export const T0 = 1_763_200_000_000;

/**
 * `safe`: root's regular file in root's folders; `unsafe`: a file the helper's check refuses (not
 * root's, or writable by others); `folder`: something there that is no file; `missing`: none.
 */
export type Marker = 'safe' | 'unsafe' | 'folder' | 'missing';

function exited(exitCode: number, stdout = '') {
  return { exitCode, stdout, stderr: '', isStdoutTruncated: false, isStderrTruncated: false };
}

/** `checkMs`: how long the helper's check takes to answer, on the test's clock (none when 0). */
export function monitored(on: On, clock: MockClock, given: Marker = 'safe', checkMs = 0) {
  let marker = given;
  let isFailing = false;
  const lines: string[] = [];
  const runs: string[] = [];
  let looks = 0;
  on('fs.stat', (_, e) => {
    if (e.path !== MARKER) return { deny: 'ENOENT' };
    looks += 1;
    if (marker === 'missing')
      return { deny: `ENOENT: no such file or directory, stat '${MARKER}'` };
    return {
      value: { kind: marker === 'folder' ? 'dir' : 'file', size: 8, mtimeMs: 0, isLink: false },
    };
  });
  on('process.run', (_, e) => {
    const operation = e.argv[e.argv.length - 1] ?? '';
    runs.push(operation);
    const isPython = e.argv[0] === '/usr/bin/python3' && e.argv[1] === '-IS';
    const isMarked = isPython && marker === 'safe';
    if (operation === 'check') {
      const checked = () => ({
        value:
          isPython && marker === 'safe' ? exited(0, JSON.stringify({ home: HOME })) : exited(1),
      });
      return checkMs > 0 ? clock.sleep(checkMs).then(checked) : checked();
    }
    if (operation === 'append') {
      if (isFailing) return { deny: 'python3: cannot run' };
      if (isMarked) lines.push(...(e.init?.stdin ?? '').split('\n').filter((line) => line !== ''));
      return { value: exited(isMarked ? 0 : 1) };
    }
    return { value: exited(2) };
  });
  return {
    /** What reached the event file, once all that is under way was written. */
    lines: async () => {
      await clock.settle();
      return [...lines];
    },
    /** The lines written so far, parsed. */
    records: async () => {
      await clock.settle();
      return lines.map((line) => JSON.parse(line) as Record<string, unknown>);
    },
    /** The helper's runs, by operation. */
    runs: () => [...runs],
    /** How many times the plugin looked for the marker. */
    looks: () => looks,
    /** The marker is installed, removed or made unsafe, as root would. */
    become: (next: Marker) => {
      marker = next;
    },
    /** Whether the helper fails to run from now on. */
    fail: (is: boolean) => {
      isFailing = is;
    },
  };
}

/** The line `hook.py` writes for the event in the session the tests run, marked as `cm`'s. */
export function lifecycle(
  event: string,
  kind: string | null = null,
  project: string | null = 'shop',
) {
  const named = (value: string | null) => (value === null ? 'null' : `"${value}"`);
  return `{"v":1,"src":"cm","event":"${event}","session":"session-1","project":${named(project)},"kind":${named(kind)},"at":${T0}}`;
}
