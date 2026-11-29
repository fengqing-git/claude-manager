import { describe, expect, it } from 'vitest';
import { BRIDGE_LOADER, BRIDGE_SOURCE, PLUGIN_FILES } from './guestFiles';

const HOOKS = '../../../guest/claude-gui/plugin/hooks/';
const hooksOnDisk = import.meta.glob<string>('../../../guest/claude-gui/plugin/hooks/*', {
  query: '?raw',
  import: 'default',
  eager: true,
});
const GUEST = '../../../guest/claude-gui/';
const pythonOnDisk = Object.fromEntries(
  Object.entries(
    import.meta.glob<string>('../../../guest/claude-gui/*.py', {
      query: '?raw',
      import: 'default',
      eager: true,
    }),
  ).map(([path, text]) => [path.replace(GUEST, ''), text]),
);
/** The order the files run in as one program: each may use what the ones before it define. */
const PROGRAM = [
  'history.py',
  'subagents.py',
  'branch.py',
  'gitrepo.py',
  'worktrees.py',
  'files.py',
  'notes.py',
  'mcpsources.py',
  'bridge.py',
];

describe('the program the app sends as the bridge', () => {
  it('is every file of the guest program that is not a test, the bridge last', () => {
    // A test, or what only the tests load, is never sent to Linux.
    const sent = Object.keys(pythonOnDisk).filter(
      (name) => !name.startsWith('test_') && !/^import unittest$/m.test(pythonOnDisk[name] ?? ''),
    );
    expect(sent.sort()).toEqual([...PROGRAM].sort());
    expect(BRIDGE_SOURCE).toBe(PROGRAM.map((name) => pythonOnDisk[name]).join('\n'));
    expect(PROGRAM.at(-1)).toBe('bridge.py');
  });

  it('is put together in the order the guest’s own tests run it in', () => {
    const parts = /^PARTS = \(([^)]*)\)$/m.exec(pythonOnDisk['scratch_repos.py'] ?? '')?.[1];
    expect(parts?.match(/[\w.]+\.py/g)).toEqual(PROGRAM);
  });

  it('goes on the input, behind a loader that fits any command line', () => {
    // Linux takes at most 128 KiB in one argument, which the program has outgrown: the command
    // line carries only the loader, and the program is the first line it reads, up to 4 MiB.
    expect(BRIDGE_LOADER.length).toBeLessThan(256);
    expect(BRIDGE_LOADER).not.toContain("'");
    expect(new TextEncoder().encode(JSON.stringify(BRIDGE_SOURCE)).length).toBeLessThan(1 << 22);
    expect(JSON.stringify(BRIDGE_SOURCE)).not.toContain('\n');
  });

  it('starts only when run as a program, which is how the app runs it', () => {
    expect(BRIDGE_SOURCE.match(/^if __name__ == "__main__":$/gm)).toHaveLength(1);
    expect(BRIDGE_SOURCE.lastIndexOf('if __name__ == "__main__":')).toBeGreaterThan(
      BRIDGE_SOURCE.lastIndexOf('\ndef '),
    );
  });
});

describe('the plugin files the app ships', () => {
  it('are every file of the hooks folder and the manifest, as they are on disk', () => {
    const { '.claude-plugin/plugin.json': manifest, ...shipped } = PLUGIN_FILES;
    expect(manifest).toBeTypeOf('string');
    const onDisk = Object.fromEntries(
      Object.entries(hooksOnDisk).map(([path, text]) => [path.replace(HOOKS, 'hooks/'), text]),
    );
    expect(Object.keys(onDisk).length).toBeGreaterThan(0);
    expect(shipped).toEqual(onDisk);
  });

  it('say the same version in the manifest and in the hello', () => {
    const { version } = JSON.parse(PLUGIN_FILES['.claude-plugin/plugin.json'] ?? '{}');
    expect(version).toMatch(/^\d+\.\d+\.\d+$/);
    expect(PLUGIN_FILES['hooks/hello.ts']).toContain(`const PLUGIN_VERSION = '${version}';`);
  });
});
