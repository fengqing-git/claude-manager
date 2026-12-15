// @ts-check
// The sidebar page of 帳號動態: the latest changes of the accounts, newest first, as they come.
// It asks the plugin for the changes it kept, then adds each one the plugin posts.

(() => {
  /** As many changes as the plugin keeps. */
  const KEPT = 50;
  const MINUTE = 60_000;
  const SVG = "http://www.w3.org/2000/svg";

  /** @typedef {Array<[string, Record<string, string>]>} Shapes */
  /** @type {Shapes} */
  const DOTS = [
    ["circle", { cx: "3.5", cy: "8", r: "1.5" }],
    ["circle", { cx: "8", cy: "8", r: "1.5" }],
    ["circle", { cx: "12.5", cy: "8", r: "1.5" }],
  ];
  /** @type {Record<What, Shapes>} What each kind of change shows, in a 16 × 16 box. */
  const GLYPHS = {
    running: [["path", { d: "M5.5 3.9v8.2c0 .6.6.9 1.1.6l6.4-4.1a.7.7 0 0 0 0-1.2L6.6 3.3c-.5-.3-1.1 0-1.1.6z" }]],
    stopped: [["rect", { x: "4.25", y: "4.25", width: "7.5", height: "7.5", rx: "1.6" }]],
    failed: [
      ["rect", { x: "7.1", y: "3", width: "1.8", height: "6.6", rx: ".9" }],
      ["circle", { cx: "8", cy: "12.4", r: "1.1" }],
    ],
    starting: DOTS,
    stopping: DOTS,
    deleting: DOTS,
    added: [
      ["rect", { x: "7.2", y: "3.5", width: "1.6", height: "9", rx: ".8" }],
      ["rect", { x: "3.5", y: "7.2", width: "9", height: "1.6", rx: ".8" }],
    ],
    removed: [["rect", { x: "3.5", y: "7.2", width: "9", height: "1.6", rx: ".8" }]],
  };
  /** A pause, for the notice that the plugin is not running. */
  /** @type {Shapes} */
  const PAUSE = [
    ["rect", { x: "4.5", y: "3.5", width: "2.4", height: "9", rx: "1" }],
    ["rect", { x: "9.1", y: "3.5", width: "2.4", height: "9", rx: "1" }],
  ];
  /** A pulse, for the page with nothing to show yet; drawn with strokes in a 24 × 24 box. */
  /** @type {Shapes} */
  const PULSE = [["path", { d: "M3 12h4l2.5-6 5 12 2.5-6h4" }]];
  const WHATS = Object.keys(GLYPHS);
  const CAUSES = ["proxy", "disk", "virtualization", "linux"];

  /** @type {import("@claude-manager/plugin/ui").App | undefined} */
  let app;
  /** @type {Entry[]} */
  let entries = [];
  /** The changes shown, by {@link keyOf}, so that one that comes twice shows once. */
  const shown = new Set();
  /** Changes that came while the page was open: they arrive with a highlight. */
  let arriving = new Set();
  /** @type {"all" | "failed"} */
  let filter = "all";
  let loaded = false;
  let reachable = true;
  let locale = navigator.language || "en";
  let text = textFor(locale);

  main();

  async function main() {
    try {
      app = await CMPlugin.connect();
    } catch {
      showOutside();
      return;
    }
    setLocale(app.appearance.locale);
    app.onAppearance((appearance) => {
      setLocale(appearance.locale);
      render();
    });
    app.onMessage(receive);
    for (const button of filterButtons()) {
      button.addEventListener("click", () => {
        filter = button.dataset["filter"] === "failed" ? "failed" : "all";
        render();
      });
    }
    byId("retry").addEventListener("click", () => void hello());
    byId("notice-glyph").append(icon(PAUSE, "0 0 16 16"));
    byId("empty-glyph").append(icon(PULSE, "0 0 24 24"));
    byId("page").hidden = false;
    render();
    await hello();
    setInterval(renderTimes, 30_000);
  }

  /** Asks the plugin for the changes it kept; it answers with a message of kind `entries`. */
  async function hello() {
    try {
      await app?.send({ kind: "hello" });
      reachable = true;
    } catch {
      reachable = false;
    }
    render();
  }

  /** @param {unknown} message */
  function receive(message) {
    if (!isObject(message)) {
      return;
    }
    if (message["kind"] === "entries" && Array.isArray(message["entries"])) {
      entries = message["entries"].filter(isEntry).sort(newestFirst).slice(0, KEPT);
      shown.clear();
      entries.forEach((entry) => shown.add(keyOf(entry)));
      loaded = true;
      reachable = true;
      render();
    } else if (message["kind"] === "entry" && isEntry(message["entry"])) {
      const entry = message["entry"];
      const key = keyOf(entry);
      if (shown.has(key)) {
        return;
      }
      shown.add(key);
      arriving.add(key);
      entries = [entry, ...entries].sort(newestFirst).slice(0, KEPT);
      announce(plain(entry));
      render();
    }
  }

  /** @param {string} next */
  function setLocale(next) {
    locale = next;
    text = textFor(next);
  }

  function render() {
    document.title = text.title;
    byId("title").textContent = text.title;
    byId("subtitle").textContent = text.subtitle;
    const live = byId("live");
    live.toggleAttribute("data-paused", !reachable);
    byId("live-label").textContent = reachable ? text.live : text.paused;
    const group = byId("filter");
    group.setAttribute("aria-label", text.show);
    for (const button of filterButtons()) {
      const value = button.dataset["filter"];
      button.textContent = value === "failed" ? text.failed : text.all;
      button.setAttribute("aria-pressed", String(value === filter));
    }
    byId("notice").hidden = reachable;
    byId("notice-title").textContent = text.notRunningTitle;
    byId("notice-body").textContent = text.notRunningBody;
    byId("retry").textContent = text.retry;
    renderDays();
  }

  function renderDays() {
    const now = Date.now();
    const visible = entries.filter((entry) => filter === "all" || entry.what === "failed");
    const empty = byId("empty");
    // Nothing is on its way while the plugin is not running: the notice says so on its own.
    empty.hidden = visible.length > 0 || (!loaded && !reachable);
    empty.toggleAttribute("data-loading", !loaded);
    byId("empty-title").textContent = !loaded ? text.loading : entries.length === 0 ? text.emptyTitle : "";
    byId("empty-body").textContent = !loaded ? "" : entries.length === 0 ? text.emptyBody : text.noFailures;
    /** @type {HTMLElement[]} */
    const days = [];
    /** @type {HTMLOListElement | undefined} */
    let list;
    let day = "";
    for (const entry of visible) {
      const key = dayKey(entry.at);
      if (key !== day || list === undefined) {
        day = key;
        const section = element("section", "day");
        const title = element("h2", "day-title");
        title.id = `day-${days.length}`;
        title.textContent = dayTitle(entry.at, now);
        section.setAttribute("aria-labelledby", title.id);
        list = /** @type {HTMLOListElement} */ (element("ol", "entries"));
        section.append(title, list);
        days.push(section);
      }
      list.append(entryItem(entry, now));
    }
    byId("days").replaceChildren(...days);
    arriving = new Set();
  }

  /**
   * @param {Entry} entry
   * @param {number} now
   */
  function entryItem(entry, now) {
    const item = element("li", "entry");
    item.dataset["what"] = entry.what;
    item.classList.toggle("is-arriving", arriving.has(keyOf(entry)));
    const glyph = element("span", "glyph");
    glyph.setAttribute("aria-hidden", "true");
    glyph.append(icon(GLYPHS[entry.what], "0 0 16 16"));
    const body = element("div", "body");
    const change = element("p", "change");
    const [before = "", after = ""] = text.change[entry.what].split("{name}");
    const name = element("strong", "name");
    name.textContent = entry.name;
    change.append(before, name, after);
    body.append(change);
    const why = reasonOf(entry);
    if (why) {
      const reason = element("p", "reason");
      reason.textContent = why;
      body.append(reason);
    }
    const when = /** @type {HTMLTimeElement} */ (element("time", "when"));
    when.dateTime = new Date(entry.at).toISOString();
    when.dataset["at"] = String(entry.at);
    when.textContent = timeText(entry.at, now);
    when.title = new Intl.DateTimeFormat(locale, { dateStyle: "medium", timeStyle: "short" }).format(entry.at);
    item.append(glyph, body, when);
    return item;
  }

  /** Keeps "3 minutes ago" true as time goes by. */
  function renderTimes() {
    const now = Date.now();
    for (const when of document.querySelectorAll("time[data-at]")) {
      if (when instanceof HTMLElement) {
        when.textContent = timeText(Number(when.dataset["at"]), now);
      }
    }
  }

  /**
   * @param {number} at
   * @param {number} now
   */
  function timeText(at, now) {
    const minutes = Math.floor((now - at) / MINUTE);
    if (minutes < 1) {
      return text.justNow;
    }
    if (minutes < 60) {
      return new Intl.RelativeTimeFormat(locale, { style: "short" }).format(-minutes, "minute");
    }
    return new Intl.DateTimeFormat(locale, { hour: "numeric", minute: "2-digit" }).format(at);
  }

  /** @param {number} at */
  function dayKey(at) {
    const date = new Date(at);
    return `${date.getFullYear()}-${date.getMonth()}-${date.getDate()}`;
  }

  /**
   * @param {number} at
   * @param {number} now
   */
  function dayTitle(at, now) {
    const today = new Date(now);
    const yesterday = new Date(today.getFullYear(), today.getMonth(), today.getDate() - 1);
    if (dayKey(at) === dayKey(now)) {
      return text.today;
    }
    if (dayKey(at) === dayKey(yesterday.getTime())) {
      return text.yesterday;
    }
    const year = new Date(at).getFullYear() === today.getFullYear() ? undefined : "numeric";
    return new Intl.DateTimeFormat(locale, { year, month: "long", day: "numeric", weekday: "short" }).format(at);
  }

  function showOutside() {
    const outside = textFor(navigator.language || "en");
    document.title = outside.title;
    byId("outside-title").textContent = outside.outsideTitle;
    byId("outside-body").textContent = outside.outsideBody;
    byId("outside").hidden = false;
  }

  /** Tells screen readers of a change that just came. @param {string} sentence */
  function announce(sentence) {
    const region = byId("announce");
    region.textContent = "";
    requestAnimationFrame(() => {
      region.textContent = sentence;
    });
  }

  /** @param {Entry} entry */
  function plain(entry) {
    const sentence = text.change[entry.what].replace("{name}", entry.name);
    const why = reasonOf(entry);
    return why ? `${sentence}: ${why}` : sentence;
  }

  /** Why an account could not start, in the page's language when the plugin gave a cause. */
  /** @param {Entry} entry */
  function reasonOf(entry) {
    return entry.cause === undefined ? entry.detail : text.causes[entry.cause];
  }

  /**
   * @param {Shapes} shapes
   * @param {string} viewBox
   */
  function icon(shapes, viewBox) {
    const svg = document.createElementNS(SVG, "svg");
    svg.setAttribute("viewBox", viewBox);
    svg.setAttribute("focusable", "false");
    for (const [tag, attributes] of shapes) {
      const shape = document.createElementNS(SVG, tag);
      for (const [name, value] of Object.entries(attributes)) {
        shape.setAttribute(name, value);
      }
      svg.append(shape);
    }
    return svg;
  }

  /**
   * @param {string} tag
   * @param {string} className
   */
  function element(tag, className) {
    const node = document.createElement(tag);
    node.className = className;
    return node;
  }

  /** @param {string} id */
  function byId(id) {
    const node = document.getElementById(id);
    if (node === null) {
      throw new Error(`the page has no #${id}`);
    }
    return node;
  }

  function filterButtons() {
    return /** @type {HTMLButtonElement[]} */ ([...byId("filter").querySelectorAll("button")]);
  }

  /** @param {Entry} entry */
  function keyOf(entry) {
    return `${entry.at}|${entry.account}|${entry.what}`;
  }

  /**
   * @param {Entry} a
   * @param {Entry} b
   */
  function newestFirst(a, b) {
    return b.at - a.at;
  }

  /**
   * @param {unknown} value
   * @returns {value is Record<string, unknown>}
   */
  function isObject(value) {
    return typeof value === "object" && value !== null && !Array.isArray(value);
  }

  /**
   * @param {unknown} value
   * @returns {value is Entry}
   */
  function isEntry(value) {
    return (
      isObject(value) &&
      typeof value["at"] === "number" &&
      typeof value["account"] === "string" &&
      typeof value["name"] === "string" &&
      WHATS.includes(/** @type {string} */ (value["what"])) &&
      (value["cause"] === undefined || CAUSES.includes(/** @type {string} */ (value["cause"]))) &&
      (value["detail"] === undefined || typeof value["detail"] === "string")
    );
  }
})();
