import { useMutation } from '@tanstack/react-query'
import { FolderOpen, PackageSearch, RefreshCw, Search, Wrench } from 'lucide-react'
import { useEffect, useState } from 'react'
import { Link, useSearchParams } from 'react-router'

import { LoadFailure } from '~/components/load-failure'
import { PremiumBadge } from '~/components/tool-badges'
import { ToolButtons } from '~/components/tool-buttons'
import { ToolIcon } from '~/components/tool-icon'
import {
    Badge,
    Button,
    EmptyState,
    Loading,
    Notice,
    Section,
    Segmented,
    Switch,
} from '~/components/ui'
import { useAuth } from '~/lib/auth/context'
import { useAppInfo } from '~/lib/app-info'
import { messageOf } from '~/lib/ipc'
import { ipc } from '~/lib/ipc/commands'
import type { CatalogueTool, InstalledTool } from '~/lib/ipc/schemas'
import { useToolActions } from '~/lib/tools/actions'
import { disabledText, installBlock } from '~/lib/tools/describe'
import { useDiscoverTools, useInstalledTools, useToolsChanged } from '~/lib/tools/queries'

const LINK = 'font-medium hover:text-brand hover:underline'

function CatalogueRow({
    tool,
    installed,
    targetName,
}: {
    tool: CatalogueTool
    installed?: InstalledTool
    /** For an add-on whose target is listed but not installed. */
    targetName?: string
}) {
    const { signedIn } = useAuth()
    const blocked = installed ? null : installBlock(tool, signedIn)

    return (
        <article className="flex flex-wrap items-center gap-x-3 gap-y-2 px-3 py-2.5">
            <span className="flex size-9 shrink-0 items-center justify-center rounded-lg bg-surface-2 text-fg-muted">
                <ToolIcon
                    src={tool.iconUrl}
                    addon={tool.addonFor !== null}
                    className="size-5"
                />
            </span>
            <div className="min-w-48 flex-1">
                <div className="flex flex-wrap items-center gap-1.5">
                    <h2 className="text-[0.8125rem]">
                        <Link to={`/discover/tools/${tool.id}`} className={LINK}>
                            {tool.name}
                        </Link>
                    </h2>
                    {tool.access === 'premium' && <PremiumBadge />}
                    {tool.addonFor !== null && (
                        <Badge>
                            Add-on for {tool.addonForName ?? targetName ?? tool.addonFor}
                        </Badge>
                    )}
                    {installed && <Badge tone="success">Installed</Badge>}
                </div>
                <p className="text-xs text-fg-muted">{tool.summary}</p>
                <p className="text-xs text-fg-dim">
                    {tool.author} · {tool.latest.version}
                    {blocked && ` · ${blocked}`}
                </p>
            </div>
            <ToolButtons catalogue={tool} installed={installed} />
        </article>
    )
}

function Browse({ query }: { query: string | null }) {
    const list = useDiscoverTools(query)
    const installed = useInstalledTools().data
    const tools = list.data?.pages.flatMap((page) => page.items)

    if (!tools) {
        return list.isError ? (
            <LoadFailure error={list.error} onRetry={() => void list.refetch()} />
        ) : (
            <Loading />
        )
    }
    if (tools.length === 0) {
        return (
            <EmptyState
                icon={PackageSearch}
                title={query ? 'No tools match' : 'No tools published yet'}
            >
                {query
                    ? 'Try fewer or different words.'
                    : 'Tools appear here as TekWorks publishes them.'}
            </EmptyState>
        )
    }
    return (
        <>
            {list.isError && <Notice tone="danger">{messageOf(list.error)}</Notice>}
            <Section>
                {tools.map((tool) => (
                    <CatalogueRow
                        key={tool.id}
                        tool={tool}
                        installed={installed?.find((other) => other.id === tool.id)}
                        targetName={
                            tools.find((other) => other.id === tool.addonFor)?.name
                        }
                    />
                ))}
            </Section>
            {list.hasNextPage && (
                <Button
                    className="self-center"
                    busy={list.isFetchingNextPage}
                    onClick={() => void list.fetchNextPage()}
                >
                    Load more
                </Button>
            )}
        </>
    )
}

function InstalledRow({
    tool,
    targetName,
}: {
    tool: InstalledTool
    targetName?: string
}) {
    const changed = useToolsChanged()
    const debug = useAppInfo().data?.debug
    const toggle = useMutation({
        mutationFn: (enabled: boolean) => ipc.toolSetEnabled(tool.id, enabled),
        onSuccess: changed,
    })
    const reload = useMutation({
        mutationFn: () => ipc.devToolReload(tool.id),
        onSuccess: changed,
    })
    const off = disabledText(tool)
    const error = toggle.error ?? reload.error
    // The switch is the member's own choice; the other reasons are not theirs to lift.
    const on = tool.disabledReason !== 'member'

    return (
        <article className="flex flex-wrap items-center gap-x-3 gap-y-2 px-3 py-2.5">
            <span className="flex size-9 shrink-0 items-center justify-center rounded-lg bg-surface-2 text-fg-muted">
                <ToolIcon src={tool.icon} addon={!!tool.addonFor} className="size-5" />
            </span>
            <div className="min-w-48 flex-1">
                <div className="flex flex-wrap items-center gap-1.5">
                    <h2 className="text-[0.8125rem]">
                        <Link to={`/discover/tools/${tool.id}`} className={LINK}>
                            {tool.name}
                        </Link>
                    </h2>
                    {tool.access === 'premium' && <PremiumBadge />}
                    {tool.addonFor && (
                        <Badge>Add-on for {targetName ?? tool.addonFor}</Badge>
                    )}
                    {tool.dev && <Badge tone="warning">Developer folder</Badge>}
                    {off && <Badge tone="warning">Off</Badge>}
                </div>
                <p className="text-xs text-fg-muted">{off ?? tool.summary}</p>
                <p className="text-xs text-fg-dim">
                    {tool.version}
                    {tool.updateVersion && ` · ${tool.updateVersion} is available`}
                    {tool.monitors > 0 &&
                        ` · ${tool.monitors} ${tool.monitors === 1 ? 'monitor' : 'monitors'}`}
                </p>
                {error && (
                    <p role="alert" className="text-xs text-danger">
                        {messageOf(error)}
                    </p>
                )}
            </div>
            <Switch
                label={`${tool.name} on`}
                checked={on}
                disabled={toggle.isPending}
                onChange={(next) => toggle.mutate(next)}
            />
            {tool.dev && debug && (
                <Button
                    icon={RefreshCw}
                    busy={reload.isPending}
                    onClick={() => reload.mutate()}
                >
                    Reload
                </Button>
            )}
            <ToolButtons installed={tool} withUninstall />
        </article>
    )
}

function Installed() {
    const list = useInstalledTools()
    const changed = useToolsChanged()
    const check = useMutation({
        mutationFn: () => ipc.toolsCheckUpdates(true),
        onSuccess: changed,
    })

    if (!list.data) {
        return list.isError ? (
            <LoadFailure error={list.error} onRetry={() => void list.refetch()} />
        ) : (
            <Loading />
        )
    }
    return (
        <>
            {check.error && <Notice tone="warning">{messageOf(check.error)}</Notice>}
            {list.data.length === 0 ? (
                <EmptyState icon={Wrench} title="Nothing installed">
                    Choose All to find a tool.
                </EmptyState>
            ) : (
                <Section
                    title="Installed"
                    actions={
                        <Button
                            variant="ghost"
                            icon={RefreshCw}
                            busy={check.isPending}
                            onClick={() => check.mutate()}
                        >
                            Check for updates
                        </Button>
                    }
                >
                    {list.data.map((tool) => (
                        <InstalledRow
                            key={tool.id}
                            tool={tool}
                            targetName={
                                list.data.find((other) => other.id === tool.addonFor)
                                    ?.name
                            }
                        />
                    ))}
                </Section>
            )}
        </>
    )
}

export function Catalogue() {
    const [params, setParams] = useSearchParams()
    const installed = params.get('view') === 'installed'
    const query = params.get('q') ?? ''
    const [text, setText] = useState(query)
    const actions = useToolActions()
    const debug = useAppInfo().data?.debug

    const set = (name: string, value: string) =>
        setParams(
            (now) => {
                if (value) now.set(name, value)
                else now.delete(name)
                return now
            },
            { replace: true }
        )

    useEffect(() => {
        const next = text.trim()
        if (next === query) return
        const timer = setTimeout(() => set('q', next), 300)
        return () => clearTimeout(timer)
    })

    return (
        <>
            <div className="flex flex-wrap items-center gap-2">
                <Segmented
                    label="Which tools"
                    value={installed ? 'installed' : 'all'}
                    options={[
                        { value: 'all', label: 'All' },
                        { value: 'installed', label: 'Installed' },
                    ]}
                    onChange={(view) => set('view', view === 'all' ? '' : view)}
                />
                {!installed && (
                    <label className="flex h-7 min-w-48 flex-1 items-center gap-2 rounded-md border border-border bg-bg-alt px-2 focus-within:border-brand">
                        <Search aria-hidden className="size-3.5 shrink-0 text-fg-dim" />
                        <input
                            type="search"
                            aria-label="Search tools"
                            placeholder="Search tools"
                            maxLength={100}
                            value={text}
                            onChange={(event) => setText(event.target.value)}
                            className="selectable w-full bg-transparent text-xs outline-none placeholder:text-fg-dim"
                        />
                    </label>
                )}
                {installed && debug && (
                    <Button
                        className="ml-auto"
                        icon={FolderOpen}
                        busy={actions.busy === ''}
                        disabled={actions.busy !== null}
                        onClick={actions.loadFolder}
                    >
                        Load tool folder…
                    </Button>
                )}
            </div>
            {installed ? <Installed /> : <Browse query={query || null} />}
        </>
    )
}
