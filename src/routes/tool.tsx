import { useMutation } from '@tanstack/react-query'
import { ArrowUpCircle, Info, PackageX, PowerOff, RotateCw, Settings } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { Link, useNavigate, useParams } from 'react-router'

import { CaptureDialog } from '~/components/capture-dialog'
import { LoadFailure } from '~/components/load-failure'
import { ToolFrame } from '~/components/tool-frame'
import { ToolIcon } from '~/components/tool-icon'
import { Badge, Button, EmptyState, Loading, Notice, Page } from '~/components/ui'
import { useAuth } from '~/lib/auth/context'
import { useConsentFlow } from '~/lib/data/consent'
import { messageOf } from '~/lib/ipc'
import { events, ipc } from '~/lib/ipc/commands'
import type { InstalledTool } from '~/lib/ipc/schemas'
import { useToolActions } from '~/lib/tools/actions'
import { disabledText, frameKey } from '~/lib/tools/describe'
import { useInstalledTools, useToolSettings, useToolsChanged } from '~/lib/tools/queries'

/** How long a dismissed prompt stays away, so a tool cannot nag with it. */
const QUIET_MS = 30_000

/** `tool-sync-request`: the usual consent prompt, only while the tool is showing. */
function useSyncRequests(toolId: string) {
    const { signedIn } = useAuth()
    const dismissed = useRef(0)
    const [signedOut, setSignedOut] = useState(false)
    const consent = useConsentFlow(() => (dismissed.current = Date.now()))

    const request = useRef(() => {})
    useEffect(() => {
        request.current = () => {
            if (consent.open || Date.now() - dismissed.current < QUIET_MS) return
            if (signedIn) consent.review(toolId)
            else setSignedOut(true)
        }
    })
    useEffect(
        () =>
            events.toolSyncRequest((asked) => {
                if (asked.toolId === toolId) request.current()
            }),
        [toolId]
    )

    return { consent, signedOut: signedOut && !signedIn, hide: () => setSignedOut(false) }
}

/** `tool-capture-request`: the app's prompt, only while the tool is showing. */
function useCaptureRequests(toolId: string) {
    const [open, setOpen] = useState(false)
    const dismissed = useRef(0)

    useEffect(
        () =>
            events.toolCaptureRequest((asked) => {
                if (asked.toolId !== toolId) return
                if (Date.now() - dismissed.current >= QUIET_MS) setOpen(true)
            }),
        [toolId]
    )

    return {
        open,
        show: () => setOpen(true),
        close: () => {
            dismissed.current = Date.now()
            setOpen(false)
        },
    }
}

/** An update took the capture rights away: say so where it is noticed. */
function CaptureOutdated({ toolId, onSetUp }: { toolId: string; onSetUp: () => void }) {
    const settings = useToolSettings(toolId)
    if (settings.data?.engine?.capture.setup !== 'outdated') return null

    return (
        <div className="shrink-0 px-4 py-2">
            <Notice
                tone="warning"
                action={<Button onClick={onSetUp}>Set up again</Button>}
            >
                Packet capture was set up for the previous version.
            </Notice>
        </div>
    )
}

function Running({ tool, all }: { tool: InstalledTool; all: InstalledTool[] }) {
    const navigate = useNavigate()
    const changed = useToolsChanged()
    const { consent, signedOut, hide } = useSyncRequests(tool.id)
    const capture = useCaptureRequests(tool.id)
    const actions = useToolActions()
    const [reloads, setReloads] = useState(0)
    const reread = useMutation({
        mutationFn: () => ipc.devToolReload(tool.id),
        onSuccess: (next) => {
            changed(next)
            setReloads((n) => n + 1)
        },
    })
    const error = consent.error ?? reread.error

    return (
        <div className="flex h-full min-h-0 flex-col">
            <header className="flex h-11 shrink-0 items-center gap-2 border-b border-border px-4">
                <ToolIcon src={tool.icon} className="size-4 text-fg-muted" />
                <h1 className="truncate text-[0.9375rem]">{tool.name}</h1>
                <span className="mr-auto text-xs text-fg-dim">{tool.version}</span>
                {tool.dev && <Badge tone="warning">Developer folder</Badge>}
                {tool.updateVersion && (
                    <Button
                        icon={ArrowUpCircle}
                        title={`Update to ${tool.updateVersion}`}
                        busy={actions.busy === tool.id}
                        disabled={!!actions.busy}
                        onClick={() => actions.install(tool.id)}
                    >
                        Update available
                    </Button>
                )}
                <Button
                    variant="ghost"
                    icon={Settings}
                    aria-label={`Settings of ${tool.name}`}
                    title="Tool settings"
                    onClick={() => void navigate(`/tools/${tool.id}/settings`)}
                />
                <Button
                    variant="ghost"
                    icon={RotateCw}
                    aria-label={`Reload ${tool.name}`}
                    title="Reload"
                    busy={reread.isPending}
                    onClick={() =>
                        tool.dev ? reread.mutate() : setReloads((n) => n + 1)
                    }
                />
                <Button
                    variant="ghost"
                    icon={Info}
                    aria-label={`About ${tool.name}`}
                    title="About this tool"
                    onClick={() => void navigate(`/discover/tools/${tool.id}`)}
                />
            </header>
            {(error || signedOut) && (
                <div className="shrink-0 px-4 py-2">
                    {error ? (
                        <Notice tone="danger">{messageOf(error)}</Notice>
                    ) : (
                        <Notice
                            tone="warning"
                            action={<Button onClick={hide}>Dismiss</Button>}
                        >
                            {tool.name} asks to turn on web sync. Sign in to decide.
                        </Notice>
                    )}
                </div>
            )}
            {tool.captureSetup && (
                <CaptureOutdated toolId={tool.id} onSetUp={capture.show} />
            )}
            <div className="min-h-0 flex-1">
                <ToolFrame key={`${frameKey(tool, all)}#${reloads}`} tool={tool} />
            </div>
            {consent.dialog}
            {capture.open && (
                <CaptureDialog toolId={tool.id} action="setup" onClose={capture.close} />
            )}
        </div>
    )
}

function Unavailable({ tool }: { tool: InstalledTool }) {
    const changed = useToolsChanged()
    const enable = useMutation({
        mutationFn: () => ipc.toolSetEnabled(tool.id, true),
        onSuccess: changed,
    })
    const link = 'self-center text-xs font-semibold text-brand hover:underline'
    const details = (
        <>
            <Link to={`/tools/${tool.id}/settings`} className={link}>
                Settings
            </Link>
            <Link to={`/discover/tools/${tool.id}`} className={link}>
                Details
            </Link>
        </>
    )

    return (
        <Page title={tool.name}>
            {enable.error && <Notice tone="danger">{messageOf(enable.error)}</Notice>}
            <EmptyState
                icon={PowerOff}
                title={
                    tool.addonFor
                        ? `${tool.name} has no screen of its own`
                        : `${tool.name} is off`
                }
                action={
                    <>
                        {tool.disabledReason === 'member' && (
                            <Button
                                variant="primary"
                                busy={enable.isPending}
                                onClick={() => enable.mutate()}
                            >
                                Turn on
                            </Button>
                        )}
                        {details}
                    </>
                }
            >
                {tool.addonFor
                    ? 'It runs inside the tool it extends.'
                    : disabledText(tool)}
            </EmptyState>
        </Page>
    )
}

export function ToolPage() {
    const id = useParams().id
    const list = useInstalledTools()
    const tool = list.data?.find((other) => other.id === id)

    if (list.data && tool) {
        if (!tool.enabled || tool.addonFor) return <Unavailable tool={tool} />
        return <Running key={tool.id} tool={tool} all={list.data} />
    }
    return (
        <Page title="Tool">
            {list.data ? (
                <EmptyState
                    icon={PackageX}
                    title="This tool is not installed"
                    action={
                        <Link
                            to="/discover"
                            className="text-xs font-semibold text-brand hover:underline"
                        >
                            Find tools
                        </Link>
                    }
                />
            ) : list.isError ? (
                <LoadFailure error={list.error} onRetry={() => void list.refetch()} />
            ) : (
                <Loading />
            )}
        </Page>
    )
}
