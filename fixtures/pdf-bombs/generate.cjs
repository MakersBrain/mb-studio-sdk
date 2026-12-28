// SPDX-License-Identifier: AGPL-3.0-or-later
// Writes the generated PDFs of fixtures/pdf-bombs (story E3-51), each under
// 64 KiB, that would take the PDF module past its memory if it read them
// whole. The review's PDFs beside them are copied as the review of story
// E3-05 made them.
//
// usage: node generate.cjs
//
// A stream of gigabytes is one mebibyte deflated once, flushed to a byte,
// and its blocks repeated, with the zlib checksum combined.
const fs = require("node:fs");
const path = require("node:path");
const zlib = require("node:zlib");

const MIB = 1 << 20;
const GIB = 1024 * MIB;

const BASE = 65521;
const adler = (bytes) => {
  let a = 1;
  let b = 0;
  for (const byte of bytes) {
    a = (a + byte) % BASE;
    b = (b + a) % BASE;
  }
  return { sum: b * 65536 + a, length: bytes.length };
};
// zlib's adler32_combine: the checksum of two byte strings one after the other.
const adlerAppend = (first, second) => {
  const rem = second.length % BASE;
  const a1 = first.sum % 65536;
  const b1 = Math.floor(first.sum / 65536);
  const a2 = second.sum % 65536;
  const b2 = Math.floor(second.sum / 65536);
  const a = (a1 + a2 + BASE - 1) % BASE;
  const b = (((rem * a1) % BASE) + b1 + b2 + BASE - rem) % BASE;
  return { sum: b * 65536 + a, length: first.length + second.length };
};
const adlerRepeat = (piece, times) => {
  let result = { sum: 1, length: 0 };
  let power = piece;
  while (times > 0) {
    if (times % 2 === 1) result = adlerAppend(result, power);
    power = adlerAppend(power, power);
    times = Math.floor(times / 2);
  }
  return result;
};
const flushed = (bytes) => zlib.deflateRawSync(bytes, { level: 9, finishFlush: zlib.constants.Z_SYNC_FLUSH });
// zlib of each part's bytes its number of times, one after the other.
const zlibParts = (parts) => {
  const out = [Buffer.from([0x78, 0xda])];
  let checksum = { sum: 1, length: 0 };
  for (const [piece, times] of parts) {
    const blocks = flushed(piece);
    for (let i = 0; i < times; i++) out.push(blocks);
    checksum = adlerAppend(checksum, adlerRepeat(adler(piece), times));
  }
  const end = Buffer.alloc(6);
  end[0] = 0x03;
  end.writeUInt32BE(checksum.sum, 2);
  out.push(end);
  return Buffer.concat(out);
};
// zlib of the zlib of `byte` repeated `total` times, a whole number of MiB.
const zlibTwice = (byte, total) => {
  const chunk = Buffer.alloc(MIB, byte);
  const whole = total / MIB;
  const blocks = flushed(chunk);
  const innerEnd = Buffer.alloc(6);
  innerEnd[0] = 0x03;
  innerEnd.writeUInt32BE(adlerRepeat(adler(chunk), whole).sum, 2);
  const group = Math.min(1024, whole);
  return zlibParts([
    [Buffer.from([0x78, 0xda]), 1],
    [Buffer.concat(Array(group).fill(blocks)), Math.floor(whole / group)],
    [Buffer.concat(Array(whole % group).fill(blocks)), 1],
    [innerEnd, 1],
  ]);
};

// A PDF of the objects, each `[dictionary]` or `[dictionary, stream]`, whose
// dictionary's LEN is the stream's length.
const pdf = (objects) => {
  const parts = [Buffer.from("%PDF-1.5\n")];
  let length = parts[0].length;
  const offsets = [];
  const push = (bytes) => {
    parts.push(bytes);
    length += bytes.length;
  };
  objects.forEach(([text, stream], index) => {
    offsets.push(length);
    push(Buffer.from(`${index + 1} 0 obj\n`));
    if (stream === undefined) push(Buffer.from(text));
    else {
      push(Buffer.from(`${text.replace("LEN", String(stream.length))}\nstream\n`));
      push(stream);
      push(Buffer.from("\nendstream"));
    }
    push(Buffer.from("\nendobj\n"));
  });
  const xref = length;
  push(Buffer.from(`xref\n0 ${objects.length + 1}\n0000000000 65535 f \n`));
  for (const offset of offsets) push(Buffer.from(`${String(offset).padStart(10, "0")} 00000 n \n`));
  push(Buffer.from(`trailer << /Size ${objects.length + 1} /Root 1 0 R >>\nstartxref\n${xref}\n%%EOF\n`));
  return Buffer.concat(parts);
};
// An A4 page of `content` with `resources`, then the objects of `extra`.
const page = (content, resources = "<< >>", extra = []) =>
  pdf([
    ["<< /Type /Catalog /Pages 2 0 R >>"],
    ["<< /Type /Pages /Kids [3 0 R] /Count 1 >>"],
    [`<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595.28 841.89] /Contents 4 0 R /Resources ${resources} >>`],
    content,
    ...extra,
  ]);
// An A4 page that draws `image` over the page.
const imagePage = (image) =>
  page(["<< /Length LEN >>", Buffer.from("q 595 0 0 842 0 0 cm /Im1 Do Q")], "<< /XObject << /Im1 5 0 R >> >>", [image]);
const greyImage = (width, height, filter) =>
  `<< /Type /XObject /Subtype /Image /Width ${width} /Height ${height} /ColorSpace /DeviceGray /BitsPerComponent 8 /Length LEN${filter} >>`;
const mask = (filter) => `<< /Type /XObject /Subtype /Image /Width 10 /Height 10 /ImageMask true /Length LEN${filter} >>`;
// The review's JPEG of 16 by 16 grey pixels, its frame's size patched.
const jpeg = (width, height) => {
  const bytes = Buffer.from(
    "ffd8ffe000104a46494600010100000100010000ffdb004300060405060504060605060707060" +
      "80a100a0a09090a140e0f0c1017141818171416161a1d251f1a1b231c1616202c20232627292a2919" +
      "1f2d302d283025282928ffc0000b080010001001011100ffc40015000101000000000000000000000000" +
      "000000000001ffc4001410010000000000000000000000000000000000ffda0008010100003f00803fffd9",
    "hex",
  );
  bytes.writeUInt16BE(height, 94);
  bytes.writeUInt16BE(width, 96);
  return bytes;
};
// A JPEG 2000 codestream of one grey component, `side` pixels a side, with
// no coded data: SIZ, COD (no decomposition), QCD, one empty tile part.
const jpx = (side) => {
  const code = [0xff, 0x4f, 0xff, 0x51, 0x00, 41, 0x00, 0x00];
  for (const value of [side, side, 0, 0, side, side, 0, 0]) {
    code.push((value >>> 24) & 0xff, (value >>> 16) & 0xff, (value >>> 8) & 0xff, value & 0xff);
  }
  code.push(0x00, 0x01, 0x07, 0x01, 0x01);
  code.push(0xff, 0x52, 0x00, 12, 0, 0, 0, 1, 0, 0, 4, 4, 0, 1);
  code.push(0xff, 0x5c, 0x00, 4, 0x40, 0x48);
  code.push(0xff, 0x90, 0x00, 10, 0, 0, 0, 0, 0, 14, 0, 1);
  code.push(0xff, 0x93, 0xff, 0xd9);
  return Buffer.from(code);
};
// An embedded JBIG2 stream: a page of 10 by 10, then an immediate generic
// region of 65,535 by 65,535 pixels, arithmetic coded with template 0.
const jbig2Region = () => {
  const u32 = (value) => [(value >>> 24) & 0xff, (value >>> 16) & 0xff, (value >>> 8) & 0xff, value & 0xff];
  return Buffer.from([
    ...[0, 0, 0, 0, 48, 0, 1, 0, 0, 0, 19, ...u32(10), ...u32(10), ...Array(8).fill(0), 0, 0, 0],
    ...[0, 0, 0, 1, 38, 0, 1, 0, 0, 0, 30, ...u32(65535), ...u32(65535), ...Array(9).fill(0)],
    ...[0, 3, 0xff, 0xfd, 0xff, 2, 0xfe, 0xfe, 0xfe, 0, 0, 0, 0],
  ]);
};
// A baseline JPEG of `width` by `height` grey pixels of 128: each block's DC
// difference is 0 and its AC coefficients end at once, and each Huffman
// table holds that one symbol as the one-bit code 0, so its scan is all zero
// bits, two a block.
const uniformJpeg = (width, height) => {
  const bits = Math.ceil(width / 8) * Math.ceil(height / 8) * 2;
  const scan = Buffer.alloc(Math.ceil(bits / 8));
  const pad = scan.length * 8 - bits;
  if (pad) scan[scan.length - 1] = (1 << pad) - 1;
  const table = (classAndId) => [0xff, 0xc4, 0, 20, classAndId, 1, ...Array(15).fill(0), 0];
  return Buffer.from([
    ...[0xff, 0xd8],
    ...[0xff, 0xdb, 0, 67, 0, ...Array(64).fill(1)],
    ...[0xff, 0xc0, 0, 11, 8, height >> 8, height & 0xff, width >> 8, width & 0xff, 1, 1, 0x11, 0],
    ...table(0x00),
    ...table(0x10),
    ...[0xff, 0xda, 0, 8, 1, 1, 0x00, 0, 63, 0],
    ...scan,
    ...[0xff, 0xd9],
  ]);
};
// An A4 page drawing a grey JPEG of `width` by `height` pixels with a soft
// mask of the same size, as a scanner or ImageMagick writes an image with an
// alpha channel; the JPEG is deflated too, so that the PDF stays small.
const softMaskedJpegPage = (width, height) =>
  page(["<< /Length LEN >>", Buffer.from("q 595 0 0 842 0 0 cm /Im1 Do Q")], "<< /XObject << /Im1 5 0 R >> >>", [
    [
      greyImage(width, height, " /Filter [/FlateDecode /DCTDecode] /SMask 6 0 R"),
      zlib.deflateSync(uniformJpeg(width, height), { level: 9 }),
    ],
    [greyImage(width, height, " /Filter /FlateDecode"), zlib.deflateSync(Buffer.alloc(width * height, 0xc0), { level: 9 })],
  ]);

const bombs = {
  // A content stream that inflates twice to 3 GiB of spaces.
  "content-3gib.pdf": page(["<< /Length LEN /Filter [/FlateDecode /FlateDecode] >>", zlibTwice(0x20, 3 * GIB)]),
  // A grey image of 100,000 pixels a side, its data inflating twice to 3 GiB.
  "image-100000-3gib.pdf": imagePage([greyImage(100000, 100000, " /Filter [/FlateDecode /FlateDecode]"), zlibTwice(0, 3 * GIB)]),
  // The same image with a mebibyte of data, far short of its pixels.
  "image-100000-short.pdf": imagePage([
    greyImage(100000, 100000, " /Filter /FlateDecode"),
    zlib.deflateSync(Buffer.alloc(MIB, 0x80), { level: 9 }),
  ]),
  // A JPEG whose frame declares 65,535 by 65,535 grey pixels.
  "jpeg-65535.pdf": imagePage([greyImage(65535, 65535, " /Filter /DCTDecode"), jpeg(65535, 65535)]),
  // A JPEG 2000 image whose codestream declares 65,535 pixels a side.
  "jpx-65535.pdf": imagePage([greyImage(10, 10, " /Filter /JPXDecode"), jpx(65535)]),
  // A JBIG2 image mask whose generic region declares 65,535 by 65,535.
  "jbig2-region-65535.pdf": imagePage([mask(" /Filter /JBIG2Decode"), jbig2Region()]),
  // A CCITT image mask whose parameters declare 100,000 by 100,000.
  "ccitt-100000.pdf": imagePage([
    mask(" /Filter /CCITTFaxDecode /DecodeParms << /K -1 /Columns 100000 /Rows 100000 >>"),
    Buffer.alloc(16),
  ]),
  // A uniform grey JPEG of 5,400 by 7,600 pixels, an A4 page at 650 dpi,
  // with a soft mask of its size: hayro takes it to RGBA at that size before
  // it scales it, and its image scaler panics on the allocation that fails,
  // which the module's allocator notes (wasm/alloc_watch.rs), so the module
  // answers it as memory without trapping.
  "jpeg-smask-5400x7600.pdf": softMaskedJpegPage(5400, 7600),
  // A content stream whose PNG predictor's rows are two billion bytes long.
  "predictor-2e9.pdf": page([
    "<< /Length LEN /Filter /FlateDecode /DecodeParms << /Predictor 12 /Columns 2000000000 >> >>",
    zlib.deflateSync(Buffer.alloc(16)),
  ]),
};

for (const [name, bytes] of Object.entries(bombs)) {
  if (bytes.length > 64 * 1024) throw new Error(`${name}: ${bytes.length} bytes`);
  fs.writeFileSync(path.join(__dirname, name), bytes);
  console.log(`${name}: ${bytes.length} bytes`);
}
