// SPDX-License-Identifier: AGPL-3.0-or-later
// The timings of measureText (story E4-14) in headless Chromium: serves the
// repository on 127.0.0.1:<port>, cross-origin isolated so that
// performance.now() is fine-grained, and in each of <runs> rounds opens
// crates/mb-studio-wasm/perf-measure-text.html in two fresh tabs at a CPU
// throttling of <rate> (4 by default, as spike S2 measured): once as it is,
// and once with ?table=1, whose keystrokes also ask for the editor's table
// and take its clusters (decision 23 of the E4 stories), the two in turn
// first, so that a change in the machine's load falls on both alike. It
// prints, for the loads without the table (plain) and with it (table), each
// timing's count, median, p95 and maximum over every load, and the median of
// the loads' p95s, in milliseconds; for the keystroke timings, the table's
// median minus the plain one, over every load and its range over the rounds;
// and a keystroke's JSON length and cluster bytes, without the table and with
// it. Run it after `npm run build` in crates/mb-studio-wasm, with Node 22:
//   node scripts/perf_measure_text.mjs <chromium> <port> [<runs> [<rate>]]
// CI does not run it: its times depend on the machine.
import { spawn } from "node:child_process";
import { createReadStream, mkdtempSync, rmSync, statSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { extname, join, normalize, resolve } from "node:path";

const [chromium, port, runs = "10", rate = "4"] = process.argv.slice(2);
if (!chromium || !port) {
  console.error("usage: node perf_measure_text.mjs <chromium> <port> [<runs> [<rate>]]");
  process.exit(2);
}
const root = resolve(import.meta.dirname, "..");
const types = { ".html": "text/html", ".js": "text/javascript", ".mjs": "text/javascript", ".json": "application/json", ".wasm": "application/wasm", ".ttf": "font/ttf" };
const server = createServer((request, response) => {
  const path = normalize(join(root, decodeURIComponent(new URL(request.url, "http://localhost").pathname)));
  if (!path.startsWith(root) || !statSync(path, { throwIfNoEntry: false })?.isFile()) {
    response.writeHead(404).end();
    return;
  }
  response.writeHead(200, {
    "content-type": types[extname(path)] ?? "application/octet-stream",
    "cross-origin-opener-policy": "same-origin",
    "cross-origin-embedder-policy": "require-corp",
    "cache-control": "no-store",
  });
  createReadStream(path).pipe(response);
});
await new Promise((ready) => server.listen(Number(port), "127.0.0.1", ready));

const profile = mkdtempSync(join(tmpdir(), "mb-measure-text-"));
const browser = spawn(
  chromium,
  ["--headless=new", "--no-sandbox", "--disable-gpu", "--disable-dev-shm-usage", "--no-first-run",
    "--remote-debugging-port=0", `--user-data-dir=${profile}`, "about:blank"],
  { stdio: ["ignore", "ignore", "pipe"] },
);
const finish = (code, text) => {
  if (text) console.log(text);
  browser.kill();
  server.close();
  try {
    rmSync(profile, { recursive: true, force: true });
  } catch {
    // Chromium may still hold the profile for a moment.
  }
  process.exit(code);
};
const endpoint = await new Promise((found) => {
  let text = "";
  browser.stderr.on("data", (chunk) => {
    text += chunk;
    const match = /DevTools listening on (ws:\/\/\S+)/.exec(text);
    if (match) found(match[1]);
  });
});
const socket = new WebSocket(endpoint);
await new Promise((open, fail) => {
  socket.addEventListener("open", open, { once: true });
  socket.addEventListener("error", fail, { once: true });
});
let id = 0;
const pending = new Map();
socket.addEventListener("message", ({ data }) => {
  const message = JSON.parse(data);
  const call = pending.get(message.id);
  if (!call) return;
  pending.delete(message.id);
  if (message.error) call.reject(new Error(message.error.message));
  else call.resolve(message.result);
});
const send = (method, params = {}, sessionId) =>
  new Promise((done, fail) => {
    id += 1;
    pending.set(id, { resolve: done, reject: fail });
    socket.send(JSON.stringify({ id, method, params, ...(sessionId ? { sessionId } : {}) }));
  });
const evaluate = (expression, sessionId) =>
  send("Runtime.evaluate", { expression, returnByValue: true }, sessionId).then(
    ({ result }) => result?.value,
    () => undefined,
  );

const page = `http://127.0.0.1:${port}/crates/mb-studio-wasm/perf-measure-text.html`;
// One page load in a fresh tab: the page's timings.
const load = async (url) => {
  const { targetId } = await send("Target.createTarget", { url: "about:blank" });
  const { sessionId } = await send("Target.attachToTarget", { targetId, flatten: true });
  await send("Emulation.setCPUThrottlingRate", { rate: Number(rate) }, sessionId);
  await send("Page.navigate", { url }, sessionId);
  let text = "running";
  for (let tries = 0; tries < 2400 && text === "running"; tries += 1) {
    await new Promise((wait) => setTimeout(wait, 250));
    text = String((await evaluate('document.getElementById("result")?.textContent', sessionId)) ?? "running");
  }
  if (text !== "MB_WASM_BROWSER_PASS") finish(1, text);
  const timings = JSON.parse(await evaluate("JSON.stringify(window.measureTextTimings)", sessionId));
  await send("Target.closeTarget", { targetId });
  return timings;
};
const results = { plain: [], table: [] };
for (let run = 0; run < Number(runs); run += 1) {
  for (const mode of run % 2 === 0 ? ["plain", "table"] : ["table", "plain"]) {
    results[mode].push(await load(mode === "table" ? `${page}?table=1` : page));
  }
}

const percentile = (values, p) => {
  const sorted = [...values].sort((a, b) => a - b);
  return sorted[Math.min(sorted.length - 1, Math.max(0, Math.ceil(p * sorted.length) - 1))];
};
const round = (value) => Math.round(value * 1000) / 1000;
const all = [...results.plain, ...results.table];
const summary = { runs: Number(runs), rate: Number(rate), crossOriginIsolated: all.every((result) => result.crossOriginIsolated) };
// The table changes only the keystroke calls; the loads with it time the
// searches too, but without a table, so only the plain loads report them.
const KEYSTROKES = ["keystroke", "keystrokeWithJson", "keystrokeAgain"];
for (const mode of ["plain", "table"]) {
  const loads = results[mode];
  const names = mode === "table" ? KEYSTROKES : Object.keys(loads[0].timings);
  summary[mode] = {};
  for (const name of names) {
    const values = loads.flatMap((result) => result.timings[name]);
    summary[mode][name] = {
      count: values.length,
      median: round(percentile(values, 0.5)),
      p95: round(percentile(values, 0.95)),
      max: round(Math.max(...values)),
      medianOfRunP95: round(percentile(loads.map((result) => percentile(result.timings[name], 0.95)), 0.5)),
    };
  }
  summary[mode].warmUp = round(percentile(loads.map((result) => result.warmUp), 0.5));
}
summary.tableMinusPlain = {};
for (const name of KEYSTROKES) {
  const perRun = results.table.map((result, run) =>
    percentile(result.timings[name], 0.5) - percentile(results.plain[run].timings[name], 0.5));
  summary.tableMinusPlain[name] = {
    median: round(summary.table[name].median - summary.plain[name].median),
    perRun: [round(Math.min(...perRun)), round(Math.max(...perRun))],
  };
}
// The keystroke set's mean JSON length and cluster bytes per call.
summary.sizes = Object.fromEntries(["plain", "table"].map((mode) => [mode, results[mode][0].sizes]));
for (const size of Object.values(summary.sizes)) {
  size.metrics = Math.round(size.metrics);
  size.clusters = Math.round(size.clusters);
}
finish(0, JSON.stringify(summary, null, 2));
