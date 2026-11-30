// What the desktop frame of a 監工 conversation holds in the preview, and the question 監工 asks
// when the person tells it to ask something (AskUserQuestion, a card on the 協作 page).
import type { ChatDesktop, ChatRef, DesktopMcpServer, ItemBody } from '@/gen/proto';

/** A menu holds a lead's terminal this long before the daemon tells the goal (`Timing.menu`). */
export const MENU_TOLD_MS = 90_000;

/** The desktop frame of a conversation whose plugin said hello (its version named). */
export function readyFrame(chat: ChatRef): ChatDesktop {
  return {
    chat,
    org: { usesPluginDir: true, pluginVersion: '0.1.3', tier: 'user', hasSkippedPrompt: false },
    plan: [],
    commands: [],
    modes: {
      isSwitchingFast: false,
      outputStyles: [],
      isStyleListComplete: false,
      isStyleLocked: false,
      isSwitchingStyle: false,
    },
    ultracode: { isOn: false, isSwitching: false, unanswered: 0 },
    streamChars: 0,
    tasks: [],
  };
}

/** The lead's MCP servers: Figma failed, as in the customer's report, until reconnected. */
export function leadMcpServers(isFigmaBack: boolean): DesktopMcpServer[] {
  return [
    isFigmaBack
      ? { name: 'figma', status: 'connected', source: 'user', tools: 12, error: '' }
      : {
          name: 'figma',
          status: 'failed',
          source: 'user',
          error: 'Connection closed: the server stopped answering',
        },
    { name: 'github', status: 'connected', source: 'user', tools: 38, error: '' },
    { name: 'team', status: 'connected', source: 'cm', tools: 14, error: '' },
  ];
}

export const LEAD_USAGE: NonNullable<ChatDesktop['usage']> = {
  contextTokens: 61_200,
  contextWindow: 200_000,
  contextPercent: 31,
  rateLimits: [{ kind: 'five_hour', percentUsed: 42 }],
};

/** The person asked 監工 to ask them something. */
export function isAskRequest(text: string): boolean {
  return /\bask\b|問|问|詢|询/i.test(text);
}

/** The card AskUserQuestion makes. */
export function askCard(): ItemBody {
  return {
    kind: 'card',
    ask: {
      kind: 'question',
      questions: [
        {
          text: '測試要先跑哪一邊？',
          header: '測試',
          options: [
            { label: 'macOS', description: '先在這台電腦上跑完整測試' },
            { label: 'Windows', description: '先裝到 Windows 測試機' },
          ],
          isMulti: false,
        },
      ],
    },
    state: { state: 'pending' },
  };
}

/** What 監工 says once the question is answered. */
export function askAnswered(choice: string): string {
  return `好，先跑 ${choice}。跑完我把結果整理給你，有失敗的會直接派給程式設計修。`;
}
