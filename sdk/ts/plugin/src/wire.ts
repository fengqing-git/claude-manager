import { TYPES } from "./generated/wire";

/** How the app's JSON of one type of the API is read (see `just sdk-gen`). */
export type WireType =
  | readonly ["r", ReadonlyArray<readonly [string, string] | readonly [string, string, string]>]
  | readonly ["e", Readonly<Record<string, string>>, number]
  | readonly ["v", string | null, string | null, Readonly<Record<string, readonly [string] | readonly [string, string]>>, number];

export class WireError extends Error {
  override name = "WireError";
}

/** Reads the app's JSON as the type of the API that `code` stands for; nothing when it is `null`. */
export function decode(code: string | null, json: unknown): unknown {
  return code === null ? undefined : read(code, json, "");
}

function read(code: string, json: unknown, path: string): unknown {
  const inner = code.slice(1);
  switch (code[0]) {
    case "s":
      return expect(json, "string", path);
    case "b":
      return expect(json, "boolean", path);
    case "n":
      return expect(json, "number", path);
    case "B":
      return BigInt(expect(json, "number", path) as number);
    case "j":
      return JSON.stringify(json ?? null);
    case "?":
      return json === null || json === undefined ? undefined : read(inner, json, path);
    case "[":
      return list(json, path).map((item, index) => read(inner, item, `${path}[${index}]`));
    case "{":
      return Object.entries(object(json, path)).map(([key, item]) => [key, read(inner, item, `${path}.${key}`)]);
    case "@":
      return named(inner, json, path);
  }
  throw new WireError(`${where(path)}: no type ${code}`);
}

function named(name: string, json: unknown, path: string): unknown {
  const type = TYPES[name];
  if (type === undefined) {
    throw new WireError(`${where(path)}: no type ${name}`);
  }
  switch (type[0]) {
    case "r": {
      const fields = object(json, path);
      const record: Record<string, unknown> = {};
      for (const field of type[1]) {
        const [js, wire, code] = field.length === 3 ? field : [field[0], field[0], field[1]];
        record[js] = read(code, fields[wire] ?? null, `${path}.${wire}`);
      }
      return record;
    }
    case "e": {
      const wire = expect(json, "string", path) as string;
      const known = type[1][wire];
      if (known !== undefined) {
        return known;
      }
      if (type[2]) {
        return "unknown";
      }
      throw new WireError(`${where(path)}: ${name} has no case ${wire}`);
    }
    case "v": {
      const [, tag, content, cases, unknown] = type;
      const [wire, payload] = tagged(json, tag, content, path);
      const known = cases[wire];
      if (known === undefined) {
        if (unknown) {
          return { tag: "unknown" };
        }
        throw new WireError(`${where(path)}: ${name} has no case ${wire}`);
      }
      return known.length === 2 ? { tag: known[0], val: read(known[1], payload, path) } : { tag: known[0] };
    }
  }
}

/** The case of a variant and what it carries, by how the app tags it. */
function tagged(json: unknown, tag: string | null, content: string | null, path: string): [string, unknown] {
  if (tag === null) {
    if (typeof json === "string") {
      return [json, null];
    }
    const entries = Object.entries(object(json, path));
    if (entries.length === 1 && entries[0] !== undefined) {
      return entries[0];
    }
    throw new WireError(`${where(path)}: expected a string or an object of one key`);
  }
  const fields = object(json, path);
  const wire = expect(fields[tag] ?? null, "string", `${path}.${tag}`) as string;
  return [wire, content === null ? fields : (fields[content] ?? null)];
}

function expect(json: unknown, type: "string" | "boolean" | "number", path: string): unknown {
  if (typeof json !== type) {
    throw new WireError(`${where(path)}: expected a ${type}, found ${JSON.stringify(json) ?? "nothing"}`);
  }
  return json;
}

function list(json: unknown, path: string): unknown[] {
  if (!Array.isArray(json)) {
    throw new WireError(`${where(path)}: expected a list, found ${JSON.stringify(json) ?? "nothing"}`);
  }
  return json;
}

function object(json: unknown, path: string): Record<string, unknown> {
  if (typeof json !== "object" || json === null || Array.isArray(json)) {
    throw new WireError(`${where(path)}: expected an object, found ${JSON.stringify(json) ?? "nothing"}`);
  }
  return json as Record<string, unknown>;
}

function where(path: string): string {
  return path === "" ? "the payload" : path.replace(/^\./, "");
}
