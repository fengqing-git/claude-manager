import { describe, expect, it } from 'vitest';
import { leadSlashOf } from './leadSlash';

describe('a slash command typed to 監工', () => {
  it('shows the app’s own panel for what the app answers itself', () => {
    for (const typed of ['/mcp', ' /mcp ', '/usage', '/cost', '/context']) {
      expect(leadSlashOf(typed), typed).toBe('panel');
    }
  });

  it('opens the terminal for a command that draws a menu there', () => {
    for (const typed of ['/config', '/permissions', '/agents', '/model', '/effort', '/resume']) {
      expect(leadSlashOf(typed), typed).toBe('terminal');
    }
  });

  it('just sends what needs no menu', () => {
    for (const typed of ['/mcp reconnect figma', '/model sonnet', '/compact', 'hello', '/clear']) {
      expect(leadSlashOf(typed), typed).toBe('send');
    }
  });
});
