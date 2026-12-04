import { useMutation, useQuery } from '@tanstack/react-query'
import { useState } from 'react'

import { ConsentDialog } from '~/components/consent-dialog'
import {
    Badge,
    Button,
    ConfirmButton,
    Loading,
    Notice,
    Row,
    Section,
    Segmented,
} from '~/components/ui'
import { useAuth } from '~/lib/auth/context'
import { describeCoverage, RETENTION_CHOICES } from '~/lib/data/describe'
import { useOverview, useOverviewAction } from '~/lib/data/queries'
import { formatDate, formatDateTime } from '~/lib/format'
import { messageOf } from '~/lib/ipc'
import { ipc } from '~/lib/ipc/commands'
import type { Overview, ToolData } from '~/lib/ipc/schemas'

type Action = ReturnType<typeof useOverviewAction>

const count = (n: number) => `${n.toLocaleString()} ${n === 1 ? 'record' : 'records'}`

function WebSync({
    tool,
    overview,
    action,
    onReview,
    reviewing,
}: {
    tool: ToolData
    overview: Overview
    action: Action
    onReview: () => void
    reviewing: boolean
}) {
    const { sync } = tool
    const names = new Map(tool.dataTypes.map((type) => [type.id, type.name]))

    if (!tool.webSupport) {
        return (
            <Row
                label="Web sync"
                hint="This tool does not support the web. Its data stays on this computer."
            />
        )
    }
    if (!overview.accountId) {
        return (
            <Row
                label="Web sync"
                hint="Sign in to manage it. Nothing is sent while signed out."
            />
        )
    }

    const unavailable = overview.web === 'unavailable'
    const status =
        sync.status === 'on'
            ? [
                  sync.consentedAt && `On since ${formatDate(sync.consentedAt)}`,
                  sync.queued ? `${sync.queued} waiting to be sent` : 'up to date',
              ]
                  .filter(Boolean)
                  .join(' · ')
            : (sync.reason ?? 'Off. Nothing from this tool leaves this computer.')

    return (
        <>
            <Row
                label={
                    <span className="flex items-center gap-2">
                        Web sync
                        {sync.status === 'on' && <Badge tone="brand">On</Badge>}
                        {sync.status === 'needsConsent' && (
                            <Badge tone="warning">Needs your consent</Badge>
                        )}
                    </span>
                }
                hint={
                    unavailable
                        ? `${status} Web sync is not available right now.`
                        : status
                }
            >
                {tool.installed && (
                    <Button
                        variant={sync.status === 'needsConsent' ? 'primary' : 'secondary'}
                        busy={reviewing}
                        onClick={onReview}
                    >
                        {sync.status === 'on'
                            ? 'Change…'
                            : sync.status === 'needsConsent'
                              ? 'Review…'
                              : 'Turn on…'}
                    </Button>
                )}
                {(sync.status === 'on' || sync.status === 'needsConsent') && (
                    <Button
                        disabled={action.isPending}
                        onClick={() =>
                            action.mutate(() => ipc.syncTurnOff(tool.id, null))
                        }
                    >
                        Turn off
                    </Button>
                )}
            </Row>
            {sync.enabled.map((id) => (
                <Row key={id} label={`Shared: ${names.get(id) ?? id}`}>
                    <Button
                        variant="ghost"
                        disabled={action.isPending}
                        aria-label={`Stop sharing ${names.get(id) ?? id}`}
                        onClick={() => action.mutate(() => ipc.syncTurnOff(tool.id, id))}
                    >
                        Stop sharing
                    </Button>
                </Row>
            ))}
            {sync.heartbeat === 'paused' && (
                <Row
                    label="Silent-tool alert is off"
                    hint="Signing out turned it off. Turn it on to be told when this tool stops reporting."
                >
                    <Button
                        disabled={action.isPending}
                        onClick={() =>
                            action.mutate(() => ipc.syncResumeHeartbeat(tool.id))
                        }
                    >
                        Turn on
                    </Button>
                </Row>
            )}
            {sync.pendingOff && (
                <Row
                    label="TekWorks has not been told yet"
                    hint="Sending has stopped here. The app keeps trying to update the website."
                />
            )}
        </>
    )
}

function Tool({
    tool,
    overview,
    action,
    onReview,
    reviewing,
}: {
    tool: ToolData
    overview: Overview
    action: Action
    onReview: () => void
    reviewing: boolean
}) {
    const choices = [...new Set([...RETENTION_CHOICES, tool.retentionDays])].sort(
        (a, b) => a - b
    )

    return (
        <Section
            title={tool.name}
            actions={
                <>
                    {tool.sample && <Badge tone="warning">Development sample</Badge>}
                    {!tool.installed && <Badge>Not installed</Badge>}
                </>
            }
        >
            <Row
                label="Stored on this computer"
                hint={
                    <>
                        {count(tool.recordCount)}
                        {tool.oldestAt && `, oldest ${formatDateTime(tool.oldestAt)}`}
                        {tool.dataTypes.map((type) => (
                            <span key={type.id} className="block">
                                <span className="text-fg-muted">{type.name}</span>
                                {type.localCount !== null &&
                                    ` (${type.localCount})`}: {type.description}
                                {!type.syncable && ' Never leaves this computer.'}
                            </span>
                        ))}
                    </>
                }
            />
            <Row label="Keep history">
                <Segmented
                    label={`Keep history of ${tool.name}`}
                    value={String(tool.retentionDays)}
                    options={choices.map((days) => ({
                        value: String(days),
                        label: days === 365 ? '1 year' : `${days} days`,
                    }))}
                    onChange={(days) =>
                        action.mutate(() => ipc.dataSetRetention(tool.id, Number(days)))
                    }
                />
            </Row>
            <Row label="Last 24 hours" hint={describeCoverage(tool.coverage)} />
            <WebSync
                tool={tool}
                overview={overview}
                action={action}
                onReview={onReview}
                reviewing={reviewing}
            />
            <Row
                label="Delete"
                hint={
                    tool.sync.webRecordCount
                        ? `The web copy had ${count(tool.sync.webRecordCount)} when last checked.`
                        : undefined
                }
            >
                <ConfirmButton
                    confirmLabel="Click again to delete"
                    disabled={action.isPending}
                    onConfirm={() => action.mutate(() => ipc.dataDeleteLocal(tool.id))}
                >
                    Delete local data
                </ConfirmButton>
                {overview.accountId && tool.sync.hasWebCopy && (
                    <ConfirmButton
                        confirmLabel="Click again to delete"
                        disabled={action.isPending}
                        onConfirm={() => action.mutate(() => ipc.dataDeleteWeb(tool.id))}
                    >
                        Delete web copy
                    </ConfirmButton>
                )}
            </Row>
            {tool.sample && tool.installed && (
                <Row
                    label="Try it"
                    hint="Development builds only. The values are made up."
                >
                    <Button
                        onClick={() =>
                            void ipc
                                .devSampleRun(tool.id, false)
                                .then(() => action.mutate(ipc.dataOverview))
                        }
                    >
                        Write readings
                    </Button>
                    <Button
                        onClick={() =>
                            void ipc
                                .devSampleRun(tool.id, true)
                                .then(() => action.mutate(ipc.dataOverview))
                        }
                    >
                        Raise an alert
                    </Button>
                </Row>
            )}
        </Section>
    )
}

export function DataSync() {
    const { user } = useAuth()
    const overview = useOverview()
    const action = useOverviewAction()
    const data = overview.data

    // Ask the website what it holds, once per visit and per account.
    const account = data?.accountId ?? null
    useQuery({
        queryKey: ['data', 'refresh', account],
        queryFn: () => ipc.syncRefresh(),
        enabled: !!account,
        gcTime: 0,
    })

    const prompt = useMutation({ mutationFn: ipc.syncConsentPrompt })
    const accept = useMutation({
        mutationFn: ipc.syncConsentAccept,
        onSuccess: (next) => {
            prompt.reset()
            action.mutate(() => Promise.resolve(next))
        },
    })
    const [reviewing, setReviewing] = useState<string | null>(null)

    if (!data) {
        return overview.error ? (
            <Notice tone="danger">{messageOf(overview.error)}</Notice>
        ) : (
            <Loading />
        )
    }

    // A prompt for another account than the one signed in now is void.
    const asked = prompt.data?.accountId === data.accountId ? prompt.data : undefined
    const error = action.error ?? prompt.error

    return (
        <>
            {error && <Notice tone="danger">{messageOf(error)}</Notice>}
            <Section title="Your data">
                <Row
                    label="Everything is kept on this computer"
                    hint={`Nothing is sent to TekWorks unless you turn on web sync for a tool and choose what it may send. This computer: ${data.deviceName}.`}
                />
            </Section>
            {data.tools.length === 0 && (
                <Section>
                    <Row
                        label="No tools yet"
                        hint="What each tool stores will be listed here."
                    />
                </Section>
            )}
            {data.tools.map((tool) => (
                <Tool
                    key={tool.id}
                    tool={tool}
                    overview={data}
                    action={action}
                    reviewing={prompt.isPending && reviewing === tool.id}
                    onReview={() => {
                        setReviewing(tool.id)
                        accept.reset()
                        prompt.mutate(tool.id)
                    }}
                />
            ))}
            {asked && (
                <ConsentDialog
                    prompt={asked}
                    account={user?.email ?? user?.username ?? user?.name ?? 'signed in'}
                    busy={accept.isPending}
                    error={accept.error}
                    onCancel={() => prompt.reset()}
                    onAccept={(enabled) =>
                        accept.mutate({
                            toolId: asked.toolId,
                            declarationVersion: asked.declarationVersion,
                            accountId: asked.accountId,
                            enabled,
                        })
                    }
                />
            )}
        </>
    )
}
