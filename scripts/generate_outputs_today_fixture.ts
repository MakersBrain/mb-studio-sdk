// SPDX-License-Identifier: AGPL-3.0-or-later
// Writes fixtures/engine-outputs-today.json (story E3-05): the v5 documents
// that today's editor sends this repository's module for a batch PDF and a
// sheet PDF of the corpus's `template` file with a third record, and the
// SHA-256 of each PDF the module returns. The story's first criterion holds
// the v6 export of the `template` golden, filled with the same three
// records, to those PDFs: crates/mb-studio-wasm/tests/engine_outputs.rs
// renders the documents natively, as renderBatchPdf and buildSheetPdf, and
// compares the bytes.
//
// The documents come from an mb-studio checkout, whose TypeScript this
// script runs as the editor's panels run it, with Bun, from anywhere:
//
//   bun scripts/generate_outputs_today_fixture.ts <mb-studio checkout> [--check]
//
// The checkout may also come from the MB_STUDIO environment variable; it
// needs its node_modules (npm ci), and this repository the Node build of the
// module (npm run build in crates/mb-studio-wasm), which the checkout's
// adapter calls in place of its own. The batch is BatchPanel's: each record
// materialized by `materializeBatchPages`, one copy each, then
// `exportBatchPdf`, which hands the documents to the adapter's `exportPdf`.
// The sheet is SheetPanel's in records mode: each resolved record
// materialized, prepared for output, then the adapter's `exportSheetPdf` on
// a grid of 3 x 12 labels of 60 x 22 mm on A4, from slot 1, at 300 dpi. The
// description records the checkout's commit, marked when the checkout has
// local changes. With --check it writes nothing and fails when the file
// differs from what it would write but for that commit.
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { readFileSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { dirname, join, resolve } from 'node:path';

const args = process.argv.slice(2);
const check = args.includes('--check');
const studio = args.find((arg) => arg !== '--check') ?? process.env.MB_STUDIO;
if (!studio) throw new Error('usage: bun scripts/generate_outputs_today_fixture.ts <mb-studio checkout> [--check]');
const sdk = dirname(import.meta.dir);
const src = join(resolve(studio), 'packages/studio-editor/src');
const git = (...command: string[]) => execFileSync('git', ['-C', resolve(studio), ...command], { encoding: 'utf8' }).trim();
let commit = 'an unknown commit';
try {
  commit = git('rev-parse', '--short', 'HEAD');
  if (git('status', '--porcelain', '--untracked-files=no')) commit += ' with local changes';
} catch {
  // Not a git checkout: the description says so.
}
// Each materialized document gets a fresh id in its editor state, which no
// PDF reads: number them, so that the file is the same from run to run.
let uuids = 0;
globalThis.crypto.randomUUID = () =>
  `00000000-0000-4000-8000-${(uuids += 1).toString(16).padStart(12, '0')}` as `${string}-${string}-${string}-${string}-${string}`;
const { parseDocument } = await import(join(src, 'formats/files.ts'));
const { createStudioMethods } = await import(join(src, 'engine/printer-sdk-adapter.ts'));
const { materializeBatchPages } = await import(join(src, 'output/print/batch-documents.ts'));
const { exportBatchPdf } = await import(join(src, 'output/print/batch-pdf.ts'));
const { prepareDocumentForOutput } = await import(join(src, 'output/output-preparation.ts'));
const { resolvedRecords } = await import(join(src, 'core/template/derived.ts'));

// This repository's module, each call of the two PDF exports recorded.
const require = createRequire(import.meta.url);
const module = require(join(sdk, 'crates/mb-studio-wasm/pkg/node/mb_studio_wasm.cjs'));
const calls: Record<string, string[]> = {};
const recording = new Proxy(module, {
  get(target, key: string) {
    const value = target[key];
    if (typeof value !== 'function') return value;
    if (key !== 'renderBatchPdf' && key !== 'buildSheetPdf') return value.bind(target);
    return (...call: string[]) => {
      if (calls[key]) throw new Error(`${key} was called twice`);
      calls[key] = call;
      return value.apply(target, call);
    };
  },
});
const methods = createStudioMethods(recording);
const sha256 = (bytes: Uint8Array) => createHash('sha256').update(bytes).digest('hex');

// The corpus file, as the editor opens it, with a third record.
const THIRD = { name: 'Gamma', price: '3.75', qty: '1' };
const document = parseDocument(readFileSync(join(sdk, 'tools/convert-v5/fixtures/v5/template.mbs.json'), 'utf8'));
document.template.records.push(THIRD);

// BatchPanel: each record once.
const pages = await materializeBatchPages(document, methods, [], undefined);
const batch = await exportBatchPdf(
  methods,
  pages.map((page: { document: unknown }) => ({ document: page.document, copies: 1 })),
);

// SheetPanel, records mode.
const LAYOUT = {
  kind: 'grid',
  id: 'a4-60x22-3x12',
  paperWidthUm: 210_000,
  paperHeightUm: 297_000,
  rows: 12,
  columns: 3,
  labelWidthUm: 60_000,
  labelHeightUm: 22_000,
  marginLeftUm: 10_000,
  marginTopUm: 5_500,
  gapXUm: 5_000,
  gapYUm: 2_000,
  fillOrder: 'row-major',
};
const OPTIONS = { firstSlot: 1, dpi: 300 };
const sources = await Promise.all(
  resolvedRecords(document.template).map((record: Record<string, string>) => methods.materializeRecord(document, record)),
);
const documents = await Promise.all(
  sources.map(
    async (source: unknown) => (await prepareDocumentForOutput(source, { materializer: methods, measurer: methods })).document,
  ),
);
const sheet = await methods.exportSheetPdf(documents, LAYOUT, OPTIONS);

const [batchDocuments] = calls.renderBatchPdf ?? [];
const [sheetDocuments, sheetLayout, sheetOptions] = calls.buildSheetPdf ?? [];
if (!batchDocuments || !sheetDocuments) throw new Error('the adapter did not call renderBatchPdf and buildSheetPdf');
const fixture = {
  spdxLicense: 'AGPL-3.0-or-later',
  description:
    "What today's editor sends the Studio module for a batch PDF and a sheet PDF of the corpus's template file " +
    `(tools/convert-v5/fixtures/v5/template.mbs.json) with a third record, ${JSON.stringify(THIRD)}, and the ` +
    'SHA-256 of the PDF the module returns: written by scripts/generate_outputs_today_fixture.ts from mb-studio ' +
    `${commit} (BatchPanel, one copy of each record; SheetPanel in records mode). ` +
    'crates/mb-studio-wasm/tests/engine_outputs.rs holds the v6 export of the template golden, filled with the same ' +
    'records, to these PDFs (story E3-05).',
  third: THIRD,
  batch: { documents: JSON.parse(batchDocuments), sha256: sha256(batch) },
  sheet: {
    documents: JSON.parse(sheetDocuments),
    layout: JSON.parse(sheetLayout),
    options: JSON.parse(sheetOptions),
    sha256: sha256(sheet),
  },
};
const path = join(sdk, 'fixtures/engine-outputs-today.json');
const text = JSON.stringify(fixture, null, 2) + '\n';
if (check) {
  const current = JSON.parse(readFileSync(path, 'utf8'));
  const without = (value: { description: string }) => ({ ...value, description: value.description.replace(/mb-studio .*? \(/, 'mb-studio (') });
  if (JSON.stringify(without(current)) !== JSON.stringify(without(fixture))) {
    console.error(`${path} differs from what mb-studio ${commit} gives`);
    process.exit(1);
  }
  if (current.description !== fixture.description) console.log(`note: ${path} was written from another mb-studio commit`);
  console.log(`${path} holds what mb-studio ${commit} gives`);
} else {
  writeFileSync(path, text);
  console.log(`wrote ${path} from mb-studio ${commit}`);
}
