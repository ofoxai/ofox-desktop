import { createPrivateKey, createPublicKey, sign } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";

try {
  const [source, destination] = process.argv.slice(2);
  if (!source || !destination)
    throw new Error("Expected manifest and output paths");
  const { OFOX_UPDATE_PRIVATE_KEY, OFOX_UPDATE_PUBLIC_KEY } = process.env;
  if (!OFOX_UPDATE_PRIVATE_KEY || !OFOX_UPDATE_PUBLIC_KEY) {
    throw new Error("Update signing key configuration is missing");
  }
  let privateKey;
  try {
    privateKey = createPrivateKey(OFOX_UPDATE_PRIVATE_KEY);
  } catch {
    throw new Error("Update signing key is invalid");
  }
  if (privateKey.asymmetricKeyType !== "ed25519") {
    throw new Error("Expected an Ed25519 update signing key");
  }
  const publicKey = createPublicKey(privateKey).export({
    format: "der",
    type: "spki",
  });
  if (
    publicKey.subarray(-32).toString("base64") !== OFOX_UPDATE_PUBLIC_KEY.trim()
  ) {
    throw new Error(
      "Signing key differs from the configured update public key",
    );
  }
  const manifest = readFileSync(source);
  const { downloads, sha256 } = JSON.parse(manifest);
  if (
    !downloads ||
    !sha256 ||
    Object.keys(sha256).length === 0 ||
    Object.entries(sha256).some(
      ([platform, digest]) =>
        !Object.hasOwn(downloads, platform) ||
        typeof digest !== "string" ||
        !/^[0-9a-f]{64}$/.test(digest),
    )
  ) {
    throw new Error("Update manifest contains invalid installer digests");
  }
  const signature = sign(null, manifest, privateKey);
  writeFileSync(
    destination,
    JSON.stringify({
      manifest: manifest.toString("base64"),
      signature: signature.toString("base64"),
    }) + "\n",
  );
} catch (error) {
  process.stderr.write(`Cannot sign update manifest: ${error.message}\n`);
  process.exitCode = 1;
}
