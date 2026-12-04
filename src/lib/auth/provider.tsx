import { useQuery, useQueryClient } from '@tanstack/react-query'
import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react'

import { messageOf } from '../ipc'
import { events, ipc } from '../ipc/commands'
import type { AuthStatus } from '../ipc/schemas'
import { AuthContext, type AuthContextValue } from './context'
import { startPoller, type LoginOutcome, type Poller } from './poller'
import { PROFILE_RETRY_MS, profileState } from './profile'

const KEY = ['auth']
const SIGNED_OUT: AuthStatus = { signedIn: false, pending: null, user: null }

const FAILURES: Record<Exclude<LoginOutcome, 'complete'>, string> = {
    denied: 'The request was denied in the browser.',
    expired: 'The code expired before it was approved.',
}

export function AuthProvider({ children }: { children: ReactNode }) {
    const client = useQueryClient()
    const query = useQuery({
        queryKey: KEY,
        queryFn: ipc.authStatus,
        staleTime: Infinity,
    })
    const [starting, setStarting] = useState(false)
    const [failure, setFailure] = useState<string | null>(null)
    const [warning, setWarning] = useState<string | null>(null)
    const poller = useRef<Poller | null>(null)
    // Bumped by cancel and start, so a stale attempt's answer is ignored.
    const attempt = useRef(0)

    const status = query.data ?? SIGNED_OUT
    const { signedIn, pending, user } = status
    const waiting = signedIn ? null : pending
    const code = waiting?.userCode
    const interval = waiting?.interval
    const expiresIn = waiting?.expiresIn

    useEffect(
        () => events.authChanged((next) => client.setQueryData(KEY, next)),
        [client]
    )

    // `account_me` makes Rust cache the profile; then `auth_status` has it.
    const missing = signedIn && !user
    const recovery = useQuery({
        queryKey: ['profile-recovery'],
        queryFn: async () => {
            try {
                await ipc.accountMe()
                return null
            } finally {
                // A refused session shows up here too.
                void client.invalidateQueries({ queryKey: KEY, exact: true })
            }
        },
        enabled: missing,
        refetchInterval: PROFILE_RETRY_MS,
        refetchIntervalInBackground: true,
        gcTime: 0,
        staleTime: 0,
    })
    const profile = profileState(signedIn, !!user, recovery.errorUpdateCount)
    const profileError = recovery.errorUpdateCount ? messageOf(recovery.error) : null
    const retryingProfile = recovery.isFetching
    const refetchProfile = recovery.refetch
    const retryProfile = useCallback(() => void refetchProfile(), [refetchProfile])

    useEffect(
        () => events.deepLink(() => poller.current?.pollNow()),
        // The ref is read when the link arrives.
        []
    )

    useEffect(() => {
        if (code === undefined || interval === undefined || expiresIn === undefined)
            return
        const mine = attempt.current
        const current = startPoller({
            poll: ipc.authLoginPoll,
            intervalSeconds: interval,
            expiresInSeconds: expiresIn,
            onError: (err) => {
                if (mine !== attempt.current) return
                // No longer pending means the error ended the attempt.
                const over = !client.getQueryData<AuthStatus>(KEY)?.pending
                if (err && over) setFailure(messageOf(err))
                else setWarning(err ? messageOf(err) : null)
            },
            onDone: (outcome) => {
                if (mine !== attempt.current) return
                setWarning(null)
                if (outcome !== 'complete') {
                    setFailure(FAILURES[outcome])
                    // Rust may still hold the attempt (a locally detected expiry).
                    void ipc.authLoginCancel().catch(() => {})
                    client.setQueryData<AuthStatus>(KEY, SIGNED_OUT)
                }
                void client.invalidateQueries({ queryKey: KEY })
            },
        })
        poller.current = current
        return () => {
            current.stop()
            if (poller.current === current) poller.current = null
        }
    }, [code, interval, expiresIn, client])

    // Account data belongs to one session and must not outlive it.
    useEffect(() => {
        if (query.data && !query.data.signedIn) {
            client.removeQueries({ queryKey: ['account'] })
        }
    }, [query.data, client])

    const start = useCallback(() => {
        const mine = ++attempt.current
        setFailure(null)
        setWarning(null)
        setStarting(true)
        ipc.authLoginStart()
            .then((next) => {
                if (mine !== attempt.current) {
                    // Cancelled while starting.
                    return ipc.authLoginCancel().then(() => {})
                }
                client.setQueryData<AuthStatus>(KEY, { ...SIGNED_OUT, pending: next })
            })
            .catch((err: unknown) => {
                if (mine === attempt.current) setFailure(messageOf(err))
            })
            .finally(() => setStarting(false))
    }, [client])

    const cancel = useCallback(() => {
        attempt.current += 1
        poller.current?.stop()
        setStarting(false)
        setWarning(null)
        client.setQueryData<AuthStatus>(KEY, SIGNED_OUT)
        void ipc.authLoginCancel().catch((err: unknown) => setFailure(messageOf(err)))
    }, [client])

    const reopenBrowser = useCallback(() => {
        void ipc
            .authOpenVerification()
            .catch((err: unknown) => setWarning(messageOf(err)))
    }, [])

    const signOut = useCallback(() => {
        ipc.authLogout()
            .then(() => client.setQueryData<AuthStatus>(KEY, SIGNED_OUT))
            .catch((err: unknown) => {
                setFailure(messageOf(err))
                return client.invalidateQueries({ queryKey: KEY })
            })
    }, [client])

    const dismissFailure = useCallback(() => setFailure(null), [])

    const value = useMemo<AuthContextValue>(
        () => ({
            ready: !query.isPending,
            user,
            signedIn,
            profile,
            profileError,
            retryingProfile,
            retryProfile,
            pending: waiting,
            starting,
            failure,
            warning,
            start,
            cancel,
            reopenBrowser,
            dismissFailure,
            signOut,
        }),
        [
            query.isPending,
            user,
            signedIn,
            profile,
            profileError,
            retryingProfile,
            retryProfile,
            waiting,
            starting,
            failure,
            warning,
            start,
            cancel,
            reopenBrowser,
            dismissFailure,
            signOut,
        ]
    )

    return <AuthContext.Provider value={value}>{children}</AuthContext.Provider>
}
