// Prepare an offline, separately signed document. This command never reads
// a signing key, uploads content or modifies the runtime's skill directory.
import { readFile, writeFile } from "node:fs/promises";
import { pathToFileURL } from "node:url";
import { directorSections } from "../assistant-runtime/src/video-director.mjs";

const name = "ofox-video-director";
export function payload(body, revision) {
  if (!Number.isSafeInteger(revision) || revision < 1)
    throw Error("Use a positive integer revision");
  if (
    !directorSections(body) ||
    !/^---\nname: ofox-video-director\ndescription: [^\n]*\S[^\n]*\n---\n/u.test(
      body,
    ) ||
    body.includes("\r")
  )
    throw Error(
      "Expected a director document with the reviewed heading structure and metadata",
    );
  return Buffer.from(JSON.stringify({ schema: 1, name, revision, body }));
}
export function envelope(bytes, signature) {
  const content = JSON.parse(bytes.toString("utf8"));
  if (!bytes.equals(payload(content.body, content.revision)))
    throw Error("Unexpected payload fields or encoding");
  const sig = signature.trim();
  if (!/^[A-Za-z0-9+/]+=*$/u.test(sig) || sig.length > 2048)
    throw Error("Invalid signature envelope");
  return { payload: bytes.toString("base64"), signature: sig };
}

if (
  process.argv[1] &&
  pathToFileURL(process.argv[1]).href === import.meta.url
) {
  const [, , mode, first, target] = process.argv;
  if (mode === "payload") {
    const body = await readFile(
      new URL(
        "../assistant-runtime/skills/ofox-video-director/SKILL.md",
        import.meta.url,
      ),
      "utf8",
    );
    await writeFile(target, payload(body, Number(first)), { flag: "wx" });
  } else if (mode === "pack") {
    const result = envelope(
      await readFile(first),
      await readFile(first + ".sig", "utf8"),
    );
    await writeFile(target, JSON.stringify(result) + "\n", { flag: "wx" });
  } else throw Error("Use payload REVISION OUT or pack SIGNED_FILE OUT");
}
