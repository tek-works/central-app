import { Lock, LogIn } from 'lucide-react'
import type { ReactNode } from 'react'

import { useAuth } from '~/lib/auth/context'
import { ProfileUnavailable } from './profile-unavailable'
import { Button, EmptyState, Loading, Page } from './ui'

export function RequireAuth({ title, children }: { title: string; children: ReactNode }) {
    const { ready, signedIn, profile, start, starting } = useAuth()

    if (signedIn && profile === 'ready') return children

    if (signedIn) {
        return (
            <Page title={title}>
                {profile === 'loading' ? <Loading /> : <ProfileUnavailable />}
            </Page>
        )
    }

    return (
        <Page title={title}>
            {ready ? (
                <EmptyState
                    icon={Lock}
                    title={`Sign in to see your ${title.toLowerCase()}`}
                    action={
                        <Button
                            variant="primary"
                            icon={LogIn}
                            busy={starting}
                            onClick={start}
                        >
                            Sign in
                        </Button>
                    }
                >
                    You sign in through your browser. Your password is never typed into
                    this app.
                </EmptyState>
            ) : (
                <Loading />
            )}
        </Page>
    )
}
