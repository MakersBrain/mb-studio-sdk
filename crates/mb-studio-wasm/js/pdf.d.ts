// SPDX-License-Identifier: AGPL-3.0-or-later
// The types of @makersbrain/studio-sdk/pdf (story E3-51), the package's
// wrapper of the PDF module, in a browser (pdf.js) and in Node (../node/pdf.mjs).
import type { ImportedContent, ImportedStamp, LaPosteStamp, PdfPage } from "./mb_studio_pdf.js";

export type {
  ImportedContent,
  ImportedImage,
  ImportedPage,
  ImportedResource,
  ImportedSize,
  ImportedStamp,
  LaPosteStamp,
  PdfPage,
  StudioError,
  StudioErrorCode,
  StudioErrorDetails,
} from "./mb_studio_pdf.js";

/** The most the PDF module's memory grows to: 512 MiB. */
export const PDF_MEMORY_BYTES: number;
/** How long a call may run before it rejects with `pdf.too_large`, `details.limit` `"time"`: 32,000 ms. */
export const PDF_TIME_MS: number;
/**
 * The most bytes of PDF a call takes, the module's encoded input limit:
 * 16 MiB. A call given more rejects at once with `request.too_large`, as the
 * module does, without starting a worker.
 */
export const PDF_INPUT_BYTES: number;

/** The options of one call. */
export interface PdfCallOptions {
  /** Cancels the call: it rejects with the signal's reason, and its worker is terminated. */
  signal?: AbortSignal;
}

/**
 * A worker that runs one call: a browser `Worker` started on
 * `@makersbrain/studio-sdk/pdf/worker` as a module worker, whose
 * `"message"`, `"messageerror"` and `"error"` events the wrapper takes with
 * `addEventListener`, or a Node `worker_threads` `Worker` started on the same
 * export, whose events, and `"exit"`, it takes with `on`. The wrapper posts
 * the call with the PDF bytes' buffer to transfer, and terminates the worker
 * once the call is settled.
 */
export type PdfWorker = {
  postMessage(message: unknown, transfer: any[]): void;
  terminate(): unknown;
} & (
  | { addEventListener(type: "message" | "messageerror" | "error", listener: (event: any) => void): void }
  | { on(event: "message" | "messageerror" | "error" | "exit", listener: (...args: any[]) => void): unknown }
);

/** The options of an importer. */
export interface PdfImporterOptions {
  /** The compiled PDF module, or a promise of it; by default the importer compiles the module beside it. */
  module?: WebAssembly.Module | PromiseLike<WebAssembly.Module>;
  /** Starts the worker of one call; by default the importer starts the worker beside it. */
  startWorker?: () => PdfWorker;
  /** Replaces `PDF_TIME_MS`. */
  timeMs?: number;
}

/**
 * The PDF module's functions, each run in a worker and an instance of its
 * own, one call at a time. Each copies the PDF bytes when it is called, and
 * rejects at once with `request.too_large` for more than `PDF_INPUT_BYTES`.
 * Each rejects with the wire error the module throws; with `pdf.too_large` and `details.limit` `"memory"` for a call that
 * needs more than `PDF_MEMORY_BYTES`, or `"time"` for one that runs past the
 * time limit; and with `pdf.invalid` for any other trap of the module.
 */
export interface PdfImporter {
  normalizePdf(bytes: Uint8Array, dpi: number, firstPageOnly: boolean, options?: PdfCallOptions): Promise<PdfPage[]>;
  extractLaPostePdf(code: string, bytes: Uint8Array, dpi: number, options?: PdfCallOptions): Promise<LaPosteStamp[]>;
  importPdf(bytes: Uint8Array, optionsJson: string, options?: PdfCallOptions): Promise<ImportedContent>;
  importLaPoste(bytes: Uint8Array, optionsJson: string, options?: PdfCallOptions): Promise<ImportedStamp[]>;
}

/** An importer of its own: its own queue, and an instance at most at a time. */
export function createPdfImporter(options?: PdfImporterOptions): PdfImporter;

/** The default importer's functions, which share its queue. */
export const normalizePdf: PdfImporter["normalizePdf"];
export const extractLaPostePdf: PdfImporter["extractLaPostePdf"];
export const importPdf: PdfImporter["importPdf"];
export const importLaPoste: PdfImporter["importLaPoste"];
