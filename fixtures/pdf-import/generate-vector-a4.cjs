// SPDX-License-Identifier: AGPL-3.0-or-later
// Writes fixtures/pdf-import/vector-a4.pdf (story E2-38): two A4 pages of vector paths (rounded boxes with
// Bezier corners, diagonal strokes), grey fills and base-14 Helvetica and Times-Roman text, laid out on the
// La Poste L24A grid with some slots left empty. It uses no library, so the file stays the same bytes.
//
//   node fixtures/pdf-import/generate-vector-a4.cjs [<output path>]
const fs = require("node:fs");
const pt = um => +(um / 25400 * 72).toFixed(2);
const H = 841.89;
const pages = [];
for (const [pageIndex, empty] of [[0, [5, 12, 20]], [1, [1, 2, 3, 7, 8, 9, 13, 14, 15, 16, 17, 18, 19, 21, 22]]]) {
  let ops = [];
  for (let slot = 0; slot < 24; slot++) {
    if (empty.includes(slot)) continue;
    const col = slot % 3, row = Math.floor(slot / 3);
    const x = pt(7200 + col * 66000), top = pt(13100 + row * 33900);
    const w = pt(63500), h = pt(33900);
    const y = H - top - h;
    const grey = ((slot * 37 + pageIndex * 11) % 90 + 5) / 100;
    const r = 6;
    // A rounded box (Bezier corners), stroked, with a grey filled inner box.
    ops.push(`q ${(0.5 + (slot % 4) * 0.6).toFixed(1)} w 0 G`);
    ops.push(`${x + 3 + r} ${y + 3} m ${x + w - 3 - r} ${y + 3} l ${x + w - 3} ${y + 3} ${x + w - 3} ${y + 3} ${x + w - 3} ${y + 3 + r} c ${x + w - 3} ${y + h - 3 - r} l ${x + w - 3} ${y + h - 3} ${x + w - 3} ${y + h - 3} ${x + w - 3 - r} ${y + h - 3} c ${x + 3 + r} ${y + h - 3} l ${x + 3} ${y + h - 3} ${x + 3} ${y + h - 3} ${x + 3} ${y + h - 3 - r} c ${x + 3} ${y + 3 + r} l ${x + 3} ${y + 3} ${x + 3} ${y + 3} ${x + 3 + r} ${y + 3} c S`);
    ops.push(`${grey} g ${x + 10} ${y + 10} ${(w / 3).toFixed(2)} ${(h / 2).toFixed(2)} re f`);
    ops.push(`0 g ${x + w / 2} ${y + 8} m ${x + w - 10} ${y + h - 10} l 0.3 w S Q`);
    ops.push(`BT /F${1 + (slot % 2)} ${9 + (slot % 3) * 3} Tf ${x + w / 2 - 20} ${y + h / 2} Td (Slot ${slot + 1} p${pageIndex + 1}) Tj ET`);
  }
  pages.push(ops.join("\n"));
}
const objects = [];
const add = text => objects.push(text) && objects.length;
add("<< /Type /Catalog /Pages 2 0 R >>");
add("PAGES");
add("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>");
add("<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman >>");
const kids = [];
for (const content of pages) {
  const stream = add(`<< /Length ${Buffer.byteLength(content)} >>\nstream\n${content}\nendstream`);
  kids.push(add(`<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595.28 841.89] /Resources << /Font << /F1 3 0 R /F2 4 0 R >> >> /Contents ${stream} 0 R >>`));
}
objects[1] = `<< /Type /Pages /Kids [${kids.map(k => `${k} 0 R`).join(" ")}] /Count ${kids.length} >>`;
let pdf = "%PDF-1.4\n";
const offsets = [];
objects.forEach((object, index) => {
  offsets.push(Buffer.byteLength(pdf));
  pdf += `${index + 1} 0 obj\n${object}\nendobj\n`;
});
const xref = Buffer.byteLength(pdf);
pdf += `xref\n0 ${objects.length + 1}\n0000000000 65535 f \n` + offsets.map(o => `${String(o).padStart(10, "0")} 00000 n \n`).join("");
pdf += `trailer << /Size ${objects.length + 1} /Root 1 0 R >>\nstartxref\n${xref}\n%%EOF\n`;
fs.writeFileSync(process.argv[2] ?? require("node:path").join(__dirname, "vector-a4.pdf"), pdf);
