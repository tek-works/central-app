/**
 * The device-grant polling loop (RFC 8628): waits `interval` seconds between
 * polls, backs off by 5s on `slowDown`, gives up at `expiresIn`, and can be
 * woken early by a deep link. Never runs two polls at once.
 */
import type { LoginPoll } from '../ipc/schemas'

export type LoginOutcome = 'complete' | 'denied' | 'expired'

export type PollerOptions = {
    poll: () => Promise<LoginPoll>
    intervalSeconds: number
    expiresInSeconds: number
    onDone: (outcome: LoginOutcome) => void
    /** A failed poll (message) or a good one after it (null). Polling goes on. */
    onError: (error: unknown) => void
}

export type Poller = { pollNow: () => void; stop: () => void }

export const SLOW_DOWN_STEP_SECONDS = 5

export function startPoller(options: PollerOptions): Poller {
    let interval = Math.max(1, options.intervalSeconds)
    const deadline = Date.now() + options.expiresInSeconds * 1000
    let timer: ReturnType<typeof setTimeout> | undefined
    let inFlight = false
    let wake = false
    let stopped = false
    let done = false

    const finish = (outcome: LoginOutcome) => {
        if (done) return
        done = true
        stopped = true
        clearTimeout(timer)
        options.onDone(outcome)
    }

    const schedule = () => {
        clearTimeout(timer)
        if (!stopped) timer = setTimeout(() => void tick(), interval * 1000)
    }

    const tick = async () => {
        if (stopped || inFlight) return
        if (Date.now() >= deadline) return finish('expired')
        inFlight = true
        clearTimeout(timer)
        try {
            const { status } = await options.poll()
            // A final answer counts even if `stop` raced it: the sign-in happened.
            if (status === 'complete' || status === 'denied' || status === 'expired') {
                finish(status)
                return
            }
            if (status === 'slowDown') interval += SLOW_DOWN_STEP_SECONDS
            if (!stopped) options.onError(null)
        } catch (err) {
            // Reported even if stopped: Rust drops a refused attempt (and says so
            // by event) before the failing poll returns.
            options.onError(err)
        } finally {
            inFlight = false
        }
        if (wake) {
            wake = false
            void tick()
        } else {
            schedule()
        }
    }

    schedule()

    return {
        pollNow: () => {
            if (inFlight) wake = true
            else void tick()
        },
        stop: () => {
            stopped = true
            clearTimeout(timer)
        },
    }
}
