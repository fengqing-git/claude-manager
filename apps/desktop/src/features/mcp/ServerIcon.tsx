import {
  AppWindow,
  Globe,
  Link2,
  MessageSquareWarning,
  Network,
  SquareTerminal,
} from 'lucide-react';
import type { McpServer } from '@/ipc/types';
import { isChromeDevtools, isClaudeFeedback, isClaudePages } from './mcpServer';

/** A command, an address reached through this computer, or one on the internet. */
export function ServerIcon({ server }: { server: McpServer }) {
  if (isChromeDevtools(server)) return <AppWindow />;
  if (isClaudeFeedback(server)) return <MessageSquareWarning />;
  if (isClaudePages(server)) return <Link2 />;
  if ('stdio' in server.transport) return <SquareTerminal />;
  return server.route === 'direct' ? <Globe /> : <Network />;
}
