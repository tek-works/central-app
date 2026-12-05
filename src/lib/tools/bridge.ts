/**
 * The app's end of the postMessage bridge to one tool frame (docs/contract.md,
 * "What the UI does with a tool frame"). Everything arriving from a frame is
 * hostile until proven otherwise:
 *
 * - the sender is identified by its window, never by anything in the message;
 * - only the listed tool methods are passed on, always as the `method` argument
 *   of `tool_call`, never as a command name;
 * - only plain JSON of a bounded size gets through;
 * - the session id is the host's, so one frame cannot act for another.
 */

/** The functions a tool may call (docs/tools-contract.md, Sandbox). */
export const TOOL_METHODS: ReadonlySet<string> = new Set([
    'app.info',
    'storage.put',
    'storage.query',
    'storage.delete',
    'storage.kv.get',
    'storage.kv.set',
    'storage.kv.delete',
    'net.resolve',
    'net.tcpConnect',
    'net.tcpScan',
    'net.tcpScanCancel',
    'net.http',
    'alerts.raise',
    'monitors.set',
    'monitors.list',
    'monitors.remove',
    'files.save',
    'sync.status',
    'sync.request',
    'engine.status',
    'engine.call',
    'engine.restart',
    'engine.captureSetup',
    'hosted.list',
    'hosted.put',
    'hosted.delete',
    'hosted.results',
])

export const LIMITS = {
    /** Calls a frame may have waiting for an answer. */
    inFlight: 32,
    /** Characters of strings and keys, plus one per value, in `params`. */
    size: 16 * 1024 * 1024,
    depth: 32,
    idLength: 128,
} as const

export type AppEvent =
    'theme' | 'monitor-result' | 'scan-progress' | 'engine-event' | 'visibility'

type Id = string | number

export type Peer = {
    postMessage: (message: unknown, targetOrigin: string) => void
}

export type Incoming = { source: unknown; origin: string; data: unknown }

export type Bridge = {
    receive: (event: Incoming) => void
    emit: (event: AppEvent, data: unknown) => void
    /** After this nothing is read and nothing, late answers included, is sent. */
    close: () => void
}

function isPlainObject(value: unknown): value is Record<string, unknown> {
    if (typeof value !== 'object' || value === null) return false
    const proto: unknown = Object.getPrototypeOf(value)
    // A structured clone is made in this realm, so these are the only two.
    return proto === Object.prototype || proto === null
}

/** `ok`, or why the value may not be passed on. Cycles run out of depth. */
export function checkJson(value: unknown): 'ok' | 'invalid' | 'tooLarge' {
    let budget: number = LIMITS.size

    const walk = (node: unknown, depth: number): 'ok' | 'invalid' | 'tooLarge' => {
        budget -= typeof node === 'string' ? node.length + 1 : 1
        if (budget < 0) return 'tooLarge'
        if (node === null || node === undefined) return 'ok'
        if (typeof node === 'string' || typeof node === 'boolean') return 'ok'
        if (typeof node === 'number') return Number.isFinite(node) ? 'ok' : 'invalid'
        if (depth >= LIMITS.depth) return 'invalid'
        if (Array.isArray(node)) {
            // A sparse array costs nothing to send and a lot to walk.
            if (node.length > budget) return 'tooLarge'
            for (const item of node) {
                const result = walk(item, depth + 1)
                if (result !== 'ok') return result
            }
            return 'ok'
        }
        if (!isPlainObject(node)) return 'invalid'
        for (const key of Object.keys(node)) {
            budget -= key.length
            const result = walk(node[key], depth + 1)
            if (result !== 'ok') return result
        }
        return 'ok'
    }

    return walk(value, 0)
}

const validId = (id: unknown): id is Id =>
    (typeof id === 'string' && id.length > 0 && id.length <= LIMITS.idLength) ||
    (typeof id === 'number' && Number.isFinite(id))

function errorOf(err: unknown): { code: string; message: string } {
    if (
        err instanceof Error &&
        'code' in err &&
        typeof (err as { code: unknown }).code === 'string'
    ) {
        return { code: (err as { code: string }).code, message: err.message }
    }
    return { code: 'internal', message: 'Something went wrong.' }
}

export function createBridge({
    peer,
    sessionId,
    call,
}: {
    /** The frame's `contentWindow`. */
    peer: Peer
    sessionId: string
    call: (
        sessionId: string,
        method: string,
        params: Record<string, unknown> | null
    ) => Promise<unknown>
}): Bridge {
    let open = true
    let waiting = 0

    const post = (message: Record<string, unknown>) => {
        if (!open) return
        // The frame's origin is opaque, so no narrower target can be named.
        peer.postMessage({ tw: 1, ...message }, '*')
    }
    const fail = (id: Id, code: string, message: string) =>
        post({ id, ok: false, error: { code, message } })

    return {
        receive({ source, origin, data }) {
            if (!open || source !== peer) return
            // A sandboxed frame without `allow-same-origin` always says "null".
            if (origin !== 'null') return
            if (!isPlainObject(data) || data.tw !== 1) return
            const { id, method, params } = data
            if (!validId(id) || typeof method !== 'string') return

            if (!TOOL_METHODS.has(method)) {
                fail(id, 'invalid_request', 'Unknown method.')
                return
            }
            if (params !== undefined && params !== null && !isPlainObject(params)) {
                fail(id, 'invalid_request', 'params must be an object or null.')
                return
            }
            if (waiting >= LIMITS.inFlight) {
                fail(id, 'limit', 'Too many calls are waiting.')
                return
            }
            const checked = checkJson(params)
            if (checked !== 'ok') {
                if (checked === 'tooLarge') fail(id, 'limit', 'params are too large.')
                else fail(id, 'invalid_request', 'params must be plain JSON.')
                return
            }

            waiting += 1
            void call(sessionId, method, params ?? null)
                .then(
                    (result) => post({ id, ok: true, result: result ?? null }),
                    (err: unknown) => post({ id, ok: false, error: errorOf(err) })
                )
                .finally(() => {
                    waiting -= 1
                })
        },
        emit(event, data) {
            post({ event, data })
        },
        close() {
            open = false
        },
    }
}
