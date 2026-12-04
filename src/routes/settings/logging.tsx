import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Check, Copy, RefreshCw, ScrollText, Trash2 } from 'lucide-react'
import { useState } from 'react'

import {
    Badge,
    Button,
    ConfirmButton,
    EmptyState,
    Loading,
    Notice,
    Row,
    Section,
    Segmented,
    Switch,
    type Tone,
} from '~/components/ui'
import { formatDateTime } from '~/lib/format'
import { messageOf } from '~/lib/ipc'
import { ipc } from '~/lib/ipc/commands'
import type { LogEntry } from '~/lib/ipc/schemas'
import { useSettings } from '~/lib/settings/context'

const LIMIT = 500
const KEY = ['logs']

const TONE: Record<LogEntry['level'], Tone> = {
    info: 'muted',
    warn: 'warning',
    error: 'danger',
    security: 'brand',
}

const FILTERS = [
    { value: 'all', label: 'All' },
    { value: 'info', label: 'Info' },
    { value: 'warn', label: 'Warnings' },
    { value: 'error', label: 'Errors' },
    { value: 'security', label: 'Security' },
] as const

type Filter = (typeof FILTERS)[number]['value']

export function Logging() {
    const { settings, patch } = useSettings()
    const client = useQueryClient()
    const [filter, setFilter] = useState<Filter>('all')
    const [copied, setCopied] = useState(false)
    const logs = useQuery({
        queryKey: KEY,
        queryFn: () => ipc.logsRead(LIMIT),
        staleTime: 0,
    })
    const clear = useMutation({
        mutationFn: ipc.logsClear,
        onSuccess: () => client.invalidateQueries({ queryKey: KEY }),
    })

    const entries = (logs.data ?? []).filter(
        (entry) => filter === 'all' || entry.level === filter
    )
    const error = logs.error ?? clear.error

    const copy = () => {
        const text = entries
            .map((e) => `${e.time} ${e.level.toUpperCase()} ${e.message}`)
            .join('\n')
        navigator.clipboard.writeText(text).then(
            () => setCopied(true),
            () => setCopied(false)
        )
    }

    return (
        <>
            <Section title="Logging">
                <Row
                    label="Keep a log"
                    hint="Security entries are written even when this is off."
                >
                    <Switch
                        label="Keep a log"
                        checked={settings.logging}
                        onChange={(logging) => patch({ logging })}
                    />
                </Row>
            </Section>

            {error && <Notice tone="danger">{messageOf(error)}</Notice>}

            <div className="flex flex-wrap items-center gap-2">
                <Segmented
                    label="Filter by level"
                    value={filter}
                    options={FILTERS}
                    onChange={(next) => {
                        setFilter(next)
                        setCopied(false)
                    }}
                />
                <span className="mr-auto" />
                <Button
                    icon={RefreshCw}
                    busy={logs.isFetching}
                    onClick={() => {
                        setCopied(false)
                        void logs.refetch()
                    }}
                >
                    Refresh
                </Button>
                <Button
                    icon={copied ? Check : Copy}
                    disabled={entries.length === 0}
                    onClick={copy}
                >
                    {copied ? 'Copied' : 'Copy'}
                </Button>
                <ConfirmButton
                    icon={Trash2}
                    confirmLabel="Confirm clear"
                    disabled={!logs.data?.length}
                    onConfirm={() => clear.mutate()}
                >
                    Clear
                </ConfirmButton>
            </div>

            {logs.isPending ? (
                <Loading />
            ) : entries.length === 0 ? (
                <EmptyState icon={ScrollText} title="Nothing logged" />
            ) : (
                <ul className="selectable divide-y divide-border overflow-hidden rounded-lg border border-border bg-surface">
                    {entries.map((entry, index) => (
                        <li
                            key={`${entry.time}-${index}`}
                            className="flex flex-wrap items-baseline gap-x-3 px-3 py-1.5 text-xs"
                        >
                            <time
                                dateTime={entry.time}
                                className="w-36 shrink-0 text-fg-dim tabular-nums"
                            >
                                {formatDateTime(entry.time)}
                            </time>
                            <span className="w-16 shrink-0">
                                <Badge tone={TONE[entry.level]}>{entry.level}</Badge>
                            </span>
                            <span className="min-w-48 flex-1 break-words">
                                {entry.message}
                            </span>
                        </li>
                    ))}
                </ul>
            )}
        </>
    )
}
