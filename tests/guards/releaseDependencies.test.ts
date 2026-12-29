// @vitest-environment node
import { readFileSync } from "node:fs";
import { parse } from "smol-toml";
import { expect, it } from "vitest";

const read = (path: string) =>
  readFileSync(path, "utf8").replaceAll("\r\n", "\n");

it("documents the same Tauri runtime that Cargo requires and ships", () => {
  const lock = parse(read("src-tauri/Cargo.lock"));
  const packages = lock.package as { name: string; version: string }[];
  const tauri = packages.filter(({ name }) => name === "tauri");
  expect(tauri).toHaveLength(1);
  const runtime = tauri[0].version;
  const manifest = parse(read("src-tauri/Cargo.toml"));
  expect(manifest).toMatchObject({
    dependencies: { tauri: { version: `=${runtime}` } },
  });
  expect(read("docs/branch-packages.md")).toContain(`Tauri ${runtime}`);
});

it.each([
  [".github/workflows/release.yml", 2],
  [".github/workflows/branch-packages.yml", 2],
  ["scripts/release.sh", 1],
] as const)(
  "requires the lockfile for every build in %s",
  (filename, count) => {
    const commands = read(filename)
      .split("\n")
      .filter((line) => /^\s*(?:if |run: )?pnpm tauri build\b/.test(line));
    expect(commands).toHaveLength(count);
    for (const command of commands)
      expect(command).toMatch(/ -- --locked(?:;|$)/);
  },
);

it("checks both native CI jobs against the committed dependency graph", () => {
  const commands = read(".github/workflows/ci.yml")
    .split("\n")
    .filter((line) => /^\s*run: cargo (?:clippy|test)\b/.test(line));
  expect(commands).toHaveLength(4);
  for (const command of commands) expect(command).toMatch(/ --locked\b/);
});

it("checks the Windows test runner against the same lockfile", () => {
  const commands = read("scripts/test-windows.ps1")
    .split("\n")
    .filter((line) => /@\("(?:clippy|test|build|tauri", "build)"/.test(line));
  expect(commands.length).toBeGreaterThanOrEqual(5);
  for (const command of commands) expect(command).toContain('"--locked"');
});
