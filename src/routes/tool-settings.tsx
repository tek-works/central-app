/** One installed tool's settings. The tool itself can set none of them. */
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { ArrowLeft, RefreshCw, RotateCw, Trash2 } from 'lucide-react'
import { useState } from 'react'
import { Link, useParams } from 'react-router'

import { CaptureDialog } from '~/components/capture-dialog'
import { LoadFailure } from '~/components/load-failure'
import {
    Badge,
    Button,
    Loading,
    Notice,
    Page,
    Row,
    Section,
    Segmented,
    Switch,
} from '~/components/ui'
import { formatDateTime } from '~/lib/format'
import { messageOf } from '~/lib/ipc'
import { ipc } from '~/lib/ipc/commands'
import type { InstalledTool, ToolSettings, UpdateMode } from '~/lib/ipc/schemas'
import { useToolActions } from '~/lib/tools/actions'
import { ENGINE_STATES } from '~/lib/tools/describe'
import {
    toolSettingsKey,
    useInstalledTools,
    useToolSettings,
    useToolsChanged,
} from '~/lib/tools/queries'

const UPDATE_MODES = [
    { value: 'off', label: 'Off' },
    { value: 'notify', label: 'Notify' },
    { value: 'install', label: 'Install' },
] as const

const SETUP = {
    none: 'Not set up.',
    current: 'Set up.',
    outdated: 'Set up for an earlier version. Set it up again after the update.',
    manual: 'Uses Npcap, which you install yourself.',
} as const

function Engine({
    settings,
    onPrompt,
}: {
    settings: ToolSettings
    onPrompt: (action: 'setup' | 'remove') => void
}) {
    const restart = useMutation({
        mutationFn: () => ipc.toolEngineRestart(settings.toolId),
    })
    const engine = settings.engine
    if (!engine) return null
    const { capture } = engine

    return (
        <Section title="Engine">
            <Row
                label={
                    <span className="flex items-center gap-2">
                        Program on this computer
                        <Badge
                            tone={
                                engine.state === 'running'
                                    ? 'success'
                                    : engine.state === 'failed'
                                      ? 'danger'
                                      : 'muted'
                            }
                        >
                            {ENGINE_STATES[engine.state]}
                        </Badge>
                    </span>
                }
                hint={
                    <span className="selectable">
                        {engine.error ??
                            (engine.version
                                ? `Version ${engine.version}`
                                : 'It runs outside the sandbox, as you.')}
                    </span>
                }
            >
                <Button
                    icon={RotateCw}
                    busy={restart.isPending}
                    disabled={!settings.enabled || !engine.supported}
                    onClick={() => restart.mutate()}
                >
                    Restart
                </Button>
            </Row>
            {capture.offered && (
                <Row
                    label="Packet capture"
                    hint={
                        <span className="selectable">
                            {SETUP[capture.setup]}
                            {capture.detail && ` The engine says: ${capture.detail}`}
                        </span>
                    }
                >
                    {capture.granted !== null && (
                        <Badge tone={capture.granted ? 'success' : 'warning'}>
                            {capture.granted ? 'Working' : 'Not available'}
                        </Badge>
                    )}
                    {capture.setup !== 'current' && (
                        <Button onClick={() => onPrompt('setup')}>
                            {capture.setup === 'manual' ? 'How to' : 'Set up'}
                        </Button>
                    )}
                    {(capture.setup === 'current' || capture.setup === 'outdated') && (
                        <Button variant="ghost" onClick={() => onPrompt('remove')}>
                            Remove capture setup
                        </Button>
                    )}
                </Row>
            )}
            {restart.error && (
                <div className="px-3 py-2">
                    <Notice tone="danger">{messageOf(restart.error)}</Notice>
                </div>
            )}
        </Section>
    )
}

function Settings({ tool }: { tool: InstalledTool }) {
    const client = useQueryClient()
    const changed = useToolsChanged()
    const actions = useToolActions()
    const query = useToolSettings(tool.id)
    const [capture, setCapture] = useState<'setup' | 'remove' | null>(null)
    const save = useMutation({
        mutationFn: (patch: Parameters<typeof ipc.toolSettingsSet>[1]) =>
            ipc.toolSettingsSet(tool.id, patch),
        onSuccess: (next) => client.setQueryData(toolSettingsKey(tool.id), next),
        onSettled: () => changed(),
    })
    const check = useMutation({
        mutationFn: () => ipc.toolsCheckUpdates(true),
        onSettled: (installed) => {
            changed(installed)
            void client.invalidateQueries({ queryKey: toolSettingsKey(tool.id) })
        },
    })

    const settings = query.data
    if (!settings) {
        return query.isError ? (
            <LoadFailure error={query.error} onRetry={() => void query.refetch()} />
        ) : (
            <Loading />
        )
    }
    const error = save.error ?? check.error

    return (
        <>
            {error && <Notice tone="danger">{messageOf(error)}</Notice>}
            <Section title="Running">
                <Row label="Enabled" hint="Off stops the tool, its engine and monitors.">
                    <Switch
                        label="Enabled"
                        checked={settings.enabled}
                        disabled={save.isPending}
                        onChange={(enabled) => save.mutate({ enabled })}
                    />
                </Row>
                {settings.engine && (
                    <Row
                        label="Run in background when the app is closed"
                        hint="Adds a login item that starts the tool's program when you sign in to this computer."
                    >
                        <Switch
                            label="Run in background when the app is closed"
                            checked={settings.background}
                            disabled={save.isPending || !settings.engine.supported}
                            onChange={(background) => save.mutate({ background })}
                        />
                    </Row>
                )}
                {tool.addonFor === null && (
                    <Row
                        label="Notifications"
                        hint="Alerts are listed either way; off means no pop-ups."
                    >
                        <Switch
                            label="Notifications"
                            checked={settings.notifications}
                            disabled={save.isPending}
                            onChange={(notifications) => save.mutate({ notifications })}
                        />
                    </Row>
                )}
            </Section>
            <Engine settings={settings} onPrompt={setCapture} />
            {!tool.dev && (
                <Section title="Updates">
                    <Row
                        label="New versions"
                        hint="Install applies by itself only when nothing new is asked for."
                    >
                        <Segmented<UpdateMode>
                            label="Updates"
                            value={settings.updates}
                            options={UPDATE_MODES}
                            onChange={(updates) => save.mutate({ updates })}
                        />
                    </Row>
                    <Row
                        label={
                            <span className="flex items-center gap-2">
                                Version {tool.version}
                                {settings.updateVersion && (
                                    <Badge tone="brand">
                                        {settings.updateVersion} available
                                    </Badge>
                                )}
                            </span>
                        }
                        hint={
                            settings.checkedAt
                                ? `GitHub last asked ${formatDateTime(settings.checkedAt)}`
                                : undefined
                        }
                    >
                        <Button
                            icon={RefreshCw}
                            busy={check.isPending}
                            onClick={() => check.mutate()}
                        >
                            Check for updates
                        </Button>
                        {settings.updateVersion && (
                            <Button
                                variant="primary"
                                busy={actions.busy === tool.id}
                                disabled={!!actions.busy}
                                onClick={() => actions.install(tool.id)}
                            >
                                Update
                            </Button>
                        )}
                    </Row>
                </Section>
            )}
            <div>
                <Button
                    variant="danger"
                    icon={Trash2}
                    disabled={!!actions.busy}
                    onClick={() => actions.uninstall(tool)}
                >
                    Uninstall
                </Button>
            </div>
            {capture && (
                <CaptureDialog
                    toolId={tool.id}
                    action={capture}
                    onClose={() => setCapture(null)}
                />
            )}
        </>
    )
}

export function ToolSettingsPage() {
    const id = useParams().id
    const list = useInstalledTools()
    const tool = list.data?.find((other) => other.id === id)

    return (
        <Page
            title={tool ? `${tool.name} settings` : 'Tool settings'}
            actions={
                tool?.addonFor === null && (
                    <Link
                        to={`/tools/${tool.id}`}
                        className="inline-flex items-center gap-1 text-xs font-semibold text-fg-muted hover:text-fg"
                    >
                        <ArrowLeft aria-hidden className="size-3.5" />
                        Back to the tool
                    </Link>
                )
            }
        >
            {tool ? (
                <Settings key={tool.id} tool={tool} />
            ) : list.data ? (
                <p className="text-xs text-fg-dim">This tool is not installed.</p>
            ) : list.isError ? (
                <LoadFailure error={list.error} onRetry={() => void list.refetch()} />
            ) : (
                <Loading />
            )}
        </Page>
    )
}
