import { describe, expect, it } from 'vitest';
import { linuxResumeCommand } from './useSidebarOpen';

const SESSION = '0b7c6f2e-8d1a-4c3b-9e5f-1a2b3c4d5e6f';

describe('linuxResumeCommand', () => {
  it('quotes the folder for the shell', () => {
    expect(linuxResumeCommand({ session: SESSION, projectPath: "/home/claude/it's here" })).toBe(
      `cd '/home/claude/it'\\''s here' && claude --resume ${SESSION}`,
    );
  });

  it('gives nothing for an id that is not a session, or a folder with a line break', () => {
    expect(linuxResumeCommand({ session: '$(reboot)', projectPath: '/home/x' })).toBeNull();
    expect(linuxResumeCommand({ session: null, projectPath: '/home/x' })).toBeNull();
    expect(linuxResumeCommand({ session: SESSION, projectPath: '/home/x\nreboot' })).toBeNull();
  });
});
