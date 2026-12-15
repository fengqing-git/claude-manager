// The page side of the bridge between a plugin's pages and Claude Manager (bridge 1).
//
//     const app = await connect();
//     app.onMessage((value) => render(value));
//     await app.send({ kind: "refresh" });

/** Where the app shows the page, as the manifest's `ui.placements[].where` says. */
export type Where = "sidebar" | "settings" | "crewPanel" | "toolbar" | "window";

/** How the app looks now; the page should look the same. */
export interface Appearance {
  readonly theme: "light" | "dark";
  /** `zh-TW`, `zh-CN`, `en` or `ja`. */
  readonly locale: string;
  /** Use little or no animation. */
  readonly reducedMotion: boolean;
  /** The app's colors, corner radii, spacing and fonts by name, such as `--cm-text`, already worked out. */
  readonly variables: Readonly<Record<string, string>>;
}

/**
 * Why a page could not connect (`not-connected`), or why a message did not reach the plugin:
 * `too-large` (over 1 MiB of JSON), `too-often` (over 30 a second), `not-running` (the plugin is
 * stopped or turned off) or `failed`.
 */
export type BridgeErrorCode = "not-connected" | "too-large" | "too-often" | "not-running" | "failed";

export class BridgeError extends Error {
  readonly code: BridgeErrorCode;

  constructor(code: BridgeErrorCode, message: string) {
    super(message);
    this.name = "BridgeError";
    this.code = code;
  }
}

export interface App {
  /** The placement's `id` in the manifest. */
  readonly page: string;
  readonly where: Where;
  readonly appearance: Appearance;
  /** Called when the theme, language or text size of the app changes. Returns a function that stops it. */
  onAppearance(listener: (appearance: Appearance) => void): () => void;
  /**
   * Sends `value`, as JSON, to the plugin's `onMessage`. Resolves once the plugin has it; an
   * answer, if any, comes from the plugin with `ui.post`. Rejects with a {@link BridgeError}.
   */
  send(value: unknown): Promise<void>;
  /**
   * Called with each message the plugin posts, read from JSON. Messages that came before the
   * first listener go to it, in order. Returns a function that stops it.
   */
  onMessage(listener: (value: unknown) => void): () => void;
  /**
   * Keeps the app told of the height of `element` (the page's body by default) with its margins,
   * for placements whose height follows the page: `settings` and `toolbar`. Returns a function
   * that stops it.
   */
  fitHeight(element?: Element): () => void;
}

const BRIDGE = 1;
const WAIT_MS = 5_000;
const MAX_JSON_BYTES = 1024 * 1024;
const WHERE: readonly string[] = ["sidebar", "settings", "crewPanel", "toolbar", "window"];
const SEND_ERRORS: readonly string[] = ["too-large", "too-often", "not-running", "failed"];

let connecting: Promise<App> | undefined;

/**
 * Connects the page to Claude Manager: the app answers with the page's placement and its
 * appearance, which is put on `<html>` at once and whenever it changes (`--cm-` variables,
 * `color-scheme`, `lang`, and the attributes `data-cm-theme` and `data-cm-reduced-motion`).
 * Rejects with a {@link BridgeError} `not-connected` when the page is not opened in Claude
 * Manager, after 5 seconds at most. Later calls give the same connection.
 */
export function connect(): Promise<App> {
  connecting ??= new Promise<App>((resolve, reject) => {
    if (window.parent === window) {
      reject(notConnected());
      return;
    }
    const timer = setTimeout(() => {
      window.removeEventListener("message", onPort);
      reject(notConnected());
    }, WAIT_MS);
    const onPort = (event: MessageEvent) => {
      const port = event.ports[0];
      if (event.source !== window.parent || !isObject(event.data) || event.data["type"] !== "cm-plugin:port") {
        return;
      }
      if (event.data["bridge"] !== BRIDGE || port === undefined) {
        return;
      }
      window.removeEventListener("message", onPort);
      new Bridge(port, (app) => {
        clearTimeout(timer);
        resolve(app);
      });
    };
    window.addEventListener("message", onPort);
    window.parent.postMessage({ type: "cm-plugin:connect", bridge: BRIDGE }, "*");
  });
  return connecting;
}

function notConnected(): BridgeError {
  return new BridgeError(
    "not-connected",
    "This page did not connect to Claude Manager: it works only when the app shows it, as a page of an installed plugin.",
  );
}

class Bridge implements App {
  page = "";
  where: Where = "sidebar";
  appearance: Appearance = { theme: "light", locale: "en", reducedMotion: false, variables: {} };

  readonly #port: MessagePort;
  readonly #ready: (app: App) => void;
  readonly #appearanceListeners = new Set<(appearance: Appearance) => void>();
  readonly #messageListeners = new Set<(value: unknown) => void>();
  readonly #early: unknown[] = [];
  readonly #sending = new Map<number, { resolve: () => void; reject: (error: BridgeError) => void }>();
  #started = false;
  #nextId = 1;

  constructor(port: MessagePort, ready: (app: App) => void) {
    this.#port = port;
    this.#ready = ready;
    port.onmessage = (event) => this.#receive(event.data);
  }

  onAppearance(listener: (appearance: Appearance) => void): () => void {
    this.#appearanceListeners.add(listener);
    return () => this.#appearanceListeners.delete(listener);
  }

  send(value: unknown): Promise<void> {
    const json = JSON.stringify(value);
    if (json === undefined) {
      return Promise.reject(new TypeError("send takes a value that JSON can hold"));
    }
    if (json.length > MAX_JSON_BYTES / 3 && new TextEncoder().encode(json).length > MAX_JSON_BYTES) {
      return Promise.reject(new BridgeError("too-large", "A message holds at most 1 MiB of JSON."));
    }
    const id = this.#nextId++;
    return new Promise((resolve, reject) => {
      this.#sending.set(id, { resolve, reject });
      this.#port.postMessage({ type: "message", id, json });
    });
  }

  onMessage(listener: (value: unknown) => void): () => void {
    this.#messageListeners.add(listener);
    if (this.#early.length > 0) {
      const early = this.#early.splice(0);
      queueMicrotask(() => early.forEach((value) => listener(value)));
    }
    return () => this.#messageListeners.delete(listener);
  }

  fitHeight(element: Element = document.body): () => void {
    let sent = -1;
    let frame = 0;
    const measure = () => {
      frame = 0;
      const style = getComputedStyle(element);
      const px = Math.ceil(element.getBoundingClientRect().height + parseFloat(style.marginTop) + parseFloat(style.marginBottom));
      if (Number.isFinite(px) && px !== sent) {
        sent = px;
        this.#port.postMessage({ type: "height", px });
      }
    };
    const observer = new ResizeObserver(() => {
      frame ||= requestAnimationFrame(measure);
    });
    observer.observe(element);
    measure();
    return () => {
      observer.disconnect();
      cancelAnimationFrame(frame);
    };
  }

  #receive(data: unknown): void {
    if (!isObject(data)) {
      return;
    }
    switch (data["type"]) {
      case "init": {
        const appearance = appearanceOf(data["appearance"]);
        if (this.#started || typeof data["page"] !== "string" || !WHERE.includes(data["where"] as string) || !appearance) {
          return;
        }
        this.#started = true;
        this.page = data["page"];
        this.where = data["where"] as Where;
        this.#apply(appearance);
        this.#ready(this);
        return;
      }
      case "appearance": {
        const appearance = appearanceOf(data["appearance"]);
        if (this.#started && appearance) {
          this.#apply(appearance);
          this.#appearanceListeners.forEach((listener) => listener(appearance));
        }
        return;
      }
      case "message": {
        if (typeof data["json"] !== "string") {
          return;
        }
        let value: unknown;
        try {
          value = JSON.parse(data["json"]);
        } catch {
          return;
        }
        if (this.#messageListeners.size === 0) {
          this.#early.push(value);
        } else {
          this.#messageListeners.forEach((listener) => listener(value));
        }
        return;
      }
      case "sent": {
        const id = data["id"];
        const sending = typeof id === "number" ? this.#sending.get(id) : undefined;
        if (sending === undefined) {
          return;
        }
        this.#sending.delete(id as number);
        const error = data["error"];
        if (error === undefined) {
          sending.resolve();
        } else {
          const code = (SEND_ERRORS.includes(error as string) ? error : "failed") as BridgeErrorCode;
          sending.reject(new BridgeError(code, `The message did not reach the plugin (${code}).`));
        }
        return;
      }
    }
  }

  #apply(appearance: Appearance): void {
    const root = document.documentElement;
    for (const name of Object.keys(this.appearance.variables)) {
      if (!(name in appearance.variables)) {
        root.style.removeProperty(name);
      }
    }
    for (const [name, value] of Object.entries(appearance.variables)) {
      root.style.setProperty(name, value);
    }
    root.style.colorScheme = appearance.theme;
    root.lang = appearance.locale;
    root.dataset["cmTheme"] = appearance.theme;
    root.toggleAttribute("data-cm-reduced-motion", appearance.reducedMotion);
    this.appearance = appearance;
  }
}

function appearanceOf(value: unknown): Appearance | undefined {
  if (!isObject(value)) {
    return undefined;
  }
  const variables: Record<string, string> = {};
  if (isObject(value["variables"])) {
    for (const [name, text] of Object.entries(value["variables"])) {
      if (name.startsWith("--cm-") && typeof text === "string") {
        variables[name] = text;
      }
    }
  }
  return {
    theme: value["theme"] === "dark" ? "dark" : "light",
    locale: typeof value["locale"] === "string" ? value["locale"] : "en",
    reducedMotion: value["reducedMotion"] === true,
    variables,
  };
}

function isObject(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}
