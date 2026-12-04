import { CloudOff, RefreshCw } from 'lucide-react'

import { useAuth } from '~/lib/auth/context'
import { Button, EmptyState } from './ui'

/** Signed in, but the account cannot be fetched. It also retries by itself. */
export function ProfileUnavailable() {
    const { profileError, retryingProfile, retryProfile, signOut } = useAuth()

    return (
        <EmptyState
            icon={CloudOff}
            title="Your account could not be loaded"
            action={
                <div className="flex gap-2">
                    <Button
                        variant="primary"
                        icon={RefreshCw}
                        busy={retryingProfile}
                        onClick={retryProfile}
                    >
                        Retry
                    </Button>
                    <Button onClick={signOut}>Sign out</Button>
                </div>
            }
        >
            {profileError ?? 'Could not reach TekWorks.'} You are still signed in, and the
            app keeps trying.
        </EmptyState>
    )
}
