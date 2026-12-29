// @vitest-environment node
import { readFileSync, readdirSync } from "node:fs";
import { expect, it } from "vitest";

const directory = new URL("../../src-tauri/", import.meta.url);
const read = (name: string) =>
  JSON.parse(readFileSync(new URL(name, directory), "utf8"));
const base = read("tauri.conf.json").app.security;
const configs = readdirSync(directory).filter((name) =>
  /^tauri(?:\.[^.]+)?\.conf\.json$/.test(name),
);

// Regional APIs and custom providers use native commands. Only the app
// origin and Tauri's two IPC transports belong in the renderer allowlist.
it.each(configs)(
  "%s restricts renderer connections to self and IPC",
  (name) => {
    const { csp } = { ...base, ...read(name).app?.security };
    expect(csp).toBeTypeOf("string");
    const directives = (csp as string)
      .split(";")
      .map((directive) => directive.trim().split(/\s+/))
      .filter(([key]) => key.toLowerCase() === "connect-src");
    expect(directives).toHaveLength(1);
    expect(directives[0].slice(1).sort()).toEqual([
      "'self'",
      "http://ipc.localhost",
      "ipc:",
    ]);
  },
);
