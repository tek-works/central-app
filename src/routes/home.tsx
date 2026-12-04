import { LogIn, Wrench } from 'lucide-react'
import { Link } from 'react-router'

import { RestartButton } from '~/components/restart-button'
import { SiteButton } from '~/components/site-button'
import { Button, EmptyState, Page, Row, Section } from '~/components/ui'
import { useMe } from '~/lib/account/queries'
import { useAppInfo } from '~/lib/app-info'
import { useAuth } from '~/lib/auth/context'
import { formatCents } from '~/lib/format'
import { disabledText } from '~/lib/tools/describe'
import { useInstalledTools } from '~/lib/tools/queries'
import { useUpdates } from '~/lib/update/context'

function Status() {
    const {
        signedIn,
        user,
        start,
        starting,
        ready,
        profile,
        retryingProfile,
        retryProfile,
    } = useAuth()
    const offline = profile === 'unavailable'
    const me = useMe()
    const info = useAppInfo().data
    const updates = useUpdates()
    const { status, installed } = updates

    const windows = info?.updateBehaviour === 'onRestart'
    const update = installed
        ? windows
            ? `Version ${installed} is downloaded. It installs when you restart.`
            : `Version ${installed} is ready. Restart to finish.`
        : updates.checking
          ? 'Checking for updates…'
          : status?.available
            ? `Version ${status.version} is available.`
            : status
              ? (status.reason ?? 'Up to date.')
              : updates.checkError
                ? 'The last update check failed.'
                : 'Updates not checked yet.'

    return (
        <Section title="Status">
            <Row
                label="Account"
                hint={
                    offline
                        ? 'Signed in. Your account could not be loaded.'
                        : signedIn
                          ? `Signed in as ${user?.name ?? user?.username ?? user?.email ?? 'member'}`
                          : 'Not signed in'
                }
            >
                {offline ? (
                    <Button busy={retryingProfile} onClick={retryProfile}>
                        Retry
                    </Button>
                ) : signedIn ? (
                    <Link
                        to="/account/profile"
                        className="text-xs font-semibold text-brand hover:underline"
                    >
                        View profile
                    </Link>
                ) : (
                    <Button
                        variant="primary"
                        icon={LogIn}
                        busy={starting}
                        disabled={!ready}
                        onClick={start}
                    >
                        Sign in
                    </Button>
                )}
            </Row>
            {signedIn && (
                <Row
                    label="Balance"
                    hint={
                        me.data
                            ? formatCents(me.data.balanceCents)
                            : me.isError || offline
                              ? 'Could not be loaded'
                              : 'Loading…'
                    }
                >
                    <SiteButton page="billing">Add funds</SiteButton>
                </Row>
            )}
            <Row label={`Version ${info?.version ?? ''}`} hint={update}>
                {installed ? (
                    <RestartButton
                        label={windows ? 'Restart to install' : 'Restart now'}
                    />
                ) : (
                    <Link
                        to="/account/settings?tab=updates"
                        className="text-xs font-semibold text-brand hover:underline"
                    >
                        Update settings
                    </Link>
                )}
            </Row>
            <Row
                label="Server"
                hint={<span className="selectable">{info?.apiBase}</span>}
            >
                <SiteButton page="home">Open website</SiteButton>
            </Row>
        </Section>
    )
}

function Tools() {
    const installed = useInstalledTools().data
    const tools = installed?.filter((tool) => tool.addonFor === null)
    const browse = (
        <Link to="/discover" className="text-xs font-semibold text-brand hover:underline">
            Discover tools
        </Link>
    )

    if (!tools) return null
    if (tools.length === 0) {
        return (
            <section className="flex flex-col gap-1.5">
                <h2 className="flex min-h-6 items-center text-[0.6875rem] tracking-[0.14em] text-fg-dim uppercase">
                    Tools
                </h2>
                <EmptyState icon={Wrench} title="No tools yet" action={browse}>
                    Tools you install appear here and in the sidebar.
                </EmptyState>
            </section>
        )
    }
    return (
        <Section title="Tools" actions={browse}>
            {tools.map((tool) => (
                <Row
                    key={tool.id}
                    label={tool.name}
                    hint={disabledText(tool) ?? tool.summary}
                >
                    <Link
                        to={`/tools/${tool.id}`}
                        className="text-xs font-semibold text-brand hover:underline"
                    >
                        Open
                    </Link>
                </Row>
            ))}
        </Section>
    )
}

export function Home() {
    const { user } = useAuth()
    const first = user?.name?.split(' ')[0] ?? user?.username

    return (
        <Page title={first ? `Welcome, ${first}` : 'Welcome to TekWorks Central'}>
            <Status />
            <Tools />
        </Page>
    )
}
