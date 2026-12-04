/**
 * The only way web sync is turned on. It names the tool, lists each data type
 * with its description, states retention and that TekWorks stores the data, and
 * preselects nothing.
 */
import { useEffect, useRef, useState } from 'react'

import { messageOf } from '~/lib/ipc'
import type { ConsentPrompt } from '~/lib/ipc/schemas'
import { formatDuration } from '~/lib/data/describe'
import { Button, Notice } from './ui'

export function ConsentDialog({
    prompt,
    account,
    busy,
    error,
    onAccept,
    onCancel,
}: {
    prompt: ConsentPrompt
    account: string
    busy: boolean
    error: unknown
    onAccept: (enabled: string[]) => void
    onCancel: () => void
}) {
    const dialog = useRef<HTMLDialogElement>(null)
    const [chosen, setChosen] = useState<readonly string[]>([])

    useEffect(() => {
        const element = dialog.current
        element?.showModal()
        return () => element?.close()
    }, [])

    const toggle = (id: string) =>
        setChosen((now) =>
            now.includes(id) ? now.filter((other) => other !== id) : [...now, id]
        )

    return (
        <dialog
            ref={dialog}
            aria-labelledby="consent-title"
            onCancel={(event) => {
                event.preventDefault()
                onCancel()
            }}
            className="m-auto max-h-[90vh] w-[30rem] max-w-[92vw] overflow-y-auto rounded-xl border border-border-strong bg-surface p-0 text-fg backdrop:bg-black/60"
        >
            <div className="flex flex-col gap-3 px-4 pt-4">
                <h2 id="consent-title" className="text-sm">
                    Share {prompt.toolName} data with TekWorks?
                </h2>
                <p className="text-xs text-fg-muted">
                    TekWorks will store what you select on its servers, under your account{' '}
                    <strong>{account}</strong>, from this computer ({prompt.deviceName}),
                    for {prompt.retentionDays} days. Only what is recorded from now on is
                    sent. You can turn it off or delete the web copy at any time.
                </p>
                <fieldset className="flex flex-col divide-y divide-border rounded-lg border border-border">
                    <legend className="sr-only">What to share</legend>
                    {prompt.dataTypes.map((type) => (
                        <label key={type.id} className="flex gap-2.5 px-3 py-2">
                            <input
                                type="checkbox"
                                className="mt-0.5 size-3.5 shrink-0 accent-brand"
                                checked={chosen.includes(type.id)}
                                onChange={() => toggle(type.id)}
                            />
                            <span>
                                <span className="block font-medium">{type.name}</span>
                                <span className="block text-xs text-fg-dim">
                                    {type.description}
                                </span>
                            </span>
                        </label>
                    ))}
                </fieldset>
                {prompt.heartbeatSec !== null && (
                    <p className="text-xs text-fg-dim">
                        With sharing on, this computer also checks in every{' '}
                        {formatDuration(prompt.heartbeatSec * 1000)}, and TekWorks tells
                        you if this tool stops reporting, for example because the computer
                        is off.
                    </p>
                )}
                {!!error && <Notice tone="danger">{messageOf(error)}</Notice>}
                {/* Stays in reach when the list is taller than the window. */}
                <div className="sticky bottom-0 flex justify-end gap-2 bg-surface py-3">
                    <Button onClick={onCancel}>Cancel</Button>
                    <Button
                        variant="primary"
                        busy={busy}
                        disabled={!chosen.length}
                        onClick={() => onAccept([...chosen])}
                    >
                        Share selected
                    </Button>
                </div>
            </div>
        </dialog>
    )
}
