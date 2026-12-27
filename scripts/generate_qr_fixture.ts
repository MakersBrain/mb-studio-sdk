// SPDX-License-Identifier: AGPL-3.0-or-later
// Writes crates/mb-studio-render/fixtures/qr/npm-qrcode.json (story E3-02):
// the QR codes that the npm qrcode package, which mb-studio's encodeQr calls,
// makes for the QR codes of the corpus, of the v6 fixtures and of the Google
// Sheets templates, and for data written at random to reach every mode, the
// version boundaries and data too long for version 40. The projection's own
// encoder must make the same codes. Run it with Bun from anywhere:
//
//   bun scripts/generate_qr_fixture.ts <mb-studio checkout> [--check]
//
// The checkout, which must have its node_modules, may also come from the
// MB_STUDIO environment variable. The description records the qrcode version.
// With --check it writes nothing and fails when the file differs from what it
// would write.
import { createHash } from 'node:crypto';
import { createRequire } from 'node:module';
import { readdirSync, readFileSync, statSync, writeFileSync } from 'node:fs';
import { dirname, join, relative, resolve } from 'node:path';

const args = process.argv.slice(2);
const check = args.includes('--check');
const studio = args.find((arg) => arg !== '--check') ?? process.env.MB_STUDIO;
if (!studio) throw new Error('usage: bun scripts/generate_qr_fixture.ts <mb-studio checkout> [--check]');
const sdk = dirname(import.meta.dir);
const editor = join(resolve(studio), 'packages/studio-editor');
const require = createRequire(join(editor, 'package.json'));
const QRCode = require('qrcode');
const qrVersion: string = JSON.parse(readFileSync(require.resolve('qrcode/package.json'), 'utf8')).version;

type Level = 'L' | 'M' | 'Q' | 'H';
const LEVELS: Level[] = ['L', 'M', 'Q', 'H'];
const MODES: Record<string, string> = { Numeric: 'N', Alphanumeric: 'A', Byte: 'B', Kanji: 'K' };

/** What QRCode.create, as encodeQr calls it, makes of the data at the level. */
function encode(data: string, level: Level) {
  let symbol;
  try {
    symbol = QRCode.create(data, { errorCorrectionLevel: level });
  } catch (error) {
    return { error: (error as Error).message.trim() };
  }
  const size: number = symbol.modules.size;
  const bits = Array.from(symbol.modules.data as Uint8Array, (bit) => (bit ? '1' : '0')).join('');
  return {
    version: symbol.version as number,
    mask: symbol.maskPattern as number,
    size,
    segments: symbol.segments
      .map((segment: any) => `${MODES[segment.mode.id]}${segment.getLength()}`)
      .join(' '),
    modules: createHash('sha256').update(bits).digest('hex'),
  };
}

// The QR codes of the documents: v6 files (qr-code elements, data) and the
// v4 Sheets templates of mb-studio (qr elements, value).
type Found = { data: string; level: Level; sources: Set<string> };
const found = new Map<string, Found>();
function walk(value: any, source: string) {
  if (Array.isArray(value)) value.forEach((item) => walk(item, source));
  else if (value && typeof value === 'object') {
    const data = value.type === 'qr-code' ? value.data : value.type === 'qr' ? value.value : undefined;
    if (typeof data === 'string' && LEVELS.includes(value.errorCorrection)) {
      const key = JSON.stringify([data, value.errorCorrection]);
      const entry = found.get(key) ?? { data, level: value.errorCorrection, sources: new Set<string>() };
      entry.sources.add(source);
      found.set(key, entry);
    }
    Object.values(value).forEach((item) => walk(item, source));
  }
}
function files(folder: string): string[] {
  return readdirSync(folder)
    .sort()
    .flatMap((name) => {
      const path = join(folder, name);
      return statSync(path).isDirectory() ? files(path) : name.endsWith('.json') ? [path] : [];
    });
}
const v6 = [...files(join(sdk, 'tools/convert-v5/fixtures/expected')), ...files(join(sdk, 'fixtures/v6'))].filter(
  (path) => path.endsWith('.mbs.json') || path.includes('/fixtures/v6/valid/'),
);
for (const path of v6) walk(JSON.parse(readFileSync(path, 'utf8')), relative(sdk, path));
const sheets = join(resolve(studio), 'integrations/google-sheets');
for (const name of ['atelier-products.mbs.json', 'example-label.json']) {
  walk(JSON.parse(readFileSync(join(sheets, name), 'utf8')), `mb-studio integrations/google-sheets/${name}`);
}
if (!found.size) throw new Error('no QR code in the documents');

const documents = [...found.values()]
  .sort((a, b) => (a.data < b.data ? -1 : a.data > b.data ? 1 : LEVELS.indexOf(a.level) - LEVELS.indexOf(b.level)))
  .map(({ data, level, sources }) => ({ data, errorCorrection: level, sources: [...sources].sort(), ...encode(data, level) }));
// The same data at the other levels.
const levels = [...new Set(documents.map((entry) => entry.data))].flatMap((data) =>
  LEVELS.filter((level) => !found.has(JSON.stringify([data, level]))).map((level) => ({
    data,
    errorCorrection: level,
    ...encode(data, level),
  })),
);

// Data written at random, from a fixed seed (the editor's own generator).
let seed = 2026;
const next = () => {
  seed = (Math.imul(1664525, seed) + 1013904223) >>> 0;
  return seed / 4294967296;
};
const pick = (items: string[]) => items[Math.floor(next() * items.length)];
const ALPHABETS: Record<string, string[]> = {
  digits: [...'0123456789'],
  alphanumeric: [...'ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789 $%*+-./:'],
  url: [...'abcdefghijklmnopqrstuvwxyz0123456789:/.?=&-_'],
  // Runs of every class, so that the segmentation has choices to make.
  mixed: [...'0123456789ABCXYZ $%*+-./:abcxyz{}_#@'],
  unicode: ['é', '€', 'ß', '日', '本', '語', '\u{20BB7}', '\n', 'a', 'Z', '7', ' ', '-'],
};
const word = (alphabet: string[], length: number) => {
  let text = '';
  while (text.length < length) {
    // Runs of 1 to 12 of a character class make segment boundaries.
    const run = 1 + Math.floor(next() * 12);
    const subset = alphabet.slice(Math.floor(next() * alphabet.length));
    for (let i = 0; i < run && text.length < length; i++) text += pick(subset);
  }
  return text;
};
const random: any[] = [];
for (const [name, alphabet] of Object.entries(ALPHABETS)) {
  for (let i = 0; i < 40; i++) {
    // Mostly short; one in eight up to 2000 characters, past version 27.
    const length = 1 + Math.floor(next() * (i % 8 === 7 ? 2000 : 90));
    const level = LEVELS[Math.floor(next() * 4)];
    const data = word(alphabet, length);
    random.push({ alphabet: name, data, errorCorrection: level, ...encode(data, level) });
  }
}
// Too long for version 40 at H, and at L.
for (const [data, level] of [
  ['9'.repeat(4096), 'H'],
  ['é'.repeat(1500), 'L'],
] as [string, Level][]) {
  random.push({ alphabet: 'too long', data, errorCorrection: level, ...encode(data, level) });
}

const DESCRIPTION = [
  "The QR codes of the npm qrcode package (story E3-02), which mb-studio's encodeQr calls as QRCode.create(data, { errorCorrectionLevel }) and which crates/mb-studio-render/src/project/qr.rs ports for the fitted QR codes the projection draws.",
  'Each case gives the data and its level, and either what qrcode makes of it, the version, the mask, the size in modules, the segments (a mode letter, N numeric, A alphanumeric, B byte, and the count of characters, or of bytes in byte mode) and the SHA-256 of its modules as a string of 0 and 1, row by row, or the error it throws.',
  'documents are the QR codes of the corpus goldens (tools/convert-v5/fixtures/expected), of fixtures/v6 and of mb-studio\'s Google Sheets templates, with the files they are in; levels are the same data at the other levels; random is data written at random from a fixed seed, in five alphabets, and data too long for version 40.',
  `The expectations were generated with qrcode ${qrVersion} by scripts/generate_qr_fixture.ts: run it with Bun as bun scripts/generate_qr_fixture.ts <mb-studio checkout>, and with --check to compare instead of writing.`,
].join(' ');
const fixture = { spdxLicense: 'AGPL-3.0-or-later', description: DESCRIPTION, documents, levels, random };
const text = `${JSON.stringify(fixture, null, 2)}\n`;
const file = 'crates/mb-studio-render/fixtures/qr/npm-qrcode.json';
const counts = `${documents.length} document codes, ${levels.length} at other levels, ${random.length} random`;
if (check) {
  if (readFileSync(join(sdk, file), 'utf8') !== text) {
    console.error(`differs from what qrcode ${qrVersion} gives: ${file}`);
    process.exit(1);
  }
  console.log(`up to date: ${counts}`);
} else {
  writeFileSync(join(sdk, file), text);
  console.log(`wrote ${counts}`);
}
