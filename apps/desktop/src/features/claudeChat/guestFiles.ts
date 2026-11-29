// The Linux side of the chat view, sent over the bridge's own channel when a tab opens. The full
// feature installs these with the other guest helpers in /usr/local/libexec/cm instead.
import branchSource from '../../../guest/claude-gui/branch.py?raw';
import bridgeSource from '../../../guest/claude-gui/bridge.py?raw';
import filesSource from '../../../guest/claude-gui/files.py?raw';
import gitrepoSource from '../../../guest/claude-gui/gitrepo.py?raw';
import historySource from '../../../guest/claude-gui/history.py?raw';
import mcpSourcesSource from '../../../guest/claude-gui/mcpsources.py?raw';
import notesSource from '../../../guest/claude-gui/notes.py?raw';
import manifest from '../../../guest/claude-gui/plugin/.claude-plugin/plugin.json?raw';
import announcements from '../../../guest/claude-gui/plugin/hooks/announcements.ts?raw';
import approvals from '../../../guest/claude-gui/plugin/hooks/approvals.ts?raw';
import attention from '../../../guest/claude-gui/plugin/hooks/attention.ts?raw';
import channel from '../../../guest/claude-gui/plugin/hooks/channel.ts?raw';
import commands from '../../../guest/claude-gui/plugin/hooks/commands.ts?raw';
import details from '../../../guest/claude-gui/plugin/hooks/details.ts?raw';
import effort from '../../../guest/claude-gui/plugin/hooks/effort.ts?raw';
import expiry from '../../../guest/claude-gui/plugin/hooks/expiry.ts?raw';
import hello from '../../../guest/claude-gui/plugin/hooks/hello.ts?raw';
import hooks from '../../../guest/claude-gui/plugin/hooks/hooks.json?raw';
import journal from '../../../guest/claude-gui/plugin/hooks/journal.ts?raw';
import mcp from '../../../guest/claude-gui/plugin/hooks/mcp.ts?raw';
import model from '../../../guest/claude-gui/plugin/hooks/model.ts?raw';
import modes from '../../../guest/claude-gui/plugin/hooks/modes.ts?raw';
import monitor from '../../../guest/claude-gui/plugin/hooks/monitor.ts?raw';
import printed from '../../../guest/claude-gui/plugin/hooks/printed.ts?raw';
import register from '../../../guest/claude-gui/plugin/hooks/register.ts?raw';
import renewal from '../../../guest/claude-gui/plugin/hooks/renewal.tsx?raw';
import sessions from '../../../guest/claude-gui/plugin/hooks/sessions.ts?raw';
import suggest from '../../../guest/claude-gui/plugin/hooks/suggest.ts?raw';
import tasks from '../../../guest/claude-gui/plugin/hooks/tasks.ts?raw';
import worktree from '../../../guest/claude-gui/plugin/hooks/worktree.ts?raw';
import subagentsSource from '../../../guest/claude-gui/subagents.py?raw';
import worktreesSource from '../../../guest/claude-gui/worktrees.py?raw';

/**
 * What `python3 -I -c` runs: the first line of its input, a JSON string, as its own program. The
 * program goes on the input because it is past what Linux takes in one argument (128 KiB).
 */
export const BRIDGE_LOADER =
  'import json,sys;exec(compile(json.loads(sys.stdin.readline(1<<22)),"bridge","exec"))';

/**
 * One program, so the bridge finds the functions of the other files as its own. The bridge comes
 * last: it starts the program. `guestFiles.test.ts` holds this to the guest's folder and to the
 * order its own tests run the files in.
 */
export const BRIDGE_SOURCE = [
  historySource,
  subagentsSource,
  branchSource,
  gitrepoSource,
  worktreesSource,
  filesSource,
  notesSource,
  mcpSourcesSource,
  bridgeSource,
].join('\n');

/** Every file the plugin runs on; `guestFiles.test.ts` holds this to the plugin's folder. */
export const PLUGIN_FILES: Readonly<Record<string, string>> = {
  '.claude-plugin/plugin.json': manifest,
  'hooks/announcements.ts': announcements,
  'hooks/approvals.ts': approvals,
  'hooks/attention.ts': attention,
  'hooks/channel.ts': channel,
  'hooks/commands.ts': commands,
  'hooks/details.ts': details,
  'hooks/effort.ts': effort,
  'hooks/expiry.ts': expiry,
  'hooks/hello.ts': hello,
  'hooks/hooks.json': hooks,
  'hooks/journal.ts': journal,
  'hooks/mcp.ts': mcp,
  'hooks/model.ts': model,
  'hooks/modes.ts': modes,
  'hooks/monitor.ts': monitor,
  'hooks/printed.ts': printed,
  'hooks/register.ts': register,
  'hooks/renewal.tsx': renewal,
  'hooks/sessions.ts': sessions,
  'hooks/suggest.ts': suggest,
  'hooks/tasks.ts': tasks,
  'hooks/worktree.ts': worktree,
};
