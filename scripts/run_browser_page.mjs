// SPDX-License-Identifier: AGPL-3.0-or-later
// Opens a page in headless Chromium and waits, in real time, for its
// result element to leave "running", then prints the text of its report
// element, if it has one, and of its result element (story E3-51):
//   node run_browser_page.mjs <chromium> <url> [<timeout seconds>]
// It exits 0 when the text is the pass marker MB_WASM_BROWSER_PASS, else 1.
// test_wasm_browser.sh dumps browser-equivalence.html under virtual time,
// which runs ahead of the page's timers whenever the page waits; the PDF
// module's wrapper waits on workers and times them, so its page runs here
// instead, through the DevTools protocol over Node's WebSocket (Node 22).
import { spawn } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const [chromium, url, seconds = "300"] = process.argv.slice(2);
if (!chromium || !url) {
  console.error("usage: node run_browser_page.mjs <chromium> <url> [<timeout seconds>]");
  process.exit(2);
}
const profile = mkdtempSync(join(tmpdir(), "mb-browser-page-"));
const browser = spawn(
  chromium,
  [
    "--headless=new",
    "--no-sandbox",
    "--disable-gpu",
    "--disable-dev-shm-usage",
    "--no-first-run",
    "--remote-debugging-port=0",
    `--user-data-dir=${profile}`,
    "about:blank",
  ],
  { stdio: ["ignore", "ignore", "pipe"] },
);
let finished = false;
const finish = (code, text) => {
  if (finished) return;
  finished = true;
  if (text) console.log(text);
  browser.kill();
  try {
    rmSync(profile, { recursive: true, force: true });
  } catch {
    // Chromium may still hold the profile for a moment.
  }
  process.exit(code);
};
const deadline = setTimeout(() => finish(1, `run_browser_page.mjs: no result after ${seconds} s`), Number(seconds) * 1000);
browser.on("exit", (code) => finish(1, `run_browser_page.mjs: Chromium exited (${code}) before the page finished`));

// The browser's DevTools endpoint, which Chromium writes to stderr.
const endpoint = await new Promise((resolve) => {
  let text = "";
  browser.stderr.on("data", (chunk) => {
    text += chunk;
    const match = /DevTools listening on (ws:\/\/\S+)/.exec(text);
    if (match) resolve(match[1]);
  });
});
const socket = new WebSocket(endpoint);
await new Promise((resolve, reject) => {
  socket.addEventListener("open", resolve, { once: true });
  socket.addEventListener("error", reject, { once: true });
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
  new Promise((resolve, reject) => {
    id += 1;
    pending.set(id, { resolve, reject });
    socket.send(JSON.stringify({ id, method, params, ...(sessionId ? { sessionId } : {}) }));
  });

try {
  const { targetId } = await send("Target.createTarget", { url });
  const { sessionId } = await send("Target.attachToTarget", { targetId, flatten: true });
  for (;;) {
    // An evaluation while the page navigates may find no context: try again.
    const text = await send(
      "Runtime.evaluate",
      { expression: 'document.getElementById("result")?.textContent ?? "running"', returnByValue: true },
      sessionId,
    ).then(
      ({ result }) => String(result?.value ?? "running"),
      () => "running",
    );
    if (text !== "running") {
      clearTimeout(deadline);
      const report = await send(
        "Runtime.evaluate",
        { expression: 'document.getElementById("report")?.textContent ?? ""', returnByValue: true },
        sessionId,
      ).then(
        ({ result }) => String(result?.value ?? ""),
        () => "",
      );
      finish(text === "MB_WASM_BROWSER_PASS" ? 0 : 1, report ? `${report}\n${text}` : text);
      break;
    }
    await new Promise((resolve) => setTimeout(resolve, 250));
  }
} catch (error) {
  finish(1, `run_browser_page.mjs: ${error.message}`);
}
