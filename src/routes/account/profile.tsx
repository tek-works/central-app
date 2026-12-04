import { LogOut, RefreshCw } from 'lucide-react'
import { useState } from 'react'

import { SiteButton } from '~/components/site-button'
import { Badge, Button, Notice, Page, Row, Section } from '~/components/ui'
import { useMe } from '~/lib/account/queries'
import { useAuth } from '~/lib/auth/context'
import { formatCents } from '~/lib/format'
import { messageOf } from '~/lib/ipc'
import type { User } from '~/lib/ipc/schemas'

const ROLES: Record<User['role'], string> = {
    ADMIN: 'Administrator',
    STAFF: 'Staff',
    CONTRIBUTOR: 'Contributor',
    SALES: 'Sales',
    USER: 'Member',
}

function Avatar({ user }: { user: User }) {
    const [broken, setBroken] = useState<string | null>(null)
    const initial = (user.name ?? user.username ?? user.email ?? '?').charAt(0)

    if (user.avatar && broken !== user.avatar) {
        return (
            <img
                src={user.avatar}
                alt=""
                referrerPolicy="no-referrer"
                onError={() => setBroken(user.avatar)}
                className="size-12 shrink-0 rounded-full border border-border object-cover"
            />
        )
    }
    return (
        <div
            aria-hidden
            className="flex size-12 shrink-0 items-center justify-center rounded-full bg-brand/15 font-display text-lg font-semibold text-brand uppercase"
        >
            {initial}
        </div>
    )
}

export function Profile() {
    const auth = useAuth()
    const me = useMe()
    // The cached session user shows while `account_me` loads or if it fails.
    const user = me.data?.user ?? auth.user
    if (!user) return null

    return (
        <Page
            title="Profile"
            actions={
                <>
                    <Button
                        icon={RefreshCw}
                        busy={me.isFetching}
                        onClick={() => void me.refetch()}
                    >
                        Refresh
                    </Button>
                    <SiteButton page="account">Manage on website</SiteButton>
                </>
            }
        >
            {me.error && <Notice tone="danger">{messageOf(me.error)}</Notice>}

            <Section>
                <div className="flex items-center gap-3 p-3">
                    <Avatar user={user} />
                    <div className="selectable min-w-0">
                        <div className="flex items-center gap-2">
                            <span className="truncate font-display text-base font-semibold">
                                {user.name ?? user.username ?? 'Unnamed member'}
                            </span>
                            <Badge tone={user.role === 'USER' ? 'muted' : 'brand'}>
                                {ROLES[user.role]}
                            </Badge>
                        </div>
                        <div className="truncate text-xs text-fg-dim">{user.email}</div>
                    </div>
                </div>
                <Row label="Username">
                    <span className="selectable text-fg-muted">
                        {user.username ?? '—'}
                    </span>
                </Row>
                <Row label="Email">
                    <span className="selectable text-fg-muted">{user.email ?? '—'}</span>
                </Row>
            </Section>

            <Section title="Balance">
                <div className="flex flex-wrap items-center gap-3 px-3 py-3">
                    <span className="mr-auto font-display text-2xl font-semibold tabular-nums">
                        {me.data ? formatCents(me.data.balanceCents) : '—'}
                    </span>
                    <SiteButton page="billing" variant="primary">
                        Add funds
                    </SiteButton>
                </div>
            </Section>

            <Section title="Session">
                <Row label="Sign out" hint="Removes this device's session.">
                    <Button variant="danger" icon={LogOut} onClick={auth.signOut}>
                        Sign out
                    </Button>
                </Row>
            </Section>
        </Page>
    )
}
