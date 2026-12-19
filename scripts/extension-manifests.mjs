// Writes the manifests that carry values from contracts/extension-id.json (native-messaging.md §Fixed extension ID,
// ARCHITECTURE §16.7 for Firefox).
// Usage: node scripts/extension-manifests.mjs host|host-firefox <id-file> <out.json>
//        node scripts/extension-manifests.mjs ext <id-file> <manifest.chromium.json> <out.json>
//        node scripts/extension-manifests.mjs ext-firefox <id-file> <manifest.firefox.json> <out.json>
//        node scripts/extension-manifests.mjs verify-host|verify-host-firefox <id-file> <staged.json>   (build.sh)
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { isDeepStrictEqual } from "node:util";

const HOST_NAME = "com.speedbalancer.host";
const ID_HEX_CHARS = 32;
const A_CODE = "a".charCodeAt(0);
const USAGE =
  "usage: extension-manifests.mjs host|host-firefox <id-file> <out> | ext|ext-firefox <id-file> <manifest> <out> |" +
  " verify-host|verify-host-firefox <id-file> <file>";

function fail(message) {
  console.error(`FAIL: ${message}`);
  process.exit(1);
}

// Chromium ID = first 128 bits of SHA-256(DER SPKI), hex digits 0-f written as a-p.
function idFromKey(key) {
  const hex = createHash("sha256").update(Buffer.from(key, "base64")).digest("hex").slice(0, ID_HEX_CHARS);
  return [...hex].map((digit) => String.fromCharCode(A_CODE + Number.parseInt(digit, 16))).join("");
}

function readJson(file) {
  return JSON.parse(readFileSync(file, "utf8"));
}

function loadIds(file) {
  const ids = readJson(file);
  for (const field of ["chromiumKey", "chromiumId", "geckoId"]) {
    if (typeof ids[field] !== "string" || ids[field] === "") {
      fail(`${file}: ${field} is null or empty — run step ARCH-K (scripts/gen-extension-key.sh) first`);
    }
  }
  if (idFromKey(ids.chromiumKey) !== ids.chromiumId) {
    fail(`${file}: chromiumId does not match chromiumKey`);
  }
  return ids;
}

function writeJson(file, value) {
  writeFileSync(file, `${JSON.stringify(value, null, 2)}\n`);
  console.log(`wrote ${file}`);
}

function hostBase() {
  return { name: HOST_NAME, description: "Speed Balancer download handoff", path: "sb-nmhost.exe", type: "stdio" };
}

function chromiumHost(ids) {
  return { ...hostBase(), allowed_origins: [`chrome-extension://${ids.chromiumId}/`] };
}

function firefoxHost(ids) {
  return { ...hostBase(), allowed_extensions: [ids.geckoId] };
}

function chromiumExt(ids, manifest) {
  return { ...manifest, key: ids.chromiumKey };
}

// Firefox identifies the extension by gecko.id only; a stray `key` must never reach the Firefox build.
function firefoxExt(ids, manifest) {
  const { key: _key, ...rest } = manifest;
  const settings = rest.browser_specific_settings ?? {};
  return { ...rest, browser_specific_settings: { ...settings, gecko: { ...settings.gecko, id: ids.geckoId } } };
}

// The staged file must be exactly what `host*` writes: one allowed entry, no wildcard, no extra field.
function verifyHost(expected, file) {
  if (!isDeepStrictEqual(readJson(file), expected)) {
    fail(`${file}: staged host manifest differs from the one built from the contract`);
  }
  console.log(`verified ${file}`);
}

const writeHost = (build) => (ids, [out]) => writeJson(out, build(ids));
const writeExt = (build) => (ids, [source, out]) => writeJson(out, build(ids, readJson(source)));
const checkHost = (build) => (ids, [file]) => verifyHost(build(ids), file);

const MODES = {
  host: { args: 1, run: writeHost(chromiumHost) },
  "host-firefox": { args: 1, run: writeHost(firefoxHost) },
  ext: { args: 2, run: writeExt(chromiumExt) },
  "ext-firefox": { args: 2, run: writeExt(firefoxExt) },
  "verify-host": { args: 1, run: checkHost(chromiumHost) },
  "verify-host-firefox": { args: 1, run: checkHost(firefoxHost) },
};

const [mode, idFile, ...rest] = process.argv.slice(2);
const selected = Object.hasOwn(MODES, mode) ? MODES[mode] : undefined;
if (!selected || rest.length !== selected.args) {
  fail(USAGE);
}
selected.run(loadIds(idFile), rest);
