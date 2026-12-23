import { describe, expect, it } from 'vitest';
import { lastLine, resultLine } from './resultLine';

describe('resultLine', () => {
  it('finds what a run came to among what it wrote', () => {
    const passed =
      ' ✓ a.test.ts (3)\n\n Test Files  1 passed (1)\n      Tests  3 passed (3)\n   Duration  1.0s';
    expect(resultLine(passed)).toBe('Tests 3 passed (3)');
    expect(resultLine('compiling\ntest result: ok. 9 passed; 0 failed\n\n')).toBe(
      'test result: ok. 9 passed; 0 failed',
    );
  });

  it('says why, for one that failed', () => {
    const failed = 'src/a.ts(3,1): error TS2304: no name\n Tests  1 failed | 2 passed (3)\n done';
    expect(resultLine(failed, true)).toBe('Tests 1 failed | 2 passed (3)');
    expect(resultLine('Traceback …\nModuleNotFoundError: No module named x', true)).toBe(
      'ModuleNotFoundError: No module named x',
    );
  });

  it('leaves out what only programs read, and what tools put before an output', () => {
    expect(resultLine('{"ok":true}')).toBe('');
    expect(resultLine('exit code 0 · 1.00 s\nstdout:\n')).toBe('');
    expect(resultLine('')).toBe('');
  });

  it('leaves out what the CLI tells Claude in place of an answer', () => {
    const instead =
      'Error: result (48,038 characters across 1,511 lines) exceeds maximum allowed tokens. Output has been saved to /home/me/a.txt.\n- If you cannot read the file (file not found), STOP retrying.';
    expect(resultLine(instead)).toBe('');
    expect(resultLine(`${instead}\n`, true)).toBe('');
  });

  it('tells how far a build has come without the bar it draws', () => {
    const output =
      'job j1: running · next offset 9\n   Compiling a\n    Building [====>    ] 12/40: a';
    expect(lastLine(output)).toBe('Building 12/40: a');
  });
});
