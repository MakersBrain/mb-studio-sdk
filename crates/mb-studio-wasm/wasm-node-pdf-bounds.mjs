// SPDX-License-Identifier: AGPL-3.0-or-later
// The bounds of @makersbrain/studio-sdk/pdf, the package's wrapper of the PDF
// module, in Node (story E3-51):
// - the module's memory cannot grow past PDF_MEMORY_BYTES, 512 MiB;
// - a worker's answer becomes the result or error the wrapper gives: the
//   module's wire error, pdf.too_large with details.limit "memory" for the
//   trap of an allocation that failed, pdf.invalid for any other trap, a
//   Firefox InternalError included;
// - each call starts a worker of its own and terminates it, even where the
//   worker takes no listener;
// - PDF bytes over PDF_INPUT_BYTES reject at once as the module rejects them,
//   and the worker gets a copy of the caller's bytes alone, transferred;
// - the wrapper gives the raw module's results for the PDF import records;
// - each PDF of fixtures/pdf-bombs answers within 5 seconds from each of the
//   four functions, as bombs.json says, with the process grown by at most
//   PDF_MEMORY_BYTES and the worker's own memory, and the next call imports
//   as before;
// - a call past the time limit rejects with pdf.too_large, details.limit
//   "time", and a cancelled call with its signal's reason, within 100 ms;
// - it reports what a worker costs a call.
// It runs in a process of its own, after wasm-node-equivalence.cjs, so that
// the growth it measures is its calls' alone.
//
// usage: node --expose-gc wasm-node-pdf-bounds.mjs <studio node bindings>
import fs from "node:fs";
import { createRequire } from "node:module";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { isDeepStrictEqual } from "node:util";
import { Worker } from "node:worker_threads";

const MIB = 1 << 20;
const TIME_MS = 5000;
const nodeDir = path.dirname(path.resolve(process.argv[2]));
const webDir = path.join(nodeDir, "../web");
const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");
const require = createRequire(import.meta.url);
const pdf = await import(pathToFileURL(path.join(nodeDir, "pdf.mjs")).href);
const raw = require(path.join(nodeDir, "mb_studio_pdf.cjs"));
const { runPdfCall } = await import(pathToFileURL(path.join(webDir, "pdf_call.js")).href);
const fixture = (file) => new Uint8Array(fs.readFileSync(path.join(root, file)));
const check = (condition, message) => {
  if (!condition) throw new Error(message);
};
const wire = (code, details) => {
  const messages = {
    "pdf.too_large": "The PDF is larger than the label engine imports.",
    "pdf.invalid": "The PDF is malformed or not supported.",
  };
  return details ? { version: 1, code, message: messages[code], details } : { version: 1, code, message: messages[code] };
};
const outcome = async (promise) => {
  try {
    return { value: await promise };
  } catch (error) {
    return { error };
  }
};
const median = (values) => [...values].sort((a, b) => a - b)[Math.floor(values.length / 2)];

// The memory maximum of the module, as its memory section declares it and
// as an instance of it enforces it.
const moduleBytes = fs.readFileSync(path.join(webDir, "mb_studio_pdf_bg.wasm"));
{
  let at = 8;
  const leb = () => {
    let value = 0;
    let shift = 0;
    for (;;) {
      const byte = moduleBytes[at++];
      value += (byte & 0x7f) * 2 ** shift;
      shift += 7;
      if (byte < 0x80) return value;
    }
  };
  let maximum;
  while (at < moduleBytes.length) {
    const id = moduleBytes[at++];
    const size = leb();
    const end = at + size;
    if (id === 5) {
      check(leb() === 1, "the PDF module has one memory");
      const flags = moduleBytes[at++];
      leb();
      if (flags & 1) maximum = leb();
    }
    at = end;
  }
  check(maximum * 65536 === pdf.PDF_MEMORY_BYTES, `the PDF module's memory maximum is ${maximum} pages`);
  const glue = await import(`${pathToFileURL(path.join(webDir, "mb_studio_pdf.js")).href}?bounds`);
  const { memory } = glue.initSync({ module: new WebAssembly.Module(moduleBytes) });
  const pages = memory.buffer.byteLength / 65536;
  let refused = false;
  try {
    memory.grow(maximum - pages + 1);
  } catch (error) {
    refused = error instanceof RangeError;
  }
  check(refused, "the PDF module's memory grows past its maximum");
  memory.grow(maximum - pages);
  check(memory.buffer.byteLength === pdf.PDF_MEMORY_BYTES, "the PDF module's memory does not reach its maximum");
  console.log(`PDF module memory: at most ${maximum} pages, ${maximum / 16} MiB, also at run time`);
}

// The answer a worker gives for each outcome of a call (pdf_call.js).
{
  const answer = (thrown) =>
    runPdfCall(
      {
        initSync() {},
        normalizePdf() {
          throw thrown;
        },
      },
      { module: undefined, call: "normalizePdf", args: [] },
    ).answer;
  const error = wire("pdf.invalid");
  check(isDeepStrictEqual(answer(error), { kind: "error", error }), "a wire error passes");
  check(isDeepStrictEqual(answer(new WebAssembly.RuntimeError("unreachable")), { kind: "trap", memory: true }), "abort");
  check(
    isDeepStrictEqual(answer(new WebAssembly.RuntimeError("memory access out of bounds")), { kind: "trap", memory: false }),
    "another trap",
  );
  check(isDeepStrictEqual(answer(new RangeError("Maximum call stack size exceeded")), { kind: "trap", memory: false }), "stack");
  const recursion = new Error("too much recursion");
  recursion.name = "InternalError";
  check(isDeepStrictEqual(answer(recursion), { kind: "trap", memory: false }), "Firefox's stack overflow");
  check(answer(new TypeError("not a Uint8Array")).kind === "thrown", "a TypeError is thrown");
  check(runPdfCall({}, { call: "renderPdf", args: [] }).answer.kind === "thrown", "only the PDF module's calls run");
  // A worker that answers a trap of another kind, and one that fails.
  const fake = (code) => () => new Worker(code, { eval: true });
  const trapping = pdf.createPdfImporter({
    module: new WebAssembly.Module(moduleBytes),
    startWorker: fake(
      'const {parentPort} = require("node:worker_threads"); parentPort.once("message", () => parentPort.postMessage({kind: "trap", memory: false}));',
    ),
  });
  const trapped = await outcome(trapping.normalizePdf(new Uint8Array(1), 72, true));
  check(isDeepStrictEqual(trapped.error, wire("pdf.invalid")), `another trap: ${JSON.stringify(trapped)}`);
  const failing = pdf.createPdfImporter({
    module: new WebAssembly.Module(moduleBytes),
    startWorker: fake('throw new Error("no start")'),
  });
  const failed = await outcome(failing.importPdf(new Uint8Array(1), "{}"));
  check(failed.error instanceof Error && failed.error.version === undefined, "a worker that fails rejects with an Error");
  // A worker that takes no listener: the call rejects at once, its timer
  // cleared and its worker terminated.
  let deafTerminated = 0;
  const deaf = pdf.createPdfImporter({
    module: new WebAssembly.Module(moduleBytes),
    startWorker: () => ({ postMessage() {}, terminate: () => deafTerminated++ }),
  });
  const deafStarted = performance.now();
  const unheard = await outcome(deaf.normalizePdf(new Uint8Array(1), 72, true));
  check(unheard.error instanceof TypeError && deafTerminated === 1, `a worker without listeners: ${unheard.error}`);
  check(performance.now() - deafStarted < 1000, "a worker without listeners rejects at once");
  console.log("PDF worker answers: wire errors, traps and failures map as documented");
}

// Each call starts a worker of its own, which the wrapper terminates.
{
  let started = 0;
  let terminated = 0;
  const counted = pdf.createPdfImporter({
    startWorker: () => {
      started++;
      const worker = new Worker(new URL(pathToFileURL(path.join(nodeDir, "pdf_worker.mjs"))));
      const terminate = worker.terminate.bind(worker);
      worker.terminate = () => {
        terminated++;
        return terminate();
      };
      return worker;
    },
  });
  check((await counted.normalizePdf(fixture("fixtures/pdf-import/vector-a4.pdf"), 72, true)).length === 1, "a counted call");
  const refused = await outcome(counted.normalizePdf(fixture("fixtures/pdf-bombs/jpeg-65535.pdf"), 300, true));
  check(refused.error?.code === "pdf.too_large", "a counted refusal");
  check(started === 2 && terminated === 2, `workers: ${started} started, ${terminated} terminated`);
  console.log("PDF workers: one started for each call, and terminated");
}

// PDF bytes over the input limit reject at once as the module rejects them,
// without a worker; the worker gets the caller's bytes alone.
{
  let started = 0;
  const unstarted = pdf.createPdfImporter({
    module: new WebAssembly.Module(moduleBytes),
    startWorker: () => {
      started++;
      throw new Error("no worker");
    },
  });
  const over = new Uint8Array(pdf.PDF_INPUT_BYTES + 1);
  const rawError = (call) => {
    try {
      call();
    } catch (error) {
      return error;
    }
    return undefined;
  };
  const pairs = [
    [() => raw.normalizePdf(over, 72, true), () => unstarted.normalizePdf(over, 72, true)],
    [() => raw.extractLaPostePdf("L24A", over, 203), () => unstarted.extractLaPostePdf("L24A", over, 203)],
    [() => raw.importPdf(over, "{}"), () => unstarted.importPdf(over, "{}")],
    [() => raw.importLaPoste(over, '{"format":"L24A"}'), () => unstarted.importLaPoste(over, '{"format":"L24A"}')],
  ];
  for (const [rawCall, call] of pairs) {
    const expected = rawError(rawCall);
    check(expected?.code === "request.too_large", `the module refuses ${over.length} bytes: ${JSON.stringify(expected)}`);
    check(isDeepStrictEqual((await outcome(call())).error, expected), "the wrapper refuses them as the module does");
  }
  check(started === 0, "a call over the input limit starts no worker");
  await outcome(unstarted.normalizePdf(over.subarray(1), 72, true));
  check(started === 1, "a call at the input limit starts a worker");
  // What the worker gets: the length of the buffer of the PDF bytes.
  const echo = pdf.createPdfImporter({
    module: new WebAssembly.Module(moduleBytes),
    startWorker: () =>
      new Worker(
        'const {parentPort} = require("node:worker_threads"); parentPort.once("message", ({call, args}) => ' +
          'parentPort.postMessage({kind: "value", value: args[call === "extractLaPostePdf" ? 1 : 0].buffer.byteLength}));',
        { eval: true },
      ),
  });
  const whole = new Uint8Array(64 * MIB);
  whole[100] = 7;
  const view = whole.subarray(100, 110);
  check((await echo.normalizePdf(view, 72, true)) === 10, "the worker gets the view's 10 bytes alone");
  check((await echo.extractLaPostePdf("L24A", view, 203)) === 10, "the worker gets the view's bytes alone");
  check(whole.byteLength === 64 * MIB && view.length === 10 && view[0] === 7, "the caller's bytes stay as they are");
  console.log(`PDF input: over ${pdf.PDF_INPUT_BYTES} bytes refused as the module refuses them, a view copied alone`);
}

// The wrapper gives the raw module's results.
const records = JSON.parse(fs.readFileSync(path.join(root, "fixtures/pdf-import/records.json"), "utf8"));
for (const test of records.cases) {
  const bytes = fixture(`fixtures/pdf-import/${test.pdf}`);
  const pairs =
    test.call === "normalizePdf"
      ? [
          [raw.normalizePdf(bytes, test.dpi, test.firstPageOnly), await pdf.normalizePdf(bytes, test.dpi, test.firstPageOnly)],
          [
            raw.importPdf(bytes, JSON.stringify(test.firstPageOnly ? { dpi: test.dpi, pages: [1] } : { dpi: test.dpi })),
            await pdf.importPdf(bytes, JSON.stringify(test.firstPageOnly ? { dpi: test.dpi, pages: [1] } : { dpi: test.dpi })),
          ],
        ]
      : [
          [raw.extractLaPostePdf(test.code, bytes, test.dpi), await pdf.extractLaPostePdf(test.code, bytes, test.dpi)],
          [
            raw.importLaPoste(bytes, JSON.stringify({ format: test.code, dpi: test.dpi })),
            await pdf.importLaPoste(bytes, JSON.stringify({ format: test.code, dpi: test.dpi })),
          ],
        ];
  for (const [expected, actual] of pairs) check(isDeepStrictEqual(expected, actual), `wrapper result of ${test.name}`);
}
let malformed;
try {
  raw.normalizePdf(Uint8Array.from([1, 2, 3]), 72, true);
} catch (error) {
  malformed = error;
}
check(isDeepStrictEqual((await outcome(pdf.normalizePdf(Uint8Array.from([1, 2, 3]), 72, true))).error, malformed), "malformed");
console.log(`PDF wrapper results equal the module's: ${records.cases.length} records, each with its v6 import`);

// What a worker costs a call: a call that fails at once, and a first page.
const control = fixture("fixtures/pdf-import/vector-a4.pdf");
const timed = async (call, times) => {
  const values = [];
  for (let i = 0; i < times; i++) {
    const started = performance.now();
    await outcome(call());
    values.push(performance.now() - started);
  }
  return median(values);
};
const startUp = (await timed(() => pdf.normalizePdf(Uint8Array.from([1]), 72, true), 15)) -
  (await timed(async () => raw.normalizePdf(Uint8Array.from([1]), 72, true), 15));
const firstPage = await timed(() => pdf.normalizePdf(control, 300, true), 7);
const firstPageRaw = await timed(async () => raw.normalizePdf(control, 300, true), 7);
console.log(
  `PDF worker start-up: ${startUp.toFixed(1)} ms a call; vector-a4.pdf's first page at 300 dpi: ` +
    `${firstPage.toFixed(1)} ms in a worker, ${firstPageRaw.toFixed(1)} ms in the module directly`,
);

// How much the process grows during a call: the change of its peak resident
// memory where Linux gives it, else of its resident memory every 5 ms.
const status = () => {
  try {
    return fs.readFileSync("/proc/self/status", "utf8");
  } catch {
    return undefined;
  }
};
const kib = (field) => Number(new RegExp(`${field}:\\s+(\\d+)`).exec(status())[1]) * 1024;
let peaks = status() !== undefined;
if (peaks) {
  try {
    fs.writeFileSync("/proc/self/clear_refs", "5");
  } catch {
    peaks = false;
  }
}
const settle = async () => {
  globalThis.gc?.();
  await new Promise((resolve) => setTimeout(resolve, 50));
};
const growth = async (call) => {
  await settle();
  const before = process.memoryUsage.rss();
  let most = before;
  let sampler;
  if (peaks) fs.writeFileSync("/proc/self/clear_refs", "5");
  else sampler = setInterval(() => (most = Math.max(most, process.memoryUsage.rss())), 5);
  const started = performance.now();
  const result = await outcome(call());
  const elapsed = performance.now() - started;
  clearInterval(sampler);
  if (peaks) most = kib("VmHWM");
  return { ...result, elapsed, grown: Math.max(0, most - before) };
};
const overhead = (await growth(() => pdf.normalizePdf(Uint8Array.from([1]), 72, true))).grown;
console.log(`PDF worker memory: the process grows by ${(overhead / MIB).toFixed(1)} MiB for a call that fails at once`);

// The bombs.
const bombs = JSON.parse(fs.readFileSync(path.join(root, "fixtures/pdf-bombs/bombs.json"), "utf8")).bombs;
const calls = [
  ["normalizePdf", (bytes) => pdf.normalizePdf(bytes, 300, true)],
  ["extractLaPostePdf", (bytes) => pdf.extractLaPostePdf("L24A", bytes, 203)],
  ["importPdf", (bytes) => pdf.importPdf(bytes, '{"dpi":300}')],
  ["importLaPoste", (bytes) => pdf.importLaPoste(bytes, '{"format":"L24A","dpi":203}')],
];
const memoryError = wire("pdf.too_large", { limit: "memory" });
let most = 0;
let slowest = 0;
for (const bomb of bombs) {
  const bytes = fixture(`fixtures/pdf-bombs/${bomb.file}`);
  check(bytes.length <= 64 * 1024, `${bomb.file}: ${bytes.length} bytes`);
  const answers = [];
  for (const [name, call] of calls) {
    const result = await growth(() => call(bytes));
    check(result.elapsed <= TIME_MS, `${name} of ${bomb.file} took ${result.elapsed.toFixed(0)} ms`);
    if (bomb.refused) {
      check(isDeepStrictEqual(result.error, memoryError), `${name} of ${bomb.file}: ${JSON.stringify(result)}`);
    } else {
      check(
        result.error === undefined || (result.error.version === 1 && !isDeepStrictEqual(result.error.details, { limit: "memory" })),
        `${name} of ${bomb.file}: ${result.error?.stack ?? JSON.stringify(result.error)}`,
      );
    }
    const next = await pdf.normalizePdf(control, 72, true);
    check(next.length === 1, `the next call after ${name} of ${bomb.file}`);
    most = Math.max(most, result.grown);
    slowest = Math.max(slowest, result.elapsed);
    answers.push(`${result.error ? (result.error.code ?? result.error.name) : "ok"} ${result.elapsed.toFixed(0)} ms`);
  }
  console.log(`${bomb.file} (${bytes.length} bytes): ${answers.join(", ")}`);
}
console.log(
  `PDF bombs: ${bombs.length} PDFs, each of the four functions within ${slowest.toFixed(0)} ms; ` +
    `the process grew by ${(most / MIB).toFixed(0)} MiB at most (${peaks ? "peak resident memory" : "resident memory sampled"})`,
);
check(most <= pdf.PDF_MEMORY_BYTES + 64 * MIB, `the process grew by ${most} bytes`);

// The time limit, and cancelling.
{
  const hurried = pdf.createPdfImporter({ timeMs: 20 });
  const late = await outcome(hurried.normalizePdf(control, 300, false));
  check(isDeepStrictEqual(late.error, wire("pdf.too_large", { limit: "time" })), `time: ${JSON.stringify(late)}`);
  // Any call of an importer this hurried runs out of time, its worker's start
  // included: the next call goes to another.
  check((await pdf.normalizePdf(control, 72, true)).length === 1, "the call after the time limit imports");
  const importer = pdf.createPdfImporter();
  const controller = new AbortController();
  const reason = new Error("cancelled");
  const running = outcome(importer.normalizePdf(control, 300, false, { signal: controller.signal }));
  const waiting = new AbortController();
  const queued = outcome(importer.normalizePdf(control, 72, true, { signal: waiting.signal }));
  const after = importer.normalizePdf(control, 72, true);
  await new Promise((resolve) => setTimeout(resolve, 30));
  waiting.abort(reason);
  const abortedAt = performance.now();
  controller.abort(reason);
  check((await running).error === reason, "a cancelled call rejects with its signal's reason");
  const cancelMs = performance.now() - abortedAt;
  check(cancelMs <= 100, `a cancelled call took ${cancelMs.toFixed(0)} ms to reject`);
  check((await queued).error === reason, "a waiting call that is cancelled rejects with its signal's reason");
  check((await after).length === 1, "the call after the cancelled ones imports");
  const early = new AbortController();
  early.abort(reason);
  check((await outcome(importer.importPdf(control, "{}", { signal: early.signal }))).error === reason, "aborted before");
  console.log(`PDF time limit and cancelling: pdf.too_large time, a cancelled call rejected ${cancelMs.toFixed(0)} ms after its abort`);
}
console.log("Node PDF bounds ok");
