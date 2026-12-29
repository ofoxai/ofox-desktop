// @vitest-environment node
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { parse } from "smol-toml";
import { describe, expect, it } from "vitest";

const probes = [
  "verify_chatgpt_install",
  "verify_document_engine",
  "verify_tool_lifecycle",
];

describe("desktop verification probes", () => {
  it("keeps internal tools out of Tauri's binary targets", () => {
    // Tauri discovers src/bin even when an old executable came from a build cache.
    const manifest = parse(readFileSync("src-tauri/Cargo.toml", "utf8"));
    const binDir = "src-tauri/src/bin";
    const entries = existsSync(binDir) ? readdirSync(binDir) : [];
    expect(entries.filter((name) => name.startsWith("verify_"))).toEqual([]);
    expect(manifest.bin ?? []).not.toContainEqual(
      expect.objectContaining({ name: expect.stringMatching(/^verify_/) }),
    );
    for (const name of probes) {
      expect(existsSync(`src-tauri/examples/${name}.rs`)).toBe(true);
    }
    expect(manifest.example).toContainEqual(
      expect.objectContaining({ name: "verify_tool_lifecycle", test: true }),
    );
  });

  it("still builds and packages the Windows probes as separate artifacts", () => {
    const workflow = readFileSync(
      ".github/workflows/windows-probe.yml",
      "utf8",
    );
    const packager = readFileSync(
      "scripts/package-document-acceptance.ps1",
      "utf8",
    );
    for (const name of probes) {
      expect(workflow).toContain(`--example ${name}`);
      const upload = name === "verify_document_engine" ? packager : workflow;
      expect(upload).toContain(`target/release/examples/${name}.exe`);
    }
    expect(workflow).toContain(
      'Join-Path "src-tauri/target/release/examples" "$probe.exe"',
    );
  });
});

it("packages only the installer entry points and runtime Python modules", () => {
  const installers = (name: string) => {
    const config = JSON.parse(readFileSync(`src-tauri/${name}`, "utf8"));
    return Object.fromEntries(
      Object.entries(config.bundle.resources).filter(([source]) =>
        source.startsWith("../scripts/installer/"),
      ),
    );
  };
  expect(installers("tauri.conf.json")).toEqual({
    "../scripts/installer/init.sh": "_up_/scripts/installer/init.sh",
    "../scripts/installer/init.py": "_up_/scripts/installer/init.py",
    "../scripts/installer/app/*.py": "_up_/scripts/installer/app/",
  });
  for (const name of Object.keys(installers("tauri.conf.json"))) {
    expect(installers("tauri.windows.conf.json")[name]).toBeNull();
  }
});
