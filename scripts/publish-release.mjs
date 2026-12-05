#!/usr/bin/env node
/**
 * Put a GitHub release's update files on Central and offer them on a channel.
 *
 *   node scripts/publish-release.mjs --tag vX.Y.Z --channel beta|stable
 *       [--repo owner/name] [--base https://central.example]
 *
 * CENTRAL_PUBLISH_TOKEN signs in. Central keeps a bundle only with a good
 * signature of the update key, so this holds nothing that could make one.
 *
 * `beta` writes latest-beta.json. `stable` writes latest.json, and
 * latest-beta.json too unless beta is already ahead.
 */
import { parseArgs } from 'node:util'

const PART = 16 * 1024 * 1024

const { values } = parseArgs({
    options: {
        tag: { type: 'string' },
        channel: { type: 'string', default: 'beta' },
        repo: { type: 'string' },
        base: { type: 'string' },
        // Where the release's files are, for testing.
        from: { type: 'string' },
    },
})

const fail = (message) => {
    console.error(message)
    process.exit(1)
}

const tag = values.tag ?? ''
if (!/^v\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?$/.test(tag)) fail(`Not a release tag: ${tag}`)
const version = tag.slice(1)
const channel = values.channel
if (!['beta', 'stable'].includes(channel)) fail(`Not a channel: ${channel}`)
if (channel === 'stable' && version.includes('-')) {
    fail('A pre-release goes to the beta channel only.')
}

const token = process.env.CENTRAL_PUBLISH_TOKEN
if (!token) fail('CENTRAL_PUBLISH_TOKEN is not set (docs/releasing.md).')

const base = new URL(
    values.base || process.env.TEKWORKS_API_BASE || 'https://central.tekworks.net'
)
const loopback = ['localhost', '127.0.0.1', '[::1]'].includes(base.hostname)
if (base.protocol !== 'https:' && !loopback) fail(`The base must be https: ${base}`)

const repo = values.repo || process.env.GITHUB_REPOSITORY || 'tek-works/central-app'
const from = values.from || `https://github.com/${repo}/releases/download/${tag}`

async function download(name) {
    const response = await fetch(`${from}/${name}`)
    if (!response.ok) fail(`${name}: the release answered ${response.status}.`)
    return Buffer.from(await response.arrayBuffer())
}

/** One request to Central, tried again if the network or the server fails. */
async function send(method, path, body, type) {
    for (let attempt = 1; ; attempt += 1) {
        let response
        try {
            response = await fetch(`${base.origin}/api/app/v1/updates/${path}`, {
                method,
                body,
                headers: { authorization: `Bearer ${token}`, 'content-type': type },
                redirect: 'error',
            })
        } catch (error) {
            if (attempt >= 3) fail(`${method} ${path}: ${error.message}`)
        }
        if (response && (response.status < 500 || attempt >= 3)) {
            const answer = await response.json().catch(() => null)
            return { ok: response.ok, status: response.status, error: answer?.error }
        }
        await new Promise((done) => setTimeout(done, attempt * 3000))
    }
}

const why = (answer) => answer.error?.message ?? `Central answered ${answer.status}.`

async function upload(name, signature) {
    const data = await download(name)
    for (let offset = 0; offset < data.length; offset += PART) {
        let answer = await send(
            'PUT',
            `${name}?offset=${offset}`,
            data.subarray(offset, offset + PART),
            'application/octet-stream'
        )
        // A part that arrived but whose answer was lost: carry on from there.
        if (answer.error?.code === 'offset') answer = { ok: true }
        if (!answer.ok) fail(`${name}: ${why(answer)}`)
    }
    const sealed = await send(
        'POST',
        name,
        JSON.stringify({ signature }),
        'application/json'
    )
    if (!sealed.ok) fail(`${name}: ${why(sealed)}`)
    console.log(`Uploaded ${name} (${data.length} bytes)`)
}

// The release's beta manifest names every bundle, stable release or not.
const text = (await download('latest-beta.json')).toString('utf8')
const manifest = JSON.parse(text)
if (manifest.version !== version) {
    fail(`The release's manifest is for ${manifest.version}, not ${version}.`)
}

const bundles = new Map()
for (const { url, signature } of Object.values(manifest.platforms)) {
    const name = new URL(url).pathname.split('/').pop()
    if (!/^TekWorks-Central_[A-Za-z0-9_+.-]+$/.test(name))
        fail(`Unexpected name: ${name}`)
    if (url !== `${base.origin}/api/app/v1/updates/${name}`) {
        fail(`The manifest points at ${url}, not at ${base.origin}.`)
    }
    bundles.set(name, signature)
}
for (const [name, signature] of bundles) await upload(name, signature)

const offer = (file) => send('PUT', file, text, 'application/json')

if (channel === 'stable') {
    const stable = await offer('latest.json')
    if (!stable.ok) fail(`latest.json: ${why(stable)}`)
    console.log(`Stable now offers ${version}`)
}

const beta = await offer('latest-beta.json')
if (beta.ok) console.log(`Beta now offers ${version}`)
else if (channel === 'stable' && beta.error?.code === 'older') console.log(why(beta))
else fail(`latest-beta.json: ${why(beta)}`)
