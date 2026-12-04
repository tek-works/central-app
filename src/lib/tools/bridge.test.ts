import { describe, expect, it, vi } from 'vitest'

import { IpcError } from '../ipc/error'
import { checkJson, createBridge, LIMITS, TOOL_METHODS } from './bridge'

function setup(call = vi.fn((..._args: unknown[]) => Promise.resolve<unknown>('done'))) {
    const peer = { postMessage: vi.fn() }
    const bridge = createBridge({ peer, sessionId: 'session-a', call })
    const send = (data: unknown, over: { source?: unknown; origin?: string } = {}) =>
        bridge.receive({ source: peer, origin: 'null', ...over, data })
    const replies = () => peer.postMessage.mock.calls.map((c) => c[0] as unknown)
    return { peer, bridge, call, send, replies }
}

const settle = () => new Promise((resolve) => setTimeout(resolve, 0))
const request = (over: Record<string, unknown> = {}) => ({
    tw: 1,
    id: 'r1',
    method: 'storage.kv.get',
    params: { key: 'a' },
    ...over,
})
const failure = (code: string) =>
    expect.objectContaining({
        tw: 1,
        ok: false,
        error: expect.objectContaining({ code }) as unknown,
    }) as unknown

describe('tool bridge', () => {
    it('forwards a good request and answers the same id', async () => {
        const { send, call, peer } = setup()
        send(request())
        await settle()
        expect(call).toHaveBeenCalledExactlyOnceWith('session-a', 'storage.kv.get', {
            key: 'a',
        })
        expect(peer.postMessage).toHaveBeenCalledExactlyOnceWith(
            { tw: 1, id: 'r1', ok: true, result: 'done' },
            '*'
        )
    })

    it('accepts a number id and absent params', async () => {
        const { send, call, replies } = setup(vi.fn(() => Promise.resolve(undefined)))
        send({ tw: 1, id: 7, method: 'app.info' })
        await settle()
        expect(call).toHaveBeenCalledWith('session-a', 'app.info', null)
        expect(replies()).toEqual([{ tw: 1, id: 7, ok: true, result: null }])
    })

    it('ignores every other sender', async () => {
        const { send, call, peer } = setup()
        const other = { postMessage: vi.fn() }
        send(request(), { source: other })
        send(request(), { source: null })
        send(request(), { origin: 'https://example.com' })
        send(request(), { origin: 'tauri://localhost' })
        await settle()
        expect(call).not.toHaveBeenCalled()
        expect(peer.postMessage).not.toHaveBeenCalled()
        expect(other.postMessage).not.toHaveBeenCalled()
    })

    it('ignores what is not a request, without a reply', async () => {
        const { send, call, peer } = setup()
        for (const data of [
            null,
            undefined,
            'tool_call',
            42,
            [],
            [request()],
            new Map([['tw', 1]]),
            {},
            request({ tw: 2 }),
            request({ tw: '1' }),
            request({ id: undefined }),
            request({ id: '' }),
            request({ id: {} }),
            request({ id: Number.NaN }),
            request({ id: 'x'.repeat(LIMITS.idLength + 1) }),
            request({ method: undefined }),
            request({ method: ['app.info'] }),
        ]) {
            send(data)
        }
        await settle()
        expect(call).not.toHaveBeenCalled()
        expect(peer.postMessage).not.toHaveBeenCalled()
    })

    it('never passes on a method outside the list', async () => {
        const { send, call, replies } = setup()
        const bad = [
            'tool_call',
            'auth_logout',
            'tool_uninstall',
            'sync_consent_accept',
            'plugin:opener|open_url',
            'plugin:event|emit',
            '__proto__',
            'constructor',
            'toString',
            'app.info ',
            'APP.INFO',
        ]
        bad.forEach((method, id) => send(request({ id, method })))
        await settle()
        expect(call).not.toHaveBeenCalled()
        expect(replies()).toHaveLength(bad.length)
        for (const reply of replies()) expect(reply).toEqual(failure('invalid_request'))
        for (const method of TOOL_METHODS) expect(method).not.toContain('_')
    })

    it('takes the session from the host, whatever the message says', async () => {
        const { send, call } = setup()
        send(
            request({
                sessionId: 'session-b',
                toolId: 'other-tool',
                params: { sessionId: 'session-b' },
            })
        )
        await settle()
        // Params are the tool's own data; the session argument is not.
        expect(call).toHaveBeenCalledExactlyOnceWith('session-a', 'storage.kv.get', {
            sessionId: 'session-b',
        })
    })

    it('refuses params that are not a plain JSON object', async () => {
        const { send, call, replies } = setup()
        const cycle: Record<string, unknown> = {}
        cycle.self = cycle
        const bad: unknown[] = [
            'string',
            5,
            [1],
            new Map(),
            { v: new Uint8Array(4) },
            { v: new ArrayBuffer(4) },
            { v: new Date() },
            { v: 10n },
            { v: Number.POSITIVE_INFINITY },
            { v: () => 1 },
            cycle,
        ]
        bad.forEach((params, id) => send(request({ id, params })))
        await settle()
        expect(call).not.toHaveBeenCalled()
        expect(replies()).toHaveLength(bad.length)
        for (const reply of replies()) expect(reply).toEqual(failure('invalid_request'))
    })

    it('bounds the size of params', () => {
        expect(checkJson({ v: 'x'.repeat(LIMITS.size) })).toBe('tooLarge')
        expect(checkJson({ v: new Array(2 ** 31) })).toBe('tooLarge')
        const { send, call, replies } = setup()
        send(request({ params: { v: 'x'.repeat(LIMITS.size) } }))
        expect(call).not.toHaveBeenCalled()
        expect(replies()).toEqual([failure('limit')])
    })

    it('bounds the calls waiting, and frees the places as they finish', async () => {
        const answers: ((value: unknown) => void)[] = []
        const { send, call, replies } = setup(
            vi.fn(() => new Promise<unknown>((resolve) => answers.push(resolve)))
        )
        for (let id = 0; id <= LIMITS.inFlight; id++) send(request({ id }))
        expect(call).toHaveBeenCalledTimes(LIMITS.inFlight)
        expect(replies()).toEqual([failure('limit')])
        answers[0]?.(1)
        await settle()
        send(request({ id: 'again' }))
        expect(call).toHaveBeenCalledTimes(LIMITS.inFlight + 1)
    })

    it('reports a refusal by code, and hides anything unexpected', async () => {
        const call = vi
            .fn()
            .mockRejectedValueOnce(new IpcError('permission_denied', 'Not allowed.'))
            .mockRejectedValueOnce({ stack: '/home/someone/secret' })
        const { send, replies } = setup(call)
        send(request({ id: 1 }))
        send(request({ id: 2 }))
        await settle()
        expect(replies()).toEqual([
            {
                tw: 1,
                id: 1,
                ok: false,
                error: { code: 'permission_denied', message: 'Not allowed.' },
            },
            {
                tw: 1,
                id: 2,
                ok: false,
                error: { code: 'internal', message: 'Something went wrong.' },
            },
        ])
    })

    it('sends events, and nothing once closed', async () => {
        let answer: (value: unknown) => void = () => {}
        const { send, bridge, call, replies } = setup(
            vi.fn(() => new Promise<unknown>((resolve) => (answer = resolve)))
        )
        bridge.emit('visibility', { visible: true })
        send(request())
        bridge.close()
        answer('late')
        bridge.emit('theme', { theme: 'dark', scale: 1 })
        send(request({ id: 'after' }))
        await settle()
        expect(call).toHaveBeenCalledTimes(1)
        expect(replies()).toEqual([
            { tw: 1, event: 'visibility', data: { visible: true } },
        ])
    })
})
