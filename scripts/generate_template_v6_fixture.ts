// SPDX-License-Identifier: AGPL-3.0-or-later
// Writes fixtures/template/v6-documents.json and its mb-studio-render mirror
// (story E3-03): the expectations are what mb-studio's TypeScript template
// functions give for the v4 form of each document, which this script runs
// from an mb-studio checkout. Run it with Bun, which runs those TypeScript
// sources as they are, from anywhere:
//
//   bun scripts/generate_template_v6_fixture.ts <mb-studio checkout> [--check]
//
// The checkout may also come from the MB_STUDIO environment variable. The
// description records the checkout's commit (git rev-parse --short HEAD),
// marked when the checkout has local changes. With --check it writes nothing
// and fails when either file differs from what it would write; a file that
// differs only in that commit passes, with a note, since the expectations
// still hold.
import { execFileSync } from 'node:child_process';
import { readFileSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';

const args = process.argv.slice(2);
const check = args.includes('--check');
const studio = args.find((arg) => arg !== '--check') ?? process.env.MB_STUDIO;
if (!studio) throw new Error('usage: bun scripts/generate_template_v6_fixture.ts <mb-studio checkout> [--check]');
const sdk = dirname(import.meta.dir);
const src = join(resolve(studio), 'packages/studio-editor/src');
// The mb-studio commit the expectations come from.
const git = (...command: string[]) => execFileSync('git', ['-C', resolve(studio), ...command], { encoding: 'utf8' }).trim();
let commit = 'an unknown commit';
try {
  commit = git('rev-parse', '--short', 'HEAD');
  if (git('status', '--porcelain', '--untracked-files=no')) commit += ' with local changes';
} catch {
  // Not a git checkout: the description says so.
}
const { resolveRecord } = await import(join(src, 'core/template/derived.ts'));
const { materializeRecord } = await import(join(src, 'core/template/materialize.ts'));
const { placeholderFields, documentFields, documentInputs } = await import(join(src, 'core/template/placeholders.ts'));
const { reviewQuantities } = await import(join(src, 'output/print/quantities.ts'));

type Json = any;
const readJson = (path: string) => JSON.parse(readFileSync(join(sdk, path), 'utf8'));
const resolveFile = (value: Json) => (value && value.$file ? readJson(value.$file) : value);
const expand = (record: Record<string, Json>) =>
  Object.fromEntries(
    Object.entries(record).map(([key, value]) => [
      key,
      typeof value === 'string' ? value : String(value.$string).repeat(value.$times),
    ]),
  );
function assertEqual(actual: unknown, expected: unknown, what: string) {
  if (JSON.stringify(actual) !== JSON.stringify(expected))
    throw new Error(`${what}: ${JSON.stringify(actual)} !== ${JSON.stringify(expected)}`);
}

// The code of the engine's error for each failure of the TypeScript evaluator,
// by its message up to the first colon (mb-studio tests/inline-host.test.ts).
const TEMPLATE_CODES: Record<string, string> = {
  'unclosed expression': 'template.unclosed',
  'unknown field': 'template.unknown_field',
  'unknown transform': 'template.unknown_transform',
  'template limit exceeded': 'template.too_large',
  'invalid numeric/date value': 'template.invalid_value',
};

// v6 documents written for the cases, and their v4 form.
const time = '2026-12-27T12:00:00Z';
const box = (y: number) => ({ x: 1000, y, width: 40000, height: 4000 });
const doc6 = (id: string, title: string, elements: Json[], stories: Json[], data?: Json) => ({
  format: 'makersbrain.studio',
  version: 6,
  id,
  title,
  createdAt: time,
  modifiedAt: time,
  pages: [{ id: 'page-1', size: { width: 50000, height: 30000 }, elements }],
  stories,
  fonts: [{ id: 'bitmap-8x8', family: 'Built-in 8x8', weight: 400, style: 'normal', source: { builtin: 'bitmap-8x8' } }],
  outputs: [
    {
      id: 'thermal',
      name: 'Thermal 50 x 30 mm',
      kind: 'thermal',
      colour: { space: 'mono' },
      dpi: 203,
      raster: { dither: 'threshold', threshold: 128 },
    },
  ],
  ...(data ? { data } : {}),
});
const frame6 = (id: string, y: number) => ({ id, type: 'text', transform: box(y), story: id, overflow: 'word-wrap' });
const story6 = (id: string, text: string, runs?: Json[], color?: string) => ({
  id,
  defaults: { font: 'bitmap-8x8', size: 4000, ...(color ? { color } : {}) },
  text,
  ...(runs ? { runs } : {}),
});
const barcode6 = (id: string, data: string, y: number) => ({ id, type: 'barcode', transform: box(y), data, symbology: 'code128' });
const qr6 = (id: string, data: string, y: number) => ({ id, type: 'qr-code', transform: { x: 42000, y, width: 6000, height: 6000 }, data, errorCorrection: 'M' });
const rectangle6 = (id: string, y: number) => ({ id, type: 'rectangle', transform: box(y) });
const fields6 = (...keys: string[]) => keys.map((key) => ({ key }));
const doc4 = (elements: Json[], template?: Json) => ({ version: 4, elements, ...(template ? { template } : {}) });
const text4 = (id: string, text: string, runs?: Json[], color?: string) => ({
  id,
  type: 'text',
  text,
  fontFamily: 'sans-serif',
  fontWeight: 400,
  fontSize: 4,
  ...(color ? { color } : {}),
  ...(runs ? { runs } : {}),
});

const derivedTemplate = {
  fields: ['name', 'price'],
  records: [
    { name: 'Jam', price: '4.5' },
    { name: 'Tea', price: '3' },
  ],
  currentRecord: 0,
  derived: [
    { name: 'price_short', expression: '{{price | number:0}} €' },
    { name: 'line', expression: '{{name | upper}} · {{price_short}}' },
  ],
};
const inputsDerived = [
  { name: 'full', expression: '{{first}} {{last}}' },
  { name: 'formatted', expression: '{{full | upper}}' },
  { name: 'unused', expression: '{{sensitive}}' },
];
const transformsText = {
  price: '{{price | number:2}} EUR, {{day | date:%d/%m/%Y}}, {{@date}}',
  label: '{{name | default:"none" | upper}}',
};
const runs: Record<string, { text: string; v4: Json[]; color?: string }> = {
  greeting: { text: 'Hello {{name}}!', v4: [{ text: 'Hello ' }, { text: '{{name}}', underline: true }, { text: '!' }] },
  vanishing: { text: 'A{{x}}B', v4: [{ text: 'A' }, { text: '{{x}}', fontSize: 5 }, { text: 'B' }] },
  spanning: { text: 'x {{name}} y', v4: [{ text: 'x {{na' }, { text: 'me}} y', fontStyle: 'italic' }] },
  canonical: {
    text: '{{a}}{{b}}c',
    v4: [{ text: '{{a}}', fontStyle: 'normal' }, { text: '{{b}}' }, { text: 'c', letterSpacing: 0.5 }],
  },
  // Each run but the last restates one of the story's settings, which the
  // canonical form drops.
  restating: {
    text: 'p{{a}}q{{b}}r s',
    color: '#112233',
    v4: [
      { text: 'p', fontSize: 4 },
      { text: '{{a}}', underline: false },
      { text: 'q', letterSpacing: 0 },
      { text: '{{b}}', fontFamily: 'sans-serif', fontWeight: 400 },
      { text: 'r', color: '#112233' },
      { text: ' s', underline: true },
    ],
  },
};
// A v4 run as the v6 run it converts to, for the runs document: the face is
// the built-in one, lengths in micrometres, the italic style a flag.
function run6(run: Json): Json {
  const out: Json = { text: run.text };
  if (run.fontFamily !== undefined) {
    if (run.fontFamily !== 'sans-serif' || (run.fontWeight ?? 400) !== 400) throw new Error('unmapped face');
    out.font = 'bitmap-8x8';
  }
  if (run.fontSize !== undefined) out.size = Math.round(run.fontSize * 1000);
  if (run.color !== undefined) out.color = run.color;
  if (run.fontStyle !== undefined) out.italic = run.fontStyle === 'italic';
  if (run.underline !== undefined) out.underline = run.underline;
  if (run.letterSpacing !== undefined) out.letterSpacing = Math.round(run.letterSpacing * 1000);
  return out;
}
const runEntries = Object.entries(runs);

const corpus = (name: string, v6: string) => ({
  name,
  v6: { $file: v6 },
  typescript: { $file: `tools/convert-v5/fixtures/v5/${name}.editor.json` },
});
const documents: Json[] = [
  {
    name: 'template',
    v6: readJson('tools/convert-v5/fixtures/expected/template.mbs.json'),
    typescript: { $file: 'tools/convert-v5/fixtures/v5/template.editor.json' },
  },
  corpus('atelier-products', 'fixtures/v6/converted/atelier-products.mbs.json'),
  corpus('example-label', 'fixtures/v6/converted/example-label.mbs.json'),
  corpus('product-label', 'fixtures/v6/converted/product-label.mbs.json'),
  corpus('sdk-v5-text', 'fixtures/v6/converted/sdk-v5-text.mbs.json'),
  {
    name: 'derived-test',
    v6: doc6('derived-test', 'derived.test.ts', [frame6('t', 1000)], [story6('t', '{{line}}')], {
      fields: fields6('name', 'price'),
      derived: derivedTemplate.derived,
      records: derivedTemplate.records,
    }),
    typescript: doc4([{ id: 't', type: 'text', text: '{{line}}' }], derivedTemplate),
  },
  {
    name: 'derived-broken',
    v6: doc6('derived-broken', 'derived.test.ts, broken formula', [frame6('t', 1000)], [story6('t', '{{x}}')], {
      fields: fields6('name', 'price'),
      derived: [{ name: 'x', expression: '{{missing}}' }],
      records: derivedTemplate.records,
    }),
    typescript: doc4([{ id: 't', type: 'text', text: '{{x}}' }], {
      ...derivedTemplate,
      derived: [{ name: 'x', expression: '{{missing}}' }],
    }),
  },
  {
    name: 'placeholders-elements',
    v6: doc6(
      'placeholders-elements',
      'placeholders.test.ts, elements',
      [frame6('t', 1000), barcode6('b', '{{sku}}', 6000), rectangle6('r', 12000)],
      [story6('t', '{{name}}')],
    ),
    typescript: doc4([
      { id: 't', type: 'text', text: '{{name}}' },
      { id: 'b', type: 'barcode', value: '{{sku}}' },
      { id: 'r', type: 'rectangle' },
    ]),
  },
  {
    name: 'placeholders-inputs',
    v6: doc6(
      'placeholders-inputs',
      'placeholders.test.ts, inputs',
      [frame6('text', 1000), qr6('qr', '{{ticket}}', 1000), barcode6('barcode', '{{ticket}}', 8000)],
      [story6('text', '{{formatted}} {{@date}}')],
      { fields: fields6('ticket', 'first', 'last', 'sensitive'), derived: inputsDerived },
    ),
    typescript: doc4(
      [
        { id: 'text', type: 'text', text: '{{formatted}} {{@date}}' },
        { id: 'qr', type: 'qr', value: '{{ticket}}' },
        { id: 'barcode', type: 'barcode', value: '{{ticket}}' },
      ],
      { fields: ['ticket', 'first', 'last', 'sensitive'], records: [], currentRecord: 0, derived: inputsDerived },
    ),
  },
  {
    name: 'transforms',
    v6: doc6(
      'transforms',
      'Transforms',
      [frame6('price', 1000), frame6('label', 6000)],
      [story6('price', transformsText.price), story6('label', transformsText.label)],
      { fields: fields6('price', 'day', 'name') },
    ),
    typescript: doc4([text4('price', transformsText.price), text4('label', transformsText.label)], {
      fields: ['price', 'day', 'name'],
      records: [],
      currentRecord: 0,
    }),
  },
  {
    name: 'runs',
    v6: doc6(
      'runs',
      'Styled runs',
      runEntries.map(([id], index) => frame6(id, 1000 + index * 5000)),
      runEntries.map(([id, item]) => story6(id, item.text, item.v4.map(run6), item.color)),
      { fields: fields6('name', 'x', 'a', 'b') },
    ),
    typescript: doc4(
      runEntries.map(([id, item]) => text4(id, item.text, item.v4, item.color)),
      { fields: ['name', 'x', 'a', 'b'], records: [], currentRecord: 0 },
    ),
  },
  {
    name: 'unclosed',
    validate: false,
    v6: doc6('unclosed', 'Unclosed expression', [frame6('u', 1000)], [story6('u', 'Hello {{name')]),
    typescript: doc4([text4('u', 'Hello {{name')]),
  },
  {
    name: 'unknown-transform',
    validate: false,
    v6: doc6('unknown-transform', 'Unknown transform', [frame6('u', 1000)], [story6('u', '{{name | shout}}')]),
    typescript: doc4([text4('u', '{{name | shout}}')]),
  },
];

const placeholderCases = [
  ['{{name | upper}} {{price|number:2}}', '{{@date}} {{ name }}', 'plain'],
  ['{{a}b}} {{ c }}'],
  ['{{{x}}'],
  ['{{ | upper}} {{@ref}} {{x|}}'],
  ['{{\u00a0name\ufeff}} {{a\u0085}} {{b\u2028}}'],
  ['{{a {{b}} c}}'],
  ['{{', '}}{{x}}', '{{y'],
  ['{{x}}', '{{x}} {{y}}'],
].map((sources) => ({ sources, fields: placeholderFields(sources) }));
assertEqual(placeholderCases[0].fields, ['name', 'price'], 'placeholders.test.ts placeholderFields');

const en = { locale: 'en', currentDate: '1970-01-01' };
const materializeSpecs: Json[] = [
  { name: 'template, record 0', document: 'template', record: { name: 'Alpha', price: '1.00', qty: '2' }, ...en },
  { name: 'template, record 1', document: 'template', record: { name: 'Beta', price: '2.50', qty: '1' }, ...en },
  ...[' 3 ', '1,0', '007', '100.00', '', '101', 'abc', '1.5', '-1', '1.', '2,00,0'].map((qty) => ({
    name: `template, quantity ${JSON.stringify(qty)}`,
    document: 'template',
    record: { name: 'Gamma', price: '3', qty },
    ...en,
  })),
  { name: 'template, no quantity', document: 'template', record: { name: 'Delta', price: '4' }, ...en },
  {
    name: 'template, derived column without its field',
    document: 'template',
    record: { name: 'Alpha', qty: '1' },
    ...en,
    at: { derived: 0 },
  },
  {
    name: 'atelier-products',
    document: 'atelier-products',
    record: { reference: 'AT-001', unit_price: '12.50 €', description: 'Hand-thrown bowl' },
    ...en,
  },
  {
    name: 'atelier-products, QR code without its field',
    document: 'atelier-products',
    record: { unit_price: '12.50 €', description: 'Hand-thrown bowl' },
    ...en,
    at: { page: 0, element: 0 },
  },
  {
    name: 'atelier-products, story without its field',
    document: 'atelier-products',
    record: { reference: 'AT-001', unit_price: '12.50 €' },
    ...en,
    at: { page: 0, element: 3 },
  },
  {
    name: 'example-label',
    document: 'example-label',
    record: { qr: 'https://example.com/p/1', name: 'Bowl', ref: 'B-1', price_short: '12', batch: 'L42' },
    ...en,
  },
  {
    name: 'product-label',
    document: 'product-label',
    record: { name: 'Vase', price: '30', ref: 'V-3', qr: 'V-3', batch: 'L7', price_short: '30' },
    ...en,
  },
  { name: 'sdk-v5-text', document: 'sdk-v5-text', record: { name: 'Ada' }, ...en },
  {
    name: 'sdk-v5-text, a value over 1,000,000 bytes',
    document: 'sdk-v5-text',
    record: { name: { $string: 'x', $times: 1_000_001 } },
    ...en,
    at: { page: 0, element: 0 },
  },
  { name: 'derived.test.ts, record 0', document: 'derived-test', record: derivedTemplate.records[0], ...en },
  { name: 'derived.test.ts, record 1', document: 'derived-test', record: derivedTemplate.records[1], ...en },
  {
    name: 'derived.test.ts, broken formula',
    document: 'derived-broken',
    record: derivedTemplate.records[0],
    ...en,
    at: { derived: 0 },
  },
  {
    name: 'placeholders.test.ts, elements',
    document: 'placeholders-elements',
    record: { name: 'Jam', sku: 'JAM-001' },
    ...en,
  },
  {
    name: 'placeholders.test.ts, inputs',
    document: 'placeholders-inputs',
    record: { ticket: 'T-1', first: 'Ada', last: 'Lovelace', sensitive: 'kept' },
    locale: 'en',
    currentDate: '2026-12-27',
  },
  {
    name: 'placeholders.test.ts, inputs, unused column without its field',
    document: 'placeholders-inputs',
    record: { ticket: 'T-1', first: 'Ada', last: 'Lovelace' },
    ...en,
    at: { derived: 2 },
  },
  {
    name: 'transforms, fr-FR',
    document: 'transforms',
    record: { price: '4.5', day: '2026-12-27', name: 'jam' },
    locale: 'fr-FR',
    currentDate: '2026-12-24',
  },
  {
    name: 'transforms, default',
    document: 'transforms',
    record: { price: '0.125', day: '2024-02-29', name: '' },
    ...en,
  },
  {
    name: 'transforms, not a number',
    document: 'transforms',
    record: { price: 'abc', day: '2026-12-27', name: 'jam' },
    ...en,
    at: { page: 0, element: 0 },
  },
  {
    name: 'transforms, not a date',
    document: 'transforms',
    record: { price: '1', day: '2026-02-30', name: 'jam' },
    ...en,
    at: { page: 0, element: 0 },
  },
  {
    name: 'transforms, missing field',
    document: 'transforms',
    record: { day: '2026-12-27', name: 'jam' },
    ...en,
    at: { page: 0, element: 0 },
  },
  { name: 'runs', document: 'runs', record: { name: 'Ada', x: '', a: '1', b: '2' }, ...en },
  { name: 'runs, every value set', document: 'runs', record: { name: 'Bo', x: 'yes', a: '', b: '' }, ...en },
  { name: 'unclosed', document: 'unclosed', record: { name: 'Ada' }, ...en, at: { page: 0, element: 0 } },
  {
    name: 'unknown transform',
    document: 'unknown-transform',
    record: { name: 'Ada' },
    ...en,
    at: { page: 0, element: 0 },
  },
];

const byName = new Map(documents.map((entry) => [entry.name, entry]));
const fields = documents.map((entry) => {
  const v4 = resolveFile(entry.typescript);
  const inputs = documentInputs(v4);
  return { document: entry.name, placeholders: documentFields(v4), inputs: inputs.fields, derived: inputs.derived };
});
// The literal expectations of placeholders.test.ts.
assertEqual(fields.find((entry) => entry.document === 'placeholders-elements')!.placeholders, ['name', 'sku'], 'documentFields');
assertEqual(
  fields.find((entry) => entry.document === 'placeholders-inputs')!,
  { document: 'placeholders-inputs', placeholders: ['formatted', 'ticket'], inputs: ['ticket', 'first', 'last'], derived: inputsDerived.slice(0, 2) },
  'documentInputs',
);

const materialize = materializeSpecs.map((spec) => {
  const entry = byName.get(spec.document);
  if (!entry) throw new Error(spec.document);
  const v4 = structuredClone(resolveFile(entry.typescript));
  const record = expand(spec.record);
  const options = { locale: spec.locale, currentDate: spec.currentDate };
  v4.template = { ...(v4.template ?? { fields: [], currentRecord: 0 }), records: [record], currentRecord: 0 };
  const { at, ...out } = spec;
  try {
    const resolved = resolveRecord(v4.template, record, options);
    const result = materializeRecord(v4, 0, options as never);
    if (at) throw new Error(`${spec.name}: expected a failure`);
    const field = v4.template.quantityField;
    let quantity: Json = null;
    if (field !== undefined) {
      const review = reviewQuantities([resolved], field);
      quantity = review.invalid.length ? 'invalid' : review.counts[0];
    }
    const elements = result.elements.flatMap((element: Json) =>
      element.type === 'text'
        ? [{ id: element.id, text: element.text, ...(element.runs ? { runs: element.runs.map(run6) } : {}) }]
        : element.type === 'barcode' || element.type === 'qr'
          ? [{ id: element.id, data: element.value }]
          : [],
    );
    return { ...out, resolved, quantity, elements };
  } catch (error) {
    if (!at) throw error;
    const message = (error as Error).message;
    const code = TEMPLATE_CODES[message.split(':')[0]];
    if (!code) throw error;
    return { ...out, error: message, code, at };
  }
});
// The literal expectations of derived.test.ts.
const derived0 = materialize.find((entry) => entry.name === 'derived.test.ts, record 0');
assertEqual(derived0.resolved, { name: 'Jam', price: '4.5', price_short: '5 €', line: 'JAM · 5 €' }, 'resolveRecord');
const derived1 = materialize.find((entry) => entry.name === 'derived.test.ts, record 1');
assertEqual(derived1.elements, [{ id: 't', text: 'TEA · 3 €' }], 'materializeRecord');
const broken = materialize.find((entry) => entry.name === 'derived.test.ts, broken formula');
assertEqual(broken.error, 'unknown field: missing', 'broken formula');

const DESCRIPTION = [
  "Template evaluation of v6 documents (story E3-03): mb_studio_render::template's fields, resolve_record, materialize and placeholder_fields against mb-studio's TypeScript documentFields and documentInputs, resolveRecord, materializeRecord, placeholderFields and reviewQuantities, which read the v4 model and which E3 deletes.",
  "In documents, each document has its v6 form (v6), which crates/mb-studio-render/tests/template_v6.rs reads, and the v4 form the TypeScript functions read (typescript); {\"$file\": path} is the JSON of the file at the path from the repository's root. The v6 forms are the corpus template golden (a copy of tools/convert-v5/fixtures/expected/template.mbs.json, which tools/convert-v5/tests/golden.rs holds to it while the converter exists), the four converted known labels of fixtures/v6/converted (the Sheets templates atelier-products and example-label among them), whose v4 forms are the converter corpus's .editor.json files, and documents written for these cases: the template cases of mb-studio's packages/studio-editor/tests/pure/derived.test.ts and placeholders.test.ts (derived-test, derived-broken, placeholders-elements, placeholders-inputs), transforms, styled runs, and two documents that validate refuses (validate false), which the test reads with serde alone.",
  "placeholderFields gives the TypeScript placeholderFields of each list of sources; fields gives, for every document, documentFields (placeholders) and documentInputs (inputs and derived).",
  "In materialize, each case fills a document with a record in a locale on a date (currentDate). The expectations are what the TypeScript gives for the v4 form with that one record: resolved is resolveRecord, quantity is the count reviewQuantities reads from the resolved record for the document's quantityField (invalid for one it refuses, null without quantityField), and elements lists, in element order, each text element of materializeRecord's result with its text and its runs as v6 runs, and each barcode and QR code with its data. A case that fails gives the TypeScript evaluator's message (error), the code of the engine's error for it, as mb-studio's tests/inline-host.test.ts maps the message to the code of the Studio module's error, and where the Rust side fails (at): the derived column's index, or the page and element; the TypeScript gives no place. In a record, {\"$string\": text, \"$times\": n} is the text n times over.",
  `The expectations were generated with mb-studio's TypeScript at ${commit} by scripts/generate_template_v6_fixture.ts, which writes this file and its mirror in crates/mb-studio-render/fixtures/template: run it with Bun as bun scripts/generate_template_v6_fixture.ts <mb-studio checkout>, and with --check to compare instead of writing.`,
].join(' ');
const fixture = {
  spdxLicense: 'AGPL-3.0-or-later',
  description: DESCRIPTION,
  documents,
  placeholderFields: placeholderCases,
  fields,
  materialize,
};
const text = `${JSON.stringify(fixture, null, 2)}\n`;
const files = ['fixtures/template', 'crates/mb-studio-render/fixtures/template'].map(
  (folder) => `${folder}/v6-documents.json`,
);
if (check) {
  const counts = `${documents.length} documents, ${fields.length} field lists, ${materialize.length} materializations`;
  let older = false;
  const stale = files.filter((file) => {
    const current = readFileSync(join(sdk, file), 'utf8');
    if (current === text) return false;
    // The same expectations, written from another mb-studio commit.
    const recorded = JSON.parse(current).description;
    if (current === `${JSON.stringify({ ...fixture, description: recorded }, null, 2)}\n`) {
      older = true;
      return false;
    }
    return true;
  });
  if (stale.length) {
    console.error(`differs from what the TypeScript gives: ${stale.join(', ')}`);
    process.exit(1);
  }
  console.log(
    older
      ? `up to date: ${counts}, which mb-studio at ${commit} still gives; the description names another commit`
      : `up to date: ${counts}`,
  );
} else {
  for (const file of files) writeFileSync(join(sdk, file), text);
  console.log(`wrote ${documents.length} documents, ${fields.length} field lists, ${materialize.length} materializations`);
}
