// Run with node --test scripts/video-review/review.test.mjs. Requires an
// existing Chrome (set CHROME_BIN on other systems), no server or packages.
import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtemp, readFile, writeFile, copyFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import { execFileSync } from "node:child_process";

const samples = ["012345abcdef", "fedcba543210"].map((id, i) => ({
  id,
  video: id + ".mp4",
  reference: id + ".png",
  brief: "<em>花瓶</em>",
  goal: i ? "<em>花瓶</em>" : "第1条",
  kind: i ? "film" : "shot",
  source: "confidential-method",
  costUsd: "confidential-price",
}));
const input = { batch: "batch-sample", samples };
async function run(data, check) {
  const dir = await mkdtemp(join(tmpdir(), "ofox-offline-review-"));
  try {
    const html = await readFile(
      new URL("review.html", import.meta.url),
      "utf8",
    );
    assert.equal(
      html.split("__OFOX_REVIEW_DATA__").length,
      2,
      "expected one offline data slot",
    );
    for (const s of samples) {
      await copyFile(
        new URL("../../src-tauri/icons/32x32.png", import.meta.url),
        join(dir, s.reference),
      );
      await copyFile(
        new URL(
          "../../src-tauri/tests/fixtures/assistant-download/square.mp4",
          import.meta.url,
        ),
        join(dir, s.video),
      );
    }
    const script = `<script>
   addEventListener("load",async()=>{
    const proof=document.createElement("pre");
    proof.id="proof";
    document.body.append(proof);
    try {
     const expect=(test,message)=>{if(!test)throw new Error(message);};
     await (${check.toString()})(expect);
     proof.textContent="passed";
    } catch(e){proof.textContent=e.message;}
   });
  </script></body>`;
    const page = join(dir, "review.html");
    await writeFile(
      page,
      html
        .replace("__OFOX_REVIEW_DATA__", () =>
          JSON.stringify(data).replaceAll("<", "\\u003c"),
        )
        .replace("</body>", () => script),
    );
    const result = execFileSync(
      process.env.CHROME_BIN ||
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
      [
        "--headless",
        "--disable-sync",
        "--disable-extensions",
        "--disable-background-networking",
        "--no-first-run",
        "--no-default-browser-check",
        "--host-resolver-rules=MAP * ~NOTFOUND",
        "--user-data-dir=" + join(dir, "profile"),
        "--virtual-time-budget=3000",
        "--dump-dom",
        pathToFileURL(page).href,
      ],
      { timeout: 25000, encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] },
    );
    assert.equal(result.match(/<pre id="proof">([^<]*)<\/pre>/)?.[1], "passed");
  } finally {
    await rm(dir, { recursive: true, force: true, maxRetries: 3 });
  }
}
test("offline ballot binds every score to its sample and requires independent, complete input", async () => {
  await run(input, async (expect) => {
    const byId = (id) => document.getElementById(id);
    const change = (id, text) => {
      byId(id).value = text;
      byId(id).dispatchEvent(new Event("input", { bubbles: true }));
    };
    const button = byId("download");
    const groups = () => [...document.querySelectorAll('[role="radiogroup"]')];
    expect(button?.disabled, "export must start locked");
    expect(
      groups().length === 6 &&
        groups().every(
          (g) => g.querySelectorAll('[role="radio"]').length === 5,
        ),
      "six distinct scores",
    );
    expect(
      !document.querySelector('[role="radio"][aria-checked="true"]'),
      "no prefilled scores",
    );
    expect(
      document.body.innerText.includes("<em>花瓶</em>") &&
        !document.body.innerText.includes("confidential-"),
      "plain brief and no method or cost",
    );
    expect(
      !document.body.innerText.includes("012345abcdef"),
      "hidden sample id",
    );
    let download;
    URL.createObjectURL = (blob) => {
      download = blob;
      return "blob:test";
    };
    HTMLAnchorElement.prototype.click = () => {};
    const score = (i) =>
      groups().forEach((g, n) =>
        g.querySelectorAll('[role="radio"]')[(n + i) % 5].click(),
      );
    score(0);
    change("note", "第一条的备注");
    byId("next").click();
    expect(
      !document.querySelector('[role="radio"][aria-checked="true"]') &&
        !byId("note").value,
      "new sample is empty",
    );
    expect(byId("goal").hidden, "duplicate film brief");
    expect(
      byId("steps").querySelectorAll("button[tabindex='0']").length === 1,
      "sample list needs one tab stop",
    );
    byId("steps").children[1].dispatchEvent(
      new KeyboardEvent("keydown", { key: "ArrowLeft", bubbles: true }),
    );
    expect(
      byId("note").value === "第一条的备注",
      "arrow navigation lost the earlier note",
    );
    byId("steps").children[0].dispatchEvent(
      new KeyboardEvent("keydown", { key: "ArrowRight", bubbles: true }),
    );
    expect(!byId("note").value, "arrow navigation did not advance");
    change("reviewer", "R7");
    byId("independent").click();
    expect(button.disabled, "missing scores");
    byId("independent").click();
    score(1);
    expect(button.disabled, "missing independence");
    byId("independent").click();
    change("reviewer", "   ");
    expect(button.disabled, "blank reviewer");
    change("reviewer", "R7");
    byId("previous").click();
    expect(
      byId("note").value === "第一条的备注" &&
        groups()[0].querySelector('[aria-checked="true"]').textContent === "1",
      "previous scores lost",
    );
    expect(!button.disabled, "complete ballot should be exportable");
    button.click();
    const report = JSON.parse(await download.text());
    expect(
      report.batch === "batch-sample" &&
        report.reviewer === "R7" &&
        report.independent === true,
      "attestation",
    );
    expect(
      report.ratings.length === 2 &&
        report.ratings[0].note === "第一条的备注" &&
        !report.ratings[1].note,
      "notes by sample",
    );
    const keys = [
      "fidelity",
      "adherence",
      "composition",
      "motion",
      "continuity",
      "publish",
    ];
    report.ratings.forEach((r, i) => {
      expect(
        r.id === ["012345abcdef", "fedcba543210"][i] &&
          keys.every((key, n) => r[key] === ((n + i) % 5) + 1),
        "ratings not bound",
      );
      expect(
        Object.keys(r).every((k) => [...keys, "id", "note"].includes(k)),
        "extra fields",
      );
    });
    byId("video").dispatchEvent(new Event("error"));
    expect(button.disabled, "broken media allows export");
    byId("next").click();
    byId("previous").click();
    expect(
      button.disabled,
      "revisiting lost media errors before files were rechecked",
    );
    byId("video").dispatchEvent(new Event("loadedmetadata"));
    expect(
      button.disabled,
      "a video alone does not replace a missing reference",
    );
    byId("reference").dispatchEvent(new Event("load"));
    expect(!button.disabled, "verified files should allow export");
  });
});
test("a bad batch cannot open remote or sibling assets", async () => {
  await run(
    {
      ...input,
      samples: [
        {
          ...samples[0],
          video: "../012345abcdef.mp4",
          reference: "https://invalid.example/012345abcdef.png",
        },
      ],
    },
    (expect) => {
      expect(
        !document.querySelector("video[src], img[src]"),
        "invalid asset loaded",
      );
      expect(
        !document.querySelector("#download:not(:disabled)"),
        "invalid batch can export",
      );
      expect(
        document.querySelector('[role="alert"]')?.textContent.trim(),
        "missing package error",
      );
    },
  );
});
