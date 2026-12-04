import { ChevronRight, KeyRound, RefreshCw, Server } from 'lucide-react'
import { useId, useState } from 'react'

import { SiteButton } from '~/components/site-button'
import {
    Badge,
    Button,
    EmptyState,
    Loading,
    Notice,
    Page,
    type Tone,
} from '~/components/ui'
import { useHoldings, type HoldingKind } from '~/lib/account/queries'
import { formatCents, formatDate, formatDateTime, formatTerm } from '~/lib/format'
import { messageOf } from '~/lib/ipc'
import type { Activation, Holding } from '~/lib/ipc/schemas'

const STATUS: Record<Holding['status'], { label: string; tone: Tone }> = {
    active: { label: 'Active', tone: 'success' },
    permanent: { label: 'Permanent', tone: 'brand' },
    grace: { label: 'Grace period', tone: 'warning' },
    expired: { label: 'Expired', tone: 'danger' },
    disabled: { label: 'Disabled', tone: 'muted' },
}

const COPY = {
    services: { title: 'Services', noun: 'services', icon: Server },
    licenses: { title: 'Licenses', noun: 'licenses', icon: KeyRound },
}

/* Shared by the column header and every row so they line up. */
const COLUMNS =
    'grid grid-cols-[1rem_minmax(0,1fr)_7rem] items-center gap-x-3 px-3 @2xl:grid-cols-[1rem_minmax(0,1fr)_7rem_7rem_7rem_6rem]'
const WIDE = 'hidden @2xl:block'

function Detail({ label, value }: { label: string; value: string }) {
    return (
        <div>
            <dt className="text-[0.625rem] tracking-wider text-fg-dim uppercase">
                {label}
            </dt>
            <dd className="selectable text-xs">{value}</dd>
        </div>
    )
}

function Activations({ items }: { items: Activation[] }) {
    if (items.length === 0) {
        return <p className="text-xs text-fg-dim">No activations.</p>
    }
    return (
        <div className="overflow-x-auto rounded-md border border-border">
            <table className="w-full text-left text-xs">
                <thead className="bg-surface-2 text-fg-dim">
                    <tr>
                        {['Host', 'Version', 'Activated', 'Last seen'].map((heading) => (
                            <th key={heading} className="px-2 py-1 font-medium">
                                {heading}
                            </th>
                        ))}
                    </tr>
                </thead>
                <tbody className="divide-y divide-border">
                    {items.map((item) => (
                        <tr key={item.id} className={item.revoked ? 'text-fg-dim' : ''}>
                            <td className="selectable px-2 py-1">
                                <span className="mr-1.5">
                                    {item.hostname ?? 'Unknown'}
                                </span>
                                {item.revoked && <Badge>Revoked</Badge>}
                            </td>
                            <td className="px-2 py-1">{item.clientVersion ?? '—'}</td>
                            <td className="px-2 py-1">{formatDate(item.createdAt)}</td>
                            <td className="px-2 py-1">
                                {formatDateTime(item.lastSeenAt)}
                            </td>
                        </tr>
                    ))}
                </tbody>
            </table>
        </div>
    )
}

function HoldingRow({ holding }: { holding: Holding }) {
    const [open, setOpen] = useState(false)
    const panel = useId()
    const status = STATUS[holding.status]
    const term = formatTerm(holding.termUnit, holding.termCount) ?? '—'
    const price =
        holding.renewalPriceCents === null ? '—' : formatCents(holding.renewalPriceCents)
    const paid = formatDate(holding.paidThrough)
    const used = holding.activations.filter((a) => !a.revoked).length

    return (
        <li>
            <button
                type="button"
                aria-expanded={open}
                aria-controls={panel}
                onClick={() => setOpen(!open)}
                className={`${COLUMNS} min-h-12 w-full py-1.5 text-left -outline-offset-2 hover:bg-surface-2`}
            >
                <ChevronRight
                    aria-hidden
                    className={`size-3.5 text-fg-dim transition-transform ${open ? 'rotate-90' : ''}`}
                />
                <span className="min-w-0">
                    <span className="flex items-center gap-1.5">
                        <span className="truncate font-semibold">
                            {holding.productName}
                        </span>
                        {holding.tier && <Badge>{holding.tier}</Badge>}
                        {holding.granted && <Badge tone="brand">Granted</Badge>}
                    </span>
                    <span className="block truncate text-xs text-fg-dim">
                        {holding.planName} · {holding.moduleName}
                    </span>
                    {/* What the hidden columns would say, in a narrow window. */}
                    {(holding.paidThrough || holding.renewalPriceCents !== null) && (
                        <span className="block text-xs text-fg-muted @2xl:hidden">
                            {[
                                holding.paidThrough && `Paid through ${paid}`,
                                holding.renewalPriceCents !== null &&
                                    `${price} ${term === '—' ? '' : term.toLowerCase()}`,
                            ]
                                .filter(Boolean)
                                .join(' · ')}
                        </span>
                    )}
                </span>
                <span>
                    <Badge tone={status.tone}>{status.label}</Badge>
                </span>
                <span className={`${WIDE} text-xs tabular-nums`}>{paid}</span>
                <span className={`${WIDE} text-xs`}>{term}</span>
                <span className={`${WIDE} text-right text-xs tabular-nums`}>{price}</span>
            </button>

            {holding.lastRenewalError && (
                <div className="px-3 pb-2">
                    <Notice tone="warning">
                        Last renewal failed: {holding.lastRenewalError}
                    </Notice>
                </div>
            )}

            {open && (
                <div
                    id={panel}
                    className="flex flex-col gap-3 border-t border-border bg-bg-alt px-3 py-3 pl-10"
                >
                    <dl className="grid grid-cols-2 gap-x-4 gap-y-2 @2xl:grid-cols-4">
                        <Detail label="Paid through" value={paid} />
                        <Detail label="Term" value={term} />
                        <Detail label="Renewal price" value={price} />
                        <Detail
                            label="Auto-renew"
                            value={holding.autoRenew ? 'On' : 'Off'}
                        />
                        <Detail label="Added" value={formatDate(holding.createdAt)} />
                        <Detail
                            label="Seats"
                            value={
                                holding.seats === null
                                    ? '—'
                                    : `${used} of ${holding.seats} in use`
                            }
                        />
                        {holding.keyHint && (
                            <Detail label="Key" value={holding.keyHint} />
                        )}
                    </dl>
                    <Activations items={holding.activations} />
                </div>
            )}
        </li>
    )
}

export function Holdings({ kind }: { kind: HoldingKind }) {
    const query = useHoldings(kind)
    const { title, noun, icon } = COPY[kind]
    const items = query.data?.pages.flatMap((page) => page.items) ?? []

    return (
        <Page
            title={title}
            actions={
                <>
                    <Button
                        icon={RefreshCw}
                        busy={query.isRefetching && !query.isFetchingNextPage}
                        onClick={() => void query.refetch()}
                    >
                        Refresh
                    </Button>
                    <SiteButton page={kind}>Manage on website</SiteButton>
                </>
            }
        >
            {query.error && (
                <Notice
                    tone="danger"
                    action={
                        <Button onClick={() => void query.refetch()}>Try again</Button>
                    }
                >
                    {messageOf(query.error)}
                </Notice>
            )}

            {query.isPending ? (
                <Loading />
            ) : items.length === 0 ? (
                !query.error && (
                    <EmptyState
                        icon={icon}
                        title={`No ${noun} yet`}
                        action={<SiteButton page="store">Browse the store</SiteButton>}
                    >
                        Anything you get on the website appears here.
                    </EmptyState>
                )
            ) : (
                <div className="@container overflow-hidden rounded-lg border border-border bg-surface">
                    <div
                        aria-hidden
                        className={`${COLUMNS} h-7 border-b border-border bg-surface-2 text-[0.625rem] tracking-wider text-fg-dim uppercase`}
                    >
                        <span />
                        <span>Product</span>
                        <span>Status</span>
                        <span className={WIDE}>Paid through</span>
                        <span className={WIDE}>Term</span>
                        <span className={`${WIDE} text-right`}>Renewal</span>
                    </div>
                    <ul className="divide-y divide-border">
                        {items.map((holding) => (
                            <HoldingRow key={holding.id} holding={holding} />
                        ))}
                    </ul>
                </div>
            )}

            {query.hasNextPage && (
                <Button
                    className="self-center"
                    busy={query.isFetchingNextPage}
                    onClick={() => void query.fetchNextPage()}
                >
                    Load more
                </Button>
            )}
        </Page>
    )
}
