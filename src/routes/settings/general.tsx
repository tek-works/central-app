import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'

import { Notice, Row, Section, Switch } from '~/components/ui'
import { messageOf } from '~/lib/ipc'
import { ipc } from '~/lib/ipc/commands'
import { useSettings } from '~/lib/settings/context'

const AUTOSTART = ['autostart']

/** Everything that lets TekWorks Central run without a window in front of you. */
export function General() {
    const { settings, patch } = useSettings()
    const client = useQueryClient()
    // The OS is the source of truth, so ask each time.
    const autostart = useQuery({
        queryKey: AUTOSTART,
        queryFn: ipc.autostartGet,
        staleTime: 0,
    })
    const change = useMutation({
        mutationFn: ipc.autostartSet,
        onSuccess: (enabled) => client.setQueryData(AUTOSTART, enabled),
    })
    const error = autostart.error ?? change.error

    return (
        <>
            {error && <Notice tone="danger">{messageOf(error)}</Notice>}
            <Section title="Background">
                <Row
                    label="Local alerts only run while TekWorks Central is running"
                    hint="These options keep it running. All are off unless you turn them on."
                />
                <Row
                    label="Start at login"
                    hint="Launch TekWorks Central when you sign in to this computer."
                >
                    <Switch
                        label="Start at login"
                        checked={autostart.data ?? false}
                        disabled={autostart.data === undefined || change.isPending}
                        onChange={(enabled) => change.mutate(enabled)}
                    />
                </Row>
                <Row
                    label="Close to tray"
                    hint="The close button hides the window and TekWorks Central keeps running, with a tray icon."
                >
                    <Switch
                        label="Close to tray"
                        checked={settings.closeToTray}
                        onChange={(closeToTray) => patch({ closeToTray })}
                    />
                </Row>
                <Row
                    label="Start minimised to tray"
                    hint="Start hidden with a tray icon, or minimised if this computer has no tray. Launching TekWorks Central again brings the window back."
                >
                    <Switch
                        label="Start minimised to tray"
                        checked={settings.startMinimized}
                        onChange={(startMinimized) => patch({ startMinimized })}
                    />
                </Row>
            </Section>
        </>
    )
}
