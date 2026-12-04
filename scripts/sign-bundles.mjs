#!/usr/bin/env node
/**
 * Sign the bundles that were built without the key, exactly as `tauri build`
 * would have: the signed comment records the name the file was built under and
 * the version.
 *
 *   node scripts/sign-bundles.mjs --dir <dir> --version [v]X.Y.Z
 *
 * `<dir>` holds what `collect-bundles.mjs --names` wrote. The key comes from
 * TAURI_SIGNING_PRIVATE_KEY (and _PASSWORD), read by the Tauri CLI alone.
 *
 * The files come from the build jobs and are not trusted beyond being signed as
 * the app: the key also signs `twc`, so nothing is signed under a name that is
 * not an app bundle's.
 */
import { spawnSync } from 'node:child_process'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { parseArgs } from 'node:util'

const { values } = parseArgs({
    options: { dir: { type: 'string' }, version: { type: 'string' } },
})

const fail = (message) => {
    console.error(message)
    process.exit(1)
}

if (!values.dir || !values.version) fail('--dir and --version are required')
if (!process.env.TAURI_SIGNING_PRIVATE_KEY) {
    fail('TAURI_SIGNING_PRIVATE_KEY is not set (docs/releasing.md).')
}

const version = values.version.replace(/^v/, '')
if (!/^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?$/.test(version)) fail(`Bad version: ${version}`)

const escaped = version.replaceAll('.', '\\.')
/** `TekWorks Central_<v>_<arch>…`, or the macOS updater archive. */
const BUILT = new RegExp(
    `^TekWorks Central(_${escaped}_[A-Za-z0-9_]+(\\.AppImage|\\.deb|-setup\\.exe)|\\.app\\.tar\\.gz)$`
)
const SERVED = /^TekWorks-Central_[A-Za-z0-9_+.-]+$/

const cli = path.join(
    path.dirname(fileURLToPath(import.meta.url)),
    '../node_modules/@tauri-apps/cli/tauri.js'
)

const jobs = []
for (const list of fs.readdirSync(values.dir)) {
    if (!/^signed-names-[a-z]+\.json$/.test(list)) continue
    const file = path.join(values.dir, list)
    jobs.push(...Object.entries(JSON.parse(fs.readFileSync(file, 'utf8'))))
    fs.rmSync(file)
}
if (jobs.length === 0) fail(`Nothing to sign in ${values.dir}`)

// All checked before anything is signed.
for (const [served, built] of jobs) {
    if (!SERVED.test(served) || !BUILT.test(built)) {
        fail(`Not a bundle of this app and version: ${JSON.stringify([served, built])}`)
    }
    if (!fs.lstatSync(path.join(values.dir, served)).isFile()) fail(`Not a file: ${served}`)
}

const work = fs.mkdtempSync(path.join(os.tmpdir(), 'sign-'))
try {
    for (const [served, built] of jobs) {
        const copy = path.join(work, built)
        fs.copyFileSync(path.join(values.dir, served), copy)
        const done = spawnSync(
            process.execPath,
            [cli, 'signer', 'sign', '--app-version', version, copy],
            // Its output names the file and prints the signature, never the key.
            { stdio: ['ignore', 'ignore', 'inherit'] }
        )
        if (done.status !== 0) fail(`Signing ${served} failed.`)
        fs.copyFileSync(`${copy}.sig`, path.join(values.dir, `${served}.sig`))
        fs.rmSync(copy)
        console.log(`${served}.sig (signed as ${built})`)
    }
} finally {
    fs.rmSync(work, { recursive: true, force: true })
}
