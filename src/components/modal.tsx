/** A modal dialog over everything, the tool frame included. Escape cancels. */
import { useEffect, useId, useRef, type ReactNode } from 'react'

export function Modal({
    title,
    onCancel,
    footer,
    children,
}: {
    title: string
    onCancel: () => void
    footer: ReactNode
    children: ReactNode
}) {
    const dialog = useRef<HTMLDialogElement>(null)
    const heading = useId()

    useEffect(() => {
        const element = dialog.current
        element?.showModal()
        return () => element?.close()
    }, [])

    return (
        <dialog
            ref={dialog}
            aria-labelledby={heading}
            onCancel={(event) => {
                event.preventDefault()
                onCancel()
            }}
            className="m-auto max-h-[90vh] w-[32rem] max-w-[92vw] overflow-y-auto rounded-xl border border-border-strong bg-surface p-0 text-fg backdrop:bg-black/60"
        >
            <div className="flex flex-col gap-3 px-4 pt-4">
                <h2 id={heading} className="text-sm">
                    {title}
                </h2>
                {children}
                {/* Stays in reach when the content is taller than the window. */}
                <div className="sticky bottom-0 flex justify-end gap-2 bg-surface py-3">
                    {footer}
                </div>
            </div>
        </dialog>
    )
}
