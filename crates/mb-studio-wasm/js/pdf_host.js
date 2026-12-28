// SPDX-License-Identifier: AGPL-3.0-or-later
// The package's wrapper of the PDF module (story E3-51), shared by its browser
// entry (pdf.js) and its Node entry (../node/pdf.mjs), which give it the way
// to start a worker and to compile the module. Each call of the module runs
// in a worker of its own, in an instance of its own, which the wrapper
// terminates once the call is answered, so that a PDF that exhausts the
// module or never finishes costs one worker, and the next call starts clean.
// The bounds:
// - memory: the module's memory cannot grow past PDF_MEMORY_BYTES (the
//   module is linked so); a call that needs more traps, and rejects with
//   pdf.too_large, details.limit "memory";
// - time: a call that has not answered PDF_TIME_MS after its worker started
//   rejects with pdf.too_large, details.limit "time";
// - one call at a time for each importer, the others waiting first in, first
//   out, so that an importer holds one instance at most;
// - input: PDF bytes over PDF_INPUT_BYTES reject at once with the module's
//   request.too_large, and the others are copied when the call is made to a
//   buffer of their own, which the worker is given (transferred), since a
//   view posted as it is would take its whole buffer with it.
import { PDF_CALLS } from "./pdf_call.js";

/** The most the PDF module's memory grows to: 512 MiB. */
export const PDF_MEMORY_BYTES = 512 * 1024 * 1024;
/**
 * How long a call may run before it rejects: 32 s, three times the slowest
 * legitimate import measured (2.6 s on a desktop) at the four times slower
 * CPU that stands in for a mid-range phone.
 */
export const PDF_TIME_MS = 32_000;
/** The most bytes of PDF a call takes, the module's encoded input limit: 16 MiB. */
export const PDF_INPUT_BYTES = 16 * 1024 * 1024;

/** The fixed messages of the codes the wrapper gives (fixtures/engine-errors.json). */
const MESSAGES = {
  "request.too_large": "The request is larger than the label engine accepts.",
  "pdf.too_large": "The PDF is larger than the label engine imports.",
  "pdf.invalid": "The PDF is malformed or not supported.",
};

/** A wire error of `code`, with its fixed message and `details` where given. */
function wireError(code, details) {
  const error = { version: 1, code, message: MESSAGES[code] };
  if (details) error.details = details;
  return error;
}

/** The error a worker's answer is, or undefined for a value. */
function answerError(answer) {
  switch (answer?.kind) {
    case "error":
      return answer.error;
    case "trap":
      return answer.memory ? wireError("pdf.too_large", { limit: "memory" }) : wireError("pdf.invalid");
    case "thrown": {
      const Type = answer.name === "TypeError" ? TypeError : answer.name === "RangeError" ? RangeError : Error;
      return new Type(answer.message);
    }
    default:
      return new Error("The PDF worker gave an answer it should not.");
  }
}

/**
 * The PDF bytes of a call as its worker gets them, with the buffers to
 * transfer: bytes over PDF_INPUT_BYTES throw the module's request.too_large,
 * as the module does before it reads them; a Uint8Array is copied to a
 * buffer of its own, transferred, so that the worker gets its bytes alone
 * and the caller's array stays as it is. Any other value goes to the module
 * as it is, which answers it.
 */
function inputBytes(bytes) {
  if ((ArrayBuffer.isView(bytes) || Array.isArray(bytes)) && bytes.length > PDF_INPUT_BYTES) {
    throw wireError("request.too_large");
  }
  if (!(bytes instanceof Uint8Array)) return { value: bytes, transfer: [] };
  const copy = new Uint8Array(bytes.length);
  copy.set(bytes);
  return { value: copy, transfer: [copy.buffer] };
}

/**
 * `promise`, or the rejection of `signal`'s reason once it fires before
 * `promise` settles.
 */
function untilAborted(promise, signal) {
  if (!signal) return promise;
  if (signal.aborted) return Promise.reject(signal.reason);
  return new Promise((resolve, reject) => {
    const onAbort = () => reject(signal.reason);
    signal.addEventListener("abort", onAbort, { once: true });
    promise.then(
      (value) => {
        signal.removeEventListener("abort", onAbort);
        resolve(value);
      },
      (error) => {
        signal.removeEventListener("abort", onAbort);
        reject(error);
      },
    );
  });
}

/**
 * Listens to `type` on a browser `Worker` (its event's `data` for a message)
 * or on a Node `Worker` (its argument).
 */
function listen(worker, type, handler) {
  if (typeof worker.on === "function") {
    worker.on(type, handler);
  } else {
    worker.addEventListener(type, (event) => {
      // A worker's error event is cancelled, so that its text, which may quote
      // the PDF, never reaches the page's error handlers.
      if (type === "error") event.preventDefault();
      handler(type === "message" || type === "messageerror" ? event.data : event);
    });
  }
}

/**
 * The importer of an environment: `environment.startWorker()` starts a worker
 * and `environment.loadModule()` compiles the module, each overridden by
 * `options.startWorker` and `options.module` (a `WebAssembly.Module` or a
 * promise of one); `options.timeMs` replaces PDF_TIME_MS.
 */
export function makeImporter(environment, options = {}) {
  const startWorker = options.startWorker ?? environment.startWorker;
  const timeMs = options.timeMs ?? PDF_TIME_MS;
  if (typeof startWorker !== "function") throw new TypeError("startWorker must be a function");
  if (typeof timeMs !== "number" || !(timeMs > 0) || timeMs > 2_147_483_647) {
    throw new RangeError("timeMs must be a number of milliseconds over 0");
  }
  let compiled;
  // The module, compiled once; compiled again on the next call where it failed.
  const module = () => {
    if (!compiled) {
      compiled = Promise.resolve(options.module ?? environment.loadModule());
      compiled.catch(() => {
        compiled = undefined;
      });
    }
    return compiled;
  };

  // One call: a worker of its own, terminated once the call is settled. An
  // abort while the module compiles ends the call, and lets the next start.
  const execute = async (call, args, transfer, signal) => {
    const wasm = await untilAborted(module(), signal);
    signal?.throwIfAborted();
    return new Promise((resolve, reject) => {
      let worker;
      let settled = false;
      let timer;
      const onAbort = () => finish(reject, signal.reason);
      function finish(settle, value) {
        if (settled) return;
        settled = true;
        clearTimeout(timer);
        signal?.removeEventListener("abort", onAbort);
        try {
          // Node's terminate returns a promise, which nothing needs to wait for.
          Promise.resolve(worker?.terminate()).catch(() => undefined);
        } catch {
          // A worker that is already gone.
        }
        settle(value);
      }
      // Whatever throws here, such as a worker that cannot start or takes
      // no listener, ends the call: its timer cleared, its worker terminated.
      try {
        signal?.addEventListener("abort", onAbort, { once: true });
        worker = startWorker();
        timer = setTimeout(() => finish(reject, wireError("pdf.too_large", { limit: "time" })), timeMs);
        listen(worker, "message", (answer) => {
          if (answer?.kind === "value") finish(resolve, answer.value);
          else finish(reject, answerError(answer));
        });
        listen(worker, "messageerror", () => finish(reject, new Error("The PDF worker's answer could not be read.")));
        listen(worker, "error", (error) => finish(reject, new Error("The PDF worker failed.", { cause: error })));
        // Node: a worker that stops without answering, such as one that ran
        // out of the process's memory.
        if (typeof worker.on === "function") {
          listen(worker, "exit", () => finish(reject, new Error("The PDF worker stopped before it answered.")));
        }
        worker.postMessage({ module: wasm, call, args }, transfer);
      } catch (error) {
        finish(reject, error);
      }
    });
  };

  // Calls wait for the one before them, first in, first out. A call whose
  // signal fires while it waits rejects at once and never starts a worker.
  // The PDF bytes, args[at], are checked and copied when the call is made.
  let queue = Promise.resolve();
  const run = (call, args, at, signal) => {
    if (signal?.aborted) return Promise.reject(signal.reason);
    let transfer;
    try {
      const input = inputBytes(args[at]);
      args[at] = input.value;
      transfer = input.transfer;
    } catch (error) {
      return Promise.reject(error);
    }
    const result = queue.then(() => execute(call, args, transfer, signal));
    queue = result.then(
      () => undefined,
      () => undefined,
    );
    return untilAborted(result, signal);
  };

  const [normalize, extract, importPdf, importLaPoste] = PDF_CALLS;
  return {
    normalizePdf: (bytes, dpi, firstPageOnly, callOptions) =>
      run(normalize, [bytes, dpi, firstPageOnly], 0, callOptions?.signal),
    extractLaPostePdf: (code, bytes, dpi, callOptions) => run(extract, [code, bytes, dpi], 1, callOptions?.signal),
    importPdf: (bytes, optionsJson, callOptions) => run(importPdf, [bytes, optionsJson], 0, callOptions?.signal),
    importLaPoste: (bytes, optionsJson, callOptions) =>
      run(importLaPoste, [bytes, optionsJson], 0, callOptions?.signal),
  };
}

/** The four functions of the default importer of an environment, made on the first call. */
export function defaultFunctions(create) {
  let importer;
  const get = () => (importer ??= create());
  return {
    normalizePdf: (...args) => get().normalizePdf(...args),
    extractLaPostePdf: (...args) => get().extractLaPostePdf(...args),
    importPdf: (...args) => get().importPdf(...args),
    importLaPoste: (...args) => get().importLaPoste(...args),
  };
}
