#!/usr/bin/env node
// Build a `.twtool` from a tool's folder and sign it with the TekWorks tools
// key. See docs/tools.md.
//
//   node scripts/pack-tool.mjs <folder> [--out dir] [--key file] [--no-sign]
//
// The key is --key, else TEKWORKS_TOOLS_KEY, else ~/.tauri/tekworks-tools.key;
// its password is TEKWORKS_TOOLS_KEY_PASSWORD (empty if unset).

import { spawnSync } from "node:child_process";
import { existsSync, lstatSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { deflateRawSync } from "node:zlib";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const MiB = 1024 * 1024;

function fail(message) {
    console.error(`pack-tool: ${message}`);
    process.exit(1);
}

const args = process.argv.slice(2);
const option = (name) => {
    const at = args.indexOf(name);
    if (at < 0) return undefined;
    const [, value] = args.splice(at, 2);
    return value ?? fail(`${name} needs a value`);
};
const out = resolve(option("--out") ?? "tool-packages");
const key = resolve(option("--key") ?? process.env.TEKWORKS_TOOLS_KEY ?? join(homedir(), ".tauri/tekworks-tools.key"));
const sign = !args.includes("--no-sign");
const folders = args.filter((a) => a !== "--no-sign");
if (folders.length !== 1) fail("usage: pack-tool.mjs <folder> [--out dir] [--key file] [--no-sign]");
const source = resolve(folders[0]);

// ---------------------------------------------------------------- Collect

/** The rules of the app's unpacker, so a refusal shows up here first. */
function validName(path) {
    return (
        /^[ !$&-)+-9;=@-[\]-{}~^_`]+$/.test(path) &&
        path.length <= 200 &&
        path.split("/").every((c) => c && c !== "." && c !== ".." && !/[. ]$|^ /.test(c) && !/^(con|prn|aux|nul|com\d|lpt\d)(\.|$)/i.test(c))
    );
}

const files = [];
const seen = new Set();

function add(path) {
    const full = join(source, path);
    const stat = lstatSync(full);
    if (stat.isDirectory()) {
        for (const name of readdirSync(full).sort()) add(`${path}/${name}`);
        return;
    }
    if (!stat.isFile()) fail(`${path} is a link or a special file`);
    if (!validName(path)) fail(`${path}: not a name a package may use`);
    if (seen.has(path.toLowerCase())) fail(`${path}: collides with another name`);
    seen.add(path.toLowerCase());
    files.push({ path, bytes: readFileSync(full) });
}

for (const name of ["tool.json", "icon.png", "ui"]) {
    if (existsSync(join(source, name))) add(name);
}
if (!files.some((f) => f.path === "tool.json")) fail("there is no tool.json");
if (files.length > 2000) fail("more than 2000 files");
if (files.reduce((n, f) => n + f.bytes.length, 0) > 60 * MiB) fail("more than 60 MiB unpacked");

const manifest = JSON.parse(files.find((f) => f.path === "tool.json").bytes.toString("utf8"));
if (!/^[a-z0-9][a-z0-9-]{1,47}$/.test(manifest.id) || manifest.id === "heartbeat") fail("bad id in tool.json");
if (!/^\d+\.\d+\.\d+$/.test(manifest.version)) fail("version is MAJOR.MINOR.PATCH");
const entry = manifest.addon?.entry ?? manifest.entry;
if (!files.some((f) => f.path === entry)) fail(`the entry file ${entry} is missing`);

// ---------------------------------------------------------------- Zip

const table = Array.from({ length: 256 }, (_, n) => {
    let c = n;
    for (let i = 0; i < 8; i++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    return c >>> 0;
});
const crc32 = (bytes) => {
    let c = 0xffffffff;
    for (const b of bytes) c = table[(c ^ b) & 0xff] ^ (c >>> 8);
    return (c ^ 0xffffffff) >>> 0;
};

/** Fields as [byte length, value]. */
const record = (...fields) => {
    const buffer = Buffer.alloc(fields.reduce((n, [size]) => n + size, 0));
    let at = 0;
    for (const [size, value] of fields) {
        buffer.writeUIntLE(value, at, size);
        at += size;
    }
    return buffer;
};

// Fixed timestamps (1980-01-01): the same folder packs to the same bytes.
const DATE = 0x21;
const parts = [];
const central = [];
let offset = 0;

for (const { path, bytes } of files) {
    const name = Buffer.from(path, "ascii");
    const packed = deflateRawSync(bytes, { level: 9 });
    const common = [[2, 20], [2, 0], [2, 8], [2, 0], [2, DATE], [4, crc32(bytes)], [4, packed.length], [4, bytes.length], [2, name.length], [2, 0]];
    const local = Buffer.concat([record([4, 0x04034b50], ...common), name, packed]);
    central.push(
        Buffer.concat([
            record([4, 0x02014b50], [2, (3 << 8) | 20], ...common, [2, 0], [2, 0], [2, 0], [4, (0o100644 * 0x10000) >>> 0], [4, offset]),
            name,
        ]),
    );
    parts.push(local);
    offset += local.length;
}

const directory = Buffer.concat(central);
const zip = Buffer.concat([
    ...parts,
    directory,
    record([4, 0x06054b50], [2, 0], [2, 0], [2, files.length], [2, files.length], [4, directory.length], [4, offset], [2, 0]),
]);
if (zip.length > 20 * MiB) fail("more than 20 MiB packed");

mkdirSync(out, { recursive: true });
const target = join(out, `${manifest.id}-${manifest.version}.twtool`);
rmSync(`${target}.sig`, { force: true });
writeFileSync(target, zip);
console.log(`${target} (${files.length} files, ${zip.length} bytes)`);

// ---------------------------------------------------------------- Sign

if (!sign) {
    console.log("Not signed: the app will not install it.");
    process.exit(0);
}
if (!existsSync(key)) fail(`no key at ${key}`);

// Only the tools key is meant here: nothing about the updater's may leak in.
const env = { ...process.env, TAURI_SIGNING_PRIVATE_KEY_PASSWORD: process.env.TEKWORKS_TOOLS_KEY_PASSWORD ?? "" };
delete env.TAURI_SIGNING_PRIVATE_KEY;
delete env.TAURI_SIGNING_PRIVATE_KEY_PATH;
const cli = join(root, "node_modules/@tauri-apps/cli/tauri.js");
const signed = spawnSync(process.execPath, [cli, "signer", "sign", "-f", key, target], { env, encoding: "utf8" });
if (signed.status !== 0 || !existsSync(`${target}.sig`)) fail(`signing failed:\n${signed.stderr || signed.stdout}`);

// Both files are base64 of minisign text; the key id follows the algorithm.
const keyId = (path) => {
    const text = Buffer.from(readFileSync(path, "utf8").trim(), "base64").toString("utf8");
    return Buffer.from(text.split("\n")[1], "base64").subarray(2, 10).toString("hex");
};
if (keyId(`${target}.sig`) !== keyId(join(root, "src-tauri/tools.pub"))) {
    console.warn("Warning: not signed with the key in src-tauri/tools.pub; only a build made for this key installs it.");
}
console.log(`${target}.sig`);
