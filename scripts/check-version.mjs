#!/usr/bin/env node
/**
 * The version is written in three places and must agree; with `--tag vX.Y.Z`
 * the tag must agree too. A manifest naming a version the binary does not
 * report would be offered to every installed app forever. Prints the version.
 */
import fs from 'node:fs'

const read = (file) => fs.readFileSync(new URL(`../${file}`, import.meta.url), 'utf8')

const versions = {
    'package.json': JSON.parse(read('package.json')).version,
    'src-tauri/tauri.conf.json': JSON.parse(read('src-tauri/tauri.conf.json')).version,
    'src-tauri/Cargo.toml': /\[workspace\.package\][^[]*?\nversion = "([^"]+)"/.exec(
        read('src-tauri/Cargo.toml')
    )?.[1],
}

const at = process.argv.indexOf('--tag')
if (at >= 0) versions.tag = (process.argv[at + 1] ?? '').replace(/^v/, '')

if (new Set(Object.values(versions)).size !== 1) {
    console.error('Versions disagree:', versions)
    process.exit(1)
}

console.log(versions['package.json'])
