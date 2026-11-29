import type { MockTeamTools } from '../team';

/** What a scripted program can do with its terminal. */
export interface ProgramContext {
  write(text: string): void;
  exit(code: number): void;
  schedule(milliseconds: number, task: () => void): void;
  columns(): number;
  cwd: string;
  account: {
    name: string;
    command: string;
    email: string | null;
    proxyName: string | null;
    exitIp: string | null;
  };
  /** The account's `mcp__team__*` tools, for a scripted leader. */
  team?: MockTeamTools;
  /** A shell somewhere else (an SSH server): who is signed in, and what it greets with. */
  login?: { user: string; home: string; banner: string };
}

/** A fake program running in a mock terminal session. */
export interface ScriptProgram {
  start(): void;
  input(text: string): void;
  resize(): void;
  dispose(): void;
}
