// What the desktop frame of a 駕駛員 conversation holds in the preview, and the question 駕駛員 asks
// when the person tells it to ask something (AskUserQuestion, a card on the 協作 page).
import type { ChatDesktop, DesktopMcpServer, ItemBody } from '@/gen/proto';

/** A menu holds a lead's terminal this long before the daemon tells the goal (`Timing.menu`). */
export const MENU_TOLD_MS = 90_000;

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
    { name: 'crew', status: 'connected', source: 'cm', tools: 14, error: '' },
  ];
}

export const LEAD_USAGE: NonNullable<ChatDesktop['usage']> = {
  contextTokens: 61_200,
  contextWindow: 200_000,
  contextPercent: 31,
  rateLimits: [{ kind: 'five_hour', percentUsed: 42 }],
};

/** The person asked 駕駛員 to ask them something. */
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

/** What 駕駛員 says once the question is answered. */
export function askAnswered(choice: string): string {
  return `好，先跑 ${choice}。跑完我把結果整理給你，有失敗的會直接派給前端修。`;
}
