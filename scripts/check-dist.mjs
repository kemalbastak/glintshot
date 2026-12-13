import { existsSync, readFileSync, readdirSync } from 'node:fs';
import { basename, dirname, join, relative, resolve, sep } from 'node:path';
import { fileURLToPath } from 'node:url';

const rootFlag = process.argv.indexOf('--root');
const root = resolve(
  rootFlag >= 0 ? process.argv[rootFlag + 1] : join(dirname(fileURLToPath(import.meta.url)), '..'),
);
const dist = join(root, 'dist');
const textFile = /\.(?:html|js|mjs|cjs|css|json|svg|txt|map|webmanifest)$/;
const fontHosts = ['fonts.googleapis.com', 'fonts.gstatic.com'];
const errorMessageLinks = [
  'https://vuejs.org/error-reference/#runtime-',
  'https://konvajs.org/docs/posts/Tainted_Canvas.html',
];
const licenceTexts = join(root, 'src', 'assets', 'third-party-licenses.json');
const licenceAsset = /^assets\/third-party-licenses-[\w-]+\.json$/;
const requiredFonts = [
  { name: 'InterVariable', pattern: /^InterVariable(?:-[\w-]+)?\.woff2$/ },
  { name: 'JetBrainsMono-Regular', pattern: /^JetBrainsMono-Regular(?:-[\w-]+)?\.woff2$/ },
];

function walk(dir, found = []) {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) walk(path, found);
    else found.push(path);
  }
  return found;
}

function isLicenceTexts(shown, path) {
  return (
    licenceAsset.test(shown) &&
    existsSync(licenceTexts) &&
    readFileSync(path).equals(readFileSync(licenceTexts))
  );
}

if (!existsSync(dist)) {
  console.error('error: dist/ does not exist; run pnpm build first');
  process.exit(1);
}

const errors = [];
const files = walk(dist);
for (const path of files) {
  const shown = relative(dist, path).split(sep).join('/');
  const content = readFileSync(path, 'latin1');
  for (const host of fontHosts) {
    if (content.includes(host)) errors.push(`${shown}: references ${host}`);
  }
  const fetchable = errorMessageLinks.reduce((text, link) => text.replaceAll(link, ''), content);
  if (textFile.test(path) && fetchable.includes('https://') && !isLicenceTexts(shown, path)) {
    errors.push(`${shown}: contains an https:// URL`);
  }
}
for (const font of requiredFonts) {
  if (!files.some((path) => font.pattern.test(basename(path)))) {
    errors.push(`font ${font.name}.woff2 is missing from dist`);
  }
}

if (errors.length > 0) {
  for (const error of errors) console.error(`error: ${error}`);
  process.exit(1);
}
console.log(`check-dist: ${files.length} files, no remote URLs, fonts bundled`);
