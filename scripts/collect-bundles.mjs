#!/usr/bin/env node
/**
 * Copy the bundles and their signatures out of a cargo target directory into one
 * flat directory, under the names Central will serve.
 *
 *   node scripts/collect-bundles.mjs --target src-tauri/target --out <dir>
 *       [--names <platform>]
 *
 * With `--names`, also write `signed-names-<platform>.json`: for each file that
 * is to be signed, the name it was built under, which is the name its signature
 * records (scripts/sign-bundles.mjs).
 */
import fs from 'node:fs'
import path from 'node:path'
import { parseArgs } from 'node:util'

const { values } = parseArgs({
    options: {
        target: { type: 'string', default: 'src-tauri/target' },
        out: { type: 'string' },
        names: { type: 'string' },
    },
})

if (!values.out) throw new Error('--out is required')

const version = JSON.parse(
    fs.readFileSync(new URL('../src-tauri/tauri.conf.json', import.meta.url), 'utf8')
).version

const BUNDLE = /(\.AppImage|\.deb|-setup\.exe|\.dmg|\.app\.tar\.gz)(\.sig)?$/

function* walk(dir) {
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
        const full = path.join(dir, entry.name)
        // An .app and an AppDir are directories of loose files; skip them.
        if (entry.isDirectory()) {
            if (!/\.(app|AppDir)$/.test(entry.name)) yield* walk(full)
        } else {
            yield full
        }
    }
}

/** Only files under a `bundle/` directory of this version. */
const found = [...walk(values.target)].filter((file) => {
    const parts = file.split(path.sep)
    const name = path.basename(file)
    return (
        parts.includes('bundle') &&
        BUNDLE.test(name) &&
        // The macOS updater archive carries no version in its name.
        (name.includes(version) || /\.app\.tar\.gz(\.sig)?$/.test(name))
    )
})

fs.mkdirSync(values.out, { recursive: true })
/** Served name to built name, of what the updater or the Console may check. */
const signable = {}

for (const file of found) {
    const built = path.basename(file)
    let name = built
    const mac = /^(.*?)\.app\.tar\.gz(\.sig)?$/.exec(name)
    if (mac) {
        const arch = file.includes('universal') ? 'universal' : process.arch
        name = `${mac[1]}_${version}_${arch}.app.tar.gz${mac[2] ?? ''}`
    }
    // The product name has a space; the served name may not.
    name = name.replaceAll(' ', '-')
    // Central serves letters, digits, _ + - and single dots only.
    if (!/^[A-Za-z0-9_+-]+(\.[A-Za-z0-9_+-]+)*$/.test(name)) {
        console.error(`Central will not serve this name: ${name}`)
        process.exit(1)
    }
    fs.copyFileSync(file, path.join(values.out, name))
    if (!/\.(sig|dmg)$/.test(name)) signable[name] = built
    console.log(name)
}

if (values.names) {
    fs.writeFileSync(
        path.join(values.out, `signed-names-${values.names}.json`),
        `${JSON.stringify(signable, null, 2)}\n`
    )
}

if (found.length === 0) {
    console.error(`No ${version} bundles under ${values.target}`)
    process.exit(1)
}
