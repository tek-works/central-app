/** A stored session whose profile is not cached: what to show, and how often to ask. */

export const PROFILE_RETRY_MS = 10_000

/**
 * `ready`: nothing to recover. `loading`: the first request is under way.
 * `unavailable`: a request failed; it stays so while retrying, so the screen
 * does not flicker back to a spinner.
 */
export type ProfileState = 'ready' | 'loading' | 'unavailable'

export function profileState(
    signedIn: boolean,
    hasUser: boolean,
    failures: number
): ProfileState {
    if (!signedIn || hasUser) return 'ready'
    return failures > 0 ? 'unavailable' : 'loading'
}
