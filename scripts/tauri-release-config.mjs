#!/usr/bin/env node
/**
 * Print the extra `tauri build --config` for a release: make signed updater
 * artifacts. Not in tauri.conf.json, because with it on a build without the
 * private key fails.
 */
import fs from 'node:fs'

const pubkey = (
    process.env.TEKWORKS_UPDATER_PUBKEY ||
    fs.readFileSync(new URL('../src-tauri/updater.pub', import.meta.url), 'utf8')
).trim()

console.log(
    JSON.stringify({
        bundle: { createUpdaterArtifacts: true },
        plugins: { updater: { pubkey } },
    })
)
