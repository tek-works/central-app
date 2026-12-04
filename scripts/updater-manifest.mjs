#!/usr/bin/env node
/**
 * Write the updater manifests for the signed bundles in a directory.
 *
 *   node scripts/updater-manifest.mjs --dir <dir> [--base https://central.example]
 *       [--version X.Y.Z] [--notes "…"]
 *
 * Bundle URLs point at `<base>/api/app/v1/updates/<file>`. A stable version
 * writes latest.json and latest-beta.json (beta never trails stable); a
 * pre-release writes only latest-beta.json.
 */
import fs from 'node:fs'
import path from 'node:path'
import { parseArgs } from 'node:util'

const { values } = parseArgs({
    options: {
        dir: { type: 'string' },
        base: { type: 'string' },
        version: { type: 'string' },
        notes: { type: 'string', default: '' },
    },
})

const fail = (message) => {
    console.error(message)
    process.exit(1)
}

if (!values.dir) fail('--dir is required')

const base = new URL(
    values.base || process.env.TEKWORKS_API_BASE || 'https://central.tekworks.net'
)
const loopback = ['localhost', '127.0.0.1', '[::1]'].includes(base.hostname)
if (base.protocol !== 'https:' && !loopback) fail(`The base must be https: ${base}`)

const version = (
    values.version ||
    JSON.parse(
        fs.readFileSync(new URL('../src-tauri/tauri.conf.json', import.meta.url), 'utf8')
    ).version
).replace(/^v/, '')

/**
 * Filename → manifest keys. The updater asks for `{os}-{arch}-{bundle}` first,
 * then `{os}-{arch}`; a .deb gets only the specific key, so no other kind of
 * install is ever handed a .deb.
 */
function keysFor(name) {
    const arch = /aarch64|arm64/.test(name) ? 'aarch64' : 'x86_64'
    if (name.endsWith('.AppImage')) return [`linux-${arch}-appimage`, `linux-${arch}`]
    if (name.endsWith('.deb')) return [`linux-${arch}-deb`]
    if (name.endsWith('-setup.exe')) return [`windows-${arch}-nsis`, `windows-${arch}`]
    if (name.endsWith('.app.tar.gz')) {
        const arches = name.includes('universal')
            ? ['x86_64', 'aarch64']
            : [/arm64|aarch64/.test(name) ? 'aarch64' : 'x86_64']
        return arches.flatMap((a) => [`darwin-${a}-app`, `darwin-${a}`])
    }
    return []
}

const SAFE_NAME = /^[A-Za-z0-9_+-]+(\.[A-Za-z0-9_+-]+)*$/
const platforms = {}

for (const name of fs.readdirSync(values.dir).sort()) {
    const keys = keysFor(name)
    if (keys.length === 0 || !name.includes(`_${version}_`)) continue
    // Central's rule: letters, digits, _ + - and single dots.
    if (!SAFE_NAME.test(name)) fail(`Central will not serve this name: ${name}`)

    const sig = path.join(values.dir, `${name}.sig`)
    if (!fs.existsSync(sig)) fail(`${name} has no signature; was the signing key set?`)

    const entry = {
        signature: fs.readFileSync(sig, 'utf8').trim(),
        url: `${base.origin}/api/app/v1/updates/${name}`,
    }
    for (const key of keys) platforms[key] = entry
}

if (Object.keys(platforms).length === 0)
    fail(`No signed ${version} bundle in ${values.dir}`)

const manifest = `${JSON.stringify(
    {
        version,
        notes: values.notes,
        pub_date: new Date().toISOString(),
        platforms,
    },
    null,
    2
)}\n`

const files = version.includes('-')
    ? ['latest-beta.json']
    : ['latest.json', 'latest-beta.json']

for (const file of files) fs.writeFileSync(path.join(values.dir, file), manifest)

console.log(`${files.join(', ')}: ${Object.keys(platforms).join(', ')}`)
