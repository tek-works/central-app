import { Download, RefreshCw } from 'lucide-react'

import { useAppInfo } from '~/lib/app-info'
import { formatDate, formatDateTime } from '~/lib/format'
import { useSettings } from '~/lib/settings/context'
import { useUpdates } from '~/lib/update/context'
import { RestartButton } from './restart-button'
import { Badge, Button, Notice, Row, Section, Segmented, Switch } from './ui'

const CHANNELS = [
    { value: 'stable', label: 'Stable' },
    { value: 'beta', label: 'Beta' },
] as const

export function UpdaterSettings() {
    const { settings, patch } = useSettings()
    const info = useAppInfo().data
    const updates = useUpdates()
    const { status, installed } = updates
    const behaviour = info?.updateBehaviour
    const autoHint = [
        'Downloads, installs and restarts TekWorks Central on its own, without asking, also while it is minimised or in the tray.',
        behaviour === 'password' &&
            'Here the system asks for the administrator password; if you cancel, that version is not tried again.',
        behaviour === 'onRestart' && 'The installer runs during that restart.',
    ]
        .filter(Boolean)
        .join(' ')

    return (
        <>
            <Section title="This version">
                <Row
                    label={
                        <span className="flex items-center gap-2">
                            TekWorks Central {info?.version ?? status?.currentVersion}
                            {installed ? (
                                <Badge tone="warning">Restart to finish</Badge>
                            ) : status?.available ? (
                                <Badge tone="brand">{status.version} available</Badge>
                            ) : status && !status.reason ? (
                                <Badge tone="success">Up to date</Badge>
                            ) : null}
                        </span>
                    }
                    hint={
                        updates.checkedAt
                            ? [
                                  `Last checked ${formatDateTime(updates.checkedAt)}`,
                                  // e.g. "No release has been published yet."
                                  status?.canInstall && !status.available
                                      ? status.reason
                                      : null,
                              ]
                                  .filter(Boolean)
                                  .join(' · ')
                            : 'Not checked yet'
                    }
                >
                    <Button
                        icon={RefreshCw}
                        busy={updates.checking}
                        disabled={updates.installing}
                        onClick={updates.check}
                    >
                        Check now
                    </Button>
                    {installed ? (
                        <RestartButton
                            label={
                                behaviour === 'onRestart'
                                    ? 'Restart to install'
                                    : 'Restart now'
                            }
                        />
                    ) : (
                        status?.available &&
                        status.canInstall && (
                            <Button
                                variant="primary"
                                icon={Download}
                                busy={updates.installing}
                                onClick={updates.install}
                            >
                                Install {status.version}
                            </Button>
                        )
                    )}
                </Row>
            </Section>

            {updates.checkError && <Notice tone="danger">{updates.checkError}</Notice>}
            {updates.installError && (
                <Notice tone="danger">{updates.installError}</Notice>
            )}
            {status?.auto === 'blocked' && !installed && (
                <Notice tone="warning">
                    The automatic update to {status.version} did not take effect and will
                    not be retried. You can install it here.
                </Notice>
            )}
            {status && !status.canInstall && status.reason && (
                <Notice tone="warning">{status.reason}</Notice>
            )}

            <Section title="Preferences">
                <Row label="Channel" hint="Beta receives pre-releases.">
                    <Segmented
                        label="Update channel"
                        value={settings.updateChannel}
                        options={CHANNELS}
                        onChange={(updateChannel) => patch({ updateChannel })}
                    />
                </Row>
                <Row label="Check automatically" hint="On launch and every 6 hours.">
                    <Switch
                        label="Check automatically"
                        checked={settings.autoCheckUpdates}
                        onChange={(autoCheckUpdates) => patch({ autoCheckUpdates })}
                    />
                </Row>
                <Row label="Install and restart automatically" hint={autoHint}>
                    <Switch
                        label="Install and restart automatically"
                        checked={settings.autoInstallUpdates}
                        onChange={(autoInstallUpdates) => patch({ autoInstallUpdates })}
                    />
                </Row>
            </Section>

            {status?.available && (
                <Section title={`Release notes — ${status.version}`}>
                    <div className="selectable max-h-72 overflow-y-auto px-3 py-2.5">
                        {status.date && (
                            <p className="mb-1.5 text-xs text-fg-dim">
                                Released {formatDate(status.date)}
                            </p>
                        )}
                        {/* Plain text on purpose: notes come from the network. */}
                        <p className="text-xs break-words whitespace-pre-wrap text-fg-muted">
                            {status.notes?.trim() || 'No notes were published.'}
                        </p>
                    </div>
                </Section>
            )}
        </>
    )
}
