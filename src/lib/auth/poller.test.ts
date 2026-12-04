import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import type { LoginPoll } from '../ipc/schemas'
import { startPoller } from './poller'

const reply = (status: LoginPoll['status']): LoginPoll => ({ status, user: null })

function setup(replies: LoginPoll['status'][], expiresInSeconds = 600) {
    const poll = vi.fn(() => Promise.resolve(reply(replies.shift() ?? 'pending')))
    const onDone = vi.fn()
    const onError = vi.fn()
    const poller = startPoller({
        poll,
        intervalSeconds: 5,
        expiresInSeconds,
        onDone,
        onError,
    })
    return { poll, onDone, onError, poller }
}

const seconds = (n: number) => vi.advanceTimersByTimeAsync(n * 1000)

describe('login poller', () => {
    beforeEach(() => void vi.useFakeTimers())
    afterEach(() => void vi.useRealTimers())

    it('waits one interval before the first poll and stops when complete', async () => {
        const { poll, onDone } = setup(['pending', 'complete'])
        await seconds(4)
        expect(poll).not.toHaveBeenCalled()
        await seconds(6)
        expect(onDone).toHaveBeenCalledExactlyOnceWith('complete')
        await seconds(60)
        expect(poll).toHaveBeenCalledTimes(2)
    })

    it('adds five seconds on slowDown', async () => {
        const { poll } = setup(['slowDown'])
        await seconds(5)
        expect(poll).toHaveBeenCalledTimes(1)
        await seconds(9)
        expect(poll).toHaveBeenCalledTimes(1)
        await seconds(1)
        expect(poll).toHaveBeenCalledTimes(2)
    })

    it('polls at once when woken', async () => {
        const { poll, onDone, poller } = setup(['complete'])
        poller.pollNow()
        await seconds(0)
        expect(poll).toHaveBeenCalledTimes(1)
        expect(onDone).toHaveBeenCalledWith('complete')
    })

    it('never overlaps polls, and re-polls after a wake during one', async () => {
        let release: (value: LoginPoll) => void = () => {}
        const poll = vi.fn(
            () => new Promise<LoginPoll>((resolve) => void (release = resolve))
        )
        const poller = startPoller({
            poll,
            intervalSeconds: 5,
            expiresInSeconds: 600,
            onDone: vi.fn(),
            onError: vi.fn(),
        })
        await seconds(5)
        poller.pollNow()
        expect(poll).toHaveBeenCalledTimes(1)
        release(reply('pending'))
        await seconds(0)
        expect(poll).toHaveBeenCalledTimes(2)
        poller.stop()
    })

    it('keeps going after a failed poll', async () => {
        const poll = vi
            .fn<() => Promise<LoginPoll>>()
            .mockRejectedValueOnce(new Error('offline'))
            .mockResolvedValue(reply('denied'))
        const onDone = vi.fn()
        const onError = vi.fn()
        startPoller({
            poll,
            intervalSeconds: 5,
            expiresInSeconds: 600,
            onDone,
            onError,
        })
        await seconds(10)
        expect(onError).toHaveBeenCalledOnce()
        expect(onDone).toHaveBeenCalledWith('denied')
    })

    it('still reports an error that arrives after stop', async () => {
        const onError = vi.fn()
        let fail: (error: Error) => void = () => {}
        const poller = startPoller({
            poll: () => new Promise<LoginPoll>((_, reject) => void (fail = reject)),
            intervalSeconds: 5,
            expiresInSeconds: 600,
            onDone: vi.fn(),
            onError,
        })
        await seconds(5)
        poller.stop()
        fail(new Error('refused'))
        await seconds(0)
        expect(onError).toHaveBeenCalledOnce()
    })

    it('expires on its own and does nothing after stop', async () => {
        const expiring = setup([], 12)
        await seconds(15)
        expect(expiring.onDone).toHaveBeenCalledWith('expired')

        const stopped = setup([])
        stopped.poller.stop()
        await seconds(60)
        expect(stopped.poll).not.toHaveBeenCalled()
    })
})
