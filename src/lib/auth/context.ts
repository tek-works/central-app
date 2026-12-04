import { createContext, useContext } from 'react'

import type { PendingLogin, User } from '../ipc/schemas'
import type { ProfileState } from './profile'

export type AuthContextValue = {
    /** False until the first `auth_status` reply. */
    ready: boolean
    user: User | null
    signedIn: boolean
    /** Whether a signed-in session has its profile yet. */
    profile: ProfileState
    /** Why the profile could not be fetched. */
    profileError: string | null
    retryingProfile: boolean
    retryProfile: () => void
    pending: PendingLogin | null
    starting: boolean
    /** Why the last sign-in ended without a session. */
    failure: string | null
    /** A problem with the attempt in progress; polling continues. */
    warning: string | null
    start: () => void
    cancel: () => void
    reopenBrowser: () => void
    dismissFailure: () => void
    signOut: () => void
}

export const AuthContext = createContext<AuthContextValue | null>(null)

export function useAuth(): AuthContextValue {
    const value = useContext(AuthContext)
    if (!value) throw new Error('useAuth needs AuthProvider')
    return value
}
