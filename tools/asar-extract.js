// Minimal asar reader: dump Riff archive entries as text for reference study.
// Usage: node tools/asar-extract.js <archive.asar> [--list] [substring ...]
const fs = require('fs');
const path = require('path');

const archive = process.argv[2] || require('path').join(process.env.LOCALAPPDATA || '', 'Programs/riff/resources/app.asar');
const wantList = process.argv.slice(3).filter((a) => a !== '--list');
const list = process.argv.includes('--list');

const buf = fs.readFileSync(archive);
const pickleSize = buf.readUInt32LE(4);
const headerLen = buf.readUInt32LE(12);
const header = JSON.parse(buf.slice(16, 16 + headerLen).toString('utf8'));
const baseOffset = 8 + pickleSize;

const files = [];
function walk(node, prefix) {
  for (const [name, entry] of Object.entries(node.files || {})) {
    const p = prefix ? prefix + '/' + name : name;
    if (entry.files) walk(entry, p);
    else files.push({ path: p, offset: Number(entry.offset) + baseOffset, size: Number(entry.size) });
  }
}
walk(header, '');

if (list) {
  for (const f of files) if (!wantList.length || wantList.some((w) => f.path.includes(w))) console.log(`${f.size}\t${f.path}`);
  console.log(`(total ${files.length} entries)`);
  return;
}
const outDir = process.env.OUT_DIR || 'reference/riff-src';
for (const f of files) {
  if (!wantList.length || !wantList.some((w) => f.path.includes(w))) continue;
  const dest = path.join(outDir, f.path);
  fs.mkdirSync(path.dirname(dest), { recursive: true });
  fs.writeFileSync(dest, buf.slice(f.offset, f.offset + f.size));
  console.log(`wrote ${dest} ${f.size}`);
}
