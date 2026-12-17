import test from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { payload, envelope } from "../../scripts/director-release.mjs";

const fixtures = JSON.parse(
  await readFile(
    new URL(
      "../../src-tauri/tests/fixtures/assistant-director-signatures.json",
      import.meta.url,
    ),
    "utf8",
  ),
);
test("director release has a closed signed schema and round-trips exact payload bytes", () => {
  const { payload: encoded, signature } = fixtures.packages[1];
  const body = JSON.parse(Buffer.from(encoded, "base64")).body;
  assert.deepEqual(envelope(payload(body, 1), signature), fixtures.packages[1]);
  for (const n of [0, -1, 2.5]) assert.throws(() => payload(body, n));
  assert.throws(() => payload(body.replace("## Camera", "## Other"), 1));
  assert.throws(() => payload(body + "\0", 1));
  assert.throws(() =>
    payload(body.replace(/^description:.+$/m, "description:   "), 1),
  );
  assert.throws(() =>
    payload(
      body.replace("description:", "allowed-tools: all\ndescription:"),
      1,
    ),
  );
});

test("release and runtime require the same complete ten chapters and scene guidance", async () => {
  const { directorInput } = await import("../src/video-director.mjs");
  const source = await readFile(
    new URL("../skills/ofox-video-director/SKILL.md", import.meta.url),
    "utf8",
  );
  const routed = (director, writing = false) =>
    directorInput("做个品牌片", {
      media: writing
        ? { videoWriting: { kind: "script", director } }
        : { videoBrief: { director } },
    });
  assert.equal(JSON.parse(payload(source, 12)).body, source);
  assert.match(routed(source), /### Scene Brand/);
  for (const damaged of [
    source.replace("### Scene Product", "### Scene Drama"),
    source.replace("### Scene Lifestyle", "### Scene Unknown"),
    source.replace(/### Scene Event[^]*?(?=### Scene Drama)/, ""),
    source.replace(
      /### Scene Event[^]*?(?=### Scene Drama)/,
      "### Scene Event\n  \n",
    ),
    source.replace("## Camera", "## Camera\n\n### Scene Drama"),
    source.replace("## Camera", "## Camera\n\n#### Style anime"),
    source.replace("#### Skill lighting", "#### Skill portrait"),
    source.replace(/#### Skill camera[^]*?(?=#### Skill productFidelity)/, ""),
    source.replace(
      /#### Skill acting[^]*?(?=#### Skill identity)/,
      "#### Skill acting\n\n",
    ),
    source.replace(/## Review[^]*/, "## Review\n"),
    source.replace("## Edit", "## Other"),
    source.replace("## Sound", "## Edit").replace("## Edit", "## Sound"),
    source + "\u2028text",
    source + "\u2029text",
    source + "\u0085text",
    source + "\ufefftext",
    source + "界".repeat(20_000),
  ]) {
    assert.throws(() => payload(damaged, 12));
    assert.equal(routed(damaged), "做个品牌片");
    assert.equal(routed(damaged, true), "做个品牌片");
  }
  const legacy = JSON.parse(
    Buffer.from(fixtures.packages[1].payload, "base64"),
  ).body;
  assert.match(routed(legacy), /Offline version 1/);
  assert.equal(routed(legacy, true), "做个品牌片");
});
