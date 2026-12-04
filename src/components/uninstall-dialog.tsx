/** Removing a tool. The two data questions are separate and neither is preselected. */
import { useState } from 'react'

import { useOverview } from '~/lib/data/queries'
import type { InstalledTool } from '~/lib/ipc/schemas'
import { Modal } from './modal'
import { Button, Notice } from './ui'

function Choice({
    checked,
    onChange,
    disabled,
    title,
    children,
}: {
    checked: boolean
    onChange: (next: boolean) => void
    disabled?: boolean
    title: string
    children: string
}) {
    return (
        <label className={`flex gap-2.5 px-3 py-2 ${disabled ? 'opacity-60' : ''}`}>
            <input
                type="checkbox"
                className="mt-0.5 size-3.5 shrink-0 accent-brand"
                checked={checked}
                disabled={disabled}
                onChange={(event) => onChange(event.target.checked)}
            />
            <span>
                <span className="block font-medium">{title}</span>
                <span className="block text-xs text-fg-dim">{children}</span>
            </span>
        </label>
    )
}

export function UninstallDialog({
    tool,
    busy,
    error,
    onConfirm,
    onCancel,
}: {
    tool: InstalledTool
    busy: boolean
    error: string | null
    onConfirm: (choice: { deleteLocalData: boolean; deleteWebData: boolean }) => void
    onCancel: () => void
}) {
    const [local, setLocal] = useState(false)
    const [web, setWeb] = useState(false)
    const overview = useOverview().data
    const data = overview?.tools.find((other) => other.id === tool.id)
    const signedIn = !!overview?.accountId

    return (
        <Modal
            title={`Uninstall ${tool.name}?`}
            onCancel={onCancel}
            footer={
                <>
                    <Button onClick={onCancel}>Cancel</Button>
                    <Button
                        variant="danger"
                        busy={busy}
                        onClick={() =>
                            onConfirm({ deleteLocalData: local, deleteWebData: web })
                        }
                    >
                        Uninstall
                    </Button>
                </>
            }
        >
            {tool.addonFor ? (
                // An add-on records into its target's data: nothing to ask about.
                <p className="text-xs text-fg-muted">
                    Its files are removed. It has no data of its own: what it recorded
                    belongs to the tool it extends and stays with it.
                </p>
            ) : (
                <>
                    <p className="text-xs text-fg-muted">
                        Its files and monitors are removed. Its data is kept unless you
                        say otherwise.
                        {tool.addons.length > 0 &&
                            ' Its add-ons stay installed but are turned off.'}
                    </p>
                    <div className="divide-y divide-border rounded-lg border border-border">
                        <Choice
                            checked={local}
                            onChange={setLocal}
                            title="Delete data on this computer"
                        >
                            Records, history and alerts of this tool.
                        </Choice>
                        <Choice
                            checked={web}
                            onChange={setWeb}
                            disabled={!signedIn || data?.webSupport === false}
                            title="Delete the web copy"
                        >
                            {data?.webSupport === false
                                ? 'This tool has no web copy.'
                                : signedIn
                                  ? 'What TekWorks stores for this tool from this computer.'
                                  : 'Sign in to delete what TekWorks may be storing for it.'}
                        </Choice>
                    </div>
                </>
            )}
            {error && <Notice tone="danger">{error}</Notice>}
        </Modal>
    )
}
