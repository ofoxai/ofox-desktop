import { generateKeyPairSync, verify } from "node:crypto";
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, describe, expect, it } from "vitest";

describe("desktop update signing", () => {
  const directories: string[] = [];

  afterEach(() => {
    for (const directory of directories.splice(0)) {
      rmSync(directory, { recursive: true, force: true });
    }
  });

  function signManifest(mismatchedKey = false) {
    const directory = mkdtempSync(join(tmpdir(), "ofox-update-test-"));
    directories.push(directory);
    const latest = join(directory, "latest.json");
    const envelope = join(directory, "latest.signed.json");
    const keys = generateKeyPairSync("ed25519");
    const pin = mismatchedKey
      ? generateKeyPairSync("ed25519").publicKey
      : keys.publicKey;
    const publicKey = pin.export({ type: "spki", format: "der" }).subarray(-32);
    const manifest = Buffer.from(
      JSON.stringify({
        version: "99.0.0",
        downloads: {
          "windows-x86_64":
            "https://desktop.ofox.ai/release/windows/x64/ofox_desktop_99.0.0.exe",
        },
        sha256: { "windows-x86_64": "a".repeat(64) },
      }) + "\n",
    );
    writeFileSync(latest, manifest);
    const command = spawnSync(
      process.execPath,
      ["scripts/sign-desktop-update.mjs", latest, envelope],
      {
        encoding: "utf8",
        env: {
          ...process.env,
          OFOX_UPDATE_PRIVATE_KEY: keys.privateKey.export({
            type: "pkcs8",
            format: "pem",
          }) as string,
          OFOX_UPDATE_PUBLIC_KEY: publicKey.toString("base64"),
        },
      },
    );
    return { command, envelope, keys, manifest };
  }

  it("signs the exact published manifest, including the installer digest", () => {
    const { command, envelope, keys, manifest } = signManifest();
    expect(command.stderr).toBe("");
    expect(command.status).toBe(0);
    const signed = JSON.parse(readFileSync(envelope, "utf8"));
    const signature = Buffer.from(signed.signature, "base64");
    expect(Buffer.from(signed.manifest, "base64")).toEqual(manifest);
    expect(verify(null, manifest, keys.publicKey, signature)).toBe(true);
    expect(
      verify(
        null,
        Buffer.concat([manifest, Buffer.from(" ")]),
        keys.publicKey,
        signature,
      ),
    ).toBe(false);
  });

  it("fails if the release signing key differs from the application pin", () => {
    const { command } = signManifest(true);
    expect(command.status).not.toBe(0);
    expect(command.stderr).toContain("configured update public key");
  });
});
