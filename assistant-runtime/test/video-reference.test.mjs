import test from "node:test";
import assert from "node:assert/strict";
import { mediaTools } from "../src/media-tools.mjs";
import { directorContext } from "../src/video-director.mjs";

const evidence = {
  panels: ["previewJPEG"],
  segments: [{ startMs: 0, endMs: 1400, peakMs: 750 }],
};
test("a reference request requires one original study for each host-selected interval", () => {
  const runtime = {
    wrapTool: (context, name, description, parameters) => ({
      name,
      parameters,
    }),
  };
  const schema = (ref) =>
    mediaTools(runtime, {
      params: { media: { videoBrief: { reference: ref } } },
    })[0].parameters;
  assert.equal(schema().properties.referenceStudy, undefined);
  const enabled = schema(evidence);
  assert.equal(enabled.properties.referenceStudy.minItems, 1);
  assert.equal(enabled.properties.referenceStudy.maxItems, 1);
  assert.ok(enabled.required.includes("referenceStudy"));
});
test("reference panels reach only the outgoing copy, even without a bundled director skill", () => {
  const original = { messages: [{ role: "user", content: "My brief" }] };
  const params = { media: { videoBrief: { reference: evidence } } };
  const outbound = directorContext(original, params);
  const parts = outbound.messages[0].content;
  assert.deepEqual(original, {
    messages: [{ role: "user", content: "My brief" }],
  });
  assert.match(parts[0].text, /1400/);
  assert.equal(parts[1].data, "previewJPEG");
  assert.equal(parts[1].mimeType, "image/jpeg");
  assert.equal(
    directorContext(original, { media: {} }).messages[0].content,
    "My brief",
  );
});
