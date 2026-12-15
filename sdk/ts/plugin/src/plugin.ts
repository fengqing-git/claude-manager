import type * as toolsModule from "claude-manager:plugin/tools@1.0.0";
import { ApiError } from "./errors";
import * as log from "./log";
import { stopNow } from "./stop";

/** What the app gives the plugin when it starts. */
export interface Config {
  /** The plugin's slug, as in its manifest. */
  readonly plugin: string;
  readonly version: string;
  /** `app`, or `account` for a plugin attached to accounts. */
  readonly kind: string;
  /** The accounts a plugin of kind `account` is attached to, by id. */
  readonly accounts: readonly string[];
  /** The permissions the person granted, `storage` among them. */
  readonly permissions: readonly string[];
  /**
   * The language the app showed when the plugin started: `zh-TW`, `zh-CN`, `en` or `ja`. The
   * plugin is not restarted when the person changes it.
   */
  readonly language: string;
  /** All the app gave, what later versions add included. */
  readonly raw: Readonly<Record<string, unknown>>;
}

export interface PluginDefinition {
  /**
   * Called once, before anything else. It may go on for as long as the plugin runs, such as to
   * follow events: `clock.sleep` and a subscription's `next` return at once when the plugin is
   * stopping. What it throws ends the plugin and shows in its log.
   */
  start(config: Config): void | Promise<void>;
  /** The plugin is about to end, as when it is turned off, updated or removed. */
  stop?(): void | Promise<void>;
  /** A page of the plugin sent `message`. */
  onMessage?(page: string, message: unknown): void | Promise<void>;
}

/** A tool Claude can call in the conversations of the accounts the plugin is attached to. */
export interface Tool {
  readonly name: string;
  /** Tells Claude what the tool does and when to use it. */
  readonly description: string;
  /** What the tool takes, as a JSON Schema. */
  readonly inputSchema: object;
  /** Answers with what it returns, as JSON; what it throws tells Claude what went wrong. */
  call(args: unknown, account: string): unknown;
}

export interface AccountPluginDefinition extends PluginDefinition {
  readonly tools: readonly Tool[];
}

/** A plugin of kind `app`: `export const { lifecycle, uiMessages } = plugin({ … })`. */
export function plugin(definition: PluginDefinition) {
  return {
    lifecycle: {
      async start(config: string): Promise<void> {
        let parsed: unknown;
        try {
          parsed = JSON.parse(config);
        } catch (error) {
          throw `the app's config is not JSON: ${String(error)}`;
        }
        try {
          await definition.start(configOf(parsed));
        } catch (error) {
          throw describe(error);
        }
      },
      async stop(): Promise<void> {
        stopNow();
        try {
          await definition.stop?.();
        } catch (error) {
          log.error("stop failed:", error);
        }
      },
    },
    uiMessages: {
      async onMessage(page: string, json: string): Promise<void> {
        if (definition.onMessage === undefined) {
          return;
        }
        let message: unknown;
        try {
          message = JSON.parse(json);
        } catch {
          log.warn(`page ${page} sent something that is not JSON`);
          return;
        }
        try {
          await definition.onMessage(page, message);
        } catch (error) {
          log.error(`the message of page ${page} failed:`, error);
        }
      },
    },
  };
}

/** A plugin of kind `account`: `export const { lifecycle, uiMessages, tools } = accountPlugin({ … })`. */
export function accountPlugin(definition: AccountPluginDefinition) {
  const tools = definition.tools;
  return {
    ...plugin(definition),
    tools: {
      async list(): Promise<toolsModule.ToolDef[]> {
        return tools.map((tool) => ({
          name: tool.name,
          description: tool.description,
          inputSchema: JSON.stringify(tool.inputSchema),
        }));
      },
      async call(account: string, name: string, args: string): Promise<string> {
        const tool = tools.find((tool) => tool.name === name);
        if (tool === undefined) {
          throw { message: `there is no tool ${name}` } satisfies toolsModule.ToolError;
        }
        let input: unknown;
        try {
          input = JSON.parse(args);
        } catch {
          throw { message: "the arguments are not JSON" } satisfies toolsModule.ToolError;
        }
        try {
          return JSON.stringify((await tool.call(input, account)) ?? null);
        } catch (error) {
          throw { message: describe(error) } satisfies toolsModule.ToolError;
        }
      },
    },
  };
}

function configOf(value: unknown): Config {
  const raw = (typeof value === "object" && value !== null && !Array.isArray(value) ? value : {}) as Record<string, unknown>;
  const text = (key: string) => (typeof raw[key] === "string" ? raw[key] : "");
  const texts = (key: string) => {
    const items = raw[key];
    return Array.isArray(items) ? items.filter((item): item is string => typeof item === "string") : [];
  };
  return {
    plugin: text("plugin"),
    version: text("version"),
    kind: text("kind"),
    accounts: texts("accounts"),
    permissions: texts("permissions"),
    language: text("language") || "en",
    raw,
  };
}

function describe(error: unknown): string {
  if (error instanceof ApiError) {
    return error.toString();
  }
  if (error instanceof Error) {
    return error.message;
  }
  return typeof error === "string" ? error : log.format([error]);
}
