import { Link } from 'react-router'

import { Loading, Notice, Row, Section, Switch } from '~/components/ui'
import { useOverview, useOverviewAction } from '~/lib/data/queries'
import { messageOf } from '~/lib/ipc'
import { ipc } from '~/lib/ipc/commands'

export function NotificationSettings() {
    const overview = useOverview()
    const action = useOverviewAction()
    const data = overview.data
    const error = action.error ?? overview.error

    if (!data) {
        return error ? <Notice tone="danger">{messageOf(error)}</Notice> : <Loading />
    }

    return (
        <>
            {error && <Notice tone="danger">{messageOf(error)}</Notice>}
            <Section title="Delivery">
                <Row
                    label="Local alerts only run while TekWorks Central is running"
                    hint="They work signed out and with web sync off. To keep them running, see the background options."
                >
                    <Link
                        to="/account/settings?tab=general"
                        className="text-xs font-semibold text-brand hover:underline"
                    >
                        Background options
                    </Link>
                </Row>
            </Section>
            <Section title="Pop-ups">
                {data.tools.map((tool) => (
                    <Row
                        key={tool.id}
                        label={tool.name}
                        hint={
                            tool.muted
                                ? 'Muted: alerts are listed without a pop-up.'
                                : 'This tool decides what it alerts on.'
                        }
                    >
                        <Switch
                            label={`Pop-ups from ${tool.name}`}
                            checked={!tool.muted}
                            disabled={action.isPending}
                            onChange={(on) =>
                                action.mutate(() =>
                                    ipc.notificationsSetMuted(tool.id, !on)
                                )
                            }
                        />
                    </Row>
                ))}
                <Row
                    label="TekWorks website"
                    hint="Tickets, billing, renewals and account notices, while signed in. Email preferences are set on the website."
                >
                    <Switch
                        label="Pop-ups from the TekWorks website"
                        checked={!data.webMuted}
                        disabled={action.isPending}
                        onChange={(on) =>
                            action.mutate(() => ipc.notificationsSetMuted(null, !on))
                        }
                    />
                </Row>
            </Section>
        </>
    )
}
