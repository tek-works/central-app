import { useQuery } from '@tanstack/react-query'
import { Bell, CheckCheck, ExternalLink, Settings } from 'lucide-react'
import { Link, useNavigate } from 'react-router'

import {
    Badge,
    Button,
    EmptyState,
    Loading,
    Notice,
    Page,
    Section,
    type Tone,
} from '~/components/ui'
import { useAuth } from '~/lib/auth/context'
import { useNotifications, useNotificationsAction } from '~/lib/data/queries'
import { formatDateTime } from '~/lib/format'
import { messageOf } from '~/lib/ipc'
import { ipc } from '~/lib/ipc/commands'
import type { Notification } from '~/lib/ipc/schemas'
import { useInstalledTools } from '~/lib/tools/queries'

const SEVERITY: Record<Notification['severity'], { tone: Tone; label: string }> = {
    info: { tone: 'muted', label: 'Info' },
    warning: { tone: 'warning', label: 'Warning' },
    critical: { tone: 'danger', label: 'Critical' },
}

function Item({
    item,
    onRead,
    onOpen,
}: {
    item: Notification
    onRead: () => void
    onOpen: () => void
}) {
    const { tone, label } = SEVERITY[item.severity]
    const tool = useInstalledTools().data?.find(
        (other) => other.id === item.toolId && other.addonFor === null
    )

    return (
        <article className="flex flex-wrap items-start gap-x-3 gap-y-1.5 px-3 py-2">
            <span
                aria-hidden
                className={`mt-1.5 size-1.5 shrink-0 rounded-full ${item.read ? 'bg-transparent' : 'bg-brand'}`}
            />
            <div className="min-w-48 flex-1">
                <div className="flex flex-wrap items-center gap-1.5">
                    <h2 className={item.read ? 'font-medium text-fg-muted' : ''}>
                        {item.title}
                    </h2>
                    {!item.read && <span className="sr-only">Unread</span>}
                    {item.severity !== 'info' && <Badge tone={tone}>{label}</Badge>}
                    {item.muted && <Badge>Muted</Badge>}
                </div>
                {item.body && (
                    <p className="selectable text-xs break-words text-fg-muted">
                        {item.body}
                    </p>
                )}
                <p className="text-xs text-fg-dim">
                    {formatDateTime(item.createdAt)} ·{' '}
                    {item.source === 'web'
                        ? 'TekWorks website'
                        : (item.toolName ?? 'TekWorks Central on this computer')}
                </p>
            </div>
            {tool && (
                <Link
                    to={`/tools/${tool.id}`}
                    onClick={onRead}
                    className="text-xs font-semibold text-brand hover:underline"
                >
                    Open tool
                </Link>
            )}
            {item.canOpen && (
                <Button icon={ExternalLink} onClick={onOpen}>
                    Open on website
                </Button>
            )}
            {!item.read && (
                <Button variant="ghost" onClick={onRead}>
                    Mark read
                </Button>
            )}
        </article>
    )
}

export function Notifications() {
    const navigate = useNavigate()
    const { signedIn, user } = useAuth()
    const list = useNotifications()
    const action = useNotificationsAction()

    // Ask the website now; the stored list shows meanwhile.
    const refresh = useQuery({
        queryKey: ['notifications-refresh', user?.id ?? null],
        queryFn: () => ipc.notificationsRefresh(),
        enabled: signedIn,
        gcTime: 0,
    })

    const items = list.data?.items
    const read = (ids: string[] | null) =>
        action.mutate(() => ipc.notificationsMarkRead(ids))
    const open = (item: Notification) => {
        void ipc
            .notificationsOpen(item.id)
            .then(() => read([item.id]))
            .catch((err: unknown) => console.error('[notifications]', messageOf(err)))
    }
    const error = list.error ?? action.error

    return (
        <Page
            title="Notifications"
            actions={
                <>
                    <Button
                        variant="ghost"
                        icon={CheckCheck}
                        disabled={!items?.some((item) => !item.read)}
                        onClick={() => read(null)}
                    >
                        Mark all read
                    </Button>
                    <Button
                        variant="ghost"
                        icon={Settings}
                        aria-label="Notification settings"
                        title="Notification settings"
                        onClick={() =>
                            void navigate('/account/settings?tab=notifications')
                        }
                    />
                </>
            }
        >
            {error && <Notice tone="danger">{messageOf(error)}</Notice>}
            {refresh.isError && (
                <Notice tone="warning">
                    Website notifications could not be fetched: {messageOf(refresh.error)}
                </Notice>
            )}
            {!signedIn && (
                <p className="text-xs text-fg-dim">
                    Showing alerts from this computer. Sign in to also see notices from
                    the website.
                </p>
            )}
            {!items ? (
                <Loading />
            ) : items.length === 0 ? (
                <EmptyState icon={Bell} title="Nothing yet">
                    Alerts from your tools appear here while TekWorks Central is running.
                </EmptyState>
            ) : (
                <Section>
                    {items.map((item) => (
                        <Item
                            key={item.id}
                            item={item}
                            onRead={() => read([item.id])}
                            onOpen={() => open(item)}
                        />
                    ))}
                </Section>
            )}
        </Page>
    )
}
