import { CornerDownRight, Handshake, Plug } from 'lucide-react';
import { describe, expect, it } from 'vitest';
import { toolIcon } from './toolIcon';

describe('the picture at the head of a call', () => {
  it.each(['report', 'ask', 'board', 'wait', 'job', 'note', 'machines'])(
    'is the crew’s for a member’s own %s',
    (name) => {
      expect(toolIcon(`mcp__task__${name}`)).toBe(Handshake);
    },
  );

  it.each(['start_session', 'send_to_session', 'list_sessions', 'set_session_model'])(
    'is the sub-sessions’ for %s',
    (name) => {
      expect(toolIcon(`mcp__cm__${name}`)).toBe(CornerDownRight);
    },
  );

  it('is a plug for a tool of a server this page knows nothing of', () => {
    for (const tool of ['mcp__notes__add', 'mcp__task__later', 'mcp__cm__later']) {
      expect(toolIcon(tool), tool).toBe(Plug);
    }
  });
});
