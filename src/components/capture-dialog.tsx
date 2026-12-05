/**
 * The app's own prompt before anything is changed for packet capture. A tool
 * can only ask for it to be shown.
 */
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { ExternalLink } from 'lucide-react'

import { messageOf } from '~/lib/ipc'
import { ipc } from '~/lib/ipc/commands'
import { toolSettingsKey, useToolsChanged } from '~/lib/tools/queries'
import { Modal } from './modal'
import { Button, Loading, Notice } from './ui'

export function CaptureDialog({
    toolId,
    action,
    onClose,
}: {
    toolId: string
    action: 'setup' | 'remove'
    onClose: () => void
}) {
    const client = useQueryClient()
    const changed = useToolsChanged()
    const prompt = useQuery({
        queryKey: ['tools', 'capture', toolId],
        queryFn: () => ipc.toolCapturePrompt(toolId),
        gcTime: 0,
    })
    const apply = useMutation({
        mutationFn: () => ipc.toolCaptureApply(toolId, action),
        onSuccess: () => {
            changed()
            void client.invalidateQueries({ queryKey: toolSettingsKey(toolId) })
            onClose()
        },
    })
    const open = useMutation({ mutationFn: ipc.toolOpenNpcap })
    const data = prompt.data
    const error = prompt.error ?? apply.error ?? open.error
    const setup = action === 'setup'

    return (
        <Modal
            title={
                setup ? (data?.title ?? 'Packet capture') : 'Remove the capture setup?'
            }
            onCancel={() => {
                if (!apply.isPending) onClose()
            }}
            footer={
                <>
                    <Button disabled={apply.isPending} onClick={onClose}>
                        {data && !data.canRun ? 'Close' : 'Cancel'}
                    </Button>
                    {data?.link && (
                        <Button
                            variant="primary"
                            icon={ExternalLink}
                            onClick={() => open.mutate()}
                        >
                            Open npcap.com
                        </Button>
                    )}
                    {data?.canRun && (
                        <Button
                            variant={setup ? 'primary' : 'danger'}
                            busy={apply.isPending}
                            onClick={() => apply.mutate()}
                        >
                            {setup ? 'Set up' : 'Remove'}
                        </Button>
                    )}
                </>
            }
        >
            {!data && !error && <Loading />}
            {data && setup && (
                <>
                    <ul className="list-disc space-y-1 pl-4 text-xs text-fg-muted">
                        {data.changes.map((change) => (
                            <li key={change} className="selectable break-words">
                                {change}
                            </li>
                        ))}
                    </ul>
                    {data.undo && (
                        <p className="text-xs text-fg-dim">To undo: {data.undo}</p>
                    )}
                    {data.installed !== null && (
                        <p className="text-xs text-fg-muted">
                            Npcap is {data.installed ? 'installed' : 'not installed'} on
                            this computer.
                        </p>
                    )}
                </>
            )}
            {data && !setup && (
                <p className="text-xs text-fg-muted">
                    {data.undo} Your system asks for an administrator password.
                </p>
            )}
            {error && <Notice tone="danger">{messageOf(error)}</Notice>}
        </Modal>
    )
}
