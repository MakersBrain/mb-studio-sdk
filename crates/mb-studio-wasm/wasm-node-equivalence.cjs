// SPDX-License-Identifier: AGPL-3.0-or-later
// The Studio module's Node equivalence tests (story E2-12): the Studio half of
// the printer module's wasm-node-equivalence.cjs, on the shared fixtures.
//
// usage: node wasm-node-equivalence.cjs <studio node bindings> [<printer node bindings>]
//
// With the printer module's bindings as well, it prints every document record
// of fixtures/thermal-plan/records.json across the split, as the editor does
// from story E2-18: renderMonoPage here, then plan in the printer module.
//
// The PDF module's bindings (story E2-38), mb_studio_pdf.cjs, are read beside
// the Studio module's, and its imports are checked against
// fixtures/pdf-import/records.json, which the Studio module recorded before
// E2-38. UPDATE_PDF_IMPORT=1 records the rasters again from the PDF module
// instead, which gives up that origin (fixtures/pdf-import/README.md). The
// PNGs of its v6 imports (story E3-05) decode to the recorded pixels too.
const zlib = require("node:zlib");
const fs = require("node:fs");
const path = require("node:path");
const crypto = require("node:crypto");
const wasm = require(path.resolve(process.argv[2]));
const pdf = require(path.join(path.dirname(path.resolve(process.argv[2])), "mb_studio_pdf.cjs"));
const printer = process.argv[3] ? require(path.resolve(process.argv[3])) : undefined;
const root = path.join(__dirname, "../..");
const readJson = file => JSON.parse(fs.readFileSync(path.join(root, file), "utf8"));
const sha256 = bytes => crypto.createHash("sha256").update(bytes).digest("hex");

// The module exports the 31 Studio functions, putResource (story E2-35),
// validate (story E2-40), retainResources (story E2-47), the seven v6
// functions of story E3-04, projectForPrint (story E3-06), the three of
// story E3-05 and measureText (story E4-14) among them, and
// nothing of the printer side or the PDF import, and the PDF module the PDF
// import alone (story E2-38), with its v6 forms of story E3-05.
const studioExports = [
  "buildInfo", "buildSheetPdf", "evaluate", "evaluateTemplate", "evaluateTemplateContext", "exportDocument",
  "fields", "materialize", "materializeRecord", "materializeZoneBatch", "materializeZoneBatchV6", "measure",
  "measureDocument", "measureText", "planSheet", "planSheetV6", "planZoneBatch", "planZoneBatchV6", "projectForPrint",
  "putResource", "renderBatchPdf", "renderMonoPage", "renderMonoPageV6", "renderPacked", "renderPage", "renderPdf",
  "renderPng", "resolveRecord", "retainResources", "validate", "validateDocument",
];
const exported = Object.keys(wasm).filter(name => typeof wasm[name] === "function").sort();
if (JSON.stringify(exported) !== JSON.stringify(studioExports)) throw new Error(`Studio exports diverged: ${exported.join(", ")}`);
const pdfExported = Object.keys(pdf).filter(name => typeof pdf[name] === "function").sort();
if (JSON.stringify(pdfExported) !== JSON.stringify(["extractLaPostePdf", "importLaPoste", "importPdf", "normalizePdf"])) throw new Error(`PDF module exports diverged: ${pdfExported.join(", ")}`);
const info = JSON.parse(wasm.buildInfo());
if (info.name !== "mb-studio-wasm" || typeof info.version !== "string" || typeof info.commit !== "string" || typeof info.dirty !== "boolean" || "protocolSourceCommit" in info) throw new Error(`buildInfo diverged: ${JSON.stringify(info)}`);

const fixture = readJson("fixtures/wasm/equivalence.json");
const documentJson = JSON.stringify(fixture.document);
if (wasm.validateDocument(documentJson) !== "[]") throw new Error("WASM validation diverged");
for (const name of fs.readdirSync(path.join(root, "fixtures/v4/invalid-semantic"))) {
  const invalid = fs.readFileSync(path.join(root, "fixtures/v4/invalid-semantic", name), "utf8");
  if (wasm.validateDocument(invalid) === "[]") throw new Error(`WASM accepted semantic fixture ${name}`);
}
const invalidName = structuredClone(fixture.document); invalidName.name = "";
if (wasm.validateDocument(JSON.stringify(invalidName)) === "[]") throw new Error("WASM accepted empty document name");
const packed = Buffer.from(wasm.renderPacked(documentJson)).toString("hex");
if (packed !== fixture.expectedPackedHex) throw new Error(`WASM raster diverged: ${packed}`);
const renderGoldens = readJson("fixtures/wasm/render-goldens.json");
for (const test of renderGoldens.cases) {
  const bytes = Buffer.from(wasm.renderPacked(JSON.stringify(test.document)));
  if (bytes.length !== test.expectedPackedLength || sha256(bytes) !== test.expectedPackedSha256) throw new Error(`WASM broad render golden diverged: ${test.name}`);
}
if (wasm.evaluateTemplate("{{name|trim|upper}}", '{"name":" mb "}') !== "MB") throw new Error("WASM template diverged");
// The corpus keeps the text a failing template gave before story E2-36; the
// error cases name the code each text now stands for, by the text before its
// first colon.
const engineErrors = readJson("fixtures/engine-errors.json");
const codeOfText = new Map(engineErrors.cases.map(test => [test.text.split(":")[0], test.error.code]));
for (const test of readJson("fixtures/template/corpus.json").cases) {
  try {
    const actual = wasm.evaluateTemplateContext(test.template, JSON.stringify(test.fields), test.locale, test.date);
    if (test.error || actual !== test.output) throw new Error(`${test.name}: ${actual}`);
  } catch (error) {
    if (!test.error || error?.code === undefined || error.code !== codeOfText.get(test.error.split(":")[0])) throw error;
  }
}
// evaluate (story E2-39) gives every case what evaluateTemplateContext gives,
// from one JSON context: the corpus output, or the wire error of the code the
// corpus's text stands for.
const outcome = run => {
  try { return {value: run()}; } catch (error) { return {error}; }
};
for (const test of readJson("fixtures/template/corpus.json").cases) {
  const context = JSON.stringify({record: test.fields, locale: test.locale, currentDate: test.date});
  const actual = outcome(() => wasm.evaluate(test.template, context));
  const before = outcome(() => wasm.evaluateTemplateContext(test.template, JSON.stringify(test.fields), test.locale, test.date));
  const expected = test.error ? actual.error?.code === codeOfText.get(test.error.split(":")[0]) : actual.value === test.output;
  if (!expected || JSON.stringify(actual) !== JSON.stringify(before)) throw new Error(`WASM evaluate diverged: ${test.name}: ${JSON.stringify(actual)}`);
}
if (wasm.evaluate("{{n|number:1}} {{@date}}", '{"record":{"n":"1.25"}}') !== "1.3 1970-01-01") throw new Error("WASM evaluate defaults diverged");
const materializeFixture = readJson("crates/mb-studio-render/fixtures/materialize/parity.json");
const materializeDocument = JSON.stringify(materializeFixture.document);
const materialized = JSON.parse(wasm.materializeRecord(
  materializeDocument,
  JSON.stringify(materializeFixture.records[0]),
  JSON.stringify(materializeFixture.options),
));
const materializedValues = materialized.elements.filter(item => ["text", "barcode", "qr-code"].includes(item.type)).map(item => item.text ?? item.data);
if (JSON.stringify(materializedValues) !== JSON.stringify(materializeFixture.expected.recordValues)) throw new Error("WASM document materialization diverged");
const zonePlan = JSON.parse(wasm.planZoneBatch(materializeDocument, JSON.stringify({recordCount: materializeFixture.records.length, zoneIds: materializeFixture.zoneIds})));
if (JSON.stringify(zonePlan) !== JSON.stringify(materializeFixture.expected.plan)) throw new Error("WASM zone batch plan diverged");
const zonePages = JSON.parse(wasm.materializeZoneBatch(materializeDocument, JSON.stringify(materializeFixture.records), JSON.stringify({...materializeFixture.options, zoneIds: materializeFixture.zoneIds})));
if (JSON.stringify(zonePages.map(page => page.name)) !== JSON.stringify(materializeFixture.expected.pageNames)) throw new Error("WASM zone batch materialization diverged");
let materializeError;
try { wasm.planZoneBatch(materializeDocument, JSON.stringify({recordCount: 1, zoneIds: ["missing"]})); } catch (error) { materializeError = error; }
if (JSON.stringify(materializeError) !== JSON.stringify({version: 1, code: "batch.unknown_zone", message: "A selected batch zone no longer exists.", details: {item: 0}})) throw new Error("WASM materialization error is not structured");
if (!Buffer.from(wasm.renderPng(documentJson)).subarray(0, 8).equals(Buffer.from("89504e470d0a1a0a", "hex"))) throw new Error("WASM PNG diverged");
if (!Buffer.from(wasm.renderPdf(documentJson)).subarray(0, 8).equals(Buffer.from("%PDF-1.4"))) throw new Error("WASM PDF diverged");
const measurement = JSON.parse(wasm.measureDocument(documentJson));
if (measurement.layoutVersion !== "mb-printer-layout-v1" || !Array.isArray(measurement.elements)) throw new Error("WASM measurement diverged");
const batchPdf = wasm.renderBatchPdf(JSON.stringify([fixture.document, fixture.document]));
const normalizedBatch = pdf.normalizePdf(batchPdf, 254, false);
if (normalizedBatch.length !== 2 || normalizedBatch[0].rasterWidth !== 80 || normalizedBatch[0].sourcePage !== 1 || normalizedBatch[1].sourcePage !== 2) throw new Error("WASM multipage PDF normalization/provenance diverged");
if (!(normalizedBatch[0].pixels instanceof Uint8Array) || normalizedBatch[0].pixels.length !== normalizedBatch[0].rasterWidth * normalizedBatch[0].rasterHeight) throw new Error("WASM PDF pixels are not one byte a pixel");
if (pdf.normalizePdf(batchPdf, 254, true).length !== 1) throw new Error("WASM first-page PDF normalization diverged");
let malformedError;
try { pdf.normalizePdf(Uint8Array.from([1, 2, 3]), 72, true); } catch (error) { malformedError = error; }
if (JSON.stringify(malformedError) !== JSON.stringify({version: 1, code: "pdf.invalid", message: engineErrors.codes.find(({code}) => code === "pdf.invalid").message})) throw new Error(`WASM malformed PDF error diverged: ${JSON.stringify(malformedError)}`);
const sheetLayout = JSON.stringify({kind:"explicit",id:"node-sheet",paperWidthUm:20000,paperHeightUm:10000,slots:[{xUm:1000,yUm:1000,widthUm:8000,heightUm:1000}]});
const sheetOptions = JSON.stringify({firstSlot:0,dpi:254});
const sheetPlan = JSON.parse(wasm.planSheet(JSON.stringify({itemCount:1,labelWidthUm:8000,labelHeightUm:1000}),sheetLayout,sheetOptions));
if (sheetPlan.pageCount !== 1 || sheetPlan.layout.slots[0].xUm !== 1000) throw new Error("WASM sheet plan diverged");
if (!Buffer.from(wasm.buildSheetPdf(JSON.stringify([fixture.document]),sheetLayout,sheetOptions)).subarray(0,8).equals(Buffer.from("%PDF-1.4"))) throw new Error("WASM sheet PDF diverged");
let sheetError;
try { wasm.planSheet(JSON.stringify({itemCount:1,labelWidthUm:8000,labelHeightUm:1000}),sheetLayout,JSON.stringify({firstSlot:0,dpi:0})); } catch (error) { sheetError = error; }
if (JSON.stringify(sheetError) !== JSON.stringify({version: 1, code: "sheet.invalid_dpi", message: "The sheet resolution must be positive."})) throw new Error("WASM sheet error is not structured");
const a4 = structuredClone(fixture.document);
a4.media = {width:210000,height:297000,unit:"micrometre",dpi:36,orientation:"portrait",printableBounds:{x:0,y:0,width:210000,height:297000},shape:"rectangle"};
a4.elements[0].transform = {x:0,y:0,width:210000,height:297000};
const stamps = pdf.extractLaPostePdf("L24A", wasm.renderPdf(JSON.stringify(a4)), 36);
if (stamps.length !== 24 || stamps[0].sourcePage !== 1 || stamps[0].slot !== 1 || stamps[23].slot !== 24) throw new Error("WASM La Poste PDF extraction diverged");

// The PDF module's imports, raster by raster, against the records made from
// the Studio module's JSON results before story E2-38.
const pdfRecordsFile = path.join(root, "fixtures/pdf-import/records.json");
const pdfRecords = JSON.parse(fs.readFileSync(pdfRecordsFile, "utf8"));
const updatePdfRecords = process.env.UPDATE_PDF_IMPORT === "1";
let pdfRasters = 0;
for (const test of pdfRecords.cases) {
  const bytes = fs.readFileSync(path.join(root, "fixtures/pdf-import", test.pdf));
  if (sha256(bytes) !== test.pdfSha256) throw new Error(`PDF import record ${test.name}: ${test.pdf} changed`);
  const result = test.call === "normalizePdf"
    ? pdf.normalizePdf(bytes, test.dpi, test.firstPageOnly)
    : pdf.extractLaPostePdf(test.code, bytes, test.dpi);
  const rasters = result.map(({pixels, ...fields}) => {
    if (!(pixels instanceof Uint8Array) || pixels.length !== fields.rasterWidth * fields.rasterHeight) throw new Error(`PDF import record ${test.name}: pixels are not one byte a pixel`);
    return {...Object.fromEntries(Object.keys(fields).sort().map(key => [key, fields[key]])), pixelsSha256: sha256(pixels)};
  });
  pdfRasters += rasters.length;
  if (updatePdfRecords) test.rasters = rasters;
  else if (JSON.stringify(rasters) !== JSON.stringify(test.rasters)) throw new Error(`PDF import diverged from its record: ${test.name}`);
}
if (updatePdfRecords) fs.writeFileSync(pdfRecordsFile, JSON.stringify(pdfRecords, null, 2) + "\n");
if (pdfRasters < 30) throw new Error(`only ${pdfRasters} PDF import rasters`);
console.log(`PDF module imports ${updatePdfRecords ? "recorded" : "match their records"}: ${pdfRecords.cases.length} cases, ${pdfRasters} rasters`);

// The v6 imports (story E3-05): every record, imported with importPdf or
// importLaPoste, gives the record's pages, slots and sizes, and PNGs that
// decode to the recorded grey pixels, the pixels today's editor encodes on
// an OffscreenCanvas, whose bytes differ between browsers: the pixels are
// compared, not the bytes. Each resource is its PNG's SHA-256 and length.
const greyPng = (png, dpi, name) => {
  if (!(png instanceof Uint8Array) || !Buffer.from(png.subarray(0, 8)).equals(Buffer.from("89504e470d0a1a0a", "hex"))) throw new Error(`${name}: not a PNG`);
  const view = Buffer.from(png.buffer, png.byteOffset, png.byteLength);
  let header, density;
  const data = [];
  for (let at = 8; at < view.length;) {
    const length = view.readUInt32BE(at), type = view.toString("latin1", at + 4, at + 8), body = view.subarray(at + 8, at + 8 + length);
    if (type === "IHDR") header = body;
    if (type === "pHYs") density = body;
    if (type === "IDAT") data.push(body);
    at += 12 + length;
  }
  const width = header.readUInt32BE(0), height = header.readUInt32BE(4);
  if (header[8] !== 8 || header[9] !== 0 || header[12] !== 0) throw new Error(`${name}: not eight-bit grey without interlace`);
  const ppm = Math.floor((dpi * 10000 + 127) / 254);
  if (density.readUInt32BE(0) !== ppm || density.readUInt32BE(4) !== ppm || density[8] !== 1) throw new Error(`${name}: not ${dpi} dpi`);
  const rows = zlib.inflateSync(Buffer.concat(data));
  const pixels = new Uint8Array(width * height);
  for (let y = 0; y < height; y++) {
    const filter = rows[y * (width + 1)];
    for (let x = 0; x < width; x++) {
      const raw = rows[y * (width + 1) + 1 + x];
      const left = x > 0 ? pixels[y * width + x - 1] : 0, up = y > 0 ? pixels[(y - 1) * width + x] : 0;
      const corner = x > 0 && y > 0 ? pixels[(y - 1) * width + x - 1] : 0;
      const p = left + up - corner, pa = Math.abs(p - left), pb = Math.abs(p - up), pc = Math.abs(p - corner);
      const predictor = [0, left, up, (left + up) >> 1, pa <= pb && pa <= pc ? left : pb <= pc ? up : corner][filter];
      if (predictor === undefined) throw new Error(`${name}: filter ${filter}`);
      pixels[y * width + x] = (raw + predictor) & 255;
    }
  }
  return {width, height, pixels};
};
const checkResource = (image, name) => {
  if (!(image.bytes instanceof Uint8Array)) throw new Error(`${name}: the bytes are not a Uint8Array`);
  const expected = {sha256: sha256(image.bytes), mediaType: "image/png", byteLength: image.bytes.length};
  if (JSON.stringify(Object.keys(image).sort()) !== JSON.stringify(["bytes", "resource"]) || JSON.stringify(Object.fromEntries(Object.keys(expected).map(key => [key, image.resource[key]]))) !== JSON.stringify(expected) || Object.keys(image.resource).length !== 3) throw new Error(`${name}: resource ${JSON.stringify(image.resource)}`);
};
let importedImages = 0;
for (const test of pdfRecords.cases) {
  const bytes = fs.readFileSync(path.join(root, "fixtures/pdf-import", test.pdf));
  const got = [];
  if (test.call === "normalizePdf") {
    const content = pdf.importPdf(bytes, JSON.stringify(test.firstPageOnly ? {dpi: test.dpi, pages: [1]} : {dpi: test.dpi}));
    for (const page of content.pages) {
      const [element] = page.elements;
      if (page.elements.length !== 1 || element.type !== "image" || element.id !== `pdf-page-${page.sourcePage}` || element.fit !== "stretch" || JSON.stringify(element.transform) !== JSON.stringify({height: page.size.height, rotation: 0, width: page.size.width, x: 0, y: 0})) throw new Error(`importPdf ${test.name}: page ${JSON.stringify(page)}`);
      const image = content.resources.find(({resource}) => resource.sha256 === element.resource);
      checkResource(image, `importPdf ${test.name}`);
      got.push({page: page.sourcePage, size: page.size, image});
    }
  } else {
    for (const stamp of pdf.importLaPoste(bytes, JSON.stringify({format: test.code, dpi: test.dpi}))) {
      checkResource(stamp.image, `importLaPoste ${test.name}`);
      got.push({page: stamp.sourcePage, slot: stamp.slot, size: stamp.size, image: stamp.image});
    }
  }
  if (got.length !== test.rasters.length) throw new Error(`v6 import ${test.name}: ${got.length} images for ${test.rasters.length} rasters`);
  got.forEach((item, index) => {
    const raster = test.rasters[index];
    const decoded = greyPng(item.image.bytes, test.dpi, `v6 import ${test.name} image ${index}`);
    if (item.page !== raster.sourcePage || item.slot !== raster.slot || item.size.width !== raster.widthUm || item.size.height !== raster.heightUm || decoded.width !== raster.rasterWidth || decoded.height !== raster.rasterHeight) throw new Error(`v6 import ${test.name} image ${index}: other fields than the record's`);
    if (sha256(decoded.pixels) !== raster.pixelsSha256) throw new Error(`v6 import ${test.name} image ${index}: other pixels than the record's`);
    importedImages++;
  });
}
if (importedImages !== pdfRasters) throw new Error(`only ${importedImages} v6 import images`);
console.log(`PDF module v6 imports decode to the records' pixels: ${importedImages} images`);

// renderMonoPage: the page each document of the E2-02 records prints from is
// its render packed, as renderPacked gives it, with its dpi and media, and a
// document that does not render fails with renderPacked's error.
const planRecords = readJson("fixtures/thermal-plan/records.json").records;
const planDocument = id => {
  const [set, name] = id.split("/");
  if (set === "golden") return JSON.stringify(renderGoldens.cases.find(test => test.name === name).document);
  const file = {
    v5: `tools/convert-v5/fixtures/v5/${name}.thermal-input.json`,
    "thermal-plan": `fixtures/thermal-plan/${name}.json`,
    derived: `fixtures/thermal-plan/derived/${name}.json`,
  }[set];
  if (!file) throw new Error(`unknown plan record document ${id}`);
  return fs.readFileSync(path.join(root, file), "utf8");
};
if (planRecords.length < 250) throw new Error(`only ${planRecords.length} plan records`);
const pages = new Map();
for (const id of new Set(planRecords.flatMap(record => record.documents))) {
  const text = planDocument(id);
  const media = JSON.parse(text).media;
  let page, error, packedBytes, packedError;
  try { page = wasm.renderMonoPage(text); } catch (caught) { error = JSON.stringify(caught); }
  try { packedBytes = wasm.renderPacked(text); } catch (caught) { packedError = JSON.stringify(caught); }
  if (error !== undefined) {
    if (error !== packedError) throw new Error(`renderMonoPage error diverged: ${id}: ${error} != ${packedError}`);
    pages.set(id, {error});
    continue;
  }
  if (page.kind !== "mono" || !(page.pixels instanceof Uint8Array) || page.pixels.length !== Math.ceil(page.width / 8) * page.height) throw new Error(`renderMonoPage page shape: ${id}`);
  if (!Buffer.from(page.pixels).equals(Buffer.from(packedBytes))) throw new Error(`renderMonoPage pixels diverged from renderPacked: ${id}`);
  if (page.dpi !== media.dpi || JSON.stringify(page.media) !== JSON.stringify({widthUm: media.width, heightUm: media.height, continuous: media.continuous === true})) throw new Error(`renderMonoPage media diverged: ${id}`);
  pages.set(id, {page});
}
try {
  wasm.renderMonoPage(" ".repeat(16 * 1024 * 1024 + 1));
  throw new Error("renderMonoPage accepted an oversized document");
} catch (error) {
  if (error?.code !== "request.too_large") throw error;
}

// The error cases (story E2-36): each export rejects with the plain wire
// error the case records, of a code with its message, and no error holds the
// marker the requests carry. A case with a feature needs a test build with it
// (resource.store_full, story E2-47, a store of 1 KiB): this shipped build
// skips it, and its code counts as the case records it.
const isPlainObject = value => typeof value === "object" && value !== null && [Object.prototype, null].includes(Object.getPrototypeOf(value));
const MARKER = "e2-36-marker";
const messages = new Map(engineErrors.codes.map(({code, message}) => [code, message]));
// A v6 fixture as a package's document.json holds it: without the dataBase64
// of its resources.
const packaged = file => {
  const document = readJson(file);
  for (const resource of document.resources ?? []) delete resource.dataBase64;
  return document;
};
const readForms = value => {
  if (Array.isArray(value)) return value.map(readForms);
  if (!isPlainObject(value)) return value;
  if ("$string" in value) return value.$string.repeat(value.$times);
  if ("$repeat" in value) return Array.from({length: value.$times}, () => readForms(value.$repeat));
  if ("$json" in value) return JSON.stringify(readForms(value.$json));
  if ("$bytes" in value) return Uint8Array.from(Buffer.from(value.$bytes, "hex"));
  if ("$zeros" in value) return new Uint8Array(value.$zeros);
  if ("$utf8" in value) return new TextEncoder().encode(readForms(value.$utf8));
  if ("$pdf" in value) return wasm.renderPdf(JSON.stringify(readForms(value.$pdf)));
  if ("$file" in value) return new Uint8Array(fs.readFileSync(path.join(root, value.$file)));
  if ("$packaged" in value) return new TextEncoder().encode(JSON.stringify(packaged(value.$packaged)));
  return Object.fromEntries(Object.entries(value).map(([key, item]) => [key, readForms(item)]));
};
// The PDF import's cases run in the PDF module (story E2-38), every other
// case in the Studio module; a $pdf form is still the Studio module's PDF.
const PDF_EXPORTS = ["normalizePdf", "extractLaPostePdf", "importPdf", "importLaPoste"];
const errorCodes = new Set();
for (const test of engineErrors.cases) {
  if (test.feature !== undefined) {
    errorCodes.add(test.error.code);
    continue;
  }
  const module = PDF_EXPORTS.includes(test.export) ? pdf : wasm;
  if (typeof module[test.export] !== "function") throw new Error(`error case ${test.name}: no export ${test.export}`);
  // The resources a case puts first (story E4-14).
  for (const put of test.puts ?? []) wasm.putResource(...readForms(put));
  let caught;
  try { module[test.export](...readForms(test.args)); } catch (error) { caught = error; }
  if (caught === undefined) throw new Error(`error case ${test.name}: the request succeeded`);
  if (!isPlainObject(caught) || Object.keys(caught).some(key => !["version", "code", "message", "details"].includes(key))) throw new Error(`error case ${test.name}: not a plain wire error`);
  if (caught.version !== 1 || messages.get(caught.code) !== caught.message) throw new Error(`error case ${test.name}: ${JSON.stringify(caught)}`);
  if (JSON.stringify(caught) !== JSON.stringify(test.error)) throw new Error(`error case ${test.name}: ${JSON.stringify(caught)} != ${JSON.stringify(test.error)}`);
  if (JSON.stringify(caught).includes(MARKER)) throw new Error(`error case ${test.name}: the error holds request data`);
  errorCodes.add(caught.code);
}
if (errorCodes.size !== messages.size) throw new Error(`codes without an error case: ${[...messages.keys()].filter(code => !errorCodes.has(code)).join(", ")}`);
console.log(`Studio error cases: ${engineErrors.cases.length} cases, ${errorCodes.size} codes`);
// measureText (story E4-14): after the puts of fixtures/engine-text.json,
// each of its calls returns the result it records natively, its members in
// any order. It returns {metrics, clusters} (decision 23 of the E4 stories):
// metrics the JSON, whose table holds no clusters, and, only for a request
// with table: true, clusters, a Float64Array of six numbers a cluster that
// equal the cluster objects the fixture lists, the lengths after Math.fround.
// When a piece is in the bitmap face, it returns cells too (decision 19 of the
// E4 stories, after its review): a Uint8Array of eight bytes a cell, each
// piece's from its bitmap's first on, equal to the rows the fixture lists in
// the piece's bitmap.cells, which the JSON's pieces do not hold.
{
  const engineText = readJson("fixtures/engine-text.json");
  const canonical = value => Array.isArray(value)
    ? value.map(canonical)
    : isPlainObject(value) ? Object.fromEntries(Object.keys(value).sort().map(key => [key, canonical(value[key])])) : value;
  const CLUSTER_MEMBERS = ["start", "end", "line", "x", "advance", "flags"];
  let tables = 0;
  let bitmapPieces = 0;
  for (const put of engineText.puts) wasm.putResource(...readForms(put));
  for (const test of engineText.calls) {
    const measured = wasm.measureText(JSON.stringify(test.request));
    const members = isPlainObject(measured) ? Object.keys(measured).sort().join() : typeof measured;
    const result = JSON.parse(measured.metrics);
    const expected = structuredClone(test.result);
    const listedCells = [];
    for (const piece of expected.lines.flatMap(line => line.pieces)) {
      if (piece.bitmap === undefined) continue;
      bitmapPieces += 1;
      if (piece.bitmap.first * 8 !== listedCells.length || piece.bitmap.count !== piece.bitmap.cells.length) throw new Error(`measureText ${test.name}: the fixture's cells`);
      for (const rows of piece.bitmap.cells) listedCells.push(...rows);
      delete piece.bitmap.cells;
    }
    const inBitmapFace = listedCells.length > 0;
    const wanted = ["metrics", ...(test.request.table === true ? ["clusters"] : []), ...(inBitmapFace ? ["cells"] : [])].sort().join();
    if (members !== wanted) throw new Error(`measureText ${test.name}: returned ${members}`);
    if (inBitmapFace) {
      if (!(measured.cells instanceof Uint8Array) || measured.cells.length !== listedCells.length) throw new Error(`measureText ${test.name}: ${measured.cells?.length} bytes of cells for ${listedCells.length}`);
      listedCells.forEach((byte, index) => {
        if (measured.cells[index] !== byte) throw new Error(`measureText ${test.name}: cell byte ${index} ${measured.cells[index]} != ${byte}`);
      });
      if (result.lines.some(line => line.pieces.some(piece => piece.bitmap !== undefined && "cells" in piece.bitmap))) throw new Error(`measureText ${test.name}: the JSON holds the cells`);
    }
    if (test.request.table === true) {
      tables += 1;
      if (!(measured.clusters instanceof Float64Array)) throw new Error(`measureText ${test.name}: returned ${members}`);
      if ("clusters" in result.table) throw new Error(`measureText ${test.name}: the JSON holds the clusters`);
      const listed = expected.table.clusters;
      delete expected.table.clusters;
      if (listed.length === 0 || measured.clusters.length !== listed.length * CLUSTER_MEMBERS.length) throw new Error(`measureText ${test.name}: ${measured.clusters.length} numbers for ${listed.length} clusters`);
      listed.forEach((cluster, index) => CLUSTER_MEMBERS.forEach((member, offset) => {
        const want = member === "x" || member === "advance" ? Math.fround(cluster[member]) : cluster[member];
        const number = measured.clusters[index * CLUSTER_MEMBERS.length + offset];
        if (number !== want) throw new Error(`measureText ${test.name}: cluster ${index} ${member} ${number} != ${want}`);
      }));
    }
    if (JSON.stringify(canonical(result)) !== JSON.stringify(canonical(expected))) throw new Error(`measureText diverged: ${test.name}: ${JSON.stringify(result).slice(0, 400)}`);
  }
  if (tables !== 4) throw new Error(`measureText: ${tables} calls with the table`);
  if (bitmapPieces === 0) throw new Error("measureText: no piece in the bitmap face");
  console.log(`measureText: ${engineText.calls.length} calls, ${tables} with the table, ${bitmapPieces} pieces in the bitmap face`);
}
// Store-backed variants (story E2-35): each fixture document, read as version 5
// (only a version 5 document reads from the store), with every resource put
// once into the module's store and its dataBase64 emptied gives the result, or
// the error, of the document with its data, from every function that reads a
// document. A materialized document comes back with the stored data still
// empty.
const storeBacked = document => {
  const variant = structuredClone(document);
  const stored = new Set();
  for (const resource of variant.resources ?? []) {
    if (!resource.dataBase64) continue;
    const bytes = Buffer.from(resource.dataBase64, "base64");
    if (bytes.toString("base64") !== resource.dataBase64) continue;
    wasm.putResource(resource.sha256, resource.mediaType, bytes);
    resource.dataBase64 = "";
    stored.add(resource.sha256);
  }
  return {variant, stored};
};
const storeOutcome = call => {
  try {
    const value = call();
    if (value instanceof Uint8Array) return `bytes:${sha256(value)}`;
    if (value && value.pixels instanceof Uint8Array) return JSON.stringify({...value, pixels: sha256(value.pixels)});
    return `value:${value}`;
  } catch (error) {
    return `error:${typeof error === "string" ? error : JSON.stringify({code: error.code, message: error.message, details: error.details})}`;
  }
};
const withoutStored = (value, stored) => {
  if (Array.isArray(value)) return value.map(item => withoutStored(item, stored));
  if (!value || typeof value !== "object") return value;
  return Object.fromEntries(Object.entries(value).map(([key, item]) => [key, key === "resources" && Array.isArray(item)
    ? item.map(resource => stored.has(resource.sha256) ? {...resource, dataBase64: ""} : resource)
    : withoutStored(item, stored)]));
};
const storeFixtures = [
  ["equivalence", fixture.document],
  ["materialize/parity", materializeFixture.document],
  ...renderGoldens.cases.map(test => [`golden/${test.name}`, test.document]),
  ...[...new Set(planRecords.flatMap(record => record.documents))].filter(id => !id.startsWith("golden/")).map(id => [id, JSON.parse(planDocument(id))]),
];
let storedResources = 0;
for (const [name, source] of storeFixtures) {
  const document = {...source, version: 5};
  const {variant, stored} = storeBacked(document);
  storedResources += stored.size;
  const [inline, backed] = [JSON.stringify(document), JSON.stringify(variant)];
  const layout = JSON.stringify({kind: "explicit", id: "store", paperWidthUm: document.media.width + 2000, paperHeightUm: document.media.height + 2000, slots: [{xUm: 1000, yUm: 1000, widthUm: document.media.width, heightUm: document.media.height}]});
  const calls = {
    validateDocument: json => wasm.validateDocument(json),
    renderPacked: json => wasm.renderPacked(json),
    renderPng: json => wasm.renderPng(json),
    renderPdf: json => wasm.renderPdf(json),
    measureDocument: json => wasm.measureDocument(json),
    renderMonoPage: json => wasm.renderMonoPage(json),
    renderBatchPdf: json => wasm.renderBatchPdf(`[${json},${json}]`),
    buildSheetPdf: json => wasm.buildSheetPdf(`[${json}]`, layout, JSON.stringify({firstSlot: 0, dpi: 100})),
  };
  for (const [call, run] of Object.entries(calls)) {
    const [expected, actual] = [storeOutcome(() => run(inline)), storeOutcome(() => run(backed))];
    if (actual !== expected) throw new Error(`store-backed ${call} diverged: ${name}: ${actual.slice(0, 200)} != ${expected.slice(0, 200)}`);
  }
  const materialize = json => storeOutcome(() => JSON.stringify(withoutStored(JSON.parse(wasm.materializeRecord(json, "{}", JSON.stringify(materializeFixture.options))), stored)));
  if (materialize(backed) !== materialize(inline)) throw new Error(`store-backed materializeRecord diverged: ${name}`);
}
if (storedResources < 10) throw new Error(`only ${storedResources} resources stored`);
const missingDocument = {...structuredClone(fixture.document), version: 5};
missingDocument.resources = [{id: "art", mediaType: "image/png", sha256: "1".repeat(64), dataBase64: ""}];
for (const [call, run] of [["renderPng", json => wasm.renderPng(json)], ["validateDocument", json => wasm.validateDocument(json)], ["materializeRecord", json => wasm.materializeRecord(json, "{}", "{}")]]) {
  let missing;
  try { run(JSON.stringify(missingDocument)); } catch (error) { missing = error; }
  if (JSON.stringify(missing) !== JSON.stringify({version: 1, code: "resource.missing", message: messages.get("resource.missing"), details: {field: "/resources/0/dataBase64"}})) throw new Error(`${call} resource.missing diverged: ${JSON.stringify(missing)}`);
}
let mismatch;
try { wasm.putResource("1".repeat(64), "image/png", Uint8Array.from([1])); } catch (error) { mismatch = error; }
if (mismatch?.version !== 1 || mismatch.code !== "resource.hash_mismatch" || "details" in mismatch) throw new Error(`putResource mismatch diverged: ${JSON.stringify(mismatch)}`);
// retainResources (story E2-47): the store keeps only the hashes listed. A
// keep-list it refuses leaves the store as it was; a dropped resource is
// resource.missing until it is put again.
{
  const source = renderGoldens.cases.find(test => test.document.resources?.some(resource => resource.dataBase64)).document;
  const document = {...source, version: 5};
  const {variant, stored} = storeBacked(document);
  const [inline, backed] = [JSON.stringify(document), JSON.stringify(variant)];
  const expected = storeOutcome(() => wasm.renderPacked(inline));
  const kept = [...stored];
  if (!kept.length) throw new Error("retainResources: the fixture stores no resource");
  for (const keep of ['{"keep": []}', '["1"]', `[${JSON.stringify(kept[0])}, "${"A".repeat(64)}"]`]) {
    let refused;
    try { wasm.retainResources(keep); } catch (error) { refused = error; }
    if (JSON.stringify(refused) !== JSON.stringify({version: 1, code: "request.invalid_json", message: messages.get("request.invalid_json")})) throw new Error(`retainResources accepted ${keep}: ${JSON.stringify(refused)}`);
    if (storeOutcome(() => wasm.renderPacked(backed)) !== expected) throw new Error(`retainResources ${keep} changed the store`);
  }
  wasm.retainResources(JSON.stringify([...kept, "2".repeat(64)]));
  if (storeOutcome(() => wasm.renderPacked(backed)) !== expected) throw new Error("retainResources dropped a kept resource");
  wasm.retainResources("[]");
  let dropped;
  try { wasm.renderPacked(backed); } catch (error) { dropped = error; }
  if (dropped?.code !== "resource.missing") throw new Error(`retainResources kept a dropped resource: ${JSON.stringify(dropped)}`);
  storeBacked(document);
  if (storeOutcome(() => wasm.renderPacked(backed)) !== expected) throw new Error("a dropped resource put again diverged");
  console.log(`retainResources: ${kept.length} resources kept, dropped and put again`);
}
// A version 4 document never reads from the store: its empty resource fails
// validation, as before.
if (wasm.validateDocument(JSON.stringify({...missingDocument, version: 4})) !== '["resource hash mismatch: art"]') throw new Error("version 4 document read from the store");
console.log(`Store-backed fixtures: ${storeFixtures.length} documents, ${storedResources} resources stored`);

// validate (story E2-40): every v6 fixture gives the result its validation
// case records, a valid one with the document the Rust test checks, which
// validate accepts again unchanged; no error holds a marker.
for (const test of engineErrors.validationCases) {
  const args = readForms(test.args);
  const result = JSON.parse(wasm.validate(...args));
  const {document, ...recorded} = result;
  if (JSON.stringify(recorded) !== JSON.stringify(test.result)) throw new Error(`validation case ${test.name}: ${JSON.stringify(recorded)}`);
  if (result.valid && JSON.stringify(JSON.parse(wasm.validate(new TextEncoder().encode(JSON.stringify(document)), args[1]))) !== JSON.stringify(result)) throw new Error(`validation case ${test.name}: the document returned`);
  if (/e2-36-marker|7f3a/.test(JSON.stringify(recorded))) throw new Error(`validation case ${test.name}: an error holds user data`);
}
console.log(`Studio validation cases: ${engineErrors.validationCases.length} cases`);

// The v6 functions (story E3-04), against fixtures/engine-v6.json, which
// crates/mb-studio-wasm/tests/engine_v6.rs holds to the native code and to
// the thermal records: renderPage gives each converted golden the raster of
// its record, from its data and from the store; each call returns the text
// whose SHA-256 the fixture records natively.
const engineV6 = readJson("fixtures/engine-v6.json");
const rasterOf = (name, page) => {
  const {width, height, pixels} = page;
  if (page.kind !== "rgba" || !(pixels instanceof Uint8Array) || pixels.length !== width * height * 4) throw new Error(`renderPage page shape: ${name}`);
  const stride = Math.ceil(width / 8);
  const packedDots = new Uint8Array(stride * height);
  let black = 0;
  for (let index = 0; index < width * height; index += 1) {
    const [red, green, blue, alpha] = [pixels[index * 4], pixels[index * 4 + 1], pixels[index * 4 + 2], pixels[index * 4 + 3]];
    if (alpha !== 255 || red !== green || green !== blue || (red !== 0 && red !== 255)) throw new Error(`renderPage ${name}: pixel ${index} is neither black nor white`);
    if (red === 0) {
      packedDots[Math.floor(index / width) * stride + Math.floor((index % width) / 8)] |= 0x80 >> (index % width % 8);
      black += 1;
    }
  }
  // The keys in byte order, as the native test writes them.
  return {black, height, sha256: sha256(packedDots), width};
};
let v6Stored = 0;
for (const test of engineV6.pages) {
  const bytes = fs.readFileSync(path.join(root, test.document));
  const options = JSON.stringify(test.options);
  const page = wasm.renderPage(bytes, test.page, options);
  const raster = rasterOf(test.name, page);
  if (JSON.stringify(raster) !== JSON.stringify(Object.fromEntries(Object.keys(test.raster).sort().map(key => [key, test.raster[key]])))) throw new Error(`renderPage diverged from the thermal record: ${test.name}: ${JSON.stringify(raster)}`);
  const document = JSON.parse(bytes.toString("utf8"));
  if (page.dpi !== test.options.dpi || JSON.stringify(page.media) !== JSON.stringify({widthUm: document.pages[0].size.width, heightUm: document.pages[0].size.height, continuous: document.outputs[0].media?.continuous !== undefined})) throw new Error(`renderPage media diverged: ${test.name}`);
  for (const resource of document.resources ?? []) {
    if (resource.dataBase64 === undefined) continue;
    wasm.putResource(resource.sha256, resource.mediaType, Buffer.from(resource.dataBase64, "base64"));
    delete resource.dataBase64;
    v6Stored += 1;
  }
  const backed = wasm.renderPage(new TextEncoder().encode(JSON.stringify(document)), test.page, options);
  if (sha256(backed.pixels) !== sha256(page.pixels)) throw new Error(`store-backed renderPage diverged: ${test.name}`);
}
if (engineV6.pages.length !== 18 || v6Stored < 5) throw new Error(`only ${engineV6.pages.length} v6 pages, ${v6Stored} resources stored`);
const layoutVersion = `mb-printer-layout-v1+${info.name}-${info.version}-${info.commit}${info.dirty ? "-dirty" : ""}`;
const readV6Forms = value => {
  if (Array.isArray(value)) return value.map(readV6Forms);
  if (typeof value === "string") return value;
  if ("$file" in value) return new Uint8Array(fs.readFileSync(path.join(root, value.$file)));
  if ("$document" in value) return new TextEncoder().encode(JSON.stringify(engineV6.documents[value.$document]));
  if ("$json" in value) return JSON.stringify(value.$json);
  throw new Error(`unknown form ${JSON.stringify(value)}`);
};
for (const test of engineV6.calls) {
  let text = wasm[test.export](...readV6Forms(test.args));
  if (test.export === "renderPage") text = JSON.stringify(rasterOf(test.name, text));
  if (test.export === "measure") {
    if (JSON.parse(text).layoutVersion !== layoutVersion) throw new Error(`measure layout version: ${text}`);
    text = text.replace(`,"layoutVersion":${JSON.stringify(layoutVersion)}`, "");
  }
  if (sha256(text) !== test.sha256) throw new Error(`v6 call diverged: ${test.name}: ${text.slice(0, 400)}`);
}
// projectForPrint (story E3-06): a job with a 20 MB image whose bytes are in
// the store is refused with print.too_large under the services' default
// limits, its details naming the document limit, the document's size and the
// limit; within limits of 64 MiB its one document carries the image's bytes
// from the store as base64, and its JSON has the size the error named.
{
  const image = new Uint8Array(20 * 1000 * 1000 + 1);
  let state = 0x2545f491;
  for (let index = 0; index < image.length; index += 1) {
    state ^= state << 13;
    state ^= state >>> 17;
    state ^= state << 5;
    image[index] = state & 255;
  }
  const hash = sha256(image);
  wasm.putResource(hash, "image/jpeg", image);
  const document = new TextEncoder().encode(JSON.stringify({
    createdAt: "2026-12-28T10:00:00Z", fonts: [], format: "makersbrain.studio", id: "large-image",
    modifiedAt: "2026-12-28T10:00:00Z",
    outputs: [{colour: {space: "mono"}, dpi: 203, id: "thermal", kind: "thermal", name: "Thermal 40 x 30 mm"}],
    pages: [{
      elements: [{fit: "cover", id: "photo", resource: hash, type: "image", transform: {height: 26000, width: 36000, x: 2000, y: 2000}}],
      id: "page", size: {height: 30000, width: 40000},
    }],
    resources: [{byteLength: image.length, mediaType: "image/jpeg", sha256: hash}],
    stories: [], title: "A large image", version: 6,
  }));
  const refused = outcome(() => wasm.projectForPrint(document, "thermal", "{}")).error;
  const {item, limit, bytes, limitBytes, ...other} = refused?.details ?? {};
  if (refused?.version !== 1 || refused.code !== "print.too_large"
    || refused.message !== "This design is too large to print through {service}. Use smaller images, or print from this device."
    || item !== 0 || limit !== "document" || limitBytes !== 6 * 1024 * 1024 || !(bytes > Math.ceil(image.length / 3) * 4)
    || Object.keys(other).length) throw new Error(`projectForPrint of a 20 MB image: ${JSON.stringify(refused)}`);
  const wide = 64 * 1024 * 1024;
  const job = JSON.parse(wasm.projectForPrint(document, "thermal", JSON.stringify({limits: {requestBytes: wide, documentBytes: wide}})));
  const [{document: printed, page, ...rest}] = job;
  const [resource] = printed.resources;
  if (job.length !== 1 || page !== "page" || Object.keys(rest).length || printed.resources.length !== 1
    || Buffer.byteLength(JSON.stringify(printed)) !== bytes || resource.sha256 !== hash
    || resource.dataBase64.length !== Math.ceil(image.length / 3) * 4
    || sha256(Buffer.from(resource.dataBase64, "base64")) !== hash) throw new Error("projectForPrint did not write the image from the store");
  console.log(`projectForPrint: a ${image.length}-byte image refused at ${bytes} bytes, written within 64 MiB`);
}
// The zone batch plans of a v6 page are those of the v5 planZoneBatch of its
// projection, which reads only its zones: the native test checks that, and
// here the module's are the native ones by the calls above.
// fields, resolveRecord and materialize give what the TypeScript gives, by
// the cases of fixtures/template/v6-documents.json, as natively.
{
  const v6Fixture = readJson("fixtures/template/v6-documents.json");
  const v6Documents = new Map(v6Fixture.documents.map(entry => [entry.name, entry.v6.$file
    ? new Uint8Array(fs.readFileSync(path.join(root, entry.v6.$file)))
    : new TextEncoder().encode(JSON.stringify(entry.v6))]));
  const sorted = value => JSON.stringify(Object.fromEntries(Object.keys(value).sort().map(key => [key, value[key]])));
  const canonical = value => JSON.stringify(value, (key, item) => isPlainObject(item) ? Object.fromEntries(Object.keys(item).sort().map(name => [name, item[name]])) : item);
  for (const test of v6Fixture.fields) {
    const actual = wasm.fields(v6Documents.get(test.document));
    if (actual !== JSON.stringify({placeholders: test.placeholders, inputs: test.inputs, derived: test.derived})) throw new Error(`fields diverged: ${test.document}: ${actual}`);
  }
  let failing = 0;
  for (const test of v6Fixture.materialize) {
    const bytes = v6Documents.get(test.document);
    const record = readForms(test.record);
    const context = {locale: test.locale, currentDate: test.currentDate};
    const resolved = outcome(() => wasm.resolveRecord(bytes, JSON.stringify(record), JSON.stringify(context)));
    const lenient = JSON.parse(wasm.resolveRecord(bytes, JSON.stringify(record), JSON.stringify({...context, lenient: true})));
    const filled = outcome(() => JSON.parse(wasm.materialize(bytes, JSON.stringify({records: {rows: [record]}, ...context}))));
    if (test.at?.derived !== undefined) {
      const field = `/data/derived/${test.at.derived}/expression`;
      if (resolved.error?.code !== test.code || resolved.error.details?.field !== field) throw new Error(`resolveRecord diverged: ${test.name}: ${JSON.stringify(resolved)}`);
      if (filled.error?.code !== test.code || filled.error.details?.field !== field || filled.error.details?.item !== 0) throw new Error(`materialize diverged: ${test.name}: ${JSON.stringify(filled)}`);
      const column = JSON.parse(new TextDecoder().decode(bytes)).data.derived[test.at.derived].name;
      if (lenient[column] !== `\u26a0 ${test.error}`) throw new Error(`lenient resolveRecord diverged: ${test.name}: ${JSON.stringify(lenient)}`);
      failing += 1;
      continue;
    }
    if (resolved.error !== undefined || JSON.stringify(lenient) !== resolved.value) throw new Error(`resolveRecord diverged: ${test.name}: ${JSON.stringify(resolved)}`);
    if (test.resolved !== undefined && resolved.value !== sorted(test.resolved)) throw new Error(`resolveRecord diverged: ${test.name}: ${resolved.value}`);
    if (test.at !== undefined) {
      const field = `/pages/${test.at.page}/elements/${test.at.element}`;
      if (filled.error?.code !== test.code || filled.error.details?.field !== field || filled.error.details?.item !== 0) throw new Error(`materialize diverged: ${test.name}: ${JSON.stringify(filled)}`);
      continue;
    }
    const [{document, copies, ...rest}] = filled.value;
    if (Object.keys(rest).length || copies !== (test.quantity ?? undefined)) throw new Error(`materialize copies diverged: ${test.name}: ${copies}`);
    // Each text frame with its story's text and runs, and each barcode and
    // QR code with its data, in element order, as the fixture lists them.
    const stories = new Map(document.stories.map(story => [story.id, story]));
    const listed = document.pages.flatMap(page => page.elements).flatMap(element => {
      if (element.type === "text") {
        const story = stories.get(element.story);
        return [{id: element.id, text: story.text, ...(story.runs?.length ? {runs: story.runs} : {})}];
      }
      return ["barcode", "qr-code"].includes(element.type) ? [{id: element.id, data: element.data}] : [];
    });
    if (canonical(listed) !== canonical(test.elements)) throw new Error(`materialize diverged: ${test.name}: ${JSON.stringify(listed)}`);
  }
  if (failing < 3) throw new Error(`only ${failing} failing derived columns`);
  console.log(`v6 functions: ${engineV6.pages.length} pages, ${engineV6.calls.length} calls, ${v6Fixture.fields.length} fields cases, ${v6Fixture.materialize.length} records`);
}

// The outputs of a v6 document (story E3-05), against
// fixtures/engine-outputs.json, which crates/mb-studio-wasm/tests/engine_outputs.rs
// holds to the native code, to today's PDFs and to the v5 exports: each call
// returns the bytes, or the text, whose SHA-256 the fixture records natively,
// an export as an ExportedFile, its bytes a Uint8Array beside the notices the
// fixture records (story E4-24).
{
  const engineOutputs = readJson("fixtures/engine-outputs.json");
  const readForm = value => {
    if (typeof value === "string") return value;
    if ("$file" in value) return new Uint8Array(fs.readFileSync(path.join(root, value.$file)));
    if ("$document" in value) return new TextEncoder().encode(JSON.stringify(engineOutputs.documents[value.$document]));
    if ("$json" in value) return JSON.stringify(value.$json);
    throw new Error(`unknown form ${JSON.stringify(value)}`);
  };
  for (const test of engineOutputs.calls) {
    const result = wasm[test.export](...test.args.map(readForm));
    if (test.export === "exportDocument") {
      if (!(result.bytes instanceof Uint8Array) || !Array.isArray(result.notices) || Object.keys(result).sort().join() !== "bytes,notices") throw new Error(`v6 output ${test.name}: not an ExportedFile`);
      if (sha256(result.bytes) !== test.sha256) throw new Error(`v6 output diverged: ${test.name}`);
      if (JSON.stringify(result.notices) !== JSON.stringify(test.notices)) throw new Error(`v6 output ${test.name}: the notices ${JSON.stringify(result.notices)}`);
      continue;
    }
    if (typeof result !== "string" || sha256(result) !== test.sha256) throw new Error(`v6 output diverged: ${test.name}`);
  }
  // renderMonoPageV6 draws the page renderPage draws, packed eight dots to a
  // byte, with the same dpi and media.
  const template = new TextEncoder().encode(JSON.stringify(engineOutputs.documents.template));
  const options = JSON.stringify({dpi: 203, profile: "thermal", record: 2});
  const mono = wasm.renderMonoPageV6(template, "page-1", options);
  const rgba = wasm.renderPage(template, "page-1", options);
  const stride = Math.ceil(rgba.width / 8);
  const packed = new Uint8Array(stride * rgba.height);
  for (let index = 0; index < rgba.width * rgba.height; index += 1) {
    if (rgba.pixels[index * 4] === 0) packed[Math.floor(index / rgba.width) * stride + Math.floor((index % rgba.width) / 8)] |= 0x80 >> (index % rgba.width % 8);
  }
  if (mono.kind !== "mono" || mono.width !== rgba.width || mono.height !== rgba.height || mono.dpi !== rgba.dpi || JSON.stringify(mono.media) !== JSON.stringify(rgba.media) || sha256(mono.pixels) !== sha256(packed)) throw new Error("renderMonoPageV6 diverged from renderPage");
  console.log(`v6 outputs: ${engineOutputs.calls.length} calls`);
}
// A document of over 5 MB, most of it an image in its own dataBase64,
// exported 1,000 times onto a label sheet (story E3-05): each label shares
// the image's bytes, so the export writes its PDF, where copying the data
// into each label stopped the module (RuntimeError: unreachable), and the
// module still answers after it.
{
  const crcTable = Array.from({length: 256}, (_, value) => {
    for (let bit = 0; bit < 8; bit += 1) value = value & 1 ? 0xedb88320 ^ (value >>> 1) : value >>> 1;
    return value >>> 0;
  });
  const crc32 = bytes => {
    let crc = 0xffffffff;
    for (const byte of bytes) crc = crcTable[(crc ^ byte) & 255] ^ (crc >>> 8);
    return (crc ^ 0xffffffff) >>> 0;
  };
  const chunk = (type, data) => {
    const out = Buffer.alloc(12 + data.length);
    out.writeUInt32BE(data.length, 0);
    out.write(type, 4, "latin1");
    data.copy(out, 8);
    out.writeUInt32BE(crc32(out.subarray(4, 8 + data.length)), 8 + data.length);
    return out;
  };
  // A grey PNG of 2100 x 2100 noise, stored without compression.
  const side = 2100;
  const raw = Buffer.alloc((side + 1) * side);
  let state = 0x2545f491;
  for (let index = 0; index < raw.length; index += 1) {
    state ^= state << 13;
    state ^= state >>> 17;
    state ^= state << 5;
    raw[index] = index % (side + 1) === 0 ? 0 : state & 255;
  }
  const header = Buffer.alloc(13);
  header.writeUInt32BE(side, 0);
  header.writeUInt32BE(side, 4);
  header[8] = 8;
  const png = Buffer.concat([
    Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk("IHDR", header),
    chunk("IDAT", require("node:zlib").deflateSync(raw, {level: 0})), chunk("IEND", Buffer.alloc(0)),
  ]);
  const hash = sha256(png);
  const document = readJson("tools/convert-v5/fixtures/expected/template.mbs.json");
  document.outputs.push({
    id: "sheet", name: "Sheet", kind: "label-sheet", colour: {space: "mono"}, raster: {dither: "auto", threshold: 128},
    imposition: {firstSlot: 0, fillOrder: "row-major", sheet: {
      kind: "grid", paperWidth: 210000, paperHeight: 297000, rows: 12, columns: 3, labelWidth: 60000,
      labelHeight: 22000, marginLeft: 10000, marginTop: 5500, gapX: 5000, gapY: 2000,
    }},
  });
  document.resources = [...(document.resources ?? []), {sha256: hash, byteLength: png.length, mediaType: "image/png", name: "noise.png", dataBase64: png.toString("base64")}];
  document.pages[0].elements.push({id: "noise", name: "Noise", type: "image", resource: hash, fit: "contain", transform: {x: 45000, y: 1000, width: 10000, height: 10000, rotation: 0}});
  const bytes = new TextEncoder().encode(JSON.stringify(document));
  if (bytes.length < 5300000) throw new Error(`the large document is ${bytes.length} bytes`);
  const started = Date.now();
  const before = process.memoryUsage().rss;
  const exported = wasm.exportDocument(bytes, JSON.stringify({format: "pdf", profile: "sheet", copies: 1000})).bytes;
  const growth = process.memoryUsage().rss - before;
  if (!(exported instanceof Uint8Array) || Buffer.from(exported.subarray(0, 5)).toString("latin1") !== "%PDF-") throw new Error("the large sheet export wrote no PDF");
  if (growth > 1024 * 1024 * 1024) throw new Error(`the large sheet export grew the memory by ${growth} bytes`);
  if (JSON.parse(wasm.buildInfo()).name !== "mb-studio-wasm") throw new Error("the module did not answer after the large export");
  console.log(`Large sheet export: ${bytes.length} bytes, 1000 copies, ${exported.length} bytes of PDF in ${(Date.now() - started) / 1000} s, memory grew ${Math.round(growth / 2 ** 20)} MiB`);
}

// Across the split, with the printer module: renderMonoPage here, then plan
// there, gives every record its plan text or error text, or for a document
// that does not render the code its text stands for.
if (printer) {
  let planned = 0;
  for (const record of planRecords) {
    let actual;
    const rendered = record.documents.map(id => pages.get(id));
    const failed = rendered.find(entry => entry.error !== undefined);
    if (failed) {
      // A document that does not render fails with the code that the
      // recorded text stands for (story E2-36).
      const code = JSON.parse(failed.error).code;
      actual = {error: record.plan.error !== undefined && codeOfText.get(record.plan.error.split(":")[0]) === code ? record.plan.error : failed.error};
    } else {
      const options = record.call === "batch" ? JSON.stringify({...JSON.parse(record.options), batch: true}) : record.options;
      try {
        const text = printer.plan(record.model, rendered.map(entry => entry.page), options);
        actual = {length: Buffer.byteLength(text), sha256: sha256(text)};
        planned += 1;
      } catch (error) {
        actual = {error: String(error)};
      }
    }
    if (actual.error !== record.plan.error || actual.length !== record.plan.length || actual.sha256 !== record.plan.sha256) throw new Error(`plan of Studio pages diverged: ${record.name}: ${JSON.stringify(actual)}`);
  }
  console.log(`Studio pages planned by the printer module: ${planRecords.length} records, ${planned} plans`);
  // Story E3-05: the records of the v5 corpus, replayed from the converted
  // goldens, renderMonoPageV6 here and plan there, give the same plans, as
  // natively (tests/engine_print.rs), or the same error texts; images and
  // image-crop-small (E1 question 4), and colours, elements and
  // media-continuous-fit (story E3-52), print another raster on v6 on
  // purpose, and their 76 records give the plans of fixtures/engine-print.json.
  const v6Plans = new Map(readJson("fixtures/engine-print.json").records.map(record => [record.name, record.plan]));
  const goldens = new Map();
  const golden = name => {
    if (!goldens.has(name)) {
      const bytes = new Uint8Array(fs.readFileSync(path.join(root, `tools/convert-v5/fixtures/expected/${name}.mbs.json`)));
      const document = JSON.parse(new TextDecoder().decode(bytes));
      const thermal = readJson(`tools/convert-v5/fixtures/expected/${name}.thermal.json`);
      const page = wasm.renderMonoPageV6(bytes, document.pages[0].id, JSON.stringify({dpi: document.outputs[0].dpi, profile: document.outputs[0].id}));
      if (thermal.v6 && (page.width !== thermal.v6.width || page.height !== thermal.v6.height || sha256(page.pixels) !== thermal.v6.sha256)) throw new Error(`renderMonoPageV6 of ${name} is not its v6 raster`);
      goldens.set(name, {page, v6: thermal.v6 !== undefined});
    }
    return goldens.get(name);
  };
  let replayed = 0;
  let v6Replayed = 0;
  for (const record of planRecords) {
    if (!record.documents.every(id => id.startsWith("v5/"))) continue;
    const rendered = record.documents.map(id => golden(id.slice(3)));
    const pagesV6 = rendered.map(entry => entry.page);
    const expected = rendered.some(entry => entry.v6) ? v6Plans.get(record.name) : record.plan;
    if (expected === undefined) throw new Error(`fixtures/engine-print.json has no plan for ${record.name}`);
    const options = record.call === "batch" ? JSON.stringify({...JSON.parse(record.options), batch: true}) : record.options;
    let actual;
    try {
      const text = printer.plan(record.model, pagesV6, options);
      actual = {length: Buffer.byteLength(text), sha256: sha256(text)};
    } catch (error) {
      actual = {error: String(error)};
    }
    if (actual.error !== expected.error || actual.length !== expected.length || actual.sha256 !== expected.sha256) throw new Error(`plan of v6 pages diverged: ${record.name}: ${JSON.stringify(actual)}`);
    if (rendered.some(entry => entry.v6)) v6Replayed += 1;
    else replayed += 1;
  }
  if (replayed !== 208 || v6Replayed !== 76) throw new Error(`only ${replayed} and ${v6Replayed} records replayed from the converted goldens`);
  console.log(`v6 pages planned by the printer module: ${replayed} records, and ${v6Replayed} of the v6 rasters`);
}
// One allocation per put (story E2-46): the module keeps the block the glue
// copies each Uint8Array into, so a fresh instance, made by the web glue, grows
// its memory by at most 1.05 times the bytes put. Smallest first is the order
// that grew it twice the bytes when each put kept a second copy.
const onePutOneBlock = async () => {
  const web = path.join(path.dirname(path.resolve(process.argv[2])), "../web");
  const glue = await import(require("node:url").pathToFileURL(path.join(web, "mb_studio_wasm.js")).href);
  const instance = glue.initSync({module: fs.readFileSync(path.join(web, "mb_studio_wasm_bg.wasm"))});
  glue.buildInfo();
  const before = instance.memory.buffer.byteLength;
  let held = 0;
  for (const size of [2, 4, 8, 16].map(mebibytes => mebibytes * 1024 * 1024)) {
    const bytes = new Uint8Array(size);
    for (let index = 0; index < size; index += 1) bytes[index] = (index * 31 + size / 1024) & 255;
    glue.putResource(sha256(bytes), "image/png", bytes);
    held += size;
  }
  const growth = instance.memory.buffer.byteLength - before;
  if (growth > 1.05 * held) throw new Error(`putting ${held} bytes grew the memory by ${growth} bytes`);
  console.log(`One allocation per put: ${held} bytes put, memory grew ${growth} bytes (${(growth / held).toFixed(3)} times)`);
  // retainResources (story E2-47) frees what it drops: after an empty
  // keep-list, 16 MiB of other bytes fit in the freed blocks, so the memory
  // grows by at most 5 % of them. (Freed blocks are reused only by puts that
  // fit them, so another order of sizes can still grow it.)
  glue.retainResources("[]");
  const other = new Uint8Array(16 * 1024 * 1024);
  for (let index = 0; index < other.length; index += 1) other[index] = (index * 37 + 1) & 255;
  glue.putResource(sha256(other), "image/png", other);
  const again = instance.memory.buffer.byteLength - before - growth;
  if (again > 0.05 * other.length) throw new Error(`after a retain, putting ${other.length} bytes grew the memory by ${again} more bytes`);
  console.log(`Retain then put: ${other.length} other bytes put, memory grew ${again} more bytes`);
};
onePutOneBlock().then(
  () => console.log("Node/WASM Studio fixture equivalence passed"),
  error => { console.error(error); process.exit(1); },
);
